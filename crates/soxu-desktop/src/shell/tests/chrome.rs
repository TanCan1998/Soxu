use super::*;

#[gpui::test]
fn search_tab_jumps_sections_without_stealing_focus_or_ime(cx: &mut gpui::TestAppContext) {
    use gpui::EntityInputHandler;
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    let (field, initial) = window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSearch, window, cx);
            (
                shell.search_field.clone(),
                shell.state.overlay.palette().active_id().map(str::to_owned),
            )
        })
        .expect("搜索已打开");
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
    }
    visual.run_until_parked();
    let focus = field.read_with(visual, |field, cx| field.focus_handle(cx));
    visual.simulate_keystrokes("tab");
    window
        .update(cx, |shell, window, _| {
            assert_ne!(
                shell.state.overlay.palette().active_id(),
                initial.as_deref()
            );
            assert!(matches!(
                shell.bus.history().last(),
                Some(WorkbenchAction::SearchSectionJump(1))
            ));
            assert!(focus.is_focused(window));
        })
        .expect("正向分区跳转");
    visual.simulate_keystrokes("shift-tab");
    window
        .update(cx, |shell, window, cx| {
            assert_eq!(
                shell.state.overlay.palette().active_id(),
                initial.as_deref()
            );
            assert!(matches!(
                shell.bus.history().last(),
                Some(WorkbenchAction::SearchSectionJump(-1))
            ));
            field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "中", Some(1..1), window, cx);
            });
        })
        .expect("逆向跳转并开始输入法组合");
    let jump_count = |shell: &WorkbenchShell| {
        shell
            .bus
            .history()
            .filter(|action| matches!(action, WorkbenchAction::SearchSectionJump(_)))
            .count()
    };
    let before = window
        .update(cx, |shell, _, _| jump_count(shell))
        .expect("已记录组合前的导航动作");
    for key in ["tab", "shift-tab"] {
        visual.simulate_keystrokes(key);
        window
            .update(cx, |shell, window, cx| {
                assert_eq!(
                    shell.state.overlay.palette().active_id(),
                    initial.as_deref(),
                    "{key}"
                );
                assert_eq!(jump_count(shell), before, "{key} 不应派发分区动作");
                assert!(field.read(cx).is_composing());
                assert!(focus.is_focused(window));
            })
            .expect("组合期间每次按键均不跳分区也不移动焦点");
    }
}

#[gpui::test]
fn application_reduce_motion_stops_running_sidebar_pulse(cx: &mut gpui::TestAppContext) {
    use crate::ui::tree::SidebarRowKind;
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(false);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visuals = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    let running = SidebarRow {
        kind: SidebarRowKind::QuickChat {
            chat_id: "running".into(),
        },
        label: "运行中".into(),
        subtitle: None,
        status: TabStatus::Running,
        depth: 1,
        expandable: false,
        expanded: false,
        badge: None,
        active: true,
        archived: false,
    };
    window
        .update(cx, |shell, window, cx| {
            window.activate_window();
            shell.sidebar_rows = vec![running.clone()];
            shell.sync_chrome(cx);
        })
        .expect("运行中的侧栏");
    visuals.run_until_parked();
    let frames = |visuals: &mut gpui::VisualTestContext| {
        let pending = visuals.update(|window, cx| window.simulate_next_frame(cx));
        visuals.run_until_parked();
        pending
    };
    let is_animated =
        |visuals: &mut gpui::VisualTestContext| visuals.debug_bounds("pulse-animated").is_some();
    // 清空窗口启动和首帧焦点同步的有限回调，再测稳态。
    for _ in 0..3 {
        frames(visuals);
    }
    assert!(is_animated(visuals), "运行中的会话应挂载原生场景动画");
    let ids = window
        .update(cx, |shell, _, cx| {
            [
                cx.entity_id(),
                shell.composer.entity_id(),
                shell.titlebar.entity_id(),
                shell.sidebar.entity_id(),
                shell.statusbar.entity_id(),
            ]
        })
        .expect("完整工作台已挂载");
    let initial = ids.map(soxu_ui::redraw::renders);
    for _ in 0..3 {
        assert_eq!(frames(visuals), 0, "只有场景动画，不应有视图级回调");
        assert_eq!(ids.map(soxu_ui::redraw::renders), initial);
    }
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ToggleReduceMotion, window, cx);
            shell.sidebar_rows = vec![running];
            shell.sync_chrome(cx);
        })
        .expect("运行中打开应用内减弱动效");
    visuals.run_until_parked();
    assert!(!is_animated(visuals), "开启偏好后移除原生场景动画");
    assert_eq!(frames(visuals), 0, "开启偏好后不得继续请求动画帧");
}

#[gpui::test]
fn theme_frame_updates_all_chrome_and_snaps_when_motion_is_reduced(cx: &mut gpui::TestAppContext) {
    use crate::theme::theme_state::ThemeMode;
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(false);
        theme_state::set_preference(ThemeMode::Dark, cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    window
        .update(cx, |shell, window, cx| {
            fn assert_shared(shell: &WorkbenchShell, cx: &App, palette: Palette) {
                assert_eq!(theme_state::current(cx).palette(), palette);
                assert_eq!(shell.titlebar.read(cx).displayed_palette(), Some(palette));
                assert_eq!(shell.sidebar.read(cx).displayed_palette(), palette);
                assert_eq!(shell.statusbar.read(cx).displayed_palette(), Some(palette));
                assert_eq!(shell.overlay_host.read(cx).displayed_palette(), palette);
            }
            shell.dispatch_workbench(WorkbenchAction::SetTheme(ThemeMode::Light), window, cx);
            assert_shared(shell, cx, Palette::dark());
            let start = shell.theme_transition.as_ref().expect("应启动过渡").started;
            shell.advance_theme_frame(
                start + Duration::from_millis(crate::ui::easing::THEME_MS / 2),
                cx,
            );
            assert_shared(
                shell,
                cx,
                Palette::lerp(&Palette::dark(), &Palette::light(), ease_out_expo(0.5)),
            );
            shell.dispatch_workbench(WorkbenchAction::ToggleReduceMotion, window, cx);
            assert!(shell.theme_transition.is_none());
            assert_shared(shell, cx, Palette::light());
            shell.dispatch_workbench(WorkbenchAction::SetTheme(ThemeMode::Dark), window, cx);
            assert!(shell.theme_transition.is_none());
            assert_shared(shell, cx, Palette::dark());
        })
        .expect("测试工作台可用");
}

#[gpui::test]
fn settings_keyboard_tab_traverses_controls_but_arrows_change_section(
    cx: &mut gpui::TestAppContext,
) {
    use crate::settings::SettingsSection;
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    let search = window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.settings_field.read(cx).focus_handle(cx)
        })
        .expect("设置打开");
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
    }
    visual.run_until_parked();
    visual.update(|window, _| assert!(search.is_focused(window)));
    visual.simulate_keystrokes("enter");
    window
        .update(cx, |shell, _, _| {
            let detail = shell
                .state
                .toasts
                .latest()
                .and_then(|toast| toast.detail.as_deref());
            assert!(detail.is_some_and(|detail| detail.contains("↑↓ 切换分区，Tab 遍历控件")));
        })
        .expect("检查键位提示");
    let walk = |visual: &mut gpui::VisualTestContext, section| {
        let mut focused = Vec::new();
        for _ in 0..30 {
            visual.simulate_keystrokes("tab");
            visual.run_until_parked();
            assert!(
                visual.debug_bounds("focused-dialog").is_some(),
                "焦点留在设置窗口"
            );
            if visual.update(|window, _| search.is_focused(window)) {
                return focused;
            }
            if let Some(control) = visual.debug_bounds("focused-control") {
                focused.push(control);
            }
        }
        panic!("{section:?} 的控件未回绕到搜索框");
    };
    visual.simulate_keystrokes("tab");
    visual.run_until_parked();
    let close = visual
        .debug_bounds("focused-control")
        .expect("搜索框之后是关闭按钮");
    let panel = visual.debug_bounds("settings-section").expect("设置内容区");
    assert!(close.bottom() <= panel.top() && close.left() >= panel.left());
    visual.simulate_keystrokes("shift-tab");
    visual.update(|window, _| assert!(search.is_focused(window)));
    let appearance = walk(visual, SettingsSection::Appearance);
    for (selector, count) in [
        ("setting-row-control:主题模式", 3),
        ("setting-row-control:界面语言", 1),
        ("setting-row-control:减弱动效", 1),
    ] {
        let slot = visual.debug_bounds(selector).expect(selector);
        assert_eq!(
            appearance
                .iter()
                .filter(|focus| slot.contains(&focus.center()))
                .count(),
            count,
            "{selector}"
        );
    }
    visual.simulate_keystrokes("down");
    window
        .update(cx, |shell, window, _| {
            assert!(search.is_focused(window));
            assert_eq!(
                shell.state.overlay.settings().active_section(),
                SettingsSection::Fonts
            );
        })
        .expect("方向键切换分区且保留焦点");
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ToggleCodeFollowsUi, window, cx);
        })
        .expect("开启代码字体跟随以展示禁用值");
    visual.run_until_parked();
    let fonts = walk(visual, SettingsSection::Fonts);
    let checkbox = visual
        .debug_bounds("setting-row-control:代码字体跟随界面字体")
        .expect("字体复选框");
    let disabled = visual
        .debug_bounds("setting-row-control:代码字体")
        .expect("禁用的独立字体值");
    assert_eq!(
        fonts
            .iter()
            .filter(|focus| checkbox.contains(&focus.center()))
            .count(),
        1
    );
    assert!(
        fonts
            .iter()
            .all(|focus| !disabled.contains(&focus.center())),
        "跳过禁用字体控件"
    );
}
