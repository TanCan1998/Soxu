//! 请求结局前置守卫与不打断交互的后台探测错误呈现。
//!
//! 从 `request_results.rs` 拆出，避免继续扩大已超过 500 行的结果分派器。

use super::*;
use crate::daemon::UiTransportError;

impl WorkbenchShell {
    /// 返回是否丢弃该结局，以及是否为静默周期探测。
    pub(super) fn resolution_gate(
        &mut self,
        resolution: &RequestResolution,
        cx: &mut Context<Self>,
    ) -> (bool, bool) {
        let context = resolution.context.as_ref();
        let quiet = matches!(
            context,
            Some(RequestContext::EnvironmentDiagnostics { periodic: true, .. })
        ) || resolution.kind == PendingRequestKind::WorkspaceSymbols;
        let skip = match resolution.kind {
            PendingRequestKind::EnvironmentDiagnostics => {
                !self.environment_diagnostics_available()
                    || !self.overlay_host.read(cx).current_diagnostics(context)
            }
            PendingRequestKind::CommitExecute | PendingRequestKind::RewindExecute => !self
                .overlay_host
                .read(cx)
                .current_git_execute_request(context),
            PendingRequestKind::WorkspaceDiff => context.is_some_and(|context| {
                self.context_is_stale(context, cx) || matches!(context, RequestContext::DiffList { base, .. }
                    if !self.state.right_panel.diff.list_request_is_current(base, Some(&resolution.request_id)))
            }),
            PendingRequestKind::CheckpointsList => context.is_none_or(|context| {
                self.context_is_stale(context, cx) || self.checkpoint_failure_is_stale(context, Some(&resolution.request_id))
            }),
            PendingRequestKind::CheckpointsCompare => context.is_none_or(|context| {
                self.context_is_stale(context, cx) || !self.checkpoint_compare_is_current(context, Some(&resolution.request_id))
            }),
            PendingRequestKind::GitOperationStatus => {
                context.is_none_or(|context| self.context_is_stale(context, cx))
            }
            PendingRequestKind::NativeHistoryResume | PendingRequestKind::NativeHistoryFork => {
                let current = self.overlay_host.read(cx).current_history_action(context);
                if current
                    && let Some(RequestContext::NativeHistoryAction {
                        workspace_id,
                        entry_id,
                        action,
                        generation,
                    }) = context
                    && *workspace_id != self.active_workspace_id()
                {
                    self.overlay_host.update(cx, |host, cx| {
                        host.inspector_mut()
                            .finish_history_action(entry_id, *action, *generation);
                        cx.notify();
                    });
                    true
                } else {
                    !current
                }
            }
            PendingRequestKind::PairingOffer => {
                let stale = self.daemon.status.state != ConnectionState::Online
                    || !self.overlay_host.read(cx).current_pairing_request(context);
                if stale {
                    let released = self.overlay_host.update(cx, |host, cx| {
                        let released = host.release_stale_pairing(context);
                        if released {
                            cx.notify();
                        }
                        released
                    });
                    if released {
                        self.sync_overlay_data(cx);
                    }
                }
                stale
            }
            _ => false,
        };
        (skip, quiet)
    }

    /// 周期探测失败由界面状态承接，不新增会消退的错误 Toast。
    pub(super) fn report_ui_failure(
        &mut self,
        quiet: bool,
        kind: PendingRequestKind,
        info: &UiTransportError,
        cx: &mut Context<Self>,
    ) {
        if !quiet {
            if matches!(
                kind,
                PendingRequestKind::EnvironmentDiagnostics
                    | PendingRequestKind::NativeHistory
                    | PendingRequestKind::NativeHistoryResume
                    | PendingRequestKind::NativeHistoryFork
                    | PendingRequestKind::CommitPreview
                    | PendingRequestKind::CommitExecute
                    | PendingRequestKind::RewindPreview
                    | PendingRequestKind::RewindExecute
                    | PendingRequestKind::RewindCheckpoints
                    | PendingRequestKind::GitOperationStatus
            ) {
                let summary = info.summary.render();
                let remediation = info.remediation.render();
                let redact_home = self.preferences.current().redact_home_path;
                let safe_summary = redact_export_text(&summary, redact_home);
                let safe_remediation = redact_export_text(&remediation, redact_home);
                if safe_summary != summary || safe_remediation != remediation {
                    self.push_error_toast_external(
                        kind.failure_title(),
                        &safe_summary,
                        &safe_remediation,
                        cx,
                    );
                    return;
                }
            }
            self.push_error_toast_ui(
                kind.failure_title(),
                info.summary.clone(),
                info.remediation.clone(),
                cx,
            );
        }
    }

    /// 外部/协议错误逐字保留，只控制是否弹出 Toast。
    pub(super) fn report_external_failure(
        &mut self,
        quiet: bool,
        kind: PendingRequestKind,
        error: &soxu_protocol::ActionableError,
        cx: &mut Context<Self>,
    ) {
        if !quiet {
            if matches!(
                kind,
                PendingRequestKind::EnvironmentDiagnostics
                    | PendingRequestKind::NativeHistory
                    | PendingRequestKind::NativeHistoryResume
                    | PendingRequestKind::NativeHistoryFork
                    | PendingRequestKind::CommitPreview
                    | PendingRequestKind::CommitExecute
                    | PendingRequestKind::RewindPreview
                    | PendingRequestKind::RewindExecute
                    | PendingRequestKind::RewindCheckpoints
                    | PendingRequestKind::GitOperationStatus
            ) {
                let redact_home = self.preferences.current().redact_home_path;
                self.push_error_toast_external(
                    kind.failure_title(),
                    &redact_export_text(&error.summary_zh, redact_home),
                    &redact_export_text(&error.remediation_zh, redact_home),
                    cx,
                );
            } else {
                self.push_error_toast_external(
                    kind.failure_title(),
                    &error.summary_zh,
                    &error.remediation_zh,
                    cx,
                );
            }
        }
    }
}
