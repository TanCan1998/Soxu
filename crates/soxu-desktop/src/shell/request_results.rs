//! 请求结局分派与可执行 Toast。

use super::*;
use crate::i18n::text::shell as copy;

/// 保留协议错误的全部字段（含 `diagnostic_detail`），不对任何字段做词典反向匹配。
pub(crate) fn localized_actionable_error(
    error: &soxu_protocol::ActionableError,
) -> soxu_protocol::ActionableError {
    error.clone()
}

fn unexpected_result_summary_source() -> crate::i18n::LocalizedSource {
    crate::i18n::LocalizedSource::new("legacy.shell.unexpected_rpc_result")
}

fn unexpected_result_remediation_source() -> crate::i18n::LocalizedSource {
    crate::i18n::LocalizedSource::new("legacy.shell.unexpected_rpc_hint")
}

enum FailureOrigin<'a> {
    External,
    Ui(&'a crate::i18n::LocalizedErrorText),
}

impl WorkbenchShell {
    pub(super) fn report_resolutions(
        &mut self,
        resolutions: impl IntoIterator<Item = RequestResolution>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for resolution in resolutions {
            let (skip, quiet) = self.resolution_gate(&resolution, cx);
            if skip {
                continue;
            }
            if self.daemon.snapshot_refresh.as_deref() == Some(resolution.request_id.as_str()) {
                self.daemon.snapshot_refresh = None;
            }
            let transport_uncertain = matches!(
                &resolution.outcome,
                RequestOutcome::Transport(_) | RequestOutcome::TransportLocalized(_)
            );
            match resolution.outcome {
                RequestOutcome::SnapshotReconciled {
                    snapshot,
                    status,
                    snapshot_floor_seq,
                } => {
                    self.daemon.status = *status;
                    self.apply_authoritative_snapshot(
                        snapshot,
                        SnapshotSource::Refresh { snapshot_floor_seq },
                        window,
                        cx,
                    );
                    self.sync_chrome(cx);
                    self.toasts_push_ui(
                        ToastLevel::Success,
                        crate::i18n::LocalizedSource::from_localized(
                            resolution.kind.success_label(),
                        ),
                        None,
                        cx,
                    );
                }
                RequestOutcome::Ok(result) => self.on_request_ok(
                    resolution.kind,
                    result.as_ref(),
                    resolution.context,
                    &resolution.request_id,
                    window,
                    cx,
                ),
                RequestOutcome::TransportLocalized(info)
                | RequestOutcome::FailedLocalized(info) => {
                    let error = info.current_error();
                    let text = crate::i18n::LocalizedErrorText::new(
                        info.summary.clone(),
                        info.remediation.clone(),
                    );
                    self.on_request_failed_ui(
                        resolution.kind,
                        resolution.context.clone(),
                        Some(&resolution.request_id),
                        &error,
                        &text,
                        cx,
                    );
                    self.report_ui_failure(quiet, resolution.kind, &info, cx);
                    if transport_uncertain {
                        self.query_git_operation_status(resolution.context.as_ref(), cx);
                    }
                }
                RequestOutcome::Failed(error) | RequestOutcome::Transport(error) => {
                    let error = localized_actionable_error(&error);
                    self.on_request_failed(
                        resolution.kind,
                        resolution.context.clone(),
                        Some(&resolution.request_id),
                        &error,
                        cx,
                    );
                    // 外部/协议错误字段逐字保留；仅 UI 标题与分隔符随语言切换。
                    self.report_external_failure(quiet, resolution.kind, &error, cx);
                    if transport_uncertain {
                        self.query_git_operation_status(resolution.context.as_ref(), cx);
                    }
                }
            }
        }
    }

    pub(super) fn on_request_failed(
        &mut self,
        kind: PendingRequestKind,
        context: Option<RequestContext>,
        request_id: Option<&str>,
        error: &soxu_protocol::ActionableError,
        cx: &mut Context<Self>,
    ) {
        // 外部/协议错误字段一律以 Raw 实参进入 UI 组合模板，不做词典匹配/翻译。
        self.on_request_failed_text(
            kind,
            context,
            request_id,
            error,
            FailureOrigin::External,
            cx,
        );
    }

    /// 桌面端 UI 生成的错误来源：摘要与修复建议均为结构化 UI 文案。
    pub(super) fn on_request_failed_ui(
        &mut self,
        kind: PendingRequestKind,
        context: Option<RequestContext>,
        request_id: Option<&str>,
        error: &soxu_protocol::ActionableError,
        text: &crate::i18n::LocalizedErrorText,
        cx: &mut Context<Self>,
    ) {
        self.on_request_failed_text(
            kind,
            context,
            request_id,
            error,
            FailureOrigin::Ui(text),
            cx,
        );
    }

    fn on_request_failed_text(
        &mut self,
        kind: PendingRequestKind,
        context: Option<RequestContext>,
        request_id: Option<&str>,
        error: &soxu_protocol::ActionableError,
        origin: FailureOrigin<'_>,
        cx: &mut Context<Self>,
    ) {
        let redact_home = self.preferences.current().redact_home_path;
        let redact_git = matches!(
            kind,
            PendingRequestKind::CommitPreview
                | PendingRequestKind::CommitExecute
                | PendingRequestKind::RewindPreview
                | PendingRequestKind::RewindExecute
                | PendingRequestKind::RewindCheckpoints
                | PendingRequestKind::GitOperationStatus
                | PendingRequestKind::NativeHistory
                | PendingRequestKind::NativeHistoryResume
                | PendingRequestKind::NativeHistoryFork
        );
        let message_source = match origin {
            FailureOrigin::External if redact_git => copy::error_detail_args(
                crate::i18n::LocalizedArg::Raw(redact_export_text(
                    error.summary_zh.trim(),
                    redact_home,
                )),
                crate::i18n::LocalizedArg::Raw(redact_export_text(
                    error.remediation_zh.trim(),
                    redact_home,
                )),
            ),
            FailureOrigin::External => copy::error_detail_args(
                crate::i18n::LocalizedArg::Raw(error.summary_zh.trim().to_owned()),
                crate::i18n::LocalizedArg::Raw(error.remediation_zh.trim().to_owned()),
            ),
            FailureOrigin::Ui(text)
                if redact_git
                    && (redact_export_text(&text.summary_source.render(), redact_home)
                        != text.summary_source.render()
                        || redact_export_text(&text.remediation_source.render(), redact_home)
                            != text.remediation_source.render()) =>
            {
                copy::error_detail_args(
                    crate::i18n::LocalizedArg::Raw(redact_export_text(
                        &text.summary_source.render(),
                        redact_home,
                    )),
                    crate::i18n::LocalizedArg::Raw(redact_export_text(
                        &text.remediation_source.render(),
                        redact_home,
                    )),
                )
            }
            FailureOrigin::Ui(text) => copy::error_detail_source(
                text.summary_source.clone(),
                text.remediation_source.clone(),
            ),
        };
        let ui_source = match origin {
            FailureOrigin::External => None,
            FailureOrigin::Ui(text) => Some(text),
        };
        let error = localized_actionable_error(error);
        let error = &error;
        let message = message_source.render();
        if self.apply_overlay_failure_source(kind, context.as_ref(), &message, &message_source, cx)
        {
            self.sync_chrome(cx);
        }
        match (kind, context) {
            (
                PendingRequestKind::UpdatePreferences,
                Some(RequestContext::Preferences {
                    previous,
                    requested,
                }),
            ) if self.preferences.current() == requested.as_ref() => {
                self.preference_rollback = Some(*previous);
                cx.notify();
            }
            (_, Some(RequestContext::QuickChatFirstMessage)) => {
                self.fail_first_message_source(&message_source, cx)
            }
            (
                PendingRequestKind::ListSchedules,
                Some(RequestContext::Schedules {
                    workspace_id,
                    generation,
                }),
            ) => {
                self.set_schedule_failure_source(
                    &workspace_id,
                    Some(generation),
                    message_source,
                    cx,
                );
            }
            (
                PendingRequestKind::ScheduleCreate,
                Some(RequestContext::ScheduleCreate { workspace_id }),
            )
            | (
                PendingRequestKind::ScheduleAction,
                Some(RequestContext::ScheduleAction { workspace_id, .. }),
            ) => {
                // 写失败保留列表与表单草稿，只把原因显在错误行。
                self.fail_schedule_write_source(&workspace_id, message_source, cx);
            }
            (PendingRequestKind::SubmitTurn, _) => {
                self.composer.update(cx, |composer, cx| {
                    composer.submit_failed_source(message_source, cx)
                });
            }
            (
                PendingRequestKind::Archive
                | PendingRequestKind::ForgetWorkspace
                | PendingRequestKind::DetachSubagent,
                _,
            ) => {
                // 服务端状态未被改动：只用快照重对齐，不做本地回滚猜测。
                self.dispatch_action(WorkbenchAction::RefreshSnapshot, cx);
            }
            (
                PendingRequestKind::WorkspaceSymbols,
                Some(context @ RequestContext::WorkspaceSymbols { .. }),
            ) => {
                self.apply_symbol_search_failure(Some(&context), cx);
            }
            (PendingRequestKind::StopTurn, Some(RequestContext::InterruptStop { request })) => {
                self.interrupts.stop_failed(&request.session_id);
                let source = copy::interrupt_prepare_failed_source(message_source);
                self.composer.update(cx, |composer, cx| {
                    composer.submit_failed_source(source, cx);
                });
            }
            (
                PendingRequestKind::SwitchSessionCapabilities,
                Some(RequestContext::PermissionSwitch {
                    session_id,
                    requested,
                    previous,
                }),
            ) => {
                self.composer.update(cx, |composer, cx| {
                    composer.permission_settled(&session_id, requested, Some(previous), false, cx);
                });
            }
            (
                PendingRequestKind::CancelQueuedTurn,
                Some(RequestContext::CancelQueued {
                    session_id,
                    index,
                    item,
                    refill,
                }),
            ) => {
                let action = if refill {
                    copy::QUEUE_REFILL
                } else {
                    copy::QUEUE_CANCEL
                };
                let notice = copy::queue_action_failed_source(action, message_source);
                self.composer.update(cx, |composer, cx| {
                    composer.restore_queue_item(&session_id, index, item, cx);
                    composer.show_notice_source(notice, cx);
                });
            }
            (
                PendingRequestKind::PromoteQueuedTurn,
                Some(RequestContext::PromoteQueued { session_id, queue }),
            ) => {
                let notice = copy::queue_promotion_failed_source(message_source);
                self.composer.update(cx, |composer, cx| {
                    composer.restore_queue(&session_id, queue, cx);
                    composer.show_notice_source(notice, cx);
                });
            }
            (
                PendingRequestKind::ResolveApproval,
                Some(RequestContext::ResolveApproval { approval_id, .. }),
            ) => {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.approval_settled_source(&approval_id, Some(message_source), cx);
                });
            }
            (
                PendingRequestKind::SubmitUserInput,
                Some(RequestContext::SubmitUserInput { request_id }),
            ) => {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.ask_settled_source(&request_id, Some(message_source), cx);
                });
            }
            (
                PendingRequestKind::WorkspaceDiff
                | PendingRequestKind::DiffReview
                | PendingRequestKind::WorkspaceFiles
                | PendingRequestKind::CheckpointsList
                | PendingRequestKind::CheckpointsCompare
                | PendingRequestKind::ScriptsList
                | PendingRequestKind::ScriptRun
                | PendingRequestKind::ScriptStop
                | PendingRequestKind::PtyOpen
                | PendingRequestKind::PtyWrite
                | PendingRequestKind::PtyResize
                | PendingRequestKind::ScriptInspect,
                Some(context),
            ) => {
                self.apply_inspector_failure_with_source(&context, request_id, error, ui_source, cx)
            }
            (PendingRequestKind::ClaimPairing, _) => {
                self.state
                    .pairing
                    .claim_settled_with_source(Err(message), Some(message_source));
            }
            (PendingRequestKind::PairingRevoke, _) => self.settle_pairing_revoke(None, cx),
            _ => {}
        }
    }

    pub(super) fn on_request_ok(
        &mut self,
        kind: PendingRequestKind,
        result: &RpcResultData,
        context: Option<RequestContext>,
        request_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            kind,
            PendingRequestKind::CommitExecute | PendingRequestKind::RewindExecute
        ) {
            let outcome = self.overlay_host.update(cx, |host, cx| {
                host.apply_git_execute_result(kind, context.as_ref(), result, cx)
            });
            if outcome == crate::shell::overlays::GitExecuteOutcome::Succeeded {
                let modal = match kind {
                    PendingRequestKind::CommitExecute => crate::modals::ModalKind::Commit,
                    _ => crate::modals::ModalKind::Rewind,
                };
                if self.state.overlay.modals().kind() == Some(modal) {
                    self.dispatch_workbench(WorkbenchAction::CloseModal, window, cx);
                }
                self.toasts_push_ui(
                    ToastLevel::Success,
                    crate::i18n::LocalizedSource::from_localized(kind.success_label()),
                    None,
                    cx,
                );
                self.resync_snapshot(cx);
                self.dispatch_workbench(WorkbenchAction::RetryDiff, window, cx);
            }
            self.sync_chrome(cx);
            return;
        }
        if kind == PendingRequestKind::WorkspaceSymbols {
            self.apply_symbol_search_result(context.as_ref(), result, cx);
            return;
        }
        if matches!(
            kind,
            PendingRequestKind::NativeHistoryResume | PendingRequestKind::NativeHistoryFork
        ) {
            let session = self.overlay_host.update(cx, |host, cx| {
                host.apply_native_history_result(kind, context.as_ref(), result, cx)
            });
            if let Some(session) = session {
                self.state
                    .tabs
                    .open(crate::ui::tabs::SessionTab::from_summary(&session));
                if let soxu_protocol::SessionTarget::Workspace { workspace_id } = &session.target {
                    self.dispatch_workbench(
                        WorkbenchAction::ActivateWorkspace(workspace_id.clone()),
                        window,
                        cx,
                    );
                }
                if self.state.overlay.modals().kind() == Some(crate::modals::ModalKind::Inspector) {
                    self.dispatch_workbench(WorkbenchAction::CloseModal, window, cx);
                }
                self.resync_snapshot(cx);
                self.toasts_push_ui(
                    ToastLevel::Success,
                    crate::i18n::LocalizedSource::from_localized(kind.success_label()),
                    None,
                    cx,
                );
            }
            self.sync_chrome(cx);
            self.publish_right_panel(cx);
            return;
        }
        if self.apply_overlay_result(kind, context.as_ref(), result, cx) {
            self.sync_chrome(cx);
            return;
        }
        if kind == PendingRequestKind::GetStateSnapshot {
            self.push_error_toast_ui(
                kind.failure_title(),
                unexpected_result_summary_source(),
                unexpected_result_remediation_source(),
                cx,
            );
            return;
        }
        if matches!(context, Some(RequestContext::QuickChatFirstMessage)) {
            self.settle_first_message(kind, result, window, cx);
            return;
        }
        if let RpcResultData::QuickChatCreated(chat) = result {
            self.state.tabs.open(SessionTab::new(
                chat.chat_id.clone(),
                chat.title.clone(),
                chat.agent_id.clone(),
                TabStatus::Idle,
            ));
        }
        match (kind, context) {
            (
                PendingRequestKind::UpdatePreferences,
                Some(RequestContext::Preferences {
                    previous,
                    requested,
                }),
            ) => {
                if self.preferences.current() == requested.as_ref() {
                    if let RpcResultData::PreferencesUpdated(preferences) = result {
                        self.sync_preferences(preferences.clone(), window, cx);
                    } else {
                        self.sync_preferences(*previous, window, cx);
                        self.push_error_toast_ui(
                            kind.failure_title(),
                            unexpected_result_summary_source(),
                            unexpected_result_remediation_source(),
                            cx,
                        );
                    }
                }
                return;
            }
            (
                PendingRequestKind::ListSchedules,
                Some(RequestContext::Schedules {
                    workspace_id,
                    generation,
                }),
            ) => {
                match result {
                    RpcResultData::Schedule(soxu_protocol::ScheduleCommandResult::Listed(list))
                        if list.workspace_id == workspace_id =>
                    {
                        self.set_schedule_result(
                            &workspace_id,
                            Some(generation),
                            Ok(list.schedules.clone()),
                            cx,
                        );
                    }
                    _ => self.set_schedule_failure_source(
                        &workspace_id,
                        Some(generation),
                        unexpected_result_summary_source(),
                        cx,
                    ),
                }
                return;
            }
            (
                PendingRequestKind::ScheduleCreate,
                Some(RequestContext::ScheduleCreate { workspace_id }),
            )
            | (
                PendingRequestKind::ScheduleAction,
                Some(RequestContext::ScheduleAction { workspace_id, .. }),
            ) => {
                let _ = workspace_id;
                self.reload_schedules(cx);
                self.settle_schedule_form();
                self.toasts_push_ui(
                    ToastLevel::Success,
                    crate::i18n::LocalizedSource::from_localized(kind.success_label()),
                    None,
                    cx,
                );
                return;
            }
            (
                PendingRequestKind::SubmitTurn,
                Some(RequestContext::SubmitTurn {
                    session_id,
                    text,
                    chips,
                    ..
                }),
            ) => {
                if matches!(result, RpcResultData::TurnSubmitted { .. }) {
                    self.composer.update(cx, |composer, cx| {
                        composer.submit_succeeded(&session_id, &text, &chips, window, cx);
                    });
                } else {
                    self.push_error_toast_ui(
                        kind.failure_title(),
                        crate::i18n::LocalizedSource::from_localized(copy::TURN_ACK_MISSING),
                        crate::i18n::LocalizedSource::from_localized(copy::TURN_ACK_HINT),
                        cx,
                    );
                    return;
                }
            }
            (PendingRequestKind::Archive | PendingRequestKind::ForgetWorkspace, _)
                if matches!(result, RpcResultData::Ack) =>
            {
                self.resync_snapshot(cx);
            }
            (PendingRequestKind::DetachSubagent, Some(RequestContext::DetachSubagent { .. }))
                if let RpcResultData::SubagentDetached(session) = result =>
            {
                self.composer
                    .update(cx, |composer, cx| composer.update_session(session, cx));
                self.state.tabs.open(SessionTab::from_summary(session));
            }
            (
                PendingRequestKind::Archive
                | PendingRequestKind::ForgetWorkspace
                | PendingRequestKind::DetachSubagent,
                _,
            ) => {
                self.push_error_toast_ui(
                    kind.failure_title(),
                    unexpected_result_summary_source(),
                    unexpected_result_remediation_source(),
                    cx,
                );
                return;
            }
            (PendingRequestKind::StopTurn, Some(RequestContext::InterruptStop { request })) => {
                if !matches!(result, RpcResultData::Ack) {
                    self.interrupts.stop_failed(&request.session_id);
                    self.push_error_toast_ui(
                        kind.failure_title(),
                        crate::i18n::LocalizedSource::from_localized(copy::STOP_ACK_MISSING),
                        crate::i18n::LocalizedSource::from_localized(copy::STOP_ACK_HINT),
                        cx,
                    );
                    return;
                }
                if let Some(next) = self.interrupts.stop_succeeded(&request.session_id) {
                    self.send_interrupt_submit(next, cx);
                } else {
                    self.composer.update(cx, |composer, cx| {
                        composer.show_pending_source(
                            crate::i18n::LocalizedSource::from_localized(copy::INTERRUPT_WAIT_IDLE),
                            cx,
                        );
                    });
                }
                return;
            }
            (
                PendingRequestKind::SwitchSessionCapabilities,
                Some(RequestContext::PermissionSwitch {
                    session_id,
                    requested,
                    previous,
                }),
            ) => {
                self.composer.update(cx, |composer, cx| {
                    composer.permission_settled(&session_id, requested, Some(previous), true, cx);
                });
            }
            (
                PendingRequestKind::CancelQueuedTurn,
                Some(RequestContext::CancelQueued {
                    session_id,
                    item,
                    refill,
                    ..
                }),
            ) if refill => {
                self.composer.update(cx, |composer, cx| {
                    composer.refill_queued(
                        &session_id,
                        item.text.clone(),
                        item.chips.clone(),
                        window,
                        cx,
                    );
                });
            }
            (
                PendingRequestKind::ResolveApproval,
                Some(RequestContext::ResolveApproval { approval_id, .. }),
            ) => {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.approval_settled(&approval_id, None, cx);
                });
            }
            (PendingRequestKind::SubmitUserInput, Some(RequestContext::SubmitUserInput { .. }))
                if matches!(result, RpcResultData::Ack) =>
            {
                self.toasts_push_ui(
                    ToastLevel::Info,
                    crate::i18n::LocalizedSource::from_localized(copy::USER_INPUT_ACK),
                    None,
                    cx,
                );
                return;
            }
            (
                PendingRequestKind::WorkspaceDiff
                | PendingRequestKind::DiffReview
                | PendingRequestKind::WorkspaceFiles
                | PendingRequestKind::CheckpointsList
                | PendingRequestKind::CheckpointsCompare
                | PendingRequestKind::ScriptsList
                | PendingRequestKind::ScriptRun
                | PendingRequestKind::ScriptStop
                | PendingRequestKind::PtyOpen
                | PendingRequestKind::PtyWrite
                | PendingRequestKind::PtyResize
                | PendingRequestKind::ScriptInspect,
                Some(context),
            ) => {
                // 右栏数据回填：走右栏状态机，不弹成功 Toast。
                self.apply_inspector_result(&context, request_id, result, cx);
                return;
            }
            (PendingRequestKind::OpenWorkspace, Some(RequestContext::OpenWorkspace { path })) => {
                if let RpcResultData::WorkspaceOpened(workspace) = result {
                    // 只选中：展开所属项目 + 选中该工作区都交给 reducer 的
                    // `RevealWorkspace`（唯一状态持有者，纯内存可测），不新建第二份状态。
                    self.dispatch_workbench(
                        WorkbenchAction::RevealWorkspace {
                            project_id: workspace.project_id.clone(),
                            workspace_id: workspace.workspace_id.clone(),
                        },
                        window,
                        cx,
                    );
                    // 新行由既有快照刷新通道收敛，不重建面板与页签。
                    self.dispatch_workbench(WorkbenchAction::RefreshSnapshot, window, cx);
                    let (project, branch, display) = (
                        workspace.project_name.clone(),
                        workspace.branch.clone(),
                        workspace.display_path.clone(),
                    );
                    self.toasts_push_ui(
                        ToastLevel::Success,
                        copy::workspace_opened_source(project),
                        Some(copy::workspace_opened_detail_source(display, branch, path)),
                        cx,
                    );
                }
                return;
            }
            (PendingRequestKind::ClaimPairing, Some(RequestContext::ClaimPairing { .. })) => {
                self.settle_claim_pairing(result, window, cx);
                return;
            }
            (
                PendingRequestKind::PairingRevoke,
                Some(RequestContext::PairingRevoke { device_id }),
            ) => {
                self.settle_pairing_revoke(Some(device_id.as_str()), cx);
                self.dispatch_workbench(WorkbenchAction::RefreshSnapshot, window, cx);
                return;
            }
            _ => {}
        }
        self.toasts_push_ui(
            ToastLevel::Success,
            crate::i18n::LocalizedSource::from_localized(kind.success_label()),
            None,
            cx,
        );
    }
}
