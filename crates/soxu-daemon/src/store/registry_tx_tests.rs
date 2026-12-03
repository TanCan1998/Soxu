//! 注册写入口的事务边界回归（Issue #322 R1 阻断 1）。
//!
//! 三条不变量：
//! 1. 项目行、工作区行与持久事件必须**同生共死**——任一失败整体回滚；
//! 2. 回滚后事件头不前进，客户端不会看到幻影事件；
//! 3. `snapshot_with_head` 的表数据与事件水位来自同一读事务。

use super::SqliteStore;
use chrono::Utc;
use soxu_protocol::{
    DaemonEvent, PermissionLevel, ProjectSummary, SessionSummary, SessionTarget, StateSnapshot,
    TurnLifecycleState, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
};

fn fixture_store() -> (tempfile::TempDir, SqliteStore) {
    let dir = tempfile::TempDir::new().expect("建立数据目录");
    let store = SqliteStore::open(&dir.path().join("soxu-daemon.db")).expect("打开数据库");
    (dir, store)
}

fn fixture_project(project_id: &str, root: &str) -> ProjectSummary {
    ProjectSummary {
        project_id: project_id.to_owned(),
        name: "夹具项目".to_owned(),
        display_path: "~/fixture".to_owned(),
        root_path: root.to_owned(),
        is_git_repo: true,
        default_branch: Some("main".to_owned()),
        aggregated_bucket: WorkspaceBucket::Done,
        workspace_count: 1,
    }
}

fn fixture_workspace(workspace_id: &str, project_id: &str) -> WorkspaceSummary {
    WorkspaceSummary {
        workspace_id: workspace_id.to_owned(),
        project_id: project_id.to_owned(),
        project_name: "夹具项目".to_owned(),
        display_path: "~/fixture".to_owned(),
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
    }
}

#[test]
fn registry_transaction_commits_rows_and_events_together() {
    let (_dir, store) = fixture_store();
    let project = fixture_project("project:a", "/tmp/a");
    let workspace = fixture_workspace("workspace:a", "project:a");

    let committed: Result<Vec<u64>, String> = store.registry_transaction(
        |conn| {
            SqliteStore::write_project(conn, &project).map_err(|error| error.to_string())?;
            SqliteStore::write_workspace(conn, &workspace).map_err(|error| error.to_string())?;
            let first =
                SqliteStore::write_event(conn, &DaemonEvent::WorkspaceUpdated(workspace.clone()))
                    .map_err(|error| error.to_string())?;
            let second =
                SqliteStore::write_event(conn, &DaemonEvent::ProjectUpdated(project.clone()))
                    .map_err(|error| error.to_string())?;
            Ok(vec![first.seq, second.seq])
        },
        |error| error.to_string(),
    );

    let seqs = committed.expect("事务必须提交成功");
    assert_eq!(seqs.len(), 2);
    assert!(seqs[0] < seqs[1], "事件序号必须严格递增：{seqs:?}");
    assert_eq!(
        store.latest_seq().expect("读取事件头"),
        seqs[1],
        "提交后事件头必须等于最后一条事件序号"
    );
    assert!(store.get_project("project:a").expect("读项目").is_some());
    assert!(
        store
            .get_workspace("workspace:a")
            .expect("读工作区")
            .is_some()
    );
}

#[test]
fn registry_transaction_rolls_back_rows_and_events_on_rejection() {
    let (_dir, store) = fixture_store();
    let head_before = store.latest_seq().expect("读取初始事件头");
    let project = fixture_project("project:a", "/tmp/a");
    let workspace = fixture_workspace("workspace:a", "project:a");

    // 故障注入：行与事件都已写过，随后业务拒绝——整体必须回滚。
    let rejected: Result<(), String> = store.registry_transaction(
        |conn| {
            SqliteStore::write_project(conn, &project).map_err(|error| error.to_string())?;
            SqliteStore::write_workspace(conn, &workspace).map_err(|error| error.to_string())?;
            SqliteStore::write_event(conn, &DaemonEvent::WorkspaceUpdated(workspace.clone()))
                .map_err(|error| error.to_string())?;
            SqliteStore::write_event(conn, &DaemonEvent::ProjectUpdated(project.clone()))
                .map_err(|error| error.to_string())?;
            Err("注入的业务拒绝".to_owned())
        },
        |error| error.to_string(),
    );

    assert!(rejected.is_err(), "业务拒绝必须回传错误");
    assert!(
        store.get_project("project:a").expect("读项目").is_none(),
        "回滚后不得留下项目行"
    );
    assert!(
        store
            .get_workspace("workspace:a")
            .expect("读工作区")
            .is_none(),
        "回滚后不得留下工作区行"
    );
    assert_eq!(
        store.latest_seq().expect("读取事件头"),
        head_before,
        "回滚后事件头不得前进（否则客户端会看到幻影事件）"
    );
}

#[test]
fn snapshot_with_head_reads_tables_and_head_in_one_transaction() {
    let (_dir, store) = fixture_store();
    let project = fixture_project("project:a", "/tmp/a");
    let workspace = fixture_workspace("workspace:a", "project:a");
    store.upsert_project(&project).expect("写入项目");
    store.upsert_workspace(&workspace).expect("写入工作区");
    let mut expected_head = 0;
    for event in [
        DaemonEvent::WorkspaceUpdated(workspace.clone()),
        DaemonEvent::ProjectUpdated(project.clone()),
    ] {
        expected_head = store.append_event(&event).expect("追加事件").seq;
    }

    let (snapshot, head) = store
        .snapshot_with_head(StateSnapshot::default())
        .expect("读取快照与事件头");
    assert_eq!(head, expected_head, "事件头必须与最后一条事件一致");
    assert_eq!(snapshot.projects.len(), 1);
    assert_eq!(snapshot.workspaces.len(), 1);
    assert_eq!(snapshot.workspaces[0].workspace_id, workspace.workspace_id);
}

fn fixture_session(
    session_id: &str,
    workspace_id: &str,
    lifecycle: TurnLifecycleState,
    archived: bool,
) -> SessionSummary {
    SessionSummary {
        session_id: session_id.to_owned(),
        target: SessionTarget::Workspace {
            workspace_id: workspace_id.to_owned(),
        },
        title: "夹具会话".to_owned(),
        agent_id: "codex".to_owned(),
        model_id: "codex-default".to_owned(),
        thinking: None,
        permission: PermissionLevel::Ask,
        lifecycle,
        bucket: WorkspaceBucket::Done,
        archived,
        native_session_id: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

#[test]
fn workspace_has_sessions_only_counts_in_flight_workspace_sessions() {
    let (_dir, store) = fixture_store();
    for session in [
        // 进行中：必须阻断。
        fixture_session(
            "s-running",
            "workspace:a",
            TurnLifecycleState::Running,
            false,
        ),
        // 已归档 / 已回到 Idle：会话记录保留，但不得阻断移除（否则永久删不掉）。
        fixture_session("s-idle", "workspace:a", TurnLifecycleState::Idle, false),
        fixture_session(
            "s-archived",
            "workspace:a",
            TurnLifecycleState::Running,
            true,
        ),
        // 其他工作区不得误判。
        fixture_session("s-other", "workspace:b", TurnLifecycleState::Running, false),
    ] {
        store.upsert_session(&session).expect("写入会话夹具");
    }

    store
        .registry_transaction(
            |conn| {
                assert!(
                    SqliteStore::workspace_has_sessions(conn, "workspace:a")
                        .map_err(|error| error.to_string())?,
                    "进行中的会话必须被识别"
                );
                Ok(())
            },
            |error| error.to_string(),
        )
        .expect("查询会话归属");

    // 只剩 Idle / 已归档会话时不再阻断。
    store
        .registry_transaction(
            |conn| {
                conn.execute("DELETE FROM sessions WHERE id = 's-running'", [])
                    .map_err(|error| error.to_string())?;
                assert!(
                    !SqliteStore::workspace_has_sessions(conn, "workspace:a")
                        .map_err(|error| error.to_string())?,
                    "Idle / 已归档会话不得阻断移除"
                );
                assert!(
                    !SqliteStore::workspace_has_sessions(conn, "workspace:c")
                        .map_err(|error| error.to_string())?,
                    "没有会话的工作区不得被误判"
                );
                Ok(())
            },
            |error| error.to_string(),
        )
        .expect("查询会话归属");
}

#[test]
fn delete_empty_project_only_removes_projects_without_children() {
    let (_dir, store) = fixture_store();
    let project = fixture_project("project:a", "/tmp/a");
    let workspace = fixture_workspace("workspace:a", "project:a");
    store.upsert_project(&project).expect("写入项目");
    store.upsert_workspace(&workspace).expect("写入工作区");

    store
        .registry_transaction(
            |conn| {
                SqliteStore::delete_empty_project(conn, "project:a")
                    .map_err(|error| error.to_string())?;
                Ok(())
            },
            |error| error.to_string(),
        )
        .expect("条件删除");
    assert!(
        store.get_project("project:a").expect("读项目").is_some(),
        "仍有工作区的项目不得被删除"
    );

    store
        .registry_transaction(
            |conn| {
                SqliteStore::delete_workspace(conn, "workspace:a")
                    .map_err(|error| error.to_string())?;
                SqliteStore::delete_empty_project(conn, "project:a")
                    .map_err(|error| error.to_string())?;
                Ok(())
            },
            |error| error.to_string(),
        )
        .expect("清空后删除");
    assert!(
        store.get_project("project:a").expect("读项目").is_none(),
        "工作区清零后项目行必须一并清理"
    );
}
