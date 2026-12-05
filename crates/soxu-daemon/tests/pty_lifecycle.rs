//! 受控 PTY 生命周期闭环回归（Issue #161 / 资源治理阶段 2）。
//!
//! 覆盖四类证据：
//! 1. 容量原子化：并发 `open` ×16 只有 `PTY_MAX_SESSIONS` 个成功，且失败请求**不派生进程**；
//! 2. 终态即释放：自然退出的会话立即归还容量，活动表为空、墓碑有界；
//! 3. 幂等与可诊断：重复 `close` 幂等，已回收会话的 `snapshot` 返回明确终态；
//! 4. 关停与周期维护：`shutdown` 关闭全部会话并有界等待输出泵收敛，维护任务回收空闲
//!    会话与过期墓碑；
//! 5. 常态终态归集：终态会话的泵线程句柄经非阻塞移交到回收器，短会话逐个 `join`
//!    完成，阻塞泵只在窗口内等待并登记超时，宿主关停时回收线程被 join。
//!
//! 进程树证据边界：Windows 专项用例同时断言 Job `active_processes == 0` 的 E3 报告；
//! Job 关闭开关用旧 taskkill 路径作对照。Unix 侧的组信号收敛由 CI（Linux）覆盖。

#[cfg(any(windows, target_os = "linux"))]
use soxu_core::TerminationEvidence;
use soxu_daemon::pty::{
    PTY_IDLE_TIMEOUT, PTY_MAX_SESSIONS, PTY_PUMP_JOIN_GRACE, PTY_PUMP_REAP_GRACE,
    PTY_TOMBSTONE_MAX, PTY_TOMBSTONE_TTL, PtyBackend, PtyChild, PtyControl, PtyEventSink, PtyHost,
    PtyMaintenanceReport, PtySpawnSpec,
};
use soxu_daemon::scripts::FeatureGate;
use soxu_protocol::{
    ActionableError, DaemonFeature, ErrorCode, OpenPtyRequest, PtyCloseReason, PtyEnvPolicy,
    PtyEvent, PtyExitStatus, PtyInputData, PtySessionId, PtySessionState, PtySize,
    PtyWorkdirPolicy,
};
#[cfg(windows)]
use std::io::Write;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<PtyEvent>>,
}

impl RecordingSink {
    #[cfg(windows)]
    fn text(&self) -> String {
        self.events
            .lock()
            .expect("事件锁")
            .iter()
            .filter_map(|event| match event {
                PtyEvent::Output(chunk) => Some(chunk.data.as_str().to_owned()),
                _ => None,
            })
            .collect()
    }

    /// 全部输出分片的 `(sequence, end_of_stream, 文本)`（#323 序号单调性断言用）。
    #[cfg(windows)]
    fn output_chunks(&self) -> Vec<(u64, bool, String)> {
        self.events
            .lock()
            .expect("事件锁")
            .iter()
            .filter_map(|event| match event {
                PtyEvent::Output(chunk) => Some((
                    chunk.sequence,
                    chunk.end_of_stream,
                    chunk.data.as_str().to_owned(),
                )),
                _ => None,
            })
            .collect()
    }

    fn state_events(&self, predicate: impl Fn(&PtyEvent) -> bool) -> usize {
        self.events
            .lock()
            .expect("事件锁")
            .iter()
            .filter(|event| predicate(event))
            .count()
    }
}

impl PtyEventSink for RecordingSink {
    fn emit(&self, event: PtyEvent) {
        self.events.lock().expect("事件锁").push(event);
    }
}

fn host_with(backend: Arc<dyn PtyBackend>, sink: Arc<RecordingSink>) -> PtyHost {
    PtyHost::new(
        FeatureGate::from_features([DaemonFeature::ControlledPty]),
        sink as Arc<dyn PtyEventSink>,
        backend,
    )
}

fn enabled_host(backend: Arc<dyn PtyBackend>) -> PtyHost {
    host_with(backend, Arc::new(RecordingSink::default()))
}

fn open_request() -> OpenPtyRequest {
    OpenPtyRequest {
        workspace_id: "wks_test".to_owned(),
        size: PtySize::new(100, 30).expect("合法尺寸"),
        workdir: PtyWorkdirPolicy::WorkspaceRoot,
        env_policy: PtyEnvPolicy::default(),
    }
}

fn wait_until(what: &str, predicate: impl FnMut() -> bool) {
    wait_until_within(what, Duration::from_secs(10), predicate);
}

/// 带显式窗口的有界等待（真实 PTY 冷启动在 CI runner 上慢于本机）。
fn wait_until_within(what: &str, timeout: Duration, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !predicate() {
        assert!(
            Instant::now() < deadline,
            "{what} 未在 {}s 内有界到达",
            timeout.as_secs()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 受控 shell 是否为 PowerShell 家族（`powershell.exe` / `pwsh.exe`）。
///
/// 断言必须按实际 shell 分流：`discover()` 在部分环境会解析到 `cmd.exe`，
/// 它的提示符与 `echo` 行为都与 PowerShell 不同，拿 PowerShell 的字面量当硬断言
/// 会把「产品正常」误报成「测试失败」。
#[cfg(windows)]
fn shell_is_powershell(path: &std::path::Path) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    name.contains("powershell") || name.contains("pwsh")
}

/// 保持会话运行的后端：读端阻塞到 `terminate`，用于稳定验证容量与关停语义。
struct HoldOpenBackend {
    spawned: AtomicUsize,
    terminated: Arc<AtomicUsize>,
    gates: Mutex<Vec<Arc<Gate>>>,
    fail_terminate: bool,
}

impl HoldOpenBackend {
    fn new() -> Arc<Self> {
        Self::with_failing_terminate(false)
    }

    /// 终止器报告失败的变体：会话会落 `Failed` 终态，仍必须走同一条句柄归集路径。
    fn with_failing_terminate(fail_terminate: bool) -> Arc<Self> {
        Arc::new(Self {
            spawned: AtomicUsize::new(0),
            terminated: Arc::new(AtomicUsize::new(0)),
            gates: Mutex::new(Vec::new()),
            fail_terminate,
        })
    }

    fn spawned(&self) -> usize {
        self.spawned.load(Ordering::Acquire)
    }

    fn terminated(&self) -> usize {
        self.terminated.load(Ordering::Acquire)
    }
}

impl PtyBackend for HoldOpenBackend {
    fn spawn(&self, _spec: &PtySpawnSpec) -> Result<PtyChild, ActionableError> {
        self.spawned.fetch_add(1, Ordering::AcqRel);
        // 每个会话一份独立闸门：终止一个会话不得让其它会话被动地看到 EOF。
        let gate = Gate::new();
        self.gates.lock().expect("闸门表").push(Arc::clone(&gate));
        Ok(PtyChild {
            reader: Box::new(GatedReader {
                gate: Arc::clone(&gate),
            }),
            writer: Box::new(std::io::sink()),
            control: Arc::new(HoldControl {
                gate,
                terminated: Arc::clone(&self.terminated),
                fail_terminate: self.fail_terminate,
            }),
        })
    }
}

/// 读端闸门：`true` 表示仍然打开（阻塞读），`terminate` 之后转为 EOF。
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            open: Mutex::new(true),
            changed: Condvar::new(),
        })
    }

    fn close(&self) {
        let mut open = self.open.lock().expect("闸门锁");
        *open = false;
        self.changed.notify_all();
    }

    fn is_closed(&self) -> bool {
        !*self.open.lock().expect("闸门锁")
    }
}

struct GatedReader {
    gate: Arc<Gate>,
}

impl Read for GatedReader {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut open = self.gate.open.lock().expect("闸门锁");
        while *open {
            open = self.gate.changed.wait(open).expect("闸门等待");
        }
        Ok(0)
    }
}

struct HoldControl {
    gate: Arc<Gate>,
    terminated: Arc<AtomicUsize>,
    fail_terminate: bool,
}

impl PtyControl for HoldControl {
    fn resize(&self, _size: PtySize) -> Result<(), ActionableError> {
        Ok(())
    }

    fn terminate(&self) -> Result<(), ActionableError> {
        self.terminated.fetch_add(1, Ordering::AcqRel);
        self.gate.close();
        if self.fail_terminate {
            return Err(ActionableError::new(
                ErrorCode::InternalError,
                "终端终止失败（测试夹具）",
                "该请求未改变会话状态之外的任何东西",
                "无需处理：本夹具只用于验证失败终态的归集路径",
            ));
        }
        Ok(())
    }

    fn try_wait(&self) -> Result<Option<PtyExitStatus>, ActionableError> {
        if self.gate.is_closed() {
            return Ok(Some(PtyExitStatus {
                exit_code: Some(0),
                exit_signal: None,
            }));
        }
        Ok(None)
    }
}

/// 派生后立即 EOF 的后端：模拟 shell 自然退出。
struct ImmediateExitBackend;

impl PtyBackend for ImmediateExitBackend {
    fn spawn(&self, _spec: &PtySpawnSpec) -> Result<PtyChild, ActionableError> {
        Ok(PtyChild {
            reader: Box::new(Cursor::new(Vec::new())),
            writer: Box::new(std::io::sink()),
            control: Arc::new(ImmediateControl),
        })
    }
}

struct ImmediateControl;

impl PtyControl for ImmediateControl {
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

fn input(text: &str) -> PtyInputData {
    PtyInputData::try_from(text.to_owned()).expect("合法输入")
}

/// 泵永不收敛的后端：读端阻塞在永不通知的闸门上，对端既不 EOF 也不响应终止。
///
/// 用于验证回收器的有界性：泵线程永久阻塞时，回收必须在窗口内返回并计入
/// `timed_out`，而不是无限期等下去。
struct StuckPumpBackend;

impl PtyBackend for StuckPumpBackend {
    fn spawn(&self, _spec: &PtySpawnSpec) -> Result<PtyChild, ActionableError> {
        Ok(PtyChild {
            reader: Box::new(StuckReader {
                gate: Arc::new((Mutex::new(()), Condvar::new())),
            }),
            writer: Box::new(std::io::sink()),
            control: Arc::new(StuckControl),
        })
    }
}

struct StuckReader {
    gate: Arc<(Mutex<()>, Condvar)>,
}

impl Read for StuckReader {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        let (lock, changed) = &*self.gate;
        let mut guard = lock.lock().expect("闸门锁");
        loop {
            guard = changed.wait(guard).expect("闸门等待");
        }
    }
}

/// 控制面立即回报退出状态：本夹具只让**读端**卡住，不把关闭路径拖进退出轮询窗口。
struct StuckControl;

impl PtyControl for StuckControl {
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
// 1. 容量原子化
// ---------------------------------------------------------------------------

#[test]
fn concurrent_open_is_bounded_by_atomic_capacity() {
    let backend = HoldOpenBackend::new();
    let host = Arc::new(enabled_host(backend.clone()));
    let root = tempfile::tempdir().expect("临时工作区");
    let root = Arc::new(root.path().to_path_buf());
    let barrier = Arc::new(std::sync::Barrier::new(16));

    let mut threads = Vec::new();
    for _ in 0..16 {
        let host = Arc::clone(&host);
        let root = Arc::clone(&root);
        let barrier = Arc::clone(&barrier);
        threads.push(std::thread::spawn(move || {
            barrier.wait();
            host.open(&root, open_request())
        }));
    }
    let results: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().expect("并发线程不得 panic"))
        .collect();

    let accepted = results.iter().filter(|result| result.is_ok()).count();
    let rejected = results
        .iter()
        .filter(|result| {
            result
                .as_ref()
                .is_err_and(|error| error.code == ErrorCode::Conflict)
        })
        .count();
    assert_eq!(
        accepted, PTY_MAX_SESSIONS,
        "并发打开最多成功 {PTY_MAX_SESSIONS} 个"
    );
    assert_eq!(
        rejected,
        16 - PTY_MAX_SESSIONS,
        "超限请求必须返回可诊断上限错误"
    );
    assert_eq!(
        host.live_sessions(),
        PTY_MAX_SESSIONS,
        "活动会话数必须与成功数一致"
    );
    assert_eq!(
        backend.spawned(),
        accepted,
        "被拒绝的请求绝不能派生 shell 进程"
    );

    let report = host.shutdown(PTY_PUMP_JOIN_GRACE);
    assert_eq!(report.requested, PTY_MAX_SESSIONS);
    assert_eq!(report.confirmed, PTY_MAX_SESSIONS);
    assert!(report.unconfirmed.is_empty(), "受控后端必须全部收敛");
    assert_eq!(host.live_sessions(), 0);
}

// ---------------------------------------------------------------------------
// 2. 终态即释放 + 表项有界
// ---------------------------------------------------------------------------

#[test]
fn natural_exit_releases_capacity_and_only_leaves_bounded_tombstones() {
    let host = enabled_host(Arc::new(ImmediateExitBackend));
    let root = tempfile::tempdir().expect("临时工作区");
    let mut last_id = None;
    for round in 0..20u32 {
        let session = host
            .open(root.path(), open_request())
            .unwrap_or_else(|error| panic!("第 {round} 次打开必须成功（容量应已释放）：{error:?}"));
        wait_until("自然退出后活动表清空", || {
            host.live_sessions() == 0
        });
        last_id = Some(session.pty_id);
    }
    let stats = host.table_stats();
    assert_eq!(stats.live, 0, "自然退出的会话不得继续占用活动表");
    assert!(
        stats.tombstones <= PTY_TOMBSTONE_MAX,
        "墓碑必须有界，实际 {} 条",
        stats.tombstones
    );

    let retired = last_id.expect("至少打开过一次");
    let snapshot = host.snapshot(&retired).expect("已回收会话应返回墓碑快照");
    assert_eq!(
        snapshot.state,
        PtySessionState::Exited,
        "自然退出必须保留明确终态"
    );
}

#[test]
fn repeated_open_close_reclaims_every_live_table_entry() {
    let backend = HoldOpenBackend::new();
    let host = enabled_host(backend.clone());
    let root = tempfile::tempdir().expect("临时工作区");

    for _ in 0..100 {
        let session = host.open(root.path(), open_request()).expect("打开会话");
        host.close(&session.pty_id, PtyCloseReason::ClientRequest)
            .expect("关闭会话");
        assert_eq!(host.live_sessions(), 0, "关闭后活动表必须立即摘表");
    }

    assert_eq!(host.table_stats().live, 0, "100 次开关后活动表必须为空");
    assert_eq!(backend.spawned(), 100, "每轮只派生一个会话");
    assert_eq!(backend.terminated(), 100, "每轮只终止一个会话");
}

#[test]
fn tombstones_are_bounded_and_expire_via_maintenance() {
    let host = enabled_host(Arc::new(ImmediateExitBackend));
    let root = tempfile::tempdir().expect("临时工作区");
    for _ in 0..(PTY_TOMBSTONE_MAX + 20) {
        host.open(root.path(), open_request()).expect("打开会话");
        wait_until("活动表清空", || host.live_sessions() == 0);
    }
    assert_eq!(
        host.table_stats().tombstones,
        PTY_TOMBSTONE_MAX,
        "墓碑条数必须被上限截断"
    );

    let report = host.maintain(Instant::now() + PTY_TOMBSTONE_TTL + Duration::from_secs(1));
    assert_eq!(report.expired_tombstones, PTY_TOMBSTONE_MAX);
    assert_eq!(host.table_stats().tombstones, 0, "过期墓碑必须被清理");
}

// ---------------------------------------------------------------------------
// 3. 幂等关闭与可诊断快照
// ---------------------------------------------------------------------------

#[test]
fn close_is_idempotent_and_retired_snapshot_is_terminal() {
    let backend = HoldOpenBackend::new();
    let sink = Arc::new(RecordingSink::default());
    let host = host_with(backend.clone(), Arc::clone(&sink));
    let root = tempfile::tempdir().expect("临时工作区");
    let session = host.open(root.path(), open_request()).expect("打开会话");

    let first = host
        .close(&session.pty_id, PtyCloseReason::ClientRequest)
        .expect("首次关闭");
    let second = host
        .close(&session.pty_id, PtyCloseReason::ClientRequest)
        .expect("重复关闭必须幂等");
    assert_eq!(first.state, PtySessionState::Closed);
    assert_eq!(second.state, PtySessionState::Closed);
    assert_eq!(host.live_sessions(), 0);
    assert_eq!(backend.terminated(), 1, "重复关闭不得重复终止进程");
    assert_eq!(host.table_stats().tombstones, 1);

    let snapshot = host
        .snapshot(&session.pty_id)
        .expect("已回收会话的快照必须返回明确终态而不是内部错误");
    assert_eq!(snapshot.state, PtySessionState::Closed);
    assert_eq!(snapshot.pty_id, session.pty_id);

    let error = host
        .write(&session.pty_id, input("ls\n"))
        .expect_err("已结束会话必须拒绝写入");
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(
        error.summary_zh.contains("已结束"),
        "错误摘要必须说明会话已结束：{}",
        error.summary_zh
    );

    let unknown = PtySessionId::try_from("pty_99999999".to_owned()).expect("会话标识");
    assert_eq!(
        host.snapshot(&unknown).expect_err("未知会话必须报错").code,
        ErrorCode::NotFound
    );
    let _ = &sink;
}

// ---------------------------------------------------------------------------
// 4. 周期维护
// ---------------------------------------------------------------------------

#[test]
fn maintenance_reaps_idle_sessions_into_tombstones() {
    let host = enabled_host(HoldOpenBackend::new());
    let root = tempfile::tempdir().expect("临时工作区");
    let session = host.open(root.path(), open_request()).expect("打开会话");

    assert_eq!(
        host.maintain(Instant::now()),
        PtyMaintenanceReport::default(),
        "刚打开的会话不得被回收"
    );
    // 空闲回收与墓碑过期共用同一时间基准，这里只验证回收：用一个不越过墓碑 TTL 的
    // 时刻（空闲阈值 900s > TTL 300s，所以直接驱动 `reap_idle` 看快照）。
    let reaped = host.reap_idle(Instant::now() + PTY_IDLE_TIMEOUT + Duration::from_secs(1));
    assert_eq!(reaped, 1);
    assert_eq!(host.live_sessions(), 0);
    assert_eq!(
        host.snapshot(&session.pty_id).expect("墓碑快照").state,
        PtySessionState::Closed
    );
    // 超过墓碑 TTL 的维护必须把墓碑一并清掉，不留下无界表项。
    let report = host.maintain(Instant::now() + PTY_TOMBSTONE_TTL + Duration::from_secs(1));
    assert_eq!(report.expired_tombstones, 1);
    assert_eq!(host.table_stats().tombstones, 0);
}

// ---------------------------------------------------------------------------
// 5. 关停收敛
// ---------------------------------------------------------------------------

/// 宿主释放（daemon 退出）时必须兜底关闭仍活动的会话。
#[test]
fn dropping_host_closes_live_sessions() {
    let backend = HoldOpenBackend::new();
    let root = tempfile::tempdir().expect("临时工作区");
    {
        let host = enabled_host(backend.clone());
        let _session = host.open(root.path(), open_request()).expect("打开会话");
    }
    assert_eq!(backend.terminated(), 1, "宿主释放必须终止仍活动的 shell");
}

#[test]
fn shutdown_closes_every_session_and_reports_convergence() {
    let backend = HoldOpenBackend::new();
    let sink = Arc::new(RecordingSink::default());
    let host = host_with(backend.clone(), Arc::clone(&sink));
    let root = tempfile::tempdir().expect("临时工作区");
    let mut opened = Vec::new();
    for _ in 0..3 {
        opened.push(
            host.open(root.path(), open_request())
                .expect("打开会话")
                .pty_id,
        );
    }

    let report = host.shutdown(PTY_PUMP_JOIN_GRACE);
    assert_eq!(report.requested, 3);
    assert_eq!(report.confirmed, 3);
    assert!(report.unconfirmed.is_empty(), "受控后端必须全部收敛");
    assert_eq!(host.live_sessions(), 0);
    assert_eq!(backend.terminated(), 3, "每个会话都必须终止一次");

    for pty_id in opened {
        let snapshot = host.snapshot(&pty_id).expect("关停后仍可查快照");
        assert_eq!(snapshot.state, PtySessionState::Closed);
    }
    assert_eq!(
        sink.state_events(|event| matches!(event, PtyEvent::Closed(_))),
        3,
        "关停必须为每个会话下发一次 Closed"
    );
}

// ---------------------------------------------------------------------------
// 6. 常态终态归集（泵线程句柄回收）
// ---------------------------------------------------------------------------

/// 100 次自然退出后，泵线程句柄必须逐个被回收，而不是随会话 drop 静默 detach。
#[test]
fn pump_reaper_drains_short_sessions() {
    let host = enabled_host(Arc::new(ImmediateExitBackend));
    let root = tempfile::tempdir().expect("临时工作区");
    for round in 0..100u32 {
        host.open(root.path(), open_request())
            .unwrap_or_else(|error| panic!("第 {round} 次打开必须成功（容量应已释放）：{error:?}"));
        wait_until("自然退出后活动表清空", || {
            host.live_sessions() == 0
        });
    }
    wait_until("泵线程句柄全部回收", || {
        let stats = host.pump_reaper_stats();
        stats.pending == 0 && stats.reaped == 100
    });

    let stats = host.pump_reaper_stats();
    assert_eq!(stats.queued, 100, "每个终态会话的句柄都必须入队");
    assert_eq!(stats.reaped, 100, "短会话的泵线程必须全部 join 完成");
    assert_eq!(stats.timed_out, 0, "短会话不得记超时");
    assert_eq!(stats.dropped, 0, "队列未溢出时不得有句柄被 detach");
    assert_eq!(
        stats.reaped + stats.timed_out + stats.dropped,
        stats.queued,
        "每个入队句柄必须有终局结论"
    );
    assert_eq!(host.live_sessions(), 0, "回收器不得复活活动表项");
}

/// 泵永久阻塞时，回收必须在有界窗口内返回并登记 `timed_out`，且不影响关闭结论。
#[test]
fn blocked_pump_is_bounded_and_counted() {
    let host = enabled_host(Arc::new(StuckPumpBackend));
    let root = tempfile::tempdir().expect("临时工作区");
    let session = host.open(root.path(), open_request()).expect("打开会话");

    let started = Instant::now();
    host.close(&session.pty_id, PtyCloseReason::ClientRequest)
        .expect("关闭会话");
    assert!(
        started.elapsed() < PTY_PUMP_REAP_GRACE,
        "关闭路径不得等待泵线程收敛，实际耗时 {:?}",
        started.elapsed()
    );

    wait_until("阻塞泵超时登记", || {
        let stats = host.pump_reaper_stats();
        stats.timed_out >= 1 && stats.pending == 0
    });
    assert!(
        started.elapsed() < PTY_PUMP_REAP_GRACE + Duration::from_secs(2),
        "回收必须在有界窗口内返回，实际耗时 {:?}",
        started.elapsed()
    );

    let stats = host.pump_reaper_stats();
    assert_eq!(stats.queued, 1);
    assert_eq!(stats.timed_out, 1, "阻塞泵必须记为回收超时");
    assert_eq!(stats.reaped, 0, "阻塞泵不得被记成成功回收");
    assert_eq!(stats.dropped, 0, "超时与入队丢弃是不同口径");
    assert_eq!(
        host.snapshot(&session.pty_id).expect("墓碑快照").state,
        PtySessionState::Closed,
        "回收超时不得改变会话终态"
    );
}

/// 终止失败（会话落 `Failed`）也必须走同一条句柄归集路径。
#[test]
fn failed_session_still_hands_off_pump_handle() {
    let backend = HoldOpenBackend::with_failing_terminate(true);
    let host = enabled_host(backend.clone());
    let root = tempfile::tempdir().expect("临时工作区");
    let session = host.open(root.path(), open_request()).expect("打开会话");

    let snapshot = host
        .close(&session.pty_id, PtyCloseReason::ClientRequest)
        .expect("关闭会话");
    assert_eq!(
        snapshot.state,
        PtySessionState::Failed,
        "终止失败必须落 Failed 终态"
    );
    assert_eq!(backend.terminated(), 1);

    wait_until("失败终态句柄被回收", || {
        let stats = host.pump_reaper_stats();
        stats.pending == 0 && stats.reaped == 1
    });
    let stats = host.pump_reaper_stats();
    assert_eq!(stats.queued, 1, "失败路径与关闭路径共用同一条归集链路");
    assert_eq!(stats.timed_out, 0);
    assert_eq!(stats.dropped, 0);
    assert_eq!(host.live_sessions(), 0);
}

/// 宿主关停必须关闭发送端并 join 回收线程：返回后不得残留待回收句柄。
#[test]
fn shutdown_joins_reaper_thread() {
    let host = enabled_host(Arc::new(StuckPumpBackend));
    let root = tempfile::tempdir().expect("临时工作区");
    let retired = host.open(root.path(), open_request()).expect("打开会话");
    host.close(&retired.pty_id, PtyCloseReason::ClientRequest)
        .expect("关闭会话");
    wait_until("阻塞泵超时登记", || {
        let stats = host.pump_reaper_stats();
        stats.timed_out >= 1 && stats.pending == 0
    });

    // 留一个仍在活动表的阻塞会话：关停需同时处理「已有超时句柄」与「关停时才入队」两条路径。
    let live = host.open(root.path(), open_request()).expect("打开会话");
    let started = Instant::now();
    let report = host.shutdown(Duration::from_millis(150));
    assert_eq!(report.requested, 1, "关停只请求仍在活动表的会话");
    assert_eq!(
        report.unconfirmed.len(),
        1,
        "阻塞泵仍按既有口径登记为回收未确认，不因回收器而改写"
    );
    assert_eq!(report.confirmed, 0);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "关停不得被永不收敛的泵卡住，实际耗时 {:?}",
        started.elapsed()
    );

    let stats = host.pump_reaper_stats();
    assert_eq!(stats.pending, 0, "shutdown 返回后不得残留待回收句柄");
    assert_eq!(stats.queued, 2, "两个终态会话的句柄都必须入队");
    assert_eq!(stats.timed_out, 2, "两条路径都不得把阻塞泵记成成功回收");
    assert_eq!(
        stats.reaped + stats.timed_out + stats.dropped,
        stats.queued,
        "每个入队句柄必须有终局结论"
    );
    assert_eq!(host.live_sessions(), 0);
    let _ = live;

    // 幂等：再次关停不得重复入队或重复 join 同一句柄。
    host.shutdown(Duration::from_millis(50));
    assert_eq!(host.pump_reaper_stats(), stats, "重复关停不得改变回收统计");
}

// ---------------------------------------------------------------------------
// 7. 真实后端与进程树证据（仅 Windows）
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn spawn_test_pty(root: &std::path::Path) -> PtyChild {
    use soxu_daemon::pty::PortablePtyBackend;
    let shell = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .expect("Windows SystemRoot")
        .join("System32")
        .join("cmd.exe");
    let backend = PortablePtyBackend::with_shell(shell).expect("cmd.exe 可用");
    backend
        .spawn(&PtySpawnSpec {
            workspace_root: root.to_path_buf(),
            workdir: root.to_path_buf(),
            size: PtySize::new(100, 30).expect("合法尺寸"),
            environment: Vec::new(),
        })
        .expect("PTY shell 启动")
}

#[cfg(windows)]
fn run_and_confirm_pty_command(child: &mut PtyChild, command: &[u8], marker: &str) {
    child
        .writer
        .write_all(b"\x1b[1;1R")
        .expect("回应 ConPTY 光标位置查询");
    std::thread::sleep(Duration::from_millis(800));
    let reader = std::mem::replace(&mut child.reader, Box::new(Cursor::new(Vec::<u8>::new())));
    let (sender, receiver) = std::sync::mpsc::channel();
    let marker_text = marker.to_owned();
    let expected_marker = marker_text.clone();
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut output = Vec::new();
        let mut buffer = [0u8; 1024];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => return,
                Ok(count) => {
                    output.extend_from_slice(&buffer[..count]);
                    if String::from_utf8_lossy(&output).contains(&expected_marker) {
                        let _ = sender.send(());
                        return;
                    }
                }
            }
        }
    });
    child.writer.write_all(command).expect("写入 PTY 命令");
    receiver
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|_| panic!("PTY 命令未输出确认标记 {marker_text}"));
}

#[cfg(windows)]
fn assert_job_empty(child: &PtyChild) {
    let report = child
        .control
        .termination_report()
        .expect("终止必须保存证明报告");
    assert_eq!(
        report.evidence,
        TerminationEvidence::KernelContainerEmpty,
        "{report:?}"
    );
    assert_eq!(report.mechanism.as_str(), "windows_job_object");
    assert!(report.command_succeeded);
    assert_eq!(report.active_processes, Some(0), "E3 必须有内核计数为 0");
    assert!(report.residual_pids.is_empty());
    // 建时竞态（快照里不在 Job 内的后代）不得被静默忽略：要么没有，要么必须带稳定
    // 原因 `snapshot_outside_job` 并把那些 PID 列出来（它们已被逐个直接终止）。
    match report.degraded_reason.as_deref() {
        None => assert!(report.outside_job_pids.is_empty(), "{report:?}"),
        Some("snapshot_outside_job") => {
            assert!(!report.outside_job_pids.is_empty(), "{report:?}");
            for pid in &report.outside_job_pids {
                wait_process_gone(*pid, "快照中不在 Job 内的后代仍存活");
            }
        }
        Some(other) => panic!("双判据成立时不得报未收敛原因 `{other}`：{report:?}"),
    }
}

#[cfg(windows)]
#[test]
fn windows_job_t1_short_command_close_proves_empty_container() {
    let root = tempfile::tempdir().expect("临时工作区");
    let mut child = spawn_test_pty(root.path());
    run_and_confirm_pty_command(&mut child, b"echo SOXU-T1\r\n", "SOXU-T1");
    child.control.terminate().expect("关闭短命令 PTY");
    assert_job_empty(&child);
}

#[cfg(windows)]
#[test]
fn windows_job_t2_cmd_descendant_is_in_kernel_container() {
    let root = tempfile::tempdir().expect("临时工作区");
    let mut child = spawn_test_pty(root.path());
    run_and_confirm_pty_command(
        &mut child,
        b"start /b cmd /c \"echo SOXU-T2-CHILD & ping -n 300 127.0.0.1\"\r\n",
        "SOXU-T2-CHILD",
    );
    child.control.terminate().expect("关闭带后代的 PTY");
    assert_job_empty(&child);
}

#[cfg(windows)]
#[test]
fn windows_job_t6_immediate_close_reports_kernel_result_without_leak() {
    let root = tempfile::tempdir().expect("临时工作区");
    let child = spawn_test_pty(root.path());
    let root_pid = child.control.pid().expect("shell root pid");
    child.control.terminate().expect("spawn 后立即关闭");
    wait_process_gone(root_pid, "立即关闭后 shell 仍存活");
    let report = child.control.termination_report().expect("终止报告");
    assert!(
        matches!(
            report.evidence,
            TerminationEvidence::KernelContainerEmpty | TerminationEvidence::Unverified
        ),
        "不得伪报 E3 或泄漏：{report:?}"
    );
    if report.evidence == TerminationEvidence::KernelContainerEmpty {
        assert!(report.residual_pids.is_empty());
    }
}

#[cfg(windows)]
#[test]
fn windows_job_t7_repeated_real_open_close_reaches_empty_container() {
    let root = tempfile::tempdir().expect("临时工作区");
    for round in 0..100 {
        let child = spawn_test_pty(root.path());
        child
            .control
            .terminate()
            .unwrap_or_else(|error| panic!("第 {round} 轮关闭失败：{error}"));
        assert_job_empty(&child);
    }
}

/// Windows：真实进程表快照必须记录后代身份 `(pid, start_time)`，且不把 PID 复用当残留。
///
/// 这是双判据里「最近快照」半场的真实路径回归（合成快照与失败注入由
/// `cargo test -p soxu-core process_` 覆盖）。
#[cfg(windows)]
#[test]
fn windows_snapshot_records_real_descendant_identity() {
    use soxu_core::ProcessSnapshot;

    let mut child = std::process::Command::new("cmd.exe")
        .args(["/c", "ping", "-n", "60", "127.0.0.1"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("派生受控子进程");
    let self_pid = std::process::id();
    let deadline = Instant::now() + Duration::from_secs(10);
    let descendant = loop {
        let snapshot = ProcessSnapshot::capture().expect("进程表快照必须可读");
        let found = snapshot
            .descendants(self_pid)
            .into_iter()
            .find(|identity| identity.pid == child.id());
        if let Some(identity) = found {
            break identity;
        }
        assert!(
            Instant::now() < deadline,
            "快照未在 10s 内按父链记录到子进程 {}",
            child.id()
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        descendant.verified(),
        "快照必须给出出生时间，否则身份不可核对：{descendant:?}"
    );

    // 同 PID + 同出生时间 → 仍可观测；身份必须来自出生时间而非 PID。
    let snapshot = ProcessSnapshot::capture().expect("进程表快照必须可读");
    let check = snapshot.check(&[descendant]);
    assert_eq!(check.alive, vec![descendant.pid], "存活子进程必须被识别");
    assert!(check.unverified.is_empty(), "身份必须可核对：{check:?}");

    // 合成快照：同 PID、不同出生时间 → PID 已复用，不得报成残留。
    let reused = ProcessSnapshot::from_records([(
        descendant.pid,
        descendant.start_time.wrapping_add(1),
        None,
    )]);
    assert!(
        reused.check(&[descendant]).is_empty(),
        "PID 复用不得被当成残留成员"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(windows)]
#[test]
fn windows_job_off_uses_legacy_taskkill_path() {
    let disabled = std::env::var("SOXU_TREE_JOB")
        .is_ok_and(|value| matches!(value.to_ascii_lowercase().as_str(), "off" | "0" | "false"));
    if !disabled {
        eprintln!("跳过：请在 SOXU_TREE_JOB=off 环境下单独运行本用例");
        return;
    }
    let root = tempfile::tempdir().expect("临时工作区");
    let child = spawn_test_pty(root.path());
    child.control.terminate().expect("旧 taskkill 路径关闭");
    let report = child.control.termination_report().expect("终止报告");
    assert_eq!(report.mechanism.as_str(), "windows_taskkill");
    assert_eq!(report.evidence, TerminationEvidence::CommandSuccess);
    assert!(report.command_succeeded, "旧 taskkill 路径必须保持可用");
    assert_eq!(report.degraded_reason.as_deref(), Some("job_disabled"));
}

/// 阶段预算：在整条用例的剩余时间里取本阶段上限；预算耗尽时返回零，等待立即失败并带诊断。
#[cfg(windows)]
fn phase_budget(case_deadline: Instant, cap: Duration) -> Duration {
    case_deadline
        .saturating_duration_since(Instant::now())
        .min(cap)
}

/// 带诊断输出的有界等待：失败时把调用方给的现场拼进 panic，CI 日志才看得出
/// 「到底收到了什么」，而不是只有一句超时。
#[cfg(windows)]
fn wait_until_with_diagnostics(
    what: &str,
    timeout: Duration,
    diagnostics: impl Fn() -> String,
    mut ready: impl FnMut() -> bool,
) {
    let deadline = Instant::now() + timeout;
    while !ready() {
        if Instant::now() >= deadline {
            panic!(
                "{what} 未在 {}s 内有界到达\n--- 现场 ---\n{}",
                timeout.as_secs(),
                diagnostics()
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 把终端输出压成一行可打印预览：控制字符写成 `\x1b` / `\r` / `\n` 字面量。
#[cfg(windows)]
fn escape_preview(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for ch in text.chars().take(limit) {
        match ch {
            '\u{1b}' => out.push_str("\\x1b"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other if other.is_control() => out.push_str(&format!("\\u{{{:x}}}", other as u32)),
            other => out.push(other),
        }
    }
    if text.chars().count() > limit {
        out.push('…');
    }
    out
}

/// 诊断现场：受控 shell、栅格、全部分片的 `(sequence, bytes, eos)` 与首 80 字符预览。
#[cfg(windows)]
fn describe_terminal(sink: &RecordingSink, shell: &std::path::Path, size: PtySize) -> String {
    let chunks = sink.output_chunks();
    let total: usize = chunks.iter().map(|(_, _, text)| text.len()).sum();
    let mut lines = vec![format!(
        "受控 shell = {} | size = {}x{} | 分片 {} 片 / 共 {total} 字节",
        shell.display(),
        size.columns,
        size.rows,
        chunks.len()
    )];
    for (sequence, end_of_stream, text) in chunks.iter().take(12) {
        lines.push(format!(
            "  seq={sequence} bytes={} eos={end_of_stream} preview={:?}",
            text.len(),
            escape_preview(text, 80)
        ));
    }
    if chunks.len() > 12 {
        lines.push(format!("  …其余 {} 片省略", chunks.len() - 12));
    }
    lines.join("\n")
}

/// Windows：daemon 关停后，PTY 直接子进程（受控 shell）不得存活。
///
/// 证据边界：本用例断言「PTY 会话直接派生的 shell 进程」在关停窗口内消失；由 shell
/// 再派生的孙进程树由 `process_tree_termination_reaps_grandchild` 用同一套
/// `taskkill /T` 终止器独立证明。Unix 的组信号收敛由 Linux CI 覆盖。
#[cfg(windows)]
#[test]
fn windows_shutdown_leaves_no_pty_child_process() {
    use soxu_daemon::pty::PortablePtyBackend;

    let Ok(backend) = PortablePtyBackend::discover() else {
        eprintln!("跳过：本机没有可用的受控 shell");
        return;
    };
    // 本用例靠 `Write-Output … $PID` 取 shell pid，**必须**是 PowerShell：
    // 解析到 cmd.exe 时提前退出并说清原因，不要让“拿不到 pid”看起来像产品缺陷。
    if !shell_is_powershell(backend.shell()) {
        eprintln!(
            "跳过：本用例需要 PowerShell 自报 $PID，当前受控 shell 是 {}",
            backend.shell().display()
        );
        return;
    }
    let sink = Arc::new(RecordingSink::default());
    let host = host_with(Arc::new(backend), Arc::clone(&sink));
    let root = tempfile::tempdir().expect("临时工作区");
    let session = host
        .open(root.path(), open_request())
        .expect("打开真实终端");

    // #323：ConPTY 把光标位置报告（`ESC[6n`）交给宿主终端回答，**输出泵现在自己应答**。
    // 历史上这里需要客户端先回一次 `ESC[1;1R`；修复后再回就变成脏输入（会吞掉后续命令
    // 的首字符），因此这里改为先等提示符自动到达，再直接敲命令。
    // 窗口给到 20s：CI runner 上的 PowerShell 冷启动明显慢于本机（dev profile，多用例并行）。
    wait_until_within(
        "提示符分片到达（输出泵必须自己应答 ESC[6n）",
        Duration::from_secs(20),
        || sink.text().contains("PS "),
    );
    host.write(&session.pty_id, input("Write-Output \"SOXU-SHELL=$PID\"\r"))
        .expect("写入自报 pid 命令");

    let shell_pid = wait_child_pid(&sink, "SOXU-SHELL=");
    assert!(
        process_alive(shell_pid),
        "终端 shell 应当存活（pid {shell_pid}）"
    );

    let shutdown_started = Instant::now();
    let report = host.shutdown(PTY_PUMP_JOIN_GRACE);
    let shutdown_elapsed = shutdown_started.elapsed();
    let stats = host.pump_reaper_stats();

    // 契约边界（ADR-013 / docs/dev/process-tree-convergence-plan.md §8.3）：
    // 进程树证明与输出泵收敛是两层证据。Windows ConPTY 不保证子进程退出后读端
    // 一定返回 EOF，所以本用例**不**把「泵必然收敛」当作断言，而是要求：
    // 1) 直接 shell 进程在窗口内确实消失（进程树已终止）；
    // 2) 会话已摘表，关停结论可相加核对；
    // 3) 若泵未收敛，必须在 `unconfirmed` 或回收器 `timed_out` 里留下确切证据，
    //    不得把「没法确认」当成「已回收干净」。
    assert_eq!(report.requested, 1);
    assert_eq!(
        report.confirmed + report.unconfirmed.len(),
        report.requested,
        "关停结论必须可相加核对：{report:?}"
    );
    wait_process_gone(shell_pid, "关停后终端 shell 仍存活");
    assert_eq!(host.live_sessions(), 0, "关停后不得有存活会话");
    assert!(
        shutdown_elapsed <= PTY_PUMP_JOIN_GRACE + Duration::from_secs(5),
        "关停必须有界，实际耗时 {shutdown_elapsed:?}"
    );
    if !report.unconfirmed.is_empty() {
        assert_eq!(report.unconfirmed, vec![session.pty_id.as_str().to_owned()]);
        // 未收敛必须有可判别的下游证据（回收器超时计数或仍在 _pending）。
        assert!(
            stats.timed_out > 0 || stats.pending > 0 || stats.reaped > 0,
            "泵未收敛时必须能看到回收器证据：{stats:?}"
        );
        eprintln!(
            "ConPTY 读端未收敛（已知边界）：{report:?}，实际耗时 {shutdown_elapsed:?}，回收器 {stats:?}"
        );
    } else {
        assert_eq!(report.confirmed, 1, "已收敛必须记入 confirmed：{report:?}");
    }
}

/// Windows：#323 回归——输出泵必须自己应答 ConPTY 的光标位置查询（`ESC[6n`）。
///
/// 修复前现场：`open_pty` 之后只收到一条 4 字节分片（就是 `ESC[6n` 本身），此后客户端
/// 写什么都只被接受不执行，终端永久无回显。修复后客户端**不写任何 DSR 回报**，也必须有
/// 查询之外的字节到达，且 `sequence` 从 0 起严格递增。
///
/// 断言口径（不受受控 shell 品牌影响）：主判据是**结构性证据**——分片数 ≥2 且总字节数
/// 大于单条 `ESC[6n` 的长度。不再拿 `PS ` 之类的 PowerShell 提示符字面量当硬断言：
/// `discover()` 在部分环境会解析到 `cmd.exe`，提示符与 `echo` 行为都不同，那会把
/// 「产品正常」误报成「测试失败」。进程级证据只在确实拿到 PowerShell 时追加。
#[cfg(windows)]
#[test]
fn windows_pump_answers_conpty_cursor_query_without_client_reply() {
    use soxu_daemon::pty::PortablePtyBackend;

    // 整条用例的硬预算：各阶段都严格有界，关停与 close 仍在自己的窗口内收尾，
    // 因此预算放大不会带来残留风险。
    //
    // CI 慢机取证（run 46761504290）：开机后提示符已到（`PS C:\Users\runneradmin\...>`），
    // 但键入 10s 内只收到逐字重绘的回显（seq 6..10，共 503 字节），命令输出尚未落地；
    // 本机同一条断言 0.94s 完成。因此硬预算取 45s、启动/命令阶段各 20s。
    const CASE_BUDGET: Duration = Duration::from_secs(45);
    /// 启动阶段上限：容纳 CI runner 的 PowerShell 冷启动（实测 ~10s）。
    const STARTUP_CAP: Duration = Duration::from_secs(20);
    /// 命令阶段上限：CI 回显逐字重绘很慢，本机 <1s。
    const COMMAND_CAP: Duration = Duration::from_secs(20);
    /// 单条 CPR 查询的长度：总输出必须超过它才算「查询之外还有字节」。
    const CPR_QUERY_LEN: usize = 4;
    /// 回显/输出标记：纯字母数字，避免行编辑器按 token 上色时把标记切开。
    const MARKER: &str = "SOXUECHO323";

    let case_deadline = Instant::now() + CASE_BUDGET;

    let Ok(backend) = PortablePtyBackend::discover() else {
        eprintln!(
            "跳过：本机没有可用的受控 shell（PortablePtyBackend::discover 已拒绝；\
             本用例不做任何降级判定）"
        );
        return;
    };
    let shell = backend.shell().to_path_buf();
    let powershell = shell_is_powershell(&shell);
    eprintln!(
        "受控 shell = {}（powershell={powershell}）",
        shell.display()
    );

    let sink = Arc::new(RecordingSink::default());
    let host = host_with(Arc::new(backend), Arc::clone(&sink));
    let root = tempfile::tempdir().expect("临时工作区");
    let size = open_request().size;
    let session = host
        .open(root.path(), open_request())
        .expect("打开真实终端");

    // ① 结构性断言：客户端一个字节都不写，除 `ESC[6n` 之外也必须还有输出。
    //    只有「泵应答了 CPR」才能让 conhost 继续排流，因此这条判据直接指向缺陷本身，
    //    且不依赖任何 shell 的提示符文本；PowerShell 提示符只作附加条件，共享同一预算。
    wait_until_with_diagnostics(
        "启动输出到达（输出泵必须自己应答 CPR）",
        phase_budget(case_deadline, STARTUP_CAP),
        || describe_terminal(&sink, &shell, size),
        || {
            let chunks = sink.output_chunks();
            let total: usize = chunks.iter().map(|(_, _, text)| text.len()).sum();
            let structured = chunks.len() >= 2 && total > CPR_QUERY_LEN;
            structured && (!powershell || sink.text().contains("PS "))
        },
    );

    // ② 键入自检命令：只要出现**回显或输出任一**即证明输入已被行编辑器接受。
    //    不断言「命令输出」本身：CI 慢机上行编辑器逐字重绘就要十几秒，而「命令真的被执行」
    //    已由 windows_shutdown_leaves_no_pty_child_process 用真实 pid 强断言。
    //    标记用纯字母数字：行编辑器按 token 上色时不会在中间插入颜色序列。
    //    回归意义：修复前写入后是**零字节**新输出（泵停在 `ESC[6n` 之后），这里必然失败。
    host.write(&session.pty_id, input(&format!("echo {MARKER}\r")))
        .expect("写入自检命令");
    wait_until_with_diagnostics(
        "键入后的回显或输出到达",
        phase_budget(case_deadline, COMMAND_CAP),
        || describe_terminal(&sink, &shell, size),
        || sink.text().contains(MARKER),
    );

    // ③ 序号必须从 0 起严格递增，且会话仍在运行不得出现终结片。
    let chunks = sink.output_chunks();
    assert!(chunks.len() >= 2, "分片数必须 ≥ 2：{}", chunks.len());
    let total: usize = chunks.iter().map(|(_, _, text)| text.len()).sum();
    assert!(
        total > CPR_QUERY_LEN,
        "总输出必须超过单条 ESC[6n 的长度（{CPR_QUERY_LEN}），实际 {total}\n{}",
        describe_terminal(&sink, &shell, size)
    );
    for (index, (sequence, end_of_stream, _)) in chunks.iter().enumerate() {
        assert_eq!(
            *sequence,
            index as u64,
            "sequence 必须从 0 起严格递增：{:?}",
            chunk_sequences(&sink)
        );
        assert!(!*end_of_stream, "会话仍在运行，不得出现终结片");
    }

    // ④ 收尾：关停不得遗留活动会话；拿到 shell pid 时额外断言进程真的消失。
    host.close(&session.pty_id, PtyCloseReason::ClientRequest)
        .expect("关闭终端会话");
    let report = host.shutdown(PTY_PUMP_JOIN_GRACE);
    assert_eq!(host.live_sessions(), 0, "关停后不得有存活会话");
    assert_eq!(
        report.confirmed + report.unconfirmed.len(),
        report.requested,
        "关停结论必须可相加核对：{report:?}"
    );
    eprintln!(
        "本用例未断言 shell 进程残留：进程树证据由 windows_shutdown_leaves_no_pty_child_process \
         与 process_tree_termination_reaps_grandchild 覆盖（shell = {}）",
        shell.display()
    );
}

/// 输出分片序号快照（断言失败时打印，不把整段终端文本灌进日志）。
#[cfg(windows)]
fn chunk_sequences(sink: &RecordingSink) -> Vec<(u64, bool)> {
    sink.output_chunks()
        .into_iter()
        .map(|(sequence, end_of_stream, _)| (sequence, end_of_stream))
        .collect()
}

/// 从受控父进程标准输出行解析孙进程 PID。
///
/// 兼容多线程独立行（`SOXU-GRANDCHILD=123`）与 `RUST_TEST_THREADS=1` 下 `libtest`
/// 将用例头拼接到同行的输出（`test stub_parent_spawns_grandchild ... SOXU-GRANDCHILD=123`）。
#[cfg(windows)]
fn parse_grandchild_pid_line(line: &str) -> Option<u32> {
    let (_, after) = line.split_once("SOXU-GRANDCHILD=")?;
    let digits: String = after
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// Windows：进程树终止器（PTY 关闭与脚本关停共用）必须连带回收孙进程。
#[cfg(windows)]
#[test]
fn process_tree_termination_reaps_grandchild() {
    let exe = std::env::current_exe().expect("当前测试二进制");
    let mut parent = std::process::Command::new(exe)
        .args([
            "--exact",
            "stub_parent_spawns_grandchild",
            "--ignored",
            "--nocapture",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("派生受控父进程");
    let parent_pid = parent.id();
    let (sender, receiver) = std::sync::mpsc::channel();
    if let Some(stdout) = parent.stdout.take() {
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader};
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(pid) = parse_grandchild_pid_line(&line) {
                    let _ = sender.send(pid);
                    return;
                }
            }
        });
    }
    let grandchild = receiver
        .recv_timeout(Duration::from_secs(30))
        .expect("未拿到孙进程 pid");
    assert!(process_alive(parent_pid), "父进程应当存活");
    assert!(process_alive(grandchild), "孙进程应当存活");

    assert!(
        soxu_daemon::pty::terminate_process_tree(parent_pid, true),
        "taskkill /T 必须报告成功"
    );
    wait_process_gone(grandchild, "进程树终止后孙进程仍存活");
    wait_process_gone(parent_pid, "进程树终止后父进程仍存活");
    let _ = parent.wait();
}

#[cfg(windows)]
fn wait_child_pid(sink: &Arc<RecordingSink>, marker: &str) -> u32 {
    // CI 上 ConPTY 输出经多层缓冲，20s 在多平台矩阵并发时会偶发超时；放宽到 60s。
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(pid) = find_live_pid(&sink.text(), marker) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "未在 60s 内拿到 `{marker}` 的存活 pid；终端尾部：{}",
            tail_of(&sink.text(), 400)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
fn find_live_pid(text: &str, marker: &str) -> Option<u32> {
    text.split(marker).skip(1).find_map(|rest| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return None;
        }
        digits.parse::<u32>().ok().filter(|pid| process_alive(*pid))
    })
}

#[cfg(windows)]
fn tail_of(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.len().saturating_sub(limit);
    chars[start..].iter().collect()
}

#[cfg(windows)]
fn wait_process_gone(pid: u32, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while process_alive(pid) {
        assert!(Instant::now() < deadline, "{what}（pid {pid}）");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    // 用独立进程快照（tasklist）判定存活，不依赖被测代码的回收结论。
    let output = std::process::Command::new("tasklist.exe")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match output {
        Ok(output) => String::from_utf8_lossy(&output.stdout).contains(&format!(",\"{pid}\",")),
        Err(error) => panic!("无法通过 tasklist 核对进程 {pid}：{error}"),
    }
}

// ---------------------------------------------------------------------------
// 7b. Unix 会话/组成员级收敛（仅 Linux）
//
// 证据边界：Linux 的 `pgrp` 直读 `/proc/<pid>/stat`（`sysinfo` 的 `group_id()` 是用户主组
// GID，不是进程组 id），会话由 `getsid` 给出；macOS 没有 `/proc`，只剩会话维度，
// 因此本文件的成员级用例只在 Linux 上跑，不得当成 macOS 承诺。
// ---------------------------------------------------------------------------

/// Linux：组长进程树终止后，共享实现必须给出成员级 E2，且孙进程确实消失。
#[cfg(target_os = "linux")]
#[test]
fn unix_group_leader_termination_reports_member_level_e2() {
    use std::os::unix::process::CommandExt;

    let dir = tempfile::tempdir().expect("临时目录");
    let pid_file = dir.path().join("sleeper.pid");
    // `process_group(0)` 让 shell 自成进程组（与脚本/驱动域同一机制），
    // 后台 `sleep` 留在同一进程组，但没有交互式作业控制，不会被单独分组。
    let mut root = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(format!(
            "sleep 300 & echo $! > {}; wait",
            pid_file.display()
        ))
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("派生受控父进程");
    let root_pid = root.id();
    let sleeper = read_pid_file(&pid_file);
    assert!(proc_exists(root_pid), "父进程应当存活");
    assert!(proc_exists(sleeper), "孙进程应当存活");

    let report = soxu_core::terminate_unix_session_report(root_pid, true, Duration::from_secs(5));
    assert_eq!(
        report.mechanism,
        soxu_core::ProcessTreeMechanism::UnixGroupSignal,
        "自建进程组的 root 必须走组信号而不是降级：{report:?}"
    );
    assert_eq!(
        report.evidence,
        soxu_core::TerminationEvidence::MembersObservedGone,
        "成员都必须被观测到消失才是 E2：{report:?}"
    );
    assert!(report.residual_pids.is_empty(), "不得残留：{report:?}");
    assert!(report.command_succeeded, "终止命令必须报告成功：{report:?}");
    wait_proc_terminated(sleeper, "组长路径：孙进程未终止");
    let _ = root.wait();
}

/// Linux：非组长（未建立自有进程组）只能降级，且不得静默当作成功。
#[cfg(target_os = "linux")]
#[test]
fn unix_non_leader_termination_degrades_explicitly() {
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("300")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("派生受控子进程");
    let pid = child.id();
    let report = soxu_core::terminate_unix_session_report(pid, true, Duration::from_secs(5));
    assert_eq!(
        report.mechanism,
        soxu_core::ProcessTreeMechanism::DirectChild,
        "不是组长时不得声称组信号：{report:?}"
    );
    assert_eq!(
        report.degraded_reason.as_deref(),
        Some("not_group_leader"),
        "降级必须留痕迹：{report:?}"
    );
    assert_eq!(
        report.evidence,
        soxu_core::TerminationEvidence::MembersObservedGone,
        "直接子进程消失仍属成员级证据：{report:?}"
    );
    wait_proc_terminated(pid, "非组长路径：直接子进程未终止");
    let _ = child.wait();
}

/// Linux：真实 PTY 会话反复开关后，会话内成员（含后台孙进程）不得残留。
///
/// 轮数取 20（需求下限）：每轮含两次全表快照，100 轮在 CI 上收益不抵时长，
/// 20 轮已能覆盖「同秒 PID 复用」与「组成员已存在」两种情形。
#[cfg(target_os = "linux")]
#[test]
fn unix_pty_repeated_open_close_leaves_no_session_members() {
    use soxu_daemon::pty::PortablePtyBackend;
    use std::io::Write as _;

    let root = tempfile::tempdir().expect("临时工作区");
    let backend =
        PortablePtyBackend::with_shell(std::path::PathBuf::from("/bin/sh")).expect("/bin/sh 可用");
    for round in 0..20 {
        let mut child = backend
            .spawn(&PtySpawnSpec {
                workspace_root: root.path().to_path_buf(),
                workdir: root.path().to_path_buf(),
                size: PtySize::new(100, 30).expect("合法尺寸"),
                environment: Vec::new(),
            })
            .expect("PTY shell 启动");
        let shell_pid = child.control.pid().expect("PTY shell pid");
        child
            .writer
            .write_all(b"sleep 300 &\n")
            .expect("写入受控命令");
        child.writer.flush().expect("刷新 PTY 输入");
        // 交互 shell 需要一拍才能执行后台命令：有界等成员出现。
        let member = wait_session_member(shell_pid, &format!("第 {round} 轮"));
        child
            .control
            .terminate()
            .unwrap_or_else(|error| panic!("第 {round} 轮关闭失败：{error}"));
        let report = child.control.termination_report().expect("终止报告");
        assert_eq!(
            report.evidence,
            TerminationEvidence::MembersObservedGone,
            "第 {round} 轮 PTY 关闭必须是成员级 E2：{report:?}"
        );
        assert!(
            report.residual_pids.is_empty(),
            "第 {round} 轮不得残留成员：{report:?}"
        );
        wait_proc_terminated(member, &format!("第 {round} 轮成员未终止"));
    }
}

/// 进程是否仍在 `/proc` 中可见（不经被测代码）。
#[cfg(target_os = "linux")]
fn proc_exists(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// 进程是否已终止（不经被测代码）：`/proc` 缺失，或状态为 `Z`（已退出、等待父进程 `wait`）。
///
/// 直接用 `/proc/<pid>` 是否存在作探针会把「僵尸」误判为存活：本测试进程派生的直接子进程
/// 在 `wait` 之前就是僵尸，而僵尸恰恰是本议题判定为「已终止」的情形。
#[cfg(target_os = "linux")]
fn proc_terminated(pid: u32) -> bool {
    let Ok(raw) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return true;
    };
    let Some(rest) = raw.rfind(')').map(|index| &raw[index + 1..]) else {
        return false;
    };
    matches!(rest.split_ascii_whitespace().next(), Some("Z"))
}

/// 有界等待进程真正终止（终止后不得残留）。
#[cfg(target_os = "linux")]
fn wait_proc_terminated(pid: u32, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !proc_terminated(pid) {
        assert!(Instant::now() < deadline, "{what}（pid {pid}）");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 从文件读出 pid（有界等待写入完成）。
#[cfg(target_os = "linux")]
fn read_pid_file(path: &std::path::Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "未在 10s 内读到孙进程 pid：{}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// 有界等待 PTY 会话里出现一个非 shell 的存活成员（后台命令已被执行）。
#[cfg(target_os = "linux")]
fn wait_session_member(shell_pid: u32, what: &str) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let snapshot = soxu_core::ProcessSnapshot::capture().expect("进程表快照必须可读");
        if let Some(member) = snapshot.session_members(shell_pid).members.first() {
            return member.pid;
        }
        assert!(
            Instant::now() < deadline,
            "{what}：PTY 会话 {shell_pid} 未在 15s 内出现成员"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 验证单线程 `libtest` 拼接行与独立行两种孙进程 PID 输出格式均能稳定解析。
#[cfg(windows)]
#[test]
fn parse_grandchild_pid_line_handles_single_thread_and_standalone_output() {
    assert_eq!(
        parse_grandchild_pid_line("SOXU-GRANDCHILD=4242"),
        Some(4242)
    );
    assert_eq!(
        parse_grandchild_pid_line("test stub_parent_spawns_grandchild ... SOXU-GRANDCHILD=98765"),
        Some(98765)
    );
    assert_eq!(parse_grandchild_pid_line("SOXU-GRANDCHILD=abc"), None);
    assert_eq!(parse_grandchild_pid_line("running 1 test"), None);
}

/// 受控子进程桩：派生长时间运行的孙进程并自报其 pid，用于验证进程树终止。
#[cfg(windows)]
#[test]
#[ignore = "受控子进程桩：仅由父用例经当前二进制重新执行"]
fn stub_parent_spawns_grandchild() {
    use std::io::Write as _;
    let mut child = std::process::Command::new("cmd.exe")
        .args(["/c", "ping", "-n", "300", "127.0.0.1"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("派生孙进程");
    println!("\nSOXU-GRANDCHILD={}", child.id());
    let _ = std::io::stdout().flush();
    std::thread::sleep(Duration::from_secs(300));
    // 正常情况下本桩会被父用例的进程树终止器提前杀掉，这里的 wait 只是让句柄
    // 在「未被外部终止」的路径上也能被回收（属稳安，不是正确性依赖）。
    let _ = child.wait();
}
