#![cfg(any(target_os = "linux", windows))]

//! 结构化提交 C3：CAS 发布与主 index 同步的夹具验收。
//!
//! 每个用例都在临时目录内自建仓库与应用状态目录。成功路径断言新提交的父/树/分支 OID、
//! 未选中暂存内容在主 index 中保留；拒绝与冲突路径对比 HEAD、主 index 字节、工作树内容
//! 与全部 ref，证明发布入口没有写入任何 ref 或 index；故障注入路径证明 CAS 之后安装
//! 失败会返回部分完成并保留 Intent，而不是回滚已发布的 ref。

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use soxu_git::{
    CommitContentSource, CommitIndexInstallState, CommitPlanPreview, CommitPolicy,
    CommitPreviewRequest, CommitPublishError, CommitPublishFault, CommitPublishReport,
    CommitPublishStage, CommitPublishTicket, CommitSelection, CommitTreePreview, GitProbe,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn git_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        GitProbe::discover()
            .expect("可信 Git")
            .program()
            .to_path_buf()
    })
}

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
            "soxu-commit-publish-{}-{stamp}-{}",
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
        let target = self.root.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("父目录");
        }
        fs::write(target, content).expect("写入工作树");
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

    async fn build(&self, plan: &CommitPlanPreview, policy: &CommitPolicy) -> CommitTreePreview {
        GitProbe::discover()
            .expect("可信 Git")
            .build_commit_tree(&self.root, plan, policy)
            .await
            .expect("构树成功")
    }

    async fn publish(
        &self,
        plan: &CommitPlanPreview,
        tree: &CommitTreePreview,
        message: &str,
        policy: &CommitPolicy,
    ) -> Result<CommitPublishReport, CommitPublishError> {
        let ticket = CommitPublishTicket::approve(plan, message);
        GitProbe::discover()
            .expect("可信 Git")
            .publish_commit(&self.root, plan, tree, &ticket, policy)
            .await
    }

    fn head_oid(&self) -> String {
        stdout(&self.root, &["rev-parse", "HEAD"])
            .trim_end()
            .to_owned()
    }

    /// 仓库可观察状态：HEAD、主 index 字节、工作树文件内容与全部 ref。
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
            ),
        }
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
    index: Option<Vec<u8>>,
    worktree: BTreeMap<PathBuf, Vec<u8>>,
    refs: String,
}

fn collect_worktree(root: &Path, current: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    let entries = match fs::read_dir(current) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name() == Some(OsStr::new(".git")) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_worktree(root, &path, out);
        } else if file_type.is_file() {
            let key = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            out.insert(key, fs::read(&path).unwrap_or_default());
        }
    }
}

fn git(root: &Path, args: &[&str]) {
    let output = command(root, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn command(root: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(git_bin());
    command
        .current_dir(root)
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null_device())
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.output().expect("运行 Git")
}

fn stdout(root: &Path, args: &[&str]) -> String {
    let output = command(root, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("Git 输出为 UTF-8")
}

fn null_device() -> &'static OsStr {
    OsStr::new(if cfg!(windows) { "NUL" } else { "/dev/null" })
}

fn worktree(path: &str) -> (&str, CommitContentSource) {
    (path, CommitContentSource::Worktree)
}

/// 基础场景：`stage.txt` 已暂存未选中，`new.txt` 是工作树新文件。
fn base_fixture() -> Fixture {
    let fixture = Fixture::new();
    fixture.write("keep.txt", b"keep\n");
    fixture.write("stage.txt", b"stage base\n");
    fixture.commit_all("base");
    fixture.write("stage.txt", b"stage staged\n");
    fixture.stage("stage.txt");
    fixture.write("new.txt", b"new\n");
    fixture
}

#[tokio::test]
async fn initial_intent_failure_leaves_real_object_store_unchanged() {
    let fixture = Fixture::new();
    fixture.write("note.txt", "base\n");
    fixture.commit_all("base");
    fixture.write("note.txt", "unique new content\n");
    let mut policy = fixture.policy();
    let plan = fixture
        .plan(&[("note.txt", CommitContentSource::Worktree)], &policy)
        .await;
    let tree = fixture.build(&plan, &policy).await;
    let objects = || {
        stdout(
            &fixture.root,
            &["cat-file", "--batch-all-objects", "--batch-check"],
        )
    };
    let before = objects();
    let observation = fixture.observe();
    policy.fault = CommitPublishFault::InitialIntentPersist;
    assert!(matches!(
        fixture.publish(&plan, &tree, "fixture", &policy).await,
        Err(CommitPublishError::Injected("initial_intent_persist"))
    ));
    assert_eq!(objects(), before);
    assert_eq!(fixture.observe(), observation);
}

#[tokio::test]
async fn publishes_commit_and_installs_the_successor_index() {
    let fixture = base_fixture();
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;
    let staged_before = stdout(&fixture.root, &["rev-parse", ":stage.txt"]);

    let report = fixture
        .publish(&plan, &tree, "✨ feat(test): 发布结构化提交", &policy)
        .await
        .expect("发布成功");

    let new_oid = report.new_oid.clone().expect("报告含新提交");
    assert_eq!(report.stage, CommitPublishStage::Completed);
    assert_eq!(report.index.state, CommitIndexInstallState::Installed);
    assert_eq!(report.old_oid, plan.parent_oid.clone().expect("父提交"));
    assert_eq!(report.tree_oid, tree.tree_oid);

    // 分支 OID = 新提交；父 = H；树 = C。
    assert_eq!(fixture.head_oid(), new_oid);
    assert_eq!(
        stdout(&fixture.root, &["rev-parse", &format!("{new_oid}^")]).trim_end(),
        report.old_oid
    );
    assert_eq!(
        stdout(
            &fixture.root,
            &["rev-parse", &format!("{new_oid}^{{tree}}")],
        )
        .trim_end(),
        tree.tree_oid
    );
    // 选中内容进入提交，父提交内容不变。
    assert_eq!(
        stdout(&fixture.root, &["show", &format!("{new_oid}:new.txt")]),
        "new\n"
    );
    assert_eq!(
        stdout(&fixture.root, &["show", &format!("{new_oid}:stage.txt")]),
        "stage base\n"
    );

    // 未选中的已暂存内容在主 index 中原样保留。
    assert_eq!(
        stdout(&fixture.root, &["rev-parse", ":stage.txt"]),
        staged_before
    );
    assert_eq!(
        stdout(&fixture.root, &["cat-file", "-p", ":stage.txt"]),
        "stage staged\n"
    );
    // `S` 内的选中内容已随 `I'` 一起进入主 index。
    assert_eq!(
        stdout(&fixture.root, &["cat-file", "-p", ":new.txt"]),
        "new\n"
    );
    assert_eq!(
        report.index.installed_entries_digest.as_deref(),
        Some(tree.index_successor.entries_digest.as_str())
    );
    // 完成后 Intent 与候选文件都已收回。
    assert_eq!(report.intent_path, None);
    assert!(!fixture.dir.join("state").join("commit-publish").exists());
    let residue = fs::read_dir(&fixture.state)
        .expect("状态目录")
        .map(|entry| entry.expect("条目").file_name())
        .collect::<Vec<_>>();
    assert!(residue.is_empty(), "状态目录应已清空：{residue:?}");
}

#[tokio::test]
async fn cas_conflict_leaves_the_main_index_and_ref_untouched() {
    let fixture = base_fixture();
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;
    let index_before = fs::read(fixture.root.join(".git/index")).expect("主 index");

    let mut conflicting = policy.clone();
    conflicting.fault = CommitPublishFault::CasConflict;
    let error = fixture
        .publish(&plan, &tree, "✨ feat(test): CAS 冲突", &conflicting)
        .await
        .expect_err("必须报告 CAS 冲突");
    let CommitPublishError::CasConflict { expected, actual } = error else {
        panic!("期望 CasConflict，实际 {error}");
    };
    assert_eq!(expected, plan.parent_oid.clone().expect("父提交"));
    assert!(actual.is_some(), "并发推进后 ref 应指向另一个提交");
    assert_ne!(actual.as_deref(), Some(expected.as_str()));

    // 发布没有改动主 index，也没有把分支推进到本次批准的新提交。
    assert_eq!(
        fs::read(fixture.root.join(".git/index")).expect("主 index"),
        index_before
    );
    assert_eq!(
        stdout(&fixture.root, &["rev-parse", "refs/heads/main"]).trim_end(),
        actual.clone().expect("实际 ref").trim_end()
    );
    // CAS 失败时 Intent 与候选对象保留供审计。
    let work = fs::read_dir(&fixture.state)
        .expect("状态目录")
        .map(|entry| {
            entry
                .expect("条目")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    assert_eq!(work.len(), 1, "应保留一个 Intent 目录：{work:?}");
    assert!(work[0].starts_with("commit-publish-"));
}

#[tokio::test]
async fn injection_before_cas_writes_nothing() {
    let fixture = base_fixture();
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;
    let before = fixture.observe();

    let mut injected = policy.clone();
    injected.fault = CommitPublishFault::BeforeCas;
    let error = fixture
        .publish(&plan, &tree, "✨ feat(test): 注入失败", &injected)
        .await
        .expect_err("注入必须失败");
    assert!(
        matches!(error, CommitPublishError::Injected("before_cas")),
        "{error}"
    );
    assert_eq!(before, fixture.observe(), "CAS 之前的失败不得改动仓库");
}

#[tokio::test]
async fn index_install_failure_keeps_the_published_ref_and_the_intent() {
    let fixture = base_fixture();
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;
    let index_before = fs::read(fixture.root.join(".git/index")).expect("主 index");

    let mut injected = policy.clone();
    injected.fault = CommitPublishFault::IndexInstall;
    let error = fixture
        .publish(&plan, &tree, "✨ feat(test): 安装失败", &injected)
        .await
        .expect_err("必须报告部分完成");
    let CommitPublishError::PartialNeedsRecovery(report) = error else {
        panic!("期望 PartialNeedsRecovery，实际 {error}");
    };
    assert_eq!(report.stage, CommitPublishStage::PartialNeedsRecovery);
    assert_eq!(report.index.state, CommitIndexInstallState::Failed);
    let new_oid = report.new_oid.clone().expect("新提交");
    // ref 已发布且不回滚。
    assert_eq!(fixture.head_oid(), new_oid);
    // 主 index 未被替换，且保留了原字节。
    assert_eq!(
        fs::read(fixture.root.join(".git/index")).expect("主 index"),
        index_before
    );
    // Intent、`I'` 候选与原 index 备份都保留。
    let intent_path = report.intent_path.expect("报告含 Intent 位置");
    let intent = fs::read_to_string(&intent_path).expect("读取 Intent");
    assert!(intent.contains("stage=partial_needs_recovery"), "{intent}");
    assert!(intent.contains(&format!("new_oid={new_oid}")), "{intent}");
    assert!(
        intent.contains(&format!("old_oid={}", report.old_oid)),
        "{intent}"
    );
    let backup = intent_path
        .parent()
        .expect("Intent 目录")
        .join("index.backup");
    assert_eq!(
        fs::read(&backup).expect("备份存在"),
        index_before,
        "备份必须是原主 index 字节"
    );
}

#[tokio::test]
async fn final_ref_verify_failure_is_partial_and_keeps_intent() {
    let fixture = base_fixture();
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;

    let mut injected = policy.clone();
    injected.fault = CommitPublishFault::FinalVerify;
    let error = fixture
        .publish(&plan, &tree, "✨ feat(test): 最终核验失败", &injected)
        .await
        .expect_err("最终核验查询失败必须返回部分完成");
    let CommitPublishError::PartialNeedsRecovery(report) = error else {
        panic!("期望 PartialNeedsRecovery，实际 {error}");
    };
    assert_eq!(report.stage, CommitPublishStage::PartialNeedsRecovery);
    assert_eq!(report.index.state, CommitIndexInstallState::Installed);
    assert!(
        report
            .index
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("状态未知")),
        "{:?}",
        report.index.detail
    );
    let new_oid = report.new_oid.clone().expect("新提交");
    // 实际副作用已经发生：ref 已发布且主 index 已安装，绝不能误报“未发布”。
    assert_eq!(fixture.head_oid(), new_oid);
    assert_eq!(
        stdout(&fixture.root, &["show", &format!("{new_oid}:new.txt")]),
        "new\n"
    );
    assert_eq!(
        stdout(&fixture.root, &["rev-parse", ":new.txt"]).trim_end(),
        stdout(&fixture.root, &["rev-parse", &format!("{new_oid}:new.txt")]).trim_end()
    );
    // Intent、原 index 备份与后继候选全部保留，可据以恢复/审计。
    let intent_path = report.intent_path.expect("报告含 Intent 位置");
    let intent = fs::read_to_string(&intent_path).expect("读取 Intent");
    assert!(intent.contains("stage=partial_needs_recovery"), "{intent}");
    assert!(intent.contains(&format!("new_oid={new_oid}")), "{intent}");
    let backup = intent_path
        .parent()
        .expect("Intent 目录")
        .join("index.backup");
    assert!(backup.is_file(), "原主 index 备份必须保留");
}

#[tokio::test]
async fn completion_intent_persist_failure_does_not_report_completed() {
    let fixture = base_fixture();
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;

    let mut injected = policy.clone();
    injected.fault = CommitPublishFault::FinalIntentPersist;
    let error = fixture
        .publish(&plan, &tree, "✨ feat(test): 完成阶段落盘失败", &injected)
        .await
        .expect_err("完成阶段 Intent 持久化失败不得返回 Completed");
    let CommitPublishError::PartialNeedsRecovery(report) = error else {
        panic!("期望 PartialNeedsRecovery，实际 {error}");
    };
    assert_eq!(report.stage, CommitPublishStage::PartialNeedsRecovery);
    assert_eq!(report.index.state, CommitIndexInstallState::Installed);
    assert_eq!(
        fixture.head_oid(),
        report.new_oid.clone().expect("新提交"),
        "ref 已发布，不能回滚或误报未发布"
    );
    let intent_path = report.intent_path.expect("报告含 Intent 位置");
    let intent = fs::read_to_string(&intent_path).expect("读取 Intent");
    assert!(intent.contains("stage=partial_needs_recovery"), "{intent}");
    assert!(
        intent_path.parent().expect("Intent 目录").exists(),
        "失败后不得清理 Intent 与恢复产物"
    );
}

#[tokio::test]
async fn existing_hooks_are_rejected_without_writing() {
    let fixture = base_fixture();
    // hooks 必须出现在预检之前：计划摘要绑定 hooks 摘要，事后改动会让计划失效。
    let hook = fixture.root.join(".git/hooks/pre-commit");
    fs::write(&hook, b"#!/bin/sh\nexit 0\n").expect("写入 hook");
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;
    let before = fixture.observe();

    let error = fixture
        .publish(&plan, &tree, "✨ feat(test): hooks", &policy)
        .await
        .expect_err("存在 hooks 必须拒绝");
    let CommitPublishError::HooksUnsupported { hook } = error else {
        panic!("期望 HooksUnsupported，实际 {error}");
    };
    assert_eq!(hook, "pre-commit");
    assert_eq!(before, fixture.observe(), "hooks 拒绝不得改动仓库");
}

#[tokio::test]
async fn signing_configuration_is_rejected_without_writing() {
    let fixture = base_fixture();
    git(&fixture.root, &["config", "commit.gpgSign", "true"]);
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;
    let before = fixture.observe();

    let error = fixture
        .publish(&plan, &tree, "✨ feat(test): 签名", &policy)
        .await
        .expect_err("要求签名必须拒绝");
    assert!(
        matches!(error, CommitPublishError::SigningUnsupported),
        "{error}"
    );
    assert_eq!(before, fixture.observe(), "签名拒绝不得改动仓库");
}

#[tokio::test]
async fn blank_and_sensitive_messages_are_rejected() {
    let fixture = base_fixture();
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;
    let before = fixture.observe();

    let error = fixture
        .publish(&plan, &tree, "  \n\t ", &policy)
        .await
        .expect_err("空白消息必须拒绝");
    assert!(
        matches!(error, CommitPublishError::MessageRejected(_)),
        "{error}"
    );

    let error = fixture
        .publish(&plan, &tree, "add password=hunter2", &policy)
        .await
        .expect_err("疑似凭据消息必须拒绝");
    assert!(
        matches!(error, CommitPublishError::MessageRejected(_)),
        "{error}"
    );

    assert_eq!(before, fixture.observe(), "消息拒绝不得改动仓库");
}

#[tokio::test]
async fn missing_identity_is_rejected() {
    let fixture = base_fixture();
    // 身份配置参与计划摘要，因此必须在预检前就缺失。
    git(&fixture.root, &["config", "--unset", "user.email"]);
    let policy = fixture.policy();
    let plan = fixture.plan(&[worktree("new.txt")], &policy).await;
    let tree = fixture.build(&plan, &policy).await;
    let before = fixture.observe();

    let error = fixture
        .publish(&plan, &tree, "✨ feat(test): 缺身份", &policy)
        .await
        .expect_err("缺少 user.email 必须拒绝");
    assert!(
        matches!(error, CommitPublishError::IdentityMissing("user.email")),
        "{error}"
    );
    assert_eq!(before, fixture.observe(), "身份拒绝不得改动仓库");
}
