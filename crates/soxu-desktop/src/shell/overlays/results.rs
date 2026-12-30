//! 浮层 RPC 结果分派。

use gpui::Context;
use soxu_protocol::RpcResultData;

use super::{
    OverlayHost, PairingOffer,
    data::{self, Load},
};
use crate::ui::requests::{PendingRequestKind, RequestContext};

use crate::modals::ModalKind;

impl OverlayHost {
    fn current_git_request(&self, context: Option<&RequestContext>) -> bool {
        match context {
            Some(RequestContext::CommitPreview {
                workspace_id,
                message,
                selected_paths,
                revision,
            }) => {
                self.open_modal() == Some(ModalKind::Commit)
                    && self.commit.preview.is_loading()
                    && self.commit.workspace_id.as_ref() == Some(workspace_id)
                    && self.commit.revision == *revision
                    && self.commit.message() == *message
                    && self.commit.selected_paths() == *selected_paths
            }
            Some(RequestContext::RewindCheckpoints {
                workspace_id,
                session_id,
                generation,
            }) => {
                self.open_modal() == Some(ModalKind::Rewind)
                    && self.rewind.checkpoints.is_loading()
                    && self.rewind.workspace_id.as_ref() == Some(workspace_id)
                    && self.rewind.session_id.as_ref() == Some(session_id)
                    && self.rewind.target_generation == *generation
            }
            Some(RequestContext::RewindPreview {
                workspace_id,
                session_id,
                action,
                revision,
            }) => {
                self.open_modal() == Some(ModalKind::Rewind)
                    && self.rewind.preview.is_loading()
                    && self.rewind.workspace_id.as_ref() == Some(workspace_id)
                    && self.rewind.session_id.as_ref() == Some(session_id)
                    && self.rewind.revision == *revision
                    && self.rewind.action().as_ref() == Some(action)
            }
            _ => false,
        }
    }

    /// 回填请求结局；返回 `true` 表示该结局已被浮层消费。
    pub(in crate::shell) fn apply_result(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        result: &RpcResultData,
        cx: &mut Context<Self>,
    ) -> bool {
        if kind == PendingRequestKind::EnvironmentDiagnostics && !self.current_diagnostics(context)
        {
            return true;
        }
        if kind == PendingRequestKind::EnvironmentDiagnostics {
            self.inspector.last_diagnostics_completed = Some(cx.background_executor().now());
        }
        match (kind, result) {
            (
                PendingRequestKind::EnvironmentDiagnostics,
                RpcResultData::EnvironmentDiagnostics(diagnostics),
            ) => {
                self.inspector.diagnostics = Load::Ready(diagnostics.clone());
            }
            (PendingRequestKind::EnvironmentDiagnostics, _) => {
                self.inspector.diagnostics = Load::localized(crate::i18n::LocalizedSource::new(
                    "legacy.shell.unexpected_rpc_result",
                ));
            }
            (PendingRequestKind::NativeHistory, RpcResultData::NativeHistoryListed(listed)) => {
                let expected = match context {
                    Some(RequestContext::NativeHistory { query }) => query.as_str(),
                    _ => "",
                };
                if expected != self.inspector.history_query {
                    // 陈旧响应：只保留在途态等待最新查询的结局。
                    return true;
                }
                self.inspector.history = Load::Ready(listed.entries.clone());
            }
            (PendingRequestKind::RewindCheckpoints, RpcResultData::CheckpointsListed(listed)) => {
                if !self.current_git_request(context) {
                    return true;
                }
                if self.rewind.workspace_id.as_ref() != Some(&listed.workspace_id)
                    || self.rewind.session_id.as_ref() != Some(&listed.session_id)
                {
                    self.rewind.checkpoints =
                        Load::localized(crate::i18n::LocalizedSource::from_localized(
                            crate::i18n::wave_e2_text::GIT_TARGET_MISMATCH,
                        ));
                    cx.notify();
                    return true;
                }
                let rows = listed
                    .checkpoints
                    .iter()
                    .map(|row| data::CheckpointRow {
                        id: row.checkpoint_id.0.clone(),
                        turn_index: row.turn_index,
                        changed_files: row.changed_files,
                        created_at: row.created_at.to_rfc3339(),
                    })
                    .collect();
                self.rewind.checkpoints = Load::Ready(rows);
            }
            (PendingRequestKind::RewindPreview, RpcResultData::RewindPreviewed(plan)) => {
                if !self.current_git_request(context) {
                    return true;
                }
                let action = self.rewind.action();
                self.rewind.preview = if self.rewind.workspace_id.as_ref()
                    == Some(&plan.workspace_id)
                    && self.rewind.session_id.as_ref() == Some(&plan.session_id)
                    && matches!(plan.actions.as_slice(), [scope] if Some(&scope.action) == action.as_ref())
                {
                    Load::Ready(plan.clone())
                } else {
                    Load::localized(crate::i18n::LocalizedSource::from_localized(
                        crate::i18n::wave_e2_text::GIT_TARGET_MISMATCH,
                    ))
                };
            }
            (PendingRequestKind::RewindExecute, RpcResultData::RewindExecuted(record)) => {
                self.rewind.invalidate();
                self.rewind.error =
                    (!record.summary.trim().is_empty()).then(|| record.summary.clone());
                self.rewind.error_source = None;
                self.rewind.checkpoints = Load::Idle;
            }
            (PendingRequestKind::CommitPreview, RpcResultData::StructuredCommitPreviewed(plan)) => {
                if !self.current_git_request(context) {
                    return true;
                }
                let mut expected = self.commit.selected_paths();
                let mut actual = plan.selected_paths.clone();
                expected.sort_unstable();
                actual.sort_unstable();
                self.commit.preview = if self.commit.workspace_id.as_ref()
                    == Some(&plan.workspace_id)
                    && expected == actual
                {
                    Load::Ready(plan.clone())
                } else {
                    Load::localized(crate::i18n::LocalizedSource::from_localized(
                        crate::i18n::wave_e2_text::GIT_TARGET_MISMATCH,
                    ))
                };
            }
            (
                PendingRequestKind::CommitExecute,
                RpcResultData::StructuredCommitExecuted(record),
            ) => {
                self.commit.preview = Load::Idle;
                self.commit.error =
                    (!record.summary.trim().is_empty()).then(|| record.summary.clone());
                self.commit.error_source = None;
            }
            (PendingRequestKind::GitOperationStatus, RpcResultData::GitOperationStatus(record)) => {
                if let Some(RequestContext::GitOperationStatus(query)) = context
                    && let soxu_protocol::GitOperationLookup::OperationId { operation_id } =
                        &query.lookup
                    && &record.operation_id == operation_id
                    && record.workspace_id == query.workspace_id
                    && record.stage.kind() == query.kind
                    && self.commit.workspace_id.as_ref() == Some(&query.workspace_id)
                {
                    self.commit.error = Some(record.summary.clone());
                    self.commit.error_source = None;
                }
            }
            (
                PendingRequestKind::PairingOffer,
                RpcResultData::PairingOfferCreated { offer, code },
            ) => {
                if !self.finish_current_pairing_request(context) {
                    return true;
                }
                if !self.pairing.accept(PairingOffer {
                    offer: offer.clone(),
                    code: code.clone(),
                }) {
                    self.pairing.offer = Load::localized(crate::i18n::LocalizedSource::new(
                        "legacy.shell.unexpected_rpc_result",
                    ));
                }
            }
            (PendingRequestKind::PairingOffer, _) => {
                if !self.finish_current_pairing_request(context) {
                    return true;
                }
                self.pairing.offer = Load::localized(crate::i18n::LocalizedSource::new(
                    "legacy.shell.unexpected_rpc_result",
                ));
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    #[allow(dead_code)]
    /// 回填失败原因（原始外部文本）；返回 `true` 表示该失败已被浮层消费。
    pub(in crate::shell) fn apply_failure(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        message: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        self.apply_failure_with_source(kind, context, message, None, cx)
    }

    /// 回填带显式来源的失败原因：外部/原始文本 `source=None` 逐字保留，
    /// UI 模板/组合错误使用 `Some(source)` 在语言切换时重渲染。
    pub(in crate::shell) fn apply_failure_with_source(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        message: &str,
        source: Option<&crate::i18n::LocalizedSource>,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(
            kind,
            PendingRequestKind::CommitPreview
                | PendingRequestKind::RewindPreview
                | PendingRequestKind::RewindCheckpoints
        ) && !self.current_git_request(context)
        {
            return false;
        }
        if kind == PendingRequestKind::EnvironmentDiagnostics && !self.current_diagnostics(context)
        {
            return true;
        }
        match kind {
            PendingRequestKind::EnvironmentDiagnostics => {
                self.inspector.last_diagnostics_completed = Some(cx.background_executor().now());
                self.inspector.diagnostics = match source {
                    Some(source) => Load::localized(source.clone()),
                    None => Load::Failed(message.to_owned()),
                };
            }
            PendingRequestKind::NativeHistory => {
                self.inspector.history = match source {
                    Some(source) => Load::localized(source.clone()),
                    None => Load::Failed(message.to_owned()),
                };
            }
            PendingRequestKind::RewindCheckpoints => {
                self.rewind.checkpoints = match source {
                    Some(source) => Load::localized(source.clone()),
                    None => Load::Failed(message.to_owned()),
                };
            }
            PendingRequestKind::RewindPreview => {
                self.rewind.preview = match source {
                    Some(source) => Load::localized(source.clone()),
                    None => Load::Failed(message.to_owned()),
                };
            }
            PendingRequestKind::RewindExecute => {
                self.rewind.error = Some(message.to_owned());
                self.rewind.error_source = source.cloned();
            }
            PendingRequestKind::CommitPreview => {
                self.commit.preview = match source {
                    Some(source) => Load::localized(source.clone()),
                    None => Load::Failed(message.to_owned()),
                };
            }
            PendingRequestKind::CommitExecute => {
                self.commit.error = Some(message.to_owned());
                self.commit.error_source = source.cloned();
            }
            PendingRequestKind::PairingOffer => {
                if !self.finish_current_pairing_request(context) {
                    return true;
                }
                self.pairing.offer = match source {
                    Some(source) => Load::localized(source.clone()),
                    None => Load::Failed(message.to_owned()),
                };
                // 失败保留请求目标，直到用户显式重试或切换模式。
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}
