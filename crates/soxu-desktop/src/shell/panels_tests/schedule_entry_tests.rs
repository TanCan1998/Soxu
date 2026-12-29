//! 调度入口走真实输入框提交，而不是直接调用打开函数。
use super::*;

#[gpui::test]
fn hosted_settings_and_inbox_keep_the_exit_cover(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let clock = cx.executor();
    for (open, close, selector) in [
        (
            WorkbenchAction::OpenSettings,
            WorkbenchAction::CloseSettings,
            "dialog-inert",
        ),
        (
            WorkbenchAction::ToggleInbox,
            WorkbenchAction::ToggleInbox,
            "sheet-inert",
        ),
    ] {
        window
            .update(cx, |shell, win, cx| shell.dispatch_workbench(open, win, cx))
            .expect("打开");
        visual.run_until_parked();
        window
            .update(cx, |shell, win, cx| {
                shell.dispatch_workbench(close, win, cx)
            })
            .expect("关闭");
        visual.run_until_parked();
        assert!(
            visual.debug_bounds(selector).is_some(),
            "宿主必须保留实际退场帧"
        );
        visual.simulate_keystrokes("ctrl-k");
        window
            .update(cx, |shell, _, _| {
                assert!(!shell.state.overlay.palette().is_open())
            })
            .expect("退场阻断背景快捷键");
        clock.advance_clock(std::time::Duration::from_millis(151));
        visual.run_until_parked();
        assert!(visual.debug_bounds(selector).is_none());
    }
}

/// 两档逻辑视口的宿主布局；不是实机截图验收。
#[gpui::test]
fn palette_geometry_and_keyboard_origin(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let handle = cx.open_window(size(px(800.), px(480.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    for (width, height) in [(800., 480.), (1280., 720.)] {
        visual.simulate_resize(size(px(width), px(height)));
        visual.run_until_parked();
        let origin = handle
            .update(cx, |shell, window, cx| {
                cx.set_reduce_motion(true);
                shell
                    .composer
                    .update(cx, |composer, cx| composer.focus_editor(window, cx));
                window.focused(cx).expect("输入舱焦点")
            })
            .expect("工作台");
        visual.simulate_keystrokes("ctrl-k");
        for _ in 0..4 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        let panel = visual.debug_bounds("palette-panel").expect("命令面板");
        let results = visual
            .debug_bounds("palette-results")
            .expect("可滚动结果区");
        let footer = visual.debug_bounds("palette-footer").expect("独立底栏");
        assert!((panel.origin.y.as_f32() - height * 0.12).abs() <= 2.);
        assert!(
            results.size.height > px(0.)
                && results.bottom() <= footer.origin.y
                && footer.bottom() <= px(height)
        );
        let header_y = |visual: &mut VisualTestContext| {
            visual
                .debug_bounds("palette-section:COMMANDS")
                .expect("命令分区")
                .origin
                .y
        };
        let before = header_y(visual);
        let position = results.center();
        visual.simulate_mouse_move(position, None, Modifiers::default());
        visual.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-90.))),
            modifiers: Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        visual.run_until_parked();
        assert!(header_y(visual) < before, "真实滚轮应移动结果");
        assert_eq!(visual.debug_bounds("palette-footer"), Some(footer));
        visual.simulate_input("set");
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        handle
            .update(cx, |shell, _, _| {
                assert!(shell.state.overlay.palette().is_open())
            })
            .expect("先清空");
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.update(|window, _| origin.is_focused(window)));
    }
}

#[gpui::test]
fn palette_footer_renders_keycap_separated_from_label(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let handle = cx.open_window(size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            cx.set_reduce_motion(true);
            shell
                .composer
                .update(cx, |composer, cx| composer.focus_editor(window, cx));
        })
        .expect("工作台");
    visual.simulate_keystrokes("ctrl-k");
    for _ in 0..4 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    let footer = visual.debug_bounds("palette-footer").expect("命令面板底栏");
    for (keycap, label) in [
        (
            "palette-footer-keycap:上下键",
            Some("palette-footer-label:选择"),
        ),
        (
            "palette-footer-keycap:回车",
            Some("palette-footer-label:执行"),
        ),
        (
            "palette-footer-keycap:Tab",
            Some("palette-footer-label:分区跳转"),
        ),
        (
            "palette-footer-keycap:Esc",
            Some("palette-footer-label:清空/关闭"),
        ),
    ] {
        let cap = visual
            .debug_bounds(keycap)
            .unwrap_or_else(|| panic!("缺少键帽：{keycap}"));
        assert!(
            cap.left() >= footer.left()
                && cap.right() <= footer.right()
                && cap.top() >= footer.top()
                && cap.bottom() <= footer.bottom(),
            "键帽 {keycap} 必须位于底栏内：cap={cap:?} footer={footer:?}"
        );
        if let Some(label) = label {
            let text = visual
                .debug_bounds(label)
                .unwrap_or_else(|| panic!("缺少说明文本：{label}"));
            assert!(
                text.left() >= cap.right() && text.right() <= footer.right(),
                "说明文本 {label} 必须位于键帽右侧且在底栏内：cap={cap:?} label={text:?}"
            );
        }
    }
}

#[gpui::test]
fn centered_empty_session_preserves_the_composer_target(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let handle = cx.open_window(size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    assert!(visual.debug_bounds("centered-empty-canvas").is_some());
    let composer = handle
        .update(cx, |shell, window, cx| {
            let composer = shell.composer.entity_id();
            shell.dispatch_workbench(
                WorkbenchAction::OpenTab(SessionTab::new(
                    "pending",
                    "pending",
                    "pi",
                    TabStatus::Idle,
                )),
                window,
                cx,
            );
            composer
        })
        .expect("打开尚未载入的会话");
    visual.run_until_parked();
    assert!(visual.debug_bounds("centered-empty-canvas").is_none());
    handle
        .update(cx, |shell, window, cx| {
            let snapshot = super::super::tests::refresh_fixture("pending");
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(snapshot),
                    status: DaemonStatus::default(),
                },
                window,
                cx,
            );
        })
        .expect("确认空会话");
    visual.run_until_parked();
    assert!(visual.debug_bounds("centered-empty-canvas").is_some());
    handle
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.composer.entity_id(), composer);
            assert_eq!(shell.composer.read(cx).active_session(), Some("pending"));
        })
        .expect("已绑定真实会话");
}

#[gpui::test]
fn closing_settings_does_not_steal_new_palette_focus(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let handle = cx.open_window(size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let send = |action, cx: &mut TestAppContext| {
        handle
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(action, window, cx)
            })
            .expect("宿主动作")
    };
    send(WorkbenchAction::OpenSettings, cx);
    visual.run_until_parked();
    send(WorkbenchAction::CloseSettings, cx);
    visual.run_until_parked();
    assert!(visual.debug_bounds("dialog-inert").is_some());
    send(WorkbenchAction::OpenSearch, cx);
    for _ in 0..4 {
        visual.update(|w, cx| w.simulate_next_frame(cx));
        visual.run_until_parked();
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    visual.run_until_parked();
    handle
        .update(cx, |shell, window, cx| {
            assert!(shell.state.overlay.palette().is_open());
            assert!(
                shell
                    .search_field
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
        })
        .expect("旧层退场不能卸载新层或抢走其输入焦点");
}

#[gpui::test]
fn dock_click_shows_offline_board_and_releases_keyboard(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    click(visual, "titlebar-tools");
    click(visual, "dock-schedule-entry");
    for _ in 0..4 {
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }
    assert!(visual.debug_bounds("soxu-dialog-panel").is_some());
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell
                    .schedule_panel
                    .as_ref()
                    .and_then(|p| p.error.as_deref()),
                Some(crate::i18n::text::OFFLINE_HINT.text())
            );
        })
        .expect("离线降级");
    visual.simulate_keystrokes("escape ctrl-k");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, _| {
            assert!(shell.schedule_panel.is_none());
            assert!(shell.state.overlay.palette().is_open());
        })
        .expect("关闭看板后快捷键仍可用");
}

#[gpui::test]
fn palette_enter_opens_schedules_once_and_escape_restores_trigger(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let (connection, mut request) = DaemonConnection::recording();
    window
        .update(cx, |shell, _, cx| {
            cx.set_reduce_motion(true);
            shell.connection = Some(connection);
            shell.state.active_workspace = Some("w".into());
        })
        .expect("隔离连接");
    for scenario in 0..3 {
        window
            .update(cx, |shell, _, _| {
                shell.daemon.status.state = if scenario == 0 {
                    ConnectionState::Offline
                } else {
                    ConnectionState::Online
                };
                shell.daemon.status.capabilities = (scenario == 2)
                    .then(|| DaemonFeatureSet::from_features([DaemonFeature::Schedules]));
            })
            .expect("装配连接事实");
        visual.simulate_keystrokes("ctrl-k");
        for _ in 0..4 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        visual.simulate_input("schedule");
        window
            .update(cx, |shell, _, cx| shell.tick(cx))
            .expect("推进搜索防抖");
        visual.simulate_keystrokes("enter");
        for _ in 0..4 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        assert!(visual.debug_bounds("soxu-dialog-panel").is_some());
        window
            .update(cx, |shell, _, _| {
                assert!(!shell.state.overlay.palette().is_open());
                let panel = shell.schedule_panel.as_ref().expect("调度中心");
                assert_eq!(
                    panel.error.as_deref(),
                    match scenario {
                        0 => Some(crate::i18n::text::OFFLINE_HINT.text()),
                        1 => Some(crate::i18n::text::shell::SCHEDULES_UNAVAILABLE.text()),
                        _ => None,
                    }
                );
            })
            .expect("读取看板");
        if scenario == 2 {
            assert!(
                matches!(request().expect("唯一清单请求").operation, WorkerRequest::Rpc(cmd) if matches!(cmd.as_ref(), RpcCommand::ListSchedules(args) if args.workspace_id == "w"))
            );
        }
        assert!(request().is_none(), "不能重复查询或触发写操作");
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(cx, |shell, window, _| {
                assert!(shell.schedule_panel.is_none());
                assert!(shell.focus_handles.search_trigger.is_focused(window));
            })
            .expect("返回搜索入口");
    }
}
