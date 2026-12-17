use super::*;

use super::terminal_tests::{online_pty, pty_workspace};
use gpui::EntityInputHandler;
use soxu_protocol::ApprovalItemSnapshot;

fn settle_host(visual: &mut VisualTestContext) {
    for _ in 0..6 {
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
    }
    visual.run_until_parked();
}

fn send_high_risk_approval(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
    session_id: &str,
    approval_id: &str,
) {
    let approval = ApprovalItemSnapshot {
        approval_id: approval_id.to_owned(),
        session_id: session_id.to_owned(),
        target: soxu_protocol::SessionTarget::QuickChat {
            chat_id: session_id.to_owned(),
        },
        branch_label: "main".to_owned(),
        agent_id: "codex".to_owned(),
        tool_kind: "shell".to_owned(),
        command_or_target: "Remove-Item -Recurse temp/".to_owned(),
        risk_note: "命中高危破坏性红线".to_owned(),
        high_risk: true,
        allow_session_permitted: false,
        diff_preview: Vec::new(),
        audit: None,
        created_at: Utc::now(),
    };
    window
        .update(cx, |shell, window, cx| {
            let status = shell.daemon.status.clone();
            shell.apply_daemon_update(
                DaemonUpdate::Events {
                    events: vec![EventEnvelope::new(
                        9,
                        DaemonEvent::ApprovalRequested(approval),
                    )],
                    status,
                },
                window,
                cx,
            );
            shell.force_timeline_flush = true;
            shell.flush_runtime_bindings(window, cx);
        })
        .expect("高危审批事件进入真实宿主");
}

fn seed_active_shell_session(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
    id: &str,
) {
    let snapshot = tests::refresh_fixture(id);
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
        .expect("初始会话快照进入真实宿主");
}

fn timeline_reject_focus(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
    approval_id: &str,
) -> gpui::FocusHandle {
    window
        .update(cx, |shell, _, cx| {
            shell
                .timeline
                .read(cx)
                .focus_handle_for_key(&format!("approval-reject:{approval_id}"))
        })
        .expect("时间线可读")
        .expect("高危审批卡必须渲染拒绝按钮")
}

fn focus_is(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
    handle: &gpui::FocusHandle,
) -> bool {
    window
        .update(cx, |_, window, _| handle.is_focused(window))
        .expect("窗口可读")
}

#[gpui::test]
fn high_risk_approval_does_not_steal_focus_from_left_drawer_and_focuses_after_close(
    cx: &mut TestAppContext,
) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(800.0), px(600.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    seed_active_shell_session(&window, cx, "approval-left-drawer");
    settle_host(visual);
    visual.simulate_keystrokes("ctrl-b");
    settle_host(visual);
    let (drawer_focus, drawer_open) = window
        .update(cx, |shell, window, cx| {
            (
                shell.left_drawer_focus.clone(),
                shell.state.overlay.left_drawer_open()
                    && shell.left_drawer_focus.contains_focused(window, cx),
            )
        })
        .expect("左抽屉状态可读");
    assert!(drawer_open, "窄视口 Ctrl+B 应打开左抽屉并收拢焦点");

    send_high_risk_approval(&window, cx, "approval-left-drawer", "a-left-drawer");
    settle_host(visual);
    let reject = timeline_reject_focus(&window, cx, "a-left-drawer");
    assert!(
        focus_is(&window, cx, &drawer_focus),
        "左抽屉打开时高危审批不得抢焦"
    );
    assert!(!focus_is(&window, cx, &reject));

    visual.simulate_keystrokes("escape");
    settle_host(visual);
    assert!(
        window
            .update(cx, |shell, _, _| !shell.state.overlay.left_drawer_open())
            .expect("左抽屉状态可读"),
        "Esc 应关闭左抽屉"
    );
    assert!(
        focus_is(&window, cx, &reject),
        "关闭左抽屉后合法场景应补焦到拒绝按钮"
    );
}

#[gpui::test]
fn high_risk_approval_does_not_steal_focus_from_right_drawer_and_focuses_after_close(
    cx: &mut TestAppContext,
) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1000.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    seed_active_shell_session(&window, cx, "approval-right-drawer");
    settle_host(visual);
    visual.simulate_keystrokes("ctrl-j");
    settle_host(visual);
    let (drawer_focus, drawer_open) = window
        .update(cx, |shell, window, cx| {
            (
                shell.diff_focus.clone(),
                shell.state.overlay.right_drawer_open()
                    && shell.diff_focus.contains_focused(window, cx),
            )
        })
        .expect("右抽屉状态可读");
    assert!(drawer_open, "中间视口 Ctrl+J 应打开右抽屉并收拢焦点");

    send_high_risk_approval(&window, cx, "approval-right-drawer", "a-right-drawer");
    settle_host(visual);
    let reject = timeline_reject_focus(&window, cx, "a-right-drawer");
    assert!(
        window
            .update(cx, |_, window, cx| drawer_focus
                .contains_focused(window, cx))
            .expect("窗口可读"),
        "右抽屉打开时高危审批不得抢走焦点"
    );
    assert!(!focus_is(&window, cx, &reject));

    visual.simulate_keystrokes("escape");
    settle_host(visual);
    assert!(
        window
            .update(cx, |shell, _, _| !shell.state.overlay.right_drawer_open())
            .expect("右抽屉状态可读"),
        "Esc 应关闭右抽屉"
    );
    assert!(
        focus_is(&window, cx, &reject),
        "关闭右抽屉后合法场景应补焦到拒绝按钮"
    );
}

#[gpui::test]
fn high_risk_approval_does_not_steal_focus_from_settings_and_focuses_after_close(
    cx: &mut TestAppContext,
) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    seed_active_shell_session(&window, cx, "approval-settings");
    settle_host(visual);
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开设置弹窗");
    settle_host(visual);
    let before = window
        .update(cx, |_, window, cx| window.focused(cx))
        .expect("窗口可读");

    send_high_risk_approval(&window, cx, "approval-settings", "a-settings");
    settle_host(visual);
    let reject = timeline_reject_focus(&window, cx, "a-settings");
    assert!(
        !focus_is(&window, cx, &reject),
        "设置弹窗打开时高危审批不得抢焦"
    );
    let after = window
        .update(cx, |_, window, cx| window.focused(cx))
        .expect("窗口可读");
    assert_eq!(after, before, "设置弹窗焦点必须保持不变");

    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
        })
        .expect("关闭设置弹窗");
    settle_host(visual);
    assert!(
        focus_is(&window, cx, &reject),
        "设置弹窗关闭后合法场景应补焦到拒绝按钮"
    );
}

#[gpui::test]
fn high_risk_approval_does_not_steal_focus_from_palette_and_focuses_after_close(
    cx: &mut TestAppContext,
) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    seed_active_shell_session(&window, cx, "approval-palette");
    settle_host(visual);
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSearch, window, cx);
        })
        .expect("打开命令面板");
    settle_host(visual);
    let before = window
        .update(cx, |_, window, cx| window.focused(cx))
        .expect("窗口可读");

    send_high_risk_approval(&window, cx, "approval-palette", "a-palette");
    settle_host(visual);
    let reject = timeline_reject_focus(&window, cx, "a-palette");
    assert!(
        !focus_is(&window, cx, &reject),
        "命令面板打开时高危审批不得抢焦"
    );
    let after = window
        .update(cx, |_, window, cx| window.focused(cx))
        .expect("窗口可读");
    assert_eq!(after, before, "命令面板焦点必须保持不变");

    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::Escape, window, cx);
        })
        .expect("Esc 关闭空命令面板");
    settle_host(visual);
    assert!(
        focus_is(&window, cx, &reject),
        "命令面板关闭后合法场景应补焦到拒绝按钮"
    );
}

#[gpui::test]
fn high_risk_approval_does_not_steal_focus_from_ime_composition(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    seed_active_shell_session(&window, cx, "approval-ime");
    settle_host(visual);
    window
        .update(cx, |shell, window, cx| {
            shell
                .composer
                .update(cx, |composer, cx| composer.focus_editor(window, cx));
            let editor = shell.composer.read(cx).editor_entity();
            editor.update(cx, |editor, cx| {
                let len = "zhong".encode_utf16().count();
                EntityInputHandler::replace_and_mark_text_in_range(
                    editor,
                    None,
                    "zhong",
                    Some(len..len),
                    window,
                    cx,
                );
            });
        })
        .expect("输入舱进入 IME 组合态");
    settle_host(visual);

    send_high_risk_approval(&window, cx, "approval-ime", "a-ime");
    settle_host(visual);
    let reject = timeline_reject_focus(&window, cx, "a-ime");
    assert!(
        !focus_is(&window, cx, &reject),
        "IME 组合期间高危审批不得抢焦"
    );
    window
        .update(cx, |shell, window, cx| {
            assert!(
                shell.composer.read(cx).is_composing(window, cx),
                "IME 组合态必须保持"
            );
        })
        .expect("输入舱可读");
}

#[gpui::test]
fn high_risk_approval_does_not_steal_focus_from_terminal_and_focuses_after_leaving(
    cx: &mut TestAppContext,
) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let (connection, mut request) = DaemonConnection::recording();
    window
        .update(cx, |shell, _, _| shell.connection = Some(connection))
        .expect("隔离记录连接");
    visual.run_until_parked();
    let mut snapshot = pty_workspace(true, false, "w");
    snapshot
        .sessions
        .extend(tests::refresh_fixture("approval-terminal").sessions);
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(snapshot),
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
        .expect("准备终端与活动会话");
    visual.run_until_parked();
    click(visual, "right-tab:4");
    let opening = request().expect("打开终端请求");
    let pty_id = PtySessionId::try_from("pty-approval-focus".to_owned()).expect("合法 PTY ID");
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: opening.request_id,
                    outcome: RequestOutcome::Ok(Box::new(RpcResultData::ControlledPty(
                        PtyCommandResult::Opened(OpenPtyResponse {
                            session: PtySessionSnapshot {
                                pty_id,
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
    settle_host(visual);
    click(visual, "terminal-output-scroll");
    let terminal_focus = window
        .update(cx, |shell, _, cx| {
            shell.right_panel.read(cx).terminal_focus().clone()
        })
        .expect("终端焦点句柄");
    assert!(focus_is(&window, cx, &terminal_focus));

    send_high_risk_approval(&window, cx, "approval-terminal", "a-terminal");
    settle_host(visual);
    let reject = timeline_reject_focus(&window, cx, "a-terminal");
    assert!(
        focus_is(&window, cx, &terminal_focus),
        "终端持焦时高危审批不得抢走焦点"
    );
    assert!(!focus_is(&window, cx, &reject));

    // 切出终端页签（退出终端焦点）后守卫解除，应补焦到拒绝按钮。
    click(visual, "right-tab:0");
    settle_host(visual);
    assert!(
        !focus_is(&window, cx, &terminal_focus),
        "切出终端页签应退出终端焦点"
    );
    assert!(
        focus_is(&window, cx, &reject),
        "退出终端焦点后合法场景应补焦到拒绝按钮"
    );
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
        click(visual, "right-tab:4");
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
    click(visual, "right-tab:2");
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
    click(visual, "right-tab:3");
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
    click(visual, "right-tab:2");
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
        click(visual, "right-tab:3");
        click(visual, "right-tab:2");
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
