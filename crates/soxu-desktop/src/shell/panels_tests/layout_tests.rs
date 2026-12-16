use super::*;

#[gpui::test]
fn right_filter_accepts_chinese_and_does_not_repaint_siblings(cx: &mut TestAppContext) {
    init(
        cx,
        crate::preview::load_fixture(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/session-preview.json"
        )))
        .expect("非空时间线夹具"),
    );
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let (siblings, right) = window
        .update(cx, |shell, _, cx| {
            let diff = &mut shell.state.right_panel.diff;
            diff.load = DiffLoadState::Ready;
            diff.set_files(
                ["src/中文.rs", "src/other.rs"]
                    .into_iter()
                    .map(|path| {
                        DiffFile::new(
                            GitPathChange {
                                path: path.to_owned(),
                                previous_path: None,
                                kind: GitPathChangeKind::Modified,
                            },
                            1,
                            0,
                        )
                    })
                    .collect(),
            );
            cx.notify();
            (
                [
                    shell.titlebar.entity_id(),
                    shell.sidebar.entity_id(),
                    shell.statusbar.entity_id(),
                    shell.timeline.entity_id(),
                    shell.composer.entity_id(),
                ],
                shell.right_panel.entity_id(),
            )
        })
        .expect("挂载非空差异夹具");
    visual.run_until_parked();
    click(visual, "diff-filter");
    visual.simulate_keystrokes("end");
    visual.run_until_parked();
    let baseline = siblings.map(soxu_ui::redraw::renders);
    let right_before = soxu_ui::redraw::renders(right);
    assert!(baseline.iter().all(|count| *count > 0));
    let assert_filter = |cx: &mut TestAppContext, value: &str, count: usize| {
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.diff_filter_field.read(cx).text(), value);
                assert_eq!(shell.state.right_panel.diff.filter, value);
                assert_eq!(shell.state.right_panel.diff.filtered_files().len(), count);
            })
            .expect("过滤值由实际编辑事件提交");
    };
    assert_filter(cx, "", 2);
    visual.simulate_input("中文");
    visual.run_until_parked();
    assert_filter(cx, "中文", 1);
    assert!(soxu_ui::redraw::renders(right) > right_before);
    assert_eq!(siblings.map(soxu_ui::redraw::renders), baseline);
    visual.simulate_keystrokes("ctrl-a backspace");
    visual.run_until_parked();
    assert_filter(cx, "", 2);
    assert_eq!(siblings.map(soxu_ui::redraw::renders), baseline);

    window
        .update(cx, |shell, window, cx| shell.diff_focus.focus(window, cx))
        .expect("右栏焦点");
    visual.run_until_parked();
    let stable = siblings.map(soxu_ui::redraw::renders);
    // 五页签顺序（§8.3）：`Diff → Artifact → Files`，两次 `→` 落到文件树页签。
    visual.simulate_keystrokes("right");
    visual.simulate_keystrokes("right");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, _| {
            assert_eq!(shell.state.right_panel.active, RightPanelTab::Files)
        })
        .expect("按键已切换页签");
    assert!(visual.debug_bounds("files-filter").is_some());
    assert_eq!(siblings.map(soxu_ui::redraw::renders), stable);
}

#[gpui::test]
fn real_filter_focus_preserves_slash_and_releases_tab_navigation(cx: &mut TestAppContext) {
    use gpui::Focusable;

    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    for (tab, tab_selector, field_selector) in [
        (RightPanelTab::Diff, "right-tab:0", "diff-filter"),
        (RightPanelTab::Files, "right-tab:2", "files-filter"),
        (RightPanelTab::Scripts, "right-tab:3", "scripts-filter"),
    ] {
        click(visual, tab_selector);
        let (field, root) = window
            .update(cx, |shell, _, _| {
                let field = match tab {
                    RightPanelTab::Diff => &shell.diff_filter_field,
                    RightPanelTab::Files => &shell.file_filter_field,
                    RightPanelTab::Scripts => &shell.scripts_filter_field,
                    RightPanelTab::Artifact | RightPanelTab::Terminal => unreachable!(),
                };
                (field.clone(), shell.diff_focus.clone())
            })
            .expect("检视器与当前页签过滤框");
        let focus = field.read_with(visual, |field, cx| field.focus_handle(cx));
        for entry in ["点击", "Tab", "/"] {
            visual.update(|window, cx| root.focus(window, cx));
            visual.run_until_parked();
            match entry {
                "点击" => click(visual, field_selector),
                "Tab" => {
                    for _ in 0..24 {
                        if visual.update(|window, _| focus.is_focused(window)) {
                            break;
                        }
                        visual.simulate_keystrokes("tab");
                        visual.run_until_parked();
                    }
                }
                _ => visual.simulate_keystrokes("/"),
            }
            assert!(
                visual.update(|window, _| focus.is_focused(window)),
                "{tab:?} {entry} 应进入过滤框"
            );
            visual.simulate_keystrokes("ctrl-a backspace");
            visual.simulate_input("src/中文");
            assert_eq!(
                field.read_with(visual, |field, _| field.text().to_owned()),
                "src/中文",
                "{tab:?} {entry} 不得吞斜杠"
            );
        }
        // 此时入口是 `/`，恰可揭露历史标记在 Tab 移出后仍拦截导航。
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        assert!(!visual.update(|window, _| focus.is_focused(window)));
        assert!(visual.update(|window, cx| root.contains_focused(window, cx)));
        visual.simulate_keystrokes("right");
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.state.right_panel.active, tab.cycle(1))
            })
            .expect("Tab 离开过滤框后恢复右栏页签导航");
    }
}

#[gpui::test]
fn splitters_drag_clamp_and_release_outside(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("激活测试窗口");
    let drag = |visual: &mut VisualTestContext, selector, delta| {
        let center = visual
            .debug_bounds(selector)
            .expect("分隔条已布局")
            .center();
        let outside = center + gpui::point(px(delta), px(0.0));
        visual.simulate_mouse_move(center, None, Modifiers::none());
        visual.simulate_mouse_down(center, gpui::MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        assert!(visual.update(|window, _| window.is_window_active()));
        visual.simulate_mouse_move(outside, gpui::MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        visual.simulate_mouse_up(outside, gpui::MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
    };
    visual.run_until_parked();
    drag(visual, "sidebar-splitter", 76.0);
    drag(visual, "inspector-splitter", -300.0);
    window
        .update(cx, |shell, _, _| {
            assert_eq!(shell.state.sidebar.width, 336.0);
            assert!(shell.state.inspector.width > PanelId::Inspector.default_width());
            assert!(shell.panel_drag.is_none(), "移出命中区释放要结束两次拖拽");
        })
        .expect("稳定宽度");
    assert!(
        visual
            .debug_bounds("workbench-canvas")
            .expect("中栏存在")
            .size
            .width
            >= px(380.0)
    );
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ResetPanelWidth(PanelId::Sidebar),
                window,
                cx,
            );
            assert_eq!(shell.state.sidebar.width, PanelId::Sidebar.default_width());
        })
        .expect("设置页使用的同一动作重置宽度");
}

#[gpui::test]
fn sidebar_splitter_uses_the_full_budget_next_to_an_undocked_inspector(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(900.0), px(720.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("激活测试窗口");
    for width in [900.0, 1000.0] {
        visual.simulate_resize(size(px(width), px(720.0)));
        window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(
                    WorkbenchAction::ResetPanelWidth(PanelId::Sidebar),
                    window,
                    cx,
                )
            })
            .expect("每个视口都从默认宽度开始");
        visual.run_until_parked();
        assert!(visual.debug_bounds("right-drawer").is_none());
        assert!(visual.debug_bounds("right-tab:0").is_none());
        let center = visual
            .debug_bounds("sidebar-splitter")
            .expect("左分隔条")
            .center();
        let target = center + gpui::point(px(230.0), px(0.0));
        visual.simulate_mouse_move(center, None, Modifiers::none());
        visual.simulate_mouse_down(center, gpui::MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        visual.simulate_mouse_move(target, gpui::MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        visual.simulate_mouse_up(target, gpui::MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        assert_eq!(
            visual
                .debug_bounds("sidebar-view")
                .expect("左栏并排")
                .size
                .width,
            px(PanelId::Sidebar.max_width())
        );
        assert_eq!(
            visual
                .debug_bounds("workbench-canvas")
                .expect("中栏")
                .size
                .width,
            px(width - PanelId::Sidebar.max_width())
        );
    }
}

#[gpui::test]
fn right_drawer_closes_across_1120_and_preserves_docked_visibility_and_focus(
    cx: &mut TestAppContext,
) {
    for docked in [true, false] {
        init(cx, TimelineSnapshot::default());
        let window = cx.open_window(size(px(1119.0), px(720.0)), |window, cx| {
            let mut shell = WorkbenchShell::new(window, cx);
            shell.state.inspector.visible = docked;
            shell.state.reduce_motion = true;
            shell
        });
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        visual.run_until_parked();
        visual.simulate_keystrokes("ctrl-j");
        visual.run_until_parked();
        assert!(visual.debug_bounds("right-drawer").is_some());
        visual.simulate_resize(size(px(1120.0), px(720.0)));
        visual.run_until_parked();
        assert!(visual.debug_bounds("right-drawer").is_none());
        assert_eq!(visual.debug_bounds("right-tab:0").is_some(), docked);
        window
            .update(cx, |shell, window, cx| {
                assert_eq!(shell.state.inspector.visible, docked);
                assert!(if docked {
                    shell.diff_focus.contains_focused(window, cx)
                } else {
                    shell.focus_handles.inspector.is_focused(window)
                });
            })
            .expect("拓宽保存并排偏好并恢复可见焦点");
        visual.simulate_resize(size(px(1119.0), px(720.0)));
        visual.run_until_parked();
        assert!(visual.debug_bounds("right-drawer").is_none());
        assert!(visual.debug_bounds("right-tab:0").is_none());
        visual.simulate_keystrokes("ctrl-j");
        visual.run_until_parked();
        assert!(visual.debug_bounds("right-drawer").is_some());
    }
}

#[gpui::test]
fn tab_and_shift_tab_traverse_the_workbench(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    use gpui::Focusable;
    let focused = |cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, cx| window.focused(cx))
            .expect("当前焦点")
    };
    let named = window
        .update(cx, |shell, _, cx| {
            [
                shell.focus_handles.sidebar.clone(),
                shell.focus_handles.search_trigger.clone(),
                shell.focus_handles.settings.clone(),
                shell.focus_handles.inspector.clone(),
                shell.diff_filter_field.read(cx).focus_handle(cx),
            ]
        })
        .expect("常驻命名控件");
    visual.simulate_keystrokes("tab");
    let first = focused(cx).expect("首个停靠点");
    let mut seen = Vec::new();
    loop {
        let current = focused(cx).expect("遍历中存在当前焦点");
        if seen.contains(&current) {
            break;
        }
        seen.push(current);
        assert!(seen.len() < 100, "Tab 顺序必须闭环");
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
    }
    for (name, handle) in ["左栏开关", "搜索", "设置", "右栏开关", "过滤框"]
        .into_iter()
        .zip(named)
    {
        assert!(
            seen.contains(&handle),
            "Tab 未到达{name}，共遍历 {} 项",
            seen.len()
        );
    }
    assert_eq!(focused(cx), Some(first));
    visual.simulate_keystrokes("shift-tab");
    assert_eq!(focused(cx).as_ref(), seen.last());
}
