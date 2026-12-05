use super::*;
use crate::daemon::WorkerRequest;
use crate::right_panel::{DiffFile, DiffLoadState, RightPanelTab};
use crate::timeline::model::{TimelineRow, TimelineRowKind, TurnSnapshot};
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use soxu_protocol::{
    DaemonEvent, DaemonFeatureSet, EventEnvelope, GitPathChange, GitPathChangeKind,
    OpenPtyResponse, PtyCommandResult, PtyEvent, PtyOutputChunk, PtySessionId, PtySessionSnapshot,
    PtySessionState, PtySize,
};

fn init(cx: &mut TestAppContext, timeline: TimelineSnapshot) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(timeline));
    });
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual
        .debug_bounds(selector)
        .expect("真实布局中存在操作目标");
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.run_until_parked();
}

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
        let available = rail.left() - canvas.left() - gutter * 2.0;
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
        assert_eq!(mask.right(), rail.left());
        assert_eq!(content.size.width, reading_width);
        assert_eq!(row.left(), content.left());
        assert!(row.right() <= rail.left(), "正文不得越过导航轨");
        assert_eq!(rail.right(), canvas.right());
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
fn right_filter_accepts_chinese_and_does_not_repaint_siblings(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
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
        (RightPanelTab::Files, "right-tab:1", "files-filter"),
        (RightPanelTab::Scripts, "right-tab:2", "scripts-filter"),
    ] {
        click(visual, tab_selector);
        let (field, root) = window
            .update(cx, |shell, _, _| {
                let field = match tab {
                    RightPanelTab::Diff => &shell.diff_filter_field,
                    RightPanelTab::Files => &shell.file_filter_field,
                    RightPanelTab::Scripts => &shell.scripts_filter_field,
                    RightPanelTab::Terminal => unreachable!(),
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

#[gpui::test]
fn terminal_opens_once_in_drawer_after_hiding_docked_panel(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let (connection, mut request) = DaemonConnection::recording();
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-j");
    visual.run_until_parked();
    assert!(visual.debug_bounds("right-tab:3").is_none());
    visual.simulate_resize(size(px(1000.0), px(720.0)));
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-j");
    visual.run_until_parked();
    assert!(visual.debug_bounds("right-drawer").is_some());
    window
        .update(cx, |shell, _, _| shell.connection = Some(connection))
        .expect("隔离记录连接");
    click(visual, "right-tab:3");
    assert!(visual.debug_bounds("terminal-guide").is_some());
    assert!(request().is_none());
    click(visual, "right-tab:0");
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(pty_workspace(true, false, "w")),
                    status: DaemonStatus::default(),
                },
                window,
                cx,
            );
            shell.dispatch_workbench(
                WorkbenchAction::RevealWorkspace {
                    project_id: "p".into(),
                    workspace_id: "w".into(),
                },
                window,
                cx,
            );
            shell.apply_daemon_update(DaemonUpdate::Status(online_pty()), window, cx);
        })
        .expect("抽屉打开后选择工作区并完成握手");
    click(visual, "right-tab:3");
    assert!(matches!(request().expect("抽屉内必须打开终端").operation,
        WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::OpenPty(args) if args.workspace_id == "w")));
    click(visual, "right-tab:3");
    assert!(request().is_none(), "在途打开请求不得重复");
}

fn pty_workspace(registered: bool, historical: bool, id: &str) -> StateSnapshot {
    let mut snapshot = tests::refresh_fixture("pty-history");
    if historical {
        snapshot.sessions[0].target = soxu_protocol::SessionTarget::Workspace {
            workspace_id: id.into(),
        };
    } else {
        snapshot.sessions.clear();
    }
    if registered {
        snapshot.workspaces.push(soxu_protocol::WorkspaceSummary {
            workspace_id: id.into(),
            project_id: "p".into(),
            project_name: "项目".into(),
            display_path: "fixture".into(),
            branch: "main".into(),
            isolation: soxu_protocol::WorkspaceIsolation::Local,
            agent_id: "pi".into(),
            model_id: String::new(),
            bucket: soxu_protocol::WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: Utc::now(),
        });
    }
    snapshot
}

#[gpui::test]
fn historical_workspace_tab_cannot_authorize_terminal(cx: &mut TestAppContext) {
    for removed in [false, true] {
        init(cx, TimelineSnapshot::default());
        let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        let (connection, mut request) = DaemonConnection::recording();
        window
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(pty_workspace(true, true, "w")),
                        status: online_pty(),
                    },
                    window,
                    cx,
                );
                if removed {
                    shell.dispatch_workbench(
                        WorkbenchAction::RevealWorkspace {
                            project_id: "p".into(),
                            workspace_id: "w".into(),
                        },
                        window,
                        cx,
                    );
                    shell.apply_daemon_update(
                        DaemonUpdate::Snapshot {
                            snapshot: Arc::new(pty_workspace(false, true, "w")),
                            status: online_pty(),
                        },
                        window,
                        cx,
                    );
                }
                assert_eq!(shell.state.tabs.active_id(), Some("pty-history"));
                assert!(shell.state.active_workspace().is_none());
                assert_eq!(shell.terminal_gate(), TerminalGate::Workspace);
            })
            .expect("历史会话保留而工作区未选中");
        visual.run_until_parked();
        click(visual, "right-tab:3");
        assert!(visual.debug_bounds("terminal-guide").is_some());
        assert!(visual.debug_bounds("terminal-output-scroll").is_none());
        assert!(request().is_none());
    }
}

fn online_pty() -> DaemonStatus {
    DaemonStatus {
        state: ConnectionState::Online,
        capabilities: Some(DaemonFeatureSet::from_features([
            DaemonFeature::ControlledPty,
        ])),
        ..DaemonStatus::default()
    }
}

#[gpui::test]
fn terminal_tab_explains_missing_requirements_and_renders_pty_echo(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let (connection, mut request) = DaemonConnection::recording();
    window
        .update(cx, |shell, _, _| shell.connection = Some(connection))
        .expect("隔离记录连接");
    visual.run_until_parked();
    click(visual, "right-tab:3");
    assert!(visual.debug_bounds("terminal-guide").is_some());
    assert!(visual.debug_bounds("terminal-output-scroll").is_none());
    assert!(request().is_none());
    window
        .update(cx, |shell, window, cx| {
            assert_eq!(shell.state.right_panel.active, RightPanelTab::Terminal);
            assert!(shell.state.right_panel.terminal.active_pty_id().is_none());
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(pty_workspace(true, false, "workspace-fixture")),
                    status: DaemonStatus::default(),
                },
                window,
                cx,
            );
            shell.dispatch_workbench(
                WorkbenchAction::RevealWorkspace {
                    project_id: "project-fixture".into(),
                    workspace_id: "workspace-fixture".into(),
                },
                window,
                cx,
            );
            shell.apply_daemon_update(
                DaemonUpdate::Status(DaemonStatus {
                    state: ConnectionState::Online,
                    ..DaemonStatus::default()
                }),
                window,
                cx,
            );
        })
        .expect("选择工作区但尚未协商终端");
    visual.run_until_parked();
    assert!(visual.debug_bounds("terminal-guide").is_some());
    assert!(request().is_none());
    let online = DaemonStatus {
        state: ConnectionState::Online,
        capabilities: Some(DaemonFeatureSet::from_features([
            DaemonFeature::ControlledPty,
        ])),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(DaemonUpdate::Status(online.clone()), window, cx)
        })
        .expect("能力协商完成");
    visual.run_until_parked();
    let opening = request().expect("允许路径必须实际请求 OpenPty");
    assert!(
        matches!(opening.operation, WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::OpenPty(args) if args.workspace_id == "workspace-fixture"))
    );
    let pty_id = PtySessionId::try_from("pty-fixture".to_owned()).expect("合法 PTY ID");
    let session = PtySessionSnapshot {
        pty_id: pty_id.clone(),
        workspace_id: "workspace-fixture".into(),
        size: PtySize::new(80, 24).expect("合法尺寸"),
        state: PtySessionState::Running,
        exit: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: opening.request_id,
                    outcome: RequestOutcome::Ok(Box::new(RpcResultData::ControlledPty(
                        PtyCommandResult::Opened(OpenPtyResponse { session }),
                    ))),
                },
                window,
                cx,
            );
            let echo = PtyOutputChunk::split_output(&pty_id, 0, "受控终端回显");
            shell.apply_daemon_update(
                DaemonUpdate::Events {
                    events: echo
                        .into_iter()
                        .map(|chunk| {
                            EventEnvelope::new(1, DaemonEvent::PtyActivity(PtyEvent::Output(chunk)))
                        })
                        .collect(),
                    status: online,
                },
                window,
                cx,
            );
        })
        .expect("类型化回包与回显进入真实窗口");
    visual.run_until_parked();
    assert!(visual.debug_bounds("terminal-guide").is_none());
    let output = visual
        .debug_bounds("terminal-output-scroll")
        .expect("终端输出区已挂载");
    let echo = visual
        .debug_bounds("terminal-line:受控终端回显")
        .expect("回显节点已绘制并具有可访问名称");
    assert!(echo.top() >= output.top() && echo.bottom() <= output.bottom());
    let (text, glyphs, mask) = crate::right_panel::terminal_text_layouts()
        .into_iter()
        .find(|(text, _, _)| text == "受控终端回显")
        .expect("实际文本元素必须在终端输出区完成预绘制");
    assert_eq!(text, "受控终端回显");
    assert!(glyphs.size.width > px(0.0) && glyphs.size.height > px(0.0));
    assert!(echo.left() <= glyphs.left() && glyphs.right() <= echo.right());
    assert!(echo.top() <= glyphs.top() && glyphs.bottom() <= echo.bottom());
    assert!(mask.left() <= glyphs.left() && glyphs.right() <= mask.right());
    assert!(mask.top() <= glyphs.top() && glyphs.bottom() <= mask.bottom());
    window
        .update(cx, |shell, _, _| {
            let terminal = &shell.state.right_panel.terminal;
            assert!(terminal.accepts_input());
            assert_eq!(
                terminal.active().map(|view| view.buffer.text()),
                Some("受控终端回显")
            );
        })
        .expect("终端接收回显");
    while let Some(outgoing) = request() {
        assert!(
            matches!(outgoing.operation, WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::ResizePty(_)))
        );
    }
    let terminal_focus = window
        .update(cx, |shell, _, cx| {
            shell.right_panel.read(cx).terminal_focus().clone()
        })
        .expect("取终端焦点句柄用于断言");
    click(visual, "terminal-output-scroll");
    assert!(visual.update(|window, _| terminal_focus.is_focused(window)));
    for (key, expected) in [("r", "r"), ("space", " "), ("enter", "\r"), ("tab", "\t")] {
        visual.simulate_keystrokes(key);
        let written = request().unwrap_or_else(|| panic!("{key} 未发送 PTY 输入"));
        assert!(matches!(written.operation, WorkerRequest::Rpc(command)
            if matches!(command.as_ref(), RpcCommand::WritePty(args)
                if args.pty_id == pty_id && args.data.as_str() == expected)));
    }
    visual.simulate_keystrokes("ctrl-l");
    visual.run_until_parked();
    assert!(visual.debug_bounds("terminal-line:受控终端回显").is_none());
    window
        .update(cx, |shell, _, _| {
            let terminal = &shell.state.right_panel.terminal;
            assert!(terminal.accepts_input());
            assert!(
                terminal
                    .active()
                    .is_some_and(|view| view.buffer.text().is_empty())
            );
        })
        .expect("Ctrl+L 清空本地缓冲并保持连接");
    assert!(request().is_none(), "本地清屏不发送 PTY 输入");

    visual.simulate_keystrokes("escape");
    window
        .update(cx, |shell, window, _| {
            assert!(shell.diff_focus.is_focused(window))
        })
        .expect("Esc 返回检视器");
    assert!(request().is_none(), "Esc 不发送 PTY 输入");
    for _ in 0..32 {
        visual.simulate_keystrokes("tab");
        assert!(request().is_none(), "进入终端前 Tab 只导航焦点");
        if visual.update(|window, _| terminal_focus.is_focused(window)) {
            break;
        }
    }
    assert!(
        visual.update(|window, _| terminal_focus.is_focused(window)),
        "Tab 遍历必须能进入终端"
    );
    visual.simulate_keystrokes("tab");
    let written = request().expect("进入终端后 Tab 应发送补全");
    assert!(matches!(written.operation, WorkerRequest::Rpc(command)
        if matches!(command.as_ref(), RpcCommand::WritePty(args) if args.pty_id == pty_id && args.data.as_str() == "\t")));
}

#[gpui::test]
fn terminal_focus_returns_to_visible_control_when_input_disappears(cx: &mut TestAppContext) {
    enum Change {
        Offline,
        CapabilityLost,
        WorkspaceRemoved,
        CycleTab,
        ProcessExited,
        HideInspector,
    }

    for change in [
        Change::Offline,
        Change::CapabilityLost,
        Change::WorkspaceRemoved,
        Change::CycleTab,
        Change::ProcessExited,
        Change::HideInspector,
    ] {
        init(cx, TimelineSnapshot::default());
        let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        let (connection, mut request) = DaemonConnection::recording();
        window
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(pty_workspace(true, false, "w")),
                        status: online_pty(),
                    },
                    window,
                    cx,
                );
                shell.dispatch_workbench(
                    WorkbenchAction::RevealWorkspace {
                        project_id: "p".into(),
                        workspace_id: "w".into(),
                    },
                    window,
                    cx,
                );
            })
            .expect("注册并选择有效工作区");
        visual.run_until_parked();
        click(visual, "right-tab:3");
        let opening = request().expect("打开终端请求");
        assert!(
            matches!(opening.operation, WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::OpenPty(_)))
        );
        let pty_id = PtySessionId::try_from("pty-focus-fixture".to_owned()).expect("合法 PTY ID");
        window
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(
                    DaemonUpdate::Response {
                        request_id: opening.request_id,
                        outcome: RequestOutcome::Ok(Box::new(RpcResultData::ControlledPty(
                            PtyCommandResult::Opened(OpenPtyResponse {
                                session: PtySessionSnapshot {
                                    pty_id: pty_id.clone(),
                                    workspace_id: "w".into(),
                                    state: PtySessionState::Running,
                                    size: PtySize::new(80, 24).expect("合法尺寸"),
                                    exit: None,
                                    created_at: Utc::now(),
                                    updated_at: Utc::now(),
                                },
                            }),
                        ))),
                    },
                    window,
                    cx,
                );
            })
            .expect("终端运行中");
        visual.run_until_parked();
        click(visual, "terminal-output-scroll");
        let (terminal, expected) = window
            .update(cx, |shell, window, cx| {
                let input = shell.right_panel.read(cx).terminal_focus().clone();
                assert!(input.is_focused(window));
                let expected = if matches!(change, Change::HideInspector) {
                    shell.focus_handles.inspector.clone()
                } else {
                    shell.diff_focus.clone()
                };
                match change {
                    Change::Offline => shell.apply_daemon_update(
                        DaemonUpdate::Status(DaemonStatus::offline()),
                        window,
                        cx,
                    ),
                    Change::CapabilityLost => shell.apply_daemon_update(
                        DaemonUpdate::Status(DaemonStatus {
                            capabilities: None,
                            ..online_pty()
                        }),
                        window,
                        cx,
                    ),
                    Change::WorkspaceRemoved => shell.apply_daemon_update(
                        DaemonUpdate::Snapshot {
                            snapshot: Arc::new(pty_workspace(false, false, "w")),
                            status: online_pty(),
                        },
                        window,
                        cx,
                    ),
                    Change::CycleTab => {
                        shell.dispatch_workbench(WorkbenchAction::CycleRightPanelTab(1), window, cx)
                    }
                    Change::ProcessExited => shell.apply_daemon_update(
                        DaemonUpdate::Events {
                            events: vec![EventEnvelope::new(
                                1,
                                DaemonEvent::PtyActivity(PtyEvent::Exited {
                                    pty_id,
                                    exit: soxu_protocol::PtyExitStatus {
                                        exit_code: Some(0),
                                        exit_signal: None,
                                    },
                                    last_sequence: 0,
                                }),
                            )],
                            status: online_pty(),
                        },
                        window,
                        cx,
                    ),
                    Change::HideInspector => {
                        shell.dispatch_workbench(WorkbenchAction::ToggleInspector, window, cx)
                    }
                }
                (input, expected)
            })
            .expect("从实际运行并聚焦的终端切换状态");
        visual.run_until_parked();
        assert!(visual.update(|window, _| expected.is_focused(window)));
        assert!(visual.update(|window, cx| expected.contains_focused(window, cx)));
        visual.simulate_keystrokes("escape tab");
        visual.run_until_parked();
        assert!(visual.update(|window, cx| window.focused(cx).is_some()));
        assert!(
            !visual.update(|window, _| terminal.is_focused(window) || expected.is_focused(window))
        );
        while let Some(outgoing) = request() {
            assert!(
                !matches!(outgoing.operation, WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::WritePty(_)))
            );
        }
    }
}

#[gpui::test]
fn drawer_filters_share_escape_and_scripts_select_visible_rows(cx: &mut TestAppContext) {
    use crate::right_panel::{FileTree, ScriptsLoadState};
    use gpui::EntityInputHandler;
    use soxu_protocol::{
        ManagedScriptEntry, ScriptArgumentPolicy, ScriptEnvPolicy, ScriptFixedArguments, ScriptId,
        ScriptManifestListing, ScriptProgram, ScriptRiskLevel, ScriptWorkdirPolicy,
    };
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1000.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-j");
    visual.run_until_parked();
    click(visual, "right-tab:1");
    window
        .update(cx, |shell, _, cx| {
            shell.state.right_panel.files = FileTree::from_paths(["中文.rs", "other.rs"]);
            shell.publish_right_panel(cx);
        })
        .expect("文件清单夹具");
    visual.run_until_parked();
    assert!(visual.debug_bounds("file-row:other.rs").is_some());
    click(visual, "files-filter");
    window
        .update(cx, |shell, _, cx| {
            assert!(shell.file_filter_field.read(cx).is_empty())
        })
        .expect("初值为空");
    visual.simulate_input("中文");
    visual.run_until_parked();
    assert!(visual.debug_bounds("file-row:中文.rs").is_some());
    assert!(visual.debug_bounds("file-row:other.rs").is_none());
    let field = window
        .update(cx, |shell, _, _| shell.file_filter_field.clone())
        .expect("文件输入框");
    field.update_in(visual, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, "预编辑", None, window, cx)
    });
    visual.simulate_keystrokes("escape");
    assert!(field.read_with(visual, |field, _| !field.is_composing()
        && field.text() == "中文"));
    visual.simulate_keystrokes("escape");
    assert!(field.read_with(visual, |field, _| field.is_empty()));
    assert!(visual.debug_bounds("file-row:other.rs").is_some());
    visual.simulate_keystrokes("escape");
    assert!(visual.debug_bounds("right-drawer").is_some());
    visual.simulate_keystrokes("escape");
    assert!(visual.debug_bounds("right-drawer").is_none());
    visual.simulate_keystrokes("ctrl-j");
    visual.run_until_parked();
    click(visual, "right-tab:2");
    window
        .update(cx, |shell, _, cx| {
            let scripts = &mut shell.state.right_panel.scripts;
            scripts.begin_list(Some("fixture".into()));
            assert!(
                scripts.apply_listing(
                    "fixture",
                    &ScriptManifestListing {
                        workspace_id: "w".into(),
                        manifest_file: "paseo.json".into(),
                        scripts: ["first", "middle", "last"]
                            .into_iter()
                            .enumerate()
                            .map(|(index, id)| ManagedScriptEntry {
                                script_id: ScriptId::try_from(id.to_owned()).expect("合法脚本 ID"),
                                display_name: if index == 1 {
                                    "中文任务".into()
                                } else {
                                    id.into()
                                },
                                description: None,
                                program: ScriptProgram::try_from("cargo".to_owned())
                                    .expect("合法程序"),
                                argument_policy: ScriptArgumentPolicy {
                                    fixed_arguments: ScriptFixedArguments::try_from(Vec::new())
                                        .expect("空参数"),
                                    accepts_user_arguments: false,
                                    max_user_arguments: 0,
                                    max_user_argument_bytes: 1
                                },
                                workdir: ScriptWorkdirPolicy::WorkspaceRoot,
                                env_policy: ScriptEnvPolicy::default(),
                                risk: ScriptRiskLevel::Low,
                                service: false,
                                timeout_seconds: Some(60),
                            })
                            .collect(),
                    }
                )
            );
            assert_eq!(scripts.load, ScriptsLoadState::Ready);
            shell.publish_right_panel(cx);
        })
        .expect("脚本清单夹具");
    visual.run_until_parked();
    window
        .update(cx, |shell, window, cx| shell.diff_focus.focus(window, cx))
        .expect("从检视器进入");
    visual.simulate_keystrokes("/");
    let field = window
        .update(cx, |shell, _, _| shell.scripts_filter_field.clone())
        .expect("脚本输入框");
    assert!(field.read_with(visual, |field, _| field.is_empty()));
    visual.simulate_input("中文");
    visual.simulate_keystrokes("down down up");
    assert!(visual.debug_bounds("script-row:1").is_some());
    assert!(visual.debug_bounds("script-row:0").is_none());
    window
        .update(cx, |shell, _, _| {
            assert_eq!(shell.state.right_panel.scripts.selected, Some(1))
        })
        .expect("只选可见项");
    visual.simulate_keystrokes("ctrl-a backspace down");
    assert!(field.read_with(visual, |field, _| field.is_empty()));
    assert!(visual.debug_bounds("script-row:0").is_some());
    window
        .update(cx, |shell, _, _| {
            assert_eq!(shell.state.right_panel.scripts.selected, Some(1))
        })
        .expect("清空后恢复全量导航");
}

#[gpui::test]
fn files_scroll_restores_both_anchors_after_tab_and_drawer_round_trips(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    click(visual, "right-tab:1");
    window
        .update(cx, |shell, _, cx| {
            let paths = (0..100)
                .map(|index| format!("{index:03}.rs"))
                .collect::<Vec<_>>();
            shell.state.right_panel.files =
                crate::right_panel::FileTree::from_paths(paths.iter().map(String::as_str));
            shell.publish_right_panel(cx);
        })
        .expect("长文件树");
    visual.run_until_parked();
    let current_scroll = |cx: &mut TestAppContext| {
        window
            .update(cx, |shell, _, cx| shell.right_panel.read(cx).files_scroll())
            .expect("当前 Files 滚动句柄")
    };
    let set_anchor = |cx: &mut TestAppContext, offset| {
        window
            .update(cx, |shell, _, cx| {
                shell
                    .right_panel
                    .read(cx)
                    .files_scroll()
                    .set_offset(gpui::point(px(0.0), offset));
                shell.right_panel.update(cx, |_, cx| cx.notify());
            })
            .expect("滚动当前挂载的 Files 页面");
    };
    let assert_tab_return = |visual: &mut VisualTestContext| {
        click(visual, "right-tab:2");
        click(visual, "right-tab:1");
        assert!(visual.debug_bounds("files-filter").is_some());
    };
    let docked = current_scroll(cx);
    assert!(docked.max_offset().y > px(40.0));
    let docked_anchor = px(12.0) - docked.max_offset().y;
    set_anchor(cx, docked_anchor);
    visual.run_until_parked();
    assert_tab_return(visual);
    assert_eq!(current_scroll(cx).offset().y, docked_anchor);
    let drawer_anchor = px(-180.0);
    assert_ne!(drawer_anchor, docked_anchor);
    for round in 0..3 {
        visual.simulate_resize(size(px(1000.0), px(960.0)));
        visual.run_until_parked();
        visual.simulate_keystrokes("ctrl-j");
        visual.run_until_parked();
        assert!(visual.debug_bounds("right-drawer").is_some());
        let drawer = current_scroll(cx);
        assert_ne!(drawer.bounds().size.height, docked.bounds().size.height);
        assert!(drawer.max_offset().y > -drawer_anchor);
        if round == 0 {
            set_anchor(cx, drawer_anchor);
            visual.run_until_parked();
        }
        assert_eq!(
            current_scroll(cx).offset().y,
            drawer_anchor,
            "重新打开抽屉时恢复自己的非零锚点"
        );
        assert_tab_return(visual);
        assert_eq!(current_scroll(cx).offset().y, drawer_anchor);
        assert_eq!(docked.offset().y, docked_anchor);
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.debug_bounds("right-drawer").is_none());
        visual.simulate_resize(size(px(1280.0), px(720.0)));
        visual.run_until_parked();
        assert_tab_return(visual);
        assert_eq!(
            current_scroll(cx).offset().y,
            docked_anchor,
            "切回并排时恢复自己的非零锚点"
        );
        assert_eq!(drawer.offset().y, drawer_anchor);
    }
}
