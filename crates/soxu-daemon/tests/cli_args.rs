//! `soxu-daemon` 命令行契约（#329）端到端回归。
//!
//! 事故背景：`--help` 被静默忽略后按默认地址启动，占用了用户生产端口 `127.0.0.1:7698`。
//! 因此本文件的每条用例都必须守同一组安全边界：
//!
//! - 被测二进制**永远**显式拿到 `SOXU_LISTEN`（需要时再加 `--listen`），绝不回落到内建
//!   默认 `7698`，也绝不连接本机用户的守护进程；
//! - 「没有监听」这类断言只探测**用例自己选的临时端口**，不碰 `7698`；
//! - 数据目录一律用 `TempDir`，进程退出后才回收目录。
//!
//! 判据口径：「打印用法后正常退出」本身即证明未进入服务循环——真正在服务的进程会阻塞在
//! `axum::serve`。用例在此之上再加一条直接判据：进程存活期间反复探测端口，任何一次连通
//! 都立刻失败。

use std::ffi::{OsStr, OsString};
use std::net::SocketAddr;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

/// 与 `crates/soxu-daemon/src/main.rs` 的 `LISTEN_REPORT_PREFIX` 保持一致：这是
/// 「实际绑定地址」的唯一 stdout 契约，脚本与桌面端都按它解析。
const LISTEN_REPORT_PREFIX: &str = "soxu-daemon listening on ";
/// 服务真正开始监听的上限（首次启动要建库、探测本机原生 CLI，故给足时间）。
const STARTUP_DEADLINE: Duration = Duration::from_secs(90);
/// 应当「打印后立即退出」的命令（`--help` / `--version` / 用法错误）的退出上限。
const EXIT_DEADLINE: Duration = Duration::from_secs(30);

// 在本测试组内独占「选临时端口、释放预留、派生守护进程」的时间窗。
static CLI_TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

/// 取一个当前空闲的回环端口（先占后放）。
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("预留空闲端口");
    listener.local_addr().expect("读取预留端口").port()
}

fn peer(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

fn arguments(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

/// 被测守护进程句柄：标准输出与标准错误都按行汇入共享缓冲，便于在失败时原样回报。
struct Spawned {
    child: Child,
    stdout: CapturedOutput,
    stderr: CapturedOutput,
}

impl Spawned {
    fn stdout_text(&self) -> String {
        self.stdout.text.lock().expect("标准输出锁").clone()
    }

    fn stderr_text(&self) -> String {
        self.stderr.text.lock().expect("标准错误锁").clone()
    }

    async fn finish_output(&mut self) {
        let (stdout, stderr) = tokio::time::timeout(EXIT_DEADLINE, async {
            tokio::join!(&mut self.stdout.task, &mut self.stderr.task)
        })
        .await
        .expect("退出后等待标准输出和标准错误读到 EOF 超时");
        stdout.expect("标准输出采集任务异常").expect("读取标准输出");
        stderr.expect("标准错误采集任务异常").expect("读取标准错误");
    }

    /// 有界等待「实际监听地址」行并解析出地址。
    async fn wait_listen_report(&mut self) -> SocketAddr {
        let deadline = Instant::now() + STARTUP_DEADLINE;
        loop {
            if let Some(addr) = parse_listen_report(&self.stdout_text()) {
                return addr;
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                panic!(
                    "守护进程在报告监听地址前退出（{status}）：\n[stdout]\n{}\n[stderr]\n{}",
                    self.stdout_text(),
                    self.stderr_text()
                );
            }
            assert!(
                Instant::now() < deadline,
                "守护进程未在 {}s 内报告监听地址：\n[stdout]\n{}\n[stderr]\n{}",
                STARTUP_DEADLINE.as_secs(),
                self.stdout_text(),
                self.stderr_text()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// 实际地址在绑定时就报告，数据目录锁会在下一阶段创建。
    async fn wait_data_lock(&mut self, data_dir: &Path) {
        let lock_path = data_dir.join("daemon.lock");
        let deadline = Instant::now() + STARTUP_DEADLINE;
        loop {
            assert!(
                self.child.try_wait().expect("查询子进程状态").is_none(),
                "守护进程在数据目录就绪前已退出：\n[stdout]\n{}\n[stderr]\n{}",
                self.stdout_text(),
                self.stderr_text()
            );
            if lock_path.is_file() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "守护进程未在 {}s 内创建数据目录锁：{lock_path:?}\n[stdout]\n{}\n[stderr]\n{}",
                STARTUP_DEADLINE.as_secs(),
                self.stdout_text(),
                self.stderr_text()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// 有界等待退出，并在存活期间持续探测 `probe` 端口：
    /// 任何一次连通都说明它又「静默监听」了，这是本任务要消灭的行为。
    async fn wait_exit_without_listening(&mut self, probe: u16) -> ExitStatus {
        let deadline = Instant::now() + EXIT_DEADLINE;
        loop {
            if let Some(status) = self.child.try_wait().expect("查询子进程状态") {
                // 回收子进程只证明退出，异步读取任务仍可能在转发管道中的字节。
                self.finish_output().await;
                return status;
            }
            assert!(
                TcpStream::connect(peer(probe)).await.is_err(),
                "进程仍在运行且已在 {probe} 上监听（不允许多余的绑定）：\n[stdout]\n{}\n[stderr]\n{}",
                self.stdout_text(),
                self.stderr_text()
            );
            assert!(
                Instant::now() < deadline,
                "进程未在 {}s 内退出（说明它进入了服务循环，而不是打印后退出）：\n[stdout]\n{}\n[stderr]\n{}",
                EXIT_DEADLINE.as_secs(),
                self.stdout_text(),
                self.stderr_text()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// 强杀并回收（用例结束时不发关停信号，避免依赖信号处理的时序）。
    async fn shutdown(&mut self) {
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
        self.finish_output().await;
    }
}

/// 启动真实 `soxu-daemon` 二进制。
///
/// `listen_env` 与 `env_data_dir` 一定会写进子进程环境：这样即使被测版本忽略参数，
/// 也只会落到**用例自己的**临时端口与临时目录，不会碰用户的 7698。
fn spawn<S>(args: &[S], listen_env: u16, env_data_dir: &Path) -> Spawned
where
    S: AsRef<OsStr>,
{
    spawn_with_features(args, listen_env, env_data_dir, "")
}

fn spawn_with_features<S>(
    args: &[S],
    listen_env: u16,
    env_data_dir: &Path,
    features: &str,
) -> Spawned
where
    S: AsRef<OsStr>,
{
    let mut command = Command::new(env!("CARGO_BIN_EXE_soxu-daemon"));
    command
        .args(args)
        .env("SOXU_LISTEN", format!("127.0.0.1:{listen_env}"))
        .env("SOXU_DATA_DIR", env_data_dir)
        // 显式打开兜底 Job（即生产默认）：它带 `KILL_ON_JOB_CLOSE`，历史上任何启动失败都会
        // 因句柄在 `main` 返回时被 drop 而变成「静默退出 0」，所以默认路径必须被用例覆盖。
        .env("SOXU_TREE_DAEMON_JOB", "on")
        // 关掉与本任务无关的周期任务，减少无关日志噪音。
        .env("SOXU_DAEMON_FEATURES", features)
        .env("SOXU_EVENT_RETENTION", "off")
        .env("SOXU_SCHEDULE_TICK", "off")
        .env("RUST_LOG", "info")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for stem in [
        "CODEX", "PI", "CLAUDE", "QWEN", "COPILOT", "OPENCODE", "AGY",
    ] {
        for suffix in ["EXE", "NODE", "ENTRY", "NODE_EXE"] {
            command.env_remove(format!("SOXU_{stem}_{suffix}"));
        }
    }
    for name in ["PATH", "HOME", "USERPROFILE", "XDG_CONFIG_HOME"] {
        command.env(name, env_data_dir);
    }
    command.env_remove("MAGPIE_ADDR");
    let mut child = command.spawn().expect("启动 soxu-daemon 二进制");
    let stdout = collect(child.stdout.take().expect("守护进程标准输出"));
    let stderr = collect(child.stderr.take().expect("守护进程标准错误"));
    Spawned {
        child,
        stdout,
        stderr,
    }
}

struct CapturedOutput {
    text: Arc<Mutex<String>>,
    task: JoinHandle<std::io::Result<()>>,
}

/// 把一条流按行汇入共享缓冲：运行时可读取当前输出，退出后等待任务读完。
fn collect<R>(stream: R) -> CapturedOutput
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let text = Arc::new(Mutex::new(String::new()));
    let writer = Arc::clone(&text);
    let task = tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Some(line) = lines.next_line().await? {
            let mut guard = writer.lock().expect("输出采集锁");
            guard.push_str(&line);
            guard.push('\n');
        }
        Ok(())
    });
    CapturedOutput { text, task }
}

/// 从 stdout 里解析 `soxu-daemon listening on http://<地址>` 行。
fn parse_listen_report(stdout: &str) -> Option<SocketAddr> {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(LISTEN_REPORT_PREFIX))
        .and_then(|rest| rest.trim().strip_prefix("http://"))
        .and_then(|addr| addr.trim().parse().ok())
}

fn entry_count(dir: &Path) -> usize {
    std::fs::read_dir(dir).expect("读取目录").count()
}

// ---------------------------------------------------------------------------
// 验收 1：`--help` 打印用法、退出 0、不绑定任何端口
// ---------------------------------------------------------------------------

#[tokio::test]
async fn help_prints_usage_exits_zero_and_never_listens() {
    let _guard = CLI_TESTS.lock().await;
    let data_dir = TempDir::new().expect("临时数据目录");
    let probe = free_port();
    let mut daemon = spawn(&arguments(&["--help"]), probe, data_dir.path());

    // 存活期间逐轮探测：缺陷版本会真的监听 `SOXU_LISTEN`（也就是 probe）。
    let status = daemon.wait_exit_without_listening(probe).await;
    assert_eq!(status.code(), Some(0), "`--help` 必须以 0 退出：{status}");

    let stdout = daemon.stdout_text();
    for expected in [
        "用法",
        "--listen",
        "--data-dir",
        "--help",
        "--version",
        "取值优先级",
        "SOXU_LISTEN",
        "SOXU_DATA_DIR",
        "[--desktop-defaults] [--features <csv>]",
        LISTEN_REPORT_PREFIX.trim_end(),
    ] {
        assert!(
            stdout.contains(expected),
            "`--help` 必须包含 {expected}：\n{stdout}"
        );
    }
    // 用法文本会以示例形式引用报告格式，因此不能只查字串包含：必须没有任何一行真正构成
    // 「实际监听地址」报告（前缀位于行首且接可解析 URL）。
    assert!(
        parse_listen_report(&stdout).is_none(),
        "`--help` 不得报告监听地址：\n{stdout}"
    );
    // 退出后端口仍然空闲：证明打印帮助没有顺带绑过一次。
    assert!(
        TcpStream::connect(peer(probe)).await.is_err(),
        "`--help` 之后 {probe} 仍不应有监听"
    );
}

// ---------------------------------------------------------------------------
// 验收 2：未知参数 → 提示用法并非零退出，绝不静默启动
// ---------------------------------------------------------------------------

#[tokio::test]
async fn unknown_argument_prints_usage_and_exits_nonzero() {
    let _guard = CLI_TESTS.lock().await;
    let data_dir = TempDir::new().expect("临时数据目录");
    let probe = free_port();
    let mut daemon = spawn(&arguments(&["--bogus"]), probe, data_dir.path());

    let status = daemon.wait_exit_without_listening(probe).await;
    assert!(!status.success(), "未知参数必须非零退出：{status}");
    assert_eq!(status.code(), Some(2), "用法错误用退出码 2：{status}");

    let stderr = daemon.stderr_text();
    for expected in ["未知参数", "--bogus", "用法", "建议处理"] {
        assert!(
            stderr.contains(expected),
            "stderr 必须包含 {expected}：\n{stderr}"
        );
    }
    assert!(
        parse_listen_report(&daemon.stdout_text()).is_none(),
        "用法错误不得进入启动流程：\n{}",
        daemon.stdout_text()
    );
}

// ---------------------------------------------------------------------------
// 验收 3：`--listen 127.0.0.1:0` 随机端口 + 打印实际地址 + `--data-dir` 生效
// ---------------------------------------------------------------------------

#[tokio::test]
async fn random_port_reports_actual_address_and_cli_data_dir_wins() {
    let _guard = CLI_TESTS.lock().await;
    let cli_data_dir = TempDir::new().expect("命令行临时数据目录");
    let env_data_dir = TempDir::new().expect("环境变量临时数据目录");
    // 保留环境变量端口，防止 `--listen ...:0` 又从系统分配到同一个端口。
    let env_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("预留环境变量端口");
    let env_port = env_listener.local_addr().expect("读取环境变量端口").port();
    let mut cli_args = arguments(&["--listen", "127.0.0.1:0", "--data-dir"]);
    cli_args.push(cli_data_dir.path().as_os_str().to_owned());

    let mut daemon = spawn(&cli_args, env_port, env_data_dir.path());
    let addr = daemon.wait_listen_report().await;

    assert_ne!(addr.port(), 0, "必须报告系统分配的真实端口：{addr}");
    assert_ne!(
        addr.port(),
        env_port,
        "`--listen` 必须压过 `SOXU_LISTEN`：报告地址 {addr}，环境端口 {env_port}"
    );
    assert!(
        TcpStream::connect(addr).await.is_ok(),
        "报告的实际地址必须可连接：{addr}"
    );
    daemon.wait_data_lock(cli_data_dir.path()).await;
    assert_eq!(
        entry_count(env_data_dir.path()),
        0,
        "命令行给了 `--data-dir` 时不得再使用 `SOXU_DATA_DIR`"
    );

    daemon.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收 4：端口被占用 → 可执行提示
// ---------------------------------------------------------------------------

#[tokio::test]
async fn occupied_port_reports_actionable_error() {
    let _guard = CLI_TESTS.lock().await;
    let data_dir = TempDir::new().expect("临时数据目录");
    // 用例自己占住一个临时端口（与用户 7698 无关），再让守护进程去抢它。
    let squatter = std::net::TcpListener::bind("127.0.0.1:0").expect("占位端口");
    let taken = squatter.local_addr().expect("读取占位端口");

    let mut cli_args = arguments(&["--listen"]);
    cli_args.push(OsString::from(taken.to_string()));
    cli_args.push(OsString::from("--data-dir"));
    cli_args.push(data_dir.path().as_os_str().to_owned());
    let env_port = free_port();
    let mut daemon = spawn(&cli_args, env_port, data_dir.path());

    let status = daemon.wait_exit_without_listening(env_port).await;
    assert!(
        !status.success(),
        "端口被占用时必须启动失败，而不是换端口硬启：{status}"
    );
    // 回归 #329 的次生缺陷：兜底 Job 句柄曾在 `main` 提前返回时被 drop，内核先杀进程，
    // 错误根本到不了 stderr（实测退出码 0）。因此这里同时锁死「退出码非 0」。
    assert_eq!(
        status.code(),
        Some(1),
        "启动失败必须是可见的非零退出：{status}"
    );
    let stderr = daemon.stderr_text();
    for expected in [
        "已被占用",
        "影响范围",
        "建议处理",
        "--listen",
        taken.to_string().as_str(),
    ] {
        assert!(
            stderr.contains(expected),
            "端口冲突提示必须包含 {expected}：\n{stderr}"
        );
    }
    assert!(
        parse_listen_report(&daemon.stdout_text()).is_none(),
        "绑定失败不得报告监听地址：\n{}",
        daemon.stdout_text()
    );
}

// ---------------------------------------------------------------------------
// 验收 5：不传参 + 仅环境变量 = 旧行为（`SOXU_LISTEN` / `SOXU_DATA_DIR` 回归）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn environment_variables_still_configure_listen_and_data_dir() {
    let _guard = CLI_TESTS.lock().await;
    let data_dir = TempDir::new().expect("临时数据目录");
    let port = free_port();
    let mut daemon = spawn::<OsString>(&[], port, data_dir.path());

    let addr = daemon.wait_listen_report().await;
    assert_eq!(
        addr.port(),
        port,
        "无参数时必须沿用 `SOXU_LISTEN`（旧行为回归）：{addr}"
    );
    daemon.wait_data_lock(data_dir.path()).await;
    assert!(
        TcpStream::connect(addr).await.is_ok(),
        "必须真的在监听：{addr}"
    );

    daemon.shutdown().await;
}

// ---------------------------------------------------------------------------
// 验收 6：`--version` 单行版本、退出 0、不绑定端口
// ---------------------------------------------------------------------------

#[tokio::test]
async fn version_prints_single_line_and_exits_zero() {
    let _guard = CLI_TESTS.lock().await;
    let data_dir = TempDir::new().expect("临时数据目录");
    let probe = free_port();
    let mut daemon = spawn(&arguments(&["--version"]), probe, data_dir.path());

    let status = daemon.wait_exit_without_listening(probe).await;
    assert_eq!(
        status.code(),
        Some(0),
        "`--version` 必须以 0 退出：{status}"
    );

    let stdout = daemon.stdout_text();
    let first = stdout.lines().next().expect("必须有版本行");
    assert_eq!(
        first,
        format!("soxu-daemon {}", env!("CARGO_PKG_VERSION")),
        "版本行必须是单行可解析形式：\n{stdout}"
    );
    assert_eq!(
        stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count(),
        1,
        "`--version` 只输出一行：\n{stdout}"
    );
    assert!(
        parse_listen_report(&stdout).is_none(),
        "`--version` 不得进入启动流程"
    );
}

#[tokio::test]
async fn desktop_and_csv_feature_flags_reach_real_handshake() {
    use futures_util::{SinkExt, StreamExt};
    use soxu_protocol::{
        ClientHello, ClientKind, DaemonFeature, DaemonFeatureSet, PROTOCOL_VERSION, ServerHello,
    };
    let _guard = CLI_TESTS.lock().await;
    for (args, env, expected) in [
        (vec![], "", vec![]),
        (vec![], "controlled_pty", vec![DaemonFeature::ControlledPty]),
        (vec!["--desktop-defaults"], "controlled_pty", {
            let mut features = DaemonFeature::DESKTOP_DEFAULTS.to_vec();
            features.extend([
                DaemonFeature::GitWrite,
                DaemonFeature::NativeHistoryActions,
                DaemonFeature::WorkspaceSymbols,
            ]);
            features
        }),
        (
            vec![
                "--desktop-defaults",
                "--features",
                "environment_diagnostics",
            ],
            "controlled_pty",
            vec![DaemonFeature::EnvironmentDiagnostics],
        ),
        (
            vec!["--features=", "--desktop-defaults"],
            "controlled_pty",
            vec![],
        ),
    ] {
        let dir = TempDir::new().expect("隔离数据目录");
        let mut launch = vec!["--listen", "127.0.0.1:0"];
        launch.extend(args);
        let mut daemon = spawn_with_features(&launch, free_port(), dir.path(), env);
        let addr = daemon.wait_listen_report().await;
        let mut ws = tokio::time::timeout(STARTUP_DEADLINE, async {
            loop {
                if let Ok((ws, _)) =
                    tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await
                {
                    break ws;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("服务启动并接收握手");
        let hello = ClientHello {
            client_kind: ClientKind::MobilePwa,
            client_version: "fixture".into(),
            protocol_version: PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        };
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            serde_json::to_string(&hello).expect("编码握手").into(),
        ))
        .await
        .expect("发送握手");
        let response = tokio::time::timeout(STARTUP_DEADLINE, ws.next())
            .await
            .expect("握手有界")
            .expect("握手帧")
            .expect("握手响应");
        let hello: ServerHello =
            serde_json::from_str(response.to_text().expect("文本帧")).expect("解析握手");
        drop(ws);
        daemon.shutdown().await;
        assert_eq!(
            hello.capabilities,
            Some(DaemonFeatureSet::from_features(expected))
        );
    }
}
