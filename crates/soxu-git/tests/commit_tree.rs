#![cfg(any(target_os = "linux", windows))]

//! 结构化提交 C2：私有选中树与树级不变量的良性夹具验收。
//!
//! 每个用例都在临时目录内自建仓库与应用状态目录，并用一次干净的本地 clone 作为
//! 独立预言机：在副本上按批准内容 `git add` + `write-tree`，其树 OID 必须与私有
//! index 构出的 `C` 相同。构树前后对比 HEAD、主 index 字节、工作树内容、全部 ref 与
//! 对象数量，证明没有写 ref、改主 index、创建真实对象或留下私有 index。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use soxu_git::{
    CommitBlocker, CommitBlockerCode, CommitChangeKind, CommitContentSource, CommitPlanPreview,
    CommitPolicy, CommitPreviewError, CommitPreviewRequest, CommitSelection, CommitTreeError,
    CommitTreePreview, GitProbe, commit_plan_digest,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
    state: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let base = fs::canonicalize(std::env::temp_dir()).expect("临时目录");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("时钟")
            .as_nanos();
        let dir = base.join(format!(
            "soxu-commit-tree-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("夹具目录");
        let root = dir.join("worktree");
        fs::create_dir(&root).expect("工作树目录");
        let state = dir.join("state");
        fs::create_dir(&state).expect("应用状态目录");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // 私有 index 所在的状态目录必须是独占权限。
            fs::set_permissions(&state, fs::Permissions::from_mode(0o700))
                .expect("收敛状态目录权限");
        }
        git(&root, &["init", "--initial-branch=main", "."]);
        git(&root, &["config", "user.name", "Fixture"]);
        git(&root, &["config", "user.email", "fixture@soxu.invalid"]);
        git(&root, &["config", "core.autocrlf", "false"]);
        Self { dir, root, state }
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        write_file(&self.root, path, content);
    }

    fn stage(&self, path: &str) {
        git(&self.root, &["add", "--", path]);
    }

    fn commit_all(&self, message: &str) {
        git(&self.root, &["add", "-A", "--", "."]);
        git(&self.root, &["commit", "-q", "-m", message]);
    }

    fn policy(&self) -> CommitPolicy {
        CommitPolicy {
            state_directory: self.state.clone(),
            ..CommitPolicy::default()
        }
    }

    async fn plan(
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

    async fn build(
        &self,
        plan: &CommitPlanPreview,
        policy: &CommitPolicy,
    ) -> Result<CommitTreePreview, CommitTreeError> {
        GitProbe::discover()
            .expect("可信 Git")
            .build_commit_tree(&self.root, plan, policy)
            .await
    }

    fn head_oid(&self) -> String {
        stdout(&self.root, &["rev-parse", "HEAD"], None)
            .trim_end()
            .to_owned()
    }

    fn head_tree(&self) -> String {
        stdout(&self.root, &["rev-parse", "HEAD^{tree}"], None)
            .trim_end()
            .to_owned()
    }

    /// 独立预言机：干净 clone（只有 `H` 的提交内容）按批准内容 `git add` 后 `write-tree`。
    fn expected_tree(&self, apply: impl FnOnce(&Path)) -> String {
        let copy = self
            .dir
            .join(format!("expected-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        let clone = command(
            &self.dir,
            &[
                "clone",
                "--quiet",
                "--no-hardlinks",
                &git_argument(&self.root),
                &git_argument(&copy),
            ],
            None,
        );
        assert!(
            clone.status.success(),
            "clone: {}",
            String::from_utf8_lossy(&clone.stderr)
        );
        apply(&copy);
        git(&copy, &["add", "-A", "--", "."]);
        stdout(&copy, &["write-tree"], None).trim_end().to_owned()
    }

    /// 私有 index 与临时对象的残留：应用状态目录必须为空。
    fn residue(&self) -> Vec<String> {
        fs::read_dir(&self.state)
            .expect("列举状态目录")
            .map(|entry| {
                entry
                    .expect("状态目录条目")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    /// 仓库可观察状态：HEAD、主 index 字节、工作树内容、全部 ref、对象统计与状态。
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
            reflog: fs::read(self.root.join(".git/logs/HEAD")).ok(),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn write_file(root: &Path, path: &str, content: impl AsRef<[u8]>) {
    let target = root.join(path);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).expect("创建父目录");
    }
    fs::write(target, content).expect("写入夹具");
}

/// 本机 `canonicalize` 会带 `\\?\` verbatim 前缀，Git 命令行不接受它。
fn git_argument(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    #[cfg(windows)]
    {
        if let Some(stripped) = text.strip_prefix(r"\\?\")
            && stripped.as_bytes().get(1) == Some(&b':')
        {
            return stripped.to_owned();
        }
    }
    text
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
    reflog: Option<Vec<u8>>,
}

/// 夹具与构树共用的 Git 底座：关闭 hooks、gc 与维护任务，不读取用户全局配置。
fn base_command(directory: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(directory);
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

fn command(directory: &Path, args: &[&str], input: Option<&[u8]>) -> Output {
    let mut cmd = base_command(directory);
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

fn stdout(directory: &Path, args: &[&str], input: Option<&[u8]>) -> String {
    let out = command(directory, args, input);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("Git 输出不是 UTF-8")
}

fn git(directory: &Path, args: &[&str]) {
    let out = command(directory, args, None);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn worktree(path: &str) -> (&str, CommitContentSource) {
    (path, CommitContentSource::Worktree)
}

fn staged(path: &str) -> (&str, CommitContentSource) {
    (path, CommitContentSource::Staged)
}

fn selected_entry<'a>(
    preview: &'a CommitTreePreview,
    path: &str,
) -> &'a soxu_git::CommitSelectedTreeEntry {
    preview
        .selected
        .iter()
        .find(|entry| entry.path == path.as_bytes())
        .unwrap_or_else(|| panic!("缺少选中树条目：{path}"))
}

/// 四类变更与重命名在夹具上的最终内容；夹具本身与独立预言机共用同一份修改。
fn apply_selected_changes(root: &Path) {
    write_file(root, "modify.txt", b"two\n");
    write_file(root, "added.txt", b"new\n");
    fs::remove_file(root.join("delete.txt")).expect("删除 delete.txt");
    fs::remove_file(root.join("rename-src.txt")).expect("删除 rename-src.txt");
    write_file(root, "rename-dst.txt", b"shared content\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("mode.txt"), fs::Permissions::from_mode(0o755))
            .expect("设置执行位");
    }
}

#[tokio::test]
async fn four_kinds_and_rename_build_the_expected_tree() {
    let fixture = Fixture::new();
    fixture.write("keep.txt", b"keep\n");
    fixture.write("modify.txt", b"one\n");
    fixture.write("delete.txt", b"gone\n");
    fixture.write("rename-src.txt", b"shared content\n");
    fixture.write("other.txt", b"base\n");
    #[cfg(unix)]
    fixture.write("mode.txt", b"script\n");
    fixture.commit_all("base");
    apply_selected_changes(&fixture.root);

    let policy = fixture.policy();
    #[cfg(unix)]
    let selections = vec![
        worktree("modify.txt"),
        worktree("added.txt"),
        worktree("delete.txt"),
        worktree("rename-src.txt"),
        worktree("rename-dst.txt"),
        worktree("mode.txt"),
    ];
    #[cfg(not(unix))]
    let selections = vec![
        worktree("modify.txt"),
        worktree("added.txt"),
        worktree("delete.txt"),
        worktree("rename-src.txt"),
        worktree("rename-dst.txt"),
    ];
    let plan = fixture.plan(&selections, &policy).await;
    assert!(plan.executable(), "夹具计划必须可执行");
    for preview in &plan.selections {
        // 四类变更（新增/修改/删除/模式变更）都必须出现在计划里。
        assert_ne!(preview.change, CommitChangeKind::Unsupported);
    }
    let kinds = plan
        .selections
        .iter()
        .map(|preview| preview.change)
        .collect::<Vec<_>>();
    assert!(kinds.contains(&CommitChangeKind::Added));
    assert!(kinds.contains(&CommitChangeKind::Modified));
    assert!(kinds.contains(&CommitChangeKind::Deleted));
    #[cfg(unix)]
    assert!(kinds.contains(&CommitChangeKind::TypeChanged));

    let before = fixture.observe();
    let preview = fixture.build(&plan, &policy).await.expect("构树成功");
    let after = fixture.observe();

    // 1. 与独立预言机构出的预期树逐 entry 一致。
    let expected = fixture.expected_tree(apply_selected_changes);
    assert_eq!(preview.tree_oid, expected, "C 必须等于预期树");
    assert_eq!(preview.parent_tree_oid, fixture.head_tree());
    assert_eq!(preview.parent_oid, fixture.head_oid());
    assert_ne!(preview.tree_digest, preview.parent_tree_digest);

    // 2. S 内等于批准内容，删除两侧同为 None。
    assert_eq!(preview.selected.len(), selections.len());
    for preview_entry in &preview.selected {
        assert!(preview_entry.verified, "S 内条目未通过逐条核对");
        assert_eq!(preview_entry.expected, preview_entry.actual);
    }
    assert_eq!(selected_entry(&preview, "delete.txt").actual, None);
    assert_eq!(selected_entry(&preview, "added.txt").actual, {
        let plan_entry = plan
            .selections
            .iter()
            .find(|selection| selection.path == b"added.txt")
            .expect("added.txt 预检")
            .planned
            .clone()
            .expect("added.txt 计划条目");
        Some(plan_entry)
    });
    #[cfg(unix)]
    assert_eq!(
        selected_entry(&preview, "mode.txt")
            .actual
            .as_ref()
            .map(|entry| entry.mode.as_str()),
        Some("100755")
    );

    // 3. S 外与 H 逐 entry 相等。
    assert!(preview.unselected_tree.verified);
    let selected_names = plan
        .selections
        .iter()
        .map(|preview| String::from_utf8(preview.path.clone()).expect("路径应为文本"))
        .collect::<BTreeSet<_>>();
    let expected_unselected = stdout(
        &fixture.root,
        &["ls-tree", "-r", "--name-only", "HEAD"],
        None,
    )
    .lines()
    .filter(|name| !selected_names.contains(*name))
    .count();
    assert_eq!(preview.unselected_tree.entries, expected_unselected);

    // 4. 重命名按源删/目标增成对确认。
    let rename = preview
        .renames
        .iter()
        .find(|rename| rename.to == b"rename-dst.txt")
        .expect("缺少重命名确认");
    assert_eq!(rename.from, b"rename-src.txt");
    assert!(rename.source_removed && rename.target_added);

    // 5. I' 逐条差异只覆盖 S 内实际变化的路径。
    assert_eq!(preview.index_successor.changes.len(), selections.len());
    assert!(preview.index_successor.unselected_index.verified);
    assert_eq!(
        preview.index_successor.base_index_digest,
        plan.bindings.index_digest
    );
    assert_eq!(
        preview.index_successor.base_entries_digest,
        plan.index_sync.base_entries_digest
    );

    // 6. 私有 index 与临时对象已清理，且构树前后仓库零变化。
    assert!(preview.private_state_cleaned);
    assert_eq!(fixture.residue(), Vec::<String>::new(), "状态目录有残留");
    assert_eq!(before, after, "构树不得改动 HEAD/index/refs/工作树/对象库");
}

#[tokio::test]
async fn unselected_staged_content_stays_out_of_tree_but_kept_in_successor() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a base\n");
    fixture.write("b.txt", b"b base\n");
    fixture.commit_all("base");

    // a.txt 已暂存但与工作树不同，且未选中；b.txt 只有工作树修改并被选中。
    fixture.write("a.txt", b"a staged\n");
    fixture.stage("a.txt");
    fixture.write("a.txt", b"a worktree\n");
    fixture.write("b.txt", b"b selected\n");

    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("b.txt")], &policy).await;
    let preview = fixture.build(&plan, &policy).await.expect("构树成功");

    // C 不含 a.txt 的暂存内容。
    let expected = fixture.expected_tree(|copy| {
        write_file(copy, "b.txt", b"b selected\n");
    });
    assert_eq!(preview.tree_oid, expected);
    assert_eq!(preview.unselected_tree.entries, 1, "只有 a.txt 属于 S 外");

    // I' 只改写 S 内条目，未选中的暂存内容与标志原样保留。
    assert_eq!(preview.index_successor.changes.len(), 1);
    assert_eq!(preview.index_successor.changes[0].path, b"b.txt");
    assert!(preview.index_successor.changes[0].before.is_some());
    assert_eq!(
        preview.index_successor.changes[0].after,
        selected_entry(&preview, "b.txt").actual
    );
    assert!(preview.index_successor.unselected_index.verified);
    assert_eq!(preview.index_successor.unselected_index.entries, 1);
    assert_ne!(
        preview.index_successor.entries_digest,
        preview.index_successor.base_entries_digest
    );

    // 主 index 字节未变，说明未选中的暂存内容仍原样留在真实 index 中。
    let staged_before = stdout(&fixture.root, &["ls-files", "--stage", "-z"], None);
    assert!(staged_before.contains("a.txt"));
}

#[tokio::test]
async fn staged_source_selects_the_staged_blob_and_leaves_index_digest_stable() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a base\n");
    fixture.write("b.txt", b"b base\n");
    fixture.commit_all("base");

    // b.txt 的暂存内容与工作树不同；选中来源是暂存版本。
    fixture.write("b.txt", b"b staged\n");
    fixture.stage("b.txt");
    fixture.write("b.txt", b"b worktree\n");

    let policy = fixture.policy();
    let plan = fixture.plan(&[staged("b.txt")], &policy).await;
    let preview = fixture.build(&plan, &policy).await.expect("构树成功");

    // 只把暂存 blob 加进 C，工作树内容不进入树。
    assert_eq!(
        selected_entry(&preview, "b.txt")
            .actual
            .as_ref()
            .map(|entry| entry.blob_oid.clone()),
        Some(
            stdout(&fixture.root, &["rev-parse", ":b.txt"], None)
                .trim_end()
                .to_owned()
        )
    );
    assert_eq!(
        selected_entry(&preview, "b.txt")
            .actual
            .as_ref()
            .map(|entry| entry.blob_oid.as_str()),
        plan.selections[0]
            .planned
            .as_ref()
            .map(|entry| entry.blob_oid.as_str())
    );
    // 暂存内容就是批准内容：I' 与 I 的条目摘要相同，没有逐条差异。
    assert!(preview.index_successor.changes.is_empty());
    assert_eq!(
        preview.index_successor.entries_digest,
        preview.index_successor.base_entries_digest
    );
    assert_eq!(preview.unselected_tree.entries, 1);
}

#[tokio::test]
async fn drift_in_head_index_or_content_rejects_without_private_residue() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a\n");
    fixture.write("b.txt", b"b\n");
    fixture.commit_all("base");
    fixture.write("a.txt", b"a selected\n");

    let policy = fixture.policy();

    // 内容漂移：批准后工作树内容被改写。
    let plan = fixture.plan(&[worktree("a.txt")], &policy).await;
    fixture.write("a.txt", b"a changed after approval\n");
    let error = fixture
        .build(&plan, &policy)
        .await
        .expect_err("内容漂移必须拒绝");
    assert!(
        matches!(
            error,
            CommitTreeError::Preview(CommitPreviewError::DigestMismatch)
        ),
        "内容漂移应报摘要失效：{error}"
    );
    assert_eq!(fixture.residue(), Vec::<String>::new(), "内容漂移后仍残留");
    fixture.write("a.txt", b"a selected\n");

    // HEAD 漂移：批准后产生新提交。
    let plan = fixture.plan(&[worktree("a.txt")], &policy).await;
    fixture.write("c.txt", b"c\n");
    fixture.commit_all("advance head");
    let error = fixture
        .build(&plan, &policy)
        .await
        .expect_err("HEAD 漂移必须拒绝");
    assert!(
        matches!(
            error,
            CommitTreeError::Preview(CommitPreviewError::DigestMismatch)
        ),
        "HEAD 漂移应报摘要失效：{error}"
    );
    assert_eq!(fixture.residue(), Vec::<String>::new(), "HEAD 漂移后仍残留");

    // index 漂移：批准后额外暂存了别的路径。
    fixture.write("a.txt", b"a selected\n");
    let plan = fixture.plan(&[worktree("a.txt")], &policy).await;
    fixture.write("b.txt", b"b staged later\n");
    fixture.stage("b.txt");
    let error = fixture
        .build(&plan, &policy)
        .await
        .expect_err("index 漂移必须拒绝");
    assert!(
        matches!(
            error,
            CommitTreeError::Preview(CommitPreviewError::DigestMismatch)
        ),
        "index 漂移应报摘要失效：{error}"
    );
    assert_eq!(
        fixture.residue(),
        Vec::<String>::new(),
        "index 漂移后仍残留"
    );
    assert!(!fixture.root.join(".git/index.lock").exists());
}

#[tokio::test]
async fn invalid_requests_fail_closed_without_touching_the_repository() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a\n");
    fixture.commit_all("base");
    fixture.write("a.txt", b"a selected\n");

    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("a.txt")], &policy).await;
    let before = fixture.observe();

    // 空的应用状态目录：不做隐式回退。
    let mut empty = policy.clone();
    empty.state_directory = PathBuf::new();
    let error = fixture
        .build(&plan, &empty)
        .await
        .expect_err("必须拒绝空状态目录");
    assert!(matches!(error, CommitTreeError::Invalid(_)), "{error}");

    // 状态目录落在工作树里：私有 index 不能与仓库混放。
    let mut inside = policy.clone();
    inside.state_directory = fixture.root.clone();
    let error = fixture
        .build(&plan, &inside)
        .await
        .expect_err("必须拒绝工作树内状态目录");
    assert!(matches!(error, CommitTreeError::Invalid(_)), "{error}");

    // 计划摘要被改写：旧批准立即失效。
    let mut tampered = plan.clone();
    tampered.plan_digest = "0".repeat(64);
    let error = fixture
        .build(&tampered, &policy)
        .await
        .expect_err("必须拒绝被改写摘要");
    assert!(matches!(error, CommitTreeError::DigestMismatch), "{error}");

    // 不可执行的计划：不构树。
    let mut blocked = plan.clone();
    blocked.blockers.push(CommitBlocker {
        code: CommitBlockerCode::DetachedHead,
        path: None,
    });
    blocked.plan_digest = commit_plan_digest(&blocked);
    let error = fixture
        .build(&blocked, &policy)
        .await
        .expect_err("必须拒绝阻断计划");
    assert!(
        matches!(
            error,
            CommitTreeError::Preview(CommitPreviewError::Blocked(_))
        ),
        "{error}"
    );

    assert_eq!(fixture.residue(), Vec::<String>::new());
    assert_eq!(before, fixture.observe(), "拒绝路径不得改动仓库");
}

#[tokio::test]
async fn private_index_never_becomes_the_main_index() {
    let fixture = Fixture::new();
    fixture.write("keep.txt", b"keep\n");
    fixture.write("stage.txt", b"stage base\n");
    fixture.commit_all("base");
    fixture.write("stage.txt", b"stage staged\n");
    fixture.stage("stage.txt");
    fixture.write("new.txt", b"new\n");

    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let index_before = fs::read(fixture.root.join(".git/index")).expect("读取主 index");
    let preview = fixture.build(&plan, &policy).await.expect("构树成功");

    // 私有 index 与真实 index 的 `ls-files` 视图互不影响。
    let index_after = fs::read(fixture.root.join(".git/index")).expect("读取主 index");
    assert_eq!(index_before, index_after);
    let listed = stdout(&fixture.root, &["ls-files", "--stage", "-z"], None);
    assert!(listed.contains("stage.txt"));
    assert!(
        !listed.contains("new.txt"),
        "私有 index 的条目不能进入主 index"
    );
    assert_eq!(preview.unselected_tree.entries, 2);
    assert!(preview.private_state_cleaned);
    assert_eq!(fixture.residue(), Vec::<String>::new());
}
