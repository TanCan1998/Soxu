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
fn sidebar_import_history_opens_inspector_modal_directly(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let button = visual
        .debug_bounds("sidebar-import-history")
        .expect("左栏导入历史入口");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    for _ in 0..4 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell.state.overlay.modals().kind(),
                Some(crate::modals::ModalKind::Inspector),
                "左栏「导入历史」必须直达 Inspector 模态而非旧内联空面板"
            );
            assert!(!shell.state.import_history_open);
        })
        .expect("工作台可用");
    assert!(visual.debug_bounds("sidebar-import-empty").is_none());
}

#[gpui::test]
fn sidebar_tree_rows_support_keyboard_tab_and_enter_space_activation(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let (connection, _request) = DaemonConnection::recording();
    let status = DaemonStatus {
        state: ConnectionState::Online,
        latest_seq: Some(10),
        last_applied: Some(10),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(refresh_fixture("keyboard")),
                    status,
                },
                window,
                cx,
            );
        })
        .expect("注入项目快照");
    visual.run_until_parked();
    let row = visual
        .debug_bounds("tree-row:project:keyboard")
        .expect("项目树行已渲染");
    let focused_row = |visual: &mut gpui::VisualTestContext| {
        visual
            .debug_bounds("focused-control")
            .is_some_and(|bounds| row.contains(&bounds.center()))
    };
    let mut reached = false;
    for _ in 0..160 {
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        if focused_row(visual) {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab 必须能到达左栏 TreeRow 树行");

    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, _| {
            assert!(
                matches!(
                    shell.bus.history().last(),
                    Some(WorkbenchAction::ToggleTreeNode(key))
                        if key.as_str() == "project:keyboard"
                ),
                "Enter 必须触发项目行展开切换"
            );
            assert!(shell.state.expanded.contains("project:keyboard"));
        })
        .expect("Enter 激活项目行");

    visual.simulate_keystrokes("space");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, _| {
            assert!(
                matches!(
                    shell.bus.history().last(),
                    Some(WorkbenchAction::ToggleTreeNode(key))
                        if key.as_str() == "project:keyboard"
                ),
                "Space 必须触发同一行激活动作"
            );
            assert!(!shell.state.expanded.contains("project:keyboard"));
        })
        .expect("Space 激活项目行");
}

#[gpui::test]
fn sidebar_row_height_follows_interface_density_setting(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let (connection, _request) = DaemonConnection::recording();
    let status = DaemonStatus {
        state: ConnectionState::Online,
        latest_seq: Some(10),
        last_applied: Some(10),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(refresh_fixture("density")),
                    status,
                },
                window,
                cx,
            );
        })
        .expect("注入项目快照");
    visual.run_until_parked();
    assert_eq!(
        window
            .update(cx, |shell, _, _| shell.state.density)
            .expect("读取初始密度"),
        crate::ui::state::Density::Compact
    );
    let compact = visual
        .debug_bounds("tree-row:project:density")
        .expect("紧凑档项目行");
    assert_eq!(compact.size.height, px(38.0), "含副标题的紧凑档双行 38px");

    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CycleDensity, window, cx);
            assert_eq!(shell.state.density, crate::ui::state::Density::Comfortable);
        })
        .expect("切换为舒适档");
    visual.run_until_parked();
    let comfortable = visual
        .debug_bounds("tree-row:project:density")
        .expect("舒适档项目行");
    assert_eq!(
        comfortable.size.height,
        px(42.0),
        "含副标题的舒适档双行 42px"
    );

    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CycleDensity, window, cx);
            assert_eq!(shell.state.density, crate::ui::state::Density::Compact);
        })
        .expect("切回紧凑档");
    visual.run_until_parked();
    let restored = visual
        .debug_bounds("tree-row:project:density")
        .expect("恢复后的项目行");
    assert_eq!(restored.size.height, px(38.0), "切回紧凑档恢复 38px");
}

#[gpui::test]
fn running_sidebar_has_no_overlay_pulse_animation(cx: &mut gpui::TestAppContext) {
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
        intent: None,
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
    assert!(
        !is_animated(visuals),
        "运行中的会话不再在侧栏顶栏叠放错位的绝对定位脉冲点"
    );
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
        assert_eq!(frames(visuals), 0, "侧栏运行态不应触发额外补帧回调");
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
    assert!(!is_animated(visuals), "侧栏不再挂载脉冲动画");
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
fn theme_transition_with_custom_accent_does_not_snap_on_first_frame(cx: &mut gpui::TestAppContext) {
    use crate::theme::theme_state::ThemeMode;
    use soxu_protocol::AccentPresetId;
    use soxu_ui::theme::palette::AccentPreset;
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(false);
        theme_state::set_preference(ThemeMode::Dark, cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    window
        .update(cx, |shell, window, cx| {
            let dark_ocean = Palette::dark().with_accent(AccentPreset::Ocean.dark());
            let light_ocean = Palette::light().with_accent(AccentPreset::Ocean.light());
            shell.dispatch_workbench(
                WorkbenchAction::SetAccentPreset(AccentPresetId::Ocean),
                window,
                cx,
            );
            assert_eq!(theme_state::current(cx).palette(), dark_ocean);
            shell.dispatch_workbench(WorkbenchAction::SetTheme(ThemeMode::Light), window, cx);
            let start = shell.theme_transition.as_ref().expect("应启动过渡").started;
            assert_eq!(
                shell
                    .theme_transition
                    .as_ref()
                    .map(|transition| transition.to),
                Some(light_ocean)
            );
            shell.advance_theme_frame(
                start + Duration::from_millis(crate::ui::easing::THEME_MS / 2),
                cx,
            );
            assert!(
                shell.theme_transition.is_some(),
                "启用非默认强调色后，过渡首帧不得因色板比对口径不一致被瞬断"
            );
            assert_eq!(
                theme_state::current(cx).palette(),
                Palette::lerp(&dark_ocean, &light_ocean, ease_out_expo(0.5)),
                "过渡中段必须保持插值，而非直接跳到目标色板"
            );
        })
        .expect("测试工作台可用");
}

#[gpui::test]
fn composer_redraws_when_global_theme_palette_changes(cx: &mut gpui::TestAppContext) {
    use crate::theme::theme_state::ThemeMode;
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        theme_state::set_preference(ThemeMode::Dark, cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let composer_id = window
        .update(cx, |shell, _, _| shell.composer.entity_id())
        .expect("输入舱已挂载");
    let before = soxu_ui::redraw::renders(composer_id);
    cx.update(|cx| {
        cx.update_global::<soxu_ui::ThemeState, _>(|state, _| {
            state.set_display_palette(Some(Palette::light()));
        });
    });
    visual.run_until_parked();
    assert!(
        soxu_ui::redraw::renders(composer_id) > before,
        "全局主题色板变化（含 340ms 过渡帧）必须通知输入舱重绘"
    );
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
            assert!(detail.is_some_and(|detail| detail.contains("上下键切换分区，Tab 遍历控件")));
        })
        .expect("检查键位提示");
    let walk = |visual: &mut gpui::VisualTestContext, section| {
        let mut focused = Vec::new();
        for _ in 0..60 {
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

#[gpui::test]
fn statusbar_buttons_fit_inside_compact_height(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let refresh = visual
        .debug_bounds("statusbar-refresh")
        .expect("状态栏刷新入口");
    assert!(
        refresh.size.height <= px(28.0),
        "30px 状态栏内刷新键必须采用紧凑高度：{refresh:?}"
    );
    let viewport = window
        .update(cx, |_, window, _| window.viewport_size())
        .expect("窗口可读");
    assert!(
        refresh.top() >= viewport.height - px(30.0) && refresh.bottom() <= viewport.height,
        "刷新键不得被状态栏上下裁切：refresh={refresh:?} viewport={viewport:?}"
    );
}
