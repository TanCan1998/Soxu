//! 带上下文请求与运行中打断协调。

use super::*;
use crate::i18n::text::shell as copy;

impl WorkbenchShell {
    pub(super) fn resync_snapshot(&mut self, cx: &mut Context<Self>) {
        if self.daemon.snapshot_refresh.is_some() {
            return;
        }
        let kind = PendingRequestKind::GetStateSnapshot;
        let Some(connection) = &self.connection else {
            self.push_error_toast_ui(
                kind.failure_title(),
                crate::i18n::LocalizedSource::from_localized(copy::DAEMON_THREAD_MISSING),
                crate::i18n::LocalizedSource::from_localized(copy::RECONNECT_HINT),
                cx,
            );
            return;
        };
        match connection.resync_snapshot() {
            Ok(request_id) => {
                self.daemon.snapshot_refresh = Some(request_id.clone());
                self.requests.begin_with_context(request_id, kind, None);
                self.sync_statusbar(cx);
            }
            Err(error) => {
                let summary = error.summary_source();
                let remediation = error.remediation_source();
                let actionable = error.actionable();
                let text =
                    crate::i18n::LocalizedErrorText::new(summary.clone(), remediation.clone());
                self.on_request_failed_ui(kind, None, None, &actionable, &text, cx);
                self.push_error_toast_ui(kind.failure_title(), summary, remediation, cx);
            }
        }
    }

    pub(super) fn send_request_with_context(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        context: Option<RequestContext>,
        cx: &mut Context<Self>,
    ) {
        let quiet = matches!(
            context,
            Some(RequestContext::EnvironmentDiagnostics { periodic: true, .. })
        ) || kind == PendingRequestKind::WorkspaceSymbols;
        let Some(connection) = &self.connection else {
            let summary = crate::i18n::LocalizedSource::from_localized(copy::DAEMON_THREAD_MISSING);
            let remediation =
                crate::i18n::LocalizedSource::from_localized(copy::DAEMON_THREAD_HINT);
            let error = crate::daemon::transport_error(summary.render(), remediation.render());
            let text = crate::i18n::LocalizedErrorText::new(summary.clone(), remediation.clone());
            self.on_request_failed_ui(kind, context, None, &error, &text, cx);
            if !quiet {
                self.push_error_toast_ui(kind.failure_title(), summary, remediation, cx);
            }
            return;
        };
        let command = crate::ui::commands::with_default_permission(
            command,
            self.preferences.current().default_perm_mode,
        );
        match connection.request(command) {
            Ok(request_id) => {
                self.requests.begin_with_context(request_id, kind, context);
                self.sync_statusbar(cx);
            }
            Err(error) => {
                let summary = error.summary_source();
                let remediation = error.remediation_source();
                let actionable = error.actionable();
                let text =
                    crate::i18n::LocalizedErrorText::new(summary.clone(), remediation.clone());
                self.on_request_failed_ui(kind, context, None, &actionable, &text, cx);
                if !quiet {
                    self.push_error_toast_ui(kind.failure_title(), summary, remediation, cx);
                }
            }
        }
    }

    pub(super) fn begin_interrupt(&mut self, request: InterruptRequest, cx: &mut Context<Self>) {
        let session_id = request.session_id.clone();
        let deadline = self.now_ms.saturating_add(INTERRUPT_IDLE_TIMEOUT_MS);
        if !self.interrupts.begin(request.clone(), deadline) {
            let message =
                crate::i18n::LocalizedSource::from_localized(copy::INTERRUPT_DUPLICATE_HINT);
            self.composer.update(cx, |composer, cx| {
                composer.show_pending_source(message.clone(), cx);
            });
            self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(copy::INTERRUPT_DUPLICATE),
                Some(message),
                cx,
            );
            return;
        }
        self.composer.update(cx, |composer, cx| {
            composer.show_pending_source(
                crate::i18n::LocalizedSource::from_localized(copy::INTERRUPT_STOPPING),
                cx,
            );
        });
        self.send_request_with_context(
            PendingRequestKind::StopTurn,
            crate::ui::commands::stop_turn(session_id),
            Some(RequestContext::InterruptStop { request }),
            cx,
        );
    }

    pub(super) fn send_interrupt_submit(
        &mut self,
        request: InterruptRequest,
        cx: &mut Context<Self>,
    ) {
        self.composer.update(cx, |composer, cx| {
            composer.show_pending_source(
                crate::i18n::LocalizedSource::from_localized(copy::INTERRUPT_SENDING),
                cx,
            );
        });
        // 已确认空闲时发送 `Queue`：正常情况下立即开启新回合；若其它客户端
        // 恰好抢先开启回合，服务端会安全排队而不是再次拒绝 Interrupt。
        let behavior = ActiveTurnBehavior::Queue;
        self.send_request_with_context(
            PendingRequestKind::SubmitTurn,
            crate::ui::commands::submit_turn(
                request.session_id.clone(),
                request.text.clone(),
                request.chips.clone(),
                behavior,
                request.handoff.clone(),
                request.handoff_scope,
            ),
            Some(RequestContext::SubmitTurn {
                session_id: request.session_id,
                text: request.text,
                chips: request.chips,
                behavior,
            }),
            cx,
        );
    }

    pub(super) fn pending_idle_sessions<'a>(
        &self,
        snapshot: &'a StateSnapshot,
    ) -> impl Iterator<Item = &'a str> {
        snapshot
            .sessions
            .iter()
            .filter(|session| {
                session.lifecycle == TurnLifecycleState::Idle
                    && self.interrupts.is_pending(&session.session_id)
            })
            .map(|session| session.session_id.as_str())
    }

    pub(super) fn on_session_idle(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if let Some(request) = self.interrupts.observe_idle(session_id) {
            self.send_interrupt_submit(request, cx);
        }
    }
}
