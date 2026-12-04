use super::*;
use futures_util::{SinkExt, StreamExt};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use soxu_protocol::{
    ClientHello, DaemonEvent, EventEnvelope, PROTOCOL_VERSION, RpcRequest, RpcResponse, ServerHello,
};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

type Socket = WebSocketStream<TcpStream>;

async fn send(socket: &mut Socket, frame: &impl serde::Serialize) {
    let raw = serde_json::to_string(frame).expect("夹具帧可序列化");
    socket
        .send(Message::Text(raw.into()))
        .await
        .expect("发送夹具帧");
}

async fn next_frame(socket: &mut Socket) -> Message {
    socket
        .next()
        .await
        .expect("客户端未提前断开")
        .expect("回环帧可读")
}

async fn next_rpc(socket: &mut Socket) -> RpcRequest {
    serde_json::from_str(next_frame(socket).await.to_text().expect("文本请求")).expect("解析 RPC")
}

async fn handshake(listener: &TcpListener, seq: u64, snapshot: StateSnapshot) -> Socket {
    let (stream, _) = listener.accept().await.expect("接受连接");
    let mut socket = accept_async(stream).await.expect("回环 WebSocket 握手");
    let frame = next_frame(&mut socket).await;
    let request: ClientHello =
        serde_json::from_str(frame.to_text().expect("文本握手")).expect("解析 ClientHello");
    assert_eq!(request.after_seq, None);
    send(
        &mut socket,
        &ServerHello {
            daemon_version: "fixture".into(),
            daemon_fingerprint: "interrupt-refresh".into(),
            protocol_version: PROTOCOL_VERSION,
            magpie_detected: false,
            capabilities: None,
            snapshot_seq: Some(seq),
            latest_seq: seq,
            snapshot,
        },
    )
    .await;
    socket
}

#[gpui::test]
fn interrupt_resubmits_once_when_idle_snapshot_and_stop_ack_arrive_in_either_order(
    cx: &mut TestAppContext,
) {
    for ack_first in [true, false] {
        assert_interrupt_refresh(cx, ack_first, false);
    }
}

#[gpui::test]
fn interrupt_resubmits_once_when_idle_arrives_in_live_snapshot_broadcast(cx: &mut TestAppContext) {
    assert_interrupt_refresh(cx, true, true);
}

fn assert_interrupt_refresh(cx: &mut TestAppContext, ack_first: bool, idle_from_broadcast: bool) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("隔离回环端口");
    listener.set_nonblocking(true).expect("非阻塞监听");
    let endpoint = DaemonEndpoint::parse(&listener.local_addr().expect("回环地址").to_string())
        .expect("合法端点");
    let (idle_applied, wait_for_idle) = tokio::sync::oneshot::channel();
    let server = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("回环夹具运行时");
        runtime.block_on(async move {
            tokio::time::timeout(Duration::from_secs(12), async move {
                let listener = TcpListener::from_std(listener).expect("回环监听");
                let idle = super::tests::refresh_fixture("interrupt-session");
                let mut running = idle.clone();
                running.sessions[0].lifecycle = TurnLifecycleState::Running;
                let mut main = handshake(&listener, 4, running.clone()).await;
                let stop = next_rpc(&mut main).await;
                assert_eq!(stop.command, RpcCommand::StopTurn { session_id: "interrupt-session".into() });
                let ack = RpcResponse::ok(stop.request_id, RpcResultData::Ack);
                if ack_first { send(&mut main, &ack).await; }

                let side_snapshot = if idle_from_broadcast { running } else { idle.clone() };
                let mut side = handshake(&listener, 6, side_snapshot).await;
                assert!(matches!(next_frame(&mut side).await, Message::Close(_)));
                wait_for_idle.await.expect("UI 先应用 Idle 快照");
                if !ack_first { send(&mut main, &ack).await; }
                send(&mut main, &EventEnvelope::new(5, DaemonEvent::SessionUpdated(idle.sessions[0].clone()))).await;
                send(&mut main, &EventEnvelope::new(6, DaemonEvent::CatchUpCompleted { from_seq: 6, to_seq: 6, count: 1 })).await;
                if idle_from_broadcast {
                    send(&mut main, &EventEnvelope::new(7, DaemonEvent::SnapshotSynced(idle))).await;
                }

                let submit = next_rpc(&mut main).await;
                assert!(matches!(submit.command, RpcCommand::SubmitTurn { session_id, text, behavior: ActiveTurnBehavior::Queue, .. }
                    if session_id == "interrupt-session" && text == "续发草稿"));
                send(&mut main, &RpcResponse::ok(submit.request_id, RpcResultData::TurnSubmitted { session_id: "interrupt-session".into(), lifecycle: TurnLifecycleState::Running, queued_id: None })).await;
                assert!(matches!(next_frame(&mut main).await, Message::Close(_)), "收到重复续发或连接被提前重建");
            }).await.expect("回环夹具在预算内完成");
        });
    });

    let (connection, _sender, mut updates) = DaemonConnection::single_slot_worker(endpoint);
    let reader = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("测试接收运行时");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let mut next = || {
        reader.block_on(async {
            tokio::time::timeout_at(deadline, updates.recv())
                .await
                .expect("后台更新在预算内交付")
                .expect("通道仍连接")
        })
    };
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    assert!(matches!(next(), DaemonUpdate::Status(_)));
    let initial = next();
    assert!(matches!(initial, DaemonUpdate::Snapshot { .. }));
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(initial, window, cx);
            shell.begin_interrupt(
                InterruptRequest {
                    session_id: "interrupt-session".into(),
                    text: "续发草稿".into(),
                    chips: Vec::new(),
                    handoff: None,
                    handoff_scope: None,
                },
                cx,
            );
        })
        .expect("建立运行中会话并触发停止");
    let apply = |update, cx: &mut TestAppContext| {
        window
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(update, window, cx)
            })
            .expect("后台更新进入实际工作台结算路径");
    };
    if ack_first {
        loop {
            let update = next();
            let ack = matches!(&update, DaemonUpdate::Response { outcome: RequestOutcome::Ok(reply), .. } if matches!(reply.as_ref(), RpcResultData::Ack));
            apply(update, cx);
            if ack {
                break;
            }
        }
    }
    visual.run_until_parked();
    let refresh = visual
        .debug_bounds("statusbar-refresh")
        .expect("状态栏刷新入口");
    visual.simulate_click(refresh.center(), Modifiers::none());
    loop {
        let update = next();
        let snapshot = matches!(
            &update,
            DaemonUpdate::Response {
                outcome: RequestOutcome::SnapshotReconciled {
                    snapshot_floor_seq: 6,
                    ..
                },
                ..
            }
        );
        apply(update, cx);
        if snapshot {
            break;
        }
    }
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell.interrupts.is_pending("interrupt-session"),
                !ack_first || idle_from_broadcast,
                "仍缺停止确认或 Idle 广播时必须继续等待"
            );
        })
        .expect("核对两个顺序的中间态");
    idle_applied.send(()).expect("允许后续主连接帧到达");
    let final_seq = if idle_from_broadcast { 7 } else { 6 };
    let (mut settled, mut events_seen) = (false, Vec::new());
    while !settled || events_seen.last() != Some(&final_seq) {
        let update = next();
        match &update {
            DaemonUpdate::Events { events, .. } => {
                events_seen.extend(events.iter().map(|event| event.seq));
            }
            DaemonUpdate::Response {
                outcome: RequestOutcome::Ok(reply),
                ..
            } if matches!(reply.as_ref(), RpcResultData::TurnSubmitted { .. }) => {
                assert!(!settled, "续发只能成功一次");
                settled = true;
            }
            _ => {}
        }
        apply(update, cx);
    }
    assert_eq!(
        events_seen,
        (6..=final_seq).collect::<Vec<_>>(),
        "水位内的旧 Idle 摘要必须被过滤"
    );
    window
        .update(cx, |shell, _, cx| {
            assert!(!shell.interrupts.is_pending("interrupt-session"));
            shell.now_ms += INTERRUPT_IDLE_TIMEOUT_MS;
            shell.tick(cx);
            assert!(
                shell
                    .state
                    .toasts
                    .iter()
                    .all(|toast| toast.title != "打断未完成")
            );
            shell
                .connection
                .as_mut()
                .expect("主连接未被刷新替换")
                .shutdown();
        })
        .expect("超过原截止时间也没有取消已完成续发");
    server.join().expect("主连接恰好收到一次续发");
}
