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

/// 侧栏菜单与动作层共用的移除登记准入规则。
pub(crate) fn forget_workspace_reason(
    connected: bool,
    capabilities: Option<&soxu_protocol::DaemonFeatureSet>,
    workspace: Option<&soxu_protocol::WorkspaceSummary>,
) -> Option<crate::i18n::MsgKey> {
    use crate::i18n::MsgKey;
    if !connected {
        return Some(MsgKey::WorkspaceForgetOffline);
    }
    if !capabilities
        .is_some_and(|set| set.is_enabled(soxu_protocol::DaemonFeature::WorkspaceRegistry))
    {
        return Some(MsgKey::WorkspaceForgetUnsupported);
    }
    let Some(workspace) = workspace else {
        return Some(MsgKey::WorkspaceForgetMissing);
    };
    if workspace.workspace_id.starts_with("worktree:")
        || matches!(
            workspace.isolation,
            soxu_protocol::WorkspaceIsolation::Worktree { .. }
        )
    {
        return Some(MsgKey::WorkspaceForgetManaged);
    }
    None
}
