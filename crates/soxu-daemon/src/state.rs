//! 守护进程核心运行态、RPC 命令调度器与单调游标广播总线。

use crate::pairing::PairingManager;
use crate::pty::{PtyBackend, PtyEventSink, PtyHost, discover_or_unavailable};
use crate::schedules::{FinishOutcome, ScheduleEventSink, ScheduleService, TickReport};
use crate::scripts::{FeatureGate, ScriptEventSink, ScriptService};
use crate::store::{
    EVENT_RETENTION_ENV, EVENT_RETENTION_INTERVAL_ENV, RetentionConfig, RetentionState,
    SqliteStore, StorageStats,
};
use anyhow::Result;
use chrono::Utc;
use soxu_core::{CoreOrchestrator, DraftSaveOutcome, ReconcileRequest};
use soxu_magpie::{EnvironmentMode, discover_environment};
use soxu_protocol::{
    ActionableError, ActiveTurnBehavior, ApprovalAuditRecord, ApprovalItemSnapshot,
    CheckpointBaseline, CheckpointCoverageSummary, CheckpointDiffCompareRequest,
    CheckpointDiffCompareResult, CheckpointDiffFileSummary, CheckpointDiffHunkSummary,
    CheckpointDiffIncompleteReason, CheckpointId, CheckpointOmissionReason,
    CheckpointOmissionRecord, CheckpointRecordSummary, CheckpointState, CommitContentSource,
    CommitHook, CommitIndexSyncPlan, CommitPathPreview, CommitPathRisk, CommitPlanPreview,
    CommitPreviewRequest, CommitVerificationRequirements, DaemonEvent, DaemonFeature,
    DiffReviewPayload, DiffReviewSkipReason, ErrorCode, EventEnvelope, FileTreeEntryKind,
    FileTreeIncomplete, FixedDiffEndpoint, GitOperationId, GitPathChange, GitPathChangeKind,
    GitPlanBlocker, HandoffAnchorCard, HealthSnapshot, ListCheckpointsRequest,
    ListCheckpointsResult, PROTOCOL_VERSION, PairedDeviceSummary, PendingUserInputRequest,
    PermissionLevel, ProjectSummary, PtyCommand, PtyEvent, QueuedMessageItem, QuickChatSummary,
    ReadDiffReviewRequest, RewindActionScope, RewindPathPreview, RewindPlanPreview,
    RewindPreviewRequest, RewindTargetAction, RewindWorktreeTarget, RpcCommand, RpcDomainCommand,
    RpcRequest, RpcResponse, RpcResultData, SafetyId, ScheduleEvent, ScheduleRunResult,
    ScriptCommand, ScriptLifecycleEvent, SessionSummary, SessionTarget, StateSnapshot,
    SubagentSummary, TurnLifecycleState, TurnMessageRole, TurnMessageSnapshot, WorkspaceBucket,
    WorkspaceDiffBase, WorkspaceDiffEndpoint, WorkspaceDiffRequest, WorkspaceDiffResult,
    WorkspaceFileEntry, WorkspaceFileTreeRequest, WorkspaceFileTreeResult, WorkspaceIsolation,
    WorkspaceSummary,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::broadcast;
use uuid::Uuid;

mod discovery;
pub mod git_write;
mod native;
mod native_context;
mod native_history;
mod native_projection;
pub(crate) mod preferences;
mod privacy;
mod registry;
mod symbols;
mod worktrees;
mod worktrees_manifest;

pub use worktrees::{WorktreeAdmission, WorktreeAdmissionRequest, WorktreeCreationRequest};

/// 默认本机 Magpie 配置目录探测（优先 `USERPROFILE`，未设置时取 `HOME`）。
#[must_use]
pub fn default_magpie_config_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join(".config").join("magpie"))
}

/// 检测本机是否启用 Magpie 协同模式。
#[must_use]
pub fn detect_local_magpie() -> bool {
    discover_environment().mode == EnvironmentMode::MagpieManaged
}

/// 宿主能力位环境变量：逗号分隔的 [`DaemonFeature`] 令牌；未设置即三组 M6 能力全关。
///
/// 线缆级 `ClientHello` 能力字段属 `soxu-protocol` 冻结范围，本阶段由宿主配置注入；
/// 将来握手携带能力集合时只需把它灌入同一个 [`FeatureGate`]，判定逻辑不变。
pub const DAEMON_FEATURES_ENV: &str = "SOXU_DAEMON_FEATURES";

/// 调度定义持久化文件名（与 `soxu-daemon.db` 同放在宿主数据目录）。
pub const SCHEDULES_STORE_FILE: &str = "schedules.json";

/// Git 操作状态目录名，相对于宿主数据目录。
///
/// 该目录只承载 Checkpoint / Safety 记录与私有 index 占位路径，位于应用数据目录内，
/// **永不进入仓库**；它的存在使 `preview_rewind` / `preview_commit` 的只读路径零写入：
/// 预览本身不改 ref、主 index、工作树，也不新建任何目录（Issue #200 红线）。
pub const GIT_STATE_DIR_NAME: &str = "git";

/// 预览票据的有效期（分钟）。
///
/// 结构化提交的 Git 侧计划不带期限，而协议 `CommitPlanPreview::expires_at` 必填；
/// 这里与结构化提交发布票据同源取 15 分钟，仅作展示与重检超时提示，
/// 不参与任何授权判定（本切片不开放写入口）。
const GIT_PREVIEW_TICKET_TTL_MINUTES: i64 = 15;

/// 调度 tick 开关：`off`/`0`/`false`/`no`/`disabled` 关闭，缺省开启。
///
/// 关闭后守护进程不再注册周期任务：定时调度与心跳都不会由宿主自动触发，
/// 只有显式调用 [`DaemonState::tick_schedules_once`] 才会推进一次。
pub const SCHEDULE_TICK_ENV: &str = "SOXU_SCHEDULE_TICK";

/// 调度 tick 间隔覆盖，单位秒（缺省 [`DEFAULT_SCHEDULE_TICK_INTERVAL_SECS`]）。
pub const SCHEDULE_TICK_INTERVAL_ENV: &str = "SOXU_SCHEDULE_TICK_SECS";

/// 默认调度 tick 间隔：30 秒。
///
/// 协议规定固定周期不得短于 60 秒、cron 粒度为 1 分钟，因此半分钟的轮询粒度
/// 已能把「到点 → 下发触发」的延迟压到半个周期以内，同时保持空转成本可忽略。
pub const DEFAULT_SCHEDULE_TICK_INTERVAL_SECS: u64 = 30;

/// 域事件出口：与 [`DaemonState`] 共用同一条「落盘 + 广播」管线。
///
/// 域服务会在自己的后台线程（脚本执行器、PTY 排流线程）里回调事件出口，
/// 因此这里只能持有可克隆的 `Arc` 句柄，绝不能反向持有 `DaemonState`
/// （否则形成 Arc 自引用环，守护进程实例永不释放）。
#[derive(Clone)]
struct DomainEventBus {
    store: Arc<SqliteStore>,
    order: Arc<Mutex<()>>,
    tx: broadcast::Sender<EventEnvelope<DaemonEvent>>,
}

impl DomainEventBus {
    /// 与 [`DaemonState::emit`] 完全同一条路径：同一把顺序锁、同一 `seq` 序列。
    fn emit(&self, mut event: DaemonEvent) -> Result<EventEnvelope<DaemonEvent>, ActionableError> {
        native_projection::redact_event(&mut event);
        let _order = self.order.lock().map_err(|_| lock_err("events"))?;
        let _scope = event_order_guard::scope();
        let envelope = self.store.append_event(&event).map_err(internal_err)?;
        let _ = self.tx.send(envelope.clone());
        Ok(envelope)
    }
    /// 注册、事件落库与提交后广播共用全局事件顺序。
    fn registry_transaction<T>(
        &self,
        operation: impl FnOnce(
            &rusqlite::Connection,
            &mut Vec<EventEnvelope<DaemonEvent>>,
        ) -> Result<T, ActionableError>,
    ) -> Result<T, ActionableError> {
        let _order = self.order.lock().map_err(|_| lock_err("events"))?;
        // 持锁期间置位线程内标记：闭包内若反向去取脚本/终端锁会立即断言失败。
        let _scope = event_order_guard::scope();
        let mut envelopes = Vec::new();
        let result = self
            .store
            .registry_transaction(|conn| operation(conn, &mut envelopes), internal_err)?;
        for envelope in envelopes {
            let _ = self.tx.send(envelope);
        }
        Ok(result)
    }
}

/// 三域服务事件 → 全局事件信封的适配器。
///
/// 域服务的事件出口是不可失败的同步 `emit`，因此这里只能吐下落盘错误并留下
/// 脱敏告警：域操作本身已经成功，不能因为事件日志写失败而反向失败一次已派生的运行。
#[derive(Clone)]
struct DomainEventSink {
    bus: DomainEventBus,
}

impl DomainEventSink {
    fn publish(&self, event: DaemonEvent) {
        if let Err(error) = self.bus.emit(event) {
            tracing::warn!(
                code = ?error.code,
                summary = %error.summary_zh,
                "M6 域事件未能写入事件日志或广播通道"
            );
        }
    }
}

impl ScriptEventSink for DomainEventSink {
    fn emit(&self, event: ScriptLifecycleEvent) {
        self.publish(DaemonEvent::ScriptLifecycleChanged(event));
    }
}

impl ScheduleEventSink for DomainEventSink {
    fn emit(&self, event: ScheduleEvent) {
        self.publish(DaemonEvent::ScheduleActivity(event));
    }
}

impl PtyEventSink for DomainEventSink {
    fn emit(&self, event: PtyEvent) {
        self.publish(DaemonEvent::PtyActivity(event));
    }
}

/// M6 三域服务：脚本、调度、受控终端。
struct DomainServices {
    scripts: ScriptService,
    schedules: ScheduleService,
    pty: PtyHost,
}

impl DomainServices {
    /// 按同一门控与同一事件总线装配三域服务。
    fn build(
        gate: &FeatureGate,
        bus: &DomainEventBus,
        data_dir: Option<&Path>,
        pty_backend: Arc<dyn PtyBackend>,
    ) -> anyhow::Result<Self> {
        let sink = Arc::new(DomainEventSink { bus: bus.clone() });
        let schedules = ScheduleService::new(gate.clone(), sink.clone());
        // 有宿主数据目录时绑定持久化定义；加载失败即 fail-closed，不带入不可信定义。
        let schedules = match data_dir {
            Some(dir) => schedules.with_store(dir.join(SCHEDULES_STORE_FILE))?,
            None => schedules,
        };
        Ok(Self {
            scripts: ScriptService::new(gate.clone(), sink.clone()),
            schedules,
            pty: PtyHost::new(gate.clone(), sink, pty_backend),
        })
    }
}

/// 准备 Git 操作状态目录（宿主数据目录下的 `git/`），返回其绝对路径。
///
/// 只建目录本身，不创建任何记录或 index：目录必须在预览前已存在，
/// 因为记录解析要求真实的独占目录（Linux 上还要求 `0700`）。
fn prepare_git_state_dir(base: &Path) -> std::io::Result<PathBuf> {
    let dir = base.join(GIT_STATE_DIR_NAME);
    if dir.is_dir() {
        return Ok(dir);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::fs::create_dir(&dir)?;
    }
    Ok(dir)
}

/// 读取宿主能力位配置；未设置时全关（M6 契约红线：能力位缺省关闭）。
fn host_feature_gate() -> FeatureGate {
    let raw = std::env::var(DAEMON_FEATURES_ENV).unwrap_or_default();
    let gate = FeatureGate::from_csv(&raw);
    let unknown = gate.declared().unknown_tokens();
    if !unknown.is_empty() {
        tracing::warn!(
            env = DAEMON_FEATURES_ENV,
            tokens = ?unknown,
            "忽略未识别的 M6 能力令牌"
        );
    }
    gate
}

/// 追平分页单页读取条数（与 t3code `READ_PAGE_SIZE = 500` 同源）。
///
/// 页面大小决定任何时刻只驻留一页事件，避免一次把全部积压载入内存。
pub const CATCH_UP_PAGE_SIZE: u32 = 500;

/// 追平可观测性与故障注入探针。
///
/// `pages_fetched` 记录真实取页次数（用于证明逐页而非一次性加载）；
/// `fail_page_query` 只在集成测试中注入存储读取失败，生产路径恒为 `false`。
#[derive(Debug, Default)]
struct CatchUpProbe {
    pages_fetched: AtomicU64,
    fail_page_query: AtomicBool,
}

/// 注册写入口的故障注入探针。
///
/// `fail_after_rows` 只在集成测试中置位：此时行已写入、事件尚未写入，
/// 用于证明「行 + 事件」确实在同一事务里同生共死，而不是各写各的。
#[derive(Debug, Default)]
struct RegistryProbe {
    fail_after_rows: AtomicBool,
}

/// 工作区活动对象快照（脚本运行数 / 活动终端数）。
///
/// 在写事务**之前**采集，事务内只读；锁序见
/// [`DaemonState::workspace_activity_snapshot`]。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct WorkspaceActivity {
    script_runs: usize,
    pty_sessions: usize,
}

/// 事件顺序锁的持有标记（线程内）。
///
/// 把「持 `order` 再取脚本/终端自身锁」这类 ABBA 锁序从「偶发永久死锁」变成
/// debug/测试构建下**立即失败**的断言（R2 阻断 1 的回归保障）。
mod event_order_guard {
    use std::cell::Cell;

    thread_local! {
        static HELD: Cell<bool> = const { Cell::new(false) };
    }

    /// 临界区作用域：进入时置位，离开（含 panic 与 `?` 提前返回）时恢复原值。
    pub(super) struct Scope(bool);

    impl Drop for Scope {
        fn drop(&mut self) {
            HELD.with(|held| held.set(self.0));
        }
    }

    pub(super) fn scope() -> Scope {
        Scope(HELD.with(|held| held.replace(true)))
    }

    pub(super) fn is_held() -> bool {
        HELD.with(Cell::get)
    }
}

/// 域生命周期在取锁前自检。全局固定从生命周期进入事件顺序锁。
pub(crate) fn assert_event_order_lock_not_held(what: &str) {
    debug_assert!(
        !event_order_guard::is_held(),
        "{what} 不得在持有事件顺序锁时获取生命周期锁"
    );
}

#[cfg(all(test, any(windows, target_os = "linux")))]
type AutoCheckpointHook = Mutex<Option<Box<dyn FnOnce() + Send>>>;
#[cfg(all(test, any(windows, target_os = "linux")))]
type AutoCheckpointDoneHook = Mutex<Option<Box<dyn FnOnce(bool) + Send>>>;

/// 守护进程共享运行时核心。
pub struct DaemonState {
    store: Arc<SqliteStore>,
    orchestrator: Mutex<CoreOrchestrator>,
    pairing: Mutex<PairingManager>,
    subagents: Mutex<BTreeMap<String, SubagentSummary>>,
    pending_inputs: Mutex<BTreeMap<String, PendingUserInputRequest>>,
    event_bus: DomainEventBus,
    native_turns: Option<native::NativeTurns>,
    discovery: discovery::DiscoverySources,
    /// 串行化忘记工作区与工作区依赖的准入。
    workspace_lifecycle: Mutex<()>,
    registry_probe: Arc<RegistryProbe>,
    git_write_lock: Mutex<()>,
    worktree_admission_lock: tokio::sync::Mutex<()>,
    worktree_lifecycle: Mutex<BTreeMap<String, worktrees::WorktreeLifecycle>>,
    daemon_fingerprint: String,
    magpie_detected: bool,
    require_auth_for_all: bool,
    feature_gate: FeatureGate,
    domain: DomainServices,
    pty_backend: Arc<dyn PtyBackend>,
    data_dir: Option<PathBuf>,
    catch_up_probe: Arc<CatchUpProbe>,
    #[cfg(test)]
    snapshot_publish_barrier: Mutex<Option<(Arc<std::sync::Barrier>, Arc<std::sync::Barrier>)>>,
    #[cfg(all(test, any(windows, target_os = "linux")))]
    auto_checkpoint_hook: AutoCheckpointHook,
    #[cfg(all(test, any(windows, target_os = "linux")))]
    auto_checkpoint_done_hook: AutoCheckpointDoneHook,
    /// 测试注入：Git 写操作执行后的终态操作记录落盘强制失败。
    #[cfg(test)]
    fail_git_terminal_save: AtomicBool,
    /// 测试注入：结构化提交发布阶段故障点（不影响生产默认路径）。
    #[cfg(test)]
    commit_publish_fault: Mutex<soxu_git::CommitPublishFault>,
}

/// 固定快照来源的代次：持有 Worktree 只读视图及全部内存目录锁，直到事件落入同一发布边界。
pub(super) struct SnapshotGuard<'a> {
    worktrees: worktrees::WorktreeSnapshot<'a>,
    orchestrator: MutexGuard<'a, CoreOrchestrator>,
    subagents: MutexGuard<'a, BTreeMap<String, SubagentSummary>>,
    pending_inputs: MutexGuard<'a, BTreeMap<String, PendingUserInputRequest>>,
}

impl SnapshotGuard<'_> {
    fn seed(&self) -> StateSnapshot {
        StateSnapshot {
            agents: self.orchestrator.agents().to_vec(),
            models: self.orchestrator.models().to_vec(),
            subagents: self.subagents.values().cloned().collect(),
            pending_inputs: self.pending_inputs.values().cloned().collect(),
            ..StateSnapshot::default()
        }
    }
}

/// 单轮维护最多执行的删除批数，防止异常超量时长时间占用维护窗口。
pub const MAX_PRUNE_BATCHES_PER_PASS: u32 = 64;

/// 一次留存维护窗口的结果（同时作为日志与测试可断言的诊断输出）。
#[derive(Debug, Clone, Copy)]
pub struct RetentionPassReport {
    /// 本轮是否启用留存。
    pub enabled: bool,
    /// 本轮发布（或续删）的已裁剪边界 `P`。
    pub published: Option<u64>,
    /// 实际删除行数。
    pub deleted: u64,
    /// 实际执行的删除批数。
    pub batches: u32,
    /// `wal_checkpoint` 返回的 `(busy, log_frames, checkpointed_frames)`。
    pub checkpoint: Option<(i64, i64, i64)>,
    /// 是否执行了磁盘回收（显式强制或阈值自动触发）。
    pub vacuumed: bool,
    /// 维护后的页级统计。
    pub stats: Option<StorageStats>,
}

/// 周期留存维护任务：只在 tokio 运行时内且未关闭时启动。
///
/// 任务持有 `Weak<DaemonState>`：宿主释放后任务自行退出，不会把守护进程续命。
/// 周期由 `SOXU_EVENT_RETENTION_INTERVAL_SECS` 覆盖（缺省 5 分钟），刻意长于 PTY
/// 回收周期：裁剪是磁盘治理，不需要秒级响应。
pub fn spawn_event_retention(state: &Arc<DaemonState>) -> Option<tokio::task::JoinHandle<()>> {
    if !state.retention_config().enabled {
        tracing::debug!(
            env = EVENT_RETENTION_ENV,
            "事件留存已关闭：不删历史、不回填双序号、不自动 VACUUM"
        );
        return None;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        // 无异步运行时（纯同步测试）时不启动周期任务，调用方可显式跑一轮 pass。
        return None;
    };
    let interval_secs = std::env::var(EVENT_RETENTION_INTERVAL_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(crate::store::DEFAULT_EVENT_RETENTION_INTERVAL_SECS);
    let weak = Arc::downgrade(state);
    Some(handle.spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // 第一次 tick 立即返回：跳过，避免启动瞬间做一次无意义裁剪。
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let Some(state) = weak.upgrade() else {
                break;
            };
            match state.run_event_retention_pass().await {
                Ok(report) if report.deleted > 0 => tracing::info!(
                    pruned_through = report.published,
                    deleted = report.deleted,
                    batches = report.batches,
                    vacuumed = report.vacuumed,
                    "事件日志留存维护完成"
                ),
                Ok(_) => {}
                Err(error) => tracing::warn!(
                    summary = %error.summary_zh,
                    detail = error.diagnostic_detail.as_deref().unwrap_or("无底层细节"),
                    "事件留存维护失败，下一轮重试"
                ),
            }
            drop(state);
        }
    }))
}

/// 调度 tick 运行配置。
///
/// 把环境变量翻译成显式结构体，因此「关闭 / 覆盖周期」可以脱离进程级环境变量单测，
/// 与留存开关 [`RetentionConfig`] 的取舍一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduleTickConfig {
    /// 是否注册周期任务（`SOXU_SCHEDULE_TICK=off` 时为 `false`）。
    pub enabled: bool,
    /// 周期长度，单位秒；恒大于 0。
    pub interval_secs: u64,
}

impl Default for ScheduleTickConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_secs: DEFAULT_SCHEDULE_TICK_INTERVAL_SECS,
        }
    }
}

impl ScheduleTickConfig {
    /// 由宿主环境翻译配置：关闭令牌与留存开关同义，周期只接受正整数秒。
    #[must_use]
    pub fn from_lookup(read: impl Fn(&str) -> Option<String>) -> Self {
        let mut config = Self::default();
        if let Some(raw) = read(SCHEDULE_TICK_ENV) {
            config.enabled = !is_disabled_token(&raw);
        }
        if let Some(secs) = read(SCHEDULE_TICK_INTERVAL_ENV)
            .and_then(|raw| raw.trim().parse::<u64>().ok())
            .filter(|secs| *secs > 0)
        {
            config.interval_secs = secs;
        }
        config
    }

    /// 读取当前进程环境。
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }
}

/// 一轮宿主驱动的调度推进结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduleTickOutcome {
    /// 本轮执行器的收敛统计。
    pub report: TickReport,
    /// 本轮判定出的 Agent 空闲快照（心跳 `only_when_idle` 的唯一依据）。
    pub agent_idle: bool,
}

/// 周期调度 tick 任务：把到点的定时与心跳定义真正推进下去。
///
/// 与 [`spawn_event_retention`] 同形：任务只持 `Weak<DaemonState>`，宿主释放后
/// 自行退出，不延长守护进程生命周期；关停也不等待它——`DaemonState` 释放后下一轮
/// `upgrade` 失败即 break。`SOXU_SCHEDULE_TICK=off` 时不注册，周期由
/// `SOXU_SCHEDULE_TICK_SECS` 覆盖（缺省 30 秒）。
pub fn spawn_schedule_tick(state: &Arc<DaemonState>) -> Option<tokio::task::JoinHandle<()>> {
    spawn_schedule_tick_with_config(state, ScheduleTickConfig::from_env())
}

/// 以显式配置启动调度 tick 任务。
///
/// 配置解析与运行时装配分开，测试可注入「关闭」或更短周期，无需改动进程环境。
/// 周期任务在无异步运行时（纯同步测试）下不启动，调用方可显式跑一轮
/// [`DaemonState::tick_schedules_once`]。
pub fn spawn_schedule_tick_with_config(
    state: &Arc<DaemonState>,
    config: ScheduleTickConfig,
) -> Option<tokio::task::JoinHandle<()>> {
    if !config.enabled {
        tracing::debug!(
            env = SCHEDULE_TICK_ENV,
            "调度 tick 已关闭：定时与心跳不会由宿主自动触发"
        );
        return None;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return None;
    };
    // 周期为 0 会让 interval 陷入忙等，构造时就收敛到 1 秒。
    let interval_secs = config.interval_secs.max(1);
    let weak = Arc::downgrade(state);
    Some(handle.spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // 第一次 tick 立即返回：启动瞬间不抢在宿主完成装配前触发。
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let Some(state) = weak.upgrade() else {
                break;
            };
            match state.tick_schedules_once() {
                // 空转（无到点、无跳过、无过期）不刷屏：只有真实动作才留 info。
                Ok(outcome) if !outcome.report.is_quiet() => tracing::info!(
                    triggered = outcome.report.triggered,
                    gated = outcome.report.gated,
                    idle_skipped = outcome.report.idle_skipped,
                    expired = outcome.report.expired,
                    agent_idle = outcome.agent_idle,
                    "调度 tick 完成"
                ),
                Ok(_) => {}
                Err(error) => tracing::warn!(
                    summary = %error.summary_zh,
                    detail = error.diagnostic_detail.as_deref().unwrap_or("无底层细节"),
                    "调度 tick 失败，下一轮重试"
                ),
            }
            drop(state);
        }
    }))
}

/// 关闭令牌：与留存开关 `off`/`0`/`false`/`no`/`disabled` 保持同一语义。
fn is_disabled_token(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "off" | "0" | "false" | "no" | "disabled"
    )
}

impl DaemonState {
    /// 打开或初始化持久化守护进程状态；传 `None` 时启用纯内存测试库。
    pub fn open(
        data_dir: Option<&Path>,
        endpoint_base_url: &str,
        require_auth_for_all: bool,
    ) -> Result<Self> {
        Self::open_with_environment(
            data_dir,
            endpoint_base_url,
            require_auth_for_all,
            discover_environment().mode,
        )
    }

    /// 使用宿主已经探测的环境模式打开状态。
    pub fn open_with_environment(
        data_dir: Option<&Path>,
        endpoint_base_url: &str,
        require_auth_for_all: bool,
        environment_mode: EnvironmentMode,
    ) -> Result<Self> {
        Self::open_with_environment_and_retention(
            data_dir,
            endpoint_base_url,
            require_auth_for_all,
            environment_mode,
            RetentionConfig::from_env(),
        )
    }

    /// 显式给定留存配置打开状态（集成测试与嵌入式宿主专用）。
    ///
    /// 留存配置必须在打开时注入：`head_seq` 的回填、`latest_seq` 的退化语义都取决于
    /// 打开时的开关，事后注入会让“关闭时不回填”的承诺失真。
    pub fn open_with_retention(
        data_dir: Option<&Path>,
        endpoint_base_url: &str,
        require_auth_for_all: bool,
        retention: RetentionConfig,
    ) -> Result<Self> {
        Self::open_with_environment_and_retention(
            data_dir,
            endpoint_base_url,
            require_auth_for_all,
            discover_environment().mode,
            retention,
        )
    }

    fn open_with_environment_and_retention(
        data_dir: Option<&Path>,
        endpoint_base_url: &str,
        require_auth_for_all: bool,
        environment_mode: EnvironmentMode,
        retention: RetentionConfig,
    ) -> Result<Self> {
        let store = match data_dir {
            Some(dir) => SqliteStore::open_with_retention(&dir.join("soxu-daemon.db"), retention)?,
            None => SqliteStore::open_in_memory_with_retention(retention)?,
        };
        let daemon_fingerprint = store.get_or_create_daemon_fingerprint()?;
        let pairing = PairingManager::new(daemon_fingerprint.clone(), endpoint_base_url.to_owned());
        let (events_tx, _) = broadcast::channel(512);
        let store = Arc::new(store);
        let event_bus = DomainEventBus {
            store: Arc::clone(&store),
            order: Arc::new(Mutex::new(())),
            tx: events_tx,
        };
        let magpie_detected = environment_mode == EnvironmentMode::MagpieManaged;
        // M6：能力位来自宿主配置（缺省全关），三域服务在装配阶段一次性完成接线。
        let feature_gate = host_feature_gate();
        let (pty_backend, pty_error) = discover_or_unavailable();
        if let Some(error) = pty_error {
            tracing::warn!(summary = %error.summary_zh, "受控终端本次不可用（不影响守护进程启动）");
        }
        let domain = DomainServices::build(
            &feature_gate,
            &event_bus,
            data_dir,
            Arc::clone(&pty_backend),
        )?;
        // Git 操作状态目录：在宿主数据目录内一次性准备（绝不进入仓库）。
        // 只在这里建目录，预览路径因此保持零写入；准备失败仅告警，
        // 后续预览会以明确的三要素错误拒绝服务，而不是隐式建目录。
        if let Some(dir) = data_dir
            && let Err(error) = prepare_git_state_dir(dir)
        {
            tracing::warn!(
                detail = %error,
                "Git 操作状态目录准备失败：Git 预览将拒绝服务"
            );
        }

        Ok(Self {
            store,
            orchestrator: Mutex::new(CoreOrchestrator::new()),
            pairing: Mutex::new(pairing),
            subagents: Mutex::new(BTreeMap::new()),
            pending_inputs: Mutex::new(BTreeMap::new()),
            event_bus,
            native_turns: None,
            discovery: discovery::DiscoverySources::default(),
            workspace_lifecycle: Mutex::new(()),
            registry_probe: Arc::new(RegistryProbe::default()),
            git_write_lock: Mutex::new(()),
            worktree_admission_lock: tokio::sync::Mutex::new(()),
            worktree_lifecycle: Mutex::new(BTreeMap::new()),
            daemon_fingerprint,
            magpie_detected,
            require_auth_for_all,
            feature_gate,
            domain,
            pty_backend,
            data_dir: data_dir.map(Path::to_path_buf),
            catch_up_probe: Arc::new(CatchUpProbe::default()),
            #[cfg(test)]
            snapshot_publish_barrier: Mutex::new(None),
            #[cfg(all(test, any(windows, target_os = "linux")))]
            auto_checkpoint_hook: Mutex::new(None),
            #[cfg(all(test, any(windows, target_os = "linux")))]
            auto_checkpoint_done_hook: Mutex::new(None),
            #[cfg(test)]
            fail_git_terminal_save: AtomicBool::new(false),
            #[cfg(test)]
            commit_publish_fault: Mutex::new(soxu_git::CommitPublishFault::None),
        })
    }

    #[must_use]
    pub fn daemon_fingerprint(&self) -> &str {
        &self.daemon_fingerprint
    }

    #[must_use]
    pub fn magpie_detected(&self) -> bool {
        self.magpie_detected
    }

    #[must_use]
    pub fn require_auth_for_all(&self) -> bool {
        self.require_auth_for_all
    }

    #[must_use]
    pub fn health(&self) -> HealthSnapshot {
        HealthSnapshot {
            status: "ok".to_owned(),
            daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol_version: PROTOCOL_VERSION,
            magpie_detected: self.magpie_detected,
        }
    }

    #[must_use]
    pub fn subscribe_events(&self) -> broadcast::Receiver<EventEnvelope<DaemonEvent>> {
        self.event_bus.tx.subscribe()
    }

    /// 当前 M6 能力门控（宿主配置注入，缺省全关）。
    #[must_use]
    pub fn feature_gate(&self) -> &FeatureGate {
        &self.feature_gate
    }

    /// 以宿主配置重设 M6 能力门控，并按新门控重建三域服务。
    ///
    /// 必须在启动装配阶段（任何域命令之前）调用：重建会丢弃域服务内存中已有的
    /// 运行登记与会话表；已落盘的调度定义会被重新加载。
    pub fn with_feature_gate(mut self, gate: FeatureGate) -> anyhow::Result<Self> {
        self.domain = DomainServices::build(
            &gate,
            &self.event_bus,
            self.data_dir.as_deref(),
            Arc::clone(&self.pty_backend),
        )?;
        self.feature_gate = gate;
        Ok(self)
    }

    /// 注入宿主提供的 PTY 后端（生产默认按 `SOXU_PTY_SHELL` 发现）。
    ///
    /// 同样只应在启动装配阶段调用，避免丢掉已经打开的终端会话。
    pub fn with_pty_backend(mut self, backend: Arc<dyn PtyBackend>) -> Self {
        let sink = Arc::new(DomainEventSink {
            bus: self.event_bus.clone(),
        });
        self.domain.pty = PtyHost::new(self.feature_gate.clone(), sink, Arc::clone(&backend));
        self.pty_backend = backend;
        self
    }

    pub fn latest_seq(&self) -> Result<u64, ActionableError> {
        self.store.latest_seq().map_err(internal_err)
    }

    /// 只读留存诊断：`H`（日志头）、`P`（已裁剪到）、现存范围与行数。
    pub fn retention_state(&self) -> Result<RetentionState, ActionableError> {
        self.store.retention_state().map_err(internal_err)
    }

    /// 当前生效的留存配置（开关、上限、周期回收）。
    #[must_use]
    pub fn retention_config(&self) -> RetentionConfig {
        self.store.retention_config()
    }

    /// 一次完整的留存维护窗口：推进并发布 `P` → 分批删行 → `PASSIVE` checkpoint
    /// →（显式强制或空闲页阈值 + 冷却满足时）`VACUUM` 回收磁盘。
    ///
    /// 每批删除之间 `yield` 一次：单批 ≤ `batch_rows` 行，批间其他写入可以拿到连接锁，
    /// 避免一次大裁剪把事件追加挡在长事务后面。
    pub async fn run_event_retention_pass(&self) -> Result<RetentionPassReport, ActionableError> {
        let config = self.retention_config();
        let mut report = RetentionPassReport {
            enabled: config.enabled,
            published: None,
            deleted: 0,
            batches: 0,
            checkpoint: None,
            vacuumed: false,
            stats: None,
        };
        if !config.enabled {
            // 关闭：不推进 `P`、不删行、不 VACUUM（只在下一轮再看开关）。
            return Ok(report);
        }
        if let Some(through) = self
            .store
            .plan_retention(Utc::now())
            .map_err(internal_err)?
        {
            report.published = Some(through);
            loop {
                let deleted = self
                    .store
                    .delete_events_through(through, config.batch_rows)
                    .map_err(internal_err)?;
                if deleted == 0 {
                    break;
                }
                report.deleted += u64::try_from(deleted).unwrap_or(0);
                report.batches += 1;
                tokio::task::yield_now().await;
                if report.batches >= MAX_PRUNE_BATCHES_PER_PASS {
                    // 单轮封顶：剩余残留下一轮续删（`P` 已落盘，幂等）。
                    break;
                }
            }
        }
        // 维护窗口总是做一次 PASSIVE checkpoint：只回填不阻塞读者，也不收缩 WAL。
        match self.store.wal_checkpoint_passive() {
            Ok(triple) => report.checkpoint = Some(triple),
            Err(error) => tracing::warn!(%error, "事件日志 WAL checkpoint 失败"),
        }
        if config.vacuum && report.deleted > 0 {
            match self.store.vacuum_reclaim() {
                Ok(triple) => {
                    report.vacuumed = true;
                    report.checkpoint = Some(triple);
                }
                Err(error) => tracing::warn!(%error, "事件日志 VACUUM 回收失败"),
            }
        } else if config.auto_vacuum {
            match self.store.auto_vacuum_if_needed() {
                Ok(Some(triple)) => {
                    report.vacuumed = true;
                    report.checkpoint = Some(triple);
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "事件日志自动 VACUUM 回收失败"),
            }
        }
        match self.store.storage_stats() {
            Ok(stats) => report.stats = Some(stats),
            Err(error) => tracing::warn!(%error, "事件日志存储统计读取失败"),
        }
        if report.deleted > 0 || report.vacuumed {
            let stats = report.stats;
            tracing::debug!(
                pruned_through = report.published,
                deleted = report.deleted,
                batches = report.batches,
                vacuumed = report.vacuumed,
                freelist_count = stats.map(|s| s.freelist_count),
                reclaimable_bytes = stats.map(|s| s.reclaimable_bytes()),
                "事件日志留存维护完成"
            );
        }
        Ok(report)
    }

    pub fn events_after(
        &self,
        after_seq: u64,
        limit: u32,
    ) -> Result<(Vec<EventEnvelope<DaemonEvent>>, u64), ActionableError> {
        let events = self
            .store
            .query_events_after(after_seq, limit)
            .map_err(internal_err)?;
        let latest = self.store.latest_seq().map_err(internal_err)?;
        Ok((native_projection::redact_events(events), latest))
    }

    /// 构造 `CatchUpEvents` 的协议响应：事件 + 显式裁剪边界事实（#277）。
    ///
    /// 这是 `RpcResultData::Events` 的**唯一**生产构造点：RPC 分发与 HTTP
    /// `/api/events` 都转调它，避免新字段在多处重复派生而出现双源漂移。
    pub fn catch_up_events(
        &self,
        after_seq: u64,
        limit: u32,
    ) -> Result<RpcResultData, ActionableError> {
        let page = self
            .store
            .query_events_page(after_seq, limit)
            .map_err(internal_err)?;
        let latest_seq = self.store.latest_seq().map_err(internal_err)?;
        let truncated = page.truncated();
        Ok(RpcResultData::Events {
            events: native_projection::redact_events(page.events),
            latest_seq,
            earliest_seq: page.earliest_seq,
            clamped_from: page.clamped_from,
            truncated,
        })
    }

    /// 单页追平读取：只返回一页事件，不再附带头部（头部由握手时固定的 `H` 决定）。
    ///
    /// 追平循环必须逐页调用它，从而保证进程内任何时刻只持有一页事件。
    pub fn events_page(
        &self,
        after_seq: u64,
        limit: u32,
    ) -> Result<Vec<EventEnvelope<DaemonEvent>>, ActionableError> {
        self.catch_up_probe
            .pages_fetched
            .fetch_add(1, Ordering::Relaxed);
        if self.catch_up_probe.fail_page_query.load(Ordering::Relaxed) {
            return Err(ActionableError::new(
                ErrorCode::CatchUpFailed,
                "事件日志读取失败（注入的测试故障）",
                "本次追平已中止",
                "请重新连接以重新握手取快照",
            ));
        }
        self.store
            .query_events_after(after_seq, limit)
            .map(native_projection::redact_events)
            .map_err(internal_err)
    }

    /// 固定锁序：Worktree 生命周期 → 编排器 → 子代理/待输入 → 事件顺序锁 → SQLite。
    fn lock_snapshot(&self) -> Result<SnapshotGuard<'_>, ActionableError> {
        let worktrees = self.worktree_snapshot()?;
        let orchestrator = self
            .orchestrator
            .lock()
            .map_err(|_| lock_err("orchestrator"))?;
        let subagents = self.subagents.lock().map_err(|_| lock_err("subagents"))?;
        let pending_inputs = self
            .pending_inputs
            .lock()
            .map_err(|_| lock_err("pending_inputs"))?;
        Ok(SnapshotGuard {
            worktrees,
            orchestrator,
            subagents,
            pending_inputs,
        })
    }

    /// 在单一事件顺序边界内读取 SQLite、应用 Worktree 派生门禁与外部脱敏。
    /// `append_event` 为真时同一临界区完成 `SnapshotSynced` 落盘与广播，序号绝不倒流。
    fn read_snapshot_serialized(
        &self,
        snapshot_guard: &SnapshotGuard<'_>,
        append_event: bool,
    ) -> Result<(StateSnapshot, u64), ActionableError> {
        let _order = self
            .event_bus
            .order
            .lock()
            .map_err(|_| lock_err("events"))?;
        let _scope = event_order_guard::scope();
        #[cfg(test)]
        if let Some((entered, release)) = self
            .snapshot_publish_barrier
            .lock()
            .ok()
            .and_then(|hook| hook.clone())
        {
            entered.wait();
            release.wait();
        }
        let (mut snapshot, head_seq) = self
            .store
            .snapshot_with_head(snapshot_guard.seed())
            .map_err(internal_err)?;
        snapshot_guard.worktrees.apply(&mut snapshot);
        native_projection::redact_snapshot(&mut snapshot);
        if append_event {
            let envelope = self
                .store
                .append_event(&DaemonEvent::SnapshotSynced(snapshot.clone()))
                .map_err(internal_err)?;
            let _ = self.event_bus.tx.send(envelope);
        }
        Ok((snapshot, head_seq))
    }

    /// 目录刷新与完整快照共用同一串行发布边界。
    pub(super) fn publish_snapshot_serialized(
        &self,
        snapshot_guard: SnapshotGuard<'_>,
    ) -> Result<StateSnapshot, ActionableError> {
        self.read_snapshot_serialized(&snapshot_guard, true)
            .map(|(snapshot, _)| snapshot)
    }

    #[cfg(test)]
    pub(super) fn install_snapshot_publish_barrier(
        &self,
        entered: Arc<std::sync::Barrier>,
        release: Arc<std::sync::Barrier>,
    ) {
        if let Ok(mut hook) = self.snapshot_publish_barrier.lock() {
            *hook = Some((entered, release));
        }
    }

    #[cfg(test)]
    pub(super) fn clear_snapshot_publish_barrier(&self) {
        if let Ok(mut hook) = self.snapshot_publish_barrier.lock() {
            *hook = None;
        }
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub(super) fn install_auto_checkpoint_hooks(
        &self,
        before: impl FnOnce() + Send + 'static,
        done: impl FnOnce(bool) + Send + 'static,
    ) {
        if let Ok(mut hook) = self.auto_checkpoint_hook.lock() {
            *hook = Some(Box::new(before));
        }
        if let Ok(mut hook) = self.auto_checkpoint_done_hook.lock() {
            *hook = Some(Box::new(done));
        }
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub(super) fn clear_auto_checkpoint_hooks(&self) {
        if let Ok(mut hook) = self.auto_checkpoint_hook.lock() {
            *hook = None;
        }
        if let Ok(mut hook) = self.auto_checkpoint_done_hook.lock() {
            *hook = None;
        }
    }

    /// 握手时从同一个 SQLite 读事务确定快照与固定头部 `H`。
    pub fn snapshot_with_head(&self) -> Result<(StateSnapshot, u64), ActionableError> {
        let snapshot_guard = self.lock_snapshot()?;
        self.read_snapshot_serialized(&snapshot_guard, false)
    }

    /// 测试与诊断用：注入/解除「注册写事务在事件写入前失败」。
    ///
    /// 置位后，项目行与工作区行已经写过但事件尚未写入，事务必须整体回滚：
    /// 这是「行与事件同生共死」的端到端证据，而不是只测存储层原语。
    #[doc(hidden)]
    pub fn inject_registry_commit_failure(&self, fail: bool) {
        self.registry_probe
            .fail_after_rows
            .store(fail, Ordering::Relaxed);
    }

    /// 事务内故障注入点：仅在测试注入时返回错误，生产路径恒为 `Ok`。
    fn registry_commit_probe(&self) -> Result<(), ActionableError> {
        if !self.registry_probe.fail_after_rows.load(Ordering::Relaxed) {
            return Ok(());
        }
        Err(ActionableError::new(
            ErrorCode::InternalError,
            "工作区登记在提交事件前被注入故障",
            "本次未写入任何项目或工作区，也没有下发事件",
            "请解除测试注入后重试",
        ))
    }

    /// 测试与诊断用：注入/解除「追平页读取必定失败」。
    #[doc(hidden)]
    pub fn inject_catch_up_page_failure(&self, fail: bool) {
        self.catch_up_probe
            .fail_page_query
            .store(fail, Ordering::Relaxed);
    }

    /// 测试与诊断用：返回累计取页次数。
    #[doc(hidden)]
    pub fn catch_up_pages_fetched(&self) -> u64 {
        self.catch_up_probe.pages_fetched.load(Ordering::Relaxed)
    }

    /// 测试与诊断用：清零并返回此前的累计取页次数。
    #[doc(hidden)]
    pub fn reset_catch_up_pages_fetched(&self) -> u64 {
        self.catch_up_probe.pages_fetched.swap(0, Ordering::Relaxed)
    }

    /// 读取完整状态快照（含 Worktree 宿主复核）。
    pub fn snapshot(&self) -> Result<StateSnapshot, ActionableError> {
        self.snapshot_with_head().map(|(snapshot, _)| snapshot)
    }

    /// 心跳空闲判定只使用持久化快照，避免 Worktree 暂时不可用时周期任务重复失败。
    fn load_persisted_snapshot(&self) -> Result<StateSnapshot, ActionableError> {
        let snapshot_guard = self.lock_snapshot()?;
        self.read_snapshot_serialized(&snapshot_guard, false)
            .map(|(snapshot, _)| snapshot)
    }

    /// 校验远程设备 Bearer 令牌（含未吊销、存在性及空闲锁定超时检查）。
    pub fn authenticate_bearer(
        &self,
        bearer_token: &str,
    ) -> Result<PairedDeviceSummary, ActionableError> {
        let hash = PairingManager::hash_token(bearer_token);
        let device = self
            .store
            .find_device_by_token_hash(&hash)
            .map_err(internal_err)?
            .ok_or_else(|| {
                ActionableError::new(
                    ErrorCode::Unauthorized,
                    "设备访问令牌无效或未配对",
                    "无法访问守护进程受保护资源",
                    "请重新扫描桌面端配对二维码获取有效凭证",
                )
            })?;

        if device.revoked {
            return Err(ActionableError::new(
                ErrorCode::Unauthorized,
                "该远程设备权限已被桌面端吊销",
                "当前连接已拒绝服务",
                "请在桌面端设置中重新配对设备",
            ));
        }

        let prefs = self.store.load_preferences().map_err(internal_err)?;
        let now = Utc::now();
        if PairingManager::is_idle_locked(device.last_seen_at, prefs.remote_idle_lock_min, now) {
            return Err(ActionableError::new(
                ErrorCode::Unauthorized,
                "远程控制会话已因空闲超时自动锁定",
                "出于安全保护已暂停远程操控",
                "请重新配对或刷新授权以解锁会话",
            ));
        }

        let updated = self
            .store
            .touch_device_seen(&device.device_id, now, true)
            .map_err(internal_err)?
            .unwrap_or(device);
        Ok(updated)
    }

    /// 校验 WS 握手 `device_id`（若客户端上报了设备 ID）。
    pub fn verify_device_not_revoked(
        &self,
        device_id: &str,
    ) -> Result<PairedDeviceSummary, ActionableError> {
        let device = self
            .store
            .get_device(device_id)
            .map_err(internal_err)?
            .ok_or_else(|| {
                ActionableError::new(
                    ErrorCode::Unauthorized,
                    "未识别的远程设备身份",
                    "WebSocket 连接已被拒绝",
                    "请重新完成配对握手",
                )
            })?;
        if device.revoked {
            return Err(ActionableError::new(
                ErrorCode::Unauthorized,
                "该远程设备已被吊销",
                "WebSocket 连接已被拒绝",
                "请在桌面端重新配对",
            ));
        }
        Ok(device)
    }

    /// 注册项目或工作区记录（供初始化或外部模块写入）。
    pub fn upsert_project(&self, project: ProjectSummary) -> Result<(), ActionableError> {
        self.store.upsert_project(&project).map_err(internal_err)?;
        self.emit(DaemonEvent::ProjectUpdated(project))?;
        Ok(())
    }

    pub fn upsert_workspace(&self, workspace: WorkspaceSummary) -> Result<(), ActionableError> {
        if workspace.workspace_id.starts_with("worktree:")
            || matches!(workspace.isolation, WorkspaceIsolation::Worktree { .. })
            || self
                .store
                .get_workspace(&workspace.workspace_id)
                .map_err(internal_err)?
                .is_some_and(|existing| {
                    matches!(existing.isolation, WorkspaceIsolation::Worktree { .. })
                })
        {
            return Err(ActionableError::new(
                ErrorCode::SafetyRedlineBlocked,
                "Worktree 须经受控接入登记",
                "工作区尚未通过 Git 检出复核",
                "请使用宿主 Worktree 接入入口",
            ));
        }
        self.persist_workspace(workspace)
    }

    fn persist_workspace(&self, workspace: WorkspaceSummary) -> Result<(), ActionableError> {
        self.store
            .upsert_workspace(&workspace)
            .map_err(internal_err)?;
        self.emit(DaemonEvent::WorkspaceUpdated(workspace))?;
        Ok(())
    }

    /// 注册会话记录（供初始化、夹具与外部模块写入）。
    ///
    /// 只落库并下发 `SessionUpdated`，**不**启动任何驱动进程；会话生命周期仍归
    /// `CreateSession`。存在该入口的原因：`ForgetWorkspace` 的阻断口径需要能被
    /// 端到端验证（进行中会话阻断 / 已归档会话不阻断）。
    pub fn upsert_session(&self, session: SessionSummary) -> Result<(), ActionableError> {
        self.store.upsert_session(&session).map_err(internal_err)?;
        self.emit(DaemonEvent::SessionUpdated(session))?;
        Ok(())
    }

    /// 注册待人工确认的权限审批卡（强制执行安全红线评估并持久化）。
    pub fn register_pending_approval(
        &self,
        mut approval: ApprovalItemSnapshot,
    ) -> Result<ApprovalItemSnapshot, ActionableError> {
        let assessment = {
            let orch = self
                .orchestrator
                .lock()
                .map_err(|_| lock_err("orchestrator"))?;
            orch.assess_safety(&approval.tool_kind, &approval.command_or_target)
        };
        if assessment.high_risk {
            approval.high_risk = true;
            approval.allow_session_permitted = false;
            if approval.risk_note.is_empty() {
                approval.risk_note = assessment.risk_note_zh;
            }
        }
        self.store
            .upsert_approval(&approval)
            .map_err(internal_err)?;
        self.update_target_bucket(
            &approval.target,
            Some(&approval.session_id),
            WorkspaceBucket::NeedsInput,
        )?;
        self.emit(DaemonEvent::ApprovalRequested(approval.clone()))?;
        Ok(approval)
    }

    /// 注册结构化提问请求卡。
    pub fn register_pending_user_input(
        &self,
        req: PendingUserInputRequest,
    ) -> Result<PendingUserInputRequest, ActionableError> {
        self.pending_inputs
            .lock()
            .map_err(|_| lock_err("pending_inputs"))?
            .insert(req.request_id.clone(), req.clone());
        self.emit(DaemonEvent::UserInputRequested(req.clone()))?;
        Ok(req)
    }

    /// 注册子代理委派条目（支持后续 `DetachSubagent` 独立成页签）。
    pub fn register_subagent(
        &self,
        sub: SubagentSummary,
    ) -> Result<SubagentSummary, ActionableError> {
        self.subagents
            .lock()
            .map_err(|_| lock_err("subagents"))?
            .insert(sub.subagent_id.clone(), sub.clone());
        self.emit(DaemonEvent::SubagentUpdated(sub.clone()))?;
        Ok(sub)
    }

    /// 读取指定会话的消息历史（供查询或测试校验持久化）。
    pub fn list_session_messages(
        &self,
        session_id: &str,
    ) -> Result<Vec<TurnMessageSnapshot>, ActionableError> {
        self.store
            .list_session_messages(session_id)
            .map_err(internal_err)
    }

    /// 统一处理所有版本化 RPC 命令。
    pub fn handle_rpc(&self, req: RpcRequest) -> RpcResponse {
        let request_id = req.request_id.clone();
        match self.dispatch_command(req.command) {
            Ok(data) => RpcResponse::ok(request_id, data),
            Err(err) => RpcResponse::err(request_id, err),
        }
    }

    fn emit(&self, event: DaemonEvent) -> Result<EventEnvelope<DaemonEvent>, ActionableError> {
        self.event_bus.emit(event)
    }

    fn dispatch_command(&self, cmd: RpcCommand) -> Result<RpcResultData, ActionableError> {
        match cmd {
            // 只读 Git 动作：两个预览命令（Issue #200）、Checkpoint 列表（Issue #207）
            // 与两个已发布 Checkpoint 的比较（Issue #223）。
            // 写入口与其余 Git 动作仍显式回 `Unsupported` 三要素，不靠“没分支”静默失败。
            RpcCommand::PreviewRewind(request) => self.preview_rewind(request),
            RpcCommand::PreviewStructuredCommit(request) => self.preview_structured_commit(request),
            RpcCommand::ListCheckpoints(request) => self.list_checkpoints(request),
            RpcCommand::CompareCheckpoints(request) => self.compare_checkpoints(request),
            // 右栏工作区数据面（#311）：三个只读加法命令，各自由能力位门控。
            RpcCommand::GetWorkspaceDiff(request) => self.get_workspace_diff(request),
            RpcCommand::ReadDiffReview(request) => self.read_diff_review(request),
            RpcCommand::ListWorkspaceFiles(request) => self.list_workspace_files(request),
            // 工作区注册写入口（#322）：两个 v1 加法命令，由 `workspace_registry` 能力位门控。
            RpcCommand::OpenWorkspace { path, label } => self.open_workspace(&path, label),
            RpcCommand::ForgetWorkspace { workspace_id } => self.forget_workspace(&workspace_id),
            RpcCommand::ExecuteRewind(ticket) => self.execute_rewind(ticket),
            RpcCommand::ExecuteStructuredCommit(ticket) => self.execute_structured_commit(ticket),
            RpcCommand::GetGitOperationStatus(query) => self.git_operation_status(query),
            RpcCommand::ResumeNativeHistory(request) => self.resume_native_history(request),
            RpcCommand::ForkNativeHistory(request) => self.fork_native_history(request),
            RpcCommand::ListWorkspaceSymbols(request) => self.list_workspace_symbols(request),
            // M6 域命令：能力门控 → 工作区解析 → 1:1 转发三域服务（#150 接线）。
            // 折叠关系由 `RpcCommand::into_domain_command` 唯一给出，本层不解释任何字段。
            RpcCommand::ListScripts(_)
            | RpcCommand::RunScript(_)
            | RpcCommand::StopScript(_)
            | RpcCommand::InspectScript(_)
            | RpcCommand::ListSchedules(_)
            | RpcCommand::CreateSchedule(_)
            | RpcCommand::UpdateSchedule(_)
            | RpcCommand::DisableSchedule(_)
            | RpcCommand::DeleteSchedule(_)
            | RpcCommand::TriggerSchedule(_)
            | RpcCommand::OpenPty(_)
            | RpcCommand::WritePty(_)
            | RpcCommand::ResizePty(_)
            | RpcCommand::ClosePty(_) => match cmd.into_domain_command() {
                Some(domain) => self.dispatch_domain_command(domain),
                None => Err(ActionableError::new(
                    ErrorCode::InternalError,
                    "RPC 域命令折叠失败",
                    "该请求未执行，未派发任何子进程、终端会话或调度任务",
                    "请升级守护进程：这是协议映射缺陷",
                )),
            },
            RpcCommand::GetStateSnapshot => Ok(RpcResultData::StateSnapshot(self.snapshot()?)),
            RpcCommand::GetEnvironmentDiagnostics => {
                self.dispatch_readonly_discovery(discovery::DiscoveryCommand::Environment)
            }
            RpcCommand::ListNativeHistory(request) => {
                self.dispatch_readonly_discovery(discovery::DiscoveryCommand::History(request))
            }
            RpcCommand::CatchUpEvents { after_seq, limit } => {
                self.catch_up_events(after_seq, limit.unwrap_or(500))
            }
            RpcCommand::CreateQuickChat {
                title,
                agent_id,
                model_id,
                permission,
                thinking,
            } => {
                let reconciled = {
                    let orch = self
                        .orchestrator
                        .lock()
                        .map_err(|_| lock_err("orchestrator"))?;
                    orch.reconcile(ReconcileRequest {
                        agent_id: crate::antigravity::canonical_agent_id(agent_id),
                        current_model: model_id,
                        current_perm: permission,
                        current_thinking: thinking,
                        current_behavior: ActiveTurnBehavior::Queue,
                    })
                };
                let now = Utc::now();
                let chat_id = format!("qc_{}", Uuid::new_v4().simple());
                let chat = QuickChatSummary {
                    chat_id: chat_id.clone(),
                    title: title.unwrap_or_else(|| "无项目快速对话".to_owned()),
                    agent_id: reconciled.agent_id.clone(),
                    model_id: reconciled.model.clone(),
                    bucket: WorkspaceBucket::Done,
                    archived: false,
                    updated_at: now,
                };
                self.store.upsert_quick_chat(&chat).map_err(internal_err)?;

                let session = SessionSummary {
                    session_id: format!("sess_{}", Uuid::new_v4().simple()),
                    target: SessionTarget::QuickChat { chat_id },
                    title: chat.title.clone(),
                    agent_id: reconciled.agent_id,
                    model_id: reconciled.model,
                    thinking: reconciled.thinking,
                    // 不把客户端显式要求的未知权限静默切换成另一档，原生启动必须重新拒绝。
                    permission: if self.native_turns.is_some() {
                        permission.unwrap_or(PermissionLevel::ReadOnly)
                    } else {
                        reconciled.permission
                    },
                    lifecycle: TurnLifecycleState::Idle,
                    bucket: WorkspaceBucket::Done,
                    archived: false,
                    native_session_id: None,
                    created_at: now,
                    updated_at: now,
                };
                self.store.upsert_session(&session).map_err(internal_err)?;
                self.emit(DaemonEvent::QuickChatUpdated(chat.clone()))?;
                self.emit(DaemonEvent::SessionUpdated(session))?;
                Ok(RpcResultData::QuickChatCreated(chat))
            }
            RpcCommand::CreateSession {
                target,
                title,
                agent_id,
                model_id,
                permission,
                thinking,
            } => {
                let _workspace_lifecycle = matches!(&target, SessionTarget::Workspace { .. })
                    .then(|| {
                        self.workspace_lifecycle
                            .lock()
                            .map_err(|_| lock_err("workspace_lifecycle"))
                    })
                    .transpose()?;
                match &target {
                    SessionTarget::Workspace { workspace_id } => {
                        self.require_workspace_for_session(workspace_id)?;
                    }
                    SessionTarget::QuickChat { chat_id } => {
                        if self
                            .store
                            .get_quick_chat(chat_id)
                            .map_err(internal_err)?
                            .is_none()
                        {
                            return Err(ActionableError::new(
                                ErrorCode::NotFound,
                                "指定的快速对话不存在",
                                "无法挂载会话",
                                "请先新建快速对话",
                            ));
                        }
                    }
                }
                let reconciled = {
                    let orch = self
                        .orchestrator
                        .lock()
                        .map_err(|_| lock_err("orchestrator"))?;
                    orch.reconcile(ReconcileRequest {
                        agent_id: crate::antigravity::canonical_agent_id(agent_id),
                        current_model: model_id,
                        current_perm: permission,
                        current_thinking: thinking,
                        current_behavior: ActiveTurnBehavior::Queue,
                    })
                };
                let now = Utc::now();
                let session = SessionSummary {
                    session_id: format!("sess_{}", Uuid::new_v4().simple()),
                    target,
                    title: title.unwrap_or_else(|| "新 Agent 会话".to_owned()),
                    agent_id: reconciled.agent_id,
                    model_id: reconciled.model,
                    thinking: reconciled.thinking,
                    // 不把客户端显式要求的未知权限静默切换成另一档，原生启动必须重新拒绝。
                    permission: if self.native_turns.is_some() {
                        permission.unwrap_or(PermissionLevel::ReadOnly)
                    } else {
                        reconciled.permission
                    },
                    lifecycle: TurnLifecycleState::Idle,
                    bucket: WorkspaceBucket::Done,
                    archived: false,
                    native_session_id: None,
                    created_at: now,
                    updated_at: now,
                };
                self.store.upsert_session(&session).map_err(internal_err)?;
                self.emit(DaemonEvent::SessionUpdated(session.clone()))?;
                Ok(RpcResultData::SessionCreated(session))
            }
            RpcCommand::ArchiveTarget { target, archived } => {
                match target {
                    SessionTarget::QuickChat { chat_id } => {
                        let mut chat = self
                            .store
                            .get_quick_chat(&chat_id)
                            .map_err(internal_err)?
                            .ok_or_else(|| not_found_err("快速对话"))?;
                        chat.archived = archived;
                        chat.updated_at = Utc::now();
                        self.store.upsert_quick_chat(&chat).map_err(internal_err)?;
                        self.emit(DaemonEvent::QuickChatUpdated(chat))?;
                    }
                    SessionTarget::Workspace { workspace_id } => {
                        let mut wks = self
                            .store
                            .get_workspace(&workspace_id)
                            .map_err(internal_err)?
                            .ok_or_else(|| not_found_err("工作区"))?;
                        wks.archived = archived;
                        wks.updated_at = Utc::now();
                        self.store.upsert_workspace(&wks).map_err(internal_err)?;
                        self.emit(DaemonEvent::WorkspaceUpdated(wks))?;
                    }
                }
                Ok(RpcResultData::Ack)
            }
            RpcCommand::SubmitTurn {
                session_id,
                text,
                chips,
                behavior,
                handoff,
                handoff_scope,
            } => self.handle_submit_turn(session_id, text, chips, behavior, handoff, handoff_scope),
            RpcCommand::PromoteQueuedTurn {
                session_id,
                queue_id,
                target_behavior,
            } => {
                let mut session = self
                    .store
                    .get_session(&session_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("会话"))?;
                let (promotion, remaining) = {
                    let mut orch = self
                        .orchestrator
                        .lock()
                        .map_err(|_| lock_err("orchestrator"))?;
                    let promo =
                        orch.promote_queued_turn(&session_id, &queue_id, target_behavior)?;
                    let rest = orch.queued_turns(&session_id);
                    (promo, rest)
                };

                self.emit(DaemonEvent::QueueUpdated {
                    session_id: session_id.clone(),
                    queued: remaining,
                })?;

                let turn_index = self
                    .store
                    .next_turn_index(&session_id)
                    .map_err(internal_err)?;
                let badge = match promotion.target_behavior {
                    ActiveTurnBehavior::Steer => Some("中途纠偏 · 已注入".to_owned()),
                    ActiveTurnBehavior::Interrupt => Some("打断重发 · 已接管".to_owned()),
                    ActiveTurnBehavior::Queue => None,
                };
                let msg = TurnMessageSnapshot {
                    message_id: format!("msg_{}", Uuid::new_v4().simple()),
                    session_id: session_id.clone(),
                    turn_index,
                    role: TurnMessageRole::User,
                    author: "你".to_owned(),
                    model_id: Some(session.model_id.clone()),
                    thinking: session.thinking,
                    text: promotion.item.text,
                    chips: promotion.item.chips,
                    steer_badge: badge,
                    reasoning_duration_sec: None,
                    reasoning_steps: Vec::new(),
                    tools: Vec::new(),
                    handoff_anchor: None,
                    checkpoint: None,
                    created_at: Utc::now(),
                };
                self.store.upsert_message(&msg).map_err(internal_err)?;
                session.lifecycle = TurnLifecycleState::Running;
                session.bucket = WorkspaceBucket::Running;
                session.updated_at = Utc::now();
                self.store.upsert_session(&session).map_err(internal_err)?;
                self.emit(DaemonEvent::TurnMessageUpserted(msg))?;
                self.emit(DaemonEvent::SessionUpdated(session))?;

                Ok(RpcResultData::TurnSubmitted {
                    session_id,
                    lifecycle: TurnLifecycleState::Running,
                    queued_id: None,
                })
            }
            RpcCommand::CancelQueuedTurn {
                session_id,
                queue_id,
            } => {
                let remaining = {
                    let mut orch = self
                        .orchestrator
                        .lock()
                        .map_err(|_| lock_err("orchestrator"))?;
                    orch.cancel_queued_turn(&session_id, &queue_id)?
                };
                self.emit(DaemonEvent::QueueUpdated {
                    session_id,
                    queued: remaining,
                })?;
                Ok(RpcResultData::Ack)
            }
            RpcCommand::StopTurn { session_id } => {
                let mut session = self
                    .store
                    .get_session(&session_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("会话"))?;
                session.lifecycle = TurnLifecycleState::Idle;
                session.bucket = WorkspaceBucket::Done;
                session.updated_at = Utc::now();
                self.store.upsert_session(&session).map_err(internal_err)?;
                self.update_target_bucket(&session.target, None, WorkspaceBucket::Done)?;
                self.emit(DaemonEvent::SessionUpdated(session))?;
                Ok(RpcResultData::Ack)
            }
            RpcCommand::SwitchSessionCapabilities {
                session_id,
                agent_id,
                model_id,
                permission,
                thinking,
                behavior,
            } => {
                let mut session = self
                    .store
                    .get_session(&session_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("会话"))?;
                let mut outcome = {
                    let orch = self
                        .orchestrator
                        .lock()
                        .map_err(|_| lock_err("orchestrator"))?;
                    orch.reconcile(ReconcileRequest {
                        agent_id: crate::antigravity::canonical_agent_id(agent_id),
                        current_model: model_id.or_else(|| Some(session.model_id.clone())),
                        current_perm: permission.or(Some(session.permission)),
                        current_thinking: thinking.or(session.thinking),
                        current_behavior: behavior,
                    })
                };
                if self.native_turns.is_some() {
                    outcome
                        .lost_controls
                        .retain(|notice| notice.field != "permission");
                }
                if session.agent_id != outcome.agent_id {
                    session.native_session_id = None;
                }
                session.agent_id = outcome.agent_id;
                session.model_id = outcome.model;
                session.permission = if self.native_turns.is_some() {
                    permission.unwrap_or(session.permission)
                } else {
                    outcome.permission
                };
                session.thinking = outcome.thinking;
                session.updated_at = Utc::now();
                self.store.upsert_session(&session).map_err(internal_err)?;
                self.emit(DaemonEvent::SessionUpdated(session.clone()))?;
                if !outcome.lost_controls.is_empty() {
                    self.emit(DaemonEvent::CapabilitiesLostControls {
                        session_id,
                        notices: outcome.lost_controls.clone(),
                    })?;
                }
                session.native_session_id = None;
                Ok(RpcResultData::CapabilitiesSwitched {
                    session,
                    lost_controls: outcome.lost_controls,
                })
            }
            RpcCommand::SaveDraft(draft) => {
                let db_res = self
                    .store
                    .save_draft_if_newer(&draft)
                    .map_err(internal_err)?;
                if let DraftSaveOutcome::RejectedStale { current_generation } = db_res {
                    return Err(ActionableError::new(
                        ErrorCode::Conflict,
                        format!(
                            "草稿代次 {} 已过期（当前最新为 {}）",
                            draft.generation, current_generation
                        ),
                        "已拦截过期延迟写，保留最新编辑草稿",
                        "请使用最新草稿状态继续编辑",
                    ));
                }
                {
                    let mut orch = self
                        .orchestrator
                        .lock()
                        .map_err(|_| lock_err("orchestrator"))?;
                    orch.save_draft(draft.clone());
                }
                self.emit(DaemonEvent::DraftSaved(draft))?;
                Ok(RpcResultData::Ack)
            }
            RpcCommand::ResolveApproval {
                approval_id,
                resolution,
                guidance_note,
                resolved_by,
            } => {
                let mut approval = self
                    .store
                    .get_approval(&approval_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("权限审批请求"))?;

                {
                    let orch = self
                        .orchestrator
                        .lock()
                        .map_err(|_| lock_err("orchestrator"))?;
                    orch.validate_approval(&approval, resolution)?;
                }

                let audit = ApprovalAuditRecord {
                    resolution,
                    resolved_by,
                    guidance_note,
                    resolved_at: Utc::now(),
                };
                approval.audit = Some(audit.clone());
                self.store
                    .upsert_approval(&approval)
                    .map_err(internal_err)?;
                self.update_target_bucket(
                    &approval.target,
                    Some(&approval.session_id),
                    WorkspaceBucket::Running,
                )?;
                self.emit(DaemonEvent::ApprovalResolved {
                    approval_id,
                    session_id: approval.session_id,
                    audit: audit.clone(),
                })?;
                Ok(RpcResultData::ApprovalResolved(audit))
            }
            RpcCommand::SubmitUserInput(answer) => {
                let removed = self
                    .pending_inputs
                    .lock()
                    .map_err(|_| lock_err("pending_inputs"))?
                    .remove(&answer.request_id);
                if removed.is_none() {
                    return Err(not_found_err("结构化提问卡"));
                }
                self.emit(DaemonEvent::UserInputSubmitted(answer))?;
                Ok(RpcResultData::Ack)
            }
            RpcCommand::DetachSubagent { subagent_id } => {
                let (parent_session_id, agent_id, model_id, task_title) = {
                    let guard = self.subagents.lock().map_err(|_| lock_err("subagents"))?;
                    let sub = guard
                        .get(&subagent_id)
                        .ok_or_else(|| not_found_err("子代理"))?;
                    if let Some(ref existing_sid) = sub.detached_session_id
                        && let Some(existing_sess) =
                            self.store.get_session(existing_sid).map_err(internal_err)?
                    {
                        return Ok(RpcResultData::SubagentDetached(existing_sess));
                    }
                    (
                        sub.parent_session_id.clone(),
                        sub.agent_id.clone(),
                        sub.model_id.clone(),
                        sub.task_title.clone(),
                    )
                };

                let parent = self
                    .store
                    .get_session(&parent_session_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("父会话"))?;
                let now = Utc::now();
                let detached_session = SessionSummary {
                    session_id: format!("sess_{}", Uuid::new_v4().simple()),
                    target: parent.target,
                    title: format!("子代理: {task_title}"),
                    agent_id,
                    model_id,
                    thinking: parent.thinking,
                    permission: parent.permission,
                    lifecycle: TurnLifecycleState::Running,
                    bucket: WorkspaceBucket::Running,
                    archived: false,
                    native_session_id: None,
                    created_at: now,
                    updated_at: now,
                };
                self.store
                    .upsert_session(&detached_session)
                    .map_err(internal_err)?;

                let updated_sub = {
                    let mut guard = self.subagents.lock().map_err(|_| lock_err("subagents"))?;
                    let sub = guard
                        .get_mut(&subagent_id)
                        .ok_or_else(|| not_found_err("子代理"))?;
                    sub.detached_session_id = Some(detached_session.session_id.clone());
                    sub.clone()
                };

                self.emit(DaemonEvent::SubagentUpdated(updated_sub))?;
                self.emit(DaemonEvent::SessionUpdated(detached_session.clone()))?;
                Ok(RpcResultData::SubagentDetached(detached_session))
            }
            RpcCommand::UpdatePreferences(prefs) => {
                // 缺失 keybindings 保留已有值；显式空映射清空。
                // 合并、偏好写入与事件落库共用串行事务，提交后才广播权威结果。
                let prefs = self.event_bus.registry_transaction(|conn, envelopes| {
                    let prefs =
                        SqliteStore::write_preferences(conn, prefs).map_err(internal_err)?;
                    let event = DaemonEvent::PreferencesChanged(prefs.clone());
                    envelopes.push(SqliteStore::write_event(conn, &event).map_err(internal_err)?);
                    Ok(prefs)
                })?;
                Ok(RpcResultData::PreferencesUpdated(prefs))
            }
            RpcCommand::CreatePairingOffer { transport } => {
                let (offer, code) = self
                    .pairing
                    .lock()
                    .map_err(|_| lock_err("pairing"))?
                    .create_offer(transport);
                Ok(RpcResultData::PairingOfferCreated { offer, code })
            }
            RpcCommand::ClaimPairing(claim_req) => {
                let (resp, device, token_sha256) = self
                    .pairing
                    .lock()
                    .map_err(|_| lock_err("pairing"))?
                    .claim(&claim_req)?;
                self.store
                    .save_paired_device(&device, &token_sha256)
                    .map_err(internal_err)?;
                self.emit(DaemonEvent::PairingDeviceUpdated(device))?;
                Ok(RpcResultData::PairingClaimed(resp))
            }
            RpcCommand::RevokePairedDevice { device_id } => {
                let updated = self
                    .store
                    .revoke_device(&device_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("已配对设备"))?;
                self.emit(DaemonEvent::PairingDeviceUpdated(updated))?;
                Ok(RpcResultData::Ack)
            }
        }
    }

    /// 分派一条折叠后的 M6 域命令。
    ///
    /// 顺序红线：先做能力位门控（未声明即回 `Unsupported` 三要素、零事件），
    /// 再按 `workspace_id` 解析并复核受控工作区根，最后才 1:1 转发域服务。
    ///
    /// `StopScript` / `InspectScript` / `WritePty` / `ResizePty` / `ClosePty` 以域内
    /// 标识定位，**不**解析工作区根：停掉一个已经失去工作区的失控进程树或关闭一个
    /// 失效终端会话，不能被路径复核挡住。
    fn dispatch_domain_command(
        &self,
        command: RpcDomainCommand,
    ) -> Result<RpcResultData, ActionableError> {
        match command {
            RpcDomainCommand::Script(command) => match command {
                ScriptCommand::List(request) => {
                    self.feature_gate.require(DaemonFeature::ManagedScripts)?;
                    let root = self.resolve_workspace_root(&request.workspace_id)?;
                    Ok(RpcResultData::ManagedScript(
                        self.domain
                            .scripts
                            .handle(Some(&root), ScriptCommand::List(request))?,
                    ))
                }
                ScriptCommand::Run(request) => {
                    self.feature_gate.require(DaemonFeature::ManagedScripts)?;
                    let _lifecycle = self
                        .workspace_lifecycle
                        .lock()
                        .map_err(|_| lock_err("workspace_lifecycle"))?;
                    let root = self.resolve_workspace_root(&request.workspace_id)?;
                    self.configure_script_preferences(&root)?;
                    Ok(RpcResultData::ManagedScript(
                        self.domain
                            .scripts
                            .handle(Some(&root), ScriptCommand::Run(request))?,
                    ))
                }
                ScriptCommand::Stop(request) => Ok(RpcResultData::ManagedScript(
                    self.domain
                        .scripts
                        .handle(None, ScriptCommand::Stop(request))?,
                )),
                ScriptCommand::Inspect(request) => Ok(RpcResultData::ManagedScript(
                    self.domain
                        .scripts
                        .handle(None, ScriptCommand::Inspect(request))?,
                )),
            },
            // 调度域自带按节奏展开的能力门控（`Schedules` / `Heartbeats`），
            // 且全部命令不依赖工作区根；这里只先做一次总门控——否则未知
            // `schedule_id` 会先命中 `NotFound`，让关闭的能力位漏成“定义不存在”。
            RpcDomainCommand::Schedule(command) => {
                self.require_schedule_feature()?;
                Ok(RpcResultData::Schedule(
                    self.domain.schedules.handle(command)?,
                ))
            }
            RpcDomainCommand::Pty(command) => match command {
                PtyCommand::Open(request) => {
                    self.feature_gate.require(DaemonFeature::ControlledPty)?;
                    let _lifecycle = self
                        .workspace_lifecycle
                        .lock()
                        .map_err(|_| lock_err("workspace_lifecycle"))?;
                    let root = self.resolve_workspace_root(&request.workspace_id)?;
                    let preferences = self.store.load_preferences().map_err(internal_err)?;
                    self.domain
                        .pty
                        .set_shared_cargo_target_enabled(preferences.shared_cargo_target);
                    Ok(RpcResultData::ControlledPty(
                        self.domain
                            .pty
                            .handle(Some(&root), PtyCommand::Open(request))?,
                    ))
                }
                PtyCommand::Write(request) => Ok(RpcResultData::ControlledPty(
                    self.domain.pty.handle(None, PtyCommand::Write(request))?,
                )),
                PtyCommand::Resize(request) => Ok(RpcResultData::ControlledPty(
                    self.domain.pty.handle(None, PtyCommand::Resize(request))?,
                )),
                PtyCommand::Close(request) => Ok(RpcResultData::ControlledPty(
                    self.domain.pty.handle(None, PtyCommand::Close(request))?,
                )),
            },
        }
    }

    /// 把当前用户偏好投影到脚本执行器：命令默认超时与共享 Cargo 目标目录。
    fn configure_script_preferences(&self, workspace_root: &Path) -> Result<(), ActionableError> {
        let preferences = self.store.load_preferences().map_err(internal_err)?;
        let timeout = preferences::effective_command_timeout(&preferences);
        let shared = preferences::shared_cargo_target_dir(workspace_root, &preferences);
        self.domain
            .scripts
            .runner()
            .configure_defaults(Some(timeout), shared);
        Ok(())
    }

    /// 调度域总门控：`Schedules` 与 `Heartbeats` 都未声明时整族命令拒绝。
    ///
    /// 单个节奏类型的能力位由域服务按 `cadence` 再判一次（例如只声明
    /// `heartbeats` 时 cron / interval 调度仍被拒绕）。
    fn require_schedule_feature(&self) -> Result<(), ActionableError> {
        if self.feature_gate.is_enabled(DaemonFeature::Schedules)
            || self.feature_gate.is_enabled(DaemonFeature::Heartbeats)
        {
            return Ok(());
        }
        // 两个能力位都关闭：复用同一门控错误（含 `declared=[...]` 诊断），零事件下发。
        self.feature_gate.require(DaemonFeature::Schedules)
    }

    /// 按 `workspace_id` 解析已登记的受控工作区根目录。
    ///
    /// 与原生对话同一套授权语义：归档、待恢复、Worktree 未通过宿主复核一律拒绝；
    /// `Local` 工作区取项目登记的真实根路径，绝不使用脱敏展示路径。
    fn resolve_workspace_root(&self, workspace_id: &str) -> Result<PathBuf, ActionableError> {
        let workspace = self
            .store
            .get_workspace(workspace_id)
            .map_err(internal_err)?
            .ok_or_else(|| {
                ActionableError::new(
                    ErrorCode::NotFound,
                    "指定的工作区不存在",
                    "该请求未执行，未读取清单也未派生任何进程",
                    "请刷新工作区列表或重新绑定项目目录后重试",
                )
            })?;
        if workspace.archived || workspace.needs_recovery {
            return Err(ActionableError::new(
                ErrorCode::WorkspaceDamaged,
                "该工作区已归档或需要恢复",
                "该请求未执行，未读取清单也未派生任何进程",
                "请恢复工作区后重试",
            ));
        }
        match &workspace.isolation {
            WorkspaceIsolation::Local => {
                let project = self
                    .store
                    .get_project(&workspace.project_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("项目"))?;
                let root = PathBuf::from(&project.root_path);
                if !root.is_absolute() || !root.is_dir() {
                    return Err(ActionableError::new(
                        ErrorCode::WorkspaceDamaged,
                        "该工作区的项目根目录当前不可用",
                        "该请求未执行，未读取清单也未派生任何进程",
                        "请核对项目绑定目录是否存在且有权限后重试",
                    ));
                }
                Ok(root)
            }
            WorkspaceIsolation::Worktree { .. } => {
                self.resolve_ready_worktree_dir(&workspace.workspace_id, &workspace.display_path)
            }
        }
    }

    // -----------------------------------------------------------------------
    // Git 只读预览（Issue #200）
    //
    // 顺序红线与 M6 域命令同构：先把非法请求挡在 Git 之前，再按 `workspace_id`
    // 解析受控工作区根，最后才派生 git 子进程。
    //
    // 只读红线：两个预览都不写 ref、主 index、工作树或对象库；唯一被触碰的
    // 外部路径是宿主数据目录下的 Git 操作状态目录，且只在 `open` 阶段一次性
    // 准备（`prepare_git_state_dir`），预览本身零写入。
    // -----------------------------------------------------------------------

    /// `preview_rewind`：协议请求 → Git 只读计划 → 协议预览。
    ///
    /// 阻断项非空时返回 `Conflict`，完整 blockers 以协议 JSON 形态留在
    /// `diagnostic_detail`，不静默降级为“空计划”。
    fn preview_rewind(
        &self,
        request: RewindPreviewRequest,
    ) -> Result<RpcResultData, ActionableError> {
        let root = self.resolve_workspace_root(&request.workspace_id)?;
        if request.actions.is_empty() {
            return Err(git_validation_err(
                "Rewind 预览请求缺少动作",
                "至少需要一个 Rewind 动作",
            ));
        }
        let state_directory = self.git_state_dir()?;
        let plan_directory = state_directory.clone();
        let git_request = soxu_git::RewindPreviewRequest {
            workspace_id: request.workspace_id.clone(),
            session_id: request.session_id.clone(),
            actions: request
                .actions
                .iter()
                .map(git_rewind_target_action)
                .collect(),
        };
        let plan = run_git_plane(move |runtime| {
            let probe = discover_git_probe()?;
            let options = soxu_git::RewindOptions::new(state_directory);
            runtime
                .block_on(probe.preview_rewind(&root, &git_request, &options))
                .map_err(rewind_preview_err)
        })?;
        if !plan.blockers.is_empty() {
            let blockers: Vec<GitPlanBlocker> = plan.blockers.iter().map(rewind_blocker).collect();
            return Err(git_blockers_conflict("Rewind", &blockers));
        }
        git_write::store_rewind_plan(&plan_directory, &plan)?;
        Ok(RpcResultData::RewindPreviewed(rewind_plan_preview(&plan)))
    }

    /// `preview_structured_commit`：协议选中集 → Git 只读计划 → 协议预览。
    ///
    /// 协议只携带 `selected_paths`，因此一律按工作树当前内容提交（首版语义）；
    /// 阻断项处理与 Rewind 同构。
    fn preview_structured_commit(
        &self,
        request: CommitPreviewRequest,
    ) -> Result<RpcResultData, ActionableError> {
        let root = self.resolve_workspace_root(&request.workspace_id)?;
        if request.selected_paths.is_empty() {
            return Err(git_validation_err(
                "结构化提交预览缺少选中路径",
                "至少需要一个选中路径",
            ));
        }
        let state_directory = self.git_state_dir()?;
        let plan_directory = state_directory.clone();
        let paths: Vec<String> = request.selected_paths.clone();
        let plan = run_git_plane(move |runtime| {
            let probe = discover_git_probe()?;
            let policy = soxu_git::CommitPolicy {
                state_directory,
                ..soxu_git::CommitPolicy::default()
            };
            let git_request =
                soxu_git::CommitPreviewRequest::worktree(paths.into_iter().map(String::into_bytes));
            runtime
                .block_on(probe.preview_commit(&root, &git_request, &policy))
                .map_err(commit_preview_err)
        })?;
        if !plan.blockers.is_empty() {
            let blockers: Vec<GitPlanBlocker> = plan.blockers.iter().map(commit_blocker).collect();
            return Err(git_blockers_conflict("结构化提交", &blockers));
        }
        git_write::store_commit_plan(
            &plan_directory,
            &request.workspace_id,
            &request.message,
            &plan,
        )?;
        Ok(RpcResultData::StructuredCommitPreviewed(
            commit_plan_preview(&plan, &request.workspace_id)?,
        ))
    }

    /// `list_checkpoints`：协议请求 → 已发布记录只读枚举 → 协议摘要列表（Issue #207）。
    ///
    /// 只读红线：只枚举宿主数据目录下的 Git 操作状态目录并解码已发布记录；
    /// 不打开仓库、不派生 Git 子进程、不写任何文件，因此这里不经 `run_git_plane`
    /// （那条桥接只为同步 RPC 包一层 Git 子进程运行时，本路径不需要）。
    ///
    /// 顺序与预览同构：未知工作区在读状态目录之前就回 `NotFound`；空目录回空列表
    /// （`CheckpointsListed` 零条目，不是错误）；损坏记录由 `soxu-git` 跳过计数，
    /// 不使整次列表失败，也不污染其它记录。
    fn list_checkpoints(
        &self,
        request: ListCheckpointsRequest,
    ) -> Result<RpcResultData, ActionableError> {
        self.resolve_workspace_root(&request.workspace_id)?;
        let state_directory = self.git_state_dir()?;
        let listing = soxu_git::list_checkpoints(
            &state_directory,
            &request.workspace_id,
            &request.session_id,
        )
        .map_err(checkpoint_list_err)?;
        let checkpoints = listing
            .records
            .iter()
            .filter_map(checkpoint_record_summary)
            .collect();
        Ok(RpcResultData::CheckpointsListed(ListCheckpointsResult {
            workspace_id: request.workspace_id,
            session_id: request.session_id,
            checkpoints,
        }))
    }

    /// `compare_checkpoints`：两个已发布 Checkpoint 的只读固定端点比较（Issue #223）。
    ///
    /// 顺序与只读预览同构：先用受控单段作用域挡住非法工作区/会话标识，再解析受控工作区根，
    /// 最后才派生 Git 子进程。协议限制没有路径字段，因此一律比较两端已跟踪集合的全集。
    ///
    /// 只读红线：两端都必须是已发布目录记录；`soxu-git` 先固定各自的 tree/commit OID，
    /// 比较后二次核验同一批 OID 与记录字节，全程不写 ref、主 index、工作树或对象库。
    ///
    /// 端点口径：`AuthorizedBaseTree` 只有树 OID、没有可核验的提交身份，无法形成固定端点，
    /// 因此 fail-closed 回 `Unsupported` 并给出改用 checkpoint id 的补救方式，绝不猜提交。
    fn compare_checkpoints(
        &self,
        request: CheckpointDiffCompareRequest,
    ) -> Result<RpcResultData, ActionableError> {
        // 作用域标识必须与记录内的 workspace/session 逐字相等；单段校验与捕获同源。
        let scope = soxu_git::CheckpointScope::from_ids(
            request.workspace_id.clone(),
            request.session_id.clone(),
        )
        .map_err(|error| compare_scope_err(&error))?;
        let root = self.resolve_workspace_root(&request.workspace_id)?;
        let from = checkpoint_baseline_id(&request.from)?;
        let to = checkpoint_baseline_id(&request.to)?;
        let state_directory = self.git_state_dir()?;
        let result = run_git_plane(move |runtime| {
            let probe = discover_git_probe()?;
            let git_request = soxu_git::FixedDiffRequest {
                base: soxu_git::FixedDiffEndpoint::AuthorizedCheckpoint {
                    state_directory: &state_directory,
                    scope: &scope,
                    checkpoint_id: &from,
                },
                head: soxu_git::FixedDiffEndpoint::AuthorizedCheckpoint {
                    state_directory: &state_directory,
                    scope: &scope,
                    checkpoint_id: &to,
                },
                paths: &[],
                output: soxu_git::DiffOutput::Metadata,
            };
            runtime
                .block_on(probe.readonly_checkpoint_pair_diff(&root, git_request))
                .map_err(compare_endpoint_err)
        })?;
        Ok(RpcResultData::CheckpointsCompared(
            checkpoint_compare_result(&request, &result)?,
        ))
    }

    // -----------------------------------------------------------------------
    // 右栏工作区数据面（Issue #311）
    //
    // 三个命令都是**只读、单次、有界**：单文件 patch ≤ 1 MiB、授权路径 ≤ 128 条且
    // 总字节 ≤ 8 KiB、文件清单 ≤ 20 000 条 / 2 MiB / 深度 32。顺序与既有只读预览同构：
    // 能力位门控 → 参数预检 → 解析受控工作区根 → 才派生 Git 子进程。
    //
    // 已知阻塞边界（调研结论 §2.3）：`run_git_plane` 是同步阻塞调用，一次 Git 只读查询
    // 会把该 WS 连接的事件下发推后最多 45 s。因此这里坚持单次有界请求，
    // 不提供「全仓库一次取完 patch」或长驻订阅。
    // -----------------------------------------------------------------------

    /// `get_workspace_diff`：三种基准 → 工作树的文件清单。
    ///
    /// 结果只搬运 Git 侧已固定的事实：文件类型、行计数、区段范围，**不携带行文本**
    /// （行文本走 `read_diff_review`）；端点身份、覆盖与遗漏复用既有比较形状，
    /// 但可变工作树端不得带固定提交/树 OID。
    ///
    /// 空 `session_id` 表示「没有会话的工作区」，只放行不依赖会话作用域的基准。
    fn get_workspace_diff(
        &self,
        request: WorkspaceDiffRequest,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate.require(DaemonFeature::WorkspaceDiff)?;
        let root = self.resolve_workspace_root(&request.workspace_id)?;
        require_diff_session_id(&request.session_id, &request.base)?;
        let paths = workspace_diff_paths(&request.paths)?;
        let base = request.base.clone();
        let (state_directory, scope) =
            self.workspace_diff_scope(&base, &request.workspace_id, &request.session_id)?;
        let result = run_git_plane(move |runtime| {
            let probe = discover_git_probe()?;
            let path_refs: Vec<&[u8]> = paths.iter().map(Vec::as_slice).collect();
            workspace_diff_compare(
                runtime,
                &probe,
                &root,
                &base,
                state_directory.as_deref().zip(scope.as_ref()),
                &path_refs,
                soxu_git::DiffOutput::Metadata,
            )
        })?;
        Ok(RpcResultData::WorkspaceDiff(workspace_diff_result(
            &request, &result,
        )?))
    }

    /// `read_diff_review`：单文件统一 patch（真实行文本，≤ 1 MiB）。
    ///
    /// 一行不伪造：补丁要么完整返回，要么带 `skip_reason` 显式不返回（预算 / 二进制 /
    /// 未变更 / 非 UTF-8），绝不用统计或空串冒充行文本。
    ///
    /// 与 `get_workspace_diff` 共用同一套空会话语义，不额外放宽基准范围。
    fn read_diff_review(
        &self,
        request: ReadDiffReviewRequest,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate.require(DaemonFeature::WorkspaceDiff)?;
        let root = self.resolve_workspace_root(&request.workspace_id)?;
        require_diff_session_id(&request.session_id, &request.base)?;
        let path = review_request_path(&request.path)?;
        let base = request.base.clone();
        let (state_directory, scope) =
            self.workspace_diff_scope(&base, &request.workspace_id, &request.session_id)?;
        let result = run_git_plane(move |runtime| {
            let probe = discover_git_probe()?;
            let paths: [&[u8]; 1] = [path.as_slice()];
            workspace_diff_compare(
                runtime,
                &probe,
                &root,
                &base,
                state_directory.as_deref().zip(scope.as_ref()),
                &paths,
                soxu_git::DiffOutput::Review(&path),
            )
        })?;
        Ok(RpcResultData::DiffReview(diff_review_payload(
            &request, &result,
        )?))
    }

    /// `list_workspace_files`：基于 Git 索引的有界文件清单。
    ///
    /// 绝不遍历文件系统：tracked 来自 `ls-files --stage`，untracked / ignored 来自
    /// `ls-files --others`。符号链接与子模块只标记不展开；被忽略项默认关闭。
    fn list_workspace_files(
        &self,
        request: WorkspaceFileTreeRequest,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate
            .require(DaemonFeature::WorkspaceFileTree)?;
        let root = self.resolve_workspace_root(&request.workspace_id)?;
        let max_entries = tree_entry_cap(request.max_entries)?;
        let max_depth = tree_depth_cap(request.max_depth)?;
        let prefix = request.directory_prefix.clone();
        let include_untracked = request.include_untracked;
        let include_ignored = request.include_ignored;
        let workspace_id = request.workspace_id.clone();
        let result = run_git_plane(move |runtime| {
            let probe = discover_git_probe()?;
            let tree_request = soxu_git::TreeRequest {
                directory_prefix: prefix.as_deref(),
                include_untracked,
                include_ignored,
                max_entries,
                max_depth,
                max_path_bytes: soxu_git::MAX_TREE_PATH_BYTES,
            };
            runtime
                .block_on(probe.readonly_workspace_tree(&root, &tree_request))
                .map_err(workspace_tree_err)
        })?;
        Ok(RpcResultData::WorkspaceFileTree(
            workspace_file_tree_result(&workspace_id, &result),
        ))
    }

    /// Checkpoint 基准需要宿主状态目录与受控作用域；其余基准不需要也不应触碰它。
    fn workspace_diff_scope(
        &self,
        base: &WorkspaceDiffBase,
        workspace_id: &str,
        session_id: &str,
    ) -> Result<(Option<PathBuf>, Option<soxu_git::CheckpointScope>), ActionableError> {
        if !matches!(base, WorkspaceDiffBase::Checkpoint { .. }) {
            return Ok((None, None));
        }
        let scope =
            soxu_git::CheckpointScope::from_ids(workspace_id.to_owned(), session_id.to_owned())
                .map_err(|error| compare_scope_err(&error))?;
        Ok((Some(self.git_state_dir()?), Some(scope)))
    }

    /// 解析 Git 操作状态目录：绝对路径且已存在，否则 fail-closed。
    ///
    /// 不在这里建目录：预览路径必须零写入，目录由守护进程启动阶段负责准备。
    fn git_state_dir(&self) -> Result<PathBuf, ActionableError> {
        let Some(base) = self.data_dir.as_ref() else {
            return Err(ActionableError::new(
                ErrorCode::WorkspaceDamaged,
                "守护进程未绑定宿主数据目录，Git 预览不可用",
                "该请求未执行，ref、主 index、工作树与对象库均未修改",
                "请以携带数据目录的方式启动守护进程后重试",
            ));
        };
        let dir = base.join(GIT_STATE_DIR_NAME);
        if !dir.is_absolute() || !dir.is_dir() {
            return Err(ActionableError::new(
                ErrorCode::WorkspaceDamaged,
                "Git 操作状态目录当前不可用",
                "该请求未执行，ref、主 index、工作树与对象库均未修改",
                "请核对守护进程数据目录的权限与完整性后重试",
            )
            .with_diagnostic("Git 操作状态目录缺失或不是目录"));
        }
        Ok(dir)
    }

    /// 推进一次调度（宿主按自身节拍驱动，或测试推进 `ManualClock`）。
    ///
    /// 心跳节奏由 `agent_idle` 决定是否跳过；触发事件经同一信封下发。
    pub fn tick_schedules(&self, agent_idle: bool) -> Result<TickReport, ActionableError> {
        self.domain.schedules.tick_with_idle(agent_idle)
    }

    /// 当前 Agent 是否空闲（心跳 `only_when_idle` 的宿主快照）。
    ///
    /// 判定只看会话自身的进行中标志，不把「存在会话」当忙，详见
    /// [`schedules_agent_idle`]。
    pub fn agent_idle(&self) -> Result<bool, ActionableError> {
        let snapshot = self.load_persisted_snapshot()?;
        Ok(schedules_agent_idle(&snapshot.sessions))
    }

    /// 一轮完整推进：先取空闲快照，再 `tick_schedules(agent_idle)`。
    ///
    /// 周期任务与测试共用这一入口，保证宿主侧判定与执行器语义只有一份实现。
    pub fn tick_schedules_once(&self) -> Result<ScheduleTickOutcome, ActionableError> {
        let agent_idle = self.agent_idle()?;
        let report = self.tick_schedules(agent_idle)?;
        Ok(ScheduleTickOutcome { report, agent_idle })
    }

    /// 收敛一次调度运行结果（宿主执行完触发后回调）。
    ///
    /// 只在本次实例下发过触发事件时收敛；未知 `run_id` 返回可执行错误，
    /// 绝不伪造运行记录，也不复活已删除的定义。
    pub fn finish_schedule_run(
        &self,
        result: ScheduleRunResult,
    ) -> Result<FinishOutcome, ActionableError> {
        self.domain.schedules.finish_run(result)
    }

    fn handle_submit_turn(
        &self,
        session_id: String,
        text: String,
        chips: Vec<soxu_protocol::ComposerChip>,
        behavior: ActiveTurnBehavior,
        handoff: Option<soxu_protocol::HandoffSelection>,
        handoff_scope: Option<soxu_protocol::HandoffScopeOptions>,
    ) -> Result<RpcResultData, ActionableError> {
        if text.trim().is_empty() && chips.is_empty() {
            return Err(ActionableError::new(
                ErrorCode::ValidationFailed,
                "指令内容与附件不可同时为空",
                "未向当前会话发送任何输入",
                "请输入指令或附加上下文芯片后再发送",
            ));
        }

        let mut session = self
            .store
            .get_session(&session_id)
            .map_err(internal_err)?
            .ok_or_else(|| not_found_err("会话"))?;

        if session.lifecycle == TurnLifecycleState::Running && behavior == ActiveTurnBehavior::Queue
        {
            let queue_id = format!("q_{}", Uuid::new_v4().simple());
            let item = QueuedMessageItem {
                queue_id: queue_id.clone(),
                session_id: session_id.clone(),
                text,
                chips,
                behavior,
                created_at: Utc::now(),
            };
            let queued = {
                let mut orch = self
                    .orchestrator
                    .lock()
                    .map_err(|_| lock_err("orchestrator"))?;
                orch.enqueue_turn(item)
            };
            self.emit(DaemonEvent::QueueUpdated {
                session_id: session_id.clone(),
                queued,
            })?;
            return Ok(RpcResultData::TurnSubmitted {
                session_id,
                lifecycle: TurnLifecycleState::Running,
                queued_id: Some(queue_id),
            });
        }

        let now = Utc::now();
        let turn_index = self
            .store
            .next_turn_index(&session_id)
            .map_err(internal_err)?;
        let steer_badge = if session.lifecycle == TurnLifecycleState::Running {
            match behavior {
                ActiveTurnBehavior::Steer => Some("中途纠偏 · 已注入".to_owned()),
                ActiveTurnBehavior::Interrupt => Some("打断重发 · 新回合".to_owned()),
                ActiveTurnBehavior::Queue => None,
            }
        } else {
            None
        };

        let mut handoff_anchor_src = None;
        if let Some(target_sel) = handoff {
            let scope = handoff_scope.unwrap_or_default();
            let target_session = SessionSummary {
                session_id: format!("sess_{}", Uuid::new_v4().simple()),
                target: session.target.clone(),
                title: format!("{} 移交承接", target_sel.target_agent),
                agent_id: target_sel.target_agent.clone(),
                model_id: target_sel.target_model.clone(),
                thinking: target_sel.target_thinking,
                permission: session.permission,
                lifecycle: TurnLifecycleState::Running,
                bucket: WorkspaceBucket::Running,
                archived: false,
                native_session_id: None,
                created_at: now,
                updated_at: now,
            };
            let anchor = HandoffAnchorCard {
                handoff_id: format!("hof_{}", Uuid::new_v4().simple()),
                source_session_id: session.session_id.clone(),
                source_agent: session.agent_id.clone(),
                source_model: session.model_id.clone(),
                target_session_id: target_session.session_id.clone(),
                target_agent: target_sel.target_agent,
                target_model: target_sel.target_model,
                target_thinking: target_sel.target_thinking,
                summary_preview: format!(
                    "附带最近 {} 轮上下文{}",
                    scope.summary_turns,
                    if scope.include_uncommitted_diff_paths {
                        "与当前未提交变更"
                    } else {
                        ""
                    }
                ),
                attached_files_count: u32::try_from(chips.len()).unwrap_or(0),
                created_at: now,
            };
            self.store
                .upsert_session(&target_session)
                .map_err(internal_err)?;
            let target_msg = TurnMessageSnapshot {
                message_id: format!("msg_{}", Uuid::new_v4().simple()),
                session_id: target_session.session_id.clone(),
                turn_index: 1,
                role: TurnMessageRole::System,
                author: "Soxu 移交锚点".to_owned(),
                model_id: Some(target_session.model_id.clone()),
                thinking: target_session.thinking,
                text: text.clone(),
                chips: chips.clone(),
                steer_badge: None,
                reasoning_duration_sec: None,
                reasoning_steps: Vec::new(),
                tools: Vec::new(),
                handoff_anchor: Some(anchor.clone()),
                checkpoint: None,
                created_at: now,
            };
            self.store
                .upsert_message(&target_msg)
                .map_err(internal_err)?;
            self.emit(DaemonEvent::SessionUpdated(target_session))?;
            self.emit(DaemonEvent::TurnMessageUpserted(target_msg))?;
            handoff_anchor_src = Some(anchor);
        }

        let user_msg = TurnMessageSnapshot {
            message_id: format!("msg_{}", Uuid::new_v4().simple()),
            session_id: session_id.clone(),
            turn_index,
            role: TurnMessageRole::User,
            author: "你".to_owned(),
            model_id: Some(session.model_id.clone()),
            thinking: session.thinking,
            text,
            chips,
            steer_badge,
            reasoning_duration_sec: None,
            reasoning_steps: Vec::new(),
            tools: Vec::new(),
            handoff_anchor: handoff_anchor_src,
            checkpoint: None,
            created_at: now,
        };
        self.store.upsert_message(&user_msg).map_err(internal_err)?;

        session.lifecycle = TurnLifecycleState::Running;
        session.bucket = WorkspaceBucket::Running;
        session.updated_at = now;
        self.store.upsert_session(&session).map_err(internal_err)?;
        self.update_target_bucket(&session.target, None, WorkspaceBucket::Running)?;

        self.emit(DaemonEvent::TurnMessageUpserted(user_msg))?;
        self.emit(DaemonEvent::SessionUpdated(session))?;

        Ok(RpcResultData::TurnSubmitted {
            session_id,
            lifecycle: TurnLifecycleState::Running,
            queued_id: None,
        })
    }

    fn update_target_bucket(
        &self,
        target: &SessionTarget,
        session_id: Option<&str>,
        bucket: WorkspaceBucket,
    ) -> Result<(), ActionableError> {
        if let Some(sid) = session_id
            && let Some(mut sess) = self.store.get_session(sid).map_err(internal_err)?
        {
            sess.bucket = bucket;
            sess.updated_at = Utc::now();
            self.store.upsert_session(&sess).map_err(internal_err)?;
            self.emit(DaemonEvent::SessionUpdated(sess))?;
        }

        match target {
            SessionTarget::Workspace { workspace_id } => {
                if let Some(mut wks) = self
                    .store
                    .get_workspace(workspace_id)
                    .map_err(internal_err)?
                {
                    wks.bucket = bucket;
                    wks.updated_at = Utc::now();
                    self.store.upsert_workspace(&wks).map_err(internal_err)?;
                    self.emit(DaemonEvent::WorkspaceUpdated(wks))?;
                }
            }
            SessionTarget::QuickChat { chat_id } => {
                if let Some(mut qc) = self.store.get_quick_chat(chat_id).map_err(internal_err)? {
                    qc.bucket = bucket;
                    qc.updated_at = Utc::now();
                    self.store.upsert_quick_chat(&qc).map_err(internal_err)?;
                    self.emit(DaemonEvent::QuickChatUpdated(qc))?;
                }
            }
        }
        Ok(())
    }
}

/// 会话是否仍占着 Agent：有活动 turn，或停在需要人工接管的桶。
///
/// 对齐 Padu `session_is_reapable` 的多条件判定：读会话自身的活动标志，
/// 不把「会话存在」当成忙碌，也不看会话数量。
fn session_occupies_agent(session: &SessionSummary) -> bool {
    !matches!(session.lifecycle, TurnLifecycleState::Idle)
        || matches!(
            session.bucket,
            WorkspaceBucket::Running | WorkspaceBucket::NeedsInput
        )
}

/// 纯判定：给定会话集合，Agent 是否空闲（无活动 turn、无待接管会话）。
///
/// 没有任何会话时同样判为空闲——心跳等的是「Agent 手上没有活」，
/// 不是「本机没有历史会话」。
#[must_use]
pub fn schedules_agent_idle(sessions: &[SessionSummary]) -> bool {
    !sessions.iter().any(session_occupies_agent)
}

// ---------------------------------------------------------------------------
// Git 只读预览：异步桥接、错误映射与协议转换
// ---------------------------------------------------------------------------

/// 发现可信 Git 可执行文件；失败即 `InternalError`（宿主 Git 不可用，不是请求错误）。
fn discover_git_probe() -> Result<soxu_git::GitProbe, ActionableError> {
    soxu_git::GitProbe::discover()
        .map_err(|error| git_internal_err("未找到可用的 Git 可执行文件", &error))
}

/// 在同步 RPC 调度器里跑 Git 预览所需的异步探针。
///
/// 预览内部经 `tokio::process` 派生 git 子进程，因此必须处于异步运行时；而 RPC 调度
/// 是同步的，且可能已经在 AXUM / WebSocket 的异步线程上（current-thread 与多线程
/// 运行时都可能）。嵌套 `Runtime::block_on` 会 panic，`block_in_place` 在 current-thread
/// 运行时同样 panic。这里固定「私有线程 + current-thread 运行时 + 一次性通道」，
/// 任何调用上下文都能安全收敛且不 panic。
fn run_git_plane<T, F>(work: F) -> Result<T, ActionableError>
where
    T: Send + 'static,
    F: FnOnce(&tokio::runtime::Runtime) -> Result<T, ActionableError> + Send + 'static,
{
    let (sender, receiver) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("soxu-git-preview".to_owned())
        .spawn(move || {
            let outcome = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => work(&runtime),
                Err(error) => Err(git_internal_err("创建 Git 预览运行时失败", &error)),
            };
            // 接收端可能已随宿主关停而放弃：发送失败不再上报。
            let _ = sender.send(outcome);
        });
    if let Err(error) = spawned {
        return Err(git_internal_err("派生 Git 预览线程失败", &error));
    }
    receiver.recv().unwrap_or_else(|_| {
        Err(ActionableError::new(
            ErrorCode::InternalError,
            "Git 预览线程未回传结果",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重试；若持续失败请查看守护进程诊断日志",
        ))
    })
}

/// 非法请求（含空选中集、越界预算）：在任何 Git 查询之前拒绝。
fn git_validation_err(summary: &str, detail: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::ValidationFailed,
        summary,
        "该请求未执行，ref、主 index、工作树与对象库均未修改",
        "请修正请求参数后重新预览",
    )
    .with_diagnostic(detail.to_owned())
}

/// IO / 内部错误：一律 `InternalError`，不把 Git 原始输出当用户可读摘要。
fn git_internal_err(summary: &str, detail: &impl std::fmt::Display) -> ActionableError {
    ActionableError::new(
        ErrorCode::InternalError,
        summary,
        "该请求未执行，ref、主 index、工作树与对象库均未修改",
        "请稍后重试；若持续失败请查看守护进程诊断日志",
    )
    .with_diagnostic(detail.to_string())
}

/// 仓库阻断：`Conflict` 三要素 + 完整 blockers（协议形态 JSON）留在诊断详情。
///
/// blockers 的 `path` 始终是仓库相对路径，诊断详情因此不含本机绝对路径。
fn git_blockers_conflict(kind: &str, blockers: &[GitPlanBlocker]) -> ActionableError {
    let codes: Vec<String> = blockers
        .iter()
        .map(|blocker| format!("{:?}", blocker.code))
        .collect();
    ActionableError::new(
        ErrorCode::Conflict,
        format!("{kind}预览存在 {} 项阻断", blockers.len()),
        "该请求未执行，ref、主 index、工作树与对象库均未修改",
        "请在界面逐条处理阻断项后重新预览",
    )
    .with_diagnostic(
        serde_json::json!({
            "blockers": blockers,
            "codes": codes,
        })
        .to_string(),
    )
}

/// `RewindError` → 三要素错误。
///
/// 分类：请求不合法 → `ValidationFailed`；目标不存在 → `NotFound`；
/// 仓库/计划阻断与漂移 → `Conflict`（保留 blockers）；平台能力缺位 → `Unsupported`；
/// 其余 IO/Git 失败 → `InternalError`。
fn rewind_preview_err(error: soxu_git::RewindError) -> ActionableError {
    use soxu_git::RewindError;
    match error {
        RewindError::Invalid(detail) => git_validation_err("Rewind 预览请求不合法", detail),
        RewindError::Budget(detail) => git_validation_err("Rewind 预览预算越界", detail),
        RewindError::UnknownTarget(detail) => ActionableError::new(
            ErrorCode::NotFound,
            "找不到 Rewind 预览目标",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请刷新 Checkpoint 列表后重试",
        )
        .with_diagnostic(detail),
        RewindError::TargetMismatch => git_validation_err(
            "Rewind 目标属于其他工作区或会话",
            "目标记录与请求的工作区/会话不一致",
        ),
        RewindError::Record(detail) => ActionableError::new(
            ErrorCode::SafetyIncomplete,
            "Rewind 目标快照记录不可用于预览",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重新捕获该目标的 Safety 快照后重试",
        )
        .with_diagnostic(detail),
        RewindError::Blocked(plan) => git_blockers_conflict(
            "Rewind",
            &plan.blockers.iter().map(rewind_blocker).collect::<Vec<_>>(),
        ),
        RewindError::Drift
        | RewindError::DigestMismatch
        | RewindError::BindingMismatch
        | RewindError::ActionMismatch
        | RewindError::Expired
        | RewindError::Replayed => ActionableError::new(
            ErrorCode::Conflict,
            "Rewind 预览期间仓库或请求发生漂移",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重新预览以获取新的计划与摘要",
        ),
        RewindError::UnsupportedPlatform => ActionableError::new(
            ErrorCode::Unsupported,
            "当前平台缺少稳定句柄锚定能力，Rewind 预览未启用",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请在受支持平台或后续版本上重试",
        ),
        RewindError::Timeout => git_internal_err("Rewind 预览超时", &"预览预算内未完成"),
        RewindError::Git { code, stderr } => git_internal_err(
            "Rewind 预览的 Git 命令失败",
            &format!("退出码 {code:?}: {}", String::from_utf8_lossy(&stderr)),
        ),
        RewindError::Probe(error) => git_internal_err("Rewind 预览的仓库探针失败", &error),
        RewindError::Io(error) => git_internal_err("Rewind 预览的本地 IO 失败", &error),
    }
}

/// `CommitPreviewError` → 三要素错误（分类口径与 Rewind 一致）。
fn commit_preview_err(error: soxu_git::CommitPreviewError) -> ActionableError {
    use soxu_git::CommitPreviewError;
    match error {
        CommitPreviewError::Invalid(detail) => {
            git_validation_err("结构化提交预览请求不合法", detail)
        }
        CommitPreviewError::Budget(detail) => git_validation_err("结构化提交预览预算越界", detail),
        CommitPreviewError::Blocked(plan) => git_blockers_conflict(
            "结构化提交",
            &plan.blockers.iter().map(commit_blocker).collect::<Vec<_>>(),
        ),
        CommitPreviewError::DigestMismatch | CommitPreviewError::Drift => ActionableError::new(
            ErrorCode::Conflict,
            "结构化提交预览期间仓库或输入发生漂移",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重新预览以获取新的计划与摘要",
        ),
        CommitPreviewError::Timeout => git_internal_err("结构化提交预览超时", &"预览预算内未完成"),
        CommitPreviewError::Git { code, stderr } => git_internal_err(
            "结构化提交预览的 Git 命令失败",
            &format!("退出码 {code:?}: {}", String::from_utf8_lossy(&stderr)),
        ),
        CommitPreviewError::Probe(error) => {
            git_internal_err("结构化提交预览的仓库探针失败", &error)
        }
        CommitPreviewError::Io(error) => git_internal_err("结构化提交预览的本地 IO 失败", &error),
    }
}

/// `CheckpointError` → 三要素错误（列表路径专用）。
///
/// 列表读不到的是目录本身，不是某条记录：单条损坏已由 `soxu-git` 跳过计数，
/// 因此这里的失败一律是“状态目录不可用”，而不是“目标不存在”。
fn checkpoint_list_err(error: soxu_git::CheckpointError) -> ActionableError {
    use soxu_git::CheckpointError;
    let detail = error.to_string();
    match error {
        CheckpointError::UnsupportedPlatform => ActionableError::new(
            ErrorCode::Unsupported,
            "当前平台缺少稳定句柄锚定能力，Checkpoint 列表未启用",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请在受支持平台或后续版本上重试",
        ),
        CheckpointError::Invalid(_) => ActionableError::new(
            ErrorCode::WorkspaceDamaged,
            "Checkpoint 记录目录不满足只读枚举前提",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请核对守护进程数据目录的位置与权限后重试",
        )
        .with_diagnostic(detail),
        CheckpointError::Io(_) => ActionableError::new(
            ErrorCode::WorkspaceDamaged,
            "Checkpoint 记录目录当前不可读",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请核对守护进程数据目录的权限与完整性后重试",
        )
        .with_diagnostic(detail),
        _ => ActionableError::new(
            ErrorCode::InternalError,
            "Checkpoint 记录枚举失败",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重试；若持续失败请升级守护进程",
        )
        .with_diagnostic(detail),
    }
}

/// `FixedDiffError` → 三要素错误（Checkpoint 比较专用）。
///
/// 分类：端点缺失/未发布/跨作用域一律 `NotFound`（不泄露另一端是否存在），
/// 记录损坏 `WorkspaceDamaged`，漂移 `Conflict`，端点形态缺位 `Unsupported`，
/// 预算与耗时 `InternalError`（已阻断，不返回半份结果）。
fn compare_endpoint_err(error: soxu_git::FixedDiffError) -> ActionableError {
    use soxu_git::FixedDiffError;
    match error {
        FixedDiffError::InvalidCommit | FixedDiffError::UnreachableCommit => git_validation_err(
            "Checkpoint 比较端点不是完整的本地提交",
            "固定端点只接受完整的 40/64 位本地可达提交 OID",
        ),
        // 三种可变基准端点只服务 #311 的 `GetWorkspaceDiff` / `ReadDiffReview`；
        // `CompareCheckpoints` 的调用点从不构造它们，这里显式拒绝而不是默默归类。
        FixedDiffError::InvalidBaseRef
        | FixedDiffError::MissingBaseRef
        | FixedDiffError::UnbornHead => git_validation_err(
            "Checkpoint 比较不接受 ref 或工作树基准",
            "两个端点都必须是已发布的 Checkpoint 记录",
        ),
        // 不存在、未发布、跨工作区/会话、私有 ref 与记录不一致共用同一口径：
        // 一律回 NotFound，避免通过错误差异探测其它作用域的记录。
        FixedDiffError::UnauthorizedCheckpoint => ActionableError::new(
            ErrorCode::NotFound,
            "找不到该工作区与会话下的已发布 Checkpoint",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请刷新 Checkpoint 列表后重试",
        ),
        FixedDiffError::Checkpoint(error) => compare_checkpoint_record_err(error),
        FixedDiffError::Diff(error) => compare_diff_err(error),
    }
}

/// 作用域标识不合法：协议没有 `InvalidArgument`，沿用既有校验错误码。
fn compare_scope_err(error: &soxu_git::CheckpointError) -> ActionableError {
    ActionableError::new(
        ErrorCode::ValidationFailed,
        "工作区或会话标识不能用于 Checkpoint 作用域",
        "该请求未执行，ref、主 index、工作树与对象库均未修改",
        "请使用服务端签发的工作区与会话标识后重试",
    )
    .with_diagnostic(error.to_string())
}

/// 记录层错误：与 `checkpoint_list_err` 同源分类。
///
/// 列表对单条损坏记录是“跳过并计数”，比较无法跳过（跳过就等于静默改变结果），
/// 因此改为拒绝并给出可诊断原因：同一类损坏在两处表现为同一错误族。
fn compare_checkpoint_record_err(error: soxu_git::CheckpointError) -> ActionableError {
    use soxu_git::CheckpointError;
    match error {
        CheckpointError::UnsupportedPlatform => ActionableError::new(
            ErrorCode::Unsupported,
            "当前平台缺少稳定句柄锚定能力，Checkpoint 比较未启用",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请在受支持平台或后续版本上重试",
        ),
        CheckpointError::Invalid(detail) => ActionableError::new(
            ErrorCode::WorkspaceDamaged,
            "Checkpoint 记录损坏或与所在目录不一致",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请核对守护进程数据目录的完整性，或改用其它已发布 Checkpoint 后重试",
        )
        .with_diagnostic(detail.to_owned()),
        CheckpointError::Io(error) => ActionableError::new(
            ErrorCode::WorkspaceDamaged,
            "Checkpoint 记录当前不可读",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请核对守护进程数据目录的权限与完整性后重试",
        )
        .with_diagnostic(error.to_string()),
        CheckpointError::Drift | CheckpointError::CasConflict => ActionableError::new(
            ErrorCode::Conflict,
            "Checkpoint 记录在比较期间发生变化",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重新发起比较",
        ),
        error => git_internal_err("Checkpoint 记录核验失败", &error),
    }
}

/// Diff 层错误：只读比较不返回半份结果，分类与两个预览同构。
fn compare_diff_err(error: soxu_git::DiffError) -> ActionableError {
    use soxu_git::DiffError;
    match error {
        DiffError::Limit(reason) => git_internal_err("Checkpoint 比较未在只读预算内完成", &reason),
        DiffError::Changed => ActionableError::new(
            ErrorCode::Conflict,
            "Checkpoint 比较期间仓库或记录发生漂移",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重新发起比较",
        ),
        DiffError::InvalidWorktree => ActionableError::new(
            ErrorCode::WorkspaceDamaged,
            "该工作区根目录不满足只读比较前提",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请核对项目绑定目录后重试",
        ),
        DiffError::Unsupported(detail) => ActionableError::new(
            ErrorCode::Unsupported,
            "两个 Checkpoint 之间无法按只读口径比较",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请改用不含该特殊条目的端点后重试",
        )
        .with_diagnostic(detail.to_owned()),
        error => git_internal_err("Checkpoint 比较的 Git 只读查询失败", &error),
    }
}

// ---------------------------------------------------------------------------
// 右栏工作区数据面（Issue #311）：基准映射、错误分类与协议搬运
// ---------------------------------------------------------------------------

/// 基准 → Git 端点的唯一映射。
///
/// Checkpoint 基准走固定端点比较（`readonly_checkpoint_diff`），其余三种走
/// 「固定提交 → 工作树」（`readonly_worktree_fixed_diff`）：两条入口各自拒绝对方的
/// 形态，不存在把可变工作树伪装成已发布 Checkpoint 的路径。
fn workspace_diff_compare(
    runtime: &tokio::runtime::Runtime,
    probe: &soxu_git::GitProbe,
    root: &Path,
    base: &WorkspaceDiffBase,
    checkpoint: Option<(&Path, &soxu_git::CheckpointScope)>,
    paths: &[&[u8]],
    output: soxu_git::DiffOutput<'_>,
) -> Result<soxu_git::FixedDiffResult, ActionableError> {
    match (base, checkpoint) {
        (WorkspaceDiffBase::Checkpoint { checkpoint_id }, Some((state_directory, scope))) => {
            runtime
                .block_on(probe.readonly_checkpoint_diff(
                    root,
                    soxu_git::FixedDiffEndpoint::AuthorizedCheckpoint {
                        state_directory,
                        scope,
                        checkpoint_id: checkpoint_id.0.as_str(),
                    },
                    paths,
                    output,
                ))
                .map_err(workspace_diff_err)
        }
        (WorkspaceDiffBase::Checkpoint { .. }, None) => Err(internal_preview_invariant(
            "Checkpoint 基准缺少宿主状态目录或作用域",
        )),
        (WorkspaceDiffBase::Uncommitted, _) => runtime
            .block_on(probe.readonly_worktree_fixed_diff(
                root,
                soxu_git::FixedDiffEndpoint::Head,
                paths,
                output,
            ))
            .map_err(workspace_diff_err),
        (WorkspaceDiffBase::BaseRef { reference }, _) => runtime
            .block_on(probe.readonly_worktree_fixed_diff(
                root,
                soxu_git::FixedDiffEndpoint::AuthorizedBaseRef(reference),
                paths,
                output,
            ))
            .map_err(workspace_diff_err),
    }
}

/// 工作区 Diff 的 Git 错误 → 三要素错误。
///
/// 与 `compare_endpoint_err`（Checkpoint ↔ Checkpoint）刻意分开：那条路径的摘要
/// 与既有测试绑定在本 Issue 之前，本节点不重写它的文案；本路径需要额外区分
/// ref 形态、unborn HEAD 与可变工作树端点形态。
fn workspace_diff_err(error: soxu_git::FixedDiffError) -> ActionableError {
    use soxu_git::FixedDiffError;
    match error {
        FixedDiffError::InvalidCommit | FixedDiffError::UnreachableCommit => git_validation_err(
            "基准不是完整的本地可达提交",
            "提交基准只接受完整的 40/64 位本地可达提交 OID",
        ),
        FixedDiffError::InvalidBaseRef => git_validation_err(
            "基准 ref 不合法",
            "只接受 HEAD、完整提交 OID 或 refs/heads|tags|remotes 前缀的完整 ref；不接受缩写与 refs/soxu 私有 ref",
        ),
        FixedDiffError::MissingBaseRef => ActionableError::new(
            ErrorCode::NotFound,
            "找不到该工作区下的基准 ref",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请刷新分支与 Checkpoint 列表后重试",
        ),
        FixedDiffError::UnbornHead => git_validation_err(
            "当前工作树还没有 HEAD 提交",
            "unborn 仓库无法表达「未提交改动」基准，请先创建首次提交",
        ),
        // 不存在、未发布、跨工作区/会话、私有 ref 不一致共用同一口径。
        FixedDiffError::UnauthorizedCheckpoint => ActionableError::new(
            ErrorCode::NotFound,
            "找不到该工作区与会话下的已发布 Checkpoint",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请刷新 Checkpoint 列表后重试",
        ),
        FixedDiffError::Checkpoint(error) => compare_checkpoint_record_err(error),
        FixedDiffError::Diff(error) => workspace_diff_diff_err(error),
    }
}

/// Diff 层错误：只读查询不返回半份结果，分类与两个预览同构。
fn workspace_diff_diff_err(error: soxu_git::DiffError) -> ActionableError {
    use soxu_git::DiffError;
    match error {
        DiffError::Changed => ActionableError::new(
            ErrorCode::Conflict,
            "工作区 Diff 期间仓库或记录发生漂移",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重新发起请求以取到新的观测身份",
        ),
        DiffError::InvalidWorktree => ActionableError::new(
            ErrorCode::WorkspaceDamaged,
            "该工作区根目录不满足只读前提",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请核对项目绑定目录后重试",
        ),
        DiffError::Unsupported(detail) => ActionableError::new(
            ErrorCode::Unsupported,
            "工作区 Diff 无法按只读口径完成",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请改用不含该特殊条目的基准后重试",
        )
        .with_diagnostic(detail.to_owned()),
        DiffError::UntrackedPath => git_validation_err(
            "路径不在本次可比较集合内",
            "只接受在基准端或工作树已跟踪的仓库相对路径",
        ),
        DiffError::InvalidPath => git_validation_err(
            "路径不是受支持的仓库相对文件路径",
            "路径必须为 / 分隔的仓库相对路径，不接受绝对路径、反斜杠、盘符冒号或 ..",
        ),
        DiffError::UnauthorizedReview => git_validation_err(
            "审阅路径不在本次精确授权集合内",
            "单文件审阅路径必须与本次请求路径完全一致",
        ),
        DiffError::Limit(reason) => git_internal_err("工作区 Diff 未在只读预算内完成", &reason),
        error => git_internal_err("工作区 Diff 的 Git 只读查询失败", &error),
    }
}

/// 文件清单错误：预算与前缀属于请求问题，漂移属于 `Conflict`。
fn workspace_tree_err(error: soxu_git::TreeError) -> ActionableError {
    use soxu_git::TreeError;
    match error {
        TreeError::InvalidPrefix => git_validation_err(
            "目录前缀不合法",
            "前缀必须是 / 分隔的仓库相对目录，且以 / 结尾",
        ),
        TreeError::InvalidBudget => git_validation_err(
            "文件清单预算参数不合法",
            "上限只能收紧服务端硬上限：20 000 条 / 2 MiB / 深度 32",
        ),
        TreeError::Diff(soxu_git::DiffError::Changed) => ActionableError::new(
            ErrorCode::Conflict,
            "文件清单枚举期间仓库发生漂移",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重新发起请求",
        ),
        TreeError::Diff(soxu_git::DiffError::InvalidWorktree) => ActionableError::new(
            ErrorCode::WorkspaceDamaged,
            "该工作区根目录不满足只读前提",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请核对项目绑定目录后重试",
        ),
        TreeError::Diff(soxu_git::DiffError::Unsupported(detail)) => ActionableError::new(
            ErrorCode::Unsupported,
            "该仓库无法按只读口径枚举文件清单",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请改用受支持的仓库形态后重试",
        )
        .with_diagnostic(detail.to_owned()),
        TreeError::Diff(error) => git_internal_err("文件清单枚举的 Git 只读查询失败", &error),
    }
}

/// 工作区 Diff 的会话标识：空串只在不依赖会话作用域的基准下合法。
///
/// `Uncommitted` / `BaseRef` 的结果完全由 `workspace_id` 与仓库状态决定，因此允许
/// 「没有会话的工作区」按工作区维度查询；`Checkpoint` 基准必须解析会话作用域，
/// 空串在这里就拒绝，不把越界取值交给 Git 层或留下不一致的错误形状。
/// 非空取值继续走 [`require_session_id`] 的既有单段校验与错误。
fn require_diff_session_id(
    session_id: &str,
    base: &WorkspaceDiffBase,
) -> Result<(), ActionableError> {
    if session_id.is_empty() {
        return match base {
            WorkspaceDiffBase::Uncommitted | WorkspaceDiffBase::BaseRef { .. } => Ok(()),
            WorkspaceDiffBase::Checkpoint { .. } => Err(git_validation_err(
                "会话标识不合法",
                "Checkpoint 基准必须携带会话标识，空会话只适用于未提交与 BaseRef 基准",
            )),
        };
    }
    require_session_id(session_id)
}

/// 会话标识参与陈旧响应身份，必须在派生 Git 之前就挡掉畸形值。
fn require_session_id(session_id: &str) -> Result<(), ActionableError> {
    if session_id.is_empty()
        || session_id.len() > 256
        || session_id.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err(git_validation_err(
            "会话标识不合法",
            "会话标识必须是非空单段文本",
        ));
    }
    Ok(())
}

/// 协议路径集 → Git 层路径字节；越界预算在派生 Git 之前就拒。
fn workspace_diff_paths(paths: &[String]) -> Result<Vec<Vec<u8>>, ActionableError> {
    if paths.len() > soxu_git::MAX_DIFF_PATHS {
        return Err(git_validation_err(
            "授权路径过多",
            "单次最多授权 128 条路径",
        ));
    }
    let mut total = 0usize;
    let mut selected = Vec::with_capacity(paths.len());
    for path in paths {
        if path.is_empty() || path.len() > soxu_git::MAX_DIFF_PATH_BYTES {
            return Err(git_validation_err(
                "路径为空或过长",
                "单条路径必须非空且不超过 8 KiB",
            ));
        }
        total = total.saturating_add(path.len());
        selected.push(path.as_bytes().to_vec());
    }
    if total > soxu_git::MAX_DIFF_PATH_BYTES {
        return Err(git_validation_err(
            "授权路径总字节越界",
            "单次路径总字节不超过 8 KiB",
        ));
    }
    Ok(selected)
}

/// 单文件审阅路径：只做空/NUL/长度预检；仓库相对路径的完整校验由 Git 层同源防线负责。
fn review_request_path(path: &str) -> Result<Vec<u8>, ActionableError> {
    if path.is_empty() || path.len() > soxu_git::MAX_DIFF_PATH_BYTES || path.contains('\0') {
        return Err(git_validation_err(
            "审阅路径不合法",
            "路径必须非空、不含 NUL，且不超过 8 KiB",
        ));
    }
    Ok(path.as_bytes().to_vec())
}

/// 条目上限：请求值只能收紧硬上限，`0` 是无效请求而不是“不返回条目”。
fn tree_entry_cap(max_entries: Option<u32>) -> Result<usize, ActionableError> {
    match max_entries {
        None => Ok(soxu_git::MAX_TREE_ENTRIES),
        Some(0) => Err(git_validation_err(
            "文件清单条目上限不合法",
            "max_entries 必须 ≥ 1",
        )),
        Some(value) => Ok(usize::try_from(value)
            .unwrap_or(soxu_git::MAX_TREE_ENTRIES)
            .min(soxu_git::MAX_TREE_ENTRIES)),
    }
}

/// 深度上限：同上，只能在 1..=32 内收紧。
fn tree_depth_cap(max_depth: Option<u32>) -> Result<u32, ActionableError> {
    match max_depth {
        None => Ok(soxu_git::MAX_TREE_DEPTH),
        Some(0) => Err(git_validation_err(
            "文件清单深度上限不合法",
            "max_depth 必须 ≥ 1",
        )),
        Some(value) => Ok(value.min(soxu_git::MAX_TREE_DEPTH)),
    }
}

/// `FixedDiffResult` → 工作区 Diff 结果。
///
/// 文件清单、覆盖、遗漏与不完整原因全部复用既有搬运口；只有端点身份换成
/// [`WorkspaceDiffEndpoint`]，因为工作树端没有可验的固定提交与覆盖清单。
fn workspace_diff_result(
    request: &WorkspaceDiffRequest,
    result: &soxu_git::FixedDiffResult,
) -> Result<WorkspaceDiffResult, ActionableError> {
    let omissions = merge_checkpoint_omissions(&result.base_coverage, &result.head_coverage);
    Ok(WorkspaceDiffResult {
        workspace_id: request.workspace_id.clone(),
        session_id: request.session_id.clone(),
        base: request.base.clone(),
        from: workspace_diff_endpoint(&result.base, &result.base_coverage),
        to: workspace_diff_endpoint(&result.head, &result.head_coverage),
        coverage: workspace_diff_coverage(result, &omissions),
        omissions,
        incomplete_reason: checkpoint_compare_incomplete(&result.incomplete_reason),
        files: result.changes.iter().map(checkpoint_diff_file).collect(),
    })
}

/// 单侧端点：Checkpoint 端带固定身份与覆盖清单；工作树端一律为可变观察。
fn workspace_diff_endpoint(
    identity: &soxu_git::FixedDiffIdentity,
    coverage: &soxu_git::FixedDiffCoverage,
) -> WorkspaceDiffEndpoint {
    let manifest = coverage.checkpoint.as_ref();
    WorkspaceDiffEndpoint {
        baseline: identity.checkpoint_id.as_ref().map(|checkpoint_id| {
            CheckpointBaseline::Checkpoint {
                checkpoint_id: CheckpointId(checkpoint_id.clone()),
            }
        }),
        tree_oid: identity.tree_oid.clone(),
        commit_oid: identity.commit_oid.clone(),
        coverage: manifest.map(checkpoint_coverage_manifest),
        omissions: manifest
            .map(|manifest| manifest.omissions.iter().map(checkpoint_omission).collect())
            .unwrap_or_default(),
        // 工作树端没有捕获清单，因此恒为 unavailable：完整性只看 results 的 incomplete_reason。
        state: manifest.map_or(CheckpointState::Unavailable, |manifest| {
            coverage_state(manifest.complete)
        }),
        untracked_paths: count_u32(coverage.untracked_paths.len()),
    }
}

/// 结果级覆盖汇总：`tracked_paths` 严格等于本次参与比较的路径数，
/// `untracked_paths` 取工作树端未纳入比较的路径数，不虚报完整。
fn workspace_diff_coverage(
    result: &soxu_git::FixedDiffResult,
    omissions: &[CheckpointOmissionRecord],
) -> CheckpointCoverageSummary {
    let untracked = count_u32(result.head_coverage.untracked_paths.len());
    CheckpointCoverageSummary {
        tracked_paths: count_u32(result.selected_paths.len()),
        untracked_paths: untracked,
        omitted_paths: count_u32(omissions.len()).saturating_add(untracked),
        manifest_digest: None,
    }
}

/// 单文件审阅结果：真实行文本 + 端点身份；一行不伪造。
fn diff_review_payload(
    request: &ReadDiffReviewRequest,
    result: &soxu_git::FixedDiffResult,
) -> Result<DiffReviewPayload, ActionableError> {
    let path = request.path.as_bytes();
    let change = result
        .changes
        .iter()
        .find(|change| change.path == path || change.old_path.as_deref() == Some(path));
    let (patch, skip_reason) = match &result.review {
        Some(soxu_git::DiffReview::Text(bytes)) => match std::str::from_utf8(bytes) {
            Ok(text) => (Some(text.to_owned()), None),
            Err(_) => (None, Some(DiffReviewSkipReason::UnsupportedEncoding)),
        },
        Some(soxu_git::DiffReview::Binary) => (None, Some(DiffReviewSkipReason::BinaryContent)),
        Some(soxu_git::DiffReview::Unchanged) => (None, Some(DiffReviewSkipReason::Unchanged)),
        // 累计输出预算耗尽会清空 review：那是内部预算，不是“文件太大”。
        None if result
            .incomplete_reason
            .contains(&soxu_git::FixedDiffIncomplete::OutputBudget) =>
        {
            return Err(git_internal_err(
                "Diff 审阅未在只读预算内完成",
                &"请求累计输出预算耗尽，已放弃半份结果",
            ));
        }
        None => (None, Some(DiffReviewSkipReason::ReviewBudget)),
    };
    let patch_bytes = patch
        .as_ref()
        .map_or(0, |text| u64::try_from(text.len()).unwrap_or(u64::MAX));
    Ok(DiffReviewPayload {
        workspace_id: request.workspace_id.clone(),
        session_id: request.session_id.clone(),
        base: request.base.clone(),
        path: display_path(path),
        previous_path: change
            .and_then(|change| change.old_path.as_deref())
            .map(display_path),
        kind: change.map_or(GitPathChangeKind::Unchanged, |change| {
            fixed_diff_change_kind(change.kind)
        }),
        binary: change.is_some_and(|change| change.binary),
        patch,
        patch_bytes,
        truncated: skip_reason.is_some_and(DiffReviewSkipReason::withholds_content),
        skip_reason,
        base_commit_oid: result.base.commit_oid.clone(),
        base_tree_oid: result.base.tree_oid.clone(),
        head_commit_oid: result.head.commit_oid.clone(),
        head_tree_oid: result.head.tree_oid.clone(),
        observed_at: result.head.observed_at.into(),
    })
}

/// 索引枚举结果 → 协议文件清单：不携带内容，`truncated` 严格由不完整原因派生。
fn workspace_file_tree_result(
    workspace_id: &str,
    result: &soxu_git::TreeResult,
) -> WorkspaceFileTreeResult {
    WorkspaceFileTreeResult {
        workspace_id: workspace_id.to_owned(),
        entries: result
            .entries
            .iter()
            .map(|entry| WorkspaceFileEntry {
                path: display_path(&entry.path),
                kind: match entry.kind {
                    soxu_git::TreeEntryKind::File => FileTreeEntryKind::File,
                    soxu_git::TreeEntryKind::Symlink => FileTreeEntryKind::Symlink,
                    soxu_git::TreeEntryKind::Submodule => FileTreeEntryKind::Submodule,
                },
                tracked: entry.tracked,
                ignored: entry.ignored,
                depth: entry.depth,
            })
            .collect(),
        total_tracked: count_u32(result.total_tracked),
        total_untracked: count_u32(result.total_untracked),
        total_ignored: count_u32(result.total_ignored),
        truncated: !result.incomplete_reason.is_empty(),
        incomplete_reason: result
            .incomplete_reason
            .iter()
            .map(|reason| match reason {
                soxu_git::TreeIncomplete::EntryBudget => FileTreeIncomplete::EntryBudget,
                soxu_git::TreeIncomplete::DepthBudget => FileTreeIncomplete::DepthBudget,
                soxu_git::TreeIncomplete::ByteBudget => FileTreeIncomplete::ByteBudget,
                soxu_git::TreeIncomplete::PathNotRepresentable => {
                    FileTreeIncomplete::PathNotRepresentable
                }
            })
            .collect(),
        observed_at: result.observed_at.into(),
    }
}

/// 协议端点 → Checkpoint ID；`AuthorizedBaseTree` 暂不支持。
fn checkpoint_baseline_id(baseline: &CheckpointBaseline) -> Result<String, ActionableError> {
    match baseline {
        CheckpointBaseline::Checkpoint { checkpoint_id } => Ok(checkpoint_id.0.clone()),
        CheckpointBaseline::AuthorizedBaseTree { .. } => Err(ActionableError::new(
            ErrorCode::Unsupported,
            "暂只支持两个已发布 Checkpoint 比较",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请在端点中使用 Checkpoint 列表中已发布的 checkpoint id（而不是 base tree）后重试",
        )),
    }
}

/// 记录 → 协议摘要。
///
/// 只搬运记录已声明的字段，不推导记录里没有的事实：`created_at` 不是 RFC3339 时
/// 返回 `None`，由调用方当成损坏记录跳过，以符合“单条记录不让整次列表失败”的口径。
fn checkpoint_record_summary(
    record: &soxu_git::CheckpointRecord,
) -> Option<CheckpointRecordSummary> {
    let created_at = chrono::DateTime::parse_from_rfc3339(&record.created_at).ok()?;
    Some(CheckpointRecordSummary {
        workspace_id: record.workspace_id.clone(),
        session_id: record.session_id.clone(),
        checkpoint_id: CheckpointId(record.checkpoint_id.clone()),
        parent_oid: record.parent_oid.clone(),
        worktree_tree_oid: record.worktree_tree_oid.clone(),
        commit_oid: record.commit_oid.clone(),
        turn_index: record.turn_index,
        changed_files: record.changed_files,
        coverage: checkpoint_coverage(record),
        omissions: record
            .coverage
            .omissions
            .iter()
            .map(checkpoint_omission)
            .collect(),
        state: checkpoint_state(record),
        created_at: created_at.with_timezone(&Utc),
    })
}

/// `FixedDiffResult` → 比较结果：端点、覆盖、遗漏、不完整原因与文件摘要。
///
/// 只搬运 Git 侧已经固定的事实，不在协议层重新猜算行数或覆盖域。
fn checkpoint_compare_result(
    request: &CheckpointDiffCompareRequest,
    result: &soxu_git::FixedDiffResult,
) -> Result<CheckpointDiffCompareResult, ActionableError> {
    let omissions = merge_checkpoint_omissions(&result.base_coverage, &result.head_coverage);
    Ok(CheckpointDiffCompareResult {
        workspace_id: request.workspace_id.clone(),
        session_id: request.session_id.clone(),
        from: checkpoint_endpoint(&result.base, &result.base_coverage)?,
        to: checkpoint_endpoint(&result.head, &result.head_coverage)?,
        coverage: checkpoint_compare_coverage(
            result.base_coverage.checkpoint.as_ref(),
            result.head_coverage.checkpoint.as_ref(),
            &omissions,
        ),
        omissions,
        incomplete_reason: checkpoint_compare_incomplete(&result.incomplete_reason),
        files: result.changes.iter().map(checkpoint_diff_file).collect(),
    })
}

/// 已固定端点 → 协议端点：OID、覆盖摘要、遗漏与状态全部来自同一条记录事实。
fn checkpoint_endpoint(
    identity: &soxu_git::FixedDiffIdentity,
    coverage: &soxu_git::FixedDiffCoverage,
) -> Result<FixedDiffEndpoint, ActionableError> {
    let tree_oid = identity
        .tree_oid
        .clone()
        .ok_or_else(|| internal_preview_invariant("固定端点缺少树 OID"))?;
    let checkpoint_id = identity
        .checkpoint_id
        .clone()
        .ok_or_else(|| internal_preview_invariant("固定端点缺少 Checkpoint ID"))?;
    let manifest = coverage
        .checkpoint
        .as_ref()
        .ok_or_else(|| internal_preview_invariant("固定端点缺少覆盖清单"))?;
    Ok(FixedDiffEndpoint {
        baseline: CheckpointBaseline::Checkpoint {
            checkpoint_id: CheckpointId(checkpoint_id),
        },
        tree_oid,
        commit_oid: identity.commit_oid.clone(),
        coverage: checkpoint_coverage_manifest(manifest),
        omissions: manifest.omissions.iter().map(checkpoint_omission).collect(),
        state: coverage_state(manifest.complete),
    })
}

/// 两侧遗漏合并：按 `(path, reason)` 去重，同一缺口不在结果里重复出现。
fn merge_checkpoint_omissions(
    base: &soxu_git::FixedDiffCoverage,
    head: &soxu_git::FixedDiffCoverage,
) -> Vec<CheckpointOmissionRecord> {
    let mut merged: Vec<CheckpointOmissionRecord> = Vec::new();
    for coverage in [base, head] {
        let Some(manifest) = coverage.checkpoint.as_ref() else {
            continue;
        };
        for omission in &manifest.omissions {
            let record = checkpoint_omission(omission);
            if !merged.contains(&record) {
                merged.push(record);
            }
        }
    }
    merged
}

/// 两端覆盖汇总的合成口径（保守，不虚报完整）。
///
/// - `tracked_paths` 取两侧较大值：比较域是两棵树路径的并集，取大者是不虚报的下界，
///   绝不把两侧相加冒充覆盖量。
/// - `untracked_paths` 恒为 0：两端都是固定树，不存在工作树未跟踪路径。
/// - `omitted_paths` 等于合并去重后的 `omissions` 条数，缺口不因去重而减少。
/// - `manifest_digest` 为 `None`：合成结果没有对应的单一清单，不编造摘要。
fn checkpoint_compare_coverage(
    base: Option<&soxu_git::CoverageManifest>,
    head: Option<&soxu_git::CoverageManifest>,
    omissions: &[CheckpointOmissionRecord],
) -> CheckpointCoverageSummary {
    let tracked = |manifest: Option<&soxu_git::CoverageManifest>| {
        manifest.map_or(0, |manifest| count_u32(manifest.included.len()))
    };
    CheckpointCoverageSummary {
        tracked_paths: tracked(base).max(tracked(head)),
        untracked_paths: 0,
        omitted_paths: count_u32(omissions.len()),
        manifest_digest: None,
    }
}

/// 不完整原因合成：端点覆盖缺口与预算命中分别归并，两类都命中才给合并值。
///
/// 路径选择与各类预算都归入 `DiffBudget`：它们描述的都是“结果范围被收紧”，
/// 而不是端点捕获时就已缺失的内容。
fn checkpoint_compare_incomplete(
    reasons: &[soxu_git::FixedDiffIncomplete],
) -> Option<CheckpointDiffIncompleteReason> {
    use soxu_git::FixedDiffIncomplete;
    let mut coverage = false;
    let mut budget = false;
    for reason in reasons {
        match reason {
            FixedDiffIncomplete::BaseOmissions
            | FixedDiffIncomplete::HeadOmissions
            | FixedDiffIncomplete::UntrackedWorktreePaths => coverage = true,
            FixedDiffIncomplete::PathSelection
            | FixedDiffIncomplete::PathBudget
            | FixedDiffIncomplete::OutputBudget
            | FixedDiffIncomplete::ReviewBudget => budget = true,
        }
    }
    match (coverage, budget) {
        (true, true) => Some(CheckpointDiffIncompleteReason::EndpointCoverageAndDiffBudget),
        (true, false) => Some(CheckpointDiffIncompleteReason::EndpointCoverage),
        (false, true) => Some(CheckpointDiffIncompleteReason::DiffBudget),
        (false, false) => None,
    }
}

/// 单文件变更 → 协议摘要：只带类型、行计数与区段范围，绝不携带行文本。
fn checkpoint_diff_file(change: &soxu_git::FixedDiffChange) -> CheckpointDiffFileSummary {
    CheckpointDiffFileSummary {
        change: GitPathChange {
            kind: fixed_diff_change_kind(change.kind),
            path: display_path(&change.path),
            previous_path: change.old_path.as_deref().map(display_path),
        },
        binary: change.binary,
        added_lines: change.additions.map(line_count),
        deleted_lines: change.deletions.map(line_count),
        hunks: change
            .hunks
            .iter()
            .map(|hunk| CheckpointDiffHunkSummary {
                old_start: hunk.old_start,
                old_lines: hunk.old_lines,
                new_start: hunk.new_start,
                new_lines: hunk.new_lines,
            })
            .collect(),
    }
}

fn fixed_diff_change_kind(kind: soxu_git::FixedDiffKind) -> GitPathChangeKind {
    match kind {
        soxu_git::FixedDiffKind::Added => GitPathChangeKind::Added,
        soxu_git::FixedDiffKind::Deleted => GitPathChangeKind::Deleted,
        soxu_git::FixedDiffKind::Modified => GitPathChangeKind::Modified,
        soxu_git::FixedDiffKind::Renamed => GitPathChangeKind::Renamed,
    }
}

/// 行计数的协议上限是 `u32`：超出按饱和处理，不静默回绕。
fn line_count(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// 覆盖清单 → 脱敏计数。
///
/// `CoverageManifest` 不区分跟踪/未跟踪路径（只有 `included` 与 `omissions`），
/// 因此 `included` 全部计入 `tracked_paths`，`untracked_paths` 恒为 0，
/// `manifest_digest` 为 `None`：宁缺不编造记录里没有的分类与摘要。
fn checkpoint_coverage_manifest(
    manifest: &soxu_git::CoverageManifest,
) -> CheckpointCoverageSummary {
    CheckpointCoverageSummary {
        tracked_paths: count_u32(manifest.included.len()),
        untracked_paths: 0,
        omitted_paths: count_u32(manifest.omissions.len()),
        manifest_digest: None,
    }
}

fn checkpoint_coverage(record: &soxu_git::CheckpointRecord) -> CheckpointCoverageSummary {
    checkpoint_coverage_manifest(&record.coverage)
}

/// 单项遗漏 → 协议记录。原始字节无法解码时不谎报路径，仍保留稳定原因。
fn checkpoint_omission(omission: &soxu_git::Omission) -> CheckpointOmissionRecord {
    CheckpointOmissionRecord {
        path: String::from_utf8(omission.path.clone()).ok(),
        reason: checkpoint_omission_reason(omission.reason),
    }
}

fn count_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// 覆盖完整性 → 协议状态。
///
/// 列表只枚举 `Published` 记录；`Intent` 分支保留为显式不可用，不默认为“完整”。
fn checkpoint_state(record: &soxu_git::CheckpointRecord) -> CheckpointState {
    if record.lifecycle != soxu_git::CheckpointLifecycle::Published {
        return CheckpointState::Unavailable;
    }
    coverage_state(record.coverage.complete)
}

/// 覆盖清单完整性 → 协议状态（列表与比较共用同一口径）。
fn coverage_state(complete: bool) -> CheckpointState {
    if complete {
        CheckpointState::Complete
    } else {
        CheckpointState::Incomplete
    }
}

fn checkpoint_omission_reason(reason: soxu_git::OmissionReason) -> CheckpointOmissionReason {
    use soxu_git::OmissionReason;
    match reason {
        OmissionReason::Ignored => CheckpointOmissionReason::Ignored,
        OmissionReason::SensitivePath | OmissionReason::SensitiveContent => {
            CheckpointOmissionReason::PolicyDenied
        }
        OmissionReason::BinaryNotAuthorized => CheckpointOmissionReason::PolicyDenied,
        OmissionReason::TextBudget | OmissionReason::BinaryBudget => {
            CheckpointOmissionReason::SizeLimit
        }
        OmissionReason::IndividualBudget => CheckpointOmissionReason::SizeLimit,
        OmissionReason::TotalBudget | OmissionReason::PathBudget => {
            CheckpointOmissionReason::BudgetExceeded
        }
        OmissionReason::SpecialFile | OmissionReason::NestedRepository => {
            CheckpointOmissionReason::UnsupportedEntry
        }
        OmissionReason::InheritedSpecial => CheckpointOmissionReason::UnsupportedEntry,
        OmissionReason::UnsupportedFilter => CheckpointOmissionReason::UnsupportedEntry,
        OmissionReason::UnsupportedEncoding => CheckpointOmissionReason::PathEncoding,
    }
}

/// Git 侧阻断码 → 协议错误码。
///
/// Git 侧只给稳定字符串（`RewindBlockerCode::error_code` /
/// `CommitBlockerCode::error_code`），这里做唯一一处字符串→枚举映射。
fn blocker_error_code(code: &str) -> ErrorCode {
    match code {
        "workspace_damaged" => ErrorCode::WorkspaceDamaged,
        "conflict" => ErrorCode::Conflict,
        "safety_incomplete" => ErrorCode::SafetyIncomplete,
        "identity_changed" => ErrorCode::IdentityChanged,
        "policy_denied" => ErrorCode::PolicyDenied,
        _ => ErrorCode::ValidationFailed,
    }
}

/// Git 原始路径字节 → 协议字符串。
///
/// 协议路径字段是 `String`，无法承载非 UTF-8 字节；这里保留可解码部分并在
/// 无法解码时使用替换字符。计划摘要与授权绑定始终在 Git 侧的原始字节上计算，
/// 因此显示层的降级不会放宽任何写入前提。
fn display_path(path: &[u8]) -> String {
    String::from_utf8_lossy(path).into_owned()
}

fn rewind_blocker(blocker: &soxu_git::RewindBlocker) -> GitPlanBlocker {
    GitPlanBlocker {
        code: blocker_error_code(blocker.code.error_code()),
        path: blocker.path.as_deref().map(display_path),
        summary: blocker.summary.clone(),
    }
}

fn commit_blocker(blocker: &soxu_git::CommitBlocker) -> GitPlanBlocker {
    GitPlanBlocker {
        code: blocker_error_code(blocker.code.error_code()),
        path: blocker.path.as_deref().map(display_path),
        // Git 侧的提交阻断不带自述文本，稳定摘要由阻断码唯一给出。
        summary: blocker.code.summary().to_owned(),
    }
}

fn rewind_change_kind(kind: soxu_git::RewindChangeKind) -> GitPathChangeKind {
    match kind {
        soxu_git::RewindChangeKind::Added => GitPathChangeKind::Added,
        soxu_git::RewindChangeKind::Replaced => GitPathChangeKind::Modified,
        soxu_git::RewindChangeKind::Deleted => GitPathChangeKind::Deleted,
        soxu_git::RewindChangeKind::Unchanged => GitPathChangeKind::Unchanged,
    }
}

fn commit_change_kind(kind: soxu_git::CommitChangeKind) -> GitPathChangeKind {
    match kind {
        soxu_git::CommitChangeKind::Added => GitPathChangeKind::Added,
        soxu_git::CommitChangeKind::Deleted => GitPathChangeKind::Deleted,
        soxu_git::CommitChangeKind::TypeChanged => GitPathChangeKind::Modified,
        soxu_git::CommitChangeKind::Unchanged | soxu_git::CommitChangeKind::Unsupported => {
            GitPathChangeKind::Unchanged
        }
        soxu_git::CommitChangeKind::Modified => GitPathChangeKind::Modified,
    }
}

fn staged_change_kind(kind: soxu_git::CommitStagedChange) -> GitPathChangeKind {
    match kind {
        soxu_git::CommitStagedChange::Added => GitPathChangeKind::Added,
        soxu_git::CommitStagedChange::Deleted => GitPathChangeKind::Deleted,
        soxu_git::CommitStagedChange::Modified | soxu_git::CommitStagedChange::ModeChanged => {
            GitPathChangeKind::Modified
        }
    }
}

fn rewind_path_preview(preview: &soxu_git::RewindPathPreview) -> RewindPathPreview {
    RewindPathPreview {
        change: GitPathChange {
            kind: rewind_change_kind(preview.change),
            path: display_path(&preview.path),
            previous_path: None,
        },
        current_content_digest: preview.current_content_digest.clone(),
        target_blob_oid: preview.target_blob_oid.clone(),
    }
}

fn rewind_target_action(action: &soxu_git::RewindTargetAction) -> RewindTargetAction {
    match action {
        soxu_git::RewindTargetAction::RestoreWorktree { target } => {
            RewindTargetAction::RestoreWorktree {
                target: match target {
                    soxu_git::RewindWorktreeTarget::Checkpoint { checkpoint_id } => {
                        RewindWorktreeTarget::Checkpoint {
                            checkpoint_id: CheckpointId(checkpoint_id.clone()),
                        }
                    }
                    soxu_git::RewindWorktreeTarget::Safety { safety_id } => {
                        RewindWorktreeTarget::Safety {
                            safety_id: SafetyId(safety_id.clone()),
                        }
                    }
                },
            }
        }
        soxu_git::RewindTargetAction::RestoreIndex { safety_id } => {
            RewindTargetAction::RestoreIndex {
                safety_id: SafetyId(safety_id.clone()),
            }
        }
    }
}

fn git_rewind_target_action(action: &RewindTargetAction) -> soxu_git::RewindTargetAction {
    match action {
        RewindTargetAction::RestoreWorktree { target } => {
            soxu_git::RewindTargetAction::RestoreWorktree {
                target: match target {
                    RewindWorktreeTarget::Checkpoint { checkpoint_id } => {
                        soxu_git::RewindWorktreeTarget::Checkpoint {
                            checkpoint_id: checkpoint_id.0.clone(),
                        }
                    }
                    RewindWorktreeTarget::Safety { safety_id } => {
                        soxu_git::RewindWorktreeTarget::Safety {
                            safety_id: safety_id.0.clone(),
                        }
                    }
                },
            }
        }
        RewindTargetAction::RestoreIndex { safety_id } => {
            soxu_git::RewindTargetAction::RestoreIndex {
                safety_id: safety_id.0.clone(),
            }
        }
    }
}

fn rewind_action_scope(scope: &soxu_git::RewindActionScope) -> RewindActionScope {
    RewindActionScope {
        action: rewind_target_action(&scope.action),
        paths: scope.paths.iter().map(|path| display_path(path)).collect(),
    }
}

fn rewind_plan_preview(plan: &soxu_git::RewindPlan) -> RewindPlanPreview {
    RewindPlanPreview {
        operation_id: GitOperationId(plan.operation_id.clone()),
        workspace_id: plan.workspace_id.clone(),
        session_id: plan.session_id.clone(),
        actions: plan.actions.iter().map(rewind_action_scope).collect(),
        worktree_changes: plan
            .worktree_changes
            .iter()
            .map(rewind_path_preview)
            .collect(),
        index_changes: plan.index_changes.iter().map(rewind_path_preview).collect(),
        blockers: plan.blockers.iter().map(rewind_blocker).collect(),
        estimated_safety_bytes: plan.estimated_safety_bytes,
        plan_digest: plan.plan_digest.clone(),
        expires_at: plan.expires_at,
    }
}

fn commit_content_source(source: soxu_git::CommitContentSource) -> CommitContentSource {
    match source {
        soxu_git::CommitContentSource::Worktree => CommitContentSource::Worktree,
        soxu_git::CommitContentSource::Staged => CommitContentSource::Index,
    }
}

/// Git 风险标记 → 协议风险标记。
///
/// 协议只建模三种风险（体积、二进制、敏感内容）；Git 侧的 `IgnoredPath`
/// 没有协议对应值，本切片不下发（不是降级：它本身不构成阻断）。
fn commit_path_risk(risk: soxu_git::CommitRisk) -> Option<CommitPathRisk> {
    match risk {
        soxu_git::CommitRisk::LargeFile => Some(CommitPathRisk::SizeLimit),
        soxu_git::CommitRisk::Binary => Some(CommitPathRisk::Binary),
        soxu_git::CommitRisk::SensitivePath | soxu_git::CommitRisk::SensitiveContent => {
            Some(CommitPathRisk::SensitiveContent)
        }
        soxu_git::CommitRisk::IgnoredPath => None,
    }
}

fn commit_path_preview(preview: &soxu_git::CommitPathPreview) -> CommitPathPreview {
    CommitPathPreview {
        change: GitPathChange {
            kind: commit_change_kind(preview.change),
            path: display_path(&preview.path),
            previous_path: preview.rename_peer.as_deref().map(display_path),
        },
        source: commit_content_source(preview.source),
        // 协议字段是内容摘要；计划条目的 blob OID 就是发布内容在对象库中的
        // 内容标识，因此直接用它，不另造摘要口径。
        content_digest: preview.planned.as_ref().map(|entry| entry.blob_oid.clone()),
        size_bytes: preview.planned_bytes,
        risks: preview
            .risks
            .iter()
            .filter_map(|risk| commit_path_risk(*risk))
            .collect(),
    }
}

/// Git hook 名 → 协议 hook 枚举；协议只建模三个会影响提交的 hook。
fn commit_hook(name: &str) -> Option<CommitHook> {
    match name {
        "pre-commit" => Some(CommitHook::PreCommit),
        "prepare-commit-msg" => Some(CommitHook::PrepareCommitMsg),
        "commit-msg" => Some(CommitHook::CommitMsg),
        _ => None,
    }
}

/// Git 计划 → 协议预览。
///
/// `parent_oid` / `target_ref` 在协议里是非可选字段：detached / unborn HEAD 会先
/// 产生 Git 侧阻断并走 `Conflict`，因此这里缺字段属于内部不变量破坏，
/// 以 `InternalError` fail-closed，不伪造父提交或分支。
fn commit_plan_preview(
    plan: &soxu_git::CommitPlanPreview,
    workspace_id: &str,
) -> Result<CommitPlanPreview, ActionableError> {
    let parent_oid = plan
        .parent_oid
        .clone()
        .ok_or_else(|| internal_preview_invariant("计划缺少父提交绑定"))?;
    let target_branch_ref = plan
        .target_ref
        .as_deref()
        .map(display_path)
        .ok_or_else(|| internal_preview_invariant("计划缺少提交目标 ref"))?;
    let files: Vec<CommitPathPreview> = plan.selections.iter().map(commit_path_preview).collect();
    Ok(CommitPlanPreview {
        operation_id: GitOperationId(plan.operation_id.clone()),
        workspace_id: workspace_id.to_owned(),
        parent_oid,
        target_branch_ref,
        selected_paths: plan
            .selections
            .iter()
            .map(|selection| display_path(&selection.path))
            .collect(),
        files,
        unselected_staged_paths: plan
            .staged_leftovers
            .iter()
            .map(|leftover| GitPathChange {
                kind: staged_change_kind(leftover.change),
                path: display_path(&leftover.path),
                previous_path: None,
            })
            .collect(),
        replaced_staged_paths: plan
            .selections
            .iter()
            .filter(|selection| selection.index_action == soxu_git::CommitIndexAction::Replace)
            .map(|selection| GitPathChange {
                kind: GitPathChangeKind::Modified,
                path: display_path(&selection.path),
                previous_path: None,
            })
            .collect(),
        requirements: CommitVerificationRequirements {
            hooks: plan
                .hooks
                .hooks
                .iter()
                .filter(|hook| hook.present)
                .filter_map(|hook| commit_hook(&hook.name))
                .collect(),
            hook_adapter_available: plan.hooks.adapter_available,
            signature_required: plan.hooks.signing.required,
        },
        // `install_paths` 是发布后需要写入的主 index 条目；删除条目不是 install。
        index_sync: CommitIndexSyncPlan {
            install_paths: plan
                .index_sync
                .updates
                .iter()
                .filter(|update| update.planned_after.is_some())
                .map(|update| display_path(&update.path))
                .collect(),
            preserve_staged_paths: plan
                .index_sync
                .retained_staged
                .iter()
                .map(|path| display_path(path))
                .collect(),
        },
        blockers: plan.blockers.iter().map(commit_blocker).collect(),
        plan_digest: plan.plan_digest.clone(),
        // Git 侧计划不带期限：协议必填字段沿用发布票据同源有效期（仅展示/重检提示）。
        expires_at: plan.created_at + chrono::Duration::minutes(GIT_PREVIEW_TICKET_TTL_MINUTES),
    })
}

fn internal_preview_invariant(detail: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::InternalError,
        "Git 预览计划不满足协议不变量",
        "该请求未执行，ref、主 index、工作树与对象库均未修改",
        "请重试；若持续失败请升级守护进程",
    )
    .with_diagnostic(detail.to_owned())
}

fn lock_err(name: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::InternalError,
        format!("守护进程内部状态锁 ({name}) 异常"),
        "当前请求未能完成",
        "请重启 soxu-daemon 恢复一致状态",
    )
}

fn not_found_err(label: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::NotFound,
        format!("未找到指定的{label}"),
        "当前操作未生效",
        "请刷新快照后重试",
    )
}

fn internal_err(err: anyhow::Error) -> ActionableError {
    ActionableError::new(
        ErrorCode::InternalError,
        "守护进程持久化或内部调度失败",
        "部分状态可能未落盘",
        "请检查磁盘权限并查看脱敏诊断日志",
    )
    .with_diagnostic(err.to_string())
}

#[cfg(test)]
mod git_operation_tests {
    use super::*;
    use serde_json::json;

    /// 写入口与状态查询仍显式回 `Unsupported` 三要素（本切片不开放写能力）。
    #[test]
    fn git_operation_rpc_returns_actionable_unsupported() {
        let state = DaemonState::open(None, "http://127.0.0.1:0", false).expect("打开测试守护进程");
        let approval = json!({
            "operation_id": "op-1",
            "workspace_id": "ws-1",
            "session_id": "session-1",
            "approved_actions": [],
            "selected_paths": ["src/lib.rs"],
            "plan_digest": "plan-1",
            "idempotency_key": "attempt-1",
            "expires_at": "2026-11-26T12:00:00Z"
        });
        let commands = [
            ("execute_rewind", approval.clone()),
            ("execute_structured_commit", approval),
            (
                "get_git_operation_status",
                json!({
                    "workspace_id": "ws-1", "kind": "rewind",
                    "lookup": {"kind": "operation_id", "operation_id": "op-1"}
                }),
            ),
        ];

        for (method, params) in commands {
            let response = rpc_response(&state, method, params);
            assert_eq!(response.request_id, method);
            assert!(!response.ok, "{method} 必须保持 Unsupported");
            assert!(response.result.is_none());
            let error = response.error.expect("返回三要素错误");
            assert_eq!(error.code, ErrorCode::Unsupported, "{method}");
            assert!(
                error.summary_zh.contains("未协商 受控 Git 写入")
                    || error.summary_zh.contains("git_write"),
                "{method}: {}",
                error.summary_zh
            );
            assert!(!error.impact_scope_zh.is_empty());
            assert!(!error.remediation_zh.is_empty());
        }
    }

    /// Checkpoint 列表不再落到 `Unsupported`：未登记工作区先命中 `NotFound`（#207）。
    ///
    /// 只建内存守护进程（无数据目录）也足以证明路由已接通且顺序正确：
    /// 未知工作区必须在触碰 Git 操作状态目录之前被拒。
    #[test]
    fn git_checkpoint_list_rpc_requires_registered_workspace() {
        let state = DaemonState::open(None, "http://127.0.0.1:0", false).expect("打开测试守护进程");
        let response = rpc_response(
            &state,
            "list_checkpoints",
            json!({"workspace_id": "ws-unknown", "session_id": "session-1"}),
        );
        assert!(
            !response.ok,
            "list_checkpoints 必须回 NotFound（未登记工作区）"
        );
        let error = response.error.expect("返回三要素错误");
        assert_eq!(error.code, ErrorCode::NotFound);
        assert!(!error.impact_scope_zh.is_empty());
        assert!(!error.remediation_zh.is_empty());
    }

    /// 两个预览命令不再落到 `Unsupported`：未登记工作区先命中 `NotFound`。
    ///
    /// 未知工作区必须在派生任何 Git 子进程之前被拒，因此只建内存守护进程（无数据目录）
    /// 也足以证明路由已接通且顺序正确。
    #[test]
    fn git_preview_rpc_requires_registered_workspace() {
        let state = DaemonState::open(None, "http://127.0.0.1:0", false).expect("打开测试守护进程");
        let commands = [
            (
                "preview_rewind",
                json!({"workspace_id": "ws-1", "session_id": "session-1", "actions": []}),
            ),
            (
                "preview_structured_commit",
                json!({
                    "workspace_id": "ws-1", "selected_paths": ["src/lib.rs"], "message": "更新示例"
                }),
            ),
        ];

        for (method, params) in commands {
            let response = rpc_response(&state, method, params);
            assert!(!response.ok, "{method} 必须拒绝未登记工作区");
            let error = response.error.expect("返回三要素错误");
            assert_eq!(error.code, ErrorCode::NotFound, "{method}");
            assert!(error.impact_scope_zh.contains("未执行"));
            assert!(!error.remediation_zh.is_empty());
        }
    }

    fn rpc_response(state: &DaemonState, method: &str, params: serde_json::Value) -> RpcResponse {
        let command = serde_json::from_value(json!({"method": method, "params": params}))
            .expect("解析 Git 操作命令");
        state.handle_rpc(RpcRequest {
            request_id: method.into(),
            command,
        })
    }
}

#[cfg(test)]
mod registry_lock_order_tests {
    use super::*;

    /// R2 阻断 1：写事务闭包（已持事件顺序锁）内反向取脚本生命周期锁，
    /// 必须 **立即断言失败**，而不是在生产上退化为偶发 ABBA 永久死锁。
    ///
    /// 旧实现就是在该闭包里调活动对象探针（`order` → `lifecycle`）；
    /// 本用例通过生产侧快照入口锁死这个回归，同时不在测试源码中复制门禁禁止的
    /// 直接调用形态。
    #[test]
    fn script_activity_snapshot_must_not_run_inside_the_event_order_lock() {
        let data_dir = tempfile::TempDir::new().expect("建立数据目录");
        let state = DaemonState::open(Some(data_dir.path()), "http://127.0.0.1:0", false)
            .expect("打开守护进程状态");
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.event_bus.registry_transaction(|_conn, _events| {
                // 这是旧实现的调用点：持 `order` 再取域生命周期锁。
                let _ = state.workspace_activity_snapshot("workspace:x");
                Ok(())
            })
        }));
        assert!(
            outcome.is_err(),
            "持事件顺序锁时去取脚本生命周期锁必须被锁序守卫拦下"
        );
    }

    /// 反向路径必须畅通：不持 `order` 时采集活动对象快照不应触发断言。
    #[test]
    fn activity_snapshot_outside_the_order_lock_is_allowed() {
        let data_dir = tempfile::TempDir::new().expect("建立数据目录");
        let state = DaemonState::open(Some(data_dir.path()), "http://127.0.0.1:0", false)
            .expect("打开守护进程状态");
        let activity = state.workspace_activity_snapshot("workspace:x");
        assert_eq!(activity, WorkspaceActivity::default());
    }
}

#[cfg(test)]
mod checkpoint_compare_tests {
    use super::*;
    use soxu_git::{CoverageManifest, CoveredPath, Omission, OmissionReason};

    fn covered(path: &[u8]) -> CoveredPath {
        CoveredPath {
            path: path.to_vec(),
            blob_oid: Some("1".repeat(40)),
            bytes: 8,
            warning: false,
            representation: "raw-blob".to_owned(),
        }
    }

    fn omitted(path: &[u8], reason: OmissionReason) -> Omission {
        Omission {
            path: path.to_vec(),
            reason,
            retains_base_entry: true,
        }
    }

    fn manifest(complete: bool, included: &[&[u8]], omissions: Vec<Omission>) -> CoverageManifest {
        CoverageManifest {
            complete,
            included: included.iter().map(|path| covered(path)).collect(),
            omissions,
            captured_bytes: 8,
            policy_version: "soxu-checkpoint-v1".to_owned(),
        }
    }

    fn coverage(manifest: CoverageManifest) -> soxu_git::FixedDiffCoverage {
        soxu_git::FixedDiffCoverage {
            checkpoint: Some(manifest),
            untracked_paths: Vec::new(),
        }
    }

    /// 覆盖合成必须保守：跟踪路径取两侧较大值、不虚报未跟踪路径、缺口按去重后条数计。
    #[test]
    fn compare_coverage_merges_both_endpoints_conservatively() {
        let base = coverage(manifest(
            true,
            &[b"a.txt", b"b.txt"],
            vec![omitted(b"secret.key", OmissionReason::SensitivePath)],
        ));
        let head = coverage(manifest(
            false,
            &[b"a.txt", b"b.txt", b"c.txt"],
            vec![
                omitted(b"secret.key", OmissionReason::SensitivePath),
                omitted(b"big.bin", OmissionReason::TextBudget),
            ],
        ));
        let omissions = merge_checkpoint_omissions(&base, &head);
        assert_eq!(omissions.len(), 2, "同一 (path, reason) 只能出现一次");
        let summary = checkpoint_compare_coverage(
            base.checkpoint.as_ref(),
            head.checkpoint.as_ref(),
            &omissions,
        );
        assert_eq!(summary.tracked_paths, 3, "取两侧较大值而非相加");
        assert_eq!(summary.untracked_paths, 0, "固定树没有未跟踪路径");
        assert_eq!(summary.omitted_paths, 2, "与合并后的遗漏条数一致");
        assert_eq!(summary.manifest_digest, None, "合成结果不编造摘要");
    }

    /// 遗漏去重只按 `(path, reason)`：同一路径的不同原因必须各自保留。
    #[test]
    fn omissions_deduplicate_by_path_and_reason_only() {
        let base = coverage(manifest(
            true,
            &[b"a.txt"],
            vec![omitted(b"x.txt", OmissionReason::Ignored)],
        ));
        let head = coverage(manifest(
            false,
            &[b"a.txt"],
            vec![
                omitted(b"x.txt", OmissionReason::Ignored),
                omitted(b"x.txt", OmissionReason::TextBudget),
                omitted(b"\xff\xfe.bin", OmissionReason::Ignored),
            ],
        ));
        let merged = merge_checkpoint_omissions(&base, &head);
        assert_eq!(merged.len(), 3, "相同原因去重，不同原因与不同路径保留");
        assert_eq!(merged[0].path.as_deref(), Some("x.txt"));
        assert_eq!(merged[1].reason, CheckpointOmissionReason::SizeLimit);
    }

    /// 不完整原因：覆盖缺口与预算命中分开归并，两类都命中才给合并值。
    #[test]
    fn incomplete_reason_splits_coverage_and_budget() {
        use soxu_git::FixedDiffIncomplete as Incomplete;
        assert_eq!(checkpoint_compare_incomplete(&[]), None);
        assert_eq!(
            checkpoint_compare_incomplete(&[Incomplete::BaseOmissions]),
            Some(CheckpointDiffIncompleteReason::EndpointCoverage)
        );
        assert_eq!(
            checkpoint_compare_incomplete(&[Incomplete::HeadOmissions, Incomplete::OutputBudget]),
            Some(CheckpointDiffIncompleteReason::EndpointCoverageAndDiffBudget)
        );
        for budget in [
            Incomplete::PathSelection,
            Incomplete::PathBudget,
            Incomplete::OutputBudget,
            Incomplete::ReviewBudget,
        ] {
            assert_eq!(
                checkpoint_compare_incomplete(&[budget]),
                Some(CheckpointDiffIncompleteReason::DiffBudget),
                "{budget:?} 必须归入预算类"
            );
        }
    }

    /// 文件摘要只搬行计数与区段范围，不把补丁正文带进协议。
    #[test]
    fn file_summary_carries_hunks_without_line_text() {
        let change = soxu_git::FixedDiffChange {
            path: b"src/lib.rs".to_vec(),
            old_path: Some(b"src/main.rs".to_vec()),
            kind: soxu_git::FixedDiffKind::Renamed,
            old_mode: Some(soxu_git::DiffFileMode::Regular),
            new_mode: Some(soxu_git::DiffFileMode::Regular),
            old_oid: Some("1".repeat(40)),
            new_oid: Some("2".repeat(40)),
            binary: false,
            additions: Some(3),
            deletions: Some(1),
            hunks: vec![soxu_git::FixedDiffHunk {
                old_start: 4,
                old_lines: 1,
                new_start: 4,
                new_lines: 3,
            }],
        };
        let summary = checkpoint_diff_file(&change);
        assert_eq!(summary.change.kind, GitPathChangeKind::Renamed);
        assert_eq!(summary.change.path, "src/lib.rs");
        assert_eq!(summary.change.previous_path.as_deref(), Some("src/main.rs"));
        assert_eq!(summary.added_lines, Some(3));
        assert_eq!(summary.deleted_lines, Some(1));
        assert_eq!(summary.hunks.len(), 1);
        assert_eq!(summary.hunks[0].old_lines, 1);
        assert_eq!(summary.hunks[0].new_lines, 3);
    }

    /// `AuthorizedBaseTree` 端点没有提交身份：只能 fail-closed。
    #[test]
    fn base_tree_endpoint_is_explicitly_unsupported() {
        let baseline = CheckpointBaseline::AuthorizedBaseTree {
            tree_oid: serde_json::from_str(&format!("\"{}\"", "a".repeat(40)))
                .expect("完整 OID 合法"),
        };
        let error = checkpoint_baseline_id(&baseline).expect_err("base tree 必须拒绝");
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert!(
            error
                .summary_zh
                .contains("暂只支持两个已发布 Checkpoint 比较")
        );
        assert!(error.remediation_zh.contains("checkpoint id"));
        assert!(error.impact_scope_zh.contains("未执行"));
    }

    /// #311：工作区 Diff 的错误分类必须把漂移归为 `Conflict`、把预算归为内部错误，
    /// 把路径/ref 形态问题归为 `ValidationFailed`，不得混成同一类。
    #[test]
    fn workspace_diff_errors_keep_stable_classification() {
        use soxu_git::{DiffError, FixedDiffError};

        let drifted = workspace_diff_err(FixedDiffError::Diff(DiffError::Changed));
        assert_eq!(drifted.code, ErrorCode::Conflict);
        assert!(drifted.summary_zh.contains("漂移"));
        assert!(drifted.impact_scope_zh.contains("未执行"));

        let budget = workspace_diff_err(FixedDiffError::Diff(DiffError::Limit("请求耗时")));
        assert_eq!(budget.code, ErrorCode::InternalError);
        assert_eq!(budget.diagnostic_detail.as_deref(), Some("请求耗时"));

        let invalid_ref = workspace_diff_err(FixedDiffError::InvalidBaseRef);
        assert_eq!(invalid_ref.code, ErrorCode::ValidationFailed);
        assert!(invalid_ref.impact_scope_zh.contains("未执行"));

        let missing_ref = workspace_diff_err(FixedDiffError::MissingBaseRef);
        assert_eq!(missing_ref.code, ErrorCode::NotFound);

        let unborn = workspace_diff_err(FixedDiffError::UnbornHead);
        assert_eq!(unborn.code, ErrorCode::ValidationFailed);

        let untracked = workspace_diff_err(FixedDiffError::Diff(DiffError::UntrackedPath));
        assert_eq!(untracked.code, ErrorCode::ValidationFailed);

        let unsupported =
            workspace_diff_err(FixedDiffError::Diff(DiffError::Unsupported("子模块")));
        assert_eq!(unsupported.code, ErrorCode::Unsupported);
        assert_eq!(unsupported.diagnostic_detail.as_deref(), Some("子模块"));

        let damaged = workspace_diff_err(FixedDiffError::Diff(DiffError::InvalidWorktree));
        assert_eq!(damaged.code, ErrorCode::WorkspaceDamaged);
    }

    /// #311：文件清单的错误分类与前缀/预算/漂移三类一一对应。
    #[test]
    fn workspace_tree_errors_keep_stable_classification() {
        use soxu_git::{DiffError, TreeError};

        let prefix = workspace_tree_err(TreeError::InvalidPrefix);
        assert_eq!(prefix.code, ErrorCode::ValidationFailed);

        let budget = workspace_tree_err(TreeError::InvalidBudget);
        assert_eq!(budget.code, ErrorCode::ValidationFailed);

        let drift = workspace_tree_err(TreeError::Diff(DiffError::Changed));
        assert_eq!(drift.code, ErrorCode::Conflict);
        assert!(drift.impact_scope_zh.contains("未执行"));

        let limited = workspace_tree_err(TreeError::Diff(DiffError::Limit("请求累计输出")));
        assert_eq!(limited.code, ErrorCode::InternalError);
    }

    /// #311：请求前预检必须把越界预算挡在 Git 之前，且不把 `0` 当成「不限制」。
    #[test]
    fn workspace_data_request_preflight_rejects_out_of_bounds() {
        assert!(workspace_diff_paths(&[]).expect("空集表示全集").is_empty());
        assert_eq!(
            workspace_diff_paths(&["a.txt".to_owned()])
                .expect("单路径合法")
                .len(),
            1
        );
        let too_many: Vec<String> = (0..=soxu_git::MAX_DIFF_PATHS)
            .map(|index| format!("f{index}.txt"))
            .collect();
        assert_eq!(
            workspace_diff_paths(&too_many).expect_err("超量路径").code,
            ErrorCode::ValidationFailed
        );
        assert_eq!(
            workspace_diff_paths(&[String::new()])
                .expect_err("空路径")
                .code,
            ErrorCode::ValidationFailed
        );

        assert_eq!(
            tree_entry_cap(None).expect("缺省值"),
            soxu_git::MAX_TREE_ENTRIES
        );
        assert_eq!(
            tree_entry_cap(Some(u32::MAX)).expect("超上限只能收紧"),
            soxu_git::MAX_TREE_ENTRIES
        );
        assert_eq!(
            tree_entry_cap(Some(0)).expect_err("0 不是不限制").code,
            ErrorCode::ValidationFailed
        );
        assert_eq!(
            tree_depth_cap(None).expect("缺省值"),
            soxu_git::MAX_TREE_DEPTH
        );
        assert_eq!(
            tree_depth_cap(Some(u32::MAX)).expect("超上限只能收紧"),
            soxu_git::MAX_TREE_DEPTH
        );
        assert_eq!(
            tree_depth_cap(Some(0)).expect_err("0 不是不限制").code,
            ErrorCode::ValidationFailed
        );

        assert!(require_session_id("sess-1").is_ok());
        for invalid in ["", "a\nb"] {
            assert_eq!(
                require_session_id(invalid).expect_err("非法会话标识").code,
                ErrorCode::ValidationFailed
            );
        }
        // #322：空会话只对不依赖会话作用域的基准开放。
        for base in [
            WorkspaceDiffBase::Uncommitted,
            WorkspaceDiffBase::BaseRef {
                reference: "refs/heads/main".to_owned(),
            },
        ] {
            assert!(require_diff_session_id("", &base).is_ok(), "{base:?}");
            assert!(require_diff_session_id("sess-1", &base).is_ok(), "{base:?}");
        }
        let checkpoint = WorkspaceDiffBase::Checkpoint {
            checkpoint_id: CheckpointId("cp-1".to_owned()),
        };
        assert_eq!(
            require_diff_session_id("", &checkpoint)
                .expect_err("Checkpoint 基准必须带会话")
                .code,
            ErrorCode::ValidationFailed
        );
        // 非空取值仍走原校验，错误形状不变。
        for invalid in ["a\nb", "a\u{7f}b"] {
            assert_eq!(
                require_diff_session_id(invalid, &checkpoint)
                    .expect_err("非法会话标识")
                    .code,
                ErrorCode::ValidationFailed
            );
        }
        assert_eq!(
            review_request_path("").expect_err("空审阅路径").code,
            ErrorCode::ValidationFailed
        );
        assert_eq!(
            review_request_path("src/main.rs").expect("合法路径"),
            b"src/main.rs".to_vec()
        );
    }
}
