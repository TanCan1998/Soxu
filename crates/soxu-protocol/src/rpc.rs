//! 守护进程 HTTP/WebSocket RPC 握手、全量快照与指令契约。

use crate::capabilities::{
    AgentCapabilityDescriptor, DaemonFeatureSet, LostControlNotice, ModelDescriptor, ThinkingEffort,
};
use crate::diagnostics::{
    EnvironmentDiagnostics, ListNativeHistoryRequest, NativeHistoryActionRequest,
    NativeHistoryListed,
};
use crate::domain::{
    ActiveTurnBehavior, ApprovalAuditRecord, ApprovalItemSnapshot, ApprovalResolutionKind,
    ComposerChip, DraftSnapshot, HandoffScopeOptions, HandoffSelection, PendingUserInputAnswer,
    PendingUserInputRequest, PermissionLevel, ProjectSummary, QuickChatSummary, SessionSummary,
    SessionTarget, SubagentSummary, TurnLifecycleState, WorkspaceSummary,
};
use crate::error::ActionableError;
use crate::events::{DaemonEvent, EventEnvelope};
use crate::git_ops::{
    CheckpointDiffCompareRequest, CheckpointDiffCompareResult, CommitApprovalTicket,
    CommitPlanPreview, CommitPreviewRequest, DiffReviewPayload, GitOperationRecord,
    GitOperationStatusQuery, ListCheckpointsRequest, ListCheckpointsResult, ReadDiffReviewRequest,
    RewindApprovalTicket, RewindPlanPreview, RewindPreviewRequest, WorkspaceDiffRequest,
    WorkspaceDiffResult, WorkspaceFileTreeRequest, WorkspaceFileTreeResult,
};
use crate::pairing::{
    ClaimPairingRequest, ClaimPairingResponse, PairedDeviceSummary, PairingCodeSnapshot,
    PairingOfferPayload, PairingTransportMode,
};
use crate::preferences::SoxuPreferences;
use crate::pty::{
    ClosePtyRequest, OpenPtyRequest, PtyCommand, PtyCommandResult, ResizePtyRequest,
    WritePtyRequest,
};
use crate::schedules::{
    CreateScheduleRequest, DeleteScheduleRequest, ListSchedulesRequest, PauseScheduleRequest,
    ScheduleCommand, ScheduleCommandResult, TriggerScheduleRequest, UpdateScheduleRequest,
};
use crate::scripts::{
    InspectScriptRequest, ListScriptsRequest, RunScriptRequest, ScriptCommand, ScriptCommandResult,
    StopScriptRequest,
};
use crate::symbols::{WorkspaceSymbolsRequest, WorkspaceSymbolsResult};
use serde::{Deserialize, Serialize};

/// 守护进程健康状态快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthSnapshot {
    pub status: String,
    pub daemon_version: String,
    pub protocol_version: u32,
    pub magpie_detected: bool,
}

/// 接入守护进程的客户端类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Desktop,
    MobilePwa,
    Cli,
}

/// WebSocket 建连握手请求（携带断线追平游标 `after_seq`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientHello {
    pub client_kind: ClientKind,
    pub client_version: String,
    pub protocol_version: u32,
    pub after_seq: Option<u64>,
    pub device_id: Option<String>,
}

/// 守护进程建连响应及当前全局快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerHello {
    pub daemon_version: String,
    pub daemon_fingerprint: String,
    pub protocol_version: u32,
    pub magpie_detected: bool,
    /// 本端已声明的能力位集合（缺省关闭）。
    ///
    /// 旧版守护进程不下发该字段（`None`），客户端必须按「能力不可用」处理：
    /// 不得仅凭连接成功就发新能力位的命令，也不得沿用上一次连接的结论（重连即清缓存）。
    /// 新增可选字段，保持协议 v1 线缆兼容。
    #[serde(default)]
    pub capabilities: Option<DaemonFeatureSet>,
    /// 本次快照对应的固定事件头部 `H`（快照读取完成后确定）。
    ///
    /// 客户端必须以此为基线：只应用 `seq > H` 的帧，且不得先用 `latest_seq` 抢跑游标。
    /// 旧版守护进程不下发该字段（`None`），新版客户端据此回退到 `latest_seq`
    /// 并提示追平状态可能不完整。新增可选字段，保持协议 v1 线缆兼容。
    #[serde(default)]
    pub snapshot_seq: Option<u64>,
    pub latest_seq: u64,
    pub snapshot: StateSnapshot,
}

/// 桌面与移动端首屏渲染所需的无阻塞内存全量快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StateSnapshot {
    pub projects: Vec<ProjectSummary>,
    pub workspaces: Vec<WorkspaceSummary>,
    pub quick_chats: Vec<QuickChatSummary>,
    pub sessions: Vec<SessionSummary>,
    pub pending_approvals: Vec<ApprovalItemSnapshot>,
    pub pending_inputs: Vec<PendingUserInputRequest>,
    pub subagents: Vec<SubagentSummary>,
    pub agents: Vec<AgentCapabilityDescriptor>,
    pub models: Vec<ModelDescriptor>,
    pub preferences: SoxuPreferences,
    pub paired_devices: Vec<PairedDeviceSummary>,
}

/// 客户端发往 Daemon 的 RPC 命令。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum RpcCommand {
    GetStateSnapshot,
    /// 只读获取环境状态，需要 `environment_diagnostics`。
    GetEnvironmentDiagnostics,
    /// 只读列出原生会话元数据，需要 `native_history_listing`。
    ListNativeHistory(ListNativeHistoryRequest),
    /// 基于脱敏历史条目恢复原生会话，需要 `native_history_actions`。
    ResumeNativeHistory(NativeHistoryActionRequest),
    /// 基于脱敏历史条目分叉原生会话，需要 `native_history_actions`。
    ForkNativeHistory(NativeHistoryActionRequest),
    CatchUpEvents {
        after_seq: u64,
        limit: Option<u32>,
    },
    CreateQuickChat {
        title: Option<String>,
        agent_id: String,
        model_id: Option<String>,
        permission: Option<PermissionLevel>,
        thinking: Option<ThinkingEffort>,
    },
    CreateSession {
        target: SessionTarget,
        title: Option<String>,
        agent_id: String,
        model_id: Option<String>,
        permission: Option<PermissionLevel>,
        thinking: Option<ThinkingEffort>,
    },
    ArchiveTarget {
        target: SessionTarget,
        archived: bool,
    },
    SubmitTurn {
        session_id: String,
        text: String,
        chips: Vec<ComposerChip>,
        behavior: ActiveTurnBehavior,
        handoff: Option<HandoffSelection>,
        handoff_scope: Option<HandoffScopeOptions>,
    },
    PromoteQueuedTurn {
        session_id: String,
        queue_id: String,
        target_behavior: ActiveTurnBehavior,
    },
    CancelQueuedTurn {
        session_id: String,
        queue_id: String,
    },
    StopTurn {
        session_id: String,
    },
    SwitchSessionCapabilities {
        session_id: String,
        agent_id: String,
        model_id: Option<String>,
        permission: Option<PermissionLevel>,
        thinking: Option<ThinkingEffort>,
        behavior: ActiveTurnBehavior,
    },
    SaveDraft(DraftSnapshot),
    ResolveApproval {
        approval_id: String,
        resolution: ApprovalResolutionKind,
        guidance_note: Option<String>,
        resolved_by: String,
    },
    SubmitUserInput(PendingUserInputAnswer),
    DetachSubagent {
        subagent_id: String,
    },
    UpdatePreferences(SoxuPreferences),
    CreatePairingOffer {
        transport: PairingTransportMode,
    },
    ClaimPairing(ClaimPairingRequest),
    RevokePairedDevice {
        device_id: String,
    },
    ListCheckpoints(ListCheckpointsRequest),
    CompareCheckpoints(CheckpointDiffCompareRequest),
    PreviewRewind(RewindPreviewRequest),
    ExecuteRewind(RewindApprovalTicket),
    PreviewStructuredCommit(CommitPreviewRequest),
    ExecuteStructuredCommit(CommitApprovalTicket),
    GetGitOperationStatus(GitOperationStatusQuery),
    // 右栏工作区 Diff / 文件树（#311）：三个只读加法命令，由 `workspace_diff`
    // 与 `workspace_file_tree` 能力位门控，未声明时 fail-closed 回 `Unsupported`。
    GetWorkspaceDiff(WorkspaceDiffRequest),
    ReadDiffReview(ReadDiffReviewRequest),
    ListWorkspaceFiles(WorkspaceFileTreeRequest),
    /// 工作区只读符号检索；需客户端已协商 `workspace_symbols` 能力。
    ListWorkspaceSymbols(WorkspaceSymbolsRequest),
    // 工作区注册写入口（#322）：两个 v1 加法命令，由 `workspace_registry` 能力位门控，
    // 未声明时 fail-closed 回 `Unsupported`。协议版本不提升。
    /// 打开（或重新打开）一个本地目录作为工作区；同一规范化路径幂等返回既有行。
    ///
    /// `label` 为可选展示标签：缺失时按 `None` 解析（旧构造器不必填），线缆上按既有
    /// 可选字段风格显式写 `null`。`label` 不参与身份派生，同名目录不同标签仍是同一行。
    OpenWorkspace {
        path: String,
        #[serde(default)]
        label: Option<String>,
    },
    /// 移除工作区注册记录；项目下已无工作区时一并清理项目行。
    ForgetWorkspace {
        workspace_id: String,
    },
    // M6 传输层：受管脚本、Schedules & Heartbeats、受控 PTY。
    // 载荷一律直接复用 `scripts` / `schedules` / `pty` 域类型，本层不新增字段。
    ListScripts(ListScriptsRequest),
    RunScript(RunScriptRequest),
    StopScript(StopScriptRequest),
    InspectScript(InspectScriptRequest),
    ListSchedules(ListSchedulesRequest),
    CreateSchedule(CreateScheduleRequest),
    UpdateSchedule(UpdateScheduleRequest),
    /// 停用或恢复调度：`paused = true` 停用，`false` 恢复。
    DisableSchedule(PauseScheduleRequest),
    DeleteSchedule(DeleteScheduleRequest),
    TriggerSchedule(TriggerScheduleRequest),
    OpenPty(OpenPtyRequest),
    WritePty(WritePtyRequest),
    ResizePty(ResizePtyRequest),
    ClosePty(ClosePtyRequest),
}

impl RpcCommand {
    /// 把 M6 传输变体折叠回域命令枚举，供守护进程接线时 1:1 转发。
    ///
    /// 非 M6 命令返回 `None`；本方法不解释、不改写任何字段，也不做出能力位判定
    /// （是否允许执行由守护进程按 `DaemonFeatureSet` 判定，未声明即回 `ErrorCode::Unsupported`）。
    #[must_use]
    pub fn into_domain_command(self) -> Option<RpcDomainCommand> {
        match self {
            Self::ListScripts(request) => {
                Some(RpcDomainCommand::Script(ScriptCommand::List(request)))
            }
            Self::RunScript(request) => Some(RpcDomainCommand::Script(ScriptCommand::Run(request))),
            Self::StopScript(request) => {
                Some(RpcDomainCommand::Script(ScriptCommand::Stop(request)))
            }
            Self::InspectScript(request) => {
                Some(RpcDomainCommand::Script(ScriptCommand::Inspect(request)))
            }
            Self::ListSchedules(request) => {
                Some(RpcDomainCommand::Schedule(ScheduleCommand::List(request)))
            }
            Self::CreateSchedule(request) => {
                Some(RpcDomainCommand::Schedule(ScheduleCommand::Create(request)))
            }
            Self::UpdateSchedule(request) => {
                Some(RpcDomainCommand::Schedule(ScheduleCommand::Update(request)))
            }
            Self::DisableSchedule(request) => {
                Some(RpcDomainCommand::Schedule(ScheduleCommand::Pause(request)))
            }
            Self::DeleteSchedule(request) => {
                Some(RpcDomainCommand::Schedule(ScheduleCommand::Delete(request)))
            }
            Self::TriggerSchedule(request) => Some(RpcDomainCommand::Schedule(
                ScheduleCommand::TriggerNow(request),
            )),
            Self::OpenPty(request) => Some(RpcDomainCommand::Pty(PtyCommand::Open(request))),
            Self::WritePty(request) => Some(RpcDomainCommand::Pty(PtyCommand::Write(request))),
            Self::ResizePty(request) => Some(RpcDomainCommand::Pty(PtyCommand::Resize(request))),
            Self::ClosePty(request) => Some(RpcDomainCommand::Pty(PtyCommand::Close(request))),
            _ => None,
        }
    }
}

/// 守护进程内部消费的 M6 域命令：由 [`RpcCommand::into_domain_command`] 折叠产生。
///
/// 三个域各自已有独立的请求/结果/事件枚举（`ScriptCommand` / `ScheduleCommand` / `PtyCommand`），
/// 本枚举只承担「全局 RPC 变体 → 域命令」的一次映射，不引入新的线缆形状。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcDomainCommand {
    Script(ScriptCommand),
    Schedule(ScheduleCommand),
    Pty(PtyCommand),
}

/// 带请求关联 ID 的 RPC 请求信封。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcRequest {
    pub request_id: String,
    pub command: RpcCommand,
}

/// RPC 成功返回值变体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum RpcResultData {
    Ack,
    StateSnapshot(StateSnapshot),
    EnvironmentDiagnostics(EnvironmentDiagnostics),
    NativeHistoryListed(NativeHistoryListed),
    Events {
        events: Vec<EventEnvelope<DaemonEvent>>,
        /// 持久化日志头 `H`：`seq > H` 的写入交由广播补发。
        latest_seq: u64,
        /// 当前可返回的最早 `seq`。
        ///
        /// 空日志为 `latest_seq + 1`；有留存行时等于当前最早保留 `seq`。
        /// 旧版守护进程不下发该字段时为 `0`（哨兵值「未知」，真实取值恒 `>= 1`），
        /// 新增可选字段，保持协议 v1 线缆兼容。
        #[serde(default)]
        earliest_seq: u64,
        /// 请求游标早于裁剪边界而被钳制时，返回**原请求值**；未钳制为 `null`。
        ///
        /// 钳制本身是既有语义（快照先行保证不丢状态），本字段只让客户端区分
        /// 「正常连续续读」与「真实断档后需重取快照」。
        #[serde(default)]
        clamped_from: Option<u64>,
        /// 便捷布尔，**严格等于** `clamped_from.is_some()`。
        ///
        /// 由守护进程在同一处派生，客户端不得自行推断而引入双源漂移。
        #[serde(default)]
        truncated: bool,
    },
    QuickChatCreated(QuickChatSummary),
    SessionCreated(SessionSummary),
    CapabilitiesSwitched {
        session: SessionSummary,
        lost_controls: Vec<LostControlNotice>,
    },
    TurnSubmitted {
        session_id: String,
        lifecycle: TurnLifecycleState,
        queued_id: Option<String>,
    },
    ApprovalResolved(ApprovalAuditRecord),
    SubagentDetached(SessionSummary),
    PreferencesUpdated(SoxuPreferences),
    PairingOfferCreated {
        offer: PairingOfferPayload,
        code: PairingCodeSnapshot,
    },
    PairingClaimed(ClaimPairingResponse),
    CheckpointsListed(ListCheckpointsResult),
    CheckpointsCompared(CheckpointDiffCompareResult),
    RewindPreviewed(RewindPlanPreview),
    RewindExecuted(GitOperationRecord),
    StructuredCommitPreviewed(CommitPlanPreview),
    StructuredCommitExecuted(GitOperationRecord),
    GitOperationStatus(GitOperationRecord),
    /// 工作区 Diff 文件清单；需客户端已协商 `workspace_diff` 能力。
    WorkspaceDiff(WorkspaceDiffResult),
    /// 单文件 unified patch；需客户端已协商 `workspace_diff` 能力。
    DiffReview(DiffReviewPayload),
    /// 工作区文件清单；需客户端已协商 `workspace_file_tree` 能力。
    WorkspaceFileTree(WorkspaceFileTreeResult),
    /// 打开/重新打开工作区后的权威摘要；需客户端已协商 `workspace_registry` 能力。
    WorkspaceOpened(WorkspaceSummary),
    /// 脚本域结果；需客户端已协商 `managed_scripts` 能力。
    ManagedScript(ScriptCommandResult),
    /// 调度域结果；需客户端已协商 `schedules` 或 `heartbeats` 能力。
    Schedule(ScheduleCommandResult),
    /// 受控 PTY 域结果；需客户端已协商 `controlled_pty` 能力。
    ControlledPty(PtyCommandResult),
    /// 原生历史恢复或分叉后的会话摘要；需客户端已协商 `native_history_actions` 能力。
    NativeHistoryActioned(SessionSummary),
    /// 工作区只读符号检索结果；需客户端已协商 `workspace_symbols` 能力。
    WorkspaceSymbols(WorkspaceSymbolsResult),
}

/// RPC 响应信封。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcResponse {
    pub request_id: String,
    pub ok: bool,
    pub result: Option<RpcResultData>,
    pub error: Option<ActionableError>,
}

impl RpcResponse {
    #[must_use]
    pub fn ok(request_id: impl Into<String>, result: RpcResultData) -> Self {
        Self {
            request_id: request_id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    #[must_use]
    pub fn err(request_id: impl Into<String>, error: ActionableError) -> Self {
        Self {
            request_id: request_id.into(),
            ok: false,
            result: None,
            error: Some(error),
        }
    }
}
