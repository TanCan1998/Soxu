//! 工作区注册能力判断。

use super::*;

/// 工作区注册能力是否已由本次握手声明。
///
/// 缺省关闭：`None`（旧版守护进程/未连接）与未声明同义，均视为不可用。
#[must_use]
pub(super) fn workspace_registry_available(ctx: &ActionContext<'_>) -> bool {
    ctx.capabilities.is_some_and(|declared| {
        declared.is_enabled(soxu_protocol::DaemonFeature::WorkspaceRegistry)
    })
}
