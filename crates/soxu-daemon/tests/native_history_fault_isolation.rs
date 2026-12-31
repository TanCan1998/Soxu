//! 原生历史全量列举的单代理故障隔离回归。
//!
//! 单个代理的历史根不可用（符号链接/junction/普通文件占位、相对配置路径等）时：
//! - 未指定 `agent_id` 的全量列举继续返回其他健康代理的历史，并计入 `skipped`；
//! - 显式指定该故障代理时仍返回明确的可操作错误，不放宽任何安全边界。

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::json;
use soxu_daemon::{DaemonState, FeatureGate, build_router};
use soxu_protocol::{
    DaemonFeature, ErrorCode, ListNativeHistoryRequest, RpcCommand, RpcRequest, RpcResponse,
    RpcResultData,
};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::TempDir;
use tower::ServiceExt;

const PRIVATE: &str = "private-fault-fixture";
const CODEX_ID: &str = "a0000000000000000000000000000001";

fn state(home: &Path, overrides: Vec<(&'static str, OsString)>) -> Arc<DaemonState> {
    let home = home.to_path_buf();
    Arc::new(
        DaemonState::open_with_environment(
            None,
            "http://127.0.0.1:0",
            false,
            soxu_magpie::EnvironmentMode::StandaloneNative,
        )
        .expect("打开隔离守护进程")
        .with_feature_gate(FeatureGate::from_features([
            DaemonFeature::NativeHistoryListing,
        ]))
        .expect("注入能力位")
        .with_readonly_discovery_environment(None, move |name| {
            if matches!(name, "HOME" | "USERPROFILE") {
                return Some(home.clone().into_os_string());
            }
            overrides
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.clone())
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
                .header("host", "127.0.0.1:0")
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

fn write_codex_history(home: &Path, id: &str) -> PathBuf {
    let directory = home.join(".codex").join("sessions");
    fs::create_dir_all(&directory).expect("创建 Codex 历史目录");
    let file = directory.join(format!("rollout-{id}.jsonl"));
    fs::write(
        &file,
        format!(
            "{}\n{}\n",
            json!({
                "type": "session_meta",
                "payload": {
                    "id": id,
                    "cwd": home.join("repo-demo"),
                    "timestamp": "2026-12-30T08:00:00Z",
                },
            }),
            json!({
                "type": "event_msg",
                "payload": {"type": "user_message", "message": "修复构建"},
            }),
        ),
    )
    .expect("写入 Codex 历史");
    file
}

async fn list(state: &Arc<DaemonState>, agent_id: Option<&str>) -> RpcResponse {
    rpc(
        state,
        RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
            agent_id: agent_id.map(str::to_owned),
            ..ListNativeHistoryRequest::default()
        }),
    )
    .await
}

fn assert_codex_listed(response: RpcResponse) {
    assert!(response.ok, "全量列举应成功：{:?}", response.error);
    let RpcResultData::NativeHistoryListed(listed) = response.result.expect("全量列举结果")
    else {
        panic!("结果类型错误")
    };
    assert!(listed.skipped >= 1, "故障代理必须计入 skipped");
    assert!(
        listed
            .entries
            .iter()
            .all(|entry| entry.agent_id != "claude"),
        "故障代理不得返回伪造条目"
    );
    let entry = listed
        .entries
        .iter()
        .find(|entry| entry.agent_id == "codex")
        .expect("健康代理历史必须保留");
    assert_eq!(entry.title, "修复构建");
    assert_eq!(entry.project_label.as_deref(), Some("repo-demo"));
}

#[tokio::test]
async fn all_agents_scan_isolates_unreadable_history_root() {
    let fixture = TempDir::new().expect("隔离目录");
    let home = fixture.path().join(PRIVATE);
    write_codex_history(&home, CODEX_ID);
    // 普通文件与符号链接/junction 共享 discover_history 根的 metadata 拒绝分支：
    // 根目录不是普通目录即返回 InvalidInput，而不是放宽扫描边界。
    let claude_root = home.join(".claude").join("projects");
    fs::create_dir_all(claude_root.parent().expect("Claude 配置目录")).expect("创建配置目录");
    fs::write(&claude_root, b"not a directory").expect("写入故障历史根占位");

    let state = state(&home, Vec::new());
    assert_codex_listed(list(&state, None).await);

    let failed = list(&state, Some("claude")).await;
    assert!(!failed.ok, "显式指定故障代理必须返回错误");
    assert!(failed.result.is_none());
    assert_eq!(
        failed.error.expect("可操作错误").code,
        ErrorCode::InternalError
    );

    let healthy = list(&state, Some("codex")).await;
    assert!(healthy.ok, "显式指定健康代理仍应成功");
    let RpcResultData::NativeHistoryListed(listed) = healthy.result.expect("健康代理结果")
    else {
        panic!("结果类型错误")
    };
    assert_eq!(listed.entries.len(), 1);
    assert_eq!(listed.entries[0].agent_id, "codex");
}

#[tokio::test]
async fn all_agents_scan_isolates_invalid_history_root_configuration() {
    let fixture = TempDir::new().expect("隔离目录");
    let home = fixture.path().join(PRIVATE);
    write_codex_history(&home, CODEX_ID);

    let state = state(
        &home,
        vec![(
            "CLAUDE_CONFIG_DIR",
            OsString::from("relative-claude-config-dir"),
        )],
    );
    assert_codex_listed(list(&state, None).await);

    let failed = list(&state, Some("claude")).await;
    assert!(!failed.ok, "显式指定非法配置代理必须返回错误");
    assert!(failed.result.is_none());
    assert_eq!(
        failed.error.expect("可操作错误").code,
        ErrorCode::ValidationFailed
    );
}
