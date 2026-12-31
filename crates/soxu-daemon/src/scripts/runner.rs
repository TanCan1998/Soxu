//! 受管脚本执行器（M6-A）。
//!
//! 红线：只按 `program + 参数数组` 直接 spawn，**永不经 shell**；
//! 工作目录、环境白名单、透传参数、超时与输出预算全部在派生之前复核，
//! 退出与回收走「有界等待 + 进程树终止 + 回收窗口」三段，
//! 高风险脚本必须携带审批标记，未批准一律不派生任何子进程。

use crate::scripts::gate::FeatureGate;
use crate::scripts::manifest::{child_facing_path, resolve_workdir};
use chrono::Utc;
#[cfg(unix)]
use soxu_core::terminate_unix_session_report;
#[cfg(windows)]
use soxu_core::{ProcessJob, SnapshotVerdict, SnapshotWitness, WindowsJobObservation};
use soxu_core::{ProcessTreeMechanism, TreeTerminationOutcome, TreeTerminationReport};
use soxu_protocol::{
    ActionableError, DaemonFeature, ErrorCode, IdempotencyKey, ManagedScriptEntry,
    ScriptLifecycleEvent, ScriptLifecyclePhase, ScriptProgram, ScriptRunSnapshot, ScriptRunState,
    ScriptUserArguments,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
#[cfg(windows)]
use std::os::windows::io::RawHandle;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::{JoinHandle, JoinSet};

/// 单次运行累计输出预算（stdout + stderr 合计），超出后丢弃并置截断标记。
pub const SCRIPT_OUTPUT_LIMIT_BYTES: usize = 256 * 1024;
/// 同时运行的脚本上限。
pub const SCRIPT_MAX_CONCURRENT_RUNS: usize = 8;
/// 内存中保留的最近运行记录条数上限。
pub const SCRIPT_MAX_RETAINED_RUNS: usize = 64;
/// 终止后的回收窗口：窗口内未确认退出即判定回收未确认，绝不无限期等待。
pub const SCRIPT_REAP_WINDOW: Duration = Duration::from_secs(5);
/// 子进程状态轮询间隔（有界等待的最小粒度）。
const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(10);
/// 关停时等待在飞运行收敛的默认窗口。
pub const SCRIPT_SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
/// 关停等待的轮询粒度。
const SHUTDOWN_POLL_INTERVAL: Duration = Duration::from_millis(10);
/// 输出读取（drain）任务的归集窗口。
///
/// 子进程**确认退出或已终止之后**，stdout/stderr 读取任务必须在窗口内收口；
/// 窗口用尽即登记 [`ReapOutcome::ReapUnconfirmed`]，绝不无限期等待，也绝不以
/// 「进程已退出」冒充「输出流已收口」。
pub const SCRIPT_DRAIN_JOIN_GRACE: Duration = Duration::from_secs(2);

/// 关停结论：绝不把「没法确认」当成「已经回收干净」。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptShutdownReport {
    /// 关停时仍在飞（非终态）的运行数。
    pub requested: usize,
    /// 在窗口内收敛并确认终态的运行数。
    pub confirmed: usize,
    /// 窗口内未收敛、已取消但仍需标为「回收未确认」的运行标识。
    pub unconfirmed: Vec<String>,
}

/// 运行生命周期事件出口。
///
/// 由宿主注入（守护进程侧可为广播通道）；门控关闭时执行器不会调用该出口，
/// 因此未协商能力的客户端一条事件都收不到。
///
/// 事件是在运行的生命周期临界区内下发的，实现必须**快速返回**，且不得回调
/// [`ScriptRun`] 的查询或迁移方法：阻塞出口会推迟同一运行的状态收敛。
pub trait ScriptEventSink: Send + Sync {
    /// 下发一条生命周期事件。
    fn emit(&self, event: ScriptLifecycleEvent);
}

/// 丢弃事件的出口（未接线宿主与只读回归用）。
#[derive(Debug, Default)]
pub struct NullScriptEventSink;

impl ScriptEventSink for NullScriptEventSink {
    fn emit(&self, _event: ScriptLifecycleEvent) {}
}

/// 终止后的回收结论（L-016 有界五态的可判别证据）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReapOutcome {
    /// 正常退出路径，不需要终止与回收。
    NotRequired,
    /// 主动终止后在有界窗口内确认退出。
    ExitedAfterStop,
    /// 回收窗口内未确认退出：不宣称已回收干净。
    ReapUnconfirmed,
    /// 派生即失败，从未产生可回收的子进程。
    SpawnFailed,
}

/// 单次运行的输出快照（执行器内部接缝，协议快照不含输出正文）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunOutput {
    bytes: Vec<u8>,
    truncated: bool,
    dropped_bytes: u64,
}

impl RunOutput {
    /// 已捕获的输出字节。
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// 是否因超预算被截断。
    #[must_use]
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// 被丢弃的字节数。
    #[must_use]
    pub fn dropped_bytes(&self) -> u64 {
        self.dropped_bytes
    }
}

/// 输出读取任务的活动计数与有界归集点（按执行器一份）。
///
/// 计数只在 drain 任务内部增减：任务读到 EOF、出错或因 `abort` 被丢弃都会归还
/// 计数，因此「活动 drain 归零」是任务确实不再运行的可判别证据，而不是日志推断。
#[derive(Debug, Default)]
struct DrainTracker {
    active: AtomicUsize,
    /// 归零通知的互斥体：等待方持锁检查计数后进入等待，通知方持锁唤醒，
    /// 两者不会在「检查」与「等待」之间丢掉唤醒。
    idle: Mutex<()>,
    settled: Condvar,
}

impl DrainTracker {
    /// 登记一个正在运行的 drain 任务；守卫释放即归还计数。
    fn enter(self: &Arc<Self>) -> DrainGuard {
        self.active.fetch_add(1, Ordering::AcqRel);
        DrainGuard {
            tracker: Arc::clone(self),
        }
    }

    /// 归还计数；归零时唤醒有界等待方。
    fn leave(&self) {
        if self.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            // 持锁通知：等待方在同一把锁下检查计数，因此不会漏掉这次归零。
            let _guard = lock(&self.idle);
            self.settled.notify_all();
        }
    }

    fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    /// 有界等待归零：窗口内归零返回 `true`，否则返回 `false`（不宣称已收口）。
    fn wait_idle(&self, deadline: Instant) -> bool {
        let mut guard = lock(&self.idle);
        while self.active() > 0 {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (next, _) = self
                .settled
                .wait_timeout(guard, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard = next;
        }
        true
    }
}

/// drain 计数守卫：任务被正常结束或被 `abort` 丢弃都会归还计数。
struct DrainGuard {
    tracker: Arc<DrainTracker>,
}

impl Drop for DrainGuard {
    fn drop(&mut self) {
        self.tracker.leave();
    }
}

#[derive(Debug)]
struct OutputBudget {
    limit: usize,
    used: AtomicUsize,
    output: Mutex<RunOutput>,
}

impl OutputBudget {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            used: AtomicUsize::new(0),
            output: Mutex::new(RunOutput::default()),
        }
    }

    fn push(&self, chunk: &[u8]) {
        let mut used = self.used.load(Ordering::Relaxed);
        loop {
            let free = self.limit.saturating_sub(used);
            let take = free.min(chunk.len());
            match self.used.compare_exchange_weak(
                used,
                used + take,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    let mut output = lock(&self.output);
                    if take > 0 {
                        output.bytes.extend_from_slice(&chunk[..take]);
                    }
                    if take < chunk.len() {
                        output.truncated = true;
                        output.dropped_bytes += u64::try_from(chunk.len() - take).unwrap_or(0);
                    }
                    return;
                }
                Err(actual) => used = actual,
            }
        }
    }

    fn snapshot(&self) -> RunOutput {
        lock(&self.output).clone()
    }
}

/// 一次运行的可查询句柄。
#[derive(Debug)]
pub struct ScriptRun {
    /// 生命周期临界区：持有最近一次写入的运行快照。
    ///
    /// 这把锁同时是「状态 + 事件」的唯一临界区：写状态、补时间戳与下发对应
    /// 生命周期事件都在同一次持锁内完成，因此外部不可能观察到「状态已变但事件
    /// 未发」，终态之后也不可能再冒出任何生命周期事件。
    lifecycle: Mutex<ScriptRunSnapshot>,
    output: Arc<OutputBudget>,
    stop: mpsc::Sender<bool>,
    reap: Mutex<Option<ReapOutcome>>,
    /// 并发许可：运行进入终态即归还，`Drop` 再兜底一次。
    lease: Mutex<Option<OwnedSemaphorePermit>>,
    /// 执行任务的句柄（关停时用于取消与有界等待）。
    task: Mutex<Option<JoinHandle<()>>>,
    /// stdout/stderr 读取任务：终态后在这里有界 join，关停时先 abort 再等待。
    ///
    /// 句柄与 `task` 分开持有：run 结构体被丢弃时既不会提前 detach 读取任务，
    /// 也不会让它们变成无法核对的游离任务。
    drains: Mutex<Option<JoinSet<()>>>,
    /// 直接子进程标识（关停兜底收敛进程树用；0 表示尚未派生）。
    pid: AtomicU32,
    /// 最近一次终止的证明报告（daemon 内部字段，不进入协议）。
    termination: Mutex<Option<TreeTerminationReport>>,
}

impl ScriptRun {
    /// 当前运行快照。
    #[must_use]
    pub fn snapshot(&self) -> ScriptRunSnapshot {
        lock(&self.lifecycle).clone()
    }

    /// 输出快照。
    #[must_use]
    pub fn output(&self) -> RunOutput {
        self.output.snapshot()
    }

    /// 回收结论；运行未结束时为 `None`。
    #[must_use]
    pub fn reap_outcome(&self) -> Option<ReapOutcome> {
        *lock(&self.reap)
    }

    /// 直接子进程标识（尚未派生时为 `None`）。
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        match self.pid.load(Ordering::Acquire) {
            0 => None,
            pid => Some(pid),
        }
    }

    /// 最近一次终止的证明报告；未发生终止时为 `None`。
    ///
    /// 这是 daemon 内部证据，不进入协议：`PtyExitStatus` 与 `ScriptRunSnapshot` 均不变。
    #[must_use]
    pub fn termination_report(&self) -> Option<TreeTerminationReport> {
        lock(&self.termination).clone()
    }

    /// 归还并发许可；重复调用无副作用。
    pub fn release_lease(&self) {
        let permit = lock(&self.lease).take();
        drop(permit);
    }

    /// 初始相位公告：与后续迁移共用同一把锁，事件顺序因此严格单调。
    fn announce(
        &self,
        phase: ScriptLifecyclePhase,
        sink: &dyn ScriptEventSink,
    ) -> ScriptRunSnapshot {
        let snapshot = lock(&self.lifecycle);
        emit_lifecycle(sink, phase, &snapshot);
        snapshot.clone()
    }

    /// 迁移状态；`event` 非空时在同一临界区内下发对应相位。
    fn transition(
        &self,
        next: ScriptRunState,
        event: Option<(ScriptLifecyclePhase, &dyn ScriptEventSink)>,
    ) -> (ScriptRunSnapshot, TransitionOutcome) {
        self.apply_lifecycle(next, None, event)
    }

    /// 写入终态与退出码；终态事件在同一临界区内下发。
    fn finish(
        &self,
        state: ScriptRunState,
        exit_code: Option<i32>,
        event: Option<(ScriptLifecyclePhase, &dyn ScriptEventSink)>,
    ) -> (ScriptRunSnapshot, TransitionOutcome) {
        self.apply_lifecycle(state, Some(exit_code), event)
    }

    /// 生命周期临界区：写状态、补时间戳与发对应事件都在同一次持锁内完成。
    ///
    /// 终态不可逆：一旦进入 [`ScriptRunState::Exited`] / [`ScriptRunState::Failed`] /
    /// [`ScriptRunState::Cancelled`]，后续迁移一律被拒绝，事件也不再下发——
    /// `Stopped` 之后绝不会再出现任何生命周期事件。
    fn apply_lifecycle(
        &self,
        next: ScriptRunState,
        exit_code: Option<Option<i32>>,
        event: Option<(ScriptLifecyclePhase, &dyn ScriptEventSink)>,
    ) -> (ScriptRunSnapshot, TransitionOutcome) {
        let mut snapshot = lock(&self.lifecycle);
        if is_terminal_state(snapshot.state) {
            let outcome = if snapshot.state == next {
                TransitionOutcome::Unchanged
            } else {
                TransitionOutcome::RejectedTerminal
            };
            return (snapshot.clone(), outcome);
        }
        if snapshot.state == next && exit_code.is_none() {
            return (snapshot.clone(), TransitionOutcome::Unchanged);
        }
        snapshot.state = next;
        if let Some(exit_code) = exit_code {
            snapshot.exit_code = exit_code;
        }
        if next == ScriptRunState::Running && snapshot.started_at.is_none() {
            snapshot.started_at = Some(Utc::now());
        }
        if is_terminal_state(next) && snapshot.finished_at.is_none() {
            snapshot.finished_at = Some(Utc::now());
        }
        // 事件在持锁内下发：观察到新状态的一方可以确定对应事件已经发出。
        if let Some((phase, sink)) = event {
            emit_lifecycle(sink, phase, &snapshot);
        }
        (snapshot.clone(), TransitionOutcome::Applied)
    }

    fn is_terminal(&self) -> bool {
        is_terminal_state(lock(&self.lifecycle).state)
    }
}

const fn is_terminal_state(state: ScriptRunState) -> bool {
    matches!(
        state,
        ScriptRunState::Exited | ScriptRunState::Failed | ScriptRunState::Cancelled
    )
}

/// 生命周期迁移结论：非法迁移如实返回，绝不静默覆盖既有状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionOutcome {
    /// 新状态已写入；若附带事件，该事件已在同一临界区内发出。
    Applied,
    /// 目标状态与当前一致：没有重复写状态，也没有重复发事件。
    Unchanged,
    /// 当前已是终态：迁移被拒绝，状态保持终态不变（终态不可逆）。
    RejectedTerminal,
}

impl TransitionOutcome {
    /// 迁移是否改变了可观察状态。
    #[must_use]
    pub const fn applied(self) -> bool {
        matches!(self, Self::Applied)
    }

    /// 迁移是否因终态不可逆而被拒绝。
    #[must_use]
    pub const fn rejected(self) -> bool {
        matches!(self, Self::RejectedTerminal)
    }
}

/// 启动一次脚本运行的入参。#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunScriptOptions {
    /// 客户端透传参数（受条目策略约束）。
    pub user_arguments: ScriptUserArguments,
    /// 幂等键：同键重复提交收敛到同一运行，不重复执行副作用。
    pub idempotency_key: Option<IdempotencyKey>,
    /// 高风险条目的审批卡标识。
    pub approval_id: Option<String>,
}

#[derive(Debug, Default)]
struct RunnerState {
    runs: BTreeMap<String, Arc<ScriptRun>>,
    order: Vec<String>,
    idempotent: BTreeMap<String, String>,
}

/// 宿主偏好在脚本域的运行时投影。
#[derive(Debug, Clone, Default)]
struct RuntimeDefaults {
    /// 一次性脚本未显式声明超时时的默认预算。
    command_timeout: Option<Duration>,
    /// `shared_cargo_target` 打开时计算的受控目标目录。
    shared_cargo_target: Option<PathBuf>,
}

/// 受管脚本执行器。
pub struct ScriptRunner {
    gate: FeatureGate,
    sink: Arc<dyn ScriptEventSink>,
    state: Arc<Mutex<RunnerState>>,
    /// 并发许可：派生之前原子预留，运行进入终态即归还。
    permits: Arc<Semaphore>,
    /// 输出读取任务的活动计数（关停与回归断言的可判别证据）。
    drains: Arc<DrainTracker>,
    defaults: Mutex<RuntimeDefaults>,
}

impl std::fmt::Debug for ScriptRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptRunner")
            .field("gate", &self.gate)
            .field("available_permits", &self.permits.available_permits())
            .finish_non_exhaustive()
    }
}

impl ScriptRunner {
    /// 构造执行器；门控缺省全关。
    #[must_use]
    pub fn new(gate: FeatureGate, sink: Arc<dyn ScriptEventSink>) -> Self {
        Self {
            gate,
            sink,
            state: Arc::new(Mutex::new(RunnerState::default())),
            permits: Arc::new(Semaphore::new(SCRIPT_MAX_CONCURRENT_RUNS)),
            drains: Arc::new(DrainTracker::default()),
            defaults: Mutex::new(RuntimeDefaults::default()),
        }
    }

    /// 注入宿主偏好：命令默认超时与共享 Cargo 目标目录。
    ///
    /// 只影响此后启动的运行；`None` 超时保持既有「未声明即无超时」语义。
    pub fn configure_defaults(
        &self,
        command_timeout: Option<Duration>,
        shared_cargo_target: Option<PathBuf>,
    ) {
        let mut defaults = lock(&self.defaults);
        defaults.command_timeout = command_timeout;
        defaults.shared_cargo_target = shared_cargo_target;
    }

    /// 当前仍在运行的输出读取（drain）任务数。
    ///
    /// 归零是「脚本输出流已全部收口」的可判别证据：正常退出、超时、`Stop` 与
    /// daemon 关停都必须在有界窗口内让它回到 0。
    #[must_use]
    pub fn active_drains(&self) -> usize {
        self.drains.active()
    }

    /// 指定工作区里**尚未进入终态**的受管脚本运行数。
    ///
    /// 供工作区移除前的准入判定使用：还有脚本在跑就不得删行，
    /// 否则运行中的进程会失去归属的工作区记录。
    #[must_use]
    pub fn active_runs_for_workspace(&self, workspace_id: &str) -> usize {
        // 锁序守卫：本函数会逐个取 `ScriptRun::lifecycle`，而脚本线程在持有该锁时
        // 会下发事件并取事件顺序锁；如果调用方已持 `order`，就是 ABBA。
        crate::state::assert_event_order_lock_not_held("ScriptRunner::active_runs_for_workspace");
        // 先取出句柄、释放运行表锁，再逐个读生命周期锁，避免嵌套持锁。
        let runs: Vec<Arc<ScriptRun>> = {
            let state = lock(&self.state);
            state.runs.values().cloned().collect()
        };
        runs.iter()
            .filter(|run| {
                let snapshot = lock(&run.lifecycle);
                !is_terminal_state(snapshot.state) && snapshot.workspace_id == workspace_id
            })
            .count()
    }

    /// 当前门控。
    #[must_use]
    pub fn gate(&self) -> &FeatureGate {
        &self.gate
    }

    /// 启动一次受管脚本运行。
    ///
    /// 所有校验都在派生之前完成；任一项不通过就返回可执行错误且不产生子进程。
    ///
    /// `workspace_id` 由守护进程按已登记的 `workspace_id` 原样注入：运行快照与
    /// 生命周期事件都沿用它，客户端才能把事件回挂到具体工作区，而不是靠路径
    /// 末段猜一个标识。
    pub fn run(
        &self,
        workspace_id: &str,
        workspace_root: &Path,
        entry: &ManagedScriptEntry,
        options: RunScriptOptions,
    ) -> Result<ScriptRunSnapshot, ActionableError> {
        self.gate.require(DaemonFeature::ManagedScripts)?;
        require_approval(entry, options.approval_id.as_deref())?;
        let arguments = build_arguments(entry, &options.user_arguments)?;
        let workdir = resolve_workdir(workspace_root, &entry.workdir)?;
        let program = resolve_program(&entry.program)?;
        let defaults = lock(&self.defaults).clone();
        let (clear_env, environment) =
            build_environment(entry, defaults.shared_cargo_target.as_deref());
        let effective_timeout = entry
            .timeout_seconds
            .map(|seconds| Duration::from_secs(u64::from(seconds)))
            .or(if entry.service {
                None
            } else {
                defaults.command_timeout
            });

        if tokio::runtime::Handle::try_current().is_err() {
            return Err(ActionableError::new(
                ErrorCode::InternalError,
                "脚本执行器需要异步运行时",
                "该脚本未执行",
                "请在守护进程运行时内调用执行器",
            ));
        }

        if let Some(key) = options.idempotency_key.as_ref() {
            let guard = lock(&self.state);
            if let Some(run_id) = guard.idempotent.get(key.as_str())
                && let Some(existing) = guard.runs.get(run_id)
            {
                return Ok(existing.snapshot());
            }
        }

        // 容量在派生之前原子预留：检查与占用是同一个操作，并发请求不可能越过上限，
        // 超限请求绝不派生子进程。
        let Some(permit) = Arc::clone(&self.permits).try_acquire_owned().ok() else {
            return Err(capacity_error());
        };

        let run_id = format!("run_{}", uuid::Uuid::now_v7().simple());
        let snapshot = ScriptRunSnapshot {
            run_id: run_id.clone(),
            workspace_id: workspace_id.to_owned(),
            script_id: entry.script_id.clone(),
            state: ScriptRunState::Queued,
            exit_code: None,
            started_at: None,
            finished_at: None,
            idempotency_key: options.idempotency_key.clone(),
        };
        let (stop, stop_rx) = mpsc::channel::<bool>(1);
        let run = Arc::new(ScriptRun {
            lifecycle: Mutex::new(snapshot.clone()),
            output: Arc::new(OutputBudget::new(SCRIPT_OUTPUT_LIMIT_BYTES)),
            stop,
            reap: Mutex::new(None),
            lease: Mutex::new(Some(permit)),
            task: Mutex::new(None),
            drains: Mutex::new(None),
            pid: AtomicU32::new(0),
            termination: Mutex::new(None),
        });

        {
            let mut guard = lock(&self.state);
            guard.runs.insert(run_id.clone(), Arc::clone(&run));
            guard.order.push(run_id.clone());
            if let Some(key) = options.idempotency_key.as_ref() {
                guard
                    .idempotent
                    .insert(key.as_str().to_owned(), run_id.clone());
            }
        }
        // `Queued` 与后续迁移共用同一把生命周期锁，事件顺序因此严格单调。
        run.announce(ScriptLifecyclePhase::Queued, self.sink.as_ref());

        let spec = SpawnSpec {
            program,
            arguments,
            workdir,
            clear_env,
            environment,
            timeout: effective_timeout,
        };
        let task_run = Arc::clone(&run);
        let task_sink = Arc::clone(&self.sink);
        let task_state = Arc::clone(&self.state);
        let task_drains = Arc::clone(&self.drains);
        let task_entry = entry.clone();
        // 句柄必须保存：关停时要能取消并有界等待，不留无法核对的游离任务。
        let handle = tokio::spawn(async move {
            execute(
                task_state,
                task_run,
                task_sink,
                task_entry,
                spec,
                stop_rx,
                task_drains,
            )
            .await;
        });
        let previous = lock(&run.task).replace(handle);
        drop(previous);

        Ok(snapshot)
    }

    /// 查询运行快照。
    pub fn inspect(&self, run_id: &str) -> Result<ScriptRunSnapshot, ActionableError> {
        self.gate.require(DaemonFeature::ManagedScripts)?;
        let guard = lock(&self.state);
        guard
            .runs
            .get(run_id)
            .map(|run| run.snapshot())
            .ok_or_else(|| unknown_run(run_id))
    }

    /// 查询运行输出。
    pub fn output(&self, run_id: &str) -> Result<RunOutput, ActionableError> {
        self.gate.require(DaemonFeature::ManagedScripts)?;
        let guard = lock(&self.state);
        guard
            .runs
            .get(run_id)
            .map(|run| run.output())
            .ok_or_else(|| unknown_run(run_id))
    }

    /// 查询回收结论。
    pub fn reap_outcome(&self, run_id: &str) -> Result<Option<ReapOutcome>, ActionableError> {
        let guard = lock(&self.state);
        guard
            .runs
            .get(run_id)
            .map(|run| run.reap_outcome())
            .ok_or_else(|| unknown_run(run_id))
    }

    /// 查询最近一次终止的证明报告（daemon 内部证据，不进入协议）。
    pub fn termination_report(
        &self,
        run_id: &str,
    ) -> Result<Option<TreeTerminationReport>, ActionableError> {
        let guard = lock(&self.state);
        guard
            .runs
            .get(run_id)
            .map(|run| run.termination_report())
            .ok_or_else(|| unknown_run(run_id))
    }

    /// 请求停止：`force` 为真时直接强制终止进程树，否则先温和终止再按回收窗口升级。
    pub fn stop(&self, run_id: &str, force: bool) -> Result<ScriptRunSnapshot, ActionableError> {
        self.gate.require(DaemonFeature::ManagedScripts)?;
        let guard = lock(&self.state);
        let run = guard.runs.get(run_id).ok_or_else(|| unknown_run(run_id))?;
        let snapshot = run.snapshot();
        if is_terminal_state(snapshot.state) {
            return Ok(snapshot);
        }
        let (stopping, outcome) = run.transition(ScriptRunState::Stopping, None);
        if outcome.rejected() {
            // 候选快照与临界区之间运行已自行进入终态：终态不可逆，不再下发停止请求。
            return Ok(stopping);
        }
        let _ = run.stop.try_send(force);
        Ok(stopping)
    }

    /// 关停执行器：强制取消全部在飞运行，并在有界窗口内等待它们收敛。
    ///
    /// 顺序是「先请求强制终止进程树、再等运行登记终态、最后取消任务并兜底终止
    /// 进程树」：窗口内没收敛的运行会被登记进 [`ScriptShutdownReport::unconfirmed`]
    /// 并写警告日志，绝不以「已关停」措辞覆盖未确认状态。
    ///
    /// 输出读取任务同样纳管：被取消的运行先 `abort` 其 drain，再在关停截止时间前
    /// 有界等待活动 drain 归零；未归零只记警告，不宣称已经收口。
    ///
    /// 本方法故意是同步的：它既要在 daemon 退出时（`Drop`）可用，也要能被
    /// 测试直接调用；等待期间只占当前线程，靠其它 worker 线程推进任务。
    pub fn shutdown(&self, grace: Duration) -> ScriptShutdownReport {
        let pending: Vec<(String, Arc<ScriptRun>)> = {
            let guard = lock(&self.state);
            guard
                .runs
                .iter()
                .filter(|(_, run)| !run.is_terminal())
                .map(|(run_id, run)| (run_id.clone(), Arc::clone(run)))
                .collect()
        };
        let requested = pending.len();
        for (_, run) in &pending {
            // `Stopping` 没有独立生命周期事件；写入同样走临界区，不得与运行自身交错。
            let (_, outcome) = run.transition(ScriptRunState::Stopping, None);
            if outcome.rejected() {
                continue;
            }
            // 关停不是普通 Stop：一律请求强制终止进程树。
            let _ = run.stop.try_send(true);
        }
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline && pending.iter().any(|(_, run)| !run.is_terminal()) {
            std::thread::sleep(SHUTDOWN_POLL_INTERVAL);
        }
        let mut confirmed = 0;
        let mut unconfirmed = Vec::new();
        for (run_id, run) in &pending {
            if run.is_terminal() {
                run.release_lease();
                confirmed += 1;
                continue;
            }
            // 超出窗口：取消任务并兜底终止进程树，但不得声称已经回收干净。
            if let Some(handle) = lock(&run.task).take() {
                handle.abort();
            }
            // 先 abort 输出读取任务，再靠下面的统一有界等待确认归零。
            abort_drains(&run.drains);
            let tree_reaped = run
                .pid()
                .is_some_and(|pid| crate::pty::backend::terminate_process_tree(pid, true));
            *lock(&run.reap) = Some(ReapOutcome::ReapUnconfirmed);
            // 终态与 `Stopped` 事件同一临界区：一旦窗口边缘已被运行自身写入终态，
            // 这里会得到拒绝而不是补发一条使事件流回退的终态事件。
            let (snapshot, outcome) = run.finish(
                ScriptRunState::Cancelled,
                None,
                Some((ScriptLifecyclePhase::Stopped, self.sink.as_ref())),
            );
            run.release_lease();
            release_terminal(&self.state);
            if outcome.rejected() {
                // 竞态：运行自身已在临界区内写入终态并发出事件，按已收敛处理。
                confirmed += 1;
                continue;
            }
            tracing::warn!(
                run_id = run_id.as_str(),
                script_id = snapshot.script_id.as_str(),
                tree_reaped,
                "daemon 关停后脚本运行回收未确认"
            );
            unconfirmed.push(run_id.clone());
        }
        // 输出读取任务必须与运行一样有界收敛：运行已取消，drain 只剩「管道 EOF」
        // 这一条退出路径，因此这里等的是同一份关停截止时间，不额外拉长关停。
        if self.drains.active() > 0 && !self.drains.wait_idle(deadline) {
            tracing::warn!(
                active = self.drains.active(),
                "daemon 关停后仍有脚本输出读取任务未收口"
            );
        }
        let report = ScriptShutdownReport {
            requested,
            confirmed,
            unconfirmed,
        };
        if report.requested > 0 {
            tracing::info!(
                requested = report.requested,
                confirmed = report.confirmed,
                unconfirmed = report.unconfirmed.len(),
                "脚本执行器关停完成"
            );
        }
        report
    }

    /// 已登记运行条数（含已结束但仍在保留窗口内的运行）。
    #[must_use]
    pub fn retained_runs(&self) -> usize {
        lock(&self.state).runs.len()
    }
}

impl Drop for ScriptRunner {
    /// 兜底：执行器释放（daemon 退出）时取消在飞运行并有界等待收敛，
    /// 未能在窗口内确认的运行会写「回收未确认」警告。
    fn drop(&mut self) {
        self.shutdown(SCRIPT_SHUTDOWN_GRACE);
    }
}

struct SpawnSpec {
    program: PathBuf,
    arguments: Vec<OsString>,
    workdir: PathBuf,
    clear_env: bool,
    environment: Vec<(OsString, Option<OsString>)>,
    timeout: Option<Duration>,
}

enum Trigger {
    Exited(std::io::Result<ExitStatus>),
    Stop { force: bool },
    Timeout,
}

async fn execute(
    state: Arc<Mutex<RunnerState>>,
    run: Arc<ScriptRun>,
    sink: Arc<dyn ScriptEventSink>,
    entry: ManagedScriptEntry,
    spec: SpawnSpec,
    mut stop_rx: mpsc::Receiver<bool>,
    drains: Arc<DrainTracker>,
) {
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.arguments)
        .current_dir(child_facing_path(&spec.workdir))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if spec.clear_env {
        command.env_clear();
    }
    for (key, value) in &spec.environment {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    let reaper = ProcessTreeReaper::configure(&mut command);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            *lock(&run.reap) = Some(ReapOutcome::SpawnFailed);
            let _ = run.finish(
                ScriptRunState::Failed,
                None,
                Some((ScriptLifecyclePhase::Failed, sink.as_ref())),
            );
            run.release_lease();
            release_terminal(&state);
            tracing::warn!(
                script_id = entry.script_id.as_str(),
                kind = ?err.kind(),
                "受管脚本派生失败"
            );
            return;
        }
    };

    // Job 指派必须在派生之后、对外可见（`Running` 与输出现身）之前完成：
    // 这样会话生命周期事件描述的就是已纳管进程树，而不是「可能已逃逸」的进程。
    #[cfg(windows)]
    let reaper = reaper.map(|reaper| reaper.assign_child(&child));

    let pid = child.id();
    // 进程标识必须落库：关停超时取消任务后，只能靠它兜底收敛残留进程树。
    run.pid.store(pid.unwrap_or(0), Ordering::Release);
    // 状态写入与 `Started` 事件在同一临界区：等待者绝不会在事件之前看到 `Running`。
    let (started, started_outcome) = run.transition(
        ScriptRunState::Running,
        Some((ScriptLifecyclePhase::Started, sink.as_ref())),
    );
    if started_outcome.rejected() {
        // 终态不可逆：运行在派生与登记之间已被取消，`Started` 绝不补发；
        // 子进程仍按下面的回收流程有界终止，不留游离进程树。
        tracing::debug!(
            script_id = entry.script_id.as_str(),
            state = ?started.state,
            "脚本运行已进入终态，跳过 Started 事件"
        );
    }

    // 句柄必须随运行一起持有：终态后在这里有界 join，关停时先 abort 再等待。
    // 存进 `ScriptRun` 而不是丢掉，才能把「输出流是否收口」变成可判别的证据。
    let budget = Arc::clone(&run.output);
    let mut readers = JoinSet::new();
    if let Some(stdout) = child.stdout.take() {
        let budget = Arc::clone(&budget);
        let tracker = Arc::clone(&drains);
        readers.spawn(async move {
            let _guard = tracker.enter();
            drain(stdout, budget).await;
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let budget = Arc::clone(&budget);
        let tracker = Arc::clone(&drains);
        readers.spawn(async move {
            let _guard = tracker.enter();
            drain(stderr, budget).await;
        });
    }
    *lock(&run.drains) = Some(readers);

    let timeout = spec.timeout;
    let deadline = timeout.map(|limit| tokio::time::Instant::now() + limit);

    // 用 try_wait 轮询而不是长期持有 `child.wait()` future：
    // 后者会把 `child` 的独占借用一直抳住，导致终止阶段无法再取 `&mut child`。
    let trigger = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Trigger::Exited(Ok(status)),
            Ok(None) => {}
            Err(err) => break Trigger::Exited(Err(err)),
        }
        if deadline.is_some_and(|deadline| tokio::time::Instant::now() >= deadline) {
            break Trigger::Timeout;
        }
        tokio::select! {
            () = tokio::time::sleep(WAIT_POLL_INTERVAL) => {}
            request = stop_rx.recv() => break Trigger::Stop { force: request.unwrap_or(true) },
        }
    };

    let mut reap = ReapOutcome::NotRequired;
    let mut waited: Option<ExitStatus> = None;
    let mut stopped = false;
    match trigger {
        Trigger::Exited(Ok(status)) => waited = Some(status),
        Trigger::Exited(Err(_)) => {
            // 等待出错时子进程状态不确定：补一次终止，让管道尽快关闭，
            // 否则下面的 drain 归集会白白等满整个窗口。
            let _ = child.start_kill();
            reap = ReapOutcome::ReapUnconfirmed;
        }
        Trigger::Stop { force } => {
            stopped = true;
            let _ = run.transition(ScriptRunState::Stopping, None);
            let attempt = terminate_and_reap(
                started.run_id.as_str(),
                &mut child,
                pid,
                reaper.as_ref(),
                force,
                &mut reap,
                &mut stop_rx,
            )
            .await;
            waited = attempt.status;
            record_termination(&run, attempt.report);
        }
        Trigger::Timeout => {
            stopped = true;
            let _ = run.transition(ScriptRunState::Stopping, None);
            let attempt = terminate_and_reap(
                started.run_id.as_str(),
                &mut child,
                pid,
                reaper.as_ref(),
                true,
                &mut reap,
                &mut stop_rx,
            )
            .await;
            waited = attempt.status;
            record_termination(&run, attempt.report);
        }
    }

    *lock(&run.reap) = Some(reap);
    let final_state = if stopped {
        ScriptRunState::Cancelled
    } else if waited.is_some() {
        ScriptRunState::Exited
    } else {
        ScriptRunState::Failed
    };
    let exit_code = waited.and_then(|status| status.code());
    let phase = match final_state {
        ScriptRunState::Exited => ScriptLifecyclePhase::Exited,
        ScriptRunState::Cancelled => ScriptLifecyclePhase::Stopped,
        _ => ScriptLifecyclePhase::Failed,
    };
    // 终态与对应事件同一临界区；若关停已先写入终态，这里被拒绝且不再补发事件。
    let (snapshot, _outcome) = run.finish(final_state, exit_code, Some((phase, sink.as_ref())));
    run.release_lease();
    // 事件已下发之后才归集输出读取：join 绝不推迟终态事件，但必须在子进程
    // 已退出/已终止之后有界收口；未收口就如实登记「回收未确认」。
    if !join_drains(&run.drains, SCRIPT_DRAIN_JOIN_GRACE).await {
        *lock(&run.reap) = Some(ReapOutcome::ReapUnconfirmed);
        tracing::warn!(
            run_id = snapshot.run_id.as_str(),
            script_id = snapshot.script_id.as_str(),
            grace_ms = u64::try_from(SCRIPT_DRAIN_JOIN_GRACE.as_millis()).unwrap_or(0),
            "脚本输出读取任务未在归集窗口内收口，登记回收未确认"
        );
    }
    release_terminal(&state);
}

/// 一次终止尝试的结果：退出状态与证明报告。
struct TerminationAttempt {
    status: Option<ExitStatus>,
    report: Option<TreeTerminationReport>,
}

#[allow(clippy::too_many_arguments)]
async fn terminate_and_reap(
    run_id: &str,
    child: &mut tokio::process::Child,
    pid: Option<u32>,
    reaper: Option<&ProcessTreeReaper>,
    force: bool,
    reap: &mut ReapOutcome,
    stop_rx: &mut mpsc::Receiver<bool>,
) -> TerminationAttempt {
    // 强制终止途中若客户端再次要求强制，就地升级为硬终止。
    let escalate = stop_rx.try_recv().unwrap_or(false);
    let termination = match (reaper, pid) {
        (Some(reaper), Some(pid)) => reaper.terminate(pid, force || escalate).await,
        // 没有进程树终止器（平台无机制或 spawn 未给出 pid）：只能直接终止子进程。
        _ => {
            let outcome = if child.start_kill().is_ok() {
                TreeTerminationOutcome::Succeeded
            } else {
                TreeTerminationOutcome::Failed
            };
            TreeTerminationReport::from_outcome(
                pid.unwrap_or_default(),
                ProcessTreeMechanism::DirectChild,
                None,
                Duration::ZERO,
                outcome,
            )
        }
    };
    // 证明报告与 `run_id` 绑定后才写入日志：证据必须能回挂到具体运行。
    log_script_termination(run_id, &termination);
    // 证据仍仅作诊断：未报告成功时补一次硬终止（与旧 bool 行为一致）。
    if !termination.is_success() {
        let _ = child.start_kill();
    }
    // 第一段：有界等待确认退出。
    if let Some(status) = poll_exit(child, SCRIPT_REAP_WINDOW).await {
        *reap = ReapOutcome::ExitedAfterStop;
        return TerminationAttempt {
            status: Some(status),
            report: Some(termination),
        };
    }
    // 回收窗口内未确认退出：补一次硬终止，仍有界等待，绝不无限期阻塞。
    let _ = child.start_kill();
    let status = poll_exit(child, SCRIPT_REAP_WINDOW).await;
    *reap = if status.is_some() {
        ReapOutcome::ExitedAfterStop
    } else {
        ReapOutcome::ReapUnconfirmed
    };
    TerminationAttempt {
        status,
        report: Some(termination),
    }
}

/// 保存本次终止的证明报告（daemon 内部证据，不进入协议）。
fn record_termination(run: &ScriptRun, report: Option<TreeTerminationReport>) {
    if let Some(report) = report {
        *lock(&run.termination) = Some(report);
    }
}

/// 有界轮询子进程退出：窗口内退出返回状态，否则返回 `None`（不宣称已回收）。
async fn poll_exit(child: &mut tokio::process::Child, window: Duration) -> Option<ExitStatus> {
    let deadline = tokio::time::Instant::now() + window;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => return None,
        }
        if tokio::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(WAIT_POLL_INTERVAL).await;
    }
}

async fn drain<R: AsyncRead + Unpin>(mut reader: R, budget: Arc<OutputBudget>) {
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) => return,
            Ok(read) => budget.push(&buffer[..read]),
            Err(_) => return,
        }
    }
}

/// 有界归集 stdout/stderr 读取任务：全部收口返回 `true`，窗口用尽返回 `false`。
///
/// 只在子进程**已确认退出或已终止之后**调用：管道写端此时已关闭，读取者会在
/// 读到 EOF 后自然结束，所以窗口内收口是常态。窗口用尽则中止剩余任务并返回
/// `false`，句柄随 `JoinSet` 丢弃一并回收，绝不留无法核对的游离任务。
///
/// 本函数由运行任务调用（而不是 drain 任务内部调用），因此不存在自 join 死锁。
async fn join_drains(drains: &Mutex<Option<JoinSet<()>>>, window: Duration) -> bool {
    // 句柄先取出再 await：绝不在持有同步锁时等待任务。
    let Some(mut readers) = lock(drains).take() else {
        return true;
    };
    let deadline = tokio::time::Instant::now() + window;
    let mut drained = true;
    while !readers.is_empty() {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            drained = false;
            readers.abort_all();
            break;
        }
        match tokio::time::timeout(remaining, readers.join_next()).await {
            // 任务被 panic 中止同样算收口：句柄已经回收，不再有游离读取者。
            Ok(Some(_)) => {}
            // 空集合 `join_next` 返回 `None`，与超时分支必须分开处理。
            Ok(None) => break,
            Err(_) => {
                drained = false;
                readers.abort_all();
                break;
            }
        }
    }
    drained
}

/// 先中止一组输出读取任务（关停路径用；等待归零由调用方统一有界进行）。
fn abort_drains(drains: &Mutex<Option<JoinSet<()>>>) {
    if let Some(mut readers) = lock(drains).take() {
        readers.abort_all();
        drop(readers);
    }
}

/// 进程树终止器。
///
/// Windows：每个 run 一个匿名 Job Object（`KILL_ON_JOB_CLOSE`）+ 「Job 计数 + 最近快照」
/// 双判据；Job 不可用（开关关闭、创建失败、指派被拒）时如实降级为 `taskkill /T` 并只报 E0。
/// Unix：子进程自成进程组后交由 `soxu-core` 的会话/组成员枚举 + `TERM`→`KILL` + 身份复核
/// 共享实现（PTY / 脚本 / 驱动三处同一套判据）。两条路径都带**有界等待**。
struct ProcessTreeReaper {
    /// Windows：`taskkill.exe` 的绝对路径（Unix 走共享实现，不需要它）。
    #[cfg(windows)]
    program: PathBuf,
    /// Windows：本 run 的匿名 Job（未启用/创建失败时为 `None`）。
    #[cfg(windows)]
    job: Option<ProcessJob>,
    /// Windows：Job 不可用的稳定原因（`job_disabled` / `job_create_failed` / `assign_denied`）。
    #[cfg(windows)]
    degraded_reason: Option<String>,
}

impl ProcessTreeReaper {
    fn configure(command: &mut Command) -> Option<Self> {
        #[cfg(unix)]
        {
            command.process_group(0);
            // 进程组已建立；系统缺少 `kill` 时共享实现会如实报 `kill_program_missing`，
            // 但那时仍应保留既有直接子进程终止语义，因此这里不阻断派生。
            Some(Self {})
        }
        #[cfg(windows)]
        {
            let _ = command;
            let program = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|path| path.join("System32").join("taskkill.exe"))
                .filter(|path| path.is_file())
                .unwrap_or_else(|| PathBuf::from("taskkill.exe"));
            // Job 必须在 spawn 之前创建，才能在派生后立即指派。
            let state = ProcessJob::create();
            let degraded_reason = state.degraded_reason().map(str::to_owned);
            if let Some(reason) = degraded_reason.as_deref() {
                tracing::warn!(
                    mechanism = "windows_taskkill",
                    evidence = "unverified",
                    active_processes = Option::<u32>::None,
                    elapsed_ms = 0u64,
                    degraded_reason = reason,
                    "脚本域 Job Object 不可用，降级至 taskkill"
                );
            }
            Some(Self {
                program,
                job: state.into_job(),
                degraded_reason,
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = command;
            None
        }
    }

    /// spawn 之后、对外可见之前把子进程指派进 Job。
    ///
    /// 指派失败如实降级：后续终止走 `taskkill`，并在报告里留下 `assign_denied`。
    #[cfg(windows)]
    fn assign_child(mut self, child: &tokio::process::Child) -> Self {
        let Some(job) = self.job.take() else {
            return self;
        };
        // `tokio::process::Child` 只在 Windows 暴露原始句柄：取到即指派，取不到就降级。
        let assigned: Option<bool> = child
            .raw_handle()
            .map(|handle: RawHandle| job.assign(handle as isize));
        if assigned == Some(true) {
            self.job = Some(job);
        } else {
            self.degraded_reason = Some("assign_denied".to_owned());
            tracing::warn!(
                mechanism = "windows_taskkill",
                evidence = "unverified",
                active_processes = Option::<u32>::None,
                elapsed_ms = 0u64,
                degraded_reason = "assign_denied",
                "脚本域 Job Object 指派失败，降级至 taskkill"
            );
        }
        self
    }

    async fn terminate(&self, pid: u32, force: bool) -> TreeTerminationReport {
        #[cfg(windows)]
        {
            if let Some(job) = self.job.as_ref() {
                return self.terminate_with_job(job, pid, force).await;
            }
            let report = self.terminate_with_taskkill(pid, force).await;
            match self.degraded_reason.as_deref() {
                Some(reason) => report.with_degraded_reason(reason),
                None => report,
            }
        }
        #[cfg(unix)]
        {
            // 共享 Unix 实现是阻塞的（全表快照 + 有界轮询）：放到阻塞线程池，不占用运行任务。
            // 总预算沿用脚本回收窗口，不因成员枚举而放大。
            match tokio::task::spawn_blocking(move || {
                terminate_unix_session_report(pid, force, SCRIPT_REAP_WINDOW)
            })
            .await
            {
                Ok(report) => report,
                Err(_) => TreeTerminationReport::unverified_with(
                    pid,
                    ProcessTreeMechanism::UnixGroupSignal,
                    None,
                    "termination_task_failed",
                    Vec::new(),
                    Duration::ZERO,
                ),
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (self, force);
            TreeTerminationReport::from_outcome(
                pid,
                ProcessTreeMechanism::Unsupported,
                None,
                Duration::ZERO,
                TreeTerminationOutcome::Unsupported,
            )
        }
    }

    /// Windows 双判据终止：`taskkill /T` + Job 计数 + 最近快照复核。
    ///
    /// 快照只抓两次（终止前记录、计数归零后复核），不逐 PID 轮询全表；
    /// 总时长仍受既有 5 秒宽限约束。
    #[cfg(windows)]
    async fn terminate_with_job(
        &self,
        job: &ProcessJob,
        pid: u32,
        force: bool,
    ) -> TreeTerminationReport {
        let started = Instant::now();
        // ① 终止开始前抓一次快照：后代身份固定在终止之前；成员列表同时取一次，
        //    用与区分「容器内」与「建时竞态漏在容器外」。
        let before_members = job.members();
        let witness = SnapshotWitness::capture(
            pid,
            before_members
                .as_ref()
                .map(|members| members.pids.as_slice()),
        );
        let outside_job: Vec<u32> = witness
            .outside_job()
            .iter()
            .map(|identity| identity.pid)
            .collect();
        // ② 建时竞态遗漏在 Job 之外的成员：只对**身份已核实**的后代逐个直接终止；
        //    未核实者不得 `taskkill`（可能误杀陈旧 ppid 命中的系统进程）。
        for outside in witness.terminable_outside_job() {
            let _ = self.terminate_with_taskkill(outside.pid, true).await;
        }
        // ③ 既有 taskkill /T（退出码本身不构成 E3）。
        let _ = self.terminate_with_taskkill(pid, force).await;

        // ④ 有界轮询内核活动成员计数。
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut active_processes = None;
        let mut query_failed = false;
        loop {
            match job.active_processes() {
                Some(count) => {
                    active_processes = Some(count);
                    if count == 0 {
                        break;
                    }
                }
                None => {
                    query_failed = true;
                    break;
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(WAIT_POLL_INTERVAL).await;
        }

        // ⑤ 计数归零后再抓一次快照复核（容器外的后代）。
        let snapshot = if active_processes == Some(0) && !query_failed {
            witness.verify()
        } else {
            SnapshotVerdict::NotChecked
        };
        // 残留诊断必须在终止动作之后取，否则会把已被内核终止的成员当成残留。
        let members = job.members();
        TreeTerminationReport::from_windows_job_and_snapshot(
            pid,
            WindowsJobObservation {
                active_processes,
                member_pids: members
                    .as_ref()
                    .map(|members| members.pids.clone())
                    .unwrap_or_default(),
                members_truncated: members.as_ref().is_some_and(|members| members.truncated),
            },
            snapshot,
            &outside_job,
            started.elapsed(),
        )
    }

    /// 只下发一次树终止命令（Windows `taskkill /T`），有界等待。
    #[cfg(windows)]
    async fn terminate_with_taskkill(&self, pid: u32, force: bool) -> TreeTerminationReport {
        let started = Instant::now();
        let requested_signal = ProcessTreeMechanism::native_signal(force);
        let mut command = Command::new(&self.program);
        command.args(["/PID", &pid.to_string(), "/T"]);
        if force {
            command.arg("/F");
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let outcome = match tokio::time::timeout(Duration::from_secs(5), command.status()).await {
            Ok(Ok(status)) if status.success() => TreeTerminationOutcome::Succeeded,
            Ok(Ok(_)) => TreeTerminationOutcome::Failed,
            Ok(Err(_)) => TreeTerminationOutcome::SpawnFailed,
            Err(_) => TreeTerminationOutcome::TimedOut,
        };
        TreeTerminationReport::from_outcome(
            pid,
            ProcessTreeMechanism::native(),
            requested_signal,
            started.elapsed(),
            outcome,
        )
    }
}

/// 把脚本域证明报告写入结构化日志（带 `run_id`，可回挂到具体运行）。
fn log_script_termination(run_id: &str, report: &TreeTerminationReport) {
    if report.is_success() {
        tracing::debug!(
            run_id,
            root_pid = report.root_pid,
            mechanism = report.mechanism.as_str(),
            evidence = report.evidence.as_str(),
            active_processes = report.active_processes,
            residual_pids = ?report.residual_pids,
            elapsed_ms = report.elapsed_ms,
            degraded_reason = report.degraded_reason.as_deref().unwrap_or(""),
            "脚本域进程树终止结论"
        );
    } else {
        tracing::warn!(
            run_id,
            root_pid = report.root_pid,
            mechanism = report.mechanism.as_str(),
            evidence = report.evidence.as_str(),
            active_processes = report.active_processes,
            residual_pids = ?report.residual_pids,
            elapsed_ms = report.elapsed_ms,
            degraded_reason = report.degraded_reason.as_deref().unwrap_or(""),
            "脚本域进程树终止未能确认收敛"
        );
    }
}

fn require_approval(
    entry: &ManagedScriptEntry,
    approval_id: Option<&str>,
) -> Result<(), ActionableError> {
    if !entry.risk.requires_approval() {
        return Ok(());
    }
    if approval_id.is_some_and(|id| !id.trim().is_empty()) {
        return Ok(());
    }
    Err(ActionableError::new(
        ErrorCode::PolicyDenied,
        format!("高风险脚本 `{}` 缺少逐次审批标记", entry.script_id.as_str()),
        "该脚本未执行，未派生子进程，也没有修改任何文件",
        "请先在审批卡上逐次批准，并在启动请求中携带 approval_id",
    ))
}

fn build_arguments(
    entry: &ManagedScriptEntry,
    user: &ScriptUserArguments,
) -> Result<Vec<OsString>, ActionableError> {
    let policy = &entry.argument_policy;
    if !policy.accepts_user_arguments && !user.as_slice().is_empty() {
        return Err(ActionableError::new(
            ErrorCode::ValidationFailed,
            "该脚本不接受透传参数",
            "该脚本未执行",
            "请移除请求中的 user_arguments 后重试",
        ));
    }
    if user.as_slice().len() > usize::from(policy.max_user_arguments) {
        return Err(ActionableError::new(
            ErrorCode::ValidationFailed,
            format!("透传参数条数超出上限（{} 条）", policy.max_user_arguments),
            "该脚本未执行",
            "请减少透传参数条数后重试",
        ));
    }
    let limit = usize::from(policy.max_user_argument_bytes);
    for argument in user.as_slice() {
        if argument.as_str().len() > limit {
            return Err(ActionableError::new(
                ErrorCode::ValidationFailed,
                format!("单条透传参数超过 {limit} 字节上限"),
                "该脚本未执行",
                "请缩短该参数或改用固定参数声明",
            ));
        }
    }
    let mut arguments: Vec<OsString> = policy
        .fixed_arguments
        .as_slice()
        .iter()
        .map(|argument| OsString::from(argument.as_str()))
        .collect();
    arguments.extend(
        user.as_slice()
            .iter()
            .map(|argument| OsString::from(argument.as_str())),
    );
    Ok(arguments)
}

fn build_environment(
    entry: &ManagedScriptEntry,
    shared_cargo_target: Option<&Path>,
) -> (bool, Vec<(OsString, Option<OsString>)>) {
    let clear = !entry.env_policy.inherits_parent_env;
    let mut environment = Vec::new();
    let mut seen = BTreeSet::new();
    for key in &entry.env_policy.allow_keys {
        if !seen.insert(key.as_str().to_owned()) {
            continue;
        }
        if let Some(value) = std::env::var_os(key.as_str()) {
            environment.push((OsString::from(key.as_str()), Some(value)));
        }
    }
    // 共享 Cargo 目标目录：显式白名单或父环境中确有 CARGO_TARGET_DIR 值时尊重用户覆盖，
    // 否则注入受控根内的共享目录。
    let explicit_cargo_target = std::env::var_os("CARGO_TARGET_DIR").is_some()
        && (entry
            .env_policy
            .allow_keys
            .iter()
            .any(|key| key.as_str().eq_ignore_ascii_case("CARGO_TARGET_DIR"))
            || !clear);
    if !explicit_cargo_target && let Some(target) = shared_cargo_target {
        environment.push((
            OsString::from("CARGO_TARGET_DIR"),
            Some(target.as_os_str().to_os_string()),
        ));
    }
    (clear, environment)
}

/// 解析脚本程序：带路径分隔符必须是存在的绝对文件，裸名按 `PATH` 查找。
fn resolve_program(program: &ScriptProgram) -> Result<PathBuf, ActionableError> {
    let raw = program.as_str();
    if raw.contains('/') || raw.contains('\\') {
        let path = PathBuf::from(raw);
        if !path.is_absolute() {
            return Err(ActionableError::new(
                ErrorCode::ValidationFailed,
                "脚本程序路径必须是绝对路径",
                "该脚本未执行",
                "请在 paseo.json 中改用绝对程序路径或裸程序名",
            ));
        }
        if !path.is_file() {
            return Err(ActionableError::new(
                ErrorCode::ValidationFailed,
                format!("脚本程序不存在：{raw}"),
                "该脚本未执行",
                "请确认程序路径存在且是可执行文件",
            ));
        }
        return Ok(path);
    }
    let Some(path) = std::env::var_os("PATH") else {
        return Err(program_missing(raw));
    };
    for directory in std::env::split_paths(&path).filter(|dir| dir.is_absolute()) {
        let candidate = directory.join(raw);
        if candidate.is_file() {
            return Ok(candidate);
        }
        if cfg!(windows) {
            let executable = candidate.with_extension("exe");
            if executable.is_file() {
                return Ok(executable);
            }
        }
    }
    Err(program_missing(raw))
}

fn program_missing(raw: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::ValidationFailed,
        format!("未在 PATH 中找到脚本程序：{raw}"),
        "该脚本未执行",
        "请安装该程序或改用绝对路径声明，并确认 PATH 对守护进程可见",
    )
}

impl Drop for ScriptRun {
    /// 兜底：即便任务被异常丢弃、没走到终态，也不把并发容量永久占住。
    fn drop(&mut self) {
        let permit = self.lease.get_mut().ok().and_then(Option::take);
        drop(permit);
    }
}

/// 并发已达上限的可执行错误（未派生子进程）。
fn capacity_error() -> ActionableError {
    ActionableError::new(
        ErrorCode::Conflict,
        format!("并行的受管脚本已达上限（{SCRIPT_MAX_CONCURRENT_RUNS} 个）"),
        "该脚本未执行，未派生子进程，已有运行不受影响",
        "请等待其他脚本结束或停止不需要的运行后重试",
    )
}

/// 工作区标识：沿用守护进程对工作区目录的稳定命名口径（目录名）。
fn unknown_run(run_id: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::NotFound,
        format!("未找到脚本运行：{run_id}"),
        "该查询未返回任何运行数据",
        "请确认 run_id 属于当前守护进程实例，并重新查询清单后启动",
    )
}

fn emit_lifecycle(
    sink: &dyn ScriptEventSink,
    phase: ScriptLifecyclePhase,
    snapshot: &ScriptRunSnapshot,
) {
    sink.emit(ScriptLifecycleEvent {
        phase,
        run: snapshot.clone(),
        occurred_at: Utc::now(),
    });
}

fn release_terminal(state: &Arc<Mutex<RunnerState>>) {
    let mut guard = lock(state);
    while guard.runs.len() > SCRIPT_MAX_RETAINED_RUNS {
        let position = {
            let view = &*guard;
            view.order
                .iter()
                .position(|id| view.runs.get(id).is_some_and(|run| run.is_terminal()))
        };
        let Some(position) = position else {
            return;
        };
        let run_id = guard.order.remove(position);
        guard.runs.remove(&run_id);
        guard.idempotent.retain(|_, value| *value != run_id);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;

    /// 一个永不结束的读取者，模拟“管道写端仍被持有、EOF 还没到”的 drain 任务。
    fn stuck_readers(tracker: &Arc<DrainTracker>, count: usize) -> JoinSet<()> {
        let mut readers = JoinSet::new();
        for _ in 0..count {
            let tracker = Arc::clone(tracker);
            readers.spawn(async move {
                let _guard = tracker.enter();
                pending::<()>().await;
            });
        }
        readers
    }

    /// 归集必须**有界**：窗口内未收口就返回 `false` 并 abort，绝不无限期挂起。
    #[tokio::test]
    async fn join_drains_is_bounded_and_aborts_stragglers() {
        let tracker = Arc::new(DrainTracker::default());
        let drains = Mutex::new(Some(stuck_readers(&tracker, 2)));
        // 任务在被轮询前不计入活动数：这里只能有界等待它们真正开始运行。
        let deadline = Instant::now() + Duration::from_secs(1);
        while tracker.active() < 2 {
            assert!(Instant::now() < deadline, "两个读取者必须在窗口内开始运行");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        let started = Instant::now();
        assert!(
            !join_drains(&drains, Duration::from_millis(100)).await,
            "窗口内未收口必须如实返回未收口"
        );
        let elapsed = started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(80),
            "归集不得提前放弃：{elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "归集必须有界，实际等待 {elapsed:?}"
        );
        assert!(
            lock(&drains).is_none(),
            "句柄必须已被取出，不留无法核对的游离任务"
        );

        // abort 后计数在运行时推进后归零：不会因为“没人 await”而永久占用。
        let deadline = Instant::now() + Duration::from_secs(2);
        while tracker.active() > 0 {
            assert!(Instant::now() < deadline, "abort 后 drain 计数未归零");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// 空集合同样有界：`join_next()` 返回 `None` 而不是等待整个窗口。
    #[tokio::test]
    async fn join_drains_returns_immediately_when_empty() {
        let drains: Mutex<Option<JoinSet<()>>> = Mutex::new(None);
        let started = Instant::now();
        assert!(join_drains(&drains, Duration::from_secs(30)).await);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "空集合不得等满窗口：{:?}",
            started.elapsed()
        );

        let tracker = Arc::new(DrainTracker::default());
        let empty = Mutex::new(Some(JoinSet::new()));
        let started = Instant::now();
        assert!(join_drains(&empty, Duration::from_secs(30)).await);
        assert!(tracker.active() == 0);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "已收口的集合不得等满窗口：{:?}",
            started.elapsed()
        );
    }
}
