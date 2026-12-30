//! 浮层 RPC 结果分派。

use gpui::Context;
use soxu_protocol::RpcResultData;

use super::{
    OverlayHost, PairingOffer,
    data::{self, Load},
};
use crate::ui::requests::{PendingRequestKind, RequestContext};

use crate::modals::ModalKind;
use crate::shell::redact_export_text;

/// Git 写操作响应的结算结果（供壳层决定关闭弹窗、刷新或仅展示失败原因）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell) enum GitExecuteOutcome {
    /// 握手代次或目标已变化，迟到响应一律丢弃。
    Stale,
    /// 服务端返回了计划未完成或身份不匹配的结果。
    Incomplete,
    /// 写操作已完成，可关闭弹窗并刷新工作区状态。
    Succeeded,
}

impl OverlayHost {
    fn history_action_matches(&self, context: Option<&RequestContext>) -> bool {
        let Some(RequestContext::NativeHistoryAction {
            entry_id,
            action,
            generation,
            ..
        }) = context
        else {
            return false;
        };
        *generation == self.inspector.connection_generation
            && self
                .inspector
                .history_action
                .as_ref()
                .is_some_and(|pending| {
                    pending.entry_id == *entry_id
                        && pending.action == *action
                        && pending.generation == *generation
                })
    }

    /// 原生历史动作是否仍属于当前握手代次与在途条目。
    pub(in crate::shell) fn current_history_action(
        &self,
        context: Option<&RequestContext>,
    ) -> bool {
        self.history_action_matches(context)
    }

    /// 结算原生历史动作：成功返回新会话摘要，供壳层激活；陈旧或失败返回 `None`。
    pub(in crate::shell) fn apply_native_history_result(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        result: &RpcResultData,
        cx: &mut Context<Self>,
    ) -> Option<soxu_protocol::SessionSummary> {
        let Some(RequestContext::NativeHistoryAction {
            entry_id,
            action,
            generation,
            ..
        }) = context
        else {
            return None;
        };
        let expected_action = match kind {
            PendingRequestKind::NativeHistoryResume => {
                crate::ui::requests::NativeHistoryAction::Resume
            }
            PendingRequestKind::NativeHistoryFork => crate::ui::requests::NativeHistoryAction::Fork,
            _ => return None,
        };
        if *action != expected_action
            || !self
                .inspector
                .finish_history_action(entry_id, *action, *generation)
        {
            return None;
        }
        let session = match result {
            RpcResultData::NativeHistoryActioned(session) => Some(session.clone()),
            _ => {
                let source =
                    crate::i18n::LocalizedSource::new("legacy.shell.unexpected_rpc_result");
                self.inspector.history_action_error = Some(source.render());
                self.inspector.history_action_error_source = Some(source);
                None
            }
        };
        if session.is_some() {
            self.inspector.history_action_error = None;
            self.inspector.history_action_error_source = None;
        }
        cx.notify();
        session
    }

    fn current_git_request(&self, context: Option<&RequestContext>) -> bool {
        let generation = self.inspector.connection_generation;
        match context {
            Some(RequestContext::CommitPreview {
                workspace_id,
                message,
                selected_paths,
                revision,
                generation: request_generation,
            }) => {
                *request_generation == generation
                    && self.open_modal() == Some(ModalKind::Commit)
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
                generation: request_generation,
            }) => {
                *request_generation == generation
                    && self.open_modal() == Some(ModalKind::Rewind)
                    && self.rewind.preview.is_loading()
                    && self.rewind.workspace_id.as_ref() == Some(workspace_id)
                    && self.rewind.session_id.as_ref() == Some(session_id)
                    && self.rewind.revision == *revision
                    && self.rewind.action().as_ref() == Some(action)
            }
            _ => false,
        }
    }

    /// 提交/回退执行响应是否仍属于当前弹窗、当前计划与当前握手代次。
    pub(in crate::shell) fn current_git_execute_request(
        &self,
        context: Option<&RequestContext>,
    ) -> bool {
        let generation = self.inspector.connection_generation;
        match context {
            Some(RequestContext::CommitExecute {
                workspace_id,
                operation_id,
                plan_digest,
                generation: request_generation,
            }) => {
                *request_generation == generation
                    && self.commit.execution.as_ref().is_some_and(|(id, epoch)| {
                        id == operation_id && epoch == request_generation
                    })
                    && self.commit.workspace_id.as_ref() == Some(workspace_id)
                    && self.commit.preview.ready().is_some_and(|plan| {
                        plan.workspace_id == *workspace_id
                            && plan.operation_id.0 == *operation_id
                            && plan.plan_digest == *plan_digest
                    })
            }
            Some(RequestContext::RewindExecute {
                workspace_id,
                session_id,
                operation_id,
                plan_digest,
                generation: request_generation,
            }) => {
                *request_generation == generation
                    && self.rewind.execution.as_ref().is_some_and(|(id, epoch)| {
                        id == operation_id && epoch == request_generation
                    })
                    && self.rewind.workspace_id.as_ref() == Some(workspace_id)
                    && self.rewind.session_id.as_ref() == Some(session_id)
                    && self.rewind.is_acknowledged()
                    && self.rewind.preview.ready().is_some_and(|plan| {
                        plan.workspace_id == *workspace_id
                            && plan.operation_id.0 == *operation_id
                            && plan.plan_digest == *plan_digest
                    })
            }
            _ => false,
        }
    }

    /// 结算提交/回退执行响应：校验连接代次与计划身份，成功清空错误，失败安全脱敏。
    /// 回查只属于发起时的弹窗、连接与草稿代次；重新预演会推进 revision。
    pub(in crate::shell) fn current_git_status(&self, context: Option<&RequestContext>) -> bool {
        let Some(RequestContext::GitOperationStatus {
            query,
            generation,
            revision,
        }) = context
        else {
            return false;
        };
        if *generation != self.connection_generation() || !self.context.connected {
            return false;
        }
        match query.kind {
            soxu_protocol::GitOperationKind::StructuredCommit => {
                self.open_modal() == Some(ModalKind::Commit)
                    && self.commit.workspace_id.as_ref() == Some(&query.workspace_id)
                    && self.commit.revision == *revision
                    && self.commit.execution.is_none()
            }
            soxu_protocol::GitOperationKind::Rewind => {
                self.open_modal() == Some(ModalKind::Rewind)
                    && self.rewind.workspace_id.as_ref() == Some(&query.workspace_id)
                    && self.rewind.session_id == query.session_id
                    && self.rewind.revision == *revision
                    && self.rewind.execution.is_none()
            }
            _ => false,
        }
    }

    fn release_git_execution(&mut self, context: Option<&RequestContext>) {
        if self.current_git_execute_request(context) {
            match context {
                Some(RequestContext::CommitExecute { .. }) => self.commit.execution = None,
                Some(RequestContext::RewindExecute { .. }) => self.rewind.execution = None,
                _ => {}
            }
        }
    }

    pub(in crate::shell) fn apply_git_execute_result(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        result: &RpcResultData,
        cx: &mut Context<Self>,
    ) -> GitExecuteOutcome {
        if !self.current_git_execute_request(context) {
            return GitExecuteOutcome::Stale;
        }
        self.release_git_execution(context);
        let redact_home = self.context.redact_home;
        let unexpected = || crate::i18n::LocalizedSource::new("legacy.shell.unexpected_rpc_result");
        match kind {
            PendingRequestKind::CommitExecute => self.commit.invalidate(),
            PendingRequestKind::RewindExecute => self.rewind.invalidate(),
            _ => {}
        }
        let outcome = match (kind, result, context) {
            (
                PendingRequestKind::CommitExecute,
                RpcResultData::StructuredCommitExecuted(record),
                Some(RequestContext::CommitExecute {
                    workspace_id,
                    operation_id,
                    ..
                }),
            ) if record.workspace_id == *workspace_id
                && record.operation_id.0 == *operation_id
                && matches!(
                    record.stage,
                    soxu_protocol::GitOperationStage::StructuredCommit(_)
                ) =>
            {
                let succeeded = matches!(
                    record.stage,
                    soxu_protocol::GitOperationStage::StructuredCommit(
                        soxu_protocol::CommitStage::Completed
                    )
                ) && record.error_code.is_none();
                if succeeded {
                    self.commit.error = None;
                    self.commit.error_source = None;
                    GitExecuteOutcome::Succeeded
                } else {
                    let summary = redact_export_text(record.summary.trim(), redact_home);
                    if summary.is_empty() {
                        let source =
                            crate::i18n::LocalizedSource::new("git.write.result_incomplete");
                        self.commit.error = Some(source.render());
                        self.commit.error_source = Some(source);
                    } else {
                        self.commit.error = Some(summary);
                        self.commit.error_source = None;
                    }
                    GitExecuteOutcome::Incomplete
                }
            }
            (
                PendingRequestKind::RewindExecute,
                RpcResultData::RewindExecuted(record),
                Some(RequestContext::RewindExecute {
                    workspace_id,
                    operation_id,
                    ..
                }),
            ) if record.workspace_id == *workspace_id
                && record.operation_id.0 == *operation_id
                && matches!(record.stage, soxu_protocol::GitOperationStage::Rewind(_)) =>
            {
                let succeeded = matches!(
                    record.stage,
                    soxu_protocol::GitOperationStage::Rewind(soxu_protocol::RewindStage::Completed)
                ) && record.error_code.is_none();
                if succeeded {
                    self.rewind.error = None;
                    self.rewind.error_source = None;
                    self.rewind.checkpoints = Load::Idle;
                    GitExecuteOutcome::Succeeded
                } else {
                    let summary = redact_export_text(record.summary.trim(), redact_home);
                    if summary.is_empty() {
                        let source =
                            crate::i18n::LocalizedSource::new("git.write.result_incomplete");
                        self.rewind.error = Some(source.render());
                        self.rewind.error_source = Some(source);
                    } else {
                        self.rewind.error = Some(summary);
                        self.rewind.error_source = None;
                    }
                    GitExecuteOutcome::Incomplete
                }
            }
            _ => {
                let source = unexpected();
                let (error, source_slot) = if kind == PendingRequestKind::CommitExecute {
                    (&mut self.commit.error, &mut self.commit.error_source)
                } else {
                    (&mut self.rewind.error, &mut self.rewind.error_source)
                };
                *error = Some(source.render());
                *source_slot = Some(source);
                GitExecuteOutcome::Incomplete
            }
        };
        cx.notify();
        outcome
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
        if matches!(
            kind,
            PendingRequestKind::CommitExecute | PendingRequestKind::RewindExecute
        ) {
            let _ = self.apply_git_execute_result(kind, context, result, cx);
            return true;
        }
        if matches!(
            kind,
            PendingRequestKind::NativeHistoryResume | PendingRequestKind::NativeHistoryFork
        ) {
            let _ = self.apply_native_history_result(kind, context, result, cx);
            return true;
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
            (PendingRequestKind::GitOperationStatus, RpcResultData::GitOperationStatus(record)) => {
                if self.current_git_status(context)
                    && let Some(RequestContext::GitOperationStatus { query, .. }) = context
                    && let soxu_protocol::GitOperationLookup::OperationId { operation_id } =
                        &query.lookup
                    && &record.operation_id == operation_id
                    && record.workspace_id == query.workspace_id
                    && record.session_id == query.session_id
                    && record.stage.kind() == query.kind
                {
                    let summary =
                        redact_export_text(record.summary.trim(), self.context.redact_home);
                    match query.kind {
                        soxu_protocol::GitOperationKind::StructuredCommit => {
                            self.commit.error = Some(summary);
                            self.commit.error_source = None;
                        }
                        soxu_protocol::GitOperationKind::Rewind => {
                            self.rewind.error = Some(summary);
                            self.rewind.error_source = None;
                        }
                        _ => {}
                    }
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
        if matches!(
            kind,
            PendingRequestKind::CommitExecute | PendingRequestKind::RewindExecute
        ) && !self.current_git_execute_request(context)
        {
            return false;
        }
        if matches!(
            kind,
            PendingRequestKind::NativeHistoryResume | PendingRequestKind::NativeHistoryFork
        ) && !self.history_action_matches(context)
        {
            return false;
        }
        if kind == PendingRequestKind::EnvironmentDiagnostics && !self.current_diagnostics(context)
        {
            return true;
        }
        if kind == PendingRequestKind::GitOperationStatus && !self.current_git_status(context) {
            return false;
        }
        match kind {
            PendingRequestKind::GitOperationStatus => {
                let Some(RequestContext::GitOperationStatus { query, .. }) = context else {
                    return false;
                };
                let safe = redact_export_text(message, self.context.redact_home);
                let safe_source = (safe == message).then(|| source.cloned()).flatten();
                match query.kind {
                    soxu_protocol::GitOperationKind::StructuredCommit => {
                        self.commit.error = Some(safe);
                        self.commit.error_source = safe_source;
                    }
                    soxu_protocol::GitOperationKind::Rewind => {
                        self.rewind.error = Some(safe);
                        self.rewind.error_source = safe_source;
                    }
                    _ => return false,
                }
            }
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
            PendingRequestKind::NativeHistoryResume | PendingRequestKind::NativeHistoryFork => {
                if let Some(RequestContext::NativeHistoryAction {
                    entry_id,
                    action,
                    generation,
                    ..
                }) = context
                {
                    self.inspector
                        .finish_history_action(entry_id, *action, *generation);
                }
                self.inspector.history_action_error = Some(message.to_owned());
                self.inspector.history_action_error_source = source.cloned();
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
                self.release_git_execution(context);
                self.rewind.invalidate();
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
                self.release_git_execution(context);
                self.commit.invalidate();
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
