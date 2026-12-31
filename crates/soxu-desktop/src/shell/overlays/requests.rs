//! 浮层请求构建：把域状态与输入控件收敛成「一次带上下文的 RPC」。

use soxu_protocol::{
    CommitApprovalTicket, CommitPreviewRequest, ListCheckpointsRequest, ListNativeHistoryRequest,
    RewindApprovalTicket, RewindPreviewRequest, RpcCommand,
};

use super::data::Load;
use super::{OverlayHost, RequestInputs};
use crate::modals::{ModalKind, commit::git_write_blocker};
use crate::ui::requests::{PendingRequestKind, RequestContext};

/// 一次待发出的请求。
pub(super) type Planned = (PendingRequestKind, RpcCommand, RequestContext);

impl OverlayHost {
    /// 提交预演采用界面展示的同一份草稿和门禁。
    pub(super) fn commit_preview_request(&mut self) -> Option<Planned> {
        if !self.context.connected || !self.commit.can_preview() {
            return None;
        }
        let workspace_id = self.commit.workspace_id.clone()?;
        let selected_paths = self.commit.selected_paths();
        let message = self.commit.message();
        let generation = self.connection_generation();
        self.commit.begin_preview();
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
                revision: self.commit.revision,
                generation,
            },
        ))
    }

    /// 提交执行请求：只接受服务端预演返回的票据字段。
    pub(super) fn commit_execute_request(&self) -> Option<Planned> {
        if git_write_blocker(
            ModalKind::Commit,
            self.context.connected,
            self.context.git_write,
        )
        .is_some()
        {
            return None;
        }
        if self.commit.execution.is_some() {
            return None;
        }
        let plan = self.commit.preview.ready()?;
        if !self.context.connected
            || !self.context.git_write
            || !self.commit.draft.can_submit()
            || self.commit.workspace_id.as_deref() != Some(plan.workspace_id.as_str())
            || !plan.blockers.is_empty()
            || plan.expires_at <= chrono::Utc::now()
        {
            return None;
        }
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
                generation: self.connection_generation(),
            },
        ))
    }

    /// 回退预演绑定完整目标、作用域和请求代次。
    pub(super) fn rewind_preview_request(&mut self) -> Option<Planned> {
        if !self.context.connected || !self.rewind.can_preview() {
            return None;
        }
        let workspace_id = self.rewind.workspace_id.clone()?;
        let session_id = self.rewind.session_id.clone()?;
        let action = self.rewind.action()?;
        let generation = self.connection_generation();
        self.rewind.begin_preview();
        Some((
            PendingRequestKind::RewindPreview,
            RpcCommand::PreviewRewind(RewindPreviewRequest {
                workspace_id: workspace_id.clone(),
                session_id: session_id.clone(),
                actions: vec![action.clone()],
            }),
            RequestContext::RewindPreview {
                workspace_id,
                session_id,
                action,
                revision: self.rewind.revision,
                generation,
            },
        ))
    }

    /// 回退执行请求：票据字段原样取自预演计划。
    pub(super) fn rewind_execute_request(&self) -> Option<Planned> {
        if git_write_blocker(
            ModalKind::Rewind,
            self.context.connected,
            self.context.git_write,
        )
        .is_some()
        {
            return None;
        }
        if self.rewind.execution.is_some() {
            return None;
        }
        let plan = self.rewind.preview.ready()?;
        if !self.context.connected
            || !self.context.git_write
            || !self.rewind.is_acknowledged()
            || !plan.blockers.is_empty()
            || plan.expires_at <= chrono::Utc::now()
        {
            return None;
        }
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
                session_id: plan.session_id.clone(),
                operation_id: plan.operation_id.0.clone(),
                plan_digest: plan.plan_digest.clone(),
                generation: self.connection_generation(),
            },
        ))
    }

    /// 原生历史请求（`agent` 为空表示全部 CLI）。
    pub(super) fn history_request(&mut self, agent: Option<String>) -> Option<Planned> {
        let query = agent.clone().unwrap_or_default();
        if !self.inspector.history.is_idle() {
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

    /// 自动请求仅在 Idle；手动重扫也不能覆盖在途请求。
    pub(super) fn diagnostics_request(&mut self, manual: bool) -> Option<Planned> {
        if manual {
            if self.inspector.diagnostics.is_loading() {
                return None;
            }
            self.inspector.rescan_diagnostics();
        } else if !self.inspector.begin_diagnostics() {
            return None;
        }
        Some((
            PendingRequestKind::EnvironmentDiagnostics,
            RpcCommand::GetEnvironmentDiagnostics,
            RequestContext::EnvironmentDiagnostics {
                generation: self.inspector.connection_generation,
                periodic: false,
            },
        ))
    }

    /// 规划本轮应发出的请求，并把对应域置为在途。
    #[allow(clippy::collapsible_match)] // 每个模态分支语义独立，拆开更好读
    pub(in crate::shell) fn plan_requests(
        &mut self,
        inputs: &RequestInputs,
    ) -> Vec<(PendingRequestKind, RpcCommand, RequestContext)> {
        let mut plan = Vec::new();
        if !inputs.connected {
            return plan;
        }
        let diagnostics_visible = self.open_modal() == Some(ModalKind::Inspector)
            || self.layers.iter().any(|layer| {
                matches!(layer,
                    super::Layer::Settings { dialog, .. }
                        if dialog.active_section() == crate::settings::SettingsSection::Agents
                )
            });
        if inputs.diagnostics
            && diagnostics_visible
            && let Some(request) = self.diagnostics_request(false)
        {
            plan.push(request);
        }
        match self.open_modal() {
            Some(ModalKind::Inspector) => {
                if inputs.native_history {
                    let query = self.inspector.history_query.clone();
                    if self.inspector.begin_history(query.clone()) {
                        plan.push((
                            PendingRequestKind::NativeHistory,
                            RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
                                agent_id: None,
                                limit: Some(50),
                                query: (!query.is_empty()).then(|| query.clone()),
                            }),
                            RequestContext::NativeHistory { query },
                        ));
                    }
                }
            }
            Some(ModalKind::Commit) => {
                if let Some(workspace_id) = &inputs.workspace_id {
                    self.commit
                        .prepare(workspace_id, inputs.commit_files.clone());
                } else if self.commit.execution.is_none()
                    && self.commit.workspace_id.take().is_some()
                {
                    self.commit.draft.files.clear();
                    self.commit.invalidate();
                }
            }
            Some(ModalKind::Rewind) => {
                let target = inputs
                    .rewind_target
                    .as_ref()
                    .map(|(w, s)| (w.as_str(), s.as_str()));
                self.rewind.set_target(target);
                if let Some((workspace_id, session_id)) = &inputs.rewind_target
                    && self.rewind.checkpoints.is_idle()
                {
                    self.rewind.checkpoints = Load::Loading;
                    plan.push((
                        PendingRequestKind::RewindCheckpoints,
                        RpcCommand::ListCheckpoints(ListCheckpointsRequest {
                            workspace_id: workspace_id.clone(),
                            session_id: session_id.clone(),
                        }),
                        RequestContext::RewindCheckpoints {
                            workspace_id: workspace_id.clone(),
                            session_id: session_id.clone(),
                            generation: self.rewind.target_generation,
                        },
                    ));
                }
            }
            Some(ModalKind::Pairing) | None => {}
        }
        if self.pairing_visible() && self.pairing.retarget(self.context.pairing_transport) {
            plan.extend(self.pairing_request());
        }
        plan
    }

    /// 重新申请配对载荷（用户点击「重新生成」）。
    pub(in crate::shell) fn request_pairing_offer(&mut self) -> Option<Planned> {
        if !self.context.connected
            || !self.pairing_visible()
            || !self.pairing.begin_offer(self.context.pairing_transport)
        {
            return None;
        }
        self.pairing_request()
    }

    fn pairing_request(&self) -> Option<Planned> {
        let (transport, generation) = self.pairing.in_flight?;
        Some((
            PendingRequestKind::PairingOffer,
            RpcCommand::CreatePairingOffer { transport },
            RequestContext::PairingOffer {
                transport,
                generation,
            },
        ))
    }
}
