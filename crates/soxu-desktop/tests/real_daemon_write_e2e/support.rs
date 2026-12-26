//! G3-A 真实守护进程写链路端到端测试的共用夹具。
//!
//! 边界：全部夹具只创建临时目录 / 回环端口 / 真实子进程；不修改进程级环境变量，
//! 不触碰用户真实应用数据目录，不依赖第三方 CLI（受管脚本子进程使用当前测试二进制）。

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use soxu_daemon::store::RetentionConfig;
use soxu_daemon::{DaemonState, FeatureGate, build_router};
use soxu_desktop::daemon::{
    ConnectionState, DaemonConnection, DaemonEndpoint, DaemonProjection, DaemonStatus,
    DaemonUpdate, RequestError, RequestOutcome, RetryPolicy,
};
use soxu_desktop::ui::session_runtime::SessionRuntime;
use soxu_protocol::{
    ClosePtyRequest, DaemonEvent, DaemonFeature, EventEnvelope, InspectScriptRequest,
    PtyCloseReason, PtySessionId, RpcCommand, RpcRequest, RpcResponse, RpcResultData,
    ScriptCommandResult, ScriptRunState, ScriptUserArguments, StateSnapshot, StopScriptRequest,
};
use tempfile::TempDir;
use tokio::sync::mpsc;
use tokio::sync::oneshot;

/// 全部测试的硬预算：任何等待都不得无限挂起。
pub const TEST_BUDGET: Duration = Duration::from_secs(20);
/// 桌面连接单请求等待上限（测试注入短预算）。
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// 短脚本输出标记 token（脚本同时打印并写入工作区临时标记文件）。
pub const SCRIPT_TOKEN: &str = "SOXUG3SCRIPTOK";
/// PTY 回显校验 token。
pub const PTY_TOKEN: &str = "SOXUG3PTYOK";
/// 受管脚本短脚本 helper 名（测试二进制内的 ignored 用例）。
pub const SHORT_SCRIPT_HELPER: &str = "g3a_stub_short_script";
/// 受管脚本长脚本 helper 名（循环运行直到 StopScript）。
pub const LONG_SCRIPT_HELPER: &str = "g3a_stub_long_script";
/// 短脚本在 workspace 根写出的临时标记文件名。
pub const SCRIPT_MARKER_FILE: &str = "g3a-script-output.txt";

/// 取 `Option`/`Result` 并在缺失时显式 panic（遵守零裸 unwrap/expect 约定）。
pub fn must_some<T>(value: Option<T>, context: &str) -> T {
    match value {
        Some(value) => value,
        None => panic!("missing value: {context}"),
    }
}

pub fn must_ok<T, E: std::fmt::Display>(value: Result<T, E>, context: &str) -> T {
    match value {
        Ok(value) => value,
        Err(error) => panic!("{context}: {error}"),
    }
}

// ---------------------------------------------------------------------------
// 真实 DaemonState + Axum 服务
// ---------------------------------------------------------------------------

/// 进程内真实守护进程夹具：独立线程 + 独立 tokio 运行时 + 临时数据目录（WAL SQLite）。
pub struct TestDaemon {
    addr: std::net::SocketAddr,
    state: Option<Arc<DaemonState>>,
    data_dir: Option<TempDir>,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    direct_seq: AtomicU64,
}

impl TestDaemon {
    /// 以给定能力位启动真实守护进程；留存显式关闭，避免依赖进程级环境变量。
    pub fn start(features: Vec<DaemonFeature>) -> Self {
        let data = must_ok(TempDir::new(), "create daemon data dir");
        let data_path = data.path().to_path_buf();
        let (ready_tx, ready_rx) =
            std::sync::mpsc::channel::<Result<(std::net::SocketAddr, Arc<DaemonState>), String>>();
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let thread = must_ok(
            std::thread::Builder::new()
                .name("soxu-g3a-test-daemon".to_owned())
                .spawn(move || {
                    let runtime = match tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                    {
                        Ok(runtime) => runtime,
                        Err(error) => {
                            let _ = ready_tx.send(Err(format!("build runtime failed: {error}")));
                            return;
                        }
                    };
                    runtime.block_on(async move {
                        let mut shutdown_rx = shutdown_rx;
                        let listener =
                            match tokio::net::TcpListener::bind(("127.0.0.1", 0u16)).await {
                                Ok(listener) => listener,
                                Err(error) => {
                                    let _ = ready_tx
                                        .send(Err(format!("bind loopback listener: {error}")));
                                    return;
                                }
                            };
                        let addr = match listener.local_addr() {
                            Ok(addr) => addr,
                            Err(error) => {
                                let _ = ready_tx.send(Err(format!("read local addr: {error}")));
                                return;
                            }
                        };
                        let retention = RetentionConfig {
                            enabled: false,
                            ..RetentionConfig::default()
                        };
                        let state = match DaemonState::open_with_retention(
                            Some(&data_path),
                            &format!("http://{addr}"),
                            false,
                            retention,
                        ) {
                            Ok(state) => state,
                            Err(error) => {
                                let _ = ready_tx.send(Err(format!("open daemon state: {error:#}")));
                                return;
                            }
                        };
                        let state =
                            match state.with_feature_gate(FeatureGate::from_features(features)) {
                                Ok(state) => state,
                                Err(error) => {
                                    let _ = ready_tx
                                        .send(Err(format!("configure feature gate: {error:#}")));
                                    return;
                                }
                            };
                        let state = Arc::new(state);
                        let router = build_router(Arc::clone(&state));
                        if ready_tx.send(Ok((addr, state))).is_err() {
                            return;
                        }
                        let server = tokio::spawn(async move {
                            let _ = axum::serve(listener, router).await;
                        });
                        let _ = (&mut shutdown_rx).await;
                        server.abort();
                        let _ = server.await;
                    });
                }),
            "spawn test daemon thread",
        );
        let (addr, state) = match ready_rx.recv_timeout(TEST_BUDGET) {
            Ok(Ok(pair)) => pair,
            Ok(Err(message)) => panic!("daemon startup failed: {message}"),
            Err(error) => panic!("daemon startup did not report within budget: {error}"),
        };
        Self {
            addr,
            state: Some(state),
            data_dir: Some(data),
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
            direct_seq: AtomicU64::new(1),
        }
    }

    pub fn addr(&self) -> std::net::SocketAddr {
        self.addr
    }

    pub fn endpoint(&self) -> DaemonEndpoint {
        must_ok(
            DaemonEndpoint::parse(&self.addr.to_string()),
            "parse daemon endpoint",
        )
    }

    pub fn state(&self) -> &Arc<DaemonState> {
        match &self.state {
            Some(state) => state,
            None => panic!("daemon state already dropped"),
        }
    }

    pub fn data_dir_path(&self) -> PathBuf {
        match &self.data_dir {
            Some(dir) => dir.path().to_path_buf(),
            None => panic!("daemon data dir already dropped"),
        }
    }

    /// 绕过传输层直接调用真实 `DaemonState::handle_rpc`（仅用于离线期间写入 / 元数据探测）。
    pub fn direct_rpc(&self, command: RpcCommand) -> RpcResponse {
        let seq = self.direct_seq.fetch_add(1, Ordering::Relaxed);
        self.state().handle_rpc(RpcRequest {
            request_id: format!("g3a-direct-{seq}"),
            command,
        })
    }

    pub fn direct_ok(&self, command: RpcCommand, context: &str) -> RpcResultData {
        let response = self.direct_rpc(command);
        outcome_result(RequestOutcome::from_response(response), context)
    }
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        drop(self.state.take());
        drop(self.data_dir.take());
    }
}

/// 将 `RequestOutcome` 成功载荷拆出；非成功结局直接带诊断 panic。
pub fn outcome_result(outcome: RequestOutcome, context: &str) -> RpcResultData {
    match outcome {
        RequestOutcome::Ok(result) => *result,
        other => panic!("{context}: expected ok outcome, got {other:?}"),
    }
}

/// 取失败结局的可执行错误；成功结局直接 panic。
pub fn outcome_error<'a>(
    outcome: &'a RequestOutcome,
    context: &str,
) -> &'a soxu_protocol::ActionableError {
    match outcome.error() {
        Some(error) => error,
        None => panic!("{context}: expected error outcome, got {outcome:?}"),
    }
}

// ---------------------------------------------------------------------------
// 桌面端真实连接客户端（DaemonConnection + 本地状态投影）
// ---------------------------------------------------------------------------

/// 桌面端连接层真实客户端：消费 `DaemonUpdate`，维护与壳层同源的内存投影。
pub struct DesktopClient {
    connection: DaemonConnection,
    updates: mpsc::Receiver<DaemonUpdate>,
    pub status: DaemonStatus,
    snapshot: Arc<StateSnapshot>,
    pub projection: DaemonProjection,
    pub runtime: SessionRuntime,
    outcomes: HashMap<String, RequestOutcome>,
    pub event_log: Vec<EventEnvelope<DaemonEvent>>,
    drained_events: usize,
    pub snapshot_versions: usize,
    pub connection_states: Vec<ConnectionState>,
}

impl DesktopClient {
    pub fn new(endpoint: DaemonEndpoint) -> Self {
        let (connection, updates) = must_ok(
            DaemonConnection::start_with_request_timeout(
                endpoint,
                RetryPolicy::for_tests(),
                REQUEST_TIMEOUT,
            ),
            "start desktop daemon connection",
        );
        Self {
            connection,
            updates,
            status: DaemonStatus::default(),
            snapshot: Arc::new(StateSnapshot::default()),
            projection: DaemonProjection::default(),
            runtime: SessionRuntime::new(),
            outcomes: HashMap::new(),
            event_log: Vec::new(),
            drained_events: 0,
            snapshot_versions: 0,
            connection_states: Vec::new(),
        }
    }

    pub async fn connect(endpoint: DaemonEndpoint) -> Self {
        let mut client = Self::new(endpoint);
        client.wait_online().await;
        client
    }

    pub fn request(&self, command: RpcCommand) -> Result<String, RequestError> {
        self.connection.request(command)
    }

    pub fn snapshot(&self) -> &StateSnapshot {
        self.snapshot.as_ref()
    }

    pub async fn wait_online(&mut self) {
        self.wait_until("desktop connection Online with snapshot", |client| {
            client.status.state == ConnectionState::Online
                && client.snapshot_versions >= 1
                && client.status.capabilities.is_some()
        })
        .await;
    }

    pub async fn wait_until<F>(&mut self, label: &str, mut predicate: F)
    where
        F: FnMut(&Self) -> bool,
    {
        let deadline = Instant::now() + TEST_BUDGET;
        loop {
            if predicate(self) {
                return;
            }
            if Instant::now() >= deadline {
                panic!("timeout waiting for {label}");
            }
            self.recv_next(deadline, label).await;
        }
    }

    async fn recv_next(&mut self, deadline: Instant, label: &str) {
        assert!(
            self.try_wait_next_update_until(deadline).await,
            "timeout waiting for {label}"
        );
    }

    /// 复用调用方的绝对截止时间；超时由调用方结合现场诊断处理。
    pub async fn try_wait_next_update_until(&mut self, deadline: Instant) -> bool {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        match tokio::time::timeout(remaining, self.updates.recv()).await {
            Ok(Some(update)) => {
                self.apply_update(update);
                true
            }
            Ok(None) => panic!("desktop update channel closed while waiting for next update"),
            Err(_) => false,
        }
    }

    fn apply_update(&mut self, update: DaemonUpdate) {
        match update {
            DaemonUpdate::Snapshot { snapshot, status } => {
                self.snapshot_versions = self.snapshot_versions.saturating_add(1);
                self.connection_states.push(status.state.clone());
                self.status = status;
                self.runtime.apply_snapshot(&snapshot);
                self.projection.apply_snapshot(Arc::clone(&snapshot));
                self.snapshot = snapshot;
            }
            DaemonUpdate::Events { events, status } => {
                self.status = status;
                for event in events {
                    self.runtime
                        .apply_sequenced_event(event.seq, &event.payload);
                    self.projection.apply_event(&event.payload);
                    // 使用生产壳层唯一真实折叠入口，绝不在测试侧复制一份折叠副本。
                    let _ = soxu_desktop::shell::snapshot_events::apply(
                        &mut self.snapshot,
                        &event.payload,
                    );
                    self.event_log.push(event);
                }
            }
            DaemonUpdate::Status(status) => {
                self.connection_states.push(status.state.clone());
                self.status = status;
            }
            DaemonUpdate::Response {
                request_id,
                outcome,
            } => {
                self.outcomes.insert(request_id, outcome);
            }
            DaemonUpdate::RequestsFailed {
                request_ids,
                outcome,
            } => {
                for request_id in request_ids {
                    self.outcomes.insert(request_id, outcome.clone());
                }
            }
        }
    }

    pub async fn wait_outcome(&mut self, request_id: &str) -> RequestOutcome {
        let deadline = Instant::now() + TEST_BUDGET;
        loop {
            if let Some(outcome) = self.outcomes.remove(request_id) {
                return outcome;
            }
            let label = format!("outcome of request {request_id}");
            self.recv_next(deadline, &label).await;
        }
    }

    pub async fn rpc_outcome(&mut self, command: RpcCommand) -> RequestOutcome {
        let request_id = must_ok(self.request(command), "enqueue desktop rpc");
        self.wait_outcome(&request_id).await
    }

    pub async fn rpc_ok(&mut self, command: RpcCommand, context: &str) -> (String, RpcResultData) {
        let request_id = must_ok(self.request(command), context);
        let outcome = self.wait_outcome(&request_id).await;
        let data = outcome_result(outcome, context);
        (request_id, data)
    }

    pub fn event_mark(&self) -> usize {
        self.event_log.len()
    }

    pub async fn wait_event_after<F>(
        &mut self,
        mark: usize,
        label: &str,
        mut predicate: F,
    ) -> EventEnvelope<DaemonEvent>
    where
        F: FnMut(&DaemonEvent) -> bool,
    {
        if let Some(found) = self
            .event_log
            .iter()
            .skip(mark)
            .find(|envelope| predicate(&envelope.payload))
        {
            return found.clone();
        }
        let deadline = Instant::now() + TEST_BUDGET;
        loop {
            if let Some(found) = self
                .event_log
                .iter()
                .skip(mark)
                .find(|envelope| predicate(&envelope.payload))
            {
                return found.clone();
            }
            if Instant::now() >= deadline {
                panic!("timeout waiting for event: {label}");
            }
            self.recv_next(deadline, label).await;
        }
    }

    /// 取走自上次调用以来新到达的事件（用于把真实事件回灌桌面状态机）。
    pub fn drain_new_events(&mut self) -> Vec<EventEnvelope<DaemonEvent>> {
        let start = self.drained_events.min(self.event_log.len());
        let events = self.event_log[start..].to_vec();
        self.drained_events = self.event_log.len();
        events
    }
}

#[tokio::test]
async fn desktop_update_wait_respects_caller_deadline() {
    let daemon = TestDaemon::start(Vec::new());
    let mut client = DesktopClient::connect(daemon.endpoint()).await;
    let (sender, receiver) = mpsc::channel(1);
    client.updates = receiver;

    let deadline = Instant::now() + Duration::from_millis(10);
    assert!(!must_ok(
        tokio::time::timeout(
            Duration::from_secs(1),
            client.try_wait_next_update_until(deadline),
        )
        .await,
        "update wait exceeded caller budget",
    ));

    must_ok(
        sender
            .send(DaemonUpdate::Status(client.status.clone()))
            .await,
        "queue an update after deadline",
    );
    assert!(!client.try_wait_next_update_until(deadline).await);
    assert!(
        client
            .try_wait_next_update_until(Instant::now() + TEST_BUDGET)
            .await
    );
}

/// 对本地投影与服务端权威快照做字段级 100% 比对。
pub fn assert_snapshots_equal(local: &StateSnapshot, remote: &StateSnapshot, context: &str) {
    assert_eq!(
        local.projects, remote.projects,
        "{context}: projects differ"
    );
    assert_eq!(
        local.workspaces, remote.workspaces,
        "{context}: workspaces differ"
    );
    assert_eq!(
        local.quick_chats, remote.quick_chats,
        "{context}: quick_chats differ"
    );
    assert_eq!(
        local.sessions, remote.sessions,
        "{context}: sessions differ"
    );
    assert_eq!(
        local.pending_approvals, remote.pending_approvals,
        "{context}: pending_approvals differ"
    );
    assert_eq!(
        local.pending_inputs, remote.pending_inputs,
        "{context}: pending_inputs differ"
    );
    assert_eq!(
        local.subagents, remote.subagents,
        "{context}: subagents differ"
    );
    assert_eq!(local.agents, remote.agents, "{context}: agents differ");
    assert_eq!(local.models, remote.models, "{context}: models differ");
    assert_eq!(
        local.preferences, remote.preferences,
        "{context}: preferences differ"
    );
    assert_eq!(
        local.paired_devices, remote.paired_devices,
        "{context}: paired_devices differ"
    );
}

// ---------------------------------------------------------------------------
// 临时 Git 仓库夹具
// ---------------------------------------------------------------------------

/// 初始化一个可被 `OpenWorkspace` 登记的真实 Git 仓库（跨平台显式配置）。
pub fn init_git_repo(parent: &TempDir) -> PathBuf {
    let repo = parent.path().join("repo");
    let _ = std::fs::remove_dir_all(&repo);
    must_ok(std::fs::create_dir_all(&repo), "create fixture repo dir");
    #[cfg(unix)]
    let repo = match repo.canonicalize() {
        Ok(path) => path,
        Err(_) => repo,
    };
    git_ok(&repo, &["init", "--initial-branch=main"]);
    git_ok(&repo, &["config", "user.name", "Soxu G3A Fixture"]);
    git_ok(
        &repo,
        &["config", "user.email", "soxu-g3a-fixture@soxu.invalid"],
    );
    git_ok(&repo, &["config", "core.autocrlf", "false"]);
    must_ok(
        std::fs::write(repo.join("note.txt"), b"baseline\n"),
        "write baseline fixture file",
    );
    git_ok(&repo, &["add", "--", "."]);
    git_ok(&repo, &["commit", "-m", "fixture baseline"]);
    repo
}

pub fn git_ok(root: &Path, args: &[&str]) {
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    let mut child = match command
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => panic!("spawn git {args:?} in {}: {error}", root.display()),
    };
    let deadline = Instant::now() + TEST_BUDGET;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("git {args:?} exceeded TEST_BUDGET in {}", root.display());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("wait git {args:?} in {}: {error}", root.display());
            }
        }
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    if !status.success() {
        panic!(
            "git {args:?} failed in {}: stdout={stdout} stderr={stderr}",
            root.display()
        );
    }
}

// ---------------------------------------------------------------------------
// 受管脚本夹具
// ---------------------------------------------------------------------------

/// 承载受控脚本可执行副本的独占临时目录守卫（无空格/禁用字符，随用例结束清理）。
pub struct StubProgramGuard {
    program: String,
    _directory: Option<TempDir>,
}

impl StubProgramGuard {
    /// 当前测试二进制路径；若路径不满足 `ScriptProgram` 约束则复制到测试独占临时目录。
    pub fn new() -> Self {
        let current = must_ok(std::env::current_exe(), "current test executable");
        let current_text = current.to_string_lossy().into_owned();
        if soxu_protocol::ScriptProgram::try_from(current_text.clone()).is_ok() {
            return Self {
                program: current_text,
                _directory: None,
            };
        }
        let mut failures = Vec::new();
        for root in stub_fallback_roots() {
            let mut builder = tempfile::Builder::new();
            builder.prefix("soxu-g3a-stub-");
            let directory = match root.as_deref() {
                Some(root) => builder.tempdir_in(root),
                None => builder.tempdir(),
            };
            let directory = match directory {
                Ok(directory) => directory,
                Err(error) => {
                    failures.push(format!("create exclusive temp dir: {error}"));
                    continue;
                }
            };
            let file_name = if cfg!(windows) {
                "soxu-g3a-stub.exe"
            } else {
                "soxu-g3a-stub"
            };
            let target = directory.path().join(file_name);
            let target_text = target.to_string_lossy().into_owned();
            if soxu_protocol::ScriptProgram::try_from(target_text.clone()).is_err() {
                failures.push(format!(
                    "exclusive temp dir path rejected by ScriptProgram: {}",
                    directory.path().display()
                ));
                continue;
            }
            match std::fs::copy(&current, &target) {
                Ok(_) => {
                    return Self {
                        program: target_text,
                        _directory: Some(directory),
                    };
                }
                Err(error) => {
                    failures.push(format!("copy test binary into exclusive dir: {error}"))
                }
            }
        }
        panic!(
            "failed to stage test binary in an exclusive no-space temp dir: {}",
            failures.join("; ")
        );
    }

    pub fn program(&self) -> &str {
        &self.program
    }
}

/// 独占临时目录的候选根：优先系统临时目录；若其路径含空格/禁用字符，再退回无空白安全根。
fn stub_fallback_roots() -> Vec<Option<PathBuf>> {
    let mut roots = vec![None];
    #[cfg(windows)]
    {
        for key in ["PUBLIC", "ProgramData"] {
            if let Some(value) = std::env::var_os(key) {
                let path = PathBuf::from(value);
                if path.is_absolute() && path.is_dir() {
                    roots.push(Some(path));
                }
            }
        }
        if let Some(drive) = std::env::var_os("SystemDrive") {
            let path = PathBuf::from(drive).join("Temp");
            if path.is_dir() {
                roots.push(Some(path));
            }
        }
    }
    #[cfg(unix)]
    {
        for candidate in ["/tmp", "/var/tmp"] {
            let path = PathBuf::from(candidate);
            if path.is_dir() {
                roots.push(Some(path));
            }
        }
    }
    roots
}

/// 受管脚本条目（JSON 形态，便于覆盖短/长脚本 helper）。
pub fn script_entry(
    stub: &StubProgramGuard,
    script_id: &str,
    display_name: &str,
    helper: &str,
) -> Value {
    json!({
        "script_id": script_id,
        "display_name": display_name,
        "program": stub.program(),
        "argument_policy": {
            "fixed_arguments": ["--exact", helper, "--ignored", "--nocapture"],
            "accepts_user_arguments": false,
            "max_user_arguments": 0,
            "max_user_argument_bytes": 4096
        },
        "workdir": { "kind": "workspace_root" },
        "risk": "low"
    })
}

pub fn write_script_manifest(root: &Path, entries: &[Value]) {
    let raw = json!({ "scripts": entries });
    let bytes = must_ok(
        serde_json::to_vec_pretty(&raw),
        "serialize paseo.json manifest",
    );
    must_ok(
        std::fs::write(root.join("paseo.json"), bytes),
        "write paseo.json manifest",
    );
}

pub fn script_id(value: &str) -> soxu_protocol::ScriptId {
    must_ok(
        soxu_protocol::ScriptId::try_from(value.to_owned()),
        "valid script id",
    )
}

pub fn run_script_command(workspace_id: &str, script: &str) -> RpcCommand {
    RpcCommand::RunScript(soxu_protocol::RunScriptRequest {
        workspace_id: workspace_id.to_owned(),
        script_id: script_id(script),
        user_arguments: ScriptUserArguments::default(),
        idempotency_key: None,
        approval_id: None,
    })
}

pub fn list_scripts_command(workspace_id: &str) -> RpcCommand {
    RpcCommand::ListScripts(soxu_protocol::ListScriptsRequest {
        workspace_id: workspace_id.to_owned(),
    })
}

pub fn inspect_script_command(run_id: &str) -> RpcCommand {
    RpcCommand::InspectScript(InspectScriptRequest {
        run_id: run_id.to_owned(),
    })
}

pub fn stop_script_command(run_id: &str, force: bool) -> RpcCommand {
    RpcCommand::StopScript(StopScriptRequest {
        run_id: run_id.to_owned(),
        force,
    })
}

pub fn close_pty_command(pty_id: &str) -> RpcCommand {
    RpcCommand::ClosePty(ClosePtyRequest {
        pty_id: must_ok(
            PtySessionId::try_from(pty_id.to_owned()),
            "valid pty session id",
        ),
        reason: PtyCloseReason::ClientRequest,
    })
}

// ---------------------------------------------------------------------------
// RAII 进程/资源清理守卫
// ---------------------------------------------------------------------------

/// 兜底清理守卫：测试失败展开时仍尝试停止受管脚本并关闭受控终端，严禁残留子进程。
pub struct CleanupGuard {
    state: Arc<DaemonState>,
    pty_ids: Vec<String>,
    run_ids: Vec<String>,
    stub_program: Option<StubProgramGuard>,
}

impl CleanupGuard {
    pub fn new(state: Arc<DaemonState>) -> Self {
        Self {
            state,
            pty_ids: Vec::new(),
            run_ids: Vec::new(),
            stub_program: None,
        }
    }

    pub fn track_pty(&mut self, pty_id: String) {
        self.pty_ids.push(pty_id);
    }

    pub fn track_run(&mut self, run_id: String) {
        self.run_ids.push(run_id);
    }

    /// 托管脚本可执行副本的独占临时目录：先停脚本/关终端，再清理副本目录。
    pub fn hold_stub(&mut self, stub: StubProgramGuard) {
        self.stub_program = Some(stub);
    }
}

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        for run_id in &self.run_ids {
            let _ = self.state.handle_rpc(RpcRequest {
                request_id: format!("g3a-cleanup-stop-{run_id}"),
                command: stop_script_command(run_id, true),
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let response = self.state.handle_rpc(RpcRequest {
                    request_id: format!("g3a-cleanup-inspect-{run_id}"),
                    command: inspect_script_command(run_id),
                });
                let terminal = match response.result {
                    Some(RpcResultData::ManagedScript(ScriptCommandResult::Snapshot(snapshot))) => {
                        matches!(
                            snapshot.state,
                            ScriptRunState::Exited
                                | ScriptRunState::Failed
                                | ScriptRunState::Cancelled
                        )
                    }
                    Some(_) | None => true,
                };
                if terminal {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        for pty_id in &self.pty_ids {
            let _ = self.state.handle_rpc(RpcRequest {
                request_id: format!("g3a-cleanup-close-pty-{pty_id}"),
                command: close_pty_command(pty_id),
            });
        }
        // 子进程已收口后再回收独占副本目录。
        drop(self.stub_program.take());
    }
}

/// 直接从 SQLite 文件读取持久化事实（独立只读连接，显式关闭留存）。
pub fn open_store(data_dir: &Path) -> soxu_daemon::SqliteStore {
    let retention = RetentionConfig {
        enabled: false,
        ..RetentionConfig::default()
    };
    must_ok(
        soxu_daemon::SqliteStore::open_with_retention(&data_dir.join("soxu-daemon.db"), retention),
        "open persisted sqlite store",
    )
}
