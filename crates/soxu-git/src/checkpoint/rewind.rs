//! Rewind 预览与授权票据绑定（#181 切片 2）。
//!
//! 本模块只做「先看清、再授权」：预览逐路径给出 change、当前内容摘要与目标 blob，
//! 把计划摘要绑定到工作树身份、HEAD、主 index 摘要、目标 OID、路径全集与策略版本；
//! 授权校验是纯函数，动作集合不一致、摘要不匹配、过期与重放都在任何写入之前失败。
//!
//! 严格只读：不写 ref、不改主 index、不动 HEAD、不创建快照，也不调用任何会刷新
//! index 的 Git 命令。允许的命令只有 `rev-parse`、`symbolic-ref`、`config`、
//! `hash-object --stdin`（不带 `-w`，不落对象）、`ls-tree`、`ls-files --stage`、
//! `cat-file` 与 `check-ignore`；`GIT_OPTIONAL_LOCKS=0` 由 [`Git`] 统一注入。
//! 应用执行属于切片 3，本模块不提供执行入口。

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::capture;
use super::git::{self, Git};
use super::platform::{self, Directory, Entry};
use super::record;
use super::*;
use crate::GitProbe;

const REWIND_SCHEMA_VERSION: u32 = 1;
const PLAN_MAGIC: &[u8] = b"SOXU-REWIND-PLAN\0";
const APPROVAL_MAGIC: &[u8] = b"SOXU-REWIND-APPROVAL\0";
const PLAN_POLICY_VERSION: &str = "soxu-rewind-plan-v1";
const HARD_MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const HARD_MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const HARD_MAX_PATHS: usize = 10_000;
const HARD_MAX_VALIDITY: TimeDelta = TimeDelta::minutes(10);
const MAX_IDEMPOTENCY_BYTES: usize = 128;

/// 预览预算与授权期限；期限默认 10 分钟，且不得超过首版硬上限。
#[derive(Debug, Clone)]
pub struct RewindPolicy {
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_paths: usize,
    pub max_output_bytes: u64,
    pub command_timeout: Duration,
    pub total_timeout: Duration,
    pub validity: TimeDelta,
}

impl Default for RewindPolicy {
    fn default() -> Self {
        Self {
            max_file_bytes: 8 * 1024 * 1024,
            max_total_bytes: 256 * 1024 * 1024,
            max_paths: HARD_MAX_PATHS,
            max_output_bytes: 16 * 1024 * 1024,
            command_timeout: Duration::from_secs(15),
            total_timeout: Duration::from_secs(120),
            validity: HARD_MAX_VALIDITY,
        }
    }
}

/// 预览输入；状态目录必须位于工作树与 Git 元数据之外，由应用独占管理。
#[derive(Debug, Clone)]
pub struct RewindOptions {
    pub state_directory: PathBuf,
    pub policy: RewindPolicy,
}

impl RewindOptions {
    #[must_use]
    pub fn new(state_directory: PathBuf) -> Self {
        Self {
            state_directory,
            policy: RewindPolicy::default(),
        }
    }
}

/// 恢复 Safety 的工作树同样需要新计划与新的独立授权。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RewindWorktreeTarget {
    Checkpoint { checkpoint_id: String },
    Safety { safety_id: String },
}

/// 组合申请时每种动作至多出现一次。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RewindTargetAction {
    /// 恢复目标完整覆盖域的工作树文件，主 index 不动。
    RestoreWorktree { target: RewindWorktreeTarget },
    /// 恢复先前 Safety 保存的原暂存状态。
    RestoreIndex { safety_id: String },
}

/// 预览得出的完整影响范围；授权票据必须原样回传。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindActionScope {
    pub action: RewindTargetAction,
    /// 原始路径字节按升序排列，不以有损 UTF-8 替代。
    pub paths: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindChangeKind {
    /// 恢复会新建该路径（目标有、当前无）。
    Added,
    /// 恢复会改写现有内容。
    Replaced,
    /// 恢复会删除该路径（目标无、当前有）。
    Deleted,
    /// 恢复后保持不变。
    Unchanged,
}

/// 逐路径预览：`change` 是目标相对当前的方向，摘要与 OID 都是 Git 原始 blob 标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPathPreview {
    pub path: Vec<u8>,
    pub change: RewindChangeKind,
    pub current_content_digest: Option<String>,
    pub current_bytes: u64,
    pub target_blob_oid: Option<String>,
}

/// 阻断码；宿主按 [`RewindBlockerCode::error_code`] 映射稳定协议错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindBlockerCode {
    /// 无法读取当前内容，或内容超出单文件预算；不降级为跳过。
    Unreadable,
    /// 路径当前不是普通文件，或目标条目不是普通 blob。
    TypeConflict,
    /// 目标路径上的 ignored 文件不在保护域内，回退会破坏未备份内容。
    IgnoredCollision,
    /// 目标快照未发布、覆盖不完整或与记录不一致。
    IncompleteSnapshot,
    /// 目标快照属于另一个工作树实例、仓库或参考被改写。
    IdentityDrift,
    /// 路径越界、含 `..` 或大小写/规范化歧义。
    UnsafePath,
    /// 仓库处于合并/变基/Unmerged 等无法保证恢复的状态。
    UnsupportedRepository,
    /// 路径或总量超出策略预算。
    Budget,
}

impl RewindBlockerCode {
    /// 与 `soxu-protocol::ErrorCode` 的稳定映射，供切片 3/4 直接消费。
    #[must_use]
    pub fn error_code(self) -> &'static str {
        match self {
            Self::Unreadable | Self::Budget => "workspace_damaged",
            Self::TypeConflict | Self::IgnoredCollision => "conflict",
            Self::IncompleteSnapshot => "safety_incomplete",
            Self::IdentityDrift => "identity_changed",
            Self::UnsafePath | Self::UnsupportedRepository => "validation_failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindBlocker {
    pub code: RewindBlockerCode,
    pub path: Option<Vec<u8>>,
    pub summary: String,
}

/// 计划绑定的观察值；任何一项变化都使旧计划摘要失效。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPlanBindings {
    pub worktree_root: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    pub directory_identity: Vec<String>,
    pub head_ref: Option<Vec<u8>>,
    pub head_oid: Option<String>,
    pub index_digest: Option<String>,
    pub configuration_digest: String,
    pub platform: String,
    pub policy_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPlan {
    pub schema_version: u32,
    pub operation_id: String,
    pub workspace_id: String,
    pub session_id: String,
    pub actions: Vec<RewindActionScope>,
    pub worktree_changes: Vec<RewindPathPreview>,
    pub index_changes: Vec<RewindPathPreview>,
    pub blockers: Vec<RewindBlocker>,
    pub estimated_safety_bytes: u64,
    pub plan_digest: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub bindings: RewindPlanBindings,
}

impl RewindPlan {
    /// 阻断项非空时不产出可执行票据。
    #[must_use]
    pub fn executable(&self) -> bool {
        self.blockers.is_empty()
    }

    /// 本机用户确认后签发一次性票据；不执行任何写入。
    pub fn approve(&self, idempotency_key: &str) -> Result<RewindApprovalTicket, RewindError> {
        if !self.executable() {
            return Err(RewindError::Blocked(Box::new(self.clone())));
        }
        validate_idempotency_key(idempotency_key)?;
        Ok(RewindApprovalTicket {
            operation_id: self.operation_id.clone(),
            workspace_id: self.workspace_id.clone(),
            session_id: self.session_id.clone(),
            approved_actions: self.actions.clone(),
            plan_digest: self.plan_digest.clone(),
            idempotency_key: idempotency_key.to_owned(),
            expires_at: self.expires_at,
        })
    }
}

/// 客户端批准时原样回传的票据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindApprovalTicket {
    pub operation_id: String,
    pub workspace_id: String,
    pub session_id: String,
    pub approved_actions: Vec<RewindActionScope>,
    pub plan_digest: String,
    pub idempotency_key: String,
    pub expires_at: DateTime<Utc>,
}

/// 一次已消费的授权，由切片 3 持久化后回传给校验函数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindConsumption {
    pub operation_id: String,
    pub idempotency_key: String,
    pub approval_digest: String,
}

/// 校验通过后可交给执行阶段的授权凭证；同一个计划仍需重核观察值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindApproval {
    pub operation_id: String,
    pub plan_digest: String,
    pub idempotency_key: String,
    pub approval_digest: String,
    pub actions: Vec<RewindActionScope>,
    pub expires_at: DateTime<Utc>,
}

impl RewindApproval {
    /// 消费记录供切片 3 持久化，并作为后续重放判定输入。
    #[must_use]
    pub fn consumption(&self) -> RewindConsumption {
        RewindConsumption {
            operation_id: self.operation_id.clone(),
            idempotency_key: self.idempotency_key.clone(),
            approval_digest: self.approval_digest.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewindStage {
    Observed,
    Resolved,
    Planned,
}

#[derive(Debug, thiserror::Error)]
pub enum RewindError {
    #[error("平台缺少稳定句柄锚定能力，Rewind 预览已关闭")]
    UnsupportedPlatform,
    #[error("Rewind 请求无效：{0}")]
    Invalid(&'static str),
    #[error("Rewind 预算或授权期限不受支持：{0}")]
    Budget(&'static str),
    #[error("找不到 Rewind 目标：{0}")]
    UnknownTarget(String),
    #[error("Rewind 目标属于其他工作区或会话")]
    TargetMismatch,
    #[error("目标快照记录不可用于预览：{0}")]
    Record(String),
    #[error("预览存在阻断项，不能签发授权票据")]
    Blocked(Box<RewindPlan>),
    #[error("授权票据与当前操作不匹配")]
    BindingMismatch,
    #[error("批准的动作集合与预览不一致")]
    ActionMismatch,
    #[error("计划摘要不匹配")]
    DigestMismatch,
    #[error("授权票据已过期")]
    Expired,
    #[error("授权票据已使用（重放）")]
    Replayed,
    #[error("工作树或捕获输入发生漂移，请重试")]
    Drift,
    #[error("Rewind 预览超时")]
    Timeout,
    #[error("Git 退出码 {code:?}: {stderr:?}")]
    Git { code: Option<i32>, stderr: Vec<u8> },
    #[error(transparent)]
    Probe(#[from] GitError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl From<CheckpointError> for RewindError {
    fn from(error: CheckpointError) -> Self {
        match error {
            CheckpointError::UnsupportedPlatform => Self::UnsupportedPlatform,
            CheckpointError::Drift => Self::Drift,
            CheckpointError::Invalid(detail) => Self::Invalid(detail),
            CheckpointError::Budget(detail) => Self::Budget(detail),
            CheckpointError::Timeout => Self::Timeout,
            CheckpointError::Busy => Self::Invalid("工作树已有 Soxu 写操作"),
            CheckpointError::CasConflict => Self::Record("私有 ref 与记录冲突".into()),
            CheckpointError::Git { code, stderr } => Self::Git { code, stderr },
            CheckpointError::Io(error) => Self::Io(error),
            CheckpointError::Probe(error) => Self::Probe(error),
        }
    }
}

impl From<SafetyError> for RewindError {
    fn from(error: SafetyError) -> Self {
        match error {
            SafetyError::UnsupportedPlatform => Self::UnsupportedPlatform,
            SafetyError::Drift => Self::Drift,
            SafetyError::Invalid(detail) => Self::Invalid(detail),
            SafetyError::Budget(detail) => Self::Budget(detail),
            SafetyError::Blocked(incomplete) => Self::Record(incomplete.detail),
            SafetyError::CasConflict => Self::Record("私有 Safety ref 与记录冲突".into()),
            SafetyError::Busy => Self::Invalid("工作树已有 Soxu 写操作"),
            SafetyError::Record => Self::Record("Safety 记录格式或版本无效".into()),
            SafetyError::Timeout => Self::Timeout,
            SafetyError::Git { code, stderr } => Self::Git { code, stderr },
            SafetyError::Probe(error) => Self::Probe(error),
            SafetyError::Io(error) => Self::Io(error),
        }
    }
}

impl GitProbe {
    /// 只读预览：返回逐路径计划与摘要，不产生任何写入。
    pub async fn preview_rewind(
        &self,
        directory: impl AsRef<Path>,
        request: &RewindPreviewRequest,
        options: &RewindOptions,
    ) -> Result<RewindPlan, RewindError> {
        self.preview_rewind_observed(directory, request, options, |_| {})
            .await
    }

    /// 观测钩子仅用于宿主同步与测试；不得在这里写入应用目录或仓库。
    pub async fn preview_rewind_observed(
        &self,
        directory: impl AsRef<Path>,
        request: &RewindPreviewRequest,
        options: &RewindOptions,
        mut observe: impl FnMut(RewindStage),
    ) -> Result<RewindPlan, RewindError> {
        preview(self, directory.as_ref(), request, options, &mut observe).await
    }
}

/// 预览请求；服务端会据此重新解析目标记录，客户端不能只回传 OID。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPreviewRequest {
    pub workspace_id: String,
    pub session_id: String,
    pub actions: Vec<RewindTargetAction>,
}

/// 纯校验：动作集合、摘要、期限与重放都必须在写入前失败。
///
/// `plan` 是用户批准过的计划（携带 operation_id 与期限），`revalidated` 是同一组动作
/// 的**新**只读预览。摘要只绑定可复算的观察值，因此计划摘要一致就证明 canonical root、
/// worktree git-dir、common-dir、HEAD、主 index、目标 OID、动作与路径全集均未变。
///
/// 检查顺序固定为：阻断项 → 计划摘要（旧计划/重核计划/票据）→ 绑定与期限 →
/// 幂等键 → 动作集合 → 重放。`consumed` 由切片 3 持久化后回传。
pub fn verify_rewind_approval(
    plan: &RewindPlan,
    revalidated: &RewindPlan,
    ticket: &RewindApprovalTicket,
    consumed: &[RewindConsumption],
    now: DateTime<Utc>,
) -> Result<RewindApproval, RewindError> {
    if !plan.executable() {
        return Err(RewindError::Blocked(Box::new(plan.clone())));
    }
    if !revalidated.executable() {
        return Err(RewindError::Blocked(Box::new(revalidated.clone())));
    }
    if revalidated.plan_digest != plan.plan_digest || digest_plan(revalidated) != plan.plan_digest {
        return Err(RewindError::DigestMismatch);
    }
    if ticket.plan_digest != plan.plan_digest || digest_plan(plan) != plan.plan_digest {
        return Err(RewindError::DigestMismatch);
    }
    if ticket.workspace_id != plan.workspace_id
        || ticket.session_id != plan.session_id
        || ticket.operation_id != plan.operation_id
        || ticket.expires_at != plan.expires_at
    {
        return Err(RewindError::BindingMismatch);
    }
    if now >= plan.expires_at {
        return Err(RewindError::Expired);
    }
    validate_idempotency_key(&ticket.idempotency_key)?;
    let mut approved = ticket.approved_actions.clone();
    let mut preview = plan.actions.clone();
    canonicalize_actions(&mut approved);
    canonicalize_actions(&mut preview);
    if approved != preview {
        return Err(RewindError::ActionMismatch);
    }
    let approval_digest = digest_approval(plan, ticket);
    if consumed.iter().any(|entry| {
        entry.operation_id == ticket.operation_id
            && (entry.idempotency_key == ticket.idempotency_key
                || entry.approval_digest == approval_digest)
    }) {
        return Err(RewindError::Replayed);
    }
    Ok(RewindApproval {
        operation_id: plan.operation_id.clone(),
        plan_digest: plan.plan_digest.clone(),
        idempotency_key: ticket.idempotency_key.clone(),
        approval_digest,
        actions: approved,
        expires_at: plan.expires_at,
    })
}

struct SnapshotTarget {
    tree: String,
    /// Safety 的原 index 树；Checkpoint 没有独立暂存状态。
    index_tree: Option<String>,
    domain: Vec<Vec<u8>>,
    /// 记录覆盖清单里的 blob OID；`None` 表示该路径在快照中是删除。
    recorded: BTreeMap<Vec<u8>, Option<String>>,
}

struct WorktreePreview {
    changes: Vec<RewindPathPreview>,
    estimated_bytes: u64,
}

#[derive(Debug, Clone)]
struct IndexEntry {
    mode: String,
    oid: String,
}

#[derive(Debug, Clone)]
struct TreeEntry {
    mode: String,
    oid: String,
    blob: bool,
}

async fn preview(
    probe: &GitProbe,
    directory: &Path,
    request: &RewindPreviewRequest,
    options: &RewindOptions,
    observe: &mut impl FnMut(RewindStage),
) -> Result<RewindPlan, RewindError> {
    platform::platform_observation()?;
    validate_policy(&options.policy)?;
    validate_request(request)?;
    if !directory.is_absolute() {
        return Err(RewindError::Invalid("预览入口必须是绝对路径"));
    }
    let state = record::state_directory(&options.state_directory)?;
    let root = Directory::open(directory)?;
    let operation_id = git::id();
    // 预览不创建任何 index 文件；只读命令在 GIT_OPTIONAL_LOCKS=0 下不会落盘。
    let placeholder = state.path().join(format!("preview-{operation_id}.index"));
    let git = Git {
        probe,
        root: root.path(),
        index: &placeholder,
        hooks: state.path(),
        deadline: Instant::now() + options.policy.total_timeout,
        max_output: options.policy.max_output_bytes,
        timeout: options.policy.command_timeout,
    };
    let observation = capture::observation(&git, &root).await?;
    if fs_canonical(root.path())? != observation.worktree_root {
        return Err(RewindError::Invalid("预览入口必须是工作树根"));
    }
    observe(RewindStage::Observed);

    let admin = Directory::open(&observation.git_dir)?;
    let mut blockers = Vec::new();
    if let Err(error) = capture::validate_repository(&git, &admin).await {
        match error {
            CheckpointError::Invalid(detail) => blockers.push(RewindBlocker {
                code: RewindBlockerCode::UnsupportedRepository,
                path: None,
                summary: detail.to_owned(),
            }),
            other => return Err(other.into()),
        }
    }
    let (index_entries, main_index_bytes) = current_index(&git, &admin).await?;

    let mut actions = Vec::new();
    let mut worktree_changes = Vec::new();
    let mut index_changes = Vec::new();
    let mut estimated_safety_bytes = 0_u64;
    for action in canonical_actions(&request.actions) {
        match action {
            RewindTargetAction::RestoreWorktree { ref target } => {
                let snapshot = match target {
                    RewindWorktreeTarget::Checkpoint { checkpoint_id } => {
                        resolve_checkpoint(
                            probe,
                            &root,
                            &state,
                            checkpoint_id,
                            request,
                            &mut blockers,
                        )
                        .await?
                    }
                    RewindWorktreeTarget::Safety { safety_id } => {
                        resolve_safety(probe, &root, &state, safety_id, request, &mut blockers)
                            .await?
                    }
                };
                let Some(snapshot) = snapshot else {
                    continue;
                };
                let preview = preview_worktree(
                    &git,
                    &root,
                    &snapshot,
                    &index_entries,
                    &options.policy,
                    &mut blockers,
                )
                .await?;
                actions.push(RewindActionScope {
                    action: action.clone(),
                    paths: snapshot.domain.clone(),
                });
                worktree_changes.extend(preview.changes);
                estimated_safety_bytes =
                    estimated_safety_bytes.saturating_add(preview.estimated_bytes);
            }
            RewindTargetAction::RestoreIndex { ref safety_id } => {
                let snapshot =
                    resolve_safety(probe, &root, &state, safety_id, request, &mut blockers).await?;
                let Some(snapshot) = snapshot else {
                    continue;
                };
                let Some(index_tree) = snapshot.index_tree.clone() else {
                    blockers.push(RewindBlocker {
                        code: RewindBlockerCode::IncompleteSnapshot,
                        path: None,
                        summary: "Safety 记录缺少原 index 树".into(),
                    });
                    continue;
                };
                let preview = preview_index(
                    &git,
                    &index_tree,
                    &index_entries,
                    main_index_bytes,
                    &options.policy,
                    &mut blockers,
                )
                .await?;
                actions.push(RewindActionScope {
                    action: action.clone(),
                    paths: preview.paths,
                });
                index_changes.extend(preview.changes);
                estimated_safety_bytes =
                    estimated_safety_bytes.saturating_add(preview.estimated_bytes);
            }
        }
    }
    observe(RewindStage::Resolved);

    worktree_changes.sort_by(|a, b| a.path.cmp(&b.path));
    index_changes.sort_by(|a, b| a.path.cmp(&b.path));
    blockers.sort_by(|a, b| {
        (a.code, a.path.as_deref(), a.summary.as_str()).cmp(&(
            b.code,
            b.path.as_deref(),
            b.summary.as_str(),
        ))
    });
    blockers.dedup();
    if worktree_changes.len() + index_changes.len() > options.policy.max_paths {
        blockers.push(RewindBlocker {
            code: RewindBlockerCode::Budget,
            path: None,
            summary: "预览路径数量超过策略上限".into(),
        });
    }

    let (head_ref, head_oid) = split_head(&observation.head);
    let mut plan = RewindPlan {
        schema_version: REWIND_SCHEMA_VERSION,
        operation_id,
        workspace_id: request.workspace_id.clone(),
        session_id: request.session_id.clone(),
        actions,
        worktree_changes,
        index_changes,
        blockers,
        estimated_safety_bytes,
        plan_digest: String::new(),
        expires_at: Utc::now() + options.policy.validity,
        created_at: Utc::now(),
        bindings: RewindPlanBindings {
            worktree_root: observation.worktree_root.clone(),
            git_dir: observation.git_dir.clone(),
            common_dir: observation.common_dir.clone(),
            directory_identity: observation.directory_identity.clone(),
            head_ref,
            head_oid,
            index_digest: observation.index_digest.clone(),
            configuration_digest: observation.configuration_digest.clone(),
            platform: observation.platform.clone(),
            policy_version: format!(
                "{PLAN_POLICY_VERSION};file={};total={};paths={};validity={}",
                options.policy.max_file_bytes,
                options.policy.max_total_bytes,
                options.policy.max_paths,
                options.policy.validity.num_seconds()
            ),
        },
    };
    plan.plan_digest = digest_plan(&plan);
    observe(RewindStage::Planned);
    Ok(plan)
}

fn fs_canonical(path: &Path) -> io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

fn validate_policy(policy: &RewindPolicy) -> Result<(), RewindError> {
    if policy.max_file_bytes == 0
        || policy.max_file_bytes > HARD_MAX_FILE_BYTES
        || policy.max_total_bytes == 0
        || policy.max_total_bytes > HARD_MAX_TOTAL_BYTES
        || policy.max_paths == 0
        || policy.max_paths > HARD_MAX_PATHS
        || policy.max_output_bytes == 0
        || policy.max_output_bytes > 32 * 1024 * 1024
        || policy.command_timeout.is_zero()
        || policy.command_timeout > Duration::from_secs(60)
        || policy.total_timeout.is_zero()
        || policy.total_timeout > Duration::from_secs(600)
        || policy.validity <= TimeDelta::zero()
        || policy.validity > HARD_MAX_VALIDITY
    {
        return Err(RewindError::Budget("预算或授权期限超过首版硬上限"));
    }
    Ok(())
}

fn validate_request(request: &RewindPreviewRequest) -> Result<(), RewindError> {
    if request.workspace_id.is_empty() || request.session_id.is_empty() {
        return Err(RewindError::Invalid("缺少工作区或会话身份"));
    }
    if request.actions.is_empty() {
        return Err(RewindError::Invalid("至少需要一个 Rewind 动作"));
    }
    if request.actions.len() > 2 {
        return Err(RewindError::Invalid("每种 Rewind 动作至多出现一次"));
    }
    let mut worktree = 0_usize;
    let mut index = 0_usize;
    for action in &request.actions {
        match action {
            RewindTargetAction::RestoreWorktree { target } => {
                worktree += 1;
                match target {
                    RewindWorktreeTarget::Checkpoint { checkpoint_id } => {
                        validate_id(checkpoint_id)?
                    }
                    RewindWorktreeTarget::Safety { safety_id } => validate_id(safety_id)?,
                }
            }
            RewindTargetAction::RestoreIndex { safety_id } => {
                index += 1;
                validate_id(safety_id)?;
            }
        }
    }
    if worktree > 1 || index > 1 {
        return Err(RewindError::Invalid("每种 Rewind 动作至多出现一次"));
    }
    Ok(())
}

fn validate_id(id: &str) -> Result<(), RewindError> {
    if id.is_empty() || id.len() > 128 || id.contains(['/', '\\', '\0']) || id == "." || id == ".."
    {
        return Err(RewindError::Invalid("目标 ID 不是受控单段标识"));
    }
    Ok(())
}

fn validate_idempotency_key(key: &str) -> Result<(), RewindError> {
    if key.is_empty()
        || key.len() > MAX_IDEMPOTENCY_BYTES
        || key.trim() != key
        || key.chars().any(char::is_control)
    {
        return Err(RewindError::Invalid("幂等键无效"));
    }
    Ok(())
}

fn split_head(head: &[u8]) -> (Option<Vec<u8>>, Option<String>) {
    let Some(at) = head.iter().position(|byte| *byte == 0) else {
        return (None, None);
    };
    let reference = head[..at]
        .strip_suffix(b"\n")
        .unwrap_or(&head[..at])
        .to_vec();
    let oid = &head[at + 1..];
    (
        (!reference.is_empty()).then_some(reference),
        (!oid.is_empty()).then(|| String::from_utf8_lossy(oid).into_owned()),
    )
}

async fn current_index(
    git: &Git<'_>,
    admin: &Directory,
) -> Result<(BTreeMap<Vec<u8>, IndexEntry>, u64), RewindError> {
    let mut entries = BTreeMap::new();
    let mut bytes = 0_u64;
    match admin.entry(Path::new("index"))? {
        Entry::Absent => {}
        Entry::Special => return Err(RewindError::Invalid("主 index 不是普通文件")),
        Entry::Regular(file) => {
            bytes = file.metadata()?.len();
            let main_index = admin.path().join("index");
            let index_git = Git {
                index: &main_index,
                ..*git
            };
            let listed = index_git.text(&["ls-files", "--stage", "-z"]).await?;
            entries = parse_index_listing(&listed)?;
        }
    }
    Ok((entries, bytes))
}

fn parse_index_listing(listed: &[u8]) -> Result<BTreeMap<Vec<u8>, IndexEntry>, RewindError> {
    let mut entries = BTreeMap::new();
    for record in listed.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
        let at = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or(RewindError::Invalid("index 条目缺少路径分隔"))?;
        let meta = record[..at].split(|byte| *byte == b' ').collect::<Vec<_>>();
        if meta.len() != 3 {
            return Err(RewindError::Invalid("index 条目字段数不正确"));
        }
        if meta[2] != b"0" {
            return Err(RewindError::Invalid("index 存在非 stage-0 条目"));
        }
        let path = record[at + 1..].to_vec();
        capture::safe_path(&path).map_err(|_| RewindError::Invalid("index 路径越界或歧义"))?;
        entries.insert(
            path,
            IndexEntry {
                mode: String::from_utf8(meta[0].to_vec())
                    .map_err(|_| RewindError::Invalid("index 模式编码"))?,
                oid: String::from_utf8(meta[1].to_vec())
                    .map_err(|_| RewindError::Invalid("index OID 编码"))?,
            },
        );
    }
    Ok(entries)
}

async fn tree_entries(
    git: &Git<'_>,
    tree: &str,
) -> Result<BTreeMap<Vec<u8>, TreeEntry>, RewindError> {
    let listed = git
        .text(&["ls-tree", "-r", "-z", "--full-tree", tree])
        .await?;
    let mut entries = BTreeMap::new();
    for record in listed.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
        let at = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or(RewindError::Invalid("tree 条目缺少路径分隔"))?;
        let fields = record[..at].split(|byte| *byte == b' ').collect::<Vec<_>>();
        if fields.len() != 3 {
            return Err(RewindError::Invalid("tree 条目字段数不正确"));
        }
        let path = record[at + 1..].to_vec();
        capture::safe_path(&path).map_err(|_| RewindError::Invalid("tree 路径越界或歧义"))?;
        entries.insert(
            path,
            TreeEntry {
                mode: String::from_utf8(fields[0].to_vec())
                    .map_err(|_| RewindError::Invalid("tree 模式编码"))?,
                oid: String::from_utf8(fields[2].to_vec())
                    .map_err(|_| RewindError::Invalid("tree OID 编码"))?,
                blob: fields[1] == b"blob",
            },
        );
    }
    Ok(entries)
}

fn regular_mode(mode: &str) -> bool {
    mode == "100644" || mode == "100755"
}

fn target_directory(state: &Directory, id: &str) -> Result<Directory, RewindError> {
    // Linux 的 `anchored()` 是 `/proc/self/fd/<fd>`，按路径重走会因 no-follow 得到 ENOTDIR；
    // 这里用 fd 相对的 `child()`，既避免重走也保留 no-follow 语义。
    match state.child(std::ffi::OsStr::new(id)) {
        Ok(directory) => Ok(directory),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(RewindError::UnknownTarget(id.to_owned()))
        }
        Err(error) => Err(RewindError::Io(error)),
    }
}

fn has_intent(directory: &Directory, id: &str) -> Result<bool, RewindError> {
    match record::read_payload(directory, "intent") {
        Ok(Some(_)) => Ok(true),
        Ok(None) => Err(RewindError::UnknownTarget(id.to_owned())),
        Err(error) => Err(error.into()),
    }
}

async fn resolve_checkpoint(
    probe: &GitProbe,
    root: &Directory,
    state: &Directory,
    checkpoint_id: &str,
    request: &RewindPreviewRequest,
    blockers: &mut Vec<RewindBlocker>,
) -> Result<Option<SnapshotTarget>, RewindError> {
    let directory = target_directory(state, checkpoint_id)?;
    has_intent(&directory, checkpoint_id)?;
    // `Directory::anchored()` 在 Linux 返回 `/proc/self/fd/<fd>`；`inspect_*` 会按路径重新
    // 打开并逐级 no-follow，把该路径再传回去会得到 `ENOTDIR`。重开只接受真实绝对路径。
    let directory_path = state.path().join(checkpoint_id);
    let record = match probe.inspect_checkpoint(root.path(), &directory_path).await {
        Ok(record) => record,
        Err(CheckpointError::Invalid(detail)) => {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::IdentityDrift,
                path: None,
                summary: format!("Checkpoint 记录与当前工作树不一致：{detail}"),
            });
            return Ok(None);
        }
        Err(CheckpointError::CasConflict) => {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::IdentityDrift,
                path: None,
                summary: "Checkpoint 私有 ref 与记录冲突，目标 OID 不可信".into(),
            });
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    if record.workspace_id != request.workspace_id || record.session_id != request.session_id {
        return Err(RewindError::TargetMismatch);
    }
    let published = record.lifecycle == CheckpointLifecycle::Published;
    if !published {
        blockers.push(RewindBlocker {
            code: RewindBlockerCode::IncompleteSnapshot,
            path: None,
            summary: "Checkpoint 尚未发布，不能作为恢复目标".into(),
        });
    }
    let complete = record.coverage.complete;
    if !complete {
        blockers.push(RewindBlocker {
            code: RewindBlockerCode::IncompleteSnapshot,
            path: None,
            summary: "Checkpoint 覆盖清单不完整，回退会丢失未覆盖路径".into(),
        });
    }
    Ok(Some(snapshot_target(
        record.worktree_tree_oid.clone(),
        None,
        &record.coverage,
    )))
}

async fn resolve_safety(
    probe: &GitProbe,
    root: &Directory,
    state: &Directory,
    safety_id: &str,
    request: &RewindPreviewRequest,
    blockers: &mut Vec<RewindBlocker>,
) -> Result<Option<SnapshotTarget>, RewindError> {
    let directory = target_directory(state, safety_id)?;
    has_intent(&directory, safety_id)?;
    let directory_path = state.path().join(safety_id);
    let record = match probe
        .inspect_safety_snapshot(root.path(), &directory_path)
        .await
    {
        Ok(record) => record,
        Err(SafetyError::Invalid(detail)) => {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::IdentityDrift,
                path: None,
                summary: format!("Safety 记录与当前工作树不一致：{detail}"),
            });
            return Ok(None);
        }
        Err(SafetyError::Record | SafetyError::CasConflict) => {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::IdentityDrift,
                path: None,
                summary: "Safety 记录、树或私有 ref 不一致，目标 OID 不可信".into(),
            });
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    if record.workspace_id != request.workspace_id || record.session_id != request.session_id {
        return Err(RewindError::TargetMismatch);
    }
    let published = record.durable();
    if !published {
        blockers.push(RewindBlocker {
            code: RewindBlockerCode::IncompleteSnapshot,
            path: None,
            summary: "Safety 快照未达到 durable 状态，不能作为恢复目标".into(),
        });
    }
    let complete = record.coverage.complete;
    if !complete {
        blockers.push(RewindBlocker {
            code: RewindBlockerCode::IncompleteSnapshot,
            path: None,
            summary: "Safety 覆盖清单不完整，回退会丢失未覆盖路径".into(),
        });
    }
    Ok(Some(snapshot_target(
        record.worktree_tree_oid.clone(),
        Some(record.index_tree_oid.clone()),
        &record.coverage,
    )))
}

fn snapshot_target(
    tree: String,
    index_tree: Option<String>,
    coverage: &CoverageManifest,
) -> SnapshotTarget {
    let recorded = coverage
        .included
        .iter()
        .map(|item| (item.path.clone(), item.blob_oid.clone()))
        .collect::<BTreeMap<_, _>>();
    SnapshotTarget {
        tree,
        index_tree,
        domain: recorded.keys().cloned().collect(),
        recorded,
    }
}

async fn preview_worktree(
    git: &Git<'_>,
    root: &Directory,
    snapshot: &SnapshotTarget,
    index_entries: &BTreeMap<Vec<u8>, IndexEntry>,
    policy: &RewindPolicy,
    blockers: &mut Vec<RewindBlocker>,
) -> Result<WorktreePreview, RewindError> {
    let tree = tree_entries(git, &snapshot.tree).await?;
    let mut changes = Vec::with_capacity(snapshot.domain.len());
    let mut total = 0_u64;
    let mut estimated = 0_u64;
    for path in &snapshot.domain {
        let relative = match capture::safe_path(path) {
            Ok(relative) => relative,
            Err(_) => {
                blockers.push(RewindBlocker {
                    code: RewindBlockerCode::UnsafePath,
                    path: Some(path.clone()),
                    summary: "覆盖清单中的路径越界或含歧义组件".into(),
                });
                continue;
            }
        };
        let target = tree.get(path);
        if let Some(entry) = target
            && (!entry.blob || !regular_mode(&entry.mode))
        {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::TypeConflict,
                path: Some(path.clone()),
                summary: "目标条目不是普通文件，首版不能忠实恢复".into(),
            });
            continue;
        }
        let target_oid = target.map(|entry| entry.oid.clone());
        if let Some(recorded) = snapshot.recorded.get(path)
            && recorded != &target_oid
        {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::IncompleteSnapshot,
                path: Some(path.clone()),
                summary: "覆盖清单的 OID 与目标树不一致".into(),
            });
            continue;
        }
        let mut current_digest = None;
        let mut current_bytes = 0_u64;
        match root.entry(&relative) {
            Ok(Entry::Absent) => {}
            Ok(Entry::Special) => {
                blockers.push(RewindBlocker {
                    code: RewindBlockerCode::TypeConflict,
                    path: Some(path.clone()),
                    summary: "目标路径当前不是普通文件".into(),
                });
                continue;
            }
            Ok(Entry::Regular(mut file)) => {
                match platform::read_bounded(&mut file, policy.max_file_bytes) {
                    Ok(Some((bytes, _))) => {
                        total = total.saturating_add(bytes.len() as u64);
                        if total > policy.max_total_bytes {
                            blockers.push(RewindBlocker {
                                code: RewindBlockerCode::Budget,
                                path: Some(path.clone()),
                                summary: "读取总量超过预览预算".into(),
                            });
                            continue;
                        }
                        current_digest = Some(git.digest(&bytes).await?);
                        current_bytes = bytes.len() as u64;
                    }
                    Ok(None) => {
                        blockers.push(RewindBlocker {
                            code: RewindBlockerCode::Unreadable,
                            path: Some(path.clone()),
                            summary: "单文件超过预览预算，不降级为跳过".into(),
                        });
                        continue;
                    }
                    Err(CheckpointError::Drift) => return Err(RewindError::Drift),
                    Err(CheckpointError::Io(error)) => {
                        blockers.push(RewindBlocker {
                            code: RewindBlockerCode::Unreadable,
                            path: Some(path.clone()),
                            summary: format!("路径不可读：{}", error.kind()),
                        });
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                blockers.push(RewindBlocker {
                    code: RewindBlockerCode::Unreadable,
                    path: Some(path.clone()),
                    summary: format!("路径不可读：{}", error.kind()),
                });
                continue;
            }
        }
        let change = change_of(current_digest.as_deref(), target_oid.as_deref());
        if change != RewindChangeKind::Unchanged {
            if current_digest.is_some()
                && target_oid.is_some()
                && !index_entries.contains_key(path)
                && capture::ignored(git, path, false).await?
            {
                blockers.push(RewindBlocker {
                    code: RewindBlockerCode::IgnoredCollision,
                    path: Some(path.clone()),
                    summary: "目标路径上的 ignored 文件不在保护域内，回退会覆盖未备份内容".into(),
                });
            }
            estimated = estimated.saturating_add(current_bytes);
        }
        changes.push(RewindPathPreview {
            path: path.clone(),
            change,
            current_content_digest: current_digest,
            current_bytes,
            target_blob_oid: target_oid,
        });
    }
    Ok(WorktreePreview {
        changes,
        estimated_bytes: estimated,
    })
}

struct IndexRestorePreview {
    paths: Vec<Vec<u8>>,
    changes: Vec<RewindPathPreview>,
    estimated_bytes: u64,
}

async fn preview_index(
    git: &Git<'_>,
    index_tree: &str,
    index_entries: &BTreeMap<Vec<u8>, IndexEntry>,
    main_index_bytes: u64,
    policy: &RewindPolicy,
    blockers: &mut Vec<RewindBlocker>,
) -> Result<IndexRestorePreview, RewindError> {
    let tree = tree_entries(git, index_tree).await?;
    let mut paths = index_entries
        .keys()
        .chain(tree.keys())
        .cloned()
        .collect::<Vec<_>>();
    paths.sort();
    paths.dedup();
    if paths.len() > policy.max_paths {
        blockers.push(RewindBlocker {
            code: RewindBlockerCode::Budget,
            path: None,
            summary: "index 恢复路径数量超过策略上限".into(),
        });
    }
    let mut changes = Vec::with_capacity(paths.len());
    let mut changed = false;
    for path in &paths {
        if capture::safe_path(path).is_err() {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::UnsafePath,
                path: Some(path.clone()),
                summary: "index 路径越界或含歧义组件".into(),
            });
            continue;
        }
        let mut current = index_entries.get(path).map(|entry| entry.oid.clone());
        if let Some(entry) = index_entries.get(path)
            && !regular_mode(&entry.mode)
        {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::TypeConflict,
                path: Some(path.clone()),
                summary: "当前 index 条目不是普通文件".into(),
            });
            current = None;
            continue;
        }
        let target = tree.get(path);
        if let Some(entry) = target
            && (!entry.blob || !regular_mode(&entry.mode))
        {
            blockers.push(RewindBlocker {
                code: RewindBlockerCode::TypeConflict,
                path: Some(path.clone()),
                summary: "目标 index 树的条目不是普通文件".into(),
            });
            continue;
        }
        let target_oid = target.map(|entry| entry.oid.clone());
        let change = change_of(current.as_deref(), target_oid.as_deref());
        if change != RewindChangeKind::Unchanged {
            changed = true;
        }
        changes.push(RewindPathPreview {
            path: path.clone(),
            change,
            current_content_digest: current,
            current_bytes: 0,
            target_blob_oid: target_oid,
        });
    }
    Ok(IndexRestorePreview {
        paths,
        changes,
        // 原 index 字节只需整体备份一次，不随路径数重复计算。
        estimated_bytes: if changed { main_index_bytes } else { 0 },
    })
}

fn change_of(current: Option<&str>, target: Option<&str>) -> RewindChangeKind {
    match (current, target) {
        (None, None) => RewindChangeKind::Unchanged,
        (None, Some(_)) => RewindChangeKind::Added,
        (Some(_), None) => RewindChangeKind::Deleted,
        (Some(current), Some(target)) if current == target => RewindChangeKind::Unchanged,
        (Some(_), Some(_)) => RewindChangeKind::Replaced,
    }
}

fn action_rank(action: &RewindTargetAction) -> (u8, &str) {
    match action {
        RewindTargetAction::RestoreWorktree { target } => match target {
            RewindWorktreeTarget::Checkpoint { checkpoint_id } => (0, checkpoint_id.as_str()),
            RewindWorktreeTarget::Safety { safety_id } => (1, safety_id.as_str()),
        },
        RewindTargetAction::RestoreIndex { safety_id } => (2, safety_id.as_str()),
    }
}

fn canonical_actions(actions: &[RewindTargetAction]) -> Vec<RewindTargetAction> {
    let mut actions = actions.to_vec();
    actions.sort_by(|a, b| action_rank(a).cmp(&action_rank(b)));
    actions
}

fn canonicalize_actions(actions: &mut [RewindActionScope]) {
    actions.sort_by(|a, b| {
        action_rank(&a.action)
            .cmp(&action_rank(&b.action))
            .then_with(|| a.paths.cmp(&b.paths))
    });
    for scope in actions.iter_mut() {
        scope.paths.sort();
    }
}

fn push_field(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn push_optional(out: &mut Vec<u8>, value: Option<&[u8]>) {
    match value {
        None => out.push(0),
        Some(bytes) => {
            out.push(1);
            push_field(out, bytes);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        text.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
    }
    text
}

/// 计划摘要绑定 canonical root、worktree git-dir、common-dir、HEAD、主 index 摘要、
/// 目标 OID、动作与路径全集、阻断项与策略版本。
///
/// 摘要不包含 operation_id、created_at 与 expires_at：这三项由校验阶段
/// (`verify_rewind_approval`) 单独绑定，从而让摘要可由当前观察值独立复算——
/// 任何一项观察值变化（改 HEAD、改 index、换目标 OID、改路径集合）都会使旧摘要失效。
#[must_use]
pub fn rewind_plan_digest(plan: &RewindPlan) -> String {
    digest_plan(plan)
}

fn digest_plan(plan: &RewindPlan) -> String {
    let mut bytes = Vec::with_capacity(8192);
    bytes.extend_from_slice(PLAN_MAGIC);
    push_field(&mut bytes, PLAN_POLICY_VERSION.as_bytes());
    push_field(&mut bytes, &plan.schema_version.to_be_bytes());
    push_field(&mut bytes, plan.workspace_id.as_bytes());
    push_field(&mut bytes, plan.session_id.as_bytes());
    let bindings = &plan.bindings;
    push_field(
        &mut bytes,
        bindings.worktree_root.as_os_str().as_encoded_bytes(),
    );
    push_field(&mut bytes, bindings.git_dir.as_os_str().as_encoded_bytes());
    push_field(
        &mut bytes,
        bindings.common_dir.as_os_str().as_encoded_bytes(),
    );
    push_field(
        &mut bytes,
        bindings.directory_identity.join("\u{0}").as_bytes(),
    );
    push_optional(&mut bytes, bindings.head_ref.as_deref());
    push_optional(&mut bytes, bindings.head_oid.as_deref().map(str::as_bytes));
    push_optional(
        &mut bytes,
        bindings.index_digest.as_deref().map(str::as_bytes),
    );
    push_field(&mut bytes, bindings.configuration_digest.as_bytes());
    push_field(&mut bytes, bindings.platform.as_bytes());
    push_field(&mut bytes, bindings.policy_version.as_bytes());
    push_field(&mut bytes, &plan.estimated_safety_bytes.to_be_bytes());
    let mut actions = plan.actions.clone();
    canonicalize_actions(&mut actions);
    for scope in &actions {
        let (rank, id) = action_rank(&scope.action);
        bytes.push(rank);
        push_field(&mut bytes, id.as_bytes());
        push_field(&mut bytes, &(scope.paths.len() as u64).to_be_bytes());
        for path in &scope.paths {
            push_field(&mut bytes, path);
        }
    }
    for preview in &plan.worktree_changes {
        bytes.push(b'w');
        push_preview(&mut bytes, preview);
    }
    for preview in &plan.index_changes {
        bytes.push(b'i');
        push_preview(&mut bytes, preview);
    }
    for blocker in &plan.blockers {
        bytes.push(blocker_code_rank(blocker.code));
        push_optional(&mut bytes, blocker.path.as_deref());
    }
    hex(&Sha256::digest(&bytes))
}

fn push_preview(bytes: &mut Vec<u8>, preview: &RewindPathPreview) {
    push_field(bytes, &preview.path);
    bytes.push(change_rank(preview.change));
    push_optional(
        bytes,
        preview.current_content_digest.as_deref().map(str::as_bytes),
    );
    push_field(bytes, &preview.current_bytes.to_be_bytes());
    push_optional(bytes, preview.target_blob_oid.as_deref().map(str::as_bytes));
}

fn change_rank(change: RewindChangeKind) -> u8 {
    match change {
        RewindChangeKind::Added => 0,
        RewindChangeKind::Replaced => 1,
        RewindChangeKind::Deleted => 2,
        RewindChangeKind::Unchanged => 3,
    }
}

fn blocker_code_rank(code: RewindBlockerCode) -> u8 {
    match code {
        RewindBlockerCode::Unreadable => 0,
        RewindBlockerCode::TypeConflict => 1,
        RewindBlockerCode::IgnoredCollision => 2,
        RewindBlockerCode::IncompleteSnapshot => 3,
        RewindBlockerCode::IdentityDrift => 4,
        RewindBlockerCode::UnsafePath => 5,
        RewindBlockerCode::UnsupportedRepository => 6,
        RewindBlockerCode::Budget => 7,
    }
}

fn digest_approval(plan: &RewindPlan, ticket: &RewindApprovalTicket) -> String {
    let mut bytes = Vec::with_capacity(2048);
    bytes.extend_from_slice(APPROVAL_MAGIC);
    push_field(&mut bytes, plan.plan_digest.as_bytes());
    push_field(&mut bytes, plan.operation_id.as_bytes());
    push_field(&mut bytes, ticket.idempotency_key.as_bytes());
    push_field(
        &mut bytes,
        ticket
            .expires_at
            .to_rfc3339_opts(SecondsFormat::Secs, true)
            .as_bytes(),
    );
    let mut actions = ticket.approved_actions.clone();
    canonicalize_actions(&mut actions);
    for scope in &actions {
        let (rank, id) = action_rank(&scope.action);
        bytes.push(rank);
        push_field(&mut bytes, id.as_bytes());
        push_field(&mut bytes, &(scope.paths.len() as u64).to_be_bytes());
        for path in &scope.paths {
            push_field(&mut bytes, path);
        }
    }
    hex(&Sha256::digest(&bytes))
}
