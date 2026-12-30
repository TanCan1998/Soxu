//! M6 端到端接线回归：`RpcCommand` 的脚本 / 调度 / PTY 变体经守护进程
//! 能力门控与三域服务（`ScriptService` / `ScheduleService` / `PtyHost`）落地。
//!
//! 覆盖 Issue #150 要求的四类证据：
//! 1. 能力位缺省关闭时 14 个变体一律 `Unsupported` 三要素且零事件；
//! 2. 能力声明后 14 个变体全部真实路由（不再有静默空实现）；
//! 3. 脚本生命周期、PTY 分片、调度触发/结果经既有信封广播且 `seq` 严格单调；
//! 4. 事件只经订阅通道下发，订阅前已发生的事件不回放给新订阅者。
//!
//! 夹具红线（L-017）：脚本子进程桩一律用**当前测试二进制自执行**，PTY 用内存假后端，
//! 不依赖宿主预装的 node / python / 真实 shell 等第三方工具。

use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use soxu_daemon::{
    DaemonState, FeatureGate, FinishOutcome, PtyBackend, PtyChild, PtyControl, PtyEventSink,
    PtyHost, PtySpawnSpec, build_router,
};
use soxu_protocol::{
    ActionableError, ClientHello, ClientKind, CreateScheduleRequest, DaemonEvent, DaemonFeature,
    DeleteScheduleRequest, ErrorCode, EventEnvelope, IdempotencyKey, InspectScriptRequest,
    ListSchedulesRequest, ListScriptsRequest, ManagedScriptEntry, OpenPtyRequest, PROTOCOL_VERSION,
    PTY_OUTPUT_CHUNK_MAX_BYTES, PauseScheduleRequest, ProjectSummary, PtyCloseReason,
    PtyCommandResult, PtyEvent, PtyExitStatus, PtyInputData, PtyOutputChunk, PtySessionId,
    PtySessionState, PtySize, PtyWorkdirPolicy, ResizePtyRequest, RpcCommand, RpcRequest,
    RpcResponse, RpcResultData, RunScriptRequest, ScheduleCadence, ScheduleCommandResult,
    ScheduleEvent, ScheduleId, ScheduleName, ScheduleRetryPolicy, ScheduleRunOutcome,
    ScheduleRunResult, ScheduleTrigger, ScheduleValidityWindow, ScriptCommandResult, ScriptId,
    ScriptLifecycleEvent, ScriptLifecyclePhase, ScriptRunState, ScriptUserArguments,
    StopScriptRequest, TriggerScheduleRequest, UpdateScheduleRequest, WorkspaceBucket,
    WorkspaceIsolation, WorkspaceSummary, WritePtyRequest,
};
use std::io::Cursor;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const WORKSPACE_ID: &str = "wks_m6_wiring";
const EVENT_TIMEOUT: Duration = Duration::from_secs(60);

type WsClient = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

// ---------------------------------------------------------------------------
// 夹具：守护进程、工作区登记、受管脚本清单、假 PTY 后端
// ---------------------------------------------------------------------------

fn open_state(data_dir: Option<&TempDir>) -> Arc<DaemonState> {
    Arc::new(
        DaemonState::open(data_dir.map(TempDir::path), "http://127.0.0.1:0", false)
            .expect("打开测试守护进程"),
    )
}

/// 装配带指定能力位与假 PTY 后端的守护进程。
fn open_state_with(
    data_dir: Option<&TempDir>,
    features: impl IntoIterator<Item = DaemonFeature>,
    output: Vec<u8>,
) -> Arc<DaemonState> {
    let state = DaemonState::open(data_dir.map(TempDir::path), "http://127.0.0.1:0", false)
        .expect("打开测试守护进程")
        .with_feature_gate(FeatureGate::from_features(features))
        .expect("注入 M6 能力门控")
        .with_pty_backend(Arc::new(FixedOutputBackend::new(output)));
    Arc::new(state)
}

fn register_workspace(state: &DaemonState, root: &Path) -> String {
    register_workspace_with(state, root, WORKSPACE_ID, "prj_m6_wiring")
}

fn register_workspace_with(
    state: &DaemonState,
    root: &Path,
    workspace_id: &str,
    project_id: &str,
) -> String {
    let display = root.to_string_lossy().into_owned();
    state
        .upsert_project(ProjectSummary {
            project_id: project_id.to_owned(),
            name: "M6 接线夹具项目".to_owned(),
            display_path: "~/project-fixture".to_owned(),
            root_path: display.clone(),
            is_git_repo: false,
            default_branch: None,
            aggregated_bucket: WorkspaceBucket::Done,
            workspace_count: 1,
        })
        .expect("登记夹具项目");
    state
        .upsert_workspace(WorkspaceSummary {
            workspace_id: workspace_id.to_owned(),
            project_id: project_id.to_owned(),
            project_name: "M6 接线夹具项目".to_owned(),
            display_path: display,
            branch: "main".to_owned(),
            isolation: WorkspaceIsolation::Local,
            agent_id: "codex".to_owned(),
            model_id: "codex-default".to_owned(),
            bucket: WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: Utc::now(),
        })
        .expect("登记夹具工作区");
    workspace_id.to_owned()
}

/// 当前测试二进制路径（作为受控子进程桩）。
///
/// 协议要求 `program` 不得含空白与 shell 元字符；工作树或用户名含空格时，
/// 先把测试二进制复制到无空白的临时目录再执行。
fn stub_program() -> String {
    let current = std::env::current_exe().expect("当前测试二进制路径");
    if program_is_acceptable(&current) {
        return current.to_string_lossy().into_owned();
    }
    let fallback_dir = std::env::temp_dir().join("soxu-m6-wiring-stub");
    std::fs::create_dir_all(&fallback_dir).expect("创建桩目录");
    let target = fallback_dir.join(if cfg!(windows) {
        "soxu-m6-wiring-stub.exe"
    } else {
        "soxu-m6-wiring-stub"
    });
    std::fs::copy(&current, &target).expect("复制桩二进制");
    assert!(
        program_is_acceptable(&target),
        "受控桩路径仍不满足协议对 program 的约束：{}",
        target.display()
    );
    target.to_string_lossy().into_owned()
}

fn program_is_acceptable(path: &Path) -> bool {
    path.is_file()
        && soxu_protocol::ScriptProgram::try_from(path.to_string_lossy().into_owned()).is_ok()
}

/// 构造一条受管脚本条目：程序固定为当前测试二进制，固定参数选中具体桩用例。
fn script_entry(helper: &str) -> ManagedScriptEntry {
    let raw = serde_json::json!({
        "script_id": "wiring-echo",
        "display_name": "接线回归脚本",
        "program": stub_program(),
        "argument_policy": {
            "fixed_arguments": ["--exact", helper, "--ignored", "--nocapture"],
            "accepts_user_arguments": false,
            "max_user_arguments": 0,
            "max_user_argument_bytes": 4096
        },
        "workdir": { "kind": "workspace_root" },
        "risk": "low"
    });
    serde_json::from_value(raw).expect("脚本条目应合法")
}

fn write_manifest(root: &Path, entries: &[&ManagedScriptEntry]) {
    let raw = serde_json::json!({ "scripts": entries });
    std::fs::write(
        root.join("paseo.json"),
        serde_json::to_vec_pretty(&raw).expect("清单序列化"),
    )
    .expect("写入清单");
}

/// 内存假 PTY 后端：派生即吐固定输出并立即 EOF，不依赖真实 shell（L-017）。
struct FixedOutputBackend {
    output: Vec<u8>,
}

impl FixedOutputBackend {
    fn new(output: Vec<u8>) -> Self {
        Self { output }
    }
}

impl PtyBackend for FixedOutputBackend {
    fn spawn(&self, _spec: &PtySpawnSpec) -> Result<PtyChild, ActionableError> {
        Ok(PtyChild {
            reader: Box::new(Cursor::new(self.output.clone())),
            writer: Box::new(std::io::sink()),
            control: Arc::new(FixedControl),
        })
    }
}

struct FixedControl;

impl PtyControl for FixedControl {
    fn resize(&self, _size: PtySize) -> Result<(), ActionableError> {
        Ok(())
    }

    fn terminate(&self) -> Result<(), ActionableError> {
        Ok(())
    }

    fn try_wait(&self) -> Result<Option<PtyExitStatus>, ActionableError> {
        Ok(Some(PtyExitStatus {
            exit_code: Some(0),
            exit_signal: None,
        }))
    }
}

// ---------------------------------------------------------------------------
// 终态窗口夹具：把「已进入终态、尚未摘表」变成确定性时点
// ---------------------------------------------------------------------------

/// 可拦截的事件出口：在 `Exited` 事件下发时把输出泵线程停在缓冲区里。
///
/// 会话先落终态并下发事件，再经终态回调摘表；中间那段窗口原本只能靠抢先调度命中。
/// 在本口挡住泵线程后，主线程可以确定性地「在终态已落定、表项尚未摘除时」发起写入。
/// 这里只持弱引用：主线程断言失败并退出时窗口会自行放行，不会把泵线程钉死在缓冲里。
struct TerminalWindowSink {
    gate: Weak<TerminalWindow>,
}

impl PtyEventSink for TerminalWindowSink {
    fn emit(&self, event: PtyEvent) {
        if matches!(event, PtyEvent::Exited { .. })
            && let Some(gate) = self.gate.upgrade()
        {
            gate.park_once();
        }
    }
}

#[derive(Default)]
struct TerminalWindow {
    state: Mutex<TerminalWindowState>,
    cv: Condvar,
}

#[derive(Default)]
struct TerminalWindowState {
    parked: bool,
    released: bool,
}

impl TerminalWindow {
    /// 泵线程调用：首次进入时向主线程报告并等待放行。
    fn park_once(&self) {
        let mut state = self.state.lock().expect("终态窗口锁");
        if state.parked {
            return;
        }
        state.parked = true;
        self.cv.notify_all();
        while !state.released {
            state = self.cv.wait(state).expect("终态窗口等待");
        }
    }

    /// 主线程调用：有界等待泵线程停在窗口内。
    fn wait_until_parked(&self) {
        let deadline = Instant::now() + EVENT_TIMEOUT;
        let mut state = self.state.lock().expect("终态窗口锁");
        while !state.parked {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "输出泵未在限期内停在终态窗口");
            let (next, timeout) = self
                .cv
                .wait_timeout(state, remaining)
                .expect("终态窗口等待");
            state = next;
            assert!(
                !timeout.timed_out() || state.parked,
                "输出泵未在限期内停在终态窗口"
            );
        }
    }

    /// 主线程调用：放行泵线程，让它继续走终态回调与摘表。
    fn release(&self) {
        let mut state = self.state.lock().expect("终态窗口锁");
        state.released = true;
        self.cv.notify_all();
    }
}

impl Drop for TerminalWindow {
    fn drop(&mut self) {
        // 断言失败时也要放行泵线程，否则停住的线程会把测试进程钉住。
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.released = true;
        self.cv.notify_all();
    }
}

/// 确定性回归：终态已落定、表项尚未摘除时，写入与尺寸调整必须被拒绝。
///
/// 旧实现（`live_session` 只查活动表）在这个窗口内把数据写进已退出的 shell 并回执成功，
/// 因此本函数就是 Issue #184 的「回退即 FAIL」守卫：不再依赖「事件先于摘表」的时序。
fn assert_terminal_window_rejects_input() {
    let root = TempDir::new().expect("工作区目录");
    let window = Arc::new(TerminalWindow::default());
    let host = PtyHost::new(
        FeatureGate::from_features([DaemonFeature::ControlledPty]),
        Arc::new(TerminalWindowSink {
            gate: Arc::downgrade(&window),
        }),
        Arc::new(FixedOutputBackend::new(b"window".to_vec())),
    );

    let opened = host
        .open(root.path(), open_pty_request())
        .expect("打开会话");
    window.wait_until_parked();

    // 窗口成立性：会话已落终态，却仍在活动表里（终态回调还没执行）。
    let live_in_window = host.live_sessions();
    let terminal = host.snapshot(&opened.pty_id).expect("窗口内仍可查快照");
    let tombstones_in_window = host.table_stats().tombstones;

    // 在窗口内发起请求。旧实现会在这里写进已退出的 shell 并回执成功，所以先把结果
    // 录下来，等放行泵线程之后再断言：断言失败不会把泵线程留在窗口里。
    let write_in_window = host.write(&opened.pty_id, pty_input());
    let resize_in_window = host.resize(&opened.pty_id, PtySize::new(120, 40).expect("合法尺寸"));

    // 放行：终态回调应把这会话摘表并留下墓碑。
    window.release();
    let deadline = Instant::now() + EVENT_TIMEOUT;
    while host.live_sessions() != 0 {
        assert!(Instant::now() < deadline, "终态回调未在限期内摘表");
        std::thread::sleep(Duration::from_millis(5));
    }
    let stats = host.table_stats();
    let write_after_retire = host.write(&opened.pty_id, pty_input());
    let closed = host.close(&opened.pty_id, PtyCloseReason::ClientRequest);

    // ---- 以下断言均发生在窗口已放行之后 ----
    assert_eq!(live_in_window, 1, "终态窗口内会话必须仍计入活动表");
    assert_eq!(
        terminal.state,
        PtySessionState::Exited,
        "窗口成立时快照必须是终态"
    );
    assert_eq!(tombstones_in_window, 0, "窗口内还不得存在墓碑");

    let error = write_in_window.expect_err("终态窗口内的写入必须被拒绝，而不是写进已退出的 shell");
    assert_eq!(error.code, ErrorCode::Conflict, "终态会话必须返回冲突错误");
    assert!(
        error.summary_zh.contains("已结束"),
        "拒绝原因需说明会话已结束，实际：{}",
        error.summary_zh
    );
    assert!(
        error.impact_scope_zh.contains("未写入"),
        "影响面必须先声明未送达，实际：{}",
        error.impact_scope_zh
    );

    let error = resize_in_window.expect_err("终态窗口内的尺寸调整必须被拒绝");
    assert_eq!(error.code, ErrorCode::Conflict, "终态会话不得接受尺寸变更");

    assert_eq!(
        (stats.live, stats.tombstones),
        (0, 1),
        "摘表必须留下一条墓碑"
    );
    let error = write_after_retire.expect_err("墓碑会话必须拒绝写入");
    assert_eq!(error.code, ErrorCode::Conflict);
    let closed = closed.expect("终态会话的重复关闭是幂等回执");
    assert_eq!(
        closed.state,
        PtySessionState::Exited,
        "幂等关闭不得把终态改写成 Closed"
    );
}

fn pty_input() -> PtyInputData {
    PtyInputData::try_from("echo hi".to_owned()).expect("输入")
}

fn run_script_request() -> RunScriptRequest {
    RunScriptRequest {
        workspace_id: WORKSPACE_ID.to_owned(),
        script_id: ScriptId::try_from("wiring-echo".to_owned()).expect("脚本标识"),
        user_arguments: ScriptUserArguments::default(),
        idempotency_key: None,
        approval_id: None,
    }
}

fn open_pty_request() -> OpenPtyRequest {
    OpenPtyRequest {
        workspace_id: WORKSPACE_ID.to_owned(),
        size: PtySize::new(80, 24).expect("合法尺寸"),
        workdir: PtyWorkdirPolicy::WorkspaceRoot,
        env_policy: Default::default(),
    }
}

fn interval_schedule_request(every_seconds: u32, key: &str) -> CreateScheduleRequest {
    CreateScheduleRequest {
        workspace_id: WORKSPACE_ID.to_owned(),
        name: ScheduleName::try_from("接线巡检".to_owned()).expect("调度名称"),
        cadence: ScheduleCadence::Interval { every_seconds },
        trigger: ScheduleTrigger {
            agent_id: "codex".to_owned(),
            model_id: None,
            permission: None,
            text: "检查当前状态".to_owned(),
        },
        validity: ScheduleValidityWindow::default(),
        retry: ScheduleRetryPolicy::default(),
        idempotency_key: IdempotencyKey::try_from(key.to_owned()).expect("幂等键"),
        paused: false,
    }
}

fn pty_id() -> PtySessionId {
    PtySessionId::try_from("pty_00000001".to_owned()).expect("会话标识")
}

fn schedule_id() -> ScheduleId {
    ScheduleId::try_from("sch_probe".to_owned()).expect("调度标识")
}

fn schedule_run_result(schedule_id: &ScheduleId, run_id: &str) -> ScheduleRunResult {
    ScheduleRunResult {
        schedule_id: schedule_id.clone(),
        run_id: run_id.to_owned(),
        outcome: ScheduleRunOutcome::Succeeded,
        attempts: 1,
        session_id: None,
        error: None,
        finished_at: Utc::now(),
    }
}

/// 14 个 M6 变体的完整样本；工作区与运行标识刻意都不存在，
/// 用来证明能力门控发生在工作区解析之前而不是之后。
fn m6_commands() -> Vec<RpcCommand> {
    vec![
        RpcCommand::ListScripts(ListScriptsRequest {
            workspace_id: WORKSPACE_ID.to_owned(),
        }),
        RpcCommand::RunScript(run_script_request()),
        RpcCommand::StopScript(StopScriptRequest {
            run_id: "run_missing".to_owned(),
            force: true,
        }),
        RpcCommand::InspectScript(InspectScriptRequest {
            run_id: "run_missing".to_owned(),
        }),
        RpcCommand::ListSchedules(ListSchedulesRequest {
            workspace_id: WORKSPACE_ID.to_owned(),
        }),
        RpcCommand::CreateSchedule(interval_schedule_request(3_600, "m6-create")),
        RpcCommand::UpdateSchedule(UpdateScheduleRequest {
            schedule_id: schedule_id(),
            name: None,
            cadence: None,
            trigger: None,
            validity: None,
            retry: None,
        }),
        RpcCommand::DisableSchedule(PauseScheduleRequest {
            schedule_id: schedule_id(),
            paused: true,
        }),
        RpcCommand::DeleteSchedule(DeleteScheduleRequest {
            schedule_id: schedule_id(),
        }),
        RpcCommand::TriggerSchedule(TriggerScheduleRequest {
            schedule_id: schedule_id(),
            idempotency_key: IdempotencyKey::try_from("m6-trigger".to_owned()).expect("幂等键"),
        }),
        RpcCommand::OpenPty(open_pty_request()),
        RpcCommand::WritePty(WritePtyRequest {
            pty_id: pty_id(),
            data: PtyInputData::try_from("echo hi".to_owned()).expect("输入"),
        }),
        RpcCommand::ResizePty(ResizePtyRequest {
            pty_id: pty_id(),
            size: PtySize::new(100, 30).expect("合法尺寸"),
        }),
        RpcCommand::ClosePty(soxu_protocol::ClosePtyRequest {
            pty_id: pty_id(),
            reason: PtyCloseReason::ClientRequest,
        }),
    ]
}

/// 每个变体在门控关闭时必须命中的能力令牌。
fn expected_token(command: &RpcCommand) -> &'static str {
    match command {
        RpcCommand::ListScripts(_)
        | RpcCommand::RunScript(_)
        | RpcCommand::StopScript(_)
        | RpcCommand::InspectScript(_) => "managed_scripts",
        RpcCommand::ListSchedules(_)
        | RpcCommand::CreateSchedule(_)
        | RpcCommand::UpdateSchedule(_)
        | RpcCommand::DisableSchedule(_)
        | RpcCommand::DeleteSchedule(_)
        | RpcCommand::TriggerSchedule(_) => "schedules",
        _ => "controlled_pty",
    }
}

fn rpc(state: &Arc<DaemonState>, request_id: &str, command: RpcCommand) -> RpcResponse {
    // `handle_rpc` 与 WS / HTTP 处理器最终走的 `handle_transport_rpc` 在本骨骼
    // （未注入原生驱动）下等价；真实传输路径另由 WebSocket 用例覆盖。
    state.handle_rpc(RpcRequest {
        request_id: request_id.to_owned(),
        command,
    })
}

fn expect_ok(response: RpcResponse) -> RpcResultData {
    assert!(response.ok, "期望成功，实际错误：{:?}", response.error);
    response.result.expect("成功响应必须带结果")
}

fn error_of(response: RpcResponse) -> ActionableError {
    assert!(!response.ok, "期望失败，实际成功：{:?}", response.result);
    response.error.expect("失败响应必须带三要素错误")
}

// ---------------------------------------------------------------------------
// 事件读取：订阅通道
// ---------------------------------------------------------------------------

async fn next_event(
    rx: &mut broadcast::Receiver<EventEnvelope<DaemonEvent>>,
    mut matches: impl FnMut(&DaemonEvent) -> bool,
) -> EventEnvelope<DaemonEvent> {
    tokio::time::timeout(EVENT_TIMEOUT, async {
        loop {
            match rx.recv().await {
                Ok(envelope) => {
                    if matches(&envelope.payload) {
                        return envelope;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => panic!("事件广播通道已关闭"),
            }
        }
    })
    .await
    .expect("在限期内收到预期事件")
}

fn lifecycle_of(payload: &DaemonEvent) -> Option<ScriptLifecycleEvent> {
    match payload {
        DaemonEvent::ScriptLifecycleChanged(event) => Some(event.clone()),
        _ => None,
    }
}

fn pty_event_of(payload: &DaemonEvent) -> Option<PtyEvent> {
    match payload {
        DaemonEvent::PtyActivity(event) => Some(event.clone()),
        _ => None,
    }
}

fn schedule_event_of(payload: &DaemonEvent) -> Option<ScheduleEvent> {
    match payload {
        DaemonEvent::ScheduleActivity(event) => Some(event.clone()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// 1. 能力位缺省关闭：14 个变体一律拒绝且零事件
// ---------------------------------------------------------------------------

#[tokio::test]
async fn capabilities_off_reject_all_m6_variants_without_any_event() {
    let state = open_state(None);
    let baseline = state.latest_seq().expect("基线事件序号");

    for (index, command) in m6_commands().into_iter().enumerate() {
        let token = expected_token(&command);
        let error = error_of(rpc(&state, &format!("off-{index}"), command));
        assert_eq!(error.code, ErrorCode::Unsupported, "{token} 关闭时必须拒绝");
        assert!(
            error.summary_zh.contains(token),
            "错误摘要必须点名 {token}：{}",
            error.summary_zh
        );
        assert!(
            !error.impact_scope_zh.is_empty() && !error.remediation_zh.is_empty(),
            "错误必须保持三要素形态"
        );
        assert_eq!(
            error.diagnostic_detail.as_deref(),
            Some("declared=[]"),
            "诊断只暴露能力令牌，不泄漏其他信息"
        );
    }

    let (events, latest) = state.events_after(baseline, 100).expect("查询事件");
    assert!(events.is_empty(), "拒绝路径不得下发任何事件：{events:?}");
    assert_eq!(latest, baseline, "事件序号不得因拒绝而推进");
}

// ---------------------------------------------------------------------------
// 2. 只声明一部分能力：其余域仍缺省关闭
// ---------------------------------------------------------------------------

#[tokio::test]
async fn partial_capability_declaration_leaves_other_domains_unsupported() {
    let data = TempDir::new().expect("数据目录");
    let root = TempDir::new().expect("工作区目录");
    let state = open_state_with(Some(&data), [DaemonFeature::ManagedScripts], b"ok".to_vec());
    let workspace_id = register_workspace(&state, root.path());

    // managed_scripts 已声明：清单查询必须放行（空清单也是合法结果）。
    let listed = expect_ok(rpc(
        &state,
        "partial-list-scripts",
        RpcCommand::ListScripts(ListScriptsRequest {
            workspace_id: workspace_id.clone(),
        }),
    ));
    match listed {
        RpcResultData::ManagedScript(ScriptCommandResult::Listed(listing)) => {
            assert!(listing.scripts.is_empty(), "未声明任何脚本时清单应为空");
            assert_eq!(listing.manifest_file, "paseo.json");
        }
        other => panic!("期望脚本清单，实际 {other:?}"),
    }

    // 调度与终端未声明：整族仍然拒绝。
    for (index, command) in [
        RpcCommand::ListSchedules(ListSchedulesRequest {
            workspace_id: workspace_id.clone(),
        }),
        RpcCommand::OpenPty(open_pty_request()),
        RpcCommand::WritePty(WritePtyRequest {
            pty_id: pty_id(),
            data: PtyInputData::try_from("x".to_owned()).expect("输入"),
        }),
    ]
    .into_iter()
    .enumerate()
    {
        let token = expected_token(&command);
        let error = error_of(rpc(&state, &format!("partial-{index}"), command));
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert!(error.summary_zh.contains(token));
    }
}

// ---------------------------------------------------------------------------
// 3. 能力声明后 14 个变体全部真实路由（无静默空实现）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn every_m6_variant_is_routed_when_capabilities_are_declared() {
    let data = TempDir::new().expect("数据目录");
    let root = TempDir::new().expect("工作区目录");
    let state = open_state_with(Some(&data), DaemonFeature::ALL, b"hello".to_vec());
    let workspace_id = register_workspace(&state, root.path());
    let entry = script_entry("stub_child_exits_cleanly");
    write_manifest(root.path(), &[&entry]);

    let listed = expect_ok(rpc(
        &state,
        "route-list-scripts",
        RpcCommand::ListScripts(ListScriptsRequest {
            workspace_id: workspace_id.clone(),
        }),
    ));
    match listed {
        RpcResultData::ManagedScript(ScriptCommandResult::Listed(listing)) => {
            assert_eq!(listing.scripts.len(), 1, "清单应读到一条受管脚本");
            assert_eq!(listing.scripts[0].script_id.as_str(), "wiring-echo");
        }
        other => panic!("期望脚本清单，实际 {other:?}"),
    }

    // 未知脚本 / 未知运行：路由到位后应是 NotFound（而不是 Unsupported）。
    let error = error_of(rpc(
        &state,
        "route-run-missing",
        RpcCommand::RunScript(RunScriptRequest {
            script_id: ScriptId::try_from("absent".to_owned()).expect("脚本标识"),
            ..run_script_request()
        }),
    ));
    assert_eq!(error.code, ErrorCode::NotFound, "未知脚本必须由脚本域裁决");
    let error = error_of(rpc(
        &state,
        "route-inspect-missing",
        RpcCommand::InspectScript(InspectScriptRequest {
            run_id: "run_missing".to_owned(),
        }),
    ));
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = error_of(rpc(
        &state,
        "route-stop-missing",
        RpcCommand::StopScript(StopScriptRequest {
            run_id: "run_missing".to_owned(),
            force: true,
        }),
    ));
    assert_eq!(error.code, ErrorCode::NotFound);

    let created = expect_ok(rpc(
        &state,
        "route-create-schedule",
        RpcCommand::CreateSchedule(interval_schedule_request(3_600, "route-create")),
    ));
    let schedule = match created {
        RpcResultData::Schedule(ScheduleCommandResult::Created(summary)) => summary,
        other => panic!("期望调度已创建，实际 {other:?}"),
    };

    expect_ok(rpc(
        &state,
        "route-list-schedules",
        RpcCommand::ListSchedules(ListSchedulesRequest {
            workspace_id: workspace_id.clone(),
        }),
    ));
    expect_ok(rpc(
        &state,
        "route-update-schedule",
        RpcCommand::UpdateSchedule(UpdateScheduleRequest {
            schedule_id: schedule.schedule_id.clone(),
            name: Some(ScheduleName::try_from("接线巡检（已更新）".to_owned()).expect("名称")),
            cadence: None,
            trigger: None,
            validity: None,
            retry: None,
        }),
    ));
    expect_ok(rpc(
        &state,
        "route-disable-schedule",
        RpcCommand::DisableSchedule(PauseScheduleRequest {
            schedule_id: schedule.schedule_id.clone(),
            paused: true,
        }),
    ));
    // 停用状态下触发必须由调度域裁决（Conflict），证明请求真的进了域服务。
    let error = error_of(rpc(
        &state,
        "route-trigger-paused",
        RpcCommand::TriggerSchedule(TriggerScheduleRequest {
            schedule_id: schedule.schedule_id.clone(),
            idempotency_key: IdempotencyKey::try_from("route-trigger".to_owned()).expect("幂等键"),
        }),
    ));
    assert_eq!(error.code, ErrorCode::Conflict, "停用的调度不得被触发");
    expect_ok(rpc(
        &state,
        "route-enable-schedule",
        RpcCommand::DisableSchedule(PauseScheduleRequest {
            schedule_id: schedule.schedule_id.clone(),
            paused: false,
        }),
    ));
    let triggered = expect_ok(rpc(
        &state,
        "route-trigger-schedule",
        RpcCommand::TriggerSchedule(TriggerScheduleRequest {
            schedule_id: schedule.schedule_id.clone(),
            idempotency_key: IdempotencyKey::try_from("route-trigger".to_owned()).expect("幂等键"),
        }),
    ));
    match triggered {
        RpcResultData::Schedule(ScheduleCommandResult::TriggerAccepted(triggered)) => {
            assert_eq!(triggered.schedule_id, schedule.schedule_id);
        }
        other => panic!("期望触发已受理，实际 {other:?}"),
    }
    expect_ok(rpc(
        &state,
        "route-delete-schedule",
        RpcCommand::DeleteSchedule(DeleteScheduleRequest {
            schedule_id: schedule.schedule_id.clone(),
        }),
    ));

    // PTY 四条：打开 / 写入 / 调整 / 关闭全部落到受控终端域。
    // 先订阅事件再打开会话：假后端派生即 EOF，`Exited` 事件到达就是会话已落终态的
    // 确定性信号，此后写入与尺寸调整必须被终端域裁决为 Conflict（而不是 Unsupported），
    // 不再靠「事件是否早于摘表」的时序碰运气。
    let mut rx = state.subscribe_events();
    let opened = expect_ok(rpc(
        &state,
        "route-open-pty",
        RpcCommand::OpenPty(open_pty_request()),
    ));
    let session = match opened {
        RpcResultData::ControlledPty(PtyCommandResult::Opened(response)) => response.session,
        other => panic!("期望会话已打开，实际 {other:?}"),
    };
    assert_eq!(session.workspace_id, workspace_id);
    let exited = next_event(&mut rx, |payload| {
        pty_event_of(payload).is_some_and(
            |event| matches!(&event, PtyEvent::Exited { pty_id, .. } if *pty_id == session.pty_id),
        )
    })
    .await;
    assert!(
        pty_event_of(&exited.payload).is_some(),
        "终态信号必须是终端事件"
    );

    let written = error_of(rpc(
        &state,
        "route-write-pty",
        RpcCommand::WritePty(WritePtyRequest {
            pty_id: session.pty_id.clone(),
            data: PtyInputData::try_from("echo hi".to_owned()).expect("输入"),
        }),
    ));
    assert_eq!(
        written.code,
        ErrorCode::Conflict,
        "写入必须由受控终端域裁决为终态冲突"
    );
    assert!(
        written.summary_zh.contains("已结束"),
        "拒绝原因需说明会话已结束，实际：{}",
        written.summary_zh
    );

    let resized = error_of(rpc(
        &state,
        "route-resize-pty",
        RpcCommand::ResizePty(ResizePtyRequest {
            pty_id: session.pty_id.clone(),
            size: PtySize::new(100, 30).expect("合法尺寸"),
        }),
    ));
    assert_eq!(
        resized.code,
        ErrorCode::Conflict,
        "尺寸调整必须由受控终端域裁决为终态冲突"
    );
    let closed = expect_ok(rpc(
        &state,
        "route-close-pty",
        RpcCommand::ClosePty(soxu_protocol::ClosePtyRequest {
            pty_id: session.pty_id.clone(),
            reason: PtyCloseReason::ClientRequest,
        }),
    ));
    match closed {
        RpcResultData::ControlledPty(PtyCommandResult::Closed(response)) => {
            assert_eq!(response.session.pty_id, session.pty_id);
            assert!(soxu_daemon::pty::is_terminal_state(response.session.state));
        }
        other => panic!("期望关闭回执，实际 {other:?}"),
    }

    // 终态窗口的确定性回归：旧实现（只查活动表）在这里稳定失败。
    assert_terminal_window_rejects_input();
}

// ---------------------------------------------------------------------------
// 4. 受管脚本：RPC 运行 + 生命周期事件 + 单调 seq
// ---------------------------------------------------------------------------

#[tokio::test]
async fn managed_script_run_over_rpc_broadcasts_lifecycle_with_monotonic_seq() {
    let data = TempDir::new().expect("数据目录");
    let root = TempDir::new().expect("工作区目录");
    let state = open_state_with(Some(&data), [DaemonFeature::ManagedScripts], Vec::new());
    let workspace_id = register_workspace(&state, root.path());
    let entry = script_entry("stub_child_exits_cleanly");
    write_manifest(root.path(), &[&entry]);

    let mut rx = state.subscribe_events();
    let accepted = expect_ok(rpc(
        &state,
        "script-run",
        RpcCommand::RunScript(run_script_request()),
    ));
    let accepted = match accepted {
        RpcResultData::ManagedScript(ScriptCommandResult::Accepted(snapshot)) => snapshot,
        other => panic!("期望运行已受理，实际 {other:?}"),
    };
    assert_eq!(
        accepted.workspace_id, workspace_id,
        "运行快照必须沿用守护进程登记的工作区标识"
    );
    let run_id = accepted.run_id.clone();

    let queued = next_event(&mut rx, |payload| {
        lifecycle_of(payload).is_some_and(|event| {
            event.run.run_id == run_id && event.phase == ScriptLifecyclePhase::Queued
        })
    })
    .await;
    let started = next_event(&mut rx, |payload| {
        lifecycle_of(payload).is_some_and(|event| {
            event.run.run_id == run_id && event.phase == ScriptLifecyclePhase::Started
        })
    })
    .await;
    let finished = next_event(&mut rx, |payload| {
        lifecycle_of(payload).is_some_and(|event| {
            event.run.run_id == run_id
                && matches!(
                    event.phase,
                    ScriptLifecyclePhase::Exited | ScriptLifecyclePhase::Failed
                )
        })
    })
    .await;

    assert!(
        queued.seq < started.seq && started.seq < finished.seq,
        "生命周期事件 seq 必须严格单调：{} / {} / {}",
        queued.seq,
        started.seq,
        finished.seq
    );
    assert_eq!(
        lifecycle_of(&finished.payload)
            .expect("生命周期事件")
            .run
            .state,
        ScriptRunState::Exited,
        "受控桩应干净退出"
    );

    let inspected = expect_ok(rpc(
        &state,
        "script-inspect",
        RpcCommand::InspectScript(InspectScriptRequest {
            run_id: run_id.clone(),
        }),
    ));
    match inspected {
        RpcResultData::ManagedScript(ScriptCommandResult::Snapshot(snapshot)) => {
            assert_eq!(snapshot.state, ScriptRunState::Exited);
            assert_eq!(snapshot.exit_code, Some(0));
            assert_eq!(snapshot.workspace_id, workspace_id);
        }
        other => panic!("期望运行快照，实际 {other:?}"),
    }

    // 已收敛的运行再次 Stop 是幂等回执，不产生新事件。
    let before_stop = state.latest_seq().expect("事件序号");
    let stopped = expect_ok(rpc(
        &state,
        "script-stop",
        RpcCommand::StopScript(StopScriptRequest {
            run_id: run_id.clone(),
            force: false,
        }),
    ));
    match stopped {
        RpcResultData::ManagedScript(ScriptCommandResult::Snapshot(snapshot)) => {
            assert_eq!(snapshot.state, ScriptRunState::Exited);
        }
        other => panic!("期望幂等停止快照，实际 {other:?}"),
    }
    assert_eq!(
        state.latest_seq().expect("事件序号"),
        before_stop,
        "幂等停止不得重复下发生命周期事件"
    );

    // 事件只经订阅通道下发：订阅前发生的事件不会回放给新订阅者。
    let mut late = state.subscribe_events();
    assert!(late.try_recv().is_err(), "新订阅者不得收到订阅前发生的事件");
}

// ---------------------------------------------------------------------------
// 5. 受控 PTY：RPC 分片输出序号单调 + 关闭事件
// ---------------------------------------------------------------------------

#[tokio::test]
async fn controlled_pty_rpc_streams_sequenced_output_chunks() {
    let data = TempDir::new().expect("数据目录");
    let root = TempDir::new().expect("工作区目录");
    // 输出刻意跨越多个 16 KiB 分片边界。
    let expected: String = "终端输出🙂".repeat(3_000);
    assert!(expected.len() > PTY_OUTPUT_CHUNK_MAX_BYTES * 2);
    let state = open_state_with(
        Some(&data),
        [DaemonFeature::ControlledPty],
        expected.clone().into_bytes(),
    );
    let workspace_id = register_workspace(&state, root.path());

    let mut rx = state.subscribe_events();
    let opened = expect_ok(rpc(
        &state,
        "pty-open",
        RpcCommand::OpenPty(open_pty_request()),
    ));
    let session = match opened {
        RpcResultData::ControlledPty(PtyCommandResult::Opened(response)) => response.session,
        other => panic!("期望会话已打开，实际 {other:?}"),
    };
    assert_eq!(session.workspace_id, workspace_id);
    assert_eq!(session.size, PtySize::new(80, 24).expect("尺寸"));
    assert_ne!(
        session.state,
        PtySessionState::Failed,
        "内存假后端不得把会话判为失败"
    );

    let mut chunks: Vec<PtyOutputChunk> = Vec::new();
    loop {
        let envelope = next_event(&mut rx, |payload| {
            pty_event_of(payload).is_some_and(|event| matches!(event, PtyEvent::Output(_)))
        })
        .await;
        let Some(PtyEvent::Output(chunk)) = pty_event_of(&envelope.payload) else {
            unreachable!("已按 Output 过滤");
        };
        assert_eq!(chunk.pty_id, session.pty_id, "分片必须归属同一会话");
        assert_eq!(
            chunk.sequence,
            u64::try_from(chunks.len()).expect("分片序号"),
            "分片序号必须从 0 起严格递增"
        );
        let is_last = chunk.end_of_stream;
        chunks.push(chunk);
        if is_last {
            break;
        }
    }
    assert!(chunks.len() >= 3, "跨分片输出必须被切成多片");
    for chunk in &chunks {
        assert!(
            chunk.data.byte_len() <= PTY_OUTPUT_CHUNK_MAX_BYTES,
            "分片不得超出字节预算"
        );
    }
    let replayed: String = chunks
        .iter()
        .map(|chunk| chunk.data.as_str().to_owned())
        .collect();
    assert_eq!(replayed, expected, "分片必须可无损重组");

    let exited = next_event(&mut rx, |payload| {
        pty_event_of(payload).is_some_and(|event| matches!(event, PtyEvent::Exited { .. }))
    })
    .await;
    match pty_event_of(&exited.payload) {
        Some(PtyEvent::Exited {
            pty_id,
            last_sequence,
            ..
        }) => {
            assert_eq!(pty_id, session.pty_id);
            assert_eq!(
                last_sequence,
                u64::try_from(chunks.len() - 1).expect("末片序号"),
                "退出事件必须回报末片序号，便于客户端校验漏帧"
            );
        }
        other => panic!("期望退出事件，实际 {other:?}"),
    }

    // 语义变更（资源治理阶段 2，P0-2）：自然退出后会话进入终态并退出容量计数，
    // 后续写入必须是明确的冲突错误，而不是像旧实现那样写进已死 shell 被静默接受。
    // 修复 #184 后，本断言不再依赖「终态事件是否早于摘表」：终态会话无论仍在活动表
    // 还是只剩墓碑，都按同一口径返回 Conflict；文末的固定桩把该窗口钉成确定性时点。
    let written = error_of(rpc(
        &state,
        "pty-write",
        RpcCommand::WritePty(WritePtyRequest {
            pty_id: session.pty_id.clone(),
            data: PtyInputData::try_from("echo hi".to_owned()).expect("输入"),
        }),
    ));
    assert_eq!(written.code, ErrorCode::Conflict, "已结束会话必须拒绝写入");
    assert!(
        written.summary_zh.contains("已结束"),
        "拒绝原因需说明会话已结束，实际：{}",
        written.summary_zh
    );

    // 同上：终态会话不再接受尺寸变更。
    let resized = error_of(rpc(
        &state,
        "pty-resize",
        RpcCommand::ResizePty(ResizePtyRequest {
            pty_id: session.pty_id.clone(),
            size: PtySize::new(120, 40).expect("合法尺寸"),
        }),
    ));
    assert_eq!(
        resized.code,
        ErrorCode::Conflict,
        "已结束会话必须拒绝调整尺寸"
    );

    let closed = expect_ok(rpc(
        &state,
        "pty-close",
        RpcCommand::ClosePty(soxu_protocol::ClosePtyRequest {
            pty_id: session.pty_id.clone(),
            reason: PtyCloseReason::ClientRequest,
        }),
    ));
    match closed {
        RpcResultData::ControlledPty(PtyCommandResult::Closed(response)) => {
            // 自然退出的会话已进入终态，close 走幂等分支返回既有快照（Exited），
            // 不会把终态改写成 Closed，也不会重复广播 Closed 事件。
            assert!(
                matches!(
                    response.session.state,
                    PtySessionState::Exited | PtySessionState::Closed
                ),
                "关闭回执必须是终态，实际：{:?}",
                response.session.state
            );
        }
        other => panic!("期望关闭回执，实际 {other:?}"),
    }

    // 终态窗口的确定性回归：旧实现（只查活动表）在这里稳定失败。
    assert_terminal_window_rejects_input();
}

// ---------------------------------------------------------------------------
// 6. 调度：RPC 触发与运行结果都经既有信封广播
// ---------------------------------------------------------------------------

#[tokio::test]
async fn schedule_trigger_and_result_are_broadcast_over_rpc() {
    let data = TempDir::new().expect("数据目录");
    let state = open_state_with(Some(&data), [DaemonFeature::Schedules], Vec::new());

    let created = expect_ok(rpc(
        &state,
        "schedule-create",
        RpcCommand::CreateSchedule(interval_schedule_request(3_600, "wire-create")),
    ));
    let schedule = match created {
        RpcResultData::Schedule(ScheduleCommandResult::Created(summary)) => summary,
        other => panic!("期望调度已创建，实际 {other:?}"),
    };

    let mut rx = state.subscribe_events();
    let triggered = expect_ok(rpc(
        &state,
        "schedule-trigger",
        RpcCommand::TriggerSchedule(TriggerScheduleRequest {
            schedule_id: schedule.schedule_id.clone(),
            idempotency_key: IdempotencyKey::try_from("wire-trigger".to_owned()).expect("幂等键"),
        }),
    ));
    let trigger = match triggered {
        RpcResultData::Schedule(ScheduleCommandResult::TriggerAccepted(trigger)) => trigger,
        other => panic!("期望触发已受理，实际 {other:?}"),
    };
    assert_eq!(trigger.schedule_id, schedule.schedule_id);

    let triggered_event = next_event(&mut rx, |payload| {
        schedule_event_of(payload).is_some_and(|event| matches!(event, ScheduleEvent::Triggered(_)))
    })
    .await;
    match schedule_event_of(&triggered_event.payload) {
        Some(ScheduleEvent::Triggered(event)) => {
            assert_eq!(event.run_id, trigger.run_id);
            assert_eq!(event.attempt, 1);
        }
        other => panic!("期望触发事件，实际 {other:?}"),
    }

    let outcome = state
        .finish_schedule_run(schedule_run_result(&schedule.schedule_id, &trigger.run_id))
        .expect("收敛运行结果");
    assert_eq!(outcome, FinishOutcome::Converged, "成功结果应一次收敛");

    let finished_event = next_event(&mut rx, |payload| {
        schedule_event_of(payload)
            .is_some_and(|event| matches!(event, ScheduleEvent::RunFinished(_)))
    })
    .await;
    assert!(
        finished_event.seq > triggered_event.seq,
        "结果事件 seq 必须晚于触发事件"
    );
    match schedule_event_of(&finished_event.payload) {
        Some(ScheduleEvent::RunFinished(result)) => {
            assert_eq!(result.run_id, trigger.run_id);
            assert_eq!(result.outcome, ScheduleRunOutcome::Succeeded);
        }
        other => panic!("期望结果事件，实际 {other:?}"),
    }

    // 宿主驱动的推进口：1 小时周期在本次调用里没有到期项。
    let report = state.tick_schedules(false).expect("推进一次调度");
    assert!(report.is_quiet(), "未到期的调度不得凭空触发：{report:?}");
}

// ---------------------------------------------------------------------------
// 7. WebSocket 订阅者收到 M6 信封；后连客户端不回放历史事件
// ---------------------------------------------------------------------------

async fn spawn_router(state: Arc<DaemonState>) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定临时端口");
    let addr = listener.local_addr().expect("读取本地地址");
    let router = build_router(Arc::clone(&state));
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (addr, handle)
}

async fn ws_connect(addr: SocketAddr) -> WsClient {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("建立 WebSocket 连接");
    let hello = ClientHello {
        client_kind: ClientKind::MobilePwa,
        client_version: "0.1.0".to_owned(),
        protocol_version: PROTOCOL_VERSION,
        after_seq: None,
        device_id: None,
    };
    ws.send(WsMsg::Text(
        serde_json::to_string(&hello).expect("序列化握手").into(),
    ))
    .await
    .expect("发送握手帧");
    let frame = tokio::time::timeout(Duration::from_secs(30), ws.next())
        .await
        .expect("等待握手响应")
        .expect("连接仍可读")
        .expect("握手帧可解码");
    let _: soxu_protocol::ServerHello =
        serde_json::from_str(frame.to_text().expect("握手指令必须是文本帧"))
            .expect("解析守护进程握手");
    ws
}

async fn ws_next_text(ws: &mut WsClient) -> String {
    let frame = tokio::time::timeout(EVENT_TIMEOUT, ws.next())
        .await
        .expect("在限期内收到下行帧")
        .expect("连接仍可读")
        .expect("下行帧可解码");
    frame.to_text().expect("下行帧必须是文本").to_owned()
}

#[tokio::test]
async fn websocket_subscriber_receives_m6_events_while_late_client_gets_none() {
    let data = TempDir::new().expect("数据目录");
    let root = TempDir::new().expect("工作区目录");
    let state = open_state_with(
        Some(&data),
        [DaemonFeature::ControlledPty],
        b"ws-output".to_vec(),
    );
    register_workspace(&state, root.path());
    let (_addr, server) = spawn_router(Arc::clone(&state)).await;
    let mut subscriber = ws_connect(_addr).await;

    // 直接经真实 WebSocket 传输层发一条 M6 RPC，证明接线在传输层落地。
    let request = RpcRequest {
        request_id: "ws-open-pty".to_owned(),
        command: RpcCommand::OpenPty(open_pty_request()),
    };
    subscriber
        .send(WsMsg::Text(
            serde_json::to_string(&request).expect("序列化 RPC").into(),
        ))
        .await
        .expect("发送 RPC 帧");

    let mut observed = Vec::new();
    let mut response_seen = false;
    loop {
        let raw = ws_next_text(&mut subscriber).await;
        let value: serde_json::Value = serde_json::from_str(&raw).expect("下行帧必须是 JSON");
        if value.get("request_id").and_then(serde_json::Value::as_str) == Some("ws-open-pty") {
            let response: RpcResponse = serde_json::from_str(&raw).expect("解析 RPC 响应");
            assert!(response.ok, "WS 上的 M6 RPC 必须成功：{:?}", response.error);
            assert!(matches!(
                response.result,
                Some(RpcResultData::ControlledPty(PtyCommandResult::Opened(_)))
            ));
            response_seen = true;
            continue;
        }
        let envelope: EventEnvelope<DaemonEvent> =
            serde_json::from_str(&raw).expect("下行事件必须是事件信封");
        if let Some(PtyEvent::Output(chunk)) = pty_event_of(&envelope.payload) {
            if let Some(previous) = observed.last() {
                assert!(
                    envelope.seq > *previous,
                    "下行事件 seq 必须严格单调：{} 之后收到 {}",
                    previous,
                    envelope.seq
                );
            }
            let is_last = chunk.end_of_stream;
            observed.push(envelope.seq);
            if is_last && response_seen {
                break;
            }
        }
    }
    assert!(response_seen, "必须收到 M6 RPC 响应帧");
    assert!(!observed.is_empty(), "订阅客户端必须收到 PTY 输出分片");

    // 事件都发生在订阅之后：此时再连的客户端不会被回放历史 M6 事件。
    //
    // 断言按 `seq` 边界而不是「500ms 内事件静默」：PTY 输出结束后的脚本生命周期
    // 事件是真实的新事件，仍可能合法到达；历史重放才是红线。这个写法消除了
    // Windows CI 上因事件仍在飞行而偶发的假失败。
    let barrier = state.latest_seq().expect("读取订阅前的事件边界");
    let mut late = ws_connect(_addr).await;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, late.next()).await {
            Err(_) => break,
            Ok(None) | Ok(Some(Err(_))) => break,
            Ok(Some(Ok(WsMsg::Text(raw)))) => {
                let envelope: EventEnvelope<DaemonEvent> =
                    serde_json::from_str(raw.as_str()).expect("下行事件必须是事件信封");
                if pty_event_of(&envelope.payload).is_some() {
                    assert!(
                        envelope.seq > barrier,
                        "未携带 after_seq 的新连接不得收到历史 M6 事件：seq={} 边界={}",
                        envelope.seq,
                        barrier
                    );
                }
            }
            Ok(Some(Ok(_))) => {}
        }
    }

    server.abort();
}

// ---------------------------------------------------------------------------
// 受控子进程桩：仅由父测试经当前二进制重新执行（L-017）
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Git 只读预览接线（Issue #200）
// ---------------------------------------------------------------------------

use soxu_git::GitProbe;
#[cfg(any(windows, target_os = "linux"))]
use soxu_git::{CheckpointOptions, CheckpointPolicy, CheckpointScope};
use soxu_protocol::{
    CheckpointId, CommitPreviewRequest, ListCheckpointsRequest, RewindPreviewRequest,
    RewindTargetAction, RewindWorktreeTarget,
};

/// Checkpoint 记录编码（`soxu-git` 的 `record::encoding::Reader::id`）要求工作区与会话
/// 标识是 **32 位十六进制**。夹具因此用 32 位十六进制 ID 登记工作区，使真实 Checkpoint
/// 记录能落盘并被预览回读——这与本切片把协议 ID 原样交给 soxu-git 的等口径一致。
const GIT_WORKSPACE_ID: &str = "8620b1e0d5c34f7a9e2f4b6d8c0a1e3f";
const GIT_SESSION_ID: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
const GIT_PROJECT_ID: &str = "prj_git_preview";

/// Git 预览夹具：真实仓库 + 已登记工作区（Checkpoint 记录按平台按需捕获）。
///
/// 与 `soxu-git` 自家夹具同源：真 git 子进程建仓，但只读命令一律带
/// `GIT_OPTIONAL_LOCKS=0`，避免夹具自己刷新 index 把「只读证据」弄脏。
struct GitPreviewFixture {
    // 只靠 Drop 回收临时目录：字段本身不被读取，故以下划线起始避免无用告警。
    _repo_dir: TempDir,
    _data_dir: TempDir,
    repo: std::path::PathBuf,
    state_directory: std::path::PathBuf,
    state: Arc<DaemonState>,
}

impl GitPreviewFixture {
    async fn new() -> Self {
        let repo_dir = TempDir::new().expect("建立 Git 夹具目录");
        let data_dir = TempDir::new().expect("建立宿主数据目录");
        let repo = repo_dir.path().join("repo");
        std::fs::create_dir_all(&repo).expect("建立夹具仓库目录");

        git_ok(&repo, &["init", "--initial-branch=main"]);
        git_ok(&repo, &["config", "user.name", "Fixture"]);
        git_ok(&repo, &["config", "user.email", "fixture@soxu.invalid"]);
        git_ok(&repo, &["config", "core.autocrlf", "false"]);
        std::fs::write(repo.join("note.txt"), b"committed baseline\n").expect("写入夹具文件");
        git_ok(&repo, &["add", "--", "."]);
        git_ok(&repo, &["commit", "-m", "fixture"]);

        let state = open_state(Some(&data_dir));
        register_workspace_with(&state, &repo, GIT_WORKSPACE_ID, GIT_PROJECT_ID);
        let state_directory = data_dir.path().join(soxu_daemon::state::GIT_STATE_DIR_NAME);
        assert!(
            state_directory.is_dir(),
            "守护进程启动时必须准备好 Git 操作状态目录：{}",
            state_directory.display()
        );

        Self {
            _repo_dir: repo_dir,
            _data_dir: data_dir,
            repo,
            state_directory,
            state,
        }
    }

    /// 捕获真实 Checkpoint 记录并返回其 ID（捕获发生在工作树改动之前）。
    ///
    /// `soxu-git` 的 Checkpoint / Rewind 能力只在 linux / windows 提供稳定句柄锚定；
    /// 其余平台 `platform_observation` 直接回 `UnsupportedPlatform`，因此本方法只在
    /// 受支持平台编译，MAC 专用用例另行断言那条平台策略。
    #[cfg(any(windows, target_os = "linux"))]
    async fn capture_checkpoint(&self) -> String {
        self.capture_checkpoint_at(1).await.checkpoint_id
    }

    /// 指定轮次的抓取：列表排序证据需要真实不同的 `turn_index`。
    #[cfg(any(windows, target_os = "linux"))]
    async fn capture_checkpoint_at(&self, turn_index: u32) -> soxu_git::CheckpointRecord {
        let probe = GitProbe::discover().expect("定位夹具 Git");
        let options = CheckpointOptions {
            state_directory: self.state_directory.clone(),
            scope: CheckpointScope::from_ids(GIT_WORKSPACE_ID, GIT_SESSION_ID)
                .expect("受控作用域标识合法"),
            turn_index,
            policy: CheckpointPolicy::default(),
        };
        probe
            .capture_checkpoint(&self.repo, &options)
            .await
            .expect("捕获夹具 Checkpoint")
    }

    /// 制造 Checkpoint / HEAD 之后的工作树改动，作为预览必须描述的差异。
    fn write_note(&self, content: &[u8]) {
        std::fs::write(self.repo.join("note.txt"), content).expect("改动夹具文件");
    }

    fn list_request(&self, session_id: &str) -> ListCheckpointsRequest {
        ListCheckpointsRequest {
            workspace_id: GIT_WORKSPACE_ID.to_owned(),
            session_id: session_id.to_owned(),
        }
    }

    fn rewind_request(&self, actions: Vec<RewindTargetAction>) -> RewindPreviewRequest {
        RewindPreviewRequest {
            workspace_id: GIT_WORKSPACE_ID.to_owned(),
            session_id: GIT_SESSION_ID.to_owned(),
            actions,
        }
    }

    fn commit_request(&self, selected: Vec<&str>) -> CommitPreviewRequest {
        CommitPreviewRequest {
            workspace_id: GIT_WORKSPACE_ID.to_owned(),
            selected_paths: selected.into_iter().map(str::to_owned).collect(),
            message: "夹具提交".to_owned(),
        }
    }

    fn snapshot(&self) -> Vec<(String, Vec<u8>)> {
        repository_snapshot(&self.repo)
    }

    /// 状态目录里不得留下 Rewind 预览的占位 index。
    fn preview_leftovers(&self) -> Vec<String> {
        std::fs::read_dir(&self.state_directory)
            .expect("列举 Git 操作状态目录")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("preview-"))
            .collect()
    }
}

fn checkpoint_action(checkpoint_id: &str) -> Vec<RewindTargetAction> {
    vec![RewindTargetAction::RestoreWorktree {
        target: RewindWorktreeTarget::Checkpoint {
            checkpoint_id: CheckpointId(checkpoint_id.to_owned()),
        },
    }]
}

/// 夹具 Git 可执行文件：纯子进程调用，与平台能力无关，因此不参与 Checkpoint 门控。
fn git_program() -> std::path::PathBuf {
    GitProbe::discover()
        .expect("夹具依赖本机 Git")
        .program()
        .to_path_buf()
}

fn git_output(repo: &Path, args: &[&str]) -> std::process::Output {
    let mut command = std::process::Command::new(git_program());
    command.current_dir(repo);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        // 只读快照与预览同口径：不允许重新写入 index 的 stat 缓存。
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .expect("运行夹具 Git")
}

fn git_ok(repo: &Path, args: &[&str]) -> Vec<u8> {
    let output = git_output(repo, args);
    assert!(
        output.status.success(),
        "{args:?} 失败：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// 只读快照：HEAD、主 index、工作树、refs 与对象库计数。
fn repository_snapshot(repo: &Path) -> Vec<(String, Vec<u8>)> {
    let commands: [(&str, &[&str]); 5] = [
        ("head_oid", &["rev-parse", "HEAD"]),
        (
            "refs",
            &["for-each-ref", "--format=%(refname) %(objectname)"],
        ),
        (
            "status",
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
            ],
        ),
        ("objects", &["count-objects", "-v"]),
        ("index_listing", &["ls-files", "--stage", "-z"]),
    ];
    let mut snapshot: Vec<(String, Vec<u8>)> = commands
        .into_iter()
        .map(|(label, args)| (label.to_owned(), git_ok(repo, args)))
        .collect();
    for (label, path) in [
        ("dot_git_head", ".git/HEAD"),
        ("index_bytes", ".git/index"),
        ("worktree_note", "note.txt"),
    ] {
        snapshot.push((
            label.to_owned(),
            std::fs::read(repo.join(path)).expect("读取只读快照字节"),
        ));
    }
    snapshot
}

fn blockers_of(error: &ActionableError) -> Vec<serde_json::Value> {
    let detail = error
        .diagnostic_detail
        .as_deref()
        .expect("冲突必须保留 blockers 诊断");
    let value: serde_json::Value = serde_json::from_str(detail).expect("blockers 诊断应为 JSON");
    value
        .get("blockers")
        .and_then(|blockers| blockers.as_array())
        .cloned()
        .expect("blockers 诊断必须携带数组")
}

/// 结构化提交预览：真实仓库返回计划、阻断为空，仓库字节前后一致。
#[tokio::test]
async fn git_commit_preview_rpc_returns_plan_without_touching_repository() {
    let fixture = GitPreviewFixture::new().await;
    fixture.write_note(b"changed after commit\n");
    let before = fixture.snapshot();

    let commit = expect_ok(rpc(
        &fixture.state,
        "preview_structured_commit",
        RpcCommand::PreviewStructuredCommit(fixture.commit_request(vec!["note.txt"])),
    ));
    let RpcResultData::StructuredCommitPreviewed(plan) = commit else {
        panic!("preview_structured_commit 必须返回 StructuredCommitPreviewed，实际 {commit:?}");
    };
    assert!(plan.blockers.is_empty(), "干净夹具不得有阻断");
    assert_eq!(plan.workspace_id, GIT_WORKSPACE_ID);
    assert!(!plan.plan_digest.is_empty(), "预览必须给出可复算的计划摘要");
    assert_eq!(plan.selected_paths, vec!["note.txt".to_owned()]);
    assert!(
        plan.files.iter().any(|file| file.change.path == "note.txt"),
        "预览必须逐个列出选中文件：{plan:?}"
    );
    assert!(!plan.parent_oid.is_empty(), "干净夹具必须绑定父提交");
    assert!(plan.target_branch_ref.starts_with("refs/heads/"));

    assert_eq!(
        fixture.snapshot(),
        before,
        "只读预览不得改动 HEAD、主 index、工作树、refs 或对象库"
    );
    assert!(
        fixture.preview_leftovers().is_empty(),
        "预览不得在状态目录留下占位 index：{:?}",
        fixture.preview_leftovers()
    );
}

/// Rewind 预览：真实 Checkpoint 记录返回计划、阻断为空，仓库字节前后一致。
///
/// 只在 `soxu-git` 提供 Checkpoint / Rewind 能力的平台编译（linux / windows）。
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn git_rewind_preview_rpc_returns_plan_without_touching_repository() {
    let fixture = GitPreviewFixture::new().await;
    let checkpoint_id = fixture.capture_checkpoint().await;
    fixture.write_note(b"changed after checkpoint\n");
    let before = fixture.snapshot();

    let rewind = expect_ok(rpc(
        &fixture.state,
        "preview_rewind",
        RpcCommand::PreviewRewind(fixture.rewind_request(checkpoint_action(&checkpoint_id))),
    ));
    let RpcResultData::RewindPreviewed(plan) = rewind else {
        panic!("preview_rewind 必须返回 RewindPreviewed，实际 {rewind:?}");
    };
    assert!(plan.blockers.is_empty(), "干净夹具不得有阻断");
    assert_eq!(plan.workspace_id, GIT_WORKSPACE_ID);
    assert_eq!(plan.session_id, GIT_SESSION_ID);
    assert!(!plan.plan_digest.is_empty(), "预览必须给出可复算的计划摘要");
    assert_eq!(plan.actions.len(), 1);
    assert!(
        plan.worktree_changes
            .iter()
            .any(|change| change.change.path == "note.txt"),
        "预览必须描述 Checkpoint 之后被改动的路径：{plan:?}"
    );

    assert_eq!(
        fixture.snapshot(),
        before,
        "只读预览不得改动 HEAD、主 index、工作树、refs 或对象库"
    );
    assert!(
        fixture.preview_leftovers().is_empty(),
        "预览不得在状态目录留下占位 index：{:?}",
        fixture.preview_leftovers()
    );
}

/// 平台策略：Checkpoint / Rewind 只在 linux / windows 提供稳定句柄锚定。
///
/// 其余平台必须显式回 `Unsupported` 三要素，而不是误导性地提示「目标不存在」。
#[cfg(not(any(windows, target_os = "linux")))]
#[tokio::test]
async fn git_rewind_preview_reports_unsupported_platform() {
    let fixture = GitPreviewFixture::new().await;
    let error = error_of(rpc(
        &fixture.state,
        "preview_rewind",
        RpcCommand::PreviewRewind(
            fixture.rewind_request(checkpoint_action("0123456789abcdef0123456789abcdef")),
        ),
    ));
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(error.impact_scope_zh.contains("未执行"));
}

/// 未知工作区 → `NotFound`；空选中集 → `ValidationFailed`（均不触达 Git 写入面）。
#[tokio::test]
async fn git_preview_rpc_rejects_unknown_workspace_and_empty_selection() {
    let fixture = GitPreviewFixture::new().await;

    for (request_id, command) in [
        (
            "preview_rewind",
            RpcCommand::PreviewRewind(RewindPreviewRequest {
                workspace_id: "wks_unknown".to_owned(),
                session_id: GIT_SESSION_ID.to_owned(),
                actions: checkpoint_action("0123456789abcdef0123456789abcdef"),
            }),
        ),
        (
            "preview_structured_commit",
            RpcCommand::PreviewStructuredCommit(CommitPreviewRequest {
                workspace_id: "wks_unknown".to_owned(),
                selected_paths: vec!["note.txt".to_owned()],
                message: "夹具提交".to_owned(),
            }),
        ),
    ] {
        let error = error_of(rpc(&fixture.state, request_id, command));
        assert_eq!(error.code, ErrorCode::NotFound, "{request_id}：未知工作区");
        assert!(!error.impact_scope_zh.is_empty());
    }

    for (request_id, command) in [
        (
            "preview_rewind",
            RpcCommand::PreviewRewind(fixture.rewind_request(Vec::new())),
        ),
        (
            "preview_structured_commit",
            RpcCommand::PreviewStructuredCommit(fixture.commit_request(Vec::new())),
        ),
    ] {
        let error = error_of(rpc(&fixture.state, request_id, command));
        assert_eq!(
            error.code,
            ErrorCode::ValidationFailed,
            "{request_id}：空选中集属于非法请求"
        );
        assert!(error.impact_scope_zh.contains("未执行"));
    }

    // 非法请求不得惊扰仓库：状态目录仍无预览残留。
    assert!(fixture.preview_leftovers().is_empty());
}

/// 仓库阻断 → `Conflict` 且 blockers 非空（detached HEAD 真相）。
#[tokio::test]
async fn git_preview_rpc_reports_detached_head_as_conflict() {
    let fixture = GitPreviewFixture::new().await;
    fixture.write_note(b"changed before detach\n");
    git_ok(&fixture.repo, &["checkout", "--detach"]);

    let error = error_of(rpc(
        &fixture.state,
        "preview_structured_commit",
        RpcCommand::PreviewStructuredCommit(fixture.commit_request(vec!["note.txt"])),
    ));
    assert_eq!(
        error.code,
        ErrorCode::Conflict,
        "detached HEAD 属于仓库阻断"
    );
    let blockers = blockers_of(&error);
    assert!(!blockers.is_empty(), "冲突必须保留逐条阻断项");
    assert!(
        blockers
            .iter()
            .any(|blocker| blocker["code"] == "validation_failed"),
        "detached HEAD 的阻断码必须保留：{blockers:?}"
    );

    // 阻断路径不得留下任何写入痕迹。
    assert!(fixture.preview_leftovers().is_empty());
    let head = String::from_utf8_lossy(&git_ok(&fixture.repo, &["rev-parse", "HEAD"])).into_owned();
    assert!(
        head.trim().len() >= 40,
        "detached HEAD 必须仍指向原提交：{head}"
    );
}

/// Checkpoint 列表（#207）：同一会话的三条记录按轮次升序返回，字段与记录一致。
///
/// 只读证据：列举前后 HEAD、主 index、工作树、refs 与对象库计数完全一致。
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn git_checkpoint_list_rpc_returns_records_in_turn_order() {
    let fixture = GitPreviewFixture::new().await;
    // 捕获顺序故意打乱，升序只能由 (turn_index, created_at) 给出。
    let third = fixture.capture_checkpoint_at(3).await;
    let first = fixture.capture_checkpoint_at(1).await;
    let second = fixture.capture_checkpoint_at(2).await;
    // 损坏记录：目录里放一条无法解码的 record，列表必须跳过它而不是整次失败。
    let corrupt = fixture.state_directory.join("corrupt-operation");
    std::fs::create_dir(&corrupt).expect("建立损坏操作目录");
    std::fs::write(corrupt.join("record"), b"SOXU-CKPT\0truncated").expect("写入损坏记录");

    let before = fixture.snapshot();
    let listed = expect_ok(rpc(
        &fixture.state,
        "list_checkpoints",
        RpcCommand::ListCheckpoints(fixture.list_request(GIT_SESSION_ID)),
    ));
    let RpcResultData::CheckpointsListed(result) = listed else {
        panic!("list_checkpoints 必须返回 CheckpointsListed，实际 {listed:?}");
    };
    assert_eq!(result.workspace_id, GIT_WORKSPACE_ID);
    assert_eq!(result.session_id, GIT_SESSION_ID);
    assert_eq!(
        result.checkpoints.len(),
        3,
        "只返回已发布且作用域匹配的记录：损坏记录不得混入，也不得让整次列表失败"
    );
    assert_eq!(
        result
            .checkpoints
            .iter()
            .map(|checkpoint| checkpoint.turn_index)
            .collect::<Vec<_>>(),
        vec![1, 2, 3],
        "必须按轮次升序"
    );
    for (summary, record) in result.checkpoints.iter().zip([&first, &second, &third]) {
        assert_eq!(summary.checkpoint_id.0, record.checkpoint_id, "ID 必须一致");
        assert_eq!(summary.workspace_id, record.workspace_id);
        assert_eq!(summary.session_id, record.session_id);
        assert_eq!(summary.parent_oid, record.parent_oid);
        assert_eq!(summary.worktree_tree_oid, record.worktree_tree_oid);
        assert_eq!(summary.commit_oid, record.commit_oid);
        assert_eq!(summary.turn_index, record.turn_index);
        assert_eq!(summary.changed_files, record.changed_files);
        assert_eq!(
            summary.coverage.tracked_paths as usize,
            record.coverage.included.len(),
            "覆盖摘要必须与记录逐字段一致"
        );
        assert_eq!(
            summary.coverage.omitted_paths as usize,
            record.coverage.omissions.len()
        );
        assert_eq!(
            summary.omissions.len(),
            record.coverage.omissions.len(),
            "遗漏明细条数必须与记录一致"
        );
        assert_eq!(
            summary.state,
            if record.coverage.complete {
                soxu_protocol::CheckpointState::Complete
            } else {
                soxu_protocol::CheckpointState::Incomplete
            }
        );
        assert_eq!(
            summary.created_at,
            chrono::DateTime::parse_from_rfc3339(&record.created_at)
                .expect("记录创建时间")
                .with_timezone(&chrono::Utc),
            "创建时间必须与记录一致"
        );
    }

    assert_eq!(
        fixture.snapshot(),
        before,
        "只读列举不得改动 HEAD、主 index、工作树、refs 或对象库"
    );
    assert!(
        fixture.preview_leftovers().is_empty(),
        "列举不得在状态目录留下占位文件"
    );
}

/// Checkpoint 列表（#207）：空目录回空列表，未知工作区先命中 `NotFound`。
#[tokio::test]
async fn git_checkpoint_list_rpc_is_scoped_and_reports_unknown_workspace() {
    let fixture = GitPreviewFixture::new().await;
    // 尚未捕获任何记录 → 空列表（不是错误）。
    let empty = expect_ok(rpc(
        &fixture.state,
        "list_checkpoints",
        RpcCommand::ListCheckpoints(fixture.list_request(GIT_SESSION_ID)),
    ));
    let RpcResultData::CheckpointsListed(empty) = empty else {
        panic!("list_checkpoints 必须返回 CheckpointsListed，实际 {empty:?}");
    };
    assert!(
        empty.checkpoints.is_empty(),
        "空状态目录必须返回空列表：{empty:?}"
    );

    let error = error_of(rpc(
        &fixture.state,
        "list_checkpoints",
        RpcCommand::ListCheckpoints(ListCheckpointsRequest {
            workspace_id: "wks_unknown".to_owned(),
            session_id: GIT_SESSION_ID.to_owned(),
        }),
    ));
    assert_eq!(error.code, ErrorCode::NotFound, "未知工作区必须回 NotFound");
    assert!(!error.impact_scope_zh.is_empty());

    // 会话隔离：只有本会话的记录出现在本会话的列表里。
    #[cfg(any(windows, target_os = "linux"))]
    {
        let _ = fixture.capture_checkpoint().await;
        let other = expect_ok(rpc(
            &fixture.state,
            "list_checkpoints",
            RpcCommand::ListCheckpoints(fixture.list_request("ffffffffffffffffffffffffffffffff")),
        ));
        let RpcResultData::CheckpointsListed(other) = other else {
            panic!("list_checkpoints 必须返回 CheckpointsListed，实际 {other:?}");
        };
        assert!(
            other.checkpoints.is_empty(),
            "其它会话的记录不得混入：{other:?}"
        );

        let own = expect_ok(rpc(
            &fixture.state,
            "list_checkpoints",
            RpcCommand::ListCheckpoints(fixture.list_request(GIT_SESSION_ID)),
        ));
        let RpcResultData::CheckpointsListed(own) = own else {
            panic!("list_checkpoints 必须返回 CheckpointsListed，实际 {own:?}");
        };
        assert_eq!(own.checkpoints.len(), 1, "本会话必须看到自己的记录");
    }
}

/// 未声明 `git_write` 时写入口必须 fail-closed 回 `Unsupported` 三要素。
#[test]
fn git_execute_rpc_requires_git_write_capability() {
    let state = open_state(None);
    let rewind_ticket = serde_json::json!({
        "operation_id": "op-1",
        "workspace_id": GIT_WORKSPACE_ID,
        "session_id": GIT_SESSION_ID,
        "approved_actions": [],
        "plan_digest": "plan-1",
        "idempotency_key": "attempt-1",
        "expires_at": "2026-11-26T12:00:00Z"
    });
    let commit_ticket = serde_json::json!({
        "operation_id": "op-2",
        "workspace_id": GIT_WORKSPACE_ID,
        "selected_paths": ["note.txt"],
        "plan_digest": "plan-2",
        "idempotency_key": "attempt-2",
        "expires_at": "2026-11-26T12:00:00Z"
    });
    for (request_id, params) in [
        ("execute_rewind", rewind_ticket),
        ("execute_structured_commit", commit_ticket),
    ] {
        let command = serde_json::from_value::<RpcCommand>(
            serde_json::json!({"method": request_id, "params": params}),
        )
        .expect("解析 Git 写入口命令");
        let error = error_of(rpc(&state, request_id, command));
        assert_eq!(error.code, ErrorCode::Unsupported, "{request_id}");
        assert!(
            error.summary_zh.contains("git_write") || error.summary_zh.contains("受控 Git 写入"),
            "{request_id}: {}",
            error.summary_zh
        );
        assert!(!error.impact_scope_zh.is_empty());
        assert!(!error.remediation_zh.is_empty());
    }
}

#[test]
#[ignore = "受控子进程桩：仅由父测试经当前二进制重新执行"]
fn stub_child_exits_cleanly() {}
