use super::*;
use soxu_protocol::{DaemonFeature, DaemonFeatureSet};

/// #322：打开成功后必须同时展开所属项目并选中工作区（否则选中落在看不见的行上）。
#[test]
fn reveal_workspace_expands_project_and_selects_the_row() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    assert!(state.expanded.is_empty(), "项目默认收起");
    state.dispatch(
        WorkbenchAction::RevealWorkspace {
            project_id: "project:abc".to_owned(),
            workspace_id: "workspace:def".to_owned(),
        },
        &context,
    );
    assert!(
        state.expanded.contains("project:project:abc"),
        "所属项目必须被展开：{:?}",
        state.expanded
    );
    assert_eq!(state.active_workspace.as_deref(), Some("workspace:def"));
}

/// 阻断 4：能力位未声明（含旧版守护进程缺字段）时不得弹选择器、不得发请求。
#[test]
fn open_workspace_is_gated_by_the_registry_capability() {
    let catalog = catalog();
    let mut state = WorkbenchState::new();

    // 旧版守护进程：`capabilities = None`（缺字段）。
    let legacy = ActionContext {
        now_ms: 0,
        catalog: &catalog,
        connected: true,
        snapshot: None,
        narrow: false,
        sidebar_narrow: false,
        capabilities: None,
    };
    let effects = state.dispatch(WorkbenchAction::OpenWorkspace, &legacy);
    assert!(
        effects.is_empty(),
        "未声明能力时不得弹选择器，也不得发请求：{effects:?}"
    );
    assert!(
        state
            .toasts
            .latest()
            .is_some_and(|toast| toast.title.contains("工作区注册")),
        "必须给出可执行提示，而不是静默失败"
    );

    // 已声明但缺 workspace_registry：同样拒绝。
    let partial = DaemonFeatureSet::from_features([DaemonFeature::WorkspaceDiff]);
    let partial_ctx = ActionContext {
        now_ms: 0,
        catalog: &catalog,
        connected: true,
        snapshot: None,
        narrow: false,
        sidebar_narrow: false,
        capabilities: Some(&partial),
    };
    assert!(
        state
            .dispatch(WorkbenchAction::OpenWorkspace, &partial_ctx)
            .is_empty()
    );

    // 明确声明后才放行。
    let declared = DaemonFeatureSet::from_features([DaemonFeature::WorkspaceRegistry]);
    let ready = ActionContext {
        now_ms: 0,
        catalog: &catalog,
        connected: true,
        snapshot: None,
        narrow: false,
        sidebar_narrow: false,
        capabilities: Some(&declared),
    };
    assert_eq!(
        state.dispatch(WorkbenchAction::OpenWorkspace, &ready),
        vec![Effect::PickWorkspaceDirectory]
    );
}

/// 阻断 4：切到属于另一工作区的会话时，选中与会话绑定必须同步切过去。
#[test]
fn activating_a_session_from_another_workspace_rebinds_the_panel() {
    let catalog = catalog();
    let snapshot = StateSnapshot {
        sessions: vec![soxu_protocol::SessionSummary {
            session_id: "session:b".to_owned(),
            target: soxu_protocol::SessionTarget::Workspace {
                workspace_id: "workspace:b".to_owned(),
            },
            title: "B 工作区会话".to_owned(),
            agent_id: "codex".to_owned(),
            model_id: "codex-default".to_owned(),
            thinking: None,
            permission: soxu_protocol::PermissionLevel::Ask,
            lifecycle: soxu_protocol::TurnLifecycleState::Idle,
            bucket: soxu_protocol::WorkspaceBucket::Done,
            archived: false,
            native_session_id: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }],
        ..StateSnapshot::default()
    };
    let context = ActionContext {
        now_ms: 0,
        catalog: &catalog,
        connected: true,
        snapshot: Some(&snapshot),
        narrow: false,
        sidebar_narrow: false,
        capabilities: None,
    };
    let mut state = WorkbenchState::new();
    state.dispatch(
        WorkbenchAction::RevealWorkspace {
            project_id: "project:a".to_owned(),
            workspace_id: "workspace:a".to_owned(),
        },
        &context,
    );
    // 夹具：右栏已经加载了 A 工作区的数据并持有在途令牌。
    let token = crate::right_panel::DiffListToken {
        request_id: "desktop-rpc-a".to_owned(),
        base: crate::right_panel::DiffBase::Uncommitted,
    };
    state.right_panel.diff.begin_list(Some(token.clone()));
    assert!(
        state
            .right_panel
            .diff
            .apply_list(&token, vec![diff_file("src/a.rs")], None)
    );

    // 会话属于 B 工作区：激活它必须把选中改到 B。
    state.tabs.open(SessionTab::new(
        "session:b",
        "B 工作区会话",
        "codex",
        TabStatus::Idle,
    ));
    state.dispatch(
        WorkbenchAction::ActivateSession("session:b".to_owned()),
        &context,
    );
    assert_eq!(
        state.active_workspace.as_deref(),
        Some("workspace:b"),
        "会话所属工作区必须是新的选中"
    );
    assert_eq!(
        state.right_panel.bound_workspace.as_deref(),
        Some("workspace:b"),
        "右栏必须重新绑定到新工作区"
    );
    assert!(
        state.right_panel.diff.files.is_empty() && state.right_panel.diff.list_token.is_none(),
        "旧工作区的清单与令牌必须全部失效"
    );
}

/// 阻断 5：选中的工作区被移除后，选中与右栏必须当场对账（不留悬空选中）。
#[test]
fn removed_active_workspace_clears_selection_and_panel() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state.dispatch(
        WorkbenchAction::RevealWorkspace {
            project_id: "project:a".to_owned(),
            workspace_id: "workspace:a".to_owned(),
        },
        &context,
    );
    let token = crate::right_panel::DiffListToken {
        request_id: "desktop-rpc-1".to_owned(),
        base: crate::right_panel::DiffBase::Uncommitted,
    };
    state.right_panel.diff.begin_list(Some(token.clone()));
    assert!(
        state
            .right_panel
            .diff
            .apply_list(&token, vec![diff_file("src/a.rs")], None)
    );

    // 快照里已经没这个工作区了。
    assert!(state.reconcile_workspaces(&["workspace:b".to_owned()]));
    assert_eq!(state.active_workspace, None, "悬空选中必须清掉");
    assert_eq!(state.right_panel.bound_workspace, None);
    assert!(
        state.right_panel.diff.files.is_empty() && state.right_panel.diff.list_token.is_none(),
        "右栏必须因对账而失效"
    );

    // 仍在快照里的工作区不得被误清。
    state.dispatch(
        WorkbenchAction::RevealWorkspace {
            project_id: "project:b".to_owned(),
            workspace_id: "workspace:b".to_owned(),
        },
        &context,
    );
    assert!(!state.reconcile_workspaces(&["workspace:b".to_owned()]));
    assert_eq!(state.active_workspace.as_deref(), Some("workspace:b"));
}

/// 阻断 5：切换选中工作区必须失效已加载面板与在途令牌，并按当前页签重新取数。
#[test]
fn switching_workspace_invalidates_panels_and_inflight_tokens() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();

    state.dispatch(
        WorkbenchAction::RevealWorkspace {
            project_id: "project:a".to_owned(),
            workspace_id: "workspace:a".to_owned(),
        },
        &context,
    );
    // 夹具：让右栏已经加载过数据并持有在途令牌。
    let token = crate::right_panel::DiffListToken {
        request_id: "desktop-rpc-1".to_owned(),
        base: crate::right_panel::DiffBase::Uncommitted,
    };
    state.right_panel.diff.begin_list(Some(token.clone()));
    assert!(
        state
            .right_panel
            .diff
            .apply_list(&token, vec![diff_file("src/a.rs")], None)
    );
    assert_eq!(state.right_panel.diff.files.len(), 1);

    let effects = state.dispatch(
        WorkbenchAction::RevealWorkspace {
            project_id: "project:b".to_owned(),
            workspace_id: "workspace:b".to_owned(),
        },
        &context,
    );
    assert_eq!(state.active_workspace.as_deref(), Some("workspace:b"));
    assert_eq!(
        state.right_panel.bound_workspace.as_deref(),
        Some("workspace:b")
    );
    assert!(
        state.right_panel.diff.files.is_empty()
            && state.right_panel.diff.list_token.is_none()
            && state.right_panel.diff.patch == crate::right_panel::PatchState::Idle,
        "旧工作区的清单/补丁/令牌必须全部失效"
    );
    assert_eq!(
        effects,
        vec![Effect::LoadDiff],
        "失效后必须按当前页签重新取数"
    );

    // 迟到响应（旧令牌）不得覆盖新选中。
    assert!(
        !state
            .right_panel
            .diff
            .apply_list(&token, vec![diff_file("src/old.rs")], None),
        "旧令牌响应必须被丢弃"
    );
    assert!(state.right_panel.diff.files.is_empty());
}

/// 阻断 5：重复选中同一工作区不得清空已加载数据（避免每次点击都闪白）。
#[test]
fn reselecting_the_same_workspace_keeps_loaded_panels() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state.dispatch(
        WorkbenchAction::RevealWorkspace {
            project_id: "project:a".to_owned(),
            workspace_id: "workspace:a".to_owned(),
        },
        &context,
    );
    let token = crate::right_panel::DiffListToken {
        request_id: "desktop-rpc-1".to_owned(),
        base: crate::right_panel::DiffBase::Uncommitted,
    };
    state.right_panel.diff.begin_list(Some(token.clone()));
    assert!(
        state
            .right_panel
            .diff
            .apply_list(&token, vec![diff_file("src/a.rs")], None)
    );

    let effects = state.dispatch(
        WorkbenchAction::RevealWorkspace {
            project_id: "project:a".to_owned(),
            workspace_id: "workspace:a".to_owned(),
        },
        &context,
    );
    assert!(effects.is_empty(), "同选中不得重复取数：{effects:?}");
    assert_eq!(state.right_panel.diff.files.len(), 1, "已加载数据必须保留");
}

/// #322：打开工作区在离线时给可执行错误，在线时只请求弹选择器（reducer 不做 I/O）。
#[test]
fn open_workspace_requires_connection_then_requests_the_directory_picker() {
    let catalog = catalog();
    let offline = ActionContext {
        now_ms: 0,
        catalog: &catalog,
        connected: false,
        snapshot: None,
        narrow: false,
        sidebar_narrow: false,
        capabilities: None,
    };
    let mut state = WorkbenchState::new();
    assert!(
        state
            .dispatch(WorkbenchAction::OpenWorkspace, &offline)
            .is_empty()
    );
    let toast = state.toasts.latest().expect("离线必须给错误");
    assert_eq!(toast.level, ToastLevel::Danger);
    assert!(toast.title.contains("无法打开工作区"));
    assert!(toast.detail.as_deref().is_some_and(|d| d.contains("重连")));

    // 在线且已声明 `workspace_registry`：只请求弹选择器（reducer 不做 I/O）。
    let declared = DaemonFeatureSet::from_features([DaemonFeature::WorkspaceRegistry]);
    let online = ActionContext {
        now_ms: 0,
        catalog: &catalog,
        connected: true,
        snapshot: None,
        narrow: false,
        sidebar_narrow: false,
        capabilities: Some(&declared),
    };
    let effects = state.dispatch(WorkbenchAction::OpenWorkspace, &online);
    assert_eq!(effects, vec![Effect::PickWorkspaceDirectory]);
    assert_eq!(state.active_workspace, None, "弹选择器阶段不得预先选中");
}

#[test]
fn create_quick_chat_requires_connection_and_reports_offline() {
    let catalog = catalog();
    let offline = ActionContext {
        now_ms: 0,
        catalog: &catalog,
        connected: false,
        snapshot: None,
        narrow: false,
        sidebar_narrow: false,
        capabilities: None,
    };
    let mut state = WorkbenchState::new();
    assert!(
        state
            .dispatch(WorkbenchAction::CreateQuickChat, &offline)
            .is_empty()
    );
    let toast = state.toasts.latest().expect("离线必须给错误");
    assert_eq!(toast.level, ToastLevel::Danger);
    assert!(toast.detail.as_deref().is_some_and(|d| d.contains("重连")));

    let online = ctx(0, &catalog);
    let effects = state.dispatch(WorkbenchAction::CreateQuickChat, &online);
    assert_eq!(effects.len(), 1);
    match &effects[0] {
        Effect::Daemon { kind, command } => {
            assert_eq!(*kind, PendingRequestKind::CreateQuickChat);
            assert!(matches!(command, RpcCommand::CreateQuickChat { .. }));
        }
        other => panic!("期望守护进程请求，实际 {other:?}"),
    }
}
