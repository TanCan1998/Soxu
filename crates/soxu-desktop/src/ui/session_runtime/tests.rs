use super::*;

use chrono::Utc;
use soxu_protocol::{
    ActionableError, ApprovalAuditRecord, CheckpointId, CheckpointRecordSummary, DaemonEvent,
    ErrorCode, PendingUserInputRequest, PermissionLevel, SessionTarget, StateSnapshot,
    ToolCallCategory, ToolCallStatus, ToolCardSnapshot, TurnLifecycleState, TurnMessageRole,
    WorkspaceBucket,
};

use crate::timeline::model::{RowTone, TimelineRowTarget};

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
