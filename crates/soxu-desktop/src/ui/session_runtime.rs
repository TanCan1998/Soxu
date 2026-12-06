//! 会话运行时投影：把协议快照与增量事件转换成时间线可消费的内存模型。
//!
//! 本模块不读文件、不访问网络、不持有 GPUI 句柄。壳层只在事件到达时更新这里，
//! 渲染阶段再取 [`TimelineSnapshot`]；这样流式增量可以按 120ms 合批提交，
//! 而不是每条 delta 都重建整棵视图。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use soxu_protocol::{
    ApprovalAuditRecord, ApprovalItemSnapshot, CheckpointRecordSummary, DaemonEvent,
    PendingUserInputAnswer, PendingUserInputRequest, SessionSummary, SessionTelemetryStats,
    StateSnapshot, ToolCallStatus, TurnMessageRole, TurnMessageSnapshot,
};

use crate::timeline::gate::{ApprovalRisk, AskCard, AskOption, AskQuestion, PermissionGate};
use crate::timeline::model::{
    ApprovalTarget, AskTarget, AskTargetOption, AskTargetQuestion, RowId, RowTone, TimelineRow,
    TimelineRowTarget, TimelineSnapshot, ToolTarget, TurnId, TurnSnapshot,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct RuntimeCheckpoint {
    checkpoint_id: String,
    turn_index: u32,
    commit_oid: String,
    changed_files: u32,
    coverage_note: String,
}

/// 单会话仅保留最近移出待办或迟到的 64 条未结算原载荷。
const MAX_AWAITING_SETTLEMENT: usize = 64;

#[derive(Debug)]
enum AwaitingSettlement {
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
struct SessionTimeline {
    summary: Option<SessionSummary>,
    messages: BTreeMap<String, TurnMessageSnapshot>,
    approvals: BTreeMap<String, ApprovalItemSnapshot>,
    awaiting_settlement: VecDeque<AwaitingSettlement>,
    resolved_approvals: BTreeMap<String, ApprovalItemSnapshot>,
    approval_audits: BTreeMap<String, ApprovalAuditRecord>,
    inputs: BTreeMap<String, PendingUserInputRequest>,
    submitted_inputs: BTreeMap<String, PendingUserInputAnswer>,
    checkpoints: BTreeMap<String, RuntimeCheckpoint>,
    telemetry: SessionTelemetryStats,
    last_error: Option<String>,
    generation: u64,
}

impl SessionTimeline {
    fn remember(&mut self, request: AwaitingSettlement) {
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

    fn take_awaiting(&mut self, is_approval: bool, id: &str) -> Option<AwaitingSettlement> {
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
    sessions: BTreeMap<String, SessionTimeline>,
    snapshot_floor_seq: Option<u64>,
}

impl SessionRuntime {
    /// 空运行时。
    pub fn new() -> Self {
        Self::default()
    }

    /// 全量快照替换：清空不再存在的会话，并按会话替换审批/提问。
    ///
    /// 快照当前不携带对话消息与检查点；它们只能由增量补齐，因此这里保留既有
    /// 消息投影，不伪造空表，也不把快照当作消息表的权威来源。
    pub fn apply_snapshot(&mut self, snapshot: &StateSnapshot) {
        self.snapshot_floor_seq = None;
        self.replace_snapshot(snapshot, false);
    }

    /// 普通在线刷新只对账待处理项，已结算内容仍由实时事件提供。
    pub fn reconcile_snapshot(&mut self, snapshot: &StateSnapshot, snapshot_floor_seq: u64) {
        self.snapshot_floor_seq = Some(snapshot_floor_seq);
        self.replace_snapshot(snapshot, true);
    }

    /// 水位以内的旧请求仅用于重建历史，不能改变待办及其计数。
    pub fn is_covered_request(&self, seq: u64, event: &DaemonEvent) -> bool {
        self.snapshot_floor_seq.is_some_and(|floor| seq <= floor)
            && matches!(
                event,
                DaemonEvent::ApprovalRequested(_) | DaemonEvent::UserInputRequested(_)
            )
    }

    pub fn apply_sequenced_event(&mut self, seq: u64, event: &DaemonEvent) -> bool {
        if self.is_covered_request(seq, event) {
            match event {
                DaemonEvent::ApprovalRequested(approval) => {
                    if let Some(entry) = self.sessions.get_mut(&approval.session_id)
                        && !entry.approvals.contains_key(&approval.approval_id)
                        && !entry.approval_audits.contains_key(&approval.approval_id)
                    {
                        entry.remember(AwaitingSettlement::Approval(approval.clone()));
                    }
                    return false;
                }
                DaemonEvent::UserInputRequested(input) => {
                    if let Some(entry) = self.sessions.get_mut(&input.session_id)
                        && !entry.inputs.contains_key(&input.request_id)
                        && !entry.submitted_inputs.contains_key(&input.request_id)
                    {
                        entry.remember(AwaitingSettlement::Input(input.clone()));
                    }
                    return false;
                }
                _ => {}
            }
        }
        self.apply_event(event)
    }

    fn replace_snapshot(&mut self, snapshot: &StateSnapshot, keep_history: bool) {
        let live: BTreeSet<&str> = snapshot
            .sessions
            .iter()
            .filter(|session| !session.archived)
            .map(|session| session.session_id.as_str())
            .collect();
        self.sessions
            .retain(|session_id, _| live.contains(session_id.as_str()));

        let pending_approvals: BTreeSet<_> = snapshot
            .pending_approvals
            .iter()
            .map(|approval| (approval.session_id.as_str(), approval.approval_id.as_str()))
            .collect();
        let pending_inputs: BTreeSet<_> = snapshot
            .pending_inputs
            .iter()
            .map(|input| (input.session_id.as_str(), input.request_id.as_str()))
            .collect();
        for summary in snapshot.sessions.iter().filter(|session| !session.archived) {
            let entry = self.sessions.entry(summary.session_id.clone()).or_default();
            if entry.summary.as_ref() != Some(summary) {
                entry.generation = entry.generation.saturating_add(1);
                entry.summary = Some(summary.clone());
            }
            if keep_history {
                // 数据库先移除待办，结算事件可能在快照水位之后才发布。
                let session_id = summary.session_id.as_str();
                let approvals =
                    std::mem::take(&mut entry.approvals)
                        .into_values()
                        .filter(|approval| {
                            !pending_approvals
                                .contains(&(session_id, approval.approval_id.as_str()))
                        });
                let mut removed = approvals
                    .map(AwaitingSettlement::Approval)
                    .collect::<Vec<_>>();
                for (id, input) in std::mem::take(&mut entry.inputs) {
                    if entry.submitted_inputs.contains_key(&id) {
                        entry.inputs.insert(id, input);
                    } else if !pending_inputs.contains(&(session_id, id.as_str())) {
                        removed.push(AwaitingSettlement::Input(input));
                    }
                }
                // 同一快照移除多条待办时，先缓存较早发出的请求。
                removed.sort_by_key(|item| match item {
                    AwaitingSettlement::Approval(approval) => approval.created_at,
                    AwaitingSettlement::Input(input) => input.created_at,
                });
                for item in removed {
                    entry.remember(item);
                }
            } else {
                entry.awaiting_settlement.clear();
                entry.approvals.clear();
                entry.resolved_approvals.clear();
                entry.approval_audits.clear();
                entry.inputs.clear();
                entry.submitted_inputs.clear();
            }
        }
        for approval in &snapshot.pending_approvals {
            if keep_history && !live.contains(approval.session_id.as_str()) {
                continue;
            }
            let entry = self
                .sessions
                .entry(approval.session_id.clone())
                .or_default();
            entry.take_awaiting(true, &approval.approval_id);
            if !entry.approval_audits.contains_key(&approval.approval_id) {
                entry
                    .approvals
                    .insert(approval.approval_id.clone(), approval.clone());
            }
        }
        for input in &snapshot.pending_inputs {
            if keep_history && !live.contains(input.session_id.as_str()) {
                continue;
            }
            let entry = self.sessions.entry(input.session_id.clone()).or_default();
            entry.take_awaiting(false, &input.request_id);
            if !entry.submitted_inputs.contains_key(&input.request_id) {
                entry.inputs.insert(input.request_id.clone(), input.clone());
            }
        }
    }

    /// 应用一条已通过游标门控的事件。
    ///
    /// 返回 `true` 表示时间线模型发生变化（调用方应标记合批脏）。
    pub fn apply_event(&mut self, event: &DaemonEvent) -> bool {
        match event {
            DaemonEvent::SnapshotSynced(snapshot) => {
                // 同一连接的广播对账保留已结算历史和仍等待结算的原始载荷。
                self.replace_snapshot(snapshot, true);
                true
            }
            DaemonEvent::SessionUpdated(summary) => {
                let entry = self.sessions.entry(summary.session_id.clone()).or_default();
                if entry.summary.as_ref() == Some(summary) {
                    return false;
                }
                entry.summary = Some(summary.clone());
                entry.generation = entry.generation.saturating_add(1);
                if summary.archived {
                    entry.approvals.clear();
                    entry.resolved_approvals.clear();
                    entry.approval_audits.clear();
                    entry.inputs.clear();
                    entry.submitted_inputs.clear();
                }
                true
            }
            DaemonEvent::TurnMessageUpserted(message) => {
                let entry = self.sessions.entry(message.session_id.clone()).or_default();
                if entry.messages.get(&message.message_id) == Some(message) {
                    return false;
                }
                entry
                    .messages
                    .insert(message.message_id.clone(), message.clone());
                if message.role == TurnMessageRole::User {
                    entry.last_error = None;
                }
                for checkpoint in entry
                    .messages
                    .values()
                    .filter_map(|message| message.checkpoint.as_ref())
                {
                    entry.checkpoints.insert(
                        checkpoint.checkpoint_id.clone(),
                        RuntimeCheckpoint {
                            checkpoint_id: checkpoint.checkpoint_id.clone(),
                            turn_index: checkpoint.turn_index,
                            commit_oid: checkpoint.commit_oid.clone(),
                            changed_files: checkpoint.changed_files,
                            coverage_note: checkpoint.diff_stat.clone(),
                        },
                    );
                }
                true
            }
            DaemonEvent::TurnStreamDelta {
                session_id,
                message_id,
                text_delta,
                reasoning_delta,
            } => {
                if text_delta.is_empty()
                    && reasoning_delta
                        .as_ref()
                        .is_none_or(|delta| delta.is_empty())
                {
                    return false;
                }
                let entry = self.sessions.entry(session_id.clone()).or_default();
                let Some(message) = entry.messages.get_mut(message_id) else {
                    return false;
                };
                message.text.push_str(text_delta);
                if let Some(delta) = reasoning_delta {
                    if let Some(step) = message.reasoning_steps.last_mut() {
                        step.push_str(delta);
                    } else {
                        message.reasoning_steps.push(delta.clone());
                    }
                }
                true
            }
            DaemonEvent::ApprovalRequested(approval) => {
                let entry = self
                    .sessions
                    .entry(approval.session_id.clone())
                    .or_default();
                let unchanged = entry.approvals.get(&approval.approval_id) == Some(approval)
                    && !entry.resolved_approvals.contains_key(&approval.approval_id)
                    && !entry.approval_audits.contains_key(&approval.approval_id);
                if unchanged {
                    return false;
                }
                entry.take_awaiting(true, &approval.approval_id);
                entry.resolved_approvals.remove(&approval.approval_id);
                entry.approval_audits.remove(&approval.approval_id);
                entry
                    .approvals
                    .insert(approval.approval_id.clone(), approval.clone());
                true
            }
            DaemonEvent::ApprovalResolved {
                approval_id,
                session_id,
                audit,
            } => {
                let Some(entry) = self.sessions.get_mut(session_id) else {
                    return false;
                };
                let mut changed = false;
                let covered = match entry.take_awaiting(true, approval_id) {
                    Some(AwaitingSettlement::Approval(approval)) => Some(approval),
                    _ => None,
                };
                if let Some(mut approval) = entry.approvals.remove(approval_id).or(covered) {
                    approval.audit = Some(audit.clone());
                    entry
                        .resolved_approvals
                        .insert(approval_id.clone(), approval);
                    changed = true;
                } else if let Some(approval) = entry.resolved_approvals.get_mut(approval_id)
                    && approval.audit.as_ref() != Some(audit)
                {
                    approval.audit = Some(audit.clone());
                    changed = true;
                }
                if entry.approval_audits.get(approval_id) != Some(audit) {
                    entry
                        .approval_audits
                        .insert(approval_id.clone(), audit.clone());
                    changed = true;
                }
                changed
            }
            DaemonEvent::UserInputRequested(input) => {
                let entry = self.sessions.entry(input.session_id.clone()).or_default();
                if entry.inputs.get(&input.request_id) == Some(input)
                    && !entry.submitted_inputs.contains_key(&input.request_id)
                {
                    return false;
                }
                entry.take_awaiting(false, &input.request_id);
                entry.submitted_inputs.remove(&input.request_id);
                entry.inputs.insert(input.request_id.clone(), input.clone());
                true
            }
            DaemonEvent::UserInputSubmitted(answer) => {
                for entry in self.sessions.values_mut() {
                    if let Some(AwaitingSettlement::Input(input)) =
                        entry.take_awaiting(false, &answer.request_id)
                    {
                        entry
                            .inputs
                            .entry(answer.request_id.clone())
                            .or_insert(input);
                    }
                    if entry.inputs.contains_key(&answer.request_id) {
                        if entry.submitted_inputs.get(&answer.request_id) == Some(answer) {
                            return false;
                        }
                        entry
                            .submitted_inputs
                            .insert(answer.request_id.clone(), answer.clone());
                        return true;
                    }
                    if entry.submitted_inputs.get(&answer.request_id) == Some(answer) {
                        return false;
                    }
                }
                false
            }
            DaemonEvent::SessionTelemetryUpdated { session_id, stats } => {
                let entry = self.sessions.entry(session_id.clone()).or_default();
                if entry.telemetry == *stats {
                    return false;
                }
                entry.telemetry = stats.clone();
                true
            }
            DaemonEvent::CheckpointRecorded(checkpoint) => {
                let runtime = runtime_checkpoint(checkpoint);
                let entry = self
                    .sessions
                    .entry(checkpoint.session_id.clone())
                    .or_default();
                if entry.checkpoints.get(&runtime.checkpoint_id) == Some(&runtime) {
                    return false;
                }
                entry
                    .checkpoints
                    .insert(runtime.checkpoint_id.clone(), runtime);
                true
            }
            DaemonEvent::ErrorRaised { session_id, error } => {
                let Some(session_id) = session_id else {
                    return false;
                };
                let entry = self.sessions.entry(session_id.clone()).or_default();
                if entry.last_error.as_deref() == Some(error.summary_zh.as_str()) {
                    return false;
                }
                entry.last_error = Some(error.summary_zh.clone());
                true
            }
            _ => false,
        }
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

fn runtime_checkpoint(checkpoint: &CheckpointRecordSummary) -> RuntimeCheckpoint {
    RuntimeCheckpoint {
        checkpoint_id: checkpoint.checkpoint_id.0.clone(),
        turn_index: checkpoint.turn_index,
        commit_oid: checkpoint.commit_oid.clone(),
        changed_files: checkpoint.changed_files,
        coverage_note: format!("{:?}", checkpoint.coverage),
    }
}

fn build_snapshot(session: &SessionTimeline) -> TimelineSnapshot {
    let mut messages: Vec<&TurnMessageSnapshot> = session.messages.values().collect();
    messages.sort_by(|left, right| {
        left.turn_index
            .cmp(&right.turn_index)
            .then_with(|| left.created_at.cmp(&right.created_at))
            .then_with(|| left.message_id.cmp(&right.message_id))
    });

    let mut grouped: BTreeMap<u32, Vec<TimelineRow>> = BTreeMap::new();
    let mut targets = BTreeMap::new();
    let mut previews = BTreeMap::new();
    let mut rendered_checkpoints = BTreeSet::new();
    let mut needs_input_turns = BTreeSet::new();

    for message in &messages {
        previews.entry(message.turn_index).or_insert_with(|| {
            if message.role == TurnMessageRole::User {
                preview_text(&message.text)
            } else {
                format!("第 {} 轮", message.turn_index + 1)
            }
        });
        let row = match message.role {
            TurnMessageRole::User => TimelineRow::new(
                stable_row_id("user", &message.message_id),
                crate::timeline::model::TimelineRowKind::UserMessage,
                message.text.clone(),
                line_count(&message.text),
            ),
            TurnMessageRole::Assistant | TurnMessageRole::System => TimelineRow::new(
                stable_row_id("assistant", &message.message_id),
                crate::timeline::model::TimelineRowKind::AssistantMessage,
                if message.role == TurnMessageRole::System {
                    "系统".to_owned()
                } else if message.author.trim().is_empty() {
                    "Agent".to_owned()
                } else {
                    message.author.clone()
                },
                line_count(&message.text).max(1),
            )
            .with_subtitle(message.text.clone()),
        };
        grouped.entry(message.turn_index).or_default().push(row);

        for tool in &message.tools {
            let failed = matches!(tool.status, ToolCallStatus::Failed);
            let row_id = stable_row_id("tool", &tool.tool_call_id);
            let tone = match tool.status {
                ToolCallStatus::Failed => RowTone::Danger,
                ToolCallStatus::Running | ToolCallStatus::PendingApproval => RowTone::Running,
                ToolCallStatus::Succeeded | ToolCallStatus::Cancelled => RowTone::Neutral,
            };
            grouped.entry(message.turn_index).or_default().push(
                TimelineRow::new(
                    row_id,
                    crate::timeline::model::TimelineRowKind::ToolCard,
                    tool.title.clone(),
                    tool.preview_lines.len(),
                )
                .with_subtitle(tool.summary.clone())
                .expanded(failed)
                .with_tone(tone),
            );
            targets.insert(
                row_id,
                TimelineRowTarget::Tool(ToolTarget {
                    kind: crate::timeline::model::ToolKind::from_category(tool.category),
                    summary: tool.summary.clone(),
                    preview_lines: tool.preview_lines.clone(),
                    hidden_lines_count: tool.hidden_lines_count,
                    status: tool.status,
                    exit_code: tool.exit_code,
                    duration_ms: tool.duration_ms,
                    mcp_route: tool.mcp_route,
                    linked_subagent_id: tool.linked_subagent_id.clone(),
                    ..ToolTarget::default()
                }),
            );
        }

        if let Some(checkpoint) = &message.checkpoint {
            rendered_checkpoints.insert(checkpoint.checkpoint_id.clone());
            let row_id = stable_row_id("checkpoint", &checkpoint.checkpoint_id);
            let summary = crate::timeline::checkpoint::CheckpointSummary::new(
                checkpoint.turn_index + 1,
                checkpoint.commit_oid.clone(),
                checkpoint.changed_files,
                parse_diff_stat(&checkpoint.diff_stat).0,
                parse_diff_stat(&checkpoint.diff_stat).1,
            );
            grouped
                .entry(message.turn_index)
                .or_default()
                .push(summary.row(row_id));
            targets.insert(
                row_id,
                TimelineRowTarget::Checkpoint {
                    checkpoint_id: checkpoint.checkpoint_id.clone(),
                },
            );
        }
    }

    let latest_turn = messages
        .iter()
        .map(|message| message.turn_index)
        .max()
        .unwrap_or(0);
    let mut approvals: Vec<&ApprovalItemSnapshot> = session
        .approvals
        .values()
        .chain(session.resolved_approvals.values())
        .collect();
    approvals.sort_by(|left, right| {
        left.created_at
            .cmp(&right.created_at)
            .then_with(|| left.approval_id.cmp(&right.approval_id))
    });
    for approval in approvals {
        let turn_index = turn_for(&messages, latest_turn, |message| {
            message.created_at <= approval.created_at
        });
        let risk = if approval.high_risk || !approval.allow_session_permitted {
            ApprovalRisk::DestructiveRedline
        } else {
            ApprovalRisk::Routine
        };
        let gate = PermissionGate::new(
            approval.approval_id.clone(),
            risk,
            approval.tool_kind.clone(),
            approval.branch_label.clone(),
            approval.command_or_target.clone(),
            approval.risk_note.clone(),
        );
        let row_id = stable_row_id("approval", &approval.approval_id);
        let resolved = approval.audit.is_some()
            || session
                .resolved_approvals
                .contains_key(&approval.approval_id);
        let mut row = gate.row(row_id);
        if resolved {
            row.expanded = false;
            row.tone = if risk.is_redline() {
                RowTone::Danger
            } else {
                RowTone::Neutral
            };
        }
        let audit = approval.audit.as_ref().map(audit_text).or_else(|| {
            session
                .approval_audits
                .get(&approval.approval_id)
                .map(audit_text)
        });
        grouped.entry(turn_index).or_default().push(row);
        targets.insert(
            row_id,
            TimelineRowTarget::Approval(ApprovalTarget {
                approval_id: approval.approval_id.clone(),
                tool_label: approval.tool_kind.clone(),
                branch: approval.branch_label.clone(),
                command: approval.command_or_target.clone(),
                warning: approval.risk_note.clone(),
                source: approval.agent_id.clone(),
                created_at: approval.created_at.to_string(),
                high_risk: risk.is_redline(),
                allow_session_permitted: approval.allow_session_permitted && !risk.is_redline(),
                audit,
            }),
        );
        if !resolved {
            needs_input_turns.insert(turn_index);
        }
    }

    let mut inputs: Vec<&PendingUserInputRequest> = session
        .inputs
        .values()
        .filter(|input| !session.submitted_inputs.contains_key(&input.request_id))
        .collect();
    inputs.sort_by(|left, right| {
        left.created_at
            .cmp(&right.created_at)
            .then_with(|| left.request_id.cmp(&right.request_id))
    });
    for input in inputs {
        let turn_index = turn_for(&messages, latest_turn, |message| {
            message.created_at <= input.created_at
        });
        let card = ask_card(input);
        let row_id = stable_row_id("ask", &input.request_id);
        grouped
            .entry(turn_index)
            .or_default()
            .push(card.row(row_id));
        targets.insert(row_id, TimelineRowTarget::Ask(ask_target(input, None)));
        needs_input_turns.insert(turn_index);
    }

    let mut submitted: Vec<&PendingUserInputAnswer> = session.submitted_inputs.values().collect();
    submitted.sort_by(|left, right| {
        left.submitted_at
            .cmp(&right.submitted_at)
            .then_with(|| left.request_id.cmp(&right.request_id))
    });
    for answer in submitted {
        let Some(input) = session.inputs.get(&answer.request_id) else {
            continue;
        };
        let turn_index = turn_for(&messages, latest_turn, |message| {
            message.created_at <= input.created_at
        });
        let row_id = stable_row_id("ask", &input.request_id);
        let audit = format!("已提交 · {}", answer.submitted_at);
        grouped.entry(turn_index).or_default().push(
            TimelineRow::new(
                row_id,
                crate::timeline::model::TimelineRowKind::AskQuestion,
                format!("已回答 · {}", input.title),
                0,
            )
            .with_subtitle(audit),
        );
        targets.insert(
            row_id,
            TimelineRowTarget::Ask(ask_target(input, Some(answer.submitted_at.to_string()))),
        );
    }

    for checkpoint in session.checkpoints.values() {
        if !rendered_checkpoints.insert(checkpoint.checkpoint_id.clone()) {
            continue;
        }
        let summary = crate::timeline::checkpoint::CheckpointSummary::new(
            checkpoint.turn_index + 1,
            checkpoint.commit_oid.clone(),
            checkpoint.changed_files,
            0,
            0,
        );
        let row_id = stable_row_id("checkpoint-event", &checkpoint.checkpoint_id);
        grouped
            .entry(checkpoint.turn_index)
            .or_default()
            .push(summary.row(row_id));
        targets.insert(
            row_id,
            TimelineRowTarget::Checkpoint {
                checkpoint_id: checkpoint.checkpoint_id.clone(),
            },
        );
    }

    let mut rows = Vec::new();
    let mut turns = Vec::new();
    for (turn_index, mut turn_rows) in grouped {
        if turn_rows.is_empty() {
            continue;
        }
        let first_row = rows.len();
        let preview = previews
            .remove(&turn_index)
            .unwrap_or_else(|| format!("第 {} 轮", turn_index + 1));
        let checkpoint_ordinal = session
            .checkpoints
            .values()
            .find(|checkpoint| checkpoint.turn_index == turn_index)
            .map(|checkpoint| checkpoint.turn_index + 1);
        turns.push(
            TurnSnapshot::new(
                TurnId::from(turn_index) + 1,
                turn_index as usize,
                preview,
                first_row,
            )
            .with_needs_input(needs_input_turns.contains(&turn_index))
            .with_checkpoint(checkpoint_ordinal),
        );
        rows.append(&mut turn_rows);
    }

    let live_steps = session.last_error.clone().or_else(|| {
        session
            .messages
            .values()
            .max_by_key(|message| (message.turn_index, message.created_at))
            .and_then(|message| message.reasoning_steps.last())
            .cloned()
    });
    TimelineSnapshot::new_with_targets(turns, rows, live_steps, targets)
        .with_reset_generation(session.generation)
}

fn ask_card(input: &PendingUserInputRequest) -> AskCard {
    AskCard::new(
        input
            .questions
            .iter()
            .map(|question| {
                let options = question
                    .options
                    .iter()
                    .map(|option| AskOption::new(option.label.clone(), option.recommended))
                    .collect::<Vec<_>>();
                if question.multi_select {
                    AskQuestion::multiple(input.title.clone(), question.prompt.clone(), options)
                } else {
                    AskQuestion::single(input.title.clone(), question.prompt.clone(), options)
                }
            })
            .collect(),
    )
}

fn turn_for(
    messages: &[&TurnMessageSnapshot],
    fallback: u32,
    at_or_before: impl Fn(&TurnMessageSnapshot) -> bool,
) -> u32 {
    messages
        .iter()
        .filter(|message| at_or_before(message))
        .map(|message| message.turn_index)
        .max()
        .unwrap_or(fallback)
}

fn ask_target(input: &PendingUserInputRequest, submitted_at: Option<String>) -> AskTarget {
    AskTarget {
        request_id: input.request_id.clone(),
        title: input.title.clone(),
        questions: input
            .questions
            .iter()
            .map(|question| AskTargetQuestion {
                question_id: question.question_id.clone(),
                prompt: question.prompt.clone(),
                multi_select: question.multi_select,
                options: question
                    .options
                    .iter()
                    .map(|option| AskTargetOption {
                        option_id: option.option_id.clone(),
                        label: option.label.clone(),
                        recommended: option.recommended,
                    })
                    .collect(),
            })
            .collect(),
        created_at: input.created_at.to_string(),
        submitted_at,
    }
}

fn audit_text(audit: &ApprovalAuditRecord) -> String {
    let action = match audit.resolution {
        soxu_protocol::ApprovalResolutionKind::ApproveOnce => "已允许一次",
        soxu_protocol::ApprovalResolutionKind::AllowSession => "已允许本会话",
        soxu_protocol::ApprovalResolutionKind::RejectWithGuidance => "已拒绝并提交指引",
    };
    format!("{action} · {} · {}", audit.resolved_by, audit.resolved_at)
}

fn preview_text(text: &str) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = compact.chars();
    let preview = chars.by_ref().take(48).collect::<String>();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

fn line_count(text: &str) -> usize {
    text.lines().count().max(1).saturating_sub(1)
}

fn parse_diff_stat(stat: &str) -> (u32, u32) {
    let mut numbers = stat.split_whitespace().filter_map(|part| {
        part.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u32>()
            .ok()
    });
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0))
}

fn stable_row_id(prefix: &str, key: &str) -> RowId {
    if key.is_empty() {
        return stable_id(prefix).max(1);
    }
    stable_id(&format!("{prefix}:{key}")).max(1)
}

fn stable_id(value: &str) -> RowId {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash & 0x7fff_ffff_ffff_ffff
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use soxu_protocol::{
        ActionableError, ApprovalAuditRecord, CheckpointId, ErrorCode, PermissionLevel,
        SessionTarget, ToolCallCategory, ToolCardSnapshot, TurnLifecycleState, WorkspaceBucket,
    };

    fn session(id: &str) -> SessionSummary {
        SessionSummary {
            session_id: id.to_owned(),
            target: SessionTarget::QuickChat {
                chat_id: "q1".to_owned(),
            },
            title: "测试会话".to_owned(),
            agent_id: "codex".to_owned(),
            model_id: "gpt".to_owned(),
            thinking: None,
            permission: PermissionLevel::Ask,
            lifecycle: TurnLifecycleState::Running,
            bucket: WorkspaceBucket::Running,
            archived: false,
            native_session_id: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn message(id: &str, turn: u32, role: TurnMessageRole, text: &str) -> TurnMessageSnapshot {
        TurnMessageSnapshot {
            message_id: id.to_owned(),
            session_id: "s1".to_owned(),
            turn_index: turn,
            role,
            author: "codex".to_owned(),
            model_id: None,
            thinking: None,
            text: text.to_owned(),
            chips: Vec::new(),
            steer_badge: None,
            reasoning_duration_sec: None,
            reasoning_steps: Vec::new(),
            tools: Vec::new(),
            handoff_anchor: None,
            checkpoint: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn snapshot_and_messages_build_turns_without_duplicates() {
        let mut runtime = SessionRuntime::new();
        runtime.apply_snapshot(&StateSnapshot {
            sessions: vec![session("s1")],
            ..StateSnapshot::default()
        });
        assert!(
            runtime.apply_event(&DaemonEvent::TurnMessageUpserted(message(
                "u1",
                0,
                TurnMessageRole::User,
                "请检查",
            )))
        );
        assert!(!runtime.apply_event(&DaemonEvent::TurnStreamDelta {
            session_id: "s1".to_owned(),
            message_id: "missing".to_owned(),
            text_delta: "x".to_owned(),
            reasoning_delta: None,
        }));
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(message(
            "a1",
            0,
            TurnMessageRole::Assistant,
            "完成",
        )));
        let snapshot = runtime.timeline_snapshot("s1");
        assert_eq!(snapshot.turns().len(), 1);
        assert_eq!(snapshot.rows().len(), 2);
        assert!(snapshot.rows()[0].title.contains("请检查"));
    }

    #[test]
    fn stationary_refresh_does_not_copy_pending_payloads_into_settlement_cache() {
        let now = Utc::now();
        let approval = ApprovalItemSnapshot {
            approval_id: "approval".into(),
            session_id: "s1".into(),
            target: SessionTarget::QuickChat {
                chat_id: "s1".into(),
            },
            branch_label: "main".into(),
            agent_id: "pi".into(),
            tool_kind: "shell".into(),
            command_or_target: "git status".into(),
            risk_note: String::new(),
            high_risk: false,
            allow_session_permitted: true,
            diff_preview: Vec::new(),
            audit: None,
            created_at: now,
        };
        let input = PendingUserInputRequest {
            request_id: "question".into(),
            session_id: "s1".into(),
            title: "原题".into(),
            questions: Vec::new(),
            created_at: now,
        };
        let pending = StateSnapshot {
            sessions: vec![session("s1")],
            pending_approvals: vec![approval],
            pending_inputs: vec![input],
            ..StateSnapshot::default()
        };
        let mut runtime = SessionRuntime::new();
        runtime.apply_snapshot(&pending);
        // 主游标已等于副快照水位 6；不存在第二批事件来清理重复载荷。
        runtime.reconcile_snapshot(&pending, 6);
        assert!(runtime.pending_approval("approval").is_some());
        assert!(runtime.pending_input("question").is_some());
        assert!(runtime.sessions["s1"].awaiting_settlement.is_empty());

        runtime.reconcile_snapshot(
            &StateSnapshot {
                sessions: pending.sessions.clone(),
                ..StateSnapshot::default()
            },
            6,
        );
        assert_eq!(runtime.sessions["s1"].awaiting_settlement.len(), 2);
        runtime.reconcile_snapshot(&pending, 6);
        assert!(
            runtime.sessions["s1"].awaiting_settlement.is_empty(),
            "重新进入快照待办时移除同 ID 缓存"
        );
    }

    #[test]
    fn settlement_cache_evicts_oldest_and_is_cleared_by_full_snapshot() {
        let snapshot = StateSnapshot {
            sessions: vec![session("s1")],
            ..StateSnapshot::default()
        };
        let mut runtime = SessionRuntime::new();
        runtime.reconcile_snapshot(&snapshot, 100);
        for i in 0..=MAX_AWAITING_SETTLEMENT {
            runtime.apply_sequenced_event(
                i as u64,
                &DaemonEvent::UserInputRequested(PendingUserInputRequest {
                    request_id: i.to_string(),
                    session_id: "s1".into(),
                    title: "原题".into(),
                    questions: Vec::new(),
                    created_at: Utc::now(),
                }),
            );
        }
        let cache = &runtime.sessions["s1"].awaiting_settlement;
        assert_eq!(cache.len(), MAX_AWAITING_SETTLEMENT);
        assert_eq!(
            cache.front().map(AwaitingSettlement::key),
            Some((false, "1"))
        );
        runtime.apply_snapshot(&snapshot);
        assert!(runtime.sessions["s1"].awaiting_settlement.is_empty());
    }

    #[test]
    fn new_user_message_clears_the_previous_error_banner() {
        let mut runtime = SessionRuntime::new();
        runtime.apply_snapshot(&StateSnapshot {
            sessions: vec![session("s1")],
            ..StateSnapshot::default()
        });
        runtime.apply_event(&DaemonEvent::ErrorRaised {
            session_id: Some("s1".to_owned()),
            error: ActionableError::new(
                ErrorCode::DriverUnavailable,
                "Pi 原生回合失败",
                "不影响历史消息",
                "检查本机配置后重试",
            ),
        });
        assert_eq!(
            runtime.timeline_snapshot("s1").live_steps(),
            Some("Pi 原生回合失败")
        );

        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(message(
            "u-next",
            1,
            TurnMessageRole::User,
            "继续",
        )));

        assert_eq!(runtime.timeline_snapshot("s1").live_steps(), None);
    }

    #[test]
    fn failed_tool_card_keeps_real_preview_and_expands_by_default() {
        let mut runtime = SessionRuntime::new();
        runtime.apply_snapshot(&StateSnapshot {
            sessions: vec![session("s1")],
            ..StateSnapshot::default()
        });
        let mut assistant = message("a1", 0, TurnMessageRole::Assistant, "执行失败");
        assistant.tools.push(ToolCardSnapshot {
            tool_call_id: "tool-1".to_owned(),
            category: ToolCallCategory::TerminalExec,
            title: "cargo test".to_owned(),
            summary: "2 个测试失败".to_owned(),
            status: ToolCallStatus::Failed,
            duration_ms: Some(42),
            mcp_route: None,
            preview_lines: vec!["left: 1".to_owned(), "right: 2".to_owned()],
            hidden_lines_count: 7,
            exit_code: Some(101),
            linked_subagent_id: None,
        });
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(assistant));

        let snapshot = runtime.timeline_snapshot("s1");
        let row = snapshot
            .rows()
            .iter()
            .find(|row| row.kind == crate::timeline::model::TimelineRowKind::ToolCard)
            .expect("应有工具卡");
        assert!(row.expanded, "失败工具卡必须默认展开");
        assert_eq!(row.tone, RowTone::Danger);
        let Some(TimelineRowTarget::Tool(target)) = snapshot.target(row.id) else {
            panic!("工具卡必须带真实协议目标");
        };
        assert_eq!(target.summary, "2 个测试失败");
        assert_eq!(target.preview_lines, ["left: 1", "right: 2"]);
        assert_eq!(target.hidden_lines_count, 7);
        assert_eq!(target.exit_code, Some(101));
        assert_eq!(target.copy_summary().as_deref(), Some("2 个测试失败"));
        assert_eq!(target.copy_output().as_deref(), Some("left: 1\nright: 2"));
    }

    #[test]
    fn approval_redline_is_never_session_allowable() {
        let mut runtime = SessionRuntime::new();
        runtime.apply_snapshot(&StateSnapshot {
            sessions: vec![session("s1")],
            pending_approvals: vec![ApprovalItemSnapshot {
                approval_id: "a1".to_owned(),
                session_id: "s1".to_owned(),
                target: SessionTarget::QuickChat {
                    chat_id: "q1".to_owned(),
                },
                branch_label: "main".to_owned(),
                agent_id: "codex".to_owned(),
                tool_kind: "shell".to_owned(),
                command_or_target: "git clean -fdX".to_owned(),
                risk_note: "高危".to_owned(),
                high_risk: true,
                allow_session_permitted: true,
                diff_preview: Vec::new(),
                audit: None,
                created_at: Utc::now(),
            }],
            ..StateSnapshot::default()
        });
        let snapshot = runtime.timeline_snapshot("s1");
        assert_eq!(snapshot.rows().len(), 1);
        let Some(TimelineRowTarget::Approval(target)) = snapshot.target(snapshot.rows()[0].id)
        else {
            panic!("审批行必须带交互目标");
        };
        assert!(target.high_risk);
        assert!(!target.allow_session_permitted);
    }

    #[test]
    fn resolved_approval_keeps_audit_row_and_checkpoint_uses_real_id() {
        let mut runtime = SessionRuntime::new();
        runtime.apply_snapshot(&StateSnapshot {
            sessions: vec![session("s1")],
            ..StateSnapshot::default()
        });
        runtime.apply_event(&DaemonEvent::CheckpointRecorded(CheckpointRecordSummary {
            workspace_id: "w1".to_owned(),
            session_id: "s1".to_owned(),
            checkpoint_id: CheckpointId("ck-real".to_owned()),
            parent_oid: None,
            worktree_tree_oid: "tree".to_owned(),
            commit_oid: "deadbeef".to_owned(),
            turn_index: 0,
            changed_files: 2,
            coverage: soxu_protocol::CheckpointCoverageSummary {
                tracked_paths: 2,
                untracked_paths: 0,
                omitted_paths: 0,
                manifest_digest: None,
            },
            omissions: Vec::new(),
            state: soxu_protocol::CheckpointState::Complete,
            created_at: Utc::now(),
        }));
        let snapshot = runtime.timeline_snapshot("s1");
        let row = snapshot
            .rows()
            .iter()
            .find(|row| {
                matches!(
                    row.kind,
                    crate::timeline::model::TimelineRowKind::Checkpoint
                )
            })
            .expect("应有检查点行");
        assert!(matches!(
            snapshot.target(row.id),
            Some(TimelineRowTarget::Checkpoint { checkpoint_id }) if checkpoint_id == "ck-real"
        ));

        runtime.apply_event(&DaemonEvent::ApprovalRequested(ApprovalItemSnapshot {
            approval_id: "a1".to_owned(),
            session_id: "s1".to_owned(),
            target: SessionTarget::QuickChat {
                chat_id: "q1".to_owned(),
            },
            branch_label: "main".to_owned(),
            agent_id: "codex".to_owned(),
            tool_kind: "shell".to_owned(),
            command_or_target: "cargo test".to_owned(),
            risk_note: "普通命令".to_owned(),
            high_risk: false,
            allow_session_permitted: true,
            diff_preview: Vec::new(),
            audit: None,
            created_at: Utc::now(),
        }));
        runtime.apply_event(&DaemonEvent::ApprovalResolved {
            approval_id: "a1".to_owned(),
            session_id: "s1".to_owned(),
            audit: ApprovalAuditRecord {
                resolution: soxu_protocol::ApprovalResolutionKind::ApproveOnce,
                resolved_by: "soxu-desktop".to_owned(),
                guidance_note: None,
                resolved_at: Utc::now(),
            },
        });
        let snapshot = runtime.timeline_snapshot("s1");
        let Some(TimelineRowTarget::Approval(target)) = snapshot.rows().iter().find_map(|row| {
            snapshot.target(row.id).filter(|_| {
                matches!(
                    row.kind,
                    crate::timeline::model::TimelineRowKind::ApprovalGate
                )
            })
        }) else {
            panic!("已决议审批仍必须保留审计行");
        };
        assert!(target.audit.is_some());
        assert!(runtime.pending_approval("a1").is_none());
    }
}
