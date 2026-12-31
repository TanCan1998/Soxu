//! 检查点清单与对比请求（`ListCheckpoints` / `CompareCheckpoints`）。
//!
//! 与 Diff 清单分离：检查点必须绑定 `workspace + session`，响应还要再比一次请求 ID
//! 与端点对，避免迟到的对比结果把新基准覆盖回旧态。

use crate::right_panel::DiffBase;
use crate::shell::*;
use soxu_protocol::{CheckpointBaseline, CheckpointDiffCompareRequest, CheckpointId};

impl WorkbenchShell {
    /// 同步会话归属，即使右栏隐藏也立即作废旧检查点。
    pub(in crate::shell) fn sync_checkpoint_scope(&mut self) -> bool {
        let scope = self
            .active_workspace_scope()
            .filter(|(workspace, session)| !workspace.is_empty() && !session.is_empty());
        let diff = &mut self.state.right_panel.diff;
        if diff.checkpoint_scope != scope {
            diff.reset_checkpoints();
            diff.checkpoint_scope = scope;
        }
        diff.checkpoint_scope.is_some()
    }
    /// 检查点清单（`ListCheckpoints`）：Diff 页签需要基准候选时拉一次。
    ///
    /// 能力/工作区/会话三重门控都落到 Diff 状态机的可执行降级态，不伪造空清单。
    pub(in crate::shell) fn request_checkpoints(&mut self, cx: &mut Context<Self>) {
        use crate::i18n::right_panel_text as cp;
        use crate::right_panel::CheckpointListState;
        self.sync_checkpoint_scope();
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
                CheckpointListState::Localized(crate::i18n::LocalizedErrorText::from_strs(
                    summary,
                    remediation,
                )),
            );
            cx.notify();
            return;
        }
        let Some(scope) = self.state.right_panel.diff.checkpoint_scope.clone() else {
            return;
        };
        let (workspace_id, session_id) = scope.clone();
        let command = RpcCommand::ListCheckpoints(soxu_protocol::ListCheckpointsRequest {
            workspace_id: workspace_id.clone(),
            session_id: session_id.clone(),
        });
        let context = RequestContext::CheckpointList {
            workspace_id,
            session_id,
            generation: self.overlay_host.read(cx).connection_generation(),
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
        self.sync_checkpoint_scope();
        let Some((workspace_id, session_id)) = self.state.right_panel.diff.checkpoint_scope.clone()
        else {
            let message = if self.active_workspace_id().is_some() {
                cp::CP_MISSING_SESSION
            } else {
                cp::CP_MISSING_WORKSPACE
            };
            let source = crate::i18n::LocalizedSource::from_localized(message);
            self.state.right_panel.diff.fail_compare_source(source);
            cx.notify();
            return;
        };
        if !matches!(&self.state.right_panel.diff.base, DiffBase::Checkpoint(id) if id == &from) {
            return;
        }
        self.state.right_panel.diff.compare_request = Some((from.clone(), to.clone()));
        let command = RpcCommand::CompareCheckpoints(CheckpointDiffCompareRequest {
            workspace_id: workspace_id.clone(),
            session_id: session_id.clone(),
            from: checkpoint_endpoint(&from),
            to: checkpoint_endpoint(&to),
        });
        let context = RequestContext::CheckpointCompare {
            workspace_id,
            session_id,
            generation: self.overlay_host.read(cx).connection_generation(),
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
        super::helpers::checkpoint_request_is_stale(
            context,
            self.active_workspace_scope().as_ref(),
            diff.checkpoint_scope.as_ref(),
        ) || !matches!(
            diff.checkpoint_load,
            crate::right_panel::CheckpointListState::Loading
        ) || diff.checkpoint_token.as_deref() != request_id
    }

    /// 对比失败与成功共用作用域、当前基准和在途请求校验。
    pub(in crate::shell) fn checkpoint_compare_is_current(
        &self,
        context: &RequestContext,
        request_id: Option<&str>,
    ) -> bool {
        let RequestContext::CheckpointCompare { from, to, .. } = context else {
            return false;
        };
        let diff = &self.state.right_panel.diff;
        !super::helpers::checkpoint_request_is_stale(
            context,
            self.active_workspace_scope().as_ref(),
            diff.checkpoint_scope.as_ref(),
        ) && matches!(&diff.base, DiffBase::Checkpoint(id) if id == from)
            && diff.compare.loading
            && match request_id {
                Some(id) => diff.compare_response_is_current(id, from, to),
                None => {
                    diff.compare.token.is_none()
                        && diff
                            .compare
                            .endpoints
                            .as_ref()
                            .is_some_and(|(start, end)| start == from && end == to)
                }
            }
    }
}

pub(in crate::shell) fn checkpoint_endpoint(id: &str) -> CheckpointBaseline {
    CheckpointBaseline::Checkpoint {
        checkpoint_id: CheckpointId(id.to_owned()),
    }
}
