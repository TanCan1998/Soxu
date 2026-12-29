//! 环境诊断端到端回归：记录真实壳层 RPC，不启动外部 CLI 或守护进程。

use super::*;

mod connection_generation_tests;
mod reconnect_tests;
use crate::daemon::{
    ConnectionState, DaemonConnection, DaemonStatus, DaemonUpdate, RequestOutcome, WorkerRequest,
};
use crate::i18n::MsgKey;
use crate::preview::PreviewTimeline;
use crate::settings::SettingsSection;
use crate::shell::WorkbenchShell;
use crate::timeline::model::TimelineSnapshot;
use crate::ui::views::WorkbenchHost;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use soxu_protocol::{
    EnvironmentDiagnostics, EnvironmentMode, NativeCliDiagnostics, ProbeStatus, RpcCommand,
    RpcResultData, StateSnapshot,
};
use std::sync::Arc;

fn online() -> DaemonStatus {
    DaemonStatus {
        state: ConnectionState::Online,
        capabilities: Some(DaemonFeatureSet::from_features([
            DaemonFeature::EnvironmentDiagnostics,
        ])),
        ..Default::default()
    }
}

fn handshake(
    shell: &mut WorkbenchShell,
    window: &mut Window,
    cx: &mut Context<WorkbenchShell>,
    status: DaemonStatus,
) {
    shell.apply_daemon_update(
        DaemonUpdate::Snapshot {
            snapshot: Arc::new(StateSnapshot::default()),
            status,
        },
        window,
        cx,
    );
}

fn ready() -> EnvironmentDiagnostics {
    EnvironmentDiagnostics {
        mode: EnvironmentMode::MagpieManaged,
        gateway_checked: true,
        gateway_reachable: true,
        gateway_latency_ms: Some(3),
        native_clis: vec![NativeCliDiagnostics {
            agent_id: "claude".into(),
            display_name: "Claude".into(),
            installed: true,
            version: Some("1.2.3".into()),
            executable_status: ProbeStatus::Available,
            config_status: ProbeStatus::Available,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn setup(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
}

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

fn locale(handle: WindowHandle<WorkbenchShell>, cx: &mut TestAppContext, locale: &str) {
    handle
        .update(cx, |shell, window, cx| {
            let mut preferences = shell.preferences.current().clone();
            preferences.locale = locale.into();
            preferences.reduce_motion = true;
            shell.sync_preferences(preferences, window, cx);
            shell.sync_chrome(cx);
        })
        .expect("切换语言");
}

// GPUI 的 debug_bounds 接受静态选择器；每种语言断言实际绘制的完整文本。
const ONBOARDING_LOADING: [&str; 3] = [
    "onboarding-diagnostics:loading:正在探测本机环境…",
    "onboarding-diagnostics:loading:Probing local environment…",
    "onboarding-diagnostics:loading:正在探測本機環境…",
];
const ONBOARDING_FAILED: [&str; 3] = [
    "onboarding-diagnostics:failed:守护进程返回了与请求不匹配的结果",
    "onboarding-diagnostics:failed:The daemon returned a result that does not match the request",
    "onboarding-diagnostics:failed:守護進程回傳了與請求不符的結果",
];
const ONBOARDING_READY: [&str; 3] = [
    "onboarding-diagnostics:ready:已检出 1 个可用 CLI",
    "onboarding-diagnostics:ready:Detected 1 available CLIs",
    "onboarding-diagnostics:ready:已檢出 1 個可用 CLI",
];
const SETTINGS_LOADING: [&str; 3] = [
    "settings-diagnostics:loading:正在探测本机环境…",
    "settings-diagnostics:loading:Probing local environment…",
    "settings-diagnostics:loading:正在探測本機環境…",
];
const SETTINGS_FAILED: [&str; 3] = [
    "settings-diagnostics:failed:守护进程返回了与请求不匹配的结果",
    "settings-diagnostics:failed:The daemon returned a result that does not match the request",
    "settings-diagnostics:failed:守護進程回傳了與請求不符的結果",
];
const SETTINGS_READY: [&str; 3] = [
    "settings-diagnostics:ready:网关可达 3ms",
    "settings-diagnostics:ready:Gateway reachable 3ms",
    "settings-diagnostics:ready:閘道可達 3ms",
];
const SETTINGS_CLI: [&str; 3] = [
    "settings-diagnostics-cli:claude:1.2.3:配置目录：可用",
    "settings-diagnostics-cli:claude:1.2.3:Config directory: Available",
    "settings-diagnostics-cli:claude:1.2.3:設定目錄：可用",
];
const STATUSBAR_REASON: [&str; 3] = [
    "statusbar-daemon-reason:找不到 soxu-daemon；请安装或设置 SOXU_DAEMON_BIN",
    "statusbar-daemon-reason:soxu-daemon not found; install it or set SOXU_DAEMON_BIN",
    "statusbar-daemon-reason:找不到 soxu-daemon；請安裝或設定 SOXU_DAEMON_BIN",
];
const LOCALES: [&str; 3] = ["zh-CN", "en-US", "zh-TW"];

fn assert_view(visual: &mut VisualTestContext, selector: &'static str) {
    draw(visual);
    assert!(
        visual.debug_bounds(selector).is_some(),
        "实际绘制缺少 {selector}"
    );
}

fn assert_rescan_tooltip(
    visual: &mut VisualTestContext,
    trigger: &'static str,
    tooltip: &'static str,
) {
    use soxu_ui::components::TOOLTIP_DELAY_MS;
    use std::time::Duration;

    let pointer = visual.debug_bounds(trigger).expect("重扫按钮").center();
    assert!(visual.debug_bounds(tooltip).is_none());
    visual.simulate_mouse_move(pointer, None, gpui::Modifiers::none());
    visual.run_until_parked();
    visual
        .background_executor
        .advance_clock(Duration::from_millis(TOOLTIP_DELAY_MS + 1));
    assert_view(visual, tooltip);
    visual.simulate_mouse_move(gpui::point(px(0.), px(0.)), None, gpui::Modifiers::none());
    draw(visual);
}

#[gpui::test]
fn handshake_diagnostics_once_and_onboarding_reports_each_state(cx: &mut TestAppContext) {
    setup(cx);
    let _first_run = FirstRunFixture::enable();
    let handle = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    assert_view(visual, "onboarding-diagnostics:offline:守护进程未连接");
    assert_rescan_tooltip(
        visual,
        "onboarding-diagnostics-rescan",
        "diagnostics-rescan-tooltip:守护进程未连接",
    );
    let recovery = [
        "onboarding-reconnect-unavailable:请检查 SOXU_DAEMON_ADDR 设置，然后重启 Soxu。",
        "onboarding-reconnect-unavailable:Check the SOXU_DAEMON_ADDR setting, then restart Soxu.",
        "onboarding-reconnect-unavailable:請檢查 SOXU_DAEMON_ADDR 設定，然後重新啟動 Soxu。",
    ];
    for (lang, selector) in LOCALES.into_iter().zip(recovery) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
    }
    let reconnect = visual
        .debug_bounds("onboarding-diagnostics-retry")
        .expect("重连按钮");
    visual.simulate_click(reconnect.center(), gpui::Modifiers::none());
    handle
        .update(cx, |shell, _, _| {
            assert!(shell.connection.is_none());
            assert_eq!(
                shell.state.toasts.iter().count(),
                0,
                "禁用重连不能提示已发出请求"
            );
        })
        .expect("确认未发出重连");

    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            handshake(
                shell,
                window,
                cx,
                DaemonStatus {
                    capabilities: None,
                    ..online()
                },
            );
        })
        .expect("先连接不支持诊断的守护进程");
    locale(handle, cx, "zh-CN");
    assert_view(
        visual,
        "onboarding-diagnostics:unavailable:当前守护进程未提供环境诊断能力",
    );
    assert!(visual.debug_bounds(recovery[0]).is_none());
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            handshake(shell, window, cx, online());
            shell.sync_chrome(cx);
        })
        .expect("握手首屏");
    let request = next().expect("无须打开透视器也会自动请求");
    assert!(
        matches!(request.operation, WorkerRequest::Rpc(command) if *command == RpcCommand::GetEnvironmentDiagnostics)
    );
    assert!(next().is_none(), "重复刷新壳层不得重发");
    for (lang, selector) in LOCALES.into_iter().zip(ONBOARDING_LOADING) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
    }
    let button = visual
        .debug_bounds("onboarding-diagnostics-rescan")
        .expect("检测按钮");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    assert!(next().is_none(), "Loading 禁止重复点击");
    // 非预期载荷必须关闭在途态，显示可恢复错误而非永久等待。
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: request.request_id,
                    outcome: RequestOutcome::Ok(Box::new(RpcResultData::Ack)),
                },
                window,
                cx,
            );
            shell.sync_chrome(cx);
        })
        .expect("回填失败");
    for (lang, selector) in LOCALES.into_iter().zip(ONBOARDING_FAILED) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
        assert!(next().is_none(), "失败不得循环自动请求");
    }
    let button = visual
        .debug_bounds("onboarding-diagnostics-rescan")
        .expect("重试按钮");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    let retry = next().expect("失败后手动重试");
    assert!(
        matches!(retry.operation, WorkerRequest::Rpc(command) if *command == RpcCommand::GetEnvironmentDiagnostics)
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: retry.request_id,
                    outcome: RequestOutcome::Ok(Box::new(RpcResultData::EnvironmentDiagnostics(
                        ready(),
                    ))),
                },
                window,
                cx,
            );
            let context = shell.overlay_host.read(cx).context();
            assert_eq!(context.magpie_managed, Some(true));
            assert_eq!(context.available_clis, ["claude"]);
            assert_eq!(
                shell.statusbar.read(cx).displayed_extras(),
                Some((0, Some(true)))
            );
        })
        .expect("诊断立即贯通三处投影");
    for (lang, selector) in LOCALES.into_iter().zip(ONBOARDING_READY) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
    }
    assert!(next().is_none());
}

#[gpui::test]
fn agents_section_requests_idle_once_renders_failure_and_ready_in_three_locales(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let handle = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status = online();
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开设置非 Agents 分区");
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(SettingsSection::Agents),
                window,
                cx,
            );
        })
        .expect("切入 Agents");
    let request = next().expect("分区自动请求 Idle 诊断");
    assert!(
        matches!(request.operation, WorkerRequest::Rpc(command) if *command == RpcCommand::GetEnvironmentDiagnostics)
    );
    for (lang, selector) in LOCALES.into_iter().zip(SETTINGS_LOADING) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
    }
    let button = visual
        .debug_bounds("settings-agents-rescan")
        .expect("设置重新探测");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: request.request_id,
                    outcome: RequestOutcome::Ok(Box::new(RpcResultData::Ack)),
                },
                window,
                cx,
            );
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(SettingsSection::Agents),
                window,
                cx,
            );
        })
        .expect("失败后重新进入设置");
    for (lang, selector) in LOCALES.into_iter().zip(SETTINGS_FAILED) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
        assert!(next().is_none(), "重新进入分区也不得循环重发失败请求");
    }
    let button = visual
        .debug_bounds("settings-agents-rescan")
        .expect("失败后重试");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    let retry = next().expect("手动重新探测");
    assert!(
        matches!(retry.operation, WorkerRequest::Rpc(command) if *command == RpcCommand::GetEnvironmentDiagnostics)
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: retry.request_id,
                    outcome: RequestOutcome::Ok(Box::new(RpcResultData::EnvironmentDiagnostics(
                        ready(),
                    ))),
                },
                window,
                cx,
            );
        })
        .expect("真实诊断结果");
    for ((lang, selector), cli) in LOCALES.into_iter().zip(SETTINGS_READY).zip(SETTINGS_CLI) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
        assert!(visual.debug_bounds(cli).is_some());
    }
    assert!(next().is_none());
    locale(handle, cx, "zh-CN");
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(DaemonUpdate::Status(DaemonStatus::offline()), window, cx);
        })
        .expect("断连后显示禁用原因");
    assert_view(visual, "settings-diagnostics:offline:守护进程未连接");
    handle
        .update(cx, |shell, window, cx| {
            handshake(
                shell,
                window,
                cx,
                DaemonStatus {
                    capabilities: None,
                    ..online()
                },
            );
        })
        .expect("新连接不支持诊断");
    assert_view(
        visual,
        "settings-diagnostics:unavailable:当前守护进程未提供环境诊断能力",
    );
    assert_rescan_tooltip(
        visual,
        "settings-agents-rescan",
        "diagnostics-rescan-tooltip:当前守护进程未提供环境诊断能力",
    );
    assert!(next().is_none());
}

#[gpui::test]
fn inspector_explains_disabled_rescan(cx: &mut TestAppContext) {
    setup(cx);
    let handle = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Inspector), window, cx);
        })
        .expect("离线打开透视器");
    assert_view(visual, "inspector-diagnostics:offline:守护进程未连接");
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            handshake(
                shell,
                window,
                cx,
                DaemonStatus {
                    capabilities: None,
                    ..online()
                },
            );
        })
        .expect("连接不支持诊断的守护进程");
    assert_view(
        visual,
        "inspector-diagnostics:unavailable:当前守护进程未提供环境诊断能力",
    );
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            handshake(shell, window, cx, online())
        })
        .expect("连接支持诊断的守护进程");
    assert!(matches!(
        next().expect("发送自动探测").operation,
        WorkerRequest::Rpc(command) if *command == RpcCommand::GetEnvironmentDiagnostics
    ));
    for (lang, selector) in LOCALES.into_iter().zip([
        "inspector-diagnostics:loading:正在探测本机环境…",
        "inspector-diagnostics:loading:Probing local environment…",
        "inspector-diagnostics:loading:正在探測本機環境…",
    ]) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
    }
    assert_rescan_tooltip(
        visual,
        "inspector-diagnostics-rescan",
        "diagnostics-rescan-tooltip:正在探測本機環境…",
    );
}

#[gpui::test]
fn disconnected_statusbar_displays_localized_autostart_reason(cx: &mut TestAppContext) {
    setup(cx);
    let handle = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            let source = crate::i18n::LocalizedSource::new(MsgKey::DaemonAutostartMissing.as_str());
            shell.apply_daemon_update(
                DaemonUpdate::Status(DaemonStatus {
                    last_error: Some(source.render()),
                    last_error_source: Some(source),
                    ..Default::default()
                }),
                window,
                cx,
            );
        })
        .expect("收到自启缺失错误");
    for (lang, selector) in LOCALES.into_iter().zip(STATUSBAR_REASON) {
        locale(handle, cx, lang);
        assert_view(visual, selector);
        assert!(visual.debug_bounds("statusbar-reconnect").is_some());
    }
}

#[gpui::test]
fn statusbar_relocalizes_transport_and_redacted_endpoint_errors(cx: &mut TestAppContext) {
    use crate::daemon::DaemonEndpoint;
    use crate::i18n::wave_f1_text::daemon as copy;

    const PRIVATE_INPUT: &str = "ws://private-fixture@127.0.0.1:7698/ws";
    const TRANSPORT: [&str; 3] = [
        "无法连接守护进程：fixture I/O",
        "Cannot connect to daemon: fixture I/O",
        "無法連線守護進程：fixture I/O",
    ];
    const ENDPOINT: [&str; 3] = [
        "SOXU_DAEMON_ADDR 格式无效。请改为 IP 地址加端口（例如 127.0.0.1:7698），然后重启 Soxu。",
        "Invalid SOXU_DAEMON_ADDR format. Set an IP address and port (for example, 127.0.0.1:7698), then restart Soxu.",
        "SOXU_DAEMON_ADDR 格式無效。請改為 IP 位址加連接埠（例如 127.0.0.1:7698），然後重新啟動 Soxu。",
    ];
    setup(cx);
    let handle = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let invalid = DaemonEndpoint::parse(PRIVATE_INPUT).expect_err("拒绝非地址输入");
    assert!(!format!("{invalid:?}").contains("private-fixture"));
    assert!(!invalid.to_string().contains("private-fixture"));
    for (source, expected) in [
        (copy::connect_failed_source("fixture I/O"), TRANSPORT),
        (invalid.localized_source(), ENDPOINT),
    ] {
        handle
            .update(cx, |shell, window, cx| {
                let mut status = DaemonStatus::offline();
                status.set_error_source(source);
                shell.apply_daemon_update(DaemonUpdate::Status(status), window, cx);
            })
            .expect("收到离线错误");
        for (lang, text) in LOCALES.into_iter().zip(expected) {
            locale(handle, cx, lang);
            handle
                .update(cx, |shell, _, cx| {
                    assert_eq!(shell.daemon.status.last_error.as_deref(), Some(text));
                    assert_eq!(shell.statusbar.read(cx).displayed_reason(), Some(text));
                })
                .expect("当前语言的连接错误不包含配置原文");
        }
    }
}
