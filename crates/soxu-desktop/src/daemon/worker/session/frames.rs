//! 线缆帧解析、游标推进与投递：把事件推进游标并成批交给 UI。

use crate::i18n::wave_f1_text as copy;
use soxu_protocol::{DaemonEvent, EventEnvelope, RpcResponse, RpcResultData, ServerHello};
use tokio::sync::mpsc;

use super::super::handshake::RefreshFailure;
use super::{Session, TextEffect};
use crate::daemon::cursor::CursorDecision;
use crate::daemon::requests::{RequestOutcome, transport_error, transport_outcome};
use crate::daemon::runtime::DaemonUpdate;

pub(crate) enum ParsedFrame {
    Hello(ServerHello),
    Response(RpcResponse),
    Event(EventEnvelope<DaemonEvent>),
    Unknown,
}

/// 只按字段判别线缆帧类型：服务端在同一条 WS 上混发三种 JSON 形状。
pub(crate) fn parse_frame(raw: &str) -> ParsedFrame {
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

pub(crate) fn is_covered_at(event: &EventEnvelope<DaemonEvent>, snapshot_floor_seq: u64) -> bool {
    event.seq <= snapshot_floor_seq && is_snapshot_covered_event(&event.payload)
}

pub(crate) fn is_snapshot_covered_event(event: &DaemonEvent) -> bool {
    match event {
        DaemonEvent::SnapshotSynced(_)
        | DaemonEvent::ProjectUpdated(_)
        | DaemonEvent::WorkspaceUpdated(_)
        | DaemonEvent::QuickChatUpdated(_)
        | DaemonEvent::SessionUpdated(_)
        | DaemonEvent::SubagentUpdated(_)
        | DaemonEvent::PreferencesChanged(_)
        | DaemonEvent::PairingDeviceUpdated(_) => true,
        DaemonEvent::CatchUpCompleted { .. }
        | DaemonEvent::SessionTelemetryUpdated { .. }
        | DaemonEvent::TurnMessageUpserted(_)
        | DaemonEvent::TurnStreamDelta { .. }
        | DaemonEvent::QueueUpdated { .. }
        | DaemonEvent::DraftSaved(_)
        | DaemonEvent::CapabilitiesLostControls { .. }
        | DaemonEvent::ApprovalRequested(_)
        | DaemonEvent::ApprovalResolved { .. }
        | DaemonEvent::UserInputRequested(_)
        | DaemonEvent::UserInputSubmitted(_)
        | DaemonEvent::ErrorRaised { .. }
        | DaemonEvent::CheckpointRecorded(_)
        | DaemonEvent::GitOperationProgressed { .. }
        | DaemonEvent::ScriptLifecycleChanged(_)
        | DaemonEvent::ScheduleActivity(_)
        | DaemonEvent::PtyActivity(_) => false,
    }
}

pub(crate) fn snapshot_refresh_failure(failure: RefreshFailure) -> RequestOutcome {
    match failure.source {
        Some(source) => transport_outcome(
            source,
            crate::i18n::LocalizedSource::from_localized(copy::daemon::SNAPSHOT_KEEP_CONNECTION),
        ),
        None => RequestOutcome::Transport(Box::new(transport_error(
            failure.message,
            copy::daemon::SNAPSHOT_KEEP_CONNECTION,
        ))),
    }
}

pub(crate) fn is_snapshot_outcome(outcome: &RequestOutcome) -> bool {
    matches!(outcome, RequestOutcome::Ok(result) if matches!(result.as_ref(), RpcResultData::StateSnapshot(_)))
}

pub(crate) fn discard_unordered_snapshot(outcome: RequestOutcome) -> RequestOutcome {
    if is_snapshot_outcome(&outcome) {
        transport_outcome(
            crate::i18n::LocalizedSource::from_localized(
                copy::daemon::SNAPSHOT_DROPPED_WHILE_RESYNC,
            ),
            crate::i18n::LocalizedSource::from_localized(copy::daemon::SNAPSHOT_RETRY_LATER),
        )
    } else {
        outcome
    }
}

impl Session {
    pub(crate) fn on_text(&mut self, raw: &str) -> TextEffect {
        match parse_frame(raw) {
            ParsedFrame::Event(event) => {
                if self.inbox.push(event) {
                    // 未应用队列溢出：宁可重连重取快照，也不静默丢事件。
                    return TextEffect::Reconnect;
                }
                if self.pump() {
                    // 已应用事件缓冲溢出：UI 投影会永久缺事件，必须重同步。
                    return TextEffect::Reconnect;
                }
                TextEffect::Continue
            }
            ParsedFrame::Response(response) => TextEffect::Response(Box::new(response)),
            // 握手前不应再出现 Hello；未知帧一律忽略（不打断连接）。
            ParsedFrame::Hello(_) | ParsedFrame::Unknown => TextEffect::Continue,
        }
    }

    /// 把 inbox 中连续的事件推进游标并转入 pending；遇到缺口即停。
    ///
    /// 返回 `true` 表示 pending 溢出（已有事件被丢弃），调用方必须重连重取快照。
    pub(crate) fn pump(&mut self) -> bool {
        while let Some(event) = self.inbox.pop_front() {
            match self.cursor.classify(event.seq) {
                CursorDecision::Apply => {
                    if self.apply_contiguous_event(event) {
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

    /// 实时和追平事件使用同一门控。可由快照覆盖的帧仍须推进主游标。
    pub(crate) fn apply_contiguous_event(&mut self, event: EventEnvelope<DaemonEvent>) -> bool {
        let _ = self.cursor.apply(event.seq);
        !is_covered_at(&event, self.snapshot_floor_seq) && self.pending.push(event)
    }

    pub(crate) fn catch_up_needed(&self) -> bool {
        self.inbox
            .front()
            .is_some_and(|event| self.cursor.classify(event.seq) == CursorDecision::Gap)
    }

    /// 把游标与丢弃计数同步进状态，供 dirty 判定与投递使用。
    pub(crate) fn refresh_status(&mut self) {
        self.status.last_applied = Some(self.cursor.last_applied());
        self.status.dropped_events = self.pending.dropped().saturating_add(self.inbox.dropped());
    }

    pub(crate) fn status_dirty(&self) -> bool {
        self.last_sent.as_ref() != Some(&self.status)
    }

    /// 普通结局仍优先投递。无游标刷新须先让 UI 消费已推进游标的事件。
    pub(crate) fn deliver(&mut self, permit: mpsc::Permit<'_, DaemonUpdate>) {
        self.refresh_status();
        if let Some((request_id, hello)) = self.refresh_ready.take() {
            let outcome = self.reconcile_snapshot(hello);
            permit.send(DaemonUpdate::Response {
                request_id,
                outcome,
            });
            return;
        }
        let snapshot_waits_for_events = !self.pending.is_empty()
            && self
                .outcomes
                .front()
                .is_some_and(|(_, outcome)| is_snapshot_outcome(outcome));
        if !snapshot_waits_for_events && let Some((request_id, outcome)) = self.outcomes.pop_front()
        {
            permit.send(DaemonUpdate::Response {
                request_id,
                outcome,
            });
            return;
        }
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
}
