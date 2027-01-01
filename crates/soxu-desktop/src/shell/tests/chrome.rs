use super::*;
use crate::right_panel::RightPanelState;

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
    assert_eq!(compact.size.height, px(44.0), "含副标题的紧凑档双行 44px");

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
        px(52.0),
        "含副标题的舒适档双行 52px"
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
    assert_eq!(restored.size.height, px(44.0), "切回紧凑档恢复 44px");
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
        needs_recovery: false,
        recovery_reason: None,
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

fn settle_frames(visual: &mut gpui::VisualTestContext) {
    for _ in 0..4 {
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
    }
    visual.run_until_parked();
}

fn workspace_snapshot(project_id: &str, workspace_id: &str, failed: bool) -> StateSnapshot {
    StateSnapshot {
        projects: vec![soxu_protocol::ProjectSummary {
            project_id: project_id.into(),
            name: format!("项目 {project_id}"),
            display_path: format!("~/work/{project_id}"),
            root_path: format!("/work/{project_id}"),
            is_git_repo: true,
            default_branch: Some("main".into()),
            aggregated_bucket: if failed {
                soxu_protocol::WorkspaceBucket::Failed
            } else {
                soxu_protocol::WorkspaceBucket::Done
            },
            workspace_count: 1,
        }],
        workspaces: vec![soxu_protocol::WorkspaceSummary {
            workspace_id: workspace_id.into(),
            project_id: project_id.into(),
            project_name: format!("项目 {project_id}"),
            display_path: format!("~/work/{project_id}/{workspace_id}"),
            branch: format!("feat/{workspace_id}"),
            isolation: soxu_protocol::WorkspaceIsolation::Local,
            agent_id: "claude".into(),
            model_id: "m".into(),
            bucket: if failed {
                soxu_protocol::WorkspaceBucket::Failed
            } else {
                soxu_protocol::WorkspaceBucket::Done
            },
            summary: String::new(),
            diff_stat: String::new(),
            label: Some(format!("工作区 {workspace_id}")),
            archived: false,
            needs_recovery: failed,
            recovery_reason: failed.then(|| "工作区同步失败，可重试连接".to_owned()),
            updated_at: chrono::Utc::now(),
        }],
        ..StateSnapshot::default()
    }
}

fn inject_online_snapshot(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut gpui::TestAppContext,
    connection: DaemonConnection,
    snapshot: StateSnapshot,
    seq: u64,
) {
    let status = DaemonStatus {
        state: ConnectionState::Online,
        latest_seq: Some(seq),
        last_applied: Some(seq),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(snapshot),
                    status,
                },
                window,
                cx,
            );
        })
        .expect("注入在线快照");
}

fn click_sidebar_menu_row(visual: &mut gpui::VisualTestContext, item_top_px: f32) {
    let menu = visual
        .debug_bounds("sidebar-context-menu")
        .expect("树行上下文菜单必须渲染");
    let point = gpui::point(menu.left() + px(40.0), menu.top() + px(item_top_px));
    visual.simulate_click(point, gpui::Modifiers::none());
}

fn assert_statusbar_item_opens_modal(
    cx: &mut gpui::TestAppContext,
    selector: &'static str,
    expected: crate::modals::ModalKind,
) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let mut snapshot = refresh_fixture("statusbar");
    snapshot.paired_devices = vec![soxu_protocol::PairedDeviceSummary {
        device_id: "d1".into(),
        device_name: "手机".into(),
        platform: "ios".into(),
        last_seen_at: chrono::Utc::now(),
        online: true,
        revoked: false,
    }];
    let (connection, _requests) = DaemonConnection::recording();
    inject_online_snapshot(&window, cx, connection, snapshot, 42);
    settle_frames(visual);
    let item = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("状态栏 {selector} 项必须渲染"));
    visual.simulate_click(item.center(), gpui::Modifiers::none());
    settle_frames(visual);
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell.state.overlay.modals().kind(),
                Some(expected),
                "点击 {selector} 必须打开对应模态"
            );
        })
        .expect("工作台可用");
    assert!(
        visual.debug_bounds("statusbar-route").is_some(),
        "Magpie 路由状态项必须渲染"
    );
}

#[gpui::test]
fn statusbar_devices_opens_pairing_modal(cx: &mut gpui::TestAppContext) {
    assert_statusbar_item_opens_modal(cx, "statusbar-devices", crate::modals::ModalKind::Pairing);
}

#[gpui::test]
fn statusbar_seq_opens_inspector_modal(cx: &mut gpui::TestAppContext) {
    assert_statusbar_item_opens_modal(cx, "statusbar-seq", crate::modals::ModalKind::Inspector);
}

#[gpui::test]
fn statusbar_route_opens_inspector_modal(cx: &mut gpui::TestAppContext) {
    assert_statusbar_item_opens_modal(cx, "statusbar-route", crate::modals::ModalKind::Inspector);
}

#[gpui::test]
fn sidebar_context_menu_pins_and_unpins_via_right_click_and_shift_f10(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let picture = workspace_snapshot("pin", "w1", false);
    let (connection, _request) = DaemonConnection::recording();
    let status = DaemonStatus {
        state: ConnectionState::Online,
        latest_seq: Some(7),
        last_applied: Some(7),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.state.expanded.insert("project:pin".to_owned());
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(picture),
                    status,
                },
                window,
                cx,
            );
        })
        .expect("注入工作区快照");
    visual.run_until_parked();
    let row = visual
        .debug_bounds("sidebar-row:workspace:w1")
        .expect("工作区行必须渲染");
    visual.simulate_mouse_down(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    visual.simulate_mouse_up(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    assert!(
        visual.debug_bounds("sidebar-context-menu").is_some(),
        "右击树节点必须弹出 ContextMenu"
    );
    click_sidebar_menu_row(visual, 21.0);
    settle_frames(visual);
    assert!(
        visual.debug_bounds("sidebar-pinned-header").is_some(),
        "置顶后左栏顶部必须出现「已置顶」分区"
    );
    let pinned_row = visual
        .debug_bounds("sidebar-row:workspace:w1")
        .expect("置顶行渲染在已置顶分区");
    visual.simulate_mouse_down(
        pinned_row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    visual.simulate_mouse_up(
        pinned_row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    click_sidebar_menu_row(visual, 21.0);
    settle_frames(visual);
    assert!(
        visual.debug_bounds("sidebar-pinned-header").is_none(),
        "取消置顶后分区即时消失"
    );
    // Shift+F10：键盘聚焦树节点后打开同一上下文菜单。
    let row = visual
        .debug_bounds("sidebar-row:workspace:w1")
        .expect("取消置顶后工作区行回到项目树");
    let mut focused = false;
    for _ in 0..240 {
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        if let Some(control) = visual.debug_bounds("focused-control")
            && row.contains(&control.center())
        {
            focused = true;
            break;
        }
    }
    assert!(focused, "Tab 必须能聚焦到工作区树行");
    visual.simulate_keystrokes("shift-f10");
    settle_frames(visual);
    assert!(
        visual.debug_bounds("sidebar-context-menu").is_some(),
        "Shift+F10 必须打开树节点上下文菜单"
    );
}

#[gpui::test]
fn sidebar_failed_workspace_renders_recovery_card_with_diagnostics_entry(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let picture = workspace_snapshot("bad", "w-bad", true);
    let (connection, _request) = DaemonConnection::recording();
    let status = DaemonStatus {
        state: ConnectionState::Online,
        latest_seq: Some(8),
        last_applied: Some(8),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.state.expanded.insert("project:bad".to_owned());
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(picture),
                    status,
                },
                window,
                cx,
            );
        })
        .expect("注入异常工作区快照");
    visual.run_until_parked();
    assert!(
        visual
            .debug_bounds("workspace-recovery-card:workspace:w-bad")
            .is_some(),
        "Failed 工作区必须渲染紧凑异常恢复卡"
    );
    assert!(
        visual
            .debug_bounds("workspace-recovery-retry:workspace:w-bad")
            .is_some(),
        "恢复卡必须提供一键重试入口"
    );
    let diag = visual
        .debug_bounds("workspace-recovery-diag:workspace:w-bad")
        .expect("恢复卡必须提供诊断入口");
    visual.simulate_click(diag.center(), gpui::Modifiers::none());
    settle_frames(visual);
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell.state.overlay.modals().kind(),
                Some(crate::modals::ModalKind::Inspector),
                "诊断入口必须打开 Inspector 模态"
            );
        })
        .expect("工作台可用");
}

#[gpui::test]
fn sidebar_archive_button_focus_notifies_cached_sidebar_to_reveal(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(false);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let picture = workspace_snapshot("archive", "w1", false);
    let (connection, _request) = DaemonConnection::recording();
    let status = DaemonStatus {
        state: ConnectionState::Online,
        latest_seq: Some(9),
        last_applied: Some(9),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.state.expanded.insert("project:archive".to_owned());
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(picture),
                    status,
                },
                window,
                cx,
            );
        })
        .expect("注入工作区快照");
    settle_frames(visual);
    let sidebar_id = window
        .update(cx, |shell, _, _| shell.sidebar.entity_id())
        .expect("侧栏已挂载");
    let row = visual
        .debug_bounds("sidebar-row:workspace:w1")
        .expect("工作区行已渲染");
    let before = soxu_ui::redraw::renders(sidebar_id);
    let mut revealed = false;
    for _ in 0..240 {
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        let redraw = soxu_ui::redraw::renders(sidebar_id);
        if redraw > before
            && let Some(control) = visual.debug_bounds("focused-control")
            && row.contains(&control.center())
        {
            revealed = true;
            break;
        }
    }
    assert!(
        revealed,
        "Keyboard focus on row-archive must notify cached SidebarView (renders {before} -> {})",
        soxu_ui::redraw::renders(sidebar_id)
    );
}

fn right_panel_diff_fixture() -> RightPanelState {
    let mut panel = RightPanelState::placeholder();
    panel.active = crate::right_panel::RightPanelTab::Diff;
    panel.diff.set_files(vec![crate::right_panel::DiffFile::new(
        soxu_protocol::GitPathChange {
            kind: soxu_protocol::GitPathChangeKind::Modified,
            path: "src/lib.rs".into(),
            previous_path: None,
        },
        2,
        1,
    )]);
    panel
}

fn mount_right_panel(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut gpui::TestAppContext,
    connection: DaemonConnection,
    panel: RightPanelState,
) {
    let picture = workspace_snapshot("diff", "w-diff", false);
    let status = DaemonStatus {
        state: ConnectionState::Online,
        latest_seq: Some(11),
        last_applied: Some(11),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(picture),
                    status,
                },
                window,
                cx,
            );
            shell.state.inspector.visible = true;
            shell.state.right_panel = panel;
            shell.publish_right_panel(cx);
            cx.notify();
        })
        .expect("注入右栏状态");
}

#[gpui::test]
fn diff_patch_horizontal_scroll_keeps_sticky_gutter_and_single_bar(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let long = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".repeat(12);
    let mut panel = right_panel_diff_fixture();
    panel
        .diff
        .set_patch(&format!("@@ -1,2 +1,2 @@\n-{long}\n+{long}"));
    let (connection, _requests) = DaemonConnection::recording();
    mount_right_panel(&window, cx, connection, panel);
    settle_frames(visual);
    assert!(
        visual.debug_bounds("diff-horizontal-bar").is_some(),
        "长代码行必须渲染底部唯一横向滚动条"
    );
    let gutter_before = visual
        .debug_bounds("diff-gutter:0:both")
        .expect("旧/新行号槽必须渲染");
    let code_before = visual
        .debug_bounds("diff-code-text:0:both")
        .expect("代码文本节点必须渲染");
    window
        .update(cx, |shell, _, cx| {
            soxu_ui::scrollbar::HorizontalScrollable::scroll_to_x(
                &shell.state.right_panel.diff.h_scroll,
                px(120.0),
            );
            shell.right_panel.update(cx, |_, cx| cx.notify());
        })
        .expect("滚动横向偏移");
    settle_frames(visual);
    let gutter_after = visual
        .debug_bounds("diff-gutter:0:both")
        .expect("滚动后行号槽仍可见");
    let code_after = visual
        .debug_bounds("diff-code-text:0:both")
        .expect("滚动后代码文本仍可测量");
    assert_eq!(
        gutter_after.origin.x, gutter_before.origin.x,
        "横向滚动时旧/新行号槽必须粘性固定"
    );
    assert!(
        code_after.origin.x < code_before.origin.x,
        "代码文本必须随共享横向偏移向左平移"
    );
}

#[gpui::test]
fn diff_row_context_menu_folds_hunk_and_shift_f10_opens_menu(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let mut panel = right_panel_diff_fixture();
    panel.diff.set_patch("@@ -1,2 +1,2 @@\n-old\n+new");
    let (connection, _requests) = DaemonConnection::recording();
    mount_right_panel(&window, cx, connection, panel);
    settle_frames(visual);
    let row = visual.debug_bounds("diff-row:1").expect("补丁行必须渲染");
    visual.simulate_mouse_down(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    visual.simulate_mouse_up(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    let menu = visual
        .debug_bounds("diff-context-menu")
        .expect("补丁行右击必须弹出 ContextMenu");
    visual.simulate_click(
        gpui::point(menu.left() + px(40.0), menu.top() + px(94.0)),
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    window
        .update(cx, |shell, _, _| {
            assert!(
                shell.state.right_panel.diff.folded_hunks.contains(0),
                "折叠块菜单项必须折叠当前 hunk"
            );
        })
        .expect("工作台可用");
    assert!(
        visual.debug_bounds("diff-row:1").is_none(),
        "折叠后区段体行不再渲染"
    );
    // 键盘：点击右栏后 Tab 到补丁行再按 Shift+F10 打开菜单。
    let panel_area = visual.debug_bounds("right-panel").expect("右栏根已渲染");
    visual.simulate_click(panel_area.center(), gpui::Modifiers::none());
    settle_frames(visual);
    let mut opened = false;
    for _ in 0..160 {
        visual.simulate_keystrokes("tab");
        visual.simulate_keystrokes("shift-f10");
        visual.run_until_parked();
        if visual.debug_bounds("diff-context-menu").is_some() {
            opened = true;
            break;
        }
    }
    assert!(opened, "Shift+F10 必须能在聚焦的补丁行打开上下文菜单");
}

#[gpui::test]
fn tab_strip_context_menu_supports_close_others_and_switch(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let mut picture = StateSnapshot::default();
    for id in ["tab-one", "tab-two"] {
        picture.sessions.push(soxu_protocol::SessionSummary {
            session_id: id.into(),
            target: soxu_protocol::SessionTarget::QuickChat { chat_id: id.into() },
            title: format!("会话 {id}"),
            agent_id: "pi".into(),
            model_id: String::new(),
            thinking: None,
            permission: Default::default(),
            lifecycle: TurnLifecycleState::Idle,
            bucket: soxu_protocol::WorkspaceBucket::Done,
            archived: false,
            native_session_id: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        });
    }
    let (connection, _requests) = DaemonConnection::recording();
    inject_online_snapshot(&window, cx, connection, picture, 13);
    settle_frames(visual);
    let tab_two = visual
        .debug_bounds("session-tab:tab-two")
        .expect("第二个页签必须渲染");
    visual.simulate_mouse_down(
        tab_two.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    visual.simulate_mouse_up(
        tab_two.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    let menu = visual
        .debug_bounds("tab-context-menu")
        .expect("页签右击必须弹出 ContextMenu");
    visual.simulate_click(
        gpui::point(menu.left() + px(40.0), menu.top() + px(126.0)),
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    window
        .update(cx, |shell, _, _| {
            assert!(
                shell
                    .bus
                    .history()
                    .any(|action| matches!(action, WorkbenchAction::ActivateSession(id) if id == "tab-two")),
                "切换菜单项必须派发 ActivateSession"
            );
        })
        .expect("工作台可用");
    let tab_one = visual
        .debug_bounds("session-tab:tab-one")
        .expect("首个页签必须渲染");
    visual.simulate_mouse_down(
        tab_one.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    visual.simulate_mouse_up(
        tab_one.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    let menu = visual
        .debug_bounds("tab-context-menu")
        .expect("页签右键菜单再次打开");
    visual.simulate_click(
        gpui::point(menu.left() + px(40.0), menu.top() + px(53.0)),
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    window
        .update(cx, |shell, _, _| {
            assert!(
                shell.bus.history().any(
                    |action| matches!(action, WorkbenchAction::CloseTabs(ids) if ids == &["tab-two"])
                ),
                "关闭其他页签必须关闭其余页签"
            );
        })
        .expect("工作台可用");
    let mut opened = false;
    for _ in 0..160 {
        visual.simulate_keystrokes("tab");
        visual.simulate_keystrokes("shift-f10");
        visual.run_until_parked();
        if visual.debug_bounds("tab-context-menu").is_some() {
            opened = true;
            break;
        }
    }
    assert!(opened, "Tab 聚焦页签后 Shift+F10 必须打开页签上下文菜单");
}

#[gpui::test]
fn right_panel_loading_states_show_soxu_skeleton(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let mut panel = right_panel_diff_fixture();
    panel.diff.load = crate::right_panel::DiffLoadState::Loading;
    panel.diff.files.clear();
    panel.diff.selected = None;
    panel.diff.patch = crate::right_panel::PatchState::Idle;
    let (connection, _requests) = DaemonConnection::recording();
    mount_right_panel(&window, cx, connection, panel);
    settle_frames(visual);
    assert!(
        visual
            .debug_bounds("loading-skeleton:diff-loading-skeleton")
            .is_some(),
        "Diff 清单加载态必须使用 soxu_ui::Skeleton 骨架屏"
    );
    assert!(visual.debug_bounds("skeleton").is_some());
    // Files 加载态
    window
        .update(cx, |shell, _, cx| {
            shell.state.right_panel = RightPanelState::placeholder();
            shell.state.right_panel.active = crate::right_panel::RightPanelTab::Files;
            shell.state.right_panel.files.begin("", String::new());
            shell.publish_right_panel(cx);
            cx.notify();
        })
        .expect("切到 Files 加载态");
    settle_frames(visual);
    assert!(
        visual
            .debug_bounds("loading-skeleton:files-loading-skeleton")
            .is_some(),
        "Files 加载态必须使用 Skeleton"
    );
    // Scripts 加载态
    window
        .update(cx, |shell, _, cx| {
            shell.state.right_panel = RightPanelState::placeholder();
            shell.state.right_panel.active = crate::right_panel::RightPanelTab::Scripts;
            shell.state.right_panel.scripts.begin_list(None);
            shell.publish_right_panel(cx);
            cx.notify();
        })
        .expect("切到 Scripts 加载态");
    settle_frames(visual);
    assert!(
        visual
            .debug_bounds("loading-skeleton:scripts-loading-skeleton")
            .is_some(),
        "Scripts 加载态必须使用 Skeleton"
    );
    // Patch 加载态
    window
        .update(cx, |shell, _, cx| {
            let mut panel = right_panel_diff_fixture();
            panel.diff.load = crate::right_panel::DiffLoadState::Ready;
            panel.diff.patch = crate::right_panel::PatchState::Loading;
            shell.state.right_panel = panel;
            shell.publish_right_panel(cx);
            cx.notify();
        })
        .expect("切到 Patch 加载态");
    settle_frames(visual);
    assert!(
        visual
            .debug_bounds("loading-skeleton:diff-patch-skeleton")
            .is_some(),
        "单文件补丁加载态必须使用 Skeleton"
    );
}

#[gpui::test]
fn ten_thousand_line_diff_renders_only_viewport_slice(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let body = (0..10_000)
        .map(|index| format!("+line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut panel = right_panel_diff_fixture();
    panel.diff.set_patch(&body);
    crate::right_panel::diff::rows::clear_rendered_diff_code_count();
    let (connection, _requests) = DaemonConnection::recording();
    mount_right_panel(&window, cx, connection, panel);
    settle_frames(visual);
    let rendered = crate::right_panel::diff::rows::rendered_diff_code_text_count();
    assert!(rendered > 0, "万行补丁必须渲染可见行");
    assert!(
        rendered < 200,
        "万行补丁只能渲染可视窗口切片，实际渲染 {rendered} 行"
    );
}

#[gpui::test]
fn sidebar_context_menu_escape_restores_focus_to_trigger_row(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let picture = workspace_snapshot("esc", "w1", false);
    let (connection, _requests) = DaemonConnection::recording();
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.state.expanded.insert("project:esc".to_owned());
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(picture),
                    status: DaemonStatus {
                        state: ConnectionState::Online,
                        latest_seq: Some(7),
                        last_applied: Some(7),
                        ..DaemonStatus::default()
                    },
                },
                window,
                cx,
            );
        })
        .expect("注入工作区快照");
    settle_frames(visual);
    cx.update(|cx| cx.set_reduce_motion(true));
    let row = visual
        .debug_bounds("sidebar-row:workspace:w1")
        .expect("工作区行必须渲染");
    let mut trigger_focus = None;
    for _ in 0..160 {
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        let in_row = visual
            .debug_bounds("focused-control")
            .is_some_and(|bounds| row.contains(&bounds.center()));
        if in_row {
            trigger_focus = window
                .update(cx, |_, window, cx| window.focused(cx))
                .expect("窗口可读");
            break;
        }
    }
    let trigger_focus = trigger_focus.expect("Tab 必须能聚焦到工作区树行");
    visual.simulate_mouse_down(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    visual.simulate_mouse_up(
        row.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    settle_frames(visual);
    assert!(
        visual.debug_bounds("sidebar-context-menu").is_some(),
        "右击必须打开左栏上下文菜单"
    );
    let popup_focus = window
        .update(cx, |_, window, cx| window.focused(cx))
        .expect("窗口可读");
    assert_ne!(
        popup_focus,
        Some(trigger_focus.clone()),
        "菜单打开后焦点应进入浮层"
    );
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    assert!(
        visual.debug_bounds("sidebar-context-menu").is_none(),
        "Esc 必须关闭左栏上下文菜单"
    );
    let restored = window
        .update(cx, |_, window, cx| window.focused(cx))
        .expect("窗口可读");
    assert_eq!(
        restored,
        Some(trigger_focus),
        "Esc 关闭左栏菜单后焦点必须归还原触发树行"
    );
}

#[gpui::test]
fn diff_context_menu_escape_restores_focus_to_focused_row(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let mut panel = right_panel_diff_fixture();
    panel.diff.set_patch("@@ -1,2 +1,2 @@\n-old\n+new");
    let (connection, _requests) = DaemonConnection::recording();
    mount_right_panel(&window, cx, connection, panel);
    settle_frames(visual);
    cx.update(|cx| cx.set_reduce_motion(true));
    let panel_area = visual.debug_bounds("right-panel").expect("右栏根已渲染");
    visual.simulate_click(panel_area.center(), gpui::Modifiers::none());
    settle_frames(visual);
    let mut trigger_focus = None;
    let mut opened = false;
    for _ in 0..160 {
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        let before_menu = window
            .update(cx, |_, window, cx| window.focused(cx))
            .expect("窗口可读");
        visual.simulate_keystrokes("shift-f10");
        visual.run_until_parked();
        if visual.debug_bounds("diff-context-menu").is_some() {
            opened = true;
            trigger_focus = before_menu;
            break;
        }
    }
    assert!(opened, "Shift+F10 必须打开补丁行上下文菜单");
    let trigger_focus = trigger_focus.expect("打开菜单前必须存在聚焦的补丁行");
    settle_frames(visual);
    let popup_focus = window
        .update(cx, |_, window, cx| window.focused(cx))
        .expect("窗口可读");
    assert_ne!(
        popup_focus,
        Some(trigger_focus.clone()),
        "菜单打开后焦点应进入浮层"
    );
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    assert!(
        visual.debug_bounds("diff-context-menu").is_none(),
        "Esc 必须关闭补丁行上下文菜单"
    );
    let restored = window
        .update(cx, |_, window, cx| window.focused(cx))
        .expect("窗口可读");
    assert_eq!(
        restored,
        Some(trigger_focus),
        "Esc 关闭补丁行菜单后焦点必须归还原触发行"
    );
}

#[gpui::test]
fn diff_patch_shift_wheel_native_wheel_and_scrollbar_drive_horizontal_offset(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let long = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".repeat(12);
    let mut panel = right_panel_diff_fixture();
    panel
        .diff
        .set_patch(&format!("@@ -1,2 +1,2 @@\n-{long}\n+{long}"));
    let (connection, _requests) = DaemonConnection::recording();
    mount_right_panel(&window, cx, connection, panel);
    settle_frames(visual);
    fn offset(window: &gpui::WindowHandle<WorkbenchShell>, cx: &mut gpui::TestAppContext) -> f32 {
        window
            .update(cx, |shell, _, _| {
                shell.state.right_panel.diff.h_scroll.offset_px()
            })
            .expect("读取横向偏移")
    }
    let row = visual.debug_bounds("diff-row:1").expect("补丁行必须渲染");
    let pointer = row.center();
    visual.simulate_mouse_move(pointer, None, gpui::Modifiers::default());
    let code_before = visual
        .debug_bounds("diff-code-text:1:both")
        .expect("代码文本节点必须渲染");
    visual.simulate_event(gpui::ScrollEvent {
        position: pointer,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-120.0))),
        modifiers: gpui::Modifiers {
            shift: true,
            ..Default::default()
        },
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    settle_frames(visual);
    let after_shift = offset(&window, cx);
    assert!(
        after_shift > 0.0,
        "Shift+滚轮必须向右推动横向偏移：{after_shift}"
    );
    let code_after_shift = visual
        .debug_bounds("diff-code-text:1:both")
        .expect("滚动后代码文本仍可测量");
    assert!(
        code_after_shift.origin.x < code_before.origin.x,
        "Shift+滚轮后代码文本必须随偏移左移"
    );
    visual.simulate_event(gpui::ScrollEvent {
        position: pointer,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(90.0), px(0.0))),
        modifiers: gpui::Modifiers::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    settle_frames(visual);
    let after_native = offset(&window, cx);
    assert!(
        after_native > after_shift,
        "原生横向滚轮必须继续推动偏移：{after_shift} -> {after_native}"
    );
    window
        .update(cx, |shell, _, cx| {
            soxu_ui::scrollbar::HorizontalScrollable::scroll_to_x(
                &shell.state.right_panel.diff.h_scroll,
                px(0.0),
            );
            shell.right_panel.update(cx, |_, cx| cx.notify());
        })
        .expect("归零横向偏移");
    settle_frames(visual);
    assert_eq!(offset(&window, cx), 0.0, "归零后横向偏移应为 0");
    let bar = visual
        .debug_bounds("diff-horizontal-bar")
        .expect("长代码行必须渲染底部横向滚动条");
    let bar_point = gpui::point(bar.left() + bar.size.width * 0.75, bar.center().y);
    visual.simulate_click(bar_point, gpui::Modifiers::none());
    settle_frames(visual);
    assert!(
        offset(&window, cx) > 0.0,
        "点击/拖动真实横向滚动条必须驱动共享横向偏移"
    );
}

#[gpui::test]
fn statusbar_cached_view_redraws_on_devices_and_magpie_route_changes(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let statusbar_id = window
        .update(cx, |shell, _, _| shell.statusbar.entity_id())
        .expect("状态栏已挂载");
    let device = |id: &str, online: bool| soxu_protocol::PairedDeviceSummary {
        device_id: id.to_owned(),
        device_name: format!("设备 {id}"),
        platform: "ios".to_owned(),
        last_seen_at: chrono::Utc::now(),
        online,
        revoked: false,
    };
    let renders_before = soxu_ui::redraw::renders(statusbar_id);
    let mut first = refresh_fixture("statusbar-cache");
    first.paired_devices = vec![device("d1", true), device("d2", true)];
    let (connection, _requests) = DaemonConnection::recording();
    inject_online_snapshot(&window, cx, connection, first, 51);
    settle_frames(visual);
    let renders_first = soxu_ui::redraw::renders(statusbar_id);
    assert!(
        renders_first > renders_before,
        "状态栏状态从空变为有值必须触发重绘：{renders_before} -> {renders_first}"
    );
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(
                shell.statusbar.read(cx).displayed_extras(),
                Some((2, None)),
                "初始设备数应为 2 在线"
            );
        })
        .expect("读取状态栏投影");
    let mut second = refresh_fixture("statusbar-cache");
    second.paired_devices = vec![device("d1", true), device("d2", false)];
    inject_online_snapshot(&window, cx, DaemonConnection::recording().0, second, 52);
    settle_frames(visual);
    let renders_second = soxu_ui::redraw::renders(statusbar_id);
    assert!(
        renders_second > renders_first,
        "在线设备数变化必须击穿 .cached() 重绘：{renders_first} -> {renders_second}"
    );
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.statusbar.read(cx).displayed_extras(), Some((1, None)));
        })
        .expect("读取状态栏投影");
    window
        .update(cx, |shell, _, cx| shell.sync_chrome(cx))
        .expect("同步未变更状态");
    settle_frames(visual);
    assert_eq!(
        soxu_ui::redraw::renders(statusbar_id),
        renders_second,
        "状态栏字段未变更时缓存视图不得重绘"
    );
    let diagnostics = soxu_protocol::EnvironmentDiagnostics {
        mode: soxu_protocol::EnvironmentMode::MagpieManaged,
        ..Default::default()
    };
    window
        .update(cx, |shell, _, cx| {
            shell.daemon.status.capabilities =
                Some(soxu_protocol::DaemonFeatureSet::from_features([
                    soxu_protocol::DaemonFeature::EnvironmentDiagnostics,
                ]));
            shell.overlay_host.update(cx, |host, cx| {
                let context = crate::ui::requests::RequestContext::EnvironmentDiagnostics {
                    generation: 2,
                    periodic: false,
                };
                assert!(host.apply_result(
                    PendingRequestKind::EnvironmentDiagnostics,
                    Some(&context),
                    &RpcResultData::EnvironmentDiagnostics(diagnostics),
                    cx,
                ));
            });
            shell.sync_chrome(cx);
        })
        .expect("应用环境诊断");
    settle_frames(visual);
    let renders_route = soxu_ui::redraw::renders(statusbar_id);
    assert!(
        renders_route > renders_second,
        "Magpie 路由状态变化必须触发状态栏重绘：{renders_second} -> {renders_route}"
    );
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(
                shell.statusbar.read(cx).displayed_extras(),
                Some((1, Some(true)))
            );
        })
        .expect("读取状态栏路由投影");
}

#[gpui::test]
fn statusbar_devices_and_route_activate_with_keyboard_enter_and_space(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let snapshot = refresh_fixture("statusbar-keys");
    let (connection, _requests) = DaemonConnection::recording();
    inject_online_snapshot(&window, cx, connection, snapshot, 61);
    settle_frames(visual);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (devices_focus, route_focus) = window
        .update(cx, |shell, _, cx| {
            let view = shell.statusbar.read(cx);
            (view.devices_focus(), view.route_focus())
        })
        .expect("读取状态栏焦点句柄");
    let focused_is = |visual: &mut gpui::VisualTestContext, target: &gpui::FocusHandle| {
        visual.update(|window, cx| window.focused(cx).as_ref() == Some(target))
    };
    let mut reached_devices = false;
    for _ in 0..512 {
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        if focused_is(visual, &devices_focus) {
            reached_devices = true;
            break;
        }
    }
    assert!(reached_devices, "Tab 必须能聚焦到状态栏设备计数项");
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell.state.overlay.modals().kind(),
                Some(crate::modals::ModalKind::Pairing),
                "Enter 必须打开设备配对模态"
            );
        })
        .expect("检查配对模态");
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    window
        .update(cx, |shell, window, cx| {
            assert_eq!(
                shell.state.overlay.modals().kind(),
                None,
                "Esc 必须关闭配对模态"
            );
            shell.root_focus.focus(window, cx);
        })
        .expect("重置壳层根焦点");
    settle_frames(visual);
    let mut reached_route = false;
    for _ in 0..512 {
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        if focused_is(visual, &route_focus) {
            reached_route = true;
            break;
        }
    }
    assert!(reached_route, "Tab 必须能聚焦到状态栏 Magpie 路由项");
    visual.simulate_keystrokes("space");
    settle_frames(visual);
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell.state.overlay.modals().kind(),
                Some(crate::modals::ModalKind::Inspector),
                "Space 必须打开路由检查模态"
            );
        })
        .expect("检查路由模态");
}
