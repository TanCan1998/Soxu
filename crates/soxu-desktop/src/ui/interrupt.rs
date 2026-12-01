//! 运行中 `Interrupt` 的客户端两阶段协调器。
//!
//! 原生驱动在回合运行中只接受 `Queue` / `Steer`，并明确拒绝 `Interrupt`。
//! 桌面端因此先发 `StopTurn`，等停止请求确认且收到 `SessionUpdated(Idle)`
//! 后再发送原始内容。本模块只保存待发送参数与阶段，不持有 GPUI 句柄，
//! 也不产生任何输入输出；停止确认与空闲事件可以任意顺序到达。

use std::collections::BTreeMap;

use soxu_protocol::{ComposerChip, HandoffScopeOptions, HandoffSelection};

/// 停止请求确认后等待空闲事件的上限。
///
/// 超时后撤销自动重发并保留草稿，避免驱动异常时一直显示“等待中”。
pub const INTERRUPT_IDLE_TIMEOUT_MS: u64 = 30_000;

/// 两阶段打断失败后自动重发所需的完整请求快照。
#[derive(Clone, Debug, PartialEq)]
pub struct InterruptRequest {
    pub session_id: String,
    pub text: String,
    pub chips: Vec<ComposerChip>,
    pub handoff: Option<HandoffSelection>,
    pub handoff_scope: Option<HandoffScopeOptions>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    AwaitingStopAck { idle_seen: bool },
    AwaitingIdle,
}

#[derive(Clone, Debug)]
struct Entry {
    request: InterruptRequest,
    stage: Stage,
    deadline_ms: u64,
}

/// 桌面端全部会话的待打断请求。
#[derive(Debug, Default)]
pub struct InterruptCoordinator {
    entries: BTreeMap<String, Entry>,
}

impl InterruptCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    /// 开始一次打断；同一会话已有请求时不覆盖原内容。
    pub fn begin(&mut self, request: InterruptRequest, deadline_ms: u64) -> bool {
        if self.entries.contains_key(&request.session_id) {
            return false;
        }
        self.entries.insert(
            request.session_id.clone(),
            Entry {
                request,
                stage: Stage::AwaitingStopAck { idle_seen: false },
                deadline_ms,
            },
        );
        true
    }

    /// `StopTurn` 成功。若空闲事件先到，则立即返回待发送请求。
    pub fn stop_succeeded(&mut self, session_id: &str) -> Option<InterruptRequest> {
        let entry = self.entries.get_mut(session_id)?;
        match entry.stage {
            Stage::AwaitingStopAck { idle_seen } => {
                if idle_seen {
                    let request = entry.request.clone();
                    self.entries.remove(session_id);
                    Some(request)
                } else {
                    entry.stage = Stage::AwaitingIdle;
                    None
                }
            }
            Stage::AwaitingIdle => None,
        }
    }

    /// 收到空闲事件。若停止确认先到，则立即返回待发送请求。
    pub fn observe_idle(&mut self, session_id: &str) -> Option<InterruptRequest> {
        let entry = self.entries.get_mut(session_id)?;
        match entry.stage {
            Stage::AwaitingStopAck { .. } => {
                entry.stage = Stage::AwaitingStopAck { idle_seen: true };
                None
            }
            Stage::AwaitingIdle => {
                let request = entry.request.clone();
                self.entries.remove(session_id);
                Some(request)
            }
        }
    }

    /// 停止请求失败，撤销自动重发。
    pub fn stop_failed(&mut self, session_id: &str) -> Option<InterruptRequest> {
        self.entries.remove(session_id).map(|entry| entry.request)
    }

    /// 到达截止时间仍未收到空闲事件时撤销自动重发。
    pub fn expire(&mut self, now_ms: u64) -> Vec<InterruptRequest> {
        let expired = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.deadline_ms <= now_ms)
            .map(|(session_id, _)| session_id.clone())
            .collect::<Vec<_>>();
        expired
            .into_iter()
            .filter_map(|session_id| self.entries.remove(&session_id).map(|entry| entry.request))
            .collect()
    }

    /// 连接中断时撤销全部自动重发。
    pub fn drain(&mut self) -> Vec<InterruptRequest> {
        std::mem::take(&mut self.entries)
            .into_values()
            .map(|entry| entry.request)
            .collect()
    }

    pub fn is_pending(&self, session_id: &str) -> bool {
        self.entries.contains_key(session_id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(session_id: &str, text: &str) -> InterruptRequest {
        InterruptRequest {
            session_id: session_id.to_owned(),
            text: text.to_owned(),
            chips: Vec::new(),
            handoff: None,
            handoff_scope: None,
        }
    }

    #[test]
    fn stop_ack_then_idle_sends_exactly_once() {
        let mut coordinator = InterruptCoordinator::new();
        assert!(coordinator.begin(request("s1", "新指令"), 30_000));
        assert_eq!(coordinator.stop_succeeded("s1"), None);
        assert_eq!(
            coordinator.observe_idle("s1"),
            Some(request("s1", "新指令"))
        );
        assert_eq!(coordinator.observe_idle("s1"), None);
        assert!(coordinator.is_empty());
    }

    #[test]
    fn idle_before_stop_ack_is_buffered_without_early_submit() {
        let mut coordinator = InterruptCoordinator::new();
        assert!(coordinator.begin(request("s1", "新指令"), 30_000));
        assert_eq!(coordinator.observe_idle("s1"), None);
        assert_eq!(
            coordinator.stop_succeeded("s1"),
            Some(request("s1", "新指令"))
        );
        assert_eq!(coordinator.stop_succeeded("s1"), None);
        assert!(coordinator.is_empty());
    }

    #[test]
    fn duplicate_begin_keeps_the_first_snapshot() {
        let mut coordinator = InterruptCoordinator::new();
        assert!(coordinator.begin(request("s1", "第一段"), 30_000));
        assert!(!coordinator.begin(request("s1", "误触第二段"), 40_000));
        assert_eq!(coordinator.len(), 1);
        assert_eq!(coordinator.stop_succeeded("s1"), None);
        assert_eq!(
            coordinator.observe_idle("s1"),
            Some(request("s1", "第一段"))
        );
    }

    #[test]
    fn failure_timeout_and_disconnect_cancel_automatic_resubmit() {
        let mut failed = InterruptCoordinator::new();
        assert!(failed.begin(request("s1", "失败"), 30_000));
        assert_eq!(failed.stop_failed("s1"), Some(request("s1", "失败")));
        assert_eq!(failed.observe_idle("s1"), None);

        let mut timed_out = InterruptCoordinator::new();
        assert!(timed_out.begin(request("s2", "超时"), 30_000));
        assert!(timed_out.expire(29_999).is_empty());
        assert_eq!(timed_out.expire(30_000), vec![request("s2", "超时")]);
        assert!(timed_out.expire(30_001).is_empty());

        let mut disconnected = InterruptCoordinator::new();
        assert!(disconnected.begin(request("s3", "断线"), 30_000));
        assert_eq!(disconnected.drain(), vec![request("s3", "断线")]);
        assert!(disconnected.is_empty());
    }
}
