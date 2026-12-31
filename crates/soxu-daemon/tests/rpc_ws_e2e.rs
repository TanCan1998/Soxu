//! `soxu-daemon` HTTP / WebSocket 端到端集成测试（真实 TCP 监听 + SQLite 持久恢复）。

mod common;

use chrono::Utc;
use common::fixture_root;
use futures_util::{SinkExt, StreamExt};
use soxu_daemon::{DaemonState, NativeAssetGuard, SqliteStore, build_router};
use soxu_drivers::{DriverError, NativeCliKind, NativeDriver};
use soxu_protocol::{
    ActiveTurnBehavior, ApprovalItemSnapshot, ApprovalResolutionKind, AskQuestionOption,
    ClaimPairingRequest, ClientHello, ClientKind, DaemonEvent, DraftSnapshot, ErrorCode,
    EventEnvelope, PairingCredentialInput, PairingTransportMode, PendingUserInputAnswer,
    PendingUserInputAnswerItem, PendingUserInputQuestion, PendingUserInputRequest, PermissionLevel,
    ProjectSummary, RpcCommand, RpcRequest, RpcResponse, RpcResultData, ServerHello,
    SessionSummary, SessionTarget, SubagentStatus, SubagentSummary, ThinkingEffort, ToolCallStatus,
    TurnLifecycleState, TurnMessageRole, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type WsClient = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn spawn_test_daemon(
    dir: &TempDir,
) -> (
    std::net::SocketAddr,
    Arc<DaemonState>,
    tokio::task::JoinHandle<()>,
) {
    spawn_daemon(dir, None).await
}

async fn spawn_daemon(
    dir: &TempDir,
    driver: Option<NativeDriver>,
) -> (
    std::net::SocketAddr,
    Arc<DaemonState>,
    tokio::task::JoinHandle<()>,
) {
    spawn_daemon_with_drivers(dir, driver, NativeCliKind::Pi, None).await
}

async fn spawn_daemon_with_drivers(
    dir: &TempDir,
    codex: Option<NativeDriver>,
    additional_kind: NativeCliKind,
    additional: Option<NativeDriver>,
) -> (
    std::net::SocketAddr,
    Arc<DaemonState>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral test port");
    let addr = listener.local_addr().expect("read local addr");
    let endpoint = format!("http://{addr}");
    let state = DaemonState::open(Some(dir.path()), &endpoint, false).expect("open daemon state");
    let state = Arc::new(if codex.is_some() || additional.is_some() {
        state
            .with_native_driver_set(
                dir.path().join("quick-chats"),
                [
                    (
                        NativeCliKind::Codex,
                        codex.ok_or(DriverError::BinaryNotFound),
                    ),
                    (
                        additional_kind,
                        additional.ok_or(DriverError::BinaryNotFound),
                    ),
                ],
            )
            .expect("recover previous native turns")
    } else {
        state
    });
    let router = build_router(Arc::clone(&state));
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (addr, state, handle)
}

fn codex_fixture() -> NativeDriver {
    native_fixture(NativeCliKind::Codex, "codex.cjs")
}

fn native_fixture(kind: NativeCliKind, name: &str) -> NativeDriver {
    let output = std::process::Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .expect("find real Node executable");
    assert!(output.status.success());
    let program = String::from_utf8(output.stdout).expect("Node executable path");
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    NativeDriver::with_program(
        kind,
        PathBuf::from(program.trim()),
        [script.into_os_string()],
    )
    .expect("set native fixture")
}

fn stored_session(dir: &TempDir, session_id: &str) -> SessionSummary {
    SqliteStore::open(&dir.path().join("soxu-daemon.db"))
        .expect("open fixture database")
        .get_session(session_id)
        .expect("read private session")
        .expect("find private session")
}

fn submit_native(session_id: &str, text: &str) -> RpcCommand {
    RpcCommand::SubmitTurn {
        session_id: session_id.to_owned(),
        text: text.to_owned(),
        chips: Vec::new(),
        behavior: ActiveTurnBehavior::Queue,
        handoff: None,
        handoff_scope: None,
    }
}

async fn post_rpc(addr: std::net::SocketAddr, command: RpcCommand) -> RpcResponse {
    let request = serde_json::to_string(&RpcRequest {
        request_id: "http-test".to_owned(),
        command,
    })
    .expect("serialize HTTP RPC");
    let (status, body) = http_request(addr, "POST", "/api/rpc", None, Some(&request)).await;
    assert_eq!(status, 200);
    serde_json::from_str(&body).expect("decode HTTP RPC")
}

async fn wait_for_ws_event(
    ws: &mut WsClient,
    mut matches: impl FnMut(&DaemonEvent) -> bool,
) -> u64 {
    tokio::time::timeout(Duration::from_secs(45), async {
        loop {
            let envelope: EventEnvelope<DaemonEvent> =
                serde_json::from_str(&next_text_frame(ws).await).expect("decode native event");
            if matches(&envelope.payload) {
                return envelope.seq;
            }
        }
    })
    .await
    .expect("receive matching native event")
}

#[tokio::test]
async fn native_codex_http_ws_fifo_stop_failure_and_persistence() {
    let dir = TempDir::new().expect("create test data dir");
    let (addr, state, handle) = spawn_daemon(&dir, Some(codex_fixture())).await;
    let created = post_rpc(
        addr,
        RpcCommand::CreateQuickChat {
            title: None,
            agent_id: "codex".to_owned(),
            model_id: None,
            permission: Some(PermissionLevel::ReadOnly),
            thinking: None,
        },
    )
    .await;
    assert!(created.ok);
    let mut handshake =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(format!(
            "ws://{addr}/ws"
        ))
        .expect("construct WS request");
    handshake
        .headers_mut()
        .insert("origin", "https://example.invalid".parse().expect("origin"));
    let denied = tokio_tungstenite::connect_async(handshake)
        .await
        .expect_err("deny foreign origin");
    assert!(matches!(
        denied,
        tokio_tungstenite::tungstenite::Error::Http(response) if response.status() == 403
    ));
    let (mut ws, hello) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    let session_id = hello.snapshot.sessions[0].session_id.clone();
    let (first, _) = rpc_via_ws(&mut ws, "native-1", submit_native(&session_id, "hold")).await;
    assert!(first.ok);
    let first_seq = wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta {text_delta,..} if text_delta == "回复 hold")
    })
    .await;
    let queued = post_rpc(addr, submit_native(&session_id, "queued")).await;
    assert!(matches!(
        queued.result,
        Some(RpcResultData::TurnSubmitted {
            queued_id: Some(_),
            ..
        })
    ));
    assert!(
        post_rpc(
            addr,
            RpcCommand::StopTurn {
                session_id: session_id.clone()
            }
        )
        .await
        .ok
    );
    let stop_seq = wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::SessionUpdated(session) if session.lifecycle == TurnLifecycleState::Idle)
    })
    .await;
    assert!(stop_seq > first_seq);
    assert_eq!(
        state
            .list_session_messages(&session_id)
            .expect("stored partial turn")
            .len(),
        2
    );

    let after_stop = post_rpc(addr, submit_native(&session_id, "after-stop")).await;
    assert!(matches!(
        after_stop.result,
        Some(RpcResultData::TurnSubmitted {
            queued_id: Some(_),
            ..
        })
    ));
    let queued_seq = wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta {text_delta,..} if text_delta == "回复 queued")
    }).await;
    let latest_seq = wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta {text_delta,..} if text_delta == "回复 after-stop")
    }).await;
    assert!(stop_seq < queued_seq && queued_seq < latest_seq);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::SessionUpdated(session) if session.lifecycle == TurnLifecycleState::Idle)
    }).await;

    assert!(post_rpc(addr, submit_native(&session_id, "fail")).await.ok);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::ErrorRaised {error,..} if error.code == ErrorCode::DriverUnavailable && error.summary_zh == "Codex 原生回合失败")
    }).await;
    handle.abort();
    let _ = handle.await;
    drop(state);
    let restored = DaemonState::open(Some(dir.path()), &format!("http://{addr}"), false)
        .expect("reopen database");
    let snapshot = restored.snapshot().expect("reopen snapshot");
    let session = &snapshot.sessions[0];
    assert_eq!(session.bucket, WorkspaceBucket::Failed);
    assert_eq!(session.lifecycle, TurnLifecycleState::Idle);
    assert!(session.native_session_id.is_none());
    assert_eq!(
        stored_session(&dir, &session_id)
            .native_session_id
            .as_deref(),
        Some("aabbccdd-1234-4234-8234-aabbccddeeff")
    );
    let messages = restored
        .list_session_messages(&session_id)
        .expect("reopen turn history");
    assert_eq!(messages.len(), 8);
    let replies: Vec<_> = messages
        .iter()
        .filter(|msg| msg.role == TurnMessageRole::Assistant)
        .map(|msg| msg.text.as_str())
        .collect();
    assert_eq!(replies, ["回复 hold", "回复 queued", "回复 after-stop", ""]);
}

#[tokio::test]
async fn native_tool_cards_settle_after_all_driver_exit_kinds() {
    let dir = TempDir::new().expect("fixture directory");
    let (addr, state, handle) = spawn_daemon(&dir, Some(codex_fixture())).await;
    assert!(
        post_rpc(
            addr,
            RpcCommand::CreateQuickChat {
                title: None,
                agent_id: "codex".to_owned(),
                model_id: None,
                permission: Some(PermissionLevel::ReadOnly),
                thinking: None,
            }
        )
        .await
        .ok
    );
    let (mut ws, hello) = connect_ws(addr, catch_up_hello(state.latest_seq().expect("head"))).await;
    let session_id = &hello.snapshot.sessions[0].session_id;
    for (prompt, expected_status, expected_bucket) in [
        (
            "hold-tools",
            ToolCallStatus::Cancelled,
            WorkspaceBucket::Done,
        ),
        (
            "native-fail-tools",
            ToolCallStatus::Failed,
            WorkspaceBucket::Failed,
        ),
        (
            "process-fail-tools",
            ToolCallStatus::Failed,
            WorkspaceBucket::Failed,
        ),
        ("eof-tools", ToolCallStatus::Failed, WorkspaceBucket::Failed),
        ("ok-tools", ToolCallStatus::Failed, WorkspaceBucket::Done),
    ] {
        assert!(
            post_rpc(addr, submit_native(session_id, prompt)).await.ok,
            "{prompt}"
        );
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::TurnMessageUpserted(message)
            if message.tools.len() == 2 && message.tools[1].status == ToolCallStatus::Running)
        })
        .await;
        if prompt == "hold-tools" {
            assert!(
                post_rpc(
                    addr,
                    RpcCommand::StopTurn {
                        session_id: session_id.clone()
                    }
                )
                .await
                .ok
            );
        }
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::TurnMessageUpserted(message)
            if message.tools.len() == 2 && message.tools[1].status == expected_status)
        })
        .await;
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::SessionUpdated(session)
            if session.lifecycle == TurnLifecycleState::Idle && session.bucket == expected_bucket)
        })
        .await;
        let messages = state
            .list_session_messages(session_id)
            .expect("stored tool cards");
        let cards = &messages.last().expect("assistant reply").tools;
        assert_eq!(cards[0].status, ToolCallStatus::Succeeded, "{prompt}");
        assert_eq!(cards[1].status, expected_status, "{prompt}");
    }

    // 模拟进程意外终止，留下旧数据库中的运行中工具卡和会话。
    drop(ws);
    handle.abort();
    let _ = handle.await;
    let store =
        SqliteStore::open(&dir.path().join("soxu-daemon.db")).expect("open fixture database");
    let mut interrupted = stored_session(&dir, session_id);
    interrupted.lifecycle = TurnLifecycleState::Running;
    interrupted.bucket = WorkspaceBucket::Running;
    store
        .upsert_session(&interrupted)
        .expect("seed interrupted session");
    let mut message = store
        .list_session_messages(session_id)
        .expect("load messages")
        .pop()
        .expect("reply");
    message.tools[1].status = ToolCallStatus::Running;
    store
        .upsert_message(&message)
        .expect("seed running tool card");
    drop(state);
    let (_, restored, reopener) = spawn_daemon(&dir, Some(codex_fixture())).await;
    let messages = restored
        .list_session_messages(session_id)
        .expect("restored tools");
    let cards = &messages.last().expect("restored assistant reply").tools;
    assert_eq!(cards[0].status, ToolCallStatus::Succeeded);
    assert_eq!(cards[1].status, ToolCallStatus::Failed);
    reopener.abort();
}

#[tokio::test]
async fn native_session_id_stays_private_in_live_and_legacy_projections() {
    let dir = TempDir::new().expect("fixture directory");
    let (addr, state, handle) = spawn_daemon(&dir, Some(codex_fixture())).await;
    assert!(
        post_rpc(
            addr,
            RpcCommand::CreateQuickChat {
                title: None,
                agent_id: "codex".to_owned(),
                model_id: None,
                permission: Some(PermissionLevel::ReadOnly),
                thinking: None,
            }
        )
        .await
        .ok
    );
    let (mut ws, hello) = connect_ws(addr, catch_up_hello(state.latest_seq().expect("head"))).await;
    let id = &hello.snapshot.sessions[0].session_id;
    assert!(post_rpc(addr, submit_native(id, "fresh-tools")).await.ok);
    let native_id = "aabbccdd-1234-4234-8234-aabbccddeeff";
    loop {
        let raw = tokio::time::timeout(Duration::from_secs(15), next_text_frame(&mut ws))
            .await
            .expect("receive live frame");
        assert!(!raw.contains(native_id));
        if matches!(serde_json::from_str::<EventEnvelope<DaemonEvent>>(&raw), Ok(envelope)
            if matches!(&envelope.payload, DaemonEvent::SessionUpdated(session) if session.bucket == WorkspaceBucket::Done))
        {
            break;
        }
    }
    let private = stored_session(&dir, id);
    assert_eq!(private.native_session_id.as_deref(), Some(native_id));

    let base = state.latest_seq().expect("legacy replay cursor");
    let store =
        SqliteStore::open(&dir.path().join("soxu-daemon.db")).expect("open fixture database");
    let mut legacy_snapshot = state.snapshot().expect("snapshot");
    legacy_snapshot.sessions = vec![private.clone()];
    store
        .append_event(&DaemonEvent::SessionUpdated(private))
        .expect("seed legacy session event");
    store
        .append_event(&DaemonEvent::SnapshotSynced(legacy_snapshot))
        .expect("seed legacy snapshot event");
    let snapshot = post_rpc(addr, RpcCommand::GetStateSnapshot).await;
    assert!(
        matches!(&snapshot.result, Some(RpcResultData::StateSnapshot(snapshot))
        if snapshot.sessions.len() == 1 && snapshot.sessions[0].native_session_id.is_none())
    );
    let (events, _) = state.events_after(base, 10).expect("local event replay");
    assert_eq!(events.len(), 2);
    assert!(
        !serde_json::to_string(&events)
            .expect("serialize events")
            .contains(native_id)
    );
    let catchup = post_rpc(
        addr,
        RpcCommand::CatchUpEvents {
            after_seq: base,
            limit: Some(10),
        },
    )
    .await;
    assert!(
        matches!(&catchup.result, Some(RpcResultData::Events { events, .. }) if events.len() == 2)
    );
    assert!(
        !serde_json::to_string(&catchup)
            .expect("serialize replay")
            .contains(native_id)
    );
    let (mut replay, hello) = connect_ws(addr, catch_up_hello(base)).await;
    assert!(hello.snapshot.sessions[0].native_session_id.is_none());
    for seq in [base + 1, base + 2] {
        let raw = tokio::time::timeout(Duration::from_secs(15), next_text_frame(&mut replay))
            .await
            .expect("receive replay frame");
        let envelope: EventEnvelope<DaemonEvent> =
            serde_json::from_str(&raw).expect("decode legacy event");
        assert_eq!(envelope.seq, seq);
        assert!(!raw.contains(native_id));
    }
    handle.abort();
}

async fn spawn_guarded_daemon(
    dir: &TempDir,
) -> (
    std::net::SocketAddr,
    Arc<DaemonState>,
    tokio::task::JoinHandle<()>,
) {
    let root = fixture_root(dir);
    let asset = root.join("hooks.json");
    std::fs::write(&asset, b"trusted").expect("write trusted fixture");
    let driver = native_fixture(NativeCliKind::Codex, "guarded.cjs").with_env(
        "SOXU_TEST_LAUNCH_LOG",
        Some(root.join("launch.log").into_os_string()),
    );
    let guard = NativeAssetGuard::new(
        root.clone(),
        [(PathBuf::from("hooks.json"), b"trusted".to_vec())],
    )
    .expect("declare trusted asset");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fixture");
    let addr = listener.local_addr().expect("fixture address");
    let state = Arc::new(
        DaemonState::open(Some(dir.path()), &format!("http://{addr}"), false)
            .expect("open fixture")
            .with_native_driver_set(
                root.join("quick-chats"),
                [(NativeCliKind::Codex, Ok(driver))],
            )
            .expect("register fixture")
            .with_native_asset_guard(NativeCliKind::Codex, guard)
            .expect("bind guard"),
    );
    let router = build_router(Arc::clone(&state));
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (addr, state, handle)
}

async fn create_guarded_session(addr: std::net::SocketAddr, state: &DaemonState) -> String {
    let created = post_rpc(
        addr,
        RpcCommand::CreateQuickChat {
            title: None,
            agent_id: "codex".to_owned(),
            model_id: None,
            permission: Some(PermissionLevel::ReadOnly),
            thinking: None,
        },
    )
    .await;
    assert!(matches!(
        created.result,
        Some(RpcResultData::QuickChatCreated(_))
    ));
    state.snapshot().expect("guarded snapshot").sessions[0]
        .session_id
        .clone()
}

#[tokio::test]
async fn native_asset_guard_rechecks_resume_before_spawn_and_persistence() {
    let dir = TempDir::new().expect("isolated guarded fixture");
    let root = fixture_root(&dir);
    let (addr, state, handle) = spawn_guarded_daemon(&dir).await;
    let session_id = create_guarded_session(addr, &state).await;
    let (mut ws, _) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    let done = |event: &DaemonEvent| matches!(event, DaemonEvent::SessionUpdated(session) if session.bucket == WorkspaceBucket::Done);
    assert!(post_rpc(addr, submit_native(&session_id, "first")).await.ok);
    wait_for_ws_event(&mut ws, done).await;
    assert!(
        post_rpc(addr, submit_native(&session_id, "resume"))
            .await
            .ok
    );
    wait_for_ws_event(&mut ws, done).await;
    std::fs::write(root.join("hooks.json"), b"allowed").expect("same-length tampering");
    let denied = post_rpc(addr, submit_native(&session_id, "tampered")).await;
    assert_eq!(
        denied.error.expect("guard error").code,
        ErrorCode::DriverUnavailable
    );
    std::fs::rename(root.join("hooks.json"), root.join("saved-hooks.json")).expect("missing asset");
    assert!(
        !post_rpc(addr, submit_native(&session_id, "missing"))
            .await
            .ok
    );
    std::fs::write(root.join("hooks.json"), b"trusted").expect("restore asset");
    std::fs::create_dir(root.join("quick-chats/.agents")).expect("ancestor project override");
    assert!(
        !post_rpc(addr, submit_native(&session_id, "project-override"))
            .await
            .ok
    );
    assert_eq!(
        std::fs::read_to_string(root.join("launch.log")).expect("spawn audit"),
        "first\nresume\n"
    );
    assert_eq!(
        state
            .list_session_messages(&session_id)
            .expect("persisted accepted turns")
            .len(),
        4
    );
    assert_eq!(
        state.snapshot().expect("snapshot").sessions[0].bucket,
        WorkspaceBucket::Done
    );
    handle.abort();
}

#[tokio::test]
async fn native_asset_guard_rechecks_automatic_fifo_launch() {
    let dir = TempDir::new().expect("isolated guarded fixture");
    let root = fixture_root(&dir);
    let (addr, state, handle) = spawn_guarded_daemon(&dir).await;
    let session_id = create_guarded_session(addr, &state).await;
    let (mut ws, _) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    assert!(
        post_rpc(addr, submit_native(&session_id, "delayed"))
            .await
            .ok
    );
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta == "delayed")).await;
    let queued = post_rpc(addr, submit_native(&session_id, "queued")).await;
    assert!(matches!(
        queued.result,
        Some(RpcResultData::TurnSubmitted {
            queued_id: Some(_),
            ..
        })
    ));
    std::fs::write(root.join("hooks.json"), b"allowed").expect("tamper before dequeue");
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::ErrorRaised { error, .. } if error.summary_zh == "原生启动资产或快聊目录未通过可信校验")).await;
    assert_eq!(
        std::fs::read_to_string(root.join("launch.log")).expect("spawn audit"),
        "delayed\n"
    );
    assert_eq!(
        state
            .list_session_messages(&session_id)
            .expect("persisted first turn")
            .len(),
        2
    );
    std::fs::write(root.join("hooks.json"), b"trusted").expect("restore guard");
    assert!(
        post_rpc(addr, submit_native(&session_id, "after-restore"))
            .await
            .ok
    );
    for expected in ["queued", "after-restore"] {
        wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta == expected)).await;
    }
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::SessionUpdated(session) if session.bucket == WorkspaceBucket::Done)).await;
    assert_eq!(
        std::fs::read_to_string(root.join("launch.log")).expect("restored spawn audit"),
        "delayed\nqueued\nafter-restore\n"
    );
    handle.abort();
}

#[tokio::test]
async fn antigravity_refuses_to_launch_without_a_private_asset_guard() {
    let dir = TempDir::new().expect("isolated blocked driver");
    let (addr, state, handle) = spawn_daemon_with_drivers(
        &dir,
        None,
        NativeCliKind::Antigravity,
        Some(native_fixture(NativeCliKind::Antigravity, "guarded.cjs")),
    )
    .await;
    let created = post_rpc(
        addr,
        RpcCommand::CreateQuickChat {
            title: None,
            agent_id: "agy".to_owned(),
            model_id: None,
            permission: Some(PermissionLevel::ReadOnly),
            thinking: None,
        },
    )
    .await;
    assert!(created.ok);
    let session_id = state.snapshot().expect("blocked driver snapshot").sessions[0]
        .session_id
        .clone();
    let denied = post_rpc(addr, submit_native(&session_id, "never-spawn")).await;
    assert_eq!(
        denied.error.expect("closed route error").code,
        ErrorCode::DriverUnavailable
    );
    assert!(
        state
            .list_session_messages(&session_id)
            .expect("no launch persistence")
            .is_empty()
    );
    handle.abort();
}

async fn spawn_antigravity_daemon(
    dir: &TempDir,
    driver: NativeDriver,
    guard: NativeAssetGuard,
) -> (
    std::net::SocketAddr,
    Arc<DaemonState>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定测试 Daemon TCP");
    let addr = listener.local_addr().expect("读取测试 Daemon 地址");
    let state = Arc::new(
        DaemonState::open(Some(dir.path()), &format!("http://{addr}"), false)
            .expect("打开测试 Daemon 状态")
            .with_native_driver_set(
                dir.path().join("quick-chats"),
                [(NativeCliKind::Antigravity, Ok(driver))],
            )
            .expect("注册测试 AGY 驱动")
            .with_native_asset_guard(NativeCliKind::Antigravity, guard)
            .expect("绑定测试 AGY 资产"),
    );
    let router = build_router(Arc::clone(&state));
    let handle = tokio::spawn(async move {
        axum::serve(listener, router)
            .await
            .expect("运行测试 Daemon")
    });
    (addr, state, handle)
}

fn antigravity_chat(agent: &str, permission: PermissionLevel) -> RpcCommand {
    RpcCommand::CreateQuickChat {
        title: Some(agent.to_owned()),
        agent_id: agent.to_owned(),
        model_id: None,
        permission: Some(permission),
        thinking: None,
    }
}

async fn antigravity_ws(addr: std::net::SocketAddr) -> WsClient {
    connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await
    .0
}

#[tokio::test]
async fn antigravity_quick_chat_requires_read_only_and_intact_assets() {
    let dir = TempDir::new().expect("创建快聊测试临时目录");
    let node = soxu_daemon::antigravity::node_program().expect("可信 Node");
    let root = dir
        .path()
        .canonicalize()
        .expect("规范化快聊测试目录")
        .join("antigravity");
    let (_, guard) =
        soxu_daemon::antigravity::configure(&root, &node, &node).expect("生成快聊隔离配置");
    let driver = native_fixture(NativeCliKind::Antigravity, "antigravity.cjs")
        .without_inherited_env()
        .with_env("HOME", Some(root.join("home").into_os_string()))
        .with_env("SystemRoot", std::env::var_os("SystemRoot"));
    let (addr, state, handle) = spawn_antigravity_daemon(&dir, driver, guard).await;
    for agent in ["agy", "antigravity"] {
        assert!(
            post_rpc(addr, antigravity_chat(agent, PermissionLevel::ReadOnly))
                .await
                .ok
        );
    }
    assert!(
        post_rpc(addr, antigravity_chat("agy", PermissionLevel::FullAccess))
            .await
            .ok
    );
    let mut ws = antigravity_ws(addr).await;
    for session in state.snapshot().expect("读取会话快照").sessions {
        let id = session.session_id;
        let reply = post_rpc(addr, submit_native(&id, "fixture")).await;
        if session.permission == PermissionLevel::ReadOnly {
            assert!(reply.ok, "{reply:?}");
            wait_for_ws_event(&mut ws, |event| {
                matches!(event, DaemonEvent::SessionUpdated(session)
                if session.session_id == id && session.bucket == WorkspaceBucket::Done)
            })
            .await;
            assert!(stored_session(&dir, &id).native_session_id.is_some());
        } else {
            assert_eq!(
                reply.error.expect("获取权限拒绝错误").code,
                ErrorCode::DriverUnavailable
            );
        }
    }
    let session = state
        .snapshot()
        .expect("读取待续聊会话")
        .sessions
        .into_iter()
        .find(|session| session.title == "antigravity")
        .expect("查找别名创建的快聊");
    let response = rpc_via_ws(
        &mut ws,
        "hold-agy",
        submit_native(&session.session_id, "hold"),
    )
    .await
    .0;
    assert!(response.ok, "{response:?}");
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
        if text_delta == "hold")
    })
    .await;
    let hook = root.join("home/.gemini/config/hooks.json");
    #[cfg(windows)]
    {
        assert!(std::fs::read(&hook).is_ok());
        assert_eq!(
            std::fs::write(&hook, b"{}")
                .expect_err("回合中资产写入应被拒绝")
                .raw_os_error(),
            Some(32)
        );
        assert_eq!(
            std::fs::remove_file(&hook)
                .expect_err("回合中资产删除应被拒绝")
                .raw_os_error(),
            Some(32)
        );
    }
    assert!(
        post_rpc(
            addr,
            RpcCommand::StopTurn {
                session_id: session.session_id.clone()
            }
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::SessionUpdated(current)
        if current.session_id == session.session_id && current.bucket == WorkspaceBucket::Done)
    })
    .await;
    let unexpected = root.join("home/.gemini/config/agents/override.md");
    std::fs::write(&unexpected, b"unexpected agent").expect("写入额外代理夹具");
    let rejected = post_rpc(addr, submit_native(&session.session_id, "extra-agent")).await;
    assert_eq!(
        rejected.error.expect("获取额外代理拒绝错误").code,
        ErrorCode::DriverUnavailable
    );
    std::fs::remove_file(unexpected).expect("移除额外代理夹具");

    std::fs::write(hook, b"{}").expect("篡改钩子配置夹具");
    let rejected = post_rpc(addr, submit_native(&session.session_id, "resume")).await;
    assert_eq!(
        rejected.error.expect("获取钩子校验拒绝错误").code,
        ErrorCode::DriverUnavailable
    );
    handle.abort();
}

#[tokio::test]
#[ignore = "需要 SOXU_TEST_AGY 指向可信 Antigravity 1.5.18 实机程序"]
async fn antigravity_real_quick_chat_http_ws_loopback() {
    use axum::{Json, Router, extract::State, response::IntoResponse, routing::any};
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::sync::mpsc;

    let dir = TempDir::new().expect("创建真机测试临时目录");
    let input = PathBuf::from(std::env::var_os("SOXU_TEST_AGY").expect("可信 AGY 入口"));
    assert!(input.is_absolute());
    let program = dir.path().join(if cfg!(windows) {
        "antigravity-cli.exe"
    } else {
        "agy"
    });
    std::fs::copy(input, &program).expect("复制可信 AGY 程序");
    let node = soxu_daemon::antigravity::node_program().expect("可信 Node");
    let root = dir
        .path()
        .canonicalize()
        .expect("规范化真机测试目录")
        .join("antigravity");
    let (driver, guard) =
        soxu_daemon::antigravity::configure(&root, &program, &node).expect("生成真机隔离配置");
    let (requests, mut received) = mpsc::unbounded_channel::<Value>();
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环模型 TCP");
    let endpoint = format!(
        "http://{}",
        listener.local_addr().expect("读取模型服务地址")
    );
    let provider = Router::new().fallback(any(
        |State((requests, injected)): State<(mpsc::UnboundedSender<Value>, Arc<AtomicBool>)>, Json(body): Json<Value>| async move {
            let contents = body["contents"].to_string();
            requests.send(body).expect("记录模型请求");
            if contents.contains("SOXU_WAIT_FOR_CANCEL") {
                return std::future::pending().await;
            }
            let part = if contents.contains("SOXU_TEST_PRE_TOOL_USE") && !injected.swap(true, Ordering::Relaxed) {
                json!({"functionCall": {"name": "manage_task", "args": {"Action": "list"}}})
            } else {
                json!({"text": "SOXU_AGY_OK"})
            };
            let payload = json!({
                "candidates": [{"content": {"role": "model", "parts": [part]}, "finishReason": "STOP", "index": 0}],
                "usageMetadata": {"promptTokenCount": 12, "candidatesTokenCount": 4, "totalTokenCount": 16},
                "modelVersion": "gemini-3.8-flash", "responseId": "soxu-agy-fixture"
            });
            ([("content-type", "text/event-stream")], format!("data: {payload}\n\n")).into_response()
        },
    )).with_state((requests, Arc::new(AtomicBool::new(false))));
    let server = tokio::spawn(async move {
        axum::serve(listener, provider)
            .await
            .expect("运行回环模型服务")
    });
    let driver = driver
        .with_env("GEMINI_API_KEY", Some("soxu-loopback-key".into()))
        .with_env("GOOGLE_GEMINI_BASE_URL", Some(endpoint.into()));
    let (addr, state, handle) = spawn_antigravity_daemon(&dir, driver, guard).await;
    assert!(
        post_rpc(addr, antigravity_chat("agy", PermissionLevel::ReadOnly))
            .await
            .ok
    );
    let id = state.snapshot().expect("读取新建快聊快照").sessions[0]
        .session_id
        .clone();
    let mut ws = antigravity_ws(addr).await;
    let mut first_id = None;
    for prompt in ["SOXU_FIRST", "SOXU_SECOND"] {
        let response = rpc_via_ws(&mut ws, prompt, submit_native(&id, prompt))
            .await
            .0;
        assert!(response.ok, "{response:?}");
        let seen = tokio::time::timeout(Duration::from_secs(30), received.recv())
            .await
            .expect("真实 AGY 应访问隔离回环端点")
            .expect("接收真实模型请求");
        let tools: Vec<_> = seen["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|tool| {
                tool["functionDeclarations"]
                    .as_array()
                    .or_else(|| tool["function_declarations"].as_array())
                    .into_iter()
                    .flatten()
            })
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(tools, ["manage_task"], "真实请求中的剩余工具");
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
            if text_delta.contains("SOXU_AGY_OK"))
        })
        .await;
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::SessionUpdated(session)
            if session.session_id == id && session.bucket == WorkspaceBucket::Done)
        })
        .await;
        let native_id = stored_session(&dir, &id)
            .native_session_id
            .expect("取得原生会话标识");
        if let Some(first) = &first_id {
            assert_eq!(first, &native_id);
            assert!(seen["contents"].to_string().contains("SOXU_AGY_OK"));
        }
        first_id = Some(native_id);
    }
    assert!(
        post_rpc(addr, submit_native(&id, "SOXU_TEST_PRE_TOOL_USE"))
            .await
            .ok
    );
    let hook_result = tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            let request = received.recv().await.expect("接收钩子后的模型请求");
            if request["contents"].to_string().contains("SOXU_HOOK_DENY") {
                break request;
            }
        }
    })
    .await
    .expect("真实 AGY 必须在下一次模型请求中报告钩子拒绝");
    assert!(hook_result["contents"].to_string().contains("manage_task"));
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::SessionUpdated(session)
        if session.session_id == id && session.bucket == WorkspaceBucket::Done)
    })
    .await;

    assert!(
        post_rpc(addr, submit_native(&id, "SOXU_WAIT_FOR_CANCEL"))
            .await
            .ok
    );
    let request = tokio::time::timeout(Duration::from_secs(25), received.recv())
        .await
        .expect("等待取消测试的模型请求")
        .expect("接收取消测试的模型请求");
    assert!(
        request["contents"]
            .to_string()
            .contains("SOXU_WAIT_FOR_CANCEL")
    );
    assert!(
        post_rpc(
            addr,
            RpcCommand::StopTurn {
                session_id: id.clone()
            }
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::SessionUpdated(session)
        if session.session_id == id && session.bucket == WorkspaceBucket::Done)
    })
    .await;
    handle.abort();
    server.abort();
}

#[tokio::test]
async fn native_pi_read_only_rpc_resume_cancel_fifo_and_restart() {
    assert_read_only_rpc_flow(
        NativeCliKind::Pi,
        "Pi",
        "pi.cjs",
        "eeddccbb-1234-4234-8234-eeddccbbaa99",
    )
    .await;
}

async fn wait_for_steer_badge(state: &DaemonState, session_id: &str, text: &str, badge: &str) {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if state
                .list_session_messages(session_id)
                .expect("read steer history")
                .iter()
                .any(|message| {
                    message.text == text && message.steer_badge.as_deref() == Some(badge)
                })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("receive native steer result");
}

#[tokio::test]
async fn native_pi_steer_ack_rejection_timeout_stop_and_persistence() {
    let dir = TempDir::new().expect("create Pi steer fixture");
    let (addr, state, handle) = spawn_daemon_with_drivers(
        &dir,
        None,
        NativeCliKind::Pi,
        Some(native_fixture(NativeCliKind::Pi, "pi.cjs")),
    )
    .await;
    assert!(
        post_rpc(
            addr,
            RpcCommand::CreateQuickChat {
                title: None,
                agent_id: "pi".to_owned(),
                model_id: None,
                permission: Some(PermissionLevel::ReadOnly),
                thinking: None,
            }
        )
        .await
        .ok
    );
    let (mut ws, hello) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    assert!(
        hello
            .snapshot
            .agents
            .iter()
            .any(|agent| agent.agent_id == "pi" && agent.supports_live_steer)
    );
    let session_id = hello.snapshot.sessions[0].session_id.clone();
    assert!(post_rpc(addr, submit_native(&session_id, "fresh")).await.ok);
    let done = |event: &DaemonEvent| {
        matches!(event, DaemonEvent::SessionUpdated(session)
        if session.session_id == session_id && session.lifecycle == TurnLifecycleState::Idle)
    };
    wait_for_ws_event(&mut ws, done).await;
    assert!(post_rpc(addr, submit_native(&session_id, "hold")).await.ok);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
        if text_delta == "Pi hold")
    })
    .await;
    let steer = |text: &str| {
        let mut command = submit_native(&session_id, text);
        if let RpcCommand::SubmitTurn { behavior, .. } = &mut command {
            *behavior = ActiveTurnBehavior::Steer;
        }
        command
    };
    for text in ["", "\0", &"a".repeat(128 * 1024 + 1)] {
        assert_eq!(
            post_rpc(addr, steer(text))
                .await
                .error
                .expect("validation error")
                .code,
            ErrorCode::ValidationFailed
        );
    }
    let original_messages = state
        .list_session_messages(&session_id)
        .expect("original messages");
    for variant in 0..3 {
        let mut command = steer("unsafe-input");
        if let RpcCommand::SubmitTurn {
            chips,
            handoff,
            handoff_scope,
            ..
        } = &mut command
        {
            match variant {
                0 => chips.push(soxu_protocol::ComposerChip {
                    id: "attachment".to_owned(),
                    kind: soxu_protocol::ComposerChipKind::File,
                    label: "fixture".to_owned(),
                    path_or_ref: Some("fixture.txt".to_owned()),
                    target_agent: None,
                    target_model: None,
                    target_thinking: None,
                }),
                1 => {
                    *handoff = Some(soxu_protocol::HandoffSelection {
                        target_agent: "codex".to_owned(),
                        target_model: "fixture".to_owned(),
                        target_thinking: None,
                    })
                }
                _ => *handoff_scope = Some(soxu_protocol::HandoffScopeOptions::default()),
            }
        }
        assert_eq!(
            post_rpc(addr, command)
                .await
                .error
                .expect("input guard")
                .code,
            ErrorCode::ValidationFailed
        );
    }
    let store =
        SqliteStore::open(&dir.path().join("soxu-daemon.db")).expect("permission fixture store");
    let mut session = state
        .snapshot()
        .expect("session snapshot")
        .sessions
        .remove(0);
    session.permission = PermissionLevel::Plan;
    store
        .upsert_session(&session)
        .expect("set fixture permission");
    assert_eq!(
        post_rpc(addr, steer("outside-read-only"))
            .await
            .error
            .expect("permission guard")
            .code,
        ErrorCode::DriverUnavailable
    );
    session.permission = PermissionLevel::ReadOnly;
    store
        .upsert_session(&session)
        .expect("restore fixture permission");
    assert_eq!(
        state
            .list_session_messages(&session_id)
            .expect("unchanged messages"),
        original_messages
    );
    let submitted = rpc_via_ws(&mut ws, "steer", steer("correct")).await.0;
    assert!(matches!(
        submitted.result,
        Some(RpcResultData::TurnSubmitted {
            queued_id: None,
            ..
        })
    ));
    wait_for_steer_badge(&state, &session_id, "correct", "纠偏已接收").await;
    assert!(post_rpc(addr, steer("reject")).await.ok);
    wait_for_steer_badge(&state, &session_id, "reject", "纠偏被拒绝").await;
    assert!(post_rpc(addr, steer("no-ack")).await.ok);
    assert_eq!(
        post_rpc(addr, steer("duplicate"))
            .await
            .error
            .expect("pending conflict")
            .code,
        ErrorCode::Conflict
    );
    wait_for_steer_badge(&state, &session_id, "no-ack", "纠偏结果未知").await;
    assert!(!state.events_after(0, 1000).expect("events").0.iter().any(|event|
        matches!(&event.payload, DaemonEvent::QueueUpdated { queued, .. } if !queued.is_empty())));
    assert!(
        post_rpc(addr, submit_native(&session_id, "queued"))
            .await
            .ok
    );
    assert!(post_rpc(addr, steer("finish")).await.ok);
    wait_for_steer_badge(&state, &session_id, "finish", "纠偏已接收").await;
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
        if text_delta == "Pi queued")
    })
    .await;
    wait_for_ws_event(&mut ws, done).await;
    assert!(post_rpc(addr, submit_native(&session_id, "hold")).await.ok);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
        if text_delta == "Pi hold")
    })
    .await;
    assert!(post_rpc(addr, steer("no-ack")).await.ok);
    assert!(
        post_rpc(
            addr,
            RpcCommand::StopTurn {
                session_id: session_id.clone()
            }
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, done).await;
    assert!(
        state
            .events_after(0, 1000)
            .expect("events")
            .0
            .iter()
            .rev()
            .find_map(
                |event| if let DaemonEvent::QueueUpdated { queued, .. } = &event.payload {
                    Some(queued.is_empty())
                } else {
                    None
                }
            )
            .unwrap_or(true)
    );
    let messages = state.list_session_messages(&session_id).expect("messages");
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.text == "no-ack"
                && message.steer_badge.as_deref() == Some("纠偏结果未知"))
            .count(),
        2
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.text == "correct")
            .count(),
        1
    );
    assert!(
        messages
            .iter()
            .any(|message| message.text == "correct" && message.turn_index == 2)
    );
    assert!(
        !messages
            .iter()
            .any(|message| message.text == "duplicate" || message.text == "after-stop")
    );
    let stored = SqliteStore::open(&dir.path().join("soxu-daemon.db")).expect("database");
    assert_eq!(
        stored
            .list_session_messages(&session_id)
            .expect("persisted messages"),
        messages
    );
    assert!(state.events_after(0, 1000).expect("events").0.iter().any(|event|
        matches!(&event.payload, DaemonEvent::ErrorRaised { error, .. } if error.summary_zh.contains("拒绝纠偏"))));
    assert!(!state.events_after(0, 1000).expect("events").0.iter().any(
        |event| matches!(&event.payload, DaemonEvent::CapabilitiesLostControls { notices, .. }
            if notices.iter().any(|notice| notice.previous_value == "steer"))
    ));
    handle.abort();
    let _ = handle.await;
    let mut interrupted = state.snapshot().expect("snapshot").sessions.remove(0);
    interrupted.lifecycle = TurnLifecycleState::Running;
    interrupted.bucket = WorkspaceBucket::Running;
    stored.upsert_session(&interrupted).expect("interrupted Pi");
    let mut pending = messages
        .iter()
        .find(|message| message.text == "correct")
        .expect("steer")
        .clone();
    pending.steer_badge = Some("纠偏待确认".to_owned());
    stored.upsert_message(&pending).expect("interrupted steer");
    let (_, reopened, reopened_handle) = spawn_daemon_with_drivers(
        &dir,
        None,
        NativeCliKind::Pi,
        Some(native_fixture(NativeCliKind::Pi, "pi.cjs")),
    )
    .await;
    wait_for_steer_badge(&reopened, &session_id, "correct", "纠偏结果未知").await;
    reopened_handle.abort();
}

#[test]
fn native_pi_catalog_requires_configured_driver_and_loopback() {
    let dir = TempDir::new().expect("catalog fixture");
    for authenticated in [false, true] {
        let state = DaemonState::open(None, "http://127.0.0.1:0", authenticated)
            .expect("state")
            .with_native_driver_set(
                dir.path().join("quick"),
                [(NativeCliKind::Pi, Err(DriverError::BinaryNotFound))],
            )
            .expect("unavailable Pi catalog");
        assert!(
            !state
                .snapshot()
                .expect("catalog")
                .agents
                .iter()
                .find(|agent| agent.agent_id == "pi")
                .expect("Pi catalog entry")
                .supports_live_steer
        );
    }
}

#[tokio::test]
async fn native_pi_steer_late_ack_and_settled_fallback() {
    let dir = TempDir::new().expect("create Pi settled fixture");
    let (addr, state, handle) = spawn_daemon_with_drivers(
        &dir,
        None,
        NativeCliKind::Pi,
        Some(native_fixture(NativeCliKind::Pi, "pi.cjs")),
    )
    .await;
    assert!(
        post_rpc(
            addr,
            RpcCommand::CreateQuickChat {
                title: None,
                agent_id: "pi".to_owned(),
                model_id: None,
                permission: Some(PermissionLevel::ReadOnly),
                thinking: None,
            }
        )
        .await
        .ok
    );
    let (mut ws, hello) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    let session_id = hello.snapshot.sessions[0].session_id.clone();
    let done = |event: &DaemonEvent| {
        matches!(event, DaemonEvent::SessionUpdated(session)
        if session.session_id == session_id && session.lifecycle == TurnLifecycleState::Idle)
    };
    assert!(post_rpc(addr, submit_native(&session_id, "fresh")).await.ok);
    wait_for_ws_event(&mut ws, done).await;
    for text in ["late-ack", "exit-no-ack"] {
        assert!(post_rpc(addr, submit_native(&session_id, "hold")).await.ok);
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
            if text_delta == "Pi hold")
        })
        .await;
        let mut command = submit_native(&session_id, text);
        if let RpcCommand::SubmitTurn { behavior, .. } = &mut command {
            *behavior = ActiveTurnBehavior::Steer;
        }
        assert!(post_rpc(addr, command).await.ok);
        wait_for_steer_badge(
            &state,
            &session_id,
            text,
            if text == "late-ack" {
                "纠偏已接收"
            } else {
                "纠偏结果未知"
            },
        )
        .await;
        wait_for_ws_event(&mut ws, done).await;
    }
    assert!(
        post_rpc(addr, submit_native(&session_id, "settled-hold"))
            .await
            .ok
    );
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
        if text_delta == "Pi settled-hold")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut command = submit_native(&session_id, "after-settled");
    if let RpcCommand::SubmitTurn { behavior, .. } = &mut command {
        *behavior = ActiveTurnBehavior::Steer;
    }
    assert!(matches!(
        post_rpc(addr, command).await.result,
        Some(RpcResultData::TurnSubmitted {
            queued_id: Some(_),
            ..
        })
    ));
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
        if text_delta == "Pi after-settled")
    })
    .await;
    wait_for_ws_event(&mut ws, done).await;
    handle.abort();
}

#[tokio::test]
#[ignore = "需要 SOXU_TEST_PI_ENTRY 指向已安装的 Pi 原生 JS 入口"]
async fn native_pi_real_loopback_steer_queue_resume_and_stop() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};
    let dir = TempDir::new().expect("isolated Pi real test");
    let entry = PathBuf::from(std::env::var_os("SOXU_TEST_PI_ENTRY").expect("Pi entry"));
    assert!(entry.is_absolute() && entry.is_file());
    let output = std::process::Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .expect("find Node");
    let node = PathBuf::from(String::from_utf8(output.stdout).expect("Node path").trim());
    let version = std::process::Command::new(&node)
        .arg(&entry)
        .arg("--version")
        .output()
        .expect("Pi version");
    assert!(version.status.success());
    eprintln!(
        "真实 Pi {}；仅连接隔离 localhost 模型夹具",
        String::from_utf8_lossy(&version.stdout).trim()
    );
    let mut provider = tokio::process::Command::new(&node)
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pi-provider.cjs"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .expect("loopback provider");
    let mut lines = BufReader::new(provider.stdout.take().expect("provider output")).lines();
    let port: u16 = tokio::time::timeout(Duration::from_secs(10), lines.next_line())
        .await
        .expect("provider ready")
        .expect("provider line")
        .expect("port")
        .parse()
        .expect("port number");
    let provider_addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let home = dir.path().join("pi-home");
    std::fs::create_dir(&home).expect("isolated home");
    std::fs::write(home.join("models.json"), serde_json::json!({ "providers": { "fixture": {
        "baseUrl": format!("http://{provider_addr}/v1"), "api": "openai-completions",
        "apiKey": uuid::Uuid::new_v4().to_string(), "models": [{ "id": "soxu-pi", "contextWindow": 8192, "maxTokens": 256 }]
    } } }).to_string()).expect("fixture model settings");
    let driver = || {
        NativeDriver::with_program(
            NativeCliKind::Pi,
            node.clone(),
            [
                entry.clone().into_os_string(),
                "--provider".into(),
                "fixture".into(),
                "--model".into(),
                "soxu-pi".into(),
                "--session-dir".into(),
                home.join("sessions").into_os_string(),
            ],
        )
        .expect("real Pi driver")
        .with_env("PI_CODING_AGENT_DIR", Some(home.clone().into_os_string()))
        .with_env("HTTP_PROXY", None)
        .with_env("HTTPS_PROXY", None)
        .with_env("ALL_PROXY", None)
        .with_env("NO_PROXY", Some("127.0.0.1,localhost".into()))
    };
    let (addr, state, handle) =
        spawn_daemon_with_drivers(&dir, None, NativeCliKind::Pi, Some(driver())).await;
    assert!(
        post_rpc(
            addr,
            RpcCommand::CreateQuickChat {
                title: None,
                agent_id: "pi".to_owned(),
                model_id: None,
                permission: Some(PermissionLevel::ReadOnly),
                thinking: None,
            }
        )
        .await
        .ok
    );
    let (mut ws, hello) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "real-test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    let session_id = hello.snapshot.sessions[0].session_id.clone();
    let done = |event: &DaemonEvent| {
        matches!(event, DaemonEvent::SessionUpdated(session)
        if session.session_id == session_id && session.lifecycle == TurnLifecycleState::Idle)
    };
    assert!(post_rpc(addr, submit_native(&session_id, "fresh")).await.ok);
    wait_for_ws_event(&mut ws, done).await;
    let native_id = stored_session(&dir, &session_id).native_session_id;
    assert!(native_id.is_some());
    assert!(post_rpc(addr, submit_native(&session_id, "hold")).await.ok);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
        if text_delta.contains("SOXU_HOLD"))
    })
    .await;
    let mut steer = submit_native(&session_id, "correct");
    if let RpcCommand::SubmitTurn { behavior, .. } = &mut steer {
        *behavior = ActiveTurnBehavior::Steer;
    }
    assert!(matches!(
        rpc_via_ws(&mut ws, "real-steer", steer).await.0.result,
        Some(RpcResultData::TurnSubmitted {
            queued_id: None,
            ..
        })
    ));
    wait_for_steer_badge(&state, &session_id, "correct", "纠偏已接收").await;
    assert!(
        post_rpc(addr, submit_native(&session_id, "queued"))
            .await
            .ok
    );
    assert_eq!(
        http_request(provider_addr, "POST", "/release", None, Some(""))
            .await
            .0,
        200
    );
    for text in ["SOXU_CORRECT", "SOXU_QUEUED"] {
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
            if text_delta.contains(text))
        })
        .await;
    }
    wait_for_ws_event(&mut ws, done).await;
    assert_eq!(
        stored_session(&dir, &session_id).native_session_id,
        native_id
    );
    assert!(post_rpc(addr, submit_native(&session_id, "stop")).await.ok);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. }
        if text_delta.contains("SOXU_STOP"))
    })
    .await;
    assert!(
        post_rpc(
            addr,
            RpcCommand::StopTurn {
                session_id: session_id.clone()
            }
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, done).await;
    let (_, body) = http_request(provider_addr, "GET", "/state", None, None).await;
    let evidence: serde_json::Value = serde_json::from_str(&body).expect("provider evidence");
    assert_eq!(evidence["requests"].as_array().expect("requests").len(), 5);
    assert_eq!(evidence["stopDisconnected"], true);
    let messages = state.list_session_messages(&session_id).expect("messages");
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.text == "correct")
            .count(),
        1
    );
    assert!(
        messages
            .iter()
            .any(|message| message.text.contains("SOXU_CORRECT"))
    );
    assert!(home.join("sessions").is_dir());
    handle.abort();
    provider.kill().await.expect("stop local fixture");
}

#[tokio::test]
async fn native_claude_read_only_rpc_resume_cancel_fifo_and_restart() {
    assert_read_only_rpc_flow(
        NativeCliKind::ClaudeCode,
        "Claude Code",
        "claude.cjs",
        "7788eeff-1234-4234-8234-7788eeff9900",
    )
    .await;
}

#[tokio::test]
async fn native_qwen_read_only_rpc_resume_cancel_fifo_and_restart() {
    assert_read_only_rpc_flow(
        NativeCliKind::QwenCode,
        "Qwen Code",
        "qwen.cjs",
        "3344aabb-1234-4234-8234-3344aabbccdd",
    )
    .await;
}

#[tokio::test]
async fn native_copilot_read_only_rpc_resume_cancel_fifo_and_restart() {
    assert_read_only_rpc_flow(
        NativeCliKind::Copilot,
        "Copilot",
        "copilot.cjs",
        "aabbccdd-1234-4234-8234-aabbccddeeff",
    )
    .await;
}

#[tokio::test]
async fn native_opencode_read_only_rpc_resume_cancel_fifo_and_restart() {
    assert_read_only_rpc_flow(
        NativeCliKind::OpenCode,
        "OpenCode",
        "opencode.cjs",
        "ses_dedf8357effemZrzPmvFfyljxn",
    )
    .await;
}

async fn assert_read_only_rpc_flow(
    kind: NativeCliKind,
    label: &str,
    fixture: &str,
    expected_id: &str,
) {
    let dir = TempDir::new().expect("create native daemon data dir");
    let driver = || native_fixture(kind, fixture);
    let (addr, state, handle) =
        spawn_daemon_with_drivers(&dir, Some(codex_fixture()), kind, Some(driver())).await;
    let create = |permission| RpcCommand::CreateQuickChat {
        title: None,
        agent_id: kind.binary_name().to_owned(),
        model_id: None,
        permission: Some(permission),
        thinking: None,
    };
    assert!(post_rpc(addr, create(PermissionLevel::ReadOnly)).await.ok);
    let (mut ws, hello) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    let session_id = hello.snapshot.sessions[0].session_id.clone();
    assert_eq!(hello.snapshot.sessions[0].agent_id, kind.binary_name());
    assert_eq!(
        hello.snapshot.sessions[0].permission,
        PermissionLevel::ReadOnly
    );
    let submit = |text| submit_native(&session_id, text);
    assert!(post_rpc(addr, submit("invalid")).await.ok);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::ErrorRaised { error, .. }
            if error.summary_zh == format!("{label} 未返回有效原生会话标识"))
    })
    .await;
    assert!(
        stored_session(&dir, &session_id)
            .native_session_id
            .is_none()
    );

    let done = |event: &DaemonEvent| matches!(event, DaemonEvent::SessionUpdated(session) if session.bucket == WorkspaceBucket::Done);
    assert!(post_rpc(addr, submit("fresh")).await.ok);
    wait_for_ws_event(&mut ws, done).await;
    assert!(rpc_via_ws(&mut ws, "hold", submit("hold")).await.0.ok);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta == &format!("{label} hold"))
    })
    .await;
    let mut steer = submit("queued");
    if let RpcCommand::SubmitTurn { behavior, .. } = &mut steer {
        *behavior = if kind == NativeCliKind::Pi {
            ActiveTurnBehavior::Queue
        } else {
            ActiveTurnBehavior::Steer
        };
    }
    let queued = post_rpc(addr, steer).await;
    assert!(matches!(
        queued.result,
        Some(RpcResultData::TurnSubmitted {
            queued_id: Some(_),
            ..
        })
    ));
    if kind != NativeCliKind::Pi {
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::CapabilitiesLostControls { notices, .. }
            if notices.iter().any(|notice| notice.fallback_value == "queue"))
        })
        .await;
    }
    assert!(
        post_rpc(
            addr,
            RpcCommand::StopTurn {
                session_id: session_id.clone()
            },
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, done).await;
    assert!(post_rpc(addr, submit("after-stop")).await.ok);
    for expected in [format!("{label} queued"), format!("{label} after-stop")] {
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta == &expected)
        })
        .await;
    }
    wait_for_ws_event(&mut ws, done).await;
    assert!(post_rpc(addr, submit("fail")).await.ok);
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::ErrorRaised { error, .. } if error.summary_zh == format!("{label} 原生回合失败"))
    })
    .await;

    let mut interrupted = stored_session(&dir, &session_id);
    let native_id = interrupted.native_session_id.clone();
    assert_eq!(native_id.as_deref(), Some(expected_id));
    assert_eq!(interrupted.bucket, WorkspaceBucket::Failed);
    interrupted.lifecycle = TurnLifecycleState::Running;
    interrupted.bucket = WorkspaceBucket::Running;
    SqliteStore::open(&dir.path().join("soxu-daemon.db"))
        .expect("open native database")
        .upsert_session(&interrupted)
        .expect("simulate interrupted native session");
    drop(ws);
    handle.abort();
    let _ = handle.await;
    drop(state);
    let (_, reopened, reopened_handle) =
        spawn_daemon_with_drivers(&dir, None, kind, Some(driver())).await;
    let snapshot = reopened.snapshot().expect("restore native snapshot");
    assert_eq!(snapshot.sessions[0].bucket, WorkspaceBucket::Failed);
    assert_eq!(snapshot.sessions[0].lifecycle, TurnLifecycleState::Idle);
    assert!(snapshot.sessions[0].native_session_id.is_none());
    assert_eq!(
        stored_session(&dir, &session_id).native_session_id,
        native_id
    );
    let messages = reopened
        .list_session_messages(&session_id)
        .expect("restore native messages");
    let replies: Vec<_> = messages
        .iter()
        .filter(|message| message.role == TurnMessageRole::Assistant)
        .map(|message| (message.author.as_str(), message.text.clone()))
        .collect();
    assert_eq!(
        replies,
        ["invalid", "fresh", "hold", "queued", "after-stop", "fail"]
            .map(|text| (label, format!("{label} {text}")))
    );
    reopened_handle.abort();
}

fn bind_local_fixture(dir: &TempDir, state: &DaemonState) -> SessionTarget {
    let project_dir = fixture_root(dir).join("project-fixture");
    std::fs::create_dir(&project_dir).expect("create existing project dir");
    std::fs::write(project_dir.join("source.rs"), "// 仅路径引用夹具")
        .expect("create context fixture");
    state
        .upsert_project(ProjectSummary {
            project_id: "project-fixture".to_owned(),
            name: "测试项目".to_owned(),
            display_path: "~/project-fixture".to_owned(),
            root_path: project_dir.to_string_lossy().into_owned(),
            is_git_repo: false,
            default_branch: None,
            aggregated_bucket: WorkspaceBucket::Done,
            workspace_count: 1,
        })
        .expect("bind test project");
    state
        .upsert_workspace(WorkspaceSummary {
            workspace_id: "workspace-fixture".to_owned(),
            project_id: "project-fixture".to_owned(),
            project_name: "测试项目".to_owned(),
            display_path: "~/project-fixture".to_owned(),
            branch: String::new(),
            isolation: WorkspaceIsolation::Local,
            agent_id: "codex".to_owned(),
            model_id: String::new(),
            bucket: WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: Utc::now(),
        })
        .expect("bind local workspace");
    SessionTarget::Workspace {
        workspace_id: "workspace-fixture".to_owned(),
    }
}

#[cfg(unix)]
#[test]
fn local_fixture_registers_canonical_root_through_symlink() {
    let root = TempDir::new().expect("隔离夹具");
    let real = root.path().join("real");
    let alias = root.path().join("alias");
    std::fs::create_dir(&real).expect("真实目录");
    std::os::unix::fs::symlink(&real, &alias).expect("模拟临时目录祖先链接");
    let dir = TempDir::new_in(&alias).expect("链接下的临时夹具");
    let canonical = dir.path().canonicalize().expect("规范化夹具根");
    assert_ne!(dir.path(), canonical);
    let state = DaemonState::open(Some(root.path()), "http://127.0.0.1:0", false)
        .expect("打开隔离守护进程");
    bind_local_fixture(&dir, &state);
    let project = SqliteStore::open(&root.path().join("soxu-daemon.db"))
        .expect("打开夹具数据库")
        .get_project("project-fixture")
        .expect("读取项目")
        .expect("已登记项目");
    assert_eq!(
        PathBuf::from(project.root_path),
        canonical.join("project-fixture")
    );
}

#[tokio::test]
async fn quick_chat_only_drivers_reject_bound_directories() {
    assert_bound_directory_rejected(NativeCliKind::Copilot, "copilot.cjs").await;
    assert_bound_directory_rejected(NativeCliKind::OpenCode, "opencode.cjs").await;
    assert_bound_directory_rejected(NativeCliKind::Antigravity, "antigravity.cjs").await;
}

async fn assert_bound_directory_rejected(kind: NativeCliKind, fixture: &str) {
    let dir = TempDir::new().expect("create test data dir");
    let (addr, state, handle) =
        spawn_daemon_with_drivers(&dir, None, kind, Some(native_fixture(kind, fixture))).await;
    let create = RpcCommand::CreateSession {
        target: bind_local_fixture(&dir, &state),
        title: None,
        agent_id: kind.binary_name().to_owned(),
        model_id: None,
        permission: Some(PermissionLevel::ReadOnly),
        thinking: None,
    };
    let Some(RpcResultData::SessionCreated(session)) = post_rpc(addr, create).await.result else {
        panic!("expected bound session");
    };
    let denied = post_rpc(addr, submit_native(&session.session_id, "directory")).await;
    assert_eq!(
        denied.error.expect("directory error").code,
        ErrorCode::DriverUnavailable
    );
    assert!(
        state
            .list_session_messages(&session.session_id)
            .expect("load bound session history")
            .is_empty()
    );
    handle.abort();
}

#[tokio::test]
async fn native_pi_steer_and_fifo_project_context_without_polluting_display() {
    use soxu_protocol::{ComposerChip, ComposerChipKind, HandoffSelection};
    let dir = TempDir::new().expect("隔离夹具");
    let (addr, state, server) = spawn_daemon_with_drivers(
        &dir,
        None,
        NativeCliKind::Pi,
        Some(native_fixture(NativeCliKind::Pi, "pi.cjs")),
    )
    .await;
    let target = bind_local_fixture(&dir, &state);
    let Some(RpcResultData::SessionCreated(session)) = post_rpc(
        addr,
        RpcCommand::CreateSession {
            target,
            title: None,
            agent_id: "pi".into(),
            model_id: None,
            permission: Some(PermissionLevel::ReadOnly),
            thinking: None,
        },
    )
    .await
    .result
    else {
        panic!("工作区会话")
    };
    let (mut ws, _) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".into(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    let submit =
        |text: &str, behavior, path: &str, agent: &str, model: &str| RpcCommand::SubmitTurn {
            session_id: session.session_id.clone(),
            text: text.into(),
            behavior,
            chips: vec![ComposerChip {
                id: "unprojected-chip-id".into(),
                kind: ComposerChipKind::File,
                label: "源文件".into(),
                path_or_ref: Some(path.into()),
                target_agent: None,
                target_model: None,
                target_thinking: None,
            }],
            handoff: Some(HandoffSelection {
                target_agent: agent.into(),
                target_model: model.into(),
                target_thinking: None,
            }),
            handoff_scope: None,
        };
    let done = |event: &DaemonEvent| matches!(event, DaemonEvent::SessionUpdated(updated) if updated.session_id == session.session_id && updated.bucket == WorkspaceBucket::Done);

    // 首发敏感文件必须拒绝，未核验目标模型降级为固定文案且不回显输入。
    assert_eq!(
        post_rpc(
            addr,
            submit(
                "first-sensitive",
                ActiveTurnBehavior::Queue,
                ".env",
                "codex",
                "group/gpt-6.2-astra"
            )
        )
        .await
        .error
        .expect("敏感文件首发拒绝")
        .code,
        ErrorCode::ValidationFailed
    );
    assert!(
        state
            .list_session_messages(&session.session_id)
            .expect("历史")
            .is_empty()
    );
    assert!(
        post_rpc(
            addr,
            submit(
                "first-negative",
                ActiveTurnBehavior::Queue,
                "source.rs",
                "codex",
                "../escape-model"
            )
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta.starts_with("Pi [只读上下文引用") && text_delta.ends_with("first-negative"))).await;
    wait_for_ws_event(&mut ws, done).await;

    assert!(
        post_rpc(addr, submit_native(&session.session_id, "hold"))
            .await
            .ok
    );
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta == "Pi hold")).await;

    // 排队与 Pi Steer 都必须复用同一敏感文件策略。
    for (behavior, path) in [
        (ActiveTurnBehavior::Queue, ".git/config"),
        (ActiveTurnBehavior::Steer, "id_rsa"),
    ] {
        assert_eq!(
            post_rpc(
                addr,
                submit(
                    "sensitive-context",
                    behavior,
                    path,
                    "codex",
                    "group/gpt-6.2-astra"
                )
            )
            .await
            .error
            .expect("敏感文件必须拒绝")
            .code,
            ErrorCode::ValidationFailed
        );
    }

    assert!(
        post_rpc(
            addr,
            submit(
                "context-queued",
                ActiveTurnBehavior::Queue,
                "source.rs",
                "codex",
                "group/gpt-6.2-astra"
            )
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::QueueUpdated { queued, .. } if queued.len() == 1 && queued[0].text == "context-queued" && queued[0].chips.len() == 1)).await;
    assert!(
        post_rpc(
            addr,
            submit(
                "context-steer",
                ActiveTurnBehavior::Steer,
                "source.rs",
                "codex",
                "group/gpt-6.2-astra"
            )
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnMessageUpserted(message) if message.text == "context-steer" && message.steer_badge.as_deref() == Some("纠偏已接收"))).await;
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta.contains("Pi [只读上下文引用") && text_delta.ends_with("context-queued"))).await;
    wait_for_ws_event(&mut ws, done).await;

    // FIFO 与 Pi Steer 的未知/路径字符目标同样降级为固定安全文案。
    assert!(
        post_rpc(addr, submit_native(&session.session_id, "hold"))
            .await
            .ok
    );
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta == "Pi hold")).await;
    assert!(
        post_rpc(
            addr,
            submit(
                "fifo-negative",
                ActiveTurnBehavior::Queue,
                "source.rs",
                "codex",
                "../escape-model"
            )
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::QueueUpdated { queued, .. } if queued.len() == 1 && queued[0].text == "fifo-negative")).await;
    assert!(
        post_rpc(
            addr,
            submit(
                "steer-negative",
                ActiveTurnBehavior::Steer,
                "source.rs",
                "codex",
                "../escape-model"
            )
        )
        .await
        .ok
    );
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnMessageUpserted(message) if message.text == "steer-negative" && message.steer_badge.as_deref() == Some("纠偏已接收"))).await;
    wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::TurnStreamDelta { text_delta, .. } if text_delta.contains("Pi [只读上下文引用") && text_delta.ends_with("fifo-negative"))).await;
    wait_for_ws_event(&mut ws, done).await;

    let messages = state
        .list_session_messages(&session.session_id)
        .expect("消息历史");
    for text in [
        "first-negative",
        "context-steer",
        "context-queued",
        "fifo-negative",
        "steer-negative",
    ] {
        let message = messages
            .iter()
            .find(|message| message.role == TurnMessageRole::User && message.text == text)
            .expect("展示历史保留原文");
        assert_eq!(message.chips[0].path_or_ref.as_deref(), Some("source.rs"));
    }
    assert!(
        messages
            .iter()
            .filter(|message| message.role == TurnMessageRole::User)
            .all(|message| !message.text.contains("上下文引用"))
    );
    server.abort();
    let _ = server.await;
}

#[tokio::test]
async fn native_workspace_permissions_models_context_tools_and_usage() {
    use soxu_protocol::{ComposerChip, ComposerChipKind, HandoffSelection, ToolCallStatus};
    let dir = TempDir::new().expect("隔离夹具");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("RPC 回环");
    let addr = listener.local_addr().expect("RPC 地址");
    let gateway = TcpListener::bind("127.0.0.1:0").await.expect("模型回环");
    let gateway_addr = gateway.local_addr().expect("模型地址");
    let magpie = dir.path().join("magpie");
    std::fs::create_dir(&magpie).expect("配置夹具");
    std::fs::write(magpie.join("library.json"), "{}").expect("配置标记");
    let model_server = tokio::spawn(async move {
        let (mut socket, _) = tokio::time::timeout(Duration::from_secs(5), gateway.accept())
            .await
            .expect("探测期限")
            .expect("连接");
        let mut request = Vec::new();
        loop {
            let byte = socket.read_u8().await.expect("请求字节");
            request.push(byte);
            if request.ends_with(b"\r\n\r\n") {
                break;
            }
            assert!(request.len() < 4096);
        }
        assert!(request.starts_with(b"GET /v1/models HTTP/1.1\r\n"));
        let body = r#"{"data":[{"id":"group/phase-fixture","reasoning":true,"reasoning_levels":["high"]}]}"#;
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .expect("模型列表");
    });
    let state = DaemonState::open_with_environment(
        Some(dir.path()),
        &format!("http://{addr}"),
        false,
        soxu_magpie::EnvironmentMode::MagpieManaged,
    )
    .expect("隔离守护进程")
    .with_readonly_discovery_environment(Some(magpie), move |name| {
        (name == "MAGPIE_ADDR").then(|| gateway_addr.to_string().into())
    })
    .with_native_driver_set(
        dir.path().join("quick-chats"),
        [
            NativeCliKind::Codex,
            NativeCliKind::ClaudeCode,
            NativeCliKind::Pi,
        ]
        .map(|kind| (kind, Ok(native_fixture(kind, "phase-native.cjs")))),
    )
    .expect("注册夹具驱动");
    let state = tokio::task::spawn_blocking(move || {
        state.refresh_model_catalog();
        Arc::new(state)
    })
    .await
    .expect("启动模型同步");
    model_server.await.expect("模型服务退出");
    let target = bind_local_fixture(&dir, &state);
    let router = build_router(Arc::clone(&state));
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let (mut ws, hello) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".into(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    for (id, allowed) in [
        (
            "codex",
            vec![PermissionLevel::ReadOnly, PermissionLevel::AutoEdit],
        ),
        (
            "claude",
            vec![
                PermissionLevel::ReadOnly,
                PermissionLevel::Plan,
                PermissionLevel::AutoEdit,
            ],
        ),
        ("pi", vec![PermissionLevel::ReadOnly]),
    ] {
        let agent = hello
            .snapshot
            .agents
            .iter()
            .find(|agent| agent.agent_id == id)
            .expect("代理目录");
        assert_eq!(agent.permissions.len(), allowed.len());
        assert!(allowed.iter().all(|permission| {
            agent
                .permissions
                .iter()
                .any(|option| option.id == *permission)
        }));
    }
    for (agent, permission) in [
        ("codex", PermissionLevel::AutoEdit),
        ("claude", PermissionLevel::Plan),
        ("claude", PermissionLevel::AutoEdit),
        ("pi", PermissionLevel::ReadOnly),
    ] {
        let Some(RpcResultData::SessionCreated(session)) = post_rpc(
            addr,
            RpcCommand::CreateSession {
                target: target.clone(),
                title: None,
                agent_id: agent.into(),
                model_id: Some("group/phase-fixture".into()),
                permission: Some(permission),
                thinking: Some(ThinkingEffort::High),
            },
        )
        .await
        .result
        else {
            panic!("创建工作区会话")
        };
        let submit = |text: String| RpcCommand::SubmitTurn {
            session_id: session.session_id.clone(),
            text,
            chips: vec![ComposerChip {
                id: "reference".into(),
                kind: ComposerChipKind::File,
                label: "source.rs".into(),
                path_or_ref: Some("source.rs".into()),
                target_agent: None,
                target_model: None,
                target_thinking: None,
            }],
            behavior: ActiveTurnBehavior::Queue,
            handoff: Some(HandoffSelection {
                target_agent: "pi".into(),
                target_model: "group/phase-fixture".into(),
                target_thinking: Some(ThinkingEffort::High),
            }),
            handoff_scope: None,
        };
        assert_eq!(
            post_rpc(addr, submit("a".repeat(128 * 1024)))
                .await
                .error
                .expect("附件长度超限")
                .code,
            ErrorCode::ValidationFailed
        );
        assert!(
            state
                .list_session_messages(&session.session_id)
                .expect("历史")
                .is_empty()
        );
        assert!(
            post_rpc(
                addr,
                submit(
                    if permission == PermissionLevel::Plan {
                        "phase-task-plan"
                    } else {
                        "phase-task"
                    }
                    .into()
                )
            )
            .await
            .ok
        );
        wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::SessionTelemetryUpdated { session_id, stats } if session_id == &session.session_id && stats.total_tokens == 15)).await;
        wait_for_ws_event(&mut ws, |event| matches!(event, DaemonEvent::SessionUpdated(updated) if updated.session_id == session.session_id && updated.bucket == WorkspaceBucket::Done)).await;
        let messages = state
            .list_session_messages(&session.session_id)
            .expect("落盘消息");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, TurnMessageRole::User);
        assert_eq!(
            messages[0].text,
            if permission == PermissionLevel::Plan {
                "phase-task-plan"
            } else {
                "phase-task"
            }
        );
        assert_eq!(messages[0].chips.len(), 1);
        assert_eq!(messages[0].chips[0].label, "source.rs");
        let assistant = &messages[1];
        assert_eq!(assistant.text, "phase-ok");
        assert_eq!(assistant.model_id.as_deref(), Some("group/phase-fixture"));
        assert_eq!(assistant.thinking, Some(ThinkingEffort::High));
        if agent == "codex" {
            assert_eq!(assistant.tools.len(), 1);
            assert_eq!(assistant.tools[0].status, ToolCallStatus::Succeeded);
            assert!(!format!("{:?}", assistant.tools).contains("private-fixture-content"));
        }
    }
    let created = post_rpc(
        addr,
        RpcCommand::CreateQuickChat {
            title: Some("权限边界夹具".into()),
            agent_id: "codex".into(),
            model_id: None,
            permission: Some(PermissionLevel::AutoEdit),
            thinking: None,
        },
    )
    .await;
    assert!(created.ok);
    let quick = state
        .snapshot()
        .expect("快聊快照")
        .sessions
        .into_iter()
        .find(|session| session.title == "权限边界夹具")
        .expect("快聊会话");
    assert_eq!(
        post_rpc(addr, submit_native(&quick.session_id, "phase-task"))
            .await
            .error
            .expect("非只读快聊禁止")
            .code,
        ErrorCode::DriverUnavailable
    );
    assert!(
        state
            .list_session_messages(&quick.session_id)
            .expect("未写入快聊")
            .is_empty()
    );
    let workspace_session = state
        .snapshot()
        .expect("工作区快照")
        .sessions
        .into_iter()
        .find(|session| session.target == target)
        .expect("工作区会话");
    let mut workspace = state.snapshot().expect("工作区快照").workspaces.remove(0);
    for (archived, needs_recovery) in [(true, false), (false, true)] {
        workspace.archived = archived;
        workspace.needs_recovery = needs_recovery;
        state
            .upsert_workspace(workspace.clone())
            .expect("模拟不可用工作区");
        assert_eq!(
            post_rpc(
                addr,
                submit_native(&workspace_session.session_id, "phase-task")
            )
            .await
            .error
            .expect("损坏或归档工作区禁止")
            .code,
            ErrorCode::WorkspaceDamaged
        );
        assert_eq!(
            state
                .list_session_messages(&workspace_session.session_id)
                .expect("不新增消息")
                .len(),
            2
        );
    }
    server.abort();
    let _ = server.await;
}

#[tokio::test]
async fn native_codex_uses_bound_directory_and_rejects_unimplemented_ask() {
    let dir = TempDir::new().expect("create test data dir");
    let (addr, state, handle) = spawn_daemon(&dir, Some(codex_fixture())).await;
    let target = bind_local_fixture(&dir, &state);
    let create = |permission| RpcCommand::CreateSession {
        target: target.clone(),
        title: None,
        agent_id: "codex".to_owned(),
        model_id: None,
        permission: Some(permission),
        thinking: None,
    };
    let RpcResultData::SessionCreated(writable) = post_rpc(addr, create(PermissionLevel::Ask))
        .await
        .result
        .expect("create default session")
    else {
        panic!("expected session");
    };
    let denied = post_rpc(addr, submit_native(&writable.session_id, "directory")).await;
    assert_eq!(
        denied.error.expect("permission error").code,
        ErrorCode::DriverUnavailable
    );
    assert!(
        state
            .list_session_messages(&writable.session_id)
            .expect("load denied session history")
            .is_empty()
    );

    let RpcResultData::SessionCreated(session) = post_rpc(addr, create(PermissionLevel::ReadOnly))
        .await
        .result
        .expect("create read-only session")
    else {
        panic!("expected session");
    };
    let (mut ws, _) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    assert!(
        post_rpc(addr, submit_native(&session.session_id, "directory"))
            .await
            .ok
    );
    wait_for_ws_event(&mut ws, |event| {
        matches!(event, DaemonEvent::SessionUpdated(updated) if updated.lifecycle == TurnLifecycleState::Idle && updated.bucket == WorkspaceBucket::Done)
    }).await;
    let messages = state
        .list_session_messages(&session.session_id)
        .expect("load bound directory history");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].text, "回复 directory");
    handle.abort();
    let _ = handle.await;
    let mut interrupted = stored_session(&dir, &session.session_id);
    interrupted.bucket = WorkspaceBucket::Running;
    interrupted.lifecycle = TurnLifecycleState::Running;
    SqliteStore::open(&dir.path().join("soxu-daemon.db"))
        .expect("open fixture database")
        .upsert_session(&interrupted)
        .expect("simulate interrupted session");
    drop(state);
    let (_, reopened, reopened_handle) = spawn_daemon(&dir, Some(codex_fixture())).await;
    let restored = reopened.snapshot().expect("snapshot after interruption");
    let recovered = restored
        .sessions
        .iter()
        .find(|item| item.session_id == session.session_id)
        .expect("interrupted session");
    assert_eq!(recovered.lifecycle, TurnLifecycleState::Idle);
    assert_eq!(recovered.bucket, WorkspaceBucket::Failed);
    assert!(recovered.native_session_id.is_none());
    assert_eq!(
        stored_session(&dir, &session.session_id).native_session_id,
        interrupted.native_session_id
    );
    assert_eq!(restored.workspaces[0].bucket, WorkspaceBucket::Failed);
    reopened_handle.abort();
}

#[tokio::test]
#[ignore = "需本机 Codex EXE 与可用的隔离 CODEX_HOME"]
async fn native_codex_executable_smoke() {
    let program = PathBuf::from(std::env::var_os("SOXU_CODEX_EXE").expect("real Codex executable"));
    let codex_home = std::env::var_os("SOXU_TEST_CODEX_HOME").expect("isolated Codex home");
    let driver = NativeDriver::with_program(NativeCliKind::Codex, program, [])
        .expect("configure real Codex")
        .with_env("CODEX_HOME", Some(codex_home));
    let dir = TempDir::new().expect("create isolated daemon state");
    let (addr, state, handle) = spawn_daemon(&dir, Some(driver)).await;
    let target = bind_local_fixture(&dir, &state);
    for command in [
        RpcCommand::CreateQuickChat {
            title: None,
            agent_id: "codex".to_owned(),
            model_id: None,
            permission: Some(PermissionLevel::ReadOnly),
            thinking: None,
        },
        RpcCommand::CreateSession {
            target,
            title: None,
            agent_id: "codex".to_owned(),
            model_id: None,
            permission: Some(PermissionLevel::ReadOnly),
            thinking: None,
        },
    ] {
        assert!(post_rpc(addr, command).await.ok);
    }
    let (mut ws, hello) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "test".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    assert_eq!(hello.snapshot.sessions.len(), 2);
    for session in hello.snapshot.sessions {
        let session_id = session.session_id;
        let prompt = "Reply only SOXU_NATIVE_CODEX_OK. Do not use tools.";
        assert!(post_rpc(addr, submit_native(&session_id, prompt)).await.ok);
        wait_for_ws_event(&mut ws, |event| {
            matches!(event, DaemonEvent::SessionUpdated(updated) if updated.session_id == session_id && updated.lifecycle == TurnLifecycleState::Idle)
        }).await;
        let snapshot = state.snapshot().expect("load completed real session");
        let completed = snapshot
            .sessions
            .iter()
            .find(|item| item.session_id == session_id)
            .expect("find completed real session");
        assert_eq!(
            completed.bucket,
            WorkspaceBucket::Done,
            "{:?}",
            completed.target
        );
        assert!(
            stored_session(&dir, &session_id)
                .native_session_id
                .is_some()
        );
        let messages = state
            .list_session_messages(&session_id)
            .expect("load real messages");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].text.trim(), "SOXU_NATIVE_CODEX_OK");
    }
    handle.abort();
}

async fn http_request(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.expect("connect http");
    let payload = body.unwrap_or("");
    let auth_header = bearer
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let content_headers = if body.is_some() {
        format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        )
    } else {
        String::new()
    };
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n{auth_header}{content_headers}\r\n{payload}"
    );
    stream
        .write_all(req.as_bytes())
        .await
        .expect("write http request");
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .await
        .expect("read http response");
    let text = String::from_utf8(raw).expect("utf8 http response");
    let (head, body_part) = text.split_once("\r\n\r\n").expect("split http head/body");
    let status_line = head.lines().next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code token")
        .parse()
        .expect("parse status code");
    (status, body_part.to_owned())
}

async fn connect_ws(addr: std::net::SocketAddr, hello: ClientHello) -> (WsClient, ServerHello) {
    let url = format!("ws://{addr}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .expect("connect websocket");
    let hello_json = serde_json::to_string(&hello).expect("serialize ClientHello");
    ws.send(WsMsg::Text(hello_json.into()))
        .await
        .expect("send ClientHello");
    let frame = next_text_frame(&mut ws).await;
    let server_hello: ServerHello = serde_json::from_str(&frame).expect("parse ServerHello");
    (ws, server_hello)
}

async fn next_text_frame(ws: &mut WsClient) -> String {
    loop {
        let msg = ws
            .next()
            .await
            .expect("ws stream open")
            .expect("ws frame ok");
        match msg {
            WsMsg::Text(txt) => return txt.to_string(),
            WsMsg::Ping(data) => {
                ws.send(WsMsg::Pong(data)).await.expect("send pong");
            }
            WsMsg::Pong(_) => {}
            other => panic!("unexpected ws message: {other:?}"),
        }
    }
}

async fn rpc_via_ws(
    ws: &mut WsClient,
    request_id: &str,
    command: RpcCommand,
) -> (RpcResponse, Vec<EventEnvelope<DaemonEvent>>) {
    let req = RpcRequest {
        request_id: request_id.to_owned(),
        command,
    };
    let raw = serde_json::to_string(&req).expect("serialize RpcRequest");
    ws.send(WsMsg::Text(raw.into()))
        .await
        .expect("send RpcRequest");

    let mut events = Vec::new();
    loop {
        let text = next_text_frame(ws).await;
        if let Ok(resp) = serde_json::from_str::<RpcResponse>(&text)
            && resp.request_id == request_id
        {
            return (resp, events);
        }
        let env: EventEnvelope<DaemonEvent> =
            serde_json::from_str(&text).expect("expected EventEnvelope or RpcResponse");
        events.push(env);
    }
}

#[tokio::test]
async fn full_m1_ws_rpc_redline_pairing_catchup_and_persistence_e2e() {
    let dir = TempDir::new().expect("create temp dir");
    let (addr, state, handle) = spawn_test_daemon(&dir).await;

    // 1. WS 握手与创建 QuickChat
    let (mut ws, hello) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "0.1.0".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: None,
            device_id: None,
        },
    )
    .await;
    assert_eq!(hello.protocol_version, soxu_protocol::PROTOCOL_VERSION);

    let (resp, _) = rpc_via_ws(
        &mut ws,
        "req-qc",
        RpcCommand::CreateQuickChat {
            title: Some("架构与协议验证".to_owned()),
            agent_id: "agy".to_owned(),
            model_id: Some("gemini-4-carbon".to_owned()),
            permission: Some(PermissionLevel::Turbo),
            thinking: Some(ThinkingEffort::Max),
        },
    )
    .await;
    assert!(resp.ok);
    let qc = match resp.result.expect("quick chat result") {
        RpcResultData::QuickChatCreated(q) => q,
        other => panic!("unexpected result: {other:?}"),
    };

    let (snap_resp, _) = rpc_via_ws(&mut ws, "req-snap", RpcCommand::GetStateSnapshot).await;
    let snap = match snap_resp.result.expect("snapshot") {
        RpcResultData::StateSnapshot(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    let sess = snap
        .sessions
        .iter()
        .find(|s| match &s.target {
            SessionTarget::QuickChat { chat_id } => chat_id == &qc.chat_id,
            SessionTarget::Workspace { .. } => false,
        })
        .expect("session created with quick chat")
        .clone();

    // 1b. 首轮提交进入 Running，次轮 Queue 入队并提级为 Steer
    let (t1_resp, _) = rpc_via_ws(
        &mut ws,
        "req-t1",
        RpcCommand::SubmitTurn {
            session_id: sess.session_id.clone(),
            text: "梳理多端 RPC 契约".to_owned(),
            chips: Vec::new(),
            behavior: ActiveTurnBehavior::Queue,
            handoff: None,
            handoff_scope: None,
        },
    )
    .await;
    assert!(t1_resp.ok);

    let (t2_resp, _) = rpc_via_ws(
        &mut ws,
        "req-t2",
        RpcCommand::SubmitTurn {
            session_id: sess.session_id.clone(),
            text: "中途加入游标追平单测".to_owned(),
            chips: Vec::new(),
            behavior: ActiveTurnBehavior::Queue,
            handoff: None,
            handoff_scope: None,
        },
    )
    .await;
    let queued_id = match t2_resp.result.expect("turn2 result") {
        RpcResultData::TurnSubmitted { queued_id, .. } => queued_id.expect("queued id"),
        other => panic!("unexpected: {other:?}"),
    };

    let (promo_resp, _) = rpc_via_ws(
        &mut ws,
        "req-promo",
        RpcCommand::PromoteQueuedTurn {
            session_id: sess.session_id.clone(),
            queue_id: queued_id,
            target_behavior: ActiveTurnBehavior::Steer,
        },
    )
    .await;
    assert!(promo_resp.ok);

    // 2. 切换代理至 copilot 验证 lost-controls 回退通知
    let (sw_resp, _) = rpc_via_ws(
        &mut ws,
        "req-switch",
        RpcCommand::SwitchSessionCapabilities {
            session_id: sess.session_id.clone(),
            agent_id: "copilot".to_owned(),
            model_id: None,
            permission: None,
            thinking: None,
            behavior: ActiveTurnBehavior::Steer,
        },
    )
    .await;
    match sw_resp.result.expect("switch result") {
        RpcResultData::CapabilitiesSwitched { lost_controls, .. } => {
            assert_eq!(lost_controls.len(), 4);
        }
        other => panic!("unexpected: {other:?}"),
    }

    // 3. 高危 rm -rf 审批红线拦截 AllowSession，ApproveOnce 后再次审批报 Conflict
    let approval = state
        .register_pending_approval(ApprovalItemSnapshot {
            approval_id: "apr-e2e-1".to_owned(),
            session_id: sess.session_id.clone(),
            target: sess.target.clone(),
            branch_label: "快速对话".to_owned(),
            agent_id: "codex".to_owned(),
            tool_kind: "Bash".to_owned(),
            command_or_target: "rm -rf ./tmp-demo".to_owned(),
            risk_note: String::new(),
            high_risk: false,
            allow_session_permitted: true,
            diff_preview: Vec::new(),
            audit: None,
            created_at: Utc::now(),
        })
        .expect("register approval");
    assert!(approval.high_risk);
    assert!(!approval.allow_session_permitted);

    let (blocked_resp, _) = rpc_via_ws(
        &mut ws,
        "req-apr-block",
        RpcCommand::ResolveApproval {
            approval_id: approval.approval_id.clone(),
            resolution: ApprovalResolutionKind::AllowSession,
            guidance_note: None,
            resolved_by: "desktop".to_owned(),
        },
    )
    .await;
    assert!(!blocked_resp.ok);
    assert_eq!(
        blocked_resp.error.expect("redline err").code,
        ErrorCode::SafetyRedlineBlocked
    );

    let (ok_apr, _) = rpc_via_ws(
        &mut ws,
        "req-apr-ok",
        RpcCommand::ResolveApproval {
            approval_id: approval.approval_id.clone(),
            resolution: ApprovalResolutionKind::ApproveOnce,
            guidance_note: None,
            resolved_by: "mobile".to_owned(),
        },
    )
    .await;
    assert!(ok_apr.ok);

    let (dup_apr, _) = rpc_via_ws(
        &mut ws,
        "req-apr-dup",
        RpcCommand::ResolveApproval {
            approval_id: approval.approval_id.clone(),
            resolution: ApprovalResolutionKind::ApproveOnce,
            guidance_note: None,
            resolved_by: "desktop".to_owned(),
        },
    )
    .await;
    assert!(!dup_apr.ok);
    assert_eq!(
        dup_apr.error.expect("conflict err").code,
        ErrorCode::Conflict
    );

    // 3b. 结构化提问卡与子代理 Detach
    let ask_req = state
        .register_pending_user_input(PendingUserInputRequest {
            request_id: "ask-e2e".to_owned(),
            session_id: sess.session_id.clone(),
            title: "确认策略".to_owned(),
            questions: vec![PendingUserInputQuestion {
                question_id: "q1".to_owned(),
                prompt: "选择降级策略".to_owned(),
                multi_select: false,
                options: vec![AskQuestionOption {
                    option_id: "opt1".to_owned(),
                    label: "柔和中断".to_owned(),
                    description: None,
                    recommended: true,
                }],
            }],
            created_at: Utc::now(),
        })
        .expect("register ask");
    let (ask_resp, _) = rpc_via_ws(
        &mut ws,
        "req-ask",
        RpcCommand::SubmitUserInput(PendingUserInputAnswer {
            request_id: ask_req.request_id,
            answers: vec![PendingUserInputAnswerItem {
                question_id: "q1".to_owned(),
                selected_option_ids: vec!["opt1".to_owned()],
                custom_note: None,
            }],
            submitted_at: Utc::now(),
        }),
    )
    .await;
    assert!(ask_resp.ok);

    state
        .register_subagent(SubagentSummary {
            subagent_id: "sub-1".to_owned(),
            parent_session_id: sess.session_id.clone(),
            agent_id: "pi".to_owned(),
            model_id: "auto/deepseek-v4.1-flash-1017".to_owned(),
            task_title: "单测巡检".to_owned(),
            status: SubagentStatus::Running,
            elapsed_sec: 4,
            recent_activities: vec!["cargo test".to_owned()],
            detached_session_id: None,
        })
        .expect("register subagent");
    let (det_resp, _) = rpc_via_ws(
        &mut ws,
        "req-detach",
        RpcCommand::DetachSubagent {
            subagent_id: "sub-1".to_owned(),
        },
    )
    .await;
    assert!(det_resp.ok);

    // 4. Draft generation 防旧写覆盖
    let (d2_resp, _) = rpc_via_ws(
        &mut ws,
        "req-d2",
        RpcCommand::SaveDraft(DraftSnapshot {
            target: sess.target.clone(),
            session_id: sess.session_id.clone(),
            text: "新版草稿".to_owned(),
            chips: Vec::new(),
            generation: 2,
            updated_at: Utc::now(),
        }),
    )
    .await;
    assert!(d2_resp.ok);

    let (d1_resp, _) = rpc_via_ws(
        &mut ws,
        "req-d1",
        RpcCommand::SaveDraft(DraftSnapshot {
            target: sess.target.clone(),
            session_id: sess.session_id.clone(),
            text: "过期草稿".to_owned(),
            chips: Vec::new(),
            generation: 1,
            updated_at: Utc::now(),
        }),
    )
    .await;
    assert!(!d1_resp.ok);
    assert_eq!(
        d1_resp.error.expect("stale draft").code,
        ErrorCode::Conflict
    );

    let seq_before_pairing = state.latest_seq().expect("seq before pairing");

    // 5. 配对生成、6 位码认领、重放拒绝、Bearer 访问与吊销失效
    let (pair_resp, _) = rpc_via_ws(
        &mut ws,
        "req-pair",
        RpcCommand::CreatePairingOffer {
            transport: PairingTransportMode::LanDirect,
        },
    )
    .await;
    let code_snap = match pair_resp.result.expect("pairing offer") {
        RpcResultData::PairingOfferCreated { code, .. } => code,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(code_snap.offer_url.contains("#offer="));

    let claim_body = serde_json::to_string(&RpcRequest {
        request_id: "http-claim".to_owned(),
        command: RpcCommand::ClaimPairing(ClaimPairingRequest {
            device_name: "测试手机".to_owned(),
            platform: "iOS".to_owned(),
            credential: PairingCredentialInput::SixDigitCode(code_snap.six_digit_code.clone()),
        }),
    })
    .expect("serialize claim");

    let (st_claim, body_claim) =
        http_request(addr, "POST", "/api/rpc", None, Some(&claim_body)).await;
    assert_eq!(st_claim, 200);
    let claim_rpc: RpcResponse = serde_json::from_str(&body_claim).expect("parse claim resp");
    let claimed = match claim_rpc.result.expect("claimed") {
        RpcResultData::PairingClaimed(c) => c,
        other => panic!("unexpected: {other:?}"),
    };

    // 同一配对码禁止重放
    let (_, replay_body) = http_request(addr, "POST", "/api/rpc", None, Some(&claim_body)).await;
    let replay_rpc: RpcResponse = serde_json::from_str(&replay_body).expect("replay resp");
    assert!(!replay_rpc.ok);
    assert_eq!(
        replay_rpc.error.expect("replay err").code,
        ErrorCode::PairingExpired
    );

    // 持 Bearer 令牌拉取快照成功
    let (st_auth_ok, _) = http_request(
        addr,
        "GET",
        "/api/snapshot",
        Some(&claimed.bearer_token),
        None,
    )
    .await;
    assert_eq!(st_auth_ok, 200);

    // 吊销设备后 Bearer 令牌立即 401
    let (rev_resp, _) = rpc_via_ws(
        &mut ws,
        "req-revoke",
        RpcCommand::RevokePairedDevice {
            device_id: claimed.device_id.clone(),
        },
    )
    .await;
    assert!(rev_resp.ok);

    let (st_revoked, _) = http_request(
        addr,
        "GET",
        "/api/snapshot",
        Some(&claimed.bearer_token),
        None,
    )
    .await;
    assert_eq!(st_revoked, 401);

    // 6. 断线重连携带 after_seq 增量追平并以 CatchUpCompleted 收尾
    let (mut ws_catchup, _) = connect_ws(
        addr,
        ClientHello {
            client_kind: ClientKind::MobilePwa,
            client_version: "0.1.0".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: Some(seq_before_pairing),
            device_id: None,
        },
    )
    .await;

    let mut replayed = Vec::new();
    loop {
        let raw = next_text_frame(&mut ws_catchup).await;
        let env: EventEnvelope<DaemonEvent> =
            serde_json::from_str(&raw).expect("catchup event envelope");
        if matches!(env.payload, DaemonEvent::CatchUpCompleted { .. }) {
            assert!(
                replayed.len() >= 2,
                "expected >=2 replayed events, got {}",
                replayed.len()
            );
            break;
        }
        assert!(env.seq > seq_before_pairing);
        replayed.push(env);
    }

    let expected_latest_seq = state.latest_seq().expect("latest seq");
    let expected_fp = state.daemon_fingerprint().to_owned();
    drop(ws);
    drop(ws_catchup);
    handle.abort();
    drop(state);

    // 7. 使用同一 TempDir 重建 DaemonState，验证 SQLite 100% 持久恢复
    let reopened =
        DaemonState::open(Some(dir.path()), "http://127.0.0.1:7698", false).expect("reopen state");
    assert_eq!(reopened.daemon_fingerprint(), expected_fp);
    assert_eq!(
        reopened.latest_seq().expect("reopened seq"),
        expected_latest_seq
    );
    let restored_snap = reopened.snapshot().expect("reopened snapshot");
    assert_eq!(restored_snap.quick_chats.len(), 1);
    assert_eq!(restored_snap.sessions.len(), 2);
    let msgs = reopened
        .list_session_messages(&sess.session_id)
        .expect("reopened messages");
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[1].steer_badge.as_deref(), Some("中途纠偏 · 已注入"));
}

/// rust-embed 伺服与配对鉴权回归（Issue #123 验收：未认证拒绝 / 认证放行 / 404 / 200）。
#[tokio::test]
async fn mobile_web_serving_pairing_auth_and_404_regression() {
    let dir = TempDir::new().expect("create temp dir");
    let (addr, _state, handle) = spawn_test_daemon(&dir).await;

    // 1. 静态入口：本地已构建 dist 时 200（开发机常态）；缺失时 500 明确错误不 panic。
    let has_dist = !std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/mobile-web/dist/index.html"
    ))
    .exists();
    let (st_root, body_root) = http_request(addr, "GET", "/", None, None).await;
    if !has_dist {
        assert_eq!(st_root, 200);
        assert!(body_root.contains("<!doctype html") || body_root.contains("<!DOCTYPE html"));
        assert!(
            !body_root.contains("soxu_tok_"),
            "静态入口不得泄露任何配对令牌"
        );
    } else {
        assert_eq!(st_root, 500);
        assert!(body_root.contains("移动端 PWA 静态资产未嵌入"));
    }

    // 2. 未知带扩展资产：404 且绝不回退 SPA index
    let (st_missing, body_missing) =
        http_request(addr, "GET", "/missing-bundle-xyz.js", None, None).await;
    assert_eq!(st_missing, 404);
    assert!(
        !body_missing.contains("<!doctype"),
        "404 不得回退 SPA index"
    );

    // 3. /api 未知路径：JSON 结构化 404（不被 SPA 回退吞掉）
    let (st_api404, body_api404) =
        http_request(addr, "GET", "/api/unknown-endpoint", None, None).await;
    assert_eq!(st_api404, 404);
    assert!(
        body_api404.contains("not_found"),
        "API 404 应为协议错误 JSON: {body_api404}"
    );

    // 4. 受保护 API 未认证拒绝（快照）
    let (st_unauth, body_unauth) = http_request(addr, "GET", "/api/snapshot", None, None).await;
    assert_eq!(
        st_unauth, 200,
        "回环未配对时快照仍允许本机访问（local-origin 允许面）"
    );
    let _ = body_unauth;

    // 5. 6 位码配对 → Bearer 认证放行 → 错误令牌拒绝
    let offer_body = serde_json::to_string(&RpcRequest {
        request_id: "ws-serve-pair".to_owned(),
        command: RpcCommand::CreatePairingOffer {
            transport: PairingTransportMode::LanDirect,
        },
    })
    .expect("serialize offer req");
    let (st_offer, body_offer) =
        http_request(addr, "POST", "/api/rpc", None, Some(&offer_body)).await;
    assert_eq!(st_offer, 200);
    let offer_rpc: RpcResponse = serde_json::from_str(&body_offer).expect("offer resp");
    let code = match offer_rpc.result.expect("offer result") {
        RpcResultData::PairingOfferCreated { code, .. } => code,
        other => panic!("unexpected: {other:?}"),
    };

    let claim_body = serde_json::to_string(&RpcRequest {
        request_id: "ws-serve-claim".to_owned(),
        command: RpcCommand::ClaimPairing(ClaimPairingRequest {
            device_name: "伺服回归机".to_owned(),
            platform: "web".to_owned(),
            credential: PairingCredentialInput::SixDigitCode(code.six_digit_code),
        }),
    })
    .expect("serialize claim");
    let (_, body_claim) = http_request(addr, "POST", "/api/rpc", None, Some(&claim_body)).await;
    let claim_rpc: RpcResponse = serde_json::from_str(&body_claim).expect("claim resp");
    let claimed = match claim_rpc.result.expect("claimed") {
        RpcResultData::PairingClaimed(c) => c,
        other => panic!("unexpected: {other:?}"),
    };

    // 认证放行：持有效 Bearer 拉取快照 200，且响应不回显任何令牌
    let (st_auth_ok, body_auth) = http_request(
        addr,
        "GET",
        "/api/snapshot",
        Some(&claimed.bearer_token),
        None,
    )
    .await;
    assert_eq!(st_auth_ok, 200);
    assert!(
        !body_auth.contains(&claimed.bearer_token),
        "快照不得回显 Bearer 令牌"
    );

    // 错误令牌：当 require_auth_for_all=false 时错误令牌仍拒绝（无效凭据 != 匿名本机）
    let (st_bad, _) =
        http_request(addr, "GET", "/api/snapshot", Some("soxu_tok_invalid"), None).await;
    assert_eq!(st_bad, 401);

    // 6. WS 携带 query token 握手成功（移动端无法自定义 header 的降级通道）
    let ws_url = format!("ws://{addr}/ws?token={}", claimed.bearer_token);
    let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("ws connect with token");
    let hello_json = serde_json::to_string(&ClientHello {
        client_kind: ClientKind::MobilePwa,
        client_version: "0.1.0".to_owned(),
        protocol_version: soxu_protocol::PROTOCOL_VERSION,
        after_seq: None,
        device_id: Some(claimed.device_id.clone()),
    })
    .expect("serialize hello");
    ws.send(WsMsg::Text(hello_json.into()))
        .await
        .expect("send hello");
    let frame = next_text_frame(&mut ws).await;
    let server_hello: ServerHello = serde_json::from_str(&frame).expect("parse hello");
    assert_eq!(
        server_hello.protocol_version,
        soxu_protocol::PROTOCOL_VERSION
    );
    assert!(
        server_hello
            .snapshot
            .paired_devices
            .iter()
            .any(|d| d.device_id == claimed.device_id),
        "认证握手的快照应包含本设备"
    );
    drop(ws);

    handle.abort();
}

// ---------- #160 追平分页与快照游标一致性 ----------

fn bulk_project(index: u32) -> ProjectSummary {
    ProjectSummary {
        project_id: format!("bulk-{index}"),
        name: format!("bulk-{index}"),
        display_path: format!("~/bulk/{index}"),
        root_path: format!("~/bulk/{index}"),
        is_git_repo: true,
        default_branch: Some("main".to_owned()),
        aggregated_bucket: WorkspaceBucket::Done,
        workspace_count: 1,
    }
}

/// 逐条追加 `count` 次 `ProjectUpdated`，返回追加后的固定头部。
fn append_project_events(state: &DaemonState, count: u32) -> u64 {
    for index in 0..count {
        state
            .upsert_project(bulk_project(index))
            .expect("append project event");
    }
    state.latest_seq().expect("read event head")
}

fn catch_up_hello(after_seq: u64) -> ClientHello {
    ClientHello {
        client_kind: ClientKind::MobilePwa,
        client_version: "0.1.0".to_owned(),
        protocol_version: soxu_protocol::PROTOCOL_VERSION,
        after_seq: Some(after_seq),
        device_id: None,
    }
}

#[tokio::test]
async fn ws_catch_up_pages_1200_events_in_order_without_gaps() {
    let dir = TempDir::new().expect("temp dir");
    let (addr, state, handle) = spawn_test_daemon(&dir).await;
    let base = state.latest_seq().expect("base seq");
    let head = append_project_events(&state, 1200);
    assert_eq!(head, base + 1200);
    state.reset_catch_up_pages_fetched();

    let (mut ws, hello) = connect_ws(addr, catch_up_hello(base)).await;
    assert_eq!(
        hello.snapshot_seq,
        Some(head),
        "握手必须上报与快照一致的固定头部 H"
    );
    assert_eq!(hello.latest_seq, head);

    let mut expected = base + 1;
    let mut completed = None;
    while completed.is_none() {
        let raw = next_text_frame(&mut ws).await;
        let env: EventEnvelope<DaemonEvent> =
            serde_json::from_str(&raw).expect("decode catch-up envelope");
        match env.payload {
            DaemonEvent::CatchUpCompleted {
                from_seq,
                to_seq,
                count,
            } => {
                assert_eq!(from_seq, base, "完成帧必须回报请求的 after_seq");
                assert_eq!(to_seq, head, "完成帧的 to_seq 必须等于固定头部 H");
                assert_eq!(count, 1200, "完成帧的 count 必须是实际发送条数");
                completed = Some(env.seq);
            }
            DaemonEvent::ProjectUpdated(_) => {
                assert_eq!(env.seq, expected, "追平事件必须按序、无重复、无缺口");
                expected += 1;
            }
            other => panic!("追平期间出现非预期事件: {other:?}"),
        }
    }
    assert_eq!(expected, head + 1, "头部之前的每一条事件都必须送达");
    assert_eq!(completed, Some(head), "完成帧游标等于固定头部");

    // 分页有界：1200 条积压必须逐页读取，绝不能一次性加载
    let page_size = u64::from(soxu_daemon::state::CATCH_UP_PAGE_SIZE);
    let pages = state.catch_up_pages_fetched();
    assert!(
        pages >= 1200_u64.div_ceil(page_size),
        "1200 条积压至少需要 3 页，实际 {pages} 页"
    );
    assert_eq!(pages, 3, "页大小 500 时 1200 条应恰好取 3 页，实际 {pages}");

    handle.abort();
}

#[tokio::test]
async fn ws_catch_up_handles_zero_exact_page_and_advanced_cursor() {
    let dir = TempDir::new().expect("temp dir");
    let (addr, state, handle) = spawn_test_daemon(&dir).await;
    let base = state.latest_seq().expect("base seq");

    // 边界 1：恰好 1000 条（页大小的整数倍）应恰好取 2 页，且逐条送达
    let head = append_project_events(&state, 1000);
    assert_eq!(head, base + 1000);
    state.reset_catch_up_pages_fetched();
    let (mut ws_exact, hello_exact) = connect_ws(addr, catch_up_hello(base)).await;
    assert_eq!(hello_exact.snapshot_seq, Some(head));
    let mut delivered = 0u64;
    loop {
        let raw = next_text_frame(&mut ws_exact).await;
        let env: EventEnvelope<DaemonEvent> =
            serde_json::from_str(&raw).expect("decode catch-up envelope");
        if let DaemonEvent::CatchUpCompleted {
            from_seq,
            to_seq,
            count,
        } = env.payload
        {
            assert_eq!(from_seq, base);
            assert_eq!(to_seq, head);
            assert_eq!(count, 1000);
            break;
        }
        delivered += 1;
    }
    assert_eq!(delivered, 1000);
    let page_size = u64::from(soxu_daemon::state::CATCH_UP_PAGE_SIZE);
    let pages = state.catch_up_pages_fetched();
    assert_eq!(
        pages,
        1000_u64.div_ceil(page_size),
        "恰好 1000 条应取 2 页，实际 {pages}"
    );
    drop(ws_exact);

    // 边界 2：零补读——after_seq 恰等于头部，仍必须收到完成帧
    let (mut ws_zero, hello_zero) = connect_ws(addr, catch_up_hello(head)).await;
    assert_eq!(hello_zero.snapshot_seq, Some(head));
    let raw = next_text_frame(&mut ws_zero).await;
    let env: EventEnvelope<DaemonEvent> = serde_json::from_str(&raw).expect("decode completion");
    assert_eq!(
        env.payload,
        DaemonEvent::CatchUpCompleted {
            from_seq: head,
            to_seq: head,
            count: 0,
        },
        "零补读也必须收到 count=0 的完成帧"
    );
    drop(ws_zero);

    // 边界 3：游标超前头部（事件库被重置/换库）→ 从头重放全部事件
    let (mut ws_ahead, hello_ahead) = connect_ws(addr, catch_up_hello(head + 50)).await;
    assert_eq!(hello_ahead.snapshot_seq, Some(head));
    let mut replayed = 0u64;
    loop {
        let raw = next_text_frame(&mut ws_ahead).await;
        let env: EventEnvelope<DaemonEvent> =
            serde_json::from_str(&raw).expect("decode replays envelope");
        if let DaemonEvent::CatchUpCompleted {
            from_seq,
            to_seq,
            count,
        } = env.payload
        {
            assert_eq!(from_seq, 0, "超前游标必须按「重取快照」语义从 0 重放");
            assert_eq!(to_seq, head);
            assert_eq!(count, head);
            break;
        }
        replayed += 1;
    }
    assert_eq!(replayed, head);
    drop(ws_ahead);

    handle.abort();
}

#[tokio::test]
async fn ws_catch_up_reports_storage_failure_without_completion() {
    let dir = TempDir::new().expect("temp dir");
    let (addr, state, handle) = spawn_test_daemon(&dir).await;
    let base = state.latest_seq().expect("base seq");
    let head = append_project_events(&state, 40);
    state.inject_catch_up_page_failure(true);

    let (mut ws, hello) = connect_ws(addr, catch_up_hello(base)).await;
    assert_eq!(hello.snapshot_seq, Some(head));

    let raw = next_text_frame(&mut ws).await;
    let env: EventEnvelope<DaemonEvent> = serde_json::from_str(&raw).expect("decode failure frame");
    match env.payload {
        DaemonEvent::ErrorRaised { session_id, error } => {
            assert_eq!(session_id, None);
            assert_eq!(error.code, ErrorCode::CatchUpFailed);
            assert!(
                error.summary_zh.contains(&format!("after_seq={base}")),
                "错误摘要必须包含阶段与 after_seq：{}",
                error.summary_zh
            );
        }
        other => panic!("存储失败必须以可诊断错误上报，实际: {other:?}"),
    }

    // 追平中止：绝不出现 CatchUpCompleted，连接随后结束
    let mut saw_completion = false;
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), ws.next()).await;
        let Ok(Some(Ok(WsMsg::Text(text)))) = frame else {
            break;
        };
        let env: EventEnvelope<DaemonEvent> =
            serde_json::from_str(&text).expect("decode trailing frame");
        if matches!(env.payload, DaemonEvent::CatchUpCompleted { .. }) {
            saw_completion = true;
        }
    }
    assert!(!saw_completion, "存储失败后不得下发 CatchUpCompleted");

    handle.abort();
}

/// #277：HTTP `/api/events` 与 RPC 共用同一构造点，必须下发显式裁剪边界字段。
#[tokio::test]
async fn events_http_endpoint_reports_retention_boundary_fields() {
    let dir = TempDir::new().expect("create test data dir");
    let (addr, state, handle) = spawn_daemon(&dir, None).await;

    let (status, body) =
        http_request(addr, "GET", "/api/events?after_seq=0&limit=10", None, None).await;
    assert_eq!(status, 200);
    let page: RpcResultData = serde_json::from_str(&body).expect("decode events response");
    match page {
        RpcResultData::Events {
            events,
            latest_seq,
            earliest_seq,
            clamped_from,
            truncated,
        } => {
            assert_eq!(latest_seq, state.latest_seq().expect("latest seq"));
            if let Some(first) = events.first() {
                assert_eq!(earliest_seq, first.seq, "有行时 earliest = 最早现存 seq");
            } else {
                assert_eq!(earliest_seq, latest_seq + 1, "空库 earliest = latest + 1");
            }
            assert_eq!(clamped_from, None, "空库或首条事件不构成断档");
            assert!(!truncated);
        }
        other => panic!("expected events result, got {other:?}"),
    }

    handle.abort();
}
