use super::*;

/// 终端尺寸：同尺寸去抖，只在变化时产出一次 `ResizePty`。
#[test]
fn terminal_resize_debounces_to_single_effect() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state.right_panel.terminal.activate("s1");

    let effects = state.dispatch(
        WorkbenchAction::TerminalResize {
            columns: 49,
            rows: 30,
        },
        &context,
    );
    assert_eq!(
        effects,
        vec![Effect::ResizePty {
            columns: 49,
            rows: 30
        }]
    );
    let effects = state.dispatch(
        WorkbenchAction::TerminalResize {
            columns: 49,
            rows: 30,
        },
        &context,
    );
    assert!(effects.is_empty(), "同一尺寸不得重复下发：{effects:?}");

    let effects = state.dispatch(
        WorkbenchAction::TerminalResize {
            columns: 62,
            rows: 30,
        },
        &context,
    );
    assert!(matches!(
        effects.as_slice(),
        [Effect::ResizePty { columns: 62, .. }]
    ));
}

#[test]
fn left_drawer_preserves_docked_preference_and_returns_focus() {
    let catalog = catalog();
    let wide = ctx(0, &catalog);
    let narrow = ActionContext {
        narrow: true,
        sidebar_narrow: true,
        ..wide
    };
    let mut state = WorkbenchState::new();
    state.dispatch(WorkbenchAction::ToggleSidebar, &wide);
    assert!(!state.sidebar.visible);

    for close in [
        WorkbenchAction::Escape,
        WorkbenchAction::ToggleDrawer(OverlayKind::LeftDrawer),
        WorkbenchAction::ToggleSidebar,
    ] {
        assert_eq!(
            state.dispatch(WorkbenchAction::ToggleSidebar, &narrow),
            vec![Effect::Focus(FocusTarget::LeftDrawer)],
        );
        assert!(state.overlay.left_drawer_open());
        assert!(!state.sidebar.visible);
        assert_eq!(
            state.dispatch(close, &narrow),
            vec![Effect::RestoreLeftDrawerFocus],
        );
        assert!(!state.overlay.left_drawer_open());
        assert!(!state.sidebar.visible);
    }
    state.dispatch(WorkbenchAction::OpenSettings, &narrow);
    assert!(
        state
            .dispatch(WorkbenchAction::ToggleSidebar, &narrow)
            .is_empty()
    );
    assert!(!state.overlay.left_drawer_open());
    assert!(!state.sidebar.visible);
}

/// 窄屏（`narrow`）：右栏走抽屉覆盖层，不并排；Esc 关闭并还原焦点。
#[test]
fn narrow_viewport_routes_inspector_toggle_to_drawer() {
    let catalog = catalog();
    let narrow = ActionContext {
        now_ms: 0,
        catalog: &catalog,
        connected: true,
        snapshot: None,
        narrow: true,
        sidebar_narrow: false,
        capabilities: None,
    };
    let mut state = WorkbenchState::new();
    let docked_visible = state.inspector.visible;

    let effects = state.dispatch(WorkbenchAction::ToggleInspector, &narrow);
    assert!(state.overlay.right_drawer_open(), "窄屏必须打开抽屉覆盖层");
    assert_eq!(
        state.inspector.visible, docked_visible,
        "抽屉不得改变并排可见性"
    );
    assert!(effects.contains(&Effect::Focus(FocusTarget::RightPanelRoot)));

    // 抽屉打开时 Esc 只关这一层，并把焦点还给标题栏开关。
    let effects = state.dispatch(WorkbenchAction::Escape, &narrow);
    assert!(!state.overlay.right_drawer_open());
    assert!(
        effects.contains(&Effect::RestoreFocus(FocusReturn::InspectorToggle)),
        "Esc 必须还原焦点：{effects:?}"
    );

    // 再次切换仍然走抽屉（不会落回并排分支）。
    state.dispatch(WorkbenchAction::ToggleInspector, &narrow);
    assert!(state.overlay.right_drawer_open());
    assert_eq!(state.inspector.visible, docked_visible);
}

/// 唤出右栏时把焦点送进去；再次切换收起时不抢焦点。
#[test]
fn inspector_toggle_focuses_panel_only_when_shown() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();

    let effects = state.dispatch(WorkbenchAction::ToggleInspector, &context);
    assert!(!state.inspector.visible);
    assert!(effects.is_empty(), "收起右栏不应抢焦点");

    let effects = state.dispatch(WorkbenchAction::ToggleInspector, &context);
    assert!(state.inspector.visible);
    assert!(
        effects.contains(&Effect::Focus(FocusTarget::RightPanelRoot)),
        "唤出右栏必须把焦点送进去：{effects:?}"
    );
    assert!(
        effects.contains(&Effect::LoadDiff),
        "首次唤出 Diff 页签必须发起真实请求：{effects:?}"
    );
}
