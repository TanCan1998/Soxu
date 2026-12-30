//! 只读环境发现与原生历史的脱敏 RPC 投影。

use super::DaemonState;
use crate::native_discovery::{discover_driver, probe_version};
use chrono::{DateTime, Utc};
use soxu_drivers::{ControlSupport, HistoryEntry, NativeCliKind, discover_history};
use soxu_protocol::{
    ActionableError, DaemonEvent, DaemonFeature, EnvironmentDiagnostics, EnvironmentMode,
    EnvironmentPresence, ErrorCode, ListNativeHistoryRequest, McpDiagnostics, McpRouteMode,
    NativeCliDiagnostics, NativeHistoryEntry, NativeHistoryListed, ProbeStatus, RpcResponse,
    RpcResultData, SkillDiagnostics, SkillRouteMode,
};
use std::{
    env,
    ffi::OsString,
    net::TcpStream,
    path::PathBuf,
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

type ReadEnvironment = dyn Fn(&str) -> Option<OsString> + Send + Sync;

pub(super) struct DiscoverySources {
    magpie_config_dir: Option<PathBuf>,
    get_env: Box<ReadEnvironment>,
    workers: Arc<Semaphore>,
    next_catalog_generation: AtomicU64,
    applied_catalog_generation: Mutex<u64>,
}

impl Default for DiscoverySources {
    fn default() -> Self {
        Self {
            magpie_config_dir: None,
            get_env: Box::new(|name| env::var_os(name)),
            workers: Arc::new(Semaphore::new(2)),
            next_catalog_generation: AtomicU64::new(1),
            applied_catalog_generation: Mutex::new(0),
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
        // 发布也在同一顺序门禁内；不得持编排器锁构建快照或发事件。
        let changed = if let Ok(mut orchestrator) = self.orchestrator.lock() {
            orchestrator.sync_gateway_catalog(models)
        } else {
            return;
        };
        *applied = generation;
        if changed
            && notify
            && self
                .snapshot()
                .and_then(|snapshot| self.emit(DaemonEvent::SnapshotSynced(snapshot)))
                .is_err()
        {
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
            DiscoveryCommand::History(request) => self
                .discovery
                .history(request)
                .map(RpcResultData::NativeHistoryListed),
        }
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
        for kind in NativeCliKind::ALL {
            if !kind.capabilities().discover_history
                || agent.is_some_and(|agent| agent != kind.binary_name())
            {
                continue;
            }
            let Some(root) = self.history_root(kind)? else {
                continue;
            };
            let listing = discover_history(kind, &root)
                .map_err(|_| discovery_error(ErrorCode::InternalError, "读取原生历史目录失败"))?;
            result.skipped += listing.skipped;
            result.limited |= listing.limited;
            result.entries.extend(
                listing
                    .entries
                    .into_iter()
                    .map(|entry| history_summary(entry, &self.get_env))
                    .filter(|entry| {
                        query.is_empty()
                            || entry.title.to_lowercase().contains(&query)
                            || entry.entry_id.to_lowercase().contains(&query)
                            || entry
                                .project_label
                                .as_ref()
                                .is_some_and(|label| label.to_lowercase().contains(&query))
                    }),
            );
        }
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

fn history_summary(entry: HistoryEntry, get_env: &ReadEnvironment) -> NativeHistoryEntry {
    let mut private_names = Vec::new();
    for variable in ["USERNAME", "USER", "LOGNAME", "HOME", "USERPROFILE"] {
        if let Some(value) = get_env(variable) {
            let path = PathBuf::from(value);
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
        cwd.file_name()
            .and_then(|name| name.to_str())
            .filter(|name| {
                safe_history_text(name, &private_names)
                    && name.chars().count() <= 80
                    && name
                        .chars()
                        .all(|ch| ch.is_alphanumeric() || " -_.".contains(ch))
            })
            .unwrap_or("本地工作区")
            .to_owned()
    });
    let title = entry
        .first_user_text
        .as_deref()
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
        entry_id: entry.id,
        agent_id: entry.kind.binary_name().to_owned(),
        project_label,
        updated_at,
        read_only: true,
    }
}

/// 只展示低风险短文本；遇到疑似路径、地址、身份或凭据时整体回退。
fn safe_history_text(text: &str, private_names: &[String]) -> bool {
    let lower = text.to_lowercase();
    !text.trim().is_empty()
        && !text
            .chars()
            .any(|ch| ch.is_control() && !ch.is_whitespace() || "/\\:@~=".contains(ch))
        && !private_names.iter().any(|name| lower.contains(name))
        && ![
            "password",
            "token",
            "secret",
            "credential",
            "api_key",
            "apikey",
            "bearer",
            "密钥",
            "密码",
            "凭据",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
        && !text
            .split(|ch: char| !ch.is_ascii_digit() && ch != '.')
            .any(|part| part.matches('.').count() >= 3)
        && !text
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|part| part.len() >= 24)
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
}
