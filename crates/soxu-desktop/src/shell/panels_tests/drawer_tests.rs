use super::*;

#[gpui::test]
fn left_drawer_opens_from_keyboard_and_titlebar_restores_focus_and_closes_on_widen(
    cx: &mut TestAppContext,
) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(800.0), px(600.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let assert_focus = |cx: &mut TestAppContext, open| {
        window
            .update(cx, |shell, window, _| {
                assert!(shell.state.sidebar.visible, "抽屉不得改写并排偏好");
                assert_eq!(shell.state.overlay.left_drawer_open(), open);
                assert!(if open {
                    shell.left_drawer_focus.is_focused(window)
                } else {
                    shell.focus_handles.sidebar.is_focused(window)
                });
            })
            .expect("工作台窗口仍打开");
    };
    for height in [600.0, 480.0] {
        visual.simulate_resize(size(px(800.0), px(height)));
        visual.run_until_parked();
        assert!(visual.debug_bounds("sidebar-view").is_none());

        visual.simulate_keystrokes("ctrl-b");
        visual.run_until_parked();
        let drawer = visual.debug_bounds("left-drawer").expect("左抽屉布局");
        assert_eq!(
            drawer.size,
            size(
                px(800.0),
                px(height - crate::tokens::sizing::STATUSBAR_HEIGHT_PX)
            ),
            "抽屉高度必须扣除状态栏：{drawer:?}"
        );
        assert!(visual.debug_bounds("sidebar-view").is_some());
        assert_focus(cx, true);
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.debug_bounds("left-drawer").is_none());
        assert_focus(cx, false);

        click(visual, "titlebar-sidebar-toggle");
        assert!(visual.debug_bounds("left-drawer").is_some());
        assert_focus(cx, true);
        click(visual, "left-drawer-scrim");
        assert!(visual.debug_bounds("left-drawer").is_none());
        assert_focus(cx, false);
    }

    click(visual, "titlebar-sidebar-toggle");
    visual.simulate_resize(size(px(1120.0), px(720.0)));
    visual.run_until_parked();
    assert!(visual.debug_bounds("left-drawer").is_none());
    assert!(visual.debug_bounds("sidebar-view").is_some());
    assert_focus(cx, false);
}

#[gpui::test]
fn leaving_left_drawer_blocks_keys_until_the_scrim_is_removed(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(800.0), px(600.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    window
        .update(cx, |shell, window, cx| {
            assert!(!shell.state.reduce_motion && !cx.reduce_motion());
            window.activate_window();
        })
        .expect("激活正常动效窗口");
    visual.run_until_parked();
    let clock = cx.executor();
    let advance = |visual: &mut VisualTestContext, ms| {
        clock.advance_clock(std::time::Duration::from_millis(ms));
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    };
    visual.simulate_keystrokes("ctrl-b");
    advance(visual, 221);
    let opened = visual
        .debug_bounds("left-drawer-clip")
        .expect("左抽屉已展开");
    assert!(opened.size.width > px(0.0));
    visual.simulate_keystrokes("escape");
    advance(visual, 80);
    let retreating = visual
        .debug_bounds("left-drawer-clip")
        .expect("Esc 后仍在绘制退场");
    assert!(retreating.size.width > px(0.0) && retreating.size.width < opened.size.width);

    let actions = |cx: &mut TestAppContext| {
        window
            .update(cx, |shell, _, _| shell.bus.history().count())
            .expect("读取动作计数")
    };
    let before = actions(cx);
    for keys in [
        "tab enter",
        "shift-tab space",
        "tab space",
        "shift-tab enter",
    ] {
        visual.simulate_keystrokes(keys);
        assert!(visual.debug_bounds("left-drawer-clip").is_some());
        assert_eq!(actions(cx), before, "退场期间不派发底层控件动作");
    }
    window
        .update(cx, |shell, window, cx| {
            assert!(shell.left_drawer_focus.contains_focused(window, cx));
        })
        .expect("遮罩卸载前不还焦标题栏");

    advance(visual, 141);
    assert!(visual.debug_bounds("left-drawer-clip").is_none());
    window
        .update(cx, |shell, window, _| {
            assert!(shell.focus_handles.sidebar.is_focused(window));
        })
        .expect("卸载后还焦左栏开关");
    visual.simulate_keystrokes("tab");
    window
        .update(cx, |shell, window, _| {
            assert!(shell.focus_handles.search_trigger.is_focused(window));
        })
        .expect("Tab 恢复标题栏遍历");
    visual.simulate_keystrokes("enter");
    window
        .update(cx, |shell, _, _| {
            assert!(shell.state.overlay.palette().is_open());
        })
        .expect("标题栏搜索可通过 Enter 激活");
}

#[gpui::test]
fn leaving_right_drawer_blocks_keys_until_drawer_unmounts(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(800.0), px(600.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("激活正常动效窗口");
    visual.run_until_parked();
    let clock = cx.executor();
    let advance = |visual: &mut VisualTestContext, ms| {
        clock.advance_clock(std::time::Duration::from_millis(ms));
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    };
    visual.simulate_keystrokes("ctrl-j");
    advance(visual, 221);
    assert!(visual.debug_bounds("right-drawer-clip").is_some());
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer),
                window,
                cx,
            );
        })
        .expect("关闭右抽屉");
    visual.run_until_parked();
    advance(visual, 80);
    assert!(
        visual.debug_bounds("right-drawer-leaving").is_some(),
        "右抽屉应处于退场态"
    );
    let actions = |cx: &mut TestAppContext| {
        window
            .update(cx, |shell, _, _| shell.bus.history().count())
            .expect("读取动作计数")
    };
    let before = actions(cx);
    for keys in [
        "tab enter",
        "shift-tab space",
        "tab space",
        "shift-tab enter",
    ] {
        visual.simulate_keystrokes(keys);
        assert!(visual.debug_bounds("right-drawer-leaving").is_some());
        assert_eq!(actions(cx), before, "退场期间不派发底层控件动作");
    }
    visual.simulate_keystrokes("ctrl-k");
    window
        .update(cx, |shell, _, _| {
            assert!(
                !shell.state.overlay.palette().is_open(),
                "右抽屉退场期间不得打开命令面板"
            );
        })
        .expect("检查命令面板状态");
    advance(visual, 141);
    assert!(visual.debug_bounds("right-drawer-clip").is_none());
    visual.simulate_keystrokes("ctrl-k");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, _| {
            assert!(shell.state.overlay.palette().is_open());
        })
        .expect("退场结束后快捷键恢复");
}

#[gpui::test]
fn left_drawer_exit_can_reverse_or_finish_on_resize_or_reduced_motion(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(800.0), px(600.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("激活窗口");
    visual.run_until_parked();
    let clock = cx.executor();
    let advance = |visual: &mut VisualTestContext, ms| {
        clock.advance_clock(std::time::Duration::from_millis(ms));
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    };
    let duration = crate::tokens::motion::PANEL_DURATION_MS;
    let width = |visual: &mut VisualTestContext| {
        visual
            .debug_bounds("left-drawer-clip")
            .expect("抽屉已挂载")
            .size
            .width
    };
    visual.simulate_keystrokes("ctrl-b");
    advance(visual, duration + 1);
    let fully_open = width(visual);
    click(visual, "left-drawer-scrim");
    advance(visual, 80);
    let leaving = width(visual);
    assert!(leaving > px(0.0) && leaving < fully_open);
    visual.simulate_keystrokes("ctrl-b");
    assert_eq!(width(visual), leaving, "反向的首帧保持相同位置");
    advance(visual, duration + 1);
    assert_eq!(width(visual), fully_open);
    window
        .update(cx, |shell, window, cx| {
            assert!(shell.left_drawer_focus.contains_focused(window, cx));
        })
        .expect("重新打开后取消待还焦");

    for widen in [true, false] {
        visual.simulate_keystrokes("escape");
        advance(visual, 80);
        assert!(width(visual) > px(0.0));
        if widen {
            visual.simulate_resize(size(px(900.0), px(600.0)));
        } else {
            window
                .update(cx, |shell, window, cx| {
                    shell.dispatch_workbench(WorkbenchAction::ToggleReduceMotion, window, cx);
                })
                .expect("退场途中开启减弱动效");
        }
        visual.run_until_parked();
        assert!(visual.debug_bounds("left-drawer-clip").is_none());
        window
            .update(cx, |shell, window, _| {
                assert!(shell.focus_handles.sidebar.is_focused(window));
            })
            .expect("直接卸载遮罩后立即还焦");
        if widen {
            visual.simulate_resize(size(px(800.0), px(600.0)));
            visual.run_until_parked();
            visual.simulate_keystrokes("ctrl-b");
            advance(visual, duration + 1);
        }
    }
}

#[gpui::test]
fn drawer_tab_wraps_in_both_directions_without_activating_background(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(800.0), px(600.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    for (open, selector, right) in [
        ("ctrl-b", "left-drawer", false),
        ("ctrl-j", "right-drawer", true),
    ] {
        visual.simulate_keystrokes(open);
        visual.run_until_parked();
        assert!(visual.debug_bounds(selector).is_some());
        let scope = window
            .update(cx, |shell, _, _| {
                if right {
                    shell.diff_focus.clone()
                } else {
                    shell.left_drawer_focus.clone()
                }
            })
            .expect("抽屉焦点范围");
        let focused = |visual: &mut VisualTestContext| {
            visual.update(|window, cx| {
                assert!(scope.contains_focused(window, cx), "焦点不得穿透抽屉");
                window.focused(cx).expect("抽屉内有焦点")
            })
        };
        visual.simulate_keystrokes("tab");
        let first = focused(visual);
        let mut stops = vec![first.clone()];
        for _ in 0..32 {
            visual.simulate_keystrokes("tab");
            let current = focused(visual);
            if current == first {
                break;
            }
            assert!(!stops.contains(&current));
            stops.push(current);
        }
        assert!(stops.len() > 1, "实际遍历抽屉子控件");
        assert_eq!(focused(visual), first);
        visual.simulate_keystrokes("shift-tab");
        assert_eq!(&focused(visual), stops.last().expect("末端停靠点"));
        for _ in 0..stops.len() * 2 {
            visual.simulate_keystrokes("tab");
            visual.run_until_parked();
            // 导入历史是真实模态入口，单独验证其激活；这里仅验证背景不可触发。
            let import_focused = !right
                && visual
                    .debug_bounds("focused-control")
                    .zip(visual.debug_bounds("sidebar-import-history"))
                    .is_some_and(|(focus, import)| import.intersects(&focus));
            if !import_focused {
                visual.simulate_keystrokes("enter space");
                visual.run_until_parked();
            }
            focused(visual);
            window
                .update(cx, |shell, _, _| {
                    assert!(!shell.state.modal_open());
                    assert!(!shell.state.overlay.palette().is_open());
                    assert!(shell.state.sidebar.visible && shell.state.inspector.visible);
                    assert_eq!(shell.state.overlay.right_drawer_open(), right);
                    assert_eq!(shell.state.overlay.left_drawer_open(), !right);
                })
                .expect("遮罩下的设置、命令面板与侧栏开关均未被激活");
        }
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.debug_bounds(selector).is_none());
    }
}

#[gpui::test]
fn intermediate_viewport_keeps_left_sidebar_docked_and_right_inspector_in_drawer(
    cx: &mut TestAppContext,
) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1000.0), px(720.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    assert!(visual.debug_bounds("sidebar-view").is_some());
    assert!(visual.debug_bounds("right-tab:0").is_none());
    click(visual, "titlebar-sidebar-toggle");
    assert!(visual.debug_bounds("sidebar-view").is_none());
    assert!(visual.debug_bounds("left-drawer").is_none());
    visual.simulate_keystrokes("ctrl-b ctrl-j");
    visual.run_until_parked();
    assert!(visual.debug_bounds("sidebar-view").is_some());
    assert!(visual.debug_bounds("left-drawer").is_none());
    assert!(visual.debug_bounds("right-drawer").is_some());
}

#[gpui::test]
fn timeline_has_sixteen_pixel_inset_before_and_after_drawer(cx: &mut TestAppContext) {
    let turns = (0..4)
        .map(|index| TurnSnapshot::new(index as u64 + 1, index, "问题", index))
        .collect();
    let rows = (0..4)
        .map(|index| {
            TimelineRow::new(index, TimelineRowKind::AssistantMessage, "助手", 3).with_subtitle(
                format!(
                    "第 {index} 行 {}",
                    "真实正文 中英混排 0123456789 ABCDEFGH ".repeat(8)
                ),
            )
        })
        .collect();
    init(cx, TimelineSnapshot::new(turns, rows, None));
    let window = cx.open_window(size(px(1280.0), px(720.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        // 验证稳定几何，避免把侧栏动画中间帧和终态正文混在一起。
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let assert_layout = |visual: &mut VisualTestContext, docked| {
        // 先完成预绘制，再推进它排队的下一帧，使用新视口尺寸断言布局。
        for _ in 0..3 {
            visual.run_until_parked();
            if visual.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
                break;
            }
        }
        visual.run_until_parked();
        let canvas = visual.debug_bounds("workbench-canvas").expect("中栏布局");
        let content = visual
            .debug_bounds("timeline-content")
            .expect("非空时间线布局");
        let row = visual.debug_bounds("timeline-row:0").expect("首行布局");
        let rail = visual.debug_bounds("timeline-rail").expect("多轮导航轨");
        let (first, text, mask) =
            crate::timeline::view::assistant_layout(0).expect("按行 ID 预绘制首条助手正文");
        let gutter = px(16.0);
        // 导航轨是右侧绝对浮层，不再扣除中栏宽度：阅读列与输入舱 content_width 同源。
        let available = canvas.right() - canvas.left() - gutter * 2.0;
        let reading_width = available.min(px(crate::tokens::layout::TRANSCRIPT_MAX_WIDTH_PX));
        let centered = (available - reading_width) / 2.0;
        assert_eq!(
            centered == px(0.0),
            docked,
            "夹具必须分别覆盖直贴留白和有居中偏移"
        );
        assert_eq!(
            first.x - canvas.left(),
            gutter + centered,
            "docked={docked} canvas={canvas:?} content={content:?} row={row:?} rail={rail:?} text={text:?} mask={mask:?}"
        );
        assert_eq!(first.x, text.left());
        assert_eq!(text.left(), row.left());
        assert!(row.top() <= first.y && text.bottom() <= row.bottom());
        assert!(mask.left() <= first.x && text.right() <= mask.right());
        assert!(mask.top() <= first.y && first.y < mask.bottom());
        // 阅读列容器铺满整个中栏（导航轨不再占位列宽），文本裁剪右缘即中栏右缘。
        assert_eq!(mask.right(), canvas.right());
        assert_eq!(content.size.width, reading_width);
        assert_eq!(row.left(), content.left());
        // 浮层仅占右侧 20px，刻度线按右缘对齐（最宽 16px）：正文右缘不越入刻度区。
        assert_eq!(rail.left(), canvas.right() - px(20.0));
        assert_eq!(rail.right(), canvas.right());
        assert!(
            content.right() <= canvas.right() - px(16.0),
            "正文不得被导航轨刻度压盖"
        );
    };
    assert_layout(visual, true);
    visual.simulate_resize(size(px(1120.0), px(720.0)));
    assert_layout(visual, true);
    // 1119px：左栏仍并排，右栏已进入抽屉，中栏宽于阅读上限。
    visual.simulate_resize(size(px(1119.0), px(720.0)));
    visual.run_until_parked();
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer),
                window,
                cx,
            );
        })
        .expect("工作台可打开抽屉");
    visual.run_until_parked();
    assert!(visual.debug_bounds("right-drawer").is_some());
    assert_layout(visual, false);
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer),
                window,
                cx,
            );
        })
        .expect("工作台可关闭抽屉");
    visual.simulate_resize(size(px(1120.0), px(720.0)));
    assert_layout(visual, true);
    assert!(visual.debug_bounds("right-drawer").is_none());
}

#[gpui::test]
fn right_drawer_and_docked_inspector_slide_with_panel_slide_and_idle_static(
    cx: &mut TestAppContext,
) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1000.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    window
        .update(cx, |shell, window, shell_cx| {
            assert!(!shell.state.reduce_motion && !shell_cx.reduce_motion());
            window.activate_window();
        })
        .expect("激活正常动效窗口");
    visual.run_until_parked();
    assert!(visual.debug_bounds("right-drawer").is_none());
    let clock = cx.executor();
    let advance = |visual: &mut VisualTestContext, ms| {
        clock.advance_clock(std::time::Duration::from_millis(ms));
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
    };
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer),
                window,
                cx,
            );
        })
        .expect("打开右抽屉");
    visual.run_until_parked();
    advance(visual, 60);
    let opening_clip = visual
        .debug_bounds("right-drawer-clip")
        .expect("右抽屉入场裁剪层");
    let opening_panel = visual.debug_bounds("right-panel").expect("右抽屉入场面板");
    let opening = opening_clip.size.width;
    assert!(
        opening_panel.left() == opening_clip.left(),
        "右抽屉面板左缘必须跟随裁剪左缘推入：panel={opening_panel:?} clip={opening_clip:?}"
    );
    assert!(
        opening_panel.size.width > opening,
        "右抽屉内层应保持恒宽：panel={opening_panel:?} clip={opening_clip:?}"
    );
    advance(visual, crate::tokens::motion::PANEL_DURATION_MS + 1);
    let opened_clip = visual
        .debug_bounds("right-drawer-clip")
        .expect("右抽屉展开");
    let opened_panel = visual.debug_bounds("right-panel").expect("右抽屉展开面板");
    let opened = opened_clip.size.width;
    assert!(
        opening > px(0.0) && opening < opened,
        "右抽屉应以 PanelSlide 推入：opening={opening:?} opened={opened:?}"
    );
    assert!(
        opening_clip.left() > opened_clip.left(),
        "入场裁剪左缘应从右向左推进：opening={opening_clip:?} opened={opened_clip:?}"
    );
    assert_eq!(opened_panel.left(), opened_clip.left());
    assert_eq!(opened_panel.size.width, opened);
    assert!(visual.debug_bounds("right-drawer").is_some());
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer),
                window,
                cx,
            );
        })
        .expect("关闭右抽屉");
    visual.run_until_parked();
    advance(visual, 80);
    assert!(visual.debug_bounds("right-drawer").is_none());
    let leaving_clip = visual
        .debug_bounds("right-drawer-clip")
        .expect("右抽屉退场裁剪层");
    let leaving_panel = visual.debug_bounds("right-panel").expect("右抽屉退场面板");
    let leaving = leaving_clip.size.width;
    assert!(
        leaving > px(0.0) && leaving < opened,
        "右抽屉退场应平滑滑出：leaving={leaving:?} opened={opened:?}"
    );
    assert!(
        leaving_panel.left() == leaving_clip.left(),
        "右抽屉退场面板左缘必须跟随裁剪左缘滑出：panel={leaving_panel:?} clip={leaving_clip:?}"
    );
    assert!(
        leaving_panel.size.width == opened_panel.size.width,
        "退场期间内层宽度保持恒定：leaving={leaving_panel:?} opened={opened_panel:?}"
    );
    assert!(leaving_clip.left() > opened_clip.left());
    advance(visual, crate::tokens::motion::PANEL_DURATION_MS + 1);
    assert!(visual.debug_bounds("right-drawer-clip").is_none());
    for _ in 0..2 {
        assert_eq!(
            visual.update(|window, cx| window.simulate_next_frame(cx)),
            0,
            "右抽屉动画收敛后空闲帧不得继续请求补帧"
        );
        visual.run_until_parked();
    }

    // 并排右栏：关闭 / 重新打开同样接入 PanelSlide。
    visual.simulate_resize(size(px(1280.0), px(720.0)));
    visual.run_until_parked();
    advance(visual, crate::tokens::motion::PANEL_DURATION_MS + 1);
    let docked_clip = visual
        .debug_bounds("inspector-dock-clip")
        .expect("并排右栏裁剪层");
    let docked_panel = visual.debug_bounds("right-panel").expect("并排右栏面板");
    let docked = docked_clip.size.width;
    assert!(docked > px(0.0));
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ToggleInspector, window, cx);
        })
        .expect("隐藏并排右栏");
    visual.run_until_parked();
    advance(visual, 80);
    let closing_clip = visual
        .debug_bounds("inspector-dock-clip")
        .expect("并排右栏收起中");
    let closing_panel = visual
        .debug_bounds("right-panel")
        .expect("并排右栏收起面板");
    let closing = closing_clip.size.width;
    assert!(
        closing < docked && closing > px(0.0),
        "并排右栏收起应平滑收窄：closing={closing:?} docked={docked:?}"
    );
    assert!(
        closing_panel.left() == closing_clip.left(),
        "并排右栏收起面板左缘必须跟随裁剪左缘右移：panel={closing_panel:?} clip={closing_clip:?}"
    );
    assert!(
        closing_panel.size.width == docked_panel.size.width,
        "并排右栏收起期间内层宽度保持恒定：closing={closing_panel:?} docked={docked_panel:?}"
    );
    assert!(closing_clip.left() > docked_clip.left());
    advance(visual, crate::tokens::motion::PANEL_DURATION_MS + 1);
    assert!(visual.debug_bounds("inspector-dock-clip").is_none());

    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ToggleInspector, window, cx);
        })
        .expect("重新打开并排右栏");
    visual.run_until_parked();
    advance(visual, 60);
    let opening_clip = visual
        .debug_bounds("inspector-dock-clip")
        .expect("并排右栏入场裁剪层");
    let opening_panel = visual
        .debug_bounds("right-panel")
        .expect("并排右栏入场面板");
    assert!(
        opening_clip.size.width > px(0.0) && opening_clip.size.width < docked,
        "并排右栏重新打开应平滑展开：opening={:?} docked={docked:?}",
        opening_clip.size.width
    );
    assert!(
        opening_panel.left() == opening_clip.left(),
        "并排右栏入场面板左缘必须跟随裁剪左缘推入：panel={opening_panel:?} clip={opening_clip:?}"
    );
    assert!(
        opening_panel.size.width == docked_panel.size.width,
        "并排右栏入场期间内层宽度保持恒定：opening={opening_panel:?} docked={docked_panel:?}"
    );
    assert!(opening_clip.left() > docked_clip.left());
    advance(visual, crate::tokens::motion::PANEL_DURATION_MS + 1);
    assert_eq!(
        visual
            .debug_bounds("inspector-dock-clip")
            .expect("并排右栏展开完成")
            .left(),
        docked_clip.left()
    );
}

/// 断言当前挂载的抽屉（左或右）只占据状态栏上方区域，底部固定项完整可见。
fn assert_drawer_above_statusbar(
    visual: &mut VisualTestContext,
    label: &str,
    width: f32,
    height: f32,
    right: bool,
) {
    let statusbar = crate::tokens::sizing::STATUSBAR_HEIGHT_PX;
    let statusbar_top = height - statusbar;
    let root_selector = if right { "right-drawer" } else { "left-drawer" };
    let clip_selector = if right {
        "right-drawer-clip"
    } else {
        "left-drawer-clip"
    };
    let root = visual
        .debug_bounds(root_selector)
        .unwrap_or_else(|| panic!("{label}: 缺少 {root_selector}"));
    assert!(
        root.top().as_f32().abs() <= 0.5,
        "{label}: {root_selector} 应贴窗口顶边：{root:?}"
    );
    assert!(
        (root.size.width.as_f32() - width).abs() <= 0.5,
        "{label}: {root_selector} 应全宽：{root:?}"
    );
    assert!(
        (root.size.height.as_f32() - statusbar_top).abs() <= 0.5
            && (root.bottom().as_f32() - statusbar_top).abs() <= 0.5,
        "{label}: {root_selector} 底边必须与状态栏顶边相接（高 = 视口高 − {statusbar}px）：{root:?}"
    );
    let clip = visual
        .debug_bounds(clip_selector)
        .unwrap_or_else(|| panic!("{label}: 缺少 {clip_selector}"));
    assert!(
        clip.bottom().as_f32() <= statusbar_top + 0.5,
        "{label}: {clip_selector} 不得侵入状态栏：{clip:?}"
    );
    let refresh = visual
        .debug_bounds("statusbar-refresh")
        .unwrap_or_else(|| panic!("{label}: 状态栏刷新入口缺失"));
    assert!(
        refresh.top().as_f32() >= statusbar_top - 0.5 && refresh.bottom().as_f32() <= height + 0.5,
        "{label}: 状态栏必须保持全宽可读：refresh={refresh:?} statusbar_top={statusbar_top}"
    );
    let scrim_selector = if right {
        "right-drawer-scrim"
    } else {
        "left-drawer-scrim"
    };
    let scrim = visual
        .debug_bounds(scrim_selector)
        .unwrap_or_else(|| panic!("{label}: 缺少 {scrim_selector}"));
    assert!(
        scrim.top().as_f32() >= root.top().as_f32() - 0.5
            && scrim.bottom().as_f32() <= statusbar_top + 0.5,
        "{label}: {scrim_selector} 必须止于状态栏上方：{scrim:?}"
    );
    if right {
        let panel = visual
            .debug_bounds("right-panel")
            .unwrap_or_else(|| panic!("{label}: 右抽屉面板缺失"));
        assert!(
            panel.top().as_f32() >= root.top().as_f32() - 0.5
                && panel.bottom().as_f32() <= statusbar_top + 0.5,
            "{label}: 右抽屉面板不得越过状态栏：panel={panel:?} root={root:?}"
        );
        assert!(
            panel.left().as_f32() >= clip.left().as_f32() - 0.5
                && panel.right().as_f32() <= width + 0.5,
            "{label}: 右抽屉面板不得越出裁切区：panel={panel:?} clip={clip:?}"
        );
    } else {
        let panel = visual
            .debug_bounds("left-drawer-panel")
            .unwrap_or_else(|| panic!("{label}: 左抽屉面板缺失"));
        assert!(
            panel.top().as_f32() >= root.top().as_f32() - 0.5
                && panel.bottom().as_f32() <= statusbar_top + 0.5,
            "{label}: 左抽屉面板不得越过状态栏：panel={panel:?} root={root:?}"
        );
        let sidebar = visual
            .debug_bounds("sidebar-view")
            .unwrap_or_else(|| panic!("{label}: 左抽屉内侧栏缺失"));
        assert!(
            sidebar.bottom().as_f32() <= statusbar_top + 0.5,
            "{label}: 抽屉内侧栏底边不得压到状态栏：sidebar={sidebar:?}"
        );
        let archived = visual
            .debug_bounds("sidebar-archived-toggle")
            .unwrap_or_else(|| panic!("{label}: 左抽屉底部「已归档」固定项缺失"));
        assert!(
            archived.size.height.as_f32() > 0.0
                && archived.top().as_f32() >= clip.top().as_f32() - 0.5
                && archived.left().as_f32() >= clip.left().as_f32() - 0.5
                && archived.right().as_f32() <= clip.right().as_f32() + 0.5
                && archived.bottom().as_f32() <= clip.bottom().as_f32() + 0.5,
            "{label}: 「已归档」必须完整落在抽屉可视范围内：archived={archived:?} clip={clip:?}"
        );
        assert!(
            archived.bottom().as_f32() <= statusbar_top + 0.5,
            "{label}: 「已归档」不得与状态栏矩形相交：archived={archived:?} statusbar_top={statusbar_top}"
        );
        let import = visual
            .debug_bounds("sidebar-import-history")
            .expect("抽屉导入历史入口必须存在");
        assert!(
            import.size.height >= px(soxu_ui::rhythm::NAV_ROW_MIN_HEIGHT_PX)
                && import.top() >= archived.bottom()
                && import.left() >= clip.left()
                && import.right() <= clip.right()
                && import.bottom().as_f32() <= statusbar_top + 0.5,
            "{label}: 导入历史必须完整位于已归档下方、状态栏上方：{import:?}"
        );
    }
}

/// 注入空快照：侧栏树才会渲染「已归档」与「导入本地历史」等底部固定项。
fn seed_sidebar_snapshot(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
    visual: &mut VisualTestContext,
) {
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: std::sync::Arc::new(soxu_protocol::StateSnapshot::default()),
                    status: crate::daemon::DaemonStatus::default(),
                },
                window,
                cx,
            );
        })
        .expect("注入侧栏快照");
    visual.run_until_parked();
}

#[gpui::test]
fn drawers_end_at_statusbar_and_keep_sidebar_footer_visible(cx: &mut TestAppContext) {
    let statusbar = crate::tokens::sizing::STATUSBAR_HEIGHT_PX;

    // 800×480 抽屉形态：左、右抽屉只占据状态栏上方区域，底部固定项完整露出。
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(800.0), px(480.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    seed_sidebar_snapshot(&window, cx, visual);
    visual.simulate_keystrokes("ctrl-b");
    visual.run_until_parked();
    assert_drawer_above_statusbar(visual, "800x480", 800.0, 480.0, false);
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("left-drawer").is_none(),
        "800x480: 左抽屉关闭后不得残留"
    );

    visual.simulate_keystrokes("ctrl-j");
    visual.run_until_parked();
    assert_drawer_above_statusbar(visual, "800x480", 800.0, 480.0, true);
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer),
                window,
                cx,
            );
        })
        .expect("关闭右抽屉");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("right-drawer").is_none(),
        "800x480: 右抽屉关闭后不得残留"
    );

    // 1280×720 并排形态：宽视口按布局策略不挂载抽屉（运行时会把已开抽屉收回并排），
    // 左栏、右栏及其底部固定项同样必须止于状态栏上沿、不与之相交。
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    seed_sidebar_snapshot(&window, cx, visual);
    let statusbar_top = 720.0 - statusbar;
    let docked = visual
        .debug_bounds("sidebar-view")
        .expect("1280x720: 宽视口并排左栏缺失");
    assert!(
        docked.bottom().as_f32() <= statusbar_top + 0.5,
        "1280x720: 并排左栏底边不得越过状态栏：{docked:?}"
    );
    for selector in ["sidebar-archived-toggle", "sidebar-import-history"] {
        let item = visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("1280x720: 并排左栏底部固定项 {selector} 缺失"));
        assert!(
            item.size.height.as_f32() > 0.0
                && item.top().as_f32() >= docked.top().as_f32() - 0.5
                && item.left().as_f32() >= docked.left().as_f32() - 0.5
                && item.right().as_f32() <= docked.right().as_f32() + 0.5
                && item.bottom().as_f32() <= statusbar_top + 0.5,
            "1280x720: {selector} 必须完整落在并排左栏内且不与该状态栏相交：item={item:?} sidebar={docked:?}"
        );
    }
    let refresh = visual
        .debug_bounds("statusbar-refresh")
        .expect("1280x720: 状态栏刷新入口缺失");
    assert!(
        refresh.top().as_f32() >= statusbar_top - 0.5 && refresh.bottom().as_f32() <= 720.5,
        "1280x720: 状态栏必须保持全宽可读：{refresh:?}"
    );
    let right_panel = visual
        .debug_bounds("right-panel")
        .expect("1280x720: 并排右栏缺失");
    assert!(
        right_panel.bottom().as_f32() <= statusbar_top + 0.5,
        "1280x720: 并排右栏底边不得越过状态栏：{right_panel:?}"
    );
    assert!(
        visual.debug_bounds("left-drawer").is_none()
            && visual.debug_bounds("right-drawer").is_none(),
        "1280x720: 并排形态不得挂载越过状态栏的抽屉"
    );
}

#[gpui::test]
fn sidebar_footer_stays_reachable_after_scroll_and_width_changes(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    cx.update(|cx| cx.set_reduce_motion(true));
    let window = cx.open_window(size(px(800.0), px(480.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let mut snapshot = tests::refresh_fixture("footer");
    let template = snapshot.projects[0].clone();
    snapshot.projects = (0..30)
        .map(|i| {
            let mut project = template.clone();
            project.project_id = format!("footer-{i:02}");
            project.name = project.project_id.clone();
            project
        })
        .collect();
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(snapshot),
                    status: DaemonStatus::default(),
                },
                window,
                cx,
            );
        })
        .expect("注入长项目树");
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-b");
    visual.run_until_parked();
    assert_drawer_above_statusbar(visual, "800x480", 800.0, 480.0, false);
    let tree = visual
        .debug_bounds("sidebar-project-tree")
        .expect("可滚动项目树");
    let footer = visual
        .debug_bounds("sidebar-import-history")
        .expect("导入入口");
    let last = visual
        .debug_bounds("sidebar-row:project:footer-29")
        .expect("末行");
    assert!(last.bottom() > tree.bottom(), "夹具必须真实溢出");
    visual.simulate_event(gpui::ScrollEvent {
        position: tree.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-2000.0))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    visual.run_until_parked();
    let last = visual
        .debug_bounds("sidebar-row:project:footer-29")
        .expect("滚动后末行");
    assert!(
        last.top() >= tree.top() && last.bottom() <= tree.bottom() + px(0.5),
        "项目树滚动到底：{last:?} / {tree:?}"
    );
    assert_eq!(visual.debug_bounds("sidebar-import-history"), Some(footer));
    click(visual, "sidebar-archived-toggle");
    window
        .update(cx, |shell, _, _| {
            assert!(shell.state.expanded.contains("archived"))
        })
        .expect("归档原动作生效");
    assert_drawer_above_statusbar(visual, "800x480", 800.0, 480.0, false);
    // 同一窗口宽窄往返，底部入口不能因缓存或切换而消失。
    visual.simulate_resize(size(px(1280.0), px(720.0)));
    visual.run_until_parked();
    assert!(visual.debug_bounds("left-drawer").is_none());
    assert!(visual.debug_bounds("sidebar-import-history").is_some());
    visual.simulate_resize(size(px(800.0), px(480.0)));
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-b");
    visual.run_until_parked();
    assert_drawer_above_statusbar(visual, "800x480", 800.0, 480.0, false);
    click(visual, "sidebar-import-history");
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell.state.overlay.modals().kind(),
                Some(crate::modals::ModalKind::Inspector)
            );
            assert!(!shell.state.import_history_open);
        })
        .expect("复用原导入历史动作");
}

#[gpui::test]
fn sidebar_expanded_inbox_and_archive_never_overflow_short_drawer(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    cx.update(|cx| cx.set_reduce_motion(true));
    let window = cx.open_window(size(px(800.0), px(480.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    window
        .update(cx, |_, _, cx| cx.set_reduce_motion(true))
        .expect("窗口开场后启用减弱动效，折叠面板静态展开");
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let mut snapshot = tests::refresh_fixture("overflow");
    snapshot.preferences.reduce_motion = true;
    let project = snapshot.projects[0].clone();
    snapshot.workspaces = (0..8)
        .map(|index| soxu_protocol::WorkspaceSummary {
            workspace_id: format!("archived-{index:02}"),
            project_id: project.project_id.clone(),
            project_name: project.name.clone(),
            display_path: "~/fixture/archived".into(),
            branch: format!("归档分支 {}", index + 1),
            isolation: soxu_protocol::WorkspaceIsolation::Local,
            agent_id: "pi".into(),
            model_id: String::new(),
            bucket: soxu_protocol::WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: true,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: chrono::Utc::now(),
        })
        .collect();
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(snapshot),
                    status: DaemonStatus::default(),
                },
                window,
                cx,
            );
            shell.dispatch_workbench(
                WorkbenchAction::ToggleTreeNode("archived".to_owned()),
                window,
                cx,
            );
        })
        .expect("注入归档工作区并展开归档区");
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-b");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            assert!(shell.state.expanded.contains("archived"), "归档区已展开");
            let rows = shell.sidebar_rows.clone();
            let palette = shell.sidebar.read(cx).displayed_palette();
            let density = shell.state.density;
            let entries: Vec<(String, String)> = (0..8)
                .map(|index| {
                    (
                        format!("inbox-{index}"),
                        format!("待处理事项 {}", index + 1),
                    )
                })
                .collect();
            shell.sidebar.update(cx, |sidebar, cx| {
                sidebar.sync(
                    &rows,
                    density,
                    palette,
                    crate::shell::chrome::SidebarInbox {
                        entries: Some(entries),
                        pending_count: 8,
                    },
                    cx,
                );
            });
        })
        .expect("注入收件箱条目");
    visual.run_until_parked();
    assert_drawer_above_statusbar(visual, "800x480", 800.0, 480.0, false);

    let top = visual
        .debug_bounds("sidebar-top-actions")
        .expect("顶部动作区");
    let header = visual.debug_bounds("sidebar-header").expect("侧栏头部");
    let tree = visual
        .debug_bounds("sidebar-project-tree")
        .expect("项目树滚动列表");
    let footer = visual
        .debug_bounds("sidebar-footer")
        .expect("侧栏底部固定区");
    let toggle = visual
        .debug_bounds("sidebar-archived-toggle")
        .expect("已归档入口");
    let archived = visual
        .debug_bounds("sidebar-archived-items")
        .expect("归档滚动列表");
    let import = visual
        .debug_bounds("sidebar-import-history")
        .expect("导入本地历史");
    let inbox = visual
        .debug_bounds("sidebar-inbox-items")
        .expect("收件箱滚动列表");
    let tolerance = px(0.5);
    let statusbar_top = px(480.0 - crate::tokens::sizing::STATUSBAR_HEIGHT_PX);

    for (label, bounds) in [
        ("顶部动作区", top),
        ("侧栏头部", header),
        ("项目树", tree),
        ("底部固定区", footer),
    ] {
        assert!(
            bounds.left() >= px(0.0) && bounds.right() <= px(800.0) + tolerance,
            "{label}横向越界：{bounds:?}"
        );
    }
    assert!(
        top.bottom() <= header.top() + tolerance,
        "顶部动作区不得压住或覆盖头部：top={top:?} header={header:?}"
    );
    assert!(
        header.bottom() <= tree.top() + tolerance,
        "头部与项目树不得重叠：header={header:?} tree={tree:?}"
    );
    assert!(
        tree.bottom() <= footer.top() + tolerance,
        "项目树与底部固定区不得重叠：tree={tree:?} footer={footer:?}"
    );
    assert!(
        footer.bottom() <= statusbar_top + tolerance,
        "底部固定区不得越过状态栏顶边：footer={footer:?} statusbar_top={statusbar_top:?}"
    );
    assert!(
        archive_and_import_inside_footer(toggle, archived, import, footer, tolerance),
        "「已归档」与「导入本地历史」必须完整落在底部固定区内：\
         toggle={toggle:?} archived={archived:?} import={import:?} footer={footer:?}"
    );
    let natural_cap = px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX * 3.0);
    assert!(
        inbox.size.height > px(0.0) && inbox.size.height < natural_cap,
        "收件箱列表必须按剩余空间自适应限高而非为 0 或撑破：{inbox:?}"
    );
    assert!(
        archived.size.height > px(0.0) && archived.size.height < natural_cap,
        "归档列表必须按剩余空间自适应限高而非为 0 或撑破：{archived:?}"
    );
    assert!(
        inbox.bottom() <= header.top() + tolerance,
        "收件箱列表不得越出顶部动作区：inbox={inbox:?} header={header:?}"
    );

    let first_inbox = visual
        .debug_bounds("sidebar-inbox-entry:0")
        .expect("首条收件箱条目");
    assert!(
        first_inbox.top() >= inbox.top() - tolerance
            && first_inbox.bottom() <= inbox.bottom() + tolerance,
        "首条收件箱条目应位于列表可视区内：entry={first_inbox:?} inbox={inbox:?}"
    );
    let last_inbox_before = visual
        .debug_bounds("sidebar-inbox-entry:7")
        .expect("末条收件箱条目");
    assert!(
        last_inbox_before.bottom() > inbox.bottom() + tolerance,
        "收件箱夹具必须真实溢出才能验证滚动可达：{last_inbox_before:?} / {inbox:?}"
    );
    visual.simulate_event(gpui::ScrollEvent {
        position: inbox.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-2000.0))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    visual.run_until_parked();
    let inbox_after = visual
        .debug_bounds("sidebar-inbox-items")
        .expect("滚动后的收件箱列表");
    let last_inbox_after = visual
        .debug_bounds("sidebar-inbox-entry:7")
        .expect("滚动后的末条收件箱条目");
    assert!(
        last_inbox_after.top() >= inbox_after.top() - tolerance
            && last_inbox_after.bottom() <= inbox_after.bottom() + tolerance,
        "收件箱滚动到底后末条必须完整可达：entry={last_inbox_after:?} inbox={inbox_after:?}"
    );

    let first_archived = visual
        .debug_bounds("sidebar-row:archived-workspace:archived-00")
        .expect("首条归档行");
    assert!(
        first_archived.top() >= archived.top() - tolerance
            && first_archived.bottom() <= archived.bottom() + tolerance,
        "首条归档行应位于列表可视区内：row={first_archived:?} list={archived:?}"
    );
    let last_archived_before = visual
        .debug_bounds("sidebar-row:archived-workspace:archived-07")
        .expect("末条归档行");
    assert!(
        last_archived_before.bottom() > archived.bottom() + tolerance,
        "归档夹具必须真实溢出才能验证滚动可达：{last_archived_before:?} / {archived:?}"
    );
    visual.simulate_event(gpui::ScrollEvent {
        position: archived.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-2000.0))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    visual.run_until_parked();
    let archived_after = visual
        .debug_bounds("sidebar-archived-items")
        .expect("滚动后的归档列表");
    let last_archived_after = visual
        .debug_bounds("sidebar-row:archived-workspace:archived-07")
        .expect("滚动后的末条归档行");
    assert!(
        last_archived_after.top() >= archived_after.top() - tolerance
            && last_archived_after.bottom() <= archived_after.bottom() + tolerance,
        "归档列表滚动到底后末条必须完整可达：row={last_archived_after:?} list={archived_after:?}"
    );
    assert_drawer_above_statusbar(visual, "800x480", 800.0, 480.0, false);
}

fn archive_and_import_inside_footer(
    toggle: gpui::Bounds<gpui::Pixels>,
    archived: gpui::Bounds<gpui::Pixels>,
    import: gpui::Bounds<gpui::Pixels>,
    footer: gpui::Bounds<gpui::Pixels>,
    tolerance: gpui::Pixels,
) -> bool {
    toggle.top() >= footer.top() - tolerance
        && toggle.bottom() <= import.top() + tolerance
        && archived.top() >= toggle.top() - tolerance
        && archived.bottom() <= toggle.bottom() + tolerance
        && import.top() >= toggle.top() - tolerance
        && import.bottom() <= footer.bottom() + tolerance
        && import.size.height > px(0.0)
}
