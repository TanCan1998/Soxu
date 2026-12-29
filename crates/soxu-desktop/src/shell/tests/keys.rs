//! Wave U4-A 全局快捷键与时间线事件的壳层回归测试。

use super::*;
use crate::timeline::view::TimelineEvent;
use gpui::{TestAppContext, VisualTestContext};
use soxu_protocol::{GitPathChange, GitPathChangeKind, RpcCommand};

fn chord(is_mac: bool, mac: &'static str, other: &'static str) -> &'static str {
    if is_mac { mac } else { other }
}

fn px_size() -> gpui::Size<gpui::Pixels> {
    gpui::size(px(1280.0), px(720.0))
}

#[gpui::test]
fn workbench_shortcut_maps_new_global_keys(cx: &mut TestAppContext) {
    let is_mac = cx.update(|cx| cx.platform_info().is_mac());
    let parse = |source: &'static str| match gpui::Keystroke::parse(source) {
        Ok(stroke) => stroke,
        Err(_) => panic!("keystroke must parse: {source}"),
    };
    let cases = [
        ("cmd-n", "ctrl-n", WorkbenchAction::CreateQuickChat),
        ("cmd-b", "ctrl-b", WorkbenchAction::ToggleSidebar),
        ("cmd-j", "ctrl-j", WorkbenchAction::ToggleInspector),
        ("cmd-k", "ctrl-k", WorkbenchAction::OpenSearch),
    ];
    for (mac, other, expected) in cases {
        let source = chord(is_mac, mac, other);
        let stroke = parse(source);
        let got = cx.update(|cx| crate::shell::keys::workbench_shortcut(&stroke, cx));
        assert_eq!(got, Some(expected), "source={source}");
    }
    let shift_a = parse(chord(is_mac, "cmd-shift-a", "ctrl-shift-a"));
    let shift_m = parse(chord(is_mac, "cmd-shift-m", "ctrl-shift-m"));
    let (agent, model) = cx.update(|cx| {
        (
            crate::shell::keys::picker_shortcut(&shift_a, cx),
            crate::shell::keys::picker_shortcut(&shift_m, cx),
        )
    });
    assert!(matches!(
        agent,
        Some(crate::shell::keys::PickerShortcut::Agent)
    ));
    assert!(matches!(
        model,
        Some(crate::shell::keys::PickerShortcut::Model)
    ));
    // 精确两键组合：额外 Alt 不得误触发选择器快捷键。
    let extra_alt = parse(chord(is_mac, "cmd-shift-alt-a", "ctrl-shift-alt-a"));
    let extra_alt_model = parse(chord(is_mac, "cmd-shift-alt-m", "ctrl-shift-alt-m"));
    assert!(
        cx.update(|cx| crate::shell::keys::picker_shortcut(&extra_alt, cx))
            .is_none()
            && cx
                .update(|cx| crate::shell::keys::picker_shortcut(&extra_alt_model, cx))
                .is_none(),
        "多修饰键组合不得匹配 picker 快捷键"
    );
}

#[gpui::test]
fn ctrl_n_creates_quick_chat_when_online_and_is_blocked_under_overlay(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(px_size(), WorkbenchShell::new);
    let (connection, mut request) = DaemonConnection::recording();
    window
        .update(cx, |shell, _, _| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
        })
        .expect("install recording connection");
    let is_mac = cx.update(|cx| cx.platform_info().is_mac());
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let quick = chord(is_mac, "cmd-n", "ctrl-n");
    visual.simulate_keystrokes(quick);
    visual.run_until_parked();
    let first = request().expect("Ctrl+N must request quick chat creation");
    assert!(matches!(
        first.operation,
        crate::daemon::WorkerRequest::Rpc(ref command)
            if matches!(command.as_ref(), RpcCommand::CreateQuickChat { .. })
    ));
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("open settings overlay");
    visual.run_until_parked();
    visual.simulate_keystrokes(quick);
    visual.run_until_parked();
    assert!(
        request().is_none(),
        "overlay open must block Ctrl+N passthrough"
    );
}

#[gpui::test]
fn picker_shortcuts_open_picker_and_focus_requested_section(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let mut snapshot = refresh_fixture("active");
    snapshot.sessions[0].agent_id = "codex".to_owned();
    snapshot.sessions[0].model_id = "gpt-6.2-sol".to_owned();
    snapshot.agents = vec![soxu_protocol::AgentCapabilityDescriptor {
        agent_id: "codex".to_owned(),
        display_name: "Codex".to_owned(),
        binary_name: "codex".to_owned(),
        installed: true,
        version: None,
        supported_models: vec!["gpt-6.2-sol".to_owned()],
        permissions: Vec::new(),
        supports_thinking: false,
        supports_live_steer: false,
    }];
    let (connection, _requests) = DaemonConnection::recording();
    let window = cx.open_window(px_size(), WorkbenchShell::new);
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.apply_authoritative_snapshot(
                Arc::new(snapshot),
                SnapshotSource::Handshake,
                window,
                cx,
            );
            shell
                .composer
                .update(cx, |composer, cx| composer.set_connected(true, cx));
        })
        .expect("seed online snapshot");
    let is_mac = cx.update(|cx| cx.platform_info().is_mac());
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let settle_focus = |visual: &mut VisualTestContext| {
        for _ in 0..4 {
            visual.update(|window, cx| window.simulate_next_frame(cx));
            visual.run_until_parked();
        }
    };
    let agent = chord(is_mac, "cmd-shift-a", "ctrl-shift-a");
    visual.simulate_keystrokes(agent);
    visual.run_until_parked();
    settle_focus(visual);
    window
        .update(visual, |shell, window, cx| {
            assert!(shell.composer.read(cx).picker_menu_open());
            let focus = shell
                .composer
                .read(cx)
                .control_focuses
                .get("picker-agent:codex")
                .cloned()
                .expect("picker 代理行必须有稳定焦点句柄");
            assert!(
                focus.is_focused(window),
                "Ctrl+Shift+A 打开选择器后焦点必须落到 picker-agent:*"
            );
        })
        .expect("read composer menu");
    let model = chord(is_mac, "cmd-shift-m", "ctrl-shift-m");
    visual.simulate_keystrokes(model);
    visual.run_until_parked();
    settle_focus(visual);
    window
        .update(visual, |shell, window, cx| {
            assert!(shell.composer.read(cx).picker_menu_open());
            let focus = shell
                .composer
                .read(cx)
                .control_focuses
                .get("picker-model:gpt-6.2-sol")
                .cloned()
                .expect("picker 模型行必须有稳定焦点句柄");
            assert!(
                focus.is_focused(window),
                "Ctrl+Shift+M 打开选择器后焦点必须落到 picker-model:*"
            );
        })
        .expect("read composer menu");
}

#[gpui::test]
fn picker_shortcuts_blocked_when_inbox_or_modal_open(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let mut snapshot = refresh_fixture("active");
    snapshot.sessions[0].agent_id = "codex".to_owned();
    snapshot.sessions[0].model_id = "gpt-6.2-sol".to_owned();
    snapshot.agents = vec![soxu_protocol::AgentCapabilityDescriptor {
        agent_id: "codex".to_owned(),
        display_name: "Codex".to_owned(),
        binary_name: "codex".to_owned(),
        installed: true,
        version: None,
        supported_models: vec!["gpt-6.2-sol".to_owned()],
        permissions: Vec::new(),
        supports_thinking: false,
        supports_live_steer: false,
    }];
    let (connection, _requests) = DaemonConnection::recording();
    let window = cx.open_window(px_size(), WorkbenchShell::new);
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.apply_authoritative_snapshot(
                Arc::new(snapshot),
                SnapshotSource::Handshake,
                window,
                cx,
            );
            shell
                .composer
                .update(cx, |composer, cx| composer.set_connected(true, cx));
        })
        .expect("seed online snapshot");
    let is_mac = cx.update(|cx| cx.platform_info().is_mac());
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let agent = chord(is_mac, "cmd-shift-a", "ctrl-shift-a");
    let model = chord(is_mac, "cmd-shift-m", "ctrl-shift-m");
    // 收件箱打开时阻断。
    window
        .update(cx, |shell, _, cx| {
            shell.state.inbox_open = true;
            cx.notify();
        })
        .expect("open inbox");
    visual.run_until_parked();
    visual.simulate_keystrokes(agent);
    visual.simulate_keystrokes(model);
    visual.run_until_parked();
    window
        .update(visual, |shell, _, cx| {
            assert!(
                !shell.composer.read(cx).picker_menu_open(),
                "inbox_open 时 Ctrl+Shift+A/M 必须被阻断"
            );
            shell.state.inbox_open = false;
        })
        .expect("read inbox block");
    // 模态激活时不穿透。
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("open settings modal");
    visual.run_until_parked();
    visual.simulate_keystrokes(agent);
    visual.simulate_keystrokes(model);
    visual.run_until_parked();
    window
        .read_with(visual, |shell, cx| {
            assert!(shell.state.overlay.modal_open());
            assert!(
                !shell.composer.read(cx).picker_menu_open(),
                "模态激活时 Ctrl+Shift+A/M 不得穿透到输入舱选择器"
            );
        })
        .expect("read modal block");
}

#[gpui::test]
fn timeline_copy_selection_and_quote_toasts_stay_distinct(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(px_size(), WorkbenchShell::new);
    window
        .update(cx, |shell, window, cx| {
            shell.on_timeline_event(
                &TimelineEvent::CopySelection {
                    text: "selected".to_owned(),
                },
                window,
                cx,
            );
            let copied = shell.state.toasts.latest().map(|toast| toast.title.clone());
            assert_eq!(
                copied.as_deref(),
                Some(crate::i18n::tr("timeline.selection_copied"))
            );
            shell.on_timeline_event(
                &TimelineEvent::CopyCode {
                    text: "fn main() {}".to_owned(),
                },
                window,
                cx,
            );
            let code = shell.state.toasts.latest().map(|toast| toast.title.clone());
            assert_eq!(
                code.as_deref(),
                Some(crate::i18n::tr("timeline.code_copied"))
            );
            shell.on_timeline_event(
                &TimelineEvent::QuoteSelection {
                    text: "quoted body".to_owned(),
                },
                window,
                cx,
            );
            let quote = shell.state.toasts.latest().map(|toast| toast.title.clone());
            assert_eq!(
                quote.as_deref(),
                Some(crate::i18n::tr("legacy.timeline.quote_inserted"))
            );
        })
        .expect("drive timeline events");
}

#[gpui::test]
fn markdown_file_link_prefers_diff_then_falls_back_to_files_filter(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let mut snapshot = refresh_fixture("active");
    snapshot.sessions[0].target = soxu_protocol::SessionTarget::Workspace {
        workspace_id: "w".to_owned(),
    };
    let window = cx.open_window(px_size(), WorkbenchShell::new);
    let (connection, mut request) = DaemonConnection::recording();
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.daemon.status.capabilities =
                Some(soxu_protocol::DaemonFeatureSet::from_features([
                    soxu_protocol::DaemonFeature::WorkspaceDiff,
                ]));
            shell.apply_authoritative_snapshot(
                Arc::new(snapshot),
                SnapshotSource::Handshake,
                window,
                cx,
            );
            shell.state.active_workspace = Some("w".to_owned());
            shell
                .state
                .right_panel
                .diff
                .set_files(vec![crate::right_panel::DiffFile::new(
                    GitPathChange {
                        kind: GitPathChangeKind::Modified,
                        path: "src/a.rs".to_owned(),
                        previous_path: None,
                    },
                    2,
                    1,
                )]);
            shell.state.right_panel.diff.load = crate::right_panel::DiffLoadState::Ready;
            shell.on_timeline_event(
                &TimelineEvent::OpenLink {
                    target: "src/a.rs:12".to_owned(),
                },
                window,
                cx,
            );
            assert_eq!(
                shell.state.right_panel.active,
                crate::right_panel::RightPanelTab::Diff
            );
            assert_eq!(
                shell.state.right_panel.diff.selected_path(),
                Some("src/a.rs")
            );
            assert_eq!(
                shell.state.right_panel.diff.patch,
                crate::right_panel::PatchState::Loading,
                "命中 Diff 文件必须进入真实加载态"
            );
            let toast = shell.state.toasts.latest().expect("located toast");
            assert!(toast.title.contains("src/a.rs:12"));
            assert_eq!(
                toast.detail.as_deref(),
                Some(
                    crate::i18n::tf("timeline.file_located_line", &[("line", "12".to_owned())])
                        .as_str()
                )
            );

            shell.state.right_panel.diff.set_files(Vec::new());
            shell.state.right_panel.files =
                crate::right_panel::FileTree::from_paths(["src/a.rs", "docs/b.md"]);
            shell.on_timeline_event(
                &TimelineEvent::OpenLink {
                    target: "src/a.rs:12".to_owned(),
                },
                window,
                cx,
            );
            assert_eq!(
                shell.state.right_panel.active,
                crate::right_panel::RightPanelTab::Files
            );
            assert!(!shell.state.overlay.right_drawer_open());
            assert_eq!(shell.state.right_panel.file_filter, "src/a.rs");
            assert!(
                shell
                    .state
                    .right_panel
                    .visible_file_paths()
                    .contains(&"src/a.rs".to_owned())
            );
        })
        .expect("drive file links");
    let sent = loop {
        let next = request().expect("Markdown Diff 链接必须发出 ReadDiffReview 请求");
        if matches!(
            &next.operation,
            crate::daemon::WorkerRequest::Rpc(command)
                if matches!(command.as_ref(), RpcCommand::ReadDiffReview(_))
        ) {
            break next;
        }
    };
    let crate::daemon::WorkerRequest::Rpc(command) = sent.operation else {
        panic!("Diff 链接必须发送 RPC 命令");
    };
    assert!(
        matches!(
            command.as_ref(),
            RpcCommand::ReadDiffReview(request)
                if request.workspace_id == "w" && request.path == "src/a.rs"
        ),
        "必须真实发出 ReadDiffReview，而不是只预置 Loading 卡死"
    );
}

#[gpui::test]
fn narrow_markdown_file_link_opens_right_drawer(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let mut snapshot = refresh_fixture("active");
    snapshot.sessions[0].target = soxu_protocol::SessionTarget::Workspace {
        workspace_id: "w".to_owned(),
    };
    let window = cx.open_window(gpui::size(px(1000.0), px(720.0)), WorkbenchShell::new);
    let (connection, _request) = DaemonConnection::recording();
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.apply_authoritative_snapshot(
                Arc::new(snapshot),
                SnapshotSource::Handshake,
                window,
                cx,
            );
            shell.state.active_workspace = Some("w".to_owned());
            shell.state.right_panel.files =
                crate::right_panel::FileTree::from_paths(["src/a.rs", "docs/b.md"]);
            assert!(!shell.state.overlay.right_drawer_open());
            shell.on_timeline_event(
                &TimelineEvent::OpenLink {
                    target: "src/a.rs:12".to_owned(),
                },
                window,
                cx,
            );
            assert_eq!(
                shell.state.right_panel.active,
                crate::right_panel::RightPanelTab::Files
            );
            assert!(
                shell.state.overlay.right_drawer_open(),
                "窄屏切 Files 必须同步打开右抽屉"
            );
            assert_eq!(shell.state.right_panel.file_filter, "src/a.rs");
        })
        .expect("narrow file link opens drawer");
}

#[gpui::test]
fn external_markdown_link_is_safe_and_never_panics(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(px_size(), WorkbenchShell::new);
    window
        .update(cx, |shell, window, cx| {
            shell.on_timeline_event(
                &TimelineEvent::OpenLink {
                    target: "https://example.com/docs".to_owned(),
                },
                window,
                cx,
            );
            let toast = shell.state.toasts.latest().expect("external link notice");
            assert_eq!(toast.title, crate::i18n::tr("timeline.open_link_external"));
        })
        .expect("drive external link");
}
