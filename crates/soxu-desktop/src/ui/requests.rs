//! UI 侧「在途请求登记」：把后台回来的请求结局精确分派回发起它的控件。
//!
//! 设计约束（Soxu #306）：
//! - **不悬空**：每个 `begin` 都必须有且只有一次 `resolve`；断线时用
//!   [`RequestTracker::resolve_many`] 按后台给出的 ID 集合一次性收口；
//! - **不猜**：未知 `request_id`（例如已被收口的后到响应）一律忽略并计数，
//!   绝不把上一个请求的结局套到当前控件上；
//! - 纯内存、无 I/O、无时钟，可在无 GPU 环境下完整单测。

use crate::daemon::RequestOutcome;
use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use crate::right_panel::DiffBase;
use crate::ui::interrupt::InterruptRequest;
use soxu_protocol::{
    ActiveTurnBehavior, ApprovalResolutionKind, ComposerChip, PermissionLevel, QueuedMessageItem,
};
use std::collections::BTreeMap;

/// 一次 UI 请求的语义种类（决定结局回到哪个控件、Toast 用什么标题）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PendingRequestKind {
    /// 左栏 `+` 新建快速对话。
    CreateQuickChat,
    /// 新建工作区/Worktree 会话。
    CreateSession,
    /// 下发偏好（在线权威落库）。
    UpdatePreferences,
    /// 列出当前工作区调度。
    ListSchedules,
    /// 归档或恢复目标。
    Archive,
    /// 取消注册工作区。
    ForgetWorkspace,
    /// 子代理独立成页签。
    DetachSubagent,
    /// 主动重取首屏快照。
    GetStateSnapshot,
    /// 提交新回合或运行中的 Queue/Steer/Interrupt。
    SubmitTurn,
    /// 停止当前回合。
    StopTurn,
    /// 切换当前会话权限/模型能力。
    SwitchSessionCapabilities,
    /// 取消队列条目（可回填为草稿）。
    CancelQueuedTurn,
    /// 将队列条目提级为 Steer/Interrupt。
    PromoteQueuedTurn,
    /// 提交审批决议。
    ResolveApproval,
    /// 提交结构化提问回答。
    SubmitUserInput,
    /// 工作区 Diff 文件清单（#308 只读）。
    WorkspaceDiff,
    /// 单文件统一补丁（#308 只读）。
    DiffReview,
    /// 工作区文件清单（#308 只读）。
    WorkspaceFiles,
    /// 会话检查点清单（#359 只读）。
    CheckpointsList,
    /// 检查点对比概览（#359 只读）。
    CheckpointsCompare,
    /// 受管脚本清单（#308 只读）。
    ScriptsList,
    /// 启动脚本（#308）。
    ScriptRun,
    /// 停止脚本（#308）。
    ScriptStop,
    /// 打开终端会话（#308）。
    PtyOpen,
    /// 脚本详情查询（#308 只读）。
    ScriptInspect,
    /// 终端尺寸调整（#308）。
    PtyResize,
    /// 写入终端输入 / 关闭会话（#308，无成功 Toast）。
    PtyWrite,
    /// 打开（或重新打开）一个本地 Git 仓库目录作为工作区（#322）。
    OpenWorkspace,
    /// 本机启动环境与 Magpie 路由只读诊断（#359 E2）。
    EnvironmentDiagnostics,
    /// 本机原生 CLI 历史会话只读清单（#359 E2）。
    NativeHistory,
    /// 工作区只读符号检索（输入舱 `#`，Phase 2-B）。
    WorkspaceSymbols,
    /// 原生会话恢复（Phase 2-B）。
    NativeHistoryResume,
    /// 原生会话分叉（Phase 2-B）。
    NativeHistoryFork,
    /// 回退候选检查点清单（#359 E2，与 E1 的 `ListCheckpoints` 语义分开）。
    RewindCheckpoints,
    /// 回退计划预演（#359 E2）。
    RewindPreview,
    /// 回退执行（携带审批票据，不携带新计划）（#359 E2）。
    RewindExecute,
    /// 结构化提交预演（#359 E2）。
    CommitPreview,
    /// 结构化提交执行（携带审批票据）（#359 E2）。
    CommitExecute,
    /// 写操作状态回查。
    GitOperationStatus,
    /// 生成一次性扫码配对载荷与 6 位动态码（#359 E2）。
    PairingOffer,
    /// 手输凭据认领配对。
    ClaimPairing,
    /// 吊销单台已配对设备（#359 E2）。
    PairingRevoke,
    /// 新建调度定义（#359 E2）。
    ScheduleCreate,
    /// 调度停用/恢复、删除、立即运行（#359 E2）。
    ScheduleAction,
    /// 其他（保留扩展点，仍会得到明确失败）。
    Other,
}

/// 调度写动作（不含新建，新建走 [`PendingRequestKind::ScheduleCreate`]）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScheduleWriteAction {
    /// 停用或恢复。
    Pause,
    /// 删除定义。
    Delete,
    /// 立即运行一次。
    Trigger,
    /// 编辑已有定义（名称/节奏/参数）。
    Update,
}

impl PendingRequestKind {
    /// 成功 Toast 文案。
    pub const fn success_label(self) -> LocalizedStr {
        match self {
            Self::CreateQuickChat => e2::QUICK_CHAT_CREATED,
            Self::CreateSession => e2::SESSION_CREATED,
            Self::UpdatePreferences => crate::i18n::text::PREF_SAVED,
            Self::ListSchedules => crate::i18n::text::shell::SCHEDULES_LOADED,
            Self::Archive => crate::i18n::text::ARCHIVE_UPDATED,
            Self::ForgetWorkspace => crate::i18n::text::FORGET_DONE,
            Self::DetachSubagent => crate::i18n::text::DETACH_DONE,
            Self::GetStateSnapshot => e2::WORKBENCH_REFRESHED,
            Self::SubmitTurn => e2::TURN_SUBMITTED,
            Self::StopTurn => e2::TURN_STOP_REQUESTED,
            Self::SwitchSessionCapabilities => e2::SESSION_CAPABILITIES_CHANGED,
            Self::CancelQueuedTurn => e2::QUEUED_MESSAGE_CANCELLED,
            Self::PromoteQueuedTurn => e2::QUEUED_MESSAGE_PROMOTED,
            Self::ResolveApproval => e2::APPROVAL_SUBMITTED,
            Self::SubmitUserInput => e2::USER_INPUT_SUBMITTED,
            Self::WorkspaceDiff => e2::DIFF_LIST_REFRESHED,
            Self::DiffReview => e2::DIFF_PATCH_LOADED,
            Self::WorkspaceFiles => e2::FILES_LOADED,
            Self::CheckpointsList => crate::i18n::right_panel_text::CHECKPOINTS_LISTED,
            Self::CheckpointsCompare => crate::i18n::right_panel_text::CHECKPOINTS_COMPARED,
            Self::ScriptsList => e2::SCRIPTS_REFRESHED,
            Self::ScriptRun => e2::SCRIPT_RUN_REQUESTED,
            Self::ScriptStop => e2::SCRIPT_STOP_REQUESTED,
            Self::PtyOpen => e2::TERMINAL_OPENED,
            Self::ScriptInspect => e2::SCRIPT_STATUS_LOADED,
            Self::PtyResize => e2::TERMINAL_RESIZED,
            Self::PtyWrite => e2::TERMINAL_INPUT_SENT,
            Self::OpenWorkspace => e2::WORKSPACE_OPENED,
            Self::EnvironmentDiagnostics => e2::DIAGNOSTICS_REFRESHED,
            Self::NativeHistory => e2::HISTORY_LOADED,
            Self::WorkspaceSymbols => {
                crate::i18n::LocalizedStr::new("composer.autocomplete.hashTitle")
            }
            Self::NativeHistoryResume => crate::i18n::LocalizedStr::new("history.action_resumed"),
            Self::NativeHistoryFork => crate::i18n::LocalizedStr::new("history.action_forked"),
            Self::RewindCheckpoints => e2::CHECKPOINTS_LOADED,
            Self::RewindPreview => e2::REWIND_PLAN_CREATED,
            Self::RewindExecute => e2::REWIND_EXECUTED,
            Self::CommitPreview => e2::COMMIT_PLAN_CREATED,
            Self::CommitExecute => e2::COMMIT_EXECUTED,
            Self::GitOperationStatus => e2::GIT_STATUS_LOADED,
            Self::PairingOffer => e2::PAIRING_OFFER_CREATED,
            Self::ClaimPairing => e2::PAIRING_CLAIMED,
            Self::PairingRevoke => e2::DEVICE_REVOKE_DONE,
            Self::ScheduleCreate => e2::SCHEDULE_CREATED,
            Self::ScheduleAction => e2::SCHEDULE_UPDATED,
            Self::Other => e2::RPC_COMPLETED,
        }
    }

    /// 失败 Toast 标题（细节文案由 `ActionableError.summary_zh` 提供）。
    pub const fn failure_title(self) -> LocalizedStr {
        match self {
            Self::CreateQuickChat => e2::QUICK_CHAT_CREATE_FAILED,
            Self::CreateSession => e2::SESSION_CREATE_FAILED,
            Self::UpdatePreferences => crate::i18n::text::PREF_SAVE_FAILED,
            Self::ListSchedules => crate::i18n::text::shell::SCHEDULES_LOAD_FAILED,
            Self::Archive => crate::i18n::text::ARCHIVE_FAILED,
            Self::ForgetWorkspace => crate::i18n::text::FORGET_FAILED,
            Self::DetachSubagent => crate::i18n::text::DETACH_FAILED,
            Self::GetStateSnapshot => e2::WORKBENCH_REFRESH_FAILED,
            Self::SubmitTurn => e2::TURN_SUBMIT_FAILED,
            Self::StopTurn => e2::TURN_STOP_FAILED,
            Self::SwitchSessionCapabilities => e2::SESSION_CAPABILITIES_FAILED,
            Self::CancelQueuedTurn => e2::QUEUED_MESSAGE_CANCEL_FAILED,
            Self::PromoteQueuedTurn => e2::QUEUED_MESSAGE_PROMOTE_FAILED,
            Self::ResolveApproval => e2::APPROVAL_SUBMIT_FAILED,
            Self::SubmitUserInput => e2::USER_INPUT_SUBMIT_FAILED,
            Self::WorkspaceDiff => e2::DIFF_LIST_REFRESH_FAILED,
            Self::DiffReview => e2::DIFF_PATCH_LOAD_FAILED,
            Self::WorkspaceFiles => e2::FILES_LOAD_FAILED,
            Self::CheckpointsList => crate::i18n::right_panel_text::CHECKPOINTS_LIST_FAILED,
            Self::CheckpointsCompare => crate::i18n::right_panel_text::CHECKPOINTS_COMPARE_FAILED,
            Self::ScriptsList => e2::SCRIPTS_REFRESH_FAILED,
            Self::ScriptRun => e2::SCRIPT_RUN_FAILED,
            Self::ScriptStop => e2::SCRIPT_STOP_FAILED,
            Self::PtyOpen => e2::TERMINAL_OPEN_FAILED,
            Self::ScriptInspect => e2::SCRIPT_STATUS_LOAD_FAILED,
            Self::PtyResize => e2::TERMINAL_RESIZE_FAILED,
            Self::PtyWrite => e2::TERMINAL_OPERATION_FAILED,
            Self::OpenWorkspace => e2::WORKSPACE_OPEN_FAILED,
            Self::EnvironmentDiagnostics => e2::DIAGNOSTICS_REFRESH_FAILED,
            Self::NativeHistory => e2::HISTORY_LOAD_FAILED,
            Self::WorkspaceSymbols => {
                crate::i18n::LocalizedStr::new("composer.autocomplete.hashFailed")
            }
            Self::NativeHistoryResume | Self::NativeHistoryFork => {
                crate::i18n::LocalizedStr::new("history.action_failed")
            }
            Self::RewindCheckpoints => e2::CHECKPOINTS_LOAD_FAILED,
            Self::RewindPreview => e2::REWIND_PLAN_FAILED,
            Self::RewindExecute => e2::REWIND_EXECUTE_FAILED,
            Self::CommitPreview => e2::COMMIT_PLAN_FAILED,
            Self::CommitExecute => e2::COMMIT_EXECUTE_FAILED,
            Self::GitOperationStatus => e2::GIT_STATUS_FAILED,
            Self::PairingOffer => e2::PAIRING_OFFER_FAILED,
            Self::ClaimPairing => e2::PAIRING_CLAIM_FAILED,
            Self::PairingRevoke => e2::DEVICE_REVOKE_FAILED,
            Self::ScheduleCreate => e2::SCHEDULE_CREATE_FAILED,
            Self::ScheduleAction => e2::SCHEDULE_UPDATE_FAILED,
            Self::Other => e2::RPC_FAILED,
        }
    }
}

/// 请求发起时捕获的回滚上下文。
///
/// 这里只保存协议字段与不可变快照，不持有 GPUI `Context`/`Window`。
/// 成功与失败都必须由壳层按该上下文分派，避免把结果套到后来的操作上。
#[derive(Clone, Debug, PartialEq)]
pub enum RequestContext {
    /// 空态首条消息，关联建聊及后续提交两次 RPC。
    QuickChatFirstMessage,
    /// 回填或回滚偏好时核对请求版本，避免覆盖较新的用户操作。
    Preferences {
        previous: Box<soxu_protocol::SoxuPreferences>,
        requested: Box<soxu_protocol::SoxuPreferences>,
    },
    /// 将调度列表绑定到发起请求时的工作区与列表代次。
    Schedules {
        workspace_id: String,
        generation: u64,
    },
    /// 归档/恢复一个目标。
    Archive {
        target: soxu_protocol::SessionTarget,
        archived: bool,
    },
    /// 取消注册工作区（不级联删除会话）。
    ForgetWorkspace { workspace_id: String },
    /// 把子代理独立成页签。
    DetachSubagent { subagent_id: String },
    /// 提交的草稿原文与投递方式。
    SubmitTurn {
        session_id: String,
        text: String,
        chips: Vec<ComposerChip>,
        behavior: ActiveTurnBehavior,
    },
    /// 停止当前回合。
    StopTurn { session_id: String },
    /// 为运行中打断先停止回合，待空闲后自动发送原始内容。
    InterruptStop { request: InterruptRequest },
    /// 权限切换的旧值与请求值。
    PermissionSwitch {
        session_id: String,
        requested: PermissionLevel,
        previous: PermissionLevel,
    },
    /// 取消队列条目时记录原位置与原条目。
    CancelQueued {
        session_id: String,
        index: usize,
        item: QueuedMessageItem,
        refill: bool,
    },
    /// 提级前保存整张队列，失败时由服务端事件重新对齐。
    PromoteQueued {
        session_id: String,
        queue: Vec<QueuedMessageItem>,
    },
    /// 审批决议。
    ResolveApproval {
        approval_id: String,
        action: ApprovalResolutionKind,
        guidance_note: Option<String>,
    },
    /// 结构化提问请求。
    SubmitUserInput { request_id: String },
    /// 工作区 Diff 清单：工作区/会话/基准与握手代次（陈旧响应回校验）。
    DiffList {
        workspace_id: String,
        session_id: String,
        base: DiffBase,
        generation: u64,
    },
    /// 单文件审阅：基准 + 路径（与 request_id 构成三元组）。
    DiffReview {
        workspace_id: String,
        session_id: String,
        base: DiffBase,
        path: String,
        generation: u64,
    },
    /// 目录清单：前缀（`""` 为根）。
    DirectoryListing {
        workspace_id: String,
        prefix: String,
    },
    /// 检查点清单：工作区 + 会话（陈旧响应回校验）。
    CheckpointList {
        workspace_id: String,
        session_id: String,
        generation: u64,
    },
    /// 检查点对比：端点 ID 对（陈旧响应回校验）。
    CheckpointCompare {
        workspace_id: String,
        session_id: String,
        generation: u64,
        from: String,
        to: String,
    },
    /// 脚本清单：工作区（陈旧响应回校验）。
    ScriptList { workspace_id: String },
    /// 脚本启动/停止：脚本标识（结果用于覆盖乐观态）。
    ScriptAction { script_id: String },
    /// 终端打开：会话键（结果绑定到该会话视图，避免串台）。
    PtyOpen { session_id: String },
    /// 终端写入/关闭：会话键（失败要落到该会话视图）。
    PtyWrite { session_id: String },
    /// 脚本详情：运行 ID（`request_id` + run_id 构成陈旧判定）。
    ScriptInspect { run_id: String },
    /// 终端尺寸：会话键（失败要落回该会话视图）。
    PtyResize { session_id: String },
    /// 打开工作区：用户选中的绝对路径（Toast 与陈旧判定用）。
    OpenWorkspace { path: String },
    /// 原生历史清单：发起时的过滤词（陈旧响应回校验）。
    NativeHistory { query: String },
    /// 工作区符号检索：工作区、查询词与输入代次（陈旧响应回校验）。
    WorkspaceSymbols {
        workspace_id: String,
        query: String,
        generation: u64,
    },
    /// 原生历史动作：条目、动作种类与握手代次（陈旧响应回校验）。
    NativeHistoryAction {
        workspace_id: Option<String>,
        entry_id: String,
        action: NativeHistoryAction,
        generation: u64,
    },
    /// 环境诊断：仅接受发起该请求的连接代次返回的结局。
    EnvironmentDiagnostics { generation: u64, periodic: bool },
    /// 回退候选清单：工作区/会话二元组（陈旧响应回校验）。
    RewindCheckpoints {
        workspace_id: String,
        session_id: String,
        generation: u64,
    },
    /// 回退预演：发起时的检查点与动作（计划只能回填给同一个目标）。
    RewindPreview {
        workspace_id: String,
        session_id: String,
        action: soxu_protocol::RewindTargetAction,
        revision: u64,
        generation: u64,
    },
    /// 回退执行：预演的 `operation_id` 与计划摘要（票据只能用于同一计划）。
    RewindExecute {
        workspace_id: String,
        session_id: String,
        operation_id: String,
        plan_digest: String,
        generation: u64,
    },
    /// 提交预演：发起时的消息与文件集合（计划只能回填给同一草稿）。
    CommitPreview {
        workspace_id: String,
        message: String,
        selected_paths: Vec<String>,
        revision: u64,
        generation: u64,
    },
    /// 提交执行：预演的 `operation_id` 与计划摘要。
    CommitExecute {
        workspace_id: String,
        operation_id: String,
        plan_digest: String,
        generation: u64,
    },
    /// 按操作标识回查写入结果，不重发写操作。
    GitOperationStatus {
        query: soxu_protocol::GitOperationStatusQuery,
        generation: u64,
        revision: u64,
    },
    /// 配对载荷：发起时的传输模式。
    PairingOffer {
        transport: soxu_protocol::PairingTransportMode,
        generation: u64,
    },
    /// 手输认领：发起时的传输模式与凭据种类（不回显明文凭据）。
    ClaimPairing {
        transport: soxu_protocol::PairingTransportMode,
        credential_kind: ClaimCredentialKind,
    },
    /// 吊销设备：目标设备标识（失败要落到同一行）。
    PairingRevoke { device_id: String },
    /// 调度写动作：工作区与目标定义（结局只回填这一行）。
    ScheduleAction {
        workspace_id: String,
        schedule_id: String,
        action: ScheduleWriteAction,
    },
    /// 新建调度：发起时的工作区（结局只回填该工作区看板）。
    ScheduleCreate { workspace_id: String },
}

/// 原生历史写动作种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeHistoryAction {
    /// 原位恢复既有会话。
    Resume,
    /// 以新会话分叉。
    Fork,
}

/// 认领凭据种类（只用于回执文案，不保存明文）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimCredentialKind {
    /// `#offer=` 一次性令牌。
    OfferToken,
    /// 6 位数字码。
    SixDigitCode,
}

/// 一次结局分派：把后台的 `request_id` 还原为 UI 语义。
#[derive(Clone, Debug, PartialEq)]
pub struct RequestResolution {
    /// 原始请求 ID（证据与日志用）。
    pub request_id: String,
    /// 发起的控件语义。
    pub kind: PendingRequestKind,
    /// 回滚/成功分派所需的上下文（基础请求为 `None`）。
    pub context: Option<RequestContext>,
    /// 后台给出的最终结局。
    pub outcome: RequestOutcome,
}

#[derive(Clone, Debug, PartialEq)]
struct PendingRequest {
    kind: PendingRequestKind,
    context: Option<RequestContext>,
}

/// 在途请求登记表。
#[derive(Debug, Default)]
pub struct RequestTracker {
    pending: BTreeMap<String, PendingRequest>,
    /// 未知 ID 的忽略计数（诊断：说明结局早于登记或已收口）。
    ignored: u64,
}

impl RequestTracker {
    /// 空登记表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一个刚发出的请求。
    pub fn begin(&mut self, request_id: impl Into<String>, kind: PendingRequestKind) {
        self.begin_with_context(request_id, kind, None);
    }

    /// 登记一个带成功/失败回滚上下文的请求。
    pub fn begin_with_context(
        &mut self,
        request_id: impl Into<String>,
        kind: PendingRequestKind,
        context: Option<RequestContext>,
    ) {
        self.pending
            .insert(request_id.into(), PendingRequest { kind, context });
    }

    /// 结算单个请求；未知 ID 返回 `None` 并记入忽略计数。
    pub fn resolve(
        &mut self,
        request_id: &str,
        outcome: RequestOutcome,
    ) -> Option<RequestResolution> {
        let Some(pending) = self.pending.remove(request_id) else {
            self.ignored = self.ignored.saturating_add(1);
            return None;
        };
        Some(RequestResolution {
            request_id: request_id.to_owned(),
            kind: pending.kind,
            context: pending.context,
            outcome,
        })
    }

    /// 按后台给出的 ID 集合批量结算（断线、重连、连接关闭）。
    pub fn resolve_many(
        &mut self,
        request_ids: &[String],
        outcome: RequestOutcome,
    ) -> Vec<RequestResolution> {
        let mut resolved = Vec::with_capacity(request_ids.len());
        for request_id in request_ids {
            // 同一结局可复制给多个请求；未登记的 ID 仍按未知处理。
            if let Some(resolution) = self.resolve(request_id, outcome.clone()) {
                resolved.push(resolution);
            }
        }
        resolved
    }

    /// 收口全部在途请求（例如连接句柄被整体释放）。
    ///
    /// 返回的 ID 集合按字典序稳定排序，便于测试断言与证据复现。
    pub fn drain_all(&mut self, reason: &str) -> Vec<RequestResolution> {
        let ids: Vec<String> = self.pending.keys().cloned().collect();
        let outcome = crate::daemon::transport_outcome(
            e2::requests_interrupted_source(reason.to_owned()),
            crate::i18n::LocalizedSource::from_localized(e2::RPC_INTERRUPTED_HINT),
        );
        self.resolve_many(&ids, outcome)
    }

    /// 登记的请求语义（测试与状态栏诊断用）。
    pub fn kind_of(&self, request_id: &str) -> Option<PendingRequestKind> {
        self.pending.get(request_id).map(|pending| pending.kind)
    }

    /// 登记的回滚上下文（测试与诊断用）。
    pub fn context_of(&self, request_id: &str) -> Option<&RequestContext> {
        self.pending
            .get(request_id)
            .and_then(|pending| pending.context.as_ref())
    }

    /// 在途请求数。
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// 是否没有在途请求。
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// 被忽略的未知 ID 计数。
    pub fn ignored(&self) -> u64 {
        self.ignored
    }
}

#[cfg(test)]
mod tests;
