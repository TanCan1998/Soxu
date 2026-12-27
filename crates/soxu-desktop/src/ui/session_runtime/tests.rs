use super::*;

use chrono::Utc;
use soxu_protocol::{
    ActionableError, ApprovalAuditRecord, CheckpointId, CheckpointRecordSummary, DaemonEvent,
    ErrorCode, PendingUserInputRequest, PermissionLevel, SessionTarget, StateSnapshot,
    ToolCallCategory, ToolCallStatus, ToolCardSnapshot, TurnLifecycleState, TurnMessageRole,
    WorkspaceBucket,
};

use crate::timeline::model::{
    DEFAULT_RETENTION_MAX_TURNS, RETENTION_SUMMARY_ROW_ID, RowTone, TimelineRowTarget,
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
    assert_eq!(cache.front().map(|item| item.key()), Some((false, "1")));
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
    let Some(TimelineRowTarget::Approval(target)) = snapshot.target(snapshot.rows()[0].id) else {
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

#[test]
fn remote_resolved_approval_and_ask_keep_audit_rows_without_local_action() {
    let mut runtime = SessionRuntime::new();
    runtime.apply_snapshot(&StateSnapshot {
        sessions: vec![session("s1")],
        pending_approvals: vec![ApprovalItemSnapshot {
            approval_id: "remote-a".to_owned(),
            session_id: "s1".to_owned(),
            target: SessionTarget::QuickChat {
                chat_id: "q1".to_owned(),
            },
            branch_label: "main".to_owned(),
            agent_id: "codex".to_owned(),
            tool_kind: "shell".to_owned(),
            command_or_target: "rm -rf tmp/".to_owned(),
            risk_note: "高危命令".to_owned(),
            high_risk: true,
            allow_session_permitted: false,
            diff_preview: Vec::new(),
            audit: None,
            created_at: Utc::now(),
        }],
        pending_inputs: vec![PendingUserInputRequest {
            request_id: "remote-q".to_owned(),
            session_id: "s1".to_owned(),
            title: "确认方案".to_owned(),
            questions: Vec::new(),
            created_at: Utc::now(),
        }],
        ..StateSnapshot::default()
    });

    // 远端设备（非本地点击）直接消解审批与提问。
    runtime.apply_event(&DaemonEvent::ApprovalResolved {
        approval_id: "remote-a".to_owned(),
        session_id: "s1".to_owned(),
        audit: ApprovalAuditRecord {
            resolution: soxu_protocol::ApprovalResolutionKind::RejectWithGuidance,
            resolved_by: "remote-iphone".to_owned(),
            guidance_note: Some("改用临时目录".to_owned()),
            resolved_at: Utc::now(),
        },
    });
    runtime.apply_event(&DaemonEvent::UserInputSubmitted(
        soxu_protocol::PendingUserInputAnswer {
            request_id: "remote-q".to_owned(),
            answers: Vec::new(),
            submitted_at: Utc::now(),
        },
    ));

    let snapshot = runtime.timeline_snapshot("s1");
    let approval = snapshot
        .rows()
        .iter()
        .find_map(|row| match snapshot.target(row.id) {
            Some(TimelineRowTarget::Approval(target)) if target.approval_id == "remote-a" => {
                Some(target)
            }
            _ => None,
        })
        .expect("远端消解的审批必须保留审计行");
    assert!(
        approval
            .audit
            .as_deref()
            .is_some_and(|audit| audit.contains("remote-iphone")),
        "审计行必须带远端消解来源"
    );
    assert!(runtime.pending_approval("remote-a").is_none());

    let ask = snapshot
        .rows()
        .iter()
        .find_map(|row| match snapshot.target(row.id) {
            Some(TimelineRowTarget::Ask(target)) if target.request_id == "remote-q" => Some(target),
            _ => None,
        })
        .expect("远端提交的提问必须收敛为审计行");
    assert!(ask.submitted_at.is_some());
    assert!(runtime.pending_input("remote-q").is_none());
}

fn turn_time(index: u32) -> chrono::DateTime<Utc> {
    chrono::DateTime::UNIX_EPOCH + chrono::TimeDelta::seconds(i64::from(index))
}

fn observed_turn(index: u32) -> TurnMessageSnapshot {
    let mut item = message(
        &format!("turn-{index}"),
        index,
        TurnMessageRole::Assistant,
        "回答",
    );
    item.created_at = turn_time(index);
    item
}

fn recorded_checkpoint(id: String, turn_index: u32) -> DaemonEvent {
    DaemonEvent::CheckpointRecorded(CheckpointRecordSummary {
        workspace_id: "w1".into(),
        session_id: "s1".into(),
        checkpoint_id: CheckpointId(id),
        parent_oid: None,
        worktree_tree_oid: "tree".into(),
        commit_oid: "deadbeef".into(),
        turn_index,
        changed_files: 1,
        coverage: soxu_protocol::CheckpointCoverageSummary {
            tracked_paths: 1,
            untracked_paths: 0,
            omitted_paths: 0,
            manifest_digest: None,
        },
        omissions: Vec::new(),
        state: soxu_protocol::CheckpointState::Complete,
        created_at: turn_time(turn_index),
    })
}

fn pending_approval(id: &str, turn_index: u32) -> ApprovalItemSnapshot {
    ApprovalItemSnapshot {
        approval_id: id.into(),
        session_id: "s1".into(),
        target: session("s1").target,
        branch_label: "main".into(),
        agent_id: "pi".into(),
        tool_kind: "shell".into(),
        command_or_target: "git status".into(),
        risk_note: String::new(),
        high_risk: false,
        allow_session_permitted: true,
        diff_preview: Vec::new(),
        audit: None,
        created_at: turn_time(turn_index),
    }
}

fn pending_question(id: &str, turn_index: u32) -> PendingUserInputRequest {
    PendingUserInputRequest {
        request_id: id.into(),
        session_id: "s1".into(),
        title: "确认方案".into(),
        questions: Vec::new(),
        created_at: turn_time(turn_index),
    }
}

fn resolved_approval(id: &str) -> DaemonEvent {
    DaemonEvent::ApprovalResolved {
        approval_id: id.into(),
        session_id: "s1".into(),
        audit: ApprovalAuditRecord {
            resolution: soxu_protocol::ApprovalResolutionKind::ApproveOnce,
            resolved_by: "fixture".into(),
            guidance_note: None,
            resolved_at: turn_time(1),
        },
    }
}

fn submitted_question(id: &str) -> DaemonEvent {
    DaemonEvent::UserInputSubmitted(PendingUserInputAnswer {
        request_id: id.into(),
        answers: Vec::new(),
        submitted_at: turn_time(1),
    })
}

#[test]
fn retention_caps_long_sessions_before_building_the_snapshot() {
    let mut runtime = SessionRuntime::new();
    for index in 0..1200 {
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
        runtime.apply_event(&recorded_checkpoint(format!("checkpoint-{index}"), index));
    }
    let entry = &runtime.sessions["s1"];
    assert_eq!(entry.messages.len(), DEFAULT_RETENTION_MAX_TURNS);
    assert_eq!(entry.checkpoints.len(), DEFAULT_RETENTION_MAX_TURNS);
    assert!(
        entry
            .messages
            .values()
            .all(|message| message.turn_index >= 700)
    );
    assert!(
        entry
            .checkpoints
            .values()
            .all(|item| item.turn_index >= 700)
    );

    runtime.apply_snapshot(&StateSnapshot {
        sessions: vec![session("s1")],
        ..StateSnapshot::default()
    });
    assert!(!runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(100))));
    assert!(!runtime.apply_event(&recorded_checkpoint("late-checkpoint".into(), 100)));
    let snapshot = runtime.timeline_snapshot("s1");
    assert_eq!(snapshot.retained_turns(), DEFAULT_RETENTION_MAX_TURNS);
    assert_eq!(snapshot.dropped_turns(), 700);
    assert_eq!(
        snapshot.retention_summary(),
        Some(&RetentionSummary {
            dropped_turns: 700,
            first_dropped_index: 0,
            last_dropped_index: 699,
        })
    );
    assert_eq!(snapshot.rows()[0].id, RETENTION_SUMMARY_ROW_ID);
    assert_eq!(
        snapshot
            .rows()
            .iter()
            .filter(|row| row.id == RETENTION_SUMMARY_ROW_ID)
            .count(),
        1
    );
    assert_eq!(snapshot.turns()[0].index, 700);
    assert_eq!(snapshot.turns()[0].first_row, 1);
    assert_eq!(snapshot.turns()[499].first_row, 999);
}

#[test]
fn retention_rechecks_payload_bytes_when_streaming_expands_a_message() {
    let policy = RetentionPolicy::new(20, 12 * 1024);
    let mut runtime = SessionRuntime::with_retention(policy);
    let mut older = observed_turn(0);
    older.reasoning_steps.push("r".repeat(1_300));
    older.tools.push(ToolCardSnapshot {
        tool_call_id: "tool-0".into(),
        category: ToolCallCategory::TerminalExec,
        title: "输出".into(),
        summary: "工具摘要".into(),
        status: ToolCallStatus::Succeeded,
        duration_ms: None,
        mcp_route: None,
        preview_lines: vec!["x".repeat(4_300)],
        hidden_lines_count: 0,
        exit_code: None,
        linked_subagent_id: None,
    });
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(older));
    let mut newest = observed_turn(1);
    newest.text = "a".repeat(1_800);
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(newest));
    assert_eq!(runtime.sessions["s1"].messages.len(), 2);
    let delta = DaemonEvent::TurnStreamDelta {
        session_id: "s1".into(),
        message_id: "turn-1".into(),
        text_delta: "b".repeat(5_500),
        reasoning_delta: Some("c".repeat(800)),
    };
    assert!(runtime.apply_event(&delta));
    let entry = &runtime.sessions["s1"];
    assert_eq!(entry.messages.len(), 1);
    assert_eq!(entry.messages["turn-1"].text.len(), 7_300);
    assert_eq!(entry.messages["turn-1"].reasoning_steps[0].len(), 800);
    assert!(entry.estimated_message_bytes() <= policy.max_bytes);
    let snapshot = runtime.timeline_snapshot("s1");
    assert_eq!(snapshot.retained_turns(), 1);
    assert_eq!(snapshot.dropped_turns(), 1);
    assert!(snapshot.estimated_bytes() <= policy.max_bytes);

    assert!(runtime.apply_event(&delta));
    assert_eq!(runtime.sessions["s1"].messages["turn-1"].text.len(), 12_800);
    assert_eq!(runtime.timeline_snapshot("s1").turns()[0].index, 1);
}

#[test]
fn retention_pins_pending_turns_until_settlement() {
    let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(0)));
    let mut same_turn = observed_turn(0);
    same_turn.message_id = "another-message-in-turn-0".into();
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(same_turn));
    runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval(
        "approval", 0,
    )));
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(1)));
    runtime.apply_event(&DaemonEvent::UserInputRequested(pending_question(
        "question", 1,
    )));
    for index in 2..4 {
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
    }
    let snapshot = runtime.timeline_snapshot("s1");
    assert_eq!(runtime.sessions["s1"].messages.len(), 4);
    assert_eq!(
        snapshot
            .turns()
            .iter()
            .map(|turn| (turn.index, turn.needs_input))
            .collect::<Vec<_>>(),
        [(0, true), (1, true), (3, false)]
    );

    runtime.apply_event(&resolved_approval("approval"));
    assert!(!runtime.sessions["s1"].messages.contains_key("turn-0"));
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(4)));
    assert!(
        runtime.sessions["s1"]
            .messages
            .values()
            .all(|message| message.turn_index != 0)
    );
    assert!(runtime.sessions["s1"].messages.contains_key("turn-1"));
    runtime.apply_event(&submitted_question("question"));
    assert_eq!(runtime.sessions["s1"].messages.len(), 1);
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(5)));
    let snapshot = runtime.timeline_snapshot("s1");
    assert_eq!(runtime.sessions["s1"].messages.len(), 1);
    assert_eq!(snapshot.turns()[0].index, 5);
    assert_eq!(snapshot.dropped_turns(), 5);
    assert_eq!(
        snapshot.retention_summary(),
        Some(&RetentionSummary {
            dropped_turns: 5,
            first_dropped_index: 0,
            last_dropped_index: 4,
        })
    );
}

#[test]
fn retention_bounds_settled_history_without_evicting_pending_items() {
    let mut runtime = SessionRuntime::new();
    runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval(
        "pending-approval",
        0,
    )));
    runtime.apply_event(&DaemonEvent::UserInputRequested(pending_question(
        "pending-question",
        0,
    )));
    for index in (0..400).rev() {
        let id = format!("settled-{index:03}");
        runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval(&id, 0)));
        runtime.apply_event(&resolved_approval(&id));
        runtime.apply_event(&DaemonEvent::UserInputRequested(pending_question(&id, 0)));
        runtime.apply_event(&submitted_question(&id));
    }
    for index in (0..700).rev() {
        runtime.apply_event(&recorded_checkpoint(
            format!("checkpoint-{index:03}"),
            index / 100,
        ));
    }
    let entry = &runtime.sessions["s1"];
    assert_eq!(entry.resolved_approvals.len(), MAX_SETTLED_APPROVALS);
    assert!(
        entry
            .resolved_approvals
            .keys()
            .eq(entry.approval_audits.keys())
    );
    assert_eq!(
        entry
            .resolved_approvals
            .first_key_value()
            .map(|(id, _)| id.as_str()),
        Some("settled-144")
    );
    assert_eq!(entry.submitted_inputs.len(), MAX_SETTLED_INPUTS);
    assert_eq!(entry.inputs.len(), MAX_SETTLED_INPUTS + 1);
    assert!(
        entry
            .submitted_inputs
            .keys()
            .all(|id| entry.inputs.contains_key(id))
    );
    assert_eq!(
        entry
            .submitted_inputs
            .first_key_value()
            .map(|(id, _)| id.as_str()),
        Some("settled-144")
    );
    assert_eq!(entry.checkpoints.len(), MAX_CHECKPOINTS);
    assert_eq!(
        entry
            .checkpoints
            .first_key_value()
            .map(|(id, _)| id.as_str()),
        Some("checkpoint-188")
    );
    assert!(runtime.pending_input("pending-question").is_some());
    assert!(runtime.pending_approval("pending-approval").is_some());
}

#[test]
fn retention_discards_archived_history_on_events_and_snapshots() {
    for via_snapshot in [false, true] {
        let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
        let active = session("s1");
        runtime.apply_event(&DaemonEvent::SessionUpdated(active.clone()));
        for index in 0..2 {
            runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
            runtime.apply_event(&recorded_checkpoint(format!("checkpoint-{index}"), index));
        }
        assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 1);
        let archived = SessionSummary {
            archived: true,
            ..active.clone()
        };
        if via_snapshot {
            runtime.apply_snapshot(&StateSnapshot {
                sessions: vec![archived],
                pending_inputs: vec![pending_question("late-question", 1)],
                ..StateSnapshot::default()
            });
        } else {
            assert!(runtime.apply_event(&DaemonEvent::SessionUpdated(archived)));
        }
        assert!(!runtime.has_session("s1"));
        assert!(!runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(1))));
        assert!(!runtime.apply_event(&recorded_checkpoint("late-checkpoint".into(), 1)));
        runtime.apply_event(&DaemonEvent::SessionUpdated(active));
        let entry = &runtime.sessions["s1"];
        assert!(entry.messages.is_empty());
        assert!(entry.checkpoints.is_empty());
        assert!(entry.inputs.is_empty());
        assert!(
            runtime
                .timeline_snapshot("s1")
                .retention_summary()
                .is_none()
        );
    }
}

#[test]
fn retention_accepts_unseen_turn_between_folded_turns() {
    let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(0)));
    runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval(
        "approval", 0,
    )));
    runtime.apply_event(&DaemonEvent::UserInputRequested(pending_question(
        "question", 1,
    )));
    for index in [2, 3, 1] {
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
    }
    assert!(runtime.sessions["s1"].messages.contains_key("turn-1"));
    assert!(!runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(2))));
    let snapshot = runtime.timeline_snapshot("s1");
    assert_eq!(snapshot.dropped_turns(), 1);
    assert_eq!(
        snapshot
            .turns()
            .iter()
            .map(|turn| (turn.index, turn.needs_input))
            .collect::<Vec<_>>(),
        [(0, true), (1, true), (3, false)]
    );
}

#[test]
fn retention_folded_turn_does_not_reparent_settled_audits() {
    for approval in [true, false] {
        let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(0)));
        if approval {
            runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval("old", 0)));
            runtime.apply_event(&resolved_approval("old"));
        } else {
            runtime.apply_event(&DaemonEvent::UserInputRequested(pending_question("old", 0)));
            runtime.apply_event(&submitted_question("old"));
        }
        assert_eq!(runtime.timeline_snapshot("s1").rows().len(), 2);
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(1)));
        let snapshot = runtime.timeline_snapshot("s1");
        assert_eq!(snapshot.dropped_turns(), 1);
        assert_eq!(snapshot.rows().len(), 2, "折叠的审计不得移到最新轮");
        assert!(runtime.sessions["s1"].resolved_approvals.is_empty());
        assert!(runtime.sessions["s1"].approval_audits.is_empty());
        assert!(runtime.sessions["s1"].submitted_inputs.is_empty());
        assert!(runtime.sessions["s1"].inputs.is_empty());
    }
}

#[test]
fn retention_reconcile_releases_pins_without_more_messages() {
    let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
    runtime.apply_event(&DaemonEvent::SessionUpdated(session("s1")));
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(0)));
    runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval("old", 0)));
    runtime.apply_event(&DaemonEvent::UserInputRequested(pending_question("old", 0)));
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(1)));
    assert_eq!(runtime.sessions["s1"].messages.len(), 2);
    runtime.reconcile_snapshot(
        &StateSnapshot {
            sessions: vec![session("s1")],
            ..StateSnapshot::default()
        },
        10,
    );
    assert_eq!(runtime.sessions["s1"].messages.len(), 1);
    runtime.apply_event(&resolved_approval("old"));
    runtime.apply_event(&submitted_question("old"));
    assert_eq!(runtime.timeline_snapshot("s1").rows().len(), 2);
}

#[test]
fn retention_counts_independent_checkpoint_turns_once() {
    for mixed in [true, false] {
        let mut runtime = SessionRuntime::new();
        for index in 0..1200 {
            if mixed && index % 100 == 0 {
                runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
                runtime.apply_event(&recorded_checkpoint(format!("extra-{index}"), index));
            }
            runtime.apply_event(&recorded_checkpoint(format!("checkpoint-{index}"), index));
        }
        let snapshot = runtime.timeline_snapshot("s1");
        assert_eq!(snapshot.dropped_turns(), 700);
        assert_eq!(snapshot.retained_turns(), 500);
        assert_eq!(snapshot.turns()[0].index, 700);
        assert_eq!(
            snapshot.retention_summary(),
            Some(&RetentionSummary {
                dropped_turns: 700,
                first_dropped_index: 0,
                last_dropped_index: 699,
            })
        );
        assert!(!runtime.apply_event(&recorded_checkpoint("late".into(), 100)));
        assert!(!runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(101))));
        assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 700);
    }

    let mut runtime = SessionRuntime::with_retention(RetentionPolicy::unlimited());
    for index in 0..600 {
        runtime.apply_event(&recorded_checkpoint(format!("checkpoint-{index}"), index));
    }
    let snapshot = runtime.timeline_snapshot("s1");
    assert_eq!(runtime.sessions["s1"].checkpoints.len(), MAX_CHECKPOINTS);
    assert_eq!(snapshot.dropped_turns(), 600 - MAX_CHECKPOINTS);
    assert_eq!(snapshot.retained_turns(), MAX_CHECKPOINTS);
}

#[test]
fn retention_archived_targets_clear_only_matching_sessions() {
    for workspace in [false, true] {
        for route in 0..3 {
            let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
            let mut archived_session = session("s1");
            if workspace {
                archived_session.target = SessionTarget::Workspace {
                    workspace_id: "q1".into(),
                };
            }
            let mut active = session("active");
            active.target = if workspace {
                SessionTarget::QuickChat {
                    chat_id: "q1".into(),
                }
            } else {
                SessionTarget::Workspace {
                    workspace_id: "q1".into(),
                }
            };
            let mut approval = pending_approval("active-approval", 0);
            approval.session_id = active.session_id.clone();
            approval.target = active.target.clone();
            let mut input = pending_question("active-input", 0);
            input.session_id = active.session_id.clone();
            let mut archived_approval = pending_approval("archived-approval", 1);
            archived_approval.target = archived_session.target.clone();
            let mut state = StateSnapshot {
                sessions: vec![archived_session.clone(), active],
                pending_approvals: vec![approval, archived_approval],
                pending_inputs: vec![input, pending_question("archived-input", 1)],
                ..StateSnapshot::default()
            };
            runtime.apply_snapshot(&StateSnapshot {
                sessions: state.sessions.clone(),
                ..StateSnapshot::default()
            });
            for index in 0..2 {
                runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
                runtime.apply_event(&recorded_checkpoint(format!("checkpoint-{index}"), index));
            }
            runtime.reconcile_snapshot(&state, 10);
            assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 1);
            let event = if workspace {
                let summary = soxu_protocol::WorkspaceSummary {
                    workspace_id: "q1".into(),
                    project_id: "p1".into(),
                    project_name: "fixture".into(),
                    display_path: "fixture".into(),
                    branch: "main".into(),
                    isolation: soxu_protocol::WorkspaceIsolation::Local,
                    agent_id: "pi".into(),
                    model_id: "gpt".into(),
                    bucket: WorkspaceBucket::Done,
                    summary: String::new(),
                    diff_stat: String::new(),
                    label: None,
                    archived: true,
                    needs_recovery: false,
                    recovery_reason: None,
                    updated_at: turn_time(2),
                };
                state.workspaces.push(summary.clone());
                DaemonEvent::WorkspaceUpdated(summary)
            } else {
                let summary = soxu_protocol::QuickChatSummary {
                    chat_id: "q1".into(),
                    title: "fixture".into(),
                    agent_id: "pi".into(),
                    model_id: "gpt".into(),
                    bucket: WorkspaceBucket::Done,
                    archived: true,
                    updated_at: turn_time(2),
                };
                state.quick_chats.push(summary.clone());
                DaemonEvent::QuickChatUpdated(summary)
            };
            match route {
                0 => {
                    runtime.apply_event(&event);
                }
                1 => runtime.apply_snapshot(&state),
                _ => runtime.reconcile_snapshot(&state, 20),
            }
            assert!(
                !runtime.has_session("s1"),
                "归档目标未清理：workspace={workspace}, route={route}"
            );
            assert!(!runtime.apply_event(&DaemonEvent::SessionUpdated(archived_session.clone())));
            assert!(!runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(2))));
            assert!(
                runtime
                    .timeline_snapshot("s1")
                    .retention_summary()
                    .is_none()
            );
            assert!(runtime.pending_approval("archived-approval").is_none());
            assert!(runtime.pending_input("archived-input").is_none());
            assert!(runtime.pending_approval("active-approval").is_some());
            assert!(runtime.pending_input("active-input").is_some());
            let unarchive = match event {
                DaemonEvent::QuickChatUpdated(mut summary) => {
                    summary.archived = false;
                    DaemonEvent::QuickChatUpdated(summary)
                }
                DaemonEvent::WorkspaceUpdated(mut summary) => {
                    summary.archived = false;
                    DaemonEvent::WorkspaceUpdated(summary)
                }
                _ => unreachable!("归档夹具仅产生两种目标更新"),
            };
            runtime.apply_event(&unarchive);
            assert!(runtime.apply_event(&DaemonEvent::SessionUpdated(archived_session)));
            assert!(runtime.sessions["s1"].messages.is_empty());
            assert!(runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(2))));
            assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 0);
        }
    }
}

#[test]
fn retention_r3_late_message_reparents_retained_settled_audits() {
    let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(3, usize::MAX));
    for index in [0, 2] {
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
    }
    runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval("late", 1)));
    runtime.apply_event(&DaemonEvent::UserInputRequested(pending_question(
        "late", 1,
    )));
    runtime.apply_event(&resolved_approval("late"));
    runtime.apply_event(&submitted_question("late"));
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(1)));
    let snapshot = runtime.timeline_snapshot("s1");
    let turn = &snapshot.turns()[1];
    assert_eq!(turn.index, 1);
    let rows = &snapshot.rows()[turn.first_row..snapshot.turns()[2].first_row];
    assert!(rows.iter().any(|row| matches!(snapshot.target(row.id),
        Some(TimelineRowTarget::Approval(target)) if target.approval_id == "late" && target.audit.is_some())));
    assert!(rows.iter().any(|row| matches!(snapshot.target(row.id),
        Some(TimelineRowTarget::Ask(target)) if target.request_id == "late" && target.submitted_at.is_some())));
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(3)));
    assert_eq!(runtime.sessions["s1"].resolved_approvals.len(), 1);
    assert_eq!(runtime.sessions["s1"].submitted_inputs.len(), 1);
    runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(4)));
    assert!(runtime.sessions["s1"].resolved_approvals.is_empty());
    assert!(runtime.sessions["s1"].approval_audits.is_empty());
    assert!(runtime.sessions["s1"].submitted_inputs.is_empty());
    assert!(runtime.sessions["s1"].inputs.is_empty());
    assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 2);
}

#[test]
fn retention_r3_covered_settlements_do_not_resurrect_folded_history() {
    let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
    runtime.apply_event(&DaemonEvent::SessionUpdated(session("s1")));
    for index in 0..2 {
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
    }
    runtime.reconcile_snapshot(
        &StateSnapshot {
            sessions: vec![session("s1")],
            ..StateSnapshot::default()
        },
        10,
    );
    for (id, index) in [("folded", 0), ("retained", 1)] {
        assert!(!runtime.apply_sequenced_event(
            5,
            &DaemonEvent::ApprovalRequested(pending_approval(id, index))
        ));
        assert!(!runtime.apply_sequenced_event(
            6,
            &DaemonEvent::UserInputRequested(pending_question(id, index))
        ));
        runtime.apply_event(&resolved_approval(id));
        runtime.apply_event(&submitted_question(id));
    }
    let snapshot = runtime.timeline_snapshot("s1");
    let targets = || {
        snapshot
            .rows()
            .iter()
            .filter_map(|row| snapshot.target(row.id))
    };
    assert!(!targets().any(|target| matches!(target, TimelineRowTarget::Approval(target) if target.approval_id == "folded")));
    assert!(!targets().any(
        |target| matches!(target, TimelineRowTarget::Ask(target) if target.request_id == "folded")
    ));
    assert!(targets().any(|target| matches!(target, TimelineRowTarget::Approval(target) if target.approval_id == "retained" && target.audit.is_some())));
    assert!(targets().any(|target| matches!(target, TimelineRowTarget::Ask(target) if target.request_id == "retained" && target.submitted_at.is_some())));
    assert_eq!(snapshot.dropped_turns(), 1);
    assert!(runtime.pending_approval("folded").is_none());
    assert!(runtime.pending_input("folded").is_none());
    assert!(
        !runtime.sessions["s1"]
            .resolved_approvals
            .contains_key("folded")
    );
    assert!(
        !runtime.sessions["s1"]
            .approval_audits
            .contains_key("folded")
    );
    assert!(!runtime.sessions["s1"].inputs.contains_key("folded"));
    assert!(
        !runtime.sessions["s1"]
            .submitted_inputs
            .contains_key("folded")
    );
}

#[test]
fn retention_r3_checkpoint_only_settlement_never_counts_fold_twice() {
    for request_turn_time in [0, 1] {
        let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
        for index in 0..2 {
            runtime.apply_event(&recorded_checkpoint(format!("checkpoint-{index}"), index));
        }
        runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval(
            "checkpoint",
            request_turn_time,
        )));
        runtime.apply_event(&DaemonEvent::UserInputRequested(pending_question(
            "checkpoint",
            request_turn_time,
        )));
        runtime.apply_event(&resolved_approval("checkpoint"));
        runtime.apply_event(&submitted_question("checkpoint"));
        let snapshot = runtime.timeline_snapshot("s1");
        assert_eq!(snapshot.dropped_turns(), 1);
        assert_eq!(snapshot.retained_turns(), 1);
        assert_eq!(snapshot.turns()[0].index, 1);
        assert_eq!(snapshot.rows().len(), 4);
        runtime.apply_event(&recorded_checkpoint("checkpoint-2".into(), 2));
        assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 2);
        assert!(runtime.sessions["s1"].resolved_approvals.is_empty());
        assert!(runtime.sessions["s1"].approval_audits.is_empty());
        assert!(runtime.sessions["s1"].inputs.is_empty());
        assert!(runtime.sessions["s1"].submitted_inputs.is_empty());
    }
}

#[test]
fn retention_r3_sparse_folds_bound_metadata_without_inflating_counts() {
    for pinned in [false, true] {
        let mut runtime = SessionRuntime::with_retention(RetentionPolicy::new(1, usize::MAX));
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(0)));
        if pinned {
            runtime.apply_event(&DaemonEvent::ApprovalRequested(pending_approval(
                "pinned", 0,
            )));
        }
        for index in (2..=600).step_by(2) {
            runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(index)));
        }
        assert!(runtime.sessions["s1"].folded_ranges.len() < MAX_FOLDED_RANGES);
        assert!(runtime.sessions["s1"].folded_floor.is_some());
        let dropped = 300 - usize::from(pinned);
        assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), dropped);
        assert!(!runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(2))));
        assert!(!runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(3))));
        assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), dropped);
        if pinned {
            let mut updated = observed_turn(0);
            updated.text = "受保护旧轮仍可更新".into();
            assert!(runtime.apply_event(&DaemonEvent::TurnMessageUpserted(updated)));
            assert_eq!(
                runtime.sessions["s1"].messages["turn-0"].text,
                "受保护旧轮仍可更新"
            );
            runtime.apply_event(&resolved_approval("pinned"));
        }
        assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 300);
        assert!(runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(599))));
        assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 301);
        assert!(!runtime.apply_event(&DaemonEvent::TurnMessageUpserted(observed_turn(599))));
        assert!(runtime.sessions["s1"].folded_ranges.len() < MAX_FOLDED_RANGES);
        assert_eq!(runtime.timeline_snapshot("s1").dropped_turns(), 301);
    }
}
