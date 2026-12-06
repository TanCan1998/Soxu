//! UI 侧「在途请求登记」：把后台回来的请求结局精确分派回发起它的控件。
//!
//! 设计约束（Soxu #306）：
//! - **不悬空**：每个 `begin` 都必须有且只有一次 `resolve`；断线时用
//!   [`RequestTracker::resolve_many`] 按后台给出的 ID 集合一次性收口；
//! - **不猜**：未知 `request_id`（例如已被收口的后到响应）一律忽略并计数，
//!   绝不把上一个请求的结局套到当前控件上；
//! - 纯内存、无 I/O、无时钟，可在无 GPU 环境下完整单测。

use std::collections::BTreeMap;

use crate::daemon::{RequestOutcome, transport_error};
use crate::right_panel::DiffBase;
use crate::ui::interrupt::InterruptRequest;
use soxu_protocol::{
    ActiveTurnBehavior, ApprovalResolutionKind, ComposerChip, PermissionLevel, QueuedMessageItem,
};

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
    /// 生成一次性扫码配对载荷与 6 位动态码（#359 E2）。
    PairingOffer,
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
}

impl PendingRequestKind {
    /// 成功 Toast 文案。
    pub const fn success_label(self) -> &'static str {
        match self {
            Self::CreateQuickChat => "已新建快速对话",
            Self::CreateSession => "已新建会话",
            Self::UpdatePreferences => crate::i18n::text::PREF_SAVED,
            Self::ListSchedules => crate::i18n::text::shell::SCHEDULES_LOADED,
            Self::Archive => crate::i18n::text::ARCHIVE_UPDATED,
            Self::ForgetWorkspace => crate::i18n::text::FORGET_DONE,
            Self::DetachSubagent => crate::i18n::text::DETACH_DONE,
            Self::GetStateSnapshot => "已刷新工作台状态",
            Self::SubmitTurn => "指令已交给守护进程",
            Self::StopTurn => "已请求停止当前回合",
            Self::SwitchSessionCapabilities => "会话能力已切换",
            Self::CancelQueuedTurn => "已取消待发任务",
            Self::PromoteQueuedTurn => "待发任务已提级",
            Self::ResolveApproval => "审批决议已提交",
            Self::SubmitUserInput => "结构化回答已提交",
            Self::WorkspaceDiff => "变更清单已刷新",
            Self::DiffReview => "文件补丁已读取",
            Self::WorkspaceFiles => "文件清单已加载",
            Self::ScriptsList => "脚本清单已刷新",
            Self::ScriptRun => "脚本启动请求已提交",
            Self::ScriptStop => "脚本停止请求已提交",
            Self::PtyOpen => "终端会话已建立",
            Self::ScriptInspect => "脚本详情已读取",
            Self::PtyResize => "终端尺寸已同步",
            Self::PtyWrite => "终端输入已投递",
            Self::OpenWorkspace => "工作区已打开",
            Self::EnvironmentDiagnostics => "启动环境诊断已刷新",
            Self::NativeHistory => "原生历史已读取",
            Self::RewindCheckpoints => "检查点清单已加载",
            Self::RewindPreview => "回退计划已生成",
            Self::RewindExecute => "回退已执行",
            Self::CommitPreview => "提交计划已生成",
            Self::CommitExecute => "提交已执行",
            Self::PairingOffer => "配对载荷已生成",
            Self::PairingRevoke => "设备已吊销",
            Self::ScheduleCreate => "调度已创建",
            Self::ScheduleAction => "调度已更新",
            Self::Other => "请求已完成",
        }
    }

    /// 失败 Toast 标题（细节文案由 `ActionableError.summary_zh` 提供）。
    pub const fn failure_title(self) -> &'static str {
        match self {
            Self::CreateQuickChat => "新建快速对话失败",
            Self::CreateSession => "新建会话失败",
            Self::UpdatePreferences => crate::i18n::text::PREF_SAVE_FAILED,
            Self::ListSchedules => crate::i18n::text::shell::SCHEDULES_LOAD_FAILED,
            Self::Archive => crate::i18n::text::ARCHIVE_FAILED,
            Self::ForgetWorkspace => crate::i18n::text::FORGET_FAILED,
            Self::DetachSubagent => crate::i18n::text::DETACH_FAILED,
            Self::GetStateSnapshot => "刷新工作台状态失败",
            Self::SubmitTurn => "指令提交失败",
            Self::StopTurn => "停止回合失败",
            Self::SwitchSessionCapabilities => "切换会话能力失败",
            Self::CancelQueuedTurn => "取消待发任务失败",
            Self::PromoteQueuedTurn => "提级待发任务失败",
            Self::ResolveApproval => "提交审批决议失败",
            Self::SubmitUserInput => "提交结构化回答失败",
            Self::WorkspaceDiff => "刷新变更清单失败",
            Self::DiffReview => "读取文件补丁失败",
            Self::WorkspaceFiles => "加载文件清单失败",
            Self::ScriptsList => "读取脚本清单失败",
            Self::ScriptRun => "启动脚本失败",
            Self::ScriptStop => "停止脚本失败",
            Self::PtyOpen => "打开终端失败",
            Self::ScriptInspect => "读取脚本详情失败",
            Self::PtyResize => "调整终端尺寸失败",
            Self::PtyWrite => "终端操作失败",
            Self::OpenWorkspace => "打开工作区失败",
            Self::EnvironmentDiagnostics => "读取启动环境诊断失败",
            Self::NativeHistory => "读取原生历史失败",
            Self::RewindCheckpoints => "加载检查点失败",
            Self::RewindPreview => "生成回退计划失败",
            Self::RewindExecute => "执行回退失败",
            Self::CommitPreview => "生成提交计划失败",
            Self::CommitExecute => "执行提交失败",
            Self::PairingOffer => "生成配对载荷失败",
            Self::PairingRevoke => "吊销设备失败",
            Self::ScheduleCreate => "创建调度失败",
            Self::ScheduleAction => "更新调度失败",
            Self::Other => "请求失败",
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
    /// 将调度列表绑定到发起请求时的工作区。
    Schedules { workspace_id: String },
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
    /// 工作区 Diff 清单：工作区/会话/基准三元组（陈旧响应回校验）。
    DiffList {
        workspace_id: String,
        session_id: String,
        base: DiffBase,
    },
    /// 单文件审阅：基准 + 路径（与 request_id 构成三元组）。
    DiffReview {
        workspace_id: String,
        session_id: String,
        base: DiffBase,
        path: String,
    },
    /// 目录清单：前缀（`""` 为根）。
    DirectoryListing {
        workspace_id: String,
        prefix: String,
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
    /// 环境诊断（无参数，保留变体以便结局回填）。
    EnvironmentDiagnostics,
    /// 回退候选清单：工作区/会话二元组（陈旧响应回校验）。
    RewindCheckpoints {
        workspace_id: String,
        session_id: String,
    },
    /// 回退预演：发起时的检查点与动作（计划只能回填给同一个目标）。
    RewindPreview {
        workspace_id: String,
        session_id: String,
        checkpoint_id: String,
    },
    /// 回退执行：预演的 `operation_id` 与计划摘要（票据只能用于同一计划）。
    RewindExecute {
        workspace_id: String,
        operation_id: String,
        plan_digest: String,
    },
    /// 提交预演：发起时的消息与文件集合（计划只能回填给同一草稿）。
    CommitPreview {
        workspace_id: String,
        message: String,
        selected_paths: Vec<String>,
    },
    /// 提交执行：预演的 `operation_id` 与计划摘要。
    CommitExecute {
        workspace_id: String,
        operation_id: String,
        plan_digest: String,
    },
    /// 配对载荷：发起时的传输模式。
    PairingOffer { transport: soxu_protocol::PairingTransportMode },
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
        let outcome = RequestOutcome::Transport(Box::new(transport_error(
            format!("在途请求已中止：{reason}"),
            "等待连接恢复后重试；界面不会把这些请求显示为已完成",
        )));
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
mod tests {
    use super::*;
    use chrono::Utc;
    use soxu_protocol::{
        ActionableError, ComposerChipKind, ErrorCode, QueuedMessageItem, RpcResultData,
    };

    fn failed(summary: &str) -> RequestOutcome {
        RequestOutcome::Failed(Box::new(ActionableError::new(
            ErrorCode::InternalError,
            summary,
            "本次操作未生效",
            "重试一次",
        )))
    }

    #[test]
    fn resolve_returns_kind_and_removes_entry() {
        let mut tracker = RequestTracker::new();
        tracker.begin("desktop-rpc-1", PendingRequestKind::CreateQuickChat);
        assert_eq!(tracker.len(), 1);

        let resolution = tracker
            .resolve(
                "desktop-rpc-1",
                RequestOutcome::Ok(Box::new(RpcResultData::Ack)),
            )
            .expect("已登记的请求必须能结算");
        assert_eq!(resolution.kind, PendingRequestKind::CreateQuickChat);
        assert!(resolution.outcome.is_ok());
        assert!(tracker.is_empty());
        assert_eq!(tracker.ignored(), 0);
    }

    #[test]
    fn unknown_request_id_is_ignored_and_counted() {
        let mut tracker = RequestTracker::new();
        tracker.begin("desktop-rpc-1", PendingRequestKind::Other);

        assert!(tracker.resolve("desktop-rpc-9", failed("x")).is_none());
        assert_eq!(tracker.ignored(), 1);
        assert_eq!(tracker.len(), 1, "未知 ID 不得影响已登记请求");

        // 同一 ID 只结算一次。
        assert!(tracker.resolve("desktop-rpc-1", failed("x")).is_some());
        assert!(tracker.resolve("desktop-rpc-1", failed("x")).is_none());
        assert_eq!(tracker.ignored(), 2);
    }

    #[test]
    fn resolve_many_fails_every_listed_request_once() {
        let mut tracker = RequestTracker::new();
        for (id, kind) in [
            ("desktop-rpc-1", PendingRequestKind::CreateQuickChat),
            ("desktop-rpc-2", PendingRequestKind::GetStateSnapshot),
            ("desktop-rpc-3", PendingRequestKind::CreateSession),
        ] {
            tracker.begin(id, kind);
        }

        let ids = vec![
            "desktop-rpc-1".to_string(),
            "desktop-rpc-2".to_string(),
            "desktop-rpc-3".to_string(),
            "desktop-rpc-404".to_string(),
        ];
        let resolved = tracker.resolve_many(&ids, failed("连接中断"));
        assert_eq!(resolved.len(), 3, "只有已登记的 ID 会被结算");
        let kinds: Vec<PendingRequestKind> = resolved.iter().map(|r| r.kind).collect();
        assert_eq!(
            kinds,
            vec![
                PendingRequestKind::CreateQuickChat,
                PendingRequestKind::GetStateSnapshot,
                PendingRequestKind::CreateSession,
            ]
        );
        assert!(tracker.is_empty());
        assert_eq!(tracker.ignored(), 1, "未登记的 ID 记入忽略计数");
        for resolution in resolved {
            let error = resolution.outcome.error().expect("断线必须是失败结局");
            assert!(!error.remediation_zh.is_empty());
        }
    }

    #[test]
    fn drain_all_clears_pending_with_actionable_error() {
        let mut tracker = RequestTracker::new();
        tracker.begin("desktop-rpc-1", PendingRequestKind::Other);
        tracker.begin("desktop-rpc-2", PendingRequestKind::Other);

        let drained = tracker.drain_all("应用窗口已关闭");
        assert_eq!(drained.len(), 2);
        assert!(tracker.is_empty());
        for resolution in drained {
            let error = resolution.outcome.error().expect("必须给出失败");
            assert!(error.summary_zh.contains("应用窗口已关闭"));
            assert!(!error.remediation_zh.is_empty());
        }
    }

    #[test]
    fn labels_are_never_empty() {
        for kind in [
            PendingRequestKind::CreateQuickChat,
            PendingRequestKind::CreateSession,
            PendingRequestKind::GetStateSnapshot,
            PendingRequestKind::Other,
        ] {
            assert!(!kind.success_label().is_empty());
            assert!(!kind.failure_title().is_empty());
        }
    }

    #[test]
    fn write_contexts_survive_until_their_own_request_resolves() {
        let item = QueuedMessageItem {
            queue_id: "q1".to_owned(),
            session_id: "s1".to_owned(),
            text: "稍后再发".to_owned(),
            chips: vec![ComposerChip {
                id: "chip-1".to_owned(),
                kind: ComposerChipKind::File,
                label: "main.rs".to_owned(),
                path_or_ref: Some("src/main.rs".to_owned()),
                target_agent: None,
                target_model: None,
                target_thinking: None,
            }],
            behavior: ActiveTurnBehavior::Queue,
            created_at: Utc::now(),
        };
        let context = RequestContext::CancelQueued {
            session_id: "s1".to_owned(),
            index: 2,
            item: item.clone(),
            refill: true,
        };
        let mut tracker = RequestTracker::new();
        tracker.begin_with_context(
            "desktop-rpc-write",
            PendingRequestKind::CancelQueuedTurn,
            Some(context.clone()),
        );
        tracker.begin(
            "desktop-rpc-unrelated",
            PendingRequestKind::GetStateSnapshot,
        );

        assert_eq!(
            tracker.context_of("desktop-rpc-write"),
            Some(&context),
            "请求发起时的回滚上下文必须保持原样"
        );
        assert!(tracker.context_of("desktop-rpc-unrelated").is_none());

        let resolution = tracker
            .resolve("desktop-rpc-write", failed("队列取消失败"))
            .expect("已登记请求应恰好结算一次");
        assert_eq!(resolution.kind, PendingRequestKind::CancelQueuedTurn);
        assert_eq!(resolution.context, Some(context));
        assert_eq!(tracker.len(), 1, "不同请求的上下文不得串扰");
        assert_eq!(
            tracker.kind_of("desktop-rpc-unrelated"),
            Some(PendingRequestKind::GetStateSnapshot)
        );
    }

    #[test]
    fn permission_and_approval_contexts_keep_rollback_inputs() {
        let mut tracker = RequestTracker::new();
        tracker.begin_with_context(
            "permission",
            PendingRequestKind::SwitchSessionCapabilities,
            Some(RequestContext::PermissionSwitch {
                session_id: "s1".to_owned(),
                requested: PermissionLevel::ReadOnly,
                previous: PermissionLevel::Ask,
            }),
        );
        tracker.begin_with_context(
            "approval",
            PendingRequestKind::ResolveApproval,
            Some(RequestContext::ResolveApproval {
                approval_id: "a1".to_owned(),
                action: ApprovalResolutionKind::RejectWithGuidance,
                guidance_note: Some("改用只读命令".to_owned()),
            }),
        );
        tracker.begin_with_context(
            "input",
            PendingRequestKind::SubmitUserInput,
            Some(RequestContext::SubmitUserInput {
                request_id: "ask-1".to_owned(),
            }),
        );

        assert!(matches!(
            tracker.context_of("permission"),
            Some(RequestContext::PermissionSwitch {
                requested: PermissionLevel::ReadOnly,
                previous: PermissionLevel::Ask,
                ..
            })
        ));
        assert!(matches!(
            tracker.context_of("approval"),
            Some(RequestContext::ResolveApproval {
                action: ApprovalResolutionKind::RejectWithGuidance,
                guidance_note: Some(note),
                ..
            }) if note == "改用只读命令"
        ));
        assert_eq!(
            tracker.context_of("input"),
            Some(&RequestContext::SubmitUserInput {
                request_id: "ask-1".to_owned(),
            })
        );
    }
}
