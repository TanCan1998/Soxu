//! 事件游标门控与有界事件缓冲。
//!
//! 契约来源 `crates/soxu-protocol/src/rpc.rs`：
//! - `ServerHello.snapshot_seq` 是快照对应的固定头部 `H`，客户端必须只应用 `seq > H` 的帧，
//!   且不得先用 `latest_seq` 抢跑游标（旧版守护进程缺该字段时才回落 `latest_seq`）；
//! - `RpcResultData::Events.clamped_from` / `truncated` 表示日志已裁剪，必须重取快照。

use std::collections::VecDeque;

use soxu_protocol::{DaemonEvent, EventEnvelope};

/// 单连接事件缓冲上限：溢出丢最旧并累计 `dropped`，绝不无界增长。
pub const EVENT_BUFFER_CAPACITY: usize = 1024;

/// 单条事件的游标判定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorDecision {
    /// `seq == last_applied + 1`：连续，可应用。
    Apply,
    /// 已应用或已包含在快照基线内：忽略（重复帧）。
    Ignore,
    /// `seq > last_applied + 1`：出现缺口，必须追平或重取快照。
    Gap,
}

/// 事件游标：以快照头部为基线，只允许连续推进。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventCursor {
    baseline: u64,
    last_applied: u64,
}

impl EventCursor {
    /// 以快照头部 `baseline` 建立游标：基线内的事件都已在快照中。
    pub fn new(baseline: u64) -> Self {
        Self {
            baseline,
            last_applied: baseline,
        }
    }

    pub fn baseline(&self) -> u64 {
        self.baseline
    }

    pub fn last_applied(&self) -> u64 {
        self.last_applied
    }

    /// 判定一条事件，不改变游标。
    pub fn classify(&self, seq: u64) -> CursorDecision {
        if seq <= self.last_applied {
            CursorDecision::Ignore
        } else if seq == self.last_applied.saturating_add(1) {
            CursorDecision::Apply
        } else {
            CursorDecision::Gap
        }
    }

    /// 应用一条连续事件；非连续时不推进游标。
    pub fn apply(&mut self, seq: u64) -> CursorDecision {
        let decision = self.classify(seq);
        if decision == CursorDecision::Apply {
            self.last_applied = seq;
        }
        decision
    }
}

/// 有界事件缓冲：`VecDeque` + 溢出丢最旧 + 累计丢弃计数。
#[derive(Debug)]
pub struct EventBuffer {
    capacity: usize,
    events: VecDeque<EventEnvelope<DaemonEvent>>,
    dropped: u64,
}

impl EventBuffer {
    pub fn new() -> Self {
        Self::with_capacity(EVENT_BUFFER_CAPACITY)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            events: VecDeque::new(),
            dropped: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// 累计因溢出被丢弃的最旧事件数。
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// 入队；返回是否发生了溢出丢弃。
    pub fn push(&mut self, event: EventEnvelope<DaemonEvent>) -> bool {
        let mut dropped_any = false;
        while self.events.len() >= self.capacity {
            self.events.pop_front();
            self.dropped = self.dropped.saturating_add(1);
            dropped_any = true;
        }
        self.events.push_back(event);
        dropped_any
    }

    /// 放回队首（仅用于「取出后判定为缺口再放回」的单条回退）。
    pub fn push_front(&mut self, event: EventEnvelope<DaemonEvent>) {
        while self.events.len() >= self.capacity {
            self.events.pop_back();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.events.push_front(event);
    }

    pub fn pop_front(&mut self) -> Option<EventEnvelope<DaemonEvent>> {
        self.events.pop_front()
    }

    pub fn front(&self) -> Option<&EventEnvelope<DaemonEvent>> {
        self.events.front()
    }

    /// 按调用方的投影规则保留已缓冲帧，不计入溢出丢失。
    pub(crate) fn retain(&mut self, keep: impl FnMut(&EventEnvelope<DaemonEvent>) -> bool) {
        self.events.retain(keep);
    }

    /// 取走全部事件（调用方已确认通道有空位）。
    pub fn drain(&mut self) -> Vec<EventEnvelope<DaemonEvent>> {
        self.events.drain(..).collect()
    }
}

impl Default for EventBuffer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(seq: u64) -> EventEnvelope<DaemonEvent> {
        EventEnvelope::new(
            seq,
            DaemonEvent::CatchUpCompleted {
                from_seq: seq,
                to_seq: seq,
                count: 1,
            },
        )
    }

    #[test]
    fn baseline_events_are_ignored_and_next_is_applied() {
        let mut cursor = EventCursor::new(10);
        assert_eq!(cursor.classify(10), CursorDecision::Ignore);
        assert_eq!(cursor.classify(9), CursorDecision::Ignore);
        assert_eq!(cursor.classify(11), CursorDecision::Apply);
        assert_eq!(cursor.apply(11), CursorDecision::Apply);
        assert_eq!(cursor.last_applied(), 11);
        assert_eq!(
            cursor.apply(11),
            CursorDecision::Ignore,
            "重复帧不得二次应用"
        );
        assert_eq!(cursor.last_applied(), 11);
    }

    #[test]
    fn skipped_sequence_reports_gap_and_keeps_cursor() {
        let mut cursor = EventCursor::new(10);
        assert_eq!(cursor.apply(12), CursorDecision::Gap);
        assert_eq!(cursor.last_applied(), 10, "缺口不得静默跳号推进");
        assert_eq!(cursor.apply(11), CursorDecision::Apply);
        assert_eq!(cursor.apply(12), CursorDecision::Apply);
    }

    #[test]
    fn buffer_caps_at_1024_and_drops_oldest() {
        let mut buffer = EventBuffer::new();
        assert_eq!(buffer.capacity(), EVENT_BUFFER_CAPACITY);
        for seq in 1..=(EVENT_BUFFER_CAPACITY as u64 + 1) {
            buffer.push(envelope(seq));
        }
        assert_eq!(buffer.len(), EVENT_BUFFER_CAPACITY);
        assert_eq!(buffer.dropped(), 1);
        assert_eq!(buffer.front().map(|env| env.seq), Some(2));

        let drained = buffer.drain();
        assert_eq!(drained.len(), EVENT_BUFFER_CAPACITY);
        assert_eq!(drained.first().map(|env| env.seq), Some(2));
        assert_eq!(drained.last().map(|env| env.seq), Some(1025));
        assert!(buffer.is_empty());
    }

    #[test]
    fn push_front_requeues_without_losing_the_front_event() {
        let mut buffer = EventBuffer::with_capacity(2);
        buffer.push(envelope(1));
        buffer.push(envelope(2));
        let head = buffer.pop_front().expect("队首存在");
        assert_eq!(head.seq, 1);
        buffer.push_front(head);
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.front().map(|env| env.seq), Some(1));
        assert_eq!(buffer.dropped(), 0);
    }
}
