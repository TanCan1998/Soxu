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
//!
//! 模块边界：`handshake` 负责握手预算与建连，`deliver` 负责向 UI 交付状态与结局，
//! `session` 承载在线会话（`run` 事件循环、`frames` 帧解析与投递），`tests` 覆盖回归。

use std::time::{Duration, Instant};

use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::sleep;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use soxu_protocol::RpcCommand;

use super::autostart::Autostart;
use super::endpoint::DaemonEndpoint;
use super::requests::{disconnected_outcome, disconnected_outcome_source, not_connected_outcome};
use super::retry::{RetryLadder, RetryPolicy};
use super::runtime::DaemonUpdate;
use super::status::{ConnectionState, DaemonStatus};
use crate::i18n::SharedLocale;
use crate::i18n::wave_f1_text as copy;

mod deliver;
mod handshake;
mod session;
#[cfg(test)]
mod tests;

use deliver::{
    FailureDelivery, StatusDelivery, deliver_failures, deliver_outcomes, send_status,
    send_status_reliable,
};
use handshake::{ConnectFailure, open_session};
use session::{DisconnectReason, SessionOutcome};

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
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WorkerCommand {
    /// 立即重连（清空退避阶梯）。
    ReconnectNow,
    /// 退出后台线程。
    Shutdown,
    /// UI 提交的一次 RPC 请求（`request_id` 已由 UI 侧生成）。
    Request {
        request_id: String,
        operation: WorkerRequest,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WorkerRequest {
    Rpc(Box<RpcCommand>),
    ResyncSnapshot,
}

/// 后台线程配置。
pub(crate) struct WorkerConfig {
    pub endpoint: DaemonEndpoint,
    pub retry: RetryPolicy,
    pub client_version: String,
    /// 握手绝对截止时间（测试可注入短预算，不污染公开 API）。
    pub handshake_timeout: Duration,
    /// 单个 UI 请求的绝对等待上限（测试可注入短预算）。
    pub request_timeout: Duration,
    pub autostart: bool,
    /// 与 UI 共享的当前界面语言（worker 生成错误时实时读取）。
    pub locale: std::sync::Arc<SharedLocale>,
}

/// 后台线程入口（阻塞直到收到 shutdown 或 UI 通道关闭）。
pub(crate) fn run(
    config: WorkerConfig,
    mut commands: mpsc::Receiver<WorkerCommand>,
    updates: mpsc::Sender<DaemonUpdate>,
) {
    let _locale_guard = crate::i18n::bind_worker_locale(config.locale.clone());
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = updates.try_send(DaemonUpdate::Status(DaemonStatus {
                last_error: Some(copy::daemon::runtime_build_failed(error)),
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
    let mut autostart = Autostart::new(config.autostart, &config.endpoint);

    loop {
        status.state = ConnectionState::Connecting;
        // 保留离线原因至下一次真实结局，避免状态栏闪烁。
        // 重连清缓存：能力位必须由本次握手重新声明，不得沿用上一条连接的结论。
        status.capabilities = None;
        if !send_status(updates, &status, &mut last_sent) {
            return;
        }

        match open_session(&config, &mut status, updates, &mut last_sent, commands).await {
            Ok((mut session, connected_at)) => {
                autostart.reset();
                let outcome = session.run(commands, updates).await;
                ladder.note_connection_closed(connected_at.elapsed());
                status = session.take_status();
                // 会话结束：先交付已排队但未投递的结局，再把剩余在途请求收口为断线失败。
                let reason = match &outcome {
                    SessionOutcome::Shutdown => {
                        DisconnectReason::ui_const(copy::daemon::REASON_APP_SHUTDOWN)
                    }
                    SessionOutcome::Reconnect => {
                        DisconnectReason::ui_const(copy::daemon::REASON_USER_RECONNECT)
                    }
                    SessionOutcome::Disconnect(reason) => reason.clone(),
                };
                let disconnected = match reason.source.clone() {
                    Some(source) => disconnected_outcome_source(source),
                    None => disconnected_outcome(&reason.text),
                };
                let flushed = session.take_outcomes();
                let mut reconnect_requested = false;
                if !flushed.is_empty() {
                    match deliver_outcomes(updates, commands, flushed).await {
                        FailureDelivery::Delivered { reconnect } => {
                            reconnect_requested |= reconnect;
                        }
                        FailureDelivery::Stop => return,
                    }
                }
                let pending = session.take_inflight();
                match deliver_failures(updates, commands, pending, disconnected).await {
                    FailureDelivery::Delivered { reconnect } => {
                        reconnect_requested |= reconnect;
                    }
                    FailureDelivery::Stop => return,
                }
                if reconnect_requested {
                    ladder.reset();
                    autostart.reset();
                    status.last_error = None;
                    status.last_error_source = None;
                    continue;
                }
                match outcome {
                    SessionOutcome::Shutdown => {
                        let _ = send_status(updates, &status, &mut last_sent);
                        return;
                    }
                    SessionOutcome::Reconnect => {
                        ladder.reset();
                        autostart.reset();
                        status.last_error = None;
                        status.last_error_source = None;
                    }
                    SessionOutcome::Disconnect(reason) => {
                        status.last_error = Some(reason.text);
                    }
                }
            }
            Err(ConnectFailure::Closed) => return,
            Err(ConnectFailure::ReconnectRequested) => {
                // 用户在握手期间显式要求重连：丢弃本次尝试，重置阶梯重来。
                ladder.reset();
                autostart.reset();
                continue;
            }
            Err(ConnectFailure::Pairing(message)) => {
                // 鉴权失败不进入重试阶梯：等待显式重连或应用重启。
                status.state = ConnectionState::NeedsPairing;
                status.last_error = Some(message);
                status.last_error_source = None;
                // 终态必须可见：有界等待 UI 排空，且可被 shutdown/显式重连中断。
                match send_status_reliable(updates, &status, &mut last_sent, commands).await {
                    StatusDelivery::Closed => return,
                    StatusDelivery::ReconnectRequested => {
                        ladder.reset();
                        autostart.reset();
                        continue;
                    }
                    StatusDelivery::Delivered => {}
                }
                if !park(commands, updates).await {
                    return;
                }
                ladder.reset();
                autostart.reset();
                continue;
            }
            Err(ConnectFailure::Rejected(message)) => {
                // 协议版本不匹配等确定性拒绝：重试只会形成风暴，同样停等显式唤醒。
                status.state = ConnectionState::Offline;
                status.last_error = Some(message);
                status.last_error_source = None;
                match send_status_reliable(updates, &status, &mut last_sent, commands).await {
                    StatusDelivery::Closed => return,
                    StatusDelivery::ReconnectRequested => {
                        ladder.reset();
                        autostart.reset();
                        continue;
                    }
                    StatusDelivery::Delivered => {}
                }
                if !park(commands, updates).await {
                    return;
                }
                ladder.reset();
                autostart.reset();
                continue;
            }
            Err(ConnectFailure::Refused(message)) => {
                autostart.on_refused(&config.endpoint);
                status.last_error_source = autostart.notice();
                status.last_error = Some(
                    status
                        .last_error_source
                        .as_ref()
                        .map_or(message, |source| source.render()),
                );
            }
            Err(ConnectFailure::Transient(message)) => {
                status.last_error_source = None;
                status.last_error = Some(message);
            }
        }

        let delay = autostart
            .retry_delay()
            .unwrap_or_else(|| ladder.next_delay());
        status.state = ConnectionState::Reconnecting {
            attempt: ladder.attempt().saturating_add(autostart.short_attempts()),
            next_in: delay,
        };
        if !send_status(updates, &status, &mut last_sent) {
            return;
        }
        // 退避等待期间到达的请求无法被服务：逐个立即失败，不排队等到下一轮。
        let deadline = Instant::now() + delay;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::select! {
                command = commands.recv() => match command {
                    Some(WorkerCommand::Shutdown) | None => return,
                    Some(WorkerCommand::ReconnectNow) => {
                        ladder.reset();
                        autostart.reset();
                        break;
                    }
                    Some(WorkerCommand::Request { request_id, .. }) => {
                        let _ = deliver_failures(
                            updates,
                            commands,
                            vec![request_id],
                            not_connected_outcome(),
                        )
                        .await;
                    }
                },
                () = sleep(remaining) => break,
            }
        }
    }
}

/// 停等显式唤醒：返回 `true` 表示收到重连请求，`false` 表示应退出。
async fn park(
    commands: &mut mpsc::Receiver<WorkerCommand>,
    updates: &mpsc::Sender<DaemonUpdate>,
) -> bool {
    loop {
        match commands.recv().await {
            Some(WorkerCommand::ReconnectNow) => return true,
            Some(WorkerCommand::Shutdown) | None => return false,
            Some(WorkerCommand::Request { request_id, .. }) => {
                let _ =
                    deliver_failures(updates, commands, vec![request_id], not_connected_outcome())
                        .await;
            }
        }
    }
}
