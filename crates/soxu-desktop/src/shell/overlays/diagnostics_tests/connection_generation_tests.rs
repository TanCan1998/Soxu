//! 握手代次与断连期间的环境诊断回归。

use super::*;
use crate::daemon::RecordedRequest;
use crate::ui::requests::{PendingRequestKind, RequestContext};

fn start(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<WorkbenchShell>,
    impl FnMut() -> Option<RecordedRequest> + use<>,
) {
    setup(cx);
    let handle = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let (connection, next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            handshake(shell, window, cx, online());
        })
        .expect("首轮握手");
    (handle, next)
}

fn response(request_id: String) -> DaemonUpdate {
    DaemonUpdate::Response {
        request_id,
        outcome: RequestOutcome::Ok(Box::new(RpcResultData::EnvironmentDiagnostics(ready()))),
    }
}

fn take_probe(next: &mut impl FnMut() -> Option<RecordedRequest>) -> String {
    let sent = next().expect("应当发出诊断");
    assert!(
        matches!(sent.operation, WorkerRequest::Rpc(command) if *command == RpcCommand::GetEnvironmentDiagnostics)
    );
    sent.request_id
}

#[gpui::test]
fn ready_reconnects_and_probes_again(cx: &mut TestAppContext) {
    let (handle, mut next) = start(cx);
    let first = take_probe(&mut next);
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(response(first), window, cx);
            assert!(
                shell
                    .overlay_host
                    .read(cx)
                    .inspector
                    .diagnostics
                    .ready()
                    .is_some()
            );
            handshake(shell, window, cx, online());
            let host = shell.overlay_host.read(cx);
            assert!(host.inspector.diagnostics.is_loading());
            assert!(host.context().available_clis.is_empty());
        })
        .expect("Ready 重连");
    take_probe(&mut next);
    assert!(next().is_none());
}

#[gpui::test]
fn loading_ignores_late_offline_and_previous_generation_responses(cx: &mut TestAppContext) {
    let (handle, mut next) = start(cx);
    let first = take_probe(&mut next);
    handle
        .update(cx, |shell, window, cx| {
            let generation = shell.overlay_host.read(cx).inspector.connection_generation;
            let context = RequestContext::EnvironmentDiagnostics {
                generation,
                periodic: false,
            };
            shell.apply_daemon_update(DaemonUpdate::Status(DaemonStatus::offline()), window, cx);
            shell.requests.begin_with_context(
                "offline-late",
                PendingRequestKind::EnvironmentDiagnostics,
                Some(context.clone()),
            );
            shell.apply_daemon_update(response("offline-late".into()), window, cx);
            assert!(
                shell
                    .overlay_host
                    .read(cx)
                    .inspector
                    .diagnostics
                    .is_loading()
            );
            handshake(shell, window, cx, online());
            shell.apply_daemon_update(response(first), window, cx);
            let before = shell.state.toasts.iter().count();
            shell.requests.begin_with_context(
                "old-failure",
                PendingRequestKind::EnvironmentDiagnostics,
                Some(context.clone()),
            );
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: "old-failure".into(),
                    outcome: RequestOutcome::Transport(Box::new(crate::daemon::transport_error(
                        "旧错误",
                        "旧建议",
                    ))),
                },
                window,
                cx,
            );
            assert_eq!(shell.state.toasts.iter().count(), before);
            shell.overlay_host.update(cx, |host, cx| {
                host.apply_result(
                    PendingRequestKind::EnvironmentDiagnostics,
                    Some(&context),
                    &RpcResultData::EnvironmentDiagnostics(ready()),
                    cx,
                );
                host.apply_failure(
                    PendingRequestKind::EnvironmentDiagnostics,
                    Some(&context),
                    "旧错误",
                    cx,
                );
                assert!(host.inspector.diagnostics.is_loading());
            });
        })
        .expect("离线及上一代次的结局不得污染新连接");
    let current = take_probe(&mut next);
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(response(current), window, cx);
            assert!(
                shell
                    .overlay_host
                    .read(cx)
                    .inspector
                    .diagnostics
                    .ready()
                    .is_some()
            );
        })
        .expect("本连接结局仍会应用");
}

#[gpui::test]
fn unsupported_handshake_clears_magpie_and_cli_projections(cx: &mut TestAppContext) {
    let (handle, mut next) = start(cx);
    let first = take_probe(&mut next);
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(response(first), window, cx);
            assert_eq!(
                shell.statusbar.read(cx).displayed_extras(),
                Some((0, Some(true)))
            );
            assert!(
                !shell
                    .overlay_host
                    .read(cx)
                    .context()
                    .available_clis
                    .is_empty()
            );
            shell.apply_daemon_update(
                DaemonUpdate::Status(DaemonStatus {
                    state: ConnectionState::Connecting,
                    ..online()
                }),
                window,
                cx,
            );
            assert_eq!(shell.statusbar.read(cx).displayed_extras(), Some((0, None)));
            assert!(
                shell
                    .overlay_host
                    .read(cx)
                    .context()
                    .available_clis
                    .is_empty()
            );
            handshake(
                shell,
                window,
                cx,
                DaemonStatus {
                    capabilities: None,
                    ..online()
                },
            );
            let host = shell.overlay_host.read(cx);
            assert!(host.inspector.diagnostics.is_idle());
            assert!(host.context().available_clis.is_empty());
            assert_eq!(host.context().magpie_managed, None);
            assert_eq!(shell.statusbar.read(cx).displayed_extras(), Some((0, None)));
        })
        .expect("旧服务端不得显示前一连接的诊断结论");
    assert!(next().is_none());
}
