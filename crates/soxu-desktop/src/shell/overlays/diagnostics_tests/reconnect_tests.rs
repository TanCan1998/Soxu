//! 使用隔离命令通道验证重连反馈，不启动真实守护进程。

use super::*;
use crate::daemon::RequestError;

#[gpui::test]
fn reconnect_toast_reports_enqueue_failure_instead_of_success(cx: &mut TestAppContext) {
    setup(cx);
    let handle = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    locale(handle, cx, "en-US");
    let (connection, receiver) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.dispatch_workbench(WorkbenchAction::ReconnectDaemon, window, cx);
            let toast = shell.state.toasts.iter().last().expect("重连入队后提示");
            assert_eq!(toast.level, ToastLevel::Info);
            assert_eq!(toast.title, crate::i18n::text::shell::RECONNECT_REQUESTED.text());

            let connection = shell.connection.as_ref().expect("测试连接");
            let error = loop {
                if let Err(error) = connection.request_reconnect() {
                    break error;
                }
            };
            assert_eq!(error, RequestError::channel_full());
            shell.dispatch_workbench(WorkbenchAction::ReconnectDaemon, window, cx);
            let toast = shell.state.toasts.iter().last().expect("队列满时提示失败");
            assert_eq!(toast.level, ToastLevel::Danger);
            assert_eq!(toast.title, "Request could not reach the background worker: Command channel is full; try again shortly");
        })
        .expect("检查成功和队列满时的 Toast");

    drop(receiver);
    handle
        .update(cx, |shell, _, cx| {
            shell.dispatch_action(WorkbenchAction::ReconnectDaemon, cx);
            let toast = shell.state.toasts.iter().last().expect("通道关闭时提示失败");
            assert_eq!(toast.level, ToastLevel::Danger);
            assert_eq!(toast.title, "Request could not reach the background worker: Daemon disconnected; request was not sent");
            assert_eq!(toast.detail.as_deref(), Some("Check the SOXU_DAEMON_ADDR setting, then restart Soxu."));
        })
        .expect("检查无窗口派发路径");
    locale(handle, cx, "zh-CN");
    handle
        .update(cx, |shell, _, _| {
            let toast = shell
                .state
                .toasts
                .iter()
                .last()
                .expect("切换语言保留失败提示");
            assert_eq!(
                toast.title,
                RequestError::thread_closed().summary_source().render()
            );
            assert_eq!(
                toast.detail.as_deref(),
                Some("请检查 SOXU_DAEMON_ADDR 设置，然后重启 Soxu。")
            );
        })
        .expect("检查失败 Toast 重译");
}

#[gpui::test]
fn onboarding_disables_reconnect_when_worker_stream_ends(cx: &mut TestAppContext) {
    setup(cx);
    let _first_run = FirstRunFixture::enable();
    let handle = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, receiver) = DaemonConnection::recording();
    let (updates, stream) = tokio::sync::mpsc::channel(1);
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            WorkbenchShell::pump_daemon_updates(stream, window, cx);
            shell.sync_chrome(cx);
            assert!(shell.overlay_host.read(cx).context().can_reconnect);
        })
        .expect("离线连接句柄仍可投递重连");
    draw(visual);
    const RECOVERY: &str =
        "onboarding-reconnect-unavailable:请检查 SOXU_DAEMON_ADDR 设置，然后重启 Soxu。";
    assert!(visual.debug_bounds(RECOVERY).is_none());

    drop(receiver);
    drop(updates);
    assert_view(visual, RECOVERY);
    let reconnect = visual
        .debug_bounds("onboarding-diagnostics-retry")
        .expect("引导仍明确显示禁用的重连");
    visual.simulate_click(reconnect.center(), gpui::Modifiers::none());
    handle
        .update(cx, |shell, _, cx| {
            assert!(shell.connection.is_some(), "旧句柄仍在，不能只检查 Option");
            assert!(!shell.overlay_host.read(cx).context().can_reconnect);
            assert_eq!(shell.state.toasts.iter().count(), 0, "禁用状态不可点击");
        })
        .expect("检查更新流关闭后的禁用状态");
}
