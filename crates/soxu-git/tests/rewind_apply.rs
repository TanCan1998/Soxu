#![cfg(any(target_os = "linux", windows))]

//! Rewind 应用与验证的良性夹具验收：先 Safety 后写入、工作树原子替换、原 index 字节
//! 恢复、授权矩阵零写入、部分失败如实记录、单写者互斥，以及每一步对 HEAD、主 index、
//! 私有 ref 与域外路径的字节级核对。全部使用真实 Git 夹具。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{TimeDelta, Utc};
use soxu_git::{
    CheckpointOptions, CheckpointPolicy, CheckpointRecord, CheckpointScope, GitProbe,
    RewindApplyError, RewindApplyOptions, RewindApplyReport, RewindApplyStage, RewindApplyStatus,
    RewindApprovalTicket, RewindChangeKind, RewindObservationDrift, RewindObserved, RewindOptions,
    RewindPathOutcome, RewindPathResult, RewindPlan, RewindPreviewRequest, RewindTargetAction,
    RewindWorktreeTarget, SafetyOptions, SafetySnapshotRecord,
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
            "soxu-rewind-apply-{}-{stamp}-{}",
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

    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.root.join(path)).expect("读取夹具")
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

    fn apply_options(&self) -> RewindApplyOptions {
        RewindApplyOptions::new(self.state.clone())
    }

    fn request(&self, actions: Vec<RewindTargetAction>) -> RewindPreviewRequest {
        RewindPreviewRequest {
            workspace_id: self.scope.workspace_id().to_owned(),
            session_id: self.scope.session_id().to_owned(),
            actions,
        }
    }

    fn worktree_bytes(&self) -> BTreeMap<String, Vec<u8>> {
        let mut bytes = BTreeMap::new();
        for entry in fs::read_dir(&self.root).expect("列举工作树") {
            let entry = entry.expect("工作树条目");
            if entry.file_name() == ".git" {
                continue;
            }
            if entry.path().is_file() {
                bytes.insert(
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::read(entry.path()).expect("读取工作树文件"),
                );
            }
        }
        bytes
    }

    fn observe(&self) -> Observed {
        Observed {
            head: git(&self.root, &["rev-parse", "HEAD"]),
            index: fs::read(self.root.join(".git/index")).expect("观测主 index"),
            worktree: self.worktree_bytes(),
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

    /// 应用期间创建的 `safety-<digest>.lock`；Safety/应用共用同一把锁。
    fn writer_lock(&self) -> PathBuf {
        let locks = fs::read_dir(&self.state)
            .expect("列举状态目录")
            .map(|entry| entry.expect("状态条目").path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("safety-") && name.ends_with(".lock"))
            })
            .collect::<Vec<_>>();
        assert_eq!(locks.len(), 1, "预期恰好一把单写者锁：{locks:?}");
        locks[0].clone()
    }

    fn consumptions(&self) -> Vec<String> {
        fs::read_dir(&self.state)
            .expect("列举状态目录")
            .map(|entry| {
                entry
                    .expect("状态条目")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| name.starts_with("rewind-consumed-"))
            .collect()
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

/// 目标树中某路径的原始字节；不存在时返回 `None`。
fn tree_bytes(root: &Path, tree: &str, path: &str) -> Option<Vec<u8>> {
    let out = command(root, &["show", &format!("{tree}:{path}")]);
    out.status.success().then_some(out.stdout)
}

/// 用符号链接替掉目标路径；Windows 未开启开发者模式时可能因权限拒绝创建。
fn replace_with_symlink(root: &Path, target: &str, name: &str) -> std::io::Result<()> {
    let link = root.join(name);
    fs::remove_file(&link)?;
    #[cfg(windows)]
    return std::os::windows::fs::symlink_file(target, &link);
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(target, &link)
}

fn one_byte_each(fixture: &Fixture) {
    fixture.write("a.txt", b"a1\n");
    fixture.write("b.txt", b"b1\n");
    fixture.write("c.txt", b"c1\n");
    fixture.commit("base");
}

fn edited_each(fixture: &Fixture) {
    fixture.write("a.txt", b"a2\n");
    fixture.write("b.txt", b"b2\n");
    fixture.write("c.txt", b"c2\n");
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

async fn plan_and_ticket(
    fixture: &Fixture,
    actions: Vec<RewindTargetAction>,
    key: &str,
) -> (RewindPlan, RewindApprovalTicket) {
    let request = fixture.request(actions);
    let plan = probe()
        .preview_rewind(&fixture.root, &request, &fixture.rewind_options())
        .await
        .expect("预览 Rewind");
    assert!(plan.executable(), "预览存在阻断项：{:?}", plan.blockers);
    let ticket = plan.approve(key).expect("签发票据");
    (plan, ticket)
}

fn outcome_of<'a>(report: &'a RewindApplyReport, path: &str) -> &'a RewindPathResult {
    report
        .paths
        .iter()
        .find(|result| result.path == path.as_bytes())
        .unwrap_or_else(|| panic!("报告缺少 {path}：{:?}", report.paths))
}

#[tokio::test]
async fn restores_three_kinds_with_safety_and_preserves_head_and_index() {
    let fixture = Fixture::new("sha1");
    fixture.write("note.txt", b"base\n");
    fixture.write("gone.txt", b"remove me\n");
    fixture.write("keep.txt", b"keep\n");
    fixture.write("vanish.txt", b"vanish me\n");
    fixture.commit("base");
    // 捕获前删除：Checkpoint 的覆盖域记录该 tracked 路径为删除。
    fixture.remove("vanish.txt");
    let record = checkpoint(&fixture).await;
    // 捕获之后再产生三类变化：改写、恢复、重建。
    fixture.write("note.txt", b"edited\n");
    fixture.remove("gone.txt");
    fixture.write("vanish.txt", b"recreated\n");
    // 域外路径：捕获之后才出现的 untracked 文件，绝不能被触碰。
    fixture.write("later.txt", b"outside domain\n");

    let (plan, ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-worktree",
    )
    .await;
    let head_before = git(&fixture.root, &["rev-parse", "HEAD"]);
    let index_before = fixture.read(".git/index");
    let refs_before = git(
        &fixture.root,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/soxu",
        ],
    );

    let report = probe()
        .apply_rewind(&fixture.root, &plan, &ticket, &fixture.apply_options())
        .await
        .expect("应用 Rewind");

    assert_eq!(report.status, RewindApplyStatus::Completed, "{report}");
    assert!(report.safety_durable, "{report:?}");
    let safety_id = report.safety_id.clone().expect("Safety ID");
    assert_eq!(report.head_after, report.head_before);
    assert_eq!(report.index_digest_after, report.index_digest_before);

    // 三类路径恢复后的字节与目标树逐字节一致。
    for path in ["note.txt", "gone.txt", "keep.txt"] {
        assert_eq!(
            Some(fixture.read(path)),
            tree_bytes(&fixture.root, &record.worktree_tree_oid, path),
            "{path} 必须与目标树字节一致"
        );
    }
    assert_eq!(
        tree_bytes(&fixture.root, &record.worktree_tree_oid, "vanish.txt"),
        None
    );
    assert!(!fixture.root.join("vanish.txt").exists());
    // 域外 untracked 路径原样保留。
    assert_eq!(fixture.read("later.txt"), b"outside domain\n");

    assert_eq!(
        outcome_of(&report, "note.txt").outcome,
        RewindPathOutcome::Applied
    );
    assert_eq!(
        outcome_of(&report, "gone.txt").outcome,
        RewindPathOutcome::Applied
    );
    assert_eq!(
        outcome_of(&report, "vanish.txt").outcome,
        RewindPathOutcome::Applied
    );
    assert_eq!(
        outcome_of(&report, "keep.txt").outcome,
        RewindPathOutcome::Skipped
    );
    for path in &report.paths {
        assert!(
            path.observed_after.is_some(),
            "每条路径都必须现场复核：{path:?}"
        );
    }
    let vanish = outcome_of(&report, "vanish.txt");
    assert_eq!(vanish.observed_after, Some(RewindObserved::Absent));

    // HEAD、主 index 与既有私有 ref 全部不变；新增的只有 Safety。
    assert_eq!(git(&fixture.root, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(fixture.read(".git/index"), index_before);
    let refs_after = git(
        &fixture.root,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/soxu",
        ],
    );
    let refs_text = String::from_utf8(refs_after).expect("ref 文本");
    for line in String::from_utf8(refs_before).expect("ref 文本").lines() {
        assert!(refs_text.contains(line), "既有 ref 发生变化：{line}");
    }
    assert!(refs_text.contains(&safety_id), "缺少本次 Safety ref");

    // Safety 可独立复检且持久。
    let safety_record = probe()
        .inspect_safety_snapshot(&fixture.root, &fixture.state.join(&safety_id))
        .await
        .expect("复检 Safety");
    assert!(safety_record.durable());
    assert_eq!(safety_record.operation_id, safety_id);
    assert_eq!(safety_record.workspace_id, fixture.scope.workspace_id());
    // 授权已持久化消费。
    assert_eq!(
        fixture.consumptions(),
        vec![format!("rewind-consumed-{}", plan.operation_id)]
    );

    // 恢复后工作树与 index 的差异只剩捕获前的那次 tracked 删除，域外 untracked 仍在。
    assert_eq!(
        git(&fixture.root, &["status", "--porcelain=v1"]),
        b" D vanish.txt\n?? later.txt\n"
    );
}

#[tokio::test]
async fn restores_main_index_bytes_from_safety_without_touching_worktree() {
    let fixture = Fixture::new("sha1");
    fixture.write("a.txt", b"one\n");
    fixture.write("b.txt", b"two\n");
    fixture.commit("base");
    fixture.write("a.txt", b"staged one\n");
    fixture.stage("a.txt");
    let record = safety(&fixture).await;
    let backup = fs::read(fixture.state.join(&record.operation_id).join("main-index"))
        .expect("Safety 主 index 备份");
    assert_eq!(backup.len() as u64, record.main_index_bytes);
    // Safety 之后再次改变暂存内容：恢复必须回到 Safety 记录的原字节。
    fixture.write("a.txt", b"restaged\n");
    fixture.stage("a.txt");
    assert_ne!(fixture.read(".git/index"), backup);

    let (plan, ticket) =
        plan_and_ticket(&fixture, vec![restore_index_safety(&record)], "idem-index").await;
    let head_before = git(&fixture.root, &["rev-parse", "HEAD"]);
    let worktree_before = fixture.worktree_bytes();

    let report = probe()
        .apply_rewind(&fixture.root, &plan, &ticket, &fixture.apply_options())
        .await
        .expect("应用 index 恢复");

    assert_eq!(report.status, RewindApplyStatus::Completed, "{report}");
    assert_eq!(
        fixture.read(".git/index"),
        backup,
        "主 index 字节必须等于记录"
    );
    assert_eq!(fixture.worktree_bytes(), worktree_before, "工作树不得改变");
    assert_eq!(git(&fixture.root, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(report.index_digest_after, record.before.index_digest);
    assert_ne!(report.index_digest_after, report.index_digest_before);
    assert_eq!(
        report.head_after, report.head_before,
        "index 恢复不得移动 HEAD"
    );
    assert!(
        report
            .paths
            .iter()
            .filter(|path| path.change != RewindChangeKind::Unchanged)
            .all(|path| path.outcome == RewindPathOutcome::Applied),
        "{:?}",
        report.paths
    );
}

#[tokio::test]
async fn authorization_matrix_rejects_every_mismatch_without_writing() {
    let fixture = Fixture::new("sha1");
    fixture.write("note.txt", b"base\n");
    fixture.write("gone.txt", b"remove me\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    fixture.write("note.txt", b"edited\n");
    fixture.remove("gone.txt");
    let (plan, ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-reject",
    )
    .await;
    let before = fixture.observe();

    // 过期：期限已过，摘要仍可复算。
    let mut expired = plan.clone();
    expired.expires_at = Utc::now() - TimeDelta::minutes(1);
    let mut expired_ticket = ticket.clone();
    expired_ticket.expires_at = expired.expires_at;
    let error = probe()
        .apply_rewind(
            &fixture.root,
            &expired,
            &expired_ticket,
            &fixture.apply_options(),
        )
        .await
        .expect_err("过期票据必须被拒绝");
    assert!(matches!(error, RewindApplyError::Rejected(_)), "{error}");

    // 计划摘要被改写。
    let mut tampered = plan.clone();
    tampered.plan_digest = "0".repeat(64);
    let error = probe()
        .apply_rewind(&fixture.root, &tampered, &ticket, &fixture.apply_options())
        .await
        .expect_err("摘要不符必须被拒绝");
    assert!(matches!(error, RewindApplyError::Invalid(_)), "{error}");

    // 票据批准的动作集合与计划不一致。
    let mut narrowed = ticket.clone();
    let paths = narrowed
        .approved_actions
        .first_mut()
        .expect("批准动作")
        .paths
        .pop()
        .expect("批准路径");
    let error = probe()
        .apply_rewind(&fixture.root, &plan, &narrowed, &fixture.apply_options())
        .await
        .expect_err("动作集合不符必须被拒绝");
    assert!(matches!(error, RewindApplyError::Rejected(_)), "{error}");
    assert!(!paths.is_empty(), "被裁剪的路径必须存在");

    // 全程零写入：工作树、HEAD、主 index、ref 与状态目录均不变。
    assert_eq!(fixture.observe(), before, "拒绝路径产生了写入");
    assert!(fixture.consumptions().is_empty(), "拒绝路径不得消费授权");
    assert_eq!(fixture.read("note.txt"), b"edited\n");
    assert!(
        !fixture.root.join("gone.txt").exists(),
        "拒绝路径不得重建被删除的夹具文件"
    );
}

#[tokio::test]
async fn records_partial_failure_and_keeps_safety_without_rollback() {
    let fixture = Fixture::new("sha1");
    one_byte_each(&fixture);
    let record = checkpoint(&fixture).await;
    edited_each(&fixture);
    let (plan, ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-partial",
    )
    .await;
    let head_before = git(&fixture.root, &["rev-parse", "HEAD"]);
    let index_before = fixture.read(".git/index");

    let mut injected = false;
    let report = probe()
        .apply_rewind_observed(
            &fixture.root,
            &plan,
            &ticket,
            &fixture.apply_options(),
            |stage| {
                if stage == RewindApplyStage::Rechecked && !injected {
                    injected = true;
                    // 重核之后、写入之前把一条目标路径替换成目录：类型冲突
                    // 必须如实记录为 Failed，不能静默跳过，也不能中止其他路径。
                    fs::remove_file(fixture.root.join("b.txt")).expect("测试移除");
                    fs::create_dir(fixture.root.join("b.txt")).expect("测试建目录");
                }
            },
        )
        .await
        .expect("部分失败仍返回报告");
    assert!(injected, "注入钩子未触发");

    assert_eq!(
        report.status,
        RewindApplyStatus::PartialNeedsRecovery,
        "{report}"
    );
    assert!(report.safety_durable, "Safety 必须已 durable");
    assert_eq!(
        outcome_of(&report, "a.txt").outcome,
        RewindPathOutcome::Applied
    );
    assert_eq!(
        outcome_of(&report, "c.txt").outcome,
        RewindPathOutcome::Applied
    );
    let blocked = outcome_of(&report, "b.txt");
    assert_eq!(blocked.outcome, RewindPathOutcome::Failed);
    assert!(
        blocked
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("普通文件")),
        "{blocked:?}"
    );
    assert_eq!(blocked.observed_after, Some(RewindObserved::Special));

    // 不自动回滚：已应用的路径保持恢复结果，被阻断路径保持现场。
    assert_eq!(fixture.read("a.txt"), b"a1\n");
    assert_eq!(fixture.read("c.txt"), b"c1\n");
    assert!(fixture.root.join("b.txt").is_dir());
    assert_eq!(git(&fixture.root, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(fixture.read(".git/index"), index_before);

    // Safety 必须保留且可复检。
    let safety_id = report.safety_id.clone().expect("Safety ID");
    let safety_record = probe()
        .inspect_safety_snapshot(&fixture.root, &fixture.state.join(&safety_id))
        .await
        .expect("复检 Safety");
    assert!(safety_record.durable());
    assert!(safety_record.coverage.complete);
    assert_eq!(
        fixture.consumptions(),
        vec![format!("rewind-consumed-{}", plan.operation_id)],
        "进入应用后授权已消费"
    );
}

#[tokio::test]
async fn second_apply_is_busy_until_writer_lock_is_released() {
    let fixture = Fixture::new("sha1");
    fixture.write("note.txt", b"base\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    fixture.write("note.txt", b"first edit\n");
    let (first_plan, first_ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-first",
    )
    .await;
    let first = probe()
        .apply_rewind(
            &fixture.root,
            &first_plan,
            &first_ticket,
            &fixture.apply_options(),
        )
        .await
        .expect("第一次应用");
    assert_eq!(first.status, RewindApplyStatus::Completed, "{first}");
    assert_eq!(fixture.read("note.txt"), b"base\n");

    fixture.write("note.txt", b"second edit\n");
    let (second_plan, second_ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-second",
    )
    .await;

    // 单写者：锁被占用时，第二个应用在写入之前得到 Busy。
    let lock = File::options()
        .read(true)
        .write(true)
        .open(fixture.writer_lock())
        .expect("打开单写者锁");
    lock.try_lock().expect("持有单写者锁");
    let error = probe()
        .apply_rewind(
            &fixture.root,
            &second_plan,
            &second_ticket,
            &fixture.apply_options(),
        )
        .await
        .expect_err("并发应用必须返回 Busy");
    assert!(matches!(error, RewindApplyError::Busy), "{error}");
    assert_eq!(fixture.read("note.txt"), b"second edit\n", "Busy 不得写入");
    assert!(
        !fixture
            .consumptions()
            .contains(&format!("rewind-consumed-{}", second_plan.operation_id)),
        "Busy 不得消费授权"
    );

    // 释放锁后同一计划与票据仍可应用（未被消费）。
    drop(lock);
    let second = probe()
        .apply_rewind(
            &fixture.root,
            &second_plan,
            &second_ticket,
            &fixture.apply_options(),
        )
        .await
        .expect("释放锁后应用");
    assert_eq!(second.status, RewindApplyStatus::Completed, "{second}");
    assert_eq!(fixture.read("note.txt"), b"base\n");
}

#[tokio::test]
async fn records_partial_failure_when_target_becomes_symlink() {
    let fixture = Fixture::new("sha1");
    fixture.write("a.txt", b"a1\n");
    fixture.write("b.txt", b"b1\n");
    fixture.write("c.txt", b"c1\n");
    fixture.write("link-target.txt", b"target\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    edited_each(&fixture);
    let (plan, ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-symlink",
    )
    .await;

    let mut linked = false;
    let report = probe()
        .apply_rewind_observed(
            &fixture.root,
            &plan,
            &ticket,
            &fixture.apply_options(),
            |stage| {
                if stage == RewindApplyStage::Rechecked && !linked {
                    linked =
                        replace_with_symlink(&fixture.root, "link-target.txt", "b.txt").is_ok();
                }
            },
        )
        .await
        .expect("部分失败仍返回报告");
    if !linked {
        eprintln!("当前环境不允许创建符号链接，跳过符号链接注入断言");
        return;
    }

    assert_eq!(
        report.status,
        RewindApplyStatus::PartialNeedsRecovery,
        "{report}"
    );
    assert_eq!(
        outcome_of(&report, "a.txt").outcome,
        RewindPathOutcome::Applied
    );
    let blocked = outcome_of(&report, "b.txt");
    assert_eq!(blocked.outcome, RewindPathOutcome::Failed);
    assert_eq!(blocked.observed_after, Some(RewindObserved::Special));
    assert!(
        fixture.root.join("b.txt").is_symlink(),
        "符号链接必须保持现场，不得被跟随或删除"
    );
    let safety_id = report.safety_id.clone().expect("Safety ID");
    assert!(
        probe()
            .inspect_safety_snapshot(&fixture.root, &fixture.state.join(&safety_id))
            .await
            .expect("复检 Safety")
            .durable()
    );
}

#[cfg(windows)]
#[tokio::test]
async fn records_partial_failure_when_target_file_is_exclusively_locked() {
    use std::cell::RefCell;
    use std::os::windows::fs::OpenOptionsExt;

    let fixture = Fixture::new("sha1");
    one_byte_each(&fixture);
    let record = checkpoint(&fixture).await;
    edited_each(&fixture);
    let (plan, ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-locked",
    )
    .await;

    let held: RefCell<Option<File>> = RefCell::new(None);
    let report = probe()
        .apply_rewind_observed(
            &fixture.root,
            &plan,
            &ticket,
            &fixture.apply_options(),
            |stage| {
                if stage == RewindApplyStage::Rechecked && held.borrow().is_none() {
                    // 不共享任何访问：应用侧打开该路径会被系统拒绝。
                    let file = File::options()
                        .read(true)
                        .share_mode(0)
                        .open(fixture.root.join("b.txt"))
                        .expect("独占打开目标路径");
                    *held.borrow_mut() = Some(file);
                }
            },
        )
        .await
        .expect("部分失败仍返回报告");

    assert_eq!(
        report.status,
        RewindApplyStatus::PartialNeedsRecovery,
        "{report}"
    );
    assert_eq!(
        outcome_of(&report, "a.txt").outcome,
        RewindPathOutcome::Applied
    );
    let blocked = outcome_of(&report, "b.txt");
    assert_eq!(blocked.outcome, RewindPathOutcome::Failed);
    assert!(
        blocked
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("占用") || detail.contains("不可读")),
        "{blocked:?}"
    );
    drop(held);
    assert_eq!(fixture.read("b.txt"), b"b2\n", "被占用路径不得被改写");
    assert_eq!(fixture.read("a.txt"), b"a1\n");
}

#[tokio::test]
async fn head_drift_during_apply_downgrades_to_partial_with_sanitized_detail() {
    let fixture = Fixture::new("sha1");
    fixture.write("note.txt", b"base\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    fixture.write("note.txt", b"edited\n");
    let (plan, ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-head-drift",
    )
    .await;
    let index_before = fixture.read(".git/index");

    let mut drifted = false;
    let report = probe()
        .apply_rewind_observed(
            &fixture.root,
            &plan,
            &ticket,
            &fixture.apply_options(),
            |stage| {
                if stage == RewindApplyStage::Rechecked && !drifted {
                    drifted = true;
                    // 执行期外部推进 HEAD：只用底层对象/引用命令，避免触碰主 index。
                    let head = String::from_utf8(git(&fixture.root, &["rev-parse", "HEAD"]))
                        .expect("HEAD 文本")
                        .trim()
                        .to_owned();
                    let tree = String::from_utf8(git(&fixture.root, &["rev-parse", "HEAD^{tree}"]))
                        .expect("tree 文本")
                        .trim()
                        .to_owned();
                    let commit = String::from_utf8(git(
                        &fixture.root,
                        &[
                            "commit-tree",
                            &tree,
                            "-p",
                            &head,
                            "-m",
                            "drift during rewind",
                        ],
                    ))
                    .expect("提交文本")
                    .trim()
                    .to_owned();
                    git(&fixture.root, &["update-ref", "HEAD", &commit]);
                }
            },
        )
        .await
        .expect("HEAD 漂移仍必须返回可恢复报告");
    assert!(drifted, "注入钩子未触发");

    assert_eq!(
        report.status,
        RewindApplyStatus::PartialNeedsRecovery,
        "{report}"
    );
    assert_eq!(
        report.observation_drift,
        vec![RewindObservationDrift::HeadChanged],
        "{report:?}"
    );
    assert_ne!(
        report.head_after, report.head_before,
        "HEAD 漂移必须如实记录应用前后 OID"
    );
    assert_eq!(
        report.index_digest_after, report.index_digest_before,
        "未计划恢复 index 时主 index 必须保持不变"
    );
    assert_eq!(
        fixture.read(".git/index"),
        index_before,
        "主 index 字节不得被 HEAD 漂移注入改变"
    );
    assert!(
        report
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("HEAD 在应用期间发生变化")),
        "{report}"
    );
    // 逐路径结果仍如实记录：文件已恢复，但整体状态绝不谎报 Completed。
    assert_eq!(
        outcome_of(&report, "note.txt").outcome,
        RewindPathOutcome::Applied
    );
    assert_eq!(fixture.read("note.txt"), b"base\n");
    assert_eq!(
        fixture.consumptions(),
        vec![format!("rewind-consumed-{}", plan.operation_id)],
        "进入应用后授权必须已消费"
    );
    let safety_id = report.safety_id.clone().expect("Safety ID");
    assert!(
        probe()
            .inspect_safety_snapshot(&fixture.root, &fixture.state.join(&safety_id))
            .await
            .expect("复检 Safety")
            .durable(),
        "漂移降级仍必须保留 durable Safety"
    );
}

#[tokio::test]
async fn configuration_drift_after_apply_downgrades_to_partial() {
    let fixture = Fixture::new("sha1");
    fixture.write("note.txt", b"base\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    fixture.write("note.txt", b"edited\n");
    let (plan, ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-config-drift",
    )
    .await;
    let report = probe()
        .apply_rewind_observed(
            &fixture.root,
            &plan,
            &ticket,
            &fixture.apply_options(),
            |stage| {
                if stage == RewindApplyStage::Applied {
                    git(
                        &fixture.root,
                        &["config", "user.name", "private-drift-fixture"],
                    );
                }
            },
        )
        .await
        .expect("配置漂移返回部分完成");
    assert_eq!(report.status, RewindApplyStatus::PartialNeedsRecovery);
    assert_eq!(
        report.observation_drift,
        [RewindObservationDrift::ConfigurationChanged]
    );
    assert_eq!(report.head_before, report.head_after);
    assert_eq!(report.index_digest_before, report.index_digest_after);
    assert_eq!(
        outcome_of(&report, "note.txt").outcome,
        RewindPathOutcome::Applied
    );
    assert_eq!(fixture.read("note.txt"), b"base\n");
    assert!(report.safety_durable);
    let detail = report.detail.expect("脱敏详情");
    assert_eq!(detail, "仓库配置摘要在应用期间发生变化");
    assert!(!detail.contains("private-drift-fixture"));
}

// Windows 目录句柄禁止外部 rename；实际替换目录场景在 Linux 复现，绑定矩阵另有跨平台单测。
#[cfg(target_os = "linux")]
#[tokio::test]
async fn replaced_git_directory_after_apply_downgrades_to_partial() {
    fn copy_directory(source: &Path, target: &Path) {
        fs::create_dir(target).expect("新 Git 目录");
        for entry in fs::read_dir(source).expect("读取原 Git 目录") {
            let entry = entry.expect("目录项");
            let destination = target.join(entry.file_name());
            if entry.file_type().expect("目录项类型").is_dir() {
                copy_directory(&entry.path(), &destination);
            } else {
                fs::copy(entry.path(), destination).expect("复制 Git 文件");
            }
        }
    }
    let fixture = Fixture::new("sha1");
    fixture.write("note.txt", b"base\n");
    fixture.commit("base");
    let record = checkpoint(&fixture).await;
    fixture.write("note.txt", b"edited\n");
    let (plan, ticket) = plan_and_ticket(
        &fixture,
        vec![restore_worktree_checkpoint(&record)],
        "idem-directory-drift",
    )
    .await;
    let report = probe()
        .apply_rewind_observed(
            &fixture.root,
            &plan,
            &ticket,
            &fixture.apply_options(),
            |stage| {
                if stage == RewindApplyStage::Applied {
                    let admin = fixture.root.join(".git");
                    let old = fixture.dir.join("old-admin");
                    fs::rename(&admin, &old).expect("替换 Git 目录");
                    copy_directory(&old, &admin);
                }
            },
        )
        .await
        .expect("目录身份漂移返回部分完成");
    assert_eq!(report.status, RewindApplyStatus::PartialNeedsRecovery);
    assert_eq!(
        report.observation_drift,
        [RewindObservationDrift::DirectoryIdentityChanged]
    );
    assert_eq!(report.head_before, report.head_after);
    assert_eq!(report.index_digest_before, report.index_digest_after);
    assert_eq!(
        outcome_of(&report, "note.txt").outcome,
        RewindPathOutcome::Applied
    );
    assert_eq!(
        report.detail.as_deref(),
        Some("仓库目录身份在应用期间发生变化")
    );
    assert!(report.safety_durable);
}
