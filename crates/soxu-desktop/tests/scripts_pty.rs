//! 脚本与终端数据面集成测试（Soxu #308 第 5–6 步）。
//!
//! 真实 stub WS + 真实协议形状 + 真实状态机；**不启动真实 PTY**，
//! 因此不存在残留子进程的风险。
//!
//! 覆盖：
//! 1. 脚本启动 → 运行中 → 成功（退出码与耗时来自事件，不是客户端编的）；
//! 2. 启动 → 失败终态；
//! 3. 温和停止与强制停止在**线缆字段**上的区别（`force`）；
//! 4. 生命周期事件覆盖乐观态；
//! 5. 权限不足 / 离线错误映射到可执行空态；
//! 6. PTY 打开 → 写入 → 输出 → 退出闭环，且两个会话缓冲互不串台。

use std::time::Duration;

use chrono::{DateTime, Utc};
use futures_util::{SinkExt, StreamExt};
use soxu_desktop::daemon::inspector;
use soxu_desktop::daemon::{
    ConnectionState, DaemonConnection, DaemonEndpoint, DaemonUpdate, RequestOutcome, RetryPolicy,
};
use soxu_desktop::right_panel::scripts::{ScriptsLoadState, ScriptsState};
use soxu_desktop::right_panel::terminal::{PtyState, TerminalState};
use soxu_protocol::{
    ActionableError, ClientHello, DaemonEvent, DaemonFeature, DaemonFeatureSet, ErrorCode,
    EventEnvelope, ManagedScriptEntry, PROTOCOL_VERSION, PtyCommandResult, PtyEvent, PtyExitStatus,
    PtyOutputChunk, PtyOutputData, PtySessionId, PtySessionSnapshot, PtySessionState, PtySize,
    RpcRequest, RpcResponse, RpcResultData, ScriptArgumentPolicy, ScriptCommandResult,
    ScriptEnvPolicy, ScriptFixedArguments, ScriptId, ScriptLifecycleEvent, ScriptLifecyclePhase,
    ScriptManifestListing, ScriptProgram, ScriptRiskLevel, ScriptRunSnapshot, ScriptRunState,
    ScriptWorkdirPolicy, ServerHello, StateSnapshot,
};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

type StubSocket = WebSocketStream<TcpStream>;

const TEST_BUDGET: Duration = Duration::from_secs(20);

fn server_hello() -> ServerHello {
    ServerHello {
        daemon_version: "0.1.0-stub".to_owned(),
        daemon_fingerprint: "stub".to_owned(),
        protocol_version: PROTOCOL_VERSION,
        magpie_detected: false,
        capabilities: Some(DaemonFeatureSet::from_features(DaemonFeature::ALL)),
        snapshot_seq: Some(0),
        latest_seq: 0,
        snapshot: StateSnapshot::default(),
    }
}

fn endpoint_for(listener: &TcpListener) -> DaemonEndpoint {
    let addr = listener.local_addr().expect("stub 本地地址");
    DaemonEndpoint::parse(&addr.to_string()).expect("stub 地址应可解析")
}

async fn accept(listener: &TcpListener) -> StubSocket {
    let (stream, _peer) = listener.accept().await.expect("stub 应接受连接");
    accept_async(stream).await.expect("stub WS 握手应成功")
}

async fn expect_client_hello(socket: &mut StubSocket) -> ClientHello {
    let message = socket
        .next()
        .await
        .expect("应有握手帧")
        .expect("握手帧应可读");
    let Message::Text(raw) = message else {
        panic!("ClientHello 必须是文本帧");
    };
    serde_json::from_str::<ClientHello>(raw.as_str()).expect("ClientHello 应可解析")
}

async fn send_json<T: serde::Serialize>(socket: &mut StubSocket, value: &T) {
    let raw = serde_json::to_string(value).expect("帧应可序列化");
    socket
        .send(Message::Text(raw.into()))
        .await
        .expect("帧应可发送");
}

/// 读取一帧请求，并同时保留原始 JSON（用于断言 `force` 这类线缆字段）。
async fn next_request_wire(socket: &mut StubSocket) -> (RpcRequest, serde_json::Value) {
    loop {
        let message = socket.next().await.expect("应还有帧").expect("帧应可读");
        if let Message::Text(raw) = message
            && let Ok(request) = serde_json::from_str::<RpcRequest>(raw.as_str())
        {
            let wire = serde_json::to_value(&request.command).expect("命令应可序列化");
            if wire.get("method").is_some() {
                return (request, wire);
            }
        }
    }
}

async fn wait_online(updates: &mut tokio::sync::mpsc::Receiver<DaemonUpdate>) {
    let wait = async {
        while let Some(update) = updates.recv().await {
            match update {
                DaemonUpdate::Snapshot { status, .. } | DaemonUpdate::Status(status)
                    if status.state == ConnectionState::Online =>
                {
                    return;
                }
                _ => {}
            }
        }
        panic!("连接在预算内未进入 Online");
    };
    tokio::time::timeout(TEST_BUDGET, wait)
        .await
        .expect("应在预算内进入 Online");
}

async fn wait_outcome(
    updates: &mut tokio::sync::mpsc::Receiver<DaemonUpdate>,
    request_id: &str,
) -> RequestOutcome {
    let wait = async {
        while let Some(update) = updates.recv().await {
            match update {
                DaemonUpdate::Response {
                    request_id: id,
                    outcome,
                } if id == request_id => return outcome,
                DaemonUpdate::RequestsFailed {
                    request_ids,
                    outcome,
                } if request_ids.iter().any(|id| id == request_id) => return outcome,
                _ => {}
            }
        }
        panic!("通道在预算内关闭，未收到结局");
    };
    tokio::time::timeout(TEST_BUDGET, wait)
        .await
        .expect("应在预算内收到结局")
}

fn entry(script_id: &str, risk: ScriptRiskLevel) -> ManagedScriptEntry {
    ManagedScriptEntry {
        script_id: ScriptId::try_from(script_id.to_owned()).expect("合法脚本 ID"),
        display_name: format!("脚本 {script_id}"),
        description: None,
        program: ScriptProgram::try_from("cargo".to_owned()).expect("合法程序"),
        argument_policy: ScriptArgumentPolicy {
            fixed_arguments: ScriptFixedArguments::try_from(Vec::new()).expect("空参数"),
            accepts_user_arguments: false,
            max_user_arguments: 0,
            max_user_argument_bytes: 1,
        },
        workdir: ScriptWorkdirPolicy::WorkspaceRoot,
        env_policy: ScriptEnvPolicy::default(),
        risk,
        service: false,
        timeout_seconds: Some(60),
    }
}

fn listing() -> ScriptManifestListing {
    ScriptManifestListing {
        workspace_id: "w1".to_owned(),
        manifest_file: "paseo.json".to_owned(),
        scripts: vec![
            entry("dev", ScriptRiskLevel::Low),
            entry("risky", ScriptRiskLevel::High),
        ],
    }
}

fn run_snapshot(state: ScriptRunState, run_id: &str) -> ScriptRunSnapshot {
    ScriptRunSnapshot {
        run_id: run_id.to_owned(),
        workspace_id: "w1".to_owned(),
        script_id: ScriptId::try_from("dev".to_owned()).expect("合法脚本 ID"),
        state,
        exit_code: None,
        started_at: Some(Utc::now()),
        finished_at: None,
        idempotency_key: None,
    }
}

fn lifecycle(phase: ScriptLifecyclePhase, run: ScriptRunSnapshot) -> ScriptLifecycleEvent {
    ScriptLifecycleEvent {
        phase,
        run,
        occurred_at: Utc::now(),
    }
}

fn pty_id(id: &str) -> PtySessionId {
    PtySessionId::try_from(id.to_owned()).expect("合法 PTY ID")
}

fn pty_snapshot(id: &str, state: PtySessionState) -> PtySessionSnapshot {
    PtySessionSnapshot {
        pty_id: pty_id(id),
        workspace_id: "w1".to_owned(),
        size: PtySize::new(120, 40).expect("合法尺寸"),
        state,
        exit: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

fn output_chunk(id: &str, sequence: u64, data: &str) -> PtyOutputChunk {
    PtyOutputChunk {
        pty_id: pty_id(id),
        sequence,
        data: PtyOutputData::try_from(data.to_owned()).expect("合法输出"),
        end_of_stream: false,
    }
}

/// 用例 1：启动 → 运行中 → 成功；退出码与耗时只来自事件。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_run_lifecycle_reaches_success_with_exit_code() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;

        let list = next_request_wire(&mut socket).await;
        assert_eq!(list.1["method"], "list_scripts");
        send_json(
            &mut socket,
            &RpcResponse::ok(
                list.0.request_id,
                RpcResultData::ManagedScript(ScriptCommandResult::Listed(listing())),
            ),
        )
        .await;

        let run = next_request_wire(&mut socket).await;
        assert_eq!(run.1["method"], "run_script");
        assert_eq!(run.1["params"]["script_id"], "dev");
        assert_eq!(
            run.1["params"]["approval_id"],
            serde_json::Value::Null,
            "客户端不得伪造审批 ID"
        );
        send_json(
            &mut socket,
            &RpcResponse::ok(
                run.0.request_id,
                RpcResultData::ManagedScript(ScriptCommandResult::Accepted(run_snapshot(
                    ScriptRunState::Running,
                    "run-1",
                ))),
            ),
        )
        .await;

        // 事件 1：Started。
        send_json(
            &mut socket,
            &EventEnvelope::new(
                1,
                DaemonEvent::ScriptLifecycleChanged(lifecycle(
                    ScriptLifecyclePhase::Started,
                    run_snapshot(ScriptRunState::Running, "run-1"),
                )),
            ),
        )
        .await;

        // 事件 2：Exited，带退出码与结束时间（耗时由这两条事实算出）。
        let mut exited = run_snapshot(ScriptRunState::Exited, "run-1");
        exited.exit_code = Some(0);
        let started: DateTime<Utc> = exited.started_at.expect("开始时间");
        exited.finished_at = Some(started + chrono::Duration::milliseconds(1_500));
        send_json(
            &mut socket,
            &EventEnvelope::new(
                2,
                DaemonEvent::ScriptLifecycleChanged(lifecycle(
                    ScriptLifecyclePhase::Exited,
                    exited,
                )),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(120)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let mut scripts = ScriptsState::default();
    scripts.begin_list(Some("list-1".to_owned()));
    let list_id = connection
        .request(inspector::list_scripts_command("w1"))
        .expect("清单请求应被接受");
    let outcome = wait_outcome(&mut updates, &list_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("清单请求应成功：{outcome:?}");
    };
    let RpcResultData::ManagedScript(ScriptCommandResult::Listed(listed)) = *result else {
        panic!("结果类型必须是 Listed");
    };
    assert!(scripts.apply_listing("list-1", &listed));
    assert_eq!(scripts.entries.len(), 2);

    // 低风险直接启动 → 乐观态。
    let decision = scripts.request_start(0, Utc::now());
    assert!(matches!(
        decision,
        soxu_desktop::right_panel::StartDecision::Start { .. }
    ));
    assert!(
        scripts.entries[0]
            .run
            .as_ref()
            .is_some_and(|run| run.optimistic)
    );

    let run_id = connection
        .request(inspector::run_script_command("w1", "dev").expect("命令应可构造"))
        .expect("启动请求应被接受");
    let outcome = wait_outcome(&mut updates, &run_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("启动请求应成功：{outcome:?}");
    };
    let RpcResultData::ManagedScript(ScriptCommandResult::Accepted(snapshot)) = *result else {
        panic!("结果类型必须是 Accepted");
    };
    scripts.apply_run(&snapshot);
    assert_eq!(
        scripts.entries[0].run.as_ref().map(|run| run.state),
        Some(ScriptRunState::Running)
    );

    // 消费事件：Started 与 Exited。
    let mut seen = Vec::new();
    let collect = async {
        while let Some(update) = updates.recv().await {
            if let DaemonUpdate::Events { events, .. } = update {
                for envelope in events {
                    if let DaemonEvent::ScriptLifecycleChanged(event) = envelope.payload {
                        scripts.apply_event(&event);
                        seen.push(event.phase);
                    }
                }
                if seen.len() >= 2 {
                    return;
                }
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应收到两条生命周期事件");

    let run = scripts.entries[0].run.clone().expect("运行态");
    assert!(!run.optimistic, "事件必须覆盖乐观态");
    assert_eq!(run.run_id, "run-1", "run_id 只能来自服务端");
    assert_eq!(run.exit_code, Some(0));
    assert_eq!(run.duration_ms(), Some(1_500));
    let details = ScriptsState::run_details(&scripts.entries[0]);
    assert!(
        details.iter().any(|text| text.contains("退出码 0")),
        "{details:?}"
    );
    assert!(
        details.iter().any(|text| text.contains("1.5 s")),
        "{details:?}"
    );

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 2：启动后失败终态（非零退出码原样呈现）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_run_failure_surfaces_exit_code() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;
        let run = next_request_wire(&mut socket).await;
        send_json(
            &mut socket,
            &RpcResponse::ok(
                run.0.request_id,
                RpcResultData::ManagedScript(ScriptCommandResult::Accepted(run_snapshot(
                    ScriptRunState::Running,
                    "run-2",
                ))),
            ),
        )
        .await;

        let mut failed = run_snapshot(ScriptRunState::Failed, "run-2");
        failed.exit_code = Some(1);
        let started = failed.started_at.expect("开始时间");
        failed.finished_at = Some(started + chrono::Duration::milliseconds(400));
        send_json(
            &mut socket,
            &EventEnvelope::new(
                1,
                DaemonEvent::ScriptLifecycleChanged(lifecycle(
                    ScriptLifecyclePhase::Failed,
                    failed,
                )),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(120)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let mut scripts = ScriptsState::default();
    scripts.begin_list(Some("list-2".to_owned()));
    assert!(scripts.apply_listing(
        "list-2",
        &ScriptManifestListing {
            workspace_id: "w1".to_owned(),
            manifest_file: "paseo.json".to_owned(),
            scripts: vec![entry("dev", ScriptRiskLevel::Low)],
        }
    ));

    let run_id = connection
        .request(inspector::run_script_command("w1", "dev").expect("命令应可构造"))
        .expect("启动请求应被接受");
    let outcome = wait_outcome(&mut updates, &run_id).await;
    assert!(outcome.is_ok());

    let collect = async {
        while let Some(update) = updates.recv().await {
            if let DaemonUpdate::Events { events, .. } = update {
                for envelope in events {
                    if let DaemonEvent::ScriptLifecycleChanged(event) = envelope.payload {
                        scripts.apply_event(&event);
                        return;
                    }
                }
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应收到失败事件");

    let run = scripts.entries[0].run.clone().expect("运行态");
    assert_eq!(run.state, ScriptRunState::Failed);
    assert_eq!(run.exit_code, Some(1));
    assert_eq!(run.duration_ms(), Some(400));

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 3：温和停止与强制停止的 `force` 在线缆上必须不同。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_stop_gentle_and_forced_differ_on_the_wire() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;

        let gentle = next_request_wire(&mut socket).await;
        assert_eq!(gentle.1["method"], "stop_script");
        assert_eq!(gentle.1["params"]["run_id"], "run-3");
        assert_eq!(gentle.1["params"]["force"], false);
        send_json(
            &mut socket,
            &RpcResponse::ok(
                gentle.0.request_id,
                RpcResultData::ManagedScript(ScriptCommandResult::Snapshot(run_snapshot(
                    ScriptRunState::Stopping,
                    "run-3",
                ))),
            ),
        )
        .await;

        let forced = next_request_wire(&mut socket).await;
        assert_eq!(forced.1["params"]["force"], true);
        send_json(
            &mut socket,
            &RpcResponse::ok(
                forced.0.request_id,
                RpcResultData::ManagedScript(ScriptCommandResult::Snapshot(run_snapshot(
                    ScriptRunState::Cancelled,
                    "run-3",
                ))),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(80)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let mut scripts = ScriptsState::default();
    scripts.begin_list(Some("list-3".to_owned()));
    assert!(scripts.apply_listing(
        "list-3",
        &ScriptManifestListing {
            workspace_id: "w1".to_owned(),
            manifest_file: "paseo.json".to_owned(),
            scripts: vec![entry("dev", ScriptRiskLevel::Low)],
        }
    ));
    scripts.apply_run(&run_snapshot(ScriptRunState::Running, "run-3"));

    // 温和停止：直接发请求。
    let gentle = scripts.request_stop(0);
    let soxu_desktop::right_panel::StopDecision::Stop { run_id } = gentle else {
        panic!("温和停止应可立即发起：{gentle:?}");
    };
    let gentle_id = connection
        .request(inspector::stop_script_command(&run_id, false))
        .expect("温和停止请求应被接受");
    let outcome = wait_outcome(&mut updates, &gentle_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("温和停止应成功：{outcome:?}");
    };
    let RpcResultData::ManagedScript(ScriptCommandResult::Snapshot(snapshot)) = *result else {
        panic!("结果类型必须是 Snapshot");
    };
    scripts.apply_run(&snapshot);
    assert_eq!(
        scripts.entries[0].run.as_ref().map(|run| run.state),
        Some(ScriptRunState::Stopping)
    );

    // 强制停止：先确认，再发请求。
    scripts.apply_run(&run_snapshot(ScriptRunState::Running, "run-3"));
    assert_eq!(
        scripts.request_force_stop(0),
        soxu_desktop::right_panel::StopDecision::NeedsConfirm
    );
    let (title, detail) = scripts.confirm_copy().expect("强制停止要确认");
    assert!(title.contains("强制停止"));
    assert!(detail.contains("进程树"));
    let run_id = scripts.confirm_force_stop().expect("确认后返回运行 ID");
    let forced_id = connection
        .request(inspector::stop_script_command(&run_id, true))
        .expect("强制停止请求应被接受");
    let outcome = wait_outcome(&mut updates, &forced_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("强制停止应成功：{outcome:?}");
    };
    let RpcResultData::ManagedScript(ScriptCommandResult::Snapshot(snapshot)) = *result else {
        panic!("结果类型必须是 Snapshot");
    };
    scripts.apply_run(&snapshot);
    assert_eq!(
        scripts.entries[0].run.as_ref().map(|run| run.state),
        Some(ScriptRunState::Cancelled)
    );

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 4：事件覆盖乐观态（乐观态不得冒充服务端事实）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lifecycle_event_overrides_optimistic_state() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;
        // 只推事件，不回任何请求：证明事件路径独立于响应路径。
        send_json(
            &mut socket,
            &EventEnvelope::new(
                1,
                DaemonEvent::ScriptLifecycleChanged(lifecycle(
                    ScriptLifecyclePhase::Started,
                    run_snapshot(ScriptRunState::Running, "run-4"),
                )),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(120)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let mut scripts = ScriptsState::default();
    scripts.begin_list(Some("list-4".to_owned()));
    assert!(scripts.apply_listing(
        "list-4",
        &ScriptManifestListing {
            workspace_id: "w1".to_owned(),
            manifest_file: "paseo.json".to_owned(),
            scripts: vec![entry("dev", ScriptRiskLevel::Low)],
        }
    ));
    // 乐观启动（run_id 为空）。
    scripts.request_start(0, Utc::now());
    assert!(
        scripts.entries[0]
            .run
            .as_ref()
            .is_some_and(|run| run.optimistic)
    );

    let collect = async {
        while let Some(update) = updates.recv().await {
            if let DaemonUpdate::Events { events, .. } = update {
                for envelope in events {
                    if let DaemonEvent::ScriptLifecycleChanged(event) = envelope.payload {
                        scripts.apply_event(&event);
                        return;
                    }
                }
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应收到 Started 事件");

    let run = scripts.entries[0].run.clone().expect("运行态");
    assert!(!run.optimistic);
    assert_eq!(run.run_id, "run-4");

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 5：权限不足与离线都映射成可执行状态，不伪装成空清单。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn permission_and_offline_errors_map_to_actionable_states() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;
        let list = next_request_wire(&mut socket).await;

        // 权限不足：策略拒绝。
        send_json(
            &mut socket,
            &RpcResponse::err(
                list.0.request_id,
                ActionableError::new(
                    ErrorCode::PolicyDenied,
                    "当前权限不允许读取受管脚本",
                    "本次请求未执行",
                    "把会话权限提升到「执行」后重试",
                ),
            ),
        )
        .await;

        // 随后拒绝 PTY 打开：能力未协商（可执行降级）。
        let open = next_request_wire(&mut socket).await;
        assert_eq!(open.1["method"], "open_pty");
        send_json(
            &mut socket,
            &RpcResponse::err(
                open.0.request_id,
                ActionableError::new(
                    ErrorCode::Unsupported,
                    "守护进程未协商 受控终端 能力（controlled_pty）",
                    "该请求未执行，未创建会话",
                    "请先声明 `controlled_pty` 能力位后重试",
                ),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(80)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let mut scripts = ScriptsState::default();
    scripts.begin_list(Some("list-5".to_owned()));
    let list_id = connection
        .request(inspector::list_scripts_command("w1"))
        .expect("清单请求应被接受");
    let outcome = wait_outcome(&mut updates, &list_id).await;
    let error = outcome.error().expect("策略拒绝必须是错误结局");
    scripts.fail_list(Some("list-5"), inspector::scripts_state_from_error(error));
    match &scripts.load {
        ScriptsLoadState::Denied { remediation, .. } => {
            assert!(remediation.contains("权限"), "{remediation}");
        }
        other => panic!("策略拒绝必须落权限不足态，实际 {other:?}"),
    }
    let empty = scripts.empty_state().expect("权限不足要给空态");
    assert!(empty.is_error);
    assert!(empty.title.contains("权限不足"));

    // PTY 打开：能力未协商 → 降级态。
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.begin_open("s1");
    let open_id = connection
        .request(inspector::open_pty_command("w1", 120, 40).expect("命令应可构造"))
        .expect("打开请求应被接受");
    let outcome = wait_outcome(&mut updates, &open_id).await;
    let error = outcome.error().expect("未协商能力必须是错误结局");
    terminal.fail("s1", inspector::pty_state_from_error(error));
    let view = terminal.active().expect("活动视图");
    assert!(matches!(view.state, PtyState::Unavailable { .. }));
    assert!(!terminal.accepts_input());

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 6：PTY 打开 → 写入 → 输出 → 退出；两个会话缓冲互不串台。
///
/// 顺序刻意固定为「响应在前、事件在后」：客户端按 `request_id` 等结局时
/// 不会丢弃事件批，测试因此是确定性的（不是靠 sleep 抢时序）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pty_open_write_output_and_exit_close_the_loop() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;

        // 第一个会话。
        let open = next_request_wire(&mut socket).await;
        assert_eq!(open.1["method"], "open_pty");
        assert_eq!(open.1["params"]["size"]["columns"], 120);
        assert_eq!(open.1["params"]["size"]["rows"], 40);
        send_json(
            &mut socket,
            &RpcResponse::ok(
                open.0.request_id,
                RpcResultData::ControlledPty(PtyCommandResult::Opened(
                    soxu_protocol::OpenPtyResponse {
                        session: pty_snapshot("p1", PtySessionState::Running),
                    },
                )),
            ),
        )
        .await;

        // 写入：`\x03` 必须原样过线（SIGINT）。
        let write = next_request_wire(&mut socket).await;
        assert_eq!(write.1["method"], "write_pty");
        assert_eq!(write.1["params"]["data"], "\u{3}");
        send_json(
            &mut socket,
            &RpcResponse::ok(
                write.0.request_id,
                RpcResultData::ControlledPty(PtyCommandResult::Written(
                    soxu_protocol::WritePtyResponse {
                        pty_id: pty_id("p1"),
                        accepted_bytes: 1,
                    },
                )),
            ),
        )
        .await;

        // 第二个会话（验证隔离）。
        let open2 = next_request_wire(&mut socket).await;
        send_json(
            &mut socket,
            &RpcResponse::ok(
                open2.0.request_id,
                RpcResultData::ControlledPty(PtyCommandResult::Opened(
                    soxu_protocol::OpenPtyResponse {
                        session: pty_snapshot("p2", PtySessionState::Running),
                    },
                )),
            ),
        )
        .await;

        // 主动关闭第一个会话。
        let close = next_request_wire(&mut socket).await;
        assert_eq!(close.1["method"], "close_pty");
        assert_eq!(close.1["params"]["reason"], "client_request");
        send_json(
            &mut socket,
            &RpcResponse::ok(
                close.0.request_id,
                RpcResultData::ControlledPty(PtyCommandResult::Closed(
                    soxu_protocol::ClosePtyResponse {
                        session: pty_snapshot("p1", PtySessionState::Closed),
                    },
                )),
            ),
        )
        .await;

        // 全部响应之后再推事件：输出（第一会话）与退出（第二会话）。
        send_json(
            &mut socket,
            &EventEnvelope::new(
                1,
                DaemonEvent::PtyActivity(PtyEvent::Output(output_chunk(
                    "p1",
                    0,
                    "\u{1b}[32mok\u{1b}[0m",
                ))),
            ),
        )
        .await;
        send_json(
            &mut socket,
            &EventEnvelope::new(
                2,
                DaemonEvent::PtyActivity(PtyEvent::Exited {
                    pty_id: pty_id("p2"),
                    exit: PtyExitStatus {
                        exit_code: Some(0),
                        exit_signal: None,
                    },
                    last_sequence: 0,
                }),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(120)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.begin_open("s1");
    let open_id = connection
        .request(inspector::open_pty_command("w1", 120, 40).expect("命令应可构造"))
        .expect("打开请求应被接受");
    let outcome = wait_outcome(&mut updates, &open_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("打开应成功：{outcome:?}");
    };
    let RpcResultData::ControlledPty(PtyCommandResult::Opened(response)) = *result else {
        panic!("结果类型必须是 Opened");
    };
    assert!(terminal.apply_opened("s1", &response.session));
    assert!(terminal.accepts_input());

    let write_id = connection
        .request(inspector::write_pty_command("p1", "\u{3}").expect("写入命令应可构造"))
        .expect("写入请求应被接受");
    let outcome = wait_outcome(&mut updates, &write_id).await;
    assert!(outcome.is_ok(), "写入应成功：{outcome:?}");

    // 第二个会话：切走后第一个会话的缓冲必须原样保留。
    terminal.activate("s2");
    terminal.begin_open("s2");
    let open2_id = connection
        .request(inspector::open_pty_command("w1", 120, 40).expect("命令应可构造"))
        .expect("第二次打开应被接受");
    let outcome = wait_outcome(&mut updates, &open2_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("第二次打开应成功：{outcome:?}");
    };
    let RpcResultData::ControlledPty(PtyCommandResult::Opened(response)) = *result else {
        panic!("结果类型必须是 Opened");
    };
    terminal.apply_opened("s2", &response.session);

    // 主动关闭第一个会话（关闭原因固定为 client_request，线缆已断言）。
    terminal.begin_close("s1");
    let close_id = connection
        .request(inspector::close_pty_command("p1").expect("关闭命令应可构造"))
        .expect("关闭请求应被接受");
    let outcome = wait_outcome(&mut updates, &close_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("关闭应成功：{outcome:?}");
    };
    let RpcResultData::ControlledPty(PtyCommandResult::Closed(response)) = *result else {
        panic!("结果类型必须是 Closed");
    };
    assert_eq!(response.session.state, PtySessionState::Closed);

    // 事件在响应之后到达：两条都必须落到对应会话。
    let collect = async {
        let mut seen = 0usize;
        while let Some(update) = updates.recv().await {
            if let DaemonUpdate::Events { events, .. } = update {
                for envelope in events {
                    if let DaemonEvent::PtyActivity(event) = envelope.payload {
                        terminal.apply_event(&event);
                        seen += 1;
                    }
                }
                if seen >= 2 {
                    return;
                }
            }
        }
    };
    tokio::time::timeout(TEST_BUDGET, collect)
        .await
        .expect("应收到输出与退出事件");

    let first = terminal.view("s1").expect("第一个会话");
    assert!(
        first.buffer.text().contains("ok"),
        "输出必须追加到对应会话：{:?}",
        first.buffer.text()
    );
    let second = terminal.view("s2").expect("第二个会话");
    assert!(second.buffer.is_empty(), "第二个会话不得串台");
    assert!(matches!(
        second.state,
        PtyState::Exited {
            exit_code: Some(0),
            ..
        }
    ));
    assert!(
        !terminal
            .view("s2")
            .is_some_and(|view| view.state.accepts_input())
    );

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}
