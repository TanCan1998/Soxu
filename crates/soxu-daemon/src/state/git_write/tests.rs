//! B3/B5 负向回归：Git 写后复核/终态落盘失败与 Rewind 观察值漂移不得误报
//! “未修改”或 Completed，且写入前必须先持久化可恢复 Intent。

use super::*;
use crate::state::GIT_STATE_DIR_NAME;
use crate::{DaemonState, FeatureGate};
use chrono::Utc;
use soxu_git::CommitPublishFault;
use soxu_protocol::{
    CommitPlanPreview, CommitPreviewRequest, GitOperationKind, GitOperationStatusQuery,
    ProjectSummary, RpcCommand, RpcRequest, RpcResultData, WorkspaceBucket, WorkspaceIsolation,
    WorkspaceSummary,
};
#[cfg(any(windows, target_os = "linux"))]
use soxu_protocol::{
    RewindApprovalTicket, RewindPreviewRequest, RewindTargetAction, RewindWorktreeTarget,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

const WORKSPACE_ID: &str = "workspace:phase2a_git_unit";
const SESSION_ID: &str = "sess_phase2a_git_unit";
const PROJECT_ID: &str = "project:phase2a_git_unit";

struct Fixture {
    _repo_dir: TempDir,
    _data_dir: TempDir,
    repo: PathBuf,
    state: Arc<DaemonState>,
}

impl Fixture {
    fn new() -> Self {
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
                .with_feature_gate(FeatureGate::from_features([DaemonFeature::GitWrite]))
                .expect("注入能力位"),
        );
        state
            .upsert_project(ProjectSummary {
                project_id: PROJECT_ID.to_owned(),
                name: "Phase2A 单测夹具".to_owned(),
                display_path: "~/phase2a-unit".to_owned(),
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
                project_name: "Phase2A 单测夹具".to_owned(),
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
            request_id: "unit".to_owned(),
            command,
        });
        if response.ok {
            Ok(response.result.expect("成功响应必须带结果"))
        } else {
            Err(response.error.expect("失败响应必须带三要素错误"))
        }
    }

    fn set_commit_publish_fault(&self, fault: CommitPublishFault) {
        *self
            .state
            .commit_publish_fault
            .lock()
            .expect("发布故障钩子锁") = fault;
    }

    fn fail_terminal_save(&self) {
        self.state
            .fail_git_terminal_save
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

fn assert_restart_status(data: &Path, expected: &GitOperationRecord, key: &str) {
    let state = DaemonState::open(Some(data), "http://127.0.0.1:0", false)
        .expect("重启守护进程")
        .with_feature_gate(FeatureGate::from_features([DaemonFeature::GitWrite]))
        .expect("能力位");
    for lookup in [
        GitOperationLookup::OperationId {
            operation_id: expected.operation_id.clone(),
        },
        GitOperationLookup::IdempotencyKey {
            idempotency_key: key.to_owned(),
        },
    ] {
        let response = state.handle_rpc(RpcRequest {
            request_id: "restart".to_owned(),
            command: RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
                workspace_id: expected.workspace_id.clone(),
                session_id: expected.session_id.clone(),
                kind: expected.stage.kind(),
                lookup,
            }),
        });
        assert_eq!(
            response.result,
            Some(RpcResultData::GitOperationStatus(expected.clone()))
        );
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

fn preview_commit(fixture: &Fixture, paths: &[&str]) -> CommitPlanPreview {
    let RpcResultData::StructuredCommitPreviewed(plan) = fixture
        .rpc(RpcCommand::PreviewStructuredCommit(CommitPreviewRequest {
            workspace_id: WORKSPACE_ID.to_owned(),
            selected_paths: paths.iter().map(|path| (*path).to_owned()).collect(),
            message: "feat: phase2a unit".to_owned(),
        }))
        .expect("结构化提交预览")
    else {
        panic!("结果类型错误");
    };
    plan
}

fn commit_ticket(plan: &CommitPlanPreview, key: &str) -> CommitApprovalTicket {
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
fn final_ref_verify_failure_is_recorded_as_partial_with_unknown_scope() {
    let fixture = Fixture::new();
    let before = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    std::fs::write(fixture.repo.join("note.txt"), b"changed\n").expect("改动夹具文件");
    let plan = preview_commit(&fixture, &["note.txt"]);
    fixture.set_commit_publish_fault(CommitPublishFault::FinalVerify);

    let RpcResultData::StructuredCommitExecuted(record) = fixture
        .rpc(RpcCommand::ExecuteStructuredCommit(commit_ticket(
            &plan,
            "commit-final-verify",
        )))
        .expect("写后复核失败仍返回可恢复记录")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(
        record.stage,
        GitOperationStage::StructuredCommit(CommitStage::PartialNeedsRecovery)
    );
    assert_eq!(record.error_code, Some(ErrorCode::PartialNeedsRecovery));
    assert!(record.summary.contains("状态未知"), "{}", record.summary);
    assert!(
        !record.summary.contains("未执行")
            && !record.summary.contains("未修改")
            && !record.summary.contains("未改变")
            && !record.summary.contains("未发布"),
        "{}",
        record.summary
    );
    let published = record.published_commit.as_ref().expect("已发布提交");
    assert_eq!(published.paths, vec!["note.txt".to_owned()]);
    let head = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    assert_ne!(head, before);
    assert_eq!(published.commit_oid, head);
    assert_eq!(
        git_text(&fixture.repo, &["show", "HEAD:note.txt"]),
        "changed"
    );
    assert!(record.applied.index_paths.is_empty());
    assert_eq!(record.unknown.index_paths, vec!["note.txt".to_owned()]);
    assert!(record.pending_recovery.index_paths.is_empty());
    assert!(!record.ref_published_index_pending);

    let RpcResultData::GitOperationStatus(queried) = fixture
        .rpc(RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: None,
            kind: GitOperationKind::StructuredCommit,
            lookup: GitOperationLookup::OperationId {
                operation_id: GitOperationId(plan.operation_id.0.clone()),
            },
        }))
        .expect("按操作 ID 查询")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(queried, record);

    // 同一票据不得被当作“未执行”再次重放。
    let replay = fixture
        .rpc(RpcCommand::ExecuteStructuredCommit(commit_ticket(
            &plan,
            "commit-final-verify",
        )))
        .expect_err("已执行操作重放必须拒绝");
    assert_eq!(replay.code, ErrorCode::Conflict);
    assert_eq!(git_text(&fixture.repo, &["rev-parse", "HEAD"]), head);
}

#[test]
fn commit_terminal_record_persist_failure_is_partial_with_prewrite_intent() {
    let fixture = Fixture::new();
    let before = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    std::fs::write(fixture.repo.join("note.txt"), b"changed\n").expect("改动夹具文件");
    let plan = preview_commit(&fixture, &["note.txt"]);
    fixture.fail_terminal_save();

    let error = fixture
        .rpc(RpcCommand::ExecuteStructuredCommit(commit_ticket(
            &plan,
            "commit-terminal-fail",
        )))
        .expect_err("终态落盘失败必须返回部分完成/未知");
    assert_eq!(error.code, ErrorCode::PartialNeedsRecovery);
    assert!(
        error.summary_zh.contains("未能持久化"),
        "{}",
        error.summary_zh
    );
    assert!(
        error.impact_scope_zh.contains("可能已"),
        "{}",
        error.impact_scope_zh
    );
    assert!(
        !error.impact_scope_zh.contains("未修改")
            && !error.impact_scope_zh.contains("未改变")
            && !error.summary_zh.contains("未执行"),
        "{}",
        error.impact_scope_zh
    );
    // 副作用真实发生，说明不能误报“未修改”。
    let head = git_text(&fixture.repo, &["rev-parse", "HEAD"]);
    assert_ne!(head, before);
    assert_eq!(
        git_text(&fixture.repo, &["show", "HEAD:note.txt"]),
        "changed"
    );
    // 终态落盘失败后，写前持久化的 Intent/操作记录仍可查询。
    let RpcResultData::GitOperationStatus(stored) = fixture
        .rpc(RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: None,
            kind: GitOperationKind::StructuredCommit,
            lookup: GitOperationLookup::OperationId {
                operation_id: GitOperationId(plan.operation_id.0.clone()),
            },
        }))
        .expect("写前操作记录必须存在")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(
        stored.stage,
        GitOperationStage::StructuredCommit(CommitStage::PartialNeedsRecovery)
    );
    assert_eq!(stored.error_code, Some(ErrorCode::PartialNeedsRecovery));
    assert_eq!(stored.unknown.index_paths, ["note.txt"]);
    assert!(stored.summary.contains("Intent"));
    let directory = fixture._data_dir.path().join(GIT_STATE_DIR_NAME);
    let intent = std::fs::read_dir(&directory)
        .expect("状态目录")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.join("intent.txt").is_file())
        .expect("发布 Intent 保留");
    let text = std::fs::read_to_string(intent.join("intent.txt")).expect("读取 Intent");
    assert!(text.contains(&format!("operation={}", plan.operation_id.0)));
    assert!(text.contains(&format!("new_oid={head}")));
    assert!(intent.join("index.backup").is_file());
    drop(fixture.state);
    assert_restart_status(fixture._data_dir.path(), &stored, "commit-terminal-fail");
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn rewind_terminal_record_persist_failure_is_partial_with_recoverable_intent() {
    use soxu_git::{CheckpointOptions, CheckpointPolicy, CheckpointScope, GitProbe};

    let fixture = Fixture::new();
    let state_directory = fixture._data_dir.path().join(GIT_STATE_DIR_NAME);
    let probe = GitProbe::discover().expect("本机 Git");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("测试运行时");
    let checkpoint = runtime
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
    std::fs::write(fixture.repo.join("note.txt"), b"after checkpoint\n").expect("改动夹具文件");

    let RpcResultData::RewindPreviewed(plan) = fixture
        .rpc(RpcCommand::PreviewRewind(RewindPreviewRequest {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: SESSION_ID.to_owned(),
            actions: vec![RewindTargetAction::RestoreWorktree {
                target: RewindWorktreeTarget::Checkpoint {
                    checkpoint_id: soxu_protocol::CheckpointId(checkpoint.checkpoint_id),
                },
            }],
        }))
        .expect("Rewind 预览")
    else {
        panic!("结果类型错误");
    };
    let ticket = RewindApprovalTicket {
        operation_id: plan.operation_id.clone(),
        workspace_id: plan.workspace_id.clone(),
        session_id: plan.session_id.clone(),
        approved_actions: plan.actions.clone(),
        plan_digest: plan.plan_digest.clone(),
        idempotency_key: "rewind-terminal-fail".to_owned(),
        expires_at: plan.expires_at,
    };
    fixture.fail_terminal_save();

    let error = fixture
        .rpc(RpcCommand::ExecuteRewind(ticket))
        .expect_err("终态落盘失败必须返回部分完成/未知");
    assert_eq!(error.code, ErrorCode::PartialNeedsRecovery);
    assert!(
        error.summary_zh.contains("未能持久化"),
        "{}",
        error.summary_zh
    );
    assert!(
        error.impact_scope_zh.contains("可能已"),
        "{}",
        error.impact_scope_zh
    );
    assert!(
        !error.impact_scope_zh.contains("未修改")
            && !error.impact_scope_zh.contains("未改变")
            && !error.summary_zh.contains("未执行"),
        "{}",
        error.impact_scope_zh
    );
    assert_eq!(
        std::fs::read(fixture.repo.join("note.txt")).expect("读取恢复文件"),
        b"baseline\n",
        "工作树恢复副作用已经发生"
    );
    assert!(
        state_directory
            .join(format!("rewind-consumed-{}", plan.operation_id.0))
            .is_file(),
        "写入前持久化的授权消费/恢复记录必须存在"
    );
    let RpcResultData::GitOperationStatus(stored) = fixture
        .rpc(RpcCommand::GetGitOperationStatus(GitOperationStatusQuery {
            workspace_id: WORKSPACE_ID.to_owned(),
            session_id: Some(SESSION_ID.to_owned()),
            kind: GitOperationKind::Rewind,
            lookup: GitOperationLookup::OperationId {
                operation_id: plan.operation_id.clone(),
            },
        }))
        .expect("写前 Rewind 操作记录必须存在")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(
        stored.stage,
        GitOperationStage::Rewind(RewindStage::PartialNeedsRecovery)
    );
    assert_eq!(stored.error_code, Some(ErrorCode::PartialNeedsRecovery));
    assert!(
        stored
            .unknown
            .worktree_paths
            .contains(&"note.txt".to_owned())
    );
    let safety = stored.safety.as_ref().expect("恢复 Safety 关联");
    assert_eq!(
        Some(safety.safety_id.0.clone()),
        soxu_git::rewind_consumed_safety(
            &state_directory,
            &plan.operation_id.0,
            "rewind-terminal-fail"
        )
        .expect("读取消费关联")
    );
    drop(fixture.state);
    assert_restart_status(fixture._data_dir.path(), &stored, "rewind-terminal-fail");
}

#[test]
fn rewind_observation_drift_is_recorded_as_partial_with_redacted_detail() {
    use soxu_git::{
        RewindApplyReport, RewindApplyStatus, RewindChangeKind, RewindObservationDrift,
        RewindPathOutcome, RewindPathResult, RewindPlan, RewindPlanBindings,
    };

    let sensitive = "/private-fixture/repo/note.txt";
    let report = RewindApplyReport {
        schema_version: 1,
        operation_id: "op-rewind-drift".to_owned(),
        plan_digest: "digest".to_owned(),
        approval_digest: Some("approval".to_owned()),
        idempotency_key: "idem-rewind-drift".to_owned(),
        safety_id: Some("safety-drift".to_owned()),
        safety_durable: true,
        // 即使上游错误地仍宣称 Completed，守护进程也必须按漂移强制降级。
        status: RewindApplyStatus::Completed,
        actions: Vec::new(),
        paths: vec![RewindPathResult {
            action_index: 0,
            path: b"note.txt".to_vec(),
            change: RewindChangeKind::Replaced,
            outcome: RewindPathOutcome::Applied,
            detail: Some(sensitive.to_owned()),
            observed_after: None,
        }],
        head_before: Some("1".repeat(40)),
        head_after: Some("2".repeat(40)),
        index_digest_before: Some("3".repeat(64)),
        index_digest_after: Some("3".repeat(64)),
        observation_drift: vec![RewindObservationDrift::HeadChanged],
        started_at: "2026-01-01T00:00:00Z".to_owned(),
        finished_at: "2026-01-01T00:00:01Z".to_owned(),
        detail: Some(format!("原始错误：{sensitive}")),
    };
    assert_eq!(
        effective_rewind_status(&report),
        RewindApplyStatus::PartialNeedsRecovery
    );
    let summary = rewind_partial_summary(&report);
    assert!(summary.contains("HEAD 在应用期间发生变化"), "{summary}");
    assert!(
        !summary.contains("private-fixture") && !summary.contains("原始错误"),
        "漂移摘要不得透传原始详情或路径：{summary}"
    );

    let plan = RewindPlan {
        schema_version: 1,
        operation_id: report.operation_id.clone(),
        workspace_id: WORKSPACE_ID.to_owned(),
        session_id: SESSION_ID.to_owned(),
        actions: Vec::new(),
        worktree_changes: Vec::new(),
        index_changes: Vec::new(),
        blockers: Vec::new(),
        estimated_safety_bytes: 0,
        plan_digest: report.plan_digest.clone(),
        expires_at: Utc::now(),
        created_at: Utc::now(),
        bindings: RewindPlanBindings {
            worktree_root: PathBuf::from("repo"),
            git_dir: PathBuf::from("repo/.git"),
            common_dir: PathBuf::from("repo/.git"),
            directory_identity: Vec::new(),
            head_ref: Some(b"refs/heads/main".to_vec()),
            head_oid: report.head_before.clone(),
            index_digest: report.index_digest_before.clone(),
            configuration_digest: "config".to_owned(),
            platform: "test".to_owned(),
            policy_version: "1".to_owned(),
        },
    };
    let record = build_rewind_record(
        &plan,
        Some(&report),
        Some(ErrorCode::PartialNeedsRecovery),
        &summary,
    );
    assert_eq!(
        record.stage,
        GitOperationStage::Rewind(RewindStage::PartialNeedsRecovery),
        "带漂移的报告绝不能被映射成 Completed"
    );
    assert_eq!(record.error_code, Some(ErrorCode::PartialNeedsRecovery));
    assert_eq!(record.summary, summary);
    assert!(record.summary.contains("HEAD 在应用期间发生变化"));
    assert!(
        !record.summary.contains("private-fixture") && !record.summary.contains("原始错误"),
        "操作记录只允许固定脱敏详情：{}",
        record.summary
    );
}
