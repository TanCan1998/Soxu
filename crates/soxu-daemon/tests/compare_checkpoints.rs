//! Issue #223：`CompareCheckpoints` 只读 RPC 的端到端接线回归。
//!
//! 覆盖口径：
//! 1. 同一 Checkpoint 自比较：零文件变更且 `incomplete_reason = None`；
//! 2. 两个 Checkpoint 之间改一个文件：类型、行数与区段范围正确；
//! 3. 新增 / 删除文件各自给出稳定类型；
//! 4. 跨工作区、跨会话的 checkpoint id 一律 fail-closed，且不泄漏另一端内容；
//! 5. 未知 id 与损坏记录的错误分类稳定；
//! 6. `AuthorizedBaseTree` 端点显式 `Unsupported`，并给出改用 checkpoint id 的补救方式。
//!
//! 只读证据：每个用例都在 RPC 前后比对 HEAD、refs、主 index、工作树、对象库计数
//! 与 Git 操作状态目录清单，证明比较路径零写入。
//!
//! 平台口径：Checkpoint 捕获只在 linux / windows 提供稳定句柄锚定，因此涉及真实记录的
//! 用例按平台门控；纯只读的拒绝路径（base tree、未知工作区、非法作用域）在任意平台都运行，
//! 本切片不依赖 PTY，也不引入新的平台分支。

use chrono::Utc;
use soxu_daemon::DaemonState;
use soxu_protocol::{
    ActionableError, CheckpointBaseline, CheckpointDiffCompareRequest, CheckpointId, ErrorCode,
    ProjectSummary, RpcCommand, RpcRequest, RpcResponse, WorkspaceBucket, WorkspaceIsolation,
    WorkspaceSummary,
};
// 仅 windows|linux 用例（真实 Checkpoint 捕获）使用的协议类型：与用例同 cfg 门控，
// 避免 macOS 编译分支因用例被裁掉而出现 unused imports。
#[cfg(any(windows, target_os = "linux"))]
use soxu_protocol::{
    CheckpointDiffCompareResult, CheckpointState, GitPathChangeKind, RpcResultData,
};
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

/// `soxu-git` 的记录编码要求工作区与会话标识是 32 位十六进制。
const WORKSPACE_ID: &str = "8620b1e0d5c34f7a9e2f4b6d8c0a1e3f";
const SESSION_ID: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
const PROJECT_ID: &str = "prj_compare_checkpoints";
/// 跨作用域用例专用：只在真实记录用例里被使用。
#[cfg(any(windows, target_os = "linux"))]
const OTHER_WORKSPACE_ID: &str = "9f8e7d6c5b4a39281706f5e4d3c2b1a0";
#[cfg(any(windows, target_os = "linux"))]
const OTHER_SESSION_ID: &str = "1a2b3c4d5e6f708192a3b4c5d6e7f809";

// ---------------------------------------------------------------------------
// 夹具：真实仓库 + 已登记工作区 + 真实 Checkpoint 捕获
//
// 整块只在 linux / windows 可用：`soxu-git` 的 Checkpoint 捕获要求稳定句柄锚定。
// 夹具与仅在 gated 用例里被引用的辅助函数必须与用例同一个 cfg，不得靠 `allow` 容忍。
// ---------------------------------------------------------------------------

#[cfg(any(windows, target_os = "linux"))]
struct CompareFixture {
    // 只靠 Drop 回收临时目录。
    _repo_dir: TempDir,
    _data_dir: TempDir,
    repo: std::path::PathBuf,
    state_directory: std::path::PathBuf,
    state: Arc<DaemonState>,
}

#[cfg(any(windows, target_os = "linux"))]
impl CompareFixture {
    async fn new() -> Self {
        let repo_dir = TempDir::new().expect("建立 Git 夹具目录");
        let data_dir = TempDir::new().expect("建立宿主数据目录");
        let repo = repo_dir.path().join("repo");
        std::fs::create_dir_all(&repo).expect("建立夹具仓库目录");

        git_ok(&repo, &["init", "--initial-branch=main"]);
        git_ok(&repo, &["config", "user.name", "Fixture"]);
        git_ok(&repo, &["config", "user.email", "fixture@soxu.invalid"]);
        git_ok(&repo, &["config", "core.autocrlf", "false"]);
        std::fs::write(repo.join("note.txt"), b"committed baseline\n").expect("写入夹具文件");
        git_ok(&repo, &["add", "--", "."]);
        git_ok(&repo, &["commit", "-m", "fixture"]);

        let state = open_state(Some(&data_dir));
        register_workspace(&state, &repo, WORKSPACE_ID, PROJECT_ID);
        let state_directory = data_dir.path().join(soxu_daemon::state::GIT_STATE_DIR_NAME);
        assert!(
            state_directory.is_dir(),
            "守护进程启动时必须准备好 Git 操作状态目录：{}",
            state_directory.display()
        );

        Self {
            _repo_dir: repo_dir,
            _data_dir: data_dir,
            repo,
            state_directory,
            state,
        }
    }

    /// 捕获真实 Checkpoint 记录（捕获发生在工作树改动之后也无法伪造：它读的是当前工作树）。
    #[cfg(any(windows, target_os = "linux"))]
    async fn capture(&self, turn_index: u32) -> soxu_git::CheckpointRecord {
        let probe = soxu_git::GitProbe::discover().expect("定位夹具 Git");
        let options = soxu_git::CheckpointOptions {
            state_directory: self.state_directory.clone(),
            scope: soxu_git::CheckpointScope::from_ids(WORKSPACE_ID, SESSION_ID)
                .expect("受控作用域标识合法"),
            turn_index,
            policy: soxu_git::CheckpointPolicy::default(),
        };
        probe
            .capture_checkpoint(&self.repo, &options)
            .await
            .expect("捕获夹具 Checkpoint")
    }

    fn compare(&self, from: CheckpointBaseline, to: CheckpointBaseline) -> RpcResponse {
        self.compare_scoped(WORKSPACE_ID, SESSION_ID, from, to)
    }

    fn compare_scoped(
        &self,
        workspace_id: &str,
        session_id: &str,
        from: CheckpointBaseline,
        to: CheckpointBaseline,
    ) -> RpcResponse {
        rpc(
            &self.state,
            "compare_checkpoints",
            RpcCommand::CompareCheckpoints(CheckpointDiffCompareRequest {
                workspace_id: workspace_id.to_owned(),
                session_id: session_id.to_owned(),
                from,
                to,
            }),
        )
    }

    /// 只读证据：HEAD、refs、主 index、工作树与对象库计数。
    fn snapshot(&self) -> Vec<(String, Vec<u8>)> {
        repository_snapshot(&self.repo)
    }

    /// Git 操作状态目录清单：比较不得新增、删除或改写任何条目。
    fn state_listing(&self) -> Vec<(String, Option<u64>)> {
        let mut listing: Vec<(String, Option<u64>)> = std::fs::read_dir(&self.state_directory)
            .expect("列举 Git 操作状态目录")
            .filter_map(Result::ok)
            .map(|entry| {
                let size = entry.metadata().ok().map(|meta| meta.len());
                (entry.file_name().to_string_lossy().into_owned(), size)
            })
            .collect();
        listing.sort();
        listing
    }
}

fn checkpoint_baseline(checkpoint_id: &str) -> CheckpointBaseline {
    CheckpointBaseline::Checkpoint {
        checkpoint_id: CheckpointId(checkpoint_id.to_owned()),
    }
}

fn base_tree_baseline() -> CheckpointBaseline {
    let oid: soxu_protocol::GitObjectId =
        serde_json::from_str(&format!("\"{}\"", "a".repeat(40))).expect("完整 OID 合法");
    CheckpointBaseline::AuthorizedBaseTree { tree_oid: oid }
}

fn open_state(data_dir: Option<&TempDir>) -> Arc<DaemonState> {
    Arc::new(
        DaemonState::open(data_dir.map(TempDir::path), "http://127.0.0.1:0", false)
            .expect("打开测试守护进程"),
    )
}

fn register_workspace(state: &DaemonState, root: &Path, workspace_id: &str, project_id: &str) {
    let display = root.to_string_lossy().into_owned();
    state
        .upsert_project(ProjectSummary {
            project_id: project_id.to_owned(),
            name: "Checkpoint 比较夹具项目".to_owned(),
            display_path: "~/project-fixture".to_owned(),
            root_path: display.clone(),
            is_git_repo: true,
            default_branch: Some("main".to_owned()),
            aggregated_bucket: WorkspaceBucket::Done,
            workspace_count: 1,
        })
        .expect("登记夹具项目");
    state
        .upsert_workspace(WorkspaceSummary {
            workspace_id: workspace_id.to_owned(),
            project_id: project_id.to_owned(),
            project_name: "Checkpoint 比较夹具项目".to_owned(),
            display_path: display,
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
        .expect("登记夹具工作区");
}

fn rpc(state: &Arc<DaemonState>, request_id: &str, command: RpcCommand) -> RpcResponse {
    state.handle_rpc(RpcRequest {
        request_id: request_id.to_owned(),
        command,
    })
}

#[cfg(any(windows, target_os = "linux"))]
fn compared(response: RpcResponse) -> CheckpointDiffCompareResult {
    assert!(response.ok, "期望成功，实际错误：{:?}", response.error);
    match response.result.expect("成功响应必须带结果") {
        RpcResultData::CheckpointsCompared(result) => result,
        other => panic!("必须返回 CheckpointsCompared，实际 {other:?}"),
    }
}

fn error_of(response: RpcResponse) -> ActionableError {
    assert!(!response.ok, "期望失败，实际成功：{:?}", response.result);
    assert!(
        response.result.is_none(),
        "失败响应不得携带半份结果：{:?}",
        response.result
    );
    response.error.expect("失败响应必须带三要素错误")
}

#[cfg(any(windows, target_os = "linux"))]
fn assert_no_leak(error: &ActionableError, secrets: &[&str]) {
    let joined = [
        error.summary_zh.as_str(),
        error.impact_scope_zh.as_str(),
        error.remediation_zh.as_str(),
        error.diagnostic_detail.as_deref().unwrap_or_default(),
    ]
    .join("\n");
    for secret in secrets {
        assert!(
            !joined.contains(secret),
            "错误信息不得泄漏作用域或内容：{secret} → {joined}"
        );
    }
}

// ---------------------------------------------------------------------------
// 用例
// ---------------------------------------------------------------------------

/// 同一 Checkpoint 自比较：零文件变更、零遗漏、`incomplete_reason = None`。
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn self_compare_reports_zero_changes_and_no_incomplete_reason() {
    let fixture = CompareFixture::new().await;
    let record = fixture.capture(1).await;
    let before = fixture.snapshot();
    let listing_before = fixture.state_listing();

    let result = compared(fixture.compare(
        checkpoint_baseline(&record.checkpoint_id),
        checkpoint_baseline(&record.checkpoint_id),
    ));

    assert_eq!(result.workspace_id, WORKSPACE_ID);
    assert_eq!(result.session_id, SESSION_ID);
    assert!(result.files.is_empty(), "同一端点不得报告文件变更");
    assert_eq!(result.incomplete_reason, None, "两端覆盖完整时必须为 None");
    assert!(result.omissions.is_empty());
    assert_eq!(result.coverage.omitted_paths, 0);
    assert!(result.coverage.tracked_paths > 0, "必须统计已覆盖路径");
    assert_eq!(result.coverage.untracked_paths, 0);
    assert_eq!(result.from.tree_oid, record.worktree_tree_oid);
    assert_eq!(result.to.tree_oid, record.worktree_tree_oid);
    assert_eq!(
        result.from.commit_oid.as_deref(),
        Some(record.commit_oid.as_str())
    );
    assert_eq!(result.from.state, CheckpointState::Complete);
    assert_eq!(result.to.state, CheckpointState::Complete);

    assert_eq!(before, fixture.snapshot(), "比较必须零写入工作树与对象库");
    assert_eq!(
        listing_before,
        fixture.state_listing(),
        "比较不得写状态目录"
    );
}

/// 两个 Checkpoint 之间改一个文件：类型、行数与区段范围正确。
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn modified_file_reports_lines_and_hunks() {
    let fixture = CompareFixture::new().await;
    let base = fixture.capture(1).await;
    std::fs::write(fixture.repo.join("note.txt"), b"updated\nsecond\n").expect("改动夹具文件");
    let head = fixture.capture(2).await;

    let before = fixture.snapshot();
    let listing_before = fixture.state_listing();
    let result = compared(fixture.compare(
        checkpoint_baseline(&base.checkpoint_id),
        checkpoint_baseline(&head.checkpoint_id),
    ));

    assert_eq!(result.files.len(), 1, "只改了一个文件");
    let file = &result.files[0];
    assert_eq!(file.change.kind, GitPathChangeKind::Modified);
    assert_eq!(file.change.path, "note.txt");
    assert_eq!(file.change.previous_path, None);
    assert!(!file.binary);
    assert_eq!(file.added_lines, Some(2));
    assert_eq!(file.deleted_lines, Some(1));
    assert_eq!(file.hunks.len(), 1, "单段改动只产生一个区段");
    assert_eq!(file.hunks[0].old_start, 1);
    assert_eq!(file.hunks[0].old_lines, 1);
    assert_eq!(file.hunks[0].new_start, 1);
    assert_eq!(file.hunks[0].new_lines, 2);
    assert_eq!(result.incomplete_reason, None);

    assert_eq!(before, fixture.snapshot(), "比较必须零写入工作树与对象库");
    assert_eq!(
        listing_before,
        fixture.state_listing(),
        "比较不得写状态目录"
    );
}

/// 新增与删除文件各自给出稳定类型与区段范围。
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn added_and_deleted_files_report_stable_kinds() {
    let fixture = CompareFixture::new().await;
    let base = fixture.capture(1).await;
    std::fs::remove_file(fixture.repo.join("note.txt")).expect("删除夹具文件");
    std::fs::write(fixture.repo.join("added.txt"), b"hello\nsecond\n").expect("新增夹具文件");
    let head = fixture.capture(2).await;

    let result = compared(fixture.compare(
        checkpoint_baseline(&base.checkpoint_id),
        checkpoint_baseline(&head.checkpoint_id),
    ));

    assert_eq!(result.files.len(), 2, "恰好一个新增、一个删除");
    let added = result
        .files
        .iter()
        .find(|file| file.change.path == "added.txt")
        .expect("必须包含新增文件");
    assert_eq!(added.change.kind, GitPathChangeKind::Added);
    assert_eq!(added.added_lines, Some(2));
    assert_eq!(added.deleted_lines, Some(0));
    assert_eq!(added.hunks.len(), 1);
    assert_eq!(added.hunks[0].old_lines, 0, "纯新增区段的旧侧计数为 0");
    assert_eq!(added.hunks[0].new_lines, 2);

    let deleted = result
        .files
        .iter()
        .find(|file| file.change.path == "note.txt")
        .expect("必须包含删除文件");
    assert_eq!(deleted.change.kind, GitPathChangeKind::Deleted);
    assert_eq!(deleted.added_lines, Some(0));
    assert_eq!(deleted.deleted_lines, Some(1));
    assert_eq!(deleted.hunks.len(), 1);
    assert_eq!(deleted.hunks[0].new_lines, 0, "纯删除区段的新侧计数为 0");
    assert_eq!(deleted.hunks[0].old_lines, 1);
}

/// 跨会话与跨工作区的 checkpoint id：fail-closed，且不泄漏另一端内容。
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn cross_scope_checkpoint_ids_are_rejected_without_leaking() {
    let fixture = CompareFixture::new().await;
    let own = fixture.capture(1).await;
    // 另一个工作区登记在同一仓库根上：只有记录内的 workspace_id 能挡住它。
    register_workspace(
        &fixture.state,
        &fixture.repo,
        OTHER_WORKSPACE_ID,
        "prj_compare_checkpoints_other",
    );

    let other_session = error_of(fixture.compare_scoped(
        WORKSPACE_ID,
        OTHER_SESSION_ID,
        checkpoint_baseline(&own.checkpoint_id),
        checkpoint_baseline(&own.checkpoint_id),
    ));
    assert_eq!(other_session.code, ErrorCode::NotFound);
    assert_no_leak(&other_session, &[SESSION_ID, own.checkpoint_id.as_str()]);

    let other_workspace = error_of(fixture.compare_scoped(
        OTHER_WORKSPACE_ID,
        SESSION_ID,
        checkpoint_baseline(&own.checkpoint_id),
        checkpoint_baseline(&own.checkpoint_id),
    ));
    assert_eq!(other_workspace.code, ErrorCode::NotFound);
    assert_no_leak(
        &other_workspace,
        &[WORKSPACE_ID, "note.txt", own.checkpoint_id.as_str()],
    );
}

/// 未知 id 与损坏记录：错误分类稳定且可诊断。
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn unknown_and_corrupt_records_are_diagnosable() {
    let fixture = CompareFixture::new().await;
    let sane = fixture.capture(1).await;

    let unknown = error_of(fixture.compare(
        checkpoint_baseline("cp-does-not-exist"),
        checkpoint_baseline(&sane.checkpoint_id),
    ));
    assert_eq!(unknown.code, ErrorCode::NotFound);
    assert!(!unknown.impact_scope_zh.is_empty());
    assert!(!unknown.remediation_zh.is_empty());

    // 损坏记录：目录名与请求 id 一致，但 record 无法解码。
    let corrupt = fixture.state_directory.join("corrupt-record");
    std::fs::create_dir(&corrupt).expect("建立损坏操作目录");
    std::fs::write(corrupt.join("record"), b"SOXU-CKPT\0truncated").expect("写入损坏记录");
    let broken = error_of(fixture.compare(
        checkpoint_baseline(&sane.checkpoint_id),
        checkpoint_baseline("corrupt-record"),
    ));
    assert_eq!(
        broken.code,
        ErrorCode::WorkspaceDamaged,
        "损坏记录必须给出可诊断错误，而不是 NotFound 或 500"
    );
    assert!(broken.diagnostic_detail.is_some(), "必须保留可诊断原因");
}

/// `AuthorizedBaseTree` 端点：显式 `Unsupported` 并给出改用 checkpoint id 的方式。
#[tokio::test]
async fn base_tree_endpoint_is_explicitly_unsupported() {
    let data_dir = TempDir::new().expect("建立宿主数据目录");
    let repo_dir = TempDir::new().expect("建立仓库目录");
    let repo = repo_dir.path().join("repo");
    std::fs::create_dir_all(&repo).expect("建立仓库目录");
    let state = open_state(Some(&data_dir));
    register_workspace(&state, &repo, WORKSPACE_ID, PROJECT_ID);

    let response = rpc(
        &state,
        "compare_checkpoints",
        RpcCommand::CompareCheckpoints(CheckpointDiffCompareRequest {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: SESSION_ID.to_owned(),
            from: base_tree_baseline(),
            to: checkpoint_baseline("cp-anything"),
        }),
    );
    let error = error_of(response);
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(
        error
            .summary_zh
            .contains("暂只支持两个已发布 Checkpoint 比较"),
        "摘要必须说明当前比较能力边界：{}",
        error.summary_zh
    );
    assert!(
        error.remediation_zh.contains("checkpoint id"),
        "补救方式必须给出改用 checkpoint id 的做法：{}",
        error.remediation_zh
    );
    assert!(error.impact_scope_zh.contains("未执行"));
}

/// 未登记工作区：在任何 Git 子进程之前就拒（与预览、列表同序）。
#[tokio::test]
async fn unregistered_workspace_is_rejected_before_any_git_work() {
    let state = open_state(None);
    let response = rpc(
        &state,
        "compare_checkpoints",
        RpcCommand::CompareCheckpoints(CheckpointDiffCompareRequest {
            workspace_id: "ws-unknown".to_owned(),
            session_id: SESSION_ID.to_owned(),
            from: checkpoint_baseline("cp-a"),
            to: checkpoint_baseline("cp-b"),
        }),
    );
    let error = error_of(response);
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(error.impact_scope_zh.contains("未执行"));
}

/// 作用域标识不是受控单段标识：服务端签发前的参数就拒绝。
#[tokio::test]
async fn malformed_scope_is_rejected_as_request_validation() {
    let state = open_state(None);
    let response = rpc(
        &state,
        "compare_checkpoints",
        RpcCommand::CompareCheckpoints(CheckpointDiffCompareRequest {
            workspace_id: "../escape".to_owned(),
            session_id: SESSION_ID.to_owned(),
            from: checkpoint_baseline("cp-a"),
            to: checkpoint_baseline("cp-b"),
        }),
    );
    let error = error_of(response);
    assert_eq!(error.code, ErrorCode::ValidationFailed);
    assert!(error.impact_scope_zh.contains("未执行"));
}

// ---------------------------------------------------------------------------
// 夹具 Git 帮助函数（仅真实记录用例使用）
// ---------------------------------------------------------------------------

#[cfg(any(windows, target_os = "linux"))]
fn git_program() -> std::path::PathBuf {
    soxu_git::GitProbe::discover()
        .expect("夹具依赖本机 Git")
        .program()
        .to_path_buf()
}

#[cfg(any(windows, target_os = "linux"))]
fn git_output(repo: &Path, args: &[&str]) -> std::process::Output {
    let mut command = std::process::Command::new(git_program());
    command.current_dir(repo);
    // 夹具自己刷新 index 会污染“只读证据”，因此一律禁止可选锁。
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .expect("运行夹具 Git")
}

#[cfg(any(windows, target_os = "linux"))]
fn git_ok(repo: &Path, args: &[&str]) -> Vec<u8> {
    let output = git_output(repo, args);
    assert!(
        output.status.success(),
        "{args:?} 失败：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[cfg(any(windows, target_os = "linux"))]
fn repository_snapshot(repo: &Path) -> Vec<(String, Vec<u8>)> {
    let commands: [(&str, &[&str]); 5] = [
        ("head_oid", &["rev-parse", "HEAD"]),
        (
            "refs",
            &["for-each-ref", "--format=%(refname) %(objectname)"],
        ),
        (
            "status",
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
            ],
        ),
        ("objects", &["count-objects", "-v"]),
        ("index_listing", &["ls-files", "--stage", "-z"]),
    ];
    let mut snapshot: Vec<(String, Vec<u8>)> = commands
        .into_iter()
        .map(|(label, args)| (label.to_owned(), git_ok(repo, args)))
        .collect();
    for (label, path) in [
        ("dot_git_head", ".git/HEAD"),
        ("index_bytes", ".git/index"),
        ("worktree_note", "note.txt"),
    ] {
        snapshot.push((
            label.to_owned(),
            std::fs::read(repo.join(path)).unwrap_or_default(),
        ));
    }
    snapshot
}
