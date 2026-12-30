//! Wave B 请求回归：真实壳层派发与请求登记按请求标识结算。

use super::*;
use crate::daemon::WorkerRequest;
use gpui::TestAppContext;
use soxu_protocol::SessionTarget;

#[gpui::test]
fn shell_mutations_keep_authoritative_state_on_failure(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let (connection, mut next) = DaemonConnection::recording();
    let mut snapshot = tests::refresh_fixture("original");
    snapshot
        .workspaces
        .push(tests::workspace_fixture("original", "workspace"));
    let snapshot = Arc::new(snapshot);
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::clone(&snapshot),
                    status: DaemonStatus {
                        state: ConnectionState::Online,
                        capabilities: Some(soxu_protocol::DaemonFeatureSet::from_features([
                            soxu_protocol::DaemonFeature::WorkspaceRegistry,
                        ])),
                        ..DaemonStatus::default()
                    },
                },
                window,
                cx,
            );
        })
        .expect("安装记录连接");
    handle
        .update(cx, |shell, _, _| {
            shell
                .state
                .overlay
                .settings_mut()
                .apply_patch(crate::settings::SettingsPatch::ToggleWarnUncommitted)
        })
        .expect("本测试仅验证请求结局");
    let target = SessionTarget::QuickChat {
        chat_id: "original".into(),
    };
    let cases = [
        (
            WorkbenchAction::SetArchived {
                target: target.clone(),
                archived: true,
            },
            RpcCommand::ArchiveTarget {
                target,
                archived: true,
            },
            PendingRequestKind::Archive,
        ),
        (
            WorkbenchAction::ForgetWorkspace("workspace".into()),
            RpcCommand::ForgetWorkspace {
                workspace_id: "workspace".into(),
            },
            PendingRequestKind::ForgetWorkspace,
        ),
        (
            WorkbenchAction::DetachSubagent("subagent".into()),
            RpcCommand::DetachSubagent {
                subagent_id: "subagent".into(),
            },
            PendingRequestKind::DetachSubagent,
        ),
    ];
    for (action, command, kind) in cases {
        handle
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(action, window, cx)
            })
            .expect("用户派发动作");
        let outgoing = next().expect("已发送请求");
        assert_eq!(outgoing.operation, WorkerRequest::Rpc(Box::new(command)));
        handle
            .update(cx, |shell, window, cx| {
                assert_eq!(shell.requests.kind_of(&outgoing.request_id), Some(kind));
                shell.apply_daemon_update(
                    DaemonUpdate::Response {
                        request_id: "stale".into(),
                        outcome: RequestOutcome::Ok(Box::new(RpcResultData::Ack)),
                    },
                    window,
                    cx,
                );
                assert_eq!(shell.requests.kind_of(&outgoing.request_id), Some(kind));
                shell.apply_daemon_update(
                    DaemonUpdate::Response {
                        request_id: outgoing.request_id,
                        outcome: RequestOutcome::Failed(Box::new(crate::daemon::transport_error(
                            "rejected", "retry",
                        ))),
                    },
                    window,
                    cx,
                );
                assert_eq!(shell.state.tabs.active_id(), Some("original"));
                assert_eq!(
                    shell.state.toasts.latest().map(|toast| toast.level),
                    Some(ToastLevel::Danger)
                );
            })
            .expect("按请求 ID 反馈且保持现有会话");
        while next().is_some() {}
    }
}

#[gpui::test]
fn offline_persist_failure_is_visible_and_keeps_state(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    handle
        .update(cx, |shell, window, cx| {
            assert!(shell.connection.is_none(), "无连接即离线路径");
            shell.dispatch_workbench(super::WorkbenchAction::ToggleReduceMotion, window, cx);
            shell.flush_runtime_bindings(window, cx);
            assert!(
                shell.preferences.current().reduce_motion,
                "离线也必须在当前会话生效"
            );
            let toast = shell.state.toasts.latest().expect("落盘失败必须可见");
            let titles: Vec<_> = shell
                .state
                .toasts
                .iter()
                .map(|toast| (toast.level, toast.title.clone()))
                .collect();
            assert_eq!(toast.level, ToastLevel::Danger, "实际队列：{titles:?}");
            assert!(
                titles
                    .iter()
                    .any(|(_, title)| title.starts_with(crate::i18n::text::PREF_SAVE_FAILED.text())),
                "必须提示保存失败，实际：{titles:?}"
            );
            assert!(
                toast
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.contains("应用数据目录权限")),
                "必须给出可执行修复建议"
            );
        })
        .expect("离线偏好落盘失败可见");
}

#[gpui::test]
fn online_preferences_request_rolls_back_on_failure(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let (connection, mut next) = DaemonConnection::recording();
    let mut original = tests::refresh_fixture("original");
    original.preferences.left_sidebar_width = 260;
    let baseline = original.preferences.clone();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(original),
                    status: DaemonStatus {
                        state: ConnectionState::Online,
                        ..DaemonStatus::default()
                    },
                },
                window,
                cx,
            );
            shell.dispatch_workbench(WorkbenchAction::ToggleReduceMotion, window, cx);
        })
        .expect("提交在线偏好");
    let request = next().expect("偏好写入经真实命令通道");
    let mut expected = baseline.clone();
    expected.reduce_motion = true;
    assert_eq!(
        request.operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::UpdatePreferences(expected)))
    );
    handle
        .update(cx, |shell, window, cx| {
            assert_eq!(
                shell.requests.kind_of(&request.request_id),
                Some(PendingRequestKind::UpdatePreferences)
            );
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: request.request_id,
                    outcome: RequestOutcome::Failed(Box::new(crate::daemon::transport_error(
                        "rejected", "retry",
                    ))),
                },
                window,
                cx,
            );
            shell.flush_runtime_bindings(window, cx);
            assert_eq!(shell.preferences.current(), &baseline);
            assert!(!cx.reduce_motion());
            assert_eq!(
                shell.state.toasts.latest().map(|toast| toast.level),
                Some(ToastLevel::Danger)
            );
        })
        .expect("失败回滚至原偏好");
}
