//! Issue #311：`GetWorkspaceDiff` / `ReadDiffReview` / `ListWorkspaceFiles` 的
//! 真实 WebSocket 端到端接线回归。
//!
//! 覆盖口径：
//! 1. 真实 WS 请求形状（`method` + `params`）与 `request_id` 关联；
//! 2. 三种基准：未提交 / `BaseRef` / 失败路径下的未知 Checkpoint；
//! 3. 单文件审阅返回真实行文本、未变更与二进制各自给出稳定 `skip_reason`；
//! 4. 文件清单：tracked + untracked 默认、ignored 默认关闭且开启后标记、目录前缀过滤；
//! 5. 陈旧响应身份字段（base/head OID + `observed_at`）齐备且工作树端不伪造提交身份；
//! 6. 能力位未声明的 fail-closed `Unsupported`、非法参数 `ValidationFailed`、
//!    未知工作区 `NotFound`；
//! 7. 只读证据：每个用例前后比对 HEAD、refs、主 index 与工作树字节；
//! 8. #322 无会话语义：空 `session_id` 在 `Uncommitted` / `BaseRef` 下按工作区查询，
//!    `Checkpoint` 仍拒绝（既有非空路径不变）。
//!
//! 平台口径：Checkpoint 捕获只在 linux / windows 提供稳定句柄锚定；本文件的真实用例
//! 全部使用「工作树基准」，因此不受该限制，跨平台同形。

use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use soxu_daemon::{DaemonState, FeatureGate, build_router};
use soxu_protocol::{
    ClientHello, ClientKind, DaemonEvent, DaemonFeature, DiffReviewSkipReason, ErrorCode,
    EventEnvelope, FileTreeIncomplete, GitPathChangeKind, ProjectSummary, RpcCommand, RpcRequest,
    RpcResponse, RpcResultData, ServerHello, WorkspaceBucket, WorkspaceDiffBase,
    WorkspaceDiffRequest, WorkspaceFileTreeRequest, WorkspaceIsolation, WorkspaceSummary,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type WsClient = WebSocketStream<MaybeTlsStream<TcpStream>>;

const WORKSPACE_ID: &str = "8620b1e0d5c34f7a9e2f4b6d8c0a1e3f";
const SESSION_ID: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
const PROJECT_ID: &str = "prj_workspace_diff";

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

struct WorkspaceFixture {
    _repo_dir: TempDir,
    _data_dir: TempDir,
    repo: PathBuf,
    addr: std::net::SocketAddr,
    _state: Arc<DaemonState>,
    server: tokio::task::JoinHandle<()>,
}

impl WorkspaceFixture {
    async fn new(gate: Vec<DaemonFeature>) -> Self {
        let repo_dir = TempDir::new().expect("建立 Git 夹具目录");
        let data_dir = TempDir::new().expect("建立宿主数据目录");
        let repo = repo_dir.path().join("repo");
        std::fs::create_dir_all(&repo).expect("建立夹具仓库目录");
        git_ok(&repo, &["init", "--initial-branch=main"]);
        git_ok(&repo, &["config", "user.name", "Fixture"]);
        git_ok(&repo, &["config", "user.email", "fixture@soxu.invalid"]);
        git_ok(&repo, &["config", "core.autocrlf", "false"]);
        std::fs::write(repo.join("note.txt"), b"committed baseline\n").expect("写入夹具文件");
        std::fs::write(repo.join("keep.txt"), b"keep\n").expect("写入夹具文件");
        std::fs::write(repo.join("bin.dat"), [0u8, 1, 2, 3]).expect("写入二进制文件");
        std::fs::create_dir_all(repo.join("src")).expect("建立子目录");
        std::fs::write(repo.join("src/main.rs"), b"fn main() {}\n").expect("写入夹具文件");
        std::fs::write(repo.join(".gitignore"), b"cache.me\n").expect("写入 gitignore");
        git_ok(&repo, &["add", "--", "."]);
        git_ok(&repo, &["commit", "-m", "fixture"]);
        // 工作树改动：修改已跟踪文件、未跟踪文件、被忽略文件、二进制修改。
        std::fs::write(repo.join("note.txt"), b"updated\nsecond\n").expect("改动夹具文件");
        std::fs::write(repo.join("scratch.txt"), b"untracked\n").expect("写入未跟踪文件");
        std::fs::write(repo.join("cache.me"), b"ignored\n").expect("写入被忽略文件");
        std::fs::write(repo.join("bin.dat"), [0u8, 9, 9, 9]).expect("改动二进制文件");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定临时端口");
        let addr = listener.local_addr().expect("读取本地地址");
        let endpoint = format!("http://{addr}");
        let state = DaemonState::open(Some(data_dir.path()), &endpoint, false)
            .expect("打开守护进程状态")
            .with_feature_gate(FeatureGate::from_features(gate.clone()))
            .expect("配置能力门控");
        let state = Arc::new(state);
        register_workspace(&state, &repo);
        let router = build_router(Arc::clone(&state));
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Self {
            _repo_dir: repo_dir,
            _data_dir: data_dir,
            repo,
            addr,
            _state: state,
            server,
        }
    }

    async fn connect(&self) -> WsClient {
        let (ws, hello) = connect_ws(
            self.addr,
            ClientHello {
                client_kind: ClientKind::Desktop,
                client_version: "0.1.0".to_owned(),
                protocol_version: soxu_protocol::PROTOCOL_VERSION,
                after_seq: None,
                device_id: None,
            },
        )
        .await;
        assert_eq!(hello.protocol_version, soxu_protocol::PROTOCOL_VERSION);
        assert!(!hello.daemon_version.is_empty());
        ws
    }

    async fn rpc(&self, ws: &mut WsClient, request_id: &str, command: RpcCommand) -> RpcResponse {
        rpc_via_ws(ws, request_id, command).await
    }

    fn snapshot(&self) -> Vec<(String, Vec<u8>)> {
        repository_snapshot(&self.repo)
    }
}

impl Drop for WorkspaceFixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn register_workspace(state: &DaemonState, root: &Path) {
    let display = root.to_string_lossy().into_owned();
    state
        .upsert_project(ProjectSummary {
            project_id: PROJECT_ID.to_owned(),
            name: "工作区数据面夹具项目".to_owned(),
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
            workspace_id: WORKSPACE_ID.to_owned(),
            project_id: PROJECT_ID.to_owned(),
            project_name: "工作区数据面夹具项目".to_owned(),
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

// ---------------------------------------------------------------------------
// RPC 构造器
// ---------------------------------------------------------------------------

fn diff_command(base: WorkspaceDiffBase) -> RpcCommand {
    diff_command_scoped(SESSION_ID, base)
}

/// #322：空 `session_id` 表示「没有会话的工作区」，其余字段形状不变。
fn diff_command_scoped(session_id: &str, base: WorkspaceDiffBase) -> RpcCommand {
    RpcCommand::GetWorkspaceDiff(WorkspaceDiffRequest {
        workspace_id: WORKSPACE_ID.to_owned(),
        session_id: session_id.to_owned(),
        base,
        paths: Vec::new(),
    })
}

fn review_command(base: WorkspaceDiffBase, path: &str) -> RpcCommand {
    review_command_scoped(SESSION_ID, base, path)
}

fn review_command_scoped(session_id: &str, base: WorkspaceDiffBase, path: &str) -> RpcCommand {
    RpcCommand::ReadDiffReview(soxu_protocol::ReadDiffReviewRequest {
        workspace_id: WORKSPACE_ID.to_owned(),
        session_id: session_id.to_owned(),
        base,
        path: path.to_owned(),
    })
}

fn tree_command(patch: impl FnOnce(&mut WorkspaceFileTreeRequest)) -> RpcCommand {
    let mut request = WorkspaceFileTreeRequest {
        workspace_id: WORKSPACE_ID.to_owned(),
        directory_prefix: None,
        max_entries: None,
        max_depth: None,
        include_ignored: false,
        include_untracked: true,
    };
    patch(&mut request);
    RpcCommand::ListWorkspaceFiles(request)
}

fn enabled() -> Vec<DaemonFeature> {
    vec![
        DaemonFeature::WorkspaceDiff,
        DaemonFeature::WorkspaceFileTree,
    ]
}

fn error_of(response: RpcResponse) -> soxu_protocol::ActionableError {
    assert!(!response.ok, "期望失败，实际成功：{:?}", response.result);
    assert!(
        response.result.is_none(),
        "失败响应不得携带半份结果：{:?}",
        response.result
    );
    response.error.expect("失败响应必须带三要素错误")
}

fn workspace_diff_of(response: RpcResponse) -> soxu_protocol::WorkspaceDiffResult {
    assert!(response.ok, "期望成功，实际错误：{:?}", response.error);
    match response.result.expect("成功响应必须带结果") {
        RpcResultData::WorkspaceDiff(result) => result,
        other => panic!("必须返回 WorkspaceDiff，实际 {other:?}"),
    }
}

fn review_of(response: RpcResponse) -> soxu_protocol::DiffReviewPayload {
    assert!(response.ok, "期望成功，实际错误：{:?}", response.error);
    match response.result.expect("成功响应必须带结果") {
        RpcResultData::DiffReview(result) => result,
        other => panic!("必须返回 DiffReview，实际 {other:?}"),
    }
}

fn tree_of(response: RpcResponse) -> soxu_protocol::WorkspaceFileTreeResult {
    assert!(response.ok, "期望成功，实际错误：{:?}", response.error);
    match response.result.expect("成功响应必须带结果") {
        RpcResultData::WorkspaceFileTree(result) => result,
        other => panic!("必须返回 WorkspaceFileTree，实际 {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// 用例
// ---------------------------------------------------------------------------

/// 未提交基准：文件清单 + 单文件真实行文本 + 陈旧响应身份字段。
#[tokio::test]
async fn uncommitted_diff_and_review_over_websocket() {
    let fixture = WorkspaceFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let before = fixture.snapshot();

    let diff = workspace_diff_of(
        fixture
            .rpc(
                &mut ws,
                "wd-1",
                diff_command(WorkspaceDiffBase::Uncommitted),
            )
            .await,
    );
    assert_eq!(diff.workspace_id, WORKSPACE_ID);
    assert_eq!(diff.session_id, SESSION_ID);
    assert_eq!(diff.base, WorkspaceDiffBase::Uncommitted);
    // 基准端携带固定提交身份；工作树端不得伪造。
    assert!(diff.from.commit_oid.is_some(), "{:?}", diff.from);
    assert!(diff.from.tree_oid.is_some());
    assert_eq!(diff.to.commit_oid, None, "工作树端不得带提交身份");
    assert_eq!(diff.to.tree_oid, None);
    assert_eq!(
        diff.to.state,
        soxu_protocol::CheckpointState::Unavailable,
        "工作树端没有覆盖清单"
    );
    assert!(
        diff.to.untracked_paths > 0,
        "未跟踪与被忽略路径必须计入遗漏"
    );
    assert_eq!(
        diff.incomplete_reason,
        Some(soxu_protocol::CheckpointDiffIncompleteReason::EndpointCoverage)
    );
    let changed = diff
        .files
        .iter()
        .find(|file| file.change.path == "note.txt")
        .expect("必须报告已修改文件");
    assert_eq!(changed.change.kind, GitPathChangeKind::Modified);
    assert!(!changed.binary);
    assert_eq!(changed.added_lines, Some(2));
    assert_eq!(changed.deleted_lines, Some(1));
    assert!(!changed.hunks.is_empty(), "区段范围必须保留");
    // 统计绝不能冒充行文本：文件清单里没有 patch 字段。
    let raw = serde_json::to_value(&diff).expect("序列化结果");
    assert!(
        raw["files"][0].get("patch").is_none(),
        "文件清单不得携带行文本"
    );

    let review = review_of(
        fixture
            .rpc(
                &mut ws,
                "wd-2",
                review_command(WorkspaceDiffBase::Uncommitted, "note.txt"),
            )
            .await,
    );
    assert_eq!(review.path, "note.txt");
    assert_eq!(review.kind, GitPathChangeKind::Modified);
    assert!(!review.binary);
    assert_eq!(review.skip_reason, None);
    assert!(!review.truncated);
    let patch = review.patch.as_deref().expect("必须返回真实行文本");
    assert!(patch.contains("+updated"), "{patch}");
    assert!(patch.contains("-committed baseline"), "{patch}");
    assert!(review.patch_bytes > 0);
    assert_eq!(review.patch_bytes, patch.len() as u64);
    assert!(review.base_commit_oid.is_some());
    assert!(review.base_tree_oid.is_some());
    assert_eq!(review.head_commit_oid, None);
    assert_eq!(review.head_tree_oid, None);
    // `observed_at` 与 base OID 共同支撑客户端丢弃陈旧响应。
    let _ = review.observed_at;

    let unchanged = review_of(
        fixture
            .rpc(
                &mut ws,
                "wd-3",
                review_command(WorkspaceDiffBase::Uncommitted, "keep.txt"),
            )
            .await,
    );
    assert_eq!(unchanged.patch, None, "未变更不得返回空串冒充行文本");
    assert_eq!(unchanged.skip_reason, Some(DiffReviewSkipReason::Unchanged));
    assert_eq!(unchanged.kind, GitPathChangeKind::Unchanged);
    assert!(!unchanged.truncated);

    let binary = review_of(
        fixture
            .rpc(
                &mut ws,
                "wd-4",
                review_command(WorkspaceDiffBase::Uncommitted, "bin.dat"),
            )
            .await,
    );
    assert_eq!(binary.patch, None);
    assert_eq!(
        binary.skip_reason,
        Some(DiffReviewSkipReason::BinaryContent)
    );
    assert!(binary.binary, "二进制标记必须为真");
    assert!(!binary.truncated);

    assert_eq!(before, fixture.snapshot(), "三个命令都必须零写入");
}

/// `BaseRef` 基准：完整 ref 可用，缩写与非法 ref 在 Git 层被拒。
#[tokio::test]
async fn base_ref_basis_is_validated_in_git() {
    let fixture = WorkspaceFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    let diff = workspace_diff_of(
        fixture
            .rpc(
                &mut ws,
                "wd-ref-1",
                diff_command(WorkspaceDiffBase::BaseRef {
                    reference: "refs/heads/main".to_owned(),
                }),
            )
            .await,
    );
    assert!(diff.from.commit_oid.is_some());
    assert_eq!(
        diff.base,
        WorkspaceDiffBase::BaseRef {
            reference: "refs/heads/main".to_owned()
        }
    );

    for reference in ["main", "refs/soxu/private/checkpoint", "HEAD~1"] {
        let error = error_of(
            fixture
                .rpc(
                    &mut ws,
                    "wd-ref-bad",
                    diff_command(WorkspaceDiffBase::BaseRef {
                        reference: reference.to_owned(),
                    }),
                )
                .await,
        );
        assert_eq!(error.code, ErrorCode::ValidationFailed, "{reference}");
        assert!(error.impact_scope_zh.contains("未执行"));
    }

    let error = error_of(
        fixture
            .rpc(
                &mut ws,
                "wd-ref-missing",
                diff_command(WorkspaceDiffBase::BaseRef {
                    reference: "refs/heads/does-not-exist".to_owned(),
                }),
            )
            .await,
    );
    assert_eq!(error.code, ErrorCode::NotFound);
}

/// 文件清单：tracked + untracked 默认、ignored 默认关闭、前缀过滤。
#[tokio::test]
async fn workspace_file_tree_over_websocket() {
    let fixture = WorkspaceFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let before = fixture.snapshot();

    let tree = tree_of(fixture.rpc(&mut ws, "ls-1", tree_command(|_| {})).await);
    let paths: Vec<&str> = tree
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert!(paths.contains(&".gitignore"), "{paths:?}");
    assert!(paths.contains(&"note.txt"), "{paths:?}");
    assert!(paths.contains(&"src/main.rs"), "{paths:?}");
    assert!(paths.contains(&"scratch.txt"), "untracked 默认必须包含");
    assert!(!paths.contains(&"cache.me"), "ignored 默认必须关闭");
    assert!(
        !paths.iter().any(|path| path.starts_with(".git/")),
        "{paths:?}"
    );
    assert!(tree.total_tracked > 0);
    assert_eq!(tree.total_ignored, 0);
    assert!(!tree.truncated);
    assert!(tree.incomplete_reason.is_empty());

    let ignored_on = tree_of(
        fixture
            .rpc(
                &mut ws,
                "ls-2",
                tree_command(|request| request.include_ignored = true),
            )
            .await,
    );
    let ignored = ignored_on
        .entries
        .iter()
        .find(|entry| entry.path == "cache.me")
        .expect("显式开启后必须返回被忽略项");
    assert!(ignored.ignored && !ignored.tracked);
    assert_eq!(ignored_on.total_ignored, 1);

    let scoped = tree_of(
        fixture
            .rpc(
                &mut ws,
                "ls-3",
                tree_command(|request| request.directory_prefix = Some("src/".to_owned())),
            )
            .await,
    );
    assert_eq!(scoped.entries.len(), 1);
    assert_eq!(scoped.entries[0].path, "src/main.rs");
    assert_eq!(scoped.entries[0].depth, 2);

    let limited = tree_of(
        fixture
            .rpc(
                &mut ws,
                "ls-4",
                tree_command(|request| request.max_entries = Some(1)),
            )
            .await,
    );
    assert_eq!(limited.entries.len(), 1);
    assert!(limited.truncated);
    assert!(
        limited
            .incomplete_reason
            .contains(&FileTreeIncomplete::EntryBudget)
    );
    assert!(limited.total_tracked > 1, "总数按裁剪前统计");

    assert_eq!(before, fixture.snapshot(), "文件清单必须零写入");
}

/// 能力位未声明：三个命令一律 fail-closed `Unsupported`，且零事件下发。
#[tokio::test]
async fn capability_gate_fails_closed_for_all_three_commands() {
    let fixture = WorkspaceFixture::new(Vec::new()).await;
    let mut ws = fixture.connect().await;

    for (request_id, command) in [
        ("gate-1", diff_command(WorkspaceDiffBase::Uncommitted)),
        (
            "gate-2",
            review_command(WorkspaceDiffBase::Uncommitted, "note.txt"),
        ),
        ("gate-3", tree_command(|_| {})),
    ] {
        let error = error_of(fixture.rpc(&mut ws, request_id, command).await);
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert!(
            error.summary_zh.contains("workspace_diff")
                || error.summary_zh.contains("workspace_file_tree"),
            "摘要必须点明缺失的能力位：{}",
            error.summary_zh
        );
        assert_eq!(
            error.diagnostic_detail.as_deref(),
            Some("declared=[]"),
            "诊断只暴露能力令牌"
        );
        assert!(error.impact_scope_zh.contains("未执行"));
    }
}

/// 非法参数与未知工作区：都在派生 Git 之前就拒。
#[tokio::test]
async fn validation_and_lookup_errors_are_actionable() {
    let fixture = WorkspaceFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    let unknown = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-1",
                RpcCommand::GetWorkspaceDiff(WorkspaceDiffRequest {
                    workspace_id: "ws-unknown".to_owned(),
                    session_id: SESSION_ID.to_owned(),
                    base: WorkspaceDiffBase::Uncommitted,
                    paths: Vec::new(),
                }),
            )
            .await,
    );
    assert_eq!(unknown.code, ErrorCode::NotFound);

    // #322 契约变动：空会话只在不依赖会话作用域的基准下合法。
    // 同一份空串在 `Checkpoint` 基准必须被拒绝，而不是落到 Git 层的作用域校验。
    let checkpoint_without_session = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-2",
                diff_command_scoped(
                    "",
                    WorkspaceDiffBase::Checkpoint {
                        checkpoint_id: soxu_protocol::CheckpointId("cp-does-not-exist".to_owned()),
                    },
                ),
            )
            .await,
    );
    assert_eq!(checkpoint_without_session.code, ErrorCode::ValidationFailed);
    assert!(
        checkpoint_without_session
            .diagnostic_detail
            .as_deref()
            .is_some_and(|detail| detail.contains("Checkpoint")),
        "诊断必须点明 Checkpoint 基准需要会话：{:?}",
        checkpoint_without_session.diagnostic_detail
    );

    // 非空会话仍保持既有的单段校验与错误形状。
    let malformed_session = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-2b",
                diff_command_scoped("sess\t1", WorkspaceDiffBase::Uncommitted),
            )
            .await,
    );
    assert_eq!(malformed_session.code, ErrorCode::ValidationFailed);
    assert!(malformed_session.summary_zh.contains("会话标识"));

    let too_many_paths = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-3",
                RpcCommand::GetWorkspaceDiff(WorkspaceDiffRequest {
                    workspace_id: WORKSPACE_ID.to_owned(),
                    session_id: SESSION_ID.to_owned(),
                    base: WorkspaceDiffBase::Uncommitted,
                    paths: (0..129).map(|index| format!("f{index}.txt")).collect(),
                }),
            )
            .await,
    );
    assert_eq!(too_many_paths.code, ErrorCode::ValidationFailed);
    assert!(
        too_many_paths
            .diagnostic_detail
            .as_deref()
            .is_some_and(|detail| detail.contains("128")),
        "诊断必须点明路径上限：{:?}",
        too_many_paths.diagnostic_detail
    );

    let absolute_path = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-4",
                review_command(WorkspaceDiffBase::Uncommitted, "/etc/passwd"),
            )
            .await,
    );
    assert_eq!(absolute_path.code, ErrorCode::ValidationFailed);

    let escaping_path = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-5",
                review_command(WorkspaceDiffBase::Uncommitted, "../escape.txt"),
            )
            .await,
    );
    assert_eq!(escaping_path.code, ErrorCode::ValidationFailed);

    let untracked_path = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-6",
                review_command(WorkspaceDiffBase::Uncommitted, "scratch.txt"),
            )
            .await,
    );
    assert_eq!(untracked_path.code, ErrorCode::ValidationFailed);
    assert!(untracked_path.summary_zh.contains("可比较集合"));

    let bad_prefix = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-7",
                tree_command(|request| request.directory_prefix = Some("src".to_owned())),
            )
            .await,
    );
    assert_eq!(bad_prefix.code, ErrorCode::ValidationFailed);

    let zero_budget = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-8",
                tree_command(|request| request.max_entries = Some(0)),
            )
            .await,
    );
    assert_eq!(zero_budget.code, ErrorCode::ValidationFailed);
}

/// 未知 Checkpoint 基准：`NotFound` 且不泄漏其它作用域的记录。
#[tokio::test]
async fn unknown_checkpoint_basis_is_not_found() {
    let fixture = WorkspaceFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let error = error_of(
        fixture
            .rpc(
                &mut ws,
                "cp-1",
                diff_command(WorkspaceDiffBase::Checkpoint {
                    checkpoint_id: soxu_protocol::CheckpointId("cp-does-not-exist".to_owned()),
                }),
            )
            .await,
    );
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(!error.summary_zh.contains("cp-does-not-exist"));
    assert!(error.impact_scope_zh.contains("未执行"));
}

/// #322：没有会话的工作区也能查普通 Diff —— 空 `session_id` 按工作区维度查询。
///
/// 覆盖三类用例的第 1、2 类：
/// 1. 真实未提交改动的工作区用空会话拿到文件清单与单文件补丁，且空串原样回填；
/// 2. `Checkpoint` + 空会话明确拒绝，非空会话路径不变（见既有用例）。
#[tokio::test]
async fn session_less_workspace_diff_and_review_are_workspace_scoped() {
    let fixture = WorkspaceFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let before = fixture.snapshot();

    let diff = workspace_diff_of(
        fixture
            .rpc(
                &mut ws,
                "sessless-1",
                diff_command_scoped("", WorkspaceDiffBase::Uncommitted),
            )
            .await,
    );
    assert_eq!(diff.session_id, "", "空会话必须原样回填，供请求关联");
    assert_eq!(diff.workspace_id, WORKSPACE_ID);
    assert_eq!(diff.base, WorkspaceDiffBase::Uncommitted);
    let changed = diff
        .files
        .iter()
        .find(|file| file.change.path == "note.txt")
        .expect("必须按工作区列出未提交改动");
    assert_eq!(changed.change.kind, GitPathChangeKind::Modified);
    assert_eq!(changed.added_lines, Some(2));
    assert_eq!(changed.deleted_lines, Some(1));
    assert!(diff.from.commit_oid.is_some(), "基准端仍是真实固定提交");
    assert_eq!(diff.to.commit_oid, None, "工作树端不得伪造提交身份");

    let review = review_of(
        fixture
            .rpc(
                &mut ws,
                "sessless-2",
                review_command_scoped("", WorkspaceDiffBase::Uncommitted, "note.txt"),
            )
            .await,
    );
    assert_eq!(review.session_id, "");
    assert_eq!(review.skip_reason, None);
    assert!(!review.truncated);
    let patch = review.patch.as_deref().expect("必须返回真实行文本");
    assert!(patch.contains("+updated"), "{patch}");
    assert!(patch.contains("-committed baseline"), "{patch}");
    assert_eq!(review.patch_bytes, patch.len() as u64);

    // `BaseRef` 基准同样不依赖会话作用域。
    let base_ref = workspace_diff_of(
        fixture
            .rpc(
                &mut ws,
                "sessless-3",
                diff_command_scoped(
                    "",
                    WorkspaceDiffBase::BaseRef {
                        reference: "refs/heads/main".to_owned(),
                    },
                ),
            )
            .await,
    );
    assert_eq!(base_ref.session_id, "");
    assert!(base_ref.from.commit_oid.is_some());

    // `Checkpoint` 基准仍强制会话作用域，不因空串静默降级成别的作用域。
    for (request_id, command) in [
        (
            "sessless-4",
            diff_command_scoped(
                "",
                WorkspaceDiffBase::Checkpoint {
                    checkpoint_id: soxu_protocol::CheckpointId("cp-1".to_owned()),
                },
            ),
        ),
        (
            "sessless-5",
            review_command_scoped(
                "",
                WorkspaceDiffBase::Checkpoint {
                    checkpoint_id: soxu_protocol::CheckpointId("cp-1".to_owned()),
                },
                "note.txt",
            ),
        ),
    ] {
        let error = error_of(fixture.rpc(&mut ws, request_id, command).await);
        assert_eq!(error.code, ErrorCode::ValidationFailed, "{request_id}");
        assert!(error.impact_scope_zh.contains("未执行"), "{request_id}");
        assert!(
            error
                .diagnostic_detail
                .as_deref()
                .is_some_and(|detail| detail.contains("Checkpoint")),
            "{request_id} 的诊断必须点明基准限制：{:?}",
            error.diagnostic_detail
        );
    }

    assert_eq!(before, fixture.snapshot(), "空会话语义仍必须是只读");
}

// ---------------------------------------------------------------------------
// WS 与 Git 帮助函数
// ---------------------------------------------------------------------------

async fn connect_ws(addr: std::net::SocketAddr, hello: ClientHello) -> (WsClient, ServerHello) {
    let url = format!("ws://{addr}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .expect("连接 WebSocket");
    let hello_json = serde_json::to_string(&hello).expect("序列化 ClientHello");
    ws.send(WsMsg::Text(hello_json.into()))
        .await
        .expect("发送 ClientHello");
    let frame = next_text_frame(&mut ws).await;
    let server_hello: ServerHello = serde_json::from_str(&frame).expect("解析 ServerHello");
    (ws, server_hello)
}

async fn next_text_frame(ws: &mut WsClient) -> String {
    loop {
        let msg = ws
            .next()
            .await
            .expect("WebSocket 流仍打开")
            .expect("WebSocket 帧可读");
        match msg {
            WsMsg::Text(text) => return text.to_string(),
            WsMsg::Ping(data) => {
                ws.send(WsMsg::Pong(data)).await.expect("回送 pong");
            }
            WsMsg::Pong(_) => {}
            other => panic!("意外的 WebSocket 帧: {other:?}"),
        }
    }
}

async fn rpc_via_ws(ws: &mut WsClient, request_id: &str, command: RpcCommand) -> RpcResponse {
    let raw = serde_json::to_string(&RpcRequest {
        request_id: request_id.to_owned(),
        command,
    })
    .expect("序列化 RpcRequest");
    ws.send(WsMsg::Text(raw.into()))
        .await
        .expect("发送 RpcRequest");
    loop {
        let text = next_text_frame(ws).await;
        if let Ok(response) = serde_json::from_str::<RpcResponse>(&text)
            && response.request_id == request_id
        {
            return response;
        }
        // 同一连接上的事件帧必须可解析，且不得携带本次请求的结果。
        let _: EventEnvelope<DaemonEvent> = serde_json::from_str(&text).expect("事件帧或响应帧");
    }
}

fn git_program() -> std::path::PathBuf {
    soxu_git::GitProbe::discover()
        .expect("夹具依赖本机 Git")
        .program()
        .to_path_buf()
}

fn git_output(repo: &Path, args: &[&str]) -> std::process::Output {
    let mut command = std::process::Command::new(git_program());
    command.current_dir(repo);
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

fn git_ok(repo: &Path, args: &[&str]) -> Vec<u8> {
    let output = git_output(repo, args);
    assert!(
        output.status.success(),
        "{args:?} 失败：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// 只读证据：HEAD、refs、status、index 与工作树字节。
fn repository_snapshot(repo: &Path) -> Vec<(String, Vec<u8>)> {
    let commands: [(&str, &[&str]); 4] = [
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
        ("index_listing", &["ls-files", "--stage", "-z"]),
    ];
    let mut snapshot: Vec<(String, Vec<u8>)> = commands
        .into_iter()
        .map(|(label, args)| (label.to_owned(), git_ok(repo, args)))
        .collect();
    for (label, path) in [
        ("worktree_note", "note.txt"),
        ("worktree_keep", "keep.txt"),
        ("worktree_main", "src/main.rs"),
    ] {
        snapshot.push((
            label.to_owned(),
            std::fs::read(repo.join(path)).unwrap_or_default(),
        ));
    }
    snapshot
}
