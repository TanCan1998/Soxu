//! Wave G3-A：真实 Daemon 业务写链路端到端闭环（Soxu #305/#307/#308）。
//!
//! 五条链路均经真实 `soxu-daemon`（临时数据目录 SQLite WAL + 回环 Axum/WS）与真实
//! 桌面连接层 / 状态机验证；受管脚本使用当前测试二进制作为受控子进程，受控终端使用
//! 真实平台 PTY 后端。

#[path = "real_daemon_write_e2e/support.rs"]
mod support;

#[path = "real_daemon_write_e2e/proxy.rs"]
mod proxy;
#[path = "real_daemon_write_e2e/shell.rs"]
mod shell;

use std::collections::BTreeSet;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

use chrono::Utc;
use proxy::ProxyHandle;
use serde_json::Value;
use soxu_desktop::daemon::{ConnectionState, DaemonEndpoint, inspector};
use soxu_desktop::right_panel::terminal::size_for_area_with_font;
use soxu_desktop::right_panel::terminal::vt::{TermLine, parse_document};
use soxu_desktop::right_panel::{
    PtyState, ScriptsLoadState, ScriptsState, StartDecision, StopDecision, TerminalState,
};
use soxu_desktop::tokens::typography::TEXT_CODE_PX;
use soxu_desktop::ui::commands as desktop_commands;
use soxu_desktop::ui::state::WorkbenchState;
use soxu_desktop::ui::tree::{SidebarRowKind, SidebarTree};
use soxu_protocol::{
    ActiveTurnBehavior, ApprovalItemSnapshot, ApprovalResolutionKind, AskQuestionOption,
};
use support::{
    CleanupGuard, DesktopClient, LONG_SCRIPT_HELPER, PTY_TOKEN, SCRIPT_MARKER_FILE, SCRIPT_TOKEN,
    SHORT_SCRIPT_HELPER, StubProgramGuard, TEST_BUDGET, TestDaemon, assert_snapshots_equal,
    close_pty_command, init_git_repo, inspect_script_command, list_scripts_command, must_ok,
    must_some, open_store, outcome_error, outcome_result, run_script_command, script_entry,
    stop_script_command, write_script_manifest,
};
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// 受控脚本子进程桩：仅由当前测试二进制以 `--exact <helper> --ignored --nocapture` 重入
// ---------------------------------------------------------------------------

#[test]
#[ignore = "受控子进程桩：仅由真实守护进程脚本用例经当前二进制重新执行"]
fn g3a_stub_short_script() {
    if let Err(error) = std::fs::write(SCRIPT_MARKER_FILE, SCRIPT_TOKEN.as_bytes()) {
        panic!("short script failed to write marker file: {error}");
    }
    println!("{SCRIPT_TOKEN}");
}

#[test]
#[ignore = "受控子进程桩：仅由真实守护进程脚本用例经当前二进制重新执行"]
fn g3a_stub_long_script() {
    println!("{SCRIPT_TOKEN}LONG");
    loop {
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---------------------------------------------------------------------------
// 通用小夹具
// ---------------------------------------------------------------------------

fn create_quick_chat_command(title: &str) -> soxu_protocol::RpcCommand {
    soxu_protocol::RpcCommand::CreateQuickChat {
        title: Some(title.to_owned()),
        agent_id: "claude".to_owned(),
        model_id: None,
        permission: None,
        thinking: None,
    }
}

fn quick_chat_of_result(
    result: soxu_protocol::RpcResultData,
    context: &str,
) -> soxu_protocol::QuickChatSummary {
    match result {
        soxu_protocol::RpcResultData::QuickChatCreated(chat) => chat,
        other => panic!("{context}: expected quick_chat_created, got {other:?}"),
    }
}

fn quick_chat_session(
    snapshot: &soxu_protocol::StateSnapshot,
    chat_id: &str,
) -> soxu_protocol::SessionSummary {
    match snapshot.sessions.iter().find(|session| {
        matches!(&session.target, soxu_protocol::SessionTarget::QuickChat { chat_id: id } if id == chat_id)
    }) {
        Some(session) => session.clone(),
        None => panic!("quick chat session missing for chat {chat_id}"),
    }
}

fn approval_fixture(
    approval_id: &str,
    session: &soxu_protocol::SessionSummary,
    command: &str,
) -> ApprovalItemSnapshot {
    ApprovalItemSnapshot {
        approval_id: approval_id.to_owned(),
        session_id: session.session_id.clone(),
        target: session.target.clone(),
        branch_label: "main".to_owned(),
        agent_id: session.agent_id.clone(),
        tool_kind: "shell".to_owned(),
        command_or_target: command.to_owned(),
        risk_note: String::new(),
        high_risk: false,
        allow_session_permitted: true,
        diff_preview: Vec::new(),
        audit: None,
        created_at: Utc::now(),
    }
}

fn ask_fixture(request_id: &str, session_id: &str) -> soxu_protocol::PendingUserInputRequest {
    soxu_protocol::PendingUserInputRequest {
        request_id: request_id.to_owned(),
        session_id: session_id.to_owned(),
        title: "选择清理策略".to_owned(),
        questions: vec![soxu_protocol::PendingUserInputQuestion {
            question_id: "q-choice".to_owned(),
            prompt: "采用哪种策略？".to_owned(),
            multi_select: false,
            options: vec![
                AskQuestionOption {
                    option_id: "opt-temp".to_owned(),
                    label: "使用临时目录".to_owned(),
                    description: None,
                    recommended: true,
                },
                AskQuestionOption {
                    option_id: "opt-keep".to_owned(),
                    label: "保留现有文件".to_owned(),
                    description: None,
                    recommended: false,
                },
            ],
        }],
        created_at: Utc::now(),
    }
}

fn open_workspace_command(
    repo: &std::path::Path,
    label: Option<String>,
) -> soxu_protocol::RpcCommand {
    soxu_protocol::RpcCommand::OpenWorkspace {
        path: repo.to_string_lossy().into_owned(),
        label,
    }
}

fn opened_workspace(
    result: soxu_protocol::RpcResultData,
    context: &str,
) -> soxu_protocol::WorkspaceSummary {
    match result {
        soxu_protocol::RpcResultData::WorkspaceOpened(workspace) => workspace,
        other => panic!("{context}: expected workspace_opened, got {other:?}"),
    }
}

fn block_on_ok(
    result: soxu_protocol::RpcResultData,
    context: &str,
) -> soxu_protocol::RpcResultData {
    match result {
        soxu_protocol::RpcResultData::Ack => soxu_protocol::RpcResultData::Ack,
        other => panic!("{context}: expected Ack, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// 链路 1：工作区注册 / 会话 / 草稿 / 归档移除（真实 WS + SQLite + 桌面状态）
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn workspace_registry_and_writes_round_trip() {
    let repo_dir = must_ok(TempDir::new(), "create repo fixture dir");
    let repo = init_git_repo(&repo_dir);
    let daemon = TestDaemon::start(vec![soxu_protocol::DaemonFeature::WorkspaceRegistry]);
    let mut client = DesktopClient::connect(daemon.endpoint()).await;
    assert!(client.snapshot().projects.is_empty());
    assert!(client.snapshot().workspaces.is_empty());

    // 打开真实 Git 仓库工作区。
    let mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            open_workspace_command(&repo, Some("G3A 仓库".to_owned())),
            "open workspace",
        )
        .await;
    let workspace = opened_workspace(result, "open workspace");
    assert!(workspace.workspace_id.starts_with("workspace:"));
    assert!(workspace.project_id.starts_with("project:"));
    assert!(!workspace.archived);
    assert_eq!(workspace.label.as_deref(), Some("G3A 仓库"));
    assert!(
        !workspace.branch.is_empty(),
        "branch must come from real HEAD"
    );

    client
        .wait_event_after(mark, "WorkspaceUpdated event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::WorkspaceUpdated(updated)
                if updated.workspace_id == workspace.workspace_id)
        })
        .await;
    client
        .wait_event_after(mark, "ProjectUpdated event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::ProjectUpdated(project)
                if project.project_id == workspace.project_id)
        })
        .await;

    assert!(
        client
            .snapshot()
            .workspaces
            .iter()
            .any(|item| item.workspace_id == workspace.workspace_id)
    );
    let mut expanded = BTreeSet::new();
    expanded.insert(format!("project:{}", workspace.project_id));
    let rows = SidebarTree::build(
        Some(client.snapshot()),
        &expanded,
        Some(workspace.workspace_id.as_str()),
        None,
    );
    assert!(rows.iter().any(|row| {
        matches!(&row.kind, SidebarRowKind::Workspace { workspace_id, .. }
            if workspace_id == &workspace.workspace_id)
            && row.active
    }));

    // SQLite 落盘：项目与工作区行真实存在。
    let store = open_store(&daemon.data_dir_path());
    let stored_workspace = must_some(
        must_ok(
            store.get_workspace(&workspace.workspace_id),
            "query workspace row",
        ),
        "workspace row persisted",
    );
    assert_eq!(stored_workspace.branch, workspace.branch);
    let stored_project = must_some(
        must_ok(
            store.get_project(&workspace.project_id),
            "query project row",
        ),
        "project row persisted",
    );
    assert_eq!(
        stored_project.root_path,
        repo.to_string_lossy(),
        "project root path must point to fixture repo"
    );

    // 创建会话并验证 SQLite。
    let session_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            soxu_protocol::RpcCommand::CreateSession {
                target: soxu_protocol::SessionTarget::Workspace {
                    workspace_id: workspace.workspace_id.clone(),
                },
                title: Some("G3A 会话".to_owned()),
                agent_id: "codex".to_owned(),
                model_id: None,
                permission: None,
                thinking: None,
            },
            "create session",
        )
        .await;
    let session = match result {
        soxu_protocol::RpcResultData::SessionCreated(session) => session,
        other => panic!("create session: expected session_created, got {other:?}"),
    };
    client
        .wait_event_after(session_mark, "SessionUpdated event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SessionUpdated(updated)
                if updated.session_id == session.session_id)
        })
        .await;
    assert!(
        must_ok(
            store.get_session(&session.session_id),
            "query created session",
        )
        .is_some(),
        "created session must be persisted"
    );

    // 创建快速对话并验证 SQLite。
    let chat_mark = client.event_mark();
    let chat = quick_chat_of_result(
        client
            .rpc_ok(
                create_quick_chat_command("G3A 快速对话"),
                "create quick chat",
            )
            .await
            .1,
        "create quick chat",
    );
    client
        .wait_event_after(chat_mark, "QuickChatUpdated event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::QuickChatUpdated(updated)
                if updated.chat_id == chat.chat_id)
        })
        .await;
    let chat_session_event = client
        .wait_event_after(chat_mark, "quick chat SessionUpdated event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SessionUpdated(updated)
                if matches!(&updated.target,
                    soxu_protocol::SessionTarget::QuickChat { chat_id } if chat_id == &chat.chat_id))
        })
        .await;
    let chat_session = match chat_session_event.payload {
        soxu_protocol::DaemonEvent::SessionUpdated(session) => session,
        other => panic!("expected session_updated, got {other:?}"),
    };
    assert!(
        must_ok(store.get_quick_chat(&chat.chat_id), "query quick chat").is_some(),
        "quick chat must be persisted"
    );
    assert!(
        must_ok(
            store.get_session(&chat_session.session_id),
            "query quick chat session",
        )
        .is_some(),
        "quick chat session must be persisted"
    );

    // 草稿代次：gen1 接受 → gen2 接受 → 过期 gen1 被 Conflict 拒绝，DB 保留 gen2。
    for (generation, text) in [(1u64, "草稿代次一"), (2u64, "草稿代次二")] {
        let mark = client.event_mark();
        let draft = soxu_protocol::DraftSnapshot {
            target: session.target.clone(),
            session_id: session.session_id.clone(),
            text: text.to_owned(),
            chips: Vec::new(),
            generation,
            updated_at: Utc::now(),
        };
        client
            .rpc_ok(soxu_protocol::RpcCommand::SaveDraft(draft), "save draft")
            .await;
        client
            .wait_event_after(mark, "DraftSaved event", |event| {
                matches!(event, soxu_protocol::DaemonEvent::DraftSaved(saved)
                    if saved.session_id == session.session_id && saved.generation == generation)
            })
            .await;
    }
    let stale = soxu_protocol::DraftSnapshot {
        target: session.target.clone(),
        session_id: session.session_id.clone(),
        text: "过期草稿".to_owned(),
        chips: Vec::new(),
        generation: 1,
        updated_at: Utc::now(),
    };
    let outcome = client
        .rpc_outcome(soxu_protocol::RpcCommand::SaveDraft(stale))
        .await;
    let error = outcome_error(&outcome, "stale draft");
    assert_eq!(error.code, soxu_protocol::ErrorCode::Conflict);
    let stored_draft = must_some(
        must_ok(
            store.get_draft(&session.session_id),
            "query persisted draft",
        ),
        "draft persisted",
    );
    assert_eq!(stored_draft.generation, 2);
    assert_eq!(stored_draft.text, "草稿代次二");

    // 工作区归档与恢复：桌面投影与左栏列表同步更新。
    let archive_mark = client.event_mark();
    block_on_ok(
        client
            .rpc_ok(
                soxu_protocol::RpcCommand::ArchiveTarget {
                    target: soxu_protocol::SessionTarget::Workspace {
                        workspace_id: workspace.workspace_id.clone(),
                    },
                    archived: true,
                },
                "archive workspace",
            )
            .await
            .1,
        "archive workspace",
    );
    client
        .wait_event_after(archive_mark, "archived WorkspaceUpdated", |event| {
            matches!(event, soxu_protocol::DaemonEvent::WorkspaceUpdated(updated)
                if updated.workspace_id == workspace.workspace_id && updated.archived)
        })
        .await;
    assert!(
        client
            .snapshot()
            .workspaces
            .iter()
            .find(|item| item.workspace_id == workspace.workspace_id)
            .is_some_and(|item| item.archived)
    );
    let mut archived_expanded = expanded.clone();
    archived_expanded.insert("archived".to_owned());
    let rows = SidebarTree::build(
        Some(client.snapshot()),
        &archived_expanded,
        Some(workspace.workspace_id.as_str()),
        None,
    );
    assert!(rows.iter().any(|row| {
        matches!(&row.kind, SidebarRowKind::ArchivedWorkspace { workspace_id }
            if workspace_id == &workspace.workspace_id)
    }));

    let restore_mark = client.event_mark();
    block_on_ok(
        client
            .rpc_ok(
                soxu_protocol::RpcCommand::ArchiveTarget {
                    target: soxu_protocol::SessionTarget::Workspace {
                        workspace_id: workspace.workspace_id.clone(),
                    },
                    archived: false,
                },
                "restore workspace",
            )
            .await
            .1,
        "restore workspace",
    );
    client
        .wait_event_after(restore_mark, "restored WorkspaceUpdated", |event| {
            matches!(event, soxu_protocol::DaemonEvent::WorkspaceUpdated(updated)
                if updated.workspace_id == workspace.workspace_id && !updated.archived)
        })
        .await;
    assert!(
        client
            .snapshot()
            .workspaces
            .iter()
            .find(|item| item.workspace_id == workspace.workspace_id)
            .is_some_and(|item| !item.archived)
    );

    // 移除工作区：桌面选中对账清空悬空工作区，事件 SnapshotSynced 同步移除。
    let mut workbench = WorkbenchState::new();
    workbench.active_workspace = Some(workspace.workspace_id.clone());
    let forget_mark = client.event_mark();
    block_on_ok(
        client
            .rpc_ok(
                soxu_protocol::RpcCommand::ForgetWorkspace {
                    workspace_id: workspace.workspace_id.clone(),
                },
                "forget workspace",
            )
            .await
            .1,
        "forget workspace",
    );
    client
        .wait_event_after(forget_mark, "SnapshotSynced after forget", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SnapshotSynced(snapshot)
                if snapshot.workspaces.is_empty() && snapshot.projects.is_empty())
        })
        .await;
    assert!(client.snapshot().workspaces.is_empty());
    assert!(client.snapshot().projects.is_empty());
    assert!(
        client
            .snapshot()
            .sessions
            .iter()
            .any(|item| item.session_id == session.session_id),
        "workspace session row must be retained for audit"
    );
    let known: Vec<String> = client
        .snapshot()
        .workspaces
        .iter()
        .map(|item| item.workspace_id.clone())
        .collect();
    assert!(workbench.reconcile_workspaces(&known));
    assert_eq!(workbench.active_workspace(), None);

    // 重复移除返回 NotFound；SQLite 行已删除、会话记录保留。
    let outcome = client
        .rpc_outcome(soxu_protocol::RpcCommand::ForgetWorkspace {
            workspace_id: workspace.workspace_id.clone(),
        })
        .await;
    assert_eq!(
        outcome_error(&outcome, "forget workspace again").code,
        soxu_protocol::ErrorCode::NotFound
    );
    assert!(
        must_ok(
            store.get_workspace(&workspace.workspace_id),
            "query removed workspace"
        )
        .is_none()
    );
    assert!(
        must_ok(
            store.get_project(&workspace.project_id),
            "query removed project"
        )
        .is_none()
    );
    assert!(
        must_ok(
            store.get_session(&session.session_id),
            "query retained session"
        )
        .is_some()
    );
}

// ---------------------------------------------------------------------------
// 链路 2：回合 / 队列 / 停止 / 草稿与能力切换（真实 WS + SQLite + 桌面状态机）
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn session_turns_queue_and_capability_round_trip() {
    let daemon = TestDaemon::start(Vec::new());
    let mut client = DesktopClient::connect(daemon.endpoint()).await;

    let mark = client.event_mark();
    let chat = quick_chat_of_result(
        client
            .rpc_ok(
                create_quick_chat_command("G3A 回合对话"),
                "create quick chat",
            )
            .await
            .1,
        "create quick chat",
    );
    let session_event = client
        .wait_event_after(mark, "quick chat session event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SessionUpdated(updated)
                if matches!(&updated.target,
                    soxu_protocol::SessionTarget::QuickChat { chat_id } if chat_id == &chat.chat_id))
        })
        .await;
    let session = match session_event.payload {
        soxu_protocol::DaemonEvent::SessionUpdated(session) => session,
        other => panic!("expected session_updated, got {other:?}"),
    };
    let session_id = session.session_id.clone();

    // 首次 SubmitTurn：真实 Running + 用户消息落库 + 事件广播。
    let turn_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            desktop_commands::submit_turn(
                session_id.clone(),
                "第一轮指令".to_owned(),
                Vec::new(),
                ActiveTurnBehavior::Queue,
                None,
                None,
            ),
            "submit first turn",
        )
        .await;
    match result {
        soxu_protocol::RpcResultData::TurnSubmitted {
            lifecycle,
            queued_id,
            ..
        } => {
            assert_eq!(lifecycle, soxu_protocol::TurnLifecycleState::Running);
            assert_eq!(queued_id, None);
        }
        other => panic!("expected turn_submitted, got {other:?}"),
    }
    let message_event = client
        .wait_event_after(turn_mark, "first user message event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::TurnMessageUpserted(message)
                if message.session_id == session_id && message.text == "第一轮指令")
        })
        .await;
    let first_message = match message_event.payload {
        soxu_protocol::DaemonEvent::TurnMessageUpserted(message) => message,
        other => panic!("expected turn_message_upserted, got {other:?}"),
    };
    assert_eq!(first_message.role, soxu_protocol::TurnMessageRole::User);
    client
        .wait_event_after(turn_mark, "SessionUpdated Running", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SessionUpdated(updated)
                if updated.session_id == session_id
                    && updated.lifecycle == soxu_protocol::TurnLifecycleState::Running)
        })
        .await;
    let messages = must_ok(
        daemon.state().list_session_messages(&session_id),
        "list messages",
    );
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].text, "第一轮指令");

    // 运行中 Queue：返回 queued_id 且仅广播队列，不落消息。
    let queue_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            desktop_commands::submit_turn(
                session_id.clone(),
                "排队指令".to_owned(),
                Vec::new(),
                ActiveTurnBehavior::Queue,
                None,
                None,
            ),
            "queue second turn",
        )
        .await;
    let queue_id = match result {
        soxu_protocol::RpcResultData::TurnSubmitted { queued_id, .. } => {
            must_some(queued_id, "queued_id for running session")
        }
        other => panic!("expected turn_submitted, got {other:?}"),
    };
    client
        .wait_event_after(queue_mark, "QueueUpdated with queued item", |event| {
            matches!(event, soxu_protocol::DaemonEvent::QueueUpdated { session_id: sid, queued }
                if sid.as_str() == session_id.as_str()
                    && queued.iter().any(|item| item.queue_id == queue_id && item.text == "排队指令"))
        })
        .await;
    assert_eq!(
        must_ok(
            daemon.state().list_session_messages(&session_id),
            "list messages"
        )
        .len(),
        1
    );

    // PromoteQueuedTurn(Steer)：队列清空，消息落库并带纠偏徽标。
    let promote_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            desktop_commands::promote_queued_turn(
                session_id.clone(),
                queue_id.clone(),
                ActiveTurnBehavior::Steer,
            ),
            "promote queued turn",
        )
        .await;
    match result {
        soxu_protocol::RpcResultData::TurnSubmitted { queued_id, .. } => {
            assert_eq!(queued_id, None);
        }
        other => panic!("expected turn_submitted, got {other:?}"),
    }
    client
        .wait_event_after(promote_mark, "QueueUpdated empty after promote", |event| {
            matches!(event, soxu_protocol::DaemonEvent::QueueUpdated { session_id: sid, queued }
                if sid.as_str() == session_id.as_str() && queued.is_empty())
        })
        .await;
    client
        .wait_event_after(promote_mark, "promoted message event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::TurnMessageUpserted(message)
                if message.session_id == session_id && message.text == "排队指令")
        })
        .await;
    let messages = must_ok(
        daemon.state().list_session_messages(&session_id),
        "list messages",
    );
    assert_eq!(messages.len(), 2);
    let promoted = match messages.iter().find(|message| message.text == "排队指令") {
        Some(message) => message,
        None => panic!("promoted message missing"),
    };
    assert!(
        promoted
            .steer_badge
            .as_deref()
            .is_some_and(|badge| badge.contains("已注入")),
        "steer badge missing: {:?}",
        promoted.steer_badge
    );

    // 第三条排队后取消。
    let cancel_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            desktop_commands::submit_turn(
                session_id.clone(),
                "待取消指令".to_owned(),
                Vec::new(),
                ActiveTurnBehavior::Queue,
                None,
                None,
            ),
            "queue third turn",
        )
        .await;
    let cancel_queue_id = match result {
        soxu_protocol::RpcResultData::TurnSubmitted { queued_id, .. } => {
            must_some(queued_id, "queued_id for third turn")
        }
        other => panic!("expected turn_submitted, got {other:?}"),
    };
    client
        .wait_event_after(cancel_mark, "QueueUpdated before cancel", |event| {
            matches!(event, soxu_protocol::DaemonEvent::QueueUpdated { session_id: sid, queued }
                if sid.as_str() == session_id.as_str() && queued.iter().any(|item| item.queue_id == cancel_queue_id))
        })
        .await;
    block_on_ok(
        client
            .rpc_ok(
                desktop_commands::cancel_queued_turn(session_id.clone(), cancel_queue_id),
                "cancel queued turn",
            )
            .await
            .1,
        "cancel queued turn",
    );
    client
        .wait_event_after(cancel_mark, "QueueUpdated empty after cancel", |event| {
            matches!(event, soxu_protocol::DaemonEvent::QueueUpdated { session_id: sid, queued }
                if sid.as_str() == session_id.as_str() && queued.is_empty())
        })
        .await;
    assert_eq!(
        must_ok(
            daemon.state().list_session_messages(&session_id),
            "list messages"
        )
        .len(),
        2
    );

    // StopTurn → Idle / Done 并落库。
    let stop_mark = client.event_mark();
    block_on_ok(
        client
            .rpc_ok(desktop_commands::stop_turn(session_id.clone()), "stop turn")
            .await
            .1,
        "stop turn",
    );
    client
        .wait_event_after(stop_mark, "SessionUpdated Idle", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SessionUpdated(updated)
                if updated.session_id == session_id
                    && updated.lifecycle == soxu_protocol::TurnLifecycleState::Idle)
        })
        .await;
    let store = open_store(&daemon.data_dir_path());
    let stopped_session = must_some(
        must_ok(store.get_session(&session_id), "query stopped session"),
        "session persisted",
    );
    assert_eq!(
        stopped_session.lifecycle,
        soxu_protocol::TurnLifecycleState::Idle
    );
    assert_eq!(stopped_session.bucket, soxu_protocol::WorkspaceBucket::Done);

    // 草稿代次竞争：gen1/gen2 递增接受，过期 gen1 被 Conflict 拒绝且 DB 保留 gen2。
    for (generation, text) in [(1u64, "链路二草稿一"), (2u64, "链路二草稿二")] {
        let draft_mark = client.event_mark();
        let draft = soxu_protocol::DraftSnapshot {
            target: session.target.clone(),
            session_id: session_id.clone(),
            text: text.to_owned(),
            chips: Vec::new(),
            generation,
            updated_at: Utc::now(),
        };
        block_on_ok(
            client
                .rpc_ok(
                    soxu_protocol::RpcCommand::SaveDraft(draft),
                    "save chain2 draft",
                )
                .await
                .1,
            "save chain2 draft",
        );
        client
            .wait_event_after(draft_mark, "DraftSaved chain2 event", |event| {
                matches!(event, soxu_protocol::DaemonEvent::DraftSaved(saved)
                    if saved.session_id == session_id && saved.generation == generation)
            })
            .await;
    }
    let stale_draft = soxu_protocol::DraftSnapshot {
        target: session.target.clone(),
        session_id: session_id.clone(),
        text: "链路二过期草稿".to_owned(),
        chips: Vec::new(),
        generation: 1,
        updated_at: Utc::now(),
    };
    let stale_outcome = client
        .rpc_outcome(soxu_protocol::RpcCommand::SaveDraft(stale_draft))
        .await;
    assert_eq!(
        outcome_error(&stale_outcome, "stale chain2 draft").code,
        soxu_protocol::ErrorCode::Conflict
    );
    let persisted_draft = must_some(
        must_ok(store.get_draft(&session_id), "query chain2 draft"),
        "chain2 draft persisted",
    );
    assert_eq!(persisted_draft.generation, 2);
    assert_eq!(persisted_draft.text, "链路二草稿二");

    // 能力切换（兼容组合，无 lost_controls）。
    let switch_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            desktop_commands::switch_session_capabilities(
                session_id.clone(),
                "claude".to_owned(),
                "group/claude-opus-5.5".to_owned(),
                soxu_protocol::PermissionLevel::Ask,
                Some(soxu_protocol::ThinkingEffort::High),
                ActiveTurnBehavior::Queue,
            ),
            "switch to compatible capabilities",
        )
        .await;
    match result {
        soxu_protocol::RpcResultData::CapabilitiesSwitched {
            session: switched,
            lost_controls,
        } => {
            assert!(lost_controls.is_empty(), "{lost_controls:?}");
            assert_eq!(switched.agent_id, "claude");
            assert_eq!(switched.model_id, "group/claude-opus-5.5");
            assert_eq!(switched.permission, soxu_protocol::PermissionLevel::Ask);
            assert_eq!(switched.thinking, Some(soxu_protocol::ThinkingEffort::High));
        }
        other => panic!("expected capabilities_switched, got {other:?}"),
    }
    assert!(
        !client
            .event_log
            .iter()
            .skip(switch_mark)
            .any(|envelope| matches!(
                envelope.payload,
                soxu_protocol::DaemonEvent::CapabilitiesLostControls { .. }
            )),
        "compatible switch must not emit lost-control notices"
    );

    // 能力切换（失效组合）：4 类 lost_controls 全部回退，响应/事件/SQLite 一致。
    let bad_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            desktop_commands::switch_session_capabilities(
                session_id.clone(),
                "qwen".to_owned(),
                "group/claude-opus-5.5".to_owned(),
                soxu_protocol::PermissionLevel::FullAccess,
                Some(soxu_protocol::ThinkingEffort::High),
                ActiveTurnBehavior::Steer,
            ),
            "switch to incompatible capabilities",
        )
        .await;
    let switched_session = match result {
        soxu_protocol::RpcResultData::CapabilitiesSwitched {
            session: switched,
            lost_controls,
        } => {
            let fields: BTreeSet<&str> = lost_controls
                .iter()
                .map(|notice| notice.field.as_str())
                .collect();
            assert_eq!(
                fields,
                BTreeSet::from(["behavior", "model", "permission", "thinking"])
            );
            assert_eq!(switched.agent_id, "qwen");
            assert_eq!(switched.model_id, "auto/deepseek-v4.1-flash-1017");
            assert_eq!(switched.permission, soxu_protocol::PermissionLevel::Ask);
            assert_eq!(switched.thinking, None);
            switched
        }
        other => panic!("expected capabilities_switched, got {other:?}"),
    };
    client
        .wait_event_after(bad_mark, "SessionUpdated qwen", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SessionUpdated(updated)
                if updated.session_id == session_id && updated.agent_id == "qwen")
        })
        .await;
    let lost_event = client
        .wait_event_after(bad_mark, "CapabilitiesLostControls event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::CapabilitiesLostControls { session_id: sid, notices }
                if sid.as_str() == session_id.as_str() && notices.len() == 4)
        })
        .await;
    match lost_event.payload {
        soxu_protocol::DaemonEvent::CapabilitiesLostControls { notices, .. } => {
            assert!(notices.iter().all(|notice| {
                !notice.previous_value.is_empty()
                    && !notice.fallback_value.is_empty()
                    && !notice.reason_zh.is_empty()
            }));
        }
        other => panic!("expected capabilities_lost_controls, got {other:?}"),
    }
    let persisted = must_some(
        must_ok(store.get_session(&session_id), "query switched session"),
        "switched session persisted",
    );
    assert_eq!(persisted.agent_id, "qwen");
    assert_eq!(persisted.model_id, switched_session.model_id);
    assert_eq!(persisted.permission, soxu_protocol::PermissionLevel::Ask);
    assert_eq!(persisted.thinking, None);
    assert_eq!(
        must_ok(
            daemon.state().list_session_messages(&session_id),
            "list messages"
        )
        .len(),
        2
    );

    // 桌面端内存状态机消费真实事件：时间线行含两轮用户消息；投影会话计数为 1。
    let timeline = client.runtime.timeline_snapshot(&session_id);
    let row_titles: Vec<&str> = timeline
        .rows()
        .iter()
        .map(|row| row.title.as_str())
        .collect();
    assert!(row_titles.contains(&"第一轮指令"), "{row_titles:?}");
    assert!(row_titles.contains(&"排队指令"), "{row_titles:?}");
    assert_eq!(client.projection.counts().sessions, 1);
    assert_eq!(client.projection.counts().pending_approvals, 0);
}

// ---------------------------------------------------------------------------
// 链路 3（核心）：审批与结构化提问在真实 DaemonState / SQLite / 桌面状态机闭环
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approval_and_user_input_round_trip() {
    let daemon = TestDaemon::start(Vec::new());
    let mut client = DesktopClient::connect(daemon.endpoint()).await;
    let chat_mark = client.event_mark();
    let chat = quick_chat_of_result(
        client
            .rpc_ok(
                create_quick_chat_command("G3A 审批对话"),
                "create quick chat",
            )
            .await
            .1,
        "create quick chat",
    );
    let session_event = client
        .wait_event_after(chat_mark, "quick chat session event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SessionUpdated(updated)
                if matches!(&updated.target,
                    soxu_protocol::SessionTarget::QuickChat { chat_id } if chat_id == &chat.chat_id))
        })
        .await;
    let session = match session_event.payload {
        soxu_protocol::DaemonEvent::SessionUpdated(session) => session,
        other => panic!("expected session_updated, got {other:?}"),
    };

    // 审批 A1：ApproveOnce。
    let approval_mark = client.event_mark();
    let stored = must_ok(
        daemon.state().register_pending_approval(approval_fixture(
            "appr_g3a_core_allow",
            &session,
            "cargo test -p soxu-core",
        )),
        "register approval allow",
    );
    assert!(!stored.high_risk);
    assert!(stored.allow_session_permitted);
    client
        .wait_event_after(approval_mark, "ApprovalRequested allow", |event| {
            matches!(event, soxu_protocol::DaemonEvent::ApprovalRequested(approval)
                if approval.approval_id == "appr_g3a_core_allow")
        })
        .await;
    assert!(
        client
            .runtime
            .pending_approval("appr_g3a_core_allow")
            .is_some(),
        "desktop runtime must hold pending approval"
    );
    assert_eq!(client.projection.counts().pending_approvals, 1);

    let resolve_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            desktop_commands::resolve_approval(
                "appr_g3a_core_allow".to_owned(),
                ApprovalResolutionKind::ApproveOnce,
                None,
            ),
            "resolve approval allow",
        )
        .await;
    let audit = match result {
        soxu_protocol::RpcResultData::ApprovalResolved(audit) => audit,
        other => panic!("expected approval_resolved, got {other:?}"),
    };
    assert_eq!(audit.resolution, ApprovalResolutionKind::ApproveOnce);
    assert_eq!(audit.resolved_by, "soxu-desktop");
    assert_eq!(audit.guidance_note, None);
    client
        .wait_event_after(resolve_mark, "ApprovalResolved allow event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::ApprovalResolved { approval_id, session_id, .. }
                if approval_id == "appr_g3a_core_allow" && session_id == &session.session_id)
        })
        .await;
    assert!(
        client.snapshot().pending_approvals.is_empty(),
        "projected pending approvals must clear"
    );
    assert_eq!(client.projection.counts().pending_approvals, 0);
    assert!(
        client
            .runtime
            .pending_approval("appr_g3a_core_allow")
            .is_none()
    );

    // SQLite 已持久化 ApprovalAuditRecord。
    let store = open_store(&daemon.data_dir_path());
    let persisted_allow = must_some(
        must_ok(
            store.get_approval("appr_g3a_core_allow"),
            "query persisted approval allow",
        ),
        "approval allow persisted",
    );
    let persisted_audit = must_some(persisted_allow.audit, "approval allow audit");
    assert_eq!(
        persisted_audit.resolution,
        ApprovalResolutionKind::ApproveOnce
    );
    assert_eq!(persisted_audit.resolved_by, "soxu-desktop");

    // 重复审批同一 ID：真实服务端 Conflict，不新增事件、不覆盖已决审计。
    let latest_before = must_ok(daemon.state().latest_seq(), "latest seq before duplicate");
    let duplicate_mark = client.event_mark();
    let outcome = client
        .rpc_outcome(desktop_commands::resolve_approval(
            "appr_g3a_core_allow".to_owned(),
            ApprovalResolutionKind::ApproveOnce,
            None,
        ))
        .await;
    let duplicate_error = outcome_error(&outcome, "duplicate approval conflict");
    assert_eq!(duplicate_error.code, soxu_protocol::ErrorCode::Conflict);
    assert!(
        duplicate_error.summary_zh.contains("已被其他终端处理"),
        "{}",
        duplicate_error.summary_zh
    );
    assert!(
        duplicate_error.remediation_zh.contains("soxu-desktop"),
        "{}",
        duplicate_error.remediation_zh
    );
    assert_eq!(
        must_ok(daemon.state().latest_seq(), "latest seq after duplicate"),
        latest_before,
        "duplicate approval must not emit new events"
    );
    assert!(
        !client
            .event_log
            .iter()
            .skip(duplicate_mark)
            .any(|envelope| matches!(
                envelope.payload,
                soxu_protocol::DaemonEvent::ApprovalResolved { ref approval_id, .. }
                    if approval_id == "appr_g3a_core_allow"
            )),
        "duplicate approval must not broadcast ApprovalResolved"
    );
    assert_eq!(
        must_some(
            must_ok(
                store.get_approval("appr_g3a_core_allow"),
                "requery approval allow",
            ),
            "approval allow persisted after duplicate",
        )
        .audit,
        Some(persisted_audit)
    );

    // 审批 A2：RejectWithGuidance。
    let reject_mark = client.event_mark();
    must_ok(
        daemon.state().register_pending_approval(approval_fixture(
            "appr_g3a_core_reject",
            &session,
            "cargo build -p soxu-core",
        )),
        "register approval reject",
    );
    client
        .wait_event_after(reject_mark, "ApprovalRequested reject", |event| {
            matches!(event, soxu_protocol::DaemonEvent::ApprovalRequested(approval)
                if approval.approval_id == "appr_g3a_core_reject")
        })
        .await;
    let reject_resolve_mark = client.event_mark();
    let (_, result) = client
        .rpc_ok(
            desktop_commands::resolve_approval(
                "appr_g3a_core_reject".to_owned(),
                ApprovalResolutionKind::RejectWithGuidance,
                Some("改用只读命令".to_owned()),
            ),
            "resolve approval reject",
        )
        .await;
    match result {
        soxu_protocol::RpcResultData::ApprovalResolved(audit) => {
            assert_eq!(audit.resolution, ApprovalResolutionKind::RejectWithGuidance);
            assert_eq!(audit.guidance_note.as_deref(), Some("改用只读命令"));
        }
        other => panic!("expected approval_resolved, got {other:?}"),
    }
    client
        .wait_event_after(reject_resolve_mark, "ApprovalResolved reject event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::ApprovalResolved { approval_id, audit, .. }
                if approval_id == "appr_g3a_core_reject"
                    && audit.guidance_note.as_deref() == Some("改用只读命令"))
        })
        .await;
    let persisted_reject = must_some(
        must_ok(
            store.get_approval("appr_g3a_core_reject"),
            "query persisted approval reject",
        ),
        "approval reject persisted",
    );
    assert_eq!(
        must_some(persisted_reject.audit, "approval reject audit").resolution,
        ApprovalResolutionKind::RejectWithGuidance
    );

    // 结构化提问卡：内存写入 + WS 广播 + 提交 + 重复提交 NotFound。
    let ask_mark = client.event_mark();
    must_ok(
        daemon
            .state()
            .register_pending_user_input(ask_fixture("ask_g3a_core", &session.session_id)),
        "register user input",
    );
    client
        .wait_event_after(ask_mark, "UserInputRequested event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::UserInputRequested(input)
                if input.request_id == "ask_g3a_core")
        })
        .await;
    assert!(client.runtime.pending_input("ask_g3a_core").is_some());
    assert!(
        client
            .snapshot()
            .pending_inputs
            .iter()
            .any(|input| input.request_id == "ask_g3a_core")
    );
    assert!(
        must_ok(daemon.state().snapshot(), "daemon snapshot ask pending")
            .pending_inputs
            .iter()
            .any(|input| input.request_id == "ask_g3a_core"),
        "pending input must be visible in authoritative daemon snapshot"
    );

    let answer = soxu_protocol::PendingUserInputAnswer {
        request_id: "ask_g3a_core".to_owned(),
        answers: vec![soxu_protocol::PendingUserInputAnswerItem {
            question_id: "q-choice".to_owned(),
            selected_option_ids: vec!["opt-temp".to_owned()],
            custom_note: Some("补充说明".to_owned()),
        }],
        submitted_at: Utc::now(),
    };
    let submit_mark = client.event_mark();
    block_on_ok(
        client
            .rpc_ok(
                desktop_commands::submit_user_input(answer.clone()),
                "submit user input",
            )
            .await
            .1,
        "submit user input",
    );
    client
        .wait_event_after(submit_mark, "UserInputSubmitted event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::UserInputSubmitted(submitted)
                if submitted.request_id == "ask_g3a_core"
                    && *submitted == answer)
        })
        .await;
    assert!(client.snapshot().pending_inputs.is_empty());
    assert!(client.runtime.pending_input("ask_g3a_core").is_none());
    assert!(
        must_ok(daemon.state().snapshot(), "daemon snapshot ask submitted")
            .pending_inputs
            .is_empty()
    );

    let seq_before_duplicate = must_ok(
        daemon.state().latest_seq(),
        "latest seq before duplicate ask",
    );
    let outcome = client
        .rpc_outcome(desktop_commands::submit_user_input(answer))
        .await;
    assert_eq!(
        outcome_error(&outcome, "duplicate user input").code,
        soxu_protocol::ErrorCode::NotFound
    );
    assert_eq!(
        must_ok(
            daemon.state().latest_seq(),
            "latest seq after duplicate ask"
        ),
        seq_before_duplicate,
        "duplicate user input must not emit events"
    );

    // 配对设备事件同样必须由生产 snapshot_events::apply 折叠进 StateSnapshot：真实守护进程
    // 配对认领/吊销覆盖 paired_devices 的插入与更新，并与服务端权威快照逐字段核对。
    let (_, offer_result) = client
        .rpc_ok(
            soxu_protocol::RpcCommand::CreatePairingOffer {
                transport: soxu_protocol::PairingTransportMode::LanDirect,
            },
            "create pairing offer",
        )
        .await;
    let pairing_offer = match offer_result {
        soxu_protocol::RpcResultData::PairingOfferCreated { offer, .. } => offer,
        other => panic!("expected pairing_offer_created, got {other:?}"),
    };
    let claim_mark = client.event_mark();
    let (_, claim_result) = client
        .rpc_ok(
            soxu_protocol::RpcCommand::ClaimPairing(soxu_protocol::ClaimPairingRequest {
                device_name: "G3A 远端设备".to_owned(),
                platform: "windows".to_owned(),
                credential: soxu_protocol::PairingCredentialInput::OfferToken(
                    pairing_offer.one_time_token,
                ),
            }),
            "claim pairing",
        )
        .await;
    let claimed_device_id = match claim_result {
        soxu_protocol::RpcResultData::PairingClaimed(response) => response.device_id,
        other => panic!("expected pairing_claimed, got {other:?}"),
    };
    client
        .wait_event_after(claim_mark, "PairingDeviceUpdated claimed", |event| {
            matches!(event, soxu_protocol::DaemonEvent::PairingDeviceUpdated(device)
                if device.device_id == claimed_device_id && !device.revoked)
        })
        .await;
    assert!(
        client
            .snapshot()
            .paired_devices
            .iter()
            .any(|device| device.device_id == claimed_device_id && !device.revoked),
        "production snapshot fold must project claimed paired device"
    );

    let revoke_mark = client.event_mark();
    block_on_ok(
        client
            .rpc_ok(
                soxu_protocol::RpcCommand::RevokePairedDevice {
                    device_id: claimed_device_id.clone(),
                },
                "revoke paired device",
            )
            .await
            .1,
        "revoke paired device",
    );
    client
        .wait_event_after(revoke_mark, "PairingDeviceUpdated revoked", |event| {
            matches!(event, soxu_protocol::DaemonEvent::PairingDeviceUpdated(device)
                if device.device_id == claimed_device_id && device.revoked)
        })
        .await;
    assert!(
        client
            .snapshot()
            .paired_devices
            .iter()
            .any(|device| device.device_id == claimed_device_id && device.revoked),
        "production snapshot fold must overwrite paired device on revoke"
    );

    // 桌面投影与服务端权威快照一致（含 paired_devices 折叠结果）。
    let remote = must_ok(daemon.state().snapshot(), "authoritative daemon snapshot");
    assert_snapshots_equal(client.snapshot(), &remote, "chain3 core projection");
}

// ---------------------------------------------------------------------------
// 链路 3（GPUI 壳层）：父进程通过 Command::env 启动独立子进程运行真实壳层场景
// ---------------------------------------------------------------------------

#[gpui::test]
fn g3a_child_shell_real_daemon_updates(cx: &mut gpui::TestAppContext) {
    if std::env::var_os("SOXU_G3A_E2E_CHILD").is_none() {
        return;
    }
    shell::run_child_workbench_scenario(cx);
}

static CHILD_SPAWN_LOCK: StdMutex<()> = StdMutex::new(());

struct ChildProcessGuard {
    child: Option<std::process::Child>,
}

impl ChildProcessGuard {
    fn new(child: std::process::Child) -> Self {
        Self { child: Some(child) }
    }

    fn wait_with_budget(&mut self, budget: Duration, _label: &str) -> Option<ExitStatus> {
        let deadline = Instant::now() + budget;
        loop {
            let child = self.child.as_mut()?;
            match child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(error) => panic!("{_label}: try_wait failed: {error}"),
            }
        }
    }
}

impl Drop for ChildProcessGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct ChildOutput {
    status: Option<ExitStatus>,
    stdout: String,
    stderr: String,
}

fn run_child_process(mut command: Command, budget: Duration, label: &str) -> ChildOutput {
    let child = must_ok(command.spawn(), "spawn child test process");
    let mut guard = ChildProcessGuard::new(child);
    let status = guard.wait_with_budget(budget, label);
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut child) = guard.child.take() {
        if let Some(mut out) = child.stdout.take() {
            let _ = out.read_to_string(&mut stdout);
        }
        if let Some(mut err) = child.stderr.take() {
            let _ = err.read_to_string(&mut stderr);
        }
        let _ = child.wait();
    }
    ChildOutput {
        status,
        stdout,
        stderr,
    }
}

#[test]
fn shell_gpui_real_daemon_converges_and_rolls_back_conflict() {
    let _spawn_lock = match CHILD_SPAWN_LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let app_root = must_ok(TempDir::new(), "create isolated preview appdata dir");
    let app_root_path = app_root.path().to_path_buf();
    let soxu_dir = app_root_path.join("Soxu");
    must_ok(
        std::fs::create_dir_all(&soxu_dir),
        "create isolated Soxu appdata dir",
    );
    must_ok(
        std::fs::write(
            soxu_dir.join("onboarding.json"),
            br#"{"version":1,"completed":true}"#,
        ),
        "mark onboarding completed in isolated appdata",
    );
    for child in ["localappdata", "home", "xdg", "tmp"] {
        must_ok(
            std::fs::create_dir_all(app_root_path.join(child)),
            "create isolated child env dir",
        );
    }

    let daemon = TestDaemon::start(Vec::new());
    let chat = quick_chat_of_result(
        daemon.direct_ok(
            create_quick_chat_command("G3A 壳层对话"),
            "setup quick chat",
        ),
        "setup quick chat",
    );
    let snapshot = must_ok(daemon.state().snapshot(), "daemon snapshot for shell setup");
    let session = quick_chat_session(&snapshot, &chat.chat_id);

    for approval_id in [
        shell::UI_APPROVAL_APPROVE_ID,
        shell::UI_APPROVAL_REJECT_ID,
        shell::UI_APPROVAL_DUP_ID,
    ] {
        let stored = must_ok(
            daemon.state().register_pending_approval(approval_fixture(
                approval_id,
                &session,
                "cargo test -p soxu-core",
            )),
            "register shell approval fixture",
        );
        assert!(!stored.high_risk, "{approval_id} should be routine");
    }
    must_ok(
        daemon
            .state()
            .register_pending_user_input(ask_fixture(shell::UI_ASK_ID, &session.session_id)),
        "register shell ask fixture",
    );

    let exe = must_ok(std::env::current_exe(), "current test executable");
    let mut command = Command::new(exe);
    command
        .args([
            "--exact",
            "g3a_child_shell_real_daemon_updates",
            "--nocapture",
        ])
        .env("SOXU_G3A_E2E_CHILD", "1")
        .env("SOXU_DAEMON_ADDR", daemon.addr().to_string())
        .env("SOXU_PREVIEW_APPDATA", &app_root_path)
        .env("LOCALAPPDATA", app_root_path.join("localappdata"))
        .env("HOME", app_root_path.join("home"))
        .env("XDG_DATA_HOME", app_root_path.join("xdg"))
        .env("TEMP", app_root_path.join("tmp"))
        .env("TMP", app_root_path.join("tmp"))
        .env("TMPDIR", app_root_path.join("tmp"))
        .env_remove("SOXU_DAEMON_FEATURES")
        .env_remove("SOXU_PTY_SHELL")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = run_child_process(command, TEST_BUDGET, "child gpui shell scenario");
    let stdout = &output.stdout;
    let stderr = &output.stderr;
    let status = match output.status {
        Some(status) => status,
        None => panic!(
            "child gpui shell scenario exceeded budget\nstdout:\n{stdout}\nstderr:\n{stderr}"
        ),
    };
    assert!(
        status.success() && stdout.contains("1 passed"),
        "child gpui shell test failed: status={status:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    // 服务端最终状态与 SQLite 审计记录。
    let final_snapshot = must_ok(daemon.state().snapshot(), "final daemon snapshot");
    assert!(final_snapshot.pending_approvals.is_empty());
    assert!(final_snapshot.pending_inputs.is_empty());
    let store = open_store(&daemon.data_dir_path());

    let allow = must_some(
        must_ok(
            store.get_approval(shell::UI_APPROVAL_APPROVE_ID),
            "query shell approval allow",
        ),
        "shell approval allow persisted",
    );
    let allow_audit = must_some(allow.audit, "shell approval allow audit");
    assert_eq!(allow_audit.resolution, ApprovalResolutionKind::ApproveOnce);
    assert_eq!(allow_audit.resolved_by, "soxu-desktop");

    let reject = must_some(
        must_ok(
            store.get_approval(shell::UI_APPROVAL_REJECT_ID),
            "query shell approval reject",
        ),
        "shell approval reject persisted",
    );
    let reject_audit = must_some(reject.audit, "shell approval reject audit");
    assert_eq!(
        reject_audit.resolution,
        ApprovalResolutionKind::RejectWithGuidance
    );
    assert_eq!(
        reject_audit.guidance_note.as_deref(),
        Some(shell::UI_REJECT_GUIDANCE)
    );
    assert_eq!(reject_audit.resolved_by, "soxu-desktop");

    let duplicated = must_some(
        must_ok(
            store.get_approval(shell::UI_APPROVAL_DUP_ID),
            "query shell approval dup",
        ),
        "shell approval dup persisted",
    );
    let dup_audit = must_some(duplicated.audit, "shell approval dup audit");
    assert_eq!(dup_audit.resolution, ApprovalResolutionKind::ApproveOnce);
    assert_eq!(
        dup_audit.resolved_by, "remote-terminal",
        "duplicate approval from shell must not overwrite first resolver"
    );

    // 服务端事件日志：每个审批 ID 恰好一次 ApprovalResolved，提问恰好一次 UserInputSubmitted。
    let events_result = must_ok(
        daemon.state().catch_up_events(0, 500),
        "read daemon event log for assertions",
    );
    let events = match events_result {
        soxu_protocol::RpcResultData::Events { events, .. } => events,
        other => panic!("expected events page, got {other:?}"),
    };
    let resolved_count = |approval_id: &str| -> usize {
        events
            .iter()
            .filter(|envelope| {
                matches!(&envelope.payload,
                    soxu_protocol::DaemonEvent::ApprovalResolved { approval_id: id, .. }
                        if id == approval_id)
            })
            .count()
    };
    assert_eq!(resolved_count(shell::UI_APPROVAL_APPROVE_ID), 1);
    assert_eq!(resolved_count(shell::UI_APPROVAL_REJECT_ID), 1);
    assert_eq!(resolved_count(shell::UI_APPROVAL_DUP_ID), 1);
    let submitted_answers: Vec<&soxu_protocol::PendingUserInputAnswer> = events
        .iter()
        .filter_map(|envelope| match &envelope.payload {
            soxu_protocol::DaemonEvent::UserInputSubmitted(answer)
                if answer.request_id == shell::UI_ASK_ID =>
            {
                Some(answer)
            }
            _ => None,
        })
        .collect();
    assert_eq!(submitted_answers.len(), 1);
    assert_eq!(submitted_answers[0].answers.len(), 1);
    assert_eq!(
        submitted_answers[0].answers[0].selected_option_ids,
        vec!["opt-temp".to_owned()]
    );
}

// ---------------------------------------------------------------------------
// 链路 4（受管脚本）：真实子进程短/长脚本 + 桌面 ScriptsState
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn managed_scripts_real_child_round_trip() {
    // 独占临时目录守卫先于仓库/守护进程声明，确保兜底清理发生在任一子进程退出之后。
    let stub = StubProgramGuard::new();
    let repo_dir = must_ok(TempDir::new(), "create script repo dir");
    let repo = init_git_repo(&repo_dir);
    write_script_manifest(
        &repo,
        &[
            script_entry(&stub, "g3a-short", "G3A 短脚本", SHORT_SCRIPT_HELPER),
            script_entry(&stub, "g3a-long", "G3A 长脚本", LONG_SCRIPT_HELPER),
        ],
    );
    let daemon = TestDaemon::start(vec![
        soxu_protocol::DaemonFeature::WorkspaceRegistry,
        soxu_protocol::DaemonFeature::ManagedScripts,
    ]);
    let mut client = DesktopClient::connect(daemon.endpoint()).await;
    let workspace = opened_workspace(
        client
            .rpc_ok(open_workspace_command(&repo, None), "open script workspace")
            .await
            .1,
        "open script workspace",
    );
    let workspace_id = workspace.workspace_id.clone();
    let mut guard = CleanupGuard::new(Arc::clone(daemon.state()));
    guard.hold_stub(stub);

    // ListScripts → ScriptsState 清单回填。
    let mut scripts = ScriptsState::default();
    let list_id = must_ok(
        client.request(list_scripts_command(&workspace_id)),
        "enqueue ListScripts",
    );
    scripts.begin_list(Some(list_id.clone()));
    let outcome = client.wait_outcome(&list_id).await;
    let result = outcome_result(outcome, "ListScripts");
    match result {
        soxu_protocol::RpcResultData::ManagedScript(
            soxu_protocol::ScriptCommandResult::Listed(listing),
        ) => {
            assert_eq!(listing.manifest_file, "paseo.json");
            assert_eq!(listing.scripts.len(), 2);
            assert_eq!(listing.scripts[0].script_id.as_str(), "g3a-short");
            assert_eq!(listing.scripts[1].script_id.as_str(), "g3a-long");
            assert!(scripts.apply_listing(&list_id, &listing));
        }
        other => panic!("expected Listed, got {other:?}"),
    }
    assert_eq!(scripts.load, ScriptsLoadState::Ready);

    // 短脚本：真实子进程打印 token 并写出标记文件，桌面 ScriptsState 收敛到 Exited + exit_code 0。
    let start = scripts.request_start(0, Utc::now());
    assert!(
        matches!(&start, StartDecision::Start { script_id } if script_id == "g3a-short"),
        "unexpected start decision: {start:?}"
    );
    assert!(
        scripts.entries[0]
            .run
            .as_ref()
            .is_some_and(|run| run.optimistic)
    );
    let short_mark = client.event_mark();
    let run_request = must_ok(
        client.request(run_script_command(&workspace_id, "g3a-short")),
        "enqueue RunScript short",
    );
    let outcome = client.wait_outcome(&run_request).await;
    let accepted = match outcome_result(outcome, "RunScript short") {
        soxu_protocol::RpcResultData::ManagedScript(
            soxu_protocol::ScriptCommandResult::Accepted(snapshot),
        ) => snapshot,
        other => panic!("expected Accepted, got {other:?}"),
    };
    let short_run_id = accepted.run_id.clone();
    guard.track_run(short_run_id.clone());
    assert_eq!(accepted.workspace_id, workspace_id);
    assert!(scripts.apply_run(&accepted));
    let short_exited = client
        .wait_event_after(short_mark, "short script Exited event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::ScriptLifecycleChanged(lifecycle)
                if lifecycle.run.run_id == short_run_id
                    && lifecycle.phase == soxu_protocol::ScriptLifecyclePhase::Exited
                    && lifecycle.run.state == soxu_protocol::ScriptRunState::Exited)
        })
        .await;
    match short_exited.payload {
        soxu_protocol::DaemonEvent::ScriptLifecycleChanged(lifecycle) => {
            assert_eq!(lifecycle.run.exit_code, Some(0));
        }
        other => panic!("expected script_lifecycle_changed, got {other:?}"),
    }
    for envelope in client.event_log.iter().skip(short_mark) {
        if let soxu_protocol::DaemonEvent::ScriptLifecycleChanged(lifecycle) = &envelope.payload
            && lifecycle.run.run_id == short_run_id
        {
            let _ = scripts.apply_event(lifecycle);
        }
    }
    let short_view = must_some(scripts.entries[0].run.clone(), "short script run view");
    assert!(!short_view.optimistic);
    assert_eq!(short_view.run_id, short_run_id);
    assert_eq!(short_view.state, soxu_protocol::ScriptRunState::Exited);
    assert_eq!(short_view.exit_code, Some(0));
    let details = ScriptsState::run_details(&scripts.entries[0]);
    assert!(
        details.iter().any(|text| text.contains("退出码 0")),
        "exit code detail missing: {details:?}"
    );
    let marker = must_ok(
        std::fs::read_to_string(repo.join(SCRIPT_MARKER_FILE)),
        "read short script marker file",
    );
    assert_eq!(
        marker, SCRIPT_TOKEN,
        "real child marker file token mismatch"
    );

    // 长脚本：真实循环运行 → Started 事件后经 StopScript(force) 中断并收敛 Cancelled。
    let start = scripts.request_start(1, Utc::now());
    assert!(
        matches!(&start, StartDecision::Start { script_id } if script_id == "g3a-long"),
        "unexpected long start decision: {start:?}"
    );
    let long_mark = client.event_mark();
    let long_request = must_ok(
        client.request(run_script_command(&workspace_id, "g3a-long")),
        "enqueue RunScript long",
    );
    let outcome = client.wait_outcome(&long_request).await;
    let accepted = match outcome_result(outcome, "RunScript long") {
        soxu_protocol::RpcResultData::ManagedScript(
            soxu_protocol::ScriptCommandResult::Accepted(snapshot),
        ) => snapshot,
        other => panic!("expected Accepted, got {other:?}"),
    };
    let long_run_id = accepted.run_id.clone();
    guard.track_run(long_run_id.clone());
    assert!(scripts.apply_run(&accepted));
    client
        .wait_event_after(long_mark, "long script Started event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::ScriptLifecycleChanged(lifecycle)
                if lifecycle.run.run_id == long_run_id
                    && lifecycle.phase == soxu_protocol::ScriptLifecyclePhase::Started
                    && lifecycle.run.state == soxu_protocol::ScriptRunState::Running)
        })
        .await;
    let stop_decision = scripts.request_force_stop(1);
    assert_eq!(stop_decision, StopDecision::NeedsConfirm);
    let confirmed_run = must_some(scripts.confirm_force_stop(), "confirm force stop");
    assert_eq!(confirmed_run, long_run_id);
    let (_, stop_result) = client
        .rpc_ok(stop_script_command(&long_run_id, true), "stop long script")
        .await;
    match stop_result {
        soxu_protocol::RpcResultData::ManagedScript(
            soxu_protocol::ScriptCommandResult::Snapshot(snapshot),
        ) => {
            assert_eq!(snapshot.run_id, long_run_id);
            assert!(
                matches!(
                    snapshot.state,
                    soxu_protocol::ScriptRunState::Stopping
                        | soxu_protocol::ScriptRunState::Cancelled
                ),
                "unexpected stop snapshot state: {:?}",
                snapshot.state
            );
        }
        other => panic!("expected stop snapshot, got {other:?}"),
    }
    let stopped = client
        .wait_event_after(long_mark, "long script Stopped event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::ScriptLifecycleChanged(lifecycle)
                if lifecycle.run.run_id == long_run_id
                    && lifecycle.phase == soxu_protocol::ScriptLifecyclePhase::Stopped
                    && lifecycle.run.state == soxu_protocol::ScriptRunState::Cancelled)
        })
        .await;
    match stopped.payload {
        soxu_protocol::DaemonEvent::ScriptLifecycleChanged(lifecycle) => {
            assert_eq!(lifecycle.run.script_id.as_str(), "g3a-long");
        }
        other => panic!("expected script_lifecycle_changed, got {other:?}"),
    }
    for envelope in client.event_log.iter().skip(long_mark) {
        if let soxu_protocol::DaemonEvent::ScriptLifecycleChanged(lifecycle) = &envelope.payload
            && lifecycle.run.run_id == long_run_id
        {
            let _ = scripts.apply_event(lifecycle);
        }
    }
    let long_view = must_some(scripts.entries[1].run.clone(), "long script run view");
    assert_eq!(long_view.run_id, long_run_id);
    assert_eq!(long_view.state, soxu_protocol::ScriptRunState::Cancelled);
    assert!(!long_view.is_active());
    assert!(!long_view.optimistic);

    // InspectScript 真实回落终态。
    let (_, inspect_result) = client
        .rpc_ok(inspect_script_command(&long_run_id), "inspect long script")
        .await;
    match inspect_result {
        soxu_protocol::RpcResultData::ManagedScript(
            soxu_protocol::ScriptCommandResult::Snapshot(snapshot),
        ) => {
            assert_eq!(snapshot.run_id, long_run_id);
            assert_eq!(snapshot.state, soxu_protocol::ScriptRunState::Cancelled);
        }
        other => panic!("expected snapshot, got {other:?}"),
    }
    drop(guard);
}

// ---------------------------------------------------------------------------
// 链路 4（受控 PTY）：真实平台 PTY 打开/尺寸/输入/回显/关闭/终态冲突
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[derive(Clone, Copy, Debug)]
enum WindowsPtyShell {
    PowerShell,
    Cmd,
}

#[cfg(windows)]
fn normalize_windows_pty_path(path: &str) -> String {
    let path = path.replace('/', "\\").to_ascii_lowercase();
    if let Some(unc) = path.strip_prefix(r"\\?\unc\") {
        format!(r"\\{unc}")
    } else if let Some(local) = path.strip_prefix(r"\\?\") {
        local.to_owned()
    } else {
        path
    }
}

#[cfg(windows)]
impl WindowsPtyShell {
    fn discover() -> Self {
        let backend = must_ok(
            soxu_daemon::pty::PortablePtyBackend::discover(),
            "discover controlled Windows shell",
        );
        let name = must_some(backend.shell().file_name(), "controlled shell filename");
        match name.to_string_lossy().to_ascii_lowercase().as_str() {
            "powershell.exe" | "pwsh.exe" => Self::PowerShell,
            "cmd.exe" => Self::Cmd,
            _ => panic!("unsupported controlled Windows shell for PTY round trip"),
        }
    }

    fn prompt_ready(self, lines: &[TermLine], workspace_path: &str) -> bool {
        let Some(text) = lines
            .iter()
            .rev()
            .map(TermLine::text)
            .find(|text| !text.trim().is_empty())
        else {
            return false;
        };
        let Some(path) = text.trim().strip_suffix('>') else {
            return false;
        };
        let path = match self {
            Self::PowerShell => match path.strip_prefix("PS ") {
                Some(path) => path,
                None => return false,
            },
            Self::Cmd => path,
        };
        normalize_windows_pty_path(path) == normalize_windows_pty_path(workspace_path)
    }

    fn echo_input(self) -> &'static str {
        match self {
            Self::PowerShell => "[Console]::WriteLine('SOXUG3' + 'PTYOK')\r",
            Self::Cmd => "echo SOXUG3^PTYOK\r",
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_pty_readiness_requires_complete_shell_prompt() {
    use soxu_desktop::right_panel::terminal::TerminalBuffer;

    let powershell = WindowsPtyShell::PowerShell;
    let cmd = WindowsPtyShell::Cmd;
    let workspace_path = r"\\?\C:\tmp\repo";
    for shell in [powershell, cmd] {
        assert!(!shell.prompt_ready(&pty_visible_lines("\x1b[6n"), workspace_path));
        assert!(!shell.echo_input().contains(PTY_TOKEN));
    }
    for banner in [
        "startup banner: PS C:\\tmp\\repo>",
        "PS C:\\tmp\\repo> followed by ordinary text",
        "PS Starting in repo >",
        "PS C:\\tmp\\another-repo>",
        "PS C:\\other\\repo>",
        "PS C:\\other\\repo>\r\nStill initializing",
        "PS C:\\tmp\\repo>\r\nStill initializing",
        "\x1b]0;PS C:\\tmp\\repo>\x07",
        "\x1b]0;PS C:\\tmp\\repo>\x1b\\",
        "PS C:\\tmp\\\r\nrepo>",
    ] {
        assert!(!powershell.prompt_ready(&pty_visible_lines(banner), workspace_path));
    }
    let mut buffer = TerminalBuffer::default();
    buffer.append(0, "startup\r\ninitializing\r\x1b[2K\x1b[32mPS \x1b[0");
    assert!(!powershell.prompt_ready(&pty_visible_lines(buffer.text()), workspace_path));
    buffer.append(1, "mC:\\tmp\\REPO\x1b]0;hidden title\x1b\\\x1b[1m");
    assert!(!powershell.prompt_ready(&pty_visible_lines(buffer.text()), workspace_path));
    buffer.append(2, "\x1b[1D\x1b[1C> \x1b[0m\r\n  ");
    assert!(powershell.prompt_ready(&pty_visible_lines(buffer.text()), workspace_path));
    for non_prompt in [
        "C:\\tmp\\repo",
        "banner C:\\tmp\\repo>",
        "C:\\tmp\\another-repo>",
        "C:\\other\\repo>",
        "C:\\tmp\\repo>\r\nStill initializing",
    ] {
        assert!(!cmd.prompt_ready(&pty_visible_lines(non_prompt), workspace_path));
    }
    assert!(cmd.prompt_ready(
        &pty_visible_lines("banner\r\nC:/tmp\\\x1b[33mRePo\x1b[0m>"),
        workspace_path,
    ));
    assert!(powershell.prompt_ready(
        &pty_visible_lines(r"PS \\?\UNC\Server\Share\Repo>"),
        r"\\server\share\repo",
    ));
}

#[cfg(windows)]
#[test]
fn windows_pty_readiness_matches_canonical_workspace_path() {
    let canonical_path = r"\\?\C:\Users\runneradmin\AppData\Local\Temp\.tmpSoxu\repo";
    let short_path = r"C:\Users\RUNNER~1\AppData\Local\Temp\.tmpSoxu\repo";
    for (shell, prompt) in [
        (
            WindowsPtyShell::PowerShell,
            r"PS C:\Users\runneradmin\AppData\Local\Temp\.tmpSoxu\repo>",
        ),
        (
            WindowsPtyShell::Cmd,
            r"C:\Users\runneradmin\AppData\Local\Temp\.tmpSoxu\repo>",
        ),
    ] {
        let lines = pty_visible_lines(prompt);
        assert!(shell.prompt_ready(&lines, canonical_path));
        assert!(!shell.prompt_ready(&lines, short_path));
    }
}

#[cfg(windows)]
#[test]
fn windows_pty_readiness_ignores_prompts_before_full_clear() {
    let shell = WindowsPtyShell::PowerShell;
    let path = r"C:\tmp\repo";
    let history = "banner\r\nPS C:\\tmp\\repo>\r\n";
    assert!(shell.prompt_ready(&pty_visible_lines(history), path));
    for (first, last) in [("\x1b[2J", "\x1b[3J"), ("\x1b[3J", "\x1b[2J")] {
        let loading = format!("{history}{last}\x1b[Hloading");
        assert!(!shell.prompt_ready(&pty_visible_lines(&loading), path));
        let cleared = format!("{history}{first}\x1b[H{history}{last}");
        assert!(!shell.prompt_ready(&pty_visible_lines(&cleared), path));
        let redrawn = format!("{cleared}\x1b[HPS {path}> ");
        assert!(shell.prompt_ready(&pty_visible_lines(&redrawn), path));
    }
}

#[cfg(windows)]
async fn run_after_windows_prompt_ready<State>(
    mut state: State,
    wait_for_prompt: impl AsyncFnOnce(&mut State),
    run_actions: impl AsyncFnOnce(State),
) {
    wait_for_prompt(&mut state).await;
    run_actions(state).await;
}

#[cfg(windows)]
#[test]
fn windows_pty_prompt_gates_resize_and_write() {
    use soxu_desktop::right_panel::terminal::TerminalBuffer;
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    let (send, receive) = tokio::sync::mpsc::unbounded_channel();
    let actions = RefCell::new(Vec::new());
    let mut gated = pin!(run_after_windows_prompt_ready(
        receive,
        async |receive| {
            let mut buffer = TerminalBuffer::default();
            for sequence in 0.. {
                let chunk: &str = must_some(receive.recv().await, "scripted PTY output");
                buffer.append(sequence, chunk);
                if WindowsPtyShell::PowerShell
                    .prompt_ready(&pty_visible_lines(buffer.text()), r"C:\tmp\repo")
                {
                    return;
                }
            }
        },
        async |_| actions.borrow_mut().extend(["ResizePty", "WritePty"]),
    ));
    let mut context = Context::from_waker(Waker::noop());
    for chunk in ["startup banner: PS C:\\tmp\\repo>\r\n", "PS C:\\tmp\\repo"] {
        must_ok(send.send(chunk), "deliver incomplete PTY output");
        assert_eq!(gated.as_mut().poll(&mut context), Poll::Pending);
        assert!(actions.borrow().is_empty());
    }
    must_ok(send.send("> "), "complete PTY prompt");
    assert_eq!(gated.as_mut().poll(&mut context), Poll::Ready(()));
    assert_eq!(actions.borrow().as_slice(), ["ResizePty", "WritePty"]);
}

fn pty_visible_lines(text: &str) -> Vec<TermLine> {
    let text = ["\x1b[2J", "\x1b[3J"]
        .into_iter()
        .filter_map(|clear| text.rfind(clear).map(|index| index + clear.len()))
        .max()
        .map_or(text, |start| &text[start..]);
    parse_document(&text.replace("\x1b\\", "\x07"))
}

#[derive(Clone, Copy, Debug)]
enum PtyOutputPhase {
    #[cfg(windows)]
    ShellPrompt,
    EchoOutput,
}

async fn wait_pty_output(
    client: &mut DesktopClient,
    terminal: &mut TerminalState,
    session_key: &str,
    deadline: Instant,
    phase: PtyOutputPhase,
    prompt_matches: impl Fn(&[TermLine]) -> Option<bool>,
) {
    loop {
        for envelope in client.drain_new_events() {
            if let soxu_protocol::DaemonEvent::PtyActivity(event) = envelope.payload {
                terminal.apply_event(&event);
            }
        }
        let view = must_some(
            terminal.view(session_key),
            "terminal view while waiting for output",
        );
        let contains_token = view.buffer.text().contains(PTY_TOKEN);
        let mut visible_lines = None;
        let reached = match phase {
            #[cfg(windows)]
            PtyOutputPhase::ShellPrompt => {
                prompt_matches(visible_lines.insert(pty_visible_lines(view.buffer.text())))
                    == Some(true)
            }
            PtyOutputPhase::EchoOutput => contains_token,
        };
        if view.state.accepts_input() && reached {
            return;
        }
        if !view.state.accepts_input() || !client.try_wait_next_update_until(deadline).await {
            let lines = visible_lines.get_or_insert_with(|| pty_visible_lines(view.buffer.text()));
            let prompt_ready = prompt_matches(lines);
            let visible_lines = lines
                .iter()
                .filter(|line| !line.text().trim().is_empty())
                .count();
            panic!(
                "pty phase={phase:?} not reached: pty_state={:?}, connection={:?}, buffer_bytes={}, visible_lines={visible_lines}, last_sequence={:?}, truncated={}, gap={}, prompt_ready={prompt_ready:?}, contains_token={contains_token}",
                view.state.label().text(),
                client.status.state,
                view.buffer.len(),
                view.buffer.last_sequence,
                view.buffer.truncated,
                view.buffer.gap,
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn controlled_pty_real_shell_round_trip() {
    const PTY_SHELL_BUDGET: Duration = Duration::from_secs(45);

    #[cfg(windows)]
    let shell = WindowsPtyShell::discover();
    let repo_dir = must_ok(TempDir::new(), "create pty repo dir");
    let repo = init_git_repo(&repo_dir);
    #[cfg(windows)]
    let canonical_repo = must_ok(std::fs::canonicalize(&repo), "resolve PTY workspace root");
    #[cfg(windows)]
    let workspace_path = must_some(canonical_repo.to_str(), "UTF-8 PTY workspace path");
    #[cfg(windows)]
    let prompt_matches = |lines: &[TermLine]| Some(shell.prompt_ready(lines, workspace_path));
    #[cfg(not(windows))]
    let prompt_matches = |_: &[TermLine]| None;
    let daemon = TestDaemon::start(vec![
        soxu_protocol::DaemonFeature::WorkspaceRegistry,
        soxu_protocol::DaemonFeature::ControlledPty,
    ]);
    let mut client = DesktopClient::connect(daemon.endpoint()).await;
    let workspace = opened_workspace(
        client
            .rpc_ok(open_workspace_command(&repo, None), "open pty workspace")
            .await
            .1,
        "open pty workspace",
    );
    let workspace_id = workspace.workspace_id.clone();
    let mut terminal = TerminalState::default();
    let session_key = "g3a-pty-pane";
    terminal.begin_open(session_key);
    let mut guard = CleanupGuard::new(Arc::clone(daemon.state()));

    // 初始尺寸来自真实像素换算（size_for_area_with_font）。
    let (columns, rows) = size_for_area_with_font(720.0, 480.0, TEXT_CODE_PX);
    #[cfg(windows)]
    {
        let prompt_columns = normalize_windows_pty_path(workspace_path).len() + "PS > ".len();
        assert!(
            prompt_columns < usize::from(columns),
            "PTY fixture prompt must fit on one line: prompt_columns={prompt_columns}, columns={columns}"
        );
    }
    let open_command = match inspector::open_pty_command(&workspace_id, columns, rows) {
        Some(command) => command,
        None => panic!("open_pty_command rejected computed size {columns}x{rows}"),
    };
    let (_, result) = client.rpc_ok(open_command, "open pty").await;
    let opened_session = match result {
        soxu_protocol::RpcResultData::ControlledPty(soxu_protocol::PtyCommandResult::Opened(
            response,
        )) => response.session,
        other => panic!("expected pty opened, got {other:?}"),
    };
    let pty_id = opened_session.pty_id.as_str().to_owned();
    guard.track_pty(pty_id.clone());
    assert_eq!(opened_session.size.columns, columns);
    assert_eq!(opened_session.size.rows, rows);
    assert_eq!(
        opened_session.state,
        soxu_protocol::PtySessionState::Running
    );
    assert!(terminal.apply_opened(session_key, &opened_session));
    assert!(
        terminal
            .view(session_key)
            .is_some_and(|view| view.state.accepts_input()),
        "opened terminal view must accept input"
    );

    #[cfg(windows)]
    let echo_input = shell.echo_input();
    #[cfg(not(windows))]
    let echo_input = "printf '%s%s\\n' SOXUG3 PTYOK\r";
    let resize_and_write = async |(client, terminal): (&mut DesktopClient, &mut TerminalState)| {
        // ResizePty：尺寸来自 size_for_area_with_font，经服务端快照与桌面状态双向确认。
        let (new_columns, new_rows) = size_for_area_with_font(860.0, 520.0, TEXT_CODE_PX);
        assert_ne!((new_columns, new_rows), (columns, rows));
        let planned = terminal.begin_resize(session_key, new_columns, new_rows);
        assert_eq!(planned, Some((new_columns, new_rows)));
        let resize_command = match inspector::resize_pty_command(&pty_id, new_columns, new_rows) {
            Some(command) => command,
            None => panic!("resize_pty_command rejected computed size {new_columns}x{new_rows}"),
        };
        let resize_id = must_ok(client.request(resize_command), "enqueue ResizePty");
        terminal.set_resize_token(session_key, resize_id.clone());
        let outcome = client.wait_outcome(&resize_id).await;
        let resized_session = match outcome_result(outcome, "ResizePty") {
            soxu_protocol::RpcResultData::ControlledPty(
                soxu_protocol::PtyCommandResult::Resized(response),
            ) => response.session,
            other => panic!("expected pty resized, got {other:?}"),
        };
        assert_eq!(resized_session.size.columns, new_columns);
        assert_eq!(resized_session.size.rows, new_rows);
        assert!(terminal.apply_resized(session_key, &resize_id, &resized_session));
        let view = must_some(terminal.view(session_key), "terminal view after resize");
        assert_eq!((view.columns, view.rows), (new_columns, new_rows));

        // WritePty 回显：真实 shell 执行命令后输出拼接 token，输入回显本身不得含完整 token。
        assert!(
            !echo_input.contains(PTY_TOKEN),
            "sent pty command must not contain full token (would allow echo false-pass): {echo_input:?}"
        );
        let write_command = match inspector::write_pty_command(&pty_id, echo_input) {
            Some(command) => command,
            None => panic!("write_pty_command rejected echo payload"),
        };
        let outcome = client.rpc_outcome(write_command).await;
        match outcome_result(outcome, "WritePty echo") {
            soxu_protocol::RpcResultData::ControlledPty(
                soxu_protocol::PtyCommandResult::Written(response),
            ) => {
                assert_eq!(response.pty_id.as_str(), pty_id);
                assert_eq!(response.accepted_bytes as usize, echo_input.len());
            }
            other => panic!("expected pty written, got {other:?}"),
        }
    };
    #[cfg(windows)]
    run_after_windows_prompt_ready(
        (&mut client, &mut terminal),
        async |(client, terminal)| {
            wait_pty_output(
                client,
                terminal,
                session_key,
                Instant::now() + PTY_SHELL_BUDGET,
                PtyOutputPhase::ShellPrompt,
                prompt_matches,
            )
            .await;
        },
        resize_and_write,
    )
    .await;
    #[cfg(not(windows))]
    resize_and_write((&mut client, &mut terminal)).await;

    let output_deadline = Instant::now() + PTY_SHELL_BUDGET;
    wait_pty_output(
        &mut client,
        &mut terminal,
        session_key,
        output_deadline,
        PtyOutputPhase::EchoOutput,
        prompt_matches,
    )
    .await;

    // ClosePty：响应 Closed + PtyActivity::Closed 事件 + 桌面状态终态。
    let close_mark = client.event_mark();
    let (_, close_result) = client.rpc_ok(close_pty_command(&pty_id), "close pty").await;
    match close_result {
        soxu_protocol::RpcResultData::ControlledPty(soxu_protocol::PtyCommandResult::Closed(
            response,
        )) => {
            assert_eq!(response.session.pty_id.as_str(), pty_id);
            assert_eq!(
                response.session.state,
                soxu_protocol::PtySessionState::Closed
            );
        }
        other => panic!("expected pty closed, got {other:?}"),
    }
    for envelope in client.drain_new_events() {
        if let soxu_protocol::DaemonEvent::PtyActivity(event) = envelope.payload {
            terminal.apply_event(&event);
        }
    }
    let closed_event = client
        .wait_event_after(close_mark, "PtyActivity Closed event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::PtyActivity(
                soxu_protocol::PtyEvent::Closed(snapshot)
            ) if snapshot.pty_id.as_str() == pty_id
                && snapshot.state == soxu_protocol::PtySessionState::Closed)
        })
        .await;
    if let soxu_protocol::DaemonEvent::PtyActivity(event) = closed_event.payload {
        terminal.apply_event(&event);
    }
    let closed_view = must_some(terminal.view(session_key), "terminal view after close");
    assert!(
        matches!(
            closed_view.state,
            PtyState::Closed { .. } | PtyState::ClosedLocalized { .. }
        ),
        "terminal view must converge to closed: {:?}",
        closed_view.state
    );
    assert!(!closed_view.state.accepts_input());
    assert!(
        closed_view.buffer.text().contains(PTY_TOKEN),
        "closed terminal buffer must retain echoed output"
    );

    // 关闭后再次写入：终态冲突拒绝（不触碰已退出进程）。
    let late_write = inspector::write_pty_command(&pty_id, "echo AFTER\r");
    let late_command = match late_write {
        Some(command) => command,
        None => panic!("late write payload rejected locally"),
    };
    let late_outcome = client.rpc_outcome(late_command).await;
    let late_error = outcome_error(&late_outcome, "WritePty after close");
    assert_eq!(late_error.code, soxu_protocol::ErrorCode::Conflict);
    assert!(
        late_error.summary_zh.contains("终端会话已结束"),
        "{}",
        late_error.summary_zh
    );

    // 重复 ClosePty 幂等返回墓碑快照。
    let (_, repeat_close) = client
        .rpc_ok(close_pty_command(&pty_id), "repeat close pty")
        .await;
    match repeat_close {
        soxu_protocol::RpcResultData::ControlledPty(soxu_protocol::PtyCommandResult::Closed(
            response,
        )) => {
            assert_eq!(response.session.pty_id.as_str(), pty_id);
            assert_eq!(
                response.session.state,
                soxu_protocol::PtySessionState::Closed
            );
        }
        other => panic!("expected idempotent pty closed, got {other:?}"),
    }
    drop(guard);
}

// ---------------------------------------------------------------------------
// 链路 5：断线重连 + 真实 CatchUpEvents 追平（可控回环代理）
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disconnect_reconnect_and_catch_up_round_trip() {
    let daemon = TestDaemon::start(Vec::new());
    let proxy = ProxyHandle::start(daemon.addr()).await;
    let proxy_endpoint = must_ok(
        DaemonEndpoint::parse(&proxy.addr.to_string()),
        "parse proxy endpoint",
    );
    let mut client = DesktopClient::connect(proxy_endpoint).await;

    let chat_mark = client.event_mark();
    let chat = quick_chat_of_result(
        client
            .rpc_ok(
                create_quick_chat_command("G3A 追平对话"),
                "create quick chat",
            )
            .await
            .1,
        "create quick chat",
    );
    let session_event = client
        .wait_event_after(chat_mark, "quick chat session event", |event| {
            matches!(event, soxu_protocol::DaemonEvent::SessionUpdated(updated)
                if matches!(&updated.target,
                    soxu_protocol::SessionTarget::QuickChat { chat_id } if chat_id == &chat.chat_id))
        })
        .await;
    let session = match session_event.payload {
        soxu_protocol::DaemonEvent::SessionUpdated(session) => session,
        other => panic!("expected session_updated, got {other:?}"),
    };

    // 基线：本地投影与服务端线缆 GetStateSnapshot 一致。
    let (_, baseline_result) = client
        .rpc_ok(
            soxu_protocol::RpcCommand::GetStateSnapshot,
            "baseline wire snapshot",
        )
        .await;
    let baseline_remote = match baseline_result {
        soxu_protocol::RpcResultData::StateSnapshot(snapshot) => snapshot,
        other => panic!("expected state_snapshot, got {other:?}"),
    };
    assert_snapshots_equal(client.snapshot(), &baseline_remote, "chain5 baseline");

    // Part A：在线精准丢弃一帧服务端事件，迫使桌面发出真实 CatchUpEvents。
    let drop_base = must_ok(
        daemon.state().latest_seq(),
        "latest seq before dropped frame",
    );
    proxy.arm_drop_next_event();
    let draft_one = soxu_protocol::DraftSnapshot {
        target: session.target.clone(),
        session_id: session.session_id.clone(),
        text: "丢帧前草稿".to_owned(),
        chips: Vec::new(),
        generation: 1,
        updated_at: Utc::now(),
    };
    daemon.direct_ok(
        soxu_protocol::RpcCommand::SaveDraft(draft_one),
        "offline-less dropped-frame write",
    );
    let dropped_seq = must_ok(
        daemon.state().latest_seq(),
        "latest seq after dropped write",
    );
    assert_eq!(dropped_seq, drop_base + 1);
    let preferences = must_ok(daemon.state().snapshot(), "snapshot for prefs").preferences;
    daemon.direct_ok(
        soxu_protocol::RpcCommand::UpdatePreferences(preferences),
        "second write to expose gap",
    );
    let gap_tail_seq = must_ok(daemon.state().latest_seq(), "latest seq after second write");
    assert_eq!(gap_tail_seq, dropped_seq + 1);

    let drop_deadline = Instant::now() + TEST_BUDGET;
    loop {
        if proxy.dropped_event_seqs().contains(&dropped_seq) {
            break;
        }
        if Instant::now() >= drop_deadline {
            panic!("proxy did not observe dropping event seq {dropped_seq}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    client
        .wait_until("desktop catches up via real CatchUpEvents", |client| {
            client.status.last_applied == Some(gap_tail_seq)
                && client.status.latest_seq == Some(gap_tail_seq)
                && client
                    .event_log
                    .iter()
                    .any(|event| event.seq == dropped_seq)
                && client
                    .event_log
                    .iter()
                    .any(|event| event.seq == gap_tail_seq)
        })
        .await;
    let observed_requests = proxy.requests();
    assert!(
        observed_requests
            .iter()
            .any(|request| request.method == "catch_up_events"
                && request.params.get("after_seq").and_then(Value::as_u64)
                    == Some(dropped_seq - 1)),
        "proxy must observe real catch_up_events RPC with after_seq={}: {:?}",
        dropped_seq - 1,
        observed_requests
    );
    let delivered_seqs: Vec<u64> = client.event_log.iter().map(|event| event.seq).collect();
    assert!(
        delivered_seqs.windows(2).all(|pair| pair[0] < pair[1]),
        "delivered events must be strictly ordered without duplicates: {delivered_seqs:?}"
    );
    assert!(delivered_seqs.contains(&dropped_seq));
    assert!(delivered_seqs.contains(&gap_tail_seq));

    // Part B：主动切断 WS，离线期间在真实 DaemonState 上继续写入推进 seq。
    let snapshot_versions_before_cut = client.snapshot_versions;
    let connections_before_cut = proxy.connection_count();
    proxy.pause_and_cut();
    client
        .wait_until("desktop detects disconnect", |client| {
            matches!(
                client.status.state,
                ConnectionState::Reconnecting { .. }
                    | ConnectionState::Connecting
                    | ConnectionState::Offline
            )
        })
        .await;

    let offline_start_seq = must_ok(
        daemon.state().latest_seq(),
        "latest seq before offline writes",
    );
    let offline_chat = quick_chat_of_result(
        daemon.direct_ok(
            create_quick_chat_command("离线期间对话"),
            "offline create quick chat",
        ),
        "offline create quick chat",
    );
    let offline_draft = soxu_protocol::DraftSnapshot {
        target: session.target.clone(),
        session_id: session.session_id.clone(),
        text: "离线期间草稿".to_owned(),
        chips: Vec::new(),
        generation: 2,
        updated_at: Utc::now(),
    };
    daemon.direct_ok(
        soxu_protocol::RpcCommand::SaveDraft(offline_draft),
        "offline save draft",
    );
    let mut offline_prefs = must_ok(daemon.state().snapshot(), "offline snapshot").preferences;
    offline_prefs.reduce_motion = !offline_prefs.reduce_motion;
    daemon.direct_ok(
        soxu_protocol::RpcCommand::UpdatePreferences(offline_prefs),
        "offline update preferences",
    );
    let offline_end_seq = must_ok(
        daemon.state().latest_seq(),
        "latest seq after offline writes",
    );
    assert!(
        offline_end_seq >= offline_start_seq + 3,
        "offline writes must advance seq: {offline_start_seq} -> {offline_end_seq}"
    );

    // 断线期间请求不得静默悬空：明确得到传输/未连接失败。
    let offline_request = must_ok(
        client.request(soxu_protocol::RpcCommand::GetStateSnapshot),
        "enqueue request while disconnected",
    );
    let offline_outcome = client.wait_outcome(&offline_request).await;
    assert!(
        !offline_outcome.is_ok(),
        "request during disconnect must fail explicitly: {offline_outcome:?}"
    );

    // 恢复代理 → 桌面自动重连（ClientHello after_seq=None 快照重对齐）并继续实时尾随。
    proxy.resume();
    client
        .wait_until("desktop reconnects and snapshot re-aligns", |client| {
            client.snapshot_versions > snapshot_versions_before_cut
                && client.status.state == ConnectionState::Online
                && client.status.last_applied == Some(offline_end_seq)
                && client.status.latest_seq == Some(offline_end_seq)
        })
        .await;
    assert!(proxy.connection_count() > connections_before_cut);
    assert!(
        client
            .snapshot()
            .quick_chats
            .iter()
            .any(|item| item.chat_id == offline_chat.chat_id),
        "fresh snapshot must include offline quick chat"
    );

    // 重连后再写一帧实时事件，验证实时尾随恢复且序号继续递增。
    let live_draft = soxu_protocol::DraftSnapshot {
        target: session.target.clone(),
        session_id: session.session_id.clone(),
        text: "重连后草稿".to_owned(),
        chips: Vec::new(),
        generation: 3,
        updated_at: Utc::now(),
    };
    daemon.direct_ok(
        soxu_protocol::RpcCommand::SaveDraft(live_draft),
        "post-reconnect live write",
    );
    let live_seq = must_ok(daemon.state().latest_seq(), "latest seq after live write");
    assert_eq!(live_seq, offline_end_seq + 1);
    client
        .wait_until("desktop consumes post-reconnect live event", |client| {
            client.status.last_applied == Some(live_seq)
                && client.event_log.iter().any(|event| event.seq == live_seq)
        })
        .await;
    let delivered_seqs: Vec<u64> = client.event_log.iter().map(|event| event.seq).collect();
    assert!(
        delivered_seqs.windows(2).all(|pair| pair[0] < pair[1]),
        "applied event seq must never duplicate or regress: {delivered_seqs:?}"
    );

    // 最终本地投影与线缆 GetStateSnapshot 100% 一致。
    let (_, final_result) = client
        .rpc_ok(
            soxu_protocol::RpcCommand::GetStateSnapshot,
            "final wire snapshot",
        )
        .await;
    let final_remote = match final_result {
        soxu_protocol::RpcResultData::StateSnapshot(snapshot) => snapshot,
        other => panic!("expected state_snapshot, got {other:?}"),
    };
    assert_snapshots_equal(client.snapshot(), &final_remote, "chain5 final projection");
    proxy.shutdown();
}
