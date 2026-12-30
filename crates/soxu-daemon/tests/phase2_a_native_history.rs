//! Phase 2-A：原生历史 Resume / Fork 动作回归。

use chrono::Utc;
use soxu_daemon::{DaemonState, FeatureGate, SqliteStore};
use soxu_protocol::{
    ActionableError, DaemonEvent, DaemonFeature, ErrorCode, ListNativeHistoryRequest,
    NativeHistoryActionRequest, NativeHistoryEntryId, ProjectSummary, RpcCommand, RpcRequest,
    RpcResultData, SessionTarget, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

const NATIVE_ID: &str = "a0000000000000000000000000000001";
const OTHER_ID: &str = "b0000000000000000000000000000002";
const WORKSPACE_ID: &str = "wks_phase2a_history";
const PROJECT_ID: &str = "project:phase2a_history";
const PRIVATE: &str = "private-history-fixture";

fn open_state(data_dir: &Path, home: &Path, features: FeatureGate) -> Arc<DaemonState> {
    let home = home.to_path_buf();
    Arc::new(
        DaemonState::open_with_environment(
            Some(data_dir),
            "http://127.0.0.1:0",
            false,
            soxu_magpie::EnvironmentMode::StandaloneNative,
        )
        .expect("打开隔离守护进程")
        .with_feature_gate(features)
        .expect("注入能力位")
        .with_readonly_discovery_environment(None, move |name| match name {
            "HOME" | "USERPROFILE" => Some(OsString::from(&home)),
            "CODEX_HOME" => Some(OsString::from(home.join("codex-override"))),
            _ => None,
        }),
    )
}

fn register_workspace(state: &DaemonState, root: &Path) {
    state
        .upsert_project(ProjectSummary {
            project_id: PROJECT_ID.to_owned(),
            name: "历史夹具".to_owned(),
            display_path: "~/history-fixture".to_owned(),
            root_path: root.to_string_lossy().into_owned(),
            is_git_repo: true,
            default_branch: Some("main".to_owned()),
            aggregated_bucket: WorkspaceBucket::Done,
            workspace_count: 1,
        })
        .expect("登记项目");
    state
        .upsert_workspace(WorkspaceSummary {
            workspace_id: WORKSPACE_ID.to_owned(),
            project_id: PROJECT_ID.to_owned(),
            project_name: "历史夹具".to_owned(),
            display_path: root.to_string_lossy().into_owned(),
            branch: "main".to_owned(),
            isolation: WorkspaceIsolation::Local,
            agent_id: "codex".to_owned(),
            model_id: "codex-default".to_owned(),
            bucket: WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: Utc::now(),
        })
        .expect("登记工作区");
}

fn write_codex_history(home: &Path, id: &str, cwd: &Path, title: &str) -> PathBuf {
    let sessions = home.join("codex-override").join("sessions");
    fs::create_dir_all(&sessions).expect("创建历史目录");
    let path = sessions.join(format!("rollout-{id}.jsonl"));
    fs::write(
        &path,
        format!(
            "{}\n{}\n",
            serde_json::json!({
                "type": "session_meta",
                "payload": {"id": id, "cwd": cwd, "timestamp": "2026-12-30T08:00:00Z"},
            }),
            serde_json::json!({
                "type": "event_msg",
                "payload": {"type": "user_message", "message": title},
            }),
        ),
    )
    .expect("写入历史会话");
    path
}

fn rpc(state: &DaemonState, command: RpcCommand) -> Result<RpcResultData, ActionableError> {
    let response = state.handle_rpc(RpcRequest {
        request_id: "fixture".to_owned(),
        command,
    });
    if response.ok {
        Ok(response.result.expect("结果"))
    } else {
        Err(response.error.expect("错误"))
    }
}

fn list_entries(state: &DaemonState) -> Vec<soxu_protocol::NativeHistoryEntry> {
    let Ok(RpcResultData::NativeHistoryListed(listed)) = rpc(
        state,
        RpcCommand::ListNativeHistory(ListNativeHistoryRequest::default()),
    ) else {
        panic!("历史列表");
    };
    listed.entries
}

fn features() -> FeatureGate {
    FeatureGate::from_features([
        DaemonFeature::NativeHistoryListing,
        DaemonFeature::NativeHistoryActions,
    ])
}

#[test]
fn resume_signs_handle_redacts_projection_and_persists_internal_binding() {
    let fixture = TempDir::new().expect("夹具目录");
    let home = fixture.path().join(PRIVATE);
    let repo = home.join("repo");
    fs::create_dir_all(&repo).expect("创建仓库目录");
    write_codex_history(&home, NATIVE_ID, &repo, "恢复排查");
    let data_dir = fixture.path().join("data");
    let state = open_state(&data_dir, &home, features());
    register_workspace(&state, &repo);

    let entries = list_entries(&state);
    let entry = entries
        .iter()
        .find(|entry| entry.agent_id == "codex")
        .expect("历史条目");
    assert!(
        NativeHistoryEntryId::try_from(entry.entry_id.clone()).is_ok(),
        "列表必须签发不透明句柄：{}",
        entry.entry_id
    );
    assert_ne!(entry.entry_id, NATIVE_ID);
    let serialized = serde_json::to_string(&entries).expect("序列化历史列表");
    assert!(!serialized.contains(NATIVE_ID), "线缆不得泄漏原生会话 ID");
    assert!(!serialized.contains(PRIVATE), "线缆不得泄漏本机路径");

    let mut events = state.subscribe_events();
    let request = NativeHistoryActionRequest {
        entry_id: NativeHistoryEntryId::try_from(entry.entry_id.clone()).expect("合法句柄"),
        workspace_id: Some(WORKSPACE_ID.to_owned()),
        title: Some("恢复排查".to_owned()),
    };
    let RpcResultData::NativeHistoryActioned(session) =
        rpc(&state, RpcCommand::ResumeNativeHistory(request.clone())).expect("恢复原生会话")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(session.title, "恢复排查");
    assert_eq!(session.agent_id, "codex");
    assert_eq!(
        session.target,
        SessionTarget::Workspace {
            workspace_id: WORKSPACE_ID.to_owned()
        }
    );
    assert_eq!(
        session.native_session_id, None,
        "线缆投影不得携带原生会话 ID"
    );
    assert_eq!(session.permission, soxu_protocol::PermissionLevel::ReadOnly);
    let response_json = serde_json::to_string(&session).expect("序列化会话");
    assert!(!response_json.contains(NATIVE_ID));
    assert!(!response_json.contains(PRIVATE));

    let mut saw_session_event = false;
    while let Ok(envelope) = events.try_recv() {
        if let DaemonEvent::SessionUpdated(updated) = &envelope.payload {
            assert_eq!(updated.native_session_id, None);
            saw_session_event = true;
        }
        let text = serde_json::to_string(&envelope.payload).expect("序列化事件");
        assert!(!text.contains(NATIVE_ID), "事件不得泄漏原生会话 ID");
        assert!(!text.contains(PRIVATE), "事件不得泄漏本机路径");
    }
    assert!(saw_session_event, "恢复动作必须广播脱敏会话事件");
    let snapshot = state.snapshot().expect("快照");
    assert_eq!(snapshot.sessions.len(), 1);
    assert_eq!(snapshot.sessions[0].native_session_id, None);

    // SQLite 内部保留续接 ID 与绑定，重启后仍完整存在。
    let store = SqliteStore::open(&data_dir.join("soxu-daemon.db")).expect("打开数据库");
    let internal = store
        .get_session(&session.session_id)
        .expect("读取会话")
        .expect("会话行");
    assert_eq!(internal.native_session_id.as_deref(), Some(NATIVE_ID));
    drop(store);
    drop(events);
    drop(state);

    let reopened = open_state(&data_dir, &home, features());
    let store = SqliteStore::open(&data_dir.join("soxu-daemon.db")).expect("重新打开数据库");
    assert_eq!(
        store
            .get_session(&session.session_id)
            .expect("读取会话")
            .expect("会话行")
            .native_session_id
            .as_deref(),
        Some(NATIVE_ID)
    );
    let entries = list_entries(&reopened);
    assert!(
        entries
            .iter()
            .any(|candidate| candidate.entry_id == entry.entry_id),
        "重启后同一历史条目应签发同一不透明句柄"
    );
    // 重启后直接凭既有句柄仍可执行动作（重扫描 trusted 根补齐）。
    let reopened_repo = home.join("repo");
    register_workspace(&reopened, &reopened_repo);
    let RpcResultData::NativeHistoryActioned(second) =
        rpc(&reopened, RpcCommand::ResumeNativeHistory(request)).expect("重启后恢复")
    else {
        panic!("结果类型错误");
    };
    assert_ne!(second.session_id, session.session_id);
}

#[test]
fn workspace_boundary_unknown_handle_and_capability_are_enforced_without_side_effects() {
    let fixture = TempDir::new().expect("夹具目录");
    let home = fixture.path().join(PRIVATE);
    let repo = home.join("repo");
    let other = fixture.path().join("other");
    fs::create_dir_all(&repo).expect("创建仓库目录");
    fs::create_dir_all(&other).expect("创建其他目录");
    write_codex_history(&home, NATIVE_ID, &repo, "边界测试");
    write_codex_history(&home, OTHER_ID, &other, "外部项目");
    let data_dir = fixture.path().join("data");
    let state = open_state(&data_dir, &home, features());
    register_workspace(&state, &other);

    let entries = list_entries(&state);
    let entry = entries
        .iter()
        .find(|entry| entry.title == "边界测试")
        .expect("目标历史条目");
    let handle = NativeHistoryEntryId::try_from(entry.entry_id.clone()).expect("句柄");
    let baseline_seq = state.latest_seq().expect("事件头");
    let baseline_snapshot = state.snapshot().expect("快照");

    // 条目目录与目标工作区不一致：PolicyDenied 且 zero side effects。
    let error = rpc(
        &state,
        RpcCommand::ResumeNativeHistory(NativeHistoryActionRequest {
            entry_id: handle.clone(),
            workspace_id: Some(WORKSPACE_ID.to_owned()),
            title: None,
        }),
    )
    .expect_err("目录不一致必须拒绝");
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(state.latest_seq().expect("事件头"), baseline_seq);
    assert_eq!(state.snapshot().expect("快照"), baseline_snapshot);

    // 未知句柄：NotFound 且无副作用。
    let unknown = NativeHistoryEntryId::try_from("nh_0123456789abcdef".to_owned()).expect("句柄");
    let error = rpc(
        &state,
        RpcCommand::ForkNativeHistory(NativeHistoryActionRequest {
            entry_id: unknown,
            workspace_id: None,
            title: None,
        }),
    )
    .expect_err("未知句柄必须拒绝");
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(state.latest_seq().expect("事件头"), baseline_seq);

    // 未声明动作能力：Unsupported 且无副作用。
    let without_actions = open_state(
        &data_dir,
        &home,
        FeatureGate::from_features([DaemonFeature::NativeHistoryListing]),
    );
    let baseline_seq = without_actions.latest_seq().expect("事件头");
    let baseline_snapshot = without_actions.snapshot().expect("快照");
    let error = rpc(
        &without_actions,
        RpcCommand::ResumeNativeHistory(NativeHistoryActionRequest {
            entry_id: handle,
            workspace_id: None,
            title: None,
        }),
    )
    .expect_err("未声明能力位必须拒绝");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(without_actions.latest_seq().expect("事件头"), baseline_seq);
    assert_eq!(without_actions.snapshot().expect("快照"), baseline_snapshot);
}

#[test]
fn fork_without_workspace_creates_quick_chat_session_and_keeps_projection_redacted() {
    let fixture = TempDir::new().expect("夹具目录");
    let home = fixture.path().join(PRIVATE);
    let other = fixture.path().join("unregistered");
    fs::create_dir_all(&other).expect("创建未登记目录");
    write_codex_history(&home, NATIVE_ID, &other, "分叉历史");
    let data_dir = fixture.path().join("data");
    let state = open_state(&data_dir, &home, features());

    let entries = list_entries(&state);
    let entry = entries
        .iter()
        .find(|entry| entry.title == "分叉历史")
        .expect("历史条目");
    let handle = NativeHistoryEntryId::try_from(entry.entry_id.clone()).expect("句柄");
    let RpcResultData::NativeHistoryActioned(session) = rpc(
        &state,
        RpcCommand::ForkNativeHistory(NativeHistoryActionRequest {
            entry_id: handle,
            workspace_id: None,
            title: Some("我的分叉".to_owned()),
        }),
    )
    .expect("分叉原生会话") else {
        panic!("结果类型错误");
    };
    assert_eq!(session.title, "我的分叉");
    assert!(matches!(session.target, SessionTarget::QuickChat { .. }));
    assert_eq!(session.native_session_id, None);
    let snapshot = state.snapshot().expect("快照");
    assert_eq!(snapshot.quick_chats.len(), 1);
    assert_eq!(snapshot.quick_chats[0].title, "我的分叉");
    let serialized = serde_json::to_string(&snapshot).expect("序列化快照");
    assert!(!serialized.contains(NATIVE_ID));
    assert!(!serialized.contains(PRIVATE));
    // 分叉会话内部不把源 ID 伪装成已续接会话 ID。
    let store = SqliteStore::open(&data_dir.join("soxu-daemon.db")).expect("打开数据库");
    let internal = store
        .get_session(&session.session_id)
        .expect("读取会话")
        .expect("会话行");
    assert_eq!(internal.native_session_id, None);
}

#[test]
fn deleted_history_source_makes_handle_stale_and_rejects_without_side_effects() {
    let fixture = TempDir::new().expect("夹具目录");
    let home = fixture.path().join(PRIVATE);
    let repo = home.join("repo");
    fs::create_dir_all(&repo).expect("创建仓库目录");
    let source = write_codex_history(&home, NATIVE_ID, &repo, "会被删除的历史");
    let data_dir = fixture.path().join("data");
    let state = open_state(&data_dir, &home, features());
    let entries = list_entries(&state);
    let entry = entries
        .iter()
        .find(|entry| entry.title == "会被删除的历史")
        .expect("历史条目");
    let handle = NativeHistoryEntryId::try_from(entry.entry_id.clone()).expect("句柄");
    fs::remove_file(&source).expect("删除历史文件");
    let baseline_seq = state.latest_seq().expect("事件头");
    let baseline_snapshot = state.snapshot().expect("快照");
    let error = rpc(
        &state,
        RpcCommand::ResumeNativeHistory(NativeHistoryActionRequest {
            entry_id: handle,
            workspace_id: None,
            title: None,
        }),
    )
    .expect_err("已删除历史条目的句柄必须失效");
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(state.latest_seq().expect("事件头"), baseline_seq);
    assert_eq!(state.snapshot().expect("快照"), baseline_snapshot);
}

#[test]
fn rewritten_or_replaced_history_source_rejects_resume_and_fork_without_side_effects() {
    let fixture = TempDir::new().expect("夹具目录");
    let home = fixture.path().join(PRIVATE);
    let repo = home.join("repo");
    fs::create_dir_all(&repo).expect("创建仓库目录");
    let source = write_codex_history(&home, NATIVE_ID, &repo, "原版标题");
    let data_dir = fixture.path().join("data");
    let state = open_state(&data_dir, &home, features());
    let entries = list_entries(&state);
    let entry = entries
        .iter()
        .find(|entry| entry.title == "原版标题")
        .expect("历史条目");
    let handle = NativeHistoryEntryId::try_from(entry.entry_id.clone()).expect("句柄");

    // 原位改写为不同内容，但保持文件字节长度不变，确保不是仅靠大小变化拒绝。
    let original = fs::read_to_string(&source).expect("读取原始历史");
    let rewritten = original.replace("原版标题", "篡改内容");
    assert_eq!(rewritten.len(), original.len());
    fs::write(&source, &rewritten).expect("原位改写历史文件");
    let baseline_seq = state.latest_seq().expect("事件头");
    let baseline_snapshot = state.snapshot().expect("快照");
    for command in [
        RpcCommand::ResumeNativeHistory(NativeHistoryActionRequest {
            entry_id: handle.clone(),
            workspace_id: None,
            title: None,
        }),
        RpcCommand::ForkNativeHistory(NativeHistoryActionRequest {
            entry_id: handle.clone(),
            workspace_id: None,
            title: None,
        }),
    ] {
        let error = rpc(&state, command).expect_err("原位改写后的句柄必须失效");
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(state.latest_seq().expect("事件头"), baseline_seq);
        assert_eq!(state.snapshot().expect("快照"), baseline_snapshot);
    }
    assert_eq!(
        fs::read_to_string(&source).expect("历史文件保持现场"),
        rewritten
    );

    // 重新扫描会淘汰旧版本，同一原生选择器必须签发不同句柄。
    let refreshed = list_entries(&state)
        .into_iter()
        .find(|entry| entry.title == "篡改内容")
        .expect("新历史");
    let new_handle = NativeHistoryEntryId::try_from(refreshed.entry_id).expect("新句柄");
    assert_ne!(new_handle, handle);
    assert_history_pair(&state, &handle, &new_handle);
    let baseline_seq = state.latest_seq().expect("事件头");
    let baseline_snapshot = state.snapshot().expect("快照");

    // 替换源文件（新文件覆盖同一路径）同样拒绝且零副作用。
    let replacement = home.join("replacement-history.tmp");
    fs::write(
        &replacement,
        format!(
            "{}\n{}\n",
            serde_json::json!({
                "type": "session_meta",
                "payload": {"id": NATIVE_ID, "cwd": &repo, "timestamp": "2026-12-30T08:00:00Z"},
            }),
            serde_json::json!({
                "type": "event_msg",
                "payload": {"type": "user_message", "message": "替换后的标题"},
            }),
        ),
    )
    .expect("写入替换历史");
    fs::rename(&replacement, &source).expect("替换历史源文件");
    for command in [
        RpcCommand::ResumeNativeHistory(NativeHistoryActionRequest {
            entry_id: handle.clone(),
            workspace_id: None,
            title: None,
        }),
        RpcCommand::ForkNativeHistory(NativeHistoryActionRequest {
            entry_id: new_handle.clone(),
            workspace_id: None,
            title: None,
        }),
    ] {
        let error = rpc(&state, command).expect_err("替换后的句柄必须失效");
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(state.latest_seq().expect("事件头"), baseline_seq);
        assert_eq!(state.snapshot().expect("快照"), baseline_snapshot);
    }
    let replaced = list_entries(&state)
        .into_iter()
        .find(|entry| entry.title == "替换后的标题")
        .expect("替换历史");
    let replacement_handle = NativeHistoryEntryId::try_from(replaced.entry_id).expect("替换句柄");
    assert_ne!(replacement_handle, new_handle);
    assert_history_pair(&state, &new_handle, &replacement_handle);
    drop(state);
    // 冷启动不先 List：旧句柄触发的重扫描也不得重新签发旧版本，新句柄仍可用。
    let reopened = open_state(&data_dir, &home, features());
    assert_history_pair(&reopened, &handle, &replacement_handle);
    assert_history_pair(&reopened, &new_handle, &replacement_handle);
}

fn assert_history_pair(
    state: &DaemonState,
    old: &NativeHistoryEntryId,
    new: &NativeHistoryEntryId,
) {
    let request = |entry_id: &NativeHistoryEntryId| NativeHistoryActionRequest {
        entry_id: entry_id.clone(),
        workspace_id: None,
        title: None,
    };
    let seq = state.latest_seq().expect("事件头");
    let snapshot = state.snapshot().expect("快照");
    for command in [
        RpcCommand::ResumeNativeHistory(request(old)),
        RpcCommand::ForkNativeHistory(request(old)),
    ] {
        assert_eq!(
            rpc(state, command).expect_err("旧句柄必须持续拒绝").code,
            ErrorCode::NotFound
        );
        assert_eq!(state.latest_seq().expect("事件头"), seq);
        assert_eq!(state.snapshot().expect("快照"), snapshot);
    }
    for command in [
        RpcCommand::ResumeNativeHistory(request(new)),
        RpcCommand::ForkNativeHistory(request(new)),
    ] {
        assert!(matches!(
            rpc(state, command).expect("新句柄可用"),
            RpcResultData::NativeHistoryActioned(_)
        ));
    }
}
