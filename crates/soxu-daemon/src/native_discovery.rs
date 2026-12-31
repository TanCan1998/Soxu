//! 启动装配和环境诊断共用的原生入口选择及有界版本探测。

use soxu_drivers::{
    DriverError, NativeCliKind, NativeDriver, resolve_executable, resolve_executable_in_path,
};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};
use tokio::io::AsyncReadExt;

/// 宿主显式入口优先；配置不完整或无效时不回退到 PATH。
pub fn discover_driver(
    kind: NativeCliKind,
    get_env: impl Fn(&str) -> Option<OsString>,
) -> Result<NativeDriver, DriverError> {
    let stem = match kind {
        NativeCliKind::Codex => "SOXU_CODEX",
        NativeCliKind::Pi => "SOXU_PI",
        NativeCliKind::ClaudeCode => "SOXU_CLAUDE",
        NativeCliKind::QwenCode => "SOXU_QWEN",
        NativeCliKind::Copilot => "SOXU_COPILOT",
        NativeCliKind::OpenCode => "SOXU_OPENCODE",
        NativeCliKind::Antigravity => "SOXU_AGY",
    };
    let exe = get_env(&format!("{stem}_EXE"));
    let node = get_env(&format!("{stem}_NODE"));
    let entry = get_env(&format!("{stem}_ENTRY"));
    // Pi 历史契约：SOXU_PI_EXE + SOXU_PI_ENTRY 也是合法 Node 入口组合。
    let explicit = match (exe, node, entry) {
        (Some(program), None, entry) if kind == NativeCliKind::Pi => Some((program, entry)),
        (Some(program), _, _) => Some((program, None)),
        (None, Some(program), Some(entry)) => Some((program, Some(entry))),
        (None, None, None) => None,
        _ => {
            return Err(DriverError::InvalidRequest(
                "原生 Node 与 JS 入口必须成对配置",
            ));
        }
    };
    if let Some((program, entry)) = explicit {
        let resolved = resolve_executable(Path::new(&program))?;
        let mut prefix = resolved.prefix().to_vec();
        if let Some(entry) = entry {
            let path = Path::new(&entry);
            if !path.is_absolute()
                || !path.is_file()
                || !path.extension().is_some_and(|ext| {
                    ["js", "mjs", "cjs"]
                        .iter()
                        .any(|allowed| ext.eq_ignore_ascii_case(allowed))
                })
            {
                return Err(DriverError::InvalidRequest("原生 JS 入口"));
            }
            if kind == NativeCliKind::QwenCode {
                prefix.push("--expose-gc".into());
            }
            prefix.push(entry);
        }
        NativeDriver::with_program(kind, resolved.program().to_path_buf(), prefix)
    } else {
        let resolved = resolve_executable_in_path(kind.binary_name(), get_env("PATH").as_deref())?;
        if kind == NativeCliKind::QwenCode
            && resolved
                .program()
                .file_stem()
                .is_some_and(|name| name.eq_ignore_ascii_case("node"))
            && !resolved.prefix().is_empty()
        {
            let prefix = std::iter::once(OsString::from("--expose-gc"))
                .chain(resolved.prefix().iter().cloned());
            NativeDriver::with_program(kind, resolved.program().to_path_buf(), prefix)
        } else {
            NativeDriver::from_resolved(kind, resolved)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct VersionKey {
    program: PathBuf,
    prefix: Vec<OsString>,
    modified: Vec<SystemTime>,
}

type VersionCell = Arc<OnceLock<Option<String>>>;
static VERSIONS: Mutex<Option<HashMap<VersionKey, VersionCell>>> = Mutex::new(None);
// 为 Windows 冷启动及安全软件扫描留出余量，超时仍有界且失败仍缓存。
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const VERSION_CLEANUP_TIMEOUT: Duration = Duration::from_secs(1);
const VERSION_OUTPUT_LIMIT: u64 = 4096;

/// 已解包的真实入口才允许探测。缓存包含程序和 JS 入口的修改时间；失败亦缓存，避免反复派生。
pub fn probe_version(driver: &NativeDriver, path: Option<&OsStr>) -> Option<String> {
    probe_version_with_timeout(driver, path, VERSION_TIMEOUT)
}

fn probe_version_with_timeout(
    driver: &NativeDriver,
    path: Option<&OsStr>,
    timeout: Duration,
) -> Option<String> {
    let program = driver.program();
    let prefix = driver.prefix();
    let modified = std::iter::once(program)
        .chain(
            prefix
                .iter()
                .map(Path::new)
                .filter(|path| path.is_absolute() && path.is_file()),
        )
        .map(|path| path.metadata().and_then(|metadata| metadata.modified()))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let key = VersionKey {
        program: program.to_path_buf(),
        prefix: prefix.to_vec(),
        modified,
    };
    let cell = {
        let mut cache = VERSIONS.lock().ok()?;
        let cache = cache.get_or_insert_with(HashMap::new);
        // 避免长期运行期间旧版本和安装路径持续累积。
        if !cache.contains_key(&key) {
            cache.retain(|old, _| old.program != key.program || old.prefix != key.prefix);
            if cache.len() >= 128 {
                cache.clear();
            }
        }
        Arc::clone(cache.entry(key).or_default())
    };
    cell.get_or_init(|| {
        // 同步库与异步 RPC 都复用此入口，独立的小运行时不嵌套调用者的 Tokio。
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .ok()?;
                    runtime.block_on(run_version(driver, path, timeout))
                })
                .join()
                .ok()
                .flatten()
        })
    })
    .clone()
}

struct ProbeHome(PathBuf);
impl ProbeHome {
    fn new() -> Option<Self> {
        let dir = std::env::temp_dir().join(format!("soxu-version-{}", uuid::Uuid::new_v4()));
        let builder = &mut std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder.create(&dir).ok()?;
        Some(Self(dir))
    }
}
impl Drop for ProbeHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn run_version(
    driver: &NativeDriver,
    path: Option<&OsStr>,
    timeout: Duration,
) -> Option<String> {
    let home = ProbeHome::new()?;
    let mut command = tokio::process::Command::new(driver.program());
    command
        .args(driver.spawn_prefix())
        .arg("--version")
        .current_dir(&home.0)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // 版本探针不继承凭据或真实配置目录，不执行任何交互请求。
    for name in [
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "COMSPEC",
        "PATHEXT",
        "OS",
        "PROCESSOR_ARCHITECTURE",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    if let Some(path) = path {
        command.env("PATH", path);
    }
    for name in [
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "TEMP",
        "TMP",
        "TMPDIR",
        "CODEX_HOME",
        "CLAUDE_CONFIG_DIR",
        "PI_CODING_AGENT_DIR",
        "COPILOT_HOME",
        "QWEN_HOME",
        "OPENCODE_CONFIG_DIR",
    ] {
        command.env(name, &home.0);
    }
    command
        .env("COPILOT_AUTO_UPDATE", "false")
        .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
        .env("OPENCODE_DISABLE_MODELS_FETCH", "1")
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .env("CODEX_CLI_DISABLE_UPDATE_CHECK", "1");
    #[cfg(windows)]
    let job = {
        // 探针同样需要进程树容器，避免 Node 包装器超时后留下子进程。
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        soxu_core::process_job::ProcessJob::create_with(true).into_job()?
    };
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn().ok()?;
    // wait 成功后 child.id() 会变成 None，仍要保留进程组 ID 以清理后台后代。
    #[cfg(unix)]
    let group = child.id();
    #[cfg(windows)]
    let contained = {
        // 短命进程可能在指派前退出；即使退出成功，也不能据此证明没有逃逸后代。
        // 指派失败仍拒绝结果并执行下方直接子进程的回收，不放宽容器契约。
        let assigned = child
            .raw_handle()
            .is_some_and(|handle| job.assign(handle as isize));
        if !assigned {
            tracing::warn!("版本探针未能指派 Windows Job，拒绝本次探测结果");
        }
        assigned
    };
    #[cfg(not(windows))]
    let contained = true;
    let result = tokio::time::timeout(timeout, async {
        if !contained {
            return None;
        }
        let mut stdout = child.stdout.take()?.take(VERSION_OUTPUT_LIMIT + 1);
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).await.ok()?;
        if bytes.len() as u64 > VERSION_OUTPUT_LIMIT || !child.wait().await.ok()?.success() {
            return None;
        }
        normalize_version(std::str::from_utf8(&bytes).ok()?)
    })
    .await
    .ok()
    .flatten();

    #[cfg(windows)]
    drop(job);
    #[cfg(unix)]
    if let Some(group) = group
        && let Some(kill) = soxu_core::unix_kill_program()
    {
        let mut kill_command = tokio::process::Command::new(kill);
        kill_command
            .args(["-KILL", "--", &format!("-{group}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let _ = tokio::time::timeout(VERSION_CLEANUP_TIMEOUT, kill_command.status()).await;
    }
    // 进程树回收失败时仍尝试终止并等待直接子进程。
    if child.id().is_some() {
        let _ = child.start_kill();
    }
    let _ = tokio::time::timeout(VERSION_CLEANUP_TIMEOUT, child.wait()).await;
    result
}

/// 只公开首个非空行中形如版本号的令牌，绝不回传原始输出、路径或凭据。
fn normalize_version(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    line.split_ascii_whitespace().find_map(|word| {
        let token = word.trim_matches(['(', ')', ',']);
        let token = token.strip_prefix('v').unwrap_or(token);
        let core = token.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        if token.len() > 64
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
            || !parts
                .clone()
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            || parts.nth(1).is_none()
        {
            return None;
        }
        Some(token.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    // Windows CI 上避免多个真实 Node 同时冷启动并争抢安全软件扫描资源。
    static TEST_NODE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    const TEST_VERSION_TIMEOUT: Duration = Duration::from_secs(12);
    const TEST_HANG_TIMEOUT: Duration = Duration::from_secs(2);

    fn node() -> PathBuf {
        std::env::var_os("SOXU_TEST_NODE")
            .map(PathBuf::from)
            .or_else(|| {
                resolve_executable_in_path("node", std::env::var_os("PATH").as_deref())
                    .ok()
                    .map(|resolved| resolved.program().to_path_buf())
            })
            .expect("版本夹具需要真实 Node")
    }

    #[test]
    fn version_cache_tracks_program_and_js_mtime_including_failure() {
        let _guard = TEST_NODE_LOCK.blocking_lock();
        let root = TempDir::new().expect("隔离目录");
        let script = root.path().join("version.cjs");
        let marker = root.path().join("count");
        let source = r#"const fs = require('node:fs');
const path = require('node:path');
if (process.argv[2] !== '--version') process.exit(2);
if (process.platform === 'win32' && process.argv[1].startsWith('\\\\?\\')) process.exit(3);
fs.appendFileSync(path.join(__dirname, 'count'), 'x');
console.log('fixture v2.3.4-beta.1');
console.log('private-second-line');"#;
        std::fs::write(&script, source).expect("版本夹具");
        // 保留 Windows canonicalize 生成的逐字路径，覆盖真实静态解析入口。
        let script = script.canonicalize().expect("规范化版本入口");
        let driver = NativeDriver::with_program(
            NativeCliKind::Pi,
            node(),
            [script.clone().into_os_string()],
        )
        .expect("可信入口");
        let probe = || probe_version_with_timeout(&driver, None, TEST_VERSION_TIMEOUT);
        assert_eq!(probe().as_deref(), Some("2.3.4-beta.1"));
        assert_eq!(probe().as_deref(), Some("2.3.4-beta.1"));
        assert_eq!(std::fs::read(&marker).expect("探针派生次数"), b"x");
        let old = script
            .metadata()
            .expect("元数据")
            .modified()
            .expect("修改时间");
        std::fs::write(&script, source.replace("2.3.4-beta.1", "3.4.5")).expect("更新入口");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .expect("入口文件")
            .set_modified(old + Duration::from_secs(5))
            .expect("稳定修改时间差");
        assert_eq!(probe().as_deref(), Some("3.4.5"));
        assert_eq!(std::fs::read(&marker).expect("缓存失效后派生"), b"xx");
        std::fs::write(&script, "process.exit(1)").expect("故障入口");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .expect("入口文件")
            .set_modified(old + Duration::from_secs(10))
            .expect("稳定修改时间差");
        assert!(probe().is_none());
        assert!(probe().is_none());
    }

    #[test]
    fn version_probe_accepts_slow_success_without_caching_failure() {
        let _guard = TEST_NODE_LOCK.blocking_lock();
        let root = TempDir::new().expect("隔离目录");
        let script = root.path().join("slow-version.cjs");
        // 模拟超过旧 1500ms 预算的冷启动，仍应在新的有界预算内解析并缓存版本。
        std::fs::write(
            &script,
            "setTimeout(() => console.log('fixture 3.4.5'), 1700)",
        )
        .expect("慢启动夹具");
        let driver =
            NativeDriver::with_program(NativeCliKind::Pi, node(), [script.into_os_string()])
                .expect("可信入口");
        assert_eq!(probe_version(&driver, None).as_deref(), Some("3.4.5"));
        assert_eq!(probe_version(&driver, None).as_deref(), Some("3.4.5"));
    }

    #[test]
    fn version_probe_times_out_and_does_not_accept_arbitrary_text() {
        let _guard = TEST_NODE_LOCK.blocking_lock();
        let root = TempDir::new().expect("隔离目录");
        let script = root.path().join("hang.cjs");
        std::fs::write(&script, "setInterval(() => {}, 1000)").expect("长命夹具");
        let driver =
            NativeDriver::with_program(NativeCliKind::Pi, node(), [script.into_os_string()])
                .expect("可信入口");
        assert!(probe_version_with_timeout(&driver, None, TEST_HANG_TIMEOUT).is_none());
        assert!(normalize_version("private/path/2.3.4").is_none());
        assert!(normalize_version("private\n2.3.4").is_none());
        assert_eq!(
            normalize_version("codex-cli 0.172.0\nextra"),
            Some("0.172.0".into())
        );
    }

    #[cfg(any(unix, windows))]
    #[tokio::test]
    async fn version_probe_reclaims_descendants_on_success_timeout_and_output_limit() {
        use tokio::io::AsyncWriteExt as _;

        let _guard = TEST_NODE_LOCK.lock().await;
        let root = TempDir::new().expect("隔离目录");
        let script = root.path().join("tree.cjs");
        std::fs::write(
            &script,
            r#"const net = require('node:net');
const [port, mode] = process.argv.slice(2);
if (mode === 'descendant') {
    const socket = net.createConnection({host: '127.0.0.1', port: Number(port)});
    socket.once('connect', () => socket.write('R'));
    socket.once('data', () => process.send('ready'));
    setTimeout(() => process.exit(0), 30000);
} else {
    const child = require('node:child_process').fork(__filename, [port, 'descendant'], {
        stdio: ['ignore', 'ignore', 'ignore', 'ipc']
    });
    child.once('message', () => {
        child.disconnect();
        child.unref();
        if (mode === 'success') {
            console.log('fixture 2.3.4');
        } else {
            if (mode === 'overflow') process.stdout.write('x'.repeat(8192));
            setTimeout(() => process.exit(1), 30000);
        }
    });
}"#,
        )
        .expect("探针进程树夹具");
        let program = node();
        for (mode, expected, timeout) in [
            ("success", Some("2.3.4"), TEST_VERSION_TIMEOUT),
            ("timeout", None, TEST_HANG_TIMEOUT),
            ("overflow", None, TEST_VERSION_TIMEOUT),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("监听回环");
            let port = listener.local_addr().expect("回环端口").port();
            let driver = NativeDriver::with_program(
                NativeCliKind::Pi,
                program.clone(),
                [
                    script.clone().into_os_string(),
                    port.to_string().into(),
                    mode.into(),
                ],
            )
            .expect("可信入口");
            let probe = tokio::task::spawn_blocking(move || {
                let started = std::time::Instant::now();
                let result = probe_version_with_timeout(&driver, None, timeout);
                (result, started.elapsed())
            });
            let (result, elapsed) = tokio::time::timeout(Duration::from_secs(25), async {
                let (mut connection, _) = listener.accept().await.expect("后代已启动并连接");
                assert_eq!(connection.read_u8().await.expect("后代发出就绪标记"), b'R');
                // 先确认连接，再让探针继续，避免强杀进程时丢失尚未读取的标记。
                connection.write_all(b"R").await.expect("确认后代已启动");
                match connection.read(&mut [0]).await {
                    Ok(0) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
                    result => panic!("{mode}: 后代连接应随回收关闭：{result:?}"),
                }
                probe.await.expect("探针线程")
            })
            .await
            .unwrap_or_else(|_| panic!("{mode}: 未在时限内观察到后代连接并退出"));
            assert_eq!(result.as_deref(), expected, "{mode}");
            if mode == "timeout" {
                assert!(elapsed >= timeout, "{mode}: {elapsed:?}");
            }
        }
    }

    #[test]
    fn explicit_driver_entries_are_prioritized_and_partial_config_fails_closed() {
        let fixture = TempDir::new().expect("隔离目录");
        let node = node();
        let entry = fixture.path().join("entry.js");
        std::fs::write(&entry, "").expect("JS 入口");
        let driver = discover_driver(NativeCliKind::Pi, |name| match name {
            "SOXU_PI_NODE" => Some(node.clone().into_os_string()),
            "SOXU_PI_ENTRY" => Some(entry.clone().into_os_string()),
            "PATH" => panic!("显式路径不得落到 PATH"),
            _ => None,
        })
        .expect("显式 Node 与 JS");
        assert_eq!(driver.prefix(), [entry.into_os_string()]);
        assert!(matches!(
            discover_driver(NativeCliKind::Pi, |name| match name {
                "SOXU_PI_NODE" => Some(node.clone().into_os_string()),
                "PATH" => panic!("部分配置不得回退"),
                _ => None,
            }),
            Err(DriverError::InvalidRequest(_))
        ));
    }
    #[test]
    fn every_native_kind_uses_path_if_no_override_is_present() {
        let fixture = TempDir::new().expect("隔离 PATH");
        let search = std::env::join_paths([fixture.path()]).expect("PATH");
        for kind in NativeCliKind::ALL {
            let file = fixture.path().join(kind.binary_name());
            #[cfg(windows)]
            let file = file.with_extension("exe");
            std::fs::write(&file, "fixture").expect("静态入口");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))
                    .expect("执行位");
            }
            let driver = discover_driver(kind, |name| (name == "PATH").then(|| search.clone()))
                .expect("自动发现");
            assert_eq!(
                driver.program().canonicalize().expect("入口"),
                file.canonicalize().expect("夹具")
            );
        }
        let driver = discover_driver(NativeCliKind::Pi, |name| match name {
            "SOXU_PI_EXE" => Some(
                fixture
                    .path()
                    .join(if cfg!(windows) { "pi.exe" } else { "pi" })
                    .into_os_string(),
            ),
            "SOXU_PI_NODE" | "SOXU_PI_ENTRY" => Some("ignored-secondary-choice".into()),
            "PATH" => panic!("显式 EXE 优先"),
            _ => None,
        })
        .expect("EXE 配置优先于 Node 组合");
        assert!(driver.prefix().is_empty());
    }
}
