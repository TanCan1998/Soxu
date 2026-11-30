//! 守护进程只读连接的唯一所有者：一个后台线程 + 一个 `current_thread` tokio 运行时。
//!
//! 状态机（单线程内顺序执行，无锁、无跨线程共享可变状态）：
//!
//! ```text
//! Connecting ──握手+快照──> Online ──缺口/断线/裁剪──> 退避 ──> Connecting
//!      │                       │
//!      └──401/403──> NeedsPairing（停等显式重连，不自行重试）
//! ```
//!
//! 对齐参考实现：
//! - t3code `09_connection-runtime.md`：本层是传输重试的唯一所有者；传输健康不等于数据新鲜；
//!   离线/鉴权失败等待显式唤醒。
//! - padu `crates/padu-client/src/client.rs`：握手有独立读超时；未应用事件队列有硬上限，
//!   溢出丢最旧而不是无界增长。

use std::future::Future;
use std::time::{Duration, Instant};

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use soxu_protocol::{
    ClientHello, ClientKind, DaemonEvent, EventEnvelope, PROTOCOL_VERSION, RpcCommand, RpcRequest,
    RpcResponse, RpcResultData, ServerHello,
};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

use super::cursor::{CursorDecision, EventBuffer, EventCursor};
use super::endpoint::DaemonEndpoint;
use super::projection::SnapshotCounts;
use super::retry::{RetryLadder, RetryPolicy};
use super::runtime::DaemonUpdate;
use super::status::{ConnectionState, DaemonStatus};

/// 握手（连接 + ClientHello + ServerHello）**总**超时（绝对截止时间，不按帧重置）。
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// 单页追平响应等待上限。
const CATCH_UP_TIMEOUT: Duration = Duration::from_secs(10);
/// 追平分页大小（对齐守护进程默认页大小）。
const CATCH_UP_PAGE_LIMIT: u32 = 500;
/// 单次缺口最多连续追平的页数，超过即重连重取快照。
const CATCH_UP_MAX_PAGES: usize = 64;
/// 首屏快照投递 UI 的等待上限（UI 侧持续排空，正常远小于此值）。
const SNAPSHOT_SEND_TIMEOUT: Duration = Duration::from_secs(2);
/// 关闭前发 Close 帧的等待上限。
const CLOSE_FLUSH_TIMEOUT: Duration = Duration::from_millis(500);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// UI → 后台命令（有界通道，UI 只 `try_send`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkerCommand {
    /// 立即重连（清空退避阶梯）。
    ReconnectNow,
    /// 退出后台线程。
    Shutdown,
}

/// 后台线程配置。
pub(crate) struct WorkerConfig {
    pub endpoint: DaemonEndpoint,
    pub retry: RetryPolicy,
    pub client_version: String,
    /// 握手绝对截止时间（测试可注入短预算，不污染公开 API）。
    pub handshake_timeout: Duration,
}

/// 后台线程入口（阻塞直到收到 shutdown 或 UI 通道关闭）。
pub(crate) fn run(
    config: WorkerConfig,
    mut commands: mpsc::Receiver<WorkerCommand>,
    updates: mpsc::Sender<DaemonUpdate>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = updates.try_send(DaemonUpdate::Status(DaemonStatus {
                last_error: Some(format!("无法创建守护进程连接运行时：{error}")),
                ..DaemonStatus::default()
            }));
            return;
        }
    };
    runtime.block_on(connect_loop(config, &mut commands, &updates));
}

async fn connect_loop(
    config: WorkerConfig,
    commands: &mut mpsc::Receiver<WorkerCommand>,
    updates: &mpsc::Sender<DaemonUpdate>,
) {
    let mut status = DaemonStatus::offline();
    let mut last_sent: Option<DaemonStatus> = None;
    let mut ladder = RetryLadder::new(config.retry.clone());

    loop {
        status.state = ConnectionState::Connecting;
        status.last_error = None;
        if !send_status(updates, &status, &mut last_sent) {
            return;
        }

        match open_session(&config, &mut status, updates, &mut last_sent, commands).await {
            Ok((mut session, connected_at)) => {
                let outcome = session.run(commands, updates).await;
                ladder.note_connection_closed(connected_at.elapsed());
                status = session.take_status();
                match outcome {
                    SessionOutcome::Shutdown => {
                        let _ = send_status(updates, &status, &mut last_sent);
                        return;
                    }
                    SessionOutcome::Reconnect => {
                        ladder.reset();
                        status.last_error = None;
                    }
                    SessionOutcome::Disconnect(reason) => {
                        status.last_error = Some(reason);
                    }
                }
            }
            Err(ConnectFailure::Closed) => return,
            Err(ConnectFailure::ReconnectRequested) => {
                // 用户在握手期间显式要求重连：丢弃本次尝试，重置阶梯重来。
                ladder.reset();
                continue;
            }
            Err(ConnectFailure::Pairing(message)) => {
                // 鉴权失败不进入重试阶梯：等待显式重连或应用重启。
                status.state = ConnectionState::NeedsPairing;
                status.last_error = Some(message);
                // 终态必须可见：有界等待 UI 排空，且可被 shutdown/显式重连中断。
                match send_status_reliable(updates, &status, &mut last_sent, commands).await {
                    StatusDelivery::Closed => return,
                    StatusDelivery::ReconnectRequested => {
                        ladder.reset();
                        continue;
                    }
                    StatusDelivery::Delivered => {}
                }
                if !park(commands).await {
                    return;
                }
                ladder.reset();
                continue;
            }
            Err(ConnectFailure::Rejected(message)) => {
                // 协议版本不匹配等确定性拒绝：重试只会形成风暴，同样停等显式唤醒。
                status.state = ConnectionState::Offline;
                status.last_error = Some(message);
                match send_status_reliable(updates, &status, &mut last_sent, commands).await {
                    StatusDelivery::Closed => return,
                    StatusDelivery::ReconnectRequested => {
                        ladder.reset();
                        continue;
                    }
                    StatusDelivery::Delivered => {}
                }
                if !park(commands).await {
                    return;
                }
                ladder.reset();
                continue;
            }
            Err(ConnectFailure::Transient(message)) => {
                status.last_error = Some(message);
            }
        }

        let delay = ladder.next_delay();
        status.state = ConnectionState::Reconnecting {
            attempt: ladder.attempt(),
            next_in: delay,
        };
        if !send_status(updates, &status, &mut last_sent) {
            return;
        }
        tokio::select! {
            command = commands.recv() => match command {
                Some(WorkerCommand::Shutdown) | None => return,
                Some(WorkerCommand::ReconnectNow) => ladder.reset(),
            },
            () = sleep(delay) => {}
        }
    }
}

/// 停等显式唤醒：返回 `true` 表示收到重连请求，`false` 表示应退出。
async fn park(commands: &mut mpsc::Receiver<WorkerCommand>) -> bool {
    match commands.recv().await {
        Some(WorkerCommand::ReconnectNow) => true,
        Some(WorkerCommand::Shutdown) | None => false,
    }
}

/// 非阻塞投递状态；通道满时丢弃本次（下一次状态变化会覆盖），关闭时返回 `false`。
///
/// 仅用于 `Connecting` / `Reconnecting` 这类会被后续状态覆盖的中间态。
fn send_status(
    updates: &mpsc::Sender<DaemonUpdate>,
    status: &DaemonStatus,
    last_sent: &mut Option<DaemonStatus>,
) -> bool {
    if last_sent.as_ref() == Some(status) {
        return true;
    }
    match updates.try_send(DaemonUpdate::Status(status.clone())) {
        Ok(()) => {
            *last_sent = Some(status.clone());
            true
        }
        Err(mpsc::error::TrySendError::Full(_)) => true,
        Err(mpsc::error::TrySendError::Closed(_)) => false,
    }
}

/// 终态投递结果。
enum StatusDelivery {
    Delivered,
    /// 送达前用户已请求重连：调用方应跳过停等直接重连。
    ReconnectRequested,
    /// UI 已释放或收到 shutdown。
    Closed,
}

/// 终态（`NeedsPairing` / `Offline`）投递：有界等待 UI 排空通道，可被命令中断。
///
/// 终态之后不会再有状态变化补发，因此不能用 best-effort `try_send`。
async fn send_status_reliable(
    updates: &mpsc::Sender<DaemonUpdate>,
    status: &DaemonStatus,
    last_sent: &mut Option<DaemonStatus>,
    commands: &mut mpsc::Receiver<WorkerCommand>,
) -> StatusDelivery {
    if last_sent.as_ref() == Some(status) {
        return StatusDelivery::Delivered;
    }
    tokio::select! {
        biased;
        command = commands.recv() => match command {
            Some(WorkerCommand::ReconnectNow) => StatusDelivery::ReconnectRequested,
            Some(WorkerCommand::Shutdown) | None => StatusDelivery::Closed,
        },
        permit = updates.reserve() => match permit {
            Ok(permit) => {
                permit.send(DaemonUpdate::Status(status.clone()));
                *last_sent = Some(status.clone());
                StatusDelivery::Delivered
            }
            Err(_) => StatusDelivery::Closed,
        },
    }
}

enum ConnectFailure {
    /// UI 已释放，后台线程应退出。
    Closed,
    /// 握手期间收到显式重连请求。
    ReconnectRequested,
    /// 需要配对（HTTP 401/403）。
    Pairing(String),
    /// 确定性拒绝（协议不匹配等），不得自动重试。
    Rejected(String),
    /// 可重试的传输失败。
    Transient(String),
}

/// 握手绝对截止时间：连接、ClientHello、ServerHello 共用同一份预算。
struct HandshakeDeadline {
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
async fn handshake_step<F, T>(
    commands: &mut mpsc::Receiver<WorkerCommand>,
    deadline: &HandshakeDeadline,
    cap: Option<Duration>,
    stage: &'static str,
    future: F,
) -> Result<T, ConnectFailure>
where
    F: Future<Output = T>,
{
    let Some(remaining) = deadline.remaining() else {
        return Err(ConnectFailure::Transient(format!(
            "握手总预算耗尽（阶段 {stage}）"
        )));
    };
    let budget = cap.map_or(remaining, |cap| remaining.min(cap));
    tokio::select! {
        biased;
        command = commands.recv() => match command {
            Some(WorkerCommand::ReconnectNow) => Err(ConnectFailure::ReconnectRequested),
            Some(WorkerCommand::Shutdown) | None => Err(ConnectFailure::Closed),
        },
        result = timeout(budget, future) => match result {
            Ok(value) => Ok(value),
            Err(_) => Err(ConnectFailure::Transient(format!(
                "握手阶段 {stage} 超出截止时间"
            ))),
        },
    }
}

enum SessionOutcome {
    Shutdown,
    Reconnect,
    Disconnect(String),
}

enum CatchUpError {
    Shutdown,
    Reconnect(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameEffect {
    Continue,
    Reconnect,
}

enum ParsedFrame {
    Hello(ServerHello),
    Response(RpcResponse),
    Event(EventEnvelope<DaemonEvent>),
    Unknown,
}

/// 只按字段判别线缆帧类型：服务端在同一条 WS 上混发三种 JSON 形状。
fn parse_frame(raw: &str) -> ParsedFrame {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return ParsedFrame::Unknown;
    };
    if value.get("daemon_version").is_some() {
        return serde_json::from_value::<ServerHello>(value)
            .map_or(ParsedFrame::Unknown, ParsedFrame::Hello);
    }
    if value.get("request_id").is_some() {
        return serde_json::from_value::<RpcResponse>(value)
            .map_or(ParsedFrame::Unknown, ParsedFrame::Response);
    }
    if value.get("seq").is_some() {
        return serde_json::from_value::<EventEnvelope<DaemonEvent>>(value)
            .map_or(ParsedFrame::Unknown, ParsedFrame::Event);
    }
    ParsedFrame::Unknown
}

fn classify_ws_error(error: WsError) -> ConnectFailure {
    match error {
        WsError::Http(response) => {
            let code = response.status().as_u16();
            if code == 401 || code == 403 {
                ConnectFailure::Pairing(format!("守护进程要求配对（HTTP {code}）"))
            } else {
                ConnectFailure::Transient(format!("守护进程握手返回 HTTP {code}"))
            }
        }
        other => ConnectFailure::Transient(format!("无法连接守护进程：{other}")),
    }
}

async fn open_session(
    config: &WorkerConfig,
    status: &mut DaemonStatus,
    updates: &mpsc::Sender<DaemonUpdate>,
    last_sent: &mut Option<DaemonStatus>,
    commands: &mut mpsc::Receiver<WorkerCommand>,
) -> Result<(Session, Instant), ConnectFailure> {
    let deadline = HandshakeDeadline::new(config.handshake_timeout);

    let socket = match handshake_step(
        commands,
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

    let hello = ClientHello {
        client_kind: ClientKind::Desktop,
        client_version: config.client_version.clone(),
        protocol_version: PROTOCOL_VERSION,
        // 每次建连都以新快照为基线：重放 `[after_seq, H]` 只会与快照重复，
        // 由游标基线统一忽略，因此不携带上次游标（也避免为重复帧付费）。
        after_seq: None,
        device_id: None,
    };
    let hello_raw = serde_json::to_string(&hello)
        .map_err(|error| ConnectFailure::Rejected(format!("握手帧序列化失败：{error}")))?;
    match handshake_step(
        commands,
        &deadline,
        None,
        "client_hello",
        sink.send(Message::Text(hello_raw.into())),
    )
    .await?
    {
        Ok(()) => {}
        Err(error) => {
            return Err(ConnectFailure::Transient(format!(
                "发送握手帧失败：{error}"
            )));
        }
    }

    let server_hello = loop {
        // 每一轮只消耗剩余预算：持续滴发未知帧的守护进程无法无限延长握手。
        let frame =
            match handshake_step(commands, &deadline, None, "server_hello", stream.next()).await? {
                Some(Ok(frame)) => frame,
                Some(Err(error)) => {
                    return Err(ConnectFailure::Transient(format!("握手读取失败：{error}")));
                }
                None => {
                    return Err(ConnectFailure::Transient(
                        "守护进程在握手阶段关闭连接".to_owned(),
                    ));
                }
            };
        match frame {
            Message::Text(raw) => match parse_frame(raw.as_str()) {
                ParsedFrame::Hello(hello) => break hello,
                ParsedFrame::Response(response) if !response.ok => {
                    let message = response
                        .error
                        .map_or_else(|| "守护进程拒绝握手".to_owned(), |error| error.summary_zh);
                    return Err(ConnectFailure::Rejected(message));
                }
                // 握手前不应出现的事件帧、迟到响应与未知帧一律忽略（预算仍会递减）。
                _ => continue,
            },
            Message::Close(_) => {
                return Err(ConnectFailure::Transient(
                    "守护进程在握手阶段关闭连接".to_owned(),
                ));
            }
            _ => continue,
        }
    };

    if server_hello.protocol_version != PROTOCOL_VERSION {
        return Err(ConnectFailure::Rejected(format!(
            "守护进程协议版本 v{} 与客户端 v{PROTOCOL_VERSION} 不一致",
            server_hello.protocol_version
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

    let snapshot = std::sync::Arc::new(server_hello.snapshot);
    // 首屏快照必须先于任何事件送达 UI：超时或通道关闭都按可重试连接失败处理，
    // 绝不在「UI 没有基线」的状态下进入事件循环；同时受握手绝对截止时间约束。
    match handshake_step(
        commands,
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
            inbox: EventBuffer::new(),
            pending: EventBuffer::new(),
            status: status.clone(),
            last_sent: None,
            request_seq: 0,
        },
        Instant::now(),
    ))
}

struct Session {
    sink: SplitSink<Socket, Message>,
    stream: SplitStream<Socket>,
    cursor: EventCursor,
    /// 已收到但尚未应用的事件（缺口期间积压，有界）。
    inbox: EventBuffer,
    /// 已应用但尚未投递 UI 的事件（有界）。
    pending: EventBuffer,
    status: DaemonStatus,
    last_sent: Option<DaemonStatus>,
    request_seq: u64,
}

impl Session {
    fn take_status(&mut self) -> DaemonStatus {
        std::mem::take(&mut self.status)
    }

    async fn run(
        &mut self,
        commands: &mut mpsc::Receiver<WorkerCommand>,
        updates: &mpsc::Sender<DaemonUpdate>,
    ) -> SessionOutcome {
        loop {
            self.refresh_status();
            let deliverable = !self.pending.is_empty() || self.status_dirty();
            tokio::select! {
                biased;
                command = commands.recv() => match command {
                    Some(WorkerCommand::ReconnectNow) => {
                        self.close().await;
                        return SessionOutcome::Reconnect;
                    }
                    Some(WorkerCommand::Shutdown) | None => {
                        self.close().await;
                        return SessionOutcome::Shutdown;
                    }
                },
                // 守护进程不再来帧时，UI 排空通道也必须能唤醒投递。
                permit = updates.reserve(), if deliverable => match permit {
                    Ok(permit) => self.deliver(permit),
                    Err(_) => return SessionOutcome::Shutdown,
                },
                frame = self.stream.next() => match frame {
                    Some(Ok(Message::Text(raw))) => {
                        if self.on_text(raw.as_str()) == FrameEffect::Reconnect {
                            self.close().await;
                            return SessionOutcome::Disconnect(
                                "事件缓冲溢出或游标缺口，已重新握手取快照".to_owned(),
                            );
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        return SessionOutcome::Disconnect("守护进程关闭了连接".to_owned());
                    }
                    Some(Err(error)) => {
                        return SessionOutcome::Disconnect(format!("连接读取失败：{error}"));
                    }
                    _ => {}
                },
            }

            if self.catch_up_needed() {
                match self.catch_up(commands, updates).await {
                    Ok(()) => {}
                    Err(CatchUpError::Shutdown) => {
                        self.close().await;
                        return SessionOutcome::Shutdown;
                    }
                    Err(CatchUpError::Reconnect(reason)) => {
                        self.close().await;
                        return SessionOutcome::Disconnect(reason);
                    }
                }
            }
        }
    }

    fn on_text(&mut self, raw: &str) -> FrameEffect {
        let ParsedFrame::Event(event) = parse_frame(raw) else {
            return FrameEffect::Continue;
        };
        if self.inbox.push(event) {
            // 未应用队列溢出：宁可重连重取快照，也不静默丢事件。
            return FrameEffect::Reconnect;
        }
        if self.pump() {
            // 已应用事件缓冲溢出：UI 投影会永久缺事件，必须重同步。
            return FrameEffect::Reconnect;
        }
        FrameEffect::Continue
    }

    /// 把 inbox 中连续的事件推进游标并转入 pending；遇到缺口即停。
    ///
    /// 返回 `true` 表示 pending 溢出（已有事件被丢弃），调用方必须重连重取快照。
    fn pump(&mut self) -> bool {
        while let Some(event) = self.inbox.pop_front() {
            match self.cursor.classify(event.seq) {
                CursorDecision::Apply => {
                    let _ = self.cursor.apply(event.seq);
                    if self.pending.push(event) {
                        return true;
                    }
                }
                CursorDecision::Ignore => {}
                CursorDecision::Gap => {
                    self.inbox.push_front(event);
                    break;
                }
            }
        }
        false
    }

    fn catch_up_needed(&self) -> bool {
        self.inbox
            .front()
            .is_some_and(|event| self.cursor.classify(event.seq) == CursorDecision::Gap)
    }

    async fn catch_up(
        &mut self,
        commands: &mut mpsc::Receiver<WorkerCommand>,
        updates: &mpsc::Sender<DaemonUpdate>,
    ) -> Result<(), CatchUpError> {
        for _ in 0..CATCH_UP_MAX_PAGES {
            // 单页应用前先排空上一页：保证 pending 水位不超过一页，不靠调大上限。
            self.deliver_all(commands, updates).await?;

            let after_seq = self.cursor.last_applied();
            let request_id = self.next_request_id();
            let request = RpcRequest {
                request_id: request_id.clone(),
                command: RpcCommand::CatchUpEvents {
                    after_seq,
                    limit: Some(CATCH_UP_PAGE_LIMIT),
                },
            };
            let raw = serde_json::to_string(&request)
                .map_err(|error| CatchUpError::Reconnect(format!("追平请求序列化失败：{error}")))?;
            self.sink
                .send(Message::Text(raw.into()))
                .await
                .map_err(|error| CatchUpError::Reconnect(format!("追平请求发送失败：{error}")))?;

            let response = timeout(CATCH_UP_TIMEOUT, self.await_response(&request_id, commands))
                .await
                .map_err(|_| CatchUpError::Reconnect("等待追平响应超时".to_owned()))??;

            if !response.ok {
                return Err(CatchUpError::Reconnect(response.error.map_or_else(
                    || "守护进程拒绝追平请求".to_owned(),
                    |error| error.summary_zh,
                )));
            }

            let Some(RpcResultData::Events {
                events,
                latest_seq,
                clamped_from,
                truncated,
                ..
            }) = response.result
            else {
                return Err(CatchUpError::Reconnect("追平响应缺少事件页".to_owned()));
            };

            if clamped_from.is_some() || truncated {
                // 日志已裁剪：就地追平必然留下空洞，必须重连重取快照。
                return Err(CatchUpError::Reconnect(
                    "事件日志已裁剪，需重新取快照".to_owned(),
                ));
            }
            self.status.latest_seq = Some(latest_seq);

            let mut applied = 0usize;
            for event in events {
                match self.cursor.classify(event.seq) {
                    CursorDecision::Apply => {
                        let _ = self.cursor.apply(event.seq);
                        if self.pending.push(event) {
                            return Err(CatchUpError::Reconnect(
                                "追平期间已应用事件缓冲溢出".to_owned(),
                            ));
                        }
                        applied += 1;
                    }
                    CursorDecision::Ignore => {}
                    CursorDecision::Gap => {
                        return Err(CatchUpError::Reconnect("追平页内出现缺口".to_owned()));
                    }
                }
            }

            // 每页立即交回 UI（有界背压），再决定是否继续分页。
            self.deliver_all(commands, updates).await?;

            if self.cursor.last_applied() >= latest_seq {
                break;
            }
            if applied == 0 {
                return Err(CatchUpError::Reconnect("追平未推进游标".to_owned()));
            }
        }

        if self.pump() {
            return Err(CatchUpError::Reconnect(
                "追平后已应用事件缓冲溢出".to_owned(),
            ));
        }
        self.deliver_all(commands, updates).await?;
        if self.catch_up_needed() {
            return Err(CatchUpError::Reconnect("追平后仍有缺口".to_owned()));
        }
        Ok(())
    }

    /// 等待指定 `request_id` 的响应；期间到达的实时事件进入 inbox。
    async fn await_response(
        &mut self,
        request_id: &str,
        commands: &mut mpsc::Receiver<WorkerCommand>,
    ) -> Result<RpcResponse, CatchUpError> {
        loop {
            tokio::select! {
                biased;
                command = commands.recv() => {
                    return Err(match command {
                        Some(WorkerCommand::ReconnectNow) => {
                            CatchUpError::Reconnect("已请求重连".to_owned())
                        }
                        Some(WorkerCommand::Shutdown) | None => CatchUpError::Shutdown,
                    });
                }
                frame = self.stream.next() => match frame {
                    Some(Ok(Message::Text(raw))) => match parse_frame(raw.as_str()) {
                        ParsedFrame::Response(response) if response.request_id == request_id => {
                            return Ok(response);
                        }
                        ParsedFrame::Event(event) => {
                            if self.inbox.push(event) {
                                return Err(CatchUpError::Reconnect(
                                    "追平期间事件积压溢出".to_owned(),
                                ));
                            }
                        }
                        _ => {}
                    },
                    Some(Ok(Message::Close(_))) | None => {
                        return Err(CatchUpError::Reconnect("追平期间连接关闭".to_owned()));
                    }
                    Some(Err(error)) => {
                        return Err(CatchUpError::Reconnect(format!(
                            "追平期间读取失败：{error}"
                        )));
                    }
                    _ => {}
                },
            }
        }
    }

    /// 把游标与丢弃计数同步进状态，供 dirty 判定与投递使用。
    fn refresh_status(&mut self) {
        self.status.last_applied = Some(self.cursor.last_applied());
        self.status.dropped_events = self.pending.dropped().saturating_add(self.inbox.dropped());
    }

    fn status_dirty(&self) -> bool {
        self.last_sent.as_ref() != Some(&self.status)
    }

    /// 用已预留的通道许可投递一批（事件优先，无事件时投递状态）。
    fn deliver(&mut self, permit: mpsc::Permit<'_, DaemonUpdate>) {
        self.refresh_status();
        if self.pending.is_empty() {
            permit.send(DaemonUpdate::Status(self.status.clone()));
        } else {
            let events = self.pending.drain();
            permit.send(DaemonUpdate::Events {
                events,
                status: self.status.clone(),
            });
        }
        self.last_sent = Some(self.status.clone());
    }

    /// 在保持有界背压的前提下把 pending 与脏状态全部交给 UI。
    ///
    /// 等待的是通道许可（UI 排空即唤醒），因此 UI 线程不阻塞、后台也不丢事件；
    /// 期间仍可被 shutdown/显式重连中断。
    async fn deliver_all(
        &mut self,
        commands: &mut mpsc::Receiver<WorkerCommand>,
        updates: &mpsc::Sender<DaemonUpdate>,
    ) -> Result<(), CatchUpError> {
        loop {
            self.refresh_status();
            if self.pending.is_empty() && !self.status_dirty() {
                return Ok(());
            }
            tokio::select! {
                biased;
                command = commands.recv() => {
                    return Err(match command {
                        Some(WorkerCommand::ReconnectNow) => {
                            CatchUpError::Reconnect("已请求重连".to_owned())
                        }
                        Some(WorkerCommand::Shutdown) | None => CatchUpError::Shutdown,
                    });
                }
                permit = updates.reserve() => match permit {
                    Ok(permit) => self.deliver(permit),
                    Err(_) => return Err(CatchUpError::Shutdown),
                },
            }
        }
    }

    fn next_request_id(&mut self) -> String {
        self.request_seq = self.request_seq.saturating_add(1);
        format!("desktop-catchup-{}", self.request_seq)
    }

    async fn close(&mut self) {
        let _ = timeout(CLOSE_FLUSH_TIMEOUT, self.sink.send(Message::Close(None))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener as StdTcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio_tungstenite::accept_async;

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
}
