//! 只读环境发现与原生历史的脱敏 RPC 投影。

use super::DaemonState;
use super::native_history::{
    HistoryEntryHandle, capture_source_fingerprint, history_handle_id, verified_history_directory,
};
use super::privacy::{safe_history_text, safe_project_name};
use crate::native_discovery::{discover_driver, probe_version};
use chrono::{DateTime, Utc};
use soxu_drivers::{ControlSupport, HistoryEntry, NativeCliKind, discover_history};
use soxu_protocol::{
    ActionableError, DaemonFeature, EnvironmentDiagnostics, EnvironmentMode, EnvironmentPresence,
    ErrorCode, ListNativeHistoryRequest, McpDiagnostics, McpRouteMode, NativeCliDiagnostics,
    NativeHistoryEntry, NativeHistoryListed, ProbeStatus, RpcResponse, RpcResultData,
    SkillDiagnostics, SkillRouteMode,
};
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::OsString,
    net::TcpStream,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};
use tokio::sync::Semaphore;

const GATEWAY_TIMEOUT: Duration = Duration::from_millis(250);
const DEFAULT_HISTORY_LIMIT: u32 = 100;
const MAX_HISTORY_LIMIT: u32 = 200;
const MAX_QUERY_BYTES: usize = 256;
/// 进程内历史句柄表硬上限：防止长期扫描/异常目录导致内存无界增长。
const MAX_NATIVE_HANDLES: usize = 4096;

type ReadEnvironment = dyn Fn(&str) -> Option<OsString> + Send + Sync;

struct CachedNativeHandle {
    handle: HistoryEntryHandle,
    generation: u64,
}

pub(super) struct DiscoverySources {
    magpie_config_dir: Option<PathBuf>,
    get_env: Box<ReadEnvironment>,
    workers: Arc<Semaphore>,
    next_catalog_generation: AtomicU64,
    applied_catalog_generation: Mutex<u64>,
    next_handle_generation: AtomicU64,
    /// 已签发的不透明历史句柄 → 内部原生绑定。仅在进程内使用，绝不回显原始路径。
    native_handles: Mutex<HashMap<String, CachedNativeHandle>>,
}

impl Default for DiscoverySources {
    fn default() -> Self {
        Self {
            magpie_config_dir: None,
            get_env: Box::new(|name| env::var_os(name)),
            workers: Arc::new(Semaphore::new(2)),
            next_catalog_generation: AtomicU64::new(1),
            applied_catalog_generation: Mutex::new(0),
            next_handle_generation: AtomicU64::new(1),
            native_handles: Mutex::new(HashMap::new()),
        }
    }
}

impl DaemonState {
    /// 注入宿主选定的配置目录和环境来源。RPC 请求无法指定扫描目录或探测地址。
    pub fn with_readonly_discovery_environment(
        mut self,
        magpie_config_dir: Option<PathBuf>,
        get_env: impl Fn(&str) -> Option<OsString> + Send + Sync + 'static,
    ) -> Self {
        self.discovery = DiscoverySources {
            magpie_config_dir,
            get_env: Box::new(get_env),
            ..DiscoverySources::default()
        };
        self
    }

    pub(super) async fn handle_readonly_transport_rpc(
        self: &Arc<Self>,
        request_id: String,
        command: DiscoveryCommand,
    ) -> RpcResponse {
        let permit = match self.reserve_discovery(&command) {
            Ok(permit) => permit,
            Err(error) => return RpcResponse::err(request_id, error),
        };
        let state = Arc::clone(self);
        let result = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            state.execute_discovery(command)
        })
        .await
        .unwrap_or_else(|_| {
            Err(discovery_error(
                ErrorCode::InternalError,
                "只读探测任务异常退出",
            ))
        });
        match result {
            Ok(data) => RpcResponse::ok(request_id, data),
            Err(error) => RpcResponse::err(request_id, error),
        }
    }

    pub(super) fn dispatch_readonly_discovery(
        &self,
        command: DiscoveryCommand,
    ) -> Result<RpcResultData, ActionableError> {
        let _permit = self.reserve_discovery(&command)?;
        self.execute_discovery(command)
    }

    /// 启动装配时同步目录，不依赖客户端诊断能力位。
    pub fn refresh_model_catalog(&self) {
        self.sync_gateway_catalog(false);
    }

    fn sync_gateway_catalog(
        &self,
        notify: bool,
    ) -> (
        soxu_magpie::EnvironmentDiscovery,
        Option<soxu_magpie::GatewayProbeTarget>,
        Option<u64>,
    ) {
        let generation = self
            .discovery
            .next_catalog_generation
            .fetch_add(1, Ordering::Relaxed);
        let (discovery, gateway) = self.discovery.environment_sources();
        let probe = if discovery.mode == soxu_magpie::EnvironmentMode::MagpieManaged {
            gateway.map(soxu_magpie::probe_models).unwrap_or_default()
        } else {
            soxu_magpie::ModelProbe::default()
        };
        self.apply_gateway_catalog(generation, probe.models, notify);
        (discovery, gateway, probe.latency_ms)
    }

    fn apply_gateway_catalog(
        &self,
        generation: u64,
        models: Option<Vec<soxu_core::ModelDescriptor>>,
        notify: bool,
    ) {
        let Ok(mut applied) = self.discovery.applied_catalog_generation.lock() else {
            return;
        };
        if generation <= *applied {
            return;
        }
        // 目录更新、完整快照构造与事件序号分配共用同一串行发布边界；
        // 事务闭包与事件顺序锁内永不反向获取 Worktree 生命周期锁。
        let Ok(mut snapshot) = self.lock_snapshot() else {
            return;
        };
        let routes = verified_gateway_routes(models.as_deref().unwrap_or_default());
        let changed = snapshot.orchestrator.sync_gateway_catalog(models, &routes);
        *applied = generation;
        if changed && notify && self.publish_snapshot_serialized(snapshot).is_err() {
            tracing::warn!("无法发布最新模型目录快照");
        }
    }

    fn execute_discovery(
        &self,
        command: DiscoveryCommand,
    ) -> Result<RpcResultData, ActionableError> {
        match command {
            DiscoveryCommand::Environment => {
                let (discovery, gateway, latency) = self.sync_gateway_catalog(true);
                Ok(RpcResultData::EnvironmentDiagnostics(
                    self.discovery.environment(discovery, gateway, latency),
                ))
            }
            DiscoveryCommand::History(request) => {
                let trusted = self.trusted_history_project_names();
                self.discovery
                    .history(request, &trusted)
                    .map(RpcResultData::NativeHistoryListed)
            }
        }
    }

    /// 只读取已登记工作区/项目作为历史项目名候选；不可信路径不能借历史探测回显。
    fn trusted_history_project_names(&self) -> Vec<(PathBuf, String)> {
        let Ok(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let mut trusted = Vec::new();
        for workspace in &snapshot.workspaces {
            if !workspace.display_path.starts_with('~') {
                trusted.push((
                    PathBuf::from(&workspace.display_path),
                    workspace
                        .label
                        .as_deref()
                        .unwrap_or(&workspace.project_name)
                        .to_owned(),
                ));
            }
        }
        for project in &snapshot.projects {
            trusted.push((PathBuf::from(&project.root_path), project.name.clone()));
        }
        trusted
    }

    fn reserve_discovery(
        &self,
        command: &DiscoveryCommand,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, ActionableError> {
        let feature = match command {
            DiscoveryCommand::Environment => DaemonFeature::EnvironmentDiagnostics,
            DiscoveryCommand::History(_) => DaemonFeature::NativeHistoryListing,
        };
        self.feature_gate.require(feature).map_err(|mut error| {
            // 能力开关允许保留未知宿主令牌，但诊断 RPC 不回显这些字符串。
            error.diagnostic_detail = None;
            error
        })?;
        Arc::clone(&self.discovery.workers)
            .try_acquire_owned()
            .map_err(|_| discovery_error(ErrorCode::Conflict, "并发只读探测已达上限"))
    }
}

pub(super) enum DiscoveryCommand {
    Environment,
    History(ListNativeHistoryRequest),
}

impl DiscoverySources {
    pub(super) fn worktree_context_source(
        &self,
    ) -> (soxu_magpie::EnvironmentMode, Option<PathBuf>) {
        let mode = self.environment_sources().0.mode;
        let directory = self
            .magpie_config_dir
            .clone()
            .or_else(|| soxu_magpie::magpie_config_dir_with(&self.get_env));
        (mode, directory)
    }

    fn environment_sources(
        &self,
    ) -> (
        soxu_magpie::EnvironmentDiscovery,
        Option<soxu_magpie::GatewayProbeTarget>,
    ) {
        let (discovery, configured_gateway) = soxu_magpie::discover_environment_with_gateway(
            self.magpie_config_dir.as_deref(),
            &self.get_env,
        );
        let gateway = (self.get_env)("MAGPIE_ADDR")
            .as_deref()
            .and_then(std::ffi::OsStr::to_str)
            .and_then(soxu_magpie::parse_loopback_gateway_addr)
            .or(configured_gateway);
        (discovery, gateway)
    }

    fn environment(
        &self,
        discovery: soxu_magpie::EnvironmentDiscovery,
        gateway: Option<soxu_magpie::GatewayProbeTarget>,
        model_probe_latency: Option<u64>,
    ) -> EnvironmentDiagnostics {
        let mode = match discovery.mode {
            soxu_magpie::EnvironmentMode::MagpieManaged => EnvironmentMode::MagpieManaged,
            soxu_magpie::EnvironmentMode::StandaloneNative => EnvironmentMode::StandaloneNative,
        };
        let gateway_latency_ms = if mode == EnvironmentMode::MagpieManaged {
            model_probe_latency
        } else {
            gateway.and_then(|target| {
                let start = Instant::now();
                for (index, address) in std::iter::once(target.primary)
                    .chain(target.fallback)
                    .enumerate()
                {
                    let remaining = GATEWAY_TIMEOUT.saturating_sub(start.elapsed());
                    if remaining.is_zero() {
                        break;
                    }
                    // 双栈通配为 IPv4 回退保留一半预算，总连接时间仍不超过 250ms。
                    let timeout = if index == 0 && target.fallback.is_some() {
                        remaining / 2
                    } else {
                        remaining
                    };
                    if TcpStream::connect_timeout(&address, timeout).is_ok() {
                        return u64::try_from(start.elapsed().as_millis()).ok();
                    }
                }
                None
            })
        };
        let path = (self.get_env)("PATH");
        let mcp = discovery.magpie.mcp_config;
        let skills = discovery.magpie.skill_config;
        let presence = discovery.environment;
        let native_clis = NativeCliKind::ALL
            .into_iter()
            .map(|kind| {
                let binary = kind.binary_name();
                let cli = discovery
                    .native_clis
                    .iter()
                    .find(|cli| cli.agent.command() == binary);
                let driver = discover_driver(kind, &self.get_env);
                let executable_status = match &driver {
                    Ok(_) => ProbeStatus::Available,
                    Err(soxu_drivers::DriverError::BinaryNotFound) if path.is_none() => {
                        ProbeStatus::NotChecked
                    }
                    Err(soxu_drivers::DriverError::BinaryNotFound) => ProbeStatus::Missing,
                    Err(_) => ProbeStatus::Invalid,
                };
                let version = driver
                    .ok()
                    .and_then(|driver| probe_version(&driver, path.as_deref()));
                let capabilities = kind.capabilities();
                NativeCliDiagnostics {
                    agent_id: binary.to_owned(),
                    display_name: display_name(kind).to_owned(),
                    binary_name: binary.to_owned(),
                    installed: executable_status == ProbeStatus::Available,
                    version,
                    executable_status,
                    config_status: cli
                        .map_or(ProbeStatus::NotChecked, |cli| status(cli.config_dir)),
                    supports_thinking: kind.supports_thinking(),
                    supports_live_steer: capabilities.steer == ControlSupport::Native,
                    supports_history_listing: capabilities.discover_history,
                }
            })
            .collect();
        EnvironmentDiagnostics {
            mode,
            gateway_marker: status(discovery.magpie.gateway_marker),
            gateway_checked: gateway.is_some(),
            gateway_reachable: gateway_latency_ms.is_some(),
            gateway_latency_ms,
            mcp: McpDiagnostics {
                default_mode: mcp.default_mode.map(|mode| match mode {
                    soxu_magpie::McpRouteMode::Shared => McpRouteMode::Shared,
                    soxu_magpie::McpRouteMode::Direct => McpRouteMode::Direct,
                }),
                setting_status: status(mcp.setting),
                services_status: status(mcp.entries),
                shared: mcp.via_router,
                direct: mcp.direct,
                unknown: mcp.unknown,
            },
            skills: SkillDiagnostics {
                default_mode: skills.default_mode.map(|mode| match mode {
                    soxu_magpie::SkillRouteMode::Routed => SkillRouteMode::Routed,
                    soxu_magpie::SkillRouteMode::Direct => SkillRouteMode::Direct,
                }),
                setting_status: status(skills.setting),
                entries_status: status(skills.entries),
                routed: skills.via_router,
                direct: skills.direct,
                unknown: skills.unknown,
            },
            native_clis,
            environment: EnvironmentPresence {
                path: presence.path,
                home: presence.home,
                userprofile: presence.userprofile,
                xdg_config_home: presence.xdg_config_home,
                claude_config_dir: presence.claude_config_dir,
                codex_home: presence.codex_home,
                pi_coding_agent_dir: presence.pi_coding_agent_dir,
                opencode_config_dir: presence.opencode_config_dir,
                copilot_home: presence.copilot_home,
                qwen_home: presence.qwen_home,
                magpie_addr: presence.magpie_addr,
            },
        }
    }

    fn history(
        &self,
        request: ListNativeHistoryRequest,
        trusted: &[(PathBuf, String)],
    ) -> Result<NativeHistoryListed, ActionableError> {
        let agent = request.agent_id.as_deref();
        if let Some(agent) = agent {
            let kind = NativeCliKind::ALL
                .into_iter()
                .find(|kind| kind.binary_name() == agent)
                .ok_or_else(|| discovery_error(ErrorCode::ValidationFailed, "原生代理标识无效"))?;
            if !kind.capabilities().discover_history {
                return Err(discovery_error(
                    ErrorCode::Unsupported,
                    "该代理的历史格式尚未接入",
                ));
            }
        }
        let query = request.query.as_deref().unwrap_or_default();
        if query.len() > MAX_QUERY_BYTES {
            return Err(discovery_error(
                ErrorCode::ValidationFailed,
                "历史搜索词超出长度限制",
            ));
        }
        let query = query.trim().to_lowercase();
        let limit = request
            .limit
            .unwrap_or(DEFAULT_HISTORY_LIMIT)
            .clamp(1, MAX_HISTORY_LIMIT) as usize;
        let mut result = NativeHistoryListed::default();
        let mut scanned_agents: Vec<&'static str> = Vec::new();
        let mut fresh_handles: Vec<HistoryEntryHandle> = Vec::new();
        for kind in NativeCliKind::ALL {
            if !kind.capabilities().discover_history
                || agent.is_some_and(|agent| agent != kind.binary_name())
            {
                continue;
            }
            let root = match self.history_root(kind) {
                Ok(Some(root)) => root,
                Ok(None) => {
                    scanned_agents.push(kind.binary_name());
                    continue;
                }
                Err(error) => {
                    if agent.is_some() {
                        return Err(error);
                    }
                    // 全量列举时单个代理的配置或历史根不可用不得拖垮其他代理；
                    // 不登记为已扫描代理，保留其既有句柄缓存，避免误清空无关状态。
                    result.skipped += 1;
                    tracing::debug!(
                        agent = kind.binary_name(),
                        "原生历史根目录不可用，跳过该代理"
                    );
                    continue;
                }
            };
            let listing = match discover_history(kind, &root) {
                Ok(listing) => listing,
                Err(error) => {
                    if agent.is_some() {
                        return Err(discovery_error(
                            ErrorCode::InternalError,
                            "读取原生历史目录失败",
                        ));
                    }
                    // 与安全边界一致：拒绝符号链接/junction 根目录等错误只在全量扫描中
                    // 隔离到当前代理，绝不向其他代理扩散，也不放宽扫描层校验。
                    result.skipped += 1;
                    tracing::debug!(
                        agent = kind.binary_name(),
                        error_kind = ?error.kind(),
                        "原生历史目录扫描失败，跳过该代理"
                    );
                    continue;
                }
            };
            scanned_agents.push(kind.binary_name());
            result.skipped += listing.skipped;
            result.limited |= listing.limited;
            for entry in listing.entries {
                let Some(handle) = history_handle_for(&entry) else {
                    result.skipped += 1;
                    continue;
                };
                let entry_id = handle.entry_id.clone();
                let summary = history_summary(entry, &self.get_env, trusted, &entry_id);
                let mut handle = handle;
                handle.title = summary.title.clone();
                fresh_handles.push(handle);
                if query.is_empty()
                    || summary.title.to_lowercase().contains(&query)
                    || summary.entry_id.to_lowercase().contains(&query)
                    || summary
                        .project_label
                        .as_ref()
                        .is_some_and(|label| label.to_lowercase().contains(&query))
                {
                    result.entries.push(summary);
                }
            }
        }
        self.store_scanned_handles(&scanned_agents, fresh_handles)?;
        result.entries.sort_unstable_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.agent_id.cmp(&b.agent_id))
                .then_with(|| a.entry_id.cmp(&b.entry_id))
        });
        result.limited |= result.entries.len() > limit;
        result.entries.truncate(limit);
        Ok(result)
    }

    /// 按不透明句柄解析内部历史绑定；进程中未命中时重新扫描 trusted 历史根补齐。
    pub(super) fn native_handle(&self, entry_id: &str) -> Option<HistoryEntryHandle> {
        if let Ok(handles) = self.native_handles.lock()
            && let Some(cached) = handles.get(entry_id)
        {
            return Some(cached.handle.clone());
        }
        self.rescan_native_handles();
        self.native_handles
            .lock()
            .ok()?
            .get(entry_id)
            .map(|cached| cached.handle.clone())
    }

    fn rescan_native_handles(&self) {
        let mut discovered = Vec::new();
        let mut scanned_agents: Vec<&'static str> = Vec::new();
        for kind in NativeCliKind::ALL {
            if !kind.capabilities().discover_history {
                continue;
            }
            let Ok(Some(root)) = self.history_root(kind) else {
                continue;
            };
            let Ok(listing) = discover_history(kind, &root) else {
                continue;
            };
            // 仅成功扫描的代理才参与句柄代次清理，失败代理的既有缓存原样保留。
            scanned_agents.push(kind.binary_name());
            discovered.extend(listing.entries.iter().filter_map(history_handle_for));
        }
        let _ = self.store_scanned_handles(&scanned_agents, discovered);
    }

    /// 以单次扫描代次原子替换已扫描驱动的句柄：消失条目被清理，其他驱动条目保留，
    /// 超出硬上限时按最旧代次驱逐。
    fn store_scanned_handles(
        &self,
        scanned_agents: &[&str],
        fresh: Vec<HistoryEntryHandle>,
    ) -> Result<(), ActionableError> {
        let generation = self.next_handle_generation.fetch_add(1, Ordering::Relaxed);
        let fresh_ids: HashSet<String> =
            fresh.iter().map(|handle| handle.entry_id.clone()).collect();
        let mut handles = self
            .native_handles
            .lock()
            .map_err(|_| discovery_error(ErrorCode::InternalError, "历史句柄表不可用"))?;
        handles.retain(|entry_id, cached| {
            !scanned_agents.contains(&cached.handle.agent_id.as_str())
                || fresh_ids.contains(entry_id)
        });
        for handle in fresh {
            handles.insert(
                handle.entry_id.clone(),
                CachedNativeHandle { handle, generation },
            );
        }
        enforce_native_handle_bound(&mut handles);
        Ok(())
    }

    fn history_root(&self, kind: NativeCliKind) -> Result<Option<PathBuf>, ActionableError> {
        let (variable, config, suffix) = match kind {
            NativeCliKind::ClaudeCode => ("CLAUDE_CONFIG_DIR", ".claude", "projects"),
            NativeCliKind::Codex => ("CODEX_HOME", ".codex", "sessions"),
            NativeCliKind::Pi => ("PI_CODING_AGENT_DIR", ".pi/agent", "sessions"),
            NativeCliKind::Copilot => ("COPILOT_HOME", ".copilot", "session-state"),
            NativeCliKind::QwenCode => ("QWEN_HOME", ".qwen", "tmp"),
            NativeCliKind::OpenCode | NativeCliKind::Antigravity => return Ok(None),
        };
        let env_path = |name| {
            (self.get_env)(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let home = || {
            if cfg!(windows) {
                env_path("USERPROFILE").or_else(|| env_path("HOME"))
            } else {
                env_path("HOME")
            }
        };
        let Some(config) = env_path(variable).or_else(|| home().map(|home| home.join(config)))
        else {
            return Ok(None);
        };
        if !config.is_absolute() {
            return Err(discovery_error(
                ErrorCode::ValidationFailed,
                "原生配置目录必须为绝对路径",
            ));
        }
        Ok(Some(config.join(suffix)))
    }
}

fn display_name(kind: NativeCliKind) -> &'static str {
    match kind {
        NativeCliKind::ClaudeCode => "Claude Code",
        NativeCliKind::Codex => "Codex",
        NativeCliKind::Pi => "Pi",
        NativeCliKind::OpenCode => "OpenCode",
        NativeCliKind::Antigravity => "Antigravity",
        NativeCliKind::Copilot => "Copilot",
        NativeCliKind::QwenCode => "Qwen Code",
    }
}

fn status(status: soxu_magpie::ProbeStatus) -> ProbeStatus {
    match status {
        soxu_magpie::ProbeStatus::Available => ProbeStatus::Available,
        soxu_magpie::ProbeStatus::Missing => ProbeStatus::Missing,
        soxu_magpie::ProbeStatus::Unreadable => ProbeStatus::Unreadable,
        soxu_magpie::ProbeStatus::Invalid => ProbeStatus::Invalid,
        soxu_magpie::ProbeStatus::NotChecked => ProbeStatus::NotChecked,
    }
}

const PERSONAL_DIRECTORIES: &[&str] = &[
    "desktop",
    "documents",
    "downloads",
    "pictures",
    "music",
    "videos",
    "appdata",
    "application data",
    "contacts",
    "favorites",
    "links",
    "onedrive",
    "saved games",
    "searches",
    "templates",
    "3d objects",
    "my documents",
];

fn same_project_path(left: &Path, right: &Path) -> bool {
    left == right
        || matches!(
            (left.canonicalize(), right.canonicalize()),
            (Ok(left), Ok(right)) if left == right
        )
}

fn unregistered_project_is_private(cwd: &Path, homes: &[PathBuf]) -> bool {
    for home in homes {
        if same_project_path(cwd, home) {
            return true;
        }
        if let Ok(relative) = cwd.strip_prefix(home) {
            for component in relative.components() {
                let Some(part) = component.as_os_str().to_str() else {
                    return true;
                };
                let lower = part.to_lowercase();
                if lower.starts_with('.')
                    || PERSONAL_DIRECTORIES
                        .iter()
                        .any(|directory| *directory == lower)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn enforce_native_handle_bound(handles: &mut HashMap<String, CachedNativeHandle>) {
    while handles.len() > MAX_NATIVE_HANDLES {
        let Some(victim) = handles
            .iter()
            .min_by(|left, right| {
                left.1
                    .generation
                    .cmp(&right.1.generation)
                    .then_with(|| left.0.cmp(right.0))
            })
            .map(|(entry_id, _)| entry_id.clone())
        else {
            break;
        };
        handles.remove(&victim);
    }
}

fn history_handle_for(entry: &HistoryEntry) -> Option<HistoryEntryHandle> {
    let selector = if entry.kind == NativeCliKind::Pi {
        entry.source.to_str()?.to_owned()
    } else {
        entry.id.clone()
    };
    let fingerprint = capture_source_fingerprint(&entry.source)?;
    let entry_id = history_handle_id(entry.kind.binary_name(), &selector, &fingerprint);
    Some(HistoryEntryHandle {
        entry_id,
        agent_id: entry.kind.binary_name().to_owned(),
        native_id: entry.id.clone(),
        selector,
        directory: verified_history_directory(entry.cwd.as_deref()),
        source: entry.source.clone(),
        title: String::new(),
        can_fork: entry.kind.capabilities().fork,
        fingerprint,
    })
}

fn history_summary(
    entry: HistoryEntry,
    get_env: &ReadEnvironment,
    trusted: &[(PathBuf, String)],
    entry_id: &str,
) -> NativeHistoryEntry {
    let mut private_names = Vec::new();
    let mut homes = Vec::new();
    for variable in ["USERNAME", "USER", "LOGNAME", "HOME", "USERPROFILE"] {
        if let Some(value) = get_env(variable) {
            let path = PathBuf::from(value);
            if matches!(variable, "HOME" | "USERPROFILE") && path.is_absolute() {
                homes.push(path.clone());
            }
            if let Some(name) = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|s| !s.is_empty())
            {
                private_names.push(name.to_lowercase());
            }
        }
    }
    if let Some(cwd) = &entry.cwd {
        let mut parts = cwd
            .components()
            .filter_map(|part| part.as_os_str().to_str());
        while let Some(part) = parts.next() {
            if part.eq_ignore_ascii_case("users") || part.eq_ignore_ascii_case("home") {
                if let Some(name) = parts.next() {
                    private_names.push(name.to_lowercase());
                }
                break;
            }
        }
    }
    let project_label = entry.cwd.as_ref().map(|cwd| {
        trusted
            .iter()
            .find(|(registered, _)| same_project_path(cwd, registered))
            .map(|(_, name)| name.as_str())
            .filter(|name| safe_project_name(name, &private_names))
            .or_else(|| {
                (!unregistered_project_is_private(cwd, &homes))
                    .then(|| cwd.file_name().and_then(|name| name.to_str()))
                    .flatten()
                    .filter(|name| safe_project_name(name, &private_names))
            })
            .unwrap_or("本地工作区")
            .to_owned()
    });
    let title = entry
        .first_user_text
        .as_deref()
        .filter(|_| !entry.first_user_uncertain)
        .filter(|text| safe_history_text(text, &private_names))
        .map(|text| {
            text.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(80)
                .collect::<String>()
        })
        .unwrap_or_else(|| format!("{} 会话", display_name(entry.kind)));
    let updated_at = entry
        .modified
        .and_then(|time| {
            let elapsed = time.duration_since(UNIX_EPOCH).ok()?;
            DateTime::from_timestamp(
                i64::try_from(elapsed.as_secs()).ok()?,
                elapsed.subsec_nanos(),
            )
        })
        .or_else(|| {
            DateTime::parse_from_rfc3339(entry.started_at.as_deref()?)
                .ok()
                .map(|time| time.with_timezone(&Utc))
        });
    NativeHistoryEntry {
        title,
        entry_id: entry_id.to_owned(),
        agent_id: entry.kind.binary_name().to_owned(),
        project_label,
        updated_at,
        read_only: true,
    }
}

/// 将已探测到的协同模型归属与驱动适配器已核验的网关参数透传能力配对。
/// 只有 `note == "协同路由"` 且无原生直连归属的模型才参与配对；
/// 未具备网关透传能力的驱动不会获得任何协同模型。
fn verified_gateway_routes(
    models: &[soxu_core::ModelDescriptor],
) -> Vec<soxu_core::VerifiedGatewayRoute> {
    let profiles = soxu_core::default_agent_catalog();
    let capable = profiles
        .iter()
        .map(|profile| profile.agent_id.as_str())
        .filter(|agent_id| {
            NativeCliKind::ALL.into_iter().any(|kind| {
                kind.binary_name() == *agent_id && kind.capabilities().gateway_model_routing
            })
        });
    let mut routes = Vec::new();
    for agent_id in capable {
        let owned = profiles
            .iter()
            .find(|profile| profile.agent_id == agent_id)
            .map(|profile| profile.supported_models.as_slice())
            .unwrap_or_default();
        for model in models.iter().filter(|model| {
            model.native_direct_only_agent.is_none()
                && model.note == "协同路由"
                && soxu_drivers::valid_model_id(&model.model_id)
        }) {
            // 目录已声明归属时严格按声明分配；新探测到的 Magpie 路由组仅授予
            // 具备网关参数透传能力的驱动，未知供应商的模型不凭种类放行。
            let declared = profiles
                .iter()
                .any(|profile| profile.supported_models.contains(&model.model_id));
            let owned_by_driver = if declared {
                owned.contains(&model.model_id)
            } else {
                model.model_id.starts_with("group/") || model.model_id.starts_with("auto/")
            };
            if owned_by_driver {
                routes.push(soxu_core::VerifiedGatewayRoute::new(
                    agent_id,
                    model.model_id.clone(),
                ));
            }
        }
    }
    routes
}

fn discovery_error(code: ErrorCode, summary: &str) -> ActionableError {
    ActionableError::new(
        code,
        summary,
        "无法返回本次只读探测结果",
        "请检查宿主配置或请求参数后重试",
    )
}

#[cfg(test)]
mod catalog_tests {
    use super::*;
    use soxu_protocol::DaemonEvent;

    #[test]
    fn older_catalog_completion_cannot_replace_newer_snapshot() {
        let state = Arc::new(
            DaemonState::open_with_environment(
                None,
                "http://localhost",
                false,
                soxu_magpie::EnvironmentMode::StandaloneNative,
            )
            .expect("隔离状态"),
        );
        let (started, ready) = std::sync::mpsc::channel();
        let (complete, delayed) = std::sync::mpsc::channel();
        let old_state = Arc::clone(&state);
        let older = std::thread::spawn(move || {
            started.send(()).expect("开始旧探测");
            delayed.recv().expect("释放旧探测");
            old_state.apply_gateway_catalog(1, None, true);
        });
        ready.recv().expect("旧探测开始");
        let mut rx = state.subscribe_events();
        let mut model = soxu_core::default_model_catalog().remove(0);
        model.model_id = "group/new-generation".into();
        state.apply_gateway_catalog(2, Some(vec![model.clone()]), true);
        complete.send(()).expect("结束旧探测");
        older.join().expect("回收探测线程");
        assert!(state.snapshot().expect("快照").models.contains(&model));
        assert!(
            matches!(rx.try_recv().expect("新代目录事件").payload, DaemonEvent::SnapshotSynced(snapshot) if snapshot.models.contains(&model))
        );
        assert!(rx.try_recv().is_err(), "不得广播被丢弃的旧目录");
    }

    #[test]
    fn verified_gateway_routes_require_capability_and_model_ownership() {
        let owned = soxu_core::default_model_catalog()
            .into_iter()
            .find(|model| model.model_id == "group/claude-opus-5.5")
            .expect("声明归属模型");
        let mut fresh = owned.clone();
        fresh.model_id = "group/new-route".into();
        let mut vendor = owned.clone();
        vendor.model_id = "vendor/private-route".into();
        let routes = verified_gateway_routes(&[owned, fresh, vendor]);
        let agents = |model_id: &str| {
            routes
                .iter()
                .filter(|route| route.model_id == model_id)
                .map(|route| route.agent_id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(agents("group/claude-opus-5.5"), ["claude"]);
        assert_eq!(agents("group/new-route"), ["codex", "claude", "pi"]);
        assert!(agents("vendor/private-route").is_empty());
    }

    #[test]
    fn concurrent_catalog_refresh_session_and_registry_transactions_share_publish_boundary() {
        use crate::scripts::FeatureGate;
        use soxu_protocol::{
            DaemonFeature, PermissionLevel, RpcResultData, SessionSummary, SessionTarget,
            TurnLifecycleState, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
        };
        use std::sync::{Barrier, mpsc};
        use std::time::Duration;

        let state = Arc::new(
            DaemonState::open_with_environment(
                None,
                "http://localhost",
                false,
                soxu_magpie::EnvironmentMode::StandaloneNative,
            )
            .expect("隔离状态")
            .with_feature_gate(FeatureGate::from_features([
                DaemonFeature::WorkspaceRegistry,
            ]))
            .expect("能力门控"),
        );
        let local = WorkspaceSummary {
            workspace_id: "local:concurrent-publish".into(),
            project_id: "local-project".into(),
            project_name: "并发注册夹具".into(),
            display_path: "fixture".into(),
            branch: String::new(),
            isolation: WorkspaceIsolation::Local,
            agent_id: "codex".into(),
            model_id: String::new(),
            bucket: WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: chrono::Utc::now(),
        };
        state
            .store
            .upsert_workspace(&local)
            .expect("登记夹具工作区");
        let mut rx = state.subscribe_events();
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        state.install_snapshot_publish_barrier(Arc::clone(&entered), Arc::clone(&release));
        let mut route = soxu_core::default_model_catalog().remove(0);
        route.model_id = "group/concurrent-route".into();
        let refresh_state = Arc::clone(&state);
        let refresh_route = route.clone();
        let refresh = std::thread::spawn(move || {
            refresh_state.apply_gateway_catalog(3, Some(vec![refresh_route]), true);
        });
        entered.wait();
        // 刷新线程此刻已持有完整发布边界但尚未读取 SQLite；此后的会话写入和注册
        // 事务都必须在同一序号序列内与快照串行，不得留下较高序号的陈旧快照。
        let session_id = "sess_concurrent_private".to_owned();
        let (session_done, session_status) = mpsc::channel();
        let session_state = Arc::clone(&state);
        let session = SessionSummary {
            session_id: session_id.clone(),
            target: SessionTarget::QuickChat {
                chat_id: "quick-concurrent".into(),
            },
            title: "并发会话".into(),
            agent_id: "codex".into(),
            model_id: route.model_id.clone(),
            thinking: None,
            permission: PermissionLevel::ReadOnly,
            lifecycle: TurnLifecycleState::Idle,
            bucket: WorkspaceBucket::Done,
            archived: false,
            native_session_id: Some("11223344-1234-4234-8234-aabbccddeeff".into()),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };
        let writer = std::thread::spawn(move || {
            let result = session_state.upsert_session(session);
            let _ = session_done.send(result.is_ok());
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while state
            .store
            .get_session(&session_id)
            .ok()
            .flatten()
            .is_none()
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            state
                .store
                .get_session(&session_id)
                .ok()
                .flatten()
                .is_some(),
            "会话写入应先完成落库，再在事件边界等待"
        );
        assert!(
            session_status.try_recv().is_err(),
            "刷新持边界期间会话事件不得抢跑"
        );
        let (forget_done, forget_result) = mpsc::channel();
        let forget_state = Arc::clone(&state);
        let local_id = local.workspace_id.clone();
        let forgetter = std::thread::spawn(move || {
            let result = forget_state.forget_workspace(&local_id);
            let _ = forget_done.send(result);
        });
        release.wait();
        refresh.join().expect("回收目录刷新线程");
        session_status
            .recv_timeout(Duration::from_secs(5))
            .expect("会话更新必须完成")
            .then_some(())
            .expect("会话更新成功");
        writer.join().expect("回收会话线程");
        let forgotten = forget_result
            .recv_timeout(Duration::from_secs(5))
            .expect("注册事务必须在五秒内完成")
            .expect("移除夹具工作区");
        assert!(matches!(forgotten, RpcResultData::Ack));
        forgetter.join().expect("回收注册事务线程");
        state.clear_snapshot_publish_barrier();

        let mut envelopes = Vec::new();
        while let Ok(envelope) = rx.try_recv() {
            envelopes.push(envelope);
        }
        assert!(
            envelopes.len() >= 3,
            "刷新快照、会话更新、注册快照均须落序：{}",
            envelopes.len()
        );
        assert!(
            envelopes.windows(2).all(|pair| pair[0].seq < pair[1].seq),
            "事件序号必须严格递增"
        );
        let mut snapshot_count = 0;
        for envelope in &envelopes {
            if let DaemonEvent::SnapshotSynced(snapshot) = &envelope.payload {
                snapshot_count += 1;
                assert!(
                    snapshot.models.contains(&route),
                    "任何高序号快照都不得倒流到旧目录"
                );
                assert!(
                    snapshot
                        .sessions
                        .iter()
                        .any(|item| item.session_id == session_id),
                    "高序号快照不得丢失已写入的会话"
                );
                assert!(
                    snapshot
                        .sessions
                        .iter()
                        .all(|item| item.native_session_id.is_none()),
                    "实时快照不得泄漏原生会话 ID"
                );
            }
        }
        assert!(snapshot_count >= 2, "刷新与注册快照均须落序");
        assert!(
            envelopes.iter().any(|envelope| matches!(
                &envelope.payload,
                DaemonEvent::SessionUpdated(session) if session.session_id == session_id
            )),
            "目标会话更新事件不得丢失"
        );
        // 会话更新与注册事务可以按任一顺序获得发布边界，最后一条事件不一定是快照。
        let last_snapshot = envelopes
            .iter()
            .rev()
            .find_map(|envelope| match &envelope.payload {
                DaemonEvent::SnapshotSynced(snapshot) => Some(snapshot),
                _ => None,
            })
            .expect("最终高序号快照");
        assert!(
            !last_snapshot
                .workspaces
                .iter()
                .any(|item| item.workspace_id == local.workspace_id),
            "最终高序号快照必须包含已提交的注册移除"
        );
        let final_snapshot = state.snapshot().expect("最终快照");
        assert!(final_snapshot.models.contains(&route));
        assert!(
            final_snapshot
                .sessions
                .iter()
                .any(|item| item.session_id == session_id)
        );
        assert!(
            !final_snapshot
                .workspaces
                .iter()
                .any(|item| item.workspace_id == local.workspace_id)
        );
    }
}

#[cfg(test)]
mod history_summary_tests {
    use super::*;
    use std::time::SystemTime;

    fn entry(cwd: Option<PathBuf>, text: Option<&str>, uncertain: bool) -> HistoryEntry {
        HistoryEntry {
            kind: NativeCliKind::Codex,
            id: "fixture".to_owned(),
            cwd,
            started_at: None,
            first_user_text: text.map(str::to_owned),
            first_user_uncertain: uncertain,
            modified: Some(SystemTime::UNIX_EPOCH),
            source: PathBuf::from("fixture/session.jsonl"),
        }
    }

    fn environment(home: &Path) -> impl Fn(&str) -> Option<OsString> + 'static {
        let home = home.as_os_str().to_os_string();
        move |name| match name {
            "HOME" | "USERPROFILE" => Some(home.clone()),
            _ => None,
        }
    }

    #[test]
    fn registered_project_name_takes_priority_and_unregistered_personal_paths_stay_generic() {
        let home = std::env::temp_dir()
            .join("soxu-fixture-root")
            .join("alice-private");
        let repository = home.join("repo-demo");
        let trusted = vec![(repository.clone(), "可信项目".to_owned())];
        let environment = environment(&home);

        let registered = history_summary(
            entry(Some(repository.clone()), None, false),
            &environment,
            &trusted,
            "nh_fixture",
        );
        assert_eq!(registered.project_label.as_deref(), Some("可信项目"));

        for cwd in [
            home.clone(),
            home.join("Desktop").join("repo-demo"),
            home.join("Documents").join("repo-demo"),
            home.join(".config").join("repo-demo"),
        ] {
            let summary = history_summary(
                entry(Some(cwd.clone()), None, false),
                &environment,
                &trusted,
                "nh_fixture",
            );
            assert_eq!(
                summary.project_label.as_deref(),
                Some("本地工作区"),
                "未登记个人路径必须回退通用标签：{}",
                cwd.display()
            );
        }
    }

    #[test]
    fn uncertain_first_message_falls_back_even_when_a_safe_text_candidate_exists() {
        let home = std::env::temp_dir()
            .join("soxu-fixture-root")
            .join("alice-private");
        let environment = environment(&home);
        let summary = history_summary(
            entry(Some(home.join("repo-demo")), Some("运行构建"), true),
            &environment,
            &[],
            "nh_fixture",
        );
        assert_eq!(summary.title, "Codex 会话");
        assert_eq!(summary.project_label.as_deref(), Some("repo-demo"));
    }
}

#[cfg(test)]
mod native_handle_cache_tests {
    use super::*;
    use std::fs;

    fn cached_handle(
        entry_id: &str,
        agent_id: &str,
        source: &Path,
        fingerprint: &super::super::native_history::SourceFingerprint,
    ) -> HistoryEntryHandle {
        HistoryEntryHandle {
            entry_id: entry_id.to_owned(),
            agent_id: agent_id.to_owned(),
            native_id: entry_id.to_owned(),
            selector: entry_id.to_owned(),
            directory: None,
            source: source.to_path_buf(),
            title: String::new(),
            can_fork: true,
            fingerprint: fingerprint.clone(),
        }
    }

    #[test]
    fn evicted_history_handle_rehydrates_only_matching_source_fingerprint() {
        let fixture = tempfile::tempdir().expect("隔离历史目录");
        let home = fixture.path().to_path_buf();
        let sessions = home.join("sessions");
        fs::create_dir(&sessions).expect("历史目录");
        let source = sessions.join("rollout-a0000000000000000000000000000001.jsonl");
        let write_history = |title: &str| {
            fs::write(&source, format!("{}\n{}\n",
            serde_json::json!({"type":"session_meta", "payload":{"id":"a0000000000000000000000000000001", "cwd":fixture.path(), "timestamp":"2026-12-30T08:00:00Z"}}),
            serde_json::json!({"type":"event_msg", "payload":{"type":"user_message", "message":title}}),
        )).expect("写入历史")
        };
        write_history("first");
        let sources = DiscoverySources {
            get_env: Box::new(move |name| {
                (name == "CODEX_HOME").then(|| home.clone().into_os_string())
            }),
            ..DiscoverySources::default()
        };
        sources.rescan_native_handles();
        let old = sources
            .native_handles
            .lock()
            .expect("句柄表")
            .values()
            .next()
            .expect("原历史")
            .handle
            .clone();
        let evict = || {
            sources
                .store_scanned_handles(
                    &["pi"],
                    (0..MAX_NATIVE_HANDLES)
                        .map(|i| {
                            cached_handle(
                                &format!("nh_fixture_{i}"),
                                "pi",
                                &source,
                                &old.fingerprint,
                            )
                        })
                        .collect(),
                )
                .expect("容量淘汰");
            assert!(
                !sources
                    .native_handles
                    .lock()
                    .expect("句柄表")
                    .contains_key(&old.entry_id)
            );
        };
        evict();
        assert_eq!(
            sources
                .native_handle(&old.entry_id)
                .expect("未变源可重新解析")
                .entry_id,
            old.entry_id
        );
        evict();
        write_history("other");
        assert!(
            sources.native_handle(&old.entry_id).is_none(),
            "改写后不能重新解析旧句柄"
        );
        let new = sources
            .native_handles
            .lock()
            .expect("句柄表")
            .values()
            .find(|entry| entry.handle.agent_id == "codex")
            .expect("新历史")
            .handle
            .clone();
        assert_ne!(new.entry_id, old.entry_id);
        assert!(sources.native_handle(&new.entry_id).is_some());
    }

    #[test]
    fn scan_generation_prunes_disappeared_handles_and_enforces_hard_bound() {
        let fixture = tempfile::NamedTempFile::new().expect("临时源文件");
        fs::write(fixture.path(), b"source-history-content").expect("写入源文件");
        let fingerprint = capture_source_fingerprint(fixture.path()).expect("捕获源指纹");

        let sources = DiscoverySources::default();
        sources
            .store_scanned_handles(
                &["codex"],
                vec![
                    cached_handle("nh_a", "codex", fixture.path(), &fingerprint),
                    cached_handle("nh_b", "codex", fixture.path(), &fingerprint),
                    cached_handle("nh_pi", "pi", fixture.path(), &fingerprint),
                ],
            )
            .expect("首轮登记");
        assert_eq!(sources.native_handles.lock().expect("句柄表").len(), 3);

        // 再次扫描 codex 仅见 nh_b：消失的 nh_a 被清理，未扫描的 pi 条目保留。
        sources
            .store_scanned_handles(
                &["codex"],
                vec![cached_handle("nh_b", "codex", fixture.path(), &fingerprint)],
            )
            .expect("代次清理");
        let handles = sources.native_handles.lock().expect("句柄表");
        assert!(handles.contains_key("nh_b"));
        assert!(!handles.contains_key("nh_a"));
        assert!(handles.contains_key("nh_pi"));
        drop(handles);

        // 扫描 pi 返回空：消失的 pi 条目也被清理。
        sources
            .store_scanned_handles(&["pi"], Vec::new())
            .expect("清理 pi");
        assert_eq!(sources.native_handles.lock().expect("句柄表").len(), 1);

        // 超量扫描结果被硬上限截断，不随扫描次数无界增长。
        let fresh: Vec<HistoryEntryHandle> = (0..(MAX_NATIVE_HANDLES + 32))
            .map(|index| {
                cached_handle(
                    &format!("nh_{index:08x}"),
                    "codex",
                    fixture.path(),
                    &fingerprint,
                )
            })
            .collect();
        sources
            .store_scanned_handles(&["codex"], fresh)
            .expect("有界登记");
        let handles = sources.native_handles.lock().expect("句柄表");
        assert_eq!(handles.len(), MAX_NATIVE_HANDLES);
        assert!(!handles.contains_key("nh_b"));
        assert!(handles.contains_key(&format!("nh_{:08x}", MAX_NATIVE_HANDLES + 31)));
    }
}
