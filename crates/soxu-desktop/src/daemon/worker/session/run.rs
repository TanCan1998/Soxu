//! 会话事件循环：帧/命令/定时器三路选择，缺口追平与有界背压投递。

use crate::i18n::wave_f1_text as copy;
use futures_util::{SinkExt, StreamExt};
use soxu_protocol::{RpcCommand, RpcRequest, RpcResponse, RpcResultData};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

use super::frames::{
    ParsedFrame, discard_unordered_snapshot, parse_frame, snapshot_refresh_failure,
};
use super::{CatchUpError, DisconnectReason, Session, SessionOutcome, TextEffect};
use crate::daemon::cursor::CursorDecision;
use crate::daemon::requests::{RequestOutcome, busy_outcome};
use crate::daemon::runtime::{DaemonUpdate, UiRequest};
use crate::daemon::worker::{
    CATCH_UP_MAX_PAGES, CATCH_UP_PAGE_LIMIT, CATCH_UP_TIMEOUT, WorkerCommand, WorkerRequest,
};

impl Session {
    pub(crate) async fn run(
        &mut self,
        commands: &mut mpsc::Receiver<WorkerCommand>,
        updates: &mpsc::Sender<DaemonUpdate>,
    ) -> SessionOutcome {
        loop {
            self.expire_requests();
            self.refresh_status();
            let refresh_ready = self.refresh_ready.is_some();
            let deliverable =
                !self.pending.is_empty() || !self.outcomes.is_empty() || self.status_dirty();
            // 连接安静时也必须有定时器唤醒：否则在途请求的截止时间永远不会被检查。
            let next_deadline = self.inflight.values().copied().min();
            let request_timer = next_deadline
                .map(|deadline| tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)));
            tokio::select! {
                biased;
                // 定时器分支只负责唤醒：真正的过期判定在循环开头的 expire_requests。
                () = async { match request_timer {
                    Some(timer) => timer.await,
                    // 没有任何在途请求时永不就绪（`biased` 下不阻住其他分支）。
                    None => std::future::pending::<()>().await,
                } } => {}
                command = commands.recv() => match command {
                    Some(WorkerCommand::ReconnectNow) => {
                        self.close().await;
                        return SessionOutcome::Reconnect;
                    }
                    Some(WorkerCommand::Shutdown) | None => {
                        self.close().await;
                        return SessionOutcome::Shutdown;
                    }
                    Some(WorkerCommand::Request { request_id, operation: WorkerRequest::ResyncSnapshot }) => {
                        self.start_snapshot_refresh(request_id);
                    }
                    Some(WorkerCommand::Request { request_id, operation: WorkerRequest::Rpc(command) }) => {
                        if !self.dispatch_request(UiRequest { request_id, command: *command }).await {
                            self.close().await;
                            return SessionOutcome::Disconnect(DisconnectReason::ui_const(
                                copy::daemon::WRITE_FAILED_RECONNECTED,
                            ));
                        }
                    }
                },
                // 守护进程不再来帧时，UI 排空通道也必须能唤醒投递。
                permit = updates.reserve(), if deliverable && !refresh_ready => match permit {
                    Ok(permit) => self.deliver(permit),
                    Err(_) => return SessionOutcome::Shutdown,
                },
                result = async {
                    match &mut self.refresh_handshake {
                        Some((_, handshake)) => handshake.await,
                        None => std::future::pending().await,
                    }
                } => {
                    if let Some((request_id, _)) = self.refresh_handshake.take() {
                        match result {
                            Ok(hello) => self.refresh_ready = Some((request_id, hello)),
                            Err(reason) => self.outcomes.push_back((request_id, snapshot_refresh_failure(reason))),
                        }
                    }
                },
                frame = self.stream.next() => match frame {
                    Some(Ok(Message::Text(raw))) => {
                        match self.on_text(raw.as_str()) {
                            TextEffect::Continue => {}
                            TextEffect::Reconnect => {
                                self.close().await;
                                return SessionOutcome::Disconnect(DisconnectReason::ui_const(
                                    copy::daemon::BUFFER_OVERFLOW_RESYNC,
                                ));
                            }
                            TextEffect::Response(response) => {
                                let response = *response;
                                // 只交付 UI 自己发出的请求；追平内部响应由 await_response 消费。
                                let request_id = response.request_id.clone();
                                if self.inflight.remove(&request_id).is_some() {
                                    self.outcomes.push_back((
                                        request_id,
                                        RequestOutcome::from_response(response),
                                    ));
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        return SessionOutcome::Disconnect(DisconnectReason::ui_const(
                            copy::daemon::DAEMON_CLOSED,
                        ));
                    }
                    Some(Err(error)) => {
                        return SessionOutcome::Disconnect(DisconnectReason::ui(
                            copy::daemon::read_failed_source(error.to_string()),
                        ));
                    }
                    _ => {}
                },
                // 主连接若已可读，先处理 Close 或新事件，再决定副快照是否仍可应用。
                permit = updates.reserve(), if refresh_ready => match permit {
                    Ok(permit) => self.deliver(permit),
                    Err(_) => return SessionOutcome::Shutdown,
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

    pub(crate) async fn catch_up(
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
            let raw = serde_json::to_string(&request).map_err(|error| {
                CatchUpError::Reconnect(DisconnectReason::ui(
                    copy::daemon::catch_up_serialize_failed_source(error.to_string()),
                ))
            })?;
            self.sink
                .send(Message::Text(raw.into()))
                .await
                .map_err(|error| {
                    CatchUpError::Reconnect(DisconnectReason::ui(
                        copy::daemon::catch_up_send_failed_source(error.to_string()),
                    ))
                })?;

            let response = timeout(CATCH_UP_TIMEOUT, self.await_response(&request_id, commands))
                .await
                .map_err(|_| {
                    CatchUpError::Reconnect(DisconnectReason::ui_const(
                        copy::daemon::CATCH_UP_TIMEOUT,
                    ))
                })??;

            if !response.ok {
                return Err(CatchUpError::Reconnect(response.error.map_or_else(
                    || DisconnectReason::ui_const(copy::daemon::CATCH_UP_REJECTED),
                    |error| DisconnectReason::external(error.summary_zh),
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
                return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                    copy::daemon::CATCH_UP_NO_PAGE,
                )));
            };

            if clamped_from.is_some() || truncated {
                // 日志已裁剪：就地追平必然留下空洞，必须重连重取快照。
                return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                    copy::daemon::CATCH_UP_LOG_TRIMMED,
                )));
            }
            self.status.latest_seq = Some(latest_seq);

            let mut applied = 0usize;
            for event in events {
                match self.cursor.classify(event.seq) {
                    CursorDecision::Apply => {
                        if self.apply_contiguous_event(event) {
                            return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                                copy::daemon::CATCH_UP_APPLIED_OVERFLOW,
                            )));
                        }
                        applied += 1;
                    }
                    CursorDecision::Ignore => {}
                    CursorDecision::Gap => {
                        return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                            copy::daemon::CATCH_UP_PAGE_GAP,
                        )));
                    }
                }
            }

            // 每页立即交回 UI（有界背压），再决定是否继续分页。
            self.deliver_all(commands, updates).await?;

            if self.cursor.last_applied() >= latest_seq {
                break;
            }
            if applied == 0 {
                return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                    copy::daemon::CATCH_UP_NO_PROGRESS,
                )));
            }
        }

        if self.pump() {
            return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                copy::daemon::CATCH_UP_TRAILING_OVERFLOW,
            )));
        }
        self.deliver_all(commands, updates).await?;
        if self.catch_up_needed() {
            return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                copy::daemon::CATCH_UP_TRAILING_GAP,
            )));
        }
        Ok(())
    }

    /// 等待指定 `request_id` 的响应；期间到达的实时事件进入 inbox。
    pub(crate) async fn await_response(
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
                            CatchUpError::Reconnect(DisconnectReason::ui_const(
                                copy::daemon::RECONNECT_REQUESTED,
                            ))
                        }
                        Some(WorkerCommand::Shutdown) | None => CatchUpError::Shutdown,
                        Some(WorkerCommand::Request { request_id, .. }) => {
                            // 追平期间不插入写帧（会与分页响应交错），也不为此重连：
                            // 以明确的「不可服务」错误结案，下一次交互可正常重试。
                            self.outcomes.push_back((
                                request_id,
                                busy_outcome(),
                            ));
                            continue;
                        }
                    });
                }
                frame = self.stream.next() => match frame {
                    Some(Ok(Message::Text(raw))) => match parse_frame(raw.as_str()) {
                        ParsedFrame::Response(response) if response.request_id == request_id => {
                            return Ok(response);
                        }
                        ParsedFrame::Response(response) => {
                            // 追平期间到达的 UI 请求响应也必须交付，不能当未知帧丢掉。
                            let id = response.request_id.clone();
                            if self.inflight.remove(&id).is_some() {
                                // 缺口尚未补齐，无游标快照不能越过 inbox 中的实时事件。
                                let outcome = discard_unordered_snapshot(RequestOutcome::from_response(response));
                                self.outcomes.push_back((id, outcome));
                            }
                        }
                        ParsedFrame::Event(event) => {
                            if self.inbox.push(event) {
                                return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                                    copy::daemon::CATCH_UP_INBOX_OVERFLOW,
                                )));
                            }
                        }
                        _ => {}
                    },
                    Some(Ok(Message::Close(_))) | None => {
                        return Err(CatchUpError::Reconnect(DisconnectReason::ui_const(
                            copy::daemon::CATCH_UP_CLOSED,
                        )));
                    }
                    Some(Err(error)) => {
                        return Err(CatchUpError::Reconnect(DisconnectReason::ui(
                            copy::daemon::catch_up_read_failed_source(error.to_string()),
                        )));
                    }
                    _ => {}
                },
            }
        }
    }

    /// 在保持有界背压的前提下把 pending 与脏状态全部交给 UI。
    ///
    /// 等待的是通道许可（UI 排空即唤醒），因此 UI 线程不阻塞、后台也不丢事件；
    /// 期间仍可被 shutdown/显式重连中断。
    pub(crate) async fn deliver_all(
        &mut self,
        commands: &mut mpsc::Receiver<WorkerCommand>,
        updates: &mpsc::Sender<DaemonUpdate>,
    ) -> Result<(), CatchUpError> {
        loop {
            self.refresh_status();
            if self.refresh_ready.is_none()
                && self.pending.is_empty()
                && self.outcomes.is_empty()
                && !self.status_dirty()
            {
                return Ok(());
            }
            tokio::select! {
                biased;
                command = commands.recv() => {
                    return Err(match command {
                        Some(WorkerCommand::ReconnectNow) => {
                            CatchUpError::Reconnect(DisconnectReason::ui_const(
                                copy::daemon::RECONNECT_REQUESTED,
                            ))
                        }
                        Some(WorkerCommand::Shutdown) | None => CatchUpError::Shutdown,
                        Some(WorkerCommand::Request { request_id, .. }) => {
                            // 同上：追平期间不插入写帧，也不为单个 UI 请求重启连接。
                            self.outcomes.push_back((
                                request_id,
                                busy_outcome(),
                            ));
                            continue;
                        }
                    });
                }
                permit = updates.reserve() => match permit {
                    Ok(permit) => self.deliver(permit),
                    Err(_) => return Err(CatchUpError::Shutdown),
                },
            }
        }
    }
}
