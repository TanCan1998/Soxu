//! 远端消解静置重绘回归：走真实宿主更新通道（`apply_daemon_update` + 虚拟时钟 `tick`），
//! 不发送任何指针/键盘/窗口尺寸事件，断言时间线真实渲染审计行并停止重绘。

use super::*;

use soxu_protocol::{
    ApprovalAuditRecord, ApprovalItemSnapshot, ApprovalResolutionKind, DaemonEvent, EventEnvelope,
    SessionTarget,
};

fn pending_remote_approval(id: &str) -> ApprovalItemSnapshot {
    ApprovalItemSnapshot {
        approval_id: id.into(),
        session_id: "active".into(),
        target: SessionTarget::QuickChat {
            chat_id: "active".into(),
        },
        branch_label: "main".into(),
        agent_id: "codex".into(),
        tool_kind: "shell".into(),
        command_or_target: "git status".into(),
        risk_note: "普通命令".into(),
        high_risk: false,
        allow_session_permitted: true,
        diff_preview: Vec::new(),
        audit: None,
        created_at: Utc::now(),
    }
}

fn resolved_event(
    seq: u64,
    id: &str,
    resolution: ApprovalResolutionKind,
) -> EventEnvelope<DaemonEvent> {
    EventEnvelope::new(
        seq,
        DaemonEvent::ApprovalResolved {
            approval_id: id.into(),
            session_id: "active".into(),
            audit: ApprovalAuditRecord {
                resolution,
                resolved_by: "iphone-qa-remote".into(),
                guidance_note: (resolution == ApprovalResolutionKind::RejectWithGuidance)
                    .then(|| "改用只读检查".to_owned()),
                resolved_at: Utc::now(),
            },
        },
    )
}

/// 远端拒绝并指导 / 允许一次在无任何输入下自动重绘为审计行；收敛后静置无持续重绘。
#[gpui::test]
fn remote_approval_resolution_repaints_without_pointer_keyboard_or_resize(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    // 壳层构造时会按默认偏好回填 App 动效开关，构造后再固定减弱动效。
    cx.update(|cx| cx.set_reduce_motion(true));
    let timeline_id = window
        .update(cx, |shell, _, _| shell.timeline.entity_id())
        .expect("工作台壳层已挂载");
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();

    let online = DaemonStatus {
        state: ConnectionState::Online,
        last_applied: Some(10),
        ..DaemonStatus::default()
    };
    let mut initial = refresh_fixture("active");
    // 权威快照会回填偏好并同步 App 动效开关：测试使用减弱动效固定坍缩进度。
    initial.preferences.reduce_motion = true;
    initial.pending_approvals = vec![
        pending_remote_approval("remote-reject"),
        pending_remote_approval("remote-once"),
    ];
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(initial),
                    status: online.clone(),
                },
                window,
                cx,
            );
        })
        .expect("初屏快照应可应用");
    visual.run_until_parked();
    assert!(
        visual
            .debug_bounds("approval-reject:remote-reject")
            .is_some(),
        "初屏应渲染远端拒绝并指导审批卡"
    );
    assert!(
        visual.debug_bounds("approval-reject:remote-once").is_some(),
        "初屏应渲染远端允许一次审批卡"
    );

    let before_renders = soxu_ui::redraw::renders(timeline_id);

    // 外部设备经守护事件通道消解：不是本地点按，也不注入任何输入事件。
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Events {
                    events: vec![
                        resolved_event(
                            21,
                            "remote-reject",
                            ApprovalResolutionKind::RejectWithGuidance,
                        ),
                        resolved_event(22, "remote-once", ApprovalResolutionKind::ApproveOnce),
                    ],
                    status: DaemonStatus {
                        last_applied: Some(22),
                        ..online.clone()
                    },
                },
                window,
                cx,
            );
        })
        .expect("远端消解事件应可应用");

    // 只推进应用虚拟时钟（120ms 节拍），无指针/键盘/尺寸输入。
    window
        .update(cx, |shell, _, cx| shell.tick(cx))
        .expect("虚拟时钟可推进");
    visual.run_until_parked();

    assert!(
        visual
            .debug_bounds("approval-audit:remote-reject")
            .is_some(),
        "远端拒绝并指导必须在无输入静置下重绘为审计行"
    );
    assert!(
        visual.debug_bounds("approval-audit:remote-once").is_some(),
        "远端允许一次必须在无输入静置下重绘为审计行"
    );
    assert!(
        visual
            .debug_bounds("approval-reject:remote-reject")
            .is_none(),
        "消解后的审批按钮必须已被审计行替换"
    );
    let converged_renders = soxu_ui::redraw::renders(timeline_id);
    assert!(
        converged_renders > before_renders,
        "远端消解后时间线必须真实重绘（{before_renders} -> {converged_renders}）"
    );

    // 等首帧布局后的有限收尾回调（如输入舱高度回填）落定，再断言静置不再重绘。
    let mut settling_frames = 0;
    for _ in 0..8 {
        visual.run_until_parked();
        if visual.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            break;
        }
        settling_frames += 1;
    }
    visual.run_until_parked();
    assert!(settling_frames < 8, "收敛后的布局收尾帧必须在有限帧内停止");
    let settled_renders = soxu_ui::redraw::renders(timeline_id);
    for _ in 0..6 {
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }
    assert_eq!(
        soxu_ui::redraw::renders(timeline_id),
        settled_renders,
        "远端消解收敛后静置不得继续重绘"
    );
    assert!(
        visual
            .debug_bounds("approval-audit:remote-reject")
            .is_some(),
        "静置后审计行必须保持可见"
    );
}

#[gpui::test]
fn retention_r3_remote_target_archive_releases_visible_snapshot(cx: &mut gpui::TestAppContext) {
    use soxu_protocol::{
        QuickChatSummary, ToolCallCategory, ToolCallStatus, ToolCardSnapshot, TurnMessageRole,
        TurnMessageSnapshot, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
    };
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    for (round, workspace) in [false, true].into_iter().enumerate() {
        let base_seq = 10 + (round as u64) * 10;
        let mut initial = refresh_fixture("active");
        let archive = if workspace {
            initial.sessions[0].target = SessionTarget::Workspace {
                workspace_id: "active".into(),
            };
            let mut target = WorkspaceSummary {
                workspace_id: "active".into(),
                project_id: "active".into(),
                project_name: "fixture".into(),
                display_path: "~/fixture".into(),
                branch: "main".into(),
                isolation: WorkspaceIsolation::Local,
                agent_id: "pi".into(),
                model_id: "fixture".into(),
                bucket: WorkspaceBucket::Done,
                summary: String::new(),
                diff_stat: String::new(),
                label: None,
                archived: false,
                needs_recovery: false,
                recovery_reason: None,
                updated_at: Utc::now(),
            };
            initial.workspaces.push(target.clone());
            target.archived = true;
            DaemonEvent::WorkspaceUpdated(target)
        } else {
            let mut target = QuickChatSummary {
                chat_id: "active".into(),
                title: "fixture".into(),
                agent_id: "pi".into(),
                model_id: "fixture".into(),
                bucket: WorkspaceBucket::Done,
                archived: false,
                updated_at: Utc::now(),
            };
            initial.quick_chats.push(target.clone());
            target.archived = true;
            DaemonEvent::QuickChatUpdated(target)
        };
        window
            .update(cx, |shell, window, cx| {
                let status = DaemonStatus {
                    state: ConnectionState::Online,
                    last_applied: Some(base_seq),
                    ..DaemonStatus::default()
                };
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(initial),
                        status: status.clone(),
                    },
                    window,
                    cx,
                );
                shell.apply_daemon_update(
                    DaemonUpdate::Events {
                        events: vec![EventEnvelope::new(
                            base_seq + 1,
                            DaemonEvent::TurnMessageUpserted(TurnMessageSnapshot {
                                message_id: "old-message".into(),
                                session_id: "active".into(),
                                turn_index: 0,
                                role: TurnMessageRole::Assistant,
                                author: "pi".into(),
                                model_id: None,
                                thinking: None,
                                text: "旧消息".into(),
                                chips: Vec::new(),
                                steer_badge: None,
                                reasoning_duration_sec: None,
                                reasoning_steps: Vec::new(),
                                tools: vec![ToolCardSnapshot {
                                    tool_call_id: "old-tool".into(),
                                    category: ToolCallCategory::TerminalExec,
                                    title: "旧工具".into(),
                                    summary: "旧载荷".into(),
                                    status: ToolCallStatus::Succeeded,
                                    duration_ms: None,
                                    mcp_route: None,
                                    preview_lines: vec!["旧输出".into()],
                                    hidden_lines_count: 0,
                                    exit_code: None,
                                    linked_subagent_id: None,
                                }],
                                handoff_anchor: None,
                                checkpoint: None,
                                created_at: Utc::now(),
                            }),
                        )],
                        status: DaemonStatus {
                            last_applied: Some(base_seq + 1),
                            ..status.clone()
                        },
                    },
                    window,
                    cx,
                );
                shell.tick(cx);
                assert_eq!(shell.state.tabs.active_id(), Some("active"));
                let snapshot = shell.timeline.read(cx).snapshot();
                assert_eq!(snapshot.rows().len(), 2);
                let tool_row = snapshot
                    .rows()
                    .iter()
                    .find(|row| snapshot.target(row.id).is_some())
                    .expect("旧工具载荷已进入真实时间线")
                    .id;
                shell.apply_daemon_update(
                    DaemonUpdate::Events {
                        events: vec![EventEnvelope::new(base_seq + 2, archive)],
                        status: DaemonStatus {
                            last_applied: Some(base_seq + 2),
                            ..status
                        },
                    },
                    window,
                    cx,
                );
                shell.tick(cx);
                assert!(!shell.runtime.has_session("active"));
                let snapshot = shell.timeline.read(cx).snapshot();
                assert!(snapshot.rows().is_empty(), "归档后视图不得持有旧消息");
                assert!(snapshot.turns().is_empty());
                assert!(snapshot.target(tool_row).is_none());
            })
            .expect("真实壳层事件与节拍");
        cx.run_until_parked();
    }
}
