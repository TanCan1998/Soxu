//! 请求结局前置守卫与不打断交互的后台探测错误呈现。
//!
//! 从 `request_results.rs` 拆出，避免继续扩大已超过 500 行的结果分派器。

use super::*;
use crate::daemon::UiTransportError;

impl WorkbenchShell {
    /// 返回是否丢弃该结局，以及是否为静默周期探测。
    pub(super) fn resolution_gate(&self, resolution: &RequestResolution, cx: &App) -> (bool, bool) {
        let context = resolution.context.as_ref();
        let quiet = matches!(
            context,
            Some(RequestContext::EnvironmentDiagnostics { periodic: true, .. })
        );
        let skip = match resolution.kind {
            PendingRequestKind::EnvironmentDiagnostics => {
                !self.environment_diagnostics_available()
                    || !self.overlay_host.read(cx).current_diagnostics(context)
            }
            PendingRequestKind::PairingOffer => {
                self.daemon.status.state != ConnectionState::Online
                    || !self.overlay_host.read(cx).current_pairing_request(context)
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
            self.push_error_toast_external(
                kind.failure_title(),
                &error.summary_zh,
                &error.remediation_zh,
                cx,
            );
        }
    }
}
