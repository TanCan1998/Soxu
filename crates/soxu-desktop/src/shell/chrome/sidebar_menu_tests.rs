use super::*;
use crate::ui::tabs::TabStatus;

fn workspace_row(workspace_id: &str, label: &str, archived: bool) -> SidebarRow {
    SidebarRow {
        kind: SidebarRowKind::Workspace {
            workspace_id: workspace_id.to_owned(),
            project_id: "project".to_owned(),
        },
        label: label.to_owned(),
        subtitle: None,
        intent: None,
        status: TabStatus::Idle,
        depth: 1,
        expandable: false,
        expanded: false,
        badge: None,
        active: false,
        archived,
        needs_recovery: false,
        recovery_reason: None,
    }
}

fn archived_workspace_row(workspace_id: &str) -> SidebarRow {
    SidebarRow {
        kind: SidebarRowKind::ArchivedWorkspace {
            workspace_id: workspace_id.to_owned(),
        },
        label: workspace_id.to_owned(),
        subtitle: None,
        intent: None,
        status: TabStatus::Idle,
        depth: 1,
        expandable: false,
        expanded: false,
        badge: None,
        active: false,
        archived: true,
        needs_recovery: false,
        recovery_reason: None,
    }
}

#[test]
fn workspace_menu_and_forget_workspace_action_share_admission() {
    use crate::ui::state::{
        ActionBus, ActionContext, Effect, WorkbenchState, forget_workspace_reason,
    };
    use soxu_protocol::{
        DaemonFeature, DaemonFeatureSet, RpcCommand, StateSnapshot, WorkspaceIsolation,
    };
    let caps = DaemonFeatureSet::from_features([DaemonFeature::WorkspaceRegistry]);
    let legacy = DaemonFeatureSet::from_features([]);
    let local = crate::shell::tests::workspace_fixture("project", "local");
    let mut managed = local.clone();
    managed.isolation = WorkspaceIsolation::Worktree {
        branch: "feat".into(),
        base_ref: "main".into(),
    };
    let mut reserved = local.clone();
    reserved.workspace_id = "worktree:reserved".into();
    let catalog = crate::search::SearchCatalog::default();
    for (connected, capabilities, workspace, expected) in [
        (
            false,
            Some(&caps),
            &local,
            Some(MsgKey::WorkspaceForgetOffline),
        ),
        (true, None, &local, Some(MsgKey::WorkspaceForgetUnsupported)),
        (
            true,
            Some(&legacy),
            &local,
            Some(MsgKey::WorkspaceForgetUnsupported),
        ),
        (
            true,
            Some(&caps),
            &managed,
            Some(MsgKey::WorkspaceForgetManaged),
        ),
        (
            true,
            Some(&caps),
            &reserved,
            Some(MsgKey::WorkspaceForgetManaged),
        ),
        (true, Some(&caps), &local, None),
    ] {
        let reason = forget_workspace_reason(connected, capabilities, Some(workspace));
        assert_eq!(reason, expected);
        let items = menu_items(
            &workspace_row(&workspace.workspace_id, "fixture", false),
            false,
            reason,
        );
        let item = items
            .iter()
            .find(|item| element_id_name(&item.id) == Some(FORGET_ID))
            .expect("workspace menu includes registration removal");
        assert_eq!(item.disabled, expected.is_some());
        if let Some(reason) = expected {
            assert!(
                items
                    .iter()
                    .any(|item| item.label.as_ref() == crate::i18n::tr(reason.as_str()))
            );
        }
        let snapshot = StateSnapshot {
            workspaces: vec![workspace.clone()],
            ..Default::default()
        };
        let ctx = ActionContext {
            connected,
            capabilities,
            snapshot: Some(&snapshot),
            catalog: &catalog,
            now_ms: 1,
            narrow: false,
            sidebar_narrow: false,
        };
        let mut state = WorkbenchState::default();
        state
            .overlay
            .settings_mut()
            .apply_patch(crate::settings::SettingsPatch::ToggleWarnUncommitted);
        let effects = ActionBus::new().dispatch(
            &mut state,
            WorkbenchAction::ForgetWorkspace(workspace.workspace_id.clone()),
            &ctx,
        );
        assert_eq!(
            effects.iter().any(|effect| matches!(
                effect,
                Effect::DaemonWithContext {
                    command: RpcCommand::ForgetWorkspace { .. },
                    ..
                }
            )),
            expected.is_none()
        );
        if let Some(reason) = expected {
            assert_eq!(
                state
                    .toasts
                    .latest()
                    .and_then(|toast| toast.detail.as_deref()),
                Some(crate::i18n::tr(reason.as_str()))
            );
        }
    }
}

#[test]
fn sync_pinned_rows_drops_archived_and_deleted_workspaces() {
    let pinned = vec![
        workspace_row("w-active", "旧标签", false),
        workspace_row("w-archived", "已归档", false),
        workspace_row("w-deleted", "已删除", false),
    ];
    let rows = vec![
        workspace_row("w-active", "新标签", false),
        archived_workspace_row("w-archived"),
    ];
    let synced = sync_pinned_rows(&rows, pinned);
    assert_eq!(synced.len(), 1, "已归档与快照中已删除的置顶项必须剔除");
    assert_eq!(workspace_id(&synced[0]), Some("w-active"));
    assert_eq!(synced[0].label, "新标签", "保留项应刷新为快照最新标签");
    assert_eq!(synced[0].depth, 0, "置顶行始终以根层级展示");
}
