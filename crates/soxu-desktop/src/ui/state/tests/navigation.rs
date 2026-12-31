use super::*;

#[test]
fn refresh_reports_offline_and_dispatches_snapshot_when_online() {
    let catalog = catalog();
    let mut bus = ActionBus::new();
    let mut state = WorkbenchState::new();
    let online = ctx(100, &catalog);
    let offline = ActionContext {
        connected: false,
        ..online
    };

    assert!(
        bus.dispatch(&mut state, WorkbenchAction::RefreshSnapshot, &offline)
            .is_empty()
    );
    let toast = state.toasts.latest().expect("离线刷新应立即产生 Toast");
    assert_eq!(toast.title, "守护进程未连接");
    assert_eq!(
        toast.detail.as_deref(),
        Some("请先启动守护进程或点击状态栏重连")
    );
    let expires_at_ms = toast.expires_at_ms;
    bus.dispatch(
        &mut state,
        WorkbenchAction::TickToasts,
        &ctx(expires_at_ms, &catalog),
    );
    assert!(state.toasts.is_empty());

    assert_eq!(
        bus.dispatch(&mut state, WorkbenchAction::RefreshSnapshot, &online),
        vec![Effect::ResyncSnapshot],
    );
    assert!(state.toasts.is_empty());
}

#[test]
fn panel_width_is_clamped_and_resettable() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();

    state.dispatch(
        WorkbenchAction::SetPanelWidth {
            panel: PanelId::Sidebar,
            width: 10.0,
        },
        &context,
    );
    assert_eq!(state.sidebar.width, PanelId::Sidebar.min_width());

    state.dispatch(
        WorkbenchAction::SetPanelWidth {
            panel: PanelId::Sidebar,
            width: 9_999.0,
        },
        &context,
    );
    assert_eq!(state.sidebar.width, PanelId::Sidebar.max_width());

    state.dispatch(WorkbenchAction::ResetPanelWidth(PanelId::Sidebar), &context);
    assert_eq!(state.sidebar.width, layout::SIDEBAR_DEFAULT_PX);
}

#[test]
fn toggles_flip_visibility_without_touching_width() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    assert!(state.sidebar.visible && state.inspector.visible);

    state.dispatch(WorkbenchAction::ToggleSidebar, &context);
    state.dispatch(WorkbenchAction::ToggleInspector, &context);
    assert!(!state.sidebar.visible && !state.inspector.visible);
    assert_eq!(state.sidebar.width, layout::SIDEBAR_DEFAULT_PX);

    state.dispatch(WorkbenchAction::ToggleSidebar, &context);
    assert!(state.sidebar.visible);
}

#[test]
fn tree_expansion_toggles_key_once() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state.dispatch(
        WorkbenchAction::ToggleTreeNode("project:p1".to_owned()),
        &context,
    );
    assert!(state.expanded.contains("project:p1"));
    state.dispatch(
        WorkbenchAction::ToggleTreeNode("project:p1".to_owned()),
        &context,
    );
    assert!(!state.expanded.contains("project:p1"));
}

#[test]
fn closing_last_tab_keeps_state_consistent() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state.dispatch(
        WorkbenchAction::OpenTab(SessionTab::new("s1", "一", "codex", TabStatus::Idle)),
        &context,
    );
    assert_eq!(state.tabs.len(), 1);
    state.dispatch(WorkbenchAction::CloseActiveTab, &context);
    assert!(!state.tabs.is_empty(), "未知工作区状态需确认");
    state.dispatch(WorkbenchAction::CloseActiveTab, &context);
    assert!(state.tabs.is_empty());
    assert_eq!(state.tabs.active_id(), None);
}

#[test]
fn search_palette_opens_and_esc_clears_then_closes() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();

    state.dispatch(WorkbenchAction::OpenSearch, &context);
    assert!(state.overlay.palette().is_open());

    state.dispatch(WorkbenchAction::SetSearchQuery("设置".to_owned()), &context);
    state.dispatch(WorkbenchAction::PollSearch, &context);
    assert!(state.overlay.palette().has_query());

    let effects = state.dispatch(WorkbenchAction::Escape, &context);
    assert!(effects.is_empty(), "第一段 Esc 只清空，不还焦");
    assert!(!state.overlay.palette().has_query());

    let effects = state.dispatch(WorkbenchAction::Escape, &context);
    assert_eq!(
        effects,
        vec![Effect::RestoreFocus(FocusReturn::SearchTrigger)],
        "第二段 Esc 关闭并还焦到触发条"
    );
    assert!(!state.overlay.palette().is_open());
}

#[test]
fn search_confirm_maps_known_commands_and_reports_unknown() {
    let catalog = catalog();
    let context = ctx(100, &catalog);
    let mut state = WorkbenchState::new();

    state.dispatch(WorkbenchAction::OpenSearch, &context);
    assert!(state.overlay.palette_mut().select("cmd.settings"));
    let effects = state.dispatch(WorkbenchAction::SearchConfirm, &context);
    assert!(effects.contains(&Effect::RestoreFocus(FocusReturn::SearchTrigger)));
    assert!(state.overlay.settings().is_open(), "命令必须真的打开设置");

    // 未知命令：必须给出「尚未实现」的可操作反馈，不得静默。
    state.dispatch(WorkbenchAction::CloseSettings, &context);
    let effects = state.dispatch(
        WorkbenchAction::RunSearchAction(SearchAction::RunCommand {
            command: "cmd.not-implemented".to_owned(),
        }),
        &context,
    );
    assert!(effects.is_empty());
    let toast = state.toasts.latest().expect("必须产出 Toast");
    assert_eq!(toast.level, ToastLevel::Warning);
    assert!(toast.title.contains("尚未实现"));
    assert!(toast.detail.as_deref().is_some_and(|d| !d.is_empty()));
}

#[test]
fn command_palette_toggle_theme_syncs_global_preference() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    let before = state.theme;
    let effects = state.dispatch(
        WorkbenchAction::RunSearchAction(SearchAction::RunCommand {
            command: "cmd.toggle-theme".to_owned(),
        }),
        &context,
    );
    assert_ne!(state.theme, before);
    assert_eq!(effects, vec![Effect::SyncTheme(state.theme)]);
    assert!(state.toasts.latest().is_some());
}

#[test]
fn commit_and_rewind_modal_open_without_placeholder_warning() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    for kind in [ModalKind::Commit, ModalKind::Rewind] {
        let mut state = WorkbenchState::new();
        state.dispatch(WorkbenchAction::OpenModal(kind), &context);
        assert_eq!(state.overlay.modals().kind(), Some(kind));
        assert!(
            state.toasts.latest().is_none(),
            "E2 已接真实预演与票据，打开模态不得再发占位警告"
        );
        let reason = crate::modals::commit::git_write_blocker(kind, true, false)
            .expect("守护进程未声明 GitWrite 时必须禁用执行控件");
        assert!(reason.contains("Git 写入能力"));
        assert!(
            crate::modals::commit::git_write_blocker(kind, false, false)
                .expect("离线时必须禁用执行控件")
                .contains("守护进程未连接")
        );
        assert!(crate::modals::commit::git_write_blocker(kind, true, true).is_none());
    }
}

#[test]
fn single_modal_at_a_time_reports_lock() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state.dispatch(WorkbenchAction::OpenModal(ModalKind::Inspector), &context);
    state.dispatch(WorkbenchAction::OpenModal(ModalKind::Pairing), &context);
    assert_eq!(state.overlay.modals().kind(), Some(ModalKind::Inspector));

    state.dispatch(WorkbenchAction::OpenSearch, &context);
    assert!(!state.overlay.palette().is_open(), "模态锁定必须拒绝面板");
    assert!(state.toasts.latest().is_some(), "拒绝必须有可执行反馈");
}

#[test]
fn toast_queue_stacks_caps_and_expires() {
    let mut toasts = ToastQueue::new();
    let first = toasts.push(ToastLevel::Success, "一", None, 0);
    let _second = toasts.push(ToastLevel::Info, "二", None, 0);
    let _third = toasts.push(ToastLevel::Warning, "三", None, 0);
    assert_eq!(toasts.len(), ToastQueue::MAX_VISIBLE);

    // 第四条挤掉最旧的一条（不遮住输入舱）。
    toasts.push(ToastLevel::Danger, "四", None, 0);
    assert_eq!(toasts.len(), ToastQueue::MAX_VISIBLE);
    assert_eq!(toasts.folded(), 1);
    assert!(!toasts.dismiss(first), "已折叠的条目不可再关闭");

    // 自动消退按级别时长。
    let danger_id = toasts.latest().map(|t| t.id).expect("最新条目");
    assert_eq!(toasts.tick(3_199), 0, "危险级 6s 未到期");
    assert!(toasts.dismiss(danger_id));
    // 剩余 [info(3200), warning(4500)]：3200ms 时只有 info 到期。
    assert_eq!(toasts.tick(3_200), 1, "提示级 3.2s 到期");
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts.tick(4_500), 1, "警告级 4.5s 到期");
    assert_eq!(toasts.len(), 0);
    assert!(toasts.is_empty());
}

#[test]
fn density_and_motion_toggles_are_deterministic() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    assert_eq!(state.density, Density::Comfortable);
    state.dispatch(WorkbenchAction::CycleDensity, &context);
    assert_eq!(state.density, Density::Compact);
    assert!(state.density.row_height() < Density::Comfortable.row_height());

    assert!(!state.reduce_motion);
    state.dispatch(WorkbenchAction::ToggleReduceMotion, &context);
    assert!(state.reduce_motion);
}

#[test]
fn action_bus_records_bounded_history() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    let mut bus = ActionBus::new();
    for _ in 0..(ActionBus::CAPACITY + 5) {
        bus.dispatch(&mut state, WorkbenchAction::ToggleSidebar, &context);
    }
    assert_eq!(bus.len(), ActionBus::CAPACITY);
    assert!(!bus.is_empty());
}

#[test]
fn theme_labels_cover_all_modes() {
    for mode in ThemeMode::ALL {
        assert!(!theme_label(mode).is_empty());
    }
}
