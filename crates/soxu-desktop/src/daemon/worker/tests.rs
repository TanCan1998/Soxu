use super::*;

use std::net::TcpListener as StdTcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

use super::handshake::read_refresh_snapshot;
use crate::daemon::requests::REQUEST_TIMEOUT;

/// 持续滴发「非 Hello」帧的 stub 守护进程：修复前会让握手循环无限续期。
fn junk_frame_server(
    listener: StdTcpListener,
    accepted: Arc<AtomicUsize>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("stub 运行时");
        runtime.block_on(async move {
            listener.set_nonblocking(true).expect("非阻塞监听");
            let listener = tokio::net::TcpListener::from_std(listener).expect("tokio 监听");
            loop {
                let Ok((stream, _peer)) = listener.accept().await else {
                    break;
                };
                accepted.fetch_add(1, Ordering::SeqCst);
                let Ok(mut socket) = accept_async(stream).await else {
                    continue;
                };
                loop {
                    let junk = serde_json::json!({ "unexpected": true }).to_string();
                    if socket.send(Message::Text(junk.into())).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        });
    })
}

fn wait_finished(handle: &std::thread::JoinHandle<()>, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if handle.is_finished() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    handle.is_finished()
}

fn config_for(addr: std::net::SocketAddr, handshake_timeout: Duration) -> WorkerConfig {
    WorkerConfig {
        endpoint: DaemonEndpoint::parse(&addr.to_string()).expect("端点"),
        retry: RetryPolicy::for_tests(),
        client_version: "test".to_owned(),
        handshake_timeout,
        request_timeout: REQUEST_TIMEOUT,
        autostart: false,
        locale: Arc::new(crate::i18n::SharedLocale::new("zh-CN")),
    }
}

#[tokio::test]
async fn side_refresh_hello_has_an_absolute_timeout() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("隔离回环地址");
    let endpoint = DaemonEndpoint::parse(&listener.local_addr().expect("监听地址").to_string())
        .expect("合法端点");
    let stalled = async {
        let (stream, _) = listener.accept().await.expect("接收副连接");
        let mut socket = accept_async(stream).await.expect("接受 WebSocket");
        assert!(matches!(socket.next().await, Some(Ok(Message::Text(_)))));
        while socket.send(Message::Text("{}".into())).await.is_ok() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    let refresh = read_refresh_snapshot(endpoint, "fixture".into(), Duration::from_millis(160));
    tokio::pin!(stalled, refresh);
    tokio::select! {
        result = &mut refresh => assert_eq!(
            result.expect_err("未知帧不能延长副握手").message,
            "等待副连接刷新握手超时"
        ),
        () = &mut stalled => panic!("夹具应保持连接直到刷新超时"),
        () = sleep(Duration::from_secs(3)) => panic!("副握手未按预算结束"),
    }
}

/// 回归：未知帧持续滴发时，握手必须受绝对截止时间约束，不得无限握手。
///
/// 修复前该测试会失败：读取 ServerHello 的循环每帧重置 5s 超时，守护进程每 20ms 滴发一帧
/// 即可让后台线程永不返回，`Reconnecting`/`Offline` 状态与第二次连接都不会出现。
#[test]
fn handshake_deadline_bounds_endless_junk_frames() {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
    let addr = listener.local_addr().expect("本地地址");
    let accepted = Arc::new(AtomicUsize::new(0));
    let _server = junk_frame_server(listener, accepted.clone());

    let (command_tx, command_rx) = mpsc::channel(8);
    let (update_tx, mut update_rx) = mpsc::channel(64);
    let worker = std::thread::spawn(move || {
        run(
            config_for(addr, Duration::from_millis(250)),
            command_rx,
            update_tx,
        );
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_failure_state = false;
    while Instant::now() < deadline {
        match update_rx.try_recv() {
            Ok(DaemonUpdate::Status(status))
                if matches!(
                    status.state,
                    ConnectionState::Reconnecting { .. } | ConnectionState::Offline
                ) =>
            {
                saw_failure_state = true;
                break;
            }
            Ok(_) => {}
            Err(mpsc::error::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(mpsc::error::TryRecvError::Disconnected) => break,
        }
    }
    assert!(
        saw_failure_state,
        "握手必须在绝对截止时间内失败并进入重连/离线，而不是无限握手"
    );

    // 失败后必须继续重试（而不是卡在首个连接上）：等待第二次建连。
    let retry_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < retry_deadline && accepted.load(Ordering::SeqCst) < 2 {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        accepted.load(Ordering::SeqCst) >= 2,
        "截止时间后应重试新连接，而不是卡在首个连接"
    );

    let _ = command_tx.try_send(WorkerCommand::Shutdown);
    let exited = wait_finished(&worker, Duration::from_secs(2));
    assert!(exited, "Shutdown 后后台线程必须在有界时间内退出");
    let _ = worker.join();
}

/// 回归：握手期间 UI 释放（命令通道关闭）必须立即结束后台线程。
///
/// 握手预算刻意设为 30s，远大于断言窗口，证明退出不是靠 I/O 超时。
/// 修复前该测试会失败：读取 ServerHello 期间不轮询命令通道，线程会滞留到超时。
#[test]
fn ui_release_during_handshake_exits_promptly() {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
    let addr = listener.local_addr().expect("本地地址");
    let accepted = Arc::new(AtomicUsize::new(0));
    let _server = junk_frame_server(listener, accepted.clone());

    let (command_tx, command_rx) = mpsc::channel(8);
    let (update_tx, mut update_rx) = mpsc::channel(64);
    let worker = std::thread::spawn(move || {
        run(
            config_for(addr, Duration::from_secs(30)),
            command_rx,
            update_tx,
        );
    });

    std::thread::sleep(Duration::from_millis(300));
    drop(command_tx);

    assert!(
        wait_finished(&worker, Duration::from_secs(2)),
        "UI 释放后后台线程必须在有界时间内退出，而不是等满握手超时"
    );
    let _ = worker.join();

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut closed = false;
    while Instant::now() < deadline {
        match update_rx.try_recv() {
            Err(mpsc::error::TryRecvError::Disconnected) => {
                closed = true;
                break;
            }
            Ok(_) => {}
            Err(mpsc::error::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    assert!(closed, "UI 释放后 updates 接收端必须明确关闭");
}
