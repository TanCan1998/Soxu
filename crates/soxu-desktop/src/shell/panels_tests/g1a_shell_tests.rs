//! #384 G1-A：真实宿主窗口下的断点布局、别名命令、底栏/标题栏与退场收束回归。

use super::*;
use crate::daemon::{ConnectionState, DaemonStatus, DaemonUpdate, SnapshotCounts};
use crate::layout::chrome;
use crate::modals::ModalKind;
use crate::ui::views::WorkbenchHost;
use gpui::{Bounds, point};

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..4 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

fn open_shell(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> gpui::WindowHandle<WorkbenchShell> {
    init(cx, TimelineSnapshot::default());
    cx.update(|app| app.set_reduce_motion(true));
    cx.open_window(size(px(width), px(height)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    })
}

#[gpui::test]
fn tool_dock_expands_within_viewport_and_keeps_controls_visible(cx: &mut TestAppContext) {
    let handle = open_shell(cx, 800.0, 480.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    for (width, height) in [(800.0_f32, 480.0_f32), (1280.0, 720.0)] {
        visual.simulate_resize(size(px(width), px(height)));
        visual.run_until_parked();
        if visual.debug_bounds("topbar-tools-menu").is_none() {
            click(visual, "titlebar-tools");
            draw(visual);
        }
        let panel = visual
            .debug_bounds("topbar-tools-menu")
            .unwrap_or_else(|| panic!("{width}: 工具坞面板应展开"));
        let controls = Bounds {
            origin: point(px(width - chrome::WINDOW_CONTROL_CLUSTER_WIDTH_PX), px(0.0)),
            size: size(
                px(chrome::WINDOW_CONTROL_CLUSTER_WIDTH_PX),
                px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX),
            ),
        };
        assert!(
            panel.origin.x >= px(0.0) && panel.right() <= px(width),
            "{width}: 工具坞横向越界 {panel:?}"
        );
        assert!(
            panel.origin.y >= px(0.0) && panel.bottom() <= px(height),
            "{width}: 工具坞纵向越界 {panel:?}"
        );
        assert!(
            !panel.intersects(&controls),
            "{width}: 工具坞覆盖窗口控制簇 {panel:?} / {controls:?}"
        );
        for selector in [
            "dock-entry-route",
            "dock-schedule-entry",
            "dock-entry-pair",
            "dock-entry-history",
            "dock-entry-commit",
        ] {
            let bounds = visual
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{width}: {selector} 未布局"));
            assert!(
                bounds.origin.x >= px(0.0) && bounds.right() <= px(width),
                "{width}: {selector} 被视口裁切 {bounds:?}"
            );
        }
        if width >= 1024.0 {
            assert!(
                panel.origin.y < px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX),
                "{width}: 宽屏工具坞应在标题栏同一行向左横展 {panel:?}"
            );
            assert!(
                panel.bottom() <= px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX + 0.5),
                "{width}: 宽屏工具坞横展总高不得超过标题栏，绝不向下压盖 TabStrip {panel:?}"
            );
            let trigger_right = px(width
                - chrome::WINDOW_CONTROL_CLUSTER_WIDTH_PX
                - chrome::DOCK_TO_CONTROLS_GAP_PX
                - 1.0);
            assert!(
                panel.right() <= trigger_right + px(2.0) && panel.origin.x < trigger_right,
                "{width}: 宽屏工具坞应锚定在触发键右缘并向左展开 {panel:?}"
            );
        } else {
            assert!(
                panel.origin.y >= px(40.0),
                "{width}: 窄屏工具坞应转为触发键下方浮层 {panel:?}"
            );
        }
    }
}

#[gpui::test]
fn tool_dock_trigger_is_keyboard_reachable_and_escape_closes(cx: &mut TestAppContext) {
    let handle = open_shell(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    let mut focused = false;
    for _ in 0..120 {
        if visual.debug_bounds("dock-trigger-focused").is_some() {
            focused = true;
            break;
        }
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
    }
    assert!(focused, "Tab 应到达工具坞触发键");
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert!(
        visual.debug_bounds("topbar-tools-menu").is_some(),
        "Enter 应展开工具坞面板"
    );
    visual.simulate_keystrokes("escape");
    draw(visual);
    assert!(
        visual.debug_bounds("topbar-tools-menu").is_none(),
        "Esc 应收起工具坞面板"
    );
}

#[gpui::test]
fn titlebar_search_trigger_is_not_clipped_at_800x480(cx: &mut TestAppContext) {
    for (width, height) in [(800.0_f32, 480.0_f32), (1280.0, 720.0)] {
        let handle = open_shell(cx, width, height);
        let visual = VisualTestContext::from_window(*handle, cx).into_mut();
        visual.run_until_parked();
        handle
            .update(cx, |shell, window, cx| {
                shell.focus_handles.search_trigger.focus(window, cx);
            })
            .expect("聚焦搜索触发键以暴露真实布局");
        visual.run_until_parked();
        let slot = visual.debug_bounds("titlebar-search-slot").expect("搜索槽");
        let trigger = visual.debug_bounds("focused-control").expect("搜索触发键");
        assert!(
            trigger.origin.x >= slot.origin.x - px(0.5)
                && trigger.right() <= slot.right() + px(0.5),
            "{width}: 搜索触发键被搜索槽裁切 {trigger:?} / {slot:?}"
        );
        assert_eq!(
            trigger.size.height,
            px(32.0),
            "{width}: 标题栏搜索触发条必须为 32px 中等高度"
        );
        assert!(
            trigger.size.width >= slot.size.width - px(2.0),
            "{width}: 搜索触发条应撑满槽宽 {trigger:?} / {slot:?}"
        );
        assert!(
            slot.origin.x >= px(0.0) && slot.right() <= px(width),
            "{width}: 搜索槽越界 {slot:?}"
        );
    }
}

#[gpui::test]
fn statusbar_hides_duplicate_counts_when_online(cx: &mut TestAppContext) {
    let handle = open_shell(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("statusbar-counts").is_some(),
        "离线时单独显示统计计数"
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Status(DaemonStatus {
                    state: ConnectionState::Online,
                    daemon_version: Some("0.1.0".to_owned()),
                    counts: SnapshotCounts {
                        projects: 2,
                        workspaces: 3,
                        sessions: 4,
                        pending_approvals: 1,
                    },
                    ..DaemonStatus::default()
                }),
                window,
                cx,
            );
        })
        .expect("切到在线状态");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("statusbar-counts").is_none(),
        "在线主文案已含计数，底栏不得再重复一组"
    );
}

#[gpui::test]
fn command_palette_aliases_reach_real_host_actions(cx: &mut TestAppContext) {
    #[derive(Clone, Copy, Debug)]
    enum Target {
        Settings,
        Theme,
        Pair,
        Schedule,
    }
    let cases = [
        ("set", "cmd.settings", Target::Settings),
        ("settings", "cmd.settings", Target::Settings),
        ("设置", "cmd.settings", Target::Settings),
        ("theme", "cmd.toggle-theme", Target::Theme),
        ("主题", "cmd.toggle-theme", Target::Theme),
        ("pair", "sug.pair-mobile", Target::Pair),
        ("配对", "sug.pair-mobile", Target::Pair),
        ("schedule", "sug.schedules", Target::Schedule),
        ("调度", "sug.schedules", Target::Schedule),
    ];
    for (query, item_id, target) in cases {
        let handle = open_shell(cx, 1280.0, 720.0);
        let visual = VisualTestContext::from_window(*handle, cx).into_mut();
        visual.run_until_parked();
        let before_theme = handle
            .update(cx, |shell, _, _| shell.state.theme)
            .expect("初始主题");
        visual.simulate_keystrokes("ctrl-k");
        draw(visual);
        visual.simulate_input(query);
        handle
            .update(cx, |shell, _, cx| shell.tick(cx))
            .expect("推进搜索防抖");
        visual.run_until_parked();
        handle
            .update(cx, |shell, _, _| {
                let palette = shell.state.overlay.palette();
                assert!(palette.is_open(), "{query}: 命令面板应保持打开");
                assert_eq!(
                    palette.active_id(),
                    Some(item_id),
                    "{query}: 应先选中目标命令"
                );
            })
            .expect("别名命中");
        visual.simulate_keystrokes("enter");
        draw(visual);
        handle
            .update(cx, |shell, _, _| {
                assert!(
                    !shell.state.overlay.palette().is_open(),
                    "{query}: 确认后面板应关闭"
                );
                match target {
                    Target::Settings => {
                        assert!(shell.state.settings().is_open(), "{query}: 应打开设置")
                    }
                    Target::Theme => {
                        assert_ne!(shell.state.theme, before_theme, "{query}: 应切换主题")
                    }
                    Target::Pair => assert_eq!(
                        shell.state.overlay.modals().kind(),
                        Some(ModalKind::Pairing),
                        "{query}: 应打开配对弹窗"
                    ),
                    Target::Schedule => {
                        assert!(shell.schedule_panel.is_some(), "{query}: 应打开调度中心")
                    }
                }
            })
            .expect("真实动作落地");
    }
}

#[gpui::test]
fn palette_mouse_click_opens_schedules_once_without_writes(cx: &mut TestAppContext) {
    let handle = open_shell(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, _, _| {
            shell.connection = Some(connection);
            shell.state.active_workspace = Some("w".into());
            shell.daemon.status.state = ConnectionState::Online;
            shell.daemon.status.capabilities =
                Some(DaemonFeatureSet::from_features([DaemonFeature::Schedules]));
        })
        .expect("装配能力与连接");
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-k");
    draw(visual);
    visual.simulate_input("schedule");
    handle
        .update(cx, |shell, _, cx| shell.tick(cx))
        .expect("推进搜索防抖");
    visual.run_until_parked();
    click(visual, "palette-action:sug.schedules");
    draw(visual);
    handle
        .update(cx, |shell, _, _| {
            assert!(!shell.state.overlay.palette().is_open());
            assert!(
                shell.schedule_panel.is_some(),
                "鼠标点击命令面板条目应打开同一调度中心"
            );
        })
        .expect("鼠标入口");
    assert!(
        matches!(
            next().expect("只读清单请求").operation,
            WorkerRequest::Rpc(command)
                if matches!(command.as_ref(), RpcCommand::ListSchedules(args) if args.workspace_id == "w")
        ),
        "只发起既有只读列表查询"
    );
    assert!(next().is_none(), "不得重复查询或创建/触发调度");
}

#[gpui::test]
fn settings_escape_restores_pre_open_composer_focus(cx: &mut TestAppContext) {
    let handle = open_shell(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    let origin = handle
        .update(cx, |shell, window, cx| {
            shell
                .composer
                .update(cx, |composer, cx| composer.focus_editor(window, cx));
            window.focused(cx).expect("输入舱焦点")
        })
        .expect("聚焦输入舱");
    visual.simulate_keystrokes("ctrl-,");
    draw(visual);
    handle
        .update(cx, |shell, _, _| {
            assert!(shell.state.settings().is_open(), "快捷键应打开设置");
        })
        .expect("打开设置");
    visual.simulate_keystrokes("escape");
    draw(visual);
    handle
        .update(cx, |shell, window, _| {
            assert!(!shell.state.settings().is_open(), "Esc 应关闭设置");
            assert!(
                origin.is_focused(window),
                "关闭后应还焦到打开前的有效触发器（输入舱）"
            );
        })
        .expect("还焦");
}

#[gpui::test]
fn reduced_motion_closes_hosted_overlays_immediately(cx: &mut TestAppContext) {
    let handle = open_shell(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开设置");
    draw(visual);
    assert!(visual.debug_bounds("dialog-inert").is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
        })
        .expect("关闭设置");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("dialog-inert").is_none(),
        "减弱动效下不得保留退场阻断层"
    );
    assert!(
        visual.debug_bounds("soxu-dialog-panel").is_none(),
        "减弱动效下应首帧卸载宿主对话框"
    );
}

#[gpui::test]
fn leaving_hosted_settings_blocks_splitter_until_exit_completes(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let handle = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |_, window, _| window.activate_window())
        .expect("激活测试窗口");
    visual.run_until_parked();
    let press_splitter = |handle: &gpui::WindowHandle<WorkbenchShell>,
                          cx: &mut TestAppContext,
                          visual: &mut VisualTestContext| {
        let center = visual
            .debug_bounds("sidebar-splitter")
            .expect("分隔条已布局")
            .center();
        visual.simulate_mouse_move(center, None, Modifiers::none());
        visual.simulate_mouse_down(center, gpui::MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        let dragging = handle
            .update(cx, |shell, _, _| shell.panel_drag.is_some())
            .expect("读取拖拽状态");
        visual.simulate_mouse_up(center, gpui::MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        dragging
    };
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开设置");
    visual.run_until_parked();
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
        })
        .expect("关闭设置");
    visual.run_until_parked();
    assert!(visual.debug_bounds("dialog-inert").is_some());
    assert!(
        !press_splitter(&handle, cx, visual),
        "退场期间分隔条不得响应拖拽"
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(151));
    draw(visual);
    assert!(visual.debug_bounds("dialog-inert").is_none());
    assert!(
        press_splitter(&handle, cx, visual),
        "退场结束后分隔条应恢复可拖"
    );
}
