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

/// 与守护进程同源的确定性句柄派生（用于按原生 ID 定位测试条目）。
fn expected_history_handle(agent: &str, selector: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"soxu-native-history-v1\0");
    hasher.update(agent.as_bytes());
    hasher.update(b"\0");
    hasher.update(selector.as_bytes());
    let digest = hasher.finalize();
    let mut id = String::from("nh_");
    for byte in digest.iter().take(16) {
        id.push_str(&format!("{byte:02x}"));
    }
    id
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
async fn gateway_models_sync_on_startup_and_refresh_then_restore_defaults() {
    use std::io::{BufRead, BufReader, Write};
    let fixture = TempDir::new().expect("隔离目录");
    let magpie = fixture.path().join(PRIVATE).join("magpie");
    fs::create_dir_all(&magpie).expect("创建目录");
    let gateway = TcpListener::bind("127.0.0.1:0").expect("回环网关");
    let address = gateway.local_addr().expect("监听地址");
    fs::write(
        magpie.join("gateway.json"),
        json!({"addr":address.to_string(),"pid":1,"serves":"fixture"}).to_string(),
    )
    .expect("网关标记");
    let daemon = state(
        &fixture,
        FeatureGate::from_features([DaemonFeature::EnvironmentDiagnostics]),
        Some(address),
    );
    gateway.set_nonblocking(true).expect("有界接收");
    let worker = std::thread::spawn(move || {
        for id in ["group/first", "vendor/second"] {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut socket = loop {
                match gateway.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(error) => panic!("网关未收到模型探测：{error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("读超时");
            let mut reader = BufReader::new(&socket);
            let mut line = String::new();
            reader.read_line(&mut line).expect("请求行");
            assert_eq!(line, "GET /v1/models HTTP/1.1\r\n");
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).expect("请求头"), 0);
                if line == "\r\n" {
                    break;
                }
                assert!(!line.to_lowercase().starts_with("authorization:"));
            }
            let body = json!({"data":[{"id":id,"reasoning":true,"reasoning_levels":["high","max"],"context_window":9000}]}).to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .expect("返回模型");
        }
    });
    daemon.refresh_model_catalog();
    let snapshot = daemon.snapshot().expect("启动目录");
    assert!(
        snapshot
            .models
            .iter()
            .any(|model| model.model_id == "group/first")
    );
    for agent in &snapshot.agents {
        match agent.agent_id.as_str() {
            "agy" => assert_eq!(agent.supported_models, ["gemini-4-carbon"]),
            "codex" | "claude" | "pi" => assert_eq!(agent.supported_models, ["group/first"]),
            _ => assert!(agent.supported_models.is_empty()),
        }
    }
    let mut live = daemon.subscribe_events();
    assert!(rpc(&daemon, RpcCommand::GetEnvironmentDiagnostics).await.ok);
    let changed = live.try_recv().expect("已连接客户端收到目录更新");
    assert!(
        matches!(changed.payload, soxu_protocol::DaemonEvent::SnapshotSynced(snapshot) if snapshot.models.iter().any(|model| model.model_id == "vendor/second"))
    );
    worker.join().expect("回收网关线程");
    let snapshot = daemon.snapshot().expect("刷新目录");
    assert!(
        snapshot
            .models
            .iter()
            .any(|model| model.model_id == "vendor/second")
    );
    assert!(
        !snapshot
            .models
            .iter()
            .any(|model| model.model_id == "group/first")
    );
    assert!(rpc(&daemon, RpcCommand::GetEnvironmentDiagnostics).await.ok);
    assert_eq!(
        daemon.snapshot().expect("降级目录").models,
        soxu_core::default_model_catalog()
    );
    assert!(
        matches!(live.try_recv().expect("回退通知").payload, soxu_protocol::DaemonEvent::SnapshotSynced(snapshot) if snapshot.models == soxu_core::default_model_catalog())
    );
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

    let second_handle = expected_history_handle("codex", SECOND);
    assert!(
        soxu_protocol::NativeHistoryEntryId::try_from(second_handle.clone()).is_ok(),
        "列表标识必须是合法动作句柄格式"
    );
    let filtered = rpc(
        &state,
        RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
            agent_id: Some("codex".into()),
            limit: Some(1),
            query: Some(second_handle.to_ascii_uppercase()),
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
    assert_eq!(entry.entry_id, second_handle);
    assert_eq!(entry.agent_id, "codex");
    assert_eq!(entry.project_label.as_deref(), Some("本地工作区"));
    assert!(entry.updated_at.is_some() && entry.read_only);
    assert!(state.snapshot().expect("读取状态快照").sessions.is_empty());
    assert_eq!(state.latest_seq().expect("读取事件头"), 0);
    assert_eq!(fs::read_to_string(pi_file).expect("核对原始会话"), pi_bytes);
}

#[tokio::test]
async fn native_history_projects_repository_names_and_safe_first_messages() {
    let fixture = TempDir::new().expect("隔离目录");
    let home = fixture.path().join(PRIVATE);
    let root = home.join("codex-override/sessions");
    fs::create_dir_all(&root).expect("历史夹具");
    for (id, directory, text) in [
        (FIRST, home.join("repo-demo"), "修复构建测试".repeat(20)),
        (
            SECOND,
            home.clone(),
            format!("检查 {} 和 192.168.1.8", home.display()),
        ),
    ] {
        fs::write(
            root.join(format!("rollout-{id}.jsonl")),
            format!(
                "{}\n{}\n",
                json!({"type":"session_meta","payload":{"id":id,"cwd":directory}}),
                json!({"type":"event_msg","payload":{"type":"user_message","message":text}})
            ),
        )
        .expect("写入历史夹具");
    }
    let daemon = state(
        &fixture,
        FeatureGate::from_features([DaemonFeature::NativeHistoryListing]),
        None,
    );
    let Some(RpcResultData::NativeHistoryListed(list)) = rpc(
        &daemon,
        RpcCommand::ListNativeHistory(ListNativeHistoryRequest::default()),
    )
    .await
    .result
    else {
        panic!("历史列表")
    };
    let first_handle = expected_history_handle("codex", FIRST);
    let second_handle = expected_history_handle("codex", SECOND);
    let normal = list
        .entries
        .iter()
        .find(|entry| entry.entry_id == first_handle)
        .expect("正常项目");
    assert_eq!(normal.project_label.as_deref(), Some("repo-demo"));
    assert_eq!(
        normal.title,
        "修复构建测试"
            .repeat(20)
            .chars()
            .take(80)
            .collect::<String>()
    );
    let private = list
        .entries
        .iter()
        .find(|entry| entry.entry_id == second_handle)
        .expect("私密项目");
    assert_eq!(private.project_label.as_deref(), Some("本地工作区"));
    assert_eq!(private.title, "Codex 会话");
}

#[tokio::test]
async fn native_history_rejects_sensitive_segments_and_project_names_across_drivers() {
    let fixture = TempDir::new().expect("隔离目录");
    let home = fixture.path().join(PRIVATE);
    let daemon = state(
        &fixture,
        FeatureGate::from_features([DaemonFeature::NativeHistoryListing]),
        None,
    );
    let long_prefix = "检查构建结果".repeat(20);
    let oversized = "甲".repeat(1500);
    // 每份日志都另有一条安全消息，用于断言首条消息拒绝后不会跳到下一条。
    let cases = [
        (
            "PEM",
            long_prefix.as_str(),
            " -----BEGIN RSA PRIVATE KEY-----",
            "private-key",
        ),
        (
            "组合标识",
            "打开记录",
            " K7m2-J9v4-R6p8-T3q5",
            "K7m2-J9v4-R6p8",
        ),
        ("短组空白", "打开记录", " K7m2 J9v4 R6p8 T3q5", "repo.trace"),
        (
            "无冒号授权",
            "读取 Autho",
            "rization fixture",
            "profile-fixture@example.invalid",
        ),
        (
            "代理授权",
            "读取结果",
            " Proxy-Authorization: fixture",
            "proxy-authorization",
        ),
        ("IPv6", "连接状态", " [2001:db8::42]", "192.0.2.42"),
        (
            "URL userinfo",
            "连接状态",
            " https://fixture:example@example.invalid/",
            "repo.fixture",
        ),
        (
            "路径和键值",
            "构建记录",
            " config=../internal",
            "local.fixture",
        ),
        ("超限", "检查版本", oversized.as_str(), "repo-demo"),
        ("未知非文本块", "运行构建", " 并检查结果", "repo-demo"),
        ("缺失类型块", "运行构建", " 并检查结果", "repo-demo"),
        ("可读", "运行构建", " 并检查结果", "repo-demo"),
    ];
    for (agent, short_title) in [
        ("codex", "Codex"),
        ("pi", "Pi"),
        ("claude", "Claude Code"),
        ("qwen", "Qwen Code"),
        ("copilot", "Copilot"),
    ] {
        for (index, (case, first, tail, project)) in cases.iter().enumerate() {
            let id = format!("{index:032x}");
            let cwd = home.join(project);
            let unknown_block = match *case {
                "未知非文本块" => Some(json!({"type":"custom_widget","value":"fixture"})),
                "缺失类型块" => Some(json!({"source":{"data":"fixture"}})),
                _ => None,
            };
            let mut segments = vec![
                json!({"type":"text", "text":" "}),
                json!({"type":"text", "text":first}),
                json!({"type":"image"}),
            ];
            if let Some(block) = unknown_block {
                segments.push(block);
            }
            segments.push(json!({"type":"text", "text":tail}));
            let segments = json!(segments);
            let user = |content| match agent {
                "codex" => {
                    json!({"type":"event_msg","payload":{"type":"user_message","message":content}})
                }
                "pi" => json!({"type":"message","message":{"role":"user","content":content}}),
                "copilot" => json!({"type":"user.message","data":{"content":content}}),
                _ => {
                    json!({"type":"user","sessionId":id,"cwd":cwd,"uuid":"fixture","message":{"content":content}})
                }
            };
            let (relative, meta) = match agent {
                "codex" => (
                    format!("codex-override/sessions/rollout-{id}.jsonl"),
                    json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}}),
                ),
                "pi" => (
                    format!(".pi/agent/sessions/{id}.jsonl"),
                    json!({"type":"session","id":id,"cwd":cwd}),
                ),
                "copilot" => (
                    format!(".copilot/session-state/{id}/events.jsonl"),
                    json!({"type":"session.start","data":{"sessionId":id,"context":{"cwd":cwd}}}),
                ),
                "claude" => (
                    format!(".claude/projects/fixture/{id}.jsonl"),
                    json!({"type":"assistant","sessionId":id,"cwd":cwd}),
                ),
                _ => (
                    format!(".qwen/tmp/fixture/chats/{id}.jsonl"),
                    json!({"type":"assistant","sessionId":id,"cwd":cwd,"uuid":"fixture"}),
                ),
            };
            let log = home.join(relative);
            fs::create_dir_all(log.parent().expect("日志父目录")).expect("创建日志目录");
            fs::write(
                log,
                format!(
                    "{meta}\n{}\n{}\n",
                    user(segments),
                    user(json!("下一条安全消息"))
                ),
            )
            .expect("写入多段会话夹具");
        }
        let Some(RpcResultData::NativeHistoryListed(list)) = rpc(
            &daemon,
            RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
                agent_id: Some(agent.to_owned()),
                limit: Some(20),
                query: None,
            }),
        )
        .await
        .result
        else {
            panic!("获取 {agent} 历史列表");
        };
        assert_eq!(list.entries.len(), cases.len(), "{agent}");
        for (index, (case, _, _, project)) in cases.iter().enumerate() {
            let id = format!("{index:032x}");
            let selector = if agent == "pi" {
                home.join(".pi/agent")
                    .join("sessions")
                    .join(format!("{id}.jsonl"))
                    .to_str()
                    .expect("UTF-8 夹具路径")
                    .to_owned()
            } else {
                id.clone()
            };
            let handle = expected_history_handle(agent, &selector);
            let entry = list
                .entries
                .iter()
                .find(|entry| entry.entry_id == handle)
                .expect("匹配夹具");
            let expected_title = if *case == "可读" {
                "运行构建 并检查结果".to_owned()
            } else {
                format!("{short_title} 会话")
            };
            let expected_project = if *project == "repo-demo" {
                "repo-demo"
            } else {
                "本地工作区"
            };
            assert_eq!(entry.title, expected_title, "{agent} {case}");
            assert_eq!(
                entry.project_label.as_deref(),
                Some(expected_project),
                "{agent} {case}"
            );
        }
    }
}

#[tokio::test]
async fn gateway_marker_normalizes_wildcard_and_uses_ipv4_fallback() {
    let fixture = TempDir::new().expect("隔离网关目录");
    let magpie = fixture.path().join(PRIVATE).join("magpie");
    fs::create_dir_all(&magpie).expect("创建 Magpie 夹具");
    let listener = TcpListener::bind("127.0.0.1:0").expect("仅监听 IPv4 回环");
    let port = listener.local_addr().expect("端口").port();
    let gate = FeatureGate::from_features([DaemonFeature::EnvironmentDiagnostics]);
    for address in [
        format!("[::]:{port}"),
        format!("0.0.0.0:{port}"),
        format!("http://localhost:{port}"),
    ] {
        fs::write(
            magpie.join("gateway.json"),
            json!({"addr":address,"pid":1,"serves":"serve"}).to_string(),
        )
        .expect("网关标记");
        let daemon = state(&fixture, gate.clone(), None);
        let response = rpc(&daemon, RpcCommand::GetEnvironmentDiagnostics).await;
        let Some(RpcResultData::EnvironmentDiagnostics(result)) = response.result else {
            panic!("诊断结果")
        };
        assert!(
            result.gateway_checked
                && result.gateway_reachable
                && result.gateway_latency_ms.is_some()
        );
    }
    fs::write(
        magpie.join("gateway.json"),
        json!({"addr":format!("192.168.0.5:{port}"),"pid":1,"serves":"serve"}).to_string(),
    )
    .expect("外部标记");
    let daemon = state(&fixture, gate.clone(), None);
    let response = rpc(&daemon, RpcCommand::GetEnvironmentDiagnostics).await;
    let Some(RpcResultData::EnvironmentDiagnostics(result)) = response.result else {
        panic!("诊断结果")
    };
    assert!(!result.gateway_checked && !result.gateway_reachable);
    // 显式有效回环地址压过标记。
    let daemon = state(
        &fixture,
        gate,
        Some(listener.local_addr().expect("回环地址")),
    );
    let response = rpc(&daemon, RpcCommand::GetEnvironmentDiagnostics).await;
    let Some(RpcResultData::EnvironmentDiagnostics(result)) = response.result else {
        panic!("诊断结果")
    };
    assert!(result.gateway_reachable);
}

#[tokio::test]
async fn gateway_prefers_valid_env_address_and_falls_back_when_it_is_invalid() {
    let fixture = TempDir::new().expect("隔离网关目录");
    let magpie = fixture.path().join(PRIVATE).join("magpie");
    fs::create_dir_all(&magpie).expect("创建 Magpie 夹具");
    let marker = TcpListener::bind("127.0.0.1:0").expect("标记回环监听器");
    let explicit = TcpListener::bind("127.0.0.1:0").expect("显式回环监听器");
    for listener in [&marker, &explicit] {
        listener.set_nonblocking(true).expect("非阻塞验收连接");
    }
    fs::write(
        magpie.join("gateway.json"),
        json!({"addr":marker.local_addr().expect("标记地址").to_string(),"pid":1,"serves":"serve"})
            .to_string(),
    )
    .expect("有效网关标记");
    let gate = FeatureGate::from_features([DaemonFeature::EnvironmentDiagnostics]);
    for (address, selected, unused) in [
        (explicit.local_addr().expect("显式地址"), &explicit, &marker),
        (SocketAddr::from(([127, 0, 0, 1], 0)), &marker, &explicit),
    ] {
        let daemon = state(&fixture, gate.clone(), Some(address));
        let response = rpc(&daemon, RpcCommand::GetEnvironmentDiagnostics).await;
        let Some(RpcResultData::EnvironmentDiagnostics(result)) = response.result else {
            panic!("诊断结果")
        };
        assert!(result.environment.magpie_addr);
        assert!(result.gateway_checked && result.gateway_reachable);
        assert!(result.gateway_latency_ms.is_some());
        selected.accept().expect("探活须连接预期的回环监听器");
        assert_eq!(
            unused
                .accept()
                .expect_err("另一地址不得收到探活连接")
                .kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}

#[test]
fn configured_catalog_synchronizes_codex_version_and_installation() {
    use soxu_drivers::{DriverError, NativeCliKind, NativeDriver};
    let temp = TempDir::new().expect("隔离数据目录");
    let driver =
        NativeDriver::with_program(NativeCliKind::Codex, temp.path().join("codex.exe"), [])
            .expect("可信入口夹具")
            .with_version(Some("0.172.0".to_owned()));
    let daemon = DaemonState::open_with_environment(
        None,
        "http://127.0.0.1:0",
        false,
        soxu_magpie::EnvironmentMode::StandaloneNative,
    )
    .expect("夹具状态")
    .with_native_driver_set(
        temp.path().join("quick"),
        [
            (NativeCliKind::Codex, Ok(driver)),
            (NativeCliKind::Pi, Err(DriverError::BinaryNotFound)),
        ],
    )
    .expect("注册驱动");
    let snapshot = daemon.snapshot().expect("能力目录");
    let codex = snapshot
        .agents
        .iter()
        .find(|entry| entry.agent_id == "codex")
        .expect("Codex");
    assert!(codex.installed);
    assert_eq!(codex.version.as_deref(), Some("0.172.0"));
    assert_eq!(
        codex
            .permissions
            .iter()
            .filter(|p| p.id == soxu_protocol::PermissionLevel::ReadOnly)
            .count(),
        1
    );
    assert!(
        !snapshot
            .agents
            .iter()
            .find(|entry| entry.agent_id == "pi")
            .expect("Pi")
            .installed
    );
}

fn fixture_node() -> std::path::PathBuf {
    std::env::var_os("SOXU_TEST_NODE")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            soxu_drivers::resolve_executable_in_path("node", std::env::var_os("PATH").as_deref())
                .ok()
                .map(|resolved| resolved.program().to_path_buf())
        })
        .expect("夹具所需 Node")
}

#[tokio::test]
async fn diagnostics_and_snapshot_project_all_seven_native_drivers() {
    use soxu_daemon::native_discovery::{discover_driver, probe_version};
    use soxu_drivers::NativeCliKind;
    use soxu_protocol::PermissionLevel;

    let fixture = TempDir::new().expect("隔离目录");
    let root = fixture.path().canonicalize().expect("规范化夹具目录");
    let home = root.join(PRIVATE);
    let bin = home.join("bin");
    fs::create_dir_all(&bin).expect("隔离 PATH");
    let node = fixture_node();
    let cases = [
        (
            NativeCliKind::ClaudeCode,
            "claude",
            "CLAUDE",
            Some(".claude"),
            "2.1.1",
        ),
        (
            NativeCliKind::Codex,
            "codex",
            "CODEX",
            Some(".codex"),
            "0.172.0",
        ),
        (NativeCliKind::Pi, "pi", "PI", Some(".pi/agent"), "1.2.3"),
        (
            NativeCliKind::OpenCode,
            "opencode",
            "OPENCODE",
            Some(".config/opencode"),
            "1.20.0",
        ),
        (
            NativeCliKind::Antigravity,
            "agy",
            "AGY",
            Some(".gemini/antigravity"),
            "",
        ),
        (
            NativeCliKind::Copilot,
            "copilot",
            "COPILOT",
            Some(".copilot"),
            "3.2.1",
        ),
        (NativeCliKind::QwenCode, "qwen", "QWEN", None, "4.5.6"),
    ];
    let mut env = std::collections::HashMap::from([
        ("HOME".to_owned(), home.clone().into_os_string()),
        ("USERPROFILE".to_owned(), home.clone().into_os_string()),
        ("PATH".to_owned(), bin.into_os_string()),
    ]);
    for (kind, id, var, config, version) in cases {
        if let Some(config) = config {
            fs::create_dir_all(home.join(config)).expect("配置目录夹具");
        }
        if kind == NativeCliKind::Antigravity {
            env.insert("SOXU_AGY_EXE".into(), node.clone().into_os_string());
            continue;
        }
        let entry = home.join(format!("{id}.cjs"));
        fs::write(
            &entry,
            format!(
                "if (process.argv[2] !== '--version') process.exit(1); console.log('{version}');"
            ),
        )
        .expect("写入版本夹具");
        env.insert(format!("SOXU_{var}_NODE"), node.clone().into_os_string());
        env.insert(format!("SOXU_{var}_ENTRY"), entry.into_os_string());
    }
    let get_env = |name: &str| env.get(name).cloned();
    let agy = discover_driver(NativeCliKind::Antigravity, get_env).expect("发现原生入口");
    let (agy, guard) = soxu_daemon::antigravity::configure_driver(&root.join("agy"), agy, &node)
        .expect("装配 Antigravity 私有资产");
    let agy_version = probe_version(&agy, env.get("PATH").map(OsString::as_os_str))
        .expect("可信 Node 原生版本夹具");
    let driver_set: Vec<_> = cases
        .into_iter()
        .filter(|(kind, ..)| *kind != NativeCliKind::Antigravity)
        .map(|(kind, _, _, _, version)| {
            let driver = discover_driver(kind, get_env)
                .expect("发现入口")
                .with_version(Some(version.to_owned()));
            (kind, Ok(driver))
        })
        .chain([(
            NativeCliKind::Antigravity,
            Ok(agy.with_version(Some(agy_version.clone()))),
        )])
        .collect();
    let daemon = DaemonState::open_with_environment(
        None,
        "http://127.0.0.1:0",
        false,
        soxu_magpie::EnvironmentMode::StandaloneNative,
    )
    .expect("隔离 Daemon")
    .with_feature_gate(FeatureGate::from_features([
        DaemonFeature::EnvironmentDiagnostics,
    ]))
    .expect("开启诊断")
    .with_native_driver_set(root.join("quick"), driver_set)
    .expect("注册七种驱动")
    .with_readonly_discovery_environment(Some(home.join("magpie")), move |name| {
        env.get(name).cloned()
    });
    assert!(
        !daemon
            .snapshot()
            .expect("绑定资产前的目录")
            .agents
            .iter()
            .find(|agent| agent.agent_id == "agy")
            .expect("Antigravity")
            .installed
    );
    let daemon = Arc::new(
        daemon
            .with_native_asset_guard(NativeCliKind::Antigravity, guard)
            .expect("绑定 Antigravity 私有资产"),
    );
    let response = rpc(&daemon, RpcCommand::GetEnvironmentDiagnostics).await;
    let Some(RpcResultData::EnvironmentDiagnostics(result)) = response.result else {
        panic!("诊断结果")
    };
    let snapshot = daemon.snapshot().expect("读取能力目录");
    assert_eq!(result.native_clis.len(), cases.len());
    for (kind, id, _, config, version) in cases {
        let version = if kind == NativeCliKind::Antigravity {
            agy_version.as_str()
        } else {
            version
        };
        let diagnostic = result
            .native_clis
            .iter()
            .find(|agent| agent.agent_id == id)
            .expect("诊断包含此 CLI");
        assert!(diagnostic.installed, "{id}");
        assert_eq!(diagnostic.executable_status, ProbeStatus::Available, "{id}");
        let config_status = if config.is_some() {
            ProbeStatus::Available
        } else {
            ProbeStatus::Missing
        };
        assert_eq!(diagnostic.config_status, config_status, "{id}");
        assert_eq!(diagnostic.version.as_deref(), Some(version), "{id}");

        let agent = snapshot
            .agents
            .iter()
            .find(|agent| agent.agent_id == id)
            .expect("目录包含此驱动");
        assert!(agent.installed, "{id}");
        assert_eq!(agent.version.as_deref(), Some(version), "{id}");
        assert_eq!(
            agent
                .permissions
                .iter()
                .filter(|option| option.id == PermissionLevel::ReadOnly)
                .count(),
            1,
            "{id}"
        );
    }
}

#[tokio::test]
async fn diagnostics_version_probe_uses_injected_entry_and_caches_result() {
    let fixture = TempDir::new().expect("隔离夹具");
    let node = fixture_node();
    let home = fixture.path().join(PRIVATE);
    fs::create_dir_all(&home).expect("创建隔离目录");
    let entry = home.join("version.cjs");
    fs::write(
        &entry,
        r#"const fs = require('node:fs'); const path = require('node:path');
if (process.argv[2] !== '--version') process.exit(1);
fs.appendFileSync(path.join(__dirname, 'probe-count'), 'x');
console.log('fixture 2.7.1'); console.log('private-fixture-value');"#,
    )
    .expect("版本入口");
    let marker = home.join("probe-count");
    let daemon = Arc::new(
        DaemonState::open_with_environment(
            None,
            "http://127.0.0.1:0",
            false,
            soxu_magpie::EnvironmentMode::StandaloneNative,
        )
        .expect("状态")
        .with_feature_gate(FeatureGate::from_features([
            DaemonFeature::EnvironmentDiagnostics,
        ]))
        .expect("门控")
        .with_readonly_discovery_environment(None, move |name| match name {
            "HOME" | "USERPROFILE" | "PATH" => Some(home.clone().into_os_string()),
            "SOXU_PI_NODE" => Some(node.clone().into_os_string()),
            "SOXU_PI_ENTRY" => Some(entry.clone().into_os_string()),
            _ => None,
        }),
    );
    for _ in 0..2 {
        let response = rpc(&daemon, RpcCommand::GetEnvironmentDiagnostics).await;
        let Some(RpcResultData::EnvironmentDiagnostics(result)) = response.result else {
            panic!("诊断结果")
        };
        let pi = result
            .native_clis
            .iter()
            .find(|entry| entry.agent_id == "pi")
            .expect("Pi");
        assert!(pi.installed);
        assert_eq!(pi.version.as_deref(), Some("2.7.1"));
    }
    assert_eq!(fs::read(marker).expect("探针派生计数"), b"x");
}
