//! 快照对账与事件吸收：把游标门控后的协议事件并入内存模型。

use std::collections::BTreeSet;

use soxu_protocol::{DaemonEvent, SessionTarget, StateSnapshot, TurnMessageRole};

use super::build::runtime_checkpoint;
use super::{
    AwaitingLookup, AwaitingSettlement, RuntimeCheckpoint, SessionRuntime, SessionTimeline,
    message_bytes, stream_bytes,
};

impl SessionRuntime {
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
                        entry.remember(AwaitingSettlement::Approval(approval.clone()), true);
                    }
                    return false;
                }
                DaemonEvent::UserInputRequested(input) => {
                    if let Some(entry) = self.sessions.get_mut(&input.session_id)
                        && !entry.inputs.contains_key(&input.request_id)
                        && !entry.submitted_inputs.contains_key(&input.request_id)
                    {
                        entry.remember(AwaitingSettlement::Input(input.clone()), true);
                    }
                    return false;
                }
                _ => {}
            }
        }
        self.apply_event(event)
    }

    fn replace_snapshot(&mut self, snapshot: &StateSnapshot, keep_history: bool) {
        self.archived_chats = snapshot
            .quick_chats
            .iter()
            .filter(|chat| chat.archived)
            .map(|chat| chat.chat_id.clone())
            .collect();
        self.archived_workspaces = snapshot
            .workspaces
            .iter()
            .filter(|workspace| workspace.archived)
            .map(|workspace| workspace.workspace_id.clone())
            .collect();
        self.session_targets = snapshot
            .sessions
            .iter()
            .map(|session| (session.session_id.clone(), session.target.clone()))
            .collect();
        self.archived_sessions = snapshot
            .sessions
            .iter()
            .filter(|session| session.archived)
            .map(|session| session.session_id.clone())
            .collect();
        let live: BTreeSet<&str> = snapshot
            .sessions
            .iter()
            .filter(|session| !self.is_archived(&session.session_id))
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
        for summary in snapshot
            .sessions
            .iter()
            .filter(|session| live.contains(session.session_id.as_str()))
        {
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
                    entry.remember(item, false);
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
            let Some(entry) = self.live_entry(&approval.session_id) else {
                continue;
            };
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
            let Some(entry) = self.live_entry(&input.session_id) else {
                continue;
            };
            entry.take_awaiting(false, &input.request_id);
            if !entry.submitted_inputs.contains_key(&input.request_id) {
                entry.inputs.insert(input.request_id.clone(), input.clone());
            }
        }
        for entry in self.sessions.values_mut() {
            entry.prune_turns(self.retention, None);
        }
    }

    pub(crate) fn is_archived(&self, session_id: &str) -> bool {
        self.archived_sessions.contains(session_id)
            || match self.session_targets.get(session_id) {
                Some(SessionTarget::QuickChat { chat_id }) => self.archived_chats.contains(chat_id),
                Some(SessionTarget::Workspace { workspace_id }) => {
                    self.archived_workspaces.contains(workspace_id)
                }
                None => false,
            }
    }

    fn update_target_archive(&mut self, target: SessionTarget, archived: bool) -> bool {
        let (ids, id) = match &target {
            SessionTarget::QuickChat { chat_id } => (&mut self.archived_chats, chat_id),
            SessionTarget::Workspace { workspace_id } => {
                (&mut self.archived_workspaces, workspace_id)
            }
        };
        if !archived {
            ids.remove(id);
            return false;
        }
        ids.insert(id.clone());
        let previous_len = self.sessions.len();
        self.sessions
            .retain(|session_id, _| self.session_targets.get(session_id) != Some(&target));
        self.sessions.len() != previous_len
    }

    fn live_entry(&mut self, session_id: &str) -> Option<&mut SessionTimeline> {
        if self.is_archived(session_id) {
            return None;
        }
        Some(self.sessions.entry(session_id.to_owned()).or_default())
    }

    /// 应用一条已通过游标门控的事件。
    ///
    /// 返回 `true` 表示时间线模型发生变化（调用方应标记合批脏）。
    pub fn apply_event(&mut self, event: &DaemonEvent) -> bool {
        let policy = self.retention;
        match event {
            DaemonEvent::SnapshotSynced(snapshot) => {
                // 同一连接的广播对账保留已结算历史和仍等待结算的原始载荷。
                self.replace_snapshot(snapshot, true);
                true
            }
            DaemonEvent::SessionUpdated(summary) => {
                self.session_targets
                    .insert(summary.session_id.clone(), summary.target.clone());
                if summary.archived {
                    let removed = self.sessions.remove(&summary.session_id).is_some();
                    return self.archived_sessions.insert(summary.session_id.clone()) || removed;
                }
                self.archived_sessions.remove(&summary.session_id);
                if self.is_archived(&summary.session_id) {
                    return self.sessions.remove(&summary.session_id).is_some();
                }
                let entry = self.sessions.entry(summary.session_id.clone()).or_default();
                if entry.summary.as_ref() == Some(summary) {
                    return false;
                }
                entry.summary = Some(summary.clone());
                entry.generation = entry.generation.saturating_add(1);
                true
            }
            DaemonEvent::QuickChatUpdated(chat) => self.update_target_archive(
                SessionTarget::QuickChat {
                    chat_id: chat.chat_id.clone(),
                },
                chat.archived,
            ),
            DaemonEvent::WorkspaceUpdated(workspace) => self.update_target_archive(
                SessionTarget::Workspace {
                    workspace_id: workspace.workspace_id.clone(),
                },
                workspace.archived,
            ),
            DaemonEvent::TurnMessageUpserted(message) => {
                let Some(entry) = self.live_entry(&message.session_id) else {
                    return false;
                };
                if entry.is_folded(message.turn_index)
                    || entry.messages.get(&message.message_id) == Some(message)
                {
                    return false;
                }
                let previous_latest = entry.latest_turn();
                let stored = message.clone();
                let retained_bytes = message_bytes(&stored);
                if let Some(previous) = entry.messages.insert(message.message_id.clone(), stored) {
                    entry.remove_message_usage(previous.turn_index, message_bytes(&previous));
                }
                let usage = entry.turn_usage.entry(message.turn_index).or_default();
                usage.messages += 1;
                usage.bytes += retained_bytes;
                if message.role == TurnMessageRole::User {
                    entry.last_error = None;
                }
                if let Some(checkpoint) = &message.checkpoint
                    && !entry.is_folded(checkpoint.turn_index)
                {
                    entry.checkpoints.insert(
                        checkpoint.checkpoint_id.clone(),
                        RuntimeCheckpoint {
                            checkpoint_id: checkpoint.checkpoint_id.clone(),
                            turn_index: checkpoint.turn_index,
                            commit_oid: checkpoint.commit_oid.clone(),
                            changed_files: checkpoint.changed_files,
                            coverage_note: checkpoint.diff_stat.clone(),
                            created_at: message.created_at,
                        },
                    );
                    entry.trim_checkpoints(previous_latest);
                }
                entry.prune_turns(policy, previous_latest);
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
                let Some(entry) = self.sessions.get_mut(session_id) else {
                    return false;
                };
                let Some(message) = entry.messages.get_mut(message_id) else {
                    return false;
                };
                let old_bytes = stream_bytes(message);
                message.text.push_str(text_delta);
                if let Some(delta) = reasoning_delta {
                    if let Some(step) = message.reasoning_steps.last_mut() {
                        step.push_str(delta);
                    } else {
                        message.reasoning_steps.push(delta.clone());
                    }
                }
                let usage = entry.turn_usage.entry(message.turn_index).or_default();
                usage.bytes = usage.bytes - old_bytes + stream_bytes(message);
                entry.prune_turns(policy, None);
                true
            }
            DaemonEvent::ApprovalRequested(approval) => {
                let Some(entry) = self.live_entry(&approval.session_id) else {
                    return false;
                };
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
                    AwaitingLookup::Found(request) => match *request {
                        AwaitingSettlement::Approval(approval) => Some(approval),
                        AwaitingSettlement::Input(_) => None,
                    },
                    AwaitingLookup::Discarded
                        if !entry.approvals.contains_key(approval_id)
                            && !entry.resolved_approvals.contains_key(approval_id) =>
                    {
                        return false;
                    }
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
                entry.trim_approvals();
                entry.prune_turns(policy, None);
                changed
            }
            DaemonEvent::UserInputRequested(input) => {
                let Some(entry) = self.live_entry(&input.session_id) else {
                    return false;
                };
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
                    match entry.take_awaiting(false, &answer.request_id) {
                        AwaitingLookup::Found(request) => {
                            if let AwaitingSettlement::Input(input) = *request {
                                entry
                                    .inputs
                                    .entry(answer.request_id.clone())
                                    .or_insert(input);
                            }
                        }
                        AwaitingLookup::Discarded
                            if !entry.inputs.contains_key(&answer.request_id) =>
                        {
                            return false;
                        }
                        _ => {}
                    }
                    if entry.inputs.contains_key(&answer.request_id) {
                        if entry.submitted_inputs.get(&answer.request_id) == Some(answer) {
                            return false;
                        }
                        entry
                            .submitted_inputs
                            .insert(answer.request_id.clone(), answer.clone());
                        entry.trim_inputs();
                        entry.prune_turns(policy, None);
                        return true;
                    }
                    if entry.submitted_inputs.get(&answer.request_id) == Some(answer) {
                        return false;
                    }
                }
                false
            }
            DaemonEvent::SessionTelemetryUpdated { session_id, stats } => {
                let Some(entry) = self.live_entry(session_id) else {
                    return false;
                };
                if entry.telemetry == *stats {
                    return false;
                }
                entry.telemetry = stats.clone();
                true
            }
            DaemonEvent::CheckpointRecorded(checkpoint) => {
                let runtime = runtime_checkpoint(checkpoint);
                let Some(entry) = self.live_entry(&checkpoint.session_id) else {
                    return false;
                };
                if entry.is_folded(runtime.turn_index)
                    || entry.checkpoints.get(&runtime.checkpoint_id) == Some(&runtime)
                {
                    return false;
                }
                let previous_latest = entry.latest_turn();
                entry
                    .checkpoints
                    .insert(runtime.checkpoint_id.clone(), runtime);
                entry.trim_checkpoints(previous_latest);
                entry.prune_turns(policy, previous_latest);
                true
            }
            DaemonEvent::ErrorRaised { session_id, error } => {
                let Some(session_id) = session_id else {
                    return false;
                };
                let Some(entry) = self.live_entry(session_id) else {
                    return false;
                };
                if entry.last_error.as_deref() == Some(error.summary_zh.as_str()) {
                    return false;
                }
                entry.last_error = Some(error.summary_zh.clone());
                true
            }
            _ => false,
        }
    }
}
