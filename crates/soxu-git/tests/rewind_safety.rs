#![cfg(any(target_os = "linux", windows))]

//! Rewind Safety Snapshot 的良性夹具验收：私有 ref、原 index 树、零遗漏阻断、
//! 单写者、以及记录写入中断后的重启核验。全部使用真实 Git 夹具。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use soxu_git::{
    CheckpointScope, GitProbe, SafetyBlockReason, SafetyError, SafetyLifecycle, SafetyOptions,
    SafetyProtectionState, SafetyRetentionPolicy, SafetyStage, SafetyUntrackedPolicy,
    SafetyVerificationState,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
    state: PathBuf,
    scope: CheckpointScope,
}

impl Fixture {
    fn new(format: &str) -> Self {
        let base = fs::canonicalize(std::env::temp_dir()).expect("临时目录");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("时钟")
            .as_nanos();
        let dir = base.join(format!(
            "soxu-rewind-safety-{}-{stamp}-{}",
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
            &["init", "--initial-branch=main", "--object-format", format],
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

    fn commit(&self) {
        git(&self.root, &["add", "--", "."]);
        git(&self.root, &["commit", "-m", "fixture"]);
    }

    fn options(&self) -> SafetyOptions {
        SafetyOptions::new(self.state.clone(), self.scope.clone())
    }

    /// 包含持久 Intent 的操作目录（阻断路径不存在该目录）。
    fn operation(&self) -> PathBuf {
        self.operations()
            .into_iter()
            .find(|path| path.join("intent").is_file())
            .expect("持久 Safety Intent")
    }

    fn operations(&self) -> Vec<PathBuf> {
        fs::read_dir(&self.state)
            .expect("列举状态目录")
            .map(|entry| entry.expect("操作目录").path())
            .filter(|path| path.is_dir())
            .collect()
    }

    fn refs(&self) -> Vec<String> {
        String::from_utf8(git(
            &self.root,
            &["for-each-ref", "--format=%(refname)", "refs/soxu/safety"],
        ))
        .expect("ref 清单")
        .lines()
        .map(str::to_owned)
        .collect()
    }

    fn show(&self, oid: &str, path: &str) -> Vec<u8> {
        git(&self.root, &["show", &format!("{oid}:{path}")])
    }

    fn tree_has(&self, oid: &str, path: &str) -> bool {
        command(&self.root, &["cat-file", "-e", &format!("{oid}:{path}")])
            .status
            .success()
    }

    /// 阻断必须同时“零 ref、零记录”。
    fn assert_unpublished(&self) {
        let mut refs = git(
            &self.root,
            &["for-each-ref", "--format=%(refname)", "refs/soxu"],
        );
        refs.extend(git(
            &self.root,
            &["for-each-ref", "--format=%(refname)", "refs/soxu/safety"],
        ));
        assert!(refs.is_empty(), "存在半成品私有 ref");
        for directory in self.operations() {
            assert!(!directory.join("intent").exists(), "存在半成品 Intent");
            assert!(!directory.join("record").exists(), "存在半成品记录");
        }
    }

    fn assert_untouched(&self, before: &Observed, branch: &[u8], head: &[u8]) {
        assert_eq!(&observe(self), before, "工作树/index/HEAD 字节发生变化");
        assert_eq!(
            git(&self.root, &["rev-parse", "--verify", "refs/heads/main"]),
            branch
        );
        assert_eq!(git(&self.root, &["rev-parse", "HEAD"]), head);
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
    note: Vec<u8>,
    staged: Vec<u8>,
    status: Vec<u8>,
}

fn observe(fixture: &Fixture) -> Observed {
    Observed {
        head: fs::read(fixture.root.join(".git/HEAD")).expect("观测 HEAD"),
        index: fs::read(fixture.root.join(".git/index")).expect("观测主 index"),
        note: fs::read(fixture.root.join("note.txt")).expect("观测工作树"),
        staged: fs::read(fixture.root.join("staged-only.txt")).expect("观测暂存路径"),
        status: git(
            &fixture.root,
            &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
        ),
    }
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

#[tokio::test]
async fn captures_both_trees_without_touching_user_state() {
    let f = Fixture::new("sha1");
    f.write("note.txt", b"base\n");
    f.write("gone.txt", b"remove me\n");
    f.commit();
    f.write("note.txt", b"staged\n");
    git(&f.root, &["add", "--", "note.txt"]);
    f.write("note.txt", b"live\n");
    f.write("staged-only.txt", b"staged new\n");
    git(&f.root, &["add", "--", "staged-only.txt"]);
    f.write("untracked.txt", b"untracked\n");
    fs::remove_file(f.root.join("gone.txt")).expect("删除夹具路径");

    let before = observe(&f);
    let branch = git(&f.root, &["rev-parse", "--verify", "refs/heads/main"]);
    let head = git(&f.root, &["rev-parse", "HEAD"]);
    let mut options = f.options();
    options.retention = SafetyRetentionPolicy::Until {
        retain_until: "2030-01-02T03:04:05Z"
            .parse::<DateTime<Utc>>()
            .expect("固定保留期限"),
    };
    let record = probe()
        .capture_safety_snapshot(&f.root, &options)
        .await
        .expect("捕获 Safety 快照");

    assert!(record.durable());
    assert_eq!(record.lifecycle, SafetyLifecycle::Published);
    assert_eq!(record.worktree, SafetyProtectionState::Durable);
    assert_eq!(record.index, SafetyProtectionState::Durable);
    assert_eq!(record.verification, SafetyVerificationState::Verified);
    assert_eq!(record.domain.untracked, SafetyUntrackedPolicy::Exclude);
    assert_eq!(record.domain.untracked_included, 0);
    assert_eq!(record.domain.tracked_paths, 3);
    assert!(record.coverage.complete);
    assert!(record.coverage.omissions.is_empty());
    assert_eq!(record.retention, options.retention);
    assert_eq!(record.main_index_backup.as_deref(), Some("main-index"));

    // 两个私有 ref 均可在真实仓库中解析，且指向记录的 commit。
    let mut refs = f.refs();
    refs.sort();
    assert_eq!(
        refs,
        vec![record.index_ref.clone(), record.worktree_ref.clone()]
    );
    assert_eq!(
        git(&f.root, &["rev-parse", "--verify", &record.worktree_ref]),
        format!("{}\n", record.worktree_oid).into_bytes()
    );
    assert_eq!(
        git(&f.root, &["rev-parse", "--verify", &record.index_ref]),
        format!("{}\n", record.index_oid).into_bytes()
    );
    // 工作树树保存工作树字节；index 树保存暂存字节。
    assert_eq!(f.show(&record.worktree_oid, "note.txt"), b"live\n");
    assert_eq!(f.show(&record.index_oid, "note.txt"), b"staged\n");
    assert_eq!(
        f.show(&record.worktree_oid, "staged-only.txt"),
        b"staged new\n"
    );
    assert_eq!(
        f.show(&record.index_oid, "staged-only.txt"),
        b"staged new\n"
    );
    assert_eq!(f.show(&record.index_oid, "gone.txt"), b"remove me\n");
    assert!(!f.tree_has(&record.worktree_oid, "gone.txt"));
    assert!(!f.tree_has(&record.worktree_oid, "untracked.txt"));
    assert!(
        record
            .coverage
            .included
            .iter()
            .any(|item| item.path == b"note.txt" && item.representation == "raw-blob")
    );

    // index 树必须等于捕获前主 index 的 stage-0 树：用字节副本独立复算。
    let copy = f.dir.join("index-copy");
    fs::copy(f.root.join(".git/index"), &copy).expect("复制主 index");
    let expected = git_index(&f.root, &copy, &["write-tree"]);
    assert_eq!(
        record.index_tree_oid,
        String::from_utf8(expected).expect("树 OID").trim_end()
    );
    assert_eq!(
        record.parent_oid.as_deref(),
        Some(String::from_utf8(head.clone()).expect("HEAD").trim_end())
    );

    // 不变量：HEAD、用户分支、主 index 字节、工作树与状态全部不变。
    assert_eq!(&observe(&f), &before);
    f.assert_untouched(&before, &branch, &head);
    assert!(!f.root.join(".git/logs/refs/soxu").exists());

    // 记录可重开且完全一致（含保留期限）。不移动任何引用。
    assert_eq!(
        probe()
            .inspect_safety_snapshot(&f.root, f.operation())
            .await
            .expect("重开 Safety 记录"),
        record
    );
}

fn git_index(root: &Path, index: &Path, args: &[&str]) -> Vec<u8> {
    // Windows 的 `\\?\` 前缀会让 Git 在派生 `<index>.lock` 时报 Invalid argument。
    let index = {
        let text = index.to_string_lossy().into_owned();
        #[cfg(windows)]
        {
            text.strip_prefix(r"\\?\")
                .map(str::to_owned)
                .unwrap_or(text)
        }
        #[cfg(not(windows))]
        {
            text
        }
    };
    let out = base_command(root)
        .env("GIT_INDEX_FILE", index)
        .args(args)
        .output()
        .expect("运行夹具 Git");
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[tokio::test]
async fn binary_content_is_captured_never_omitted() {
    let f = Fixture::new("sha1");
    f.write("blob.bin", b"\x00\x01binary-before\n");
    f.commit();
    f.write("blob.bin", b"\x00\xff\xfe\x00binary-after\n");
    let record = probe()
        .capture_safety_snapshot(&f.root, &f.options())
        .await
        .expect("二进制也必须纳入");
    assert_eq!(
        f.show(&record.worktree_oid, "blob.bin"),
        b"\x00\xff\xfe\x00binary-after\n"
    );
    assert!(record.coverage.complete);
    let covered = record
        .coverage
        .included
        .iter()
        .find(|item| item.path == b"blob.bin")
        .expect("二进制路径被纳入");
    assert_eq!(covered.representation, "raw-blob");
    assert_eq!(covered.bytes, 17);
}

#[tokio::test]
async fn total_budget_blocks_without_publishing_anything() {
    let f = Fixture::new("sha1");
    f.write("big.txt", vec![b'x'; 4096]);
    f.commit();
    f.write("big.txt", vec![b'y'; 4096]);
    let mut options = f.options();
    options.policy.max_total_bytes = 1024;
    match probe().capture_safety_snapshot(&f.root, &options).await {
        Err(SafetyError::Blocked(block)) => {
            assert_eq!(block.reason, SafetyBlockReason::TotalBudget);
            assert!(!block.refs_published);
            assert_eq!(block.worktree, SafetyProtectionState::Incomplete);
            assert_eq!(block.verification, SafetyVerificationState::Failed);
            assert_eq!(block.snapshot().worktree, SafetyProtectionState::Incomplete);
        }
        other => panic!("期望预算阻断，实际：{other:?}"),
    }
    f.assert_unpublished();
}

#[tokio::test]
async fn unreadable_tracked_file_blocks() {
    let f = Fixture::new("sha1");
    f.write("locked.txt", b"locked\n");
    f.commit();
    #[cfg(windows)]
    let _hold = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(f.root.join("locked.txt"))
            .expect("独占打开夹具文件")
    };
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(f.root.join("locked.txt"), fs::Permissions::from_mode(0o000))
            .expect("撤销读取权限");
    }
    match probe().capture_safety_snapshot(&f.root, &f.options()).await {
        Err(SafetyError::Blocked(block)) => {
            assert_eq!(block.reason, SafetyBlockReason::Unreadable, "{block:?}");
        }
        Ok(_) if cfg!(target_os = "linux") => {
            eprintln!("跳过：当前用户仍可读取受限文件（多为 root）");
            return;
        }
        other => panic!("期望不可读阻断，实际：{other:?}"),
    }
    f.assert_unpublished();
}

#[tokio::test]
async fn tracked_gitlink_blocks() {
    let f = Fixture::new("sha1");
    f.write("file", b"base\n");
    f.commit();
    let nested = f.root.join("nested");
    fs::create_dir(&nested).expect("嵌套仓库目录");
    git(&nested, &["init", "--initial-branch=main"]);
    git(&nested, &["config", "user.name", "Fixture"]);
    git(&nested, &["config", "user.email", "fixture@soxu.invalid"]);
    fs::write(nested.join("inner"), b"inner\n").expect("嵌套内容");
    git(&nested, &["add", "--", "inner"]);
    git(&nested, &["commit", "-m", "inner"]);
    git(&f.root, &["add", "--", "nested"]);
    match probe().capture_safety_snapshot(&f.root, &f.options()).await {
        Err(SafetyError::Blocked(block)) => {
            assert_eq!(
                block.reason,
                SafetyBlockReason::InheritedSpecial,
                "{block:?}"
            );
        }
        other => panic!("期望 gitlink 阻断，实际：{other:?}"),
    }
    f.assert_unpublished();
}

#[tokio::test]
async fn untracked_nested_repository_blocks_under_explicit_policy() {
    let f = Fixture::new("sha1");
    f.write("file", b"base\n");
    f.commit();
    let nested = f.root.join("nested");
    fs::create_dir(&nested).expect("嵌套仓库目录");
    git(&nested, &["init", "--initial-branch=main"]);
    let mut options = f.options();
    options.untracked = SafetyUntrackedPolicy::IncludeUnignored;
    match probe().capture_safety_snapshot(&f.root, &options).await {
        Err(SafetyError::Blocked(block)) => {
            assert_eq!(
                block.reason,
                SafetyBlockReason::NestedRepository,
                "{block:?}"
            );
            assert_eq!(block.path.as_deref(), Some(b"nested".as_slice()));
        }
        other => panic!("期望嵌套仓库阻断，实际：{other:?}"),
    }
    f.assert_unpublished();
}

#[tokio::test]
async fn unmerged_index_blocks() {
    let f = Fixture::new("sha1");
    f.write("file", b"base\n");
    f.commit();
    git(&f.root, &["switch", "-c", "other"]);
    f.write("file", b"other\n");
    f.commit();
    git(&f.root, &["switch", "main"]);
    f.write("file", b"main\n");
    f.commit();
    assert!(!command(&f.root, &["merge", "other"]).status.success());
    fs::remove_file(f.root.join(".git/MERGE_HEAD")).expect("单独测试 Unmerged index");
    match probe().capture_safety_snapshot(&f.root, &f.options()).await {
        Err(SafetyError::Blocked(block)) => {
            assert_eq!(
                block.reason,
                SafetyBlockReason::UnsupportedRepository,
                "{block:?}"
            );
            assert!(block.detail.contains("Unmerged"), "{}", block.detail);
        }
        other => panic!("期望 Unmerged 阻断，实际：{other:?}"),
    }
    f.assert_unpublished();
}

// 第一次捕获必须停在 Captured 阶段才能观察单写者冲突。观察钩子是同步阻塞的，
// 因此把它放进独立线程与独立 runtime，避免与测试自身 runtime 的调度互相等待
// （Linux 上单/双 worker 的 async 版本会永久挂起）。
#[test]
fn second_capture_on_same_worktree_is_rejected() {
    let f = Fixture::new("sha1");
    f.write("file", b"base\n");
    f.commit();
    f.write("file", b"modified\n");
    let (reached_tx, reached_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let root = f.root.clone();
    let options = f.options();
    let first = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("独立 runtime");
        runtime.block_on(async move {
            probe()
                .capture_safety_snapshot_observed(&root, &options, move |stage| {
                    if stage == SafetyStage::Captured {
                        reached_tx.send(()).expect("通知主控");
                        release_rx.recv().expect("等待放行");
                    }
                })
                .await
        })
    });
    reached_rx
        .recv_timeout(Duration::from_secs(60))
        .expect("第一次捕获进入 Captured");
    let second = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("测试 runtime")
        .block_on(async { probe().capture_safety_snapshot(&f.root, &f.options()).await });
    match second {
        Err(SafetyError::Busy) => {}
        other => panic!("期望单写者冲突，实际：{other:?}"),
    }
    release_tx.send(()).expect("放行第一次捕获");
    let record = first
        .join()
        .expect("捕获线程未崩溃")
        .expect("第一次捕获成功");
    assert!(record.durable());
    assert_eq!(f.refs().len(), 2);
}

#[tokio::test]
async fn interrupted_record_write_leaves_previous_stage_intact() {
    let f = Fixture::new("sha1");
    f.write("file", b"base\n");
    f.commit();
    f.write("file", b"modified\n");
    let result = probe()
        .capture_safety_snapshot_observed(&f.root, &f.options(), |stage| {
            if stage == SafetyStage::IntentDurable {
                fs::write(
                    f.operation().join("record.pending"),
                    b"interrupted publication",
                )
                .expect("模拟进程中断");
            }
        })
        .await;
    assert!(matches!(result, Err(SafetyError::Io(_))), "{result:?}");
    let operation = f.operation();
    assert!(operation.join("record.pending").exists());
    assert!(!operation.join("record").exists());
    let reopened = probe()
        .inspect_safety_snapshot(&f.root, operation)
        .await
        .expect("重启只读核验");
    // ref 已发布但记录未落盘：lifecycle 由 Intent 重建，验证状态保持 Pending。
    assert_eq!(reopened.lifecycle, SafetyLifecycle::Published);
    assert_eq!(reopened.verification, SafetyVerificationState::Pending);
    assert_eq!(reopened.worktree, SafetyProtectionState::Pending);
    assert_eq!(f.show(&reopened.worktree_oid, "file"), b"modified\n");
    assert_eq!(f.refs().len(), 2);
}

#[tokio::test]
async fn untracked_policy_scopes_the_recovery_domain() {
    let f = Fixture::new("sha1");
    f.write(".gitignore", b"ignored.dat\n");
    f.write("file", b"base\n");
    f.commit();
    f.write("untracked.dat", b"untracked\n");
    f.write("ignored.dat", b"ignored\n");
    let record = probe()
        .capture_safety_snapshot(&f.root, &f.options())
        .await
        .expect("默认策略捕获");
    assert_eq!(record.domain.untracked, SafetyUntrackedPolicy::Exclude);
    assert_eq!(record.domain.untracked_included, 0);
    assert!(!f.tree_has(&record.worktree_oid, "untracked.dat"));
    let ignored_included = record
        .coverage
        .included
        .iter()
        .any(|item| item.path == b"ignored.dat");
    assert!(!ignored_included);

    let mut options = f.options();
    options.untracked = SafetyUntrackedPolicy::IncludeUnignored;
    let record = probe()
        .capture_safety_snapshot(&f.root, &options)
        .await
        .expect("显式纳入 untracked");
    assert_eq!(record.domain.untracked_included, 1);
    assert_eq!(
        f.show(&record.worktree_oid, "untracked.dat"),
        b"untracked\n"
    );
    assert!(!f.tree_has(&record.worktree_oid, "ignored.dat"));
}
