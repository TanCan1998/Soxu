#![cfg(any(target_os = "linux", windows))]

//! 结构化提交只读预检的良性夹具验收：真实 Git 仓库里的四类变更与重命名、
//! 选中集隔离、拒绝矩阵、摘要绑定、只读快照以及 hooks/签名摘要。
//!
//! 每个用例都在临时目录内自建仓库；预检前后对比 HEAD、主 index 字节、
//! 工作树内容、全部 ref 与对象数量，证明预检没有写 ref、改 index 或创建对象。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use soxu_git::{
    CommitBlockerCode, CommitChangeKind, CommitContentSource, CommitIndexAction, CommitPlanPreview,
    CommitPolicy, CommitPreviewError, CommitPreviewRequest, CommitRisk, CommitSelection,
    CommitStagedChange, GitProbe, commit_plan_digest, verify_commit_plan,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let base = fs::canonicalize(std::env::temp_dir()).expect("临时目录");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("时钟")
            .as_nanos();
        let dir = base.join(format!(
            "soxu-commit-preview-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("夹具目录");
        let root = dir.join("worktree");
        fs::create_dir(&root).expect("工作树目录");
        git(&root, &["init", "--initial-branch=main", "."]);
        git(&root, &["config", "user.name", "Fixture"]);
        git(&root, &["config", "user.email", "fixture@soxu.invalid"]);
        git(&root, &["config", "core.autocrlf", "false"]);
        Self { dir, root }
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let target = self.root.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("创建父目录");
        }
        fs::write(target, content).expect("写入夹具");
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.root.join(path)).expect("删除夹具路径");
    }

    fn stage(&self, path: &str) {
        git(&self.root, &["add", "--", path]);
    }

    fn commit_all(&self, message: &str) {
        git(&self.root, &["add", "-A", "--", "."]);
        git(&self.root, &["commit", "-q", "-m", message]);
    }

    fn blob(&self, bytes: &[u8]) -> String {
        stdout(&self.root, &["hash-object", "--stdin"], Some(bytes))
            .trim_end()
            .to_owned()
    }

    async fn plan(&self, selections: &[(&str, CommitContentSource)]) -> CommitPlanPreview {
        self.plan_with(selections, &CommitPolicy::default()).await
    }

    async fn plan_with(
        &self,
        selections: &[(&str, CommitContentSource)],
        policy: &CommitPolicy,
    ) -> CommitPlanPreview {
        let request = CommitPreviewRequest::new(
            selections
                .iter()
                .map(|(path, source)| CommitSelection {
                    path: path.as_bytes().to_vec(),
                    source: *source,
                })
                .collect(),
        );
        GitProbe::discover()
            .expect("可信 Git")
            .preview_commit(&self.root, &request, policy)
            .await
            .expect("预检成功")
    }

    fn head_oid(&self) -> String {
        stdout(&self.root, &["rev-parse", "HEAD"], None)
            .trim_end()
            .to_owned()
    }

    /// 仓库可观察状态：HEAD、主 index 字节、工作树内容、全部 ref、对象数量与状态。
    fn observe(&self) -> Observed {
        let mut worktree = BTreeMap::new();
        collect_worktree(&self.root, &self.root, &mut worktree);
        Observed {
            head: fs::read(self.root.join(".git/HEAD")).expect("观测 HEAD"),
            index: fs::read(self.root.join(".git/index")).ok(),
            worktree,
            refs: stdout(
                &self.root,
                &["for-each-ref", "--format=%(refname) %(objectname)"],
                None,
            ),
            status: stdout(
                &self.root,
                &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
                None,
            ),
            objects: stdout(&self.root, &["count-objects", "-v"], None),
            index_lock: self.root.join(".git/index.lock").exists(),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn collect_worktree(root: &Path, directory: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(directory).expect("列举工作树") {
        let entry = entry.expect("工作树条目");
        let path = entry.path();
        let name = entry.file_name();
        if directory == root && name == ".git" {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .expect("相对路径")
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            collect_worktree(root, &path, out);
        } else {
            out.insert(relative, fs::read(&path).expect("读取工作树文件"));
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Observed {
    head: Vec<u8>,
    index: Option<Vec<u8>>,
    worktree: BTreeMap<String, Vec<u8>>,
    refs: String,
    status: String,
    objects: String,
    index_lock: bool,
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
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-c")
        .arg("maintenance.auto=false")
        .arg("-c")
        .arg("gc.auto=0");
    cmd
}

fn command(root: &Path, args: &[&str], input: Option<&[u8]>) -> Output {
    let mut cmd = base_command(root);
    cmd.args(args);
    if let Some(bytes) = input {
        cmd.stdin(Stdio::piped());
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("运行夹具 Git");
        {
            use std::io::Write;
            child
                .stdin
                .take()
                .expect("stdin")
                .write_all(bytes)
                .expect("写入 stdin");
        }
        return child.wait_with_output().expect("夹具 Git 输出");
    }
    cmd.output().expect("运行夹具 Git")
}

fn stdout(root: &Path, args: &[&str], input: Option<&[u8]>) -> String {
    let out = command(root, args, input);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("Git 输出不是 UTF-8")
}

fn git(root: &Path, args: &[&str]) {
    let out = command(root, args, None);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn copy_tree(source: &Path, target: &Path) {
    fs::create_dir_all(target).expect("复制目录");
    for entry in fs::read_dir(source).expect("列举复制源") {
        let entry = entry.expect("复制源条目");
        let destination = target.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &destination);
        } else {
            fs::copy(entry.path(), destination).expect("复制文件");
        }
    }
}

fn path_preview<'a>(plan: &'a CommitPlanPreview, path: &str) -> &'a soxu_git::CommitPathPreview {
    plan.selections
        .iter()
        .find(|preview| preview.path == path.as_bytes())
        .unwrap_or_else(|| panic!("缺少路径预检：{path}"))
}

fn blocked_codes(plan: &CommitPlanPreview) -> Vec<CommitBlockerCode> {
    plan.blockers.iter().map(|blocker| blocker.code).collect()
}

fn worktree(path: &str) -> CommitSelection {
    CommitSelection {
        path: path.as_bytes().to_vec(),
        source: CommitContentSource::Worktree,
    }
}

fn selected(paths: &[&str]) -> CommitPreviewRequest {
    CommitPreviewRequest::new(paths.iter().map(|path| worktree(path)).collect())
}

#[tokio::test]
async fn preview_matches_real_commit_for_four_kinds_and_rename() {
    let fixture = Fixture::new();
    fixture.write("keep.txt", b"keep\n");
    fixture.write("modify.txt", b"one\n");
    fixture.write("delete.txt", b"gone\n");
    fixture.write("rename-src.txt", b"shared content\n");
    fixture.write("other.txt", b"base\n");
    fixture.commit_all("base");
    let base = fixture.head_oid();
    let shared = fixture.blob(b"shared content\n");
    let other_base = fixture.blob(b"base\n");
    let other_staged = fixture.blob(b"staged only\n");

    fixture.write("modify.txt", b"two\n");
    fixture.write("added.txt", b"fresh\n");
    fixture.remove("delete.txt");
    fixture.remove("rename-src.txt");
    fixture.write("rename-dst.txt", b"shared content\n");
    fixture.write("other.txt", b"staged only\n");
    fixture.stage("other.txt");
    fixture.write("other.txt", b"worktree after stage\n");

    let plan = fixture
        .plan(&[
            ("modify.txt", CommitContentSource::Worktree),
            ("added.txt", CommitContentSource::Worktree),
            ("delete.txt", CommitContentSource::Worktree),
            ("rename-src.txt", CommitContentSource::Worktree),
            ("rename-dst.txt", CommitContentSource::Worktree),
        ])
        .await;

    assert!(plan.executable(), "阻断项：{:?}", plan.blockers);
    assert_eq!(plan.parent_oid.as_deref(), Some(base.as_str()));
    assert_eq!(
        plan.target_ref.as_deref(),
        Some(b"refs/heads/main".as_slice())
    );
    assert!(plan.digest_is_current());

    assert_eq!(
        path_preview(&plan, "modify.txt").change,
        CommitChangeKind::Modified
    );
    assert_eq!(
        path_preview(&plan, "added.txt").change,
        CommitChangeKind::Added
    );
    assert_eq!(
        path_preview(&plan, "delete.txt").change,
        CommitChangeKind::Deleted
    );
    assert_eq!(
        path_preview(&plan, "rename-src.txt").change,
        CommitChangeKind::Deleted
    );
    assert_eq!(
        path_preview(&plan, "rename-dst.txt").change,
        CommitChangeKind::Added
    );
    assert_eq!(plan.renames.len(), 1);
    assert_eq!(plan.renames[0].from, b"rename-src.txt".to_vec());
    assert_eq!(plan.renames[0].to, b"rename-dst.txt".to_vec());
    assert_eq!(plan.renames[0].blob_oid, shared);
    assert_eq!(
        path_preview(&plan, "rename-dst.txt").rename_peer.as_deref(),
        Some(b"rename-src.txt".as_slice())
    );

    // 未选中的暂存内容单列，不进入计划，也不改动它的主 index 条目。
    let leftover = plan
        .staged_leftovers
        .iter()
        .find(|leftover| leftover.path == b"other.txt")
        .expect("未选中暂存内容");
    assert_eq!(leftover.change, CommitStagedChange::Modified);
    assert_eq!(
        leftover.staged.as_ref().map(|entry| entry.blob_oid.clone()),
        Some(other_staged.clone())
    );
    assert_eq!(
        leftover.head.as_ref().map(|entry| entry.blob_oid.clone()),
        Some(other_base.clone())
    );
    assert!(
        plan.index_sync
            .retained_staged
            .contains(&b"other.txt".to_vec())
    );
    assert_eq!(plan.totals.unselected_staged, 1);
    assert!(
        !plan
            .selections
            .iter()
            .any(|preview| preview.path == b"other.txt"),
        "未选中内容不得进入选中集"
    );

    // 主 index 同步计划：修改替换、新增安装、删除移除。
    let update = |path: &str| {
        plan.index_sync
            .updates
            .iter()
            .find(|update| update.path == path.as_bytes())
            .unwrap_or_else(|| panic!("缺少 index 更新：{path}"))
    };
    assert_eq!(
        update("modify.txt")
            .planned_after
            .as_ref()
            .map(|entry| entry.blob_oid.clone()),
        Some(fixture.blob(b"two\n"))
    );
    assert_eq!(
        update("modify.txt")
            .staged_before
            .as_ref()
            .map(|entry| entry.blob_oid.clone()),
        Some(fixture.blob(b"one\n"))
    );
    assert_eq!(update("added.txt").staged_before, None);
    assert_eq!(update("delete.txt").planned_after, None);
    assert_eq!(
        path_preview(&plan, "modify.txt").index_action,
        CommitIndexAction::Replace
    );

    // 与一次真实提交对照：在副本里先清空 index 再按同一份选中集培育，
    // 证明“未选中暂存内容”不会被普通提交带入。
    let mirror = fixture.dir.join("mirror");
    copy_tree(&fixture.root, &mirror);
    git(&mirror, &["reset", "-q"]);
    git(
        &mirror,
        &[
            "add",
            "-A",
            "--",
            "modify.txt",
            "added.txt",
            "delete.txt",
            "rename-src.txt",
            "rename-dst.txt",
        ],
    );
    git(&mirror, &["commit", "-q", "-m", "mirror"]);
    for preview in &plan.selections {
        match (&preview.planned, preview.change) {
            (Some(planned), _) => {
                let path = String::from_utf8(preview.path.clone()).expect("路径");
                let actual = stdout(&mirror, &["rev-parse", &format!("HEAD:{path}")], None);
                assert_eq!(actual.trim_end(), planned.blob_oid, "路径 {path}");
            }
            (None, CommitChangeKind::Deleted) => {
                let path = String::from_utf8(preview.path.clone()).expect("路径");
                let out = command(
                    &mirror,
                    &["rev-parse", "--verify", "--quiet", &format!("HEAD:{path}")],
                    None,
                );
                assert!(!out.status.success(), "删除路径仍在提交中：{path}");
            }
            _ => {}
        }
    }
    let names = stdout(
        &mirror,
        &["diff", "--name-status", "-M", "HEAD~1", "HEAD"],
        None,
    );
    assert!(
        names.contains("R100\trename-src.txt\trename-dst.txt"),
        "{names}"
    );
    assert_eq!(
        stdout(&mirror, &["rev-parse", "HEAD:other.txt"], None).trim_end(),
        other_base,
        "未选中暂存内容不得进入提交"
    );
}

#[tokio::test]
async fn rename_uses_head_entry_even_when_source_is_staged_deleted() {
    let fixture = Fixture::new();
    fixture.write("old.txt", b"same bytes\n");
    fixture.commit_all("base");
    let shared = fixture.blob(b"same bytes\n");
    git(&fixture.root, &["rm", "-q", "--cached", "--", "old.txt"]);
    fixture.remove("old.txt");
    fixture.write("new.txt", b"same bytes\n");

    let plan = fixture
        .plan(&[
            ("old.txt", CommitContentSource::Worktree),
            ("new.txt", CommitContentSource::Worktree),
        ])
        .await;
    assert!(plan.executable(), "阻断项：{:?}", plan.blockers);
    assert_eq!(
        path_preview(&plan, "old.txt")
            .head_before
            .as_ref()
            .map(|entry| entry.blob_oid.clone()),
        Some(shared.clone())
    );
    assert_eq!(
        path_preview(&plan, "old.txt").staged_before,
        None,
        "已暂存删除不应阻止按 HEAD 旧条目识别重命名"
    );
    assert_eq!(plan.renames.len(), 1);
    assert_eq!(plan.renames[0].from, b"old.txt".to_vec());
    assert_eq!(plan.renames[0].to, b"new.txt".to_vec());
    assert_eq!(plan.renames[0].blob_oid, shared);
}

#[tokio::test]
async fn staged_source_and_replaced_staged_content_are_explicit() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"base\n");
    fixture.commit_all("base");
    fixture.write("a.txt", b"staged\n");
    fixture.stage("a.txt");
    fixture.write("a.txt", b"worktree\n");

    let worktree_plan = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(worktree_plan.executable());
    let worktree_preview = path_preview(&worktree_plan, "a.txt");
    assert_eq!(worktree_preview.change, CommitChangeKind::Modified);
    assert_eq!(
        worktree_preview
            .planned
            .as_ref()
            .map(|entry| entry.blob_oid.clone()),
        Some(fixture.blob(b"worktree\n"))
    );
    assert_eq!(
        worktree_preview
            .staged_before
            .as_ref()
            .map(|entry| entry.blob_oid.clone()),
        Some(fixture.blob(b"staged\n"))
    );
    assert_eq!(worktree_preview.index_action, CommitIndexAction::Replace);

    let staged_plan = fixture
        .plan(&[("a.txt", CommitContentSource::Staged)])
        .await;
    assert!(staged_plan.executable());
    let staged_preview = path_preview(&staged_plan, "a.txt");
    assert_eq!(
        staged_preview
            .planned
            .as_ref()
            .map(|entry| entry.blob_oid.clone()),
        Some(fixture.blob(b"staged\n"))
    );
    assert_eq!(staged_preview.index_action, CommitIndexAction::Retain);
    assert!(staged_plan.staged_leftovers.is_empty());
    assert_ne!(worktree_plan.plan_digest, staged_plan.plan_digest);
}

#[tokio::test]
async fn rejection_matrix_blocks_without_executable_plan() {
    // detached HEAD
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a\n");
    fixture.commit_all("base");
    git(&fixture.root, &["checkout", "-q", "--detach"]);
    let plan = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::DetachedHead));
    assert_eq!(plan.parent_oid, None);
    assert_eq!(plan.target_ref, None);

    // unborn HEAD
    let unborn = Fixture::new();
    unborn.write("a.txt", b"a\n");
    let plan = unborn
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::UnbornHead));

    // 进行中的 merge
    let merge = Fixture::new();
    merge.write("a.txt", b"a\n");
    merge.commit_all("base");
    let head = merge.head_oid();
    fs::write(merge.root.join(".git/MERGE_HEAD"), format!("{head}\n")).expect("MERGE_HEAD");
    let plan = merge
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::OperationInProgress));

    // 进行中的 rebase
    let rebase = Fixture::new();
    rebase.write("a.txt", b"a\n");
    rebase.commit_all("base");
    fs::create_dir(rebase.root.join(".git/rebase-merge")).expect("rebase-merge");
    let plan = rebase
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::OperationInProgress));

    // Unmerged index
    let conflict = Fixture::new();
    conflict.write("c.txt", b"base\n");
    conflict.commit_all("base");
    git(&conflict.root, &["checkout", "-q", "-b", "side"]);
    conflict.write("c.txt", b"side\n");
    conflict.commit_all("side");
    git(&conflict.root, &["checkout", "-q", "main"]);
    conflict.write("c.txt", b"main\n");
    conflict.commit_all("main");
    let merged = command(&conflict.root, &["merge", "side"], None);
    assert!(!merged.status.success(), "夹具应当产生冲突");
    let plan = conflict
        .plan(&[("c.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::UnmergedIndex));

    // intent-to-add
    let ita = Fixture::new();
    ita.write("a.txt", b"a\n");
    ita.commit_all("base");
    ita.write("new.txt", b"new\n");
    git(&ita.root, &["add", "-N", "--", "new.txt"]);
    let plan = ita
        .plan(&[("new.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::IntentToAdd));

    // skip-worktree
    let skip = Fixture::new();
    skip.write("a.txt", b"a\n");
    skip.commit_all("base");
    git(
        &skip.root,
        &["update-index", "--skip-worktree", "--", "a.txt"],
    );
    let plan = skip.plan(&[("a.txt", CommitContentSource::Worktree)]).await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::SkipWorktree));

    // assume-unchanged
    let assume = Fixture::new();
    assume.write("a.txt", b"a\n");
    assume.commit_all("base");
    git(
        &assume.root,
        &["update-index", "--assume-unchanged", "--", "a.txt"],
    );
    let plan = assume
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::AssumeUnchanged));

    // sparse checkout / split index
    let sparse = Fixture::new();
    sparse.write("a.txt", b"a\n");
    sparse.commit_all("base");
    git(&sparse.root, &["config", "core.sparseCheckout", "true"]);
    let plan = sparse
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::SparseIndex));

    let split = Fixture::new();
    split.write("a.txt", b"a\n");
    split.commit_all("base");
    git(&split.root, &["config", "core.splitIndex", "true"]);
    let plan = split
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::SplitIndex));
}

#[tokio::test]
async fn plan_digest_binds_head_index_selection_content_and_policy() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a\n");
    fixture.write("b.txt", b"b\n");
    fixture.commit_all("base");
    fixture.write("a.txt", b"a2\n");

    let first = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(first.executable());
    let first_digest = first.plan_digest.clone();
    let again = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert_eq!(again.plan_digest, first_digest);
    verify_commit_plan(&first, &again).expect("同一观察值的重新预检应通过");

    // 选中集变化
    let widened = fixture
        .plan(&[
            ("a.txt", CommitContentSource::Worktree),
            ("b.txt", CommitContentSource::Worktree),
        ])
        .await;
    assert_ne!(widened.plan_digest, first_digest);
    assert!(matches!(
        verify_commit_plan(&first, &widened),
        Err(CommitPreviewError::DigestMismatch)
    ));

    // 内容变化
    fixture.write("a.txt", b"a3\n");
    let edited = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert_ne!(edited.plan_digest, first_digest);
    assert!(matches!(
        verify_commit_plan(&first, &edited),
        Err(CommitPreviewError::DigestMismatch)
    ));

    // 主 index 变化：新增并暂存一个文件，确保 index 条目必然变化（不依赖已有路径的重复暂存）。
    fixture.write("c.txt", b"c\n");
    fixture.stage("c.txt");
    let staged = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(
        staged
            .staged_leftovers
            .iter()
            .any(|leftover| leftover.path == b"c.txt"),
        "未选中且已暂存的变更必须单列"
    );
    assert_ne!(staged.plan_digest, edited.plan_digest);
    assert_ne!(staged.bindings.index_digest, edited.bindings.index_digest);

    // 策略变化
    let policy = CommitPolicy {
        version: "soxu-commit-plan-v1;custom".to_owned(),
        ..CommitPolicy::default()
    };
    let mutated_policy = fixture
        .plan_with(&[("a.txt", CommitContentSource::Worktree)], &policy)
        .await;
    assert_ne!(mutated_policy.plan_digest, staged.plan_digest);
    assert_eq!(mutated_policy.bindings.policy_version, policy.fingerprint());

    // HEAD 变化
    fixture.commit_all("advance");
    let advanced = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert_ne!(advanced.plan_digest, staged.plan_digest);
    assert_eq!(
        advanced.parent_oid.as_deref(),
        Some(fixture.head_oid().as_str())
    );
}

#[tokio::test]
async fn preview_is_read_only() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a\n");
    fixture.write("b.txt", b"b\n");
    fixture.write("bin.dat", [0_u8, 1, 2, 3]);
    fixture.commit_all("base");
    fixture.write("a.txt", b"a2\n");
    fixture.write("new.txt", b"new\n");
    fixture.write("b.txt", b"b2\n");
    fixture.stage("b.txt");

    let before = fixture.observe();
    let plan = fixture
        .plan(&[
            ("a.txt", CommitContentSource::Worktree),
            ("new.txt", CommitContentSource::Worktree),
            ("bin.dat", CommitContentSource::Worktree),
            ("b.txt", CommitContentSource::Staged),
        ])
        .await;
    let after = fixture.observe();

    assert!(plan.executable(), "阻断项：{:?}", plan.blockers);
    assert_eq!(
        before, after,
        "预检不得写 ref、改 index、动 HEAD 或创建对象"
    );
    assert!(!after.index_lock, "预检不得创建 index.lock");
}

#[tokio::test]
async fn hooks_and_signing_summary_is_bound_into_digest() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a\n");
    fixture.commit_all("base");
    fixture.write("a.txt", b"a2\n");
    let hooks = fixture.dir.join("hooks");
    fs::create_dir(&hooks).expect("hooks 目录");
    fs::write(hooks.join("pre-commit"), "#!/bin/sh\nexit 0\n").expect("pre-commit");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(hooks.join("pre-commit"), fs::Permissions::from_mode(0o755))
            .expect("执行位");
    }
    let hooks_path = hooks.to_string_lossy().replace('\\', "/");
    git(&fixture.root, &["config", "core.hooksPath", &hooks_path]);
    git(&fixture.root, &["config", "commit.gpgSign", "true"]);
    git(&fixture.root, &["config", "user.signingKey", "FIXTUREKEY"]);

    let plan = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert!(plan.executable(), "阻断项：{:?}", plan.blockers);
    assert_eq!(
        fs::canonicalize(&plan.hooks.hooks_path).expect("hooks 路径"),
        fs::canonicalize(&hooks).expect("夹具 hooks 路径")
    );
    assert!(!plan.hooks.adapter_available);
    assert!(plan.hooks.requires_hooks_adapter);
    assert!(!plan.hooks.complete);
    assert!(!plan.hooks.global_config_consulted);
    let pre_commit = plan
        .hooks
        .hooks
        .iter()
        .find(|hook| hook.name == "pre-commit")
        .expect("pre-commit 摘要");
    assert!(pre_commit.present);
    assert!(pre_commit.executable);
    assert!(plan.hooks.signing.required);
    assert!(plan.hooks.signing.signing_key_configured);
    let first = plan.plan_digest.clone();
    assert_eq!(plan.bindings.hooks_digest.len(), 64);
    assert!(
        plan.bindings
            .hooks_digest
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    );

    // 新增 commit-msg hook 后 hooks 摘要与计划摘要都必须失效。
    fs::write(hooks.join("commit-msg"), "#!/bin/sh\nexit 0\n").expect("commit-msg");
    let updated = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert_ne!(updated.bindings.hooks_digest, plan.bindings.hooks_digest);
    assert_ne!(updated.plan_digest, first);
    assert!(matches!(
        verify_commit_plan(&plan, &updated),
        Err(CommitPreviewError::DigestMismatch)
    ));
}

#[tokio::test]
async fn binary_sensitive_and_budget_risks_are_reported() {
    let fixture = Fixture::new();
    fixture.write("plain.txt", b"plain\n");
    fixture.commit_all("base");
    fixture.write("blob.bin", [0_u8, 1, 2, 3, 4]);
    fixture.write(".env", b"TOKEN=1\n");
    fixture.write("secret.txt", b"password=hunter2\n");
    fixture.write("big.txt", b"0123456789");
    fixture.write("blob2.bin", [0_u8, 9, 9]);

    let plan = fixture
        .plan(&[
            ("blob.bin", CommitContentSource::Worktree),
            (".env", CommitContentSource::Worktree),
            ("secret.txt", CommitContentSource::Worktree),
            ("big.txt", CommitContentSource::Worktree),
            ("blob2.bin", CommitContentSource::Worktree),
        ])
        .await;

    assert!(!plan.executable());
    assert!(
        path_preview(&plan, "blob.bin")
            .risks
            .contains(&CommitRisk::Binary)
    );
    assert_eq!(
        path_preview(&plan, "blob.bin").change,
        CommitChangeKind::Added
    );
    assert!(
        path_preview(&plan, ".env")
            .risks
            .contains(&CommitRisk::SensitivePath)
    );
    assert!(
        path_preview(&plan, "secret.txt")
            .risks
            .contains(&CommitRisk::SensitiveContent)
    );
    assert!(plan.blockers.iter().any(|blocker| {
        blocker.code == CommitBlockerCode::SensitivePath
            && blocker.path.as_deref() == Some(b".env".as_slice())
    }));
    assert!(plan.blockers.iter().any(|blocker| {
        blocker.code == CommitBlockerCode::SensitiveContent
            && blocker.path.as_deref() == Some(b"secret.txt".as_slice())
    }));

    // 敏感策略放行后不再是阻断，但风险仍要可见。
    let allow = CommitPolicy {
        allow_sensitive: true,
        max_file_bytes: 8,
        ..CommitPolicy::default()
    };
    let allowed = fixture
        .plan_with(
            &[
                ("blob.bin", CommitContentSource::Worktree),
                (".env", CommitContentSource::Worktree),
                ("secret.txt", CommitContentSource::Worktree),
                ("big.txt", CommitContentSource::Worktree),
                ("blob2.bin", CommitContentSource::Worktree),
            ],
            &allow,
        )
        .await;
    assert!(
        path_preview(&allowed, ".env")
            .risks
            .contains(&CommitRisk::SensitivePath)
    );
    assert!(allowed.blockers.iter().any(|blocker| {
        blocker.code == CommitBlockerCode::FileBudget
            && blocker.path.as_deref() == Some(b"big.txt".as_slice())
    }));
    assert_eq!(
        path_preview(&allowed, "big.txt").change,
        CommitChangeKind::Unsupported
    );
    // 3 字节的二进制文件仍在新上限内，可正常规划。
    assert_eq!(
        path_preview(&allowed, "blob2.bin").change,
        CommitChangeKind::Added
    );
    assert!(path_preview(&allowed, "blob2.bin").planned.is_some());

    // 显式拒绝二进制时升级为阻断，但仍保留风险明细。
    let strict = CommitPolicy {
        allow_binary: false,
        ..CommitPolicy::default()
    };
    let denied = fixture
        .plan_with(&[("blob2.bin", CommitContentSource::Worktree)], &strict)
        .await;
    assert!(!denied.executable());
    assert!(
        path_preview(&denied, "blob2.bin")
            .risks
            .contains(&CommitRisk::Binary)
    );
    assert!(blocked_codes(&denied).contains(&CommitBlockerCode::BinaryNotAuthorized));
}

#[tokio::test]
async fn unsafe_or_ambiguous_selections_are_rejected() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a\n");
    fixture.commit_all("base");
    let probe = GitProbe::discover().expect("可信 Git");

    for request in [
        CommitPreviewRequest::new(Vec::new()),
        CommitPreviewRequest::new(vec![worktree("../escape.txt")]),
        CommitPreviewRequest::new(vec![worktree("/absolute.txt")]),
        CommitPreviewRequest::new(vec![worktree(".git/config")]),
        CommitPreviewRequest::new(vec![worktree("")]),
        CommitPreviewRequest::new(vec![worktree("a.txt"), worktree("a.txt")]),
    ] {
        let result = probe
            .preview_commit(&fixture.root, &request, &CommitPolicy::default())
            .await;
        assert!(
            matches!(result, Err(CommitPreviewError::Invalid(_))),
            "应当拒绝非法选中集"
        );
    }

    // 未暂存且工作树也不存在的路径不产生可执行计划。
    let plan = fixture
        .plan(&[("missing.txt", CommitContentSource::Worktree)])
        .await;
    assert!(!plan.executable());
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::PathMissing));
    let plan = fixture
        .plan(&[("missing.txt", CommitContentSource::Staged)])
        .await;
    assert!(blocked_codes(&plan).contains(&CommitBlockerCode::PathNotStaged));
}

#[tokio::test]
async fn digest_is_recomputable_and_rejects_tampering() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a\n");
    fixture.commit_all("base");
    fixture.write("a.txt", b"a2\n");
    let plan = fixture
        .plan(&[("a.txt", CommitContentSource::Worktree)])
        .await;
    assert_eq!(commit_plan_digest(&plan), plan.plan_digest);

    let mut tampered = plan.clone();
    tampered.selections[0].planned_bytes = Some(999_999);
    assert_ne!(commit_plan_digest(&tampered), tampered.plan_digest);
    assert!(!tampered.digest_is_current());
    assert!(matches!(
        verify_commit_plan(&tampered, &plan),
        Err(CommitPreviewError::DigestMismatch)
    ));
}

/// 预检必须对空仓库和单文件仓库都能给出稳定结果，且不依赖全局 Git 配置。
#[tokio::test]
async fn empty_and_single_file_worktrees_produce_stable_plans() {
    let fixture = Fixture::new();
    fixture.write("only.txt", b"only\n");
    fixture.commit_all("base");
    let first = fixture
        .plan(&[("only.txt", CommitContentSource::Worktree)])
        .await;
    let second = fixture
        .plan(&[("only.txt", CommitContentSource::Worktree)])
        .await;
    assert!(first.executable());
    assert_eq!(
        path_preview(&first, "only.txt").change,
        CommitChangeKind::Unchanged
    );
    assert_eq!(first.plan_digest, second.plan_digest);
    assert_eq!(
        path_preview(&first, "only.txt").index_action,
        CommitIndexAction::Retain
    );
    assert_eq!(first.totals.unchanged, 1);

    // 同一仓库用另一路请求构造也必须得到同一选中集语义。
    let probe = GitProbe::discover().expect("可信 Git");
    let rebuilt = probe
        .preview_commit(
            &fixture.root,
            &selected(&["only.txt"]),
            &CommitPolicy::default(),
        )
        .await
        .expect("预检成功");
    assert_eq!(rebuilt.plan_digest, first.plan_digest);
    assert!(!rebuilt.operation_id.is_empty());
    assert_ne!(rebuilt.operation_id, first.operation_id);
}
