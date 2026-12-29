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
        assert_eq!(drawer.size, size(px(800.0), px(height)));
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
            visual.simulate_keystrokes("tab enter space");
            visual.run_until_parked();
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
