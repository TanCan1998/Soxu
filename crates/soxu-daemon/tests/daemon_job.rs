//! 守护进程兜底 Job（`#240` P2c）与 T8 强杀验证。
//!
//! 覆盖三件事：
//! 1. **真实 `soxu-daemon` 二进制**启动后兜底 Job 已建立并把守护进程自身指派进去：
//!    日志里必须有就绪行，且不得出现 `assign_denied`（那意味着每会话 / 每 run Job 的
//!    嵌套指派同样会被拒，整棵树的容器覆盖都会失效）。
//! 2. 通过 HTTP RPC 打开**真实 PTY** 并派生一个长命后代，用 `TerminateProcess` 强杀
//!    守护进程；后代必须在有界时间内不再可观测。
//! 3. `SOXU_TREE_DAEMON_JOB=off` 时只记录稳定降级原因，不伪报任何容器证据。
//!
//! 强杀口径：`std::process::Child::kill` 在 Windows 上直接调用 `TerminateProcess`，
//! 不经过 CTRL_C / CTRL_BREAK 关停信号，也不走 `PtyShutdownReport` 的有界回收路径——
//! 这正是 T8 要覆盖的「守护进程来不及做任何清理」场景。
//!
//! 归属边界（不得夸大）：T8 证明的是「守护进程被强杀后其后代不再可观测」。该结论由
//! 守护进程兜底 Job 与每会话 Job 的句柄同时随进程消失共同保证，本用例**不**把它单独
//! 归因于兜底 Job。
//!
//! 平台边界：只有 Windows 有 Job Object，成员级收敛只在 Windows 断言；Linux/macOS 由
//! 独立用例明确「不承诺成员级收敛」，绝不把编译通过当成证据。

#[cfg(windows)]
mod windows {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use soxu_daemon::SqliteStore;
    use soxu_protocol::{ProjectSummary, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary};
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    /// 打开 / 写入 PTY 的等待上限（受控 shell 首启与 `Start-Process` 都需要时间）。
    const PTY_DEADLINE: Duration = Duration::from_secs(90);
    /// 后代收敛的等待上限。
    const DESCENDANT_DEADLINE: Duration = Duration::from_secs(30);

    // -----------------------------------------------------------------------
    // 夹具：真实守护进程 + 已登记的工作区
    // -----------------------------------------------------------------------

    /// 在临时数据目录里预置「一个项目 + 一个本地工作区」。
    ///
    /// 守护进程只接受已登记工作区上的 PTY 请求，而 RPC 没有「登记项目」的命令，因此用例
    /// 直接用库里的 `SqliteStore` 写好持久行后再启动二进制，让**真实**守护进程读到同一份库。
    fn seed_workspace(dir: &Path) -> (PathBuf, String) {
        let root = dir.join("workspace-root");
        std::fs::create_dir_all(&root).expect("建立工作区根");
        let store = SqliteStore::open(&dir.join("soxu-daemon.db")).expect("打开测试库");
        let project = ProjectSummary {
            project_id: "prj_job_test".to_owned(),
            name: "兜底 Job 夹具".to_owned(),
            display_path: "~/.soxu-job-fixture".to_owned(),
            root_path: root.to_string_lossy().into_owned(),
            is_git_repo: false,
            default_branch: None,
            aggregated_bucket: WorkspaceBucket::Done,
            workspace_count: 1,
        };
        let workspace = WorkspaceSummary {
            workspace_id: "wks_job_test".to_owned(),
            project_id: project.project_id.clone(),
            project_name: project.name.clone(),
            display_path: project.display_path.clone(),
            branch: "main".to_owned(),
            isolation: WorkspaceIsolation::Local,
            agent_id: "codex".to_owned(),
            model_id: "fixture".to_owned(),
            bucket: WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: chrono::Utc::now(),
        };
        store.upsert_project(&project).expect("写入项目");
        store.upsert_workspace(&workspace).expect("写入工作区");
        drop(store);
        (root, workspace.workspace_id)
    }

    /// 真实守护进程句柄。
    struct DaemonHandle {
        child: tokio::process::Child,
        addr: std::net::SocketAddr,
        log: Arc<Mutex<String>>,
    }

    impl DaemonHandle {
        /// 日志里是否出现过给定片段（有界等待）。
        async fn log_contains(&self, needle: &str, within: Duration) -> bool {
            let deadline = Instant::now() + within;
            loop {
                if self.log.lock().expect("日志锁").contains(needle) {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }

        /// 当前日志快照（诊断用）。
        fn log_text(&self) -> String {
            self.log.lock().expect("日志锁").clone()
        }

        /// `TerminateProcess` 强杀并回收句柄。
        async fn hard_kill(&mut self) {
            self.child.kill().await.expect("强杀守护进程");
            let _ = self.child.wait().await;
        }
    }

    /// 启动真实 `soxu-daemon` 二进制，并把标准输出/错误行合并收集进共享缓冲。
    async fn spawn_daemon(dir: &Path, extra_env: &[(&str, &str)]) -> DaemonHandle {
        // 先占一个空闲端口再释放：守护进程只接受来自已知端口的真实 TCP 连接。
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("预留端口");
        let addr = listener.local_addr().expect("读取端口");
        drop(listener);

        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_soxu-daemon"));
        command
            .env("SOXU_DATA_DIR", dir)
            .env("SOXU_LISTEN", format!("127.0.0.1:{}", addr.port()))
            .env("SOXU_DAEMON_FEATURES", "controlled_pty")
            .env("SOXU_EVENT_RETENTION", "off")
            .env("SOXU_SCHEDULE_TICK", "off")
            // 日志级别必须显式固定：宿主环境可能已设 `RUST_LOG=warn`，否则就绪/降级行不会出现。
            .env("RUST_LOG", "info")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        for stem in [
            "CODEX", "PI", "CLAUDE", "QWEN", "COPILOT", "OPENCODE", "AGY",
        ] {
            for suffix in ["EXE", "NODE", "ENTRY", "NODE_EXE"] {
                command.env_remove(format!("SOXU_{stem}_{suffix}"));
            }
        }
        for name in ["PATH", "HOME", "USERPROFILE", "XDG_CONFIG_HOME"] {
            command.env(name, dir);
        }
        command.env_remove("MAGPIE_ADDR");
        for (key, value) in extra_env {
            command.env(key, value);
        }
        let mut child = command.spawn().expect("启动 soxu-daemon 二进制");
        // 标准错误也收进同一缓冲：启动失败（端口占用、参数非法、panic）不得被静默吞掉，
        // 否则 `wait_ready` 只能报「还在启动」而看不到真正原因。
        let stdout = child.stdout.take().expect("守护进程标准输出");
        let stderr = child.stderr.take().expect("守护进程标准错误");
        let log = Arc::new(Mutex::new(String::new()));
        for stream in [
            Box::new(stdout) as Box<dyn tokio::io::AsyncRead + Unpin + Send>,
            Box::new(stderr) as Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        ] {
            let sink = Arc::clone(&log);
            tokio::spawn(async move {
                use tokio::io::AsyncBufReadExt as _;
                let mut lines = tokio::io::BufReader::new(stream).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let mut guard = sink.lock().expect("日志锁");
                    guard.push_str(&line);
                    guard.push('\n');
                }
            });
        }
        DaemonHandle { child, addr, log }
    }

    /// 有界等待守护进程开始接受 TCP 连接；守护进程提前退出时立即失败并输出双向日志。
    async fn wait_ready(daemon: &mut DaemonHandle) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            // 启动失败（端口被占、参数非法、panic）不得被静默当成「还在启动」：
            // 子进程的标准输出与标准错误都已汇入同一缓冲，直接原样回报。
            if let Ok(Some(status)) = daemon.child.try_wait() {
                panic!(
                    "守护进程在监听前已退出（{status}）：\n{}",
                    daemon.log_text()
                );
            }
            if TcpStream::connect(daemon.addr).await.is_ok() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "守护进程未在 60s 内监听：\n{}",
                daemon.log_text()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// 一次 HTTP RPC：`/api/rpc` 在回环地址上不要求 Bearer 令牌。
    async fn rpc(addr: std::net::SocketAddr, request_id: &str, body: &str) -> serde_json::Value {
        let mut stream = TcpStream::connect(addr).await.expect("连接守护进程");
        let payload = format!("{{\"request_id\":\"{request_id}\",\"command\":{body}}}");
        let request = format!(
            "POST /api/rpc HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        );
        stream
            .write_all(request.as_bytes())
            .await
            .expect("写入 RPC 请求");
        let mut response = Vec::new();
        stream
            .read_to_end(&mut response)
            .await
            .expect("读取 RPC 响应");
        let text = String::from_utf8(response).expect("RPC 响应必须是 UTF-8");
        let (_, body) = text
            .split_once("\r\n\r\n")
            .expect("HTTP 响应必须包含头部与正文分隔");
        serde_json::from_str(body).expect("RPC 响应必须是 JSON")
    }

    /// 读取守护进程已持久化的近期事件（诊断用：能直接看到 PTY 输出）。
    async fn daemon_events(addr: std::net::SocketAddr) -> String {
        let mut stream = match TcpStream::connect(addr).await {
            Ok(stream) => stream,
            Err(error) => return format!("<事件不可读：{error}>"),
        };
        let request = format!(
            "GET /api/events?after_seq=0&limit=500 HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
        );
        if stream.write_all(request.as_bytes()).await.is_err() {
            return "<事件请求写入失败>".to_owned();
        }
        let mut response = Vec::new();
        let _ = stream.read_to_end(&mut response).await;
        String::from_utf8_lossy(&response).into_owned()
    }

    // -----------------------------------------------------------------------
    // T8：强杀与降级
    // -----------------------------------------------------------------------

    /// T8：真实守护进程 + 真实 PTY，`TerminateProcess` 强杀后后代不再可观测。
    #[tokio::test]
    async fn hard_killed_daemon_leaves_no_observable_pty_descendant() {
        let dir = TempDir::new().expect("临时数据目录");
        let (root, workspace_id) = seed_workspace(dir.path());
        let mut daemon = spawn_daemon(dir.path(), &[]).await;
        wait_ready(&mut daemon).await;
        // ① 兜底 Job 必须真的建立并指派成功：嵌套指派被拒会让每会话 Job 一并失效。
        assert!(
            daemon
                .log_contains("守护进程兜底 Job 已就绪", Duration::from_secs(20))
                .await,
            "兜底 Job 必须建立并指派：\n{}",
            daemon.log_text()
        );
        assert!(
            !daemon.log_text().contains("assign_denied"),
            "嵌套指派被拒会让每会话 Job 失效：\n{}",
            daemon.log_text()
        );

        // ② 真实 PTY：打开会话后往里写一条命令，派生一个长命后代。
        let opened = rpc(
            daemon.addr,
            "open",
            &format!(
                "{{\"method\":\"open_pty\",\"params\":{{\"workspace_id\":\"{workspace_id}\",\"size\":{{\"columns\":100,\"rows\":30}},\"workdir\":{{\"kind\":\"workspace_root\"}}}}}}"
            ),
        )
        .await;
        assert_eq!(opened["ok"], true, "打开 PTY 失败：{opened}");
        let pty_id = opened["result"]["data"]["data"]["session"]["pty_id"]
            .as_str()
            .expect("PTY 会话标识")
            .to_owned();

        let pid_file = root.join("descendant.pid");
        let system32 = std::env::var("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32"))
            .expect("Windows 必须有 SystemRoot");
        let ping = system32.join("ping.exe");
        assert!(ping.is_file(), "受控 shell 需要系统 ping.exe");
        // 受控 PTY 环境已 `env_clear`（只保留 SystemRoot/WINDIR），因此必须用绝对路径。
        // 不把「控制台关闭连带终止」当成收敛证据：本用例只用后代可观测性作判据。
        let script = format!(
            "$p = Start-Process -FilePath '{ping}' -ArgumentList '-n','600','127.0.0.1' -PassThru -WindowStyle Hidden; Set-Content -LiteralPath '{pid_file}' -Value $p.Id",
            ping = ping.display(),
            pid_file = pid_file.display()
        );
        // #323：ConPTY 把光标位置报告（`ESC[6n`）交给宿主终端回答，**daemon 输出泵
        // 现在自己应答**。历史上这里要客户端先回一次 `ESC[1;1R`；修复后再回就变成
        // 脏输入（PSReadLine 会吞掉后续命令的首字符），因此本用例只等提示符自动出现。
        let prompt_deadline = Instant::now() + PTY_DEADLINE;
        loop {
            let events = daemon_events(daemon.addr).await;
            if events.contains("pty_activity") && events.contains("PS ") {
                break;
            }
            assert!(
                Instant::now() < prompt_deadline,
                "控制台提示符未在 {}s 内自动到达：output pump 必须自己应答 `ESC[6n`；\n守护进程日志：\n{}\n近期事件：\n{}",
                PTY_DEADLINE.as_secs(),
                daemon.log_text(),
                events
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let written = rpc(
            daemon.addr,
            "write",
            &format!(
                "{{\"method\":\"write_pty\",\"params\":{{\"pty_id\":\"{pty_id}\",\"data\":{}}}}}",
                serde_json::to_string(&format!("{script}\r")).expect("输入负载")
            ),
        )
        .await;
        assert_eq!(written["ok"], true, "写入 PTY 失败：{written}");

        // ③ 后代必须在强杀前确实存活，且身份可核对（`start_time != 0`）。
        let identity = wait_for_descendant(&daemon, &pid_file).await;
        assert!(
            identity.verified(),
            "后代的出生时间必须可核对，否则无法作成员级判据"
        );

        // ④ `TerminateProcess`：守护进程来不及做任何清理。
        daemon.hard_kill().await;

        // ⑤ 有界等待后代身份不再可观测。
        assert!(
            wait_until_unobservable(identity).await,
            "守护进程被强杀后后代必须不再可观测：pid={} start_time={}",
            identity.pid,
            identity.start_time
        );
    }

    /// `SOXU_TREE_DAEMON_JOB=off`：只如实降级，不伪报容器证据。
    #[tokio::test]
    async fn daemon_job_off_reports_stable_reason_and_claims_nothing() {
        let dir = TempDir::new().expect("临时数据目录");
        let (_root, workspace_id) = seed_workspace(dir.path());
        let mut daemon = spawn_daemon(dir.path(), &[("SOXU_TREE_DAEMON_JOB", "off")]).await;
        wait_ready(&mut daemon).await;
        assert!(
            daemon
                .log_contains("job_disabled", Duration::from_secs(20))
                .await,
            "关闭开关必须留下稳定降级原因：\n{}",
            daemon.log_text()
        );
        assert!(
            !daemon.log_text().contains("守护进程兜底 Job 已就绪"),
            "关闭开关后不得声称容器已就绪：\n{}",
            daemon.log_text()
        );
        // 关闭兜底 Job 不影响守护进程可用性：PTY 仍必须能打开。
        let opened = rpc(
            daemon.addr,
            "open",
            &format!(
                "{{\"method\":\"open_pty\",\"params\":{{\"workspace_id\":\"{workspace_id}\",\"size\":{{\"columns\":100,\"rows\":30}},\"workdir\":{{\"kind\":\"workspace_root\"}}}}}}"
            ),
        )
        .await;
        assert_eq!(opened["ok"], true, "关闭兜底 Job 不得阻断 PTY：{opened}");
        daemon.hard_kill().await;
        // 本用例**不**断言后代收敛：兜底 Job 已关闭，收敛只能由每会话 Job 等其他容器保证，
        // 把「观察到消失」写成兜底 Job 的证据就是伪报。
    }

    // -----------------------------------------------------------------------
    // 成员级判据（真实进程表快照）
    // -----------------------------------------------------------------------

    /// 等待夹具写出后代 PID，并返回其可核对的成员身份。
    async fn wait_for_descendant(
        daemon: &DaemonHandle,
        pid_file: &Path,
    ) -> soxu_core::ProcessIdentity {
        let deadline = Instant::now() + PTY_DEADLINE;
        loop {
            if let Ok(text) = std::fs::read_to_string(pid_file)
                && let Ok(pid) = text.trim().parse::<u32>()
                && let Some(identity) = identity_of(pid)
            {
                return identity;
            }
            if Instant::now() >= deadline {
                let events = daemon_events(daemon.addr).await;
                let tail = events.chars().rev().take(4000).collect::<String>();
                panic!(
                    "后代未在 {}s 内派生：{}\n守护进程日志：\n{}\n近期事件（尾部）：\n{}",
                    PTY_DEADLINE.as_secs(),
                    pid_file.display(),
                    daemon.log_text(),
                    tail.chars().rev().collect::<String>()
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// 从真实进程表快照里取 `pid` 的成员身份；进程不可观测时返回 `None`。
    fn identity_of(pid: u32) -> Option<soxu_core::ProcessIdentity> {
        soxu_core::ProcessSnapshot::capture().ok()?.identity(pid)
    }

    /// 有界等待给定身份不再可观测（`alive` 与 `unverified` 都为空）。
    async fn wait_until_unobservable(identity: soxu_core::ProcessIdentity) -> bool {
        let deadline = Instant::now() + DESCENDANT_DEADLINE;
        loop {
            if let Ok(snapshot) = soxu_core::ProcessSnapshot::capture() {
                let check = snapshot.check(&[identity]);
                if check.alive.is_empty() && check.unverified.is_empty() {
                    return true;
                }
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// Linux/macOS 没有 Job Object：本任务**不承诺**成员级收敛。
///
/// 该用例存在的意义是把「不承诺」写成可执行断言，避免后续把「编译通过」或
/// 「进程恰好退出」当成成员级证据。
#[cfg(not(windows))]
#[test]
fn daemon_job_member_level_convergence_is_not_promised_on_this_platform() {
    use soxu_core::process_job::{
        TREE_DAEMON_JOB_ENV, daemon_job_enabled_value, daemon_job_supported,
    };
    assert!(
        !daemon_job_supported(),
        "非 Windows 平台不得声称具备内核级兜底容器"
    );
    // 开关本身跨平台可解析，但在没有容器的平台上不产生任何容器证据。
    assert!(daemon_job_enabled_value(None));
    assert!(!daemon_job_enabled_value(Some("off")));
    assert_eq!(TREE_DAEMON_JOB_ENV, "SOXU_TREE_DAEMON_JOB");
}
