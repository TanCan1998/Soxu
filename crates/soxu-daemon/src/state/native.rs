//! 将本机原生回合接入既有会话与事件流。

use super::native_context::{HandoffContext, TurnInput, validate_prompt};
use super::native_history::{self, NativeBindingKind};
use super::native_projection::{ToolProjection, TurnUsage, accumulate, settle_tools, stats};
use super::{DaemonState, internal_err, lock_err, not_found_err};
use crate::NativeAssetGuard;
use chrono::Utc;
use soxu_drivers::{
    Control, ControlSupport, DriverError, DriverEvent, NativeCliKind, NativeDriver, Outcome,
    RunPermission, RunRequest, RunTarget, RunningTurn, SessionMode, Telemetry, TurnControl,
};
use soxu_protocol::{
    ActionableError, ActiveTurnBehavior, DaemonEvent, ErrorCode, LostControlNotice,
    PermissionLevel, PermissionOptionMeta, PermissionTone, QueuedMessageItem, RpcCommand,
    RpcRequest, RpcResponse, RpcResultData, SessionSummary, SessionTarget, ThinkingEffort,
    TurnLifecycleState, TurnMessageRole, TurnMessageSnapshot, WorkspaceBucket, WorkspaceIsolation,
};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
const TURN_TIMEOUT: Duration = Duration::from_secs(300);
const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct NativeTurns {
    quick_chat_root: PathBuf,
    drivers: HashMap<NativeCliKind, Result<NativeDriver, DriverError>>,
    asset_guards: HashMap<NativeCliKind, NativeAssetGuard>,
    active: Mutex<ActiveTurns>,
    telemetry: Mutex<HashMap<String, Telemetry>>,
    queued_handoff: Mutex<HashMap<String, HandoffContext>>,
    control_sequence: AtomicU64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NativeAgent {
    Codex,
    Pi,
    Claude,
    Qwen,
    Copilot,
    OpenCode,
    Antigravity,
}

impl NativeAgent {
    fn for_session(session: &SessionSummary) -> Result<Self, ActionableError> {
        let workspace = matches!(session.target, SessionTarget::Workspace { .. });
        let permitted = run_permission(session.permission).is_some_and(|permission| {
            NativeCliKind::ALL
                .into_iter()
                .find(|kind| {
                    kind.binary_name() == session.agent_id
                        || (*kind == NativeCliKind::Antigravity
                            && session.agent_id == "antigravity")
                })
                .is_some_and(|kind| {
                    kind.supports_permission(permission)
                        && (workspace || permission == RunPermission::ReadOnly)
                })
        });
        if !session.archived && permitted {
            match session.agent_id.as_str() {
                "codex" => return Ok(Self::Codex),
                "pi" => return Ok(Self::Pi),
                "claude" => return Ok(Self::Claude),
                "qwen" => return Ok(Self::Qwen),
                "copilot" if matches!(session.target, SessionTarget::QuickChat { .. }) => {
                    return Ok(Self::Copilot);
                }
                "opencode" if matches!(session.target, SessionTarget::QuickChat { .. }) => {
                    return Ok(Self::OpenCode);
                }
                "agy" | "antigravity"
                    if matches!(session.target, SessionTarget::QuickChat { .. }) =>
                {
                    return Ok(Self::Antigravity);
                }
                "agy" | "antigravity" => {
                    return Err(turn_error(
                        ErrorCode::DriverUnavailable,
                        "Antigravity 只读当前仅支持本机快速对话",
                        "请创建 Antigravity 只读快速对话",
                    ));
                }
                "copilot" => {
                    return Err(turn_error(
                        ErrorCode::DriverUnavailable,
                        "Copilot 只读当前仅支持本机快速对话",
                        "请创建 Copilot 只读快速对话",
                    ));
                }
                "opencode" => {
                    return Err(turn_error(
                        ErrorCode::DriverUnavailable,
                        "OpenCode 只读当前仅支持本机快速对话",
                        "请创建 OpenCode 只读快速对话",
                    ));
                }
                _ => {}
            }
        }
        Err(turn_error(
            ErrorCode::DriverUnavailable,
            "当前原生代理或目标不支持所选权限（人工审批尚未接入）",
            "请选择该代理支持的工作区权限，或新建只读快速对话",
        ))
    }

    fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Pi => "Pi",
            Self::Claude => "Claude Code",
            Self::Qwen => "Qwen Code",
            Self::Copilot => "Copilot",
            Self::OpenCode => "OpenCode",
            Self::Antigravity => "Antigravity",
        }
    }

    fn kind(self) -> NativeCliKind {
        match self {
            Self::Codex => NativeCliKind::Codex,
            Self::Pi => NativeCliKind::Pi,
            Self::Claude => NativeCliKind::ClaudeCode,
            Self::Qwen => NativeCliKind::QwenCode,
            Self::Copilot => NativeCliKind::Copilot,
            Self::OpenCode => NativeCliKind::OpenCode,
            Self::Antigravity => NativeCliKind::Antigravity,
        }
    }

    fn valid_session_id(self, id: &str) -> bool {
        if self == Self::OpenCode {
            id.strip_prefix("ses_").is_some_and(|suffix| {
                suffix.len() == 26 && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
        } else {
            Uuid::parse_str(id).is_ok()
        }
    }

    fn driver(self, runtime: &NativeTurns) -> Result<&NativeDriver, ActionableError> {
        runtime
            .drivers
            .get(&self.kind())
            .unwrap_or(&Err(DriverError::BinaryNotFound))
            .as_ref()
            .map_err(|error| self.driver_error(error))
    }

    fn driver_error(self, error: &DriverError) -> ActionableError {
        let advice = match self {
            Self::Codex => "请检查本机 Codex，或通过 SOXU_CODEX_EXE 指定原生可执行文件",
            Self::Pi => "请通过 SOXU_PI_EXE 指定可信可执行文件，使用 Node 时同时设置 SOXU_PI_ENTRY",
            Self::Claude => "请通过 SOXU_CLAUDE_EXE 指定可信 Claude Code 可执行文件",
            Self::Qwen => "请通过 SOXU_QWEN_NODE 和 SOXU_QWEN_ENTRY 指定可信 Node 和 Qwen JS 入口",
            Self::Copilot => "请通过 SOXU_COPILOT_EXE 指定可信 Copilot 平台可执行文件",
            Self::OpenCode => {
                "请通过 SOXU_OPENCODE_EXE 指定可信 OpenCode，并设置只读快聊的模型配置"
            }
            Self::Antigravity => {
                "请通过 SOXU_AGY_EXE 和 SOXU_AGY_NODE_EXE 指定可信原生程序并检查隔离资产"
            }
        };
        turn_error(ErrorCode::DriverUnavailable, error.to_string(), advice)
    }
}

fn run_permission(level: PermissionLevel) -> Option<RunPermission> {
    Some(match level {
        PermissionLevel::ReadOnly => RunPermission::ReadOnly,
        PermissionLevel::Plan => RunPermission::Plan,
        PermissionLevel::Ask => RunPermission::Ask,
        PermissionLevel::AutoEdit => RunPermission::AutoEdit,
        PermissionLevel::FullAccess => RunPermission::FullAccess,
        PermissionLevel::Turbo => return None,
    })
}

type ActiveTurns = BTreeMap<String, ActiveTurn>;

struct ActiveTurn {
    target: SessionTarget,
    control: TurnControl,
    stopping: bool,
    turn_index: u32,
    pending_steers: BTreeMap<u64, TurnMessageSnapshot>,
}

impl DaemonState {
    pub(crate) fn has_local_native_turns(&self) -> bool {
        self.native_turns.is_some() && !self.require_auth_for_all
    }

    /// 由守护进程宿主注入可信的 Codex 启动器和快速对话根目录。
    pub fn with_native_turns(
        self,
        quick_chat_root: PathBuf,
        codex: Result<NativeDriver, DriverError>,
    ) -> anyhow::Result<Self> {
        self.with_native_drivers(quick_chat_root, codex, Err(DriverError::BinaryNotFound))
    }

    /// 由守护进程宿主注入可信的只读启动器和快速对话根目录。
    pub fn with_native_drivers(
        self,
        quick_chat_root: PathBuf,
        codex: Result<NativeDriver, DriverError>,
        pi: Result<NativeDriver, DriverError>,
    ) -> anyhow::Result<Self> {
        self.with_native_driver_set(
            quick_chat_root,
            [(NativeCliKind::Codex, codex), (NativeCliKind::Pi, pi)],
        )
    }

    /// 注册宿主配置的只读原生驱动，启动时恢复中断会话。
    pub fn with_native_driver_set(
        mut self,
        quick_chat_root: PathBuf,
        configured: impl IntoIterator<Item = (NativeCliKind, Result<NativeDriver, DriverError>)>,
    ) -> anyhow::Result<Self> {
        let drivers: HashMap<_, _> = configured.into_iter().collect();
        let orchestrator = self
            .orchestrator
            .get_mut()
            .map_err(|_| lock_err("orchestrator"))?;
        let mut agents = orchestrator.agents().to_vec();
        if let Some(pi) = agents.iter_mut().find(|agent| agent.agent_id == "pi") {
            pi.supports_live_steer = false;
        }
        if !self.require_auth_for_all {
            for kind in NativeCliKind::ALL {
                let driver = drivers.get(&kind).and_then(|driver| driver.as_ref().ok());
                let Some(agent) = agents
                    .iter_mut()
                    .find(|agent| agent.agent_id == kind.binary_name())
                else {
                    continue;
                };
                agent.permissions.retain(|option| {
                    run_permission(option.id)
                        .is_some_and(|permission| kind.supports_permission(permission))
                });
                for option in &mut agent.permissions {
                    if option.id == PermissionLevel::AutoEdit {
                        option.description = if kind == NativeCliKind::Codex {
                            "沙箱允许工作区内写入和命令，需额外审批的操作由 CLI 拒绝"
                        } else {
                            "自动接受编辑，需额外审批的操作由 CLI 拒绝"
                        }
                        .to_owned();
                    }
                }
                agent.supports_thinking = kind.supports_thinking();
                if !agent
                    .permissions
                    .iter()
                    .any(|permission| permission.id == PermissionLevel::ReadOnly)
                {
                    agent.permissions.push(PermissionOptionMeta {
                        id: PermissionLevel::ReadOnly,
                        label: "只读对话".to_owned(),
                        description: if kind == NativeCliKind::Antigravity {
                            "仅用于本机快速对话，隔离配置并拒绝原生工具"
                        } else {
                            "仅投递文本，禁用工具、扩展和 MCP"
                        }
                        .to_owned(),
                        tone: PermissionTone::Neutral,
                    });
                }
                agent.version = driver.and_then(NativeDriver::version).map(str::to_owned);
                agent.supports_live_steer = kind == NativeCliKind::Pi && driver.is_some();
                agent.installed = kind != NativeCliKind::Antigravity && driver.is_some();
            }
        }
        orchestrator.set_agent_catalog(agents);
        for mut session in self.store.interrupted_native_sessions()? {
            for mut message in self.store.list_session_messages(&session.session_id)? {
                if settle_tools(&mut message.tools, false) {
                    self.store.upsert_message(&message)?;
                    self.emit(DaemonEvent::TurnMessageUpserted(message.clone()))?;
                }
                if session.agent_id == "pi" && message.steer_badge.as_deref() == Some("纠偏待确认")
                {
                    self.publish_steer_result(message, None);
                }
            }
            session.lifecycle = TurnLifecycleState::Idle;
            session.bucket = WorkspaceBucket::Failed;
            session.updated_at = Utc::now();
            self.store.upsert_session(&session)?;
            self.emit(DaemonEvent::SessionUpdated(session.clone()))?;
            self.update_target_bucket(&session.target, None, session.bucket)?;
            self.publish_native_failure(
                &session.session_id,
                turn_error(
                    ErrorCode::DriverUnavailable,
                    "守护进程重启前的原生回合已中断",
                    "请核对已保存的对话并重新发送",
                ),
            );
        }
        self.native_turns = Some(NativeTurns {
            quick_chat_root,
            drivers,
            asset_guards: HashMap::new(),
            active: Mutex::new(BTreeMap::new()),
            telemetry: Mutex::new(HashMap::new()),
            queued_handoff: Mutex::new(HashMap::new()),
            control_sequence: AtomicU64::new(1),
        });
        Ok(self)
    }

    pub fn with_native_asset_guard(
        mut self,
        kind: NativeCliKind,
        guard: NativeAssetGuard,
    ) -> anyhow::Result<Self> {
        let runtime = self
            .native_turns
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("须先注册原生驱动集合"))?;
        if !runtime.drivers.get(&kind).is_some_and(Result::is_ok) {
            anyhow::bail!("资产校验只能绑定已配置的可信驱动");
        }
        guard.verify()?;
        if kind == NativeCliKind::Antigravity && guard.is_private() && !self.require_auth_for_all {
            let orchestrator = self
                .orchestrator
                .get_mut()
                .map_err(|_| lock_err("orchestrator"))?;
            let mut agents = orchestrator.agents().to_vec();
            if let Some(agent) = agents
                .iter_mut()
                .find(|agent| agent.agent_id == kind.binary_name())
            {
                agent.installed = true;
            }
            orchestrator.set_agent_catalog(agents);
        }
        runtime.asset_guards.insert(kind, guard);
        Ok(self)
    }

    pub(crate) async fn handle_transport_rpc(self: &Arc<Self>, req: RpcRequest) -> RpcResponse {
        use super::discovery::DiscoveryCommand;

        let RpcRequest {
            request_id,
            command,
        } = req;
        let command = match command {
            RpcCommand::GetEnvironmentDiagnostics => {
                return self
                    .handle_readonly_transport_rpc(request_id, DiscoveryCommand::Environment)
                    .await;
            }
            RpcCommand::ListNativeHistory(request) => {
                return self
                    .handle_readonly_transport_rpc(request_id, DiscoveryCommand::History(request))
                    .await;
            }
            command => command,
        };
        let Some(runtime) = &self.native_turns else {
            return self.handle_rpc(RpcRequest {
                request_id,
                command,
            });
        };
        let result = self.dispatch_native(runtime, command);
        match result {
            Ok(data) => RpcResponse::ok(request_id, data),
            Err(error) => RpcResponse::err(request_id, error),
        }
    }

    fn dispatch_native(
        self: &Arc<Self>,
        runtime: &NativeTurns,
        command: RpcCommand,
    ) -> Result<RpcResultData, ActionableError> {
        let mut active = runtime
            .active
            .lock()
            .map_err(|_| lock_err("native turns"))?;
        match command {
            RpcCommand::SubmitTurn {
                session_id,
                text,
                chips,
                behavior,
                handoff,
                handoff_scope,
            } => {
                if self.require_auth_for_all {
                    return Err(turn_error(
                        ErrorCode::Unauthorized,
                        "原生对话当前仅在本机回环监听时启用",
                        "请在本机使用回环地址启动守护进程",
                    ));
                }
                validate_prompt(&text)?;
                let session = self
                    .store
                    .get_session(&session_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("会话"))?;
                let agent = NativeAgent::for_session(&session)?;
                if matches!(session.target, SessionTarget::QuickChat { .. })
                    && (!chips.is_empty() || handoff.is_some() || handoff_scope.is_some())
                {
                    return Err(turn_error(
                        ErrorCode::ValidationFailed,
                        "快速对话仅接受纯文本",
                        "请使用工作区会话提交附件或移交上下文",
                    ));
                }
                let mut input = TurnInput {
                    text,
                    chips,
                    handoff: HandoffContext {
                        selection: handoff,
                        scope: handoff_scope,
                    },
                };
                let context_target = if input.has_context() {
                    Some(self.native_target(runtime, &session.target, None)?)
                } else {
                    None
                };
                let root = context_target.as_ref().map(RunTarget::directory);
                let available = if input.has_context() {
                    self.native_target_directory()
                } else {
                    Vec::new()
                };
                input.normalize(root)?;
                let prompt = input.prompt(root, &available)?;
                if let Some(running) = active.get(&session_id)
                    && (running.stopping || behavior == ActiveTurnBehavior::Interrupt)
                {
                    return Err(turn_error(
                        ErrorCode::Conflict,
                        "当前回合需要先停止并等待退出",
                        "请使用 StopTurn，待会话空闲后重新发送",
                    ));
                }
                if agent == NativeAgent::Pi
                    && behavior == ActiveTurnBehavior::Steer
                    && let Some(running) = active.get_mut(&session_id)
                    && running.control.is_active()
                {
                    if !running.pending_steers.is_empty() {
                        return Err(turn_error(
                            ErrorCode::Conflict,
                            "Pi 纠偏仍在等待原生确认",
                            "请等待确认结果，勿重复发送",
                        ));
                    }
                    let id = runtime.control_sequence.fetch_add(1, Ordering::Relaxed);
                    let mut message = turn_message(
                        &session,
                        running.turn_index,
                        TurnMessageRole::User,
                        "你",
                        input.text.clone(),
                    );
                    message.chips = input.chips.clone();
                    message.steer_badge = Some("纠偏待确认".to_owned());
                    self.store.upsert_message(&message).map_err(internal_err)?;
                    match running.control.send(id, Control::Steer(prompt.clone())) {
                        Ok(ControlSupport::Native) => {}
                        _ => {
                            message.steer_badge = Some("纠偏未发送".to_owned());
                            self.store.upsert_message(&message).map_err(internal_err)?;
                            self.publish_native(DaemonEvent::TurnMessageUpserted(message));
                            return Err(turn_error(
                                ErrorCode::DriverUnavailable,
                                "Pi 控制通道未接受纠偏，未自动排队",
                                "请等待回合结束后从历史消息重新发送",
                            ));
                        }
                    }
                    running.pending_steers.insert(id, message.clone());
                    self.publish_native(DaemonEvent::TurnMessageUpserted(message));
                    let state = Arc::clone(self);
                    let pending_session = session_id.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(CONTROL_TIMEOUT).await;
                        state.complete_native_steer(&pending_session, id, None);
                    });
                    return Ok(submitted(session_id, None));
                }
                let running = active.contains_key(&session_id);
                let queued = if running {
                    true
                } else {
                    self.start_queued_native(runtime, &mut active, session.clone())?
                };
                if queued {
                    let queue_id = format!("q_{}", Uuid::new_v4().simple());
                    if input.handoff.selection.is_some() || input.handoff.scope.is_some() {
                        runtime
                            .queued_handoff
                            .lock()
                            .map_err(|_| lock_err("queued handoff"))?
                            .insert(queue_id.clone(), input.handoff);
                    }
                    let queued = self
                        .orchestrator
                        .lock()
                        .map_err(|_| lock_err("orchestrator"))?
                        .enqueue_turn(QueuedMessageItem {
                            queue_id: queue_id.clone(),
                            session_id: session_id.clone(),
                            text: input.text,
                            chips: input.chips,
                            behavior: ActiveTurnBehavior::Queue,
                            created_at: Utc::now(),
                        });
                    self.publish_native(DaemonEvent::QueueUpdated {
                        session_id: session_id.clone(),
                        queued,
                    });
                    if behavior == ActiveTurnBehavior::Steer {
                        self.publish_native(DaemonEvent::CapabilitiesLostControls {
                            session_id: session_id.clone(),
                            notices: vec![LostControlNotice {
                                field: "behavior".to_owned(),
                                previous_value: "steer".to_owned(),
                                fallback_value: "queue".to_owned(),
                                reason_zh: format!(
                                    "{} 当前回合无法接收中途纠偏，消息已排队",
                                    agent.name()
                                ),
                            }],
                        });
                    }
                    return Ok(submitted(session_id, Some(queue_id)));
                }
                self.start_native(runtime, &mut active, session, input)?;
                Ok(submitted(session_id, None))
            }
            RpcCommand::CancelQueuedTurn {
                session_id,
                queue_id,
            } => {
                let data = self.dispatch_command(RpcCommand::CancelQueuedTurn {
                    session_id,
                    queue_id: queue_id.clone(),
                })?;
                runtime
                    .queued_handoff
                    .lock()
                    .map_err(|_| lock_err("queued handoff"))?
                    .remove(&queue_id);
                Ok(data)
            }
            RpcCommand::StopTurn { session_id } => {
                self.store
                    .get_session(&session_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("会话"))?;
                if let Some(running) = active.get_mut(&session_id) {
                    running.stopping = true;
                    running.control.cancel();
                }
                Ok(RpcResultData::Ack)
            }
            RpcCommand::ArchiveTarget {
                ref target,
                archived: true,
            } if active.values().any(|turn| &turn.target == target) => Err(turn_error(
                ErrorCode::Conflict,
                "运行中的对话不能归档",
                "请等待回合结束或先停止回合",
            )),
            RpcCommand::PromoteQueuedTurn { .. } => Err(turn_error(
                ErrorCode::Conflict,
                "只读原生对话暂未接入排队提级",
                "请等待当前回合结束或撤回排队消息",
            )),
            RpcCommand::SwitchSessionCapabilities { ref session_id, .. }
                if active.contains_key(session_id) =>
            {
                Err(turn_error(
                    ErrorCode::Conflict,
                    "原生回合运行期间不能切换会话能力",
                    "请等待当前回合结束后再切换",
                ))
            }
            other => self.dispatch_command(other),
        }
    }

    fn native_target(
        &self,
        runtime: &NativeTurns,
        target: &SessionTarget,
        guard: Option<&NativeAssetGuard>,
    ) -> Result<RunTarget, ActionableError> {
        match target {
            SessionTarget::QuickChat { chat_id } => {
                let chat = self
                    .store
                    .get_quick_chat(chat_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("快速对话"))?;
                if chat.archived
                    || chat_id
                        .strip_prefix("qc_")
                        .and_then(|id| Uuid::parse_str(id).ok())
                        .is_none()
                {
                    return Err(invalid_directory());
                }
                let dir = if let Some(guard) = guard.filter(|guard| guard.is_private()) {
                    crate::antigravity::quick_chat_directory(guard, chat_id)
                        .map_err(|_| invalid_directory())?
                } else {
                    std::fs::create_dir_all(&runtime.quick_chat_root)
                        .map_err(|_| invalid_directory())?;
                    let root = runtime
                        .quick_chat_root
                        .canonicalize()
                        .map_err(|_| invalid_directory())?;
                    let dir = root.join(chat_id);
                    std::fs::create_dir_all(&dir).map_err(|_| invalid_directory())?;
                    dir
                };
                if dir.canonicalize().map_err(|_| invalid_directory())? != dir {
                    return Err(invalid_directory());
                }
                Ok(RunTarget::QuickChat(dir))
            }
            SessionTarget::Workspace { workspace_id } => {
                let workspace = self
                    .store
                    .get_workspace(workspace_id)
                    .map_err(internal_err)?
                    .ok_or_else(|| not_found_err("工作区"))?;
                if workspace.archived || workspace.needs_recovery {
                    return Err(invalid_directory());
                }
                match &workspace.isolation {
                    WorkspaceIsolation::Local => {
                        let project = self
                            .store
                            .get_project(&workspace.project_id)
                            .map_err(internal_err)?
                            .ok_or_else(|| not_found_err("项目"))?;
                        let dir = PathBuf::from(project.root_path);
                        if !dir.is_absolute() || !dir.is_dir() {
                            return Err(invalid_directory());
                        }
                        Ok(RunTarget::Directory(dir))
                    }
                    WorkspaceIsolation::Worktree { .. } => {
                        let dir = self.resolve_ready_worktree_dir(
                            &workspace.workspace_id,
                            &workspace.display_path,
                        )?;
                        Ok(RunTarget::Directory(dir))
                    }
                }
            }
        }
    }

    fn start_native(
        self: &Arc<Self>,
        runtime: &NativeTurns,
        active: &mut ActiveTurns,
        mut session: SessionSummary,
        input: TurnInput,
    ) -> Result<(), ActionableError> {
        let agent = NativeAgent::for_session(&session)?;
        let driver = agent.driver(runtime)?;
        let guard = runtime.asset_guards.get(&agent.kind());
        if agent == NativeAgent::Antigravity && !guard.is_some_and(NativeAssetGuard::is_private) {
            return Err(
                agent.driver_error(&DriverError::Unsupported("缺少 Antigravity 私有启动资产"))
            );
        }
        let permission = run_permission(session.permission)
            .ok_or_else(|| agent.driver_error(&DriverError::Unsupported("permission")))?;
        let mut notices = Vec::new();
        let (model, thinking) = self.native_model_controls(agent, &session, &mut notices)?;
        let available = self.native_target_directory();
        let turn_index = self
            .store
            .next_turn_index(&session.session_id)
            .map_err(internal_err)?;
        let native_binding = native_history::load_binding(&self.store, &session.session_id);
        let launch = |target: RunTarget, worktree: Option<&soxu_magpie::WorktreeDirectory>| {
            if let Some(binding) = native_history::load_binding(&self.store, &session.session_id)
                && matches!(session.target, SessionTarget::Workspace { .. })
                && let Some(expected) = binding.directory.as_deref().map(PathBuf::from)
                && !native_history::same_directory(&expected, target.directory())
            {
                return Err(turn_error(
                    ErrorCode::PolicyDenied,
                    "历史会话工作目录与目标工作区不一致",
                    "请选择与该历史条目目录一致的工作区后重试",
                ));
            }
            let prompt = input.prompt(Some(target.directory()), &available)?;
            let mut request = RunRequest::new(target, prompt);
            request.permission = permission;
            request.model = model.clone();
            request.thinking = thinking.map(thinking_arg).map(str::to_owned);
            if let Some(binding) = &native_binding {
                request.session = match binding.kind {
                    NativeBindingKind::Resume => {
                        SessionMode::Resume(binding.selector.clone().into())
                    }
                    NativeBindingKind::Fork => SessionMode::Fork(binding.selector.clone().into()),
                };
            } else if let Some(id) = &session.native_session_id {
                request.session = SessionMode::Resume(id.into());
            }
            let assets = if let Some(guard) = guard {
                let verify = || -> anyhow::Result<_> {
                    if agent == NativeAgent::Antigravity {
                        crate::antigravity::verify_config_layout(guard)?;
                    }
                    Ok(guard.hold_launch_assets(request.target.directory())?)
                };
                verify().map_err(|_| {
                    turn_error(
                        ErrorCode::DriverUnavailable,
                        "原生启动资产或快聊目录未通过可信校验",
                        "请恢复宿主声明的可信资产，并检查隔离目录是否被替换",
                    )
                })?
            } else {
                Vec::new()
            };
            if let Some(directory) = worktree {
                directory.recheck().map_err(|_| invalid_directory())?;
                request.target = RunTarget::Directory(directory.anchored_path());
            }
            driver
                .start_with_assets(request, assets)
                .map_err(|error| agent.driver_error(&error))
        };
        let workspace = if let SessionTarget::Workspace { workspace_id } = &session.target {
            self.store
                .get_workspace(workspace_id)
                .map_err(internal_err)?
        } else {
            None
        };
        let turn = if let Some(workspace) = workspace
            .filter(|workspace| matches!(workspace.isolation, WorkspaceIsolation::Worktree { .. }))
        {
            self.with_verified_worktree(
                &workspace.workspace_id,
                &workspace.display_path,
                |directory| {
                    launch(
                        RunTarget::Directory(directory.path().to_path_buf()),
                        Some(directory),
                    )
                },
            )?
        } else {
            let target = self.native_target(runtime, &session.target, guard)?;
            let target = match (&session.target, &native_binding) {
                (SessionTarget::QuickChat { .. }, Some(binding)) => match binding
                    .directory
                    .as_deref()
                    .map(PathBuf::from)
                    .filter(|dir| dir.is_absolute() && dir.is_dir())
                {
                    Some(directory) => RunTarget::Directory(directory),
                    None => target,
                },
                _ => target,
            };
            launch(target, None)?
        };

        session.lifecycle = TurnLifecycleState::Running;
        session.bucket = WorkspaceBucket::Running;
        session.updated_at = Utc::now();
        let mut user = turn_message(
            &session,
            turn_index,
            TurnMessageRole::User,
            "你",
            input.text,
        );
        user.chips = input.chips;
        let mut assistant = turn_message(
            &session,
            turn_index,
            TurnMessageRole::Assistant,
            agent.name(),
            String::new(),
        );
        assistant.model_id = model;
        assistant.thinking = thinking;
        self.store
            .begin_native_turn(&session, &user, &assistant)
            .map_err(internal_err)?;
        active.insert(
            session.session_id.clone(),
            ActiveTurn {
                target: session.target.clone(),
                control: turn.control(),
                stopping: false,
                turn_index,
                pending_steers: BTreeMap::new(),
            },
        );
        self.publish_native(DaemonEvent::TurnMessageUpserted(user));
        self.publish_native(DaemonEvent::TurnMessageUpserted(assistant.clone()));
        self.publish_native(DaemonEvent::SessionUpdated(session.clone()));
        self.record_target_bucket(&session.target, WorkspaceBucket::Running);
        if !notices.is_empty() {
            self.publish_native(DaemonEvent::CapabilitiesLostControls {
                session_id: session.session_id,
                notices,
            });
        }

        let state = Arc::clone(self);
        tokio::spawn(async move { state.drive_native(agent, turn, assistant).await });
        Ok(())
    }

    /// 从当前编排器目录读取可用 `(agent_id, model_id)` 对；只接受目录内成员。
    fn native_target_directory(&self) -> Vec<(String, String)> {
        let Ok(orchestrator) = self.orchestrator.lock() else {
            return Vec::new();
        };
        let models = orchestrator.models();
        let mut available = Vec::new();
        for agent in orchestrator.agents() {
            for model_id in &agent.supported_models {
                let listed = models.iter().any(|descriptor| {
                    descriptor.model_id == *model_id
                        && descriptor
                            .native_direct_only_agent
                            .as_deref()
                            .is_none_or(|owner| owner == agent.agent_id)
                });
                if listed && soxu_drivers::valid_model_id(model_id) {
                    available.push((agent.agent_id.clone(), model_id.clone()));
                }
            }
        }
        available
    }

    fn native_model_controls(
        &self,
        agent: NativeAgent,
        session: &SessionSummary,
        notices: &mut Vec<LostControlNotice>,
    ) -> Result<(Option<String>, Option<ThinkingEffort>), ActionableError> {
        let orch = self
            .orchestrator
            .lock()
            .map_err(|_| lock_err("orchestrator"))?;
        let descriptor = orch
            .models()
            .iter()
            .find(|model| model.model_id == session.model_id);
        let supported = orch.agents().iter().any(|profile| {
            profile.agent_id == agent.kind().binary_name()
                && profile.supported_models.contains(&session.model_id)
        });
        let supports_model = matches!(
            agent,
            NativeAgent::Codex | NativeAgent::Claude | NativeAgent::Pi
        );
        let valid_model = soxu_drivers::valid_model_id(&session.model_id);
        let executable_model = descriptor.is_some_and(|model| {
            if let Some(owner) = &model.native_direct_only_agent {
                owner == agent.kind().binary_name()
            } else {
                orch.gateway_catalog_verified()
            }
        });
        let model = (supports_model && valid_model && supported && executable_model)
            .then(|| session.model_id.clone());
        if model.is_none() && !session.model_id.is_empty() {
            notices.push(LostControlNotice {
                field: "model".to_owned(),
                previous_value: session.model_id.clone(),
                fallback_value: format!("{} 本机默认模型", agent.name()),
                reason_zh: if !supports_model {
                    "目标驱动未接入模型参数透传"
                } else if !orch.gateway_catalog_verified() {
                    "协同网关目录未验证，保留本机默认模型"
                } else {
                    "当前模型不在目标驱动的可用目录中"
                }
                .to_owned(),
            });
        }
        let thinking = session.thinking.filter(|effort| {
            model.is_some()
                && agent.kind().supports_thinking()
                && descriptor.is_some_and(|d| d.thinking_options.contains(effort))
        });
        if let Some(previous) = session.thinking.filter(|_| thinking.is_none()) {
            notices.push(LostControlNotice {
                field: "thinking".to_owned(),
                previous_value: thinking_arg(previous).to_owned(),
                fallback_value: "本机默认设置".to_owned(),
                reason_zh: "当前模型或驱动未确认支持该思考档位".to_owned(),
            });
        }
        Ok((model, thinking))
    }

    async fn drive_native(
        self: Arc<Self>,
        agent: NativeAgent,
        mut turn: RunningTurn,
        mut assistant: TurnMessageSnapshot,
    ) {
        let Some(runtime) = &self.native_turns else {
            return;
        };
        let baseline = runtime
            .telemetry
            .lock()
            .ok()
            .and_then(|totals| totals.get(&assistant.session_id).cloned())
            .unwrap_or_default();
        let mut usage = TurnUsage::default();
        let mut tools = ToolProjection::default();
        let result = tokio::time::timeout(TURN_TIMEOUT, async {
            let mut pending_id = None;
            while let Some(event) = turn.next_event().await {
                match event {
                    DriverEvent::ControlAck { id, accepted } => {
                        self.complete_native_steer(&assistant.session_id, id, Some(accepted));
                    }
                    DriverEvent::Session { id } if agent.valid_session_id(&id) => match agent {
                        NativeAgent::Codex => self
                            .record_native_session_id(&assistant.session_id, id)
                            .map_err(|_| "原生会话标识无法落盘".to_owned())?,
                        _ => pending_id = Some(id),
                    },
                    DriverEvent::Text(text_delta) => {
                        if assistant.text.len().saturating_add(text_delta.len()) > MAX_REPLY_BYTES {
                            return Err("原生回复超过长度上限".to_owned());
                        }
                        assistant.text.push_str(&text_delta);
                        if self.store.upsert_message(&assistant).is_err() {
                            return Err("原生回复无法落盘".to_owned());
                        }
                        self.publish_native(DaemonEvent::TurnStreamDelta {
                            session_id: assistant.session_id.clone(),
                            message_id: assistant.message_id.clone(),
                            text_delta,
                            reasoning_delta: None,
                        });
                    }
                    DriverEvent::Usage {
                        scope,
                        tool_id,
                        telemetry,
                    } => {
                        usage.update(scope, tool_id, &telemetry);
                        let mut total = baseline.clone();
                        accumulate(&mut total, &usage.total());
                        runtime
                            .telemetry
                            .lock()
                            .map_err(|_| "会话遥测状态不可用".to_owned())?
                            .insert(assistant.session_id.clone(), total.clone());
                        self.publish_native(DaemonEvent::SessionTelemetryUpdated {
                            session_id: assistant.session_id.clone(),
                            stats: stats(&total),
                        });
                    }
                    DriverEvent::Tool {
                        id,
                        name,
                        finished,
                        succeeded,
                    } => {
                        if tools.update(
                            &mut assistant.tools,
                            id,
                            name.as_deref(),
                            finished,
                            succeeded,
                        ) {
                            self.store
                                .upsert_message(&assistant)
                                .map_err(|_| "原生工具摘要无法落盘".to_owned())?;
                            self.publish_native(DaemonEvent::TurnMessageUpserted(
                                assistant.clone(),
                            ));
                        }
                    }
                    DriverEvent::Finished(Outcome::Succeeded) => {
                        if agent != NativeAgent::Codex {
                            let id = pending_id.ok_or_else(|| {
                                format!("{} 未返回有效原生会话标识", agent.name())
                            })?;
                            self.record_native_session_id(&assistant.session_id, id)
                                .map_err(|_| "原生会话标识无法落盘".to_owned())?;
                        }
                        return Ok(Outcome::Succeeded);
                    }
                    DriverEvent::Finished(Outcome::Cancelled) => return Ok(Outcome::Cancelled),
                    DriverEvent::Finished(_) => {
                        return Err(format!("{} 原生回合失败", agent.name()));
                    }
                    _ => {}
                }
            }
            Err(format!("{} 事件流提前结束", agent.name()))
        })
        .await
        .unwrap_or_else(|_| Err(format!("{} 原生回合超时", agent.name())));

        if result.is_err() {
            turn.control().cancel();
            let _ = tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(event) = turn.next_event().await {
                    if matches!(event, DriverEvent::Finished(_)) {
                        break;
                    }
                }
            })
            .await;
        }
        drop(turn);
        let result = result.map(|outcome| outcome == Outcome::Cancelled);
        let result = if settle_tools(&mut assistant.tools, result == Ok(true)) {
            match self.store.upsert_message(&assistant) {
                Ok(()) => {
                    self.publish_native(DaemonEvent::TurnMessageUpserted(assistant.clone()));
                    result
                }
                Err(_) => Err("原生工具终态无法落盘".to_owned()),
            }
        } else {
            result
        };
        self.finish_native(&assistant.session_id, result.map(|_| ()));
    }

    fn record_native_session_id(
        &self,
        session_id: &str,
        id: String,
    ) -> Result<(), ActionableError> {
        let runtime = self
            .native_turns
            .as_ref()
            .ok_or_else(|| lock_err("native turns"))?;
        let _active = runtime
            .active
            .lock()
            .map_err(|_| lock_err("native turns"))?;
        let mut session = self
            .store
            .get_session(session_id)
            .map_err(internal_err)?
            .ok_or_else(|| not_found_err("会话"))?;
        if session.native_session_id.as_ref() != Some(&id) {
            session.native_session_id = Some(id.clone());
            self.store.upsert_session(&session).map_err(internal_err)?;
            self.emit(DaemonEvent::SessionUpdated(session))?;
        }
        if let Some(mut binding) = native_history::load_binding(&self.store, session_id) {
            binding.kind = NativeBindingKind::Resume;
            binding.native_id = id.clone();
            binding.selector = id;
            native_history::store_binding(&self.store, session_id, &binding)?;
        }
        Ok(())
    }

    fn complete_native_steer(&self, session_id: &str, id: u64, accepted: Option<bool>) {
        let Some(runtime) = &self.native_turns else {
            return;
        };
        let Ok(mut active) = runtime.active.lock() else {
            return;
        };
        let Some(message) = active
            .get_mut(session_id)
            .and_then(|turn| turn.pending_steers.remove(&id))
        else {
            return;
        };
        self.publish_steer_result(message, accepted);
    }

    fn publish_steer_result(&self, mut message: TurnMessageSnapshot, accepted: Option<bool>) {
        message.steer_badge = Some(
            match accepted {
                Some(true) => "纠偏已接收",
                Some(false) => "纠偏被拒绝",
                None => "纠偏结果未知",
            }
            .to_owned(),
        );
        let session_id = message.session_id.clone();
        if self.store.upsert_message(&message).is_err() {
            self.publish_native_failure(
                &session_id,
                turn_error(
                    ErrorCode::InternalError,
                    "Pi 纠偏确认无法落盘",
                    "请检查事件记录与原生历史，勿盲目重发",
                ),
            );
            return;
        }
        self.publish_native(DaemonEvent::TurnMessageUpserted(message));
        if accepted != Some(true) {
            self.publish_native_failure(
                &session_id,
                turn_error(
                    ErrorCode::DriverUnavailable,
                    if accepted == Some(false) {
                        "Pi 拒绝纠偏，未自动排队"
                    } else {
                        "Pi 纠偏未获确认，结果未知且未自动排队"
                    },
                    "请核对原生回复与历史消息，等待空闲后决定是否重新发送",
                ),
            );
        }
    }

    fn finish_native(self: &Arc<Self>, session_id: &str, result: Result<(), String>) {
        let Some(runtime) = &self.native_turns else {
            return;
        };
        let Ok(mut active) = runtime.active.lock() else {
            return;
        };
        let Some(finished) = active.remove(session_id) else {
            return;
        };
        for message in finished.pending_steers.into_values() {
            self.publish_steer_result(message, None);
        }
        let Ok(Some(mut session)) = self.store.get_session(session_id) else {
            tracing::warn!("无法读取原生回合所属会话");
            return;
        };
        session.lifecycle = TurnLifecycleState::Idle;
        session.bucket = if result.is_ok() || finished.stopping {
            WorkspaceBucket::Done
        } else {
            WorkspaceBucket::Failed
        };
        session.updated_at = Utc::now();
        if self.store.upsert_session(&session).is_err() {
            tracing::warn!("无法落盘原生回合终态");
            return;
        }
        self.publish_native(DaemonEvent::SessionUpdated(session.clone()));
        let bucket = if active.values().any(|turn| turn.target == session.target) {
            WorkspaceBucket::Running
        } else {
            session.bucket
        };
        self.record_target_bucket(&session.target, bucket);
        if finished.stopping {
            drop(active);
            return;
        }
        if let Err(summary) = result {
            self.publish_native_failure(
                session_id,
                turn_error(
                    ErrorCode::DriverUnavailable,
                    summary,
                    "请检查当前代理的本机登录与只读模式后重试",
                ),
            );
            drop(active);
            return;
        }
        let auto_checkpoint = matches!(session.target, SessionTarget::Workspace { .. });
        if let Err(error) = self.start_queued_native(runtime, &mut active, session.clone()) {
            self.publish_native_failure(session_id, error);
        }
        drop(active);
        if auto_checkpoint {
            self.spawn_auto_checkpoint(session, finished.turn_index);
        }
    }

    /// 在脱离 `runtime.active` 与终态队列推进后在后台执行 Checkpoint。
    fn spawn_auto_checkpoint(self: &Arc<Self>, session: SessionSummary, turn_index: u32) {
        let weak = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("soxu-auto-checkpoint".to_owned())
            .spawn(move || {
                if let Some(state) = weak.upgrade() {
                    state.maybe_auto_checkpoint(&session, turn_index);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(detail = %error, "无法启动自动 Checkpoint 后台任务");
        }
    }

    fn start_queued_native(
        self: &Arc<Self>,
        runtime: &NativeTurns,
        active: &mut ActiveTurns,
        session: SessionSummary,
    ) -> Result<bool, ActionableError> {
        let session_id = session.session_id.clone();
        let orchestrator = self
            .orchestrator
            .lock()
            .map_err(|_| lock_err("orchestrator"))?;
        let Some(item) = orchestrator.queued_turns(&session_id).into_iter().next() else {
            return Ok(false);
        };
        drop(orchestrator);
        let handoff = runtime
            .queued_handoff
            .lock()
            .map_err(|_| lock_err("queued handoff"))?
            .get(&item.queue_id)
            .cloned()
            .unwrap_or_default();
        self.start_native(
            runtime,
            active,
            session,
            TurnInput {
                text: item.text,
                chips: item.chips,
                handoff,
            },
        )?;
        runtime
            .queued_handoff
            .lock()
            .map_err(|_| lock_err("queued handoff"))?
            .remove(&item.queue_id);
        let queued = self
            .orchestrator
            .lock()
            .map_err(|_| lock_err("orchestrator"))?
            .cancel_queued_turn(&session_id, &item.queue_id)?;
        self.publish_native(DaemonEvent::QueueUpdated { session_id, queued });
        Ok(true)
    }

    /// 原生回合成功后按 `auto_checkpoint` 偏好捕获轮次 Checkpoint。
    ///
    /// 失败只记日志，不影响已完成回合的终态与后续排队。
    fn maybe_auto_checkpoint(&self, session: &SessionSummary, turn_index: u32) {
        let SessionTarget::Workspace { workspace_id } = &session.target else {
            return;
        };
        let Ok(preferences) = self.store.load_preferences() else {
            return;
        };
        if !preferences.auto_checkpoint {
            return;
        }
        let Some(data_dir) = self.data_dir.as_ref() else {
            return;
        };
        let state_directory = data_dir.join(super::GIT_STATE_DIR_NAME);
        if !state_directory.is_absolute() || !state_directory.is_dir() {
            return;
        }
        let Ok(root) = self.resolve_workspace_root(workspace_id) else {
            return;
        };
        let Ok(scope) =
            soxu_git::CheckpointScope::from_ids(workspace_id.clone(), session.session_id.clone())
        else {
            return;
        };
        let options = soxu_git::CheckpointOptions {
            state_directory,
            scope,
            turn_index,
            policy: soxu_git::CheckpointPolicy::default(),
        };
        #[cfg(all(test, any(windows, target_os = "linux")))]
        if let Some(hook) = self
            .auto_checkpoint_hook
            .lock()
            .ok()
            .and_then(|mut hook| hook.take())
        {
            hook();
        }
        let captured = super::run_git_plane(move |runtime| {
            let probe = super::discover_git_probe()?;
            runtime
                .block_on(probe.capture_checkpoint(&root, &options))
                .map_err(|error| {
                    ActionableError::new(
                        ErrorCode::InternalError,
                        "自动 Checkpoint 捕获失败",
                        "当前回合已完成，但未生成新的 Checkpoint",
                        "请稍后重试或关闭自动 Checkpoint 偏好",
                    )
                    .with_diagnostic(error.to_string())
                })
        });
        #[cfg(all(test, any(windows, target_os = "linux")))]
        let succeeded = captured.is_ok();
        match captured {
            Ok(record) => {
                if let Some(summary) = super::checkpoint_record_summary(&record) {
                    self.publish_native(DaemonEvent::CheckpointRecorded(summary));
                }
            }
            Err(error) => {
                tracing::warn!(
                    code = ?error.code,
                    summary = %error.summary_zh,
                    "自动 Checkpoint 捕获失败"
                );
            }
        }
        #[cfg(all(test, any(windows, target_os = "linux")))]
        if let Some(hook) = self
            .auto_checkpoint_done_hook
            .lock()
            .ok()
            .and_then(|mut hook| hook.take())
        {
            hook(succeeded);
        }
    }

    fn publish_native_failure(&self, session_id: &str, error: ActionableError) {
        self.publish_native(DaemonEvent::ErrorRaised {
            session_id: Some(session_id.to_owned()),
            error,
        });
    }

    fn record_target_bucket(&self, target: &SessionTarget, bucket: WorkspaceBucket) {
        if self.update_target_bucket(target, None, bucket).is_err() {
            tracing::warn!("无法更新原生回合所属目标的状态");
        }
    }

    fn publish_native(&self, event: DaemonEvent) {
        if self.emit(event).is_err() {
            tracing::warn!("无法记录原生回合事件");
        }
    }
}

fn turn_message(
    session: &SessionSummary,
    turn_index: u32,
    role: TurnMessageRole,
    author: &str,
    text: String,
) -> TurnMessageSnapshot {
    TurnMessageSnapshot {
        message_id: format!("msg_{}", Uuid::new_v4().simple()),
        session_id: session.session_id.clone(),
        turn_index,
        role,
        author: author.to_owned(),
        model_id: None,
        thinking: None,
        text,
        chips: Vec::new(),
        steer_badge: None,
        reasoning_duration_sec: None,
        reasoning_steps: Vec::new(),
        tools: Vec::new(),
        handoff_anchor: None,
        checkpoint: None,
        created_at: Utc::now(),
    }
}

fn thinking_arg(effort: ThinkingEffort) -> &'static str {
    match effort {
        ThinkingEffort::Low => "low",
        ThinkingEffort::Medium => "medium",
        ThinkingEffort::High => "high",
        ThinkingEffort::Xhigh => "xhigh",
        ThinkingEffort::Max => "max",
    }
}

fn submitted(session_id: String, queued_id: Option<String>) -> RpcResultData {
    RpcResultData::TurnSubmitted {
        session_id,
        lifecycle: TurnLifecycleState::Running,
        queued_id,
    }
}

fn invalid_directory() -> ActionableError {
    turn_error(
        ErrorCode::WorkspaceDamaged,
        "原生对话无法使用该工作目录",
        "请恢复快速对话目录或选择一个有效的本地绑定目录",
    )
}

fn turn_error(code: ErrorCode, summary: impl Into<String>, advice: &str) -> ActionableError {
    ActionableError::new(code, summary, "仅影响当前原生对话", advice)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn non_loopback_rejects_native_turns_even_before_session_lookup() {
        let state = Arc::new(
            DaemonState::open_with_environment(
                None,
                "http://localhost",
                true,
                soxu_magpie::EnvironmentMode::StandaloneNative,
            )
            .expect("非回环夹具")
            .with_native_driver_set(
                PathBuf::from("unused"),
                [(NativeCliKind::Codex, Err(DriverError::BinaryNotFound))],
            )
            .expect("驱动夹具"),
        );
        let error = state
            .dispatch_native(
                state.native_turns.as_ref().expect("运行时"),
                RpcCommand::SubmitTurn {
                    session_id: "unregistered".into(),
                    text: "fixture".into(),
                    chips: Vec::new(),
                    behavior: ActiveTurnBehavior::Queue,
                    handoff: None,
                    handoff_scope: None,
                },
            )
            .expect_err("非回环必须拒绝");
        assert_eq!(error.code, ErrorCode::Unauthorized);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn auto_checkpoint_preference_controls_capture_and_event() {
        use soxu_protocol::{
            ProjectSummary, SoxuPreferences, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
        };
        let dir = tempfile::tempdir().expect("夹具目录");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).expect("仓库目录");
        let program = soxu_git::GitProbe::discover()
            .expect("本机 Git")
            .program()
            .to_path_buf();
        let git = |args: &[&str]| {
            let output = std::process::Command::new(&program)
                .current_dir(&repo)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .args(args)
                .output()
                .expect("Git");
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "--initial-branch=main"]);
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "fixture@soxu.invalid"]);
        std::fs::write(repo.join("note.txt"), b"baseline\n").expect("写入夹具文件");
        git(&["add", "--", "."]);
        git(&["commit", "-m", "fixture"]);

        let data_dir = dir.path().join("data");
        let state =
            DaemonState::open(Some(&data_dir), "http://localhost", false).expect("打开守护进程");
        let workspace_id = "workspace:auto-checkpoint";
        state
            .upsert_project(ProjectSummary {
                project_id: "project:auto-checkpoint".to_owned(),
                name: "自动检查点夹具".to_owned(),
                display_path: "~/.auto-checkpoint".to_owned(),
                root_path: repo.to_string_lossy().into_owned(),
                is_git_repo: true,
                default_branch: Some("main".to_owned()),
                aggregated_bucket: WorkspaceBucket::Done,
                workspace_count: 1,
            })
            .expect("登记项目");
        state
            .upsert_workspace(WorkspaceSummary {
                workspace_id: workspace_id.to_owned(),
                project_id: "project:auto-checkpoint".to_owned(),
                project_name: "自动检查点夹具".to_owned(),
                display_path: repo.to_string_lossy().into_owned(),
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
            .expect("登记工作区");
        let session = SessionSummary {
            session_id: "sess_auto_checkpoint".to_owned(),
            target: SessionTarget::Workspace {
                workspace_id: workspace_id.to_owned(),
            },
            title: "自动检查点".to_owned(),
            agent_id: "codex".to_owned(),
            model_id: "codex-default".to_owned(),
            thinking: None,
            permission: PermissionLevel::ReadOnly,
            lifecycle: TurnLifecycleState::Idle,
            bucket: WorkspaceBucket::Done,
            archived: false,
            native_session_id: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let state_directory = data_dir.join(super::super::GIT_STATE_DIR_NAME);
        let mut events = state.subscribe_events();
        state.maybe_auto_checkpoint(&session, 1);
        let mut recorded = None;
        while let Ok(envelope) = events.try_recv() {
            if let DaemonEvent::CheckpointRecorded(summary) = envelope.payload {
                recorded = Some(summary);
            }
        }
        let summary = recorded.expect("默认偏好应触发自动 Checkpoint 事件");
        assert_eq!(summary.turn_index, 1);
        assert_eq!(summary.workspace_id, workspace_id);
        assert_eq!(summary.session_id, session.session_id);

        let listing =
            soxu_git::list_checkpoints(&state_directory, workspace_id, &session.session_id)
                .expect("列出 Checkpoint");
        assert_eq!(listing.records.len(), 1);

        let disabled = SoxuPreferences {
            auto_checkpoint: false,
            ..SoxuPreferences::default()
        };
        let response = state.handle_rpc(RpcRequest {
            request_id: "disable-auto-checkpoint".to_owned(),
            command: RpcCommand::UpdatePreferences(disabled),
        });
        assert!(response.ok);
        let mut events = state.subscribe_events();
        state.maybe_auto_checkpoint(&session, 2);
        assert!(events.try_recv().is_err(), "关闭偏好后不得捕获或广播");
        let listing =
            soxu_git::list_checkpoints(&state_directory, workspace_id, &session.session_id)
                .expect("列出 Checkpoint");
        assert_eq!(listing.records.len(), 1);
    }

    #[test]
    fn model_controls_require_live_gateway_and_fall_back_after_loss() {
        let state = DaemonState::open_with_environment(
            None,
            "http://localhost",
            false,
            soxu_magpie::EnvironmentMode::StandaloneNative,
        )
        .expect("隔离状态");
        let models = soxu_core::default_model_catalog();
        let route = models
            .iter()
            .find(|model| model.model_id == "group/gpt-6.2-astra")
            .expect("展示模型")
            .clone();
        let result = state.handle_rpc(RpcRequest {
            request_id: "fixture".into(),
            command: RpcCommand::CreateQuickChat {
                title: None,
                agent_id: "codex".into(),
                model_id: Some(route.model_id.clone()),
                thinking: Some(ThinkingEffort::High),
                permission: Some(PermissionLevel::ReadOnly),
            },
        });
        assert!(result.ok);
        let session = state.snapshot().expect("快照").sessions.remove(0);
        for live in [false, true, false] {
            let verified = [soxu_core::VerifiedGatewayRoute::new(
                "codex",
                route.model_id.clone(),
            )];
            state
                .orchestrator
                .lock()
                .expect("编排器")
                .sync_gateway_catalog(live.then(|| vec![route.clone()]), &verified);
            let mut notices = Vec::new();
            let (model, thinking) = state
                .native_model_controls(NativeAgent::Codex, &session, &mut notices)
                .expect("模型控制");
            assert_eq!(model.as_deref(), live.then_some(route.model_id.as_str()));
            assert_eq!(thinking, live.then_some(ThinkingEffort::High));
            assert_eq!(notices.is_empty(), live);
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn write_codex_stub(root: &std::path::Path) -> PathBuf {
        let script = root.join("auto-checkpoint-stub.cjs");
        std::fs::write(
            &script,
            br#"const fs = require('node:fs');
const emit = (value) => console.log(JSON.stringify(value));
if (process.platform === 'win32') {
    const path = require('node:path');
    if (!process.env.SystemRoot || !process.env.TEMP ||
        process.env.TMP !== process.env.TEMP ||
        fs.realpathSync(process.env.TEMP) !== fs.realpathSync(path.join(__dirname, 'tmp'))) process.exit(2);
}
fs.readFileSync(0, 'utf8');
emit({type: 'thread.started', thread_id: '11111111-2222-4333-8444-555555555555'});
emit({type: 'turn.started'});
emit({type: 'item.completed', item: {type: 'agent_message', text: 'ok'}});
emit({type: 'turn.completed', usage: {input_tokens: 1, output_tokens: 1, cached_input_tokens: 0}});
"#,
        )
        .expect("写入原生桩脚本");
        script
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn auto_checkpoint_test_state(root: &std::path::Path) -> (Arc<DaemonState>, PathBuf) {
        let data_dir = root.join("data");
        let script = write_codex_stub(root);
        let node = crate::antigravity::node_program().expect("定位测试 Node");
        let driver =
            NativeDriver::with_program(NativeCliKind::Codex, node, [script.as_os_str().to_owned()])
                .expect("配置原生桩驱动")
                .without_inherited_env();
        #[cfg(windows)]
        let driver = {
            // 仅补回 Node 在 Windows 上启动所需的系统变量，不继承用户配置与凭据。
            let mut driver = driver;
            for key in ["SystemRoot", "WINDIR", "SystemDrive", "COMSPEC", "PATHEXT"] {
                driver = driver.with_env(key, std::env::var_os(key));
            }
            let tmp = root.join("tmp");
            std::fs::create_dir(&tmp).expect("创建隔离临时目录");
            driver
                .with_env("TEMP", Some(tmp.clone().into_os_string()))
                .with_env("TMP", Some(tmp.into_os_string()))
        };
        let state = DaemonState::open(Some(&data_dir), "http://localhost", false)
            .expect("打开隔离守护进程")
            .with_native_driver_set(
                root.join("quick-chats"),
                [(NativeCliKind::Codex, Ok(driver))],
            )
            .expect("注入原生桩驱动");
        (Arc::new(state), data_dir)
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn register_auto_checkpoint_session(
        state: &DaemonState,
        repo: &std::path::Path,
        workspace_id: &str,
        session_id: &str,
    ) {
        use soxu_protocol::{
            ProjectSummary, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
        };
        state
            .upsert_project(ProjectSummary {
                project_id: "project:auto-checkpoint-bg".to_owned(),
                name: "自动检查点后台夹具".to_owned(),
                display_path: "~/.auto-checkpoint-bg".to_owned(),
                root_path: repo.to_string_lossy().into_owned(),
                is_git_repo: true,
                default_branch: Some("main".to_owned()),
                aggregated_bucket: WorkspaceBucket::Done,
                workspace_count: 1,
            })
            .expect("登记项目");
        state
            .upsert_workspace(WorkspaceSummary {
                workspace_id: workspace_id.to_owned(),
                project_id: "project:auto-checkpoint-bg".to_owned(),
                project_name: "自动检查点后台夹具".to_owned(),
                display_path: repo.to_string_lossy().into_owned(),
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
            .expect("登记工作区");
        state
            .store
            .upsert_session(&SessionSummary {
                session_id: session_id.to_owned(),
                target: SessionTarget::Workspace {
                    workspace_id: workspace_id.to_owned(),
                },
                title: "自动检查点后台".to_owned(),
                agent_id: "codex".to_owned(),
                model_id: "codex-default".to_owned(),
                thinking: None,
                permission: PermissionLevel::ReadOnly,
                lifecycle: TurnLifecycleState::Idle,
                bucket: WorkspaceBucket::Done,
                archived: false,
                native_session_id: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .expect("登记会话");
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn init_auto_checkpoint_repo(root: &std::path::Path) -> PathBuf {
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).expect("仓库目录");
        let program = soxu_git::GitProbe::discover()
            .expect("本机 Git")
            .program()
            .to_path_buf();
        let git = |args: &[&str]| {
            let output = std::process::Command::new(&program)
                .current_dir(&repo)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .args(args)
                .output()
                .expect("Git");
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "--initial-branch=main"]);
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "fixture@soxu.invalid"]);
        std::fs::write(repo.join("note.txt"), b"baseline\n").expect("写入夹具文件");
        git(&["add", "--", "."]);
        git(&["commit", "-m", "fixture"]);
        repo
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn submit_native_turn(state: &Arc<DaemonState>, session_id: &str) {
        let runtime = state.native_turns.as_ref().expect("原生运行时");
        state
            .dispatch_native(
                runtime,
                RpcCommand::SubmitTurn {
                    session_id: session_id.to_owned(),
                    text: "后台检查点".to_owned(),
                    chips: Vec::new(),
                    behavior: ActiveTurnBehavior::Queue,
                    handoff: None,
                    handoff_scope: None,
                },
            )
            .expect("提交原生回合");
    }

    #[cfg(any(windows, target_os = "linux"))]
    async fn wait_for_native_event(
        events: &mut tokio::sync::broadcast::Receiver<soxu_protocol::EventEnvelope<DaemonEvent>>,
        accept: impl Fn(&DaemonEvent) -> bool,
    ) {
        let mut last_event = None;
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let envelope = events.recv().await.expect("接收原生事件");
                if accept(&envelope.payload) {
                    if let DaemonEvent::SessionUpdated(session) = &envelope.payload {
                        assert_eq!(
                            session.bucket,
                            WorkspaceBucket::Done,
                            "原生回合必须成功结束，不能将失败终态误认为 Checkpoint 已触发：{session:?}"
                        );
                    }
                    break;
                }
                last_event = Some(envelope.payload);
            }
        })
        .await
        .unwrap_or_else(|error| panic!("原生事件未在期限内到达：{error}，最近事件：{last_event:?}"));
    }

    #[cfg(any(windows, target_os = "linux"))]
    async fn wait_for_channel<T: Send + 'static>(receiver: std::sync::mpsc::Receiver<T>) -> T {
        tokio::time::timeout(Duration::from_secs(10), async move {
            loop {
                match receiver.try_recv() {
                    Ok(value) => return value,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        panic!("同步通道在结果前断开")
                    }
                }
            }
        })
        .await
        .expect("同步结果应在期限内到达")
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[tokio::test]
    async fn auto_checkpoint_runs_after_lock_release_without_blocking_terminal_state() {
        let dir = tempfile::tempdir().expect("夹具目录");
        let repo = init_auto_checkpoint_repo(dir.path());
        let (state, data_dir) = auto_checkpoint_test_state(dir.path());
        register_auto_checkpoint_session(&state, &repo, "workspace:auto-bg", "sess_auto_bg");
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        state.install_auto_checkpoint_hooks(
            move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            },
            |_| {},
        );
        let mut events = state.subscribe_events();
        submit_native_turn(&state, "sess_auto_bg");
        wait_for_native_event(&mut events, |event| {
            matches!(event, DaemonEvent::SessionUpdated(session)
                if session.session_id == "sess_auto_bg"
                    && session.lifecycle == TurnLifecycleState::Idle)
        })
        .await;
        wait_for_channel(entered_rx).await;

        // 终态已落盘且活跃锁已释放，后台 Checkpoint 仍被测试钩子阻塞。
        let session = state
            .store
            .get_session("sess_auto_bg")
            .expect("读取会话")
            .expect("会话存在");
        assert_eq!(session.lifecycle, TurnLifecycleState::Idle);
        assert_eq!(session.bucket, WorkspaceBucket::Done);
        let runtime = state.native_turns.as_ref().expect("原生运行时");
        assert!(
            runtime.active.try_lock().is_ok(),
            "后台 Checkpoint 期间必须释放 runtime.active"
        );
        let state_directory = data_dir.join(super::super::GIT_STATE_DIR_NAME);
        assert!(
            soxu_git::list_checkpoints(&state_directory, "workspace:auto-bg", "sess_auto_bg")
                .map(|listing| listing.records.is_empty())
                .unwrap_or(true),
            "后台 Checkpoint 尚未放行时不得提前落盘"
        );
        drop(release_tx);
        wait_for_native_event(&mut events, |event| {
            matches!(event, DaemonEvent::CheckpointRecorded(summary)
                if summary.session_id == "sess_auto_bg")
        })
        .await;
        let listing =
            soxu_git::list_checkpoints(&state_directory, "workspace:auto-bg", "sess_auto_bg")
                .expect("列出 Checkpoint");
        assert_eq!(listing.records.len(), 1);
        state.clear_auto_checkpoint_hooks();
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[tokio::test]
    async fn auto_checkpoint_failure_is_isolated_from_terminal_state_and_next_turn() {
        let dir = tempfile::tempdir().expect("夹具目录");
        let repo = dir.path().join("not-a-git-repo");
        std::fs::create_dir_all(&repo).expect("非 Git 目录");
        let (state, _data_dir) = auto_checkpoint_test_state(dir.path());
        register_auto_checkpoint_session(&state, &repo, "workspace:auto-fail", "sess_auto_fail");
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        state.install_auto_checkpoint_hooks(
            move || {},
            move |succeeded| {
                let _ = done_tx.send(succeeded);
            },
        );
        let mut events = state.subscribe_events();
        submit_native_turn(&state, "sess_auto_fail");
        wait_for_native_event(&mut events, |event| {
            matches!(event, DaemonEvent::SessionUpdated(session)
                if session.session_id == "sess_auto_fail"
                    && session.lifecycle == TurnLifecycleState::Idle)
        })
        .await;
        assert!(
            !wait_for_channel(done_rx).await,
            "非 Git 工作区的自动 Checkpoint 必须失败"
        );
        let session = state
            .store
            .get_session("sess_auto_fail")
            .expect("读取会话")
            .expect("会话存在");
        assert_eq!(session.lifecycle, TurnLifecycleState::Idle);
        assert_eq!(session.bucket, WorkspaceBucket::Done);
        let runtime = state.native_turns.as_ref().expect("原生运行时");
        assert!(runtime.active.try_lock().is_ok());

        // 失败不得阻断下一轮终态推进或污染会话。
        state.clear_auto_checkpoint_hooks();
        let (second_done_tx, second_done_rx) = std::sync::mpsc::channel();
        state.install_auto_checkpoint_hooks(
            move || {},
            move |succeeded| {
                let _ = second_done_tx.send(succeeded);
            },
        );
        submit_native_turn(&state, "sess_auto_fail");
        wait_for_native_event(&mut events, |event| {
            matches!(event, DaemonEvent::SessionUpdated(session)
                if session.session_id == "sess_auto_fail"
                    && session.lifecycle == TurnLifecycleState::Idle)
        })
        .await;
        assert!(!wait_for_channel(second_done_rx).await);
        state.clear_auto_checkpoint_hooks();
        let session = state
            .store
            .get_session("sess_auto_fail")
            .expect("读取会话")
            .expect("会话存在");
        assert_eq!(session.lifecycle, TurnLifecycleState::Idle);
        assert!(
            state
                .list_session_messages("sess_auto_fail")
                .expect("读取消息")
                .len()
                >= 4
        );
    }
}
