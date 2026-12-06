use super::*;

#[gpui::test]
fn online_refresh_reconciles_pending_items_and_keeps_settled_timeline_history(
    cx: &mut gpui::TestAppContext,
) {
    use crate::timeline::model::TimelineRowTarget;
    use soxu_protocol::{
        ApprovalAuditRecord, ApprovalItemSnapshot, DaemonEvent, EventEnvelope,
        PendingUserInputRequest, SessionTarget,
    };
    let approval = |id: &str| ApprovalItemSnapshot {
        approval_id: id.into(),
        session_id: "active".into(),
        target: SessionTarget::QuickChat {
            chat_id: "active".into(),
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
        created_at: Utc::now(),
    };
    let question = |id: &str| PendingUserInputRequest {
        request_id: id.into(),
        session_id: "active".into(),
        title: format!("问题 {id}"),
        questions: Vec::new(),
        created_at: Utc::now(),
    };
    let online = DaemonStatus {
        state: ConnectionState::Online,
        last_applied: Some(10),
        ..DaemonStatus::default()
    };
    let (connection, mut request) = DaemonConnection::recording();
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let mut initial = refresh_fixture("active");
    initial.sessions.extend(refresh_fixture("removed").sessions);
    initial.pending_approvals = vec![approval("resolved"), approval("obsolete")];
    initial.pending_inputs = vec![question("answered"), question("obsolete")];
    let mut refreshed = refresh_fixture("active");
    refreshed.pending_approvals = vec![approval("new-pending")];
    refreshed.pending_inputs = vec![question("new-pending")];
    let assert_history = |shell: &WorkbenchShell, cx: &App| {
        let timeline = shell.timeline.read(cx).snapshot();
        let targets = || {
            timeline
                .rows()
                .iter()
                .filter_map(|row| timeline.target(row.id))
        };
        assert!(targets().any(|target| matches!(target, TimelineRowTarget::Approval(approval) if approval.approval_id == "resolved" && approval.audit.is_some())));
        assert!(targets().any(|target| matches!(target, TimelineRowTarget::Ask(ask) if ask.request_id == "answered" && ask.submitted_at.is_some() && ask.title == "问题 answered")));
    };
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(initial),
                    status: online.clone(),
                },
                window,
                cx,
            );
            shell.apply_daemon_update(
                DaemonUpdate::Events {
                    events: vec![
                        EventEnvelope::new(
                            11,
                            DaemonEvent::ApprovalResolved {
                                approval_id: "resolved".into(),
                                session_id: "active".into(),
                                audit: ApprovalAuditRecord {
                                    resolution: ApprovalResolutionKind::ApproveOnce,
                                    resolved_by: "fixture".into(),
                                    guidance_note: None,
                                    resolved_at: Utc::now(),
                                },
                            },
                        ),
                        EventEnvelope::new(
                            12,
                            DaemonEvent::UserInputSubmitted(PendingUserInputAnswer {
                                request_id: "answered".into(),
                                answers: Vec::new(),
                                submitted_at: Utc::now(),
                            }),
                        ),
                    ],
                    status: DaemonStatus {
                        last_applied: Some(12),
                        ..online
                    },
                },
                window,
                cx,
            );
            shell.force_timeline_flush = true;
            shell.flush_runtime_bindings(window, cx);
            assert_history(shell, cx);
        })
        .expect("先生成已结算的审批和问答");
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let button = visual
        .debug_bounds("statusbar-refresh")
        .expect("状态栏刷新入口");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    let outgoing = request().expect("同会话在线刷新");
    window.update(cx, |shell, window, cx| {
            shell.apply_daemon_update(reconciled_response(outgoing, refreshed, 12), window, cx);
            assert_history(shell, cx);
            assert!(!shell.runtime.has_session("removed"));
            assert!(shell.runtime.pending_approval("obsolete").is_none());
            assert!(shell.runtime.pending_input("obsolete").is_none());
            let timeline = shell.timeline.read(cx).snapshot();
            let targets = || timeline.rows().iter().filter_map(|row| timeline.target(row.id));
            assert!(targets().any(|target| matches!(target, TimelineRowTarget::Approval(approval) if approval.approval_id == "new-pending" && approval.audit.is_none())));
            assert!(targets().any(|target| matches!(target, TimelineRowTarget::Ask(ask) if ask.request_id == "new-pending" && ask.submitted_at.is_none())));
        }).expect("按新快照替换待办并保留历史");
}
