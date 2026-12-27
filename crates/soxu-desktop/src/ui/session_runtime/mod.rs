//! 会话运行时投影：把协议快照与增量事件转换成时间线可消费的内存模型。
//!
//! 本模块不读文件、不访问网络、不持有 GPUI 句柄。壳层只在事件到达时更新这里，
//! 渲染阶段再取 [`TimelineSnapshot`]；这样流式增量可以按 120ms 合批提交，
//! 而不是每条 delta 都重建整棵视图。
//!
//! 模块边界：`ingest` 负责快照对账与事件吸收，`build` 负责把内存模型投影成时间线快照，
//! `tests` 覆盖快照/结算/审批/检查点回归。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use soxu_protocol::{
    ApprovalAuditRecord, ApprovalItemSnapshot, PendingUserInputAnswer, PendingUserInputRequest,
    SessionSummary, SessionTarget, SessionTelemetryStats, TurnMessageSnapshot,
};

use crate::timeline::model::{RetentionPolicy, RetentionSummary, TimelineSnapshot, TurnSnapshot};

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
    created_at: chrono::DateTime<chrono::Utc>,
}

/// 单会话仅保留最近移出待办或迟到的 64 条未结算原载荷。
const MAX_AWAITING_SETTLEMENT: usize = 64;
const MAX_SETTLED_APPROVALS: usize = 256;
const MAX_SETTLED_INPUTS: usize = 256;
const MAX_CHECKPOINTS: usize = 512;
const MAX_FOLDED_RANGES: usize = 128;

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

    fn created_at(&self) -> chrono::DateTime<chrono::Utc> {
        match self {
            Self::Approval(approval) => approval.created_at,
            Self::Input(input) => input.created_at,
        }
    }
}

#[derive(Debug)]
pub(crate) enum AwaitingLookup {
    Found(Box<AwaitingSettlement>),
    Discarded,
    Missing,
}

#[derive(Debug)]
struct AwaitingRequest {
    request: AwaitingSettlement,
    covered: bool,
}

impl AwaitingRequest {
    fn key(&self) -> (bool, &str) {
        self.request.key()
    }
}

#[derive(Debug, Default)]
struct TurnUsage {
    messages: usize,
    bytes: usize,
}

#[derive(Debug, Default)]
pub(crate) struct SessionTimeline {
    pub(crate) summary: Option<SessionSummary>,
    pub(crate) messages: BTreeMap<String, TurnMessageSnapshot>,
    turn_usage: BTreeMap<u32, TurnUsage>,
    pruned_summary: Option<RetentionSummary>,
    folded_ranges: BTreeMap<u32, u32>,
    folded_floor: Option<u32>,
    pub(crate) approvals: BTreeMap<String, ApprovalItemSnapshot>,
    awaiting_settlement: VecDeque<AwaitingRequest>,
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
    fn remember(&mut self, request: AwaitingSettlement, covered: bool) {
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
        self.awaiting_settlement
            .push_back(AwaitingRequest { request, covered });
    }

    pub(crate) fn take_awaiting(&mut self, is_approval: bool, id: &str) -> AwaitingLookup {
        let Some(index) = self
            .awaiting_settlement
            .iter()
            .position(|item| item.key() == (is_approval, id))
        else {
            return AwaitingLookup::Missing;
        };
        let Some(item) = self.awaiting_settlement.remove(index) else {
            return AwaitingLookup::Missing;
        };
        if item.covered
            && self.pruned_summary.is_some()
            && self.turn_for_time(item.request.created_at()).is_none()
        {
            return AwaitingLookup::Discarded;
        }
        AwaitingLookup::Found(Box::new(item.request))
    }
}

/// 全部会话的内存投影。
#[derive(Debug, Default)]
pub struct SessionRuntime {
    pub(crate) sessions: BTreeMap<String, SessionTimeline>,
    pub(crate) snapshot_floor_seq: Option<u64>,
    archived_sessions: BTreeSet<String>,
    session_targets: BTreeMap<String, SessionTarget>,
    archived_chats: BTreeSet<String>,
    archived_workspaces: BTreeSet<String>,
    retention: RetentionPolicy,
}

impl SessionRuntime {
    /// 空运行时。
    pub fn new() -> Self {
        Self::default()
    }

    /// 使用指定的端侧轮数与估算字节预算。
    pub fn with_retention(policy: RetentionPolicy) -> Self {
        Self {
            retention: policy,
            ..Self::default()
        }
    }

    /// 构造指定会话的时间线快照。
    pub fn timeline_snapshot(&self, session_id: &str) -> TimelineSnapshot {
        let Some(session) = self.sessions.get(session_id) else {
            return TimelineSnapshot::default();
        };
        build_snapshot(session, self.retention)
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

impl SessionTimeline {
    fn remove_message_usage(&mut self, turn_index: u32, bytes: usize) {
        if let Some(usage) = self.turn_usage.get_mut(&turn_index) {
            usage.messages -= 1;
            usage.bytes -= bytes;
            if usage.messages == 0 {
                self.turn_usage.remove(&turn_index);
            }
        }
    }

    fn is_folded(&self, turn_index: u32) -> bool {
        self.folded_ranges
            .range(..=turn_index)
            .next_back()
            .is_some_and(|(_, end)| turn_index <= *end)
            || (self.folded_floor.is_some_and(|floor| turn_index <= floor)
                && !self.turn_usage.contains_key(&turn_index)
                && !self
                    .checkpoints
                    .values()
                    .any(|checkpoint| checkpoint.turn_index == turn_index))
    }

    fn record_folded(&mut self, turn_index: u32) {
        if self.is_folded(turn_index) {
            return;
        }
        if self.folded_floor.is_none_or(|floor| turn_index > floor) {
            let mut start = turn_index;
            let mut end = turn_index;
            if let Some((&previous, &previous_end)) =
                self.folded_ranges.range(..turn_index).next_back()
                && previous_end.checked_add(1) == Some(turn_index)
            {
                start = previous;
                self.folded_ranges.remove(&previous);
            }
            if let Some(next) = turn_index.checked_add(1)
                && let Some(next_end) = self.folded_ranges.remove(&next)
            {
                end = next_end;
            }
            self.folded_ranges.insert(start, end);
            let limit = if self.folded_floor.is_some() {
                MAX_FOLDED_RANGES - 1
            } else {
                MAX_FOLDED_RANGES
            };
            if self.folded_ranges.len() > limit {
                while self.folded_ranges.len() >= MAX_FOLDED_RANGES {
                    if let Some((_, end)) = self.folded_ranges.pop_first() {
                        self.folded_floor =
                            Some(self.folded_floor.map_or(end, |floor| floor.max(end)));
                    }
                }
            }
        }
        let summary = RetentionSummary {
            dropped_turns: 1,
            first_dropped_index: turn_index as usize,
            last_dropped_index: turn_index as usize,
        };
        if let Some(prior) = &mut self.pruned_summary {
            prior.merge(summary);
        } else {
            self.pruned_summary = Some(summary);
        }
    }

    fn latest_turn(&self) -> Option<u32> {
        self.turn_usage
            .last_key_value()
            .map(|(&index, _)| index)
            .into_iter()
            .chain(
                self.checkpoints
                    .values()
                    .map(|checkpoint| checkpoint.turn_index),
            )
            .max()
    }

    fn turn_for_time(&self, created_at: chrono::DateTime<chrono::Utc>) -> Option<u32> {
        turn_for_time(&self.messages, &self.checkpoints, created_at)
    }

    pub(super) fn request_turn(&self, created_at: chrono::DateTime<chrono::Utc>) -> u32 {
        turn_for_messages(&self.messages, created_at)
            .unwrap_or_else(|| self.latest_turn().unwrap_or(0))
    }

    fn estimated_message_bytes(&self) -> usize {
        self.turn_usage
            .values()
            .map(|usage| usage.bytes + size_of::<TurnSnapshot>())
            .sum()
    }

    fn pending_turns(&self) -> BTreeSet<u32> {
        self.approvals
            .values()
            .map(|approval| approval.created_at)
            .chain(
                self.inputs
                    .iter()
                    .filter(|(id, _)| !self.submitted_inputs.contains_key(*id))
                    .map(|(_, input)| input.created_at),
            )
            .map(|created_at| self.request_turn(created_at))
            .collect()
    }

    fn prune_turns(&mut self, policy: RetentionPolicy, previous_latest: Option<u32>) {
        let mut costs: BTreeMap<_, _> = self
            .turn_usage
            .iter()
            .map(|(&index, usage)| (index, usage.bytes + size_of::<TurnSnapshot>()))
            .collect();
        let mut bytes = self.estimated_message_bytes();
        for checkpoint in self.checkpoints.values() {
            let cost = size_of::<RuntimeCheckpoint>()
                + checkpoint.checkpoint_id.capacity() * 2
                + checkpoint.commit_oid.capacity()
                + checkpoint.coverage_note.capacity();
            let turn_cost = costs.entry(checkpoint.turn_index).or_insert_with(|| {
                bytes += size_of::<TurnSnapshot>();
                size_of::<TurnSnapshot>()
            });
            *turn_cost += cost;
            bytes += cost;
        }
        let mut turns = costs.len();
        if turns <= policy.max_turns && bytes <= policy.max_bytes {
            return;
        }
        let Some((&latest, _)) = costs.last_key_value() else {
            return;
        };
        let pinned = self.pending_turns();
        let mut folded = BTreeSet::new();
        for (&turn_index, &cost) in costs.range(..latest) {
            if turns <= policy.max_turns && bytes <= policy.max_bytes {
                break;
            }
            if !pinned.contains(&turn_index) {
                folded.insert(turn_index);
                turns -= 1;
                bytes -= cost;
            }
        }
        if folded.is_empty() {
            return;
        }
        self.fold_turns(&folded, previous_latest);
    }

    fn fold_turns(&mut self, folded: &BTreeSet<u32>, previous_latest: Option<u32>) {
        let fallback = previous_latest
            .filter(|index| folded.contains(index))
            .or_else(|| self.latest_turn())
            .unwrap_or(0);
        let messages = &self.messages;
        let belongs_to_fold = |created_at| {
            folded.contains(&turn_for_messages(messages, created_at).unwrap_or(fallback))
        };
        let approvals: Vec<_> = self
            .resolved_approvals
            .values()
            .filter(|approval| belongs_to_fold(approval.created_at))
            .map(|approval| approval.approval_id.clone())
            .collect();
        for id in approvals {
            self.resolved_approvals.remove(&id);
            self.approval_audits.remove(&id);
        }
        let inputs: Vec<_> = self
            .inputs
            .values()
            .filter(|input| {
                self.submitted_inputs.contains_key(&input.request_id)
                    && belongs_to_fold(input.created_at)
            })
            .map(|input| input.request_id.clone())
            .collect();
        for id in inputs {
            self.inputs.remove(&id);
            self.submitted_inputs.remove(&id);
        }
        self.awaiting_settlement
            .retain(|item| !belongs_to_fold(item.request.created_at()));
        for &index in folded {
            self.record_folded(index);
        }
        self.messages
            .retain(|_, message| !folded.contains(&message.turn_index));
        self.checkpoints
            .retain(|_, checkpoint| !folded.contains(&checkpoint.turn_index));
        self.turn_usage.retain(|index, _| !folded.contains(index));
    }

    fn trim_approvals(&mut self) {
        if self.approval_audits.len() > MAX_SETTLED_APPROVALS
            && let Some((id, _)) = self
                .approval_audits
                .iter()
                .min_by_key(|(id, audit)| (audit.resolved_at, *id))
        {
            let id = id.clone();
            self.approval_audits.remove(&id);
            self.resolved_approvals.remove(&id);
        }
    }

    fn trim_inputs(&mut self) {
        if self.submitted_inputs.len() > MAX_SETTLED_INPUTS
            && let Some((id, _)) = self
                .submitted_inputs
                .iter()
                .min_by_key(|(id, answer)| (answer.submitted_at, *id))
        {
            let id = id.clone();
            self.submitted_inputs.remove(&id);
            self.inputs.remove(&id);
        }
    }

    fn trim_checkpoints(&mut self, previous_latest: Option<u32>) {
        if self.checkpoints.len() <= MAX_CHECKPOINTS {
            return;
        }
        let pinned = self.pending_turns();
        let mut counts = BTreeMap::<u32, usize>::new();
        for checkpoint in self.checkpoints.values() {
            *counts.entry(checkpoint.turn_index).or_default() += 1;
        }
        let latest = counts
            .last_key_value()
            .map(|(index, _)| *index)
            .into_iter()
            .chain(self.turn_usage.last_key_value().map(|(index, _)| *index))
            .max();
        if let Some((id, checkpoint)) = self
            .checkpoints
            .iter()
            .filter(|(_, checkpoint)| {
                let index = checkpoint.turn_index;
                self.turn_usage.contains_key(&index)
                    || counts[&index] > 1
                    || (latest != Some(index) && !pinned.contains(&index))
            })
            .min_by_key(|(id, checkpoint)| (checkpoint.turn_index, *id))
        {
            let id = id.clone();
            let index = checkpoint.turn_index;
            if !self.turn_usage.contains_key(&index)
                && counts[&index] == 1
                && !pinned.contains(&index)
            {
                self.fold_turns(&BTreeSet::from([index]), previous_latest);
            } else {
                self.checkpoints.remove(&id);
            }
        }
    }
}

fn turn_for_messages(
    messages: &BTreeMap<String, TurnMessageSnapshot>,
    created_at: chrono::DateTime<chrono::Utc>,
) -> Option<u32> {
    messages
        .values()
        .filter(|message| message.created_at <= created_at)
        .map(|message| message.turn_index)
        .max()
}

fn turn_for_time(
    messages: &BTreeMap<String, TurnMessageSnapshot>,
    checkpoints: &BTreeMap<String, RuntimeCheckpoint>,
    created_at: chrono::DateTime<chrono::Utc>,
) -> Option<u32> {
    turn_for_messages(messages, created_at)
        .into_iter()
        .chain(
            checkpoints
                .values()
                .filter(|checkpoint| checkpoint.created_at <= created_at)
                .map(|checkpoint| checkpoint.turn_index),
        )
        .max()
}

fn message_bytes(message: &TurnMessageSnapshot) -> usize {
    size_of::<TurnMessageSnapshot>()
        + size_of::<String>()
        + message.message_id.capacity() * 2
        + message.session_id.capacity()
        + message.author.capacity()
        + message.text.capacity()
        + message.model_id.as_ref().map_or(0, String::capacity)
        + message.steer_badge.as_ref().map_or(0, String::capacity)
        + vec_bytes(&message.reasoning_steps, String::capacity)
        + vec_bytes(&message.chips, |chip| {
            chip.id.capacity()
                + chip.label.capacity()
                + chip.path_or_ref.as_ref().map_or(0, String::capacity)
                + chip.target_agent.as_ref().map_or(0, String::capacity)
                + chip.target_model.as_ref().map_or(0, String::capacity)
        })
        + vec_bytes(&message.tools, |tool| {
            tool.tool_call_id.capacity()
                + tool.title.capacity()
                + tool.summary.capacity()
                + tool.linked_subagent_id.as_ref().map_or(0, String::capacity)
                + vec_bytes(&tool.preview_lines, String::capacity)
        })
        + message.handoff_anchor.as_ref().map_or(0, |handoff| {
            handoff.handoff_id.capacity()
                + handoff.source_session_id.capacity()
                + handoff.source_agent.capacity()
                + handoff.source_model.capacity()
                + handoff.target_session_id.capacity()
                + handoff.target_agent.capacity()
                + handoff.target_model.capacity()
                + handoff.summary_preview.capacity()
        })
        + message.checkpoint.as_ref().map_or(0, |checkpoint| {
            checkpoint.checkpoint_id.capacity()
                + checkpoint.commit_oid.capacity()
                + checkpoint.diff_stat.capacity()
        })
}

fn vec_bytes<Item>(items: &Vec<Item>, heap_bytes: impl Fn(&Item) -> usize) -> usize {
    items.capacity() * size_of::<Item>() + items.iter().map(heap_bytes).sum::<usize>()
}

fn stream_bytes(message: &TurnMessageSnapshot) -> usize {
    message.text.capacity()
        + message.reasoning_steps.capacity() * size_of::<String>()
        + message.reasoning_steps.last().map_or(0, String::capacity)
}
