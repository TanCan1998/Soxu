//! 关闭确认绑定整组目标；仅当前未提交 Diff 与快照同时证明干净时放行。

use super::*;
use crate::i18n::{LocalizedSource, MsgKey};
use crate::right_panel::diff::DiffBase;
use soxu_protocol::SessionTarget;

#[derive(Debug, PartialEq, Eq)]
enum CloseTarget {
    Workspace(String),
    Tabs(Vec<String>),
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Risk {
    Clean,
    Unknown,
    Dirty,
}

#[derive(Debug)]
pub(super) struct PendingClose {
    target: CloseTarget,
    sessions: Vec<(String, SessionTarget)>,
    workspaces: Vec<String>,
    connected: bool,
    toast_id: u64,
}

fn session_target(snapshot: &StateSnapshot, id: &str) -> Option<SessionTarget> {
    snapshot
        .sessions
        .iter()
        .find(|session| {
            session.session_id == id
                || matches!(&session.target, SessionTarget::QuickChat { chat_id } if chat_id == id)
        })
        .map(|session| session.target.clone())
}

impl WorkbenchState {
    pub(crate) fn cancel_close_confirmation(&mut self) {
        if let Some(pending) = self.pending_close.take() {
            self.toasts.dismiss(pending.toast_id);
        }
    }

    /// 连接、偏好、目标与提示任一失效时，不保留上一次授权。
    pub(crate) fn reconcile_close_confirmation(
        &mut self,
        connected: bool,
        snapshot: Option<&StateSnapshot>,
        now_ms: u64,
    ) {
        let invalid = self.pending_close.as_ref().is_some_and(|pending| {
            !self.settings().preferences().warn_uncommitted_on_close
                || pending.connected != connected
                || !self.toasts.iter().any(|toast| toast.id == pending.toast_id && toast.expires_at_ms > now_ms)
                || matches!(&pending.target, CloseTarget::Tabs(ids) if ids.iter().any(|id| self.tabs.tab(id).is_none()))
                || snapshot.is_some_and(|snapshot| {
                    pending.sessions.iter().any(|(id, target)| session_target(snapshot, id).as_ref() != Some(target))
                        || pending.workspaces.iter().any(|id| !snapshot.workspaces.iter().any(|workspace| &workspace.workspace_id == id))
                })
        });
        if invalid {
            self.cancel_close_confirmation();
        }
    }

    pub(super) fn dismiss_close_confirmation(&mut self, toast_id: u64) {
        if self
            .pending_close
            .as_ref()
            .is_some_and(|pending| pending.toast_id == toast_id)
        {
            self.cancel_close_confirmation();
        }
    }

    pub(super) fn allow_forget_workspace(&mut self, id: &str, ctx: &ActionContext<'_>) -> bool {
        self.allow_close(CloseTarget::Workspace(id.to_owned()), ctx)
    }

    pub(super) fn allow_close_tabs(&mut self, ids: &[String], ctx: &ActionContext<'_>) -> bool {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() || ids.iter().any(|id| self.tabs.tab(id).is_none()) {
            self.cancel_close_confirmation();
            return false;
        }
        self.allow_close(CloseTarget::Tabs(ids), ctx)
    }

    fn workspace_risk(&self, id: &str, ctx: &ActionContext<'_>) -> Risk {
        let panel = &self.right_panel;
        let current = panel.bound_workspace.as_deref() == Some(id)
            && panel.diff.base == DiffBase::Uncommitted;
        let stat = ctx.snapshot.and_then(|snapshot| {
            snapshot
                .workspaces
                .iter()
                .find(|workspace| workspace.workspace_id == id)
        });
        if stat.is_some_and(|workspace| !workspace.diff_stat.trim().is_empty())
            || (current && !panel.diff.files.is_empty())
        {
            Risk::Dirty
        } else if ctx.connected
            && current
            && panel.diff.load == DiffLoadState::Ready
            && stat.is_some()
        {
            Risk::Clean
        } else {
            Risk::Unknown
        }
    }

    fn allow_close(&mut self, target: CloseTarget, ctx: &ActionContext<'_>) -> bool {
        self.reconcile_close_confirmation(ctx.connected, ctx.snapshot, ctx.now_ms);
        if !self.settings().preferences().warn_uncommitted_on_close {
            self.cancel_close_confirmation();
            return true;
        }
        let mut sessions = Vec::new();
        let mut workspaces = Vec::new();
        let risk = match &target {
            CloseTarget::Workspace(id) => {
                workspaces.push(id.clone());
                self.workspace_risk(id, ctx)
            }
            CloseTarget::Tabs(ids) => ids
                .iter()
                .map(|id| {
                    match ctx
                        .snapshot
                        .and_then(|snapshot| session_target(snapshot, id))
                    {
                        Some(target) => {
                            sessions.push((id.clone(), target.clone()));
                            match target {
                                SessionTarget::Workspace { workspace_id } => {
                                    let risk = self.workspace_risk(&workspace_id, ctx);
                                    workspaces.push(workspace_id);
                                    risk
                                }
                                SessionTarget::QuickChat { .. } => Risk::Clean,
                            }
                        }
                        None => Risk::Unknown,
                    }
                })
                .max()
                .unwrap_or(Risk::Unknown),
        };
        workspaces.sort_unstable();
        workspaces.dedup();
        // 只跟踪曾在快照中存在的工作区；无快照时仍可确认未知状态。
        workspaces.retain(|id| {
            ctx.snapshot.is_some_and(|snapshot| {
                snapshot
                    .workspaces
                    .iter()
                    .any(|workspace| &workspace.workspace_id == id)
            })
        });
        let confirmed = self.pending_close.as_ref().is_some_and(|pending| {
            pending.target == target
                && pending.sessions == sessions
                && pending.workspaces == workspaces
        });
        self.cancel_close_confirmation();
        if risk == Risk::Clean || confirmed {
            return true;
        }
        let (title, hint) = match (&target, risk) {
            (CloseTarget::Workspace(_), Risk::Dirty) => (
                MsgKey::WorkspaceForgetDirty,
                MsgKey::WorkspaceForgetDirtyHint,
            ),
            (CloseTarget::Workspace(_), _) => (
                MsgKey::WorkspaceForgetUnknown,
                MsgKey::WorkspaceForgetDirtyHint,
            ),
            (CloseTarget::Tabs(ids), Risk::Dirty) if ids.len() == 1 => {
                (MsgKey::WorkspaceCloseDirty, MsgKey::WorkspaceCloseDirtyHint)
            }
            (CloseTarget::Tabs(ids), _) if ids.len() == 1 => (
                MsgKey::WorkspaceCloseUnknown,
                MsgKey::WorkspaceCloseDirtyHint,
            ),
            (CloseTarget::Tabs(_), Risk::Dirty) => (
                MsgKey::WorkspaceCloseBatchDirty,
                MsgKey::WorkspaceCloseBatchHint,
            ),
            (CloseTarget::Tabs(_), _) => (
                MsgKey::WorkspaceCloseBatchUnknown,
                MsgKey::WorkspaceCloseBatchHint,
            ),
        };
        let toast_id = self.toasts.push_ui(
            ToastLevel::Warning,
            LocalizedSource::new(title.as_str()),
            Some(LocalizedSource::new(hint.as_str())),
            ctx.now_ms,
        );
        self.pending_close = Some(PendingClose {
            target,
            sessions,
            workspaces,
            connected: ctx.connected,
            toast_id,
        });
        false
    }
}

#[cfg(test)]
mod tests;
