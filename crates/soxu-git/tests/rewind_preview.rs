#![cfg(any(target_os = "linux", windows))]

//! Rewind 预览与授权票据的良性夹具验收：真实 Git 仓库里的逐路径预览、摘要绑定、
//! 授权矩阵与阻断，并且每一步都断言 HEAD、主 index、工作树与私有 ref 前后不变。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, TimeDelta, Utc};
use soxu_git::{
    CheckpointOptions, CheckpointPolicy, CheckpointRecord, CheckpointScope, GitProbe,
    RewindBlockerCode, RewindChangeKind, RewindConsumption, RewindError, RewindOptions,
    RewindPathPreview, RewindPlan, RewindPolicy, RewindPreviewRequest, RewindStage,
    RewindTargetAction, RewindWorktreeTarget, SafetyOptions, SafetySnapshotRecord,
    rewind_plan_digest, verify_rewind_approval,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
    state: PathBuf,
    scope: CheckpointScope,
}

impl Fixture {
    fn new(object_format: &str) -> Self {
        let base = fs::canonicalize(std::env::temp_dir()).expect("临时目录");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("时钟")
            .as_nanos();
        let dir = base.join(format!(
            "soxu-rewind-preview-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("夹具目录");
        let root = dir.join("worktree");
        let state = dir.join("state");
        fs::create_dir(&root).expect("工作树目录");
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&state)
                .expect("独占应用状态目录");
        }
        #[cfg(windows)]
        fs::create_dir(&state).expect("独占应用状态目录");
        git(
            &root,
            &[
                "init",
                "--initial-branch=main",
                "--object-format",
                object_format,
            ],
        );
        git(&root, &["config", "user.name", "Fixture"]);
        git(&root, &["config", "user.email", "fixture@soxu.invalid"]);
        git(&root, &["config", "core.autocrlf", "false"]);
        Self {
            dir,
            root,
            state,
            scope: CheckpointScope::new(),
        }
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        fs::write(self.root.join(path), content).expect("写入夹具");
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.root.join(path)).expect("删除夹具路径");
    }

    fn stage(&self, path: &str) {
        git(&self.root, &["add", "--", path]);
    }

    fn commit(&self, message: &str) {
        git(&self.root, &["add", "--", "."]);
        git(&self.root, &["commit", "-m", message]);
    }

    fn checkpoint_options(&self) -> CheckpointOptions {
        CheckpointOptions {
            state_directory: self.state.clone(),
            scope: self.scope.clone(),
            turn_index: 1,
            policy: CheckpointPolicy::default(),
        }
    }

    fn safety_options(&self) -> SafetyOptions {
        SafetyOptions::new(self.state.clone(), self.scope.clone())
    }

    fn rewind_options(&self) -> RewindOptions {
        RewindOptions::new(self.state.clone())
    }

    fn request(&self, actions: Vec<RewindTargetAction>) -> RewindPreviewRequest {
        RewindPreviewRequest {
            workspace_id: self.scope.workspace_id().to_owned(),
            session_id: self.scope.session_id().to_owned(),
            actions,
        }
    }

    /// 仓库可观察状态：HEAD 引用、主 index 字节、工作树文件、私有 ref 与状态清单。
    fn observe(&self) -> Observed {
        let mut worktree = BTreeMap::new();
        for entry in fs::read_dir(&self.root).expect("列举工作树") {
            let entry = entry.expect("工作树条目");
            if entry.file_name() == ".git" {
                continue;
            }
            if entry.path().is_file() {
                worktree.insert(
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::read(entry.path()).expect("读取工作树文件"),
                );
            }
        }
        Observed {
            head: fs::read(self.root.join(".git/HEAD")).expect("观测 HEAD"),
            index: fs::read(self.root.join(".git/index")).expect("观测主 index"),
            worktree,
            refs: git(
                &self.root,
                &[
                    "for-each-ref",
                    "--format=%(refname) %(objectname)",
                    "refs/soxu",
                ],
            ),
            status: git(
                &self.root,
                &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
            ),
        }
    }

    /// 目标树里某路径的 blob OID；不存在时返回 `None`。
    fn tree_oid(&self, tree: &str, path: &str) -> Option<String> {
        let out = command(
            &self.root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{tree}:{path}"),
            ],
        );
        if !out.status.success() {
            return None;
        }
        Some(
            String::from_utf8(out.stdout)
                .expect("OID")
                .trim_end()
                .to_owned(),
        )
    }

    fn blob_of(&self, bytes: &[u8]) -> String {
        let mut cmd = base_command(&self.root);
        cmd.args(["hash-object", "--stdin"]);
        cmd.stdin(std::process::Stdio::piped());
        cmd.stdout(std::process::Stdio::piped());
        let mut child = cmd.spawn().expect("hash-object");
        {
            use std::io::Write;
            child
                .stdin
                .take()
                .expect("stdin")
                .write_all(bytes)
                .expect("写入 stdin");
        }
        let out = child.wait_with_output().expect("hash-object 输出");
        assert!(out.status.success(), "hash-object 失败");
        String::from_utf8(out.stdout)
            .expect("OID")
            .trim_end()
            .to_owned()
    }

    fn path_preview<'a>(
        &self,
        previews: &'a [RewindPathPreview],
        path: &str,
    ) -> Option<&'a RewindPathPreview> {
        previews.iter().find(|item| item.path == path.as_bytes())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Observed {
    head: Vec<u8>,
    index: Vec<u8>,
    worktree: BTreeMap<String, Vec<u8>>,
    refs: Vec<u8>,
    status: Vec<u8>,
}

fn base_command(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(root);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .arg("-c")
        .arg("maintenance.auto=false")
        .arg("-c")
        .arg("gc.auto=0");
    cmd
}

fn command(root: &Path, args: &[&str]) -> Output {
    base_command(root)
        .args(args)
        .output()
        .expect("运行夹具 Git")
}

fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    let out = command(root, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn probe() -> GitProbe {
    GitProbe::discover().expect("可信 Git")
}

async fn checkpoint(fixture: &Fixture) -> CheckpointRecord {
    probe()
        .capture_checkpoint(&fixture.root, &fixture.checkpoint_options())
        .await
        .expect("捕获 Checkpoint")
}

async fn safety(fixture: &Fixture) -> SafetySnapshotRecord {
    probe()
        .capture_safety_snapshot(&fixture.root, &fixture.safety_options())
        .await
        .expect("捕获 Safety")
}

fn restore_worktree_checkpoint(record: &CheckpointRecord) -> RewindTargetAction {
    RewindTargetAction::RestoreWorktree {
        target: RewindWorktreeTarget::Checkpoint {
            checkpoint_id: record.checkpoint_id.clone(),
        },
    }
}

fn restore_index_safety(record: &SafetySnapshotRecord) -> RewindTargetAction {
    RewindTargetAction::RestoreIndex {
        safety_id: record.operation_id.clone(),
    }
}

/// 暂存、未暂存、删除、新增四类路径的夹具状态。
fn four_kinds(fixture: &Fixture) {
    fixture.write("note.txt", b"base\n");
    fixture.write("gone.txt", b"remove me\n");
    fixture.write("staged.txt", b"base staged\n");
    fixture.commit("base");
    fixture.write("note.txt", b"staged\n");
    fixture.stage("note.txt");
    fixture.write("note.txt", b"live\n");
    fixture.write("added.txt", b"brand new\n");
    fixture.write("untracked.txt", b"untracked\n");
    fixture.remove("gone.txt");
}

#[tokio::test]
async fn previews_four_kinds_and_writes_nothing() {
    let fixture = Fixture::new("sha1");
    four_kinds(&fixture);
    let record = checkpoint(&fixture).await;
    // 捕获之后再编辑：四类恢复效果都必须出现在预览里。
    // Added = 快照里有、现在没有；Deleted = 快照里删了、现在又有。
    fixture.write("note.txt", b"edited after checkpoint\n");
    fixture.write("untracked.txt", b"edited untracked\n");
    fixture.remove("added.txt");
    fixture.write("gone.txt", b"recreated after checkpoint\n");

    let before = fixture.observe();
    let request = fixture.request(vec![restore_worktree_checkpoint(&record)]);
    let plan = probe()
        .preview_rewind(&fixture.root, &request, &fixture.rewind_options())
        .await
        .expect("预览工作树恢复");

    assert!(plan.blockers.is_empty(), "阻断项：{:?}", plan.blockers);
    assert!(
        plan.index_changes.is_empty(),
        "工作树动作不得预览 index 变化"
    );
    assert_eq!(plan.actions.len(), 1);
    assert_eq!(plan.actions[0].paths.len(), plan.worktree_changes.len());

    // 四类路径的 change、当前摘要与目标 OID 与真实 Git 结果一致。
    for (path, expected) in [
        ("note.txt", RewindChangeKind::Replaced),
        ("staged.txt", RewindChangeKind::Unchanged),
        ("gone.txt", RewindChangeKind::Deleted),
        ("added.txt", RewindChangeKind::Added),
        ("untracked.txt", RewindChangeKind::Replaced),
    ] {
        let preview = fixture
            .path_preview(&plan.worktree_changes, path)
            .unwrap_or_else(|| panic!("缺少 {path} 预览"));
        assert_eq!(preview.change, expected, "{path} 的 change");
        assert_eq!(
            preview.target_blob_oid,
            fixture.tree_oid(&record.worktree_tree_oid, path),
            "{path} 的目标 OID"
        );
    }
    let note = fixture
        .path_preview(&plan.worktree_changes, "note.txt")
        .expect("note.txt 预览");
    assert_eq!(
        note.current_content_digest.as_deref(),
        Some(fixture.blob_of(b"edited after checkpoint\n").as_str())
    );
    assert_eq!(
        note.current_bytes,
        b"edited after checkpoint\n".len() as u64
    );
    let gone = fixture
        .path_preview(&plan.worktree_changes, "gone.txt")
        .expect("gone.txt 预览");
    assert_eq!(
        gone.current_content_digest.as_deref(),
        Some(fixture.blob_of(b"recreated after checkpoint\n").as_str())
    );
    assert_eq!(gone.target_blob_oid, None);
    let added = fixture
        .path_preview(&plan.worktree_changes, "added.txt")
        .expect("added.txt 预览");
    assert_eq!(added.current_content_digest, None);
    assert_eq!(added.current_bytes, 0);
    assert!(added.target_blob_oid.is_some());
    assert!(plan.estimated_safety_bytes > 0);

    // 严格只读：HEAD、主 index、工作树、ref 与状态全部不变。
    assert_eq!(fixture.observe(), before, "预览产生了仓库写入");
    assert!(!fixture.root.join(".git/logs/refs/soxu").exists());
    // 预览不得在应用状态目录里留下占位 index 或其他文件（锁文件属于捕获阶段）。
    let leftovers = fs::read_dir(&fixture.state)
        .expect("列举状态目录")
        .map(|entry| {
            entry
                .expect("状态条目")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name != &record.checkpoint_id && !name.ends_with(".lock"))
        .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "预览在状态目录留下了额外文件：{leftovers:?}"
    );
}

#[tokio::test]
async fn restore_index_only_previews_index_side() {
    let fixture = Fixture::new("sha1");
    four_kinds(&fixture);
    let record = safety(&fixture).await;
    // Safety 之后再次改变暂存内容，index 恢复必须反映这一差异。
    fixture.write("staged.txt", b"restaged\n");
    fixture.stage("staged.txt");

    let before = fixture.observe();
    let request = fixture.request(vec![restore_index_safety(&record)]);
    let plan = probe()
        .preview_rewind(&fixture.root, &request, &fixture.rewind_options())
        .await
        .expect("预览 index 恢复");

    assert!(plan.blockers.is_empty(), "阻断项：{:?}", plan.blockers);
    assert!(
        plan.worktree_changes.is_empty(),
        "index 动作不得预览工作树变化"
    );
    let staged = fixture
        .path_preview(&plan.index_changes, "staged.txt")
        .expect("staged.txt 预览");
    assert_eq!(staged.change, RewindChangeKind::Replaced);
    assert_eq!(
        staged.target_blob_oid,
        fixture.tree_oid(&record.index_tree_oid, "staged.txt")
    );
    assert_eq!(
        staged.current_content_digest.as_deref(),
        Some(fixture.blob_of(b"restaged\n").as_str())
    );
    // 工作树里未暂存的 note.txt 内容不影响 index 侧判定。
    let note = fixture
        .path_preview(&plan.index_changes, "note.txt")
        .expect("note.txt 预览");
    assert_eq!(
        note.target_blob_oid,
        fixture.tree_oid(&record.index_tree_oid, "note.txt")
    );
    assert_eq!(plan.actions[0].paths.len(), plan.index_changes.len());
    assert_eq!(fixture.observe(), before, "index 预览产生了仓库写入");
}

#[tokio::test]
async fn plan_digest_is_reproducible_and_binds_observations() {
    let fixture = Fixture::new("sha1");
    four_kinds(&fixture);
    let record = checkpoint(&fixture).await;
    let request = fixture.request(vec![restore_worktree_checkpoint(&record)]);
    let options = fixture.rewind_options();

    let first = probe()
        .preview_rewind(&fixture.root, &request, &options)
        .await
        .expect("第一次预览");
    let second = probe()
        .preview_rewind(&fixture.root, &request, &options)
        .await
        .expect("第二次预览");
    assert_eq!(
        first.plan_digest, second.plan_digest,
        "未变状态必须复算同一摘要"
    );
    assert_ne!(first.operation_id, second.operation_id);
    assert_eq!(rewind_plan_digest(&first), first.plan_digest);
    assert!(first.expires_at > first.created_at);

    // 改 HEAD：旧计划摘要失效。
    fixture.write("note.txt", b"committed\n");
    fixture.commit("moved head");
    let head_moved = probe()
        .preview_rewind(&fixture.root, &request, &options)
        .await
        .expect("HEAD 变化后的预览");
    assert_ne!(head_moved.plan_digest, first.plan_digest);

    // 改主 index：旧计划摘要同样失效。
    fixture.write("staged.txt", b"index drift\n");
    fixture.stage("staged.txt");
    let index_moved = probe()
        .preview_rewind(&fixture.root, &request, &options)
        .await
        .expect("index 变化后的预览");
    assert_ne!(index_moved.plan_digest, head_moved.plan_digest);

    // 换目标 OID：新 Checkpoint 的摘要与旧的不同。
    let another = checkpoint(&fixture).await;
    let other_request = fixture.request(vec![restore_worktree_checkpoint(&another)]);
    let other = probe()
        .preview_rewind(&fixture.root, &other_request, &options)
        .await
        .expect("另一目标预览");
    assert_ne!(other.plan_digest, index_moved.plan_digest);

    // 改路径集合：对 index 恢复而言，当前 index 与目标树共同界定影响范围，
    // 新增一个暂存路径后旧摘要同样失效。
    let index_record = safety(&fixture).await;
    let index_request = fixture.request(vec![restore_index_safety(&index_record)]);
    let index_before = probe()
        .preview_rewind(&fixture.root, &index_request, &options)
        .await
        .expect("index 预览");
    fixture.write("fresh.txt", b"freshly staged\n");
    fixture.stage("fresh.txt");
    let index_after = probe()
        .preview_rewind(&fixture.root, &index_request, &options)
        .await
        .expect("路径增加后的 index 预览");
    assert_ne!(index_after.plan_digest, index_before.plan_digest);
    assert!(
        index_after
            .actions
            .iter()
            .flat_map(|scope| scope.paths.iter())
            .any(|path| path == b"fresh.txt"),
        "新暂存路径必须进入影响范围"
    );
}

#[tokio::test]
async fn approval_matrix_rejects_every_mismatch_without_writing() {
    let fixture = Fixture::new("sha1");
    four_kinds(&fixture);
    let record = checkpoint(&fixture).await;
    let request = fixture.request(vec![restore_worktree_checkpoint(&record)]);
    let options = fixture.rewind_options();
    let plan = probe()
        .preview_rewind(&fixture.root, &request, &options)
        .await
        .expect("预览");
    assert!(plan.executable());
    let ticket = plan.approve("idem-1").expect("签发票据");
    let now = Utc::now();
    let before = fixture.observe();

    let revalidated = probe()
        .preview_rewind(&fixture.root, &request, &options)
        .await
        .expect("重核预览");
    let approval =
        verify_rewind_approval(&plan, &revalidated, &ticket, &[], now).expect("授权通过");
    assert_eq!(approval.plan_digest, plan.plan_digest);
    assert_eq!(approval.idempotency_key, "idem-1");
    assert_eq!(approval.actions, plan.actions);

    // 动作集合不一致。
    let mut tampered = ticket.clone();
    tampered.approved_actions[0].paths.pop();
    assert!(matches!(
        verify_rewind_approval(&plan, &revalidated, &tampered, &[], now),
        Err(RewindError::ActionMismatch)
    ));

    // 摘要不匹配。
    let mut tampered = ticket.clone();
    tampered.plan_digest = "0".repeat(64);
    assert!(matches!(
        verify_rewind_approval(&plan, &revalidated, &tampered, &[], now),
        Err(RewindError::DigestMismatch)
    ));

    // 过期。
    assert!(matches!(
        verify_rewind_approval(&plan, &revalidated, &ticket, &[], plan.expires_at),
        Err(RewindError::Expired)
    ));

    // 重放。
    let consumed = vec![RewindConsumption {
        operation_id: approval.operation_id.clone(),
        idempotency_key: approval.idempotency_key.clone(),
        approval_digest: approval.approval_digest.clone(),
    }];
    assert!(matches!(
        verify_rewind_approval(&plan, &revalidated, &ticket, &consumed, now),
        Err(RewindError::Replayed)
    ));

    // 四种失败路径都不得产生仓库写入。
    assert_eq!(fixture.observe(), before, "授权校验产生了仓库写入");

    // 状态变化后旧计划与旧票据一起失效，且错误可诊断。
    fixture.write("note.txt", b"drift\n");
    let drifted = probe()
        .preview_rewind(&fixture.root, &request, &options)
        .await
        .expect("漂移后的预览");
    assert!(matches!(
        verify_rewind_approval(&plan, &drifted, &ticket, &[], now),
        Err(RewindError::DigestMismatch)
    ));
    assert_eq!(
        fixture.observe().refs,
        before.refs,
        "授权校验改动了私有 ref"
    );
    assert_eq!(fixture.observe().head, before.head, "授权校验改动了 HEAD");
}

#[tokio::test]
async fn incomplete_snapshot_and_collisions_block_tickets() {
    let fixture = Fixture::new("sha1");
    fixture.write("big.txt", b"0123456789\n");
    fixture.commit("base");
    // 让 Checkpoint 覆盖不完整：单文件预算被压低后 big.txt 只能遗漏。
    let policy = CheckpointPolicy {
        max_text_bytes: 4,
        ..CheckpointPolicy::default()
    };
    let options = CheckpointOptions {
        state_directory: fixture.state.clone(),
        scope: fixture.scope.clone(),
        turn_index: 1,
        policy,
    };
    let incomplete = probe()
        .capture_checkpoint(&fixture.root, &options)
        .await
        .expect("捕获不完整 Checkpoint");
    assert!(!incomplete.coverage.complete);

    let request = fixture.request(vec![restore_worktree_checkpoint(&incomplete)]);
    let plan = probe()
        .preview_rewind(&fixture.root, &request, &fixture.rewind_options())
        .await
        .expect("不完整快照预览");
    assert!(!plan.executable());
    assert!(
        plan.blockers
            .iter()
            .any(|blocker| blocker.code == RewindBlockerCode::IncompleteSnapshot)
    );
    assert!(matches!(
        plan.approve("idem"),
        Err(RewindError::Blocked(blocked)) if !blocked.executable()
    ));
}

#[tokio::test]
async fn ignored_target_collision_blocks_restore() {
    let fixture = Fixture::new("sha1");
    fixture.write("keep.txt", b"tracked\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    // 用 ignored 且未被跟踪的文件占住目标路径：回退会覆盖未备份内容。
    git(&fixture.root, &["rm", "--cached", "--", "keep.txt"]);
    fixture.write(".gitignore", b"keep.txt\n");
    fixture.write("keep.txt", b"ignored replacement\n");

    let request = fixture.request(vec![restore_worktree_checkpoint(&record)]);
    let plan = probe()
        .preview_rewind(&fixture.root, &request, &fixture.rewind_options())
        .await
        .expect("ignored 碰撞预览");
    assert!(!plan.executable(), "ignored 碰撞必须阻断");
    assert!(
        plan.blockers
            .iter()
            .any(|blocker| blocker.code == RewindBlockerCode::IgnoredCollision),
        "阻断项：{:?}",
        plan.blockers
    );
    assert!(matches!(plan.approve("idem"), Err(RewindError::Blocked(_))));
}

#[tokio::test]
async fn over_budget_paths_block_instead_of_skipping() {
    let fixture = Fixture::new("sha1");
    fixture.write("note.txt", b"base\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    fixture.write("note.txt", b"a much longer worktree content\n");

    let mut options = fixture.rewind_options();
    options.policy = RewindPolicy {
        max_file_bytes: 4,
        ..RewindPolicy::default()
    };
    let request = fixture.request(vec![restore_worktree_checkpoint(&record)]);
    let before = fixture.observe();
    let plan = probe()
        .preview_rewind(&fixture.root, &request, &options)
        .await
        .expect("超预算预览");
    assert!(!plan.executable(), "超预算路径不能静默跳过");
    assert!(
        plan.blockers
            .iter()
            .any(|blocker| blocker.code == RewindBlockerCode::Unreadable
                && blocker.path.as_deref() == Some(b"note.txt")),
        "阻断项：{:?}",
        plan.blockers
    );
    assert!(matches!(plan.approve("idem"), Err(RewindError::Blocked(_))));
    assert_eq!(fixture.observe(), before, "阻断路径产生了仓库写入");
}

#[tokio::test]
async fn type_conflict_blocks_restore() {
    let fixture = Fixture::new("sha1");
    fixture.write("file.txt", b"tracked\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    // 目录占位：目标路径当前不是普通文件。
    fixture.remove("file.txt");
    fs::create_dir(fixture.root.join("file.txt")).expect("目录占位");
    fs::write(fixture.root.join("file.txt/inner"), b"inner\n").expect("目录内容");

    let request = fixture.request(vec![restore_worktree_checkpoint(&record)]);
    let plan = probe()
        .preview_rewind(&fixture.root, &request, &fixture.rewind_options())
        .await
        .expect("类型冲突预览");
    assert!(!plan.executable());
    assert!(
        plan.blockers
            .iter()
            .any(|blocker| blocker.code == RewindBlockerCode::TypeConflict),
        "阻断项：{:?}",
        plan.blockers
    );
    let _ = fs::remove_dir_all(fixture.root.join("file.txt"));
}

#[tokio::test]
async fn unknown_and_foreign_targets_are_rejected() {
    let fixture = Fixture::new("sha1");
    four_kinds(&fixture);
    let record = checkpoint(&fixture).await;

    let missing = fixture.request(vec![RewindTargetAction::RestoreWorktree {
        target: RewindWorktreeTarget::Checkpoint {
            checkpoint_id: "deadbeef".into(),
        },
    }]);
    assert!(matches!(
        probe()
            .preview_rewind(&fixture.root, &missing, &fixture.rewind_options())
            .await,
        Err(RewindError::UnknownTarget(_))
    ));

    let foreign = RewindPreviewRequest {
        workspace_id: "other-workspace".into(),
        session_id: fixture.scope.session_id().to_owned(),
        actions: vec![restore_worktree_checkpoint(&record)],
    };
    assert!(matches!(
        probe()
            .preview_rewind(&fixture.root, &foreign, &fixture.rewind_options())
            .await,
        Err(RewindError::TargetMismatch)
    ));

    // 路径穿越式的 ID 必须被拒绝，且不会被拼接成状态目录外的路径。
    let traversal = fixture.request(vec![RewindTargetAction::RestoreWorktree {
        target: RewindWorktreeTarget::Checkpoint {
            checkpoint_id: "../escape".into(),
        },
    }]);
    assert!(matches!(
        probe()
            .preview_rewind(&fixture.root, &traversal, &fixture.rewind_options())
            .await,
        Err(RewindError::Invalid(_))
    ));
}

#[tokio::test]
async fn expiry_follows_policy_and_stages_are_observable() {
    let fixture = Fixture::new("sha1");
    four_kinds(&fixture);
    let record = checkpoint(&fixture).await;
    let mut options = fixture.rewind_options();
    options.policy = RewindPolicy {
        validity: TimeDelta::minutes(1),
        ..RewindPolicy::default()
    };
    let request = fixture.request(vec![restore_worktree_checkpoint(&record)]);
    let mut stages = Vec::new();
    let plan = probe()
        .preview_rewind_observed(&fixture.root, &request, &options, |stage| {
            stages.push(stage)
        })
        .await
        .expect("预览");
    assert_eq!(
        stages,
        vec![
            RewindStage::Observed,
            RewindStage::Resolved,
            RewindStage::Planned
        ]
    );
    let window: Duration = (plan.expires_at - plan.created_at)
        .to_std()
        .expect("授权窗口");
    assert!(window <= Duration::from_secs(90), "授权窗口 {window:?}");
    let issued: DateTime<Utc> = plan.created_at;
    assert!(plan.expires_at > issued);

    // 超长期限不受支持。
    options.policy.validity = TimeDelta::minutes(11);
    assert!(matches!(
        probe()
            .preview_rewind(&fixture.root, &request, &options)
            .await,
        Err(RewindError::Budget(_))
    ));
}

#[tokio::test]
async fn empty_and_duplicate_actions_are_rejected() {
    let fixture = Fixture::new("sha1");
    four_kinds(&fixture);
    let record = checkpoint(&fixture).await;
    let options = fixture.rewind_options();

    let empty = fixture.request(Vec::new());
    assert!(matches!(
        probe()
            .preview_rewind(&fixture.root, &empty, &options)
            .await,
        Err(RewindError::Invalid(_))
    ));

    let duplicate = fixture.request(vec![
        restore_worktree_checkpoint(&record),
        restore_worktree_checkpoint(&record),
    ]);
    assert!(matches!(
        probe()
            .preview_rewind(&fixture.root, &duplicate, &options)
            .await,
        Err(RewindError::Invalid(_))
    ));

    let blank_key = plan_like(&fixture, &record).await;
    assert!(matches!(
        blank_key.approve("  "),
        Err(RewindError::Invalid(_))
    ));
}

async fn plan_like(fixture: &Fixture, record: &CheckpointRecord) -> RewindPlan {
    let request = fixture.request(vec![restore_worktree_checkpoint(record)]);
    probe()
        .preview_rewind(&fixture.root, &request, &fixture.rewind_options())
        .await
        .expect("预览")
}
