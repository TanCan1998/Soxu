use super::*;

#[gpui::test]
fn terminal_opens_once_in_drawer_after_hiding_docked_panel(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let (connection, mut request) = DaemonConnection::recording();
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-j");
    visual.run_until_parked();
    assert!(visual.debug_bounds("right-tab:4").is_none());
    visual.simulate_resize(size(px(1000.0), px(720.0)));
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-j");
    visual.run_until_parked();
    assert!(visual.debug_bounds("right-drawer").is_some());
    window
        .update(cx, |shell, _, _| shell.connection = Some(connection))
        .expect("隔离记录连接");
    click(visual, "right-tab:4");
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
    click(visual, "right-tab:4");
    assert!(matches!(request().expect("抽屉内必须打开终端").operation,
        WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::OpenPty(args) if args.workspace_id == "w")));
    click(visual, "right-tab:4");
    assert!(request().is_none(), "在途打开请求不得重复");
}

pub(super) fn pty_workspace(registered: bool, historical: bool, id: &str) -> StateSnapshot {
    let mut snapshot = tests::refresh_fixture("pty-history");
    // 终端几何与清屏死区夹具沿用既有 Solid 纯色布局；毛玻璃纸面布局另有 material 测试覆盖。
    snapshot.preferences.surface_material = soxu_protocol::SurfaceMaterial::Solid;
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
        click(visual, "right-tab:4");
        assert!(visual.debug_bounds("terminal-guide").is_some());
        assert!(visual.debug_bounds("terminal-output-scroll").is_none());
        assert!(request().is_none());
    }
}

pub(super) fn online_pty() -> DaemonStatus {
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
    click(visual, "right-tab:4");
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
    let (text, _, _, glyphs, mask) = crate::right_panel::terminal_text_layouts()
        .into_iter()
        .find(|(text, _, _, _, _)| text == "受控终端回显")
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

    // Esc 在终端持焦且无上层弹窗/IME 时只交给 PTY 一次，不触发全局 Escape/StopTurn，
    // 也不改变终端焦点。
    visual.simulate_keystrokes("escape");
    let written = request().expect("Esc 必须发送给 PTY");
    assert!(matches!(written.operation, WorkerRequest::Rpc(command)
        if matches!(command.as_ref(), RpcCommand::WritePty(args)
            if args.pty_id == pty_id && args.data.as_str() == "\x1b")));
    assert!(
        request().is_none(),
        "Esc 只能向 PTY 发送一次，且不得触发全局停止"
    );
    assert!(
        visual.update(|window, _| terminal_focus.is_focused(window)),
        "Esc 交给 PTY 后终端保持焦点"
    );
    visual.simulate_keystrokes("shift-tab");
    visual.run_until_parked();
    assert!(
        !visual.update(|window, _| terminal_focus.is_focused(window)),
        "Shift+Tab 必须可退出终端焦点"
    );
    assert!(request().is_none(), "退出终端焦点按键不得写入 PTY");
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

/// 模态优先于终端：设置弹窗打开时 Esc 关闭弹窗而不是写入 PTY。
#[gpui::test]
fn terminal_escape_yields_to_modal_priority(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let (connection, mut request) = DaemonConnection::recording();
    window
        .update(cx, |shell, _, _| shell.connection = Some(connection))
        .expect("隔离记录连接");
    visual.run_until_parked();
    click(visual, "right-tab:4");
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(pty_workspace(true, false, "workspace-modal")),
                    status: online_pty(),
                },
                window,
                cx,
            );
            shell.dispatch_workbench(
                WorkbenchAction::RevealWorkspace {
                    project_id: "project-fixture".into(),
                    workspace_id: "workspace-modal".into(),
                },
                window,
                cx,
            );
            shell.apply_daemon_update(DaemonUpdate::Status(online_pty()), window, cx);
        })
        .expect("准备可用终端工作区");
    visual.run_until_parked();
    let opening = request().expect("终端打开请求");
    let pty_id = PtySessionId::try_from("pty-modal-fixture".to_owned()).expect("合法 PTY ID");
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: opening.request_id,
                    outcome: RequestOutcome::Ok(Box::new(RpcResultData::ControlledPty(
                        PtyCommandResult::Opened(OpenPtyResponse {
                            session: PtySessionSnapshot {
                                pty_id: pty_id.clone(),
                                workspace_id: "workspace-modal".into(),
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
    while let Some(outgoing) = request() {
        assert!(
            matches!(outgoing.operation, WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::ResizePty(_))),
            "打开与聚焦终端只允许尺寸同步请求"
        );
    }
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开设置模态");
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
    assert!(visual.debug_bounds("soxu-dialog-panel").is_some());
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    assert!(request().is_none(), "上层模态打开时 Esc 不得写入终端 PTY");
    window
        .update(cx, |shell, _, _| {
            assert!(
                !shell.state.settings().is_open(),
                "Esc 必须优先关闭上层设置弹窗"
            );
        })
        .expect("设置弹窗状态可读");
}

/// 终端渲染字体族必须跟随 `TypographyConfig.effective_code_family()`（含跟随界面切换）。
#[gpui::test]
fn terminal_font_family_follows_effective_typography(cx: &mut TestAppContext) {
    use soxu_ui::theme::typography::{self as typography_config};

    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let (connection, mut request) = DaemonConnection::recording();
    assert!(
        window
            .update(cx, |shell, _, _| shell.connection = Some(connection))
            .is_ok(),
        "隔离记录连接"
    );
    visual.run_until_parked();
    click(visual, "right-tab:4");
    assert!(
        window
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(pty_workspace(true, false, "workspace-font")),
                        status: online_pty(),
                    },
                    window,
                    cx,
                );
                shell.dispatch_workbench(
                    WorkbenchAction::RevealWorkspace {
                        project_id: "project-fixture".into(),
                        workspace_id: "workspace-font".into(),
                    },
                    window,
                    cx,
                );
                shell.apply_daemon_update(DaemonUpdate::Status(online_pty()), window, cx);
            })
            .is_ok(),
        "准备可用终端工作区"
    );
    visual.run_until_parked();
    let Some(opening) = request() else {
        panic!("终端打开请求");
    };
    let Ok(pty_id) = PtySessionId::try_from("pty-font-fixture".to_owned()) else {
        panic!("合法 PTY ID");
    };
    let Ok(pty_size) = PtySize::new(80, 24) else {
        panic!("合法尺寸");
    };
    assert!(
        window
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(
                    DaemonUpdate::Response {
                        request_id: opening.request_id,
                        outcome: RequestOutcome::Ok(Box::new(RpcResultData::ControlledPty(
                            PtyCommandResult::Opened(OpenPtyResponse {
                                session: PtySessionSnapshot {
                                    pty_id: pty_id.clone(),
                                    workspace_id: "workspace-font".into(),
                                    size: pty_size,
                                    state: PtySessionState::Running,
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
                let echo = PtyOutputChunk::split_output(&pty_id, 0, "字体终端回显");
                shell.apply_daemon_update(
                    DaemonUpdate::Events {
                        events: echo
                            .into_iter()
                            .map(|chunk| {
                                EventEnvelope::new(
                                    1,
                                    DaemonEvent::PtyActivity(PtyEvent::Output(chunk)),
                                )
                            })
                            .collect(),
                        status: online_pty(),
                    },
                    window,
                    cx,
                );
            })
            .is_ok(),
        "终端回包与回显进入真实窗口"
    );
    visual.run_until_parked();

    let rendered_family = || {
        crate::right_panel::terminal_text_layouts()
            .into_iter()
            .find(|(text, _, _, _, _)| text == "字体终端回显")
            .map(|(_, family, _, _, _)| family)
    };
    let rendered_size = || {
        crate::right_panel::terminal_text_layouts()
            .into_iter()
            .find(|(text, _, _, _, _)| text == "字体终端回显")
            .map(|(_, _, size, _, _)| size)
    };
    let default_family = cx
        .update(|app| typography_config::current(app))
        .effective_code_family();
    let default_size = cx
        .update(|app| typography_config::current(app))
        .code_size_px;
    assert_eq!(
        rendered_family().as_deref(),
        Some(default_family.as_ref()),
        "默认态终端必须采用当前生效的 effective_code_family"
    );
    assert_eq!(
        rendered_size(),
        Some(default_size),
        "默认态终端字号必须采用当前生效的 code_size_px"
    );

    let mut config = cx.update(|app| typography_config::current(app));
    for enabled in [false, true] {
        config.code_ligatures = enabled;
        cx.update(|app| typography_config::set(config.clone(), app));
        visual.run_until_parked();
        let features = crate::right_panel::terminal::view::terminal_text_features()
            .into_iter()
            .find(|(text, _)| text == "字体终端回显")
            .expect("终端回显必须完成预绘制")
            .1;
        assert_eq!(
            features.tag_value_list(),
            &[
                ("calt".into(), u32::from(enabled)),
                ("liga".into(), u32::from(enabled))
            ]
        );
    }
    config.code_family = "Maple Mono".into();
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    assert_eq!(
        rendered_family().as_deref(),
        Some("Maple Mono"),
        "自定义 code_family 后终端必须即时采用新族"
    );

    config.ui_family = "IBM Plex Sans".into();
    config.code_follows_ui = true;
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    assert_eq!(
        rendered_family().as_deref(),
        Some("IBM Plex Sans"),
        "code_follows_ui 开启后终端必须采用 ui_family"
    );

    while request().is_some() {
        // 清空打开/首帧测量产生的旧尺寸请求，隔离字号变更后的新派发。
    }
    let measured_before = crate::right_panel::terminal::view::terminal_measured_areas();
    assert!(
        measured_before
            .last()
            .is_some_and(|(_, _, font)| *font == default_size),
        "默认字号下必须完成真实测量"
    );

    config.code_size_px = 17.0;
    cx.update(|app| typography_config::set(config, app));
    visual.run_until_parked();
    assert_eq!(
        rendered_size(),
        Some(17.0),
        "变更 code_size_px 后终端必须即时采用新字号"
    );
    let Some(row) = visual.debug_bounds("terminal-line:字体终端回显") else {
        panic!("终端回显行必须保持挂载");
    };
    let expected_min_height = 17.0 * 16.0 / 13.0;
    assert!(
        row.size.height.as_f32() >= expected_min_height,
        "终端行最小高度必须随 code_size_px 等比放大：实际 {} < {expected_min_height}",
        row.size.height.as_f32()
    );
    let areas = crate::right_panel::terminal::view::terminal_measured_areas();
    let Some((width, height, measured_font)) = areas.last().copied() else {
        panic!("字号变更后必须重新测量终端区域");
    };
    assert_eq!(measured_font, 17.0, "重新测量必须读取当前 code_size_px");
    let expected = crate::right_panel::terminal::size_for_area_with_font(width, height, 17.0);
    let old = crate::right_panel::terminal::size_for_area_with_font(width, height, 13.0);
    assert_ne!(
        expected, old,
        "固定像素区域下 13px→17px 必须产生不同的列×行：{old:?} vs {expected:?}"
    );
    let mut resized = Vec::new();
    while let Some(outgoing) = request() {
        if let WorkerRequest::Rpc(command) = outgoing.operation
            && let RpcCommand::ResizePty(args) = command.as_ref()
        {
            resized.push((args.size.columns, args.size.rows));
        }
    }
    assert!(
        resized.contains(&expected),
        "字号变化触发重绘与重新测量后必须派发新 TerminalResize {expected:?}，实际 {resized:?}"
    );
}
