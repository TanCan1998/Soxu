//! 浮层请求构建：把域状态与输入控件收敛成「一次带上下文的 RPC」。

use soxu_protocol::{
    CheckpointId, CommitApprovalTicket, CommitPreviewRequest, ListNativeHistoryRequest,
    RewindApprovalTicket, RewindPreviewRequest, RewindTargetAction, RewindWorktreeTarget, RpcCommand,
};

use super::data::Load;
use super::OverlayHost;
use crate::ui::requests::{PendingRequestKind, RequestContext};

/// 一次待发出的请求。
pub(super) type Planned = (PendingRequestKind, RpcCommand, RequestContext);

impl OverlayHost {

    /// 提交预演请求；门禁不通过时返回 `None`（控件本身已禁用）。
    pub(super) fn commit_preview_request(&self, cx: &gpui::App) -> Option<Planned> {
        if !self.commit.can_preview() {
            return None;
        }
        let workspace_id = self.commit.workspace_id.clone()?;
        let summary = self.fields.commit_summary.read(cx).text().trim().to_owned();
        let scope = self.fields.commit_scope.read(cx).text().trim().to_owned();
        let draft = self.commit.draft_with(&summary, &scope);
        if !draft.gate().all_ok() {
            return None;
        }
        let selected_paths = self.commit.selected_paths();
        let message = draft.message();
        Some((
            PendingRequestKind::CommitPreview,
            RpcCommand::PreviewStructuredCommit(CommitPreviewRequest {
                workspace_id: workspace_id.clone(),
                selected_paths: selected_paths.clone(),
                message: message.clone(),
            }),
            RequestContext::CommitPreview {
                workspace_id,
                message,
                selected_paths,
            },
        ))
    }

    /// 提交执行请求：只接受服务端预演返回的票据字段。
    pub(super) fn commit_execute_request(&self) -> Option<Planned> {
        let Load::Ready(plan) = &self.commit.preview else {
            return None;
        };
        let workspace_id = plan.workspace_id.clone();
        let ticket = CommitApprovalTicket {
            operation_id: plan.operation_id.clone(),
            workspace_id: workspace_id.clone(),
            selected_paths: plan.selected_paths.clone(),
            plan_digest: plan.plan_digest.clone(),
            idempotency_key: format!("commit-{}", plan.operation_id.0),
            expires_at: plan.expires_at,
        };
        Some((
            PendingRequestKind::CommitExecute,
            RpcCommand::ExecuteStructuredCommit(ticket),
            RequestContext::CommitExecute {
                workspace_id,
                operation_id: plan.operation_id.0.clone(),
                plan_digest: plan.plan_digest.clone(),
            },
        ))
    }

    /// 回退预演请求（恢复工作树到选中检查点）。
    pub(super) fn rewind_preview_request(&self) -> Option<Planned> {
        if !self.rewind.can_preview() {
            return None;
        }
        let workspace_id = self.rewind.workspace_id.clone()?;
        let session_id = self.rewind.session_id.clone()?;
        let checkpoint_id = self.rewind.selected.clone()?;
        Some((
            PendingRequestKind::RewindPreview,
            RpcCommand::PreviewRewind(RewindPreviewRequest {
                workspace_id: workspace_id.clone(),
                session_id: session_id.clone(),
                actions: vec![RewindTargetAction::RestoreWorktree {
                    target: RewindWorktreeTarget::Checkpoint {
                        checkpoint_id: CheckpointId(checkpoint_id.clone()),
                    },
                }],
            }),
            RequestContext::RewindPreview {
                workspace_id,
                session_id,
                checkpoint_id,
            },
        ))
    }

    /// 回退执行请求：票据字段原样取自预演计划。
    pub(super) fn rewind_execute_request(&self) -> Option<Planned> {
        let Load::Ready(plan) = &self.rewind.preview else {
            return None;
        };
        let session_id = plan.session_id.clone();
        let ticket = RewindApprovalTicket {
            operation_id: plan.operation_id.clone(),
            workspace_id: plan.workspace_id.clone(),
            session_id: session_id.clone(),
            approved_actions: plan.actions.clone(),
            plan_digest: plan.plan_digest.clone(),
            idempotency_key: format!("rewind-{}", plan.operation_id.0),
            expires_at: plan.expires_at,
        };
        Some((
            PendingRequestKind::RewindExecute,
            RpcCommand::ExecuteRewind(ticket),
            RequestContext::RewindExecute {
                workspace_id: plan.workspace_id.clone(),
                operation_id: plan.operation_id.0.clone(),
                plan_digest: plan.plan_digest.clone(),
            },
        ))
    }

    /// 原生历史请求（`agent` 为空表示全部 CLI）。
    pub(super) fn history_request(&mut self, agent: Option<String>) -> Option<Planned> {
        let query = agent.clone().unwrap_or_default();
        if self.inspector.history.is_loading() {
            return None;
        }
        self.inspector.history = Load::Loading;
        self.inspector.history_query.clone_from(&query);
        Some((
            PendingRequestKind::NativeHistory,
            RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
                agent_id: agent,
                limit: Some(50),
                query: None,
            }),
            RequestContext::NativeHistory { query },
        ))
    }

    /// 强制重扫环境诊断。
    pub(super) fn diagnostics_request(&mut self) -> Planned {
        self.inspector.rescan_diagnostics();
        (
            PendingRequestKind::EnvironmentDiagnostics,
            RpcCommand::GetEnvironmentDiagnostics,
            RequestContext::EnvironmentDiagnostics,
        )
    }
}
