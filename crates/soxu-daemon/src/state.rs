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
    ActionableError, ActiveTurnBehavior, ApprovalAuditRecord, ApprovalItemSnapshot, DaemonEvent,
    DaemonFeature, ErrorCode, EventEnvelope, HandoffAnchorCard, HealthSnapshot, PROTOCOL_VERSION,
    PairedDeviceSummary, PendingUserInputRequest, ProjectSummary, PtyCommand, PtyEvent,
    QueuedMessageItem, QuickChatSummary, RpcCommand, RpcDomainCommand, RpcRequest, RpcResponse,
    RpcResultData, ScheduleEvent, ScheduleRunResult, ScriptCommand, ScriptLifecycleEvent,
    SessionSummary, SessionTarget, StateSnapshot, SubagentSummary, TurnLifecycleState,
    TurnMessageRole, TurnMessageSnapshot, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;
use uuid::Uuid;

mod native;
mod worktrees;

pub use worktrees::{WorktreeAdmission, WorktreeAdmissionRequest};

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
    fn emit(&self, event: DaemonEvent) -> Result<EventEnvelope<DaemonEvent>, ActionableError> {
        let _order = self.order.lock().map_err(|_| lock_err("events"))?;
        let envelope = self.store.append_event(&event).map_err(internal_err)?;
        let _ = self.tx.send(envelope.clone());
        Ok(envelope)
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

/// 守护进程共享运行时核心。
pub struct DaemonState {
    store: Arc<SqliteStore>,
    orchestrator: Mutex<CoreOrchestrator>,
    pairing: Mutex<PairingManager>,
    subagents: Mutex<BTreeMap<String, SubagentSummary>>,
    pending_inputs: Mutex<BTreeMap<String, PendingUserInputRequest>>,
    event_bus: DomainEventBus,
    native_turns: Option<native::NativeTurns>,
    worktree_admission_lock: tokio::sync::Mutex<()>,
    worktree_ready: Mutex<BTreeMap<String, soxu_magpie::WorktreeDirectory>>,
    daemon_fingerprint: String,
    magpie_detected: bool,
    require_auth_for_all: bool,
    feature_gate: FeatureGate,
    domain: DomainServices,
    pty_backend: Arc<dyn PtyBackend>,
    data_dir: Option<PathBuf>,
    catch_up_probe: Arc<CatchUpProbe>,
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
    /// 是否执行了显式磁盘回收。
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

        Ok(Self {
            store,
            orchestrator: Mutex::new(CoreOrchestrator::new()),
            pairing: Mutex::new(pairing),
            subagents: Mutex::new(BTreeMap::new()),
            pending_inputs: Mutex::new(BTreeMap::new()),
            event_bus,
            native_turns: None,
            worktree_admission_lock: tokio::sync::Mutex::new(()),
            worktree_ready: Mutex::new(BTreeMap::new()),
            daemon_fingerprint,
            magpie_detected,
            require_auth_for_all,
            feature_gate,
            domain,
            pty_backend,
            data_dir: data_dir.map(Path::to_path_buf),
            catch_up_probe: Arc::new(CatchUpProbe::default()),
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
    /// →（显式开关）`VACUUM` 回收磁盘。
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
        Ok((events, latest))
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
            .map_err(internal_err)
    }

    /// 握手时一次性确定「快照 + 固定头部 `H`」。
    ///
    /// 顺序固定为「先读快照、后取头部」：所有 `seq <= H` 的状态写入都发生在快照读取之前
    /// 或与之并发，因此要么已在快照中、要么会被 `[after_seq, H]` 的追平重放覆盖；
    /// `seq > H` 的写入则交由广播补发。两个值绝不反过来读（否则快照可能滞后于 `H`）。
    pub fn snapshot_with_head(&self) -> Result<(StateSnapshot, u64), ActionableError> {
        let snapshot = self.snapshot()?;
        let head_seq = self.latest_seq()?;
        Ok((snapshot, head_seq))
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
        let mut snapshot = self.load_persisted_snapshot()?;
        for workspace in &mut snapshot.workspaces {
            if matches!(workspace.isolation, WorkspaceIsolation::Worktree { .. })
                && !workspace.needs_recovery
                && !self.worktree_directory_ready(&workspace.workspace_id)?
            {
                workspace.needs_recovery = true;
                workspace.recovery_reason = Some("Worktree 需要重新通过宿主接入复核".to_owned());
            }
        }
        Ok(snapshot)
    }

    /// 读取持久化快照，不做 Worktree 宿主复核。
    ///
    /// 心跳空闲判定只需要会话与工作区记录：某个 Worktree 目录临时不可用不应让周期任务
    /// 反复失败，因此这条路径只读库表，两条路径共用同一装配。
    fn load_persisted_snapshot(&self) -> Result<StateSnapshot, ActionableError> {
        let (agents, models) = {
            let orch = self
                .orchestrator
                .lock()
                .map_err(|_| lock_err("orchestrator"))?;
            (orch.agents().to_vec(), orch.models().to_vec())
        };
        let subagents = self
            .subagents
            .lock()
            .map_err(|_| lock_err("subagents"))?
            .values()
            .cloned()
            .collect();
        let pending_inputs = self
            .pending_inputs
            .lock()
            .map_err(|_| lock_err("pending_inputs"))?
            .values()
            .cloned()
            .collect();
        self.store
            .load_snapshot(&agents, &models, subagents, pending_inputs)
            .map_err(internal_err)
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
            RpcCommand::ListCheckpoints(_)
            | RpcCommand::CompareCheckpoints(_)
            | RpcCommand::PreviewRewind(_)
            | RpcCommand::ExecuteRewind(_)
            | RpcCommand::PreviewStructuredCommit(_)
            | RpcCommand::ExecuteStructuredCommit(_)
            | RpcCommand::GetGitOperationStatus(_) => Err(ActionableError::new(
                ErrorCode::Unsupported,
                "底层 Git 引擎尚未接入当前协议动作",
                "当前请求未执行，工作树、暂存区和分支均未修改",
                "请在守护进程接入相应 Git 能力后重试",
            )),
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
            RpcCommand::CatchUpEvents { after_seq, limit } => {
                let (events, latest_seq) = self.events_after(after_seq, limit.unwrap_or(500))?;
                Ok(RpcResultData::Events { events, latest_seq })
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
                    permission: reconciled.permission,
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
                    permission: reconciled.permission,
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
                let outcome = {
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
                if session.agent_id != outcome.agent_id {
                    session.native_session_id = None;
                }
                session.agent_id = outcome.agent_id;
                session.model_id = outcome.model;
                session.permission = outcome.permission;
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
                self.store.save_preferences(&prefs).map_err(internal_err)?;
                self.emit(DaemonEvent::PreferencesChanged(prefs.clone()))?;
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
                    let root = self.resolve_workspace_root(&request.workspace_id)?;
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
                    let root = self.resolve_workspace_root(&request.workspace_id)?;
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
        let endpoint = json!({"kind": "checkpoint", "checkpoint_id": "cp-1"});
        let commands = [
            (
                "list_checkpoints",
                json!({"workspace_id": "ws-1", "session_id": "session-1"}),
            ),
            (
                "compare_checkpoints",
                json!({
                    "workspace_id": "ws-1", "session_id": "session-1", "from": endpoint, "to": endpoint
                }),
            ),
            (
                "preview_rewind",
                json!({"workspace_id": "ws-1", "session_id": "session-1", "actions": []}),
            ),
            ("execute_rewind", approval.clone()),
            (
                "preview_structured_commit",
                json!({
                    "workspace_id": "ws-1", "selected_paths": ["src/lib.rs"], "message": "更新示例"
                }),
            ),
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
            let command = serde_json::from_value(json!({"method": method, "params": params}))
                .expect("解析 Git 操作命令");
            let response = state.handle_rpc(RpcRequest {
                request_id: method.into(),
                command,
            });
            assert_eq!(response.request_id, method);
            assert!(!response.ok);
            assert!(response.result.is_none());
            let error = response.error.expect("返回三要素错误");
            assert_eq!(error.code, ErrorCode::Unsupported);
            assert!(error.summary_zh.contains("尚未接入"));
            assert!(!error.impact_scope_zh.is_empty());
            assert!(!error.remediation_zh.is_empty());
        }
    }
}
