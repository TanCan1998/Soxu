use super::*;

use super::replay::refresh_with_late_events;

#[gpui::test]
fn late_snapshot_response_cannot_overwrite_newer_event_projection(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    let (connection, mut request) = DaemonConnection::recording();
    let status = DaemonStatus {
        state: ConnectionState::Online,
        latest_seq: Some(10),
        last_applied: Some(10),
        ..DaemonStatus::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(refresh_fixture("before")),
                    status: status.clone(),
                },
                window,
                cx,
            );
        })
        .expect("先建立 seq=10 的投影");
    visual.run_until_parked();
    let refresh = visual
        .debug_bounds("statusbar-refresh")
        .expect("存在刷新入口");
    visual.simulate_click(refresh.center(), gpui::Modifiers::none());
    let outgoing = request().expect("点击触发刷新");
    window
        .update(cx, |shell, window, cx| {
            let mut updated = refresh_fixture("newer");
            // 同批保留现行输入会话，验证晚到快照不会改写侧栏/会话。
            updated.sessions = refresh_fixture("before").sessions;
            shell.apply_daemon_update(
                DaemonUpdate::Events {
                    events: vec![soxu_protocol::EventEnvelope::new(
                        11,
                        soxu_protocol::DaemonEvent::SnapshotSynced(updated),
                    )],
                    status: DaemonStatus {
                        last_applied: Some(11),
                        latest_seq: Some(11),
                        ..status
                    },
                },
                window,
                cx,
            );
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: outgoing.request_id,
                    outcome: RequestOutcome::Ok(Box::new(RpcResultData::StateSnapshot(
                        refresh_fixture("stale"),
                    ))),
                },
                window,
                cx,
            );
            assert_eq!(shell.daemon.status.last_applied, Some(11));
            assert_eq!(shell.state.tabs.active_id(), Some("before"));
            let projection = shell.daemon.projection.snapshot().expect("仍有有效投影");
            assert_eq!(
                projection
                    .projects
                    .first()
                    .map(|project| project.project_id.as_str()),
                Some("newer")
            );
            assert!(
                shell
                    .state
                    .toasts
                    .iter()
                    .all(|toast| toast.level != ToastLevel::Success)
            );
        })
        .expect("更高 seq 到达后，原刷新结果不可覆盖");
    visual.run_until_parked();
    assert!(visual.debug_bounds("sidebar-row:project:newer").is_some());
    assert!(visual.debug_bounds("sidebar-row:project:stale").is_none());
}

#[gpui::test]
fn worker_backpressure_delivers_newer_event_before_refresh_response(cx: &mut gpui::TestAppContext) {
    use futures_util::{SinkExt, StreamExt};
    use soxu_protocol::{
        ClientHello, DaemonEvent, EventEnvelope, RpcRequest, RpcResponse, ServerHello,
    };
    use tokio_tungstenite::tungstenite::Message;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("隔离回环端口");
    listener.set_nonblocking(true).expect("非阻塞回环监听");
    let endpoint = DaemonEndpoint::parse(&listener.local_addr().expect("测试端口").to_string())
        .expect("端点合法");
    let (worker_read, pong) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("测试服务运行时");
        runtime.block_on(async move {
            tokio::time::timeout(Duration::from_secs(5), async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("回环监听");
                let (stream, _) = listener.accept().await.expect("接受客户端");
                let mut socket = tokio_tungstenite::accept_async(stream)
                    .await
                    .expect("WebSocket 握手");
                let hello = socket.next().await.expect("客户端握手").expect("读取握手");
                let _: ClientHello =
                    serde_json::from_str(hello.to_text().expect("文本握手")).expect("ClientHello");
                let hello = ServerHello {
                    daemon_version: "test".into(),
                    daemon_fingerprint: "test".into(),
                    protocol_version: soxu_protocol::PROTOCOL_VERSION,
                    magpie_detected: false,
                    capabilities: None,
                    snapshot_seq: Some(10),
                    latest_seq: 10,
                    snapshot: refresh_fixture("before"),
                };
                socket
                    .send(Message::Text(
                        serde_json::to_string(&hello).expect("握手 JSON").into(),
                    ))
                    .await
                    .expect("发送握手");
                let request = socket
                    .next()
                    .await
                    .expect("来自刷新按钮的 RPC")
                    .expect("读取刷新 RPC");
                let request: RpcRequest =
                    serde_json::from_str(request.to_text().expect("文本 RPC"))
                        .expect("刷新请求 JSON");
                assert_eq!(request.command, RpcCommand::GetStateSnapshot);
                let event =
                    EventEnvelope::new(11, DaemonEvent::SnapshotSynced(refresh_fixture("newer")));
                let response = RpcResponse::ok(
                    request.request_id,
                    RpcResultData::StateSnapshot(refresh_fixture("stale")),
                );
                for json in [
                    serde_json::to_string(&event),
                    serde_json::to_string(&response),
                ] {
                    socket
                        .send(Message::Text(json.expect("更新 JSON").into()))
                        .await
                        .expect("发送更新");
                }
                socket
                    .send(Message::Ping(vec![11].into()))
                    .await
                    .expect("发送读取屏障");
                let reply = socket
                    .next()
                    .await
                    .expect("收到 worker 的 Pong")
                    .expect("读取 Pong");
                assert!(matches!(reply, Message::Pong(bytes) if bytes.as_ref() == [11]));
                worker_read.send(()).expect("通知测试释放背压");
                assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
            })
            .await
            .expect("夹具必须在预算内完成");
        });
    });
    let (connection, backpressure, mut updates) = DaemonConnection::single_slot_worker(endpoint);
    let reader = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("测试接收运行时");
    let next_update = |updates: &mut tokio::sync::mpsc::Receiver<DaemonUpdate>| {
        reader.block_on(async {
            tokio::time::timeout(Duration::from_secs(3), updates.recv())
                .await
                .expect("收到后台更新")
                .expect("通道仍连接")
        })
    };
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    assert!(matches!(next_update(&mut updates), DaemonUpdate::Status(_)));
    let snapshot = next_update(&mut updates);
    assert!(matches!(snapshot, DaemonUpdate::Snapshot { .. }));
    let status = next_update(&mut updates);
    assert!(matches!(status, DaemonUpdate::Status(_)));
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(snapshot, window, cx);
            shell.apply_daemon_update(status, window, cx);
            assert_eq!(shell.daemon.status.last_applied, Some(10));
        })
        .expect("UI 建立 seq=10 的投影");
    backpressure
        .try_send(DaemonUpdate::Response {
            request_id: "occupied-slot".into(),
            outcome: RequestOutcome::Ok(Box::new(RpcResultData::Ack)),
        })
        .expect("占满唯一投递槽");
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            // 保留普通 RPC 的背压顺序回归。状态栏刷新另行覆盖带游标的副握手。
            shell.send_request(
                PendingRequestKind::GetStateSnapshot,
                RpcCommand::GetStateSnapshot,
                cx,
            );
        })
        .expect("直接发送普通 RPC");
    pong.recv_timeout(Duration::from_secs(3))
        .expect("放开 UI 通道前，worker 已读完事件与回包");
    assert_eq!(backpressure.capacity(), 0);
    assert!(
        matches!(next_update(&mut updates), DaemonUpdate::Response { request_id, .. } if request_id == "occupied-slot")
    );
    let event = next_update(&mut updates);
    assert!(
        matches!(&event, DaemonUpdate::Events { events, .. } if events.first().is_some_and(|event| event.seq == 11))
    );
    let response = next_update(&mut updates);
    assert!(
        matches!(&response, DaemonUpdate::Response { outcome: RequestOutcome::Ok(payload), .. } if matches!(payload.as_ref(), RpcResultData::StateSnapshot(_)))
    );
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(event, window, cx);
            shell.apply_daemon_update(response, window, cx);
            let projection = shell.daemon.projection.snapshot().expect("保留更新的投影");
            assert_eq!(
                projection.projects.first().expect("存在项目").project_id,
                "newer"
            );
            assert_eq!(shell.daemon.status.last_applied, Some(11));
            assert!(
                shell
                    .state
                    .toasts
                    .iter()
                    .all(|toast| toast.title != "已刷新工作台状态")
            );
            if let Some(mut connection) = shell.connection.take() {
                connection.shutdown();
            }
        })
        .expect("按 worker 实际投递顺序消费更新");
    visual.run_until_parked();
    assert!(visual.debug_bounds("sidebar-row:project:newer").is_some());
    assert!(visual.debug_bounds("sidebar-row:project:stale").is_none());
    server.join().expect("测试服务正常结束");
}

#[gpui::test]
fn refresh_side_handshake_preserves_streams_and_ignores_covered_broadcasts(
    cx: &mut gpui::TestAppContext,
) {
    refresh_with_late_events(cx, LateEvents::Pty, false);
    refresh_with_late_events(cx, LateEvents::Queue, false);
}

#[gpui::test]
fn covered_requests_rebuild_history_without_reopening_pending_items(cx: &mut gpui::TestAppContext) {
    refresh_with_late_events(cx, LateEvents::Approval, false);
    refresh_with_late_events(cx, LateEvents::Question, false);
}

#[gpui::test]
fn settlements_after_snapshot_floor_restore_history_without_reopening_pending(
    cx: &mut gpui::TestAppContext,
) {
    refresh_with_late_events(cx, LateEvents::ApprovalAfterFloor, false);
    refresh_with_late_events(cx, LateEvents::QuestionAfterFloor, false);
}

#[gpui::test]
fn live_snapshot_broadcast_keeps_history_and_requests_awaiting_settlement(
    cx: &mut gpui::TestAppContext,
) {
    refresh_with_late_events(cx, LateEvents::ApprovalAfterFloor, true);
    refresh_with_late_events(cx, LateEvents::QuestionAfterFloor, true);
}
