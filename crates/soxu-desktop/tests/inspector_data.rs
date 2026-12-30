//! 右栏数据面集成测试（Soxu #308）：真实 stub WS + 真实协议形状 + 真实状态机。
//!
//! 覆盖五类必须由线缆证明的行为：
//!
//! 1. `GetWorkspaceDiff` → 右栏文件清单的 1:1 映射（缺失统计不补 0）；
//! 2. `ReadDiffReview` → 补丁状态（含 `patch = null` 的 `skip_reason` 四类）；
//! 3. **陈旧响应丢弃**：旧列表/旧文件补丁晚到，绝不覆盖新选择（三元组判定）；
//! 4. 能力位未协商（`Unsupported`）→ 可执行降级空态；
//! 5. 断线 → 在途请求失败结案，状态落到失败态而不是永远「加载中」。
//!
//! 不访问外网、不依赖真实 daemon，也不启动 GUI。

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use soxu_desktop::daemon::inspector;
use soxu_desktop::daemon::{
    ConnectionState, DaemonConnection, DaemonEndpoint, DaemonUpdate, RequestOutcome, RetryPolicy,
};
use soxu_desktop::right_panel::{
    DiffBase, DiffListToken, DiffLoadState, DiffReviewToken, ListingState, PatchState,
    RightPanelState,
};
use soxu_protocol::{
    ActionableError, ClientHello, DaemonFeature, DaemonFeatureSet, DiffReviewSkipReason, ErrorCode,
    PROTOCOL_VERSION, RpcCommand, RpcRequest, RpcResponse, RpcResultData, ServerHello,
    StateSnapshot,
};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

type StubSocket = WebSocketStream<TcpStream>;

const TEST_BUDGET: Duration = Duration::from_secs(20);

fn server_hello() -> ServerHello {
    ServerHello {
        daemon_version: "0.1.0-stub".to_owned(),
        daemon_fingerprint: "stub-fingerprint".to_owned(),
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

async fn next_request(socket: &mut StubSocket) -> RpcRequest {
    loop {
        let message = socket.next().await.expect("应还有帧").expect("帧应可读");
        if let Message::Text(raw) = message
            && let Ok(request) = serde_json::from_str::<RpcRequest>(raw.as_str())
        {
            return request;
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
        .expect("应在预算内收到请求结局")
}

/// 构造一帧真实的 `WorkspaceDiffResult`（线缆形状与服务端一致）。
fn workspace_diff_result(paths: &[(&str, Option<u32>, Option<u32>, bool)]) -> serde_json::Value {
    let files: Vec<serde_json::Value> = paths
        .iter()
        .map(|(path, added, deleted, binary)| {
            json!({
                "change": { "kind": "modified", "path": path, "previous_path": null },
                "binary": binary,
                "added_lines": added,
                "deleted_lines": deleted,
                "hunks": [],
            })
        })
        .collect();
    json!({
        "workspace_id": "w1",
        "session_id": "s1",
        "base": { "kind": "uncommitted" },
        "from": {
            "baseline": null,
            "tree_oid": "1111111111111111111111111111111111111111",
            "commit_oid": null,
            "coverage": null,
            "omissions": [],
            "state": "unavailable",
            "untracked_paths": 0,
        },
        "to": {
            "baseline": null,
            "tree_oid": null,
            "commit_oid": null,
            "coverage": null,
            "omissions": [],
            "state": "unavailable",
            "untracked_paths": 3,
        },
        "coverage": {
            "tracked_paths": files.len(),
            "untracked_paths": 3,
            "omitted_paths": 0,
            "manifest_digest": null,
        },
        "omissions": [],
        "incomplete_reason": null,
        "files": files,
    })
}

/// 构造一帧真实的 `DiffReviewPayload`。
fn review_payload(
    path: &str,
    patch: Option<&str>,
    skip_reason: Option<DiffReviewSkipReason>,
) -> serde_json::Value {
    let truncated = skip_reason.is_some_and(DiffReviewSkipReason::withholds_content);
    json!({
        "workspace_id": "w1",
        "session_id": "s1",
        "base": { "kind": "uncommitted" },
        "path": path,
        "previous_path": null,
        "kind": "modified",
        "binary": false,
        "patch": patch,
        "patch_bytes": patch.map_or(0, |text| text.len()),
        "truncated": truncated,
        "skip_reason": skip_reason.map(skip_reason_token),
        "base_commit_oid": null,
        "base_tree_oid": null,
        "head_commit_oid": null,
        "head_tree_oid": null,
        "observed_at": "2026-12-02T00:00:00Z",
    })
}

fn skip_reason_token(reason: DiffReviewSkipReason) -> &'static str {
    match reason {
        DiffReviewSkipReason::ReviewBudget => "review_budget",
        DiffReviewSkipReason::BinaryContent => "binary_content",
        DiffReviewSkipReason::Unchanged => "unchanged",
        DiffReviewSkipReason::UnsupportedEncoding => "unsupported_encoding",
    }
}

fn decode(result: RpcResultData) -> RpcResultData {
    result
}

/// 用例 1：清单 → 文件映射（缺失统计保持 `None`），随后补丁真实到达。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn workspace_diff_and_review_round_trip_through_stub_ws() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;

        let list = next_request(&mut socket).await;
        assert!(matches!(list.command, RpcCommand::GetWorkspaceDiff(_)));
        send_json(
            &mut socket,
            &RpcResponse::ok(
                list.request_id,
                RpcResultData::WorkspaceDiff(
                    serde_json::from_value(workspace_diff_result(&[
                        ("src/lib.rs", Some(7), Some(2), false),
                        ("assets/logo.png", None, None, true),
                    ]))
                    .expect("清单帧必须可解析"),
                ),
            ),
        )
        .await;

        let review = next_request(&mut socket).await;
        assert!(matches!(review.command, RpcCommand::ReadDiffReview(_)));
        send_json(
            &mut socket,
            &RpcResponse::ok(
                review.request_id,
                RpcResultData::DiffReview(
                    serde_json::from_value(review_payload(
                        "src/lib.rs",
                        Some("@@ -1,1 +1,2 @@\n let a = 1;\n+let b = 2;\n"),
                        None,
                    ))
                    .expect("补丁帧必须可解析"),
                ),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let mut state = RightPanelState::placeholder();
    let base = DiffBase::Uncommitted;
    state.diff.begin_list(None);
    let list_id = connection
        .request(inspector::workspace_diff_command("w1", "s1", &base))
        .expect("清单请求应被接受");
    let outcome = wait_outcome(&mut updates, &list_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("清单请求应成功：{outcome:?}");
    };
    let RpcResultData::WorkspaceDiff(diff) = decode(*result) else {
        panic!("结果类型必须是 WorkspaceDiff");
    };
    let token = DiffListToken {
        request_id: list_id.clone(),
        base: base.clone(),
    };
    state.diff.begin_list(Some(token.clone()));
    assert!(state.diff.apply_list(
        &token,
        inspector::diff_files(&diff),
        inspector::list_notice(&diff)
    ));

    // 缺失统计不得补 0；二进制由服务端标记。
    let binary = state
        .diff
        .files
        .iter()
        .find(|file| file.path() == "assets/logo.png")
        .expect("二进制文件应在清单里");
    assert!(binary.binary);
    assert_eq!(binary.additions, None);
    assert_eq!(binary.stat_label(), "二进制");
    // 未跟踪路径未纳入比较必须可见。
    assert!(
        state
            .diff
            .notice
            .as_ref()
            .is_some_and(|notice| notice.description.contains('3'))
    );

    // 选中第一个文件 → 读取补丁。
    state.diff.select(0);
    state.diff.patch = PatchState::Loading;
    let path = state.diff.selected_path().expect("应有选中文件").to_owned();
    let review_id = connection
        .request(inspector::diff_review_command("w1", "s1", &base, &path))
        .expect("补丁请求应被接受");
    let outcome = wait_outcome(&mut updates, &review_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("补丁请求应成功：{outcome:?}");
    };
    let RpcResultData::DiffReview(payload) = decode(*result) else {
        panic!("结果类型必须是 DiffReview");
    };
    let review_token = DiffReviewToken {
        request_id: review_id,
        base: base.clone(),
        path: path.clone(),
    };
    state.diff.begin_review(review_token.clone());
    assert!(
        state
            .diff
            .apply_review(&review_token, inspector::review_view(&payload))
    );
    assert_eq!(state.diff.patch, PatchState::Ready);
    assert_eq!(state.diff.parsed.lines.len(), 3, "区段头 + 上下文 + 新增行");

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 2：旧清单晚到不得覆盖新清单（区域：选区 + 基准 + request_id）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn late_diff_list_response_never_overwrites_newer_one() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;

        let first = next_request(&mut socket).await;
        let second = next_request(&mut socket).await;
        // 新请求先回，旧请求后回：真实网络里完全可能发生。
        send_json(
            &mut socket,
            &RpcResponse::ok(
                second.request_id,
                RpcResultData::WorkspaceDiff(
                    serde_json::from_value(workspace_diff_result(&[(
                        "new.rs",
                        Some(1),
                        Some(0),
                        false,
                    )]))
                    .expect("新清单应可解析"),
                ),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(60)).await;
        send_json(
            &mut socket,
            &RpcResponse::ok(
                first.request_id,
                RpcResultData::WorkspaceDiff(
                    serde_json::from_value(workspace_diff_result(&[
                        ("old-a.rs", Some(9), Some(9), false),
                        ("old-b.rs", Some(9), Some(9), false),
                    ]))
                    .expect("旧清单应可解析"),
                ),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let mut state = RightPanelState::placeholder();
    let base = DiffBase::Uncommitted;
    state.diff.begin_list(None);
    let old_id = connection
        .request(inspector::workspace_diff_command("w1", "s1", &base))
        .expect("旧请求应被接受");
    let old_token = DiffListToken {
        request_id: old_id.clone(),
        base: base.clone(),
    };
    state.diff.begin_list(None);
    let new_id = connection
        .request(inspector::workspace_diff_command("w1", "s1", &base))
        .expect("新请求应被接受");
    let new_token = DiffListToken {
        request_id: new_id.clone(),
        base: base.clone(),
    };

    let outcome = wait_outcome(&mut updates, &new_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("新清单应成功：{outcome:?}");
    };
    let RpcResultData::WorkspaceDiff(diff) = decode(*result) else {
        panic!("结果类型必须是 WorkspaceDiff");
    };
    state.diff.begin_list(Some(new_token.clone()));
    assert!(
        state
            .diff
            .apply_list(&new_token, inspector::diff_files(&diff), None)
    );
    assert_eq!(state.diff.files.len(), 1);
    assert_eq!(state.diff.files[0].path(), "new.rs");

    // 旧响应晚到：必须被丢弃，且不得回退选择/清单。
    let outcome = wait_outcome(&mut updates, &old_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("旧清单请求本身应成功：{outcome:?}");
    };
    let RpcResultData::WorkspaceDiff(diff) = decode(*result) else {
        panic!("结果类型必须是 WorkspaceDiff");
    };
    assert!(
        !state
            .diff
            .apply_list(&old_token, inspector::diff_files(&diff), None),
        "旧清单必须判为陈旧并丢弃"
    );
    assert_eq!(state.diff.files.len(), 1);
    assert_eq!(state.diff.files[0].path(), "new.rs");

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 3：旧文件的补丁晚到不得覆盖当前选中文件。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn late_review_response_is_dropped_by_triple_token() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;

        let first = next_request(&mut socket).await;
        let second = next_request(&mut socket).await;
        send_json(
            &mut socket,
            &RpcResponse::ok(
                second.request_id,
                RpcResultData::DiffReview(
                    serde_json::from_value(review_payload(
                        "second.rs",
                        Some("@@ -1,1 +1,2 @@\n a\n+b\n"),
                        None,
                    ))
                    .expect("第二个补丁应可解析"),
                ),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(60)).await;
        send_json(
            &mut socket,
            &RpcResponse::ok(
                first.request_id,
                RpcResultData::DiffReview(
                    serde_json::from_value(review_payload(
                        "first.rs",
                        Some("@@ -1,1 +1,1 @@\n-old\n+new\n"),
                        None,
                    ))
                    .expect("第一个补丁应可解析"),
                ),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let base = DiffBase::Uncommitted;
    let mut state = RightPanelState::placeholder();
    state.diff.set_files(vec![
        soxu_desktop::right_panel::DiffFile::new(
            soxu_protocol::GitPathChange {
                kind: soxu_protocol::GitPathChangeKind::Modified,
                path: "first.rs".to_owned(),
                previous_path: None,
            },
            1,
            1,
        ),
        soxu_desktop::right_panel::DiffFile::new(
            soxu_protocol::GitPathChange {
                kind: soxu_protocol::GitPathChangeKind::Modified,
                path: "second.rs".to_owned(),
                previous_path: None,
            },
            1,
            0,
        ),
    ]);

    state.diff.select(0);
    state.diff.patch = PatchState::Loading;
    let first_id = connection
        .request(inspector::diff_review_command(
            "w1", "s1", &base, "first.rs",
        ))
        .expect("第一个补丁请求应被接受");
    let first_token = DiffReviewToken {
        request_id: first_id.clone(),
        base: base.clone(),
        path: "first.rs".to_owned(),
    };

    state.diff.select(1);
    state.diff.patch = PatchState::Loading;
    let second_id = connection
        .request(inspector::diff_review_command(
            "w1",
            "s1",
            &base,
            "second.rs",
        ))
        .expect("第二个补丁请求应被接受");
    let second_token = DiffReviewToken {
        request_id: second_id.clone(),
        base: base.clone(),
        path: "second.rs".to_owned(),
    };

    let outcome = wait_outcome(&mut updates, &second_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("第二个补丁应成功：{outcome:?}");
    };
    let RpcResultData::DiffReview(payload) = decode(*result) else {
        panic!("结果类型必须是 DiffReview");
    };
    state.diff.begin_review(second_token.clone());
    assert!(
        state
            .diff
            .apply_review(&second_token, inspector::review_view(&payload))
    );
    assert_eq!(state.diff.selected_path(), Some("second.rs"));

    let outcome = wait_outcome(&mut updates, &first_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("第一个补丁请求本身应成功：{outcome:?}");
    };
    let RpcResultData::DiffReview(payload) = decode(*result) else {
        panic!("结果类型必须是 DiffReview");
    };
    assert!(
        !state
            .diff
            .apply_review(&first_token, inspector::review_view(&payload)),
        "旧文件的补丁必须判为陈旧并丢弃"
    );
    assert_eq!(state.diff.selected_path(), Some("second.rs"));
    assert_eq!(state.diff.patch, PatchState::Ready);

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 4：`patch = null` 的四种原因都落地成结构化空态，`truncated` 严格一致。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skip_reasons_reach_view_state_over_the_wire() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;

        for (path, reason) in [
            ("budget.rs", DiffReviewSkipReason::ReviewBudget),
            ("binary.png", DiffReviewSkipReason::BinaryContent),
            ("same.rs", DiffReviewSkipReason::Unchanged),
            ("latin1.txt", DiffReviewSkipReason::UnsupportedEncoding),
        ] {
            let request = next_request(&mut socket).await;
            send_json(
                &mut socket,
                &RpcResponse::ok(
                    request.request_id,
                    RpcResultData::DiffReview(
                        serde_json::from_value(review_payload(path, None, Some(reason)))
                            .expect("跳过帧应可解析"),
                    ),
                ),
            )
            .await;
        }

        // 违约帧：patch 与 skip_reason 同时缺失。
        let request = next_request(&mut socket).await;
        send_json(
            &mut socket,
            &RpcResponse::ok(
                request.request_id,
                RpcResultData::DiffReview(
                    serde_json::from_value(review_payload("broken.rs", None, None))
                        .expect("违约帧应可解析"),
                ),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let base = DiffBase::Uncommitted;
    let mut state = RightPanelState::placeholder();
    for (path, reason) in [
        ("budget.rs", DiffReviewSkipReason::ReviewBudget),
        ("binary.png", DiffReviewSkipReason::BinaryContent),
        ("same.rs", DiffReviewSkipReason::Unchanged),
        ("latin1.txt", DiffReviewSkipReason::UnsupportedEncoding),
    ] {
        state
            .diff
            .set_files(vec![soxu_desktop::right_panel::DiffFile::new(
                soxu_protocol::GitPathChange {
                    kind: soxu_protocol::GitPathChangeKind::Modified,
                    path: path.to_owned(),
                    previous_path: None,
                },
                1,
                1,
            )]);
        state.diff.select(0);
        state.diff.patch = PatchState::Loading;
        let request_id = connection
            .request(inspector::diff_review_command("w1", "s1", &base, path))
            .expect("补丁请求应被接受");
        let outcome = wait_outcome(&mut updates, &request_id).await;
        let RequestOutcome::Ok(result) = outcome else {
            panic!("{path} 的请求应成功：{outcome:?}");
        };
        let RpcResultData::DiffReview(payload) = decode(*result) else {
            panic!("结果类型必须是 DiffReview");
        };
        let token = DiffReviewToken {
            request_id,
            base: base.clone(),
            path: path.to_owned(),
        };
        state.diff.begin_review(token.clone());
        assert!(
            state
                .diff
                .apply_review(&token, inspector::review_view(&payload))
        );
        assert_eq!(state.diff.patch, PatchState::Skipped(reason), "{path}");
        assert!(state.diff.parsed.is_empty(), "{path} 不得伪造行文本");
        assert_eq!(
            payload.truncated,
            inspector::withholds_content(&payload),
            "truncated 必须严格等价于 withholds_content"
        );
    }

    // 违约帧：必须判失败，而不是显示「无变化」。
    state
        .diff
        .set_files(vec![soxu_desktop::right_panel::DiffFile::new(
            soxu_protocol::GitPathChange {
                kind: soxu_protocol::GitPathChangeKind::Modified,
                path: "broken.rs".to_owned(),
                previous_path: None,
            },
            1,
            1,
        )]);
    state.diff.select(0);
    state.diff.patch = PatchState::Loading;
    let request_id = connection
        .request(inspector::diff_review_command(
            "w1",
            "s1",
            &base,
            "broken.rs",
        ))
        .expect("违约补丁请求应被接受");
    let outcome = wait_outcome(&mut updates, &request_id).await;
    let RequestOutcome::Ok(result) = outcome else {
        panic!("违约帧请求本身应成功：{outcome:?}");
    };
    let RpcResultData::DiffReview(payload) = decode(*result) else {
        panic!("结果类型必须是 DiffReview");
    };
    let token = DiffReviewToken {
        request_id,
        base: base.clone(),
        path: "broken.rs".to_owned(),
    };
    state.diff.begin_review(token.clone());
    assert!(
        state
            .diff
            .apply_review(&token, inspector::review_view(&payload))
    );
    assert!(
        matches!(
            state.diff.patch,
            PatchState::Failed { .. } | PatchState::Localized(_)
        ),
        "违约必须判失败，实际 {:?}",
        state.diff.patch
    );

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 5：能力位未协商 → 可执行降级空态（不是失败、不是伪造空清单）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsupported_capability_degrades_to_actionable_empty_state() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;

        let list = next_request(&mut socket).await;
        send_json(
            &mut socket,
            &RpcResponse::err(
                list.request_id,
                ActionableError::new(
                    ErrorCode::Unsupported,
                    "守护进程未协商 工作区 Diff 能力（workspace_diff）",
                    "该请求未执行，没有产生任何 Git 变更",
                    "请先声明 `workspace_diff` 能力位后重试",
                ),
            ),
        )
        .await;

        let files = next_request(&mut socket).await;
        send_json(
            &mut socket,
            &RpcResponse::err(
                files.request_id,
                ActionableError::new(
                    ErrorCode::Unsupported,
                    "守护进程未协商 工作区文件清单 能力（workspace_file_tree）",
                    "该请求未执行",
                    "请先声明 `workspace_file_tree` 能力位后重试",
                ),
            ),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let base = DiffBase::Uncommitted;
    let mut state = RightPanelState::placeholder();
    state.diff.begin_list(None);
    let list_id = connection
        .request(inspector::workspace_diff_command("w1", "s1", &base))
        .expect("清单请求应被接受");
    let outcome = wait_outcome(&mut updates, &list_id).await;
    let error = outcome.error().expect("未协商能力必须是错误结局");
    assert!(inspector::capability_missing(error));
    assert!(
        state
            .diff
            .fail_list(&base, None, inspector::diff_load_state(error))
    );
    match &state.diff.load {
        DiffLoadState::Unavailable {
            summary,
            remediation,
        } => {
            assert!(summary.contains("workspace_diff"));
            assert!(!remediation.is_empty());
        }
        other => panic!("能力缺失必须走降级态，实际 {other:?}"),
    }
    // 降级态要能渲染成可执行空态，而不是「暂无变更」。
    let empty = state.diff.empty_state().expect("降级态必须给空态");
    assert!(!empty.is_error);
    assert!(empty.remediation.is_some());

    state.files.begin("", String::new());
    let files_id = connection
        .request(inspector::workspace_files_command("w1", ""))
        .expect("清单请求应被接受");
    state.files.begin("", files_id.clone());
    let outcome = wait_outcome(&mut updates, &files_id).await;
    let error = outcome.error().expect("未协商能力必须是错误结局");
    assert!(
        state
            .files
            .settle(&files_id, inspector::listing_state(error))
    );
    let root = state.files.root().expect("根清单应存在");
    assert!(matches!(root.state, ListingState::Unavailable { .. }));
    assert!(root.entries.is_empty(), "降级态不得伪造条目");

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}

/// 用例 6：请求在途时断线 → 失败结案，状态不会永远停在「加载中」。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnect_fails_pending_inspector_request() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定回环端口");
    let endpoint = endpoint_for(&listener);

    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let _ = expect_client_hello(&mut socket).await;
        send_json(&mut socket, &server_hello()).await;
        let _request = next_request(&mut socket).await;
        // 收下请求后立刻断线：客户端必须为在途请求产出失败结局。
        let _ = socket.send(Message::Close(None)).await;
        drop(socket);
    });

    let (connection, mut updates) =
        DaemonConnection::start(endpoint, RetryPolicy::for_tests()).expect("连接线程应能启动");
    wait_online(&mut updates).await;

    let base = DiffBase::Uncommitted;
    let mut state = RightPanelState::placeholder();
    state.diff.begin_list(None);
    let list_id = connection
        .request(inspector::workspace_diff_command("w1", "s1", &base))
        .expect("清单请求应被接受");
    let outcome = wait_outcome(&mut updates, &list_id).await;
    let error = outcome.error().expect("断线必须产出失败结局");
    assert!(!error.remediation_zh.is_empty());
    assert!(
        state
            .diff
            .fail_list(&base, None, inspector::diff_load_state(error)),
        "加载中的清单必须能被失败结局收口"
    );
    assert!(
        matches!(state.diff.load, DiffLoadState::Failed { .. }),
        "实际 {:?}",
        state.diff.load
    );
    assert!(state.diff.empty_state().is_some_and(|empty| empty.is_error));

    drop(connection);
    server.await.expect("stub 任务应正常结束");
}
