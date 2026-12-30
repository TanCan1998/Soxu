//! 引导末步的真实配对和三语渲染回归。

use super::*;

#[gpui::test]
fn onboarding_step_three_requests_retries_and_copies_real_offer(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.reopen_onboarding(window, cx);
            shell.onboarding_next(window, cx);
            shell.onboarding_next(window, cx);
        })
        .expect("离线进入末步");
    let offline = [
        "onboarding-pairing-status:守护进程未连接；连接成功后会自动申请配对载荷。",
        "onboarding-pairing-status:Daemon is offline; a pairing offer will be requested automatically when connected.",
        "onboarding-pairing-status:守護進程未連線；連線成功後會自動申請配對載荷。",
    ];
    for (locale, selector) in ["zh-CN", "en-US", "zh-TW"].into_iter().zip(offline) {
        handle
            .update(cx, |shell, window, cx| {
                let mut prefs = shell.preferences.current().clone();
                prefs.locale = locale.into();
                shell.sync_preferences(prefs, window, cx);
                shell.sync_chrome(cx);
            })
            .expect("三语切换");
        draw(visual);
        assert!(
            visual.debug_bounds(selector).is_some(),
            "实际渲染 {selector}"
        );
    }
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(DaemonUpdate::Status(online()), window, cx);
            shell.sync_chrome(cx);
        })
        .expect("连接后自动申请");
    let initial = next().expect("末步自动生成 Offer");
    assert_eq!(
        initial.operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::CreatePairingOffer {
            transport: PairingTransportMode::LanDirect
        }))
    );
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.refresh_pairing_offer(cx);
            shell.apply_daemon_update(response(initial, RpcResultData::Ack), window, cx);
            shell.sync_chrome(cx);
        })
        .expect("在途不重发，错误进入可重试终态");
    assert!(next().is_none());
    draw(visual);
    let retry = visual
        .debug_bounds("onboarding-pairing-regenerate")
        .expect("重新生成按钮");
    visual.simulate_click(retry.center(), gpui::Modifiers::none());
    let request = next().expect("显式重试");
    let expires_at = chrono::Utc::now() + chrono::Duration::minutes(5);
    let url = "http://192.168.1.2:7698/#offer=fixture-offer";
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(
                    request,
                    RpcResultData::PairingOfferCreated {
                        offer: PairingOfferPayload {
                            offer_id: "fixture".into(),
                            daemon_fingerprint: "fixture-fingerprint".into(),
                            endpoint_url: "http://192.168.1.2:7698".into(),
                            transport: PairingTransportMode::LanDirect,
                            one_time_token: "fixture-offer".into(),
                            expires_at,
                        },
                        code: PairingCodeSnapshot {
                            code_id: "fixture-code".into(),
                            six_digit_code: "123456".into(),
                            offer_url: url.into(),
                            expires_at,
                            ttl_seconds: 300,
                        },
                    },
                ),
                window,
                cx,
            )
        })
        .expect("返回真实配对载荷");
    draw(visual);
    for selector in [
        "onboarding-pairing-code",
        "onboarding-pairing-countdown",
        "onboarding-pairing-url",
    ] {
        assert!(
            visual.debug_bounds(selector).is_some(),
            "实际显示 {selector}"
        );
    }
    assert!(next().is_none());
    let copy = visual
        .debug_bounds("onboarding-pairing-copy")
        .expect("复制完整链接");
    visual.simulate_click(copy.center(), gpui::Modifiers::none());
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(url)
    );
    let regenerate = visual
        .debug_bounds("onboarding-pairing-regenerate")
        .expect("重新生成");
    visual.simulate_click(regenerate.center(), gpui::Modifiers::none());
    assert!(
        matches!(next().expect("同模式也重新生成").operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::CreatePairingOffer { .. }))
    );
    assert!(next().is_none());
}

#[gpui::test]
fn onboarding_loopback_offer_disables_copy_and_explains_configuration(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            let mut prefs = shell.preferences.current().clone();
            prefs.locale = "en-US".into();
            shell.sync_preferences(prefs, window, cx);
            shell.reopen_onboarding(window, cx);
            shell.onboarding_next(window, cx);
            shell.onboarding_next(window, cx);
            shell.apply_daemon_update(DaemonUpdate::Status(online()), window, cx);
        })
        .expect("进入末步并连接");
    let request = next().expect("真实申请");
    let expires_at = chrono::Utc::now() + chrono::Duration::minutes(5);
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(
                    request,
                    RpcResultData::PairingOfferCreated {
                        offer: PairingOfferPayload {
                            offer_id: "fixture".into(),
                            daemon_fingerprint: "fixture".into(),
                            endpoint_url: "http://127.0.0.1:7698".into(),
                            transport: PairingTransportMode::LanDirect,
                            one_time_token: "fixture".into(),
                            expires_at,
                        },
                        code: PairingCodeSnapshot {
                            code_id: "fixture".into(),
                            six_digit_code: "123456".into(),
                            offer_url: "http://127.0.0.1:7698/#offer=fixture".into(),
                            expires_at,
                            ttl_seconds: 300,
                        },
                    },
                ),
                window,
                cx,
            );
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("unchanged".into()));
            shell.copy_onboarding_offer(cx);
        })
        .expect("直接入口也拒绝");
    draw(visual);
    assert!(visual.debug_bounds("onboarding-pairing-status:The current daemon address cannot be reached from another device. Configure a LAN-accessible listener and connection endpoint, or use a relay, then regenerate the pairing link.").is_some());
    let copy = visual
        .debug_bounds("onboarding-pairing-copy")
        .expect("复制按钮");
    visual.simulate_click(copy.center(), gpui::Modifiers::none());
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("unchanged")
    );
}
