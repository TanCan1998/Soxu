//! 在线会话状态机：游标、在途请求、结局队列与快照对账。

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::i18n::wave_f1_text as copy;
use futures_util::SinkExt;
use futures_util::stream::{SplitSink, SplitStream};
use soxu_protocol::{RpcRequest, RpcResponse, ServerHello};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

use super::handshake::{RefreshHandshake, read_refresh_snapshot};
use super::{CLOSE_FLUSH_TIMEOUT, Socket};
use crate::daemon::cursor::{EventBuffer, EventCursor};
use crate::daemon::endpoint::DaemonEndpoint;
use crate::daemon::projection::SnapshotCounts;
use crate::daemon::requests::{
    REQUEST_SEND_TIMEOUT, RequestOutcome, request_serialize_failed_outcome,
    snapshot_refresh_outcome, timeout_outcome,
};
use crate::daemon::runtime::UiRequest;
use crate::daemon::status::DaemonStatus;
use frames::{discard_unordered_snapshot, is_covered_at};

/// 会话断开原因：保留显式 UI 结构化来源，外部/协议原始原因保持 Raw。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DisconnectReason {
    /// 当前语言渲染文本（用于诊断 `last_error` 与 Raw 回退）。
    pub(crate) text: String,
    /// UI 结构化来源；外部原始原因为 `None`。
    pub(crate) source: Option<crate::i18n::LocalizedSource>,
}

impl DisconnectReason {
    pub(crate) fn ui(source: crate::i18n::LocalizedSource) -> Self {
        Self {
            text: source.render(),
            source: Some(source),
        }
    }

    pub(crate) fn ui_const(value: crate::i18n::LocalizedStr) -> Self {
        Self::ui(crate::i18n::LocalizedSource::from_localized(value))
    }

    pub(crate) fn external(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            source: None,
        }
    }
}

pub(crate) enum SessionOutcome {
    Shutdown,
    Reconnect,
    Disconnect(DisconnectReason),
}

pub(crate) enum CatchUpError {
    Shutdown,
    Reconnect(DisconnectReason),
}

/// 单个文本帧对会话的影响。
pub(crate) enum TextEffect {
    Continue,
    Reconnect,
    /// 收到了一个 RPC 响应（可能是 UI 请求，也可能是追平请求）。
    Response(Box<RpcResponse>),
}

pub(crate) mod frames;
mod run;

pub(crate) struct Session {
    pub(crate) sink: SplitSink<Socket, Message>,
    pub(crate) stream: SplitStream<Socket>,
    pub(crate) cursor: EventCursor,
    /// 快照只覆盖摘要状态；主游标仍须连续消费所有事件。
    pub(crate) snapshot_floor_seq: u64,
    /// 已收到但尚未应用的事件（缺口期间积压，有界）。
    pub(crate) inbox: EventBuffer,
    /// 已应用但尚未投递 UI 的事件（有界）。
    pub(crate) pending: EventBuffer,
    pub(crate) status: DaemonStatus,
    pub(crate) last_sent: Option<DaemonStatus>,
    pub(crate) request_seq: u64,
    /// 已发出、尚未等到响应的 UI 请求：`request_id → 绝对截止时间`。
    pub(crate) inflight: BTreeMap<String, Instant>,
    /// 待交付 UI 的请求结局（有界，与事件共用投递许可）。
    pub(crate) outcomes: VecDeque<(String, RequestOutcome)>,
    /// 单个请求的绝对等待上限（默认 [`REQUEST_TIMEOUT`]，测试可注入短预算）。
    pub(crate) request_timeout: Duration,
    pub(crate) endpoint: DaemonEndpoint,
    pub(crate) client_version: String,
    pub(crate) daemon_fingerprint: String,
    pub(crate) handshake_timeout: Duration,
    pub(crate) refresh_handshake: Option<(String, RefreshHandshake)>,
    pub(crate) refresh_ready: Option<(String, ServerHello)>,
}

impl Session {
    pub(crate) fn take_status(&mut self) -> DaemonStatus {
        std::mem::take(&mut self.status)
    }

    /// 取走所有在途请求 ID（会话结束时由上层统一失败）。
    pub(crate) fn take_inflight(&mut self) -> Vec<String> {
        let mut ids: Vec<String> = std::mem::take(&mut self.inflight).into_keys().collect();
        if let Some((id, _)) = self.refresh_handshake.take() {
            ids.push(id);
        }
        if let Some((id, _)) = self.refresh_ready.take() {
            ids.push(id);
        }
        ids
    }

    /// 取走已排队但尚未投递 UI 的请求结局。
    ///
    /// 会话结束时这些结局必须由上层继续交付，否则「响应刚到就断线」的请求会
    /// 随着 Session 一起被丢弃，UI 永远等不到结局。
    pub(crate) fn take_outcomes(&mut self) -> Vec<(String, RequestOutcome)> {
        self.outcomes
            .drain(..)
            .map(|(id, outcome)| (id, discard_unordered_snapshot(outcome)))
            .collect()
    }

    /// 把已超时的在途请求转成明确的传输失败（不无限等待）。
    pub(crate) fn expire_requests(&mut self) {
        if self.inflight.is_empty() {
            return;
        }
        let now = Instant::now();
        let expired: Vec<String> = self
            .inflight
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for request_id in expired {
            self.inflight.remove(&request_id);
            self.outcomes.push_back((request_id, timeout_outcome()));
        }
    }

    /// 发出一条 UI 请求帧，并登记截止时间。
    ///
    /// 返回 `false` 表示写入失败（连接已坏），调用方应走断线重连。
    pub(crate) async fn dispatch_request(&mut self, request: UiRequest) -> bool {
        let UiRequest {
            request_id,
            command,
        } = request;
        let frame = RpcRequest {
            request_id: request_id.clone(),
            command,
        };
        let raw = match serde_json::to_string(&frame) {
            Ok(raw) => raw,
            Err(error) => {
                // 本地序列化失败：立即给出可执行失败，不占用连接。
                self.outcomes
                    .push_back((request_id, request_serialize_failed_outcome(error)));
                return true;
            }
        };
        match timeout(
            REQUEST_SEND_TIMEOUT,
            self.sink.send(Message::Text(raw.into())),
        )
        .await
        {
            Ok(Ok(())) => {
                self.inflight
                    .insert(request_id, Instant::now() + self.request_timeout);
                true
            }
            Ok(Err(error)) => {
                self.status
                    .set_error_source(copy::daemon::request_send_failed_source(error));
                false
            }
            Err(_) => {
                self.status
                    .set_error_source(crate::i18n::LocalizedSource::from_localized(
                        copy::daemon::REQUEST_SEND_TIMEOUT,
                    ));
                false
            }
        }
    }

    pub(crate) fn start_snapshot_refresh(&mut self, request_id: String) {
        if self.refresh_handshake.is_some() || self.refresh_ready.is_some() {
            self.outcomes.push_back((
                request_id,
                snapshot_refresh_outcome(copy::daemon::SNAPSHOT_REFRESH_BUSY),
            ));
        } else {
            let handshake = read_refresh_snapshot(
                self.endpoint.clone(),
                self.client_version.clone(),
                self.handshake_timeout,
            );
            self.refresh_handshake = Some((request_id, Box::pin(handshake)));
        }
    }

    /// 取得 UI 投递许可后同步摘要覆盖水位，保留主游标及快照未承载的事件。
    pub(crate) fn reconcile_snapshot(&mut self, hello: ServerHello) -> RequestOutcome {
        if hello.daemon_fingerprint != self.daemon_fingerprint {
            return snapshot_refresh_outcome(copy::daemon::SNAPSHOT_DAEMON_MISMATCH);
        }
        let baseline = hello.snapshot_seq.unwrap_or(hello.latest_seq);
        if baseline < self.cursor.last_applied().max(self.snapshot_floor_seq) {
            return snapshot_refresh_outcome(copy::daemon::SNAPSHOT_STALE);
        }
        self.snapshot_floor_seq = baseline;
        self.pending.retain(|event| !is_covered_at(event, baseline));
        self.status.latest_seq = Some(
            self.status
                .latest_seq
                .map_or(hello.latest_seq, |old| old.max(hello.latest_seq)),
        );
        self.status.counts = SnapshotCounts::from_snapshot(&hello.snapshot);
        self.refresh_status();
        self.last_sent = Some(self.status.clone());
        RequestOutcome::SnapshotReconciled {
            snapshot: Arc::new(hello.snapshot),
            status: Box::new(self.status.clone()),
            snapshot_floor_seq: baseline,
        }
    }

    pub(crate) fn next_request_id(&mut self) -> String {
        self.request_seq = self.request_seq.saturating_add(1);
        format!("desktop-catchup-{}", self.request_seq)
    }

    pub(crate) async fn close(&mut self) {
        let _ = timeout(CLOSE_FLUSH_TIMEOUT, self.sink.send(Message::Close(None))).await;
    }
}
