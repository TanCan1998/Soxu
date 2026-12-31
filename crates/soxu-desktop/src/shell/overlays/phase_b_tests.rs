//! Phase 1-B：实际 GPUI 壳层、录制 RPC 及剪贴板回归，不连接真实宿主。

use super::*;
use crate::daemon::{
    ConnectionState, DaemonConnection, DaemonStatus, DaemonUpdate, RecordedRequest, RequestOutcome,
    WorkerRequest,
};
use crate::i18n::{MsgKey, tr};
use crate::preview::PreviewTimeline;
use crate::settings::SettingsPatch;
use crate::shell::WorkbenchShell;
use crate::timeline::model::TimelineSnapshot;
use crate::ui::requests::PendingRequestKind;
use crate::ui::views::WorkbenchHost;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use soxu_protocol::{
    EnvironmentDiagnostics, GitPathChange, GitPathChangeKind, PairingCodeSnapshot,
    PairingOfferPayload, PairingTransportMode, PermissionLevel, RpcCommand, RpcResultData,
    StateSnapshot,
};
use std::sync::Arc;
use std::time::Duration;

fn mount(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<WorkbenchShell>,
    impl FnMut() -> Option<RecordedRequest> + use<>,
) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let (connection, next) = DaemonConnection::recording();
    window
        .update(cx, |shell, _, _| shell.connection = Some(connection))
        .expect("安装录制连接");
    (window, next)
}

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

fn online() -> DaemonStatus {
    DaemonStatus {
        state: ConnectionState::Online,
        ..Default::default()
    }
}

fn response(request: RecordedRequest, result: RpcResultData) -> DaemonUpdate {
    DaemonUpdate::Response {
        request_id: request.request_id,
        outcome: RequestOutcome::Ok(Box::new(result)),
    }
}

#[gpui::test]
fn periodic_probe_pauses_on_blur_and_reuses_inflight_gate(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            window.activate_window();
            shell.periodic_probe_enabled = true;
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(StateSnapshot::default()),
                    status: DaemonStatus {
                        capabilities: Some(DaemonFeatureSet::from_features([
                            DaemonFeature::EnvironmentDiagnostics,
                        ])),
                        ..online()
                    },
                },
                window,
                cx,
            );
            let mut preferences = shell.preferences.current().clone();
            preferences.probe_interval_sec = 15;
            shell.sync_preferences(preferences, window, cx);
        })
        .expect("连接并启用真实周期定时器");
    let initial = next().expect("握手探测");
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(
                    initial,
                    RpcResultData::EnvironmentDiagnostics(EnvironmentDiagnostics::default()),
                ),
                window,
                cx,
            )
        })
        .expect("初始探测完成");
    draw(visual);
    let advance = |visual: &mut VisualTestContext, duration| {
        visual.background_executor.advance_clock(duration);
        visual.run_until_parked();
    };
    advance(visual, Duration::from_secs(14));
    assert!(next().is_none());
    visual.deactivate_window();
    assert!(!visual.update(|window, _| window.is_window_active()));
    advance(visual, Duration::from_secs(2));
    assert!(next().is_none(), "失焦到点也不发起探测");
    visual.update(|window, _| window.activate_window());
    advance(visual, Duration::from_millis(120));
    let periodic = next().expect("激活后到点自动探测");
    assert_eq!(
        periodic.operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::GetEnvironmentDiagnostics))
    );
    advance(visual, Duration::from_secs(60));
    assert!(next().is_none(), "在途期间不重发");
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: periodic.request_id,
                    outcome: RequestOutcome::Failed(Box::new(crate::daemon::transport_error(
                        "fixture", "retry",
                    ))),
                },
                window,
                cx,
            );
            assert!(shell.state.toasts.is_empty(), "周期错误不打断交互");
            let mut preferences = shell.preferences.current().clone();
            preferences.probe_interval_sec = 60;
            shell.sync_preferences(preferences, window, cx);
        })
        .expect("失败结算并变更周期");
    advance(visual, Duration::from_secs(20));
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            let mut preferences = shell.preferences.current().clone();
            preferences.probe_interval_sec = 15;
            shell.sync_preferences(preferences, window, cx);
        })
        .expect("缩短周期");
    advance(visual, Duration::from_millis(120));
    assert!(
        matches!(next().expect("新周期立即生效").operation, WorkerRequest::Rpc(command) if *command == RpcCommand::GetEnvironmentDiagnostics)
    );
}

#[gpui::test]
fn new_chats_use_persisted_permission(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online();
            shell.apply_settings_patch(
                SettingsPatch::PermissionLevel(PermissionLevel::ReadOnly),
                window,
                cx,
            );
            shell.dispatch_workbench(WorkbenchAction::CreateQuickChat, window, cx);
            shell.submit_first_message("fixture".into(), Vec::new(), cx);
            shell.send_request(
                PendingRequestKind::CreateSession,
                RpcCommand::CreateSession {
                    target: soxu_protocol::SessionTarget::Workspace {
                        workspace_id: "workspace".into(),
                    },
                    title: None,
                    agent_id: "claude".into(),
                    model_id: None,
                    permission: None,
                    thinking: None,
                },
                cx,
            );
        })
        .expect("从真实设置及两个建聊入口发起请求");
    assert!(
        matches!(next().expect("偏好更新").operation, WorkerRequest::Rpc(command) if matches!(&*command, RpcCommand::UpdatePreferences(p) if p.default_perm_mode == PermissionLevel::ReadOnly))
    );
    for _ in 0..2 {
        assert!(
            matches!(next().expect("新建对话").operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::CreateQuickChat { permission: Some(PermissionLevel::ReadOnly), .. }))
        );
    }
    assert!(
        matches!(next().expect("新建会话").operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::CreateSession { permission: Some(PermissionLevel::ReadOnly), .. }))
    );
    assert!(next().is_none());
}

fn dirty_workspace(shell: &mut WorkbenchShell, cx: &mut Context<WorkbenchShell>) {
    shell.state.active_workspace = Some("workspace".into());
    shell.state.right_panel.rebind_workspace(Some("workspace"));
    shell.sync_chrome(cx);
    shell
        .state
        .right_panel
        .diff
        .set_files(vec![crate::right_panel::DiffFile::new(
            GitPathChange {
                path: "src/lib.rs".into(),
                previous_path: None,
                kind: GitPathChangeKind::Modified,
            },
            1,
            1,
        )]);
    shell.state.right_panel.diff.load = crate::right_panel::DiffLoadState::Ready;
}

#[gpui::test]
fn commit_previews_follow_emoji_preference_and_send_same_text(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online();
            dirty_workspace(shell, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Commit), window, cx);
            shell.overlay_host.update(cx, |host, cx| {
                host.fields
                    .commit_summary
                    .update(cx, |field, cx| field.set_value("fixture summary", cx));
                host.fields
                    .commit_scope
                    .update(cx, |field, cx| field.set_value("desktop", cx));
                host.sync_commit_fields(cx);
                let fields = &host.fields;
                assert_eq!(fields.commit_summary.read(cx).text(), "fixture summary");
            });
            shell.preview_commit(window, cx);
        })
        .expect("打开真实提交预演");
    assert!(
        matches!(next().expect("预演").operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::PreviewStructuredCommit(ref request) if request.message == "✨ feat(desktop): fixture summary"))
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_settings_patch(SettingsPatch::ToggleCommitEmojiPrefix, window, cx);
            assert!(
                shell.overlay_host.read(cx).commit.can_preview(),
                "实际字段已同步到预演草稿"
            );
            assert_eq!(
                shell.overlay_host.read(cx).commit.draft.first_line(),
                "feat(desktop): fixture summary"
            );
            shell.preview_commit(window, cx);
        })
        .expect("偏好切换使旧预演失效并即时生成无前缀消息");
    assert!(
        matches!(next().expect("更新偏好").operation, WorkerRequest::Rpc(command) if matches!(&*command, RpcCommand::UpdatePreferences(p) if !p.commit_emoji_prefix))
    );
    assert!(
        matches!(next().expect("重新预演").operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::PreviewStructuredCommit(ref request) if request.message == "feat(desktop): fixture summary"))
    );
}

#[gpui::test]
fn close_and_forget_require_second_click_only_when_enabled(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = DaemonStatus {
                capabilities: Some(DaemonFeatureSet::from_features([
                    DaemonFeature::WorkspaceRegistry,
                ])),
                ..online()
            };
            let mut snapshot = crate::shell::tests::refresh_fixture("session");
            snapshot
                .workspaces
                .push(crate::shell::tests::workspace_fixture(
                    "session",
                    "workspace",
                ));
            snapshot.sessions[0].target = soxu_protocol::SessionTarget::Workspace {
                workspace_id: "workspace".into(),
            };
            shell
                .state
                .tabs
                .open(crate::ui::tabs::SessionTab::from_summary(
                    &snapshot.sessions[0],
                ));
            shell.daemon.projection.apply_snapshot(Arc::new(snapshot));
            dirty_workspace(shell, cx);
            shell.dispatch_workbench(WorkbenchAction::CloseActiveTab, window, cx);
            assert!(!shell.state.tabs.is_empty());
            assert_eq!(
                shell.state.toasts.latest().expect("确认提示").title,
                tr(MsgKey::WorkspaceCloseDirty.as_str())
            );
            shell.dispatch_workbench(WorkbenchAction::CloseTab("session".into()), window, cx);
            assert!(shell.state.tabs.is_empty());
            shell.dispatch_workbench(
                WorkbenchAction::ForgetWorkspace("workspace".into()),
                window,
                cx,
            );
            assert_eq!(
                shell.state.toasts.latest().expect("确认提示").title,
                tr(MsgKey::WorkspaceForgetDirty.as_str())
            );
        })
        .expect("未提交变更须重复同一操作");
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ForgetWorkspace("workspace".into()),
                window,
                cx,
            )
        })
        .expect("确认移除");
    assert!(
        matches!(next().expect("确认后发送").operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::ForgetWorkspace { .. }))
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_settings_patch(SettingsPatch::ToggleWarnUncommitted, window, cx);
            dirty_workspace(shell, cx);
            shell.state.tabs.open(crate::ui::tabs::SessionTab::new(
                "session",
                "fixture",
                "claude",
                crate::ui::tabs::TabStatus::Idle,
            ));
            shell.dispatch_workbench(WorkbenchAction::CloseActiveTab, window, cx);
            assert!(shell.state.tabs.is_empty());
            shell.dispatch_workbench(
                WorkbenchAction::ForgetWorkspace("workspace".into()),
                window,
                cx,
            );
        })
        .expect("关闭提醒后直接移除");
    assert!(
        matches!(next().expect("设置更新").operation, WorkerRequest::Rpc(command) if matches!(&*command, RpcCommand::UpdatePreferences(p) if !p.warn_uncommitted_on_close))
    );
    assert!(
        matches!(next().expect("直接发送").operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::ForgetWorkspace { .. }))
    );
}

#[gpui::test]
fn environment_clipboard_uses_home_setting(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let path = "/home/example/project";
    handle
        .update(cx, |shell, _, cx| {
            shell.daemon.status = online();
            shell.overlay_host.update(cx, |host, _| {
                host.inspector.diagnostics = data::Load::Failed(path.into())
            });
            shell.copy_environment_summary(cx);
        })
        .expect("默认脱敏复制");
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("~/project")
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_settings_patch(SettingsPatch::ToggleRedactHome, window, cx);
            shell.copy_environment_summary(cx);
        })
        .expect("设置关闭后复制同一数据");
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(path)
    );
    assert!(next().is_some());
}

#[gpui::test]
fn inspector_failure_render_and_clipboard_never_expose_credentials(cx: &mut TestAppContext) {
    let (handle, _) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = DaemonStatus {
                capabilities: Some(DaemonFeatureSet::from_features([
                    DaemonFeature::EnvironmentDiagnostics,
                ])),
                ..online()
            };
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Inspector), window, cx);
            shell.overlay_host.update(cx, |host, cx| {
                host.inspector.diagnostics =
                    data::Load::Failed("https://person:fixture@host".into());
                cx.notify();
            });
            shell.sync_chrome(cx);
            shell.copy_environment_summary(cx);
        })
        .expect("失败投影");
    draw(visual);
    assert!(
        visual
            .debug_bounds("inspector-diagnostics:failed:••••••••")
            .is_some()
    );
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(crate::modals::inspector::MASK)
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_settings_patch(SettingsPatch::ToggleRedactHome, window, cx);
            shell.copy_environment_summary(cx);
        })
        .expect("关闭路径脱敏");
    draw(visual);
    assert!(
        visual
            .debug_bounds("inspector-diagnostics:failed:••••••••")
            .is_some()
    );
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(crate::modals::inspector::MASK)
    );
}

#[gpui::test]
fn inspector_failure_render_and_clipboard_mask_url_query_and_fragment(cx: &mut TestAppContext) {
    let (handle, _) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = DaemonStatus {
                capabilities: Some(DaemonFeatureSet::from_features([
                    DaemonFeature::EnvironmentDiagnostics,
                ])),
                ..online()
            };
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Inspector), window, cx);
        })
        .expect("打开诊断面板");
    let cases = [
        (
            "https://example.test/download?sig=fixture",
            format!(
                "https://example.test/download{}",
                crate::modals::inspector::MASK
            ),
        ),
        (
            "wss://example.test/socket#offer=fixture",
            crate::modals::inspector::MASK.to_owned(),
        ),
        (
            "http://example.test/callback?sig=fixture#view=fixture",
            format!(
                "http://example.test/callback{}",
                crate::modals::inspector::MASK
            ),
        ),
    ];
    for pass in 0..2 {
        if pass == 1 {
            handle
                .update(cx, |shell, window, cx| {
                    shell.apply_settings_patch(SettingsPatch::ToggleRedactHome, window, cx);
                })
                .expect("关闭路径脱敏");
        }
        for (raw, expected) in &cases {
            let selector: &'static str =
                Box::leak(format!("inspector-diagnostics:failed:{expected}").into_boxed_str());
            assert!(!selector.contains("sig="));
            assert!(!selector.contains("fixture"));
            handle
                .update(cx, |shell, _, cx| {
                    shell.overlay_host.update(cx, |host, cx| {
                        host.inspector.diagnostics = data::Load::Failed((*raw).to_owned());
                        cx.notify();
                    });
                    shell.sync_chrome(cx);
                    shell.copy_environment_summary(cx);
                })
                .expect("失败投影");
            draw(visual);
            assert!(
                visual.debug_bounds(selector).is_some(),
                "错误界面必须显示脱敏后的链接"
            );
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some(expected.as_str())
            );
        }
    }
}

mod pairing_tests;
