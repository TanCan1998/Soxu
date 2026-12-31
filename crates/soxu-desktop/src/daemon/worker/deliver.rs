//! 状态与请求结局的 UI 交付：best-effort 中间态、有界背压终态与批量失败收口。

use std::collections::VecDeque;

use tokio::sync::mpsc;

use super::WorkerCommand;
use crate::daemon::requests::{RequestOutcome, not_connected_outcome};
use crate::daemon::runtime::DaemonUpdate;
use crate::daemon::status::DaemonStatus;

/// 失败/结局交付的结果。
pub(crate) enum FailureDelivery {
    /// 已交付；`reconnect` 表示交付期间收到显式重连请求。
    Delivered { reconnect: bool },
    /// UI 已释放或收到 shutdown：调用方应结束后台线程。
    Stop,
}

/// 把一批请求以同一结局交付 UI。
///
/// **不静默丢弃**：等待的是通道许可（UI 排空即唤醒），不设固定超时；
/// 只有 UI 释放（接收端关闭）或应用显式 shutdown 才会终止交付——此时已无界面
/// 可通知，不存在「界面仍在运行但请求永远没有结局」的状态。
/// 交付期间新到的 `Request` 同样无法服务，并入本批次一起失败。
pub(crate) async fn deliver_failures(
    updates: &mpsc::Sender<DaemonUpdate>,
    commands: &mut mpsc::Receiver<WorkerCommand>,
    mut request_ids: Vec<String>,
    outcome: RequestOutcome,
) -> FailureDelivery {
    let mut reconnect = false;
    loop {
        if request_ids.is_empty() {
            return FailureDelivery::Delivered { reconnect };
        }
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                Some(WorkerCommand::ReconnectNow) => reconnect = true,
                Some(WorkerCommand::Shutdown) | None => return FailureDelivery::Stop,
                Some(WorkerCommand::Request { request_id, .. }) => request_ids.push(request_id),
            },
            permit = updates.reserve() => match permit {
                Ok(permit) => {
                    permit.send(DaemonUpdate::RequestsFailed {
                        request_ids: std::mem::take(&mut request_ids),
                        outcome: outcome.clone(),
                    });
                    return FailureDelivery::Delivered { reconnect };
                }
                Err(_) => return FailureDelivery::Stop,
            },
        }
    }
}

/// 把会话里已排队但尚未投递的请求结局逐个交付 UI。
pub(crate) async fn deliver_outcomes(
    updates: &mpsc::Sender<DaemonUpdate>,
    commands: &mut mpsc::Receiver<WorkerCommand>,
    outcomes: Vec<(String, RequestOutcome)>,
) -> FailureDelivery {
    let mut reconnect = false;
    let mut queue = VecDeque::from(outcomes);
    loop {
        if queue.is_empty() {
            return FailureDelivery::Delivered { reconnect };
        }
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                Some(WorkerCommand::ReconnectNow) => reconnect = true,
                Some(WorkerCommand::Shutdown) | None => return FailureDelivery::Stop,
                Some(WorkerCommand::Request { request_id, .. }) => queue.push_back((
                    request_id,
                    not_connected_outcome(),
                )),
            },
            permit = updates.reserve() => match permit {
                Ok(permit) => match queue.pop_front() {
                    Some((request_id, outcome)) => permit.send(DaemonUpdate::Response {
                        request_id,
                        outcome,
                    }),
                    None => return FailureDelivery::Delivered { reconnect },
                },
                Err(_) => return FailureDelivery::Stop,
            },
        }
    }
}

/// 非阻塞投递状态；通道满时丢弃本次（下一次状态变化会覆盖），关闭时返回 `false`。
///
/// 仅用于 `Connecting` / `Reconnecting` 这类会被后续状态覆盖的中间态。
pub(crate) fn send_status(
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

/// 断线失效状态的投递结果。
pub(crate) enum InvalidationDelivery {
    Delivered {
        reconnect: bool,
        /// 等许可期间收到的新请求，须在失效状态之后结案。
        deferred_requests: Vec<String>,
    },
    Stop,
}

/// 先可靠送出断线后的非在线状态，保证旧会话结局到达前连接已失效。
pub(crate) async fn invalidate_before_flush(
    updates: &mpsc::Sender<DaemonUpdate>,
    status: &DaemonStatus,
    last_sent: &mut Option<DaemonStatus>,
    commands: &mut mpsc::Receiver<WorkerCommand>,
) -> InvalidationDelivery {
    let mut reconnect = false;
    let mut deferred_requests = Vec::new();
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                Some(WorkerCommand::ReconnectNow) => reconnect = true,
                Some(WorkerCommand::Shutdown) | None => return InvalidationDelivery::Stop,
                Some(WorkerCommand::Request { request_id, .. }) => {
                    deferred_requests.push(request_id);
                }
            },
            permit = updates.reserve() => return match permit {
                Ok(permit) => {
                    permit.send(DaemonUpdate::Status(status.clone()));
                    *last_sent = Some(status.clone());
                    InvalidationDelivery::Delivered {
                        reconnect,
                        deferred_requests,
                    }
                }
                Err(_) => InvalidationDelivery::Stop,
            },
        }
    }
}

/// 终态投递结果。
pub(crate) enum StatusDelivery {
    Delivered,
    /// 送达前用户已请求重连：调用方应跳过停等直接重连。
    ReconnectRequested,
    /// UI 已释放或收到 shutdown。
    Closed,
}

/// 终态（`NeedsPairing` / `Offline`）投递：有界等待 UI 排空通道，可被命令中断。
///
/// 终态之后不会再有状态变化补发，因此不能用 best-effort `try_send`。
pub(crate) async fn send_status_reliable(
    updates: &mpsc::Sender<DaemonUpdate>,
    status: &DaemonStatus,
    last_sent: &mut Option<DaemonStatus>,
    commands: &mut mpsc::Receiver<WorkerCommand>,
) -> StatusDelivery {
    if last_sent.as_ref() == Some(status) {
        return StatusDelivery::Delivered;
    }
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                Some(WorkerCommand::ReconnectNow) => return StatusDelivery::ReconnectRequested,
                Some(WorkerCommand::Shutdown) | None => return StatusDelivery::Closed,
                Some(WorkerCommand::Request { request_id, .. }) => {
                    // 终态不再服务新请求：立即给出可执行失败，不挂起。
                    let _ = deliver_failures(
                        updates,
                        commands,
                        vec![request_id],
                        not_connected_outcome(),
                    )
                    .await;
                }
            },
            permit = updates.reserve() => return match permit {
                Ok(permit) => {
                    permit.send(DaemonUpdate::Status(status.clone()));
                    *last_sent = Some(status.clone());
                    StatusDelivery::Delivered
                }
                Err(_) => StatusDelivery::Closed,
            },
        }
    }
}
