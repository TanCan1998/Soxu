//! 守护进程只读连接层集成测试（本地 stub WS，不访问外网、不依赖真实 daemon）。
//!
//! 覆盖：握手 → 首屏快照 → 事件 11/12/13 → 断线 → 重连 → 新快照 → 事件 21；
//! HTTP 401 映射 `NeedsPairing` 且不形成重试风暴；事件缺口触发 `CatchUpEvents` 分页追平。

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use soxu_desktop::daemon::{
    ConnectionState, DaemonConnection, DaemonEndpoint, DaemonStatus, DaemonUpdate, RetryPolicy,
};
use soxu_protocol::{
    ClientHello, ClientKind, DaemonEvent, DaemonFeature, DaemonFeatureSet, EventEnvelope,
    PROTOCOL_VERSION, RpcCommand, RpcRequest, RpcResponse, RpcResultData, ServerHello,
    StateSnapshot,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

/// stub 服务端直接持有明文 TCP 流（无需 TLS 包装）。
type StubSocket = WebSocketStream<TcpStream>;

/// 单条测试的超时上限，避免任何等待无限挂起。
const TEST_BUDGET: Duration = Duration::from_secs(20);

fn server_hello(snapshot_seq: u64) -> ServerHello {
    hello_with(snapshot_seq, None)
}

/// 带能力声明的握手帧；`None` 模拟旧版守护进程（缺字段）。
fn hello_with(snapshot_seq: u64, capabilities: Option<DaemonFeatureSet>) -> ServerHello {
    ServerHello {
        daemon_version: "0.1.0-stub".to_owned(),
        daemon_fingerprint: "stub-fingerprint".to_owned(),
        protocol_version: PROTOCOL_VERSION,
        magpie_detected: false,
        capabilities,
        snapshot_seq: Some(snapshot_seq),
        latest_seq: snapshot_seq,
        snapshot: StateSnapshot::default(),
    }
}

fn event(seq: u64) -> EventEnvelope<DaemonEvent> {
    EventEnvelope::new(
        seq,
        DaemonEvent::CatchUpCompleted {
            from_seq: seq,
            to_seq: seq,
            count: 1,
        },
    )
}

async fn accept(listener: &TcpListener) -> StubSocket {
    let (stream, _peer) = listener.accept().await.expect("stub 应接受连接");
    accept_async(stream).await.expect("stub WS 握手应成功")
}

async fn expect_hello(socket: &mut StubSocket) -> ClientHello {
    let message = socket
        .next()
        .await
        .expect("应有握手帧")
        .expect("握手帧应可读");
    let Message::Text(raw) = message else {
        panic!("ClientHello 必须是文本帧");
    };
    serde_json::from_str::<ClientHello>(raw.as_str()).expect("ClientHello 应可解析")
}

async fn send_json<T: serde::Serialize>(socket: &mut StubSocket, value: &T) {
    let raw = serde_json::to_string(value).expect("帧应可序列化");
    socket
        .send(Message::Text(raw.into()))
        .await
        .expect("帧应可发送");
}

/// 允许对端已关闭的发送（连接被主动断开时后续帧必然失败）。
async fn send_json_checked<T: serde::Serialize>(
    socket: &mut StubSocket,
    value: &T,
) -> Result<(), ()> {
    let raw = serde_json::to_string(value).map_err(|_| ())?;
    socket.send(Message::Text(raw.into())).await.map_err(|_| ())
}

fn endpoint_for(listener: &TcpListener) -> DaemonEndpoint {
    let addr = listener.local_addr().expect("stub 本地地址");
    DaemonEndpoint::parse(&addr.to_string()).expect("stub 地址应可解析")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn handshake_snapshot_events_then_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        // 第一次连接：快照基线 10，推送 11/12/13 后直接断开（模拟守护进程退出）。
        let mut socket = accept(&listener).await;
        let hello = expect_hello(&mut socket).await;
        assert_eq!(hello.client_kind, ClientKind::Desktop);
        assert_eq!(hello.protocol_version, PROTOCOL_VERSION);
        assert!(hello.after_seq.is_none(), "重连一律以新快照为基线");
        assert!(hello.device_id.is_none());
        send_json(&mut socket, &server_hello(10)).await;
        for seq in 11..=13 {
            send_json(&mut socket, &event(seq)).await;
        }
        drop(socket);

        // 第二次连接：新快照基线 20，再推 21。
        let mut socket = accept(&listener).await;
        let _ = expect_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(20)).await;
        send_json(&mut socket, &event(21)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(socket);
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    let mut snapshots = Vec::new();
    let mut event_seqs = Vec::new();
    let mut saw_online = false;
    let mut saw_reconnecting = false;

    let collect = async {
        while let Some(update) = updates.recv().await {
            match update {
                DaemonUpdate::Snapshot { status, .. } => {
                    snapshots.push(status.last_applied.unwrap_or(0));
                    saw_online |= status.state == ConnectionState::Online;
                }
                DaemonUpdate::Events { events, status } => {
                    event_seqs.extend(events.iter().map(|envelope| envelope.seq));
                    saw_online |= status.state == ConnectionState::Online;
                }
                DaemonUpdate::Status(status) => {
                    saw_reconnecting |=
                        matches!(status.state, ConnectionState::Reconnecting { .. });
                }
                // #306 新增：UI 请求结局（本用例不发请求，不应出现）。
                DaemonUpdate::Response { .. } | DaemonUpdate::RequestsFailed { .. } => {
                    panic!("未发出任何 UI 请求，不应收到请求结局帧");
                }
            }
            if snapshots.len() >= 2 && event_seqs.contains(&21) {
                break;
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应在预算内完成两次建连");

    drop(connection);
    server.await.expect("stub 服务端任务应正常结束");

    assert_eq!(
        snapshots,
        vec![10, 20],
        "每次建连都取新快照并以其头部为基线"
    );
    assert_eq!(event_seqs, vec![11, 12, 13, 21], "事件顺序与去重必须正确");
    assert!(saw_online, "应观察到 Online 状态");
    assert!(saw_reconnecting, "断线后应进入 Reconnecting 退避");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capabilities_follow_the_handshake_and_are_cleared_on_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    // 三段连接：① 新版声明能力 → ② 旧版缺字段 → ③ 新版再次声明。
    let server = tokio::spawn(async move {
        let declared = DaemonFeatureSet::from_features([
            DaemonFeature::WorkspaceRegistry,
            DaemonFeature::WorkspaceDiff,
        ]);
        for (seq, capabilities) in [
            (10u64, Some(declared.clone())),
            (20u64, None),
            (30u64, Some(declared)),
        ] {
            let mut socket = accept(&listener).await;
            let _ = expect_hello(&mut socket).await;
            send_json(&mut socket, &hello_with(seq, capabilities)).await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            drop(socket);
        }
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    let mut observed: Vec<(u64, bool)> = Vec::new();
    let collect = async {
        while let Some(update) = updates.recv().await {
            let (status, baseline) = match update {
                DaemonUpdate::Snapshot { status, .. } | DaemonUpdate::Events { status, .. } => {
                    (status, 0)
                }
                DaemonUpdate::Status(status) => (status, 0),
                DaemonUpdate::Response { .. } | DaemonUpdate::RequestsFailed { .. } => continue,
            };
            let _ = baseline;
            if let Some(seq) = status.last_applied {
                let supports = status.supports(DaemonFeature::WorkspaceRegistry);
                if observed.last().is_none_or(|(seen, _)| *seen != seq) {
                    observed.push((seq, supports));
                }
                if observed.len() >= 3 {
                    break;
                }
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应在预算内观察到三段连接");

    drop(connection);
    server.await.expect("stub 服务端任务应正常结束");

    assert_eq!(
        observed,
        vec![(10, true), (20, false), (30, true)],
        "能力位必须随每次握手刷新：旧版缺字段按不可用，重连不得沿用上一次结论"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unauthorized_handshake_maps_to_needs_pairing_without_retry_storm() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let (mut socket, _peer) = listener.accept().await.expect("stub 应接受连接");
        let mut buffer = [0u8; 2048];
        let _ = socket.read(&mut buffer).await.expect("应读到升级请求");
        socket
            .write_all(
                b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            )
            .await
            .expect("应能写出 401 响应");
        socket.shutdown().await.ok();
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    let mut state = None;
    let wait_pairing = async {
        while let Some(update) = updates.recv().await {
            let status = match update {
                DaemonUpdate::Snapshot { status, .. }
                | DaemonUpdate::Events { status, .. }
                | DaemonUpdate::Status(status) => status,
                DaemonUpdate::Response { .. } | DaemonUpdate::RequestsFailed { .. } => continue,
            };
            if matches!(status.state, ConnectionState::NeedsPairing) {
                state = Some(status);
                break;
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, wait_pairing)
        .await
        .expect("应在预算内进入 NeedsPairing");

    let status = state.expect("必须观察到 NeedsPairing");
    assert_eq!(status.state, ConnectionState::NeedsPairing);
    assert!(status.last_error.is_some(), "鉴权失败必须留下可诊断原因");

    // 停等显式唤醒：不得自行重连（否则会形成重试风暴）。
    let quiet = tokio::time::timeout(Duration::from_millis(600), updates.recv()).await;
    assert!(
        quiet.is_err(),
        "NeedsPairing 之后不应再产生任何自动重连更新"
    );

    drop(connection);
    server.await.expect("stub 服务端任务应正常结束");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn event_gap_triggers_catch_up_paging() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(10)).await;

        // 跳号推送 12：客户端必须识别缺口并请求追平。
        send_json(&mut socket, &event(12)).await;

        let message = socket
            .next()
            .await
            .expect("应收到追平请求")
            .expect("追平请求应可读");
        let Message::Text(raw) = message else {
            panic!("追平请求必须是文本帧");
        };
        let request: RpcRequest = serde_json::from_str(raw.as_str()).expect("RpcRequest 应可解析");
        let RpcCommand::CatchUpEvents { after_seq, limit } = request.command else {
            panic!("缺口必须触发 CatchUpEvents，实际 {:?}", request.command);
        };
        assert_eq!(after_seq, 10, "追平必须从最后已应用游标继续");
        assert_eq!(limit, Some(500), "分页大小固定 500");

        send_json(
            &mut socket,
            &RpcResponse::ok(
                request.request_id,
                RpcResultData::Events {
                    events: vec![event(11), event(12)],
                    latest_seq: 12,
                    earliest_seq: 1,
                    clamped_from: None,
                    truncated: false,
                },
            ),
        )
        .await;

        // 追平完成后继续实时推送。
        send_json(&mut socket, &event(13)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(socket);
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    let mut event_seqs = Vec::new();
    let mut last_applied = None;
    let collect = async {
        while let Some(update) = updates.recv().await {
            match update {
                DaemonUpdate::Events { events, status } => {
                    event_seqs.extend(events.iter().map(|envelope| envelope.seq));
                    last_applied = status.last_applied;
                }
                DaemonUpdate::Snapshot { status, .. } | DaemonUpdate::Status(status) => {
                    last_applied = status.last_applied;
                }
                // #306：UI 请求结局（本用例不发请求）。
                DaemonUpdate::Response { .. } | DaemonUpdate::RequestsFailed { .. } => {}
            }
            if event_seqs.contains(&13) {
                break;
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应在预算内完成追平");

    drop(connection);
    server.await.expect("stub 服务端任务应正常结束");

    assert_eq!(
        event_seqs,
        vec![11, 12, 13],
        "缺口必须由追平分页补齐，且不得重复应用"
    );
    assert_eq!(last_applied, Some(13), "追平后游标应推进到最新事件");
}

/// UI 侧时间线（快照/事件顺序），用于断言「事件之前必有快照」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Snapshot(u64),
    Event(u64),
}

fn flatten(update: DaemonUpdate) -> (Vec<Step>, DaemonStatus) {
    match update {
        // #306：请求结局不参与事件序列断言。
        DaemonUpdate::Response { .. } | DaemonUpdate::RequestsFailed { .. } => {
            (Vec::new(), DaemonStatus::default())
        }
        DaemonUpdate::Snapshot { status, .. } => (
            vec![Step::Snapshot(status.last_applied.unwrap_or(0))],
            status,
        ),
        DaemonUpdate::Events { events, status } => (
            events
                .iter()
                .map(|envelope| Step::Event(envelope.seq))
                .collect(),
            status,
        ),
        DaemonUpdate::Status(status) => (Vec::new(), status),
    }
}

/// UI 通道满后不得依赖「后续 WS 帧」才能送达：守护进程静默时也必须靠通道空位唤醒。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ui_backpressure_delivers_every_event_without_further_frames() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(10)).await;
        for seq in 11..=200 {
            if send_json_checked(&mut socket, &event(seq)).await.is_err() {
                break;
            }
        }
        // 之后不再有任何帧：客户端必须靠 UI 排空通道自行唤醒。
        let _ = socket.next().await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    // 1) 读到首屏快照后暂停消费，让有界通道灌满。
    let mut seqs = Vec::new();
    let mut first_steps = Vec::new();
    let read_first = async {
        while let Some(update) = updates.recv().await {
            let (steps, _) = flatten(update);
            if !steps.is_empty() {
                first_steps = steps;
                break;
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, read_first)
        .await
        .expect("应在预算内收到首屏快照");
    assert!(
        matches!(first_steps.first(), Some(Step::Snapshot(10))),
        "第一条数据更新必须是首屏快照"
    );
    tokio::time::sleep(Duration::from_millis(400)).await;

    // 2) 恢复消费：全部 200 条事件必须在有界时间内按序到达。
    let collect = async {
        while let Some(update) = updates.recv().await {
            let (steps, _) = flatten(update);
            for step in steps {
                if let Step::Event(seq) = step {
                    seqs.push(seq);
                }
            }
            if seqs.contains(&200) {
                break;
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("守护进程静默时也必须靠通道空位唤醒投递");

    drop(connection);
    let _ = server.await;
    assert_eq!(seqs, (11..=200).collect::<Vec<_>>(), "不得丢事件或乱序");
}

/// `pending` 溢出必须触发重连重取快照，而不是继续用已推进的游标静默少投事件。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_overflow_forces_resync_snapshot() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let (overflow_disconnected_tx, overflow_disconnected_rx) =
        tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        // 第一连接：一次灌入 1500 条，远超 1024 的已应用缓冲上限。
        let mut socket = accept(&listener).await;
        let _ = expect_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(10)).await;
        for seq in 11..=1510 {
            if send_json_checked(&mut socket, &event(seq)).await.is_err() {
                break;
            }
        }
        // 等待客户端因 pending 溢出主动断开首连接，再发送确定性同步信号。
        while let Some(frame) = socket.next().await {
            if matches!(frame, Ok(Message::Close(_)) | Err(_)) {
                break;
            }
        }
        let _ = overflow_disconnected_tx.send(());

        // 溢出重连后必须取到新快照，且不再推送旧流事件。
        let mut socket = accept(&listener).await;
        let _ = expect_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(5000)).await;
        let _ = socket.next().await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    let first = async {
        let mut found = Vec::new();
        while let Some(update) = updates.recv().await {
            let (steps, _) = flatten(update);
            if !steps.is_empty() {
                found = steps;
                break;
            }
        }
        found
    };
    let steps = tokio::time::timeout(TEST_BUDGET, first)
        .await
        .expect("应在预算内收到首屏快照");
    assert!(matches!(steps.first(), Some(Step::Snapshot(10))));

    // 暂停消费直至确定观察到客户端因 pending 溢出断开首连接（消除固定 700ms 睡眠竞态）。
    tokio::time::timeout(TEST_BUDGET, overflow_disconnected_rx)
        .await
        .expect("应在预算内观察到客户端因 pending 溢出断开首连接")
        .expect("stub 服务端应发送溢出断连信号");

    let mut timeline = Vec::new();
    let collect = async {
        while let Some(update) = updates.recv().await {
            let (steps, _) = flatten(update);
            timeline.extend(steps);
            if timeline.contains(&Step::Snapshot(5000)) {
                break;
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("溢出后应重连并交付新快照");

    drop(connection);
    let _ = server.await;

    let resync_at = timeline
        .iter()
        .position(|step| *step == Step::Snapshot(5000))
        .expect("必须观察到重同步快照");
    assert!(
        timeline[resync_at + 1..]
            .iter()
            .all(|step| !matches!(step, Step::Event(_))),
        "重同步之后不得继续投递旧流事件：{:?}",
        &timeline[resync_at..]
    );
}

/// 首屏快照未送达时不得进入事件循环：连接 2 的事件绝不能在没有其快照时出现在 UI。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn snapshot_is_delivered_before_session_events() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        // 第一连接：快照 10 + 事件 11..=210，随后断开。
        let mut socket = accept(&listener).await;
        let _ = expect_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(10)).await;
        for seq in 11..=210 {
            if send_json_checked(&mut socket, &event(seq)).await.is_err() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(socket);

        // 后续每个连接：快照 3000 + 事件 3001..3003。UI 通道满时快照投递会超时，
        // 该连接的事件必须整体作废。
        loop {
            let Ok((stream, _peer)) = listener.accept().await else {
                break;
            };
            let Ok(mut socket) = accept_async(stream).await else {
                break;
            };
            let _ = expect_hello(&mut socket).await;
            send_json(&mut socket, &server_hello(3000)).await;
            for seq in 3001..=3003 {
                if send_json_checked(&mut socket, &event(seq)).await.is_err() {
                    break;
                }
            }
            let _ = socket.next().await;
        }
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    let mut timeline = Vec::new();
    let mut paused = false;
    let collect = async {
        while let Some(update) = updates.recv().await {
            let (steps, _) = flatten(update);
            timeline.extend(steps);
            if !paused && timeline.len() >= 11 {
                paused = true;
                // 暂停消费，让通道灌满：连接 2 的首屏快照将无法在超时内送达。
                tokio::time::sleep(Duration::from_millis(3000)).await;
            }
            if timeline.contains(&Step::Snapshot(3000)) && timeline.contains(&Step::Event(3003)) {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), collect)
        .await
        .expect("恢复消费后应在预算内收到重连快照");

    drop(connection);
    server.abort();

    let snapshot_at = timeline
        .iter()
        .position(|step| *step == Step::Snapshot(3000))
        .expect("必须观察到重连快照");
    assert!(
        timeline[..snapshot_at]
            .iter()
            .all(|step| !matches!(step, Step::Event(seq) if (3001..=3003).contains(seq))),
        "连接 2 的事件不得在其快照之前出现：{:?}",
        &timeline[..snapshot_at]
    );
    assert!(
        timeline[snapshot_at + 1..]
            .iter()
            .any(|step| matches!(step, Step::Event(3001))),
        "快照之后才允许投递该连接的事件：{:?}",
        &timeline[snapshot_at..]
    );
}

/// 大缺口（1200 条、3 页）追平必须每页交回 UI，且不得因 pending 溢出丢事件。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn large_gap_catch_up_delivers_all_pages_in_order() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(10)).await;
        // 跳号到 12，触发缺口。
        send_json(&mut socket, &event(12)).await;

        for (expected_after, from, to) in
            [(10u64, 11u64, 510u64), (510, 511, 1010), (1010, 1011, 1210)]
        {
            let message = socket
                .next()
                .await
                .expect("应收到追平请求")
                .expect("追平请求应可读");
            let Message::Text(raw) = message else {
                panic!("追平请求必须是文本帧");
            };
            let request: RpcRequest =
                serde_json::from_str(raw.as_str()).expect("RpcRequest 应可解析");
            let RpcCommand::CatchUpEvents { after_seq, limit } = request.command else {
                panic!("应为 CatchUpEvents，实际 {:?}", request.command);
            };
            assert_eq!(after_seq, expected_after, "必须从最后已应用游标续读");
            assert_eq!(limit, Some(500));
            send_json(
                &mut socket,
                &RpcResponse::ok(
                    request.request_id,
                    RpcResultData::Events {
                        events: (from..=to).map(event).collect(),
                        latest_seq: 1210,
                        earliest_seq: 1,
                        clamped_from: None,
                        truncated: false,
                    },
                ),
            )
            .await;
        }
        let _ = socket.next().await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    let mut seqs = Vec::new();
    let collect = async {
        while let Some(update) = updates.recv().await {
            let (steps, _) = flatten(update);
            for step in steps {
                if let Step::Event(seq) = step {
                    seqs.push(seq);
                }
            }
            if seqs.contains(&1210) {
                break;
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应在预算内追平 1200 条事件");

    drop(connection);
    let _ = server.await;

    assert_eq!(seqs.len(), 1200, "1200 条事件必须全部到达 UI");
    assert_eq!(seqs, (11..=1210).collect::<Vec<_>>(), "必须按序且不重复");
}

/// 终态（NeedsPairing）在通道曾被灌满时仍必须最终送达。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn terminal_state_is_delivered_after_channel_was_full() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        // 第一连接：灌入事件把 UI 通道打满。
        let mut socket = accept(&listener).await;
        let _ = expect_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(10)).await;
        for seq in 11..=200 {
            if send_json_checked(&mut socket, &event(seq)).await.is_err() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(socket);

        // 重连时要求配对。
        let Ok((mut raw, _peer)) = listener.accept().await else {
            return;
        };
        let mut buffer = [0u8; 2048];
        let _ = raw.read(&mut buffer).await;
        let _ = raw
            .write_all(
                b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            )
            .await;
        let _ = raw.shutdown().await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    // 完全不消费，让通道灌满。
    tokio::time::sleep(Duration::from_millis(800)).await;

    let mut state = None;
    let collect = async {
        while let Some(update) = updates.recv().await {
            let (_, status) = flatten(update);
            if matches!(status.state, ConnectionState::NeedsPairing) {
                state = Some(status);
                break;
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("终态必须最终送达，不得因通道曾满而丢失");

    drop(connection);
    let _ = server.await;
    assert_eq!(
        state.expect("必须收到 NeedsPairing").state,
        ConnectionState::NeedsPairing
    );
}
