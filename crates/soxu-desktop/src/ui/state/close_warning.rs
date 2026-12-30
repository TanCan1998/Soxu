//! 关闭/移除确认绑定到实际目标与仍可见的提示，不把历史 Diff 当作未提交变更。

use super::*;
use crate::i18n::{LocalizedSource, MsgKey};
use crate::right_panel::diff::DiffBase;

#[derive(Debug, PartialEq, Eq)]
enum CloseTarget {
    Workspace(String),
    Tab(String),
}

#[derive(Debug)]
pub(super) struct PendingClose {
    target: CloseTarget,
    workspace_id: String,
    toast_id: u64,
}

impl WorkbenchState {
    pub(super) fn allow_forget_workspace(&mut self, id: &str, ctx: &ActionContext<'_>) -> bool {
        self.allow_close(CloseTarget::Workspace(id.to_owned()), Some(id), ctx.now_ms)
    }

    pub(super) fn allow_close_tab(&mut self, id: &str, ctx: &ActionContext<'_>) -> bool {
        let workspace = ctx.snapshot.and_then(|snapshot| {
            snapshot.sessions.iter().find_map(|session| {
                if session.session_id == id
                    && let soxu_protocol::SessionTarget::Workspace { workspace_id } =
                        &session.target
                {
                    Some(workspace_id.as_str())
                } else {
                    None
                }
            })
        });
        self.allow_close(CloseTarget::Tab(id.to_owned()), workspace, ctx.now_ms)
    }

    fn allow_close(&mut self, target: CloseTarget, workspace: Option<&str>, now_ms: u64) -> bool {
        let pending = self.pending_close.take();
        let panel = &self.right_panel;
        let dirty_workspace = workspace.filter(|id| {
            self.settings().preferences().warn_uncommitted_on_close
                && panel.bound_workspace.as_deref() == Some(*id)
                && panel.diff.base == DiffBase::Uncommitted
                && panel.diff.load == DiffLoadState::Ready
                && !panel.diff.files.is_empty()
        });
        let Some(workspace_id) = dirty_workspace else {
            if let Some(pending) = pending {
                self.toasts.dismiss(pending.toast_id);
            }
            return true;
        };
        if let Some(pending) = pending {
            let confirmed = pending.target == target
                && pending.workspace_id == workspace_id
                && self
                    .toasts
                    .iter()
                    .any(|toast| toast.id == pending.toast_id && toast.expires_at_ms > now_ms);
            self.toasts.dismiss(pending.toast_id);
            if confirmed {
                return true;
            }
        }
        let (title, hint) = match &target {
            CloseTarget::Workspace(_) => (
                MsgKey::WorkspaceForgetDirty,
                MsgKey::WorkspaceForgetDirtyHint,
            ),
            CloseTarget::Tab(_) => (MsgKey::WorkspaceCloseDirty, MsgKey::WorkspaceCloseDirtyHint),
        };
        let toast_id = self.toasts.push_ui(
            ToastLevel::Warning,
            LocalizedSource::new(title.as_str()),
            Some(LocalizedSource::new(hint.as_str())),
            now_ms,
        );
        self.pending_close = Some(PendingClose {
            target,
            workspace_id: workspace_id.to_owned(),
            toast_id,
        });
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxu_protocol::{GitPathChange, GitPathChangeKind};

    #[test]
    fn only_current_dirty_workspace_with_enabled_warning_needs_repeat() {
        let mut state = WorkbenchState::new();
        state.right_panel.rebind_workspace(Some("one"));
        state
            .right_panel
            .diff
            .set_files(vec![crate::right_panel::DiffFile::new(
                GitPathChange {
                    path: "src/lib.rs".into(),
                    previous_path: None,
                    kind: GitPathChangeKind::Modified,
                },
                1,
                0,
            )]);
        state.right_panel.diff.load = DiffLoadState::Ready;
        let catalog = SearchCatalog::seeded();
        let ctx = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: true,
            snapshot: None,
            narrow: false,
            sidebar_narrow: false,
            capabilities: None,
        };
        assert!(state.allow_forget_workspace("two", &ctx));
        assert!(!state.allow_forget_workspace("one", &ctx));
        assert!(state.allow_forget_workspace("one", &ctx));
        assert!(!state.allow_forget_workspace("one", &ctx));
        let expired = ActionContext {
            now_ms: ToastLevel::Warning.dwell_ms(),
            ..ctx
        };
        assert!(
            !state.allow_forget_workspace("one", &expired),
            "过期确认不能放行"
        );
        state.right_panel.diff.base = DiffBase::default_base_ref();
        assert!(state.allow_forget_workspace("one", &ctx));
        state.right_panel.diff.base = DiffBase::Uncommitted;
        state
            .overlay
            .settings_mut()
            .apply_patch(crate::settings::SettingsPatch::ToggleWarnUncommitted);
        assert!(state.allow_forget_workspace("one", &ctx));
    }
}
