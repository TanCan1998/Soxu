//! Soxu 核心守护进程入口：持久化状态机、WebSocket 游标事件流与移动配对鉴权服务。
//!
//! 命令行契约（#329）：`--listen` / `--data-dir` / `--help` / `--version`，取值优先级
//! **命令行参数 > 环境变量 > 内建默认**；未知参数一律按用法错误非零退出，绝不静默忽略后
//! 照常启动。历史上 `--help` 被忽略后退回默认地址，直接占用了用户生产端口 `7698`。

use anyhow::Context;
use soxu_daemon::native_discovery::{discover_driver, probe_version};
use soxu_daemon::{DAEMON_FEATURES_ENV, DaemonState, FeatureGate, build_router};
use soxu_drivers::{DriverError, NativeCliKind, NativeDriver};
use soxu_protocol::DaemonFeature;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::info;

/// 内建默认监听地址：未传 `--listen` 且未设 `SOXU_LISTEN` 时的绑定地址。
///
/// 该值必须与文档和桌面端探测约定一致；`#329` 事故正是参数被忽略后仍落到这里。
const DEFAULT_LISTEN: &str = "127.0.0.1:7698";
/// 监听地址环境变量名（优先级低于 `--listen`）。
const LISTEN_ENV: &str = "SOXU_LISTEN";
/// 数据目录环境变量名（优先级低于 `--data-dir`）。
const DATA_DIR_ENV: &str = "SOXU_DATA_DIR";
/// 进程名，用于用法/版本/错误前缀。
const PROGRAM_NAME: &str = "soxu-daemon";
/// 启动后写到 stdout 的实际监听地址行前缀：单行、稳定，供脚本与集成测试按行解析。
const LISTEN_REPORT_PREFIX: &str = "soxu-daemon listening on ";
/// 用法错误的退出码：与「非零」要求一致，并与运行时错误（1）区分开。
const USAGE_EXIT_CODE: i32 = 2;

/// 用法文本：同时供 `--help`（stdout）与用法错误（stderr）使用。
const USAGE: &str = "\
用法:
  soxu-daemon [--listen <地址>] [--data-dir <目录>] [--desktop-defaults] [--features <csv>]
  soxu-daemon --help | --version

选项:
  --listen <地址>    监听地址；默认 127.0.0.1:7698。端口写 0（如 127.0.0.1:0）表示由系统
                     随机分配空闲端口，实际地址在启动后单行写到 stdout：
                     `soxu-daemon listening on http://<地址>`
  --data-dir <目录>  数据目录；默认 ~/.soxu（目录级文件锁防止双实例）
  --desktop-defaults 启用全部九项桌面能力
  --features <csv>   启用指定逗号分隔能力令牌；空串表示全关，优先于 --desktop-defaults
  -h, --help         打印本用法并退出（不绑定任何端口）
  -V, --version      打印版本并退出

取值优先级（高 → 低）:
  命令行参数 > 环境变量 > 内建默认
  --features > --desktop-defaults > SOXU_DAEMON_FEATURES > 缺省关闭

环境变量:
  SOXU_LISTEN        监听地址，被 --listen 覆盖
  SOXU_DATA_DIR      数据目录，被 --data-dir 覆盖
  SOXU_DAEMON_FEATURES  能力令牌，被上述命令行能力选项覆盖

说明:
  - 未知参数一律按用法错误处理并以非零码退出，绝不静默忽略后照常启动。
  - 绑定到非回环地址（如 0.0.0.0）时，全部请求必须携带已配对设备的 Bearer 令牌。

示例:
  soxu-daemon                                        # 127.0.0.1:7698 + ~/.soxu
  soxu-daemon --listen 127.0.0.1:0                   # 随机空闲端口，启动后打印实际地址
  soxu-daemon --listen 127.0.0.1:18700 --data-dir D:/soxu-data
";

/// 命令行选项（全部可选：缺省即回落到环境变量与内建默认）。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct CliOptions {
    listen: Option<String>,
    data_dir: Option<PathBuf>,
    desktop_defaults: bool,
    features: Option<String>,
}

/// 一次调用是「启动守护进程」还是「只打印后退出」。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Invocation {
    Run(CliOptions),
    Help,
    Version,
}

/// 参数解析失败的原因：只保留可执行提示所需的信息，不吞掉原始参数。
#[derive(Debug, Clone, PartialEq, Eq)]
enum CliError {
    UnknownArgument(OsString),
    MissingValue(&'static str),
    EmptyValue(&'static str),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownArgument(argument) => write!(
                f,
                "未知参数 `{}`（影响范围：守护进程未启动，桌面端与移动端都连不上；建议处理：用 `{PROGRAM_NAME} --help` 查看支持的参数，端口冲突请显式传 `--listen <地址>`）",
                argument.to_string_lossy()
            ),
            Self::MissingValue(flag) => write!(
                f,
                "参数 `{flag}` 缺少取值（影响范围：守护进程未启动；建议处理：写成 `{flag} <值>` 或 `{flag}=<值>`）"
            ),
            Self::EmptyValue(flag) => write!(
                f,
                "参数 `{flag}` 的取值不能为空（影响范围：守护进程未启动；建议处理：显式给出地址或目录，不要传空串）"
            ),
        }
    }
}

/// 解析命令行参数（不含 `argv[0]`）。
///
/// 行为约定：
/// - `-h`/`--help`、`-V`/`--version` 立即返回，**不读取任何环境变量、不绑定任何端口**；
/// - `--listen` / `--data-dir` 同时接受 `--flag <值>` 与 `--flag=<值>`；
/// - 同名参数重复出现时后者生效（最后一次显式声明为准）；
/// - 其余任何输入（含未知 `--xxx` 与裸位置参数）都是用法错误。
fn parse_args<I>(args: I) -> Result<Invocation, CliError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut options = CliOptions::default();
    let mut iter = args.into_iter();
    while let Some(argument) = iter.next() {
        let text = argument.to_string_lossy().into_owned();
        match text.as_str() {
            "-h" | "--help" => return Ok(Invocation::Help),
            "-V" | "--version" => return Ok(Invocation::Version),
            _ => {}
        }
        // `--flag=<值>`：只有已知开关才按内联取值解释，`--listenx=1` 仍是未知参数。
        let (flag, inline) = match text.split_once('=') {
            Some((flag, value)) if matches!(flag, "--listen" | "--data-dir" | "--features") => {
                (flag, Some(value))
            }
            _ => (text.as_str(), None),
        };
        match flag {
            "--listen" => {
                let value = match inline {
                    Some(value) => OsString::from(value),
                    None => take_value(&mut iter, "--listen")?,
                };
                options.listen = Some(non_empty_value(value, "--listen")?);
            }
            "--data-dir" => {
                let value = match inline {
                    Some(value) => OsString::from(value),
                    None => take_value(&mut iter, "--data-dir")?,
                };
                options.data_dir = Some(PathBuf::from(non_empty_value(value, "--data-dir")?));
            }
            "--desktop-defaults" => options.desktop_defaults = true,
            "--features" => {
                let value = match inline {
                    Some(value) => OsString::from(value),
                    None => take_value(&mut iter, "--features")?,
                };
                options.features = Some(value.to_string_lossy().into_owned());
            }
            _ => return Err(CliError::UnknownArgument(argument)),
        }
    }
    Ok(Invocation::Run(options))
}

/// 取开关的下一个参数值。
///
/// 以 `--` 开头的下一个参数视为「这个开关漏了取值」而不是它的值：否则
/// `--listen --help` 会把帮助请求吞成监听地址，正是要杜绝的静默误解。
fn take_value<I>(iter: &mut I, flag: &'static str) -> Result<OsString, CliError>
where
    I: Iterator<Item = OsString>,
{
    let value = iter.next().ok_or(CliError::MissingValue(flag))?;
    if value.to_string_lossy().starts_with("--") {
        return Err(CliError::MissingValue(flag));
    }
    Ok(value)
}

/// 取非空字符串值（只做去空白与非空校验，地址格式留给 `bind` 统一报错）。
fn non_empty_value(value: OsString, flag: &'static str) -> Result<String, CliError> {
    let text = value.to_string_lossy().trim().to_owned();
    if text.is_empty() {
        return Err(CliError::EmptyValue(flag));
    }
    Ok(text)
}

/// 监听地址优先级：`--listen` > `SOXU_LISTEN` > [`DEFAULT_LISTEN`]。
fn resolve_listen(explicit: Option<&str>) -> String {
    resolve_listen_in(explicit, std::env::var(LISTEN_ENV).ok())
}

/// [`resolve_listen`] 的纯函数内核（环境变量由调用方注入，便于脱离进程环境断言）。
fn resolve_listen_in(explicit: Option<&str>, from_env: Option<String>) -> String {
    if let Some(addr) = explicit.map(str::trim).filter(|addr| !addr.is_empty()) {
        return addr.to_owned();
    }
    from_env
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_LISTEN.to_owned())
}

/// 数据目录优先级：`--data-dir` > `SOXU_DATA_DIR` > `~/.soxu`。
fn resolve_data_dir(explicit: Option<&Path>) -> Option<PathBuf> {
    resolve_data_dir_in(explicit, env_data_dir(), home_data_dir())
}

/// [`resolve_data_dir`] 的纯函数内核：显式参数 → 环境变量 → 家目录兜底。
fn resolve_data_dir_in(
    explicit: Option<&Path>,
    from_env: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(dir) = explicit {
        return Some(dir.to_path_buf());
    }
    from_env.or(home)
}

/// `SOXU_DATA_DIR`：纯空白与空串一律视为未设置（沿用既有语义）。
fn env_data_dir() -> Option<PathBuf> {
    std::env::var(DATA_DIR_ENV)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// 家目录兜底 `~/.soxu`；家目录不可解析时返回 `None`。
fn home_data_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".soxu"))
}

fn lock_data_dir(dir: &Path) -> anyhow::Result<File> {
    std::fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("daemon.lock"))?;
    lock.try_lock()
        .context("无法独占 Soxu 数据目录，请检查其他守护进程是否正在使用")?;
    Ok(lock)
}

fn resolve_feature_gate(options: &CliOptions, from_env: Option<&str>) -> FeatureGate {
    if let Some(csv) = options.features.as_deref() {
        FeatureGate::from_csv(csv)
    } else if options.desktop_defaults {
        FeatureGate::from_features(DaemonFeature::DESKTOP_DEFAULTS.into_iter().chain([
            DaemonFeature::GitWrite,
            DaemonFeature::NativeHistoryActions,
            DaemonFeature::WorkspaceSymbols,
        ]))
    } else {
        FeatureGate::from_csv(from_env.unwrap_or_default())
    }
}

fn native_driver(kind: NativeCliKind) -> Result<NativeDriver, DriverError> {
    discover_driver(kind, |name| std::env::var_os(name))
}

fn discover_codex() -> Result<NativeDriver, DriverError> {
    native_driver(NativeCliKind::Codex)
}

fn configure_pi(session_dir: PathBuf) -> Result<NativeDriver, DriverError> {
    Ok(native_driver(NativeCliKind::Pi)?.with_arguments([
        OsString::from("--session-dir"),
        session_dir.into_os_string(),
    ]))
}

fn configure_claude(config_dir: PathBuf) -> Result<NativeDriver, DriverError> {
    let driver = native_driver(NativeCliKind::ClaudeCode)?;
    Ok(driver
        .with_env("CLAUDE_CONFIG_DIR", Some(config_dir.into_os_string()))
        .with_env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", Some("1".into())))
}

fn configure_qwen(config_dir: PathBuf) -> Result<NativeDriver, DriverError> {
    let driver = native_driver(NativeCliKind::QwenCode)?
        .with_arguments(["--auth-type".into(), "openai".into()]);
    std::fs::create_dir_all(&config_dir).map_err(|_| DriverError::InvalidRequest("QWEN_HOME"))?;
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(config_dir.join("settings.json"))
    {
        Ok(mut settings) => std::io::Write::write_all(&mut settings, b"{}\n")
            .map_err(|_| DriverError::InvalidRequest("QWEN_HOME"))?,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(DriverError::InvalidRequest("QWEN_HOME")),
    }
    Ok(driver
        .with_env(
            "QWEN_RUNTIME_DIR",
            Some(config_dir.join("runtime").into_os_string()),
        )
        .with_env(
            "QWEN_CONVERSATIONS_DIR",
            Some(config_dir.join("conversations").into_os_string()),
        )
        .with_env("QWEN_HOME", Some(config_dir.into_os_string()))
        .with_env("QWEN_CODE_RELAUNCH_ARGS", None))
}

fn configure_copilot(config_dir: PathBuf) -> Result<NativeDriver, DriverError> {
    let driver = native_driver(NativeCliKind::Copilot)?;
    Ok(driver
        .with_env(
            "COPILOT_HOME",
            Some(config_dir.join("state").into_os_string()),
        )
        .with_env(
            "COPILOT_CACHE_HOME",
            Some(config_dir.join("cache").into_os_string()),
        )
        .with_env("COPILOT_AUTO_UPDATE", Some("false".into()))
        .with_env("COPILOT_ALLOW_ALL", Some("false".into()))
        .with_env("COPILOT_ASSISTED_APPROVAL", Some("false".into()))
        .with_env("COPILOT_PLUGIN_DIR_ONLY", Some("true".into()))
        .with_env("COPILOT_DISABLE_RESUME_AUTO_CD", Some("1".into()))
        .with_env("COPILOT_PROVIDER_API_KEY_COMMAND", None)
        .with_env("COPILOT_SKILLS_DIRS", None))
}

fn supported_opencode_version(version: &str) -> bool {
    let valid_identifiers = |value: &str, allow_numeric_leading_zero: bool| {
        value.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && (allow_numeric_leading_zero
                    || part.len() == 1
                    || !part.starts_with('0')
                    || !part.bytes().all(|b| b.is_ascii_digit()))
        })
    };
    let (version, build) = version
        .split_once('+')
        .map_or((version, None), |(core, build)| (core, Some(build)));
    let (core, prerelease) = version
        .split_once('-')
        .map_or((version, None), |(core, pre)| (core, Some(pre)));
    if !build.is_none_or(|value| valid_identifiers(value, true))
        || !prerelease.is_none_or(|value| valid_identifiers(value, false))
    {
        return false;
    }
    let mut numbers = core.split('.');
    let (Some(major), Some(minor), Some(patch), None) = (
        numbers.next(),
        numbers.next(),
        numbers.next(),
        numbers.next(),
    ) else {
        return false;
    };
    let numbers = [major, minor, patch];
    if !numbers.iter().all(|part| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'))
    }) {
        return false;
    }
    // 位数相等时按数字串比较，避免版本分量转换溢出。构建元数据不影响优先级。
    let order = numbers
        .map(|part| (part.len(), part))
        .cmp(&[(1, "1"), (2, "19"), (1, "6")]);
    order.is_gt() || (order.is_eq() && prerelease.is_none())
}

fn configure_opencode_driver(
    driver: NativeDriver,
    config_dir: PathBuf,
    input: Option<&str>,
) -> Result<NativeDriver, DriverError> {
    if !driver.version().is_some_and(supported_opencode_version) {
        return Err(DriverError::Unsupported(
            "OpenCode 需要可确认的 SemVer 版本且至少为 1.19.6",
        ));
    }
    let mut driver = driver.with_arguments(["--pure".into()]);
    let config_error = DriverError::InvalidRequest("OPENCODE_CONFIG_CONTENT");
    let mut config: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(input.ok_or(config_error)?)
            .map_err(|_| DriverError::InvalidRequest("OPENCODE_CONFIG_CONTENT"))?;
    config.retain(|key, _| matches!(key.as_str(), "provider" | "model"));
    if !config
        .get("model")
        .is_some_and(serde_json::Value::is_string)
    {
        return Err(DriverError::InvalidRequest("OPENCODE_CONFIG_CONTENT.model"));
    }
    let deny = serde_json::json!({"*": "deny"});
    config.insert("permission".to_owned(), deny.clone());
    config.insert("autoupdate".to_owned(), false.into());
    config.insert("share".to_owned(), "disabled".into());

    for (key, subdir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
        ("OPENCODE_TEST_HOME", "home"),
    ] {
        let path = config_dir.join(subdir);
        driver = driver.with_env(key, Some(path.into_os_string()));
    }
    Ok(driver
        .with_env("OPENCODE_CONFIG", None)
        .with_env("OPENCODE_CONFIG_DIR", None)
        .with_env("OPENCODE_DB", None)
        .with_env("OPENCODE_WORKSPACE_ID", None)
        .with_env("OPENCODE_PERMISSION", Some(deny.to_string().into()))
        .with_env(
            "OPENCODE_CONFIG_CONTENT",
            Some(serde_json::Value::Object(config).to_string().into()),
        )
        .with_env("OPENCODE_DISABLE_PROJECT_CONFIG", Some("1".into()))
        .with_env("OPENCODE_DISABLE_AUTOUPDATE", Some("1".into()))
        .with_env("OPENCODE_DISABLE_MODELS_FETCH", Some("1".into())))
}

/// 装配守护进程兜底 Job（Windows）；其他平台为空操作。
///
/// 句柄只存活于 [`main`] 的局部变量：守护进程退出或被强杀时由内核关闭句柄并触发
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`。创建或指派失败只降级并记录稳定原因，
/// 绝不阻断启动；`SOXU_TREE_DAEMON_JOB=off` 可关闭。
///
/// 证据边界：建立并指派成功只说明**容器存在且本进程在容器内**，不代表任何后代已经
/// 收敛；不得把本日志当成成员级证据，也不与每会话/每 run 的 Job 混为同一容器。
#[cfg(windows)]
fn attach_daemon_job() -> Option<soxu_core::process_job::DaemonJob> {
    use soxu_core::process_job::{DaemonJob, DaemonJobState};
    match DaemonJob::attach_current_process() {
        DaemonJobState::Ready(job) => {
            tracing::info!(
                mechanism = "windows_job_object",
                evidence = "unverified",
                active_processes = job.active_processes(),
                "守护进程兜底 Job 已就绪（只说明容器存在，不证明后代已收敛）"
            );
            Some(job)
        }
        DaemonJobState::Disabled => {
            tracing::info!(degraded_reason = "job_disabled", "守护进程兜底 Job 已关闭");
            None
        }
        DaemonJobState::CreateFailed => {
            tracing::warn!(
                degraded_reason = "job_create_failed",
                "守护进程兜底 Job 创建失败，降级继续运行"
            );
            None
        }
        DaemonJobState::AssignDenied => {
            tracing::warn!(
                degraded_reason = "assign_denied",
                "守护进程兜底 Job 指派被拒（嵌套或权限），降级继续运行"
            );
            None
        }
    }
}

#[cfg(not(windows))]
fn attach_daemon_job() {}

/// 绑定监听地址，并把端口冲突翻译成可执行提示。
///
/// 端口占用是最高频的启动失败原因（桌面端已在跑、上一次没退干净、别的手动实例），
/// 只把 `io::Error` 原样上报会让用户无从下手，因此沿用项目 `ActionableError` 的
/// 「是什么（影响范围；建议处理）」文案风格，并明确给出当前地址。
async fn bind_listener(addr: &str) -> anyhow::Result<tokio::net::TcpListener> {
    match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => Ok(listener),
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            let port = addr.rsplit(':').next().unwrap_or(addr);
            Err(anyhow::anyhow!(
                "无法在 `{addr}` 上监听：地址已被占用（影响范围：守护进程未启动，桌面端与移动端都连不上；建议处理：用 `{PROGRAM_NAME} --listen 127.0.0.1:0` 让系统分配空闲端口或换一个端口，或先停掉占用 {port} 的旧实例——Windows 可先 `Get-NetTCPConnection -LocalPort {port} -State Listen` 查 PID，再 `Stop-Process -Id <PID>`）"
            ))
        }
        Err(error) => Err(anyhow::Error::new(error).context(format!(
            "无法在 `{addr}` 上监听（影响范围：守护进程未启动；建议处理：确认地址形如 `127.0.0.1:7698`，或改用 `{PROGRAM_NAME} --listen 127.0.0.1:0` 让系统分配空闲端口）"
        ))),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 参数解析必须发生在任何副作用之前：`--help`/`--version` 绝不绑定端口，未知参数绝不
    // 进入启动流程（#329 事故的根因就是这里缺位：`--help` 被忽略后直接按默认地址启动）。
    let options = match parse_args(std::env::args_os().skip(1)) {
        Ok(Invocation::Run(options)) => options,
        Ok(Invocation::Help) => {
            print!("{USAGE}");
            return Ok(());
        }
        Ok(Invocation::Version) => {
            println!("{PROGRAM_NAME} {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Err(error) => {
            eprintln!("{PROGRAM_NAME}: {error}");
            eprintln!();
            eprint!("{USAGE}");
            std::process::exit(USAGE_EXIT_CODE);
        }
    };

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    // 兜底 Job 必须在任何子进程派生（PTY shell、脚本、原生 CLI、探针）**之前**装配：
    // 晚于首次派生就会让那些子进程不在容器内。它只覆盖整树弱杀，不替代每会话/每 run Job。
    //
    // 句柄必须活到进程真正终止：该 Job 带 `KILL_ON_JOB_CLOSE`，若在 `main` 提前返回时被
    // drop，内核会在运行时打印错误之前就结束本进程（实测：退出码 0、stderr 为空），端口冲突
    // 这类启动失败会变成「静默退出」——正是 #329 里最难排查的那种失败。进程退出时内核自会
    // 关闭句柄并触发同一弱杀语义，因此这里刻意不在进程内关闭它（`soxu-core` 中同一场景的
    // 测试也是这么写的）。
    #[cfg(windows)]
    std::mem::forget(attach_daemon_job());
    #[cfg(not(windows))]
    attach_daemon_job();

    let listen = resolve_listen(options.listen.as_deref());
    let listener = bind_listener(&listen).await?;
    let local_addr = listener.local_addr()?;
    let endpoint_url = format!("http://{local_addr}");
    // 实际绑定地址只能在这里观测到：`--listen 127.0.0.1:0` 时配置里的 0 已无意义。
    // 单行 + 稳定前缀写 stdout（不依赖日志级别，也不被 RUST_LOG 过滤），同时进 tracing。
    println!("{LISTEN_REPORT_PREFIX}{endpoint_url}");
    let require_auth_for_all = !local_addr.ip().is_loopback();
    let data_dir = resolve_data_dir(options.data_dir.as_deref());
    let _data_lock = data_dir.as_deref().map(lock_data_dir).transpose()?;
    let state = DaemonState::open(data_dir.as_deref(), &endpoint_url, require_auth_for_all)?;
    state.refresh_model_catalog();
    let feature_gate =
        resolve_feature_gate(&options, std::env::var(DAEMON_FEATURES_ENV).ok().as_deref());
    let state = state.with_feature_gate(feature_gate)?;
    let native_root = data_dir.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("soxu-{}", state.daemon_fingerprint()))
    });
    let native_root = std::path::absolute(native_root)?;
    let (agy, agy_guard) = match native_driver(NativeCliKind::Antigravity) {
        Ok(driver) => {
            match soxu_daemon::antigravity::node_program()
                .context("缺少可信 Node 可执行文件")
                .and_then(|node| {
                    soxu_daemon::antigravity::configure_driver(
                        &native_root.join("antigravity"),
                        driver,
                        &node,
                    )
                }) {
                Ok((mut driver, guard)) => {
                    if let Some(key) =
                        std::env::var_os("SOXU_AGY_GEMINI_API_KEY").filter(|key| !key.is_empty())
                    {
                        driver = driver.with_env("GEMINI_API_KEY", Some(key));
                    }
                    (Ok(driver), Some(guard))
                }
                Err(error) => {
                    tracing::warn!(%error, "Antigravity 只读快聊未能配置");
                    (
                        Err(DriverError::Unsupported("Antigravity 隔离配置未通过校验")),
                        None,
                    )
                }
            }
        }
        Err(error) => (Err(error), None),
    };
    let mut state = state.with_native_driver_set(
        native_root.join("quick-chats"),
        [
            (NativeCliKind::Codex, discover_codex()),
            (
                NativeCliKind::Pi,
                configure_pi(native_root.join("pi-sessions")),
            ),
            (
                NativeCliKind::ClaudeCode,
                configure_claude(native_root.join("claude")),
            ),
            (
                NativeCliKind::QwenCode,
                configure_qwen(native_root.join("qwen")),
            ),
            (
                NativeCliKind::Copilot,
                configure_copilot(native_root.join("copilot")),
            ),
            (
                NativeCliKind::OpenCode,
                native_driver(NativeCliKind::OpenCode),
            ),
            (NativeCliKind::Antigravity, agy),
        ]
        .map(|(kind, driver)| {
            let driver = driver.and_then(|driver| {
                let version = probe_version(&driver, std::env::var_os("PATH").as_deref());
                let driver = driver.with_version(version);
                if kind == NativeCliKind::OpenCode {
                    let input = std::env::var("OPENCODE_CONFIG_CONTENT").ok();
                    configure_opencode_driver(
                        driver,
                        native_root.join("opencode"),
                        input.as_deref(),
                    )
                } else {
                    Ok(driver)
                }
            });
            (kind, driver)
        }),
    )?;
    if let Some(guard) = agy_guard {
        state = state.with_native_asset_guard(NativeCliKind::Antigravity, guard)?;
    }
    let state = Arc::new(state);
    // 事件留存与磁盘治理的周期维护：默认 5 分钟一轮，`SOXU_EVENT_RETENTION=off`
    // 时不启动（不删历史、不回填双序号、不自动 VACUUM）。任务持有弱引用，
    // 守护进程释放后自行退出，不会延长其生命周期。
    let _event_retention = soxu_daemon::state::spawn_event_retention(&state);
    // 调度 tick：把到点的定时/心跳定义真正推进下去。缺省 30 秒一轮，
    // `SOXU_SCHEDULE_TICK=off` 时不注册，`SOXU_SCHEDULE_TICK_SECS` 覆盖周期；
    // 任务持弱引用，不延命、不参与关停等待（`drop(state)` 后自行退出）。
    let _schedule_tick = soxu_daemon::state::spawn_schedule_tick(&state);
    info!(
        address = %local_addr,
        endpoint = %endpoint_url,
        magpie_detected = state.magpie_detected(),
        fingerprint = %state.daemon_fingerprint(),
        "Soxu daemon started"
    );

    axum::serve(listener, build_router(Arc::clone(&state)))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    // 关停顺序：先停止接受新请求（上一步），再释放 `DaemonState`。其 `Drop` 会关闭
    // 全部 PTY 会话、有界等待输出泵与脚本任务收敛，未确认的回收会写「回收未确认」日志。
    drop(state);
    info!("Soxu daemon stopped");
    Ok(())
}

/// 等待关停信号：Ctrl-C（全平台）、Unix `SIGTERM` 与 Windows `CTRL_BREAK`。
///
/// 信号监听失败时不得把守护进程变成「无法关停」：打警告后继续等待另一个信号源。
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::warn!(%error, "无法监听 Ctrl-C 关停信号");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::warn!(%error, "无法监听 SIGTERM 关停信号");
                std::future::pending::<()>().await;
            }
        }
    };
    // Windows 无法向指定进程组发送 CTRL_C（只能 CTRL_BREAK），两者都要接住，
    // 否则服务/脚本只能靠强杀退出，PTY 与脚本就得不到有界回收。
    #[cfg(windows)]
    let terminate = async {
        match tokio::signal::windows::ctrl_break() {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::warn!(%error, "无法监听 CTRL_BREAK 关停信号");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(any(unix, windows)))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    info!("收到关停信号，开始优雅关停");
}

/// 参数解析与优先级单元测试。
///
/// 这里只覆盖纯函数（不读进程环境、不绑定端口），真实二进制的端到端行为见
/// `tests/cli_args.rs`：优先级与环境变量用注入入参断言，不靠修改全局 `env`，
/// 因为单元测试与其它用例并行跑，改全局环境变量会串扰。
#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Invocation, CliError> {
        parse_args(args.iter().map(OsString::from))
    }

    fn run_options(args: &[&str]) -> CliOptions {
        match parse(args) {
            Ok(Invocation::Run(options)) => options,
            other => panic!("应当解析为启动调用：{other:?}"),
        }
    }

    #[test]
    fn no_arguments_keeps_legacy_defaults() {
        // 不传参 = 旧行为：默认地址与默认数据目录语义完全不变。
        assert_eq!(run_options(&[]), CliOptions::default());
        assert_eq!(DEFAULT_LISTEN, "127.0.0.1:7698");
        assert_eq!(resolve_listen_in(None, None), DEFAULT_LISTEN);
        // 空白环境值不得当作有效取值（否则会 bind 一个空地址）。
        assert_eq!(
            resolve_listen_in(None, Some("  ".to_owned())),
            DEFAULT_LISTEN
        );
        assert_eq!(resolve_listen_in(Some(""), None), DEFAULT_LISTEN);
    }

    #[test]
    fn listen_and_data_dir_accept_both_forms() {
        assert_eq!(
            run_options(&["--listen", "127.0.0.1:18700", "--data-dir", "D:/soxu-data"]),
            CliOptions {
                listen: Some("127.0.0.1:18700".to_owned()),
                data_dir: Some(PathBuf::from("D:/soxu-data")),
                ..CliOptions::default()
            }
        );
        assert_eq!(
            run_options(&["--listen=127.0.0.1:0", "--data-dir=./data"]),
            CliOptions {
                listen: Some("127.0.0.1:0".to_owned()),
                data_dir: Some(PathBuf::from("./data")),
                ..CliOptions::default()
            }
        );
        // 重复声明后者生效：最后一次显式输入为准。
        assert_eq!(
            run_options(&["--listen", "127.0.0.1:1", "--listen", "127.0.0.1:2"]).listen,
            Some("127.0.0.1:2".to_owned())
        );
    }

    #[test]
    fn help_and_version_are_recognized_without_side_effects() {
        for flag in ["-h", "--help"] {
            assert_eq!(parse(&[flag]), Ok(Invocation::Help), "{flag}");
        }
        for flag in ["-V", "--version"] {
            assert_eq!(parse(&[flag]), Ok(Invocation::Version), "{flag}");
        }
        // 帮助/版本优先：后面跟未知参数也直接退出，不把它当成启动请求。
        assert_eq!(
            parse(&["--help", "--bogus"]),
            Ok(Invocation::Help),
            "--help 必须短路"
        );
        assert_eq!(parse(&["--version", "--bogus"]), Ok(Invocation::Version));
        // 帮助文本必须写明优先级与环境变量，否则用户无法自己排查监控地址。
        assert!(USAGE.contains("取值优先级"));
        assert!(USAGE.contains(LISTEN_ENV));
        assert!(USAGE.contains(DATA_DIR_ENV));
        assert!(USAGE.contains(LISTEN_REPORT_PREFIX.trim_end()));
    }

    #[test]
    fn unknown_arguments_are_rejected() {
        assert_eq!(
            parse(&["--bogus"]),
            Err(CliError::UnknownArgument(OsString::from("--bogus")))
        );
        // 裸位置参数同样不得静默忽略（否则用户以为传了地址、实际仍在 7698）。
        assert_eq!(
            parse(&["127.0.0.1:18700"]),
            Err(CliError::UnknownArgument(OsString::from("127.0.0.1:18700")))
        );
        // `--listenx=1` 不是 `--listen` 的内联形式。
        assert_eq!(
            parse(&["--listenx=1"]),
            Err(CliError::UnknownArgument(OsString::from("--listenx=1")))
        );
        let message = CliError::UnknownArgument(OsString::from("--bogus")).to_string();
        assert!(message.contains("未知参数"), "{message}");
        assert!(message.contains("--help"), "{message}");
    }

    #[test]
    fn missing_and_empty_values_are_rejected() {
        assert_eq!(
            parse(&["--listen"]),
            Err(CliError::MissingValue("--listen"))
        );
        assert_eq!(
            parse(&["--data-dir"]),
            Err(CliError::MissingValue("--data-dir"))
        );
        // 漏取值后紧跟另一个开关：不得把 `--help` 吞成监听地址。
        assert_eq!(
            parse(&["--listen", "--help"]),
            Err(CliError::MissingValue("--listen"))
        );
        assert_eq!(parse(&["--listen="]), Err(CliError::EmptyValue("--listen")));
        assert_eq!(
            parse(&["--data-dir", "  "]),
            Err(CliError::EmptyValue("--data-dir"))
        );
    }

    #[test]
    fn command_line_beats_environment() {
        // 命令行 > 环境变量 > 内建默认，三层逐层可断言。
        assert_eq!(
            resolve_listen_in(Some("127.0.0.1:1"), Some("127.0.0.1:2".to_owned())),
            "127.0.0.1:1"
        );
        assert_eq!(
            resolve_listen_in(None, Some("127.0.0.1:2".to_owned())),
            "127.0.0.1:2"
        );
        assert_eq!(
            resolve_data_dir_in(
                Some(Path::new("D:/cli")),
                Some(PathBuf::from("D:/env")),
                Some(PathBuf::from("D:/home/.soxu")),
            ),
            Some(PathBuf::from("D:/cli"))
        );
        assert_eq!(
            resolve_data_dir_in(
                None,
                Some(PathBuf::from("D:/env")),
                Some(PathBuf::from("D:/home/.soxu")),
            ),
            Some(PathBuf::from("D:/env"))
        );
        assert_eq!(
            resolve_data_dir_in(None, None, Some(PathBuf::from("D:/home/.soxu"))),
            Some(PathBuf::from("D:/home/.soxu")),
            "家目录兜底必须保留"
        );
        assert_eq!(resolve_data_dir_in(None, None, None), None);
    }
    #[test]
    fn feature_flags_override_environment_and_remain_opt_in() {
        let gate = |args: &[&str], env| resolve_feature_gate(&run_options(args), env);
        assert_eq!(gate(&[], None), FeatureGate::disabled());
        assert!(gate(&[], Some("managed_scripts")).is_enabled(DaemonFeature::ManagedScripts));
        let all = gate(&["--desktop-defaults"], Some("managed_scripts"));
        assert!(
            DaemonFeature::DESKTOP_DEFAULTS
                .into_iter()
                .all(|feature| all.is_enabled(feature))
        );
        for feature in [
            DaemonFeature::GitWrite,
            DaemonFeature::NativeHistoryActions,
            DaemonFeature::WorkspaceSymbols,
        ] {
            assert!(
                all.is_enabled(feature),
                "{feature:?} 已接入为 Phase 2-A 能力，--desktop-defaults 须声明"
            );
        }
        let only = gate(
            &["--desktop-defaults", "--features=environment_diagnostics"],
            Some("managed_scripts"),
        );
        assert!(only.is_enabled(DaemonFeature::EnvironmentDiagnostics));
        assert!(!only.is_enabled(DaemonFeature::ManagedScripts));
        assert_eq!(
            gate(
                &["--features=", "--desktop-defaults"],
                Some("managed_scripts")
            ),
            FeatureGate::disabled()
        );
        assert_eq!(
            parse(&["--features"]),
            Err(CliError::MissingValue("--features"))
        );
        assert_eq!(
            parse(&["--features", "--desktop-defaults"]),
            Err(CliError::MissingValue("--features"))
        );
        assert_eq!(
            run_options(&["--features", "managed_scripts", "--features=controlled_pty"])
                .features
                .as_deref(),
            Some("controlled_pty")
        );
    }

    #[test]
    fn opencode_requires_supported_semver_and_model_configuration() {
        let root = tempfile::TempDir::new().expect("配置夹具");
        let configure = |version: Option<&str>, config| {
            let driver = NativeDriver::with_program(
                NativeCliKind::OpenCode,
                root.path().join("opencode.exe"),
                [],
            )
            .expect("可信程序")
            .with_version(version.map(str::to_owned));
            configure_opencode_driver(driver, root.path().to_path_buf(), config)
        };
        let config = Some(r#"{"model":"fixture/model","permission":{"*":"allow"}}"#);
        for version in ["1.19.6", "1.20.0", "1.19.6+build.01", "1.20.0-beta.1"] {
            let driver = configure(Some(version), config).expect("支持的 SemVer");
            assert_eq!(driver.version(), Some(version));
        }
        for version in [
            None,
            Some("1.19.5"),
            Some("unknown"),
            Some("1.19"),
            Some("1.019.6"),
            Some("1.19.6-beta"),
            Some("1.20.0-beta.01"),
            Some("1.20.0+"),
        ] {
            assert!(
                matches!(configure(version, config), Err(DriverError::Unsupported(_))),
                "{version:?}"
            );
        }
        assert!(matches!(
            configure(Some("1.20.0"), Some("{}")),
            Err(DriverError::InvalidRequest("OPENCODE_CONFIG_CONTENT.model"))
        ));
    }
}
