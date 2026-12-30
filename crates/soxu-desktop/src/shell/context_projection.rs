//! 把当前连接端点与路径隐私偏好投影到浮层只读上下文。

use super::*;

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
