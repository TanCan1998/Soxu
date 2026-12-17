use super::*;

pub(super) fn refresh_with_late_events(
    cx: &mut gpui::TestAppContext,
    scenario: LateEvents,
    broadcast: bool,
) {
    use crate::timeline::model::TimelineRowTarget;
    use futures_util::{SinkExt, StreamExt};
    use soxu_protocol::{
        ApprovalAuditRecord, ApprovalItemSnapshot, ClientHello, DaemonEvent, EventEnvelope,
        PendingUserInputRequest, PtyCommandResult, PtyEvent, PtyExitStatus, PtyInputData,
        PtyOutputChunk, PtySessionId, PtySessionSnapshot, PtySessionState, PtySize,
        QueuedMessageItem, RpcRequest, RpcResponse, ServerHello, WorkspaceIsolation,
        WorkspaceSummary, WritePtyRequest, WritePtyResponse,
    };
    use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
    type TestSocket = WebSocketStream<tokio::net::TcpStream>;

    async fn send(socket: &mut TestSocket, value: &impl serde::Serialize) {
        let raw = serde_json::to_string(value).expect("测试帧可序列化");
        socket
            .send(Message::Text(raw.into()))
            .await
            .expect("发送测试帧");
    }
    async fn accept(listener: &tokio::net::TcpListener) -> TestSocket {
        let (stream, _) = listener.accept().await.expect("回环连接");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("WebSocket 握手");
        let hello = socket
            .next()
            .await
            .expect("ClientHello")
            .expect("读取 ClientHello");
        let hello: ClientHello =
            serde_json::from_str(hello.to_text().expect("握手文本")).expect("解析 ClientHello");
        assert_eq!(hello.after_seq, None);
        socket
    }
    fn hello(seq: u64, snapshot: StateSnapshot) -> ServerHello {
        ServerHello {
            daemon_version: "fixture".into(),
            daemon_fingerprint: "same-daemon".into(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            magpie_detected: false,
            capabilities: None,
            snapshot_seq: Some(seq),
            latest_seq: seq,
            snapshot,
        }
    }
    fn registry(id: &str) -> StateSnapshot {
        let mut snapshot = refresh_fixture(id);
        snapshot.sessions = refresh_fixture("history").sessions;
        snapshot.workspaces.push(WorkspaceSummary {
            workspace_id: id.into(),
            project_id: id.into(),
            project_name: id.into(),
            display_path: "~/fixture".into(),
            branch: "main".into(),
            isolation: WorkspaceIsolation::Local,
            agent_id: "pi".into(),
            model_id: "fixture".into(),
            bucket: soxu_protocol::WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: Utc::now(),
        });
        snapshot
    }

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("隔离回环端口");
    listener.set_nonblocking(true).expect("非阻塞监听");
    let endpoint = DaemonEndpoint::parse(&listener.local_addr().expect("测试端口").to_string())
        .expect("端点合法");
    let (release, wait) = tokio::sync::oneshot::channel();
    let settlement_seq = 6 + u64::from(scenario.crosses_floor()) + u64::from(broadcast);
    let (allow_settlement, wait_for_request) = tokio::sync::oneshot::channel();
    let mut allow_settlement = Some(allow_settlement);
    let server = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("回环服务运行时");
        runtime.block_on(async move {
            tokio::time::timeout(Duration::from_secs(12), async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("回环监听");
                let mut main = accept(&listener).await;
                send(&mut main, &hello(4, registry("old"))).await;
                let request = main
                    .next()
                    .await
                    .expect("主连接保留普通请求")
                    .expect("读取在途请求");
                let request: RpcRequest =
                    serde_json::from_str(request.to_text().expect("RPC 文本")).expect("RPC 请求");
                let RpcCommand::WritePty(pty_request) = request.command else {
                    panic!("主连接应收到正在途的 PTY 写入")
                };

                // 每个回环用独立的一对主事件序号覆盖不同的快照外副作用。
                let [five, six] = match scenario {
                    LateEvents::Pty => {
                        let output =
                            PtyOutputChunk::split_output(&pty_request.pty_id, 1, "输出保留")
                                .pop()
                                .expect("单个输出块");
                        [
                            DaemonEvent::PtyActivity(PtyEvent::Output(output)),
                            DaemonEvent::PtyActivity(PtyEvent::Exited {
                                pty_id: pty_request.pty_id.clone(),
                                exit: PtyExitStatus {
                                    exit_code: Some(4),
                                    exit_signal: None,
                                },
                                last_sequence: 1,
                            }),
                        ]
                    }
                    LateEvents::Queue => [
                        DaemonEvent::SnapshotSynced(registry("old")),
                        DaemonEvent::QueueUpdated {
                            session_id: "history".into(),
                            queued: vec![QueuedMessageItem {
                                queue_id: "retained".into(),
                                session_id: "history".into(),
                                text: "待发消息保留".into(),
                                chips: Vec::new(),
                                behavior: ActiveTurnBehavior::Queue,
                                created_at: Utc::now(),
                            }],
                        },
                    ],
                    LateEvents::Approval | LateEvents::ApprovalAfterFloor => [
                        DaemonEvent::ApprovalRequested(ApprovalItemSnapshot {
                            approval_id: "late-approval".into(),
                            session_id: "history".into(),
                            target: soxu_protocol::SessionTarget::QuickChat {
                                chat_id: "history".into(),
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
                        }),
                        DaemonEvent::ApprovalResolved {
                            approval_id: "late-approval".into(),
                            session_id: "history".into(),
                            audit: ApprovalAuditRecord {
                                resolution: ApprovalResolutionKind::ApproveOnce,
                                resolved_by: "fixture".into(),
                                guidance_note: None,
                                resolved_at: Utc::now(),
                            },
                        },
                    ],
                    LateEvents::Question | LateEvents::QuestionAfterFloor => [
                        DaemonEvent::UserInputRequested(PendingUserInputRequest {
                            request_id: "late-question".into(),
                            session_id: "history".into(),
                            title: "迟到的原题".into(),
                            questions: Vec::new(),
                            created_at: Utc::now(),
                        }),
                        DaemonEvent::UserInputSubmitted(PendingUserInputAnswer {
                            request_id: "late-question".into(),
                            answers: Vec::new(),
                            submitted_at: Utc::now(),
                        }),
                    ],
                };
                let five = if broadcast {
                    send(&mut main, &EventEnvelope::new(5, five)).await;
                    None
                } else {
                    Some(five)
                };
                let mut side = accept(&listener).await;
                let mut refreshed = registry("new");
                if broadcast {
                    refreshed.projects.extend(registry("unrelated").projects);
                    refreshed
                        .workspaces
                        .extend(registry("unrelated").workspaces);
                }
                send(&mut side, &hello(6, refreshed)).await;
                assert!(
                    matches!(side.next().await, Some(Ok(Message::Close(_)))),
                    "副连接只做握手并优雅关闭"
                );
                wait.await.expect("客户端先应用副握手快照");
                if let Some(five) = five {
                    send(&mut main, &EventEnvelope::new(5, five)).await;
                }
                if scenario.crosses_floor() {
                    send(
                        &mut main,
                        &EventEnvelope::new(
                            6,
                            DaemonEvent::CatchUpCompleted {
                                from_seq: 6,
                                to_seq: 6,
                                count: 1,
                            },
                        ),
                    )
                    .await;
                }
                if broadcast {
                    send(
                        &mut main,
                        &EventEnvelope::new(7, DaemonEvent::SnapshotSynced(registry("new"))),
                    )
                    .await;
                }
                if scenario.waits_for_settlement() {
                    wait_for_request
                        .await
                        .expect("先核验请求帧及相应游标才放行结算");
                }
                send(&mut main, &EventEnvelope::new(settlement_seq, six)).await;
                send(
                    &mut main,
                    &RpcResponse::ok(
                        request.request_id,
                        RpcResultData::ControlledPty(PtyCommandResult::Written(WritePtyResponse {
                            pty_id: pty_request.pty_id,
                            accepted_bytes: 1,
                        })),
                    ),
                )
                .await;
                let next_project = registry("next").projects.pop().expect("新事件项目");
                send(
                    &mut main,
                    &EventEnvelope::new(
                        settlement_seq + 1,
                        DaemonEvent::ProjectUpdated(next_project),
                    ),
                )
                .await;

                // 第二次副握手返回落后于主连接的头部，必须可重试失败。
                let mut stale_side = accept(&listener).await;
                send(&mut stale_side, &hello(6, registry("old"))).await;
                assert!(matches!(
                    stale_side.next().await,
                    Some(Ok(Message::Close(_)))
                ));
                // 第三次副握手挂起时主动关闭主连接，刷新必须以原请求 ID 失败。
                let _waiting_side = accept(&listener).await;
                main.send(Message::Close(None))
                    .await
                    .expect("夹具关闭主连接");
            })
            .await
            .expect("回环测试在预算内完成");
        });
    });
    let (connection, _producer, mut updates) = DaemonConnection::single_slot_worker(endpoint);
    let reader = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("接收运行时");
    let next = |updates: &mut tokio::sync::mpsc::Receiver<DaemonUpdate>| {
        reader.block_on(async {
            tokio::time::timeout(Duration::from_secs(4), updates.recv())
                .await
                .expect("收到后台更新")
                .expect("后台仍连接")
        })
    };
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    assert!(matches!(next(&mut updates), DaemonUpdate::Status(_)));
    let initial = next(&mut updates);
    assert!(matches!(initial, DaemonUpdate::Snapshot { .. }));
    let apply = |update, cx: &mut gpui::TestAppContext| {
        window
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(update, window, cx)
            })
            .expect("投递到完整工作台");
    };
    let confirm_history = |shell: &WorkbenchShell, cx: &App| {
        let timeline = shell.timeline.read(cx).snapshot();
        assert!(timeline.rows().iter().any(|row| matches!(timeline.target(row.id), Some(TimelineRowTarget::Ask(ask)) if ask.request_id == "known-answer" && ask.submitted_at.is_some())));
        assert!(timeline.rows().iter().any(|row| matches!(timeline.target(row.id), Some(TimelineRowTarget::Approval(approval)) if approval.approval_id == "known-approval" && approval.audit.is_some())));
    };
    let pty_id = PtySessionId::try_from("pty-history".to_owned()).expect("合法 PTY 测试 ID");
    let rpc_id = connection
        .request(RpcCommand::WritePty(WritePtyRequest {
            pty_id: pty_id.clone(),
            data: PtyInputData::try_from("x".to_owned()).expect("合法 PTY 输入"),
        }))
        .expect("队列接收在途 PTY 请求");
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.state.expanded.extend([
                "project:old".to_owned(),
                "project:new".to_owned(),
                "project:unrelated".to_owned(),
            ]);
            shell.apply_daemon_update(initial, window, cx);
            assert_eq!(shell.daemon.status.last_applied, Some(4));
            let terminal = &mut shell.state.right_panel.terminal;
            terminal.begin_open("history");
            assert!(terminal.apply_opened(
                "history",
                &PtySessionSnapshot {
                    pty_id,
                    workspace_id: "history".into(),
                    state: PtySessionState::Running,
                    size: PtySize {
                        columns: 80,
                        rows: 24
                    },
                    exit: None,
                    created_at: Utc::now(),
                    updated_at: Utc::now(),
                }
            ));
            shell
                .runtime
                .apply_event(&DaemonEvent::ApprovalRequested(ApprovalItemSnapshot {
                    approval_id: "known-approval".into(),
                    session_id: "history".into(),
                    target: soxu_protocol::SessionTarget::QuickChat {
                        chat_id: "history".into(),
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
                }));
            shell.runtime.apply_event(&DaemonEvent::ApprovalResolved {
                approval_id: "known-approval".into(),
                session_id: "history".into(),
                audit: ApprovalAuditRecord {
                    resolution: ApprovalResolutionKind::ApproveOnce,
                    resolved_by: "fixture".into(),
                    guidance_note: None,
                    resolved_at: Utc::now(),
                },
            });
            shell
                .runtime
                .apply_event(&DaemonEvent::UserInputRequested(PendingUserInputRequest {
                    request_id: "known-answer".into(),
                    session_id: "history".into(),
                    title: "先前已答问题".into(),
                    questions: Vec::new(),
                    created_at: Utc::now(),
                }));
            shell
                .runtime
                .apply_event(&DaemonEvent::UserInputSubmitted(PendingUserInputAnswer {
                    request_id: "known-answer".into(),
                    answers: Vec::new(),
                    submitted_at: Utc::now(),
                }));
            shell.timeline_dirty = true;
            shell.force_timeline_flush = true;
            shell.flush_runtime_bindings(window, cx);
            confirm_history(shell, cx);
        })
        .expect("装载初始投影和会话历史");
    visual.run_until_parked();
    let click_refresh = |visual: &mut gpui::VisualTestContext| {
        let button = visual
            .debug_bounds("statusbar-refresh")
            .expect("状态栏刷新入口");
        visual.simulate_click(button.center(), gpui::Modifiers::none());
    };
    assert!(visual.debug_bounds("sidebar-row:workspace:old").is_some());
    if broadcast {
        loop {
            let update = next(&mut updates);
            let request_applied = matches!(&update, DaemonUpdate::Events { events, .. } if events.iter().any(|event| event.seq == 5));
            apply(update, cx);
            if request_applied {
                break;
            }
        }
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.daemon.status.last_applied, Some(5));
                assert!(
                    shell.runtime.pending_approval("late-approval").is_some()
                        || shell.runtime.pending_input("late-question").is_some()
                );
            })
            .expect("刷新前已存在待办，副快照会将原载荷移入缓存");
    }
    click_refresh(visual);
    assert!(visual.debug_bounds("workbench-toasts").is_none());
    loop {
        let update = next(&mut updates);
        let done = if let DaemonUpdate::Response {
            outcome: RequestOutcome::SnapshotReconciled { status, .. },
            ..
        } = &update
        {
            assert_eq!(
                status.last_applied,
                Some(if broadcast { 5 } else { 4 }),
                "副快照不能推进主游标"
            );
            assert_eq!(status.latest_seq, Some(6));
            true
        } else {
            false
        };
        apply(update, cx);
        if done {
            break;
        }
    }
    visual.run_until_parked();
    assert!(visual.debug_bounds("sidebar-row:workspace:new").is_some());
    assert!(visual.debug_bounds("sidebar-row:workspace:old").is_none());
    if broadcast {
        assert!(
            visual
                .debug_bounds("sidebar-row:workspace:unrelated")
                .is_some()
        );
    }
    assert!(visual.debug_bounds("workbench-toasts").is_some());
    window
        .update(cx, |shell, _, cx| {
            confirm_history(shell, cx);
            assert_eq!(
                shell.state.toasts.latest().expect("快照已应用").title,
                "已刷新工作台状态"
            );
        })
        .expect("核对成功反馈与历史");
    let assert_no_pending = |shell: &WorkbenchShell| {
        assert!(shell.runtime.pending_approval("late-approval").is_none());
        assert!(shell.runtime.pending_input("late-question").is_none());
        let snapshot = shell.daemon.projection.snapshot().expect("快照已应用");
        assert!(snapshot.pending_approvals.is_empty() && snapshot.pending_inputs.is_empty());
        assert_eq!(shell.daemon.status.counts.pending_approvals, 0);
    };
    if broadcast {
        window
            .update(cx, |shell, _, _| assert_no_pending(shell))
            .expect("副快照先清除待办");
    }
    release.send(()).expect("投递主连接积压事件");
    let final_seq = settlement_seq + 1;
    let release_at = settlement_seq - 1;
    let mut rpc_finished = false;
    let mut delivered_seqs = Vec::new();
    loop {
        let update = next(&mut updates);
        if let DaemonUpdate::Response {
            request_id,
            outcome,
        } = &update
            && *request_id == rpc_id
        {
            assert!(
                matches!(outcome, RequestOutcome::Ok(result) if matches!(result.as_ref(), RpcResultData::ControlledPty(PtyCommandResult::Written(reply)) if reply.accepted_bytes == 1))
            );
            rpc_finished = true;
        }
        let done = if let DaemonUpdate::Events { events, .. } = &update {
            delivered_seqs.extend(events.iter().map(|event| event.seq));
            delivered_seqs.last() == Some(&final_seq)
        } else {
            false
        };
        apply(update, cx);
        if scenario.waits_for_settlement() {
            window
                .update(cx, |shell, _, _| {
                    assert_no_pending(shell);
                    if delivered_seqs.last() == Some(&release_at) {
                        assert_eq!(shell.daemon.status.last_applied, Some(release_at));
                    }
                })
                .expect("校验迟到帧没有复活待办，并且主游标已达到预期水位");
            if delivered_seqs.last() == Some(&release_at)
                && let Some(release) = allow_settlement.take()
            {
                if broadcast {
                    visual.run_until_parked();
                    assert!(
                        visual
                            .debug_bounds("sidebar-row:workspace:unrelated")
                            .is_none()
                    );
                }
                release
                    .send(())
                    .expect("达到指定水位并应用广播后才发送结算帧");
            }
        }
        if done {
            break;
        }
    }
    assert!(rpc_finished, "主连接在途 RPC 仍得到正常回包");
    assert_eq!(
        delivered_seqs,
        if broadcast || matches!(scenario, LateEvents::Queue) {
            (6..=final_seq).collect::<Vec<_>>()
        } else {
            (5..=final_seq).collect::<Vec<_>>()
        }
    );
    window
            .update(cx, |shell, window, cx| match scenario {
                LateEvents::Pty => {
                    let terminal = shell
                        .state
                        .right_panel
                        .terminal
                        .active()
                        .expect("原 PTY 仍在");
                    assert_eq!(terminal.buffer.text(), "输出保留");
                    assert!(!terminal.state.accepts_input(), "退出后禁止输入");
                    assert!(matches!(
                        terminal.state,
                        crate::right_panel::PtyState::Exited { .. }
                    ));
                }
                LateEvents::Queue => {
                    let queued = shell.composer.read(cx).queued_messages("history");
                    assert_eq!(queued.len(), 1);
                    assert_eq!(queued[0].queue_id, "retained");
                    assert_eq!(queued[0].text, "待发消息保留");
                }
                LateEvents::Approval | LateEvents::Question | LateEvents::ApprovalAfterFloor | LateEvents::QuestionAfterFloor => {
                    assert_no_pending(shell);
                    shell.force_timeline_flush = true;
                    shell.flush_runtime_bindings(window, cx);
                    confirm_history(shell, cx);
                    let timeline = shell.timeline.read(cx).snapshot();
                    let targets = timeline.rows().iter().filter_map(|row| timeline.target(row.id));
                    match scenario {
                        LateEvents::Approval | LateEvents::ApprovalAfterFloor => assert!(targets.clone().any(|target| matches!(target, TimelineRowTarget::Approval(approval) if approval.approval_id == "late-approval" && approval.audit.is_some() && approval.command == "git status"))),
                        LateEvents::Question | LateEvents::QuestionAfterFloor => assert!(targets.clone().any(|target| matches!(target, TimelineRowTarget::Ask(ask) if ask.request_id == "late-question" && ask.submitted_at.is_some() && ask.title == "迟到的原题"))),
                        LateEvents::Pty | LateEvents::Queue => unreachable!(),
                    }
                }
            })
            .expect("快照未承载的事件实际更新了 UI 状态");
    visual.run_until_parked();
    assert!(visual.debug_bounds("sidebar-row:workspace:new").is_some());
    assert!(visual.debug_bounds("sidebar-row:workspace:old").is_none());
    click_refresh(visual);
    let failure = next(&mut updates);
    assert!(
        matches!(&failure, DaemonUpdate::Response { outcome, .. } if outcome.error().is_some_and(|error| error.summary_zh.contains("主连接已收到更新")))
    );
    apply(failure, cx);
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.daemon.status.last_applied, Some(final_seq));
            assert_eq!(
                shell.daemon.status.counts.projects, 2,
                "新连续事件已更新投影计数"
            );
            assert_eq!(
                shell
                    .daemon
                    .projection
                    .snapshot()
                    .expect("刷新投影")
                    .workspaces[0]
                    .workspace_id,
                "new"
            );
            assert!(
                shell
                    .state
                    .toasts
                    .latest()
                    .is_some_and(|toast| toast.level == ToastLevel::Danger)
            );
            confirm_history(shell, cx);
        })
        .expect("拒绝落后副握手并保持主连接的新投影");
    click_refresh(visual);
    let pending_id = window
        .update(cx, |shell, _, _| {
            shell
                .daemon
                .snapshot_refresh
                .clone()
                .expect("第三次刷新已登记")
        })
        .expect("读取刷新请求 ID");
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let update = reader.block_on(async {
            tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), updates.recv())
                .await
                .expect("断线后必须在预算内结算指定刷新")
                .expect("结算前更新通道仍连接")
        });
        let outcome = match &update {
            DaemonUpdate::RequestsFailed {
                request_ids,
                outcome,
            } if request_ids.contains(&pending_id) => Some(outcome),
            DaemonUpdate::Response {
                request_id,
                outcome,
            } if request_id == &pending_id => Some(outcome),
            _ => None,
        };
        if let Some(outcome) = outcome {
            assert!(
                matches!(
                    outcome,
                    RequestOutcome::Transport(_) | RequestOutcome::TransportLocalized(_)
                ),
                "断线刷新只能以传输失败结算，实际为 {outcome:?}"
            );
            apply(update, cx);
            break;
        }
        apply(update, cx);
    }
    window
        .update(cx, |shell, _, _| {
            assert!(shell.daemon.snapshot_refresh.is_none());
            assert!(
                shell
                    .state
                    .toasts
                    .latest()
                    .is_some_and(|toast| toast.level == ToastLevel::Danger)
            );
            if let Some(mut connection) = shell.connection.take() {
                connection.shutdown();
            }
        })
        .expect("主连接断开明确结算副握手请求");
    server.join().expect("回环服务正常结束");
}
