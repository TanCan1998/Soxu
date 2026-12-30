//! M3 Git 写入口：计划持久化、票据核验、真实提交/回退执行与脱敏操作记录。

use super::{
    ActionableError, DaemonState, ErrorCode, display_path, git_rewind_target_action, internal_err,
    lock_err, run_git_plane,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use soxu_protocol::{
    CommitApprovalTicket, CommitStage, DaemonEvent, DaemonFeature, GitOperationId,
    GitOperationKind, GitOperationLookup, GitOperationPathScope, GitOperationRecord,
    GitOperationStage, GitOperationStatusQuery, GitPublishedCommit, RewindApprovalTicket,
    RewindStage, RpcResultData, SafetyId, SafetyProtectionState, SafetyRetentionPolicy,
    SafetySnapshotHandle, SafetyVerificationState,
};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const PLAN_COMMIT_PREFIX: &str = "plan-commit-";
const PLAN_REWIND_PREFIX: &str = "plan-rewind-";
const OPERATION_PREFIX: &str = "operation-";
const MAX_IDEMPOTENCY_BYTES: usize = 128;
const REWIND_OPERATION_KIND: &str = "rewind";
const COMMIT_OPERATION_KIND: &str = "commit";

static NEXT_FILE_TEMP: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct StoredCommitPlan {
    pub plan: soxu_git::CommitPlanPreview,
    pub workspace_id: String,
    pub message: String,
    pub selected_paths: Vec<String>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct StoredRewindPlan {
    pub plan: soxu_git::RewindPlan,
    pub workspace_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredOperation {
    record: GitOperationRecord,
    idempotency_key: String,
    kind: GitOperationKind,
    workspace_id: String,
    session_id: Option<String>,
}

fn valid_token(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && !value.starts_with('.')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn valid_idempotency_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_IDEMPOTENCY_BYTES
        && key.trim() == key
        && !key.chars().any(char::is_control)
}

fn write_json_atomic<T: Serialize>(
    directory: &Path,
    filename: &str,
    value: &T,
) -> Result<(), ActionableError> {
    let bytes = serde_json::to_vec(value).map_err(|error| internal_err(error.into()))?;
    let target = directory.join(filename);
    let temp = directory.join(format!(
        ".{filename}.tmp-{}-{}",
        std::process::id(),
        NEXT_FILE_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        std::io::Write::write_all(&mut file, &bytes)?;
        file.sync_all()
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(write_error("无法写入 Git 计划或操作记录", error));
    }
    std::fs::rename(&temp, &target).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        write_error("无法提交 Git 计划或操作记录", error)
    })?;
    #[cfg(unix)]
    if let Ok(directory) = std::fs::File::open(directory) {
        let _ = directory.sync_all();
    }
    Ok(())
}

fn write_error(summary: &str, error: std::io::Error) -> ActionableError {
    ActionableError::new(
        ErrorCode::InternalError,
        summary,
        "该请求未执行，ref、主 index、工作树与对象库均未修改",
        "请检查守护进程数据目录权限后重试",
    )
    .with_diagnostic(format!("io_kind={:?}", error.kind()))
}

/// 写后终态持久化失败：Git 写入可能已经发生，绝不能复用“未修改”文案与错误码。
fn terminal_record_persist_error() -> ActionableError {
    ActionableError::new(
        ErrorCode::PartialNeedsRecovery,
        "Git 操作已执行，但最终操作记录未能持久化",
        "Git 写入或发布可能已部分或全部生效，ref、主 index 与工作树状态需按仓库现场及既有 Intent 核验",
        "请先核验仓库状态与操作记录中的预写 Intent，确认前不要重复提交同一票据",
    )
    .with_diagnostic("terminal_operation_record_persist_failed")
}

fn terminal_event_persist_error() -> ActionableError {
    ActionableError::new(
        ErrorCode::PartialNeedsRecovery,
        "Git 操作终态已记录，但状态事件未能持久化",
        "Git 写入或发布可能已生效，客户端事件流与本机操作记录可能暂未一致",
        "请通过操作状态查询确认终态结果，以仓库现场与查询结果为准",
    )
    .with_diagnostic("terminal_operation_event_persist_failed")
}

fn read_json<T: for<'de> Deserialize<'de>>(
    directory: &Path,
    filename: &str,
    missing: &str,
) -> Result<T, ActionableError> {
    let path = directory.join(filename);
    let bytes = std::fs::read(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ActionableError::new(
                ErrorCode::NotFound,
                missing,
                "该请求未执行，ref、主 index、工作树与对象库均未修改",
                "请重新预览以获取新的计划与票据后重试",
            )
        } else {
            write_error("无法读取 Git 计划或操作记录", error)
        }
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        ActionableError::new(
            ErrorCode::WorkspaceDamaged,
            "Git 计划或操作记录已损坏",
            "该请求未执行，ref、主 index、工作树与对象库均未修改",
            "请重新预览以获取新的计划与票据后重试",
        )
        .with_diagnostic(format!("json_error={error}"))
    })
}

pub(super) fn store_commit_plan(
    state_directory: &Path,
    workspace_id: &str,
    message: &str,
    plan: &soxu_git::CommitPlanPreview,
) -> Result<(), ActionableError> {
    if !valid_token(&plan.operation_id, 128) {
        return Err(ActionableError::new(
            ErrorCode::InternalError,
            "Git 预览计划标识不合法",
            "该请求未执行",
            "请重试；若持续失败请升级守护进程",
        ));
    }
    let stored = StoredCommitPlan {
        plan: plan.clone(),
        workspace_id: workspace_id.to_owned(),
        message: message.to_owned(),
        selected_paths: plan
            .selections
            .iter()
            .map(|selection| display_path(&selection.path))
            .collect(),
        expires_at: plan.created_at
            + chrono::Duration::minutes(super::GIT_PREVIEW_TICKET_TTL_MINUTES),
    };
    write_json_atomic(
        state_directory,
        &format!("{PLAN_COMMIT_PREFIX}{}.json", plan.operation_id),
        &stored,
    )
}

pub(super) fn store_rewind_plan(
    state_directory: &Path,
    plan: &soxu_git::RewindPlan,
) -> Result<(), ActionableError> {
    if !valid_token(&plan.operation_id, 128) {
        return Err(ActionableError::new(
            ErrorCode::InternalError,
            "Rewind 预览计划标识不合法",
            "该请求未执行",
            "请重试；若持续失败请升级守护进程",
        ));
    }
    let stored = StoredRewindPlan {
        plan: plan.clone(),
        workspace_id: plan.workspace_id.clone(),
        session_id: plan.session_id.clone(),
    };
    write_json_atomic(
        state_directory,
        &format!("{PLAN_REWIND_PREFIX}{}.json", plan.operation_id),
        &stored,
    )
}

fn plan_root_matches(root: &Path, expected: &Path) -> bool {
    super::native_history::same_directory(root, expected)
}

fn operation_filename(operation_id: &str) -> String {
    format!("{OPERATION_PREFIX}{operation_id}.json")
}

fn operation_id_sort_key(stored: &StoredOperation) -> (&str, &str) {
    (stored.record.operation_id.0.as_str(), stored.kind_token())
}

impl StoredOperation {
    fn kind_token(&self) -> &'static str {
        match self.kind {
            GitOperationKind::Checkpoint => "checkpoint",
            GitOperationKind::Rewind => REWIND_OPERATION_KIND,
            GitOperationKind::StructuredCommit => COMMIT_OPERATION_KIND,
        }
    }
}

fn save_operation(state_directory: &Path, stored: &StoredOperation) -> Result<(), ActionableError> {
    if !valid_token(&stored.record.operation_id.0, 128) {
        return Err(ActionableError::new(
            ErrorCode::InternalError,
            "Git 操作标识不合法",
            "操作状态未能写入本地记录",
            "请查看守护进程数据目录后重试",
        ));
    }
    write_json_atomic(
        state_directory,
        &operation_filename(&stored.record.operation_id.0),
        stored,
    )
}

fn load_operation(state_directory: &Path, operation_id: &str) -> Option<StoredOperation> {
    if !valid_token(operation_id, 128) {
        return None;
    }
    let bytes = std::fs::read(state_directory.join(operation_filename(operation_id))).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn existing_operation_for_attempt(
    state_directory: &Path,
    operation_id: &str,
    workspace_id: &str,
    kind: GitOperationKind,
    idempotency_key: &str,
) -> bool {
    if let Some(existing) = load_operation(state_directory, operation_id) {
        return existing.kind == kind || existing.workspace_id == workspace_id;
    }
    let Ok(entries) = std::fs::read_dir(state_directory) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with(OPERATION_PREFIX) || !name.ends_with(".json") {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path()) else {
            continue;
        };
        let Ok(stored) = serde_json::from_slice::<StoredOperation>(&bytes) else {
            continue;
        };
        if stored.workspace_id == workspace_id
            && stored.kind == kind
            && stored.idempotency_key == idempotency_key
        {
            return true;
        }
    }
    false
}

fn replay_error() -> ActionableError {
    ActionableError::new(
        ErrorCode::Conflict,
        "同一操作或幂等键已执行过 Git 写入",
        "该请求未执行，ref、主 index、工作树与对象库均未修改",
        "请通过操作状态查询确认既有结果，勿重复提交同一票据",
    )
}

fn sanitized_error(code: ErrorCode, summary: &str, remediation: &str) -> ActionableError {
    ActionableError::new(
        code,
        summary,
        "该请求未执行或未完成，ref、主 index、工作树与对象库按操作记录状态为准",
        remediation,
    )
}

fn commit_error_from_preview(error: soxu_git::CommitPreviewError) -> ActionableError {
    let code = match &error {
        soxu_git::CommitPreviewError::Invalid(_) | soxu_git::CommitPreviewError::Budget(_) => {
            ErrorCode::ValidationFailed
        }
        soxu_git::CommitPreviewError::Blocked(_)
        | soxu_git::CommitPreviewError::DigestMismatch
        | soxu_git::CommitPreviewError::Drift => ErrorCode::Conflict,
        _ => ErrorCode::InternalError,
    };
    let summary = match code {
        ErrorCode::ValidationFailed => "结构化提交请求不合法",
        ErrorCode::Conflict => "结构化提交计划已漂移或存在阻断，旧批准失效",
        _ => "结构化提交执行前的仓库查询失败",
    };
    sanitized_error(code, summary, "请重新预览结构化提交并确认阻断项后再执行")
}

fn commit_tree_error_code(error: &soxu_git::CommitTreeError) -> (ErrorCode, &'static str) {
    match error {
        soxu_git::CommitTreeError::Invalid(_) | soxu_git::CommitTreeError::Budget(_) => {
            (ErrorCode::ValidationFailed, "结构化提交构树请求不合法")
        }
        soxu_git::CommitTreeError::Preview(_) => {
            (ErrorCode::Conflict, "结构化提交构树期间旧批准失效")
        }
        soxu_git::CommitTreeError::DigestMismatch | soxu_git::CommitTreeError::Drift => {
            (ErrorCode::Conflict, "结构化提交构树期间仓库发生漂移")
        }
        _ => (ErrorCode::InternalError, "结构化提交构树失败"),
    }
}

fn commit_publish_error(error: &soxu_git::CommitPublishError) -> (ErrorCode, &'static str) {
    use soxu_git::CommitPublishError as E;
    match error {
        E::Invalid(_) | E::Budget(_) => (ErrorCode::ValidationFailed, "结构化提交发布请求不合法"),
        E::Preview(_) => (
            ErrorCode::Conflict,
            "结构化提交发布前复核发现计划漂移或阻断",
        ),
        E::Tree(_) => (ErrorCode::InternalError, "结构化提交树级不变量未通过"),
        E::DigestMismatch | E::Drift => (ErrorCode::Conflict, "结构化提交计划摘要或观察值已漂移"),
        E::HooksUnsupported { .. } => (
            ErrorCode::PolicyDenied,
            "仓库存在提交 hooks，首版没有受审计的 hooks 适配器，已拒绝发布",
        ),
        E::SigningUnsupported => (
            ErrorCode::PolicyDenied,
            "仓库要求签名提交，首版没有受控签名器，已拒绝发布",
        ),
        E::IdentityMissing(_) => (ErrorCode::ValidationFailed, "仓库未配置可用的提交身份"),
        E::MessageRejected(_) => (ErrorCode::ValidationFailed, "提交消息被拒绝"),
        E::TicketExpired => (ErrorCode::ValidationFailed, "提交票据已过期"),
        E::CasConflict { .. } => (ErrorCode::Conflict, "目标分支已被外部更新，提交未发布"),
        E::IndexLocked => (ErrorCode::Conflict, "主 index 正被其他操作占用，提交未发布"),
        E::PartialNeedsRecovery(_) => (
            ErrorCode::PartialNeedsRecovery,
            "ref 已发布但主 index 未完成，需要按 Intent 恢复",
        ),
        E::Injected(_) | E::Timeout | E::Output(_) | E::Git { .. } | E::Io(_) => {
            (ErrorCode::InternalError, "结构化提交发布失败")
        }
    }
}

fn commit_stage(stage: soxu_git::CommitPublishStage) -> CommitStage {
    use soxu_git::CommitPublishStage as S;
    match stage {
        S::Rejected | S::CasConflict => CommitStage::FailedBeforePublish,
        S::PreparingObjects => CommitStage::StagingPrivateTree,
        S::Prepared => CommitStage::PublishReady,
        S::RefPublished => CommitStage::RefPublished,
        S::Completed => CommitStage::Completed,
        S::PartialNeedsRecovery => CommitStage::PartialNeedsRecovery,
    }
}

fn build_commit_record(
    operation_id: &str,
    workspace_id: &str,
    selected_paths: &[String],
    report: Option<&soxu_git::CommitPublishReport>,
    error_code: Option<ErrorCode>,
    summary: &str,
) -> GitOperationRecord {
    let Some(report) = report else {
        return GitOperationRecord {
            operation_id: GitOperationId(operation_id.to_owned()),
            workspace_id: workspace_id.to_owned(),
            session_id: None,
            stage: GitOperationStage::StructuredCommit(CommitStage::FailedBeforePublish),
            error_code,
            published_commit: None,
            applied: GitOperationPathScope {
                worktree_paths: Vec::new(),
                index_paths: Vec::new(),
            },
            pending_recovery: GitOperationPathScope {
                worktree_paths: Vec::new(),
                index_paths: Vec::new(),
            },
            unknown: GitOperationPathScope {
                worktree_paths: Vec::new(),
                index_paths: Vec::new(),
            },
            safety: None,
            ref_published_index_pending: false,
            summary: summary.to_owned(),
        };
    };
    let stage = commit_stage(report.stage);
    let partial = report.stage == soxu_git::CommitPublishStage::PartialNeedsRecovery;
    let index_installed = report.index.state == soxu_git::CommitIndexInstallState::Installed;
    let published = match report.stage {
        soxu_git::CommitPublishStage::RefPublished | soxu_git::CommitPublishStage::Completed => {
            report.new_oid.is_some()
        }
        // CAS 命令结果未知（索引尚未尝试安装）时不能声称 ref 已发布；
        // 其余部分完成状态均以已产生发布副作用或未知影响记录。
        soxu_git::CommitPublishStage::PartialNeedsRecovery => {
            report.new_oid.is_some()
                && report.index.state != soxu_git::CommitIndexInstallState::NotAttempted
        }
        _ => false,
    };
    let final_verify_unknown = partial && index_installed;
    let applied_index = if index_installed && !final_verify_unknown {
        selected_paths.to_vec()
    } else {
        Vec::new()
    };
    let pending_index = if published && !index_installed {
        selected_paths.to_vec()
    } else {
        Vec::new()
    };
    let unknown_index = if partial && (!published || final_verify_unknown) {
        selected_paths.to_vec()
    } else {
        Vec::new()
    };
    GitOperationRecord {
        operation_id: GitOperationId(operation_id.to_owned()),
        workspace_id: workspace_id.to_owned(),
        session_id: None,
        stage: GitOperationStage::StructuredCommit(stage),
        error_code,
        published_commit: published.then(|| GitPublishedCommit {
            branch_ref: display_path(&report.target_ref),
            commit_oid: report.new_oid.clone().unwrap_or_default(),
            paths: selected_paths.to_vec(),
        }),
        applied: GitOperationPathScope {
            worktree_paths: Vec::new(),
            index_paths: applied_index,
        },
        pending_recovery: GitOperationPathScope {
            worktree_paths: Vec::new(),
            index_paths: pending_index.clone(),
        },
        unknown: GitOperationPathScope {
            worktree_paths: Vec::new(),
            index_paths: unknown_index,
        },
        safety: None,
        ref_published_index_pending: published && !index_installed,
        summary: summary.to_owned(),
    }
}

fn commit_partial_detail(report: &soxu_git::CommitPublishReport) -> (&'static str, &'static str) {
    match report.index.state {
        soxu_git::CommitIndexInstallState::Installed => (
            "结构化提交已发布但最终核验未完成，状态未知，需要按 Intent 恢复",
            "请通过操作状态查询确认已发布提交与主 index 的真实状态后收口",
        ),
        soxu_git::CommitIndexInstallState::NotAttempted => (
            "结构化提交发布结果未知，需要按 Intent 核验 ref 与主 index",
            "请通过操作状态查询并核对仓库 ref、主 index 与 Intent，确认前不要重复提交",
        ),
        soxu_git::CommitIndexInstallState::Failed => (
            "结构化提交已发布但主 index 未完成，需要按 Intent 恢复",
            "请通过操作状态查询确认已发布提交并恢复主 index",
        ),
    }
}

fn rewind_apply_error(error: &soxu_git::RewindApplyError) -> (ErrorCode, &'static str) {
    use soxu_git::RewindApplyError as E;
    match error {
        E::Rejected(_) => (ErrorCode::Conflict, "Rewind 未通过重新核验，已拒绝且零写入"),
        E::Busy => (ErrorCode::Conflict, "同一工作树已有 Soxu 写操作"),
        E::Invalid(_) => (ErrorCode::ValidationFailed, "Rewind 应用请求不合法"),
        E::Rewind(rewind) => match rewind {
            soxu_git::RewindError::UnsupportedPlatform => (
                ErrorCode::Unsupported,
                "当前平台缺少稳定句柄锚定能力，Rewind 未执行",
            ),
            soxu_git::RewindError::Invalid(_) | soxu_git::RewindError::Budget(_) => {
                (ErrorCode::ValidationFailed, "Rewind 请求或预算不合法")
            }
            soxu_git::RewindError::UnknownTarget(_) | soxu_git::RewindError::TargetMismatch => (
                ErrorCode::NotFound,
                "找不到该 Rewind 目标或目标不属于当前作用域",
            ),
            soxu_git::RewindError::Expired => (ErrorCode::Conflict, "Rewind 票据已过期"),
            soxu_git::RewindError::Replayed => (ErrorCode::Conflict, "Rewind 票据已使用（重放）"),
            soxu_git::RewindError::Blocked(_) => {
                (ErrorCode::Conflict, "Rewind 重检存在阻断项，未执行任何写入")
            }
            soxu_git::RewindError::DigestMismatch
            | soxu_git::RewindError::BindingMismatch
            | soxu_git::RewindError::ActionMismatch
            | soxu_git::RewindError::Drift
            | soxu_git::RewindError::Record(_) => (
                ErrorCode::Conflict,
                "Rewind 计划摘要、动作集合或观察值已漂移",
            ),
            soxu_git::RewindError::Timeout
            | soxu_git::RewindError::Git { .. }
            | soxu_git::RewindError::Probe(_)
            | soxu_git::RewindError::Io(_) => (ErrorCode::InternalError, "Rewind 执行失败"),
        },
        E::Safety(safety) => match safety {
            soxu_git::SafetyError::UnsupportedPlatform => (
                ErrorCode::Unsupported,
                "当前平台缺少稳定句柄锚定能力，Rewind 未执行",
            ),
            _ => (
                ErrorCode::SafetyIncomplete,
                "Safety 快照未达到 durable 状态，已拒绝 Rewind",
            ),
        },
        E::Io(_) | E::Git { .. } => (ErrorCode::InternalError, "Rewind 执行失败"),
    }
}

fn rewind_stage(status: soxu_git::RewindApplyStatus) -> RewindStage {
    match status {
        soxu_git::RewindApplyStatus::Completed => RewindStage::Completed,
        soxu_git::RewindApplyStatus::PartialNeedsRecovery => RewindStage::PartialNeedsRecovery,
        soxu_git::RewindApplyStatus::FailedBeforeApply => RewindStage::FailedBeforeApply,
    }
}

/// 报告若携带任何应用后漂移/未知类别，强制按部分完成映射，绝不产出 Completed。
fn effective_rewind_status(report: &soxu_git::RewindApplyReport) -> soxu_git::RewindApplyStatus {
    if report.status == soxu_git::RewindApplyStatus::Completed
        && !report.observation_drift.is_empty()
    {
        soxu_git::RewindApplyStatus::PartialNeedsRecovery
    } else {
        report.status
    }
}

/// 只使用固定脱敏短语拼接漂移详情，绝不透传路径或原始 Git 输出。
fn rewind_observation_drift_detail(report: &soxu_git::RewindApplyReport) -> Option<String> {
    let mut parts: Vec<&'static str> = Vec::new();
    for drift in &report.observation_drift {
        let detail = drift.detail_zh();
        if !parts.contains(&detail) {
            parts.push(detail);
        }
    }
    (!parts.is_empty()).then(|| parts.join("；"))
}

fn rewind_partial_summary(report: &soxu_git::RewindApplyReport) -> String {
    match rewind_observation_drift_detail(report) {
        Some(detail) => format!("Rewind 部分完成，仓库观察值漂移或无法复核：{detail}"),
        None => "Rewind 部分完成，需要按 Safety 人工收口".to_owned(),
    }
}

fn safety_handle(report: &soxu_git::RewindApplyReport) -> Option<SafetySnapshotHandle> {
    let safety_id = report.safety_id.as_ref()?;
    let durable = report.safety_durable;
    Some(SafetySnapshotHandle {
        safety_id: SafetyId(safety_id.clone()),
        worktree: if durable {
            SafetyProtectionState::Durable
        } else {
            SafetyProtectionState::Incomplete
        },
        index: if durable {
            SafetyProtectionState::Durable
        } else {
            SafetyProtectionState::Incomplete
        },
        retention: SafetyRetentionPolicy::UntilReleased,
        verification: if durable {
            SafetyVerificationState::Verified
        } else {
            SafetyVerificationState::Pending
        },
    })
}

fn build_rewind_record(
    plan: &soxu_git::RewindPlan,
    report: Option<&soxu_git::RewindApplyReport>,
    error_code: Option<ErrorCode>,
    summary: &str,
) -> GitOperationRecord {
    let mut applied_worktree = Vec::new();
    let mut applied_index = Vec::new();
    let mut pending_worktree = Vec::new();
    let mut pending_index = Vec::new();
    let mut unknown_worktree = Vec::new();
    let mut unknown_index = Vec::new();
    let mut stage = RewindStage::FailedBeforeApply;
    let mut safety = None;
    if let Some(report) = report {
        stage = rewind_stage(effective_rewind_status(report));
        safety = safety_handle(report);
        for path in &report.paths {
            let is_index = plan.actions.get(path.action_index).is_some_and(|scope| {
                matches!(
                    scope.action,
                    soxu_git::RewindTargetAction::RestoreIndex { .. }
                )
            });
            let target = display_path(&path.path);
            match path.outcome {
                soxu_git::RewindPathOutcome::Applied => {
                    if is_index {
                        applied_index.push(target);
                    } else {
                        applied_worktree.push(target);
                    }
                }
                soxu_git::RewindPathOutcome::Skipped => {}
                soxu_git::RewindPathOutcome::Failed => {
                    if is_index {
                        pending_index.push(target);
                    } else {
                        pending_worktree.push(target);
                    }
                }
                soxu_git::RewindPathOutcome::Unknown => {
                    if is_index {
                        unknown_index.push(target);
                    } else {
                        unknown_worktree.push(target);
                    }
                }
            }
        }
    }
    GitOperationRecord {
        operation_id: GitOperationId(plan.operation_id.clone()),
        workspace_id: plan.workspace_id.clone(),
        session_id: Some(plan.session_id.clone()),
        stage: GitOperationStage::Rewind(stage),
        error_code,
        published_commit: None,
        applied: GitOperationPathScope {
            worktree_paths: applied_worktree,
            index_paths: applied_index,
        },
        pending_recovery: GitOperationPathScope {
            worktree_paths: pending_worktree,
            index_paths: pending_index,
        },
        unknown: GitOperationPathScope {
            worktree_paths: unknown_worktree,
            index_paths: unknown_index,
        },
        safety,
        ref_published_index_pending: false,
        summary: summary.to_owned(),
    }
}

/// 同一写锁内读取持久预写记录：非终态不能被误报为仍在执行。
fn recover_interrupted_operation(directory: &Path, stored: &mut StoredOperation) {
    let id = &stored.record.operation_id.0;
    match stored.record.stage {
        GitOperationStage::StructuredCommit(
            CommitStage::Revalidating
            | CommitStage::StagingPrivateTree
            | CommitStage::PublishReady
            | CommitStage::RefPublished
            | CommitStage::IndexInstalled,
        ) => {
            stored.record.stage =
                GitOperationStage::StructuredCommit(CommitStage::PartialNeedsRecovery);
            if let Ok(plan) = read_json::<StoredCommitPlan>(
                directory,
                &format!("{PLAN_COMMIT_PREFIX}{id}.json"),
                "找不到计划",
            ) {
                stored.record.unknown.index_paths = plan.selected_paths;
            }
        }
        GitOperationStage::Rewind(
            RewindStage::Revalidating
            | RewindStage::CapturingSafety
            | RewindStage::SafetyDurable
            | RewindStage::Applying
            | RewindStage::Verifying,
        ) => {
            stored.record.stage = GitOperationStage::Rewind(RewindStage::PartialNeedsRecovery);
            if let Ok(plan) = read_json::<StoredRewindPlan>(
                directory,
                &format!("{PLAN_REWIND_PREFIX}{id}.json"),
                "找不到计划",
            ) {
                for scope in plan.plan.actions {
                    let paths = scope.paths.iter().map(|path| display_path(path));
                    if matches!(
                        scope.action,
                        soxu_git::RewindTargetAction::RestoreIndex { .. }
                    ) {
                        stored.record.unknown.index_paths.extend(paths);
                    } else {
                        stored.record.unknown.worktree_paths.extend(paths);
                    }
                }
            }
            if let Ok(Some(id)) =
                soxu_git::rewind_consumed_safety(directory, id, &stored.idempotency_key)
            {
                stored.record.safety = Some(SafetySnapshotHandle {
                    safety_id: SafetyId(id),
                    worktree: SafetyProtectionState::Durable,
                    index: SafetyProtectionState::Durable,
                    retention: SafetyRetentionPolicy::UntilReleased,
                    verification: SafetyVerificationState::Verified,
                });
            }
        }
        _ => return,
    }
    stored.record.error_code = Some(ErrorCode::PartialNeedsRecovery);
    stored.record.summary = "Git 操作终态未持久化，状态未知；请依据预写 Intent 或 Safety 核验仓库现场，确认前不要重放票据".to_owned();
}

fn converted_ticket_actions_match(
    plan: &soxu_git::RewindPlan,
    ticket: &RewindApprovalTicket,
) -> bool {
    if ticket.approved_actions.len() != plan.actions.len() {
        return false;
    }
    for scope in &ticket.approved_actions {
        let action = git_rewind_target_action(&scope.action);
        let Some(expected) = plan
            .actions
            .iter()
            .find(|candidate| candidate.action == action)
        else {
            return false;
        };
        let mut actual_paths = scope.paths.clone();
        actual_paths.sort();
        let mut expected_paths: Vec<String> = expected
            .paths
            .iter()
            .map(|path| display_path(path))
            .collect();
        expected_paths.sort();
        if actual_paths != expected_paths {
            return false;
        }
    }
    true
}

impl DaemonState {
    fn commit_publish_fault(&self) -> soxu_git::CommitPublishFault {
        #[cfg(test)]
        {
            self.commit_publish_fault
                .lock()
                .map(|fault| *fault)
                .unwrap_or(soxu_git::CommitPublishFault::None)
        }
        #[cfg(not(test))]
        {
            soxu_git::CommitPublishFault::None
        }
    }

    fn save_terminal_operation(
        &self,
        state_directory: &Path,
        stored: &StoredOperation,
    ) -> Result<(), ActionableError> {
        #[cfg(test)]
        if self.fail_git_terminal_save.load(Ordering::SeqCst) {
            return Err(terminal_record_persist_error());
        }
        save_operation(state_directory, stored).map_err(|_| terminal_record_persist_error())
    }

    pub(super) fn execute_structured_commit(
        &self,
        ticket: CommitApprovalTicket,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate.require(DaemonFeature::GitWrite)?;
        if ticket.workspace_id.trim().is_empty()
            || !valid_token(&ticket.operation_id.0, 128)
            || ticket.plan_digest.is_empty()
            || !valid_idempotency_key(&ticket.idempotency_key)
            || ticket.selected_paths.is_empty()
        {
            return Err(super::git_validation_err(
                "结构化提交批准票据不合法",
                "票据必须携带已授权的工作区、操作、计划摘要、选中路径与幂等键",
            ));
        }
        let root = self.resolve_workspace_root(&ticket.workspace_id)?;
        let state_directory = self.git_state_dir()?;
        let stored: StoredCommitPlan = read_json(
            &state_directory,
            &format!("{PLAN_COMMIT_PREFIX}{}.json", ticket.operation_id.0),
            "找不到对应的结构化提交计划",
        )?;
        if stored.workspace_id != ticket.workspace_id
            || stored.plan.operation_id != ticket.operation_id.0
            || stored.plan.plan_digest != ticket.plan_digest
            || stored.expires_at != ticket.expires_at
            || !plan_root_matches(&root, &stored.plan.bindings.worktree_root)
        {
            return Err(sanitized_error(
                ErrorCode::Conflict,
                "结构化提交票据与已保存计划不一致或工作区已变化",
                "请重新预览结构化提交并确认批准动作后重试",
            ));
        }
        let mut ticket_paths = ticket.selected_paths.clone();
        ticket_paths.sort();
        let mut planned_paths = stored.selected_paths.clone();
        planned_paths.sort();
        if ticket_paths != planned_paths {
            return Err(sanitized_error(
                ErrorCode::Conflict,
                "结构化提交批准路径与已保存计划不一致",
                "请重新预览结构化提交并确认批准路径后重试",
            ));
        }
        if Utc::now() >= ticket.expires_at {
            return Err(super::git_validation_err(
                "结构化提交票据已过期",
                "票据有效期已过，请重新预览",
            ));
        }
        let _serial = self
            .git_write_lock
            .lock()
            .map_err(|_| lock_err("git write"))?;
        if existing_operation_for_attempt(
            &state_directory,
            &ticket.operation_id.0,
            &ticket.workspace_id,
            GitOperationKind::StructuredCommit,
            &ticket.idempotency_key,
        ) {
            return Err(replay_error());
        }
        let initial = build_commit_record(
            &ticket.operation_id.0,
            &ticket.workspace_id,
            &ticket.selected_paths,
            None,
            None,
            "结构化提交正在重新校验并执行",
        );
        let mut initial_stored = StoredOperation {
            record: initial,
            idempotency_key: ticket.idempotency_key.clone(),
            kind: GitOperationKind::StructuredCommit,
            workspace_id: ticket.workspace_id.clone(),
            session_id: None,
        };
        initial_stored.record.stage =
            GitOperationStage::StructuredCommit(CommitStage::Revalidating);
        save_operation(&state_directory, &initial_stored)?;
        self.emit(DaemonEvent::GitOperationProgressed {
            operation: initial_stored.record.clone(),
            error: None,
        })?;

        let selected_paths_for_closure = stored.selected_paths.clone();
        let plan = stored.plan.clone();
        let message = stored.message.clone();
        let policy_directory = state_directory.clone();
        let ticket_expires_at = ticket.expires_at;
        let publish_fault = self.commit_publish_fault();
        let execution = run_git_plane(move |runtime| {
            let probe = super::discover_git_probe()?;
            let policy = soxu_git::CommitPolicy {
                state_directory: policy_directory,
                fault: publish_fault,
                retain_completed_intent: true,
                ..soxu_git::CommitPolicy::default()
            };
            let request = soxu_git::CommitPreviewRequest::new(
                plan.selections
                    .iter()
                    .map(|selection| soxu_git::CommitSelection {
                        path: selection.path.clone(),
                        source: selection.source,
                    })
                    .collect(),
            );
            let revalidated = runtime
                .block_on(probe.preview_commit(&root, &request, &policy))
                .map_err(commit_error_from_preview)?;
            soxu_git::verify_commit_plan(&plan, &revalidated).map_err(commit_error_from_preview)?;
            let tree = runtime
                .block_on(probe.build_commit_tree(&root, &plan, &policy))
                .map_err(|error| {
                    let (code, summary) = commit_tree_error_code(&error);
                    sanitized_error(code, summary, "请重新预览结构化提交后重试")
                })?;
            let publish_ticket = soxu_git::CommitPublishTicket {
                message: message.into_bytes(),
                approved_plan_digest: plan.plan_digest.clone(),
                expires_at: ticket_expires_at,
            };
            match runtime.block_on(probe.publish_commit(
                &root,
                &plan,
                &tree,
                &publish_ticket,
                &policy,
            )) {
                Ok(report) => Ok(Err(report)),
                Err(soxu_git::CommitPublishError::PartialNeedsRecovery(report)) => Ok(Ok(*report)),
                Err(error) => {
                    let (code, summary) = commit_publish_error(&error);
                    Err(sanitized_error(
                        code,
                        summary,
                        "请核对操作状态与仓库 hooks/签名配置后重试或重新预览",
                    ))
                }
            }
        });

        let completed_report = match &execution {
            Ok(Ok(report)) | Ok(Err(report))
                if report.stage == soxu_git::CommitPublishStage::Completed =>
            {
                Some(report.clone())
            }
            _ => None,
        };
        let (record, failure_error) = match execution {
            Ok(Ok(report)) | Ok(Err(report)) => {
                let partial = report.stage == soxu_git::CommitPublishStage::PartialNeedsRecovery;
                if !partial && report.stage == soxu_git::CommitPublishStage::Completed {
                    let record = build_commit_record(
                        &ticket.operation_id.0,
                        &ticket.workspace_id,
                        &selected_paths_for_closure,
                        Some(&report),
                        None,
                        "结构化提交已完成，ref 与主 index 已同步",
                    );
                    (record, None)
                } else if partial {
                    let (summary, remediation) = commit_partial_detail(&report);
                    let error =
                        sanitized_error(ErrorCode::PartialNeedsRecovery, summary, remediation);
                    let record = build_commit_record(
                        &ticket.operation_id.0,
                        &ticket.workspace_id,
                        &selected_paths_for_closure,
                        Some(&report),
                        Some(ErrorCode::PartialNeedsRecovery),
                        summary,
                    );
                    (record, Some(error))
                } else {
                    let error = sanitized_error(
                        ErrorCode::Conflict,
                        "结构化提交未发布",
                        "请重新预览结构化提交并处理阻断后重试",
                    );
                    let record = build_commit_record(
                        &ticket.operation_id.0,
                        &ticket.workspace_id,
                        &selected_paths_for_closure,
                        Some(&report),
                        Some(ErrorCode::Conflict),
                        "结构化提交未发布，ref 与主 index 未改变",
                    );
                    (record, Some(error))
                }
            }
            Err(error) => {
                let code = error.code;
                let record = build_commit_record(
                    &ticket.operation_id.0,
                    &ticket.workspace_id,
                    &selected_paths_for_closure,
                    None,
                    Some(code),
                    "结构化提交在执行前被拒绝或失败，ref 与主 index 未改变",
                );
                (record, Some(error))
            }
        };

        initial_stored.record = record.clone();
        if self
            .save_terminal_operation(&state_directory, &initial_stored)
            .is_err()
        {
            drop(_serial);
            return Err(terminal_record_persist_error());
        }
        if let Some(report) = completed_report {
            report.release_completed_intent(&state_directory);
        }
        let emitted = self.emit(DaemonEvent::GitOperationProgressed {
            operation: record.clone(),
            error: failure_error.clone(),
        });
        drop(_serial);
        if emitted.is_err() {
            return Err(terminal_event_persist_error());
        }
        match record.stage {
            GitOperationStage::StructuredCommit(CommitStage::Completed)
            | GitOperationStage::StructuredCommit(CommitStage::PartialNeedsRecovery) => {
                Ok(RpcResultData::StructuredCommitExecuted(record))
            }
            _ => Err(failure_error.unwrap_or_else(|| {
                sanitized_error(
                    ErrorCode::Conflict,
                    "结构化提交未发布",
                    "请重新预览结构化提交并处理阻断后重试",
                )
            })),
        }
    }

    pub(super) fn execute_rewind(
        &self,
        ticket: RewindApprovalTicket,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate.require(DaemonFeature::GitWrite)?;
        if ticket.workspace_id.trim().is_empty()
            || ticket.session_id.trim().is_empty()
            || !valid_token(&ticket.operation_id.0, 128)
            || ticket.plan_digest.is_empty()
            || !valid_idempotency_key(&ticket.idempotency_key)
            || ticket.approved_actions.is_empty()
        {
            return Err(super::git_validation_err(
                "Rewind 批准票据不合法",
                "票据必须携带工作区、会话、操作、计划摘要、批准动作与幂等键",
            ));
        }
        super::require_session_id(&ticket.session_id)?;
        let root = self.resolve_workspace_root(&ticket.workspace_id)?;
        let state_directory = self.git_state_dir()?;
        let stored: StoredRewindPlan = read_json(
            &state_directory,
            &format!("{PLAN_REWIND_PREFIX}{}.json", ticket.operation_id.0),
            "找不到对应的 Rewind 计划",
        )?;
        if stored.plan.operation_id != ticket.operation_id.0
            || stored.workspace_id != ticket.workspace_id
            || stored.session_id != ticket.session_id
            || stored.plan.plan_digest != ticket.plan_digest
            || stored.plan.expires_at != ticket.expires_at
            || !plan_root_matches(&root, &stored.plan.bindings.worktree_root)
        {
            return Err(sanitized_error(
                ErrorCode::Conflict,
                "Rewind 票据与已保存计划不一致或工作区已变化",
                "请重新预览 Rewind 并确认批准动作后重试",
            ));
        }
        if !converted_ticket_actions_match(&stored.plan, &ticket) {
            return Err(sanitized_error(
                ErrorCode::Conflict,
                "Rewind 批准动作或路径范围与已保存计划不一致",
                "请重新预览 Rewind 并原样回传批准范围后重试",
            ));
        }
        if Utc::now() >= ticket.expires_at {
            return Err(super::git_validation_err(
                "Rewind 票据已过期",
                "票据有效期已过，请重新预览",
            ));
        }
        let _serial = self
            .git_write_lock
            .lock()
            .map_err(|_| lock_err("git write"))?;
        if existing_operation_for_attempt(
            &state_directory,
            &ticket.operation_id.0,
            &ticket.workspace_id,
            GitOperationKind::Rewind,
            &ticket.idempotency_key,
        ) {
            return Err(replay_error());
        }
        let initial_record =
            build_rewind_record(&stored.plan, None, None, "Rewind 正在重新校验并执行");
        let initial_record = GitOperationRecord {
            stage: GitOperationStage::Rewind(RewindStage::Revalidating),
            ..initial_record
        };
        let mut stored_operation = StoredOperation {
            record: initial_record.clone(),
            idempotency_key: ticket.idempotency_key.clone(),
            kind: GitOperationKind::Rewind,
            workspace_id: ticket.workspace_id.clone(),
            session_id: Some(ticket.session_id.clone()),
        };
        save_operation(&state_directory, &stored_operation)?;
        self.emit(DaemonEvent::GitOperationProgressed {
            operation: initial_record,
            error: None,
        })?;

        let plan = stored.plan.clone();
        let git_ticket = soxu_git::RewindApprovalTicket {
            operation_id: ticket.operation_id.0.clone(),
            workspace_id: ticket.workspace_id.clone(),
            session_id: ticket.session_id.clone(),
            approved_actions: ticket
                .approved_actions
                .iter()
                .map(|scope| soxu_git::RewindActionScope {
                    action: git_rewind_target_action(&scope.action),
                    paths: scope
                        .paths
                        .iter()
                        .map(|path| path.as_bytes().to_vec())
                        .collect(),
                })
                .collect(),
            plan_digest: ticket.plan_digest.clone(),
            idempotency_key: ticket.idempotency_key.clone(),
            expires_at: ticket.expires_at,
        };
        let apply_directory = state_directory.clone();
        let execution = run_git_plane(move |runtime| {
            let probe = super::discover_git_probe()?;
            let options = soxu_git::RewindApplyOptions::new(apply_directory);
            match runtime.block_on(probe.apply_rewind(&root, &plan, &git_ticket, &options)) {
                Ok(report) => Ok(Ok(report)),
                Err(soxu_git::RewindApplyError::Rejected(report)) => Ok(Ok(*report)),
                Err(error) => Ok(Err(error)),
            }
        });

        let (record, failure_error) = match execution {
            Ok(Ok(report)) => {
                let stage = effective_rewind_status(&report);
                match stage {
                    soxu_git::RewindApplyStatus::Completed => {
                        let record = build_rewind_record(
                            &stored.plan,
                            Some(&report),
                            None,
                            "Rewind 已完成，工作树与临时 index 已按批准范围恢复",
                        );
                        (record, None)
                    }
                    soxu_git::RewindApplyStatus::PartialNeedsRecovery => {
                        let summary = rewind_partial_summary(&report);
                        let error = sanitized_error(
                            ErrorCode::PartialNeedsRecovery,
                            &summary,
                            "请通过操作状态查询逐路径结果并依据 Safety 快照恢复",
                        );
                        let record = build_rewind_record(
                            &stored.plan,
                            Some(&report),
                            Some(ErrorCode::PartialNeedsRecovery),
                            &summary,
                        );
                        (record, Some(error))
                    }
                    soxu_git::RewindApplyStatus::FailedBeforeApply => {
                        let error = sanitized_error(
                            ErrorCode::Conflict,
                            "Rewind 在写入前被拒绝",
                            "请重新预览 Rewind 并确认票据、安全快照与仓库状态",
                        );
                        let record = build_rewind_record(
                            &stored.plan,
                            Some(&report),
                            Some(ErrorCode::Conflict),
                            "Rewind 在写入前被拒绝，工作树与主 index 未改变",
                        );
                        (record, Some(error))
                    }
                }
            }
            Ok(Err(error)) => {
                let (code, summary) = rewind_apply_error(&error);
                let failure = sanitized_error(
                    code,
                    summary,
                    "请重新预览 Rewind 并确认票据与仓库状态后重试",
                );
                let record = build_rewind_record(
                    &stored.plan,
                    None,
                    Some(code),
                    "Rewind 执行失败，未完成任何写入",
                );
                (record, Some(failure))
            }
            Err(_) => {
                let code = ErrorCode::InternalError;
                let summary = "Rewind 执行前的仓库查询失败";
                let failure = sanitized_error(
                    code,
                    summary,
                    "请重新预览 Rewind 并确认票据与仓库状态后重试",
                );
                let record = build_rewind_record(
                    &stored.plan,
                    None,
                    Some(code),
                    "Rewind 执行失败，未完成任何写入",
                );
                (record, Some(failure))
            }
        };
        stored_operation.record = record.clone();
        if self
            .save_terminal_operation(&state_directory, &stored_operation)
            .is_err()
        {
            drop(_serial);
            return Err(terminal_record_persist_error());
        }
        let emitted = self.emit(DaemonEvent::GitOperationProgressed {
            operation: record.clone(),
            error: failure_error.clone(),
        });
        drop(_serial);
        if emitted.is_err() {
            return Err(terminal_event_persist_error());
        }
        match record.stage {
            GitOperationStage::Rewind(RewindStage::Completed)
            | GitOperationStage::Rewind(RewindStage::PartialNeedsRecovery) => {
                Ok(RpcResultData::RewindExecuted(record))
            }
            _ => Err(failure_error.unwrap_or_else(|| {
                sanitized_error(
                    ErrorCode::Conflict,
                    "Rewind 未完成",
                    "请重新预览 Rewind 后重试",
                )
            })),
        }
    }

    pub(super) fn git_operation_status(
        &self,
        query: GitOperationStatusQuery,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate.require(DaemonFeature::GitWrite)?;
        if query.workspace_id.trim().is_empty() {
            return Err(super::git_validation_err(
                "Git 操作状态查询缺少工作区",
                "workspace_id 必须非空",
            ));
        }
        self.resolve_workspace_root(&query.workspace_id)?;
        let state_directory = self.git_state_dir()?;
        // 与写入口共用串行边界：取得锁后仍处于非终态即为中断/终态落盘失败，
        // 包括进程重启；不依赖仅在内存中存在的故障标志。
        let _serial = self
            .git_write_lock
            .lock()
            .map_err(|_| lock_err("git write"))?;
        let mut stored = match &query.lookup {
            GitOperationLookup::OperationId { operation_id } => {
                let Some(stored) = load_operation(&state_directory, &operation_id.0) else {
                    return Err(ActionableError::new(
                        ErrorCode::NotFound,
                        "找不到该 Git 操作记录",
                        "未返回任何操作状态",
                        "请刷新操作状态或重新执行受控 Git 操作",
                    ));
                };
                if stored.workspace_id != query.workspace_id || stored.kind != query.kind {
                    return Err(ActionableError::new(
                        ErrorCode::NotFound,
                        "找不到该 Git 操作记录",
                        "未返回任何操作状态",
                        "请核对工作区与操作类别后重试",
                    ));
                }
                stored
            }
            GitOperationLookup::IdempotencyKey { idempotency_key } => {
                if !valid_idempotency_key(idempotency_key) {
                    return Err(super::git_validation_err(
                        "幂等键不合法",
                        "幂等键必须非空、无首尾空白与控制字符且不超过 128 字节",
                    ));
                }
                let mut found = Vec::new();
                if let Ok(entries) = std::fs::read_dir(&state_directory) {
                    for entry in entries.flatten() {
                        let name = entry.file_name();
                        let Some(name) = name.to_str() else {
                            continue;
                        };
                        if !name.starts_with(OPERATION_PREFIX) || !name.ends_with(".json") {
                            continue;
                        }
                        let Ok(bytes) = std::fs::read(entry.path()) else {
                            continue;
                        };
                        let Ok(candidate) = serde_json::from_slice::<StoredOperation>(&bytes)
                        else {
                            continue;
                        };
                        if candidate.workspace_id == query.workspace_id
                            && candidate.kind == query.kind
                            && candidate.idempotency_key == *idempotency_key
                        {
                            found.push(candidate);
                        }
                    }
                }
                found.sort_by(|left, right| {
                    operation_id_sort_key(left).cmp(&operation_id_sort_key(right))
                });
                let Some(stored) = found.pop() else {
                    return Err(ActionableError::new(
                        ErrorCode::NotFound,
                        "找不到该幂等键对应的 Git 操作",
                        "未返回任何操作状态",
                        "请核对工作区、会话与幂等键后重试",
                    ));
                };
                stored
            }
        };
        if let Some(session_id) = &query.session_id
            && stored.session_id.as_deref() != Some(session_id.as_str())
        {
            return Err(ActionableError::new(
                ErrorCode::NotFound,
                "找不到该会话作用域的 Git 操作记录",
                "未返回任何操作状态",
                "请核对工作区、会话与操作类别后重试",
            ));
        }
        recover_interrupted_operation(&state_directory, &mut stored);
        Ok(RpcResultData::GitOperationStatus(stored.record))
    }
}

#[cfg(test)]
mod tests;
