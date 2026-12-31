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
    assert!(visual.debug_bounds("onboarding-pairing-status:The current daemon address cannot be reached from another device. Configure a LAN-accessible listener and connection endpoint, then regenerate the pairing link.").is_some());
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

fn fixture_offer(transport: PairingTransportMode) -> RpcResultData {
    let expires_at = chrono::Utc::now() + chrono::Duration::minutes(5);
    RpcResultData::PairingOfferCreated {
        offer: PairingOfferPayload {
            offer_id: "fixture".into(),
            daemon_fingerprint: "fixture".into(),
            endpoint_url: "http://192.168.1.2:7698".into(),
            transport,
            one_time_token: "fixture".into(),
            expires_at,
        },
        code: PairingCodeSnapshot {
            code_id: "fixture".into(),
            six_digit_code: "123456".into(),
            offer_url: "http://192.168.1.2:7698/#offer=fixture".into(),
            expires_at,
            ttl_seconds: 300,
        },
    }
}

#[gpui::test]
fn pairing_stale_success_and_failure_release_only_matching_request(cx: &mut TestAppContext) {
    use PairingTransportMode::{EncryptedRelay, LanDirect};
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(DaemonUpdate::Status(online()), window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
        })
        .expect("open pairing modal");
    let initial = next().expect("initial offer");
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::SetPairingMode(EncryptedRelay), window, cx);
            assert!(shell.overlay_host.read(cx).pairing.offer.ready().is_none());
        })
        .expect("switch to relay");
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(response(initial, fixture_offer(LanDirect)), window, cx);
            assert!(shell.overlay_host.read(cx).pairing.offer.is_loading());
        })
        .expect("settle stale success");
    let relay = next().expect("relay after stale success");
    assert_eq!(
        relay.operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::CreatePairingOffer {
            transport: EncryptedRelay
        }))
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::SetPairingMode(LanDirect), window, cx);
            shell.dispatch_workbench(WorkbenchAction::SetPairingMode(EncryptedRelay), window, cx);
        })
        .expect("switch away and back");
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            let before = shell.state.toasts.len();
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: relay.request_id,
                    outcome: RequestOutcome::Failed(Box::new(crate::daemon::transport_error(
                        "obsolete", "retry",
                    ))),
                },
                window,
                cx,
            );
            assert_eq!(shell.state.toasts.len(), before);
            assert!(shell.overlay_host.read(cx).pairing.offer.is_loading());
        })
        .expect("settle stale failure");
    let fresh = next().expect("new generation of the same transport");
    assert_eq!(
        fresh.operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::CreatePairingOffer {
            transport: EncryptedRelay
        }))
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(response(fresh, fixture_offer(EncryptedRelay)), window, cx);
            assert_eq!(
                shell
                    .overlay_host
                    .read(cx)
                    .pairing
                    .offer
                    .ready()
                    .expect("current relay offer")
                    .offer
                    .transport,
                EncryptedRelay
            );
        })
        .expect("settle current relay offer");
    assert!(next().is_none());
}

#[gpui::test]
fn disconnect_invalidation_blocks_old_pairing_success_and_failure_toast(cx: &mut TestAppContext) {
    use crate::daemon::RequestOutcome;
    use crate::ui::requests::RequestContext;
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(DaemonUpdate::Status(online()), window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
        })
        .expect("open pairing before disconnect");
    let old_success = next().expect("old connection pairing request");
    handle
        .update(cx, |shell, window, cx| {
            let (transport, generation) = shell
                .overlay_host
                .read(cx)
                .pairing
                .in_flight
                .expect("old pairing request in flight");
            shell.requests.begin_with_context(
                "old-failure",
                PendingRequestKind::PairingOffer,
                Some(RequestContext::PairingOffer {
                    transport,
                    generation,
                }),
            );
            let before = shell.state.toasts.len();
            shell.apply_daemon_update(
                DaemonUpdate::Status(DaemonStatus {
                    state: ConnectionState::Reconnecting {
                        attempt: 1,
                        next_in: Duration::from_millis(20),
                    },
                    ..Default::default()
                }),
                window,
                cx,
            );
            {
                let host = shell.overlay_host.read(cx);
                assert!(host.pairing.offer.is_idle());
                assert_eq!(host.pairing.in_flight, None);
            }
            // 真实断线交付顺序：先失效状态，再旧会话排队成功与在途断线失败。
            shell.apply_daemon_update(
                response(old_success, fixture_offer(PairingTransportMode::LanDirect)),
                window,
                cx,
            );
            shell.apply_daemon_update(
                DaemonUpdate::RequestsFailed {
                    request_ids: vec!["old-failure".into()],
                    outcome: RequestOutcome::Transport(Box::new(crate::daemon::transport_error(
                        "连接已断开",
                        "请重新连接守护进程",
                    ))),
                },
                window,
                cx,
            );
            {
                let host = shell.overlay_host.read(cx);
                assert!(host.pairing.offer.is_idle());
                assert_eq!(host.pairing.in_flight, None);
            }
            assert_eq!(shell.state.toasts.len(), before, "旧断线结局不得弹 Toast");
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(StateSnapshot::default()),
                    status: online(),
                },
                window,
                cx,
            );
        })
        .expect("old pairing outcomes ignored after invalidation");
    let fresh = next().expect("new connection pairing request");
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(fresh, fixture_offer(PairingTransportMode::LanDirect)),
                window,
                cx,
            );
            assert!(shell.overlay_host.read(cx).pairing.offer.ready().is_some());
        })
        .expect("new connection pairing offer applies");
    assert!(next().is_none());
}

#[gpui::test]
fn pairing_reconnect_ignores_previous_connection_result(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(DaemonUpdate::Status(online()), window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
        })
        .expect("open pairing before reconnect");
    let old = next().expect("previous connection offer");
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(DaemonUpdate::Status(DaemonStatus::default()), window, cx);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(StateSnapshot::default()),
                    status: online(),
                },
                window,
                cx,
            );
        })
        .expect("disconnect and handshake");
    let current = next().expect("new connection offer");
    handle
        .update(cx, |shell, window, cx| {
            let in_flight = shell.overlay_host.read(cx).pairing.in_flight;
            let before = shell.state.toasts.len();
            shell.apply_daemon_update(
                response(old, fixture_offer(PairingTransportMode::LanDirect)),
                window,
                cx,
            );
            let data = &shell.overlay_host.read(cx).pairing;
            assert_eq!(data.in_flight, in_flight);
            assert!(data.offer.is_loading());
            assert_eq!(shell.state.toasts.len(), before);
        })
        .expect("ignore prior connection offer");
    assert!(next().is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(current, fixture_offer(PairingTransportMode::LanDirect)),
                window,
                cx,
            );
            assert!(shell.overlay_host.read(cx).pairing.offer.ready().is_some());
        })
        .expect("settle new connection offer");
}

#[gpui::test]
fn pairing_modal_small_viewports_stack_with_margin_and_visible_scroll(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(DaemonUpdate::Status(online()), window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
        })
        .expect("打开配对弹窗");
    let request = next().expect("连接态打开配对弹窗应申请载荷");
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(request, fixture_offer(PairingTransportMode::LanDirect)),
                window,
                cx,
            );
        })
        .expect("应用真实配对载荷");

    // 小视口矩阵：面板留出 ≥20px 边距，纵向堆叠且内容不横向溢出。
    for (width, height) in [(800.0_f32, 480.0_f32), (640.0, 480.0), (800.0, 400.0)] {
        visual.simulate_resize(gpui::size(px(width), px(height)));
        draw(visual);
        let label = format!("{width}x{height}");
        let panel = visual
            .debug_bounds("soxu-dialog-panel")
            .unwrap_or_else(|| panic!("{label} 弹窗面板缺失"));
        assert!(
            panel.left().as_f32() >= 19.5 && panel.top().as_f32() >= 19.5,
            "{label} 弹窗必须与视口左上边缘留出清晰边距：{panel:?}"
        );
        assert!(
            panel.right().as_f32() <= width - 19.5 && panel.bottom().as_f32() <= height - 19.5,
            "{label} 弹窗必须与视口右下边缘留出清晰边距：{panel:?}"
        );
        let offer = visual
            .debug_bounds("pairing-offer-card")
            .unwrap_or_else(|| panic!("{label} 扫码卡缺失"));
        let actions = visual
            .debug_bounds("pairing-actions")
            .unwrap_or_else(|| panic!("{label} 操作栏缺失"));
        assert!(
            actions.top().as_f32() >= offer.bottom().as_f32() - 0.5,
            "{label} 高度不足时应纵向堆叠：offer={offer:?} actions={actions:?}"
        );
        assert!(
            offer.left() >= panel.left() && offer.right() <= panel.right(),
            "{label} 扫码卡不得水平溢出弹窗"
        );
        let scroll = visual
            .debug_bounds("pairing-scroll")
            .unwrap_or_else(|| panic!("{label} 滚动区缺失"));
        assert!(
            scroll.bottom() <= panel.bottom() + px(0.5),
            "{label} 滚动区必须落在弹窗内：scroll={scroll:?} panel={panel:?}"
        );
        assert_scroll_clear_of_track(visual, &label);
    }

    // 800×480：纵向堆叠内容超出一屏，滚动后所有关键元素都能完整看到。
    visual.simulate_resize(gpui::size(px(800.0), px(480.0)));
    draw(visual);
    assert_scroll_clear_of_track(visual, "800x480");
    let scroll = visual.debug_bounds("pairing-scroll").expect("滚动区");
    let actions = visual.debug_bounds("pairing-actions").expect("操作栏");
    assert!(
        actions.bottom() > scroll.bottom() + px(1.0),
        "800×480 下内容应超出首屏形成可滚动区域：actions={actions:?} scroll={scroll:?}"
    );
    let pointer = scroll.center();
    visual.simulate_mouse_move(pointer, None, gpui::Modifiers::none());
    let targets = [
        ("pairing-qr-matrix", "二维码"),
        ("pairing-code", "配对码"),
        ("pairing-countdown-ring", "倒计时环"),
        ("pairing-offer-details", "载荷与提示说明"),
        ("pairing-url-box", "载荷地址"),
        ("pairing-regenerate", "重新生成"),
        ("pairing-submit", "提交配对请求"),
    ];
    for (selector, name) in targets {
        let mut revealed = false;
        for _ in 0..16 {
            draw(visual);
            let area = visual.debug_bounds("pairing-scroll").expect("滚动区");
            let target = visual
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("800×480 下 {name} 缺失"));
            if target.top() >= area.top() - px(0.5) && target.bottom() <= area.bottom() + px(0.5) {
                revealed = true;
                break;
            }
            let delta = if target.bottom() > area.bottom() {
                -(target.bottom() - area.bottom() + px(12.0))
            } else {
                target.top() - area.top() + px(12.0)
            };
            visual.simulate_event(gpui::ScrollEvent {
                position: pointer,
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), delta)),
                modifiers: gpui::Modifiers::none(),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            });
            draw(visual);
        }
        let area = visual.debug_bounds("pairing-scroll").expect("滚动区");
        let target = visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("800×480 下 {name} 缺失"));
        assert!(
            revealed,
            "800×480 下 {name} 应可滚动到完整可见：target={target:?} area={area:?}"
        );
        assert!(
            target.left() >= area.left() - px(0.5) && target.right() <= area.right() + px(0.5),
            "800×480 下 {name} 不得水平越界：target={target:?} area={area:?}"
        );
        if selector == "pairing-countdown-ring" {
            assert!(
                target.size.height >= px(55.0),
                "倒计时环必须完整显示，实际高度 {}",
                target.size.height
            );
        }
        if selector == "pairing-qr-matrix" {
            assert!(
                target.size.width >= px(120.0) && target.size.height >= px(120.0),
                "二维码区必须完整显示：{target:?}"
            );
        }
    }

    // 宽窗 1280×720 保持双栏：操作栏位于扫码卡右侧且顶部对齐。
    visual.simulate_resize(gpui::size(px(1280.0), px(720.0)));
    draw(visual);
    let panel = visual.debug_bounds("soxu-dialog-panel").expect("宽窗面板");
    assert!(
        panel.left().as_f32() >= 19.5
            && panel.top().as_f32() >= 19.5
            && panel.right().as_f32() <= 1280.0 - 19.5
            && panel.bottom().as_f32() <= 720.0 - 19.5,
        "1280×720 弹窗应在视口内留出边距：{panel:?}"
    );
    let offer = visual
        .debug_bounds("pairing-offer-card")
        .expect("宽窗扫码卡");
    let actions = visual.debug_bounds("pairing-actions").expect("宽窗操作栏");
    assert!(
        actions.left() >= offer.right() + px(19.0),
        "1280×720 应保持双栏横向排布：offer={offer:?} actions={actions:?}"
    );
    assert!(
        (offer.top() - actions.top()).abs() <= px(1.0),
        "双栏顶部应对齐：offer={offer:?} actions={actions:?}"
    );
    assert_scroll_clear_of_track(visual, "1280x720");
    let scroll = visual.debug_bounds("pairing-scroll").expect("宽窗滚动视口");
    assert!(
        actions.right() <= scroll.right(),
        "右列不得越入滚动条轨道区域：actions={actions:?} scroll={scroll:?}"
    );
    assert!(
        actions.size.width >= px(280.0),
        "右列在留出滚动条间隙后不得被挤压：actions={actions:?}"
    );
    // 输入提示独占整行排在提交按钮下方：1280×720 双栏下必须单行完整显示
    // （12px × 1.5 行高 = 18px），不得折成单字孤行或越出右列。
    let hint = visual
        .debug_bounds("pairing-input-hint")
        .expect("宽窗输入提示缺失");
    assert!(
        hint.size.height.as_f32() <= 20.0,
        "1280×720 双栏下输入提示必须单行完整显示，当前高度 {}：{hint:?}",
        hint.size.height.as_f32()
    );
    assert!(
        hint.left() >= actions.left() - px(0.5)
            && hint.right() <= actions.right() + px(0.5)
            && hint.top() >= actions.top() - px(0.5)
            && hint.bottom() <= actions.bottom() + px(0.5),
        "输入提示必须完整落在右列内：hint={hint:?} actions={actions:?}"
    );
    assert!(
        (hint.size.width - actions.size.width).abs() <= px(1.0),
        "输入提示应独占右列整行宽度：hint={hint:?} actions={actions:?}"
    );
}

/// 常亮滚动条不得覆盖滚动内容：内容（视口与内容盒）右缘均须停在轨道左缘左侧并保留净距。
fn assert_scroll_clear_of_track(visual: &mut VisualTestContext, label: &str) {
    let viewport = visual
        .debug_bounds("pairing-scroll")
        .unwrap_or_else(|| panic!("{label} 滚动视口缺失"));
    let content = visual
        .debug_bounds("pairing-scroll-content")
        .unwrap_or_else(|| panic!("{label} 滚动内容缺失"));
    let track = visual
        .debug_bounds("pairing-scroll-track")
        .unwrap_or_else(|| panic!("{label} 滚动条轨道缺失"));
    assert!(
        viewport.right() <= track.left(),
        "{label} 滚动视口右缘 {} 不得进入轨道（左缘 {}）",
        viewport.right(),
        track.left()
    );
    assert!(
        content.right() <= track.left(),
        "{label} 滚动内容右缘 {} 不得进入轨道（左缘 {}）",
        content.right(),
        track.left()
    );
    assert!(
        track.left() - viewport.right() >= px(1.0),
        "{label} 滚动内容与轨道之间必须保留净距：viewport={viewport:?} track={track:?}"
    );
}
