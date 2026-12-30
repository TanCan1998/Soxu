use super::*;
use soxu_protocol::{GitPathChange, GitPathChangeKind, SessionSummary, WorkspaceSummary};

fn workspace(id: &str, stat: &str) -> WorkspaceSummary {
    WorkspaceSummary {
        workspace_id: id.into(),
        project_id: "project".into(),
        project_name: "fixture".into(),
        display_path: "~/fixture".into(),
        branch: "main".into(),
        isolation: soxu_protocol::WorkspaceIsolation::Local,
        agent_id: "claude".into(),
        model_id: String::new(),
        bucket: Default::default(),
        summary: String::new(),
        diff_stat: stat.into(),
        label: None,
        archived: false,
        needs_recovery: false,
        recovery_reason: None,
        updated_at: chrono::Utc::now(),
    }
}

fn session(id: &str, workspace_id: &str) -> SessionSummary {
    SessionSummary {
        session_id: id.into(),
        target: SessionTarget::Workspace {
            workspace_id: workspace_id.into(),
        },
        title: id.into(),
        agent_id: "claude".into(),
        model_id: String::new(),
        thinking: None,
        permission: Default::default(),
        lifecycle: Default::default(),
        bucket: Default::default(),
        archived: false,
        native_session_id: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    }
}
fn context<'a>(catalog: &'a SearchCatalog, snapshot: &'a StateSnapshot) -> ActionContext<'a> {
    ActionContext {
        now_ms: 0,
        catalog,
        connected: true,
        snapshot: Some(snapshot),
        narrow: false,
        sidebar_narrow: false,
        capabilities: None,
    }
}

#[test]
fn clean_requires_current_ready_uncommitted_and_snapshot() {
    let mut state = WorkbenchState::new();
    let catalog = SearchCatalog::seeded();
    let mut snapshot = StateSnapshot {
        workspaces: vec![
            workspace("one", ""),
            workspace("two", ""),
            workspace("three", "+2 -1"),
        ],
        ..Default::default()
    };
    let ctx = context(&catalog, &snapshot);
    state.right_panel.rebind_workspace(Some("one"));
    state.right_panel.diff.load = DiffLoadState::Ready;
    assert!(state.allow_forget_workspace("one", &ctx));
    assert!(!state.allow_forget_workspace("two", &ctx));
    assert_eq!(
        state.toasts.latest().expect("未知提示").title,
        crate::i18n::tr(MsgKey::WorkspaceForgetUnknown.as_str())
    );
    assert!(state.allow_forget_workspace("two", &ctx));
    assert!(!state.allow_forget_workspace("three", &ctx));
    assert_eq!(
        state.toasts.latest().expect("明确变更").title,
        crate::i18n::tr(MsgKey::WorkspaceForgetDirty.as_str())
    );
    state.right_panel.diff.base = DiffBase::default_base_ref();
    assert!(!state.allow_forget_workspace("one", &ctx));
    state.cancel_close_confirmation();
    state.right_panel.diff.base = DiffBase::Uncommitted;
    for load in [
        DiffLoadState::Idle,
        DiffLoadState::Loading,
        DiffLoadState::Failed {
            summary: "fixture".into(),
            remediation: "retry".into(),
        },
    ] {
        state.right_panel.diff.load = load;
        assert!(!state.allow_forget_workspace("one", &ctx));
        state.cancel_close_confirmation();
    }
    state.right_panel.diff.load = DiffLoadState::Ready;
    assert!(!state.allow_forget_workspace(
        "one",
        &ActionContext {
            snapshot: None,
            ..ctx
        }
    ));
    state.cancel_close_confirmation();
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
    assert!(!state.allow_forget_workspace("one", &ctx));
    assert_eq!(
        state.toasts.latest().expect("明确变更").title,
        crate::i18n::tr(MsgKey::WorkspaceForgetDirty.as_str())
    );
    state.cancel_close_confirmation();
    snapshot.workspaces[0].diff_stat = "+3".into();
    state.right_panel.diff.set_files(Vec::new());
    assert!(!state.allow_forget_workspace("one", &context(&catalog, &snapshot)));
}

#[test]
fn multi_tab_confirmation_is_atomic_and_order_independent() {
    let mut state = WorkbenchState::new();
    let catalog = SearchCatalog::seeded();
    let snapshot = StateSnapshot {
        workspaces: vec![workspace("one", "+1"), workspace("two", "+2")],
        sessions: vec![
            session("a", "one"),
            session("b", "two"),
            session("keep", "one"),
        ],
        ..Default::default()
    };
    for session in &snapshot.sessions {
        state.tabs.open(SessionTab::from_summary(session));
    }
    let ctx = context(&catalog, &snapshot);
    state.dispatch(
        WorkbenchAction::CloseTabs(vec!["a".into(), "b".into()]),
        &ctx,
    );
    assert_eq!(state.tabs.len(), 3);
    assert_eq!(
        state.toasts.latest().expect("批量提示").title,
        crate::i18n::tr(MsgKey::WorkspaceCloseBatchDirty.as_str())
    );
    state.dispatch(
        WorkbenchAction::CloseTabs(vec!["b".into(), "a".into()]),
        &ctx,
    );
    assert_eq!(state.tabs.len(), 1);
    assert_eq!(state.tabs.active_id(), Some("keep"));
    assert!(state.pending_close.is_none());
}

#[test]
fn confirmation_is_cleared_on_preference_disconnect_cancel_and_removal() {
    let mut state = WorkbenchState::new();
    let catalog = SearchCatalog::seeded();
    let snapshot = StateSnapshot {
        workspaces: vec![workspace("one", "+1")],
        sessions: vec![session("a", "one")],
        ..Default::default()
    };
    let ctx = context(&catalog, &snapshot);
    state
        .tabs
        .open(SessionTab::from_summary(&snapshot.sessions[0]));
    let action = WorkbenchAction::CloseTab("a".into());
    state.dispatch(action.clone(), &ctx);
    state
        .overlay
        .settings_mut()
        .apply_patch(crate::settings::SettingsPatch::ToggleWarnUncommitted);
    state.reconcile_close_confirmation(true, Some(&snapshot), 0);
    assert!(state.pending_close.is_none() && state.toasts.is_empty());
    state
        .overlay
        .settings_mut()
        .apply_patch(crate::settings::SettingsPatch::ToggleWarnUncommitted);
    state.dispatch(action.clone(), &ctx);
    state.reconcile_close_confirmation(false, Some(&snapshot), 0);
    assert!(state.pending_close.is_none() && state.toasts.is_empty());
    state.dispatch(action.clone(), &ctx);
    let toast_id = state.toasts.latest().expect("提示").id;
    state.dispatch(WorkbenchAction::DismissToast(toast_id), &ctx);
    assert!(state.pending_close.is_none());
    state.dispatch(action.clone(), &ctx);
    state.dispatch(WorkbenchAction::Escape, &ctx);
    assert!(state.pending_close.is_none() && state.toasts.is_empty());
    state.dispatch(action.clone(), &ctx);
    state.reconcile_close_confirmation(true, Some(&snapshot), ToastLevel::Warning.dwell_ms());
    assert!(state.pending_close.is_none());
    state.dispatch(action, &ctx);
    state.reconcile_close_confirmation(true, Some(&StateSnapshot::default()), 0);
    assert!(state.pending_close.is_none() && state.toasts.is_empty());
}
