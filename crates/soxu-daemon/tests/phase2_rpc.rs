use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use futures_util::{SinkExt, StreamExt};
use soxu_daemon::{DaemonState, FeatureGate, build_router};
use soxu_protocol::{
    ClientHello, ClientKind, DaemonEvent, ErrorCode, NativeHistoryActionRequest,
    NativeHistoryEntryId, PROTOCOL_VERSION, RpcCommand, RpcRequest, RpcResponse, RpcResultData,
    ServerHello, SoxuPreferences, ThemeMode, WorkspaceSymbolsRequest,
};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::broadcast::error::TryRecvError, time::timeout};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tower::ServiceExt;

fn state(features: FeatureGate) -> Arc<DaemonState> {
    Arc::new(
        DaemonState::open_with_environment(
            None,
            "http://127.0.0.1:0",
            false,
            soxu_magpie::EnvironmentMode::StandaloneNative,
        )
        .expect("打开隔离内存守护进程")
        .with_feature_gate(features)
        .expect("注入能力门控"),
    )
}

/// 走真实 HTTP 路由（`/api/rpc` → `handle_transport_rpc`），不直接调用内部替身。
async fn transport_rpc(state: &Arc<DaemonState>, request: RpcRequest) -> RpcResponse {
    let body = serde_json::to_vec(&request).expect("编码真实线缆请求");
    transport_rpc_raw(state, body).await
}

async fn transport_rpc_raw(state: &Arc<DaemonState>, body: Vec<u8>) -> RpcResponse {
    let response = build_router(Arc::clone(state))
        .oneshot(
            Request::post("/api/rpc")
                .header("host", "127.0.0.1:0")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .expect("构造 HTTP 请求"),
        )
        .await
        .expect("路由返回响应");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("读取响应体");
    serde_json::from_slice(&bytes).expect("解码 RpcResponse")
}

fn assert_actionable_rejected(
    response: &RpcResponse,
    request_id: &str,
    label: &str,
    expected: ErrorCode,
) {
    assert_eq!(response.request_id, request_id, "{label}");
    assert!(!response.ok, "{label} 必须拒绝");
    assert!(response.result.is_none(), "{label} 不得返回结果");
    let error = response.error.as_ref().expect("必须返回三要素错误");
    assert_eq!(error.code, expected, "{label}");
    assert!(!error.impact_scope_zh.is_empty(), "{label} 缺少影响范围");
    assert!(!error.remediation_zh.is_empty(), "{label} 缺少建议处理");
    assert!(
        error
            .diagnostic_detail
            .as_deref()
            .is_none_or(|detail| !detail.contains("nh_") && !detail.contains("wks_fixture")),
        "{label} 不应回显请求细节"
    );
}

fn phase2_commands() -> Vec<(&'static str, RpcCommand)> {
    let resume = NativeHistoryActionRequest {
        entry_id: NativeHistoryEntryId::try_from("nh_0123456789abcdef".to_owned())
            .expect("有效句柄"),
        workspace_id: Some("wks_fixture".to_owned()),
        title: Some("恢复历史".to_owned()),
    };
    let fork = NativeHistoryActionRequest {
        entry_id: NativeHistoryEntryId::try_from("nh_fedcba9876543210".to_owned())
            .expect("有效句柄"),
        workspace_id: None,
        title: None,
    };
    vec![
        (
            "resume_native_history",
            RpcCommand::ResumeNativeHistory(resume),
        ),
        ("fork_native_history", RpcCommand::ForkNativeHistory(fork)),
        (
            "list_workspace_symbols",
            RpcCommand::ListWorkspaceSymbols(WorkspaceSymbolsRequest {
                workspace_id: "wks_fixture".to_owned(),
                query: Some("parse".to_owned()),
                limit: Some(20),
            }),
        ),
    ]
}

#[tokio::test]
async fn update_preferences_preserves_missing_keybindings_and_explicitly_clears() {
    let dir = tempfile::TempDir::new().expect("隔离数据目录");
    let open = || {
        Arc::new(
            DaemonState::open_with_environment(
                Some(dir.path()),
                "http://127.0.0.1:0",
                false,
                soxu_magpie::EnvironmentMode::StandaloneNative,
            )
            .expect("打开持久化守护进程")
            .with_feature_gate(FeatureGate::disabled())
            .expect("关闭能力位"),
        )
    };
    let state = open();
    let mut events = state.subscribe_events();
    let bindings = std::collections::BTreeMap::from([("a.open".to_owned(), "ctrl+o".to_owned())]);
    let initial = SoxuPreferences {
        keybindings: Some(bindings.clone()),
        ..SoxuPreferences::default()
    };
    let response = transport_rpc(
        &state,
        RpcRequest {
            request_id: "new-client".to_owned(),
            command: RpcCommand::UpdatePreferences(initial.clone()),
        },
    )
    .await;
    assert_eq!(
        response.result,
        Some(RpcResultData::PreferencesUpdated(initial.clone()))
    );
    assert_eq!(
        events.try_recv().expect("新偏好事件").payload,
        DaemonEvent::PreferencesChanged(initial)
    );

    // 直接发送旧版 JSON，不经过新结构体补齐字段。
    let raw = br#"{"request_id":"legacy-client","command":{"method":"update_preferences","params":{"themeMode":"light"}}}"#;
    let response = transport_rpc_raw(&state, raw.to_vec()).await;
    assert!(response.ok);
    let expected = SoxuPreferences {
        theme_mode: ThemeMode::Light,
        keybindings: Some(bindings),
        ..SoxuPreferences::default()
    };
    assert_eq!(
        response.result,
        Some(RpcResultData::PreferencesUpdated(expected.clone()))
    );
    assert_eq!(
        state.snapshot().expect("旧端修改后的快照").preferences,
        expected
    );
    assert_eq!(
        events.try_recv().expect("旧端更新事件").payload,
        DaemonEvent::PreferencesChanged(expected.clone())
    );
    drop(events);
    drop(state);

    let state = open();
    assert_eq!(
        state.snapshot().expect("重启后的快照").preferences,
        expected
    );
    let mut events = state.subscribe_events();
    let raw = br#"{"request_id":"clear-client","command":{"method":"update_preferences","params":{"themeMode":"light","keybindings":{}}}}"#;
    let response = transport_rpc_raw(&state, raw.to_vec()).await;
    assert!(response.ok);
    let cleared = SoxuPreferences {
        keybindings: Some(std::collections::BTreeMap::new()),
        ..expected
    };
    assert_eq!(
        response.result,
        Some(RpcResultData::PreferencesUpdated(cleared.clone()))
    );
    assert_eq!(
        state.snapshot().expect("显式清空后的快照").preferences,
        cleared
    );
    assert_eq!(
        events.try_recv().expect("显式清空事件").payload,
        DaemonEvent::PreferencesChanged(cleared.clone())
    );
    drop(events);
    drop(state);
    assert_eq!(
        open().snapshot().expect("再次重启后的快照").preferences,
        cleared
    );
}

#[tokio::test]
async fn phase2_rpcs_are_unconditionally_unsupported_through_sync_and_transport_entries() {
    for (scenario, features) in [
        ("disabled", FeatureGate::disabled()),
        (
            "declared",
            FeatureGate::from_csv("git_write,native_history_actions,workspace_symbols"),
        ),
    ] {
        let state = state(features);
        let baseline_seq = state.latest_seq().expect("读取基线事件头");
        let baseline_snapshot = state.snapshot().expect("读取基线快照");
        let mut events = state.subscribe_events();
        let expected = if scenario == "disabled" {
            ErrorCode::Unsupported
        } else {
            ErrorCode::NotFound
        };

        for (method, command) in phase2_commands() {
            let sync_id = format!("{scenario}-{method}-sync");
            let response = state.handle_rpc(RpcRequest {
                request_id: sync_id.clone(),
                command: command.clone(),
            });
            assert_actionable_rejected(
                &response,
                &sync_id,
                &format!("{sync_id} 同步入口"),
                expected,
            );

            let transport_id = format!("{scenario}-{method}-transport");
            let response = transport_rpc(
                &state,
                RpcRequest {
                    request_id: transport_id.clone(),
                    command,
                },
            )
            .await;
            assert_actionable_rejected(
                &response,
                &transport_id,
                &format!("{transport_id} HTTP 传输入口"),
                expected,
            );
        }

        assert_eq!(
            state.latest_seq().expect("读取事件头"),
            baseline_seq,
            "{scenario}: 不得追加任何事件"
        );
        assert!(
            state
                .events_page(baseline_seq, 64)
                .expect("读取新增事件")
                .is_empty(),
            "{scenario}: 不得持久化任何事件"
        );
        assert_eq!(
            state.snapshot().expect("读取操作后快照"),
            baseline_snapshot,
            "{scenario}: 不得创建会话或更改任何状态"
        );
        assert!(
            matches!(events.try_recv(), Err(TryRecvError::Empty)),
            "{scenario}: 订阅者不得收到副作用广播"
        );
    }
}

#[tokio::test]
async fn phase2_rpcs_are_unconditionally_unsupported_over_real_websocket() {
    for (scenario, features) in [
        ("disabled", FeatureGate::disabled()),
        (
            "declared",
            FeatureGate::from_csv("git_write,native_history_actions,workspace_symbols"),
        ),
    ] {
        let dir = tempfile::TempDir::new().expect("隔离数据目录");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("监听测试端口");
        let addr = listener.local_addr().expect("读取测试端口");
        let state = Arc::new(
            DaemonState::open_with_environment(
                Some(dir.path()),
                &format!("http://{addr}"),
                false,
                soxu_magpie::EnvironmentMode::StandaloneNative,
            )
            .expect("打开隔离守护进程")
            .with_feature_gate(features)
            .expect("注入能力门控"),
        );
        let baseline_seq = state.latest_seq().expect("读取基线事件头");
        let baseline_snapshot = state.snapshot().expect("读取基线快照");
        let mut events = state.subscribe_events();
        let router = build_router(Arc::clone(&state));
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.expect("启动测试服务");
        });

        // 握手和 RPC 均走真实 TCP / WebSocket，拒绝意外的增量事件帧。
        let result = timeout(Duration::from_secs(10), async {
            let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
                .await
                .expect("连接真实 WebSocket");
            let hello = ClientHello {
                client_kind: ClientKind::Desktop,
                client_version: "fixture".to_owned(),
                protocol_version: PROTOCOL_VERSION,
                after_seq: None,
                device_id: None,
            };
            ws.send(WsMessage::Text(
                serde_json::to_string(&hello).expect("编码握手").into(),
            ))
            .await
            .expect("发送握手");
            let frame = ws.next().await.expect("握手帧").expect("有效帧");
            let WsMessage::Text(frame) = frame else {
                panic!("{scenario}: 应收到握手文本帧");
            };
            let hello: ServerHello = serde_json::from_str(&frame).expect("解码握手响应");
            assert_eq!(hello.protocol_version, PROTOCOL_VERSION);
            assert_eq!(
                hello.capabilities.as_ref(),
                Some(state.feature_gate().declared())
            );
            assert_eq!(hello.snapshot_seq, Some(baseline_seq));
            assert_eq!(hello.latest_seq, baseline_seq);
            assert_eq!(hello.snapshot, baseline_snapshot);

            let expected = if scenario == "disabled" {
                ErrorCode::Unsupported
            } else {
                ErrorCode::NotFound
            };
            for (method, command) in phase2_commands() {
                let request_id = format!("{scenario}-{method}-ws");
                let request = RpcRequest {
                    request_id: request_id.clone(),
                    command,
                };
                ws.send(WsMessage::Text(
                    serde_json::to_string(&request)
                        .expect("编码线缆请求")
                        .into(),
                ))
                .await
                .expect("发送 RPC");
                let frame = ws.next().await.expect("RPC 响应帧").expect("有效帧");
                let WsMessage::Text(frame) = frame else {
                    panic!("{request_id}: 应收到 RPC 文本帧");
                };
                let response: RpcResponse = serde_json::from_str(&frame).expect("仅允许 RPC 响应");
                assert_actionable_rejected(&response, &request_id, &request_id, expected);
            }
            ws.close(None).await.expect("关闭测试连接");
        })
        .await;
        server.abort();
        let _ = server.await;
        result.expect("真实 WebSocket 握手和 RPC 须在限时内完成");

        assert_eq!(state.latest_seq().expect("读取事件头"), baseline_seq);
        assert!(
            state
                .events_page(baseline_seq, 64)
                .expect("读取新增事件")
                .is_empty()
        );
        assert_eq!(state.snapshot().expect("读取操作后快照"), baseline_snapshot);
        assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
    }
}
