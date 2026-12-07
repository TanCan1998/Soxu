//! 设置与提交在真实 GPUI 窗口中的交互回归。

use super::*;
use crate::daemon::{ConnectionState, DaemonConnection, WorkerRequest};
use crate::modals::CommitFile;
use crate::preview::PreviewTimeline;
use crate::timeline::model::TimelineSnapshot;
use crate::ui::views::WorkbenchHost;
use gpui::{EntityInputHandler, Focusable, TestAppContext};
use soxu_protocol::{CommitPreviewRequest, RpcCommand};

#[gpui::test]
fn settings_pairing_button_replaces_modal_and_returns_focus(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(crate::settings::SettingsSection::Remote),
                window,
                cx,
            );
        })
        .expect("打开移动遥控设置");
    draw_modal(visual);
    let button = visual
        .debug_bounds("settings-remote-pairing-open")
        .expect("设置中的配对按钮");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    draw_modal(visual);
    handle
        .update(cx, |shell, window, cx| {
            assert!(!shell.state.settings().is_open());
            assert_eq!(
                shell.state.overlay.modals().kind(),
                Some(ModalKind::Pairing)
            );
            assert_eq!(
                shell.overlay_host.read(cx).open_modal(),
                Some(ModalKind::Pairing)
            );
            assert!(
                shell
                    .pairing_field
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
        })
        .expect("配对取焦");
    visual.simulate_keystrokes("escape");
    draw_modal(visual);
    handle
        .update(cx, |shell, window, _| {
            assert!(!shell.state.overlay.modal_open());
            assert!(shell.focus_handles.settings.is_focused(window));
        })
        .expect("关闭配对后还焦设置齿轮");
}

fn draw_modal(visual: &mut gpui::VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

#[gpui::test]
fn accent_editor_rejects_invalid_hex_and_applies_valid_hex(cx: &mut TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开外观设置");
    draw_modal(visual);
    let field = visual
        .debug_bounds("settings-accent-hex")
        .expect("Hex 输入框");
    visual.simulate_click(field.center(), gpui::Modifiers::none());
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#0ag");
    draw_modal(visual);
    assert!(visual.debug_bounds("settings-accent-error").is_some());
    let apply = visual
        .debug_bounds("settings-accent-apply")
        .expect("应用按钮");
    visual.simulate_click(apply.center(), gpui::Modifiers::none());
    assert!(next().is_none(), "非法输入不得发送偏好更新");
    visual.simulate_click(field.center(), gpui::Modifiers::none());
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#0aBcD9");
    draw_modal(visual);
    assert!(visual.debug_bounds("settings-accent-error").is_none());
    visual.simulate_keystrokes("enter");
    let recorded = next().expect("合法颜色已下发");
    let WorkerRequest::Rpc(command) = recorded.operation else {
        panic!("应为 RPC")
    };
    let RpcCommand::UpdatePreferences(preferences) = *command else {
        panic!("应为偏好更新")
    };
    assert_eq!(
        preferences.accent_preset,
        soxu_protocol::AccentPresetId::Custom
    );
    assert_eq!(preferences.custom_accent_hex, "#0aBcD9");
    draw_modal(visual);
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#0ag");
    draw_modal(visual);
    assert!(
        visual.debug_bounds("settings-accent-error").is_some(),
        "应用后仍可从原输入焦点继续编辑"
    );
}

#[gpui::test]
fn reset_all_restores_layout_motion_and_sends_defaults(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let (connection, mut next) = DaemonConnection::recording();
    let defaults = soxu_protocol::SoxuPreferences::default();
    let before = soxu_protocol::SoxuPreferences {
        locale: "en-US".into(),
        reduce_motion: !defaults.reduce_motion,
        left_sidebar_width: defaults.left_sidebar_width + 32,
        right_inspector_width: defaults.right_inspector_width + 32,
        ..defaults.clone()
    };
    let expected = soxu_protocol::SoxuPreferences {
        locale: before.locale.clone(),
        ..defaults
    };
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.sync_preferences(before, window, cx);
            shell.apply_settings_patch(crate::settings::SettingsPatch::ResetAll, window, cx);
            assert_eq!(shell.preferences.current(), &expected);
            assert_eq!(shell.state.settings().preferences(), &expected);
            assert_eq!(shell.state.reduce_motion, expected.reduce_motion);
            assert_eq!(
                shell.state.sidebar.width,
                f32::from(expected.left_sidebar_width)
            );
            assert_eq!(
                shell.state.inspector.width,
                f32::from(expected.right_inspector_width)
            );
        })
        .expect("从壳层应用设置复位");
    assert_eq!(
        next().expect("复位下发偏好").operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::UpdatePreferences(expected)))
    );
}

#[gpui::test]
fn typing_commit_summary_sends_preview_and_edit_discards_old_response(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.overlay_host.update(cx, |host, cx| {
                host.context.connected = true;
                host.layers.push(Layer::Modal(ModalKind::Commit, None));
                host.commit
                    .prepare("workbench", vec![CommitFile::new("src/lib.rs", 2, 1)]);
                assert!(!host.commit.can_preview());
                host.fields.commit_summary.update(cx, |field, cx| {
                    field.replace_text_in_range(None, "完善提交预演", window, cx);
                });
            });
        })
        .expect("输入真实提交简述");
    handle
        .update(cx, |shell, window, cx| {
            assert!(shell.overlay_host.read(cx).commit.can_preview());
            shell.preview_commit(window, cx);
        })
        .expect("生成预演");
    let outgoing = next().expect("预演已发出");
    assert_eq!(
        outgoing.operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::PreviewStructuredCommit(
            CommitPreviewRequest {
                workspace_id: "workbench".into(),
                selected_paths: vec!["src/lib.rs".into()],
                message: "✨ feat: 完善提交预演".into(),
            },
        )))
    );
    handle
        .update(cx, |shell, window, cx| {
            let field = shell.overlay_host.read(cx).fields.commit_summary.clone();
            field.update(cx, |field, cx| {
                field.replace_text_in_range(None, "补充", window, cx)
            });
        })
        .expect("预演在途时继续编辑");
    handle
        .update(cx, |shell, _, cx| {
            let request = shell.requests.context_of(&outgoing.request_id).cloned();
            shell.overlay_host.update(cx, |host, cx| {
                assert!(host.commit.preview.is_idle());
                assert!(!host.apply_failure(
                    crate::ui::requests::PendingRequestKind::CommitPreview,
                    request.as_ref(),
                    "旧预演失败",
                    cx
                ));
                assert!(host.commit.preview.is_idle());
                assert!(host.commit_execute_request().is_none());
            });
        })
        .expect("旧请求失败不能覆盖已编辑的草稿");
}
