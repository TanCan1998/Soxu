use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::json;
use soxu_daemon::{DaemonState, FeatureGate, build_router};
use soxu_protocol::{
    DaemonFeature, EnvironmentMode, ErrorCode, ListNativeHistoryRequest, ProbeStatus, RpcCommand,
    RpcRequest, RpcResponse, RpcResultData,
};
use std::{
    ffi::OsString,
    fs,
    net::{SocketAddr, TcpListener},
    sync::Arc,
    time::Duration,
};
use tempfile::TempDir;
use tower::ServiceExt;

const PRIVATE: &str = "private-fixture-value";
const FIRST: &str = "a0000000000000000000000000000001";
const SECOND: &str = "b0000000000000000000000000000002";
const PI: &str = "c0000000000000000000000000000003";

fn state(
    fixture: &TempDir,
    features: FeatureGate,
    gateway: Option<SocketAddr>,
) -> Arc<DaemonState> {
    let home = fixture.path().join(PRIVATE);
    let path = home.join("bin");
    let codex = home.join("codex-override");
    let magpie = home.join("magpie");
    Arc::new(
        DaemonState::open_with_environment(
            None,
            "http://127.0.0.1:0",
            false,
            soxu_magpie::EnvironmentMode::StandaloneNative,
        )
        .expect("打开隔离守护进程")
        .with_feature_gate(features)
        .expect("注入能力位")
        .with_readonly_discovery_environment(Some(magpie), move |name| match name {
            "HOME" | "USERPROFILE" => Some(home.clone().into_os_string()),
            "PATH" => Some(path.clone().into_os_string()),
            "CODEX_HOME" => Some(codex.clone().into_os_string()),
            "MAGPIE_ADDR" => gateway.map(|address| OsString::from(address.to_string())),
            _ => None,
        }),
    )
}

async fn rpc(state: &Arc<DaemonState>, command: RpcCommand) -> RpcResponse {
    let body = serde_json::to_vec(&RpcRequest {
        request_id: "fixture".into(),
        command,
    })
    .expect("编码请求");
    let response = build_router(Arc::clone(state))
        .oneshot(
            Request::post("/api/rpc")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .expect("构造请求"),
        )
        .await
        .expect("路由返回响应");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("读取响应");
    let serialized = std::str::from_utf8(&bytes).expect("UTF-8 响应");
    assert!(
        !serialized.contains(PRIVATE),
        "不得回显夹具目录或私密配置值"
    );
    serde_json::from_slice(&bytes).expect("解码响应")
}

#[tokio::test]
async fn missing_features_reject_before_reading_any_sources() {
    let state = DaemonState::open_with_environment(
        None,
        "http://127.0.0.1:0",
        false,
        soxu_magpie::EnvironmentMode::StandaloneNative,
    )
    .expect("打开隔离守护进程")
    .with_feature_gate(FeatureGate::from_csv(PRIVATE))
    .expect("仅声明未知能力位")
    .with_readonly_discovery_environment(None, |_| panic!("能力缺失时不得检查环境"));
    let state = Arc::new(state);
    for command in [
        RpcCommand::GetEnvironmentDiagnostics,
        RpcCommand::ListNativeHistory(ListNativeHistoryRequest::default()),
    ] {
        let response = rpc(&state, command).await;
        assert!(!response.ok);
        assert!(response.result.is_none());
        assert_eq!(
            response.error.expect("能力关闭错误").code,
            ErrorCode::Unsupported
        );
    }
    assert_eq!(state.latest_seq().expect("读取事件头"), 0);
}

#[tokio::test]
async fn magpie_discovery_projects_only_redacted_fields() {
    let fixture = TempDir::new().expect("创建夹具目录");
    let home = fixture.path().join(PRIVATE);
    let magpie = home.join("magpie");
    let bin = home.join("bin");
    fs::create_dir_all(&magpie).expect("创建 Magpie 配置目录");
    fs::create_dir_all(&bin).expect("创建 PATH 目录");
    fs::create_dir_all(home.join("codex-override")).expect("创建 CLI 配置目录");
    let binary = bin.join(if cfg!(windows) { "codex.exe" } else { "codex" });
    fs::write(&binary, PRIVATE).expect("创建不可执行的版本探测夹具内容");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).expect("赋予文件执行位");
    }
    let gateway = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).expect("监听本机夹具地址");
    let address = gateway.local_addr().expect("读取监听地址");
    let marker = json!({"pid": 1, "addr": address.to_string(), "serves": PRIVATE, "key": PRIVATE})
        .to_string();
    fs::write(magpie.join("gateway.json"), &marker).expect("写入网关夹具");
    fs::write(
        magpie.join("library.json"),
        json!({
            "mcpHub": true, "mcp": [{"name": PRIVATE}, {"local": true}],
            "skillRouter": true, "skills": [{}, {"direct": true}],
        })
        .to_string(),
    )
    .expect("写入路由夹具");
    let state = state(
        &fixture,
        FeatureGate::from_features([DaemonFeature::EnvironmentDiagnostics]),
        Some(address),
    );
    let response = rpc(&state, RpcCommand::GetEnvironmentDiagnostics).await;
    let RpcResultData::EnvironmentDiagnostics(result) = response.result.expect("诊断结果")
    else {
        panic!("结果类型错误")
    };
    assert_eq!(result.mode, EnvironmentMode::MagpieManaged);
    assert!(result.gateway_checked && result.gateway_reachable);
    assert!(result.gateway_latency_ms.is_some());
    assert_eq!((result.mcp.shared, result.mcp.direct), (1, 1));
    assert_eq!((result.skills.routed, result.skills.direct), (1, 1));
    assert_eq!(result.native_clis.len(), 7);
    let codex = result
        .native_clis
        .iter()
        .find(|agent| agent.agent_id == "codex")
        .expect("Codex 诊断");
    assert!(codex.installed && codex.supports_thinking);
    assert_eq!(codex.config_status, ProbeStatus::Available);
    assert!(codex.version.is_none());
    assert!(
        result
            .native_clis
            .iter()
            .any(|agent| agent.agent_id == "pi" && agent.supports_live_steer)
    );
    assert!(
        result.environment.path && result.environment.magpie_addr && result.environment.codex_home
    );
    assert_eq!(
        fs::read_to_string(magpie.join("gateway.json")).expect("核对原始网关夹具"),
        marker
    );
    assert_eq!(state.latest_seq().expect("读取事件头"), 0);
}

#[tokio::test]
async fn standalone_discovery_returns_promptly_when_gateway_is_unreachable() {
    let fixture = TempDir::new().expect("创建夹具目录");
    let closed = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).expect("分配本机端口");
    let address = closed.local_addr().expect("读取本机地址");
    drop(closed);
    let state = state(
        &fixture,
        FeatureGate::from_features([DaemonFeature::EnvironmentDiagnostics]),
        Some(address),
    );
    let response = tokio::time::timeout(
        Duration::from_secs(3),
        rpc(&state, RpcCommand::GetEnvironmentDiagnostics),
    )
    .await
    .expect("网关失败仍须及时返回");
    let RpcResultData::EnvironmentDiagnostics(result) = response.result.expect("诊断结果")
    else {
        panic!("结果类型错误")
    };
    assert_eq!(result.mode, EnvironmentMode::StandaloneNative);
    assert!(result.gateway_checked);
    assert!(!result.gateway_reachable);
    assert!(result.gateway_latency_ms.is_none());
    assert!(result.native_clis.iter().all(|agent| !agent.installed));
}

#[tokio::test]
async fn native_history_filters_before_truncation_without_importing_or_echoing_paths() {
    let fixture = TempDir::new().expect("创建夹具目录");
    let home = fixture.path().join(PRIVATE);
    let codex = home.join("codex-override/sessions");
    let pi = home.join(".pi/agent/sessions");
    fs::create_dir_all(&codex).expect("创建 Codex 会话目录");
    fs::create_dir_all(&pi).expect("创建 Pi 会话目录");
    for id in [FIRST, SECOND] {
        fs::write(
            codex.join(format!("rollout-{id}.jsonl")),
            json!({
                "type": "session_meta", "payload": {"id": id, "cwd": home, "title": PRIVATE},
            })
            .to_string(),
        )
        .expect("写入 Codex 会话");
    }
    let pi_file = pi.join(format!("{PI}.jsonl"));
    let pi_bytes = json!({"type": "session", "id": PI, "cwd": home, "title": PRIVATE}).to_string();
    fs::write(&pi_file, &pi_bytes).expect("写入 Pi 会话");
    let state = state(
        &fixture,
        FeatureGate::from_features([DaemonFeature::NativeHistoryListing]),
        None,
    );

    let page = rpc(
        &state,
        RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
            limit: Some(1),
            ..ListNativeHistoryRequest::default()
        }),
    )
    .await;
    let RpcResultData::NativeHistoryListed(page) = page.result.expect("历史列表") else {
        panic!("结果类型错误")
    };
    assert!(page.limited);
    assert_eq!(page.entries.len(), 1);

    let filtered = rpc(
        &state,
        RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
            agent_id: Some("codex".into()),
            limit: Some(1),
            query: Some(SECOND.to_ascii_uppercase()),
        }),
    )
    .await;
    let RpcResultData::NativeHistoryListed(filtered) = filtered.result.expect("过滤后的历史列表")
    else {
        panic!("结果类型错误")
    };
    assert!(!filtered.limited);
    let [entry] = filtered.entries.as_slice() else {
        panic!("应只有一个过滤结果")
    };
    assert_eq!(entry.entry_id, SECOND);
    assert_eq!(entry.agent_id, "codex");
    assert_eq!(entry.project_label.as_deref(), Some("本地工作区"));
    assert!(entry.updated_at.is_some() && entry.read_only);
    assert!(state.snapshot().expect("读取状态快照").sessions.is_empty());
    assert_eq!(state.latest_seq().expect("读取事件头"), 0);
    assert_eq!(fs::read_to_string(pi_file).expect("核对原始会话"), pi_bytes);
}
