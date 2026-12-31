//! Issue #322：`OpenWorkspace` / `ForgetWorkspace` 两个注册写入口的真实 WebSocket 端到端回归。
//!
//! 覆盖口径（对应 Issue 验收 1~6）：
//! 1. 空数据目录起守护进程 → 打开真实临时仓库 → 快照 project=1 / workspace=1；
//! 2. 同一路径重复打开（含不同 `label`、不同分隔符写法）→ 行数不变、id 不变；
//! 3. 非 Git 目录 / 相对路径 / 含 `..` 的非规范路径 / 不可读取路径 → 四种可执行错误且不 panic；
//! 4. 已归档工作区重新打开 → `archived = false` 且 id 不变；
//! 5. `ForgetWorkspace` 删行、项目无子项时一并清理，重复移除回 `NotFound`；
//! 6. 能力位未声明时 fail-closed `Unsupported`；旧客户端视图忽略新能力位。
//!
//! 平台口径：符号链接祖先用例只在宿主允许创建符号链接时断言（Windows 需开发者模式或
//! 相应特权），创建失败时用例显式跳过该子断言而不是伪造通过。

use futures_util::{SinkExt, StreamExt};
use soxu_daemon::{DaemonState, FeatureGate, build_router};
use soxu_protocol::{
    ActionableError, ClientHello, ClientKind, ClosePtyRequest, DaemonEvent, DaemonFeature,
    DaemonFeatureSet, ErrorCode, EventEnvelope, ListScriptsRequest, OpenPtyRequest, PtyCloseReason,
    PtyCommandResult, PtySize, PtyWorkdirPolicy, ResizePtyRequest, RpcCommand, RpcRequest,
    RpcResponse, RpcResultData, RunScriptRequest, ScriptCommandResult, ScriptId,
    ScriptUserArguments, ServerHello, StateSnapshot, TurnLifecycleState, WorkspaceDiffBase,
    WorkspaceDiffRequest, WorkspaceFileTreeRequest, WorkspaceSummary,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type WsClient = WebSocketStream<MaybeTlsStream<TcpStream>>;

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

struct RegistryFixture {
    _repo_dir: TempDir,
    _data_dir: TempDir,
    data: PathBuf,
    repo: PathBuf,
    addr: std::net::SocketAddr,
    state: Arc<DaemonState>,
    server: tokio::task::JoinHandle<()>,
}

impl RegistryFixture {
    async fn new(gate: Vec<DaemonFeature>) -> Self {
        Self::build(gate, true).await
    }

    /// 空仓库（`git init` 后零提交）：HEAD 指向未出生命名分支。
    async fn new_unborn(gate: Vec<DaemonFeature>) -> Self {
        Self::build(gate, false).await
    }

    async fn build(gate: Vec<DaemonFeature>, commit: bool) -> Self {
        let repo_dir = TempDir::new().expect("建立 Git 夹具目录");
        let data_dir = TempDir::new().expect("建立宿主数据目录");
        let repo = repo_dir.path().join("repo");
        std::fs::create_dir_all(&repo).expect("建立夹具仓库目录");
        let repo = fixture_root(&repo);
        git_ok(&repo, &["init", "--initial-branch=main"]);
        git_ok(&repo, &["config", "user.name", "Fixture"]);
        git_ok(&repo, &["config", "user.email", "fixture@soxu.invalid"]);
        git_ok(&repo, &["config", "core.autocrlf", "false"]);
        std::fs::write(repo.join("note.txt"), b"baseline\n").expect("写入夹具文件");
        if commit {
            git_ok(&repo, &["add", "--", "."]);
            git_ok(&repo, &["commit", "-m", "fixture"]);
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定临时端口");
        let addr = listener.local_addr().expect("读取本地地址");
        let endpoint = format!("http://{addr}");
        let state = DaemonState::open(Some(data_dir.path()), &endpoint, false)
            .expect("打开守护进程状态")
            .with_feature_gate(FeatureGate::from_features(gate))
            .expect("配置能力门控");
        let state = Arc::new(state);
        let router = build_router(Arc::clone(&state));
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let data = data_dir.path().to_path_buf();
        Self {
            _repo_dir: repo_dir,
            _data_dir: data_dir,
            data,
            repo,
            addr,
            state,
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
        ws
    }

    async fn rpc(&self, ws: &mut WsClient, request_id: &str, command: RpcCommand) -> RpcResponse {
        rpc_via_ws(ws, request_id, command).await
    }

    async fn open(&self, ws: &mut WsClient, request_id: &str, path: &Path) -> RpcResponse {
        self.rpc(
            ws,
            request_id,
            RpcCommand::OpenWorkspace {
                path: path.to_string_lossy().into_owned(),
                label: None,
            },
        )
        .await
    }

    async fn counts(&self, ws: &mut WsClient, request_id: &str) -> (usize, usize) {
        let response = self.rpc(ws, request_id, RpcCommand::GetStateSnapshot).await;
        let snapshot = snapshot_of(response);
        (snapshot.projects.len(), snapshot.workspaces.len())
    }
}

impl Drop for RegistryFixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn enabled() -> Vec<DaemonFeature> {
    vec![DaemonFeature::WorkspaceRegistry]
}

/// 夹具根：Unix 上取真实路径。
///
/// `WorktreeDirectory::open` 会拒绝含链接/重解析点的祖先，而 macOS 的 `/var`、`/tmp`
/// 本身就是符号链接（与 `state/worktrees.rs` 夹具口径一致）。
fn fixture_root(path: &Path) -> PathBuf {
    #[cfg(unix)]
    let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    #[cfg(not(unix))]
    let root = path.to_path_buf();
    root
}

fn workspace_of(response: RpcResponse) -> WorkspaceSummary {
    let result = response.result.expect("响应必须携带结果");
    let RpcResultData::WorkspaceOpened(workspace) = result else {
        panic!("期望 workspace_opened，实际 {result:?}");
    };
    workspace
}

fn snapshot_of(response: RpcResponse) -> StateSnapshot {
    let result = response.result.expect("响应必须携带结果");
    let RpcResultData::StateSnapshot(snapshot) = result else {
        panic!("期望 state_snapshot，实际 {result:?}");
    };
    snapshot
}

fn error_of(response: RpcResponse) -> ActionableError {
    assert!(!response.ok, "期望失败响应，实际成功：{response:?}");
    response.error.expect("失败响应必须携带可执行错误")
}

/// 四种拒绝共用的文案不变量：中文摘要 + 影响范围 + 可执行修复建议缺一不可。
fn assert_actionable(error: &ActionableError, code: ErrorCode, context: &str) {
    assert_eq!(error.code, code, "{context}：错误码不符");
    assert!(!error.summary_zh.is_empty(), "{context}：缺少中文摘要");
    assert!(!error.impact_scope_zh.is_empty(), "{context}：缺少影响范围");
    assert!(!error.remediation_zh.is_empty(), "{context}：缺少修复建议");
}

// ---------------------------------------------------------------------------
// 用例
// ---------------------------------------------------------------------------

/// 验收 1：空数据目录 → 打开真实仓库 → 快照出现 1 个项目与 1 个工作区。
#[tokio::test]
async fn open_workspace_registers_project_and_workspace() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    assert_eq!(
        fixture.counts(&mut ws, "counts-0").await,
        (0, 0),
        "起点必须是空快照"
    );

    let before = read_branch_from_disk(&fixture.repo);
    let workspace = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);
    assert!(workspace.workspace_id.starts_with("workspace:"));
    assert!(workspace.project_id.starts_with("project:"));
    assert_eq!(workspace.branch, before, "分支必须来自磁盘真实 HEAD");
    assert!(!workspace.archived);
    assert!(!workspace.needs_recovery);
    assert_eq!(workspace.label, None);
    assert_eq!(workspace.summary, "");
    assert_eq!(workspace.diff_stat, "");
    // 展示路径：主目录段必须折叠；临时目录不在主目录下时（Linux `/tmp`、
    // macOS `/var/folders`）就保持路径 + 缩成 `~/…`。两种情形共同的硬约束是
    // **不得出现真实主目录**（折叠行为本身由 `redact_home_folds_existing_directory_under_home` 覆盖）。
    assert!(!workspace.display_path.is_empty(), "展示路径不得为空");
    assert!(
        !workspace.display_path.starts_with('~') || workspace.display_path.starts_with("~/"),
        "折叠只能是 `~/…` 形式：{}",
        workspace.display_path
    );
    let home = temp_root_string();
    if !home.is_empty() {
        assert!(
            !workspace.display_path.contains(&home),
            "展示路径不得泄漏真实主目录：{}",
            workspace.display_path
        );
    }

    assert_eq!(fixture.counts(&mut ws, "counts-1").await, (1, 1));
    let snapshot = snapshot_of(
        fixture
            .rpc(&mut ws, "snap-1", RpcCommand::GetStateSnapshot)
            .await,
    );
    let project = snapshot.projects.first().expect("必须存在项目行");
    assert_eq!(project.workspace_count, 1, "项目行必须同步工作区数量");
    assert!(project.is_git_repo);
    assert_eq!(project.root_path, fixture.repo.to_string_lossy());
}

/// 验收 2：同一路径重复打开必须命中同一行，`label` 不同也不得新建。
#[tokio::test]
async fn reopening_the_same_path_is_idempotent() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    let first = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);
    // 不同大小写 / 尾部斜杠 / 不同 label 的同一路径。
    let alternate = PathBuf::from(format!(
        "{}/",
        fixture.repo.to_string_lossy().replace('\\', "/")
    ));
    let second = workspace_of(
        fixture
            .rpc(
                &mut ws,
                "open-2",
                RpcCommand::OpenWorkspace {
                    path: alternate.to_string_lossy().into_owned(),
                    label: Some("我的仓库".to_owned()),
                },
            )
            .await,
    );

    assert_eq!(first.workspace_id, second.workspace_id, "幂等键必须稳定");
    assert_eq!(first.project_id, second.project_id);
    assert_eq!(
        fixture.counts(&mut ws, "counts-1").await,
        (1, 1),
        "不得新建行"
    );
    assert_eq!(second.label.as_deref(), Some("我的仓库"));
    // 只刷新 updated_at，不回落其它字段。
    assert!(!second.archived);
    assert_eq!(second.bucket, first.bucket);
    assert_eq!(second.agent_id, first.agent_id);
    assert_eq!(second.model_id, first.model_id);
    assert!(second.updated_at >= first.updated_at);
}

/// 验收补充：空仓库（`git init` 后零提交）也必须读出非空分支名，
/// 且与 `.git/HEAD` 指向的分支一致——CI Windows 暴露过这一边界。
#[tokio::test]
async fn opening_an_unborn_repository_reports_the_head_branch() {
    let fixture = RegistryFixture::new_unborn(enabled()).await;
    let mut ws = fixture.connect().await;
    let expected = read_branch_from_disk(&fixture.repo);
    assert!(!expected.is_empty(), "夹具 HEAD 必须指向分支");

    let workspace = workspace_of(fixture.open(&mut ws, "open-unborn", &fixture.repo).await);
    assert_eq!(
        workspace.branch, expected,
        "空仓库（无提交）也必须报出 HEAD 指向的分支名"
    );
    assert!(!workspace.needs_recovery, "能读到分支时不得标记待恢复");
    assert_eq!(fixture.counts(&mut ws, "counts-1").await, (1, 1));
}

/// 阻断 3：detached HEAD 必须报短 OID，而不是伪造分支名，也不得标记待恢复。
#[tokio::test]
async fn detached_head_is_reported_as_a_short_oid() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    git_ok(&fixture.repo, &["checkout", "--detach"]);

    let workspace = workspace_of(fixture.open(&mut ws, "open-detached", &fixture.repo).await);
    assert!(
        workspace.branch.starts_with("detached@"),
        "detached HEAD 必须报 detached@<oid>，实际 {}",
        workspace.branch
    );
    assert!(!workspace.needs_recovery, "能读出 OID 时不得标记待恢复");
    assert_eq!(fixture.counts(&mut ws, "counts-1").await, (1, 1));
}

/// 阻断 3：真实 linked worktree（`.git` 是 gitdir 指针文件）必须能登记。
///
/// `.git` 只看形状不够：符号链接、伪 gitfile、bare 仓库都要被真实 Git 校验挡住，
/// 而 `git worktree add` 的产出必须被接受。
#[tokio::test]
async fn linked_worktree_can_be_registered() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let linked_parent = TempDir::new().expect("建立 linked worktree 父目录");
    let linked = linked_parent.path().join("linked");
    git_ok(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "-b",
            "wt-branch",
            linked.to_str().expect("UTF-8 夹具路径"),
        ],
    );
    let linked_root = fixture_root(&linked);

    let workspace = workspace_of(fixture.open(&mut ws, "open-linked", &linked_root).await);
    assert_eq!(
        workspace.branch, "wt-branch",
        "必须读出 linked worktree 自己的分支"
    );
    assert!(!workspace.needs_recovery);
    let snapshot = snapshot_of(
        fixture
            .rpc(&mut ws, "snap-linked", RpcCommand::GetStateSnapshot)
            .await,
    );
    assert_eq!(snapshot.projects.len(), 1);
    assert_eq!(
        snapshot.projects[0].root_path,
        linked_root.to_string_lossy(),
        "linked worktree 必须作为自己的项目根登记"
    );
    assert_ne!(
        snapshot.projects[0].root_path,
        fixture.repo.to_string_lossy(),
        "不得把 linked worktree 归到主仓库根"
    );
}

/// 路径身份矩阵（R2 阻断 2）：表驱动，断言「每平台至少 1 条期望同 + 1 条期望异/拒绝」。
///
/// 8.3 短名造不出来时用运行时探测并在 stderr 打印原因，**不用 `#[ignore]` 静默跳过**：
/// 同一张表里「长形式 + verbatim」已经把「同一文件对象的不同写法」覆盖住。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AliasExpect {
    /// 同一文件对象：必须归并到同一行。
    Same,
    /// 不同目录：必须是新行。
    NewRow,
    /// 该平台/该卷上不应存在该写法：必须如实拒绝且零写入。
    Rejected,
}

struct AliasCase {
    label: &'static str,
    path: String,
    expect: AliasExpect,
}

#[tokio::test]
async fn path_identity_alias_matrix_holds_per_platform() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-base", &fixture.repo).await);

    // 第二个真实仓库：为「期望异」提供对照行。
    // 注意顺序：必须先建目录、再取真实路径。macOS 的 `/var` 本身就是符号链接，
    // 对尚不存在的路径 canonicalize 会失败并退回未规范化路径，随后
    // `WorktreeDirectory::open` 会以「含链接祖先」拒绝它（本用例曾在 macOS CI 上因此失败）。
    let other_root = TempDir::new().expect("建立第二仓库父目录");
    let other_dir = other_root.path().join("other-repo");
    std::fs::create_dir_all(&other_dir).expect("建立第二仓库目录");
    let other = fixture_root(&other_dir);
    git_ok(&other, &["init", "--initial-branch=main"]);
    git_ok(&other, &["config", "user.name", "Fixture"]);
    git_ok(&other, &["config", "user.email", "fixture@soxu.invalid"]);
    std::fs::write(other.join("note.txt"), b"other\n").expect("写入第二仓库文件");
    git_ok(&other, &["add", "--", "."]);
    git_ok(&other, &["commit", "-m", "other"]);

    let mut cases = vec![
        AliasCase {
            label: "尾部分隔符",
            path: format!("{}/", fixture.repo.display()),
            expect: AliasExpect::Same,
        },
        AliasCase {
            label: "另一个仓库",
            path: other.to_string_lossy().into_owned(),
            expect: AliasExpect::NewRow,
        },
    ];
    // 大小写别名：不敏感卷上必须同，敏感卷上必须如实拒绝。
    let upper = fixture.repo.to_string_lossy().to_uppercase();
    cases.push(AliasCase {
        label: "大小写别名",
        path: upper.clone(),
        expect: if Path::new(&upper).exists() {
            AliasExpect::Same
        } else {
            AliasExpect::Rejected
        },
    });
    #[cfg(windows)]
    {
        let canonical = std::fs::canonicalize(&fixture.repo).expect("夹具目录可规范化");
        let canonical_text = canonical.to_string_lossy().into_owned();
        let long = canonical_text
            .strip_prefix(r"\\?\")
            .unwrap_or(&canonical_text)
            .to_owned();
        cases.push(AliasCase {
            label: "长形式",
            path: long.clone(),
            expect: AliasExpect::Same,
        });
        cases.push(AliasCase {
            label: "verbatim 前缀",
            path: format!(r"\\?\{long}"),
            expect: AliasExpect::Same,
        });
        match windows_short_path(Path::new(&long)) {
            Some(short) if short != long => cases.push(AliasCase {
                label: "8.3 短名",
                path: short,
                expect: AliasExpect::Same,
            }),
            _ => eprintln!(
                "跳过 8.3 短名矩阵行：当前卷未启用短名（长形式 / verbatim 已覆盖同一文件对象的别名）"
            ),
        }
    }

    let mut same = 0usize;
    let mut different = 0usize;
    let mut rejected = 0usize;
    let mut total = 0usize;
    for case in cases {
        total += 1;
        let response = fixture
            .rpc(
                &mut ws,
                &format!("open-{}", case.label),
                RpcCommand::OpenWorkspace {
                    path: case.path.clone(),
                    label: None,
                },
            )
            .await;
        match case.expect {
            AliasExpect::Same => {
                assert!(
                    response.ok,
                    "{}：必须成功（路径 {}）：{:?}",
                    case.label, case.path, response.error
                );
                let alias = workspace_of(response);
                assert_eq!(
                    alias.workspace_id, opened.workspace_id,
                    "{}：必须归并为同一行（路径 {}）",
                    case.label, case.path
                );
                same += 1;
            }
            AliasExpect::NewRow => {
                let row = workspace_of(response);
                assert_ne!(
                    row.workspace_id, opened.workspace_id,
                    "{}：不同目录必须是新行",
                    case.label
                );
                different += 1;
            }
            AliasExpect::Rejected => {
                let error = error_of(response);
                assert_actionable(&error, ErrorCode::ValidationFailed, case.label);
                rejected += 1;
            }
        }
    }

    assert!(same >= 1, "本平台至少要有 1 条「期望同」的矩阵行");
    assert!(
        different + rejected >= 1,
        "本平台至少要有 1 条「期望异 / 拒绝」的矩阵行"
    );
    let (projects, workspaces) = fixture.counts(&mut ws, "counts-1").await;
    assert_eq!(projects, 1 + different, "只有真不同目录才能新增项目行");
    assert_eq!(workspaces, 1 + different, "只有真不同目录才能新增工作区行");
    // 矩阵中每一行都必须真的被执行且被归类（不得默默丢失一行）。
    assert_eq!(total, same + different + rejected);
}

/// `GetShortPathName` 的等价手段：用 `cmd` 的 `%~sI` 取 8.3 短名。
///
/// 命令写进临时 `.bat` 而不是拼在 `/c` 后面：cmd 不用反斜杠转义引号，
/// 把带引号的 `for` 语句当 argv 传进去会被重新分词（实测会拼出 `F:\"C:\…"` 这种垃圾）。
/// 返回 `None` 表示当前卷未启用短名（或无法取得），由调用方降级并打印原因。
#[cfg(windows)]
fn windows_short_path(path: &Path) -> Option<String> {
    let parent = path.parent()?;
    let script = parent.join("soxu-short-name.bat");
    let body = format!("@for %%I in (\"{}\") do @echo %%~sI\r\n", path.display());
    std::fs::write(&script, body).ok()?;
    let output = std::process::Command::new("cmd")
        .arg("/c")
        .arg(&script)
        .output()
        .ok();
    let _ = std::fs::remove_file(&script);
    let output = output?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// 阻断 2：大小写不敏感卷上的同一文件对象必须共用同一行。
#[tokio::test]
async fn case_alias_spelling_reuses_rows_only_on_insensitive_volumes() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);

    let upper = fixture.repo.to_string_lossy().to_uppercase();
    let response = fixture
        .rpc(
            &mut ws,
            "open-upper",
            RpcCommand::OpenWorkspace {
                path: upper,
                label: None,
            },
        )
        .await;

    if cfg!(any(windows, target_os = "macos")) {
        let second = workspace_of(response);
        assert_eq!(
            second.workspace_id, opened.workspace_id,
            "大小写别名必须共用同一工作区 id"
        );
        assert_eq!(second.project_id, opened.project_id);
        assert_eq!(
            fixture.counts(&mut ws, "counts-1").await,
            (1, 1),
            "别名不得新建行"
        );
    } else {
        // 大小写敏感卷上它是另一个不存在的目录：必须拒绝且不写入任何行。
        let error = error_of(response);
        assert_actionable(&error, ErrorCode::ValidationFailed, "大小写敏感卷别名");
        assert_eq!(fixture.counts(&mut ws, "counts-1").await, (1, 1));
    }
}

/// 验收 3a/3b：非 Git 目录与相对路径各自给出可执行错误。
#[tokio::test]
async fn non_git_and_relative_paths_are_rejected() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    let plain = TempDir::new().expect("建立非 Git 目录");
    let plain_root = fixture_root(plain.path());
    let error = error_of(fixture.open(&mut ws, "bad-non-git", &plain_root).await);
    assert_actionable(&error, ErrorCode::ValidationFailed, "非 Git 目录");
    assert!(
        error.summary_zh.contains("Git 仓库"),
        "摘要必须点明不是 Git 仓库：{}",
        error.summary_zh
    );

    let error = error_of(
        fixture
            .rpc(
                &mut ws,
                "bad-relative",
                RpcCommand::OpenWorkspace {
                    path: "repo".to_owned(),
                    label: None,
                },
            )
            .await,
    );
    assert_actionable(&error, ErrorCode::ValidationFailed, "相对路径");
    assert!(
        error.remediation_zh.contains("绝对路径"),
        "修复建议必须要求绝对路径：{}",
        error.remediation_zh
    );

    // 含 `..` 的非规范路径同样必须被拒（目录链校验不接受 ParentDir 组件）。
    let escaped = fixture.repo.join("..").join("repo");
    let error = error_of(fixture.open(&mut ws, "bad-parentdir", &escaped).await);
    assert_actionable(&error, ErrorCode::ValidationFailed, "非规范路径");

    assert_eq!(
        fixture.counts(&mut ws, "counts-1").await,
        (0, 0),
        "所有拒绝都不得写入任何行"
    );
}

/// 验收 3c：不可读取 / 不存在的路径给出可执行错误而不是 panic。
#[tokio::test]
async fn unreadable_paths_are_rejected() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    let missing = fixture.repo.join("does-not-exist");
    let error = error_of(fixture.open(&mut ws, "bad-missing", &missing).await);
    assert_actionable(&error, ErrorCode::ValidationFailed, "不存在的路径");
    assert_eq!(
        fixture.counts(&mut ws, "counts-1").await,
        (0, 0),
        "拒绝路径不得写入任何行"
    );

    // 权限被剥夺的目录：仅 Unix 可稳定构造（Windows ACL 夹具不适合作回归）。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = TempDir::new().expect("建立权限夹具目录");
        let nested = fixture_root(locked.path()).join("locked-repo");
        std::fs::create_dir_all(&nested).expect("建立子目录");
        git_ok(&nested, &["init", "--initial-branch=main"]);
        std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o000))
            .expect("剥夺目录权限");
        let outcome = fixture.open(&mut ws, "bad-permission", &nested).await;
        std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o700))
            .expect("恢复目录权限");
        let error = error_of(outcome);
        assert_actionable(&error, ErrorCode::ValidationFailed, "无权限路径");
    }
}

/// 验收 3d：符号链接祖先必须被拒。宿主机不允许创建符号链接时显式跳过该子断言。
#[tokio::test]
async fn symlink_ancestor_is_rejected_when_supported() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    let link_root = TempDir::new().expect("建立链接夹具目录");
    let link = fixture_root(link_root.path()).join("repo-link");
    if !try_symlink_dir(&fixture.repo, &link) {
        eprintln!("跳过符号链接用例：当前宿主不允许创建符号链接");
        return;
    }

    let error = error_of(fixture.open(&mut ws, "bad-symlink", &link).await);
    assert_actionable(&error, ErrorCode::ValidationFailed, "符号链接祖先");
    assert!(
        error.remediation_zh.contains("符号链接"),
        "修复建议必须点明符号链接：{}",
        error.remediation_zh
    );
    assert_eq!(fixture.counts(&mut ws, "counts-1").await, (0, 0));
}

/// 验收 4：已归档工作区重新打开 → `archived = false` 且 id 不变。
#[tokio::test]
async fn reopening_archived_workspace_revives_it_without_new_id() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);
    let mut archived = opened.clone();
    archived.archived = true;
    archived.bucket = soxu_protocol::WorkspaceBucket::Attention;
    fixture
        .state
        .upsert_workspace(archived)
        .expect("夹具把工作区置为归档");
    let snapshot = snapshot_of(
        fixture
            .rpc(&mut ws, "snap-1", RpcCommand::GetStateSnapshot)
            .await,
    );
    assert!(
        snapshot
            .workspaces
            .iter()
            .any(|workspace| workspace.archived),
        "夹具必须先形成已归档状态"
    );

    let revived = workspace_of(fixture.open(&mut ws, "open-2", &fixture.repo).await);
    assert_eq!(
        revived.workspace_id, opened.workspace_id,
        "重新打开不得换 id"
    );
    assert!(!revived.archived, "重新打开必须清掉归档标记");
    // 重新打开不重置既有注意力桶（bucket 归会话状态机管辖）。
    assert_eq!(revived.bucket, soxu_protocol::WorkspaceBucket::Attention);
    assert_eq!(fixture.counts(&mut ws, "counts-1").await, (1, 1));
}

/// 验收 5：`ForgetWorkspace` 删行；项目无子项时一并清理；重复移除回 `NotFound`。
#[tokio::test]
async fn forget_workspace_removes_rows_and_reports_not_found() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);
    assert_eq!(fixture.counts(&mut ws, "counts-1").await, (1, 1));

    let response = fixture
        .rpc(
            &mut ws,
            "forget-1",
            RpcCommand::ForgetWorkspace {
                workspace_id: opened.workspace_id.clone(),
            },
        )
        .await;
    assert!(response.ok, "移除必须成功：{response:?}");
    assert!(matches!(response.result, Some(RpcResultData::Ack)));
    assert_eq!(
        fixture.counts(&mut ws, "counts-2").await,
        (0, 0),
        "项目无子项时必须一并清理"
    );

    let error = error_of(
        fixture
            .rpc(
                &mut ws,
                "forget-2",
                RpcCommand::ForgetWorkspace {
                    workspace_id: opened.workspace_id,
                },
            )
            .await,
    );
    assert_actionable(&error, ErrorCode::NotFound, "重复移除");
}

/// 验收 6：能力位未声明时 fail-closed；旧客户端视图忽略新能力位。
#[tokio::test]
async fn capability_gate_is_fail_closed_and_legacy_clients_ignore_the_new_bit() {
    // 未声明 `workspace_registry`：两个命令都必须回 `Unsupported`。
    let disabled = RegistryFixture::new(Vec::new()).await;
    let mut ws = disabled.connect().await;
    for (request_id, command) in [
        (
            "gate-open",
            RpcCommand::OpenWorkspace {
                path: disabled.repo.to_string_lossy().into_owned(),
                label: None,
            },
        ),
        (
            "gate-forget",
            RpcCommand::ForgetWorkspace {
                workspace_id: "workspace:whatever".to_owned(),
            },
        ),
    ] {
        let error = error_of(disabled.rpc(&mut ws, request_id, command).await);
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert!(
            error.summary_zh.contains("workspace_registry"),
            "摘要必须点明缺失的能力位：{}",
            error.summary_zh
        );
        assert_eq!(error.diagnostic_detail.as_deref(), Some("declared=[]"));
    }
    assert_eq!(
        disabled.counts(&mut ws, "counts-1").await,
        (0, 0),
        "被门控拒绝的请求不得写入任何行"
    );

    // 旧客户端只声明既有四项：新能力位仍关闭，且没有任何未知令牌。
    let legacy = DaemonFeatureSet::from_features([
        DaemonFeature::ManagedScripts,
        DaemonFeature::Schedules,
        DaemonFeature::Heartbeats,
        DaemonFeature::ControlledPty,
    ]);
    assert!(!legacy.is_enabled(DaemonFeature::WorkspaceRegistry));
    assert!(legacy.unknown_tokens().is_empty());

    // 旧客户端读到含新令牌的能力声明时不报错：未知语义只保留原文、不参与判定。
    let mixed: DaemonFeatureSet = serde_json::from_str(
        r#"{"declared":["managed_scripts","workspace_registry","future_capability"]}"#,
    )
    .expect("含新令牌的能力声明必须可解析");
    assert!(mixed.is_enabled(DaemonFeature::ManagedScripts));
    assert_eq!(mixed.unknown_tokens(), vec!["future_capability"]);

    // 只读快照的老客户端看到含新工作区的快照也必须能完整解析并驱动列表。
    let registry = RegistryFixture::new(enabled()).await;
    let mut ws = registry.connect().await;
    let opened = workspace_of(registry.open(&mut ws, "open-1", &registry.repo).await);
    let snapshot = snapshot_of(
        registry
            .rpc(&mut ws, "snap-1", RpcCommand::GetStateSnapshot)
            .await,
    );
    assert_eq!(snapshot.workspaces.len(), 1);
    assert_eq!(snapshot.workspaces[0].workspace_id, opened.workspace_id);
    // 快照形状不因新能力位增加任何字段：逐字段往返一致。
    let encoded = serde_json::to_string(&snapshot).expect("序列化快照");
    let decoded: StateSnapshot = serde_json::from_str(&encoded).expect("反序列化快照");
    assert_eq!(decoded, snapshot);
}

// ---------------------------------------------------------------------------
// R1 阻断 1：事务与事件一致（顺序、故障注入回滚、并发、重启）
// ---------------------------------------------------------------------------

/// 打开工作区必须把「工作区 + 项目」两条事件写在同一事务里，且顺序稳定。
#[tokio::test]
async fn open_writes_rows_and_ordered_events_in_one_transaction() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    assert_eq!(
        fixture.state.latest_seq().expect("读取事件头"),
        0,
        "空数据目录不得有历史事件"
    );

    workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);

    let RpcResultData::Events { events, .. } =
        fixture.state.catch_up_events(0, 10).expect("读取事件页")
    else {
        panic!("期望事件页结果");
    };
    let kinds: Vec<&str> = events
        .iter()
        .map(|envelope| match envelope.payload {
            DaemonEvent::WorkspaceUpdated(_) => "workspace_updated",
            DaemonEvent::ProjectUpdated(_) => "project_updated",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        vec!["workspace_updated", "project_updated"],
        "打开工作区的事件集合与顺序必须稳定"
    );
    assert!(
        events.windows(2).all(|pair| pair[0].seq < pair[1].seq),
        "同一事务内的事件序号必须严格递增"
    );
    assert_eq!(
        fixture.state.latest_seq().expect("读取事件头"),
        events.last().expect("至少一条事件").seq,
        "事件头必须等于最后一条已提交事件"
    );
}

/// 故障注入：行已写入、事件未写入时必须整体回滚（行与事件头都不前进）。
#[tokio::test]
async fn injected_commit_failure_rolls_back_rows_and_events() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;

    fixture.state.inject_registry_commit_failure(true);
    let error = error_of(fixture.open(&mut ws, "open-injected", &fixture.repo).await);
    assert_actionable(&error, ErrorCode::InternalError, "注入的提交故障");
    assert_eq!(
        fixture.counts(&mut ws, "counts-1").await,
        (0, 0),
        "回滚后不得留下任何项目或工作区行"
    );
    assert_eq!(
        fixture.state.latest_seq().expect("读取事件头"),
        0,
        "回滚后不得下发任何事件"
    );

    fixture.state.inject_registry_commit_failure(false);
    let opened = workspace_of(fixture.open(&mut ws, "open-retry", &fixture.repo).await);
    assert!(opened.workspace_id.starts_with("workspace:"));
    assert_eq!(fixture.counts(&mut ws, "counts-2").await, (1, 1));
}

/// 重启后行集合与事件头保持不变：客户端不会重复消费已提交事件。
#[tokio::test]
async fn restart_preserves_rows_and_event_head() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);
    let head = fixture.state.latest_seq().expect("读取事件头");
    assert!(head > 0);

    let reopened = DaemonState::open(Some(&fixture.data), "http://127.0.0.1:0", false)
        .expect("重开同一数据目录");
    let snapshot = reopened.snapshot().expect("重启后读快照");
    assert_eq!(snapshot.projects.len(), 1, "重启后项目行不得丢失或重建");
    assert_eq!(snapshot.workspaces.len(), 1, "重启后工作区行不得丢失或重建");
    assert_eq!(snapshot.workspaces[0].workspace_id, opened.workspace_id);
    assert_eq!(
        reopened.latest_seq().expect("重启后读取事件头"),
        head,
        "重启不得改变事件头"
    );
}

/// 并发打开同一仓库：只能留一行，且快照从不出现「有工作区无项目」的撕裂状态。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_open_keeps_one_row_and_consistent_snapshots() {
    let fixture = RegistryFixture::new(enabled()).await;
    let addr = fixture.addr;
    let mut handles = Vec::new();
    for index in 0..4u32 {
        let repo = fixture.repo.clone();
        handles.push(tokio::spawn(async move {
            let (mut ws, _) = connect_ws(
                addr,
                ClientHello {
                    client_kind: ClientKind::Desktop,
                    client_version: "0.1.0".to_owned(),
                    protocol_version: soxu_protocol::PROTOCOL_VERSION,
                    after_seq: None,
                    device_id: None,
                },
            )
            .await;
            let response = rpc_via_ws(
                &mut ws,
                &format!("open-{index}"),
                RpcCommand::OpenWorkspace {
                    path: repo.to_string_lossy().into_owned(),
                    label: None,
                },
            )
            .await;
            assert!(response.ok, "并发打开必须成功：{response:?}");
            for round in 0..4u32 {
                let snapshot = snapshot_of(
                    rpc_via_ws(
                        &mut ws,
                        &format!("snap-{index}-{round}"),
                        RpcCommand::GetStateSnapshot,
                    )
                    .await,
                );
                assert!(
                    snapshot.workspaces.len() <= snapshot.projects.len(),
                    "快照撕裂：工作区 {} 多于项目 {}",
                    snapshot.workspaces.len(),
                    snapshot.projects.len()
                );
            }
        }));
    }
    for handle in handles {
        handle.await.expect("并发任务不得 panic");
    }

    let mut ws = fixture.connect().await;
    assert_eq!(
        fixture.counts(&mut ws, "counts-1").await,
        (1, 1),
        "并发打开同一路径不得产生重复行"
    );
    let snapshot = snapshot_of(
        fixture
            .rpc(&mut ws, "snap-final", RpcCommand::GetStateSnapshot)
            .await,
    );
    assert_eq!(snapshot.projects[0].workspace_count, 1);
}

// ---------------------------------------------------------------------------
// R1 阻断 6：仍挂活动对象时移除必须显式拒绝
// ---------------------------------------------------------------------------

/// 活动终端未关闭时，`ForgetWorkspace` 必须拒绝且不删行、不发注册表变更事件。
#[tokio::test]
async fn forget_is_refused_while_a_terminal_is_live() {
    let fixture = RegistryFixture::new(vec![
        DaemonFeature::WorkspaceRegistry,
        DaemonFeature::ControlledPty,
    ])
    .await;
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);

    let response = fixture
        .rpc(
            &mut ws,
            "pty-open",
            RpcCommand::OpenPty(OpenPtyRequest {
                workspace_id: opened.workspace_id.clone(),
                size: PtySize::new(80, 24).expect("合法尺寸"),
                workdir: PtyWorkdirPolicy::WorkspaceRoot,
                env_policy: soxu_protocol::PtyEnvPolicy::default(),
            }),
        )
        .await;
    let pty_id = match response.result {
        Some(RpcResultData::ControlledPty(PtyCommandResult::Opened(opened_pty))) => {
            opened_pty.session.pty_id
        }
        other => panic!("期望终端已打开，实际 {other:?}"),
    };

    let head = fixture.state.latest_seq().expect("读取事件头");
    // 确定性制造一条正常终端事件，避免回归依赖 shell 提示符的异步到达时机。
    let resized = fixture
        .rpc(
            &mut ws,
            "pty-resize",
            RpcCommand::ResizePty(ResizePtyRequest {
                pty_id: pty_id.clone(),
                size: PtySize::new(100, 30).expect("合法尺寸"),
            }),
        )
        .await;
    assert!(resized.ok, "活动终端必须能调整尺寸：{resized:?}");
    let error = error_of(
        fixture
            .rpc(
                &mut ws,
                "forget-live",
                RpcCommand::ForgetWorkspace {
                    workspace_id: opened.workspace_id.clone(),
                },
            )
            .await,
    );
    assert_actionable(&error, ErrorCode::Conflict, "活动终端");
    assert!(
        error.summary_zh.contains("活动终端"),
        "摘要必须点明活动终端：{}",
        error.summary_zh
    );
    assert_eq!(
        fixture.counts(&mut ws, "counts-1").await,
        (1, 1),
        "拒绝时不得删除任何行"
    );
    // 终端输出可独立推进事件头。检查固定区间内的所有事件，不能因分页漏过注册表变更。
    let end = fixture.state.latest_seq().expect("拒绝后的事件头");
    assert!(end > head, "夹具必须产生正常的终端事件");
    let mut cursor = head;
    while cursor < end {
        let RpcResultData::Events {
            events, truncated, ..
        } = fixture
            .state
            .catch_up_events(cursor, 64)
            .expect("读取拒绝期间的事件页")
        else {
            panic!("期望事件页结果");
        };
        assert!(!truncated && !events.is_empty(), "事件区间必须完整可读");
        for event in events {
            assert_eq!(event.seq, cursor + 1, "不得漏检事件");
            assert!(
                matches!(event.payload, DaemonEvent::PtyActivity(_)),
                "拒绝时只能出现独立的终端活动事件：{:?}",
                event.payload
            );
            cursor = event.seq;
            if cursor == end {
                break;
            }
        }
    }

    fixture
        .rpc(
            &mut ws,
            "pty-close",
            RpcCommand::ClosePty(ClosePtyRequest {
                pty_id,
                reason: PtyCloseReason::ClientRequest,
            }),
        )
        .await;
    // 会话摘表是异步收尾：在有界窗口内重试，而不是假定一次就绪。
    let mut removed = None;
    for attempt in 0..20u32 {
        let response = fixture
            .rpc(
                &mut ws,
                &format!("forget-{attempt}"),
                RpcCommand::ForgetWorkspace {
                    workspace_id: opened.workspace_id.clone(),
                },
            )
            .await;
        if response.ok {
            removed = Some(response);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(removed.is_some(), "终端关闭后必须能移除工作区");
    assert_eq!(fixture.counts(&mut ws, "counts-2").await, (0, 0));
}

// ---------------------------------------------------------------------------
// R2 阻断 5：会话阻断口径的「拒绝面 + 允许面」
// ---------------------------------------------------------------------------

fn workspace_session(
    session_id: &str,
    workspace_id: &str,
    lifecycle: TurnLifecycleState,
    archived: bool,
) -> soxu_protocol::SessionSummary {
    soxu_protocol::SessionSummary {
        session_id: session_id.to_owned(),
        target: soxu_protocol::SessionTarget::Workspace {
            workspace_id: workspace_id.to_owned(),
        },
        title: "夹具会话".to_owned(),
        agent_id: "codex".to_owned(),
        model_id: "codex-default".to_owned(),
        thinking: None,
        permission: soxu_protocol::PermissionLevel::Ask,
        lifecycle,
        bucket: soxu_protocol::WorkspaceBucket::Done,
        archived,
        native_session_id: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    }
}

/// 拒绝面：进行中的会话必须阻断移除，且零行变更、零事件。
#[tokio::test]
async fn forget_is_refused_while_a_session_is_running() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);
    fixture
        .state
        .upsert_session(workspace_session(
            "session:running",
            &opened.workspace_id,
            TurnLifecycleState::Running,
            false,
        ))
        .expect("写入进行中会话");

    let head = fixture.state.latest_seq().expect("读取事件头");
    let error = error_of(
        fixture
            .rpc(
                &mut ws,
                "forget-running",
                RpcCommand::ForgetWorkspace {
                    workspace_id: opened.workspace_id.clone(),
                },
            )
            .await,
    );
    assert_actionable(&error, ErrorCode::Conflict, "进行中的会话");
    assert!(
        error.summary_zh.contains("会话"),
        "摘要必须点明会话：{}",
        error.summary_zh
    );
    assert_eq!(fixture.counts(&mut ws, "counts-1").await, (1, 1));
    assert_eq!(fixture.state.latest_seq().expect("事件头"), head);
}

/// B5：ForgetWorkspace 注册事务直接广播的快照也必须移除原生会话 ID，
/// 同时 SQLite 内部续接 ID 原样保留。
#[tokio::test]
async fn forget_workspace_broadcast_redacts_live_native_session_id_and_keeps_resume_id() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);
    let native_id = "ccddeeff-1234-4234-8234-aabbccddeeff";
    let mut session = workspace_session(
        "session:archived-private",
        &opened.workspace_id,
        TurnLifecycleState::Running,
        true,
    );
    session.native_session_id = Some(native_id.to_owned());
    fixture
        .state
        .upsert_session(session.clone())
        .expect("写入已归档原生会话");
    let (mut live, _hello) = connect_ws(
        fixture.addr,
        ClientHello {
            client_kind: ClientKind::Desktop,
            client_version: "0.1.0".to_owned(),
            protocol_version: soxu_protocol::PROTOCOL_VERSION,
            after_seq: Some(fixture.state.latest_seq().expect("读取事件头")),
            device_id: None,
        },
    )
    .await;
    let response = fixture
        .rpc(
            &mut live,
            "forget-private",
            RpcCommand::ForgetWorkspace {
                workspace_id: opened.workspace_id.clone(),
            },
        )
        .await;
    assert!(response.ok, "移除必须成功：{response:?}");
    let raw = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let text = next_text_frame(&mut live).await;
            if serde_json::from_str::<EventEnvelope<DaemonEvent>>(&text)
                .is_ok_and(|event| matches!(event.payload, DaemonEvent::SnapshotSynced(_)))
            {
                return text;
            }
        }
    })
    .await
    .expect("必须收到 ForgetWorkspace 广播的实时快照");
    assert!(
        !raw.contains(native_id),
        "实时广播不得泄漏原生会话 ID：{raw}"
    );
    let envelope: EventEnvelope<DaemonEvent> = serde_json::from_str(&raw).expect("解码实时快照");
    let DaemonEvent::SnapshotSynced(snapshot) = envelope.payload else {
        unreachable!("已筛选快照事件");
    };
    assert_eq!(snapshot.sessions.len(), 1);
    assert!(
        snapshot.sessions[0].native_session_id.is_none(),
        "外部快照必须清空原生会话 ID"
    );
    let stored = soxu_daemon::SqliteStore::open(&fixture.data.join("soxu-daemon.db"))
        .expect("重开持久库")
        .get_session(&session.session_id)
        .expect("读取内部会话")
        .expect("已归档会话保留");
    assert_eq!(
        stored.native_session_id.as_deref(),
        Some(native_id),
        "SQLite 内部续接 ID 必须保留"
    );
}

/// 允许面：已归档会话不再阻断移除——证明收窄口径后**真的能删**，
/// 而不是把「不可用」藏进拒绝里；会话记录仍保留（不级联删除，留审计）。
#[tokio::test]
async fn forget_after_archived_session_succeeds() {
    let fixture = RegistryFixture::new(enabled()).await;
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);
    fixture
        .state
        .upsert_session(workspace_session(
            "session:archived",
            &opened.workspace_id,
            TurnLifecycleState::Running,
            true,
        ))
        .expect("写入已归档会话");

    let response = fixture
        .rpc(
            &mut ws,
            "forget-archived",
            RpcCommand::ForgetWorkspace {
                workspace_id: opened.workspace_id.clone(),
            },
        )
        .await;
    assert!(response.ok, "已归档会话不得阻断移除：{response:?}");
    assert_eq!(fixture.counts(&mut ws, "counts-1").await, (0, 0));

    // 会话行保留（审计），只是不再占用注册行的归属。
    let snapshot = snapshot_of(
        fixture
            .rpc(&mut ws, "snap-1", RpcCommand::GetStateSnapshot)
            .await,
    );
    assert_eq!(snapshot.sessions.len(), 1, "会话记录必须保留（不级联删除）");
    assert_eq!(snapshot.workspaces.len(), 0, "注册行必须真的被移除");
}

// ---------------------------------------------------------------------------
// R2 阻断 1：锁序与并发混合（打开 + 移除 + 脚本运行中移除）
// ---------------------------------------------------------------------------

/// 受控子进程桩：用测试二进制自身跑一个慢用例，不依赖宿主预装的 python/node。
#[test]
#[ignore = "仅供受管脚本用例作为子进程桩"]
fn slow_script_stub() {
    std::thread::sleep(std::time::Duration::from_secs(3));
}

fn stub_arguments(helper: &str) -> Vec<String> {
    vec![
        "--exact".to_owned(),
        helper.to_owned(),
        "--ignored".to_owned(),
        "--nocapture".to_owned(),
    ]
}

fn program_is_acceptable(path: &Path) -> bool {
    path.to_str().is_some_and(|text| {
        !text.contains(' ')
            && !text
                .chars()
                .any(|ch| matches!(ch, '&' | '|' | ';' | '<' | '>' | '"' | '\'' | '`' | '$'))
    })
}

fn stub_program() -> String {
    let current = std::env::current_exe().expect("当前测试二进制路径");
    if program_is_acceptable(&current) {
        return current.to_string_lossy().into_owned();
    }
    let fallback_dir = std::env::temp_dir().join("soxu-322-stub");
    std::fs::create_dir_all(&fallback_dir).expect("创建桩目录");
    let target = fallback_dir.join(if cfg!(windows) {
        "soxu-322-stub.exe"
    } else {
        "soxu-322-stub"
    });
    std::fs::copy(&current, &target).expect("复制桩二进制");
    assert!(
        program_is_acceptable(&target),
        "受控桩路径仍不满足协议对 program 的约束：{}",
        target.display()
    );
    target.to_string_lossy().into_owned()
}

/// 写一份只含慢脚本的 `paseo.json`。
fn write_slow_script_manifest(root: &Path) {
    let entry = serde_json::json!({
        "script_id": "slow",
        "display_name": "慢脚本",
        "program": stub_program(),
        "argument_policy": {
            "fixed_arguments": stub_arguments("slow_script_stub"),
            "accepts_user_arguments": false,
            "max_user_arguments": 0,
            "max_user_argument_bytes": 4096
        },
        "workdir": { "kind": "workspace_root" },
        "risk": "low"
    });
    let raw = serde_json::json!({ "scripts": [entry] });
    std::fs::write(
        root.join("paseo.json"),
        serde_json::to_vec_pretty(&raw).expect("清单序列化"),
    )
    .expect("写入清单");
}

/// R2 阻断 1：脚本运行期间的「移除 + 重新打开 + 快照」并发混合必须在 5s 内收敛。
///
/// 旧实现会在持有事件顺序锁的事务闭包里取脚本生命周期锁，与脚本线程的
/// 「lifecycle → order」形成 ABBA。这里用 `Barrier` 让三路同时起跑（最大化交错窗口），
/// 再用 5s 超时兜底：真死锁时超时失败并明确报「疑似锁序死锁」，而不是把 CI 挂死。
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn concurrent_open_and_forget_with_running_script_completes_within_5s() {
    let fixture = std::sync::Arc::new(
        RegistryFixture::new(vec![
            DaemonFeature::WorkspaceRegistry,
            DaemonFeature::ManagedScripts,
        ])
        .await,
    );
    write_slow_script_manifest(&fixture.repo);
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);

    let started = fixture
        .rpc(
            &mut ws,
            "run-slow",
            RpcCommand::RunScript(RunScriptRequest {
                workspace_id: opened.workspace_id.clone(),
                script_id: ScriptId::try_from("slow".to_owned()).expect("脚本标识"),
                user_arguments: ScriptUserArguments::default(),
                idempotency_key: None,
                approval_id: None,
            }),
        )
        .await;
    assert!(started.ok, "慢脚本必须能启动：{started:?}");
    drop(ws);

    // 死锁判据必须能捕获 **std 锁**上的互相等待：`tokio::time::timeout` 只在任务能被
    // 调度时生效，一旦某条线程阻塞在 std `Mutex` 上就永远不会返回。因此这里用真实
    // OS 线程 + `std::sync::mpsc::recv_timeout` 做完成信号，与任务书/文档声明一致。
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let mut joins = Vec::new();
    for lane in 0..3u32 {
        let fixture = std::sync::Arc::clone(&fixture);
        let barrier = std::sync::Arc::clone(&barrier);
        let tx = tx.clone();
        let workspace_id = opened.workspace_id.clone();
        joins.push(std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("构造线程内运行时");
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                runtime.block_on(async move {
                    let mut ws = fixture.connect().await;
                    // 三路同时起跑：这是 ABBA 的触发条件。
                    barrier.wait();
                    for round in 0..5u32 {
                        match lane {
                            0 => {
                                let response = fixture
                                    .rpc(
                                        &mut ws,
                                        &format!("forget-{round}"),
                                        RpcCommand::ForgetWorkspace {
                                            workspace_id: workspace_id.clone(),
                                        },
                                    )
                                    .await;
                                assert!(!response.ok, "运行中的脚本必须阻断移除：{response:?}");
                            }
                            1 => {
                                let _ = workspace_of(
                                    fixture
                                        .open(&mut ws, &format!("reopen-{round}"), &fixture.repo)
                                        .await,
                                );
                            }
                            _ => {
                                let _ = snapshot_of(
                                    fixture
                                        .rpc(
                                            &mut ws,
                                            &format!("snap-{round}"),
                                            RpcCommand::GetStateSnapshot,
                                        )
                                        .await,
                                );
                            }
                        }
                    }
                });
            }));
            let _ = tx.send(match outcome {
                Ok(()) => Ok(()),
                Err(_) => Err(format!("lane {lane} 断言失败")),
            });
        }));
    }
    drop(tx);

    let mut finished = 0usize;
    let mut failures = Vec::new();
    while finished < 3 {
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => finished += 1,
            Ok(Err(reason)) => {
                failures.push(reason);
                finished += 1;
            }
            Err(_) => panic!(
                "疑似锁序死锁：并发 open/forget/snapshot 未在 5s 内完成（已完成 {finished}/3）"
            ),
        }
    }
    for handle in joins {
        handle.join().expect("工作线程不得 panic");
    }
    assert!(failures.is_empty(), "并发轮断言失败：{failures:?}");
}

// ---------------------------------------------------------------------------
// R2 阻断 7：#332 契约接回——无会话工作区也能读 Diff / Files / Scripts
// ---------------------------------------------------------------------------

/// 新登记但**没有会话**的工作区：三个只读入口都能按工作区维度取到结果。
#[tokio::test]
async fn workspace_without_sessions_can_read_diff_files_and_scripts() {
    let fixture = RegistryFixture::new(vec![
        DaemonFeature::WorkspaceRegistry,
        DaemonFeature::WorkspaceDiff,
        DaemonFeature::WorkspaceFileTree,
        DaemonFeature::ManagedScripts,
    ])
    .await;
    let mut ws = fixture.connect().await;
    let opened = workspace_of(fixture.open(&mut ws, "open-1", &fixture.repo).await);

    // Diff：空 session_id 在 Uncommitted / BaseRef 下合法（#332）。
    for base in [
        WorkspaceDiffBase::Uncommitted,
        WorkspaceDiffBase::BaseRef {
            reference: "HEAD".to_owned(),
        },
    ] {
        let response = fixture
            .rpc(
                &mut ws,
                "diff-no-session",
                RpcCommand::GetWorkspaceDiff(WorkspaceDiffRequest {
                    workspace_id: opened.workspace_id.clone(),
                    session_id: String::new(),
                    base,
                    paths: Vec::new(),
                }),
            )
            .await;
        assert!(response.ok, "无会话工作区必须能读 Diff：{response:?}");
        let RpcResultData::WorkspaceDiff(diff) = response.result.expect("必须带结果") else {
            panic!("期望 workspace_diff");
        };
        assert_eq!(diff.session_id, "", "结果必须原样回填空会话");
    }

    // Files：只需要 workspace_id。
    let files = fixture
        .rpc(
            &mut ws,
            "files-no-session",
            RpcCommand::ListWorkspaceFiles(WorkspaceFileTreeRequest {
                workspace_id: opened.workspace_id.clone(),
                directory_prefix: None,
                max_entries: None,
                max_depth: None,
                include_ignored: false,
                include_untracked: true,
            }),
        )
        .await;
    assert!(files.ok, "无会话工作区必须能读文件清单：{files:?}");

    // Scripts：未声明清单时给空清单而不是拒绝。
    let scripts = fixture
        .rpc(
            &mut ws,
            "scripts-no-session",
            RpcCommand::ListScripts(ListScriptsRequest {
                workspace_id: opened.workspace_id.clone(),
            }),
        )
        .await;
    assert!(scripts.ok, "无会话工作区必须能读脚本清单：{scripts:?}");
    let RpcResultData::ManagedScript(ScriptCommandResult::Listed(listing)) =
        scripts.result.expect("必须带结果")
    else {
        panic!("期望脚本清单");
    };
    assert!(listing.scripts.is_empty(), "未声明脚本时清单应为空");
}

// ---------------------------------------------------------------------------
// 文件系统与 WS 帮助函数
// ---------------------------------------------------------------------------

/// 读取磁盘上的当前分支名（与守护进程读取口径一致：`.git/HEAD` 的 `ref:` 行）。
fn read_branch_from_disk(repo: &Path) -> String {
    let raw = std::fs::read_to_string(repo.join(".git").join("HEAD")).expect("读取夹具 HEAD");
    let head = raw.trim();
    head.strip_prefix("ref:")
        .map(str::trim)
        .and_then(|reference| reference.strip_prefix("refs/heads/"))
        .expect("夹具 HEAD 必须指向分支")
        .to_owned()
}

/// 主目录字符串（用于断言展示路径不含真实用户名）。
fn temp_root_string() -> String {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn try_symlink_dir(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(target, link).is_ok()
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (target, link);
        false
    }
}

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

fn git_program() -> PathBuf {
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
