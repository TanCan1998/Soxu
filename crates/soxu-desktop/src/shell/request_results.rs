//! 请求结局分派与可执行 Toast。

use super::*;
use crate::i18n::text::shell as copy;

/// 将桌面生成的错误字段归一化到当前 UI 语言（worker 可能在切换前已产出文本）。
fn localized_actionable_error(
    error: &soxu_protocol::ActionableError,
) -> soxu_protocol::ActionableError {
    soxu_protocol::ActionableError::new(
        error.code,
        crate::i18n::relocalize_text(&error.summary_zh),
        crate::i18n::relocalize_text(&error.impact_scope_zh),
        crate::i18n::relocalize_text(&error.remediation_zh),
    )
}

impl WorkbenchShell {
    pub(super) fn report_resolutions(
        &mut self,
        resolutions: impl IntoIterator<Item = RequestResolution>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for resolution in resolutions {
            if self.daemon.snapshot_refresh.as_deref() == Some(resolution.request_id.as_str()) {
                self.daemon.snapshot_refresh = None;
            }
            let transport_uncertain = matches!(&resolution.outcome, RequestOutcome::Transport(_));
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
                    self.toasts_push(
                        ToastLevel::Success,
                        resolution.kind.success_label().to_owned(),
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
                RequestOutcome::Failed(error) | RequestOutcome::Transport(error) => {
                    if transport_uncertain {
                        self.query_git_operation_status(resolution.context.as_ref(), cx);
                    }
                    let error = localized_actionable_error(&error);
                    self.on_request_failed(
                        resolution.kind,
                        resolution.context,
                        Some(&resolution.request_id),
                        &error,
                        cx,
                    );
                    let (title, summary, remediation) = (
                        resolution.kind.failure_title().to_owned(),
                        error.summary_zh.clone(),
                        error.remediation_zh.clone(),
                    );
                    self.push_error_toast(&title, summary, remediation, cx);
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
        let localized_error = localized_actionable_error(error);
        let error = &localized_error;
        let message = copy::error_detail(error.summary_zh.trim(), error.remediation_zh.trim());
        if self.apply_overlay_failure(kind, context.as_ref(), &message, cx) {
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
                self.fail_first_message(&message, cx)
            }
            (
                PendingRequestKind::ListSchedules,
                Some(RequestContext::Schedules {
                    workspace_id,
                    generation,
                }),
            ) => {
                self.set_schedule_result(&workspace_id, Some(generation), Err(message), cx);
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
                self.fail_schedule_write(&workspace_id, message, cx);
            }
            (PendingRequestKind::SubmitTurn, _) => {
                self.composer
                    .update(cx, |composer, cx| composer.submit_failed(&message, cx));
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
            (PendingRequestKind::StopTurn, Some(RequestContext::InterruptStop { request })) => {
                self.interrupts.stop_failed(&request.session_id);
                self.composer.update(cx, |composer, cx| {
                    composer.submit_failed(copy::interrupt_prepare_failed(message), cx);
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
                let notice = copy::queue_action_failed(action, message);
                self.composer.update(cx, |composer, cx| {
                    composer.restore_queue_item(&session_id, index, item, cx);
                    composer.show_notice(&notice, cx);
                });
            }
            (
                PendingRequestKind::PromoteQueuedTurn,
                Some(RequestContext::PromoteQueued { session_id, queue }),
            ) => {
                let notice = copy::queue_promotion_failed(message);
                self.composer.update(cx, |composer, cx| {
                    composer.restore_queue(&session_id, queue, cx);
                    composer.show_notice(&notice, cx);
                });
            }
            (
                PendingRequestKind::ResolveApproval,
                Some(RequestContext::ResolveApproval { approval_id, .. }),
            ) => {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.approval_settled(&approval_id, Some(message), cx);
                });
            }
            (
                PendingRequestKind::SubmitUserInput,
                Some(RequestContext::SubmitUserInput { request_id }),
            ) => {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.ask_settled(&request_id, Some(message), cx);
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
            ) => self.apply_inspector_failure(&context, request_id, error, cx),
            (PendingRequestKind::ClaimPairing, _) => self.state.pairing.claim_settled(Err(message)),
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
        if self.apply_overlay_result(kind, context.as_ref(), result, cx) {
            self.sync_chrome(cx);
            return;
        }
        if kind == PendingRequestKind::GetStateSnapshot {
            let error = unexpected_result_error();
            self.push_error_toast(
                kind.failure_title(),
                error.summary_zh,
                error.remediation_zh,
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
                        let error = unexpected_result_error();
                        self.sync_preferences(*previous, window, cx);
                        self.push_error_toast(
                            kind.failure_title(),
                            error.summary_zh,
                            error.remediation_zh,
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
                let rows =
                    match result {
                        RpcResultData::Schedule(soxu_protocol::ScheduleCommandResult::Listed(
                            list,
                        )) if list.workspace_id == workspace_id => Ok(list.schedules.clone()),
                        _ => Err(unexpected_result_error().summary_zh),
                    };
                self.set_schedule_result(&workspace_id, Some(generation), rows, cx);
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
                let label = kind.success_label().to_owned();
                self.toasts_push(ToastLevel::Success, label, None, cx);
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
                    self.push_error_toast(
                        kind.failure_title(),
                        copy::TURN_ACK_MISSING.to_owned(),
                        copy::TURN_ACK_HINT.to_owned(),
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
                let error = unexpected_result_error();
                self.push_error_toast(
                    kind.failure_title(),
                    error.summary_zh,
                    error.remediation_zh,
                    cx,
                );
                return;
            }
            (PendingRequestKind::StopTurn, Some(RequestContext::InterruptStop { request })) => {
                if !matches!(result, RpcResultData::Ack) {
                    self.interrupts.stop_failed(&request.session_id);
                    self.push_error_toast(
                        kind.failure_title(),
                        copy::STOP_ACK_MISSING.to_owned(),
                        copy::STOP_ACK_HINT.to_owned(),
                        cx,
                    );
                    return;
                }
                if let Some(next) = self.interrupts.stop_succeeded(&request.session_id) {
                    self.send_interrupt_submit(next, cx);
                } else {
                    self.composer.update(cx, |composer, cx| {
                        composer.show_pending(copy::INTERRUPT_WAIT_IDLE, cx);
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
                self.toasts_push(ToastLevel::Info, copy::USER_INPUT_ACK.to_owned(), None, cx);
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
                    self.toasts_push(
                        ToastLevel::Success,
                        copy::workspace_opened(project),
                        Some(copy::workspace_opened_detail(display, branch, path)),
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
        let label = kind.success_label().to_owned();
        self.toasts_push(ToastLevel::Success, label, None, cx);
    }
}
