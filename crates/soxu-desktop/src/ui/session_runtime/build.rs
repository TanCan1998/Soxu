//! 时间线投影：把会话内存模型转换成行、轮次与交互目标。

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use soxu_protocol::{
    ApprovalAuditRecord, ApprovalItemSnapshot, CheckpointRecordSummary, PendingUserInputAnswer,
    PendingUserInputRequest, ToolCallStatus, TurnMessageRole, TurnMessageSnapshot,
};

use super::{RuntimeCheckpoint, SessionTimeline};
use crate::i18n::wave_f1_text as copy;
use crate::timeline::gate::{ApprovalRisk, AskCard, AskOption, AskQuestion, PermissionGate};
use crate::timeline::model::{
    ApprovalTarget, AskTarget, AskTargetOption, AskTargetQuestion, RetentionPolicy, RowId, RowTone,
    TimelineRow, TimelineRowTarget, TimelineSnapshot, TurnId, TurnPins, TurnSnapshot,
};

pub(crate) fn runtime_checkpoint(checkpoint: &CheckpointRecordSummary) -> RuntimeCheckpoint {
    RuntimeCheckpoint {
        checkpoint_id: checkpoint.checkpoint_id.0.clone(),
        turn_index: checkpoint.turn_index,
        commit_oid: checkpoint.commit_oid.clone(),
        changed_files: checkpoint.changed_files,
        coverage_note: format!("{:?}", checkpoint.coverage),
    }
}

pub(crate) fn build_snapshot(
    session: &SessionTimeline,
    policy: RetentionPolicy,
) -> TimelineSnapshot {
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
                copy::ui::turn_label(message.turn_index + 1)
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
                    copy::ui::SYSTEM_AUTHOR.to_owned()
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
                TimelineRowTarget::Tool(crate::timeline::cards::project_tool_target(tool)),
            );
        }

        if let Some(checkpoint) = &message.checkpoint
            && session.checkpoints.contains_key(&checkpoint.checkpoint_id)
            && rendered_checkpoints.insert(checkpoint.checkpoint_id.clone())
        {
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
        let turn_index = session
            .settled_approval_turns
            .get(&approval.approval_id)
            .copied()
            .unwrap_or_else(|| {
                turn_for(messages.iter().copied(), latest_turn, approval.created_at)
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
        if session.approvals.contains_key(&approval.approval_id) {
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
        let turn_index = turn_for(messages.iter().copied(), latest_turn, input.created_at);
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
        let turn_index = session
            .submitted_input_turns
            .get(&input.request_id)
            .copied()
            .unwrap_or_else(|| turn_for(messages.iter().copied(), latest_turn, input.created_at));
        let row_id = stable_row_id("ask", &input.request_id);
        let audit = copy::ui::submitted_audit(answer.submitted_at);
        grouped.entry(turn_index).or_default().push(
            TimelineRow::new(
                row_id,
                crate::timeline::model::TimelineRowKind::AskQuestion,
                copy::ui::answered_title(&input.title),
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
            .unwrap_or_else(|| copy::ui::turn_label(turn_index + 1));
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
    TimelineSnapshot::new_with_retention_and_prior(
        turns,
        rows,
        live_steps,
        targets,
        policy,
        TurnPins::new(messages.last().map(|_| TurnId::from(latest_turn) + 1), None),
        session.pruned_summary.clone(),
    )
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

pub(super) fn turn_for<'message>(
    messages: impl Iterator<Item = &'message TurnMessageSnapshot>,
    fallback: u32,
    created_at: DateTime<Utc>,
) -> u32 {
    messages
        .filter(|message| message.created_at <= created_at)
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
        soxu_protocol::ApprovalResolutionKind::ApproveOnce => copy::ui::APPROVE_ONCE,
        soxu_protocol::ApprovalResolutionKind::AllowSession => copy::ui::ALLOW_SESSION,
        soxu_protocol::ApprovalResolutionKind::RejectWithGuidance => copy::ui::REJECT_WITH_GUIDANCE,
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
