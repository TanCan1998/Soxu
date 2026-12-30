//! 把当前连接端点与路径隐私偏好投影到浮层只读上下文。

use super::*;

pub(super) fn reconcile_close_confirmation(shell: &mut WorkbenchShell) {
    shell.state.reconcile_close_confirmation(
        shell.daemon.status.state == ConnectionState::Online,
        shell.daemon.projection.snapshot().map(Arc::as_ref),
        shell.now_ms,
    );
}

pub(super) fn attach_connection_context(
    context: &mut overlays::data::OverlayContext,
    shell: &WorkbenchShell,
) {
    context.endpoint_loopback = shell
        .connection
        .as_ref()
        .map(|connection| connection.endpoint().is_loopback());
    context.redact_home = shell.preferences.current().redact_home_path;
}
