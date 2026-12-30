use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use soxu_daemon::{DaemonState, FeatureGate, build_router};
use soxu_protocol::{
    DaemonEvent, ErrorCode, NativeHistoryActionRequest, NativeHistoryEntryId, RpcCommand,
    RpcRequest, RpcResponse, RpcResultData, SoxuPreferences, ThemeMode, WorkspaceSymbolsRequest,
};
use std::sync::Arc;
use tokio::sync::broadcast::error::TryRecvError;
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

fn assert_actionable_unsupported(response: &RpcResponse, request_id: &str, label: &str) {
    assert_eq!(response.request_id, request_id, "{label}");
    assert!(!response.ok, "{label} 必须拒绝");
    assert!(response.result.is_none(), "{label} 不得返回结果");
    let error = response.error.as_ref().expect("必须返回三要素错误");
    assert_eq!(error.code, ErrorCode::Unsupported, "{label}");
    assert!(
        error.summary_zh.contains("尚未接入"),
        "{label}: {}",
        error.summary_zh
    );
    assert!(!error.impact_scope_zh.is_empty(), "{label} 缺少影响范围");
    assert!(!error.remediation_zh.is_empty(), "{label} 缺少建议处理");
    assert!(
        error.diagnostic_detail.is_none(),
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

        for (method, command) in phase2_commands() {
            let sync_id = format!("{scenario}-{method}-sync");
            let response = state.handle_rpc(RpcRequest {
                request_id: sync_id.clone(),
                command: command.clone(),
            });
            assert_actionable_unsupported(&response, &sync_id, &format!("{sync_id} 同步入口"));

            let transport_id = format!("{scenario}-{method}-transport");
            let response = transport_rpc(
                &state,
                RpcRequest {
                    request_id: transport_id.clone(),
                    command,
                },
            )
            .await;
            assert_actionable_unsupported(
                &response,
                &transport_id,
                &format!("{transport_id} HTTP 传输入口"),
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
