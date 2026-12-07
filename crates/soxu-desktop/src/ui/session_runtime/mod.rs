//! 会话运行时投影：把协议快照与增量事件转换成时间线可消费的内存模型。
//!
//! 本模块不读文件、不访问网络、不持有 GPUI 句柄。壳层只在事件到达时更新这里，
//! 渲染阶段再取 [`TimelineSnapshot`]；这样流式增量可以按 120ms 合批提交，
//! 而不是每条 delta 都重建整棵视图。
//!
//! 模块边界：`ingest` 负责快照对账与事件吸收，`build` 负责把内存模型投影成时间线快照，
//! `tests` 覆盖快照/结算/审批/检查点回归。

use std::collections::{BTreeMap, VecDeque};

use soxu_protocol::{
    ApprovalAuditRecord, ApprovalItemSnapshot, PendingUserInputAnswer, PendingUserInputRequest,
    SessionSummary, SessionTelemetryStats, TurnMessageSnapshot,
};

use crate::timeline::model::TimelineSnapshot;

mod build;
mod ingest;
#[cfg(test)]
mod tests;

use build::build_snapshot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RuntimeCheckpoint {
    checkpoint_id: String,
    turn_index: u32,
    commit_oid: String,
    changed_files: u32,
    coverage_note: String,
}

/// 单会话仅保留最近移出待办或迟到的 64 条未结算原载荷。
const MAX_AWAITING_SETTLEMENT: usize = 64;

#[derive(Debug)]
pub(crate) enum AwaitingSettlement {
    Approval(ApprovalItemSnapshot),
    Input(PendingUserInputRequest),
}

impl AwaitingSettlement {
    fn key(&self) -> (bool, &str) {
        match self {
            Self::Approval(approval) => (true, &approval.approval_id),
            Self::Input(input) => (false, &input.request_id),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct SessionTimeline {
    pub(crate) summary: Option<SessionSummary>,
    pub(crate) messages: BTreeMap<String, TurnMessageSnapshot>,
    pub(crate) approvals: BTreeMap<String, ApprovalItemSnapshot>,
    pub(crate) awaiting_settlement: VecDeque<AwaitingSettlement>,
    pub(crate) resolved_approvals: BTreeMap<String, ApprovalItemSnapshot>,
    pub(crate) approval_audits: BTreeMap<String, ApprovalAuditRecord>,
    pub(crate) inputs: BTreeMap<String, PendingUserInputRequest>,
    pub(crate) submitted_inputs: BTreeMap<String, PendingUserInputAnswer>,
    pub(crate) checkpoints: BTreeMap<String, RuntimeCheckpoint>,
    pub(crate) telemetry: SessionTelemetryStats,
    pub(crate) last_error: Option<String>,
    pub(crate) generation: u64,
}

impl SessionTimeline {
    pub(crate) fn remember(&mut self, request: AwaitingSettlement) {
        if self
            .awaiting_settlement
            .iter()
            .any(|item| item.key() == request.key())
        {
            return;
        }
        if self.awaiting_settlement.len() == MAX_AWAITING_SETTLEMENT {
            self.awaiting_settlement.pop_front();
        }
        self.awaiting_settlement.push_back(request);
    }

    pub(crate) fn take_awaiting(
        &mut self,
        is_approval: bool,
        id: &str,
    ) -> Option<AwaitingSettlement> {
        let index = self
            .awaiting_settlement
            .iter()
            .position(|item| item.key() == (is_approval, id))?;
        self.awaiting_settlement.remove(index)
    }
}

/// 全部会话的内存投影。
#[derive(Debug, Default)]
pub struct SessionRuntime {
    pub(crate) sessions: BTreeMap<String, SessionTimeline>,
    pub(crate) snapshot_floor_seq: Option<u64>,
}

impl SessionRuntime {
    /// 空运行时。
    pub fn new() -> Self {
        Self::default()
    }

    /// 构造指定会话的时间线快照。
    pub fn timeline_snapshot(&self, session_id: &str) -> TimelineSnapshot {
        let Some(session) = self.sessions.get(session_id) else {
            return TimelineSnapshot::default();
        };
        build_snapshot(session)
    }

    /// 会话遥测（无事件时为空态，不制造数值）。
    pub fn telemetry(&self, session_id: &str) -> SessionTelemetryStats {
        self.sessions
            .get(session_id)
            .map(|session| session.telemetry.clone())
            .unwrap_or_default()
    }

    /// 按 `request_id` 查找待答的结构化提问（壳层提交回答时校验）。
    pub fn pending_input(&self, request_id: &str) -> Option<&PendingUserInputRequest> {
        self.sessions.values().find_map(|session| {
            (!session.submitted_inputs.contains_key(request_id))
                .then(|| session.inputs.get(request_id))
                .flatten()
        })
    }

    /// 按 `approval_id` 查找待决审批（壳层提交前复核高风险约束）。
    pub fn pending_approval(&self, approval_id: &str) -> Option<&ApprovalItemSnapshot> {
        self.sessions
            .values()
            .find_map(|session| session.approvals.get(approval_id))
    }

    /// 会话是否存在（壳层切换时间线前不必额外猜）。
    pub fn has_session(&self, session_id: &str) -> bool {
        self.sessions.contains_key(session_id)
    }
}
