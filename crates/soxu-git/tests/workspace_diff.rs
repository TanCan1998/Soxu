#![cfg(any(target_os = "linux", windows))]

//! Issue #311：`soxu-git` 工作树基准（`HEAD` / 本地 ref / 完整提交 → 工作树）的只读边界。
//!
//! 覆盖口径：文件清单与单文件 patch、1 MiB 审阅预算、ref 白名单与 `check-ref-format`、
//! unborn HEAD、未跟踪/被忽略遗漏、路径越界、端点形态不混用、以及全程零写入。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use soxu_git::{
    DiffOutput, DiffReview, FixedDiffEndpoint, FixedDiffError, FixedDiffIncomplete, FixedDiffKind,
    GitProbe,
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
            "soxu-workspace-diff-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("夹具目录");
        let root = dir.join("worktree");
        fs::create_dir(&root).expect("工作树目录");
        git(&root, &["init", "--initial-branch=main"]);
        git(&root, &["config", "user.name", "Fixture"]);
        git(&root, &["config", "user.email", "fixture@soxu.invalid"]);
        git(&root, &["config", "core.autocrlf", "false"]);
        Self { dir, root }
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let target = self.root.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("夹具目录链");
        }
        fs::write(target, content).expect("写入夹具");
    }

    fn commit(&self, message: &str) {
        git(&self.root, &["add", "--", "."]);
        git(&self.root, &["commit", "-m", message]);
    }

    /// 应用状态目录：Linux 侧必须为独占权限（0700），与生产前置一致。
    fn state_dir(&self) -> PathBuf {
        let state = self.dir.join("state");
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&state)
                .expect("独占应用状态目录");
        }
        #[cfg(windows)]
        fs::create_dir(&state).expect("应用状态目录");
        state
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn command(root: &Path, args: &[&str]) -> Output {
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
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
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

fn git_oid(root: &Path, reference: &str) -> String {
    String::from_utf8(git(root, &["rev-parse", reference]))
        .expect("OID 文本")
        .trim()
        .to_owned()
}

fn probe() -> GitProbe {
    GitProbe::discover().expect("可信 Git")
}

fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    fn walk(root: &Path, base: &Path, out: &mut Vec<(PathBuf, Vec<u8>, SystemTime)>) {
        let mut entries = fs::read_dir(root)
            .expect("目录")
            .map(|entry| entry.expect("条目"))
            .collect::<Vec<_>>();
        entries.sort_by_key(fs::DirEntry::path);
        for entry in entries {
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).expect("元数据");
            if metadata.is_dir() {
                walk(&path, base, out);
            } else {
                out.push((
                    path.strip_prefix(base).expect("相对路径").to_owned(),
                    fs::read(&path).expect("文件字节"),
                    metadata.modified().expect("修改时间"),
                ));
            }
        }
    }
    let mut result = Vec::new();
    walk(root, root, &mut result);
    result
}

/// HEAD → 工作树：文件清单、端点身份、未跟踪遗漏与单文件真实行文本。
#[tokio::test]
async fn head_to_worktree_lists_changes_and_reviews_real_lines() {
    let f = Fixture::new();
    f.write(".gitignore", b"cache.me\n");
    f.write("note.txt", b"committed\n");
    f.write("keep.txt", b"keep\n");
    f.commit("fixture");
    let head = git_oid(&f.root, "HEAD");
    f.write("note.txt", b"updated\nsecond\n");
    f.write("scratch.txt", b"untracked\n");
    f.write("cache.me", b"ignored\n");
    let before = snapshot(&f.root);

    let result = probe()
        .readonly_worktree_fixed_diff(&f.root, FixedDiffEndpoint::Head, &[], DiffOutput::Metadata)
        .await
        .expect("HEAD → 工作树比较");
    assert_eq!(snapshot(&f.root), before, "工作区 Diff 必须零写入");

    // 基准端是固定提交身份，工作树端只有可变动观察身份。
    assert_eq!(result.base.commit_oid.as_deref(), Some(head.as_str()));
    assert!(result.base.tree_oid.is_some());
    assert!(!result.base.mutable);
    assert_eq!(result.head.commit_oid, None, "工作树端不得伪造提交身份");
    assert_eq!(result.head.tree_oid, None);
    assert!(result.head.mutable);
    assert_eq!(
        result.head.worktree.root,
        fs::canonicalize(&f.root).expect("规范化工作树")
    );

    // 未跟踪与被忽略路径进遗漏通道，且不参与比较。
    assert!(
        result
            .incomplete_reason
            .contains(&FixedDiffIncomplete::UntrackedWorktreePaths)
    );
    let omissions = &result.head_coverage.untracked_paths;
    assert!(
        omissions.contains(&b"scratch.txt".to_vec()),
        "{omissions:?}"
    );
    assert!(omissions.contains(&b"cache.me".to_vec()), "{omissions:?}");
    assert!(!omissions.contains(&b"note.txt".to_vec()));
    assert!(!omissions.contains(&b"keep.txt".to_vec()));

    assert_eq!(result.changes.len(), 1, "{:?}", result.changes);
    assert_eq!(result.changes[0].path, b"note.txt".to_vec());
    assert_eq!(result.changes[0].kind, FixedDiffKind::Modified);
    assert_eq!(result.changes[0].additions, Some(2));
    assert_eq!(result.changes[0].deletions, Some(1));

    // 单文件审阅返回真实行文本，而不是统计。
    let review = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::Head,
            &[b"note.txt" as &[u8]],
            DiffOutput::Review(b"note.txt"),
        )
        .await
        .expect("单文件审阅");
    let Some(DiffReview::Text(patch)) = &review.review else {
        panic!("期望文本审阅: {:?}", review.review);
    };
    let patch = String::from_utf8_lossy(patch);
    assert!(patch.contains("+updated"), "{patch}");
    assert!(patch.contains("-committed"), "{patch}");
    assert!(!patch.contains("keep.txt"), "补丁不得包含未授权文件");
    assert_eq!(snapshot(&f.root), before, "审阅也必须零写入");
}

/// 本地 ref 白名单：只接受 `HEAD`、完整 OID 与 `refs/heads|tags|remotes/` 完整 ref。
#[tokio::test]
async fn base_ref_whitelist_is_enforced_by_git() {
    let f = Fixture::new();
    f.write("note.txt", b"one\n");
    f.commit("first");
    let head = git_oid(&f.root, "HEAD");
    f.write("note.txt", b"two\n");

    let result = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::AuthorizedBaseRef("refs/heads/main"),
            &[],
            DiffOutput::Metadata,
        )
        .await
        .expect("完整本地 ref 必须可用");
    assert_eq!(result.base.commit_oid.as_deref(), Some(head.as_str()));

    let result = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::AuthorizedBaseRef("HEAD"),
            &[],
            DiffOutput::Metadata,
        )
        .await
        .expect("HEAD 必须可用");
    assert_eq!(result.base.commit_oid.as_deref(), Some(head.as_str()));

    let result = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::AuthorizedBaseRef(head.as_str()),
            &[],
            DiffOutput::Metadata,
        )
        .await
        .expect("完整 OID 必须可用");
    assert_eq!(result.base.commit_oid.as_deref(), Some(head.as_str()));

    let shortened = head[..8].to_owned();
    for reference in [
        "main",
        shortened.as_str(),
        "refs/soxu/private/checkpoint",
        "refs/heads/main~1",
        "HEAD~1",
        "refs/heads/",
        "",
    ] {
        let error = probe()
            .readonly_worktree_fixed_diff(
                &f.root,
                FixedDiffEndpoint::AuthorizedBaseRef(reference),
                &[],
                DiffOutput::Metadata,
            )
            .await
            .expect_err("非法 ref 必须拒绝");
        assert!(
            matches!(error, FixedDiffError::InvalidBaseRef),
            "{reference}: {error:?}"
        );
    }

    let error = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::AuthorizedBaseRef("refs/heads/does-not-exist"),
            &[],
            DiffOutput::Metadata,
        )
        .await
        .expect_err("不存在的 ref");
    assert!(matches!(error, FixedDiffError::MissingBaseRef), "{error:?}");

    // 私有 ref 上的提交不能冒充公开基提交。
    git(&f.root, &["commit", "--allow-empty", "-m", "private"]);
    let private = git_oid(&f.root, "HEAD");
    git(&f.root, &["update-ref", "refs/soxu/hidden", &private]);
    git(&f.root, &["reset", "--hard", "HEAD~1"]);
    git(&f.root, &["update-ref", "-d", "refs/heads/main"]);
    git(&f.root, &["update-ref", "refs/heads/main", &head]);
    let error = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::AuthorizedBaseRef(private.as_str()),
            &[],
            DiffOutput::Metadata,
        )
        .await
        .expect_err("私有 ref 提交不可达");
    assert!(
        matches!(error, FixedDiffError::UnreachableCommit),
        "{error:?}"
    );
}

/// unborn 仓库无法表达「未提交改动」基准，必须显式拒绝而不是用空树冒充。
#[tokio::test]
async fn unborn_head_is_rejected_explicitly() {
    let f = Fixture::new();
    f.write("first.txt", b"one\n");
    let error = probe()
        .readonly_worktree_fixed_diff(&f.root, FixedDiffEndpoint::Head, &[], DiffOutput::Metadata)
        .await
        .expect_err("unborn HEAD");
    assert!(matches!(error, FixedDiffError::UnbornHead), "{error:?}");
}

/// 1 MiB 单文件预算：超限整体不返回补丁，并显式登记 `ReviewBudget`。
#[tokio::test]
async fn oversized_review_hits_the_budget_instead_of_returning_half_a_patch() {
    let f = Fixture::new();
    let mut large = String::new();
    for index in 0..50_000u32 {
        large.push_str(&format!("line {index}\n"));
    }
    f.write("big.txt", large.as_bytes());
    f.write("binary.dat", [0u8, 1, 2, 3]);
    f.write("keep.txt", b"keep\n");
    f.commit("fixture");
    // 整文件重写：补丁本身（而非文件大小）必须超过 1 MiB 才命中审阅预算。
    let mut rewritten = String::new();
    for index in 0..50_000u32 {
        rewritten.push_str(&format!("changed {index}\n"));
    }
    f.write("big.txt", rewritten.as_bytes());
    f.write("binary.dat", [0u8, 9, 9, 9]);

    let result = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::Head,
            &[b"big.txt" as &[u8]],
            DiffOutput::Review(b"big.txt"),
        )
        .await
        .expect("超限审阅不是错误");
    assert_eq!(result.review, None, "不得返回半份补丁");
    assert!(
        result
            .incomplete_reason
            .contains(&FixedDiffIncomplete::ReviewBudget),
        "{:?}",
        result.incomplete_reason
    );
    // 行统计仍然保留：预算不撤销已固定的元数据事实。
    assert_eq!(result.changes.len(), 1);
    assert!(result.changes[0].additions.is_some());

    let binary = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::Head,
            &[b"binary.dat" as &[u8]],
            DiffOutput::Review(b"binary.dat"),
        )
        .await
        .expect("二进制审阅");
    assert_eq!(binary.review, Some(DiffReview::Binary));

    let unchanged = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::Head,
            &[b"keep.txt" as &[u8]],
            DiffOutput::Review(b"keep.txt"),
        )
        .await
        .expect("未变更审阅");
    assert_eq!(unchanged.review, Some(DiffReview::Unchanged));
}

/// 路径越界与未授权审阅在任何 Git 查询之前就被拒绝。
#[tokio::test]
async fn unauthorized_paths_are_rejected() {
    let f = Fixture::new();
    f.write("tracked.txt", b"one\n");
    f.commit("fixture");
    f.write("scratch.txt", b"untracked\n");

    for path in [
        b"../escape.txt".as_slice(),
        b"/absolute.txt",
        b".git/config",
        b"nested\\windows.txt",
    ] {
        let error = probe()
            .readonly_worktree_fixed_diff(
                &f.root,
                FixedDiffEndpoint::Head,
                &[path],
                DiffOutput::Metadata,
            )
            .await
            .expect_err("越界路径");
        assert!(
            matches!(
                error,
                FixedDiffError::Diff(soxu_git::DiffError::InvalidPath)
                    | FixedDiffError::Diff(soxu_git::DiffError::Unsupported(_))
                    | FixedDiffError::Diff(soxu_git::DiffError::Limit(_))
            ),
            "{:?}: {error:?}",
            String::from_utf8_lossy(path)
        );
    }

    // 未跟踪路径不在可比较集合内。
    let error = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::Head,
            &[b"scratch.txt" as &[u8]],
            DiffOutput::Metadata,
        )
        .await
        .expect_err("未跟踪路径");
    assert!(
        matches!(
            error,
            FixedDiffError::Diff(soxu_git::DiffError::UntrackedPath)
        ),
        "{error:?}"
    );

    // 审阅路径必须在本批精确授权集合内。
    let error = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::Head,
            &[b"tracked.txt" as &[u8]],
            DiffOutput::Review(b"other.txt"),
        )
        .await
        .expect_err("未授权审阅");
    assert!(
        matches!(
            error,
            FixedDiffError::Diff(soxu_git::DiffError::UnauthorizedReview)
        ),
        "{error:?}"
    );
}

/// 端点形态不混用：Checkpoint 走固定端点入口，可变基准走工作树入口。
#[tokio::test]
async fn endpoint_kinds_are_not_interchangeable() {
    let f = Fixture::new();
    f.write("note.txt", b"one\n");
    f.commit("fixture");
    let state = f.state_dir();
    let scope = soxu_git::CheckpointScope::new();
    let record = probe()
        .capture_checkpoint(
            &f.root,
            &soxu_git::CheckpointOptions {
                state_directory: state.clone(),
                scope: scope.clone(),
                turn_index: 1,
                policy: soxu_git::CheckpointPolicy::default(),
            },
        )
        .await
        .expect("捕获检查点");

    let error = probe()
        .readonly_worktree_fixed_diff(
            &f.root,
            FixedDiffEndpoint::AuthorizedCheckpoint {
                state_directory: state.as_path(),
                scope: &scope,
                checkpoint_id: record.checkpoint_id.as_str(),
            },
            &[],
            DiffOutput::Metadata,
        )
        .await
        .expect_err("工作树入口不接受 Checkpoint 端点");
    assert!(
        matches!(error, FixedDiffError::UnauthorizedCheckpoint),
        "{error:?}"
    );

    let error = probe()
        .readonly_checkpoint_diff(&f.root, FixedDiffEndpoint::Head, &[], DiffOutput::Metadata)
        .await
        .expect_err("Checkpoint 入口不接受 HEAD 端点");
    assert!(
        matches!(error, FixedDiffError::UnauthorizedCheckpoint),
        "{error:?}"
    );
}
