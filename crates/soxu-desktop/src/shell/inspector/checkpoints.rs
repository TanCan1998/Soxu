//! 检查点清单与对比请求（`ListCheckpoints` / `CompareCheckpoints`）。
//!
//! 与 Diff 清单分离：检查点必须绑定 `workspace + session`，响应还要再比一次请求 ID
//! 与端点对，避免迟到的对比结果把新基准覆盖回旧态。

use crate::shell::*;

impl WorkbenchShell {
    /// 检查点清单（`ListCheckpoints`）：Diff 页签需要基准候选时拉一次。
    ///
    /// 能力/工作区/会话三重门控都落到 Diff 状态机的可执行降级态，不伪造空清单。
    pub(in crate::shell) fn request_checkpoints(&mut self, cx: &mut Context<Self>) {
        use crate::i18n::right_panel_text as cp;
        use crate::right_panel::CheckpointListState;
        let gate = if !self.daemon.status.supports(DaemonFeature::WorkspaceDiff) {
            Some((
                cp::CHECKPOINTS_UNAVAILABLE,
                cp::CHECKPOINTS_UNAVAILABLE_HINT,
            ))
        } else {
            match self.active_workspace_scope() {
                None => Some((
                    crate::i18n::text::shell::NO_WORKSPACE,
                    cp::CHECKPOINTS_WORKSPACE_REQUIRED,
                )),
                Some((_, session_id)) if session_id.is_empty() => Some((
                    crate::i18n::text::shell::CHECKPOINT_SESSION_REQUIRED,
                    crate::i18n::text::shell::DIFF_CHECKPOINT_HINT,
                )),
                Some(_) => None,
            }
        };
        if let Some((summary, remediation)) = gate {
            self.state.right_panel.diff.fail_checkpoints(
                None,
                None,
                CheckpointListState::Unavailable {
                    summary: summary.to_owned(),
                    remediation: remediation.to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some((workspace_id, session_id)) = self.active_workspace_scope() else {
            return;
        };
        let command = RpcCommand::ListCheckpoints(soxu_protocol::ListCheckpointsRequest {
            workspace_id: workspace_id.clone(),
            session_id: session_id.clone(),
        });
        let scope = (workspace_id.clone(), session_id.clone());
        let context = RequestContext::CheckpointList {
            workspace_id,
            session_id,
        };
        self.state
            .right_panel
            .diff
            .begin_checkpoints(None, Some(&scope));
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::CheckpointsList, command, context, cx)
        {
            self.state
                .right_panel
                .diff
                .begin_checkpoints(Some(request_id), Some(&scope));
        }
        cx.notify();
    }

    /// 检查点对比概览（`CompareCheckpoints`）：两端都必须是已发布检查点。
    ///
    /// 只用于工具栏下方的一行概览，不覆盖工作树 Diff 清单（两种基准语义不同）。
    pub(in crate::shell) fn request_checkpoint_compare(
        &mut self,
        from: String,
        to: String,
        cx: &mut Context<Self>,
    ) {
        use crate::i18n::right_panel_text as cp;
        let Some((workspace_id, session_id)) = self
            .active_workspace_scope()
            .filter(|(_, session_id)| !session_id.is_empty())
        else {
            let message = if self.active_workspace_id().is_some() {
                cp::CP_MISSING_SESSION
            } else {
                cp::CP_MISSING_WORKSPACE
            };
            self.state.right_panel.diff.fail_compare(message.to_owned());
            cx.notify();
            return;
        };
        self.state.right_panel.diff.compare_request = Some((from.clone(), to.clone()));
        use soxu_protocol::{CheckpointBaseline, CheckpointDiffCompareRequest, CheckpointId};
        let endpoint = |id: &str| CheckpointBaseline::Checkpoint {
            checkpoint_id: CheckpointId(id.to_owned()),
        };
        let command = RpcCommand::CompareCheckpoints(CheckpointDiffCompareRequest {
            workspace_id: workspace_id.clone(),
            session_id: session_id.clone(),
            from: endpoint(&from),
            to: endpoint(&to),
        });
        let context = RequestContext::CheckpointCompare {
            workspace_id,
            session_id,
            from: from.clone(),
            to: to.clone(),
        };
        self.state.right_panel.diff.compare = crate::right_panel::diff::CheckpointCompareState {
            loading: true,
            endpoints: Some((from.clone(), to.clone())),
            ..crate::right_panel::diff::CheckpointCompareState::default()
        };
        if let Some(request_id) = self.send_inspector_request(
            PendingRequestKind::CheckpointsCompare,
            command,
            context,
            cx,
        ) {
            self.state.right_panel.diff.compare.token = Some(request_id);
        }
        cx.notify();
    }

    /// 检查点清单响应是否已不属于当前作用域（换工作区、换会话或重新拉过清单）。
    pub(in crate::shell) fn checkpoint_failure_is_stale(
        &self,
        context: &RequestContext,
        request_id: Option<&str>,
    ) -> bool {
        let diff = &self.state.right_panel.diff;
        let session = self.active_workspace_session().map(|(_, session)| session);
        super::helpers::checkpoint_request_is_stale(
            context,
            self.active_workspace_id().as_deref(),
            session.as_deref(),
            diff.checkpoint_scope.as_ref(),
        ) || request_id.is_some_and(|id| diff.checkpoint_token.as_deref() != Some(id))
    }
}
