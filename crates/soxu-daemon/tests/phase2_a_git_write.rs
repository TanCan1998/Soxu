//! Phase 2-A：受控 Git 写入口（ExecuteStructuredCommit / ExecuteRewind /
//! GetGitOperationStatus）端到端回归。

use chrono::Utc;
use soxu_daemon::{DaemonState, FeatureGate};
use soxu_protocol::{
    ActionableError, CommitApprovalTicket, CommitStage, DaemonFeature, ErrorCode, GitOperationId,
    GitOperationKind, GitOperationLookup, GitOperationStage, GitOperationStatusQuery,
    ProjectSummary, RewindApprovalTicket, RpcCommand, RpcRequest, RpcResultData, WorkspaceBucket,
    WorkspaceIsolation, WorkspaceSummary,
};
#[cfg(any(windows, target_os = "linux"))]
use soxu_protocol::{
    GitPathChangeKind, RewindPreviewRequest, RewindStage, RewindTargetAction, RewindWorktreeTarget,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

const WORKSPACE_ID: &str = "workspace:phase2a_git";
const SESSION_ID: &str = "sess_phase2a_git";
const PROJECT_ID: &str = "project:phase2a_git";

struct Fixture {
    _repo_dir: TempDir,
    _data_dir: TempDir,
    repo: PathBuf,
    state: Arc<DaemonState>,
}

impl Fixture {
    fn new(features: FeatureGate) -> Self {
        let repo_dir = TempDir::new().expect("夹具仓库目录");
        let data_dir = TempDir::new().expect("夹具数据目录");
        let repo = repo_dir.path().join("repo");
        std::fs::create_dir_all(&repo).expect("建立夹具仓库");
        git_ok(&repo, &["init", "--initial-branch=main"]);
        git_ok(&repo, &["config", "user.name", "Fixture"]);
        git_ok(&repo, &["config", "user.email", "fixture@soxu.invalid"]);
        git_ok(&repo, &["config", "core.autocrlf", "false"]);
        std::fs::write(repo.join("note.txt"), b"baseline\n").expect("写入夹具文件");
        std::fs::write(repo.join("other.txt"), b"other\n").expect("写入夹具文件");
        git_ok(&repo, &["add", "--", "."]);
        git_ok(&repo, &["commit", "-m", "fixture"]);
        let state = Arc::new(
            DaemonState::open(Some(data_dir.path()), "http://127.0.0.1:0", false)
                .expect("打开守护进程")
                .with_feature_gate(features)
                .expect("注入能力位"),
        );
        state
            .upsert_project(ProjectSummary {
                project_id: PROJECT_ID.to_owned(),
                name: "Phase2A 夹具".to_owned(),
                display_path: "~/phase2a".to_owned(),
                root_path: repo.to_string_lossy().into_owned(),
                is_git_repo: true,
                default_branch: Some("main".to_owned()),
                aggregated_bucket: WorkspaceBucket::Done,
                workspace_count: 1,
            })
            .expect("登记项目");
        state
            .upsert_workspace(WorkspaceSummary {
                workspace_id: WORKSPACE_ID.to_owned(),
                project_id: PROJECT_ID.to_owned(),
                project_name: "Phase2A 夹具".to_owned(),
                display_path: repo.to_string_lossy().into_owned(),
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
            .expect("登记工作区");
        Self {
            _repo_dir: repo_dir,
            _data_dir: data_dir,
            repo,
            state,
        }
    }

    fn rpc(&self, command: RpcCommand) -> Result<RpcResultData, ActionableError> {
        let response = self.state.handle_rpc(RpcRequest {
            request_id: "fixture".to_owned(),
            command,
        });
        if response.ok {
            Ok(response.result.expect("成功响应必须带结果"))
        } else {
            Err(response.error.expect("失败响应必须带三要素错误"))
        }
    }
}

fn git_program() -> PathBuf {
    soxu_git::GitProbe::discover()
        .expect("本机 Git")
        .program()
        .to_path_buf()
}

fn git_ok(repo: &Path, args: &[&str]) -> Vec<u8> {
    let output = std::process::Command::new(git_program())
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(args)
        .output()
        .expect("运行夹具 Git");
    assert!(
        output.status.success(),
        "{args:?} 失败：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn git_text(repo: &Path, args: &[&str]) -> String {
    String::from_utf8_lossy(&git_ok(repo, args))
        .trim()
        .to_owned()
}

fn preview_commit(fixture: &Fixture, paths: &[&str]) -> soxu_protocol::CommitPlanPreview {
    let RpcResultData::StructuredCommitPreviewed(plan) = fixture
        .rpc(RpcCommand::PreviewStructuredCommit(
            soxu_protocol::CommitPreviewRequest {
                workspace_id: WORKSPACE_ID.to_owned(),
                selected_paths: paths.iter().map(|path| (*path).to_owned()).collect(),
                message: "feat: phase2a commit".to_owned(),
            },
        ))
        .expect("结构化提交预览")
    else {
        panic!("结果类型错误");
    };
    plan
}

fn commit_ticket(plan: &soxu_protocol::CommitPlanPreview, key: &str) -> CommitApprovalTicket {
    CommitApprovalTicket {
        operation_id: plan.operation_id.clone(),
        workspace_id: plan.workspace_id.clone(),
        selected_paths: plan.selected_paths.clone(),
        plan_digest: plan.plan_digest.clone(),
        idempotency_key: key.to_owned(),
        expires_at: plan.expires_at,
    }
}

#[test]
fn execute_structured_commit_publishes_syncs_index_and_is_queryable() {
    let fixture = Fixture::new(FeatureGate::from_features([DaemonFeature::GitWrite]));
    let parent = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    std::fs::write(fixture.repo.join("note.txt"), b"changed\n").expect("改动夹具文件");
    std::fs::write(fixture.repo.join("staged.txt"), b"staged\n").expect("写入暂存夹具文件");
    git_ok(&fixture.repo, &["add", "--", "staged.txt"]);
    let plan = preview_commit(&fixture, &["note.txt"]);
    assert!(plan.blockers.is_empty());
    let ticket = commit_ticket(&plan, "commit-key-1");

    let RpcResultData::StructuredCommitExecuted(record) = fixture
        .rpc(RpcCommand::ExecuteStructuredCommit(ticket.clone()))
        .expect("结构化提交执行")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(record.workspace_id, WORKSPACE_ID);
    match record.stage {
        GitOperationStage::StructuredCommit(CommitStage::Completed) => {}
        other => panic!("意外阶段：{other:?}"),
    }
    let new_head = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    let published = record.published_commit.as_ref().expect("已发布提交");
    assert_ne!(new_head, parent);
    assert_eq!(published.commit_oid, new_head);
    assert_eq!(published.paths, vec!["note.txt".to_owned()]);
    assert!(!record.ref_published_index_pending);
    assert_eq!(
        git_text(&fixture.repo, &["log", "-1", "--pretty=%s"]),
        "feat: phase2a commit"
    );
    assert_eq!(
        git_text(&fixture.repo, &["show", "HEAD:note.txt"]),
        "changed"
    );
    // 未选中暂存文件保留在 index。
    let staged = git_text(&fixture.repo, &["ls-files", "--", "staged.txt"]);
    assert_eq!(staged, "staged.txt");
    // 工作树未选中文件保持原样。
    assert_eq!(
        std::fs::read(fixture.repo.join("note.txt")).expect("读取提交后文件"),
        b"changed\n"
    );

    let RpcResultData::GitOperationStatus(by_id) = fixture
        .rpc(RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: None,
            kind: GitOperationKind::StructuredCommit,
            lookup: GitOperationLookup::OperationId {
                operation_id: GitOperationId(record.operation_id.0.clone()),
            },
        }))
        .expect("按操作 ID 查询")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(by_id, record);
    let RpcResultData::GitOperationStatus(by_key) = fixture
        .rpc(RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: None,
            kind: GitOperationKind::StructuredCommit,
            lookup: GitOperationLookup::IdempotencyKey {
                idempotency_key: "commit-key-1".to_owned(),
            },
        }))
        .expect("按幂等键查询")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(by_key, record);

    // 同一票据不可重放。
    let replay = fixture
        .rpc(RpcCommand::ExecuteStructuredCommit(ticket))
        .expect_err("重放必须拒绝");
    assert_eq!(replay.code, ErrorCode::Conflict);
    assert_eq!(git_text(&fixture.repo, &["rev-parse", "HEAD"]), new_head);
}

#[test]
fn forged_or_expired_commit_ticket_is_rejected_without_writes() {
    let fixture = Fixture::new(FeatureGate::from_features([DaemonFeature::GitWrite]));
    std::fs::write(fixture.repo.join("note.txt"), b"changed\n").expect("改动夹具文件");
    let before = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    let plan = preview_commit(&fixture, &["note.txt"][..]);

    let mut forged = commit_ticket(&plan, "forged-key");
    forged.plan_digest = "0".repeat(64);
    let error = fixture
        .rpc(RpcCommand::ExecuteStructuredCommit(forged))
        .expect_err("伪造摘要必须拒绝");
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(!error.summary_zh.contains("phase2a"));
    assert_eq!(git_text(&fixture.repo, &["rev-parse", "HEAD"]), before);

    let mut wrong_path = commit_ticket(&plan, "wrong-path-key");
    wrong_path.selected_paths = vec!["other.txt".to_owned()];
    assert_eq!(
        fixture
            .rpc(RpcCommand::ExecuteStructuredCommit(wrong_path))
            .expect_err("伪造路径必须拒绝")
            .code,
        ErrorCode::Conflict
    );

    let mut expired = commit_ticket(&plan, "expired-key");
    expired.expires_at = Utc::now() - chrono::Duration::seconds(1);
    assert_eq!(
        fixture
            .rpc(RpcCommand::ExecuteStructuredCommit(expired))
            .expect_err("过期票据必须拒绝")
            .code,
        ErrorCode::Conflict
    );
    assert_eq!(git_text(&fixture.repo, &["rev-parse", "HEAD"]), before);
    // 被拒绝的伪造请求不得消耗原计划：原票据仍可成功。
    assert!(
        fixture
            .rpc(RpcCommand::ExecuteStructuredCommit(commit_ticket(
                &plan,
                "valid-key"
            )))
            .is_ok()
    );
}

#[test]
fn git_write_commands_are_gated_by_capability_with_zero_side_effects() {
    let fixture = Fixture::new(FeatureGate::disabled());
    let before_seq = fixture.state.latest_seq().expect("事件头");
    let before_snapshot = fixture.state.snapshot().expect("快照");
    let ticket = CommitApprovalTicket {
        operation_id: GitOperationId("0123456789abcdef0123456789abcdef".to_owned()),
        workspace_id: WORKSPACE_ID.to_owned(),
        selected_paths: vec!["note.txt".to_owned()],
        plan_digest: "digest".to_owned(),
        idempotency_key: "key".to_owned(),
        expires_at: Utc::now() + chrono::Duration::minutes(1),
    };
    for command in [
        RpcCommand::ExecuteStructuredCommit(ticket),
        RpcCommand::ExecuteRewind(RewindApprovalTicket {
            operation_id: GitOperationId("0123456789abcdef0123456789abcdef".to_owned()),
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: SESSION_ID.to_owned(),
            approved_actions: Vec::new(),
            plan_digest: "digest".to_owned(),
            idempotency_key: "key".to_owned(),
            expires_at: Utc::now() + chrono::Duration::minutes(1),
        }),
        RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: None,
            kind: GitOperationKind::StructuredCommit,
            lookup: GitOperationLookup::OperationId {
                operation_id: GitOperationId("0123456789abcdef0123456789abcdef".to_owned()),
            },
        }),
    ] {
        let error = fixture.rpc(command).expect_err("未声明能力位必须拒绝");
        assert_eq!(error.code, ErrorCode::Unsupported);
    }
    assert_eq!(fixture.state.latest_seq().expect("事件头"), before_seq);
    assert_eq!(fixture.state.snapshot().expect("快照"), before_snapshot);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn execute_rewind_restores_file_creates_safety_and_rejects_replay() {
    use soxu_git::{CheckpointOptions, CheckpointPolicy, CheckpointScope, GitProbe};

    let fixture = Fixture::new(FeatureGate::from_features([DaemonFeature::GitWrite]));
    let data_dir = fixture._data_dir.path().to_path_buf();
    let state_directory = data_dir.join(soxu_daemon::state::GIT_STATE_DIR_NAME);
    let probe = GitProbe::discover().expect("本机 Git");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("测试运行时");
    let record = runtime
        .block_on(probe.capture_checkpoint(
            &fixture.repo,
            &CheckpointOptions {
                state_directory: state_directory.clone(),
                scope: CheckpointScope::from_ids(WORKSPACE_ID, SESSION_ID).expect("作用域"),
                turn_index: 1,
                policy: CheckpointPolicy::default(),
            },
        ))
        .expect("捕获 Checkpoint");
    let checkpoint_id = record.checkpoint_id.clone();
    std::fs::write(fixture.repo.join("note.txt"), b"after checkpoint\n").expect("改动夹具文件");

    let RpcResultData::RewindPreviewed(plan) = fixture
        .rpc(RpcCommand::PreviewRewind(RewindPreviewRequest {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: SESSION_ID.to_owned(),
            actions: vec![RewindTargetAction::RestoreWorktree {
                target: RewindWorktreeTarget::Checkpoint {
                    checkpoint_id: soxu_protocol::CheckpointId(checkpoint_id),
                },
            }],
        }))
        .expect("Rewind 预览")
    else {
        panic!("结果类型错误");
    };
    assert!(plan.blockers.is_empty());
    assert!(
        plan.worktree_changes
            .iter()
            .any(|change| change.change.path == "note.txt"
                && change.change.kind == GitPathChangeKind::Modified)
    );

    let ticket = RewindApprovalTicket {
        operation_id: plan.operation_id.clone(),
        workspace_id: plan.workspace_id.clone(),
        session_id: plan.session_id.clone(),
        approved_actions: plan.actions.clone(),
        plan_digest: plan.plan_digest.clone(),
        idempotency_key: "rewind-key-1".to_owned(),
        expires_at: plan.expires_at,
    };
    let RpcResultData::RewindExecuted(record) = fixture
        .rpc(RpcCommand::ExecuteRewind(ticket.clone()))
        .expect("Rewind 执行")
    else {
        panic!("结果类型错误");
    };
    assert!(
        matches!(
            record.stage,
            GitOperationStage::Rewind(RewindStage::Completed)
        ),
        "意外阶段：{:?}",
        record.stage
    );
    assert_eq!(
        std::fs::read(fixture.repo.join("note.txt")).expect("读取恢复文件"),
        b"baseline\n"
    );
    let safety = record.safety.as_ref().expect("必须保留 Safety 句柄");
    assert!(!safety.safety_id.0.is_empty());
    assert_eq!(record.session_id.as_deref(), Some(SESSION_ID));
    assert!(
        record
            .applied
            .worktree_paths
            .iter()
            .any(|path| path == "note.txt")
    );
    // Safety 记录目录真实存在。
    assert!(state_directory.join(&safety.safety_id.0).is_dir());

    let RpcResultData::GitOperationStatus(by_key) = fixture
        .rpc(RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: Some(SESSION_ID.to_owned()),
            kind: GitOperationKind::Rewind,
            lookup: GitOperationLookup::IdempotencyKey {
                idempotency_key: "rewind-key-1".to_owned(),
            },
        }))
        .expect("Rewind 状态查询")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(by_key, record);

    let replay = fixture
        .rpc(RpcCommand::ExecuteRewind(ticket))
        .expect_err("Rewind 重放必须拒绝");
    assert_eq!(replay.code, ErrorCode::Conflict);

    // 伪造批准范围必须零写入拒绝。
    let mut forged = RewindApprovalTicket {
        operation_id: plan.operation_id.clone(),
        workspace_id: plan.workspace_id.clone(),
        session_id: plan.session_id.clone(),
        approved_actions: plan.actions.clone(),
        plan_digest: plan.plan_digest.clone(),
        idempotency_key: "forged-key".to_owned(),
        expires_at: plan.expires_at,
    };
    if let Some(scope) = forged.approved_actions.first_mut() {
        scope.paths.push("extra.txt".to_owned());
    }
    assert_eq!(
        fixture
            .rpc(RpcCommand::ExecuteRewind(forged))
            .expect_err("伪造范围必须拒绝")
            .code,
        ErrorCode::Conflict
    );
}

#[test]
fn commit_with_hook_is_rejected_fail_closed_without_publishing() {
    let fixture = Fixture::new(FeatureGate::from_features([DaemonFeature::GitWrite]));
    let hooks = fixture.repo.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).expect("创建 hooks 目录");
    std::fs::write(hooks.join("pre-commit"), b"#!/bin/sh\nexit 0\n").expect("写入 hook");
    std::fs::write(fixture.repo.join("note.txt"), b"changed with hook\n").expect("改动夹具文件");
    let before = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    let plan = preview_commit(&fixture, &["note.txt"]);
    assert!(plan.blockers.is_empty(), "hooks 不是预检阻断项");
    assert!(
        plan.requirements
            .hooks
            .contains(&soxu_protocol::CommitHook::PreCommit)
    );

    let ticket = commit_ticket(&plan, "hook-reject-key");
    let error = fixture
        .rpc(RpcCommand::ExecuteStructuredCommit(ticket))
        .expect_err("存在 hook 必须 fail-closed 拒绝");
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert!(
        error.diagnostic_detail.is_none(),
        "错误不得泄漏路径或原始输出"
    );
    assert_eq!(git_text(&fixture.repo, &["rev-parse", "HEAD"]), before);
    let RpcResultData::GitOperationStatus(record) = fixture
        .rpc(RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: None,
            kind: GitOperationKind::StructuredCommit,
            lookup: GitOperationLookup::IdempotencyKey {
                idempotency_key: "hook-reject-key".to_owned(),
            },
        }))
        .expect("被拒绝的操作也应记录状态")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(
        record.stage,
        GitOperationStage::StructuredCommit(CommitStage::FailedBeforePublish)
    );
    assert_eq!(record.error_code, Some(ErrorCode::PolicyDenied));
    assert!(record.published_commit.is_none());
    assert!(!record.ref_published_index_pending);
}

#[test]
fn commit_intent_persist_failure_blocks_git_write_before_side_effects() {
    let fixture = Fixture::new(FeatureGate::from_features([DaemonFeature::GitWrite]));
    std::fs::write(fixture.repo.join("note.txt"), b"changed\n").expect("改动夹具文件");
    let before_head = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    let before_index = std::fs::read(fixture.repo.join(".git").join("index")).expect("主 index");
    let plan = preview_commit(&fixture, &["note.txt"]);
    let state_directory = fixture
        ._data_dir
        .path()
        .join(soxu_daemon::state::GIT_STATE_DIR_NAME);
    let blocker = state_directory.join(format!("operation-{}.json", plan.operation_id.0));
    std::fs::create_dir(&blocker).expect("阻挡写前 Intent 落盘");

    let error = fixture
        .rpc(RpcCommand::ExecuteStructuredCommit(commit_ticket(
            &plan,
            "blocked-intent-key",
        )))
        .expect_err("写前 Intent 无法持久化必须拒绝执行");
    assert_eq!(error.code, ErrorCode::InternalError);
    assert!(
        error.impact_scope_zh.contains("未修改"),
        "写前失败才允许声明仓库未修改：{}",
        error.impact_scope_zh
    );
    assert!(blocker.is_dir(), "阻挡目标不应被替换");
    // 写前 Intent 落盘失败时，Git 写副作用必须为零。
    assert_eq!(git_text(&fixture.repo, &["rev-parse", "HEAD"]), before_head);
    assert_eq!(
        std::fs::read(fixture.repo.join(".git").join("index")).expect("主 index"),
        before_index
    );
    assert_eq!(
        std::fs::read(fixture.repo.join("note.txt")).expect("工作树文件"),
        b"changed\n"
    );
}
