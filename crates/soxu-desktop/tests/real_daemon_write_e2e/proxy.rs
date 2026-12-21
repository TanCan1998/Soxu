//! 链路 5 的可控回环 TCP/WebSocket 代理：观察真实 RPC、精准丢弃单帧事件、主动切断连接。
//!
//! 代理只做透明帧转发，不伪造客户端请求、不改写任何载荷；断线恢复由桌面
//! `DaemonConnection` 自身重试阶梯驱动，代理仅决定何时允许下一次握手成功。

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{accept_async, connect_async};

use super::support::must_ok;

/// 经代理观测到的一条真实 RPC（仅解析客户端 → 守护进程文本帧）。
#[derive(Clone, Debug)]
pub struct ObservedRpc {
    pub method: String,
    pub params: Value,
}

#[derive(Default)]
struct ProxyShared {
    requests: Vec<ObservedRpc>,
    dropped_event_seqs: Vec<u64>,
    connection_count: u64,
    drop_next_event: bool,
    paused: bool,
}

/// 代理句柄：测试侧通过它暂停/恢复连接、武装丢帧并读取观测记录。
pub struct ProxyHandle {
    pub addr: SocketAddr,
    shared: Arc<Mutex<ProxyShared>>,
    kill: watch::Sender<u64>,
    listener: tokio::task::JoinHandle<()>,
}

impl ProxyHandle {
    pub async fn start(upstream: SocketAddr) -> Self {
        let listener = must_ok(
            TcpListener::bind(("127.0.0.1", 0u16)).await,
            "bind proxy listener",
        );
        let addr = must_ok(listener.local_addr(), "read proxy local addr");
        let shared = Arc::new(Mutex::new(ProxyShared::default()));
        let (kill, _) = watch::channel(0u64);
        let listener_shared = Arc::clone(&shared);
        let listener_kill = kill.clone();
        let task = tokio::spawn(async move {
            loop {
                let (stream, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                let paused = { lock_shared(&listener_shared).paused };
                if paused {
                    drop(stream);
                    continue;
                }
                {
                    let mut guard = lock_shared(&listener_shared);
                    guard.connection_count = guard.connection_count.saturating_add(1);
                }
                let start_gen = *listener_kill.borrow();
                let kill_rx = listener_kill.subscribe();
                let connection_shared = Arc::clone(&listener_shared);
                tokio::spawn(async move {
                    forward_connection(stream, upstream, connection_shared, kill_rx, start_gen)
                        .await;
                });
            }
        });
        Self {
            addr,
            shared,
            kill,
            listener: task,
        }
    }

    pub fn pause_and_cut(&self) {
        {
            let mut guard = lock_shared(&self.shared);
            guard.paused = true;
        }
        let next = self.kill.borrow().saturating_add(1);
        let _ = self.kill.send(next);
    }

    pub fn resume(&self) {
        lock_shared(&self.shared).paused = false;
    }

    pub fn arm_drop_next_event(&self) {
        lock_shared(&self.shared).drop_next_event = true;
    }

    pub fn requests(&self) -> Vec<ObservedRpc> {
        lock_shared(&self.shared).requests.clone()
    }

    pub fn dropped_event_seqs(&self) -> Vec<u64> {
        lock_shared(&self.shared).dropped_event_seqs.clone()
    }

    pub fn connection_count(&self) -> u64 {
        lock_shared(&self.shared).connection_count
    }

    pub fn shutdown(&self) {
        {
            let mut guard = lock_shared(&self.shared);
            guard.paused = true;
        }
        let next = self.kill.borrow().saturating_add(1);
        let _ = self.kill.send(next);
        self.listener.abort();
    }
}

impl Drop for ProxyHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn lock_shared(shared: &Arc<Mutex<ProxyShared>>) -> std::sync::MutexGuard<'_, ProxyShared> {
    match shared.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

async fn forward_connection(
    client: TcpStream,
    upstream: SocketAddr,
    shared: Arc<Mutex<ProxyShared>>,
    mut kill_rx: watch::Receiver<u64>,
    start_gen: u64,
) {
    let client_ws = match accept_async(client).await {
        Ok(ws) => ws,
        Err(_) => return,
    };
    if *kill_rx.borrow() != start_gen {
        return;
    }
    let upstream_url = format!("ws://{upstream}/ws");
    let upstream_ws = match connect_async(upstream_url).await {
        Ok((ws, _response)) => ws,
        Err(_) => return,
    };
    let (mut client_sink, mut client_stream) = client_ws.split();
    let (mut upstream_sink, mut upstream_stream) = upstream_ws.split();

    loop {
        if *kill_rx.borrow() != start_gen {
            return;
        }
        tokio::select! {
            biased;
            changed = kill_rx.changed() => {
                let _ = changed;
                return;
            }
            incoming = client_stream.next() => match incoming {
                Some(Ok(message)) => {
                    if let Message::Text(text) = &message
                        && let Ok(value) = serde_json::from_str::<Value>(text.as_str())
                        && let Some(observed) = parse_request(&value)
                    {
                        lock_shared(&shared).requests.push(observed);
                    }
                    let is_close = matches!(message, Message::Close(_));
                    if upstream_sink.send(message).await.is_err() || is_close {
                        return;
                    }
                }
                Some(Err(_)) | None => return,
            },
            outgoing = upstream_stream.next() => match outgoing {
                Some(Ok(message)) => {
                    if let Message::Text(text) = &message
                        && let Ok(value) = serde_json::from_str::<Value>(text.as_str())
                        && is_event_frame(&value)
                    {
                        let seq = value.get("seq").and_then(Value::as_u64);
                        let drop_it = {
                            let mut guard = lock_shared(&shared);
                            if guard.drop_next_event {
                                guard.drop_next_event = false;
                                if let Some(seq) = seq {
                                    guard.dropped_event_seqs.push(seq);
                                }
                                true
                            } else {
                                false
                            }
                        };
                        if drop_it {
                            continue;
                        }
                    }
                    let is_close = matches!(message, Message::Close(_));
                    if client_sink.send(message).await.is_err() || is_close {
                        return;
                    }
                }
                Some(Err(_)) | None => return,
            },
        }
    }
}

/// 从客户端文本帧提取 RPC 方法名与参数（兼容标签枚举在 `command` 字段内层与平铺形状）。
fn parse_request(value: &Value) -> Option<ObservedRpc> {
    value.get("request_id")?;
    let command = match value.get("command") {
        Some(command) => command,
        None => value,
    };
    let method = command.get("method")?.as_str()?.to_owned();
    let params = match command.get("params") {
        Some(params) => params.clone(),
        None => Value::Null,
    };
    Some(ObservedRpc { method, params })
}

/// 守护进程 → 客户端的事件信封（带 `seq`，不含握手/响应字段）。
fn is_event_frame(value: &Value) -> bool {
    value.get("seq").is_some()
        && value.get("daemon_version").is_none()
        && value.get("request_id").is_none()
}
