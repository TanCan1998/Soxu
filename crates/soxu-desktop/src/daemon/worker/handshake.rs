//! 握手预算、建连与副连接快照刷新：所有等待共用同一份绝对截止时间。

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use crate::i18n::{LocalizedSource, wave_f1_text as copy};
use futures_util::{SinkExt, StreamExt};
use soxu_protocol::{ClientHello, ClientKind, PROTOCOL_VERSION, ServerHello};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use super::deliver::deliver_failures;
use super::session::frames::{ParsedFrame, parse_frame};
use super::session::{DisconnectReason, Session};
use super::{CLOSE_FLUSH_TIMEOUT, SNAPSHOT_SEND_TIMEOUT, WorkerCommand, WorkerConfig};
use crate::daemon::cursor::{EventBuffer, EventCursor};
use crate::daemon::endpoint::DaemonEndpoint;
use crate::daemon::projection::SnapshotCounts;
use crate::daemon::requests::not_connected_outcome;
use crate::daemon::runtime::DaemonUpdate;
use crate::daemon::status::{ConnectionState, DaemonStatus};

pub(crate) enum ConnectFailure {
    /// UI 已释放，后台线程应退出。
    Closed,
    /// 握手期间收到显式重连请求。
    ReconnectRequested,
    /// 需要配对（HTTP 401/403）。
    Pairing(LocalizedSource),
    /// 确定性拒绝（协议不匹配等），不得自动重试。
    Rejected(DisconnectReason),
    /// TCP 连接被拒绝：仅此类失败可以触发本地自启。
    Refused(LocalizedSource),
    /// 可重试的传输失败。
    Transient(LocalizedSource),
}

/// 握手绝对截止时间：连接、ClientHello、ServerHello 共用同一份预算。
pub(crate) struct HandshakeDeadline {
    at: Instant,
}

impl HandshakeDeadline {
    fn new(budget: Duration) -> Self {
        Self {
            at: Instant::now() + budget,
        }
    }

    /// 剩余预算；已耗尽返回 `None`。
    fn remaining(&self) -> Option<Duration> {
        let now = Instant::now();
        if now >= self.at {
            None
        } else {
            Some(self.at - now)
        }
    }
}

/// 在剩余握手预算内等待一个步骤，同时响应 UI 命令。
///
/// 每次等待只消费剩余预算（不重置），因此持续滴发的未知帧无法无限延长握手；
/// `Shutdown`/命令通道关闭立即使后台线程退出，`ReconnectNow` 则放弃本次尝试。
pub(crate) async fn handshake_step<F, T>(
    commands: &mut mpsc::Receiver<WorkerCommand>,
    updates: &mpsc::Sender<DaemonUpdate>,
    deadline: &HandshakeDeadline,
    cap: Option<Duration>,
    stage: &'static str,
    future: F,
) -> Result<T, ConnectFailure>
where
    F: Future<Output = T>,
{
    let Some(remaining) = deadline.remaining() else {
        return Err(ConnectFailure::Transient(
            copy::daemon::handshake_budget_exhausted_source(stage),
        ));
    };
    let budget = cap.map_or(remaining, |cap| remaining.min(cap));
    let step_deadline = Instant::now() + budget;
    tokio::pin!(future);
    loop {
        let Some(total_left) = deadline.remaining() else {
            return Err(ConnectFailure::Transient(
                copy::daemon::handshake_budget_exhausted_source(stage),
            ));
        };
        let step_left = step_deadline.saturating_duration_since(Instant::now());
        if step_left.is_zero() {
            return Err(ConnectFailure::Transient(
                copy::daemon::handshake_stage_timeout_source(stage),
            ));
        }
        let step_budget = step_left.min(total_left);
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                Some(WorkerCommand::ReconnectNow) => {
                    return Err(ConnectFailure::ReconnectRequested);
                }
                Some(WorkerCommand::Shutdown) | None => return Err(ConnectFailure::Closed),
                Some(WorkerCommand::Request { request_id, .. }) => {
                    // 握手尚未完成，无法为该请求建立响应通道：立即失败而不是挂起等待。
                    let _ = deliver_failures(
                        updates,
                        commands,
                        vec![request_id],
                        not_connected_outcome(),
                    )
                    .await;
                }
            },
            result = timeout(step_budget, &mut future) => {
                return match result {
                    Ok(value) => Ok(value),
                    Err(_) => Err(ConnectFailure::Transient(copy::daemon::handshake_stage_timeout_source(stage))),
                };
            }
        }
    }
}

pub(crate) fn classify_ws_error(error: WsError) -> ConnectFailure {
    match error {
        WsError::Http(response) => {
            let code = response.status().as_u16();
            if code == 401 || code == 403 {
                ConnectFailure::Pairing(copy::daemon::pairing_required_source(code))
            } else {
                ConnectFailure::Transient(copy::daemon::handshake_http_error_source(code))
            }
        }
        WsError::Io(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
            ConnectFailure::Refused(copy::daemon::connect_failed_source(error))
        }
        other => ConnectFailure::Transient(copy::daemon::connect_failed_source(other)),
    }
}

pub(crate) fn client_hello_text(client_version: &str) -> Result<String, ConnectFailure> {
    serde_json::to_string(&ClientHello {
        client_kind: ClientKind::Desktop,
        client_version: client_version.to_owned(),
        protocol_version: PROTOCOL_VERSION,
        // 快照已覆盖基线内的事件，握手不请求重复回放。
        after_seq: None,
        device_id: None,
    })
    .map_err(|error| {
        ConnectFailure::Rejected(DisconnectReason::ui(
            copy::daemon::hello_serialize_failed_source(error.to_string()),
        ))
    })
}

/// 副连接刷新失败：区分 UI 结构化文案与外部/协议原始文本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RefreshFailure {
    /// 当前语言渲染结果。
    pub(crate) message: String,
    /// 显式 UI 结构化来源；外部/协议原始文本为 `None`。
    pub(crate) source: Option<crate::i18n::LocalizedSource>,
}

impl RefreshFailure {
    fn ui(source: crate::i18n::LocalizedSource) -> Self {
        Self {
            message: source.render(),
            source: Some(source),
        }
    }

    fn ui_const(value: crate::i18n::LocalizedStr) -> Self {
        Self::ui(crate::i18n::LocalizedSource::from_localized(value))
    }

    fn external(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            source: None,
        }
    }
}

pub(crate) async fn read_refresh_snapshot(
    endpoint: DaemonEndpoint,
    client_version: String,
    budget: Duration,
) -> Result<ServerHello, RefreshFailure> {
    let (mut socket, hello) = timeout(budget, async {
        let (mut socket, _) = connect_async(endpoint.ws_url())
            .await
            .map_err(|error| RefreshFailure::external(error.to_string()))?;
        let hello = serde_json::to_string(&ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: client_version.clone(),
            protocol_version: PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        })
        .map_err(|error| {
            RefreshFailure::ui(copy::daemon::hello_serialize_failed_source(
                error.to_string(),
            ))
        })?;
        socket
            .send(Message::Text(hello.into()))
            .await
            .map_err(|error| RefreshFailure::external(error.to_string()))?;
        while let Some(frame) = socket.next().await {
            match frame.map_err(|error| RefreshFailure::external(error.to_string()))? {
                Message::Text(raw) => match parse_frame(raw.as_str()) {
                    ParsedFrame::Hello(hello) if hello.protocol_version == PROTOCOL_VERSION => {
                        return Ok((socket, hello));
                    }
                    ParsedFrame::Hello(_) => {
                        return Err(RefreshFailure::ui_const(
                            copy::daemon::REFRESH_PROTOCOL_MISMATCH,
                        ));
                    }
                    ParsedFrame::Response(response) if !response.ok => {
                        return Err(response.error.map_or_else(
                            || RefreshFailure::ui_const(copy::daemon::REFRESH_HELLO_REJECTED),
                            |error| RefreshFailure::external(error.summary_zh),
                        ));
                    }
                    _ => {}
                },
                Message::Close(_) => break,
                _ => {}
            }
        }
        Err(RefreshFailure::ui_const(copy::daemon::REFRESH_CLOSED))
    })
    .await
    .map_err(|_| RefreshFailure::ui_const(copy::daemon::REFRESH_TIMEOUT))??;
    let _ = timeout(CLOSE_FLUSH_TIMEOUT, socket.send(Message::Close(None))).await;
    Ok(hello)
}

pub(crate) type RefreshHandshake =
    Pin<Box<dyn Future<Output = Result<ServerHello, RefreshFailure>> + Send>>;

pub(crate) async fn open_session(
    config: &WorkerConfig,
    status: &mut DaemonStatus,
    updates: &mpsc::Sender<DaemonUpdate>,
    last_sent: &mut Option<DaemonStatus>,
    commands: &mut mpsc::Receiver<WorkerCommand>,
) -> Result<(Session, Instant), ConnectFailure> {
    let deadline = HandshakeDeadline::new(config.handshake_timeout);

    let socket = match handshake_step(
        commands,
        updates,
        &deadline,
        None,
        "connect",
        connect_async(config.endpoint.ws_url()),
    )
    .await?
    {
        Ok((socket, _response)) => socket,
        Err(error) => return Err(classify_ws_error(error)),
    };
    let (mut sink, mut stream) = socket.split();

    let hello_raw = client_hello_text(&config.client_version)?;
    match handshake_step(
        commands,
        updates,
        &deadline,
        None,
        "client_hello",
        sink.send(Message::Text(hello_raw.into())),
    )
    .await?
    {
        Ok(()) => {}
        Err(error) => {
            return Err(ConnectFailure::Transient(
                copy::daemon::hello_send_failed_source(error),
            ));
        }
    }

    let server_hello = loop {
        // 每一轮只消耗剩余预算：持续滴发未知帧的守护进程无法无限延长握手。
        let frame = match handshake_step(
            commands,
            updates,
            &deadline,
            None,
            "server_hello",
            stream.next(),
        )
        .await?
        {
            Some(Ok(frame)) => frame,
            Some(Err(error)) => {
                return Err(ConnectFailure::Transient(
                    copy::daemon::handshake_read_failed_source(error),
                ));
            }
            None => {
                return Err(ConnectFailure::Transient(LocalizedSource::from_localized(
                    copy::daemon::HANDSHAKE_CLOSED,
                )));
            }
        };
        match frame {
            Message::Text(raw) => match parse_frame(raw.as_str()) {
                ParsedFrame::Hello(hello) => break hello,
                ParsedFrame::Response(response) if !response.ok => {
                    let reason = response.error.map_or_else(
                        || DisconnectReason::ui_const(copy::daemon::HANDSHAKE_REJECTED),
                        |error| DisconnectReason::external(error.summary_zh),
                    );
                    return Err(ConnectFailure::Rejected(reason));
                }
                // 握手前不应出现的事件帧、迟到响应与未知帧一律忽略（预算仍会递减）。
                _ => continue,
            },
            Message::Close(_) => {
                return Err(ConnectFailure::Transient(LocalizedSource::from_localized(
                    copy::daemon::HANDSHAKE_CLOSED,
                )));
            }
            _ => continue,
        }
    };

    if server_hello.protocol_version != PROTOCOL_VERSION {
        return Err(ConnectFailure::Rejected(DisconnectReason::ui(
            copy::daemon::protocol_mismatch_source(server_hello.protocol_version, PROTOCOL_VERSION),
        )));
    }

    // 快照固定头部 H：旧版守护进程缺 `snapshot_seq` 时才回落 `latest_seq`。
    let baseline = server_hello.snapshot_seq.unwrap_or(server_hello.latest_seq);
    status.state = ConnectionState::Online;
    status.daemon_version = Some(server_hello.daemon_version);
    status.protocol_version = Some(server_hello.protocol_version);
    status.counts = SnapshotCounts::from_snapshot(&server_hello.snapshot);
    status.latest_seq = Some(server_hello.latest_seq);
    status.last_applied = Some(baseline);
    status.dropped_events = 0;
    status.last_error = None;
    status.last_error_source = None;
    // 能力位由握手权威给出：旧版守护进程缺字段时保持 `None`（= 不可用）。
    status.capabilities = server_hello.capabilities;

    let snapshot = std::sync::Arc::new(server_hello.snapshot);
    // 首屏快照必须先于任何事件送达 UI：超时或通道关闭都按可重试连接失败处理，
    // 绝不在「UI 没有基线」的状态下进入事件循环；同时受握手绝对截止时间约束。
    match handshake_step(
        commands,
        updates,
        &deadline,
        Some(SNAPSHOT_SEND_TIMEOUT),
        "snapshot",
        updates.send(DaemonUpdate::Snapshot {
            snapshot,
            status: status.clone(),
        }),
    )
    .await?
    {
        Ok(()) => *last_sent = Some(status.clone()),
        Err(_) => return Err(ConnectFailure::Closed),
    }

    Ok((
        Session {
            sink,
            stream,
            cursor: EventCursor::new(baseline),
            snapshot_floor_seq: baseline,
            inbox: EventBuffer::new(),
            pending: EventBuffer::new(),
            status: status.clone(),
            last_sent: None,
            request_seq: 0,
            inflight: BTreeMap::new(),
            outcomes: VecDeque::new(),
            request_timeout: config.request_timeout,
            endpoint: config.endpoint.clone(),
            client_version: config.client_version.clone(),
            daemon_fingerprint: server_hello.daemon_fingerprint,
            handshake_timeout: config.handshake_timeout,
            refresh_handshake: None,
            refresh_ready: None,
        },
        Instant::now(),
    ))
}
