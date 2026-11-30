//! UI → Daemon 请求通道集成测试（本地 stub WS，不访问外网、不依赖真实 daemon）。
//!
//! 覆盖四类必须由真实 stub WS 证明的行为（Soxu #306 预审 S3）：
//!
//! 1. **安静连接下的超时**：从不受帧时，`REQUEST_TIMEOUT` 必须由定时器分支唤醒并交付；
//! 2. **响应到达即断线**：已排队但未投递的结局经 `take_outcomes` 继续交付，不随会话丢弃；
//! 3. **追平期间的新请求**：以明确的「不可服务」错误结案，**不触发整条重连**；
//! 4. **UI 通道被灌满时的失败**：失败批次等待许可而非静默丢弃，排空后仍能收到。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use soxu_desktop::daemon::{
    ConnectionState, DaemonConnection, DaemonEndpoint, DaemonUpdate, RequestOutcome, RetryPolicy,
};
use soxu_protocol::{
    ClientHello, DaemonEvent, EventEnvelope, PROTOCOL_VERSION, RpcCommand, RpcRequest, RpcResponse,
    RpcResultData, ServerHello, StateSnapshot,
};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

type StubSocket = WebSocketStream<TcpStream>;

/// 单条用例的硬预算，任何等待都不会无限挂起。
const TEST_BUDGET: Duration = Duration::from_secs(20);

fn server_hello(snapshot_seq: u64, latest_seq: u64) -> ServerHello {
    ServerHello {
        daemon_version: "0.1.0-stub".to_owned(),
        daemon_fingerprint: "stub-fingerprint".to_owned(),
        protocol_version: PROTOCOL_VERSION,
        magpie_detected: false,
        snapshot_seq: Some(snapshot_seq),
        latest_seq,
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

fn endpoint_for(listener: &TcpListener) -> DaemonEndpoint {
    let addr = listener.local_addr().expect("stub 本地地址");
    DaemonEndpoint::parse(&addr.to_string()).expect("stub 地址应可解析")
}

async fn accept(listener: &TcpListener) -> StubSocket {
    let (stream, _peer) = listener.accept().await.expect("stub 应接受连接");
    accept_async(stream).await.expect("stub WS 握手应成功")
}

async fn expect_client_hello(socket: &mut StubSocket) -> ClientHello {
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

/// 读取一帧 `RpcRequest`（跳过事件/握手等非请求帧）。
async fn next_request(socket: &mut StubSocket) -> RpcRequest {
    loop {
        let message = socket.next().await.expect("应还有帧").expect("帧应可读");
        if let Message::Text(raw) = message
            && let Ok(request) = serde_json::from_str::<RpcRequest>(raw.as_str())
        {
            return request;
        }
    }
}

/// 等待连接进入 `Online`（首屏快照已交付）。
async fn wait_online(updates: &mut tokio::sync::mpsc::Receiver<DaemonUpdate>) {
    let wait = async {
        while let Some(update) = updates.recv().await {
            match update {
                DaemonUpdate::Snapshot { status, .. } | DaemonUpdate::Status(status)
                    if status.state == ConnectionState::Online =>
                {
                    return;
                }
                _ => {}
            }
        }
        panic!("连接在预算内未进入 Online");
    };
    tokio::time::timeout(TEST_BUDGET, wait)
        .await
        .expect("应在预算内进入 Online");
}

/// 收集直到出现目标请求 ID 的结局。
async fn wait_outcome(
    updates: &mut tokio::sync::mpsc::Receiver<DaemonUpdate>,
    request_id: &str,
) -> RequestOutcome {
    let wait = async {
        while let Some(update) = updates.recv().await {
            match update {
                DaemonUpdate::Response {
                    request_id: id,
                    outcome,
                } if id == request_id => return outcome,
                DaemonUpdate::RequestsFailed {
                    request_ids,
                    outcome,
                } if request_ids.iter().any(|id| id == request_id) => return outcome,
                _ => {}
            }
        }
        panic!("通道在预算内关闭，未收到结局");
    };
    tokio::time::timeout(TEST_BUDGET, wait)
        .await
        .expect("应在预算内收到请求结局")
}

/// 用例 1：连接完全安静（从不再发帧）时，超时由定时器分支触发并交付明确失败。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quiet_connection_times_out_per_request() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(0, 0)).await;
        // 保持连接但**永不再发任何帧**：只能靠客户端的定时器分支唤醒。
        tokio::time::sleep(Duration::from_secs(10)).await;
        drop(socket);
    });

    let (connection, mut updates) = DaemonConnection::start_with_request_timeout(
        endpoint,
        RetryPolicy::for_tests(),
        Duration::from_millis(300),
    )
    .expect("连接线程应能启动");

    wait_online(&mut updates).await;
    let request_id = connection
        .request(RpcCommand::GetStateSnapshot)
        .expect("请求应被接受");
    assert!(
        request_id.starts_with("desktop-rpc-"),
        "请求 ID 必须带桌面前缀：{request_id}"
    );

    let outcome = wait_outcome(&mut updates, &request_id).await;
    assert!(!outcome.is_ok(), "无响应必须判定为失败");
    let error = outcome.error().expect("超时必须有可执行错误");
    assert!(
        error.summary_zh.contains("未响应"),
        "超时文案应说明未响应：{}",
        error.summary_zh
    );
    assert!(!error.remediation_zh.is_empty(), "超时必须有修复建议");

    drop(connection);
    server.abort();
}

/// 用例 2：响应帧刚到达即断线，已排队的结局仍被交付（`take_outcomes` 路径）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn response_arriving_with_disconnect_is_still_delivered() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(0, 0)).await;
        let request = next_request(&mut socket).await;
        // 先回响应，立刻断线：让「响应已入队但未投递」与会话结束同时发生。
        send_json(
            &mut socket,
            &RpcResponse::ok(request.request_id.clone(), RpcResultData::Ack),
        )
        .await;
        drop(socket);
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    wait_online(&mut updates).await;
    let request_id = connection
        .request(RpcCommand::GetStateSnapshot)
        .expect("请求应被接受");

    // 收集该请求的全部结局：必须恰好成功一次，且不得被断线失败覆盖。
    let mut outcomes = Vec::new();
    let collect = async {
        while let Some(update) = updates.recv().await {
            match update {
                DaemonUpdate::Response {
                    request_id: id,
                    outcome,
                } if id == request_id => {
                    outcomes.push(outcome);
                    return;
                }
                DaemonUpdate::RequestsFailed {
                    request_ids,
                    outcome,
                } if request_ids.iter().any(|id| id == &request_id) => {
                    outcomes.push(outcome);
                    return;
                }
                _ => {}
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应在预算内收到结局");

    assert_eq!(outcomes.len(), 1, "同一请求只能有一个结局");
    assert!(
        outcomes[0].is_ok(),
        "响应已到达时必须交付成功，而不是被断线失败覆盖：{:?}",
        outcomes[0]
    );

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 3：追平（catch-up）期间到达的 UI 请求以 busy 明确结案，且不触发整条重连。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn request_during_catch_up_fails_explicitly_without_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);
    let accepted = Arc::new(AtomicUsize::new(0));

    let accepted_server = accepted.clone();
    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        accepted_server.fetch_add(1, Ordering::SeqCst);
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(0, 0)).await;
        // 制造缺口：直接推 seq=2（缺 1），客户端必须发起 CatchUpEvents。
        send_json(&mut socket, &event(2)).await;

        let catch_up = next_request(&mut socket).await;
        assert!(
            matches!(catch_up.command, RpcCommand::CatchUpEvents { .. }),
            "缺口必须先触发追平请求"
        );
        // 故意延迟追平响应，给 UI 请求一个插队窗口。
        tokio::time::sleep(Duration::from_millis(350)).await;
        send_json(
            &mut socket,
            &RpcResponse::ok(
                catch_up.request_id,
                RpcResultData::Events {
                    events: vec![event(1), event(2)],
                    latest_seq: 2,
                    earliest_seq: 1,
                    clamped_from: None,
                    truncated: false,
                },
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_secs(1)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    wait_online(&mut updates).await;
    // 等追平真正开始（缺口帧已被读取）再提交 UI 请求。
    tokio::time::sleep(Duration::from_millis(120)).await;
    let request_id = connection
        .request(RpcCommand::GetStateSnapshot)
        .expect("请求应被接受");

    let outcome = wait_outcome(&mut updates, &request_id).await;
    assert!(!outcome.is_ok(), "追平期间不插入写帧，必须明确失败");
    let error = outcome.error().expect("必须有可执行错误");
    assert!(
        error.summary_zh.contains("追平"),
        "错误文案应说明原因：{}",
        error.summary_zh
    );
    assert!(!error.remediation_zh.is_empty());

    // 关键断言：没有因为一次 UI 请求而整条重连。
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        accepted.load(Ordering::SeqCst),
        1,
        "追平期间的单个 UI 请求不得触发重连循环"
    );

    drop(connection);
    server.abort();
}

/// 用例 4：UI 通道被灌满时，失败批次等待许可而不是静默丢弃。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failure_batch_waits_for_capacity_instead_of_being_dropped() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello(0, 0)).await;
        // 收下三个请求后不回响应，改为灌入大量事件把 UI 通道塞满。
        for _ in 0..3 {
            let _ = next_request(&mut socket).await;
        }
        for seq in 1..=400u64 {
            if send_json_checked(&mut socket, &event(seq)).await.is_err() {
                break;
            }
        }
        // 灌满后直接断线：连接层必须把在途请求收口为失败。
        drop(socket);
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");

    wait_online(&mut updates).await;
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(
            connection
                .request(RpcCommand::GetStateSnapshot)
                .expect("请求应被接受"),
        );
    }

    // 故意一段时间不排空：让 UI 通道堆满，验证失败批次不会被丢弃。
    tokio::time::sleep(Duration::from_millis(500)).await;

    let mut failed_ids: Vec<String> = Vec::new();
    let collect = async {
        while let Some(update) = updates.recv().await {
            match update {
                DaemonUpdate::RequestsFailed { request_ids, .. } => {
                    failed_ids.extend(request_ids);
                    if ids.iter().all(|id| {
                        failed_ids.iter().any(|failed| failed == id)
                            || failed_ids.iter().any(|failed| failed.contains(id))
                    }) {
                        return;
                    }
                }
                DaemonUpdate::Response { request_id, .. } => failed_ids.push(request_id),
                _ => {}
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("排空后必须收到全部在途请求的结局");

    for id in &ids {
        assert!(
            failed_ids.iter().any(|failed| failed == id),
            "通道压力下请求 {id} 的失败不得被静默丢弃，实际收到 {failed_ids:?}"
        );
    }

    drop(connection);
    server.abort();
}
