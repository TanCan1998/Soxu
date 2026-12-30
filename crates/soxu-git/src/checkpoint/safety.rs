//! Rewind Safety Snapshot：破坏工作树之前零遗漏保存工作树树、原 index 树与持久记录。
//!
//! 本模块只做「先保存」：私有 `refs/soxu/safety/<workspace>/<operation>/{worktree,index}`、
//! 两个内部 commit、以及应用独占目录中的持久记录。它不移动 HEAD、不替换主 index、
//! 不执行 `reset --hard` 或 `clean -fd`，失败也不降级重试；应用与恢复阶段属于后续切片。

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use super::capture;
use super::git::{self, Git, strings};
use super::platform::{self, Directory, Entry};
use super::record::{self, Operation};
use super::*;
use crate::GitProbe;

const SAFETY_SCHEMA_VERSION: u32 = 1;
const SAFETY_MAGIC: &[u8] = b"SOXU-SAFETY\0";
const HARD_MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const HARD_MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const HARD_MAX_PATHS: usize = 10_000;
const MAIN_INDEX_LIMIT: u64 = 64 * 1024 * 1024;
const MAIN_INDEX_BACKUP: &str = "main-index";
/// `write-tree` 会重写自己的 index，所以字节备份与供 Git 改写的本次副本必须分开。
const MAIN_INDEX_STAGE: &str = "main-index-stage";

/// 每次 Safety 捕获的输入；受控身份由应用生成，调用者不能提供 ref 段。
#[derive(Debug, Clone)]
pub struct SafetyOptions {
    /// 必须位于工作树与 Git 元数据之外，由应用独占管理。
    pub state_directory: PathBuf,
    pub scope: CheckpointScope,
    pub policy: SafetyPolicy,
    pub retention: SafetyRetentionPolicy,
    /// untracked 只按显式策略纳入；默认不纳入并尊重 ignore。
    pub untracked: SafetyUntrackedPolicy,
}

impl SafetyOptions {
    #[must_use]
    pub fn new(state_directory: PathBuf, scope: CheckpointScope) -> Self {
        Self {
            state_directory,
            scope,
            policy: SafetyPolicy::default(),
            retention: SafetyRetentionPolicy::UntilReleased,
            untracked: SafetyUntrackedPolicy::Exclude,
        }
    }
}

/// Safety 预算：任何一项超限都不是「遗漏并继续」，而是整次阻断。
#[derive(Debug, Clone)]
pub struct SafetyPolicy {
    pub warning_bytes: u64,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_paths: usize,
    pub max_output_bytes: u64,
    pub command_timeout: Duration,
    pub total_timeout: Duration,
}

impl Default for SafetyPolicy {
    fn default() -> Self {
        Self {
            warning_bytes: 1024 * 1024,
            max_file_bytes: HARD_MAX_FILE_BYTES,
            max_total_bytes: HARD_MAX_TOTAL_BYTES,
            max_paths: HARD_MAX_PATHS,
            max_output_bytes: 16 * 1024 * 1024,
            command_timeout: Duration::from_secs(30),
            total_timeout: Duration::from_secs(600),
        }
    }
}

/// 声明本次捕获的恢复域是否包含未被 ignore 的 untracked 路径。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyUntrackedPolicy {
    /// 默认：恢复域只含 tracked 路径，untracked 完全不在保护承诺内。
    #[default]
    Exclude,
    /// 显式策略：纳入未被 ignore 的 untracked，ignore 规则仍然生效。
    IncludeUnignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyProtectionState {
    Pending,
    Durable,
    Incomplete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyVerificationState {
    Pending,
    Verified,
    Failed,
}

/// Safety 独立保留：不随普通 Checkpoint 裁剪，成功后也不自动删除。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SafetyRetentionPolicy {
    UntilReleased,
    Until { retain_until: DateTime<Utc> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyLifecycle {
    Intent,
    Published,
}

/// 阻断原因；读取、特殊对象、嵌套仓库、过滤器、隐私与预算一律不降级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyBlockReason {
    Unreadable,
    SpecialFile,
    NestedRepository,
    UnsupportedFilter,
    UnsupportedEncoding,
    SensitivePath,
    SensitiveContent,
    FileBudget,
    TotalBudget,
    PathBudget,
    InheritedSpecial,
    UnsafePath,
    UnsupportedRepository,
}

/// 恢复域的声明与统计；ignored 路径与未纳入的 untracked 不在保护承诺内。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyDomain {
    pub untracked: SafetyUntrackedPolicy,
    pub tracked_paths: u64,
    pub included_paths: u64,
    pub untracked_included: u64,
}

/// 原子发布到应用目录的 Safety 记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetySnapshotRecord {
    pub schema_version: u32,
    pub workspace_id: String,
    pub session_id: String,
    pub operation_id: String,
    pub lifecycle: SafetyLifecycle,
    pub worktree_ref: String,
    pub worktree_oid: String,
    pub worktree_tree_oid: String,
    pub index_ref: String,
    pub index_oid: String,
    pub index_tree_oid: String,
    pub parent_oid: Option<String>,
    pub worktree: SafetyProtectionState,
    pub index: SafetyProtectionState,
    pub verification: SafetyVerificationState,
    pub retention: SafetyRetentionPolicy,
    pub domain: SafetyDomain,
    pub coverage: CoverageManifest,
    /// 主 index 原始字节备份的文件名（位于操作目录内）；主 index 不存在时为 `None`。
    pub main_index_backup: Option<String>,
    pub main_index_bytes: u64,
    pub before: CheckpointObservation,
    pub after: CheckpointObservation,
    pub created_at: String,
}

impl SafetySnapshotRecord {
    /// 只有两个 ref 与记录都持久且验证通过，才允许进入应用阶段。
    #[must_use]
    pub fn durable(&self) -> bool {
        self.lifecycle == SafetyLifecycle::Published
            && self.worktree == SafetyProtectionState::Durable
            && self.index == SafetyProtectionState::Durable
            && self.verification == SafetyVerificationState::Verified
    }
}

/// 阻断诊断：整次捕获不发布任何 ref，也不留下发布记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyIncomplete {
    pub workspace_id: String,
    pub session_id: String,
    pub operation_id: String,
    pub reason: SafetyBlockReason,
    pub path: Option<Vec<u8>>,
    pub detail: String,
    pub captured_paths: u64,
    pub captured_bytes: u64,
    /// 阻断路径永不发布 ref，固定为 `false`。
    pub refs_published: bool,
    pub worktree: SafetyProtectionState,
    pub index: SafetyProtectionState,
    pub verification: SafetyVerificationState,
    pub before: CheckpointObservation,
    /// 阻断前已捕获的部分覆盖；不是完整覆盖证明。
    pub coverage: CoverageManifest,
}

impl SafetyIncomplete {
    /// 仅用于诊断展示，不会写入应用目录。
    #[must_use]
    pub fn snapshot(&self) -> SafetySnapshotRecord {
        SafetySnapshotRecord {
            schema_version: SAFETY_SCHEMA_VERSION,
            workspace_id: self.workspace_id.clone(),
            session_id: self.session_id.clone(),
            operation_id: self.operation_id.clone(),
            lifecycle: SafetyLifecycle::Intent,
            worktree_ref: worktree_ref(&self.workspace_id, &self.operation_id),
            worktree_oid: String::new(),
            worktree_tree_oid: String::new(),
            index_ref: index_ref(&self.workspace_id, &self.operation_id),
            index_oid: String::new(),
            index_tree_oid: String::new(),
            parent_oid: None,
            worktree: self.worktree,
            index: self.index,
            verification: self.verification,
            retention: SafetyRetentionPolicy::UntilReleased,
            domain: SafetyDomain::default(),
            coverage: self.coverage.clone(),
            main_index_backup: None,
            main_index_bytes: 0,
            before: self.before.clone(),
            after: self.before.clone(),
            created_at: String::new(),
        }
    }
}

impl std::fmt::Display for SafetyIncomplete {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}（已捕获 {} 路径 / {} 字节，未发布任何 ref）",
            self.detail, self.captured_paths, self.captured_bytes
        )
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SafetyError {
    #[error("平台缺少稳定句柄锚定能力，Safety 捕获已关闭")]
    UnsupportedPlatform,
    #[error("工作树或捕获输入发生漂移，请重试")]
    Drift,
    #[error("无法安全捕获 Safety 快照：{0}")]
    Invalid(&'static str),
    #[error("Safety 预算设定不受支持：{0}")]
    Budget(&'static str),
    #[error("Safety 必须零遗漏，已阻断：{0}")]
    Blocked(Box<SafetyIncomplete>),
    #[error("私有 Safety ref 已存在或与记录冲突")]
    CasConflict,
    #[error("同一工作树已有进行中的 Soxu 写操作")]
    Busy,
    #[error("Safety 记录格式或版本无效")]
    Record,
    #[error("Safety 捕获超时")]
    Timeout,
    #[error("Git 退出码 {code:?}: {stderr:?}")]
    Git { code: Option<i32>, stderr: Vec<u8> },
    #[error(transparent)]
    Probe(#[from] GitError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl From<CheckpointError> for SafetyError {
    fn from(error: CheckpointError) -> Self {
        match error {
            CheckpointError::UnsupportedPlatform => Self::UnsupportedPlatform,
            CheckpointError::Drift => Self::Drift,
            CheckpointError::Invalid(detail) => Self::Invalid(detail),
            CheckpointError::Budget(detail) => Self::Budget(detail),
            CheckpointError::Timeout => Self::Timeout,
            CheckpointError::Busy => Self::Busy,
            CheckpointError::CasConflict => Self::CasConflict,
            CheckpointError::Git { code, stderr } => Self::Git { code, stderr },
            CheckpointError::Io(error) => Self::Io(error),
            CheckpointError::Probe(error) => Self::Probe(error),
        }
    }
}

/// 观测钩子只供宿主同步与测试使用，不得写入应用自己的发布目录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyStage {
    Captured,
    Revalidated,
    IntentDurable,
    RefsPublished,
    RecordPublished,
}

impl GitProbe {
    pub async fn capture_safety_snapshot(
        &self,
        directory: impl AsRef<Path>,
        options: &SafetyOptions,
    ) -> Result<SafetySnapshotRecord, SafetyError> {
        self.capture_safety_snapshot_observed(directory, options, |_| {})
            .await
    }

    pub async fn capture_safety_snapshot_observed(
        &self,
        directory: impl AsRef<Path>,
        options: &SafetyOptions,
        mut observe: impl FnMut(SafetyStage),
    ) -> Result<SafetySnapshotRecord, SafetyError> {
        capture(self, directory.as_ref(), options, &mut observe).await
    }

    /// 只读重开：核对工作树归属、两个 ref 与记录；不修复、不发布、不移动任何东西。
    pub async fn inspect_safety_snapshot(
        &self,
        directory: impl AsRef<Path>,
        operation_directory: impl AsRef<Path>,
    ) -> Result<SafetySnapshotRecord, SafetyError> {
        inspect(self, directory.as_ref(), operation_directory.as_ref()).await
    }
}

fn worktree_ref(workspace: &str, operation: &str) -> String {
    format!(
        "refs/soxu/safety/{}/{}/worktree",
        super::ref_segment(workspace),
        super::ref_segment(operation)
    )
}

fn index_ref(workspace: &str, operation: &str) -> String {
    format!(
        "refs/soxu/safety/{}/{}/index",
        super::ref_segment(workspace),
        super::ref_segment(operation)
    )
}

#[derive(Clone, PartialEq, Eq)]
struct Candidate {
    path: Vec<u8>,
    mode: Option<String>,
    block: Option<(SafetyBlockReason, &'static str)>,
    tracked: bool,
}

struct Captured {
    path: Vec<u8>,
    oid: Option<String>,
    identity: Option<String>,
}

struct Progress {
    workspace: String,
    session: String,
    operation: String,
    before: CheckpointObservation,
    paths: u64,
    bytes: u64,
    coverage: CoverageManifest,
}

impl Progress {
    fn block(&self, reason: SafetyBlockReason, path: Option<Vec<u8>>, detail: &str) -> SafetyError {
        SafetyError::Blocked(Box::new(SafetyIncomplete {
            workspace_id: self.workspace.clone(),
            session_id: self.session.clone(),
            operation_id: self.operation.clone(),
            reason,
            path,
            detail: detail.to_owned(),
            captured_paths: self.paths,
            captured_bytes: self.bytes,
            refs_published: false,
            worktree: SafetyProtectionState::Incomplete,
            index: SafetyProtectionState::Incomplete,
            verification: SafetyVerificationState::Failed,
            before: self.before.clone(),
            coverage: self.coverage.clone(),
        }))
    }

    /// 仓库状态不支持可靠恢复时同样整次阻断，而不是降级为部分保存。
    fn repository(&self, error: CheckpointError) -> SafetyError {
        match error {
            CheckpointError::Invalid(detail) => {
                self.block(SafetyBlockReason::UnsupportedRepository, None, detail)
            }
            other => other.into(),
        }
    }
}

fn validate_policy(policy: &SafetyPolicy) -> Result<(), SafetyError> {
    if policy.max_paths == 0
        || policy.max_paths > HARD_MAX_PATHS
        || policy.max_file_bytes == 0
        || policy.max_file_bytes > HARD_MAX_FILE_BYTES
        || policy.max_total_bytes == 0
        || policy.max_total_bytes > HARD_MAX_TOTAL_BYTES
        || policy.max_output_bytes == 0
        || policy.max_output_bytes > 32 * 1024 * 1024
        || policy.total_timeout.is_zero()
        || policy.total_timeout > Duration::from_secs(600)
        || policy.command_timeout.is_zero()
        || policy.command_timeout > Duration::from_secs(60)
    {
        return Err(SafetyError::Budget("预算超过首版硬上限"));
    }
    Ok(())
}

fn policy_version(policy: &SafetyPolicy) -> String {
    format!(
        "soxu-safety-v1;warning={};file={};total={};paths={}",
        policy.warning_bytes, policy.max_file_bytes, policy.max_total_bytes, policy.max_paths
    )
}

pub(super) async fn capture(
    probe: &GitProbe,
    directory: &Path,
    options: &SafetyOptions,
    observe: &mut impl FnMut(SafetyStage),
) -> Result<SafetySnapshotRecord, SafetyError> {
    platform::platform_observation()?;
    validate_policy(&options.policy)?;
    let input = Directory::open(directory)?;
    let state = record::state_directory(&options.state_directory)?;
    let root_path = input.path().to_owned();
    let discovery_index = state.path().join(format!("absent-{}", git::id()));
    let discovery = Git {
        probe,
        root: &root_path,
        index: &discovery_index,
        hooks: state.path(),
        deadline: Instant::now() + options.policy.total_timeout,
        max_output: options.policy.max_output_bytes,
        timeout: options.policy.command_timeout,
    };
    let initial = capture::observation(&discovery, &input).await?;
    let state_path = fs::canonicalize(state.path())?;
    if [
        &initial.worktree_root,
        &initial.git_dir,
        &initial.common_dir,
    ]
    .iter()
    .any(|dir| capture::within(&state_path, dir))
    {
        return Err(SafetyError::Invalid(
            "应用状态目录不能位于工作树或 Git 元数据内",
        ));
    }
    if fs::canonicalize(input.path())? != initial.worktree_root {
        return Err(SafetyError::Invalid("捕获入口必须是工作树根"));
    }
    let operation = Operation::new(state)?;
    let git = Git {
        probe,
        root: &root_path,
        index: operation.index(),
        hooks: operation.hooks(),
        deadline: Instant::now() + options.policy.total_timeout,
        max_output: options.policy.max_output_bytes,
        timeout: options.policy.command_timeout,
    };
    let digest = git
        .digest(
            &platform::git_name(root_path.as_os_str())
                .ok_or(SafetyError::Invalid("工作树路径编码"))?,
        )
        .await?;
    // 单写者：同一工作树只允许一个 Safety 捕获，独立于普通 Checkpoint 的锁。
    let _lock = operation.lock_kind("safety", &digest)?;
    let before = capture::observation(&git, &input).await?;
    if before != initial {
        return Err(SafetyError::Drift);
    }
    let admin = Directory::open(&before.git_dir)?;
    let common = Directory::open(&before.common_dir)?;
    let mut progress = Progress {
        workspace: options.scope.workspace_id().to_owned(),
        session: options.scope.session_id().to_owned(),
        operation: operation.id.clone(),
        before: before.clone(),
        paths: 0,
        bytes: 0,
        coverage: CoverageManifest {
            complete: true,
            included: Vec::new(),
            omissions: Vec::new(),
            captured_bytes: 0,
            policy_version: policy_version(&options.policy),
        },
    };
    capture::validate_repository(&git, &admin)
        .await
        .map_err(|error| progress.repository(error))?;
    capture::reject_reflogs(&git, &common).await?;
    let parent = capture::parent_oid(&git).await?;
    if let Some(parent) = &parent {
        git.text(&["read-tree", parent]).await?;
    } else {
        git.text(&["read-tree", "--empty"]).await?;
    }
    let enumerator = Enumerate {
        git: &git,
        root: &input,
        admin: &admin,
        parent: parent.as_deref(),
        policy: &options.policy,
        untracked: options.untracked,
    };
    let candidates = enumerator.run(&progress).await?;
    let mut captured = Vec::new();
    let mut attributes = Vec::new();
    for candidate in &candidates {
        if Instant::now() >= git.deadline {
            return Err(SafetyError::Timeout);
        }
        if let Some((reason, detail)) = candidate.block {
            return Err(progress.block(reason, Some(candidate.path.clone()), detail));
        }
        let attrs = capture::attributes_for(&git, &candidate.path).await?;
        attributes.push((candidate.path.clone(), attrs.clone()));
        if let Some(reason) = capture::transformation(&attrs) {
            let (reason, detail) = match reason {
                OmissionReason::UnsupportedFilter => (
                    SafetyBlockReason::UnsupportedFilter,
                    "仓库为该路径配置了 clean/process 过滤器，Safety 不能忠实保存",
                ),
                _ => (
                    SafetyBlockReason::UnsupportedEncoding,
                    "仓库为该路径配置了编码转换，Safety 不能忠实保存",
                ),
            };
            return Err(progress.block(reason, Some(candidate.path.clone()), detail));
        }
        let relative = capture::safe_path(&candidate.path).map_err(|_| {
            progress.block(
                SafetyBlockReason::UnsafePath,
                Some(candidate.path.clone()),
                "路径越界或歧义",
            )
        })?;
        let entry = input.entry(&relative).map_err(|error| {
            progress.block(
                SafetyBlockReason::Unreadable,
                Some(candidate.path.clone()),
                &format!("路径不可读：{}", error.kind()),
            )
        })?;
        match entry {
            Entry::Absent => {
                // 枚举后消失的 untracked 属于漂移；只有 tracked 可以产生删除 entry。
                if candidate.mode.is_none() {
                    return Err(SafetyError::Drift);
                }
                capture::remove_entry(&git, &candidate.path).await?;
                captured.push(Captured {
                    path: candidate.path.clone(),
                    oid: None,
                    identity: None,
                });
                progress.paths += 1;
                progress.coverage.included.push(CoveredPath {
                    path: candidate.path.clone(),
                    blob_oid: None,
                    bytes: 0,
                    warning: false,
                    representation: "deleted".into(),
                });
            }
            Entry::Special => {
                return Err(progress.block(
                    SafetyBlockReason::SpecialFile,
                    Some(candidate.path.clone()),
                    "特殊文件（符号链接、重解析点、FIFO 或设备）无法忠实保存",
                ));
            }
            Entry::Regular(mut file) => {
                let size = file
                    .metadata()
                    .map_err(|error| {
                        progress.block(
                            SafetyBlockReason::Unreadable,
                            Some(candidate.path.clone()),
                            &format!("无法读取文件元数据：{}", error.kind()),
                        )
                    })?
                    .len();
                if size > options.policy.max_file_bytes {
                    return Err(progress.block(
                        SafetyBlockReason::FileBudget,
                        Some(candidate.path.clone()),
                        "单文件超过 Safety 硬上限，不允许遗漏",
                    ));
                }
                let remaining = options
                    .policy
                    .max_total_bytes
                    .saturating_sub(progress.bytes);
                if size > remaining {
                    return Err(progress.block(
                        SafetyBlockReason::TotalBudget,
                        Some(candidate.path.clone()),
                        "Safety 总量预算不足，不允许半成品快照",
                    ));
                }
                let limit = options.policy.max_file_bytes.min(remaining);
                let read = platform::read_bounded(&mut file, limit);
                let (bytes, identity) = match read {
                    Ok(Some(value)) => value,
                    Ok(None) => {
                        return Err(progress.block(
                            SafetyBlockReason::TotalBudget,
                            Some(candidate.path.clone()),
                            "读取期间文件增长超出预算",
                        ));
                    }
                    Err(CheckpointError::Drift) => return Err(SafetyError::Drift),
                    Err(CheckpointError::Io(error)) => {
                        return Err(progress.block(
                            SafetyBlockReason::Unreadable,
                            Some(candidate.path.clone()),
                            &format!("无法读取文件内容：{}", error.kind()),
                        ));
                    }
                    Err(other) => return Err(other.into()),
                };
                progress.bytes += bytes.len() as u64;
                if capture::sensitive_content(&bytes) {
                    return Err(progress.block(
                        SafetyBlockReason::SensitiveContent,
                        Some(candidate.path.clone()),
                        "内容命中隐私策略；Safety 不允许跳过，也不存在首版授权通道",
                    ));
                }
                let blob = git.hash_file(&mut file, &bytes).await?;
                let after_identity = {
                    use std::io::Seek;
                    file.rewind()?;
                    platform::read_bounded(&mut file, options.policy.max_file_bytes)?
                        .ok_or(SafetyError::Drift)?
                        .1
                };
                if identity != after_identity {
                    return Err(SafetyError::Drift);
                }
                let executable =
                    platform::executable(&file, candidate.mode.as_deref() == Some("100755"))
                        .map_err(|error| {
                            progress.block(
                                SafetyBlockReason::Unreadable,
                                Some(candidate.path.clone()),
                                &format!("无法确认文件模式：{}", error.kind()),
                            )
                        })?;
                let mode = if executable { "100755" } else { "100644" };
                capture::set_entry(&git, mode, &blob, &candidate.path).await?;
                progress.paths += 1;
                progress.coverage.captured_bytes += bytes.len() as u64;
                progress.coverage.included.push(CoveredPath {
                    path: candidate.path.clone(),
                    blob_oid: Some(blob.clone()),
                    bytes: bytes.len() as u64,
                    warning: bytes.len() as u64 >= options.policy.warning_bytes,
                    representation: "raw-blob".into(),
                });
                captured.push(Captured {
                    path: candidate.path.clone(),
                    oid: Some(blob),
                    identity: Some(identity),
                });
            }
        }
    }
    let worktree_tree = git::oid(&git.text(&["write-tree"]).await?)?;
    let worktree_commit = commit_tree(
        &git,
        &worktree_tree,
        parent.as_deref(),
        b"Soxu safety snapshot: worktree\n",
    )
    .await?;
    let (index_tree, index_backup, index_bytes) = index_tree(
        &git,
        &operation,
        &admin,
        before.index_digest.as_deref(),
        &mut progress,
    )
    .await?;
    let index_commit = commit_tree(
        &git,
        &index_tree,
        parent.as_deref(),
        b"Soxu safety snapshot: index\n",
    )
    .await?;
    observe(SafetyStage::Captured);
    Verify {
        git: &git,
        input: &input,
        admin: &admin,
        common: &common,
        before: &before,
        candidates: &candidates,
        captured: &captured,
        attributes: &attributes,
        enumerator: &enumerator,
        progress: &progress,
        policy: &options.policy,
    }
    .run()
    .await?;
    observe(SafetyStage::Revalidated);
    let mut record = SafetySnapshotRecord {
        schema_version: SAFETY_SCHEMA_VERSION,
        workspace_id: progress.workspace.clone(),
        session_id: progress.session.clone(),
        operation_id: operation.id.clone(),
        lifecycle: SafetyLifecycle::Intent,
        worktree_ref: worktree_ref(options.scope.workspace_id(), &operation.id),
        worktree_oid: worktree_commit,
        worktree_tree_oid: worktree_tree,
        index_ref: index_ref(options.scope.workspace_id(), &operation.id),
        index_oid: index_commit,
        index_tree_oid: index_tree,
        parent_oid: parent.clone(),
        worktree: SafetyProtectionState::Pending,
        index: SafetyProtectionState::Pending,
        verification: SafetyVerificationState::Pending,
        retention: options.retention,
        domain: SafetyDomain {
            untracked: options.untracked,
            tracked_paths: candidates.iter().filter(|c| c.tracked).count() as u64,
            included_paths: progress.paths,
            untracked_included: candidates
                .iter()
                .filter(|c| !c.tracked && c.block.is_none())
                .count() as u64,
        },
        coverage: progress.coverage.clone(),
        main_index_backup: index_backup,
        main_index_bytes: index_bytes,
        before: before.clone(),
        after: before.clone(),
        created_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
    };
    for reference in [&record.worktree_ref, &record.index_ref] {
        git.text(&["check-ref-format", reference]).await?;
    }
    verify_ref_components(
        &common,
        &[
            "soxu",
            "safety",
            record.workspace_id.as_str(),
            record.operation_id.as_str(),
        ],
    )?;
    capture::reject_reflogs(&git, &common).await?;
    record.lifecycle = SafetyLifecycle::Intent;
    operation.write_payload("intent", &encode(&record)?)?;
    observe(SafetyStage::IntentDurable);
    // 破坏点前重核：任何漂移都在发布 ref 之前失效。
    Verify {
        git: &git,
        input: &input,
        admin: &admin,
        common: &common,
        before: &record.before,
        candidates: &candidates,
        captured: &captured,
        attributes: &attributes,
        enumerator: &enumerator,
        progress: &progress,
        policy: &options.policy,
    }
    .run()
    .await?;
    capture::reject_reflogs(&git, &common).await?;
    publish_refs(
        &git,
        &[
            (&record.worktree_ref, &record.worktree_oid),
            (&record.index_ref, &record.index_oid),
        ],
    )
    .await?;
    observe(SafetyStage::RefsPublished);
    for (reference, expected) in [
        (&record.worktree_ref, &record.worktree_oid),
        (&record.index_ref, &record.index_oid),
    ] {
        let actual = git::oid(&git.text(&["rev-parse", "--verify", reference]).await?)?;
        if actual != *expected {
            return Err(SafetyError::CasConflict);
        }
    }
    let after = capture::observation(&git, &input).await?;
    if after != record.before {
        return Err(SafetyError::Drift);
    }
    capture::reject_reflogs(&git, &common).await?;
    record.after = after;
    record.worktree = SafetyProtectionState::Durable;
    record.index = SafetyProtectionState::Durable;
    record.verification = SafetyVerificationState::Verified;
    record.lifecycle = SafetyLifecycle::Published;
    operation.write_payload("record", &encode(&record)?)?;
    observe(SafetyStage::RecordPublished);
    Ok(record)
}

async fn commit_tree(
    git: &Git<'_>,
    tree: &str,
    parent: Option<&str>,
    message: &[u8],
) -> Result<String, SafetyError> {
    let mut args = strings(&["commit-tree", tree]);
    if let Some(parent) = parent {
        args.extend(strings(&["-p", parent]));
    }
    Ok(git::oid(&git.run(&args, Some(message)).await?)?)
}

/// 原 index 树：字节级复制主 index 后再 `write-tree`，绝不在主 index 上执行写命令。
async fn index_tree(
    git: &Git<'_>,
    operation: &Operation,
    admin: &Directory,
    digest: Option<&str>,
    progress: &mut Progress,
) -> Result<(String, Option<String>, u64), SafetyError> {
    let stage = operation.directory().path().join(MAIN_INDEX_STAGE);
    match digest {
        Some(expected) => {
            let bytes = match admin.entry(Path::new("index")) {
                Ok(Entry::Regular(mut file)) => {
                    platform::read_bounded(&mut file, MAIN_INDEX_LIMIT)?
                        .ok_or(SafetyError::Budget("主 index 字节超出上限"))?
                        .0
                }
                Ok(Entry::Absent) => return Err(SafetyError::Drift),
                Ok(Entry::Special) => {
                    return Err(progress.block(
                        SafetyBlockReason::UnsupportedRepository,
                        Some(b"index".to_vec()),
                        "主 index 不是普通文件",
                    ));
                }
                Err(error) => {
                    return Err(progress.block(
                        SafetyBlockReason::Unreadable,
                        Some(b"index".to_vec()),
                        &format!("主 index 不可读：{}", error.kind()),
                    ));
                }
            };
            if git.digest(&bytes).await? != expected {
                return Err(SafetyError::Drift);
            }
            write_private_file(operation.directory(), MAIN_INDEX_BACKUP, &bytes)?;
            write_private_file(operation.directory(), MAIN_INDEX_STAGE, &bytes)?;
            let index_git = Git {
                index: &stage,
                ..*git
            };
            let tree = git::oid(&index_git.text(&["write-tree"]).await?)?;
            // 本次副本只服务这一次 `write-tree`；字节备份保持原始 index 字节不变。
            fs::remove_file(&stage)?;
            Ok((tree, Some(MAIN_INDEX_BACKUP.to_owned()), bytes.len() as u64))
        }
        None => {
            let index_git = Git {
                index: &stage,
                ..*git
            };
            index_git.text(&["read-tree", "--empty"]).await?;
            let tree = git::oid(&index_git.text(&["write-tree"]).await?)?;
            fs::remove_file(&stage)?;
            Ok((tree, None, 0))
        }
    }
}

fn write_private_file(directory: &Directory, name: &str, bytes: &[u8]) -> Result<(), SafetyError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(directory.anchored().join(name))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    directory.sync()?;
    Ok(())
}

/// 一条 Git ref 事务内以 `create` 同时发布两个 ref；任一冲突都不落盘。
async fn publish_refs(git: &Git<'_>, refs: &[(&String, &String)]) -> Result<(), SafetyError> {
    let mut input = Vec::new();
    for (reference, oid) in refs {
        input.extend_from_slice(b"create ");
        input.extend_from_slice(reference.as_bytes());
        input.push(b' ');
        input.extend_from_slice(oid.as_bytes());
        input.push(b'\n');
    }
    match git
        .run(
            &strings(&["update-ref", "--no-deref", "--stdin"]),
            Some(&input),
        )
        .await
    {
        Ok(_) => Ok(()),
        Err(CheckpointError::Git { .. }) => Err(SafetyError::CasConflict),
        Err(other) => Err(other.into()),
    }
}

fn verify_ref_components(common: &Directory, segments: &[&str]) -> Result<(), SafetyError> {
    let Some(mut directory) = capture::child_if_present(common, "refs")? else {
        return Ok(());
    };
    for name in segments {
        let Some(child) = capture::child_if_present(&directory, name)? else {
            break;
        };
        directory = child;
    }
    Ok(())
}

struct Enumerate<'a> {
    git: &'a Git<'a>,
    root: &'a Directory,
    admin: &'a Directory,
    parent: Option<&'a str>,
    policy: &'a SafetyPolicy,
    untracked: SafetyUntrackedPolicy,
}

impl Enumerate<'_> {
    async fn run(&self, progress: &Progress) -> Result<Vec<Candidate>, SafetyError> {
        let mut paths = BTreeMap::<Vec<u8>, Candidate>::new();
        if let Some(parent) = self.parent {
            let tree = self
                .git
                .text(&["ls-tree", "-r", "-z", "--full-tree", parent])
                .await?;
            for entry in tree.split(|b| *b == 0).filter(|p| !p.is_empty()) {
                let at = entry
                    .iter()
                    .position(|b| *b == b'\t')
                    .ok_or(SafetyError::Invalid("tree 条目"))?;
                let path = entry[at + 1..].to_vec();
                capture::safe_path(&path).map_err(|_| {
                    progress.block(
                        SafetyBlockReason::UnsafePath,
                        Some(path.clone()),
                        "基树路径越界或歧义",
                    )
                })?;
                let mode = std::str::from_utf8(&entry[..6])
                    .map_err(|_| SafetyError::Invalid("mode"))?
                    .to_owned();
                let block = if mode != "100644" && mode != "100755" {
                    Some((
                        SafetyBlockReason::InheritedSpecial,
                        "基树中的符号链接或 gitlink 无法忠实保存与恢复",
                    ))
                } else if capture::sensitive_path(&path) {
                    Some((
                        SafetyBlockReason::SensitivePath,
                        "受控路径命中隐私策略；Safety 不允许跳过",
                    ))
                } else {
                    None
                };
                paths.insert(
                    path.clone(),
                    Candidate {
                        path,
                        mode: Some(mode),
                        block,
                        tracked: true,
                    },
                );
            }
        }
        // 主 index 中新增而 HEAD 尚未跟踪的路径也属于本次恢复域。
        let main_index = self.admin.path().join("index");
        if platform::metadata_if_present(&self.admin.anchored().join("index"))?.is_some() {
            let index_git = Git {
                index: &main_index,
                ..*self.git
            };
            let tracked = index_git.text(&["ls-files", "--stage", "-z"]).await?;
            for entry in tracked.split(|b| *b == 0).filter(|s| !s.is_empty()) {
                let at = entry
                    .iter()
                    .position(|b| *b == b'\t')
                    .ok_or(SafetyError::Invalid("index 条目"))?;
                let path = entry[at + 1..].to_vec();
                capture::safe_path(&path).map_err(|_| {
                    progress.block(
                        SafetyBlockReason::UnsafePath,
                        Some(path.clone()),
                        "index 路径越界或歧义",
                    )
                })?;
                let mode = String::from_utf8(entry[..6].to_vec())
                    .map_err(|_| SafetyError::Invalid("mode"))?;
                paths.entry(path.clone()).or_insert(Candidate {
                    block: if mode != "100644" && mode != "100755" {
                        Some((
                            SafetyBlockReason::InheritedSpecial,
                            "主 index 中的符号链接或 gitlink 无法忠实保存与恢复",
                        ))
                    } else if capture::sensitive_path(&path) {
                        Some((
                            SafetyBlockReason::SensitivePath,
                            "受控路径命中隐私策略；Safety 不允许跳过",
                        ))
                    } else {
                        None
                    },
                    path,
                    mode: Some(mode),
                    tracked: true,
                });
            }
        }
        if self.untracked == SafetyUntrackedPolicy::IncludeUnignored {
            self.walk(progress, &mut paths).await?;
        }
        let mut folded = BTreeMap::<Vec<u8>, &[u8]>::new();
        for path in paths.keys() {
            for end in path
                .iter()
                .enumerate()
                .filter_map(|(i, byte)| (*byte == b'/').then_some(i))
                .chain([path.len()])
            {
                let prefix = &path[..end];
                let normalized = match std::str::from_utf8(prefix) {
                    Ok(text) => text.to_lowercase().into_bytes(),
                    Err(_) => prefix.to_ascii_lowercase(),
                };
                if folded
                    .insert(normalized, prefix)
                    .is_some_and(|prior| prior != prefix)
                {
                    return Err(progress.block(
                        SafetyBlockReason::UnsafePath,
                        Some(prefix.to_vec()),
                        "大小写碰撞路径",
                    ));
                }
            }
        }
        let admitted = paths.values().filter(|entry| entry.block.is_none()).count();
        if admitted > self.policy.max_paths {
            return Err(progress.block(
                SafetyBlockReason::PathBudget,
                None,
                "路径数量超出 Safety 预算",
            ));
        }
        Ok(paths.into_values().collect())
    }

    /// 只在显式策略下扫描工作树；忽略规则、敏感路径与嵌套仓库都不递归。
    async fn walk(
        &self,
        progress: &Progress,
        paths: &mut BTreeMap<Vec<u8>, Candidate>,
    ) -> Result<(), SafetyError> {
        let mut queue = vec![(Directory::open(self.root.path())?, Vec::<u8>::new())];
        let mut visited = 0_usize;
        while let Some((handle, prefix)) = queue.pop() {
            let mut names = Vec::new();
            for entry in fs::read_dir(handle.anchored())? {
                visited += 1;
                if visited > MAX_ENUMERATED_PATHS {
                    return Err(progress.block(
                        SafetyBlockReason::PathBudget,
                        None,
                        "枚举路径数量超出硬上限",
                    ));
                }
                let entry = entry?;
                names.push(
                    platform::git_name(&entry.file_name())
                        .ok_or(SafetyError::Invalid("文件名编码"))?,
                );
            }
            names.sort();
            for name in names {
                if name.eq_ignore_ascii_case(b".git") {
                    continue;
                }
                let mut path = prefix.clone();
                if !path.is_empty() {
                    path.push(b'/');
                }
                path.extend(name);
                if paths.contains_key(&path) {
                    continue;
                }
                let relative = capture::safe_path(&path).map_err(|_| {
                    progress.block(
                        SafetyBlockReason::UnsafePath,
                        Some(path.clone()),
                        "路径越界或歧义",
                    )
                })?;
                let leaf = relative
                    .file_name()
                    .ok_or(SafetyError::Invalid("路径没有末段"))?;
                let meta = fs::symlink_metadata(handle.anchored().join(leaf))?;
                let is_dir = platform::is_plain_directory(&meta);
                let sensitive = capture::sensitive_path(&path);
                let is_ignored = capture::ignored(self.git, &path, is_dir).await?;
                // ignore 命中即不在声明的恢复域内；它不属于“遗漏”。
                if is_ignored {
                    continue;
                }
                let child = if is_dir && !sensitive {
                    Some(handle.child(leaf)?)
                } else {
                    None
                };
                let block = if sensitive {
                    Some((
                        SafetyBlockReason::SensitivePath,
                        "受控路径命中隐私策略；Safety 不允许跳过",
                    ))
                } else if let Some(child) = &child {
                    platform::metadata_if_present(&child.anchored().join(".git"))?
                        .is_some()
                        .then_some((
                            SafetyBlockReason::NestedRepository,
                            "未跟踪路径是嵌套仓库，无法忠实保存",
                        ))
                } else if !is_dir && !meta.is_file() {
                    Some((SafetyBlockReason::SpecialFile, "特殊文件无法忠实保存"))
                } else if is_dir {
                    Some((SafetyBlockReason::SpecialFile, "目录重解析点无法忠实保存"))
                } else {
                    None
                };
                if block.is_some() {
                    paths.insert(
                        path.clone(),
                        Candidate {
                            path,
                            mode: None,
                            block,
                            tracked: false,
                        },
                    );
                    continue;
                }
                if let Some(child) = child {
                    queue.push((child, path));
                } else {
                    paths.insert(
                        path.clone(),
                        Candidate {
                            path,
                            mode: None,
                            block: None,
                            tracked: false,
                        },
                    );
                }
            }
        }
        Ok(())
    }
}

struct Verify<'a> {
    git: &'a Git<'a>,
    input: &'a Directory,
    admin: &'a Directory,
    common: &'a Directory,
    before: &'a CheckpointObservation,
    candidates: &'a [Candidate],
    captured: &'a [Captured],
    attributes: &'a [(Vec<u8>, Vec<u8>)],
    enumerator: &'a Enumerate<'a>,
    progress: &'a Progress,
    policy: &'a SafetyPolicy,
}

impl Verify<'_> {
    async fn run(&self) -> Result<(), SafetyError> {
        self.input.verify()?;
        self.admin.verify()?;
        self.common.verify()?;
        if capture::observation(self.git, self.input).await? != *self.before {
            return Err(SafetyError::Drift);
        }
        if self.enumerator.run(self.progress).await? != self.candidates {
            return Err(SafetyError::Drift);
        }
        capture::validate_repository(self.git, self.admin)
            .await
            .map_err(|error| self.progress.repository(error))?;
        for (path, attrs) in self.attributes {
            if capture::attributes_for(self.git, path).await? != *attrs {
                return Err(SafetyError::Drift);
            }
        }
        for file in self.captured {
            let relative = capture::safe_path(&file.path).map_err(|_| SafetyError::Drift)?;
            match (self.input.entry(&relative)?, &file.oid) {
                (Entry::Absent, None) => {}
                (Entry::Regular(mut handle), Some(oid)) => {
                    let (bytes, identity) =
                        platform::read_bounded(&mut handle, self.policy.max_file_bytes)?
                            .ok_or(SafetyError::Drift)?;
                    if Some(identity) != file.identity || self.git.digest(&bytes).await? != *oid {
                        return Err(SafetyError::Drift);
                    }
                }
                _ => return Err(SafetyError::Drift),
            }
        }
        Ok(())
    }
}

pub(super) async fn inspect(
    probe: &GitProbe,
    repository: &Path,
    operation: &Path,
) -> Result<SafetySnapshotRecord, SafetyError> {
    platform::platform_observation()?;
    let dir = Directory::open(operation)?;
    let path_id = dir
        .path()
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or(SafetyError::Invalid("操作目录 ID"))?
        .to_owned();
    let intent = record::read_payload(&dir, "intent")?
        .ok_or(SafetyError::Invalid("缺少持久 Safety Intent"))?;
    let mut record = decode(&intent)?;
    if record.lifecycle != SafetyLifecycle::Intent || path_id != record.operation_id {
        return Err(SafetyError::Invalid("Safety Intent 绑定不一致"));
    }
    let root = Directory::open(repository)?;
    let index = dir.path().join("index");
    let hooks = dir.path().join("hooks");
    let _hooks = Directory::open(&hooks)?;
    let policy = SafetyPolicy::default();
    let git = Git {
        probe,
        root: root.path(),
        index: &index,
        hooks: &hooks,
        deadline: Instant::now() + policy.total_timeout,
        max_output: policy.max_output_bytes,
        timeout: policy.command_timeout,
    };
    let (worktree_root, git_dir, common_dir, identity) =
        capture::repository_paths(&git, &root).await?;
    if worktree_root != record.before.worktree_root
        || git_dir != record.before.git_dir
        || common_dir != record.before.common_dir
        || identity != record.before.directory_identity
    {
        return Err(SafetyError::Invalid("Safety Intent 属于不同的工作树"));
    }
    let mut published = 0_usize;
    for (reference, oid, tree) in [
        (
            &record.worktree_ref,
            &record.worktree_oid,
            &record.worktree_tree_oid,
        ),
        (&record.index_ref, &record.index_oid, &record.index_tree_oid),
    ] {
        git.text(&["check-ref-format", reference]).await?;
        if !git
            .accepted(&strings(&["symbolic-ref", "-q", reference]), None, &[1])
            .await?
            .is_empty()
        {
            return Err(SafetyError::CasConflict);
        }
        let actual = git
            .accepted(
                &strings(&["rev-parse", "--verify", "--quiet", reference]),
                None,
                &[1],
            )
            .await?;
        if actual.is_empty() {
            continue;
        }
        if git::oid(&actual)? != *oid {
            return Err(SafetyError::CasConflict);
        }
        let header = git.text(&["cat-file", "commit", oid]).await?;
        let mut lines = header.split(|b| *b == b'\n');
        if lines.next() != Some(format!("tree {tree}").as_bytes()) {
            return Err(SafetyError::Record);
        }
        match record.parent_oid.as_ref() {
            Some(parent) if lines.next() != Some(format!("parent {parent}").as_bytes()) => {
                return Err(SafetyError::Record);
            }
            None if lines
                .next()
                .is_some_and(|line| line.starts_with(b"parent ")) =>
            {
                return Err(SafetyError::Record);
            }
            _ => {}
        }
        published += 1;
    }
    if let Some(backup) = record.main_index_backup.as_deref() {
        let digest = record
            .before
            .index_digest
            .as_deref()
            .ok_or(SafetyError::Record)?;
        let bytes = match dir.entry(Path::new(backup))? {
            Entry::Regular(mut file) => {
                platform::read_bounded(&mut file, MAIN_INDEX_LIMIT)?
                    .ok_or(SafetyError::Budget("主 index 备份超出上限"))?
                    .0
            }
            _ => return Err(SafetyError::Record),
        };
        if bytes.len() as u64 != record.main_index_bytes || git.digest(&bytes).await? != digest {
            return Err(SafetyError::Record);
        }
    }
    match record::read_payload(&dir, "record")? {
        Some(bytes) => {
            let stored = decode(&bytes)?;
            if stored.operation_id != record.operation_id
                || stored.worktree_ref != record.worktree_ref
                || stored.worktree_oid != record.worktree_oid
                || stored.worktree_tree_oid != record.worktree_tree_oid
                || stored.index_ref != record.index_ref
                || stored.index_oid != record.index_oid
                || stored.index_tree_oid != record.index_tree_oid
                || stored.parent_oid != record.parent_oid
                || stored.retention != record.retention
                || stored.domain != record.domain
                || stored.coverage != record.coverage
                || stored.before != record.before
                || stored.after != record.after
            {
                return Err(SafetyError::Record);
            }
            if published != 2 || stored.lifecycle != SafetyLifecycle::Published {
                return Err(SafetyError::CasConflict);
            }
            record = stored;
        }
        None if published == 2 => {
            // ref 已发布但目录记录未完成：按 Intent 重建发布状态，绝不谎称未发布。
            record.lifecycle = SafetyLifecycle::Published;
        }
        None => {}
    }
    Ok(record)
}

fn encode(record: &SafetySnapshotRecord) -> Result<Vec<u8>, SafetyError> {
    let mut w = Writer(SAFETY_MAGIC.to_vec());
    w.number(record.schema_version.into());
    for value in [
        &record.workspace_id,
        &record.session_id,
        &record.operation_id,
    ] {
        w.text(value);
    }
    w.flag(record.lifecycle == SafetyLifecycle::Published);
    for value in [
        &record.worktree_ref,
        &record.worktree_oid,
        &record.worktree_tree_oid,
        &record.index_ref,
        &record.index_oid,
        &record.index_tree_oid,
    ] {
        w.text(value);
    }
    w.optional(record.parent_oid.as_deref());
    w.number(state_code(record.worktree));
    w.number(state_code(record.index));
    w.number(verification_code(record.verification));
    match record.retention {
        SafetyRetentionPolicy::UntilReleased => w.number(0),
        SafetyRetentionPolicy::Until { retain_until } => {
            w.number(1);
            w.text(&retain_until.to_rfc3339_opts(SecondsFormat::Secs, true));
        }
    }
    w.optional(record.main_index_backup.as_deref());
    w.number(record.main_index_bytes);
    w.number(u64::from(
        record.domain.untracked == SafetyUntrackedPolicy::IncludeUnignored,
    ));
    w.number(record.domain.tracked_paths);
    w.number(record.domain.included_paths);
    w.number(record.domain.untracked_included);
    let coverage = &record.coverage;
    w.flag(coverage.complete);
    w.number(coverage.captured_bytes);
    w.text(&coverage.policy_version);
    w.number(coverage.included.len() as u64);
    for item in &coverage.included {
        w.bytes(&item.path);
        w.optional(item.blob_oid.as_deref());
        w.number(item.bytes);
        w.flag(item.warning);
        w.text(&item.representation);
    }
    w.number(coverage.omissions.len() as u64);
    for item in &coverage.omissions {
        w.bytes(&item.path);
        let reason = record::encoding::REASONS
            .iter()
            .position(|value| *value == item.reason)
            .ok_or(SafetyError::Record)?;
        w.number(reason as u64);
        w.flag(item.retains_base_entry);
    }
    w.observation(&record.before)?;
    w.observation(&record.after)?;
    w.text(&record.created_at);
    Ok(w.0)
}

fn decode(bytes: &[u8]) -> Result<SafetySnapshotRecord, SafetyError> {
    let mut r = Reader(
        bytes
            .strip_prefix(SAFETY_MAGIC)
            .ok_or(SafetyError::Record)?,
    );
    let schema_version = r.u32()?;
    if schema_version != SAFETY_SCHEMA_VERSION {
        return Err(SafetyError::Record);
    }
    let workspace_id = r.text()?;
    let session_id = r.text()?;
    let operation_id = r.text()?;
    let lifecycle = if r.flag()? {
        SafetyLifecycle::Published
    } else {
        SafetyLifecycle::Intent
    };
    let worktree_ref = r.text()?;
    let worktree_oid = r.oid()?;
    let worktree_tree_oid = r.oid()?;
    let index_ref = r.text()?;
    let index_oid = r.oid()?;
    let index_tree_oid = r.oid()?;
    let parent_oid = r.optional_oid()?;
    let worktree = state_from(r.number()?)?;
    let index = state_from(r.number()?)?;
    let verification = verification_from(r.number()?)?;
    let retention = match r.number()? {
        0 => SafetyRetentionPolicy::UntilReleased,
        1 => {
            let text = r.text()?;
            let parsed = DateTime::parse_from_rfc3339(&text).map_err(|_| SafetyError::Record)?;
            SafetyRetentionPolicy::Until {
                retain_until: parsed.with_timezone(&Utc),
            }
        }
        _ => return Err(SafetyError::Record),
    };
    let main_index_backup = r.optional_text()?;
    let main_index_bytes = r.number()?;
    let untracked = match r.number()? {
        0 => SafetyUntrackedPolicy::Exclude,
        1 => SafetyUntrackedPolicy::IncludeUnignored,
        _ => return Err(SafetyError::Record),
    };
    let domain = SafetyDomain {
        untracked,
        tracked_paths: r.number()?,
        included_paths: r.number()?,
        untracked_included: r.number()?,
    };
    let complete = r.flag()?;
    let captured_bytes = r.number()?;
    let policy_version = r.text()?;
    let mut included = Vec::new();
    for _ in 0..r.count()? {
        let path = r.git_path()?;
        included.push(CoveredPath {
            path,
            blob_oid: r.optional_oid()?,
            bytes: r.number()?,
            warning: r.flag()?,
            representation: r.text()?,
        });
    }
    let mut omissions = Vec::new();
    for _ in 0..r.count()? {
        let path = r.git_path()?;
        let code = usize::try_from(r.number()?).map_err(|_| SafetyError::Record)?;
        omissions.push(Omission {
            path,
            reason: *record::encoding::REASONS
                .get(code)
                .ok_or(SafetyError::Record)?,
            retains_base_entry: r.flag()?,
        });
    }
    let before = r.observation()?;
    let after = r.observation()?;
    let created_at = r.text()?;
    if !r.0.is_empty() {
        return Err(SafetyError::Record);
    }
    Ok(SafetySnapshotRecord {
        schema_version,
        workspace_id,
        session_id,
        operation_id,
        lifecycle,
        worktree_ref,
        worktree_oid,
        worktree_tree_oid,
        index_ref,
        index_oid,
        index_tree_oid,
        parent_oid,
        worktree,
        index,
        verification,
        retention,
        domain,
        coverage: CoverageManifest {
            complete,
            included,
            omissions,
            captured_bytes,
            policy_version,
        },
        main_index_backup,
        main_index_bytes,
        before,
        after,
        created_at,
    })
}

fn state_code(state: SafetyProtectionState) -> u64 {
    match state {
        SafetyProtectionState::Pending => 0,
        SafetyProtectionState::Durable => 1,
        SafetyProtectionState::Incomplete => 2,
    }
}

fn state_from(code: u64) -> Result<SafetyProtectionState, SafetyError> {
    match code {
        0 => Ok(SafetyProtectionState::Pending),
        1 => Ok(SafetyProtectionState::Durable),
        2 => Ok(SafetyProtectionState::Incomplete),
        _ => Err(SafetyError::Record),
    }
}

fn verification_code(state: SafetyVerificationState) -> u64 {
    match state {
        SafetyVerificationState::Pending => 0,
        SafetyVerificationState::Verified => 1,
        SafetyVerificationState::Failed => 2,
    }
}

fn verification_from(code: u64) -> Result<SafetyVerificationState, SafetyError> {
    match code {
        0 => Ok(SafetyVerificationState::Pending),
        1 => Ok(SafetyVerificationState::Verified),
        2 => Ok(SafetyVerificationState::Failed),
        _ => Err(SafetyError::Record),
    }
}

struct Writer(Vec<u8>);

impl Writer {
    fn number(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }
    fn flag(&mut self, flag: bool) {
        self.0.push(u8::from(flag));
    }
    fn bytes(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.0.extend_from_slice(bytes);
    }
    fn text(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }
    fn optional(&mut self, value: Option<&str>) {
        self.flag(value.is_some());
        if let Some(value) = value {
            self.text(value);
        }
    }
    fn observation(&mut self, observation: &CheckpointObservation) -> Result<(), SafetyError> {
        for path in [
            &observation.worktree_root,
            &observation.git_dir,
            &observation.common_dir,
        ] {
            self.bytes(
                &platform::git_name(path.as_os_str())
                    .ok_or(SafetyError::Invalid("观测路径编码"))?,
            );
        }
        self.number(observation.directory_identity.len() as u64);
        for value in &observation.directory_identity {
            self.text(value);
        }
        self.bytes(&observation.head);
        self.optional(observation.index_digest.as_deref());
        self.text(&observation.configuration_digest);
        self.text(&observation.platform);
        Ok(())
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], SafetyError> {
        let (front, rest) = self.0.split_at_checked(count).ok_or(SafetyError::Record)?;
        self.0 = rest;
        Ok(front)
    }
    fn number(&mut self) -> Result<u64, SafetyError> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().map_err(|_| SafetyError::Record)?,
        ))
    }
    fn u32(&mut self) -> Result<u32, SafetyError> {
        self.number()?.try_into().map_err(|_| SafetyError::Record)
    }
    fn count(&mut self) -> Result<u64, SafetyError> {
        let value = self.number()?;
        if value > MAX_ENUMERATED_PATHS as u64 {
            return Err(SafetyError::Record);
        }
        Ok(value)
    }
    fn flag(&mut self) -> Result<bool, SafetyError> {
        match self.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(SafetyError::Record),
        }
    }
    fn bytes(&mut self) -> Result<&'a [u8], SafetyError> {
        let count = self.number()?.try_into().map_err(|_| SafetyError::Record)?;
        self.take(count)
    }
    fn text(&mut self) -> Result<String, SafetyError> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| SafetyError::Record)
    }
    fn optional_text(&mut self) -> Result<Option<String>, SafetyError> {
        if self.flag()? {
            Ok(Some(self.text()?))
        } else {
            Ok(None)
        }
    }
    fn oid(&mut self) -> Result<String, SafetyError> {
        git::oid(self.bytes()?).map_err(Into::into)
    }
    fn optional_oid(&mut self) -> Result<Option<String>, SafetyError> {
        if self.flag()? {
            Ok(Some(self.oid()?))
        } else {
            Ok(None)
        }
    }
    fn path(&mut self) -> Result<PathBuf, SafetyError> {
        let path =
            PathBuf::from(platform::native_component(self.bytes()?).ok_or(SafetyError::Record)?);
        if !path.is_absolute() {
            return Err(SafetyError::Record);
        }
        Ok(path)
    }
    fn git_path(&mut self) -> Result<Vec<u8>, SafetyError> {
        let path = self.bytes()?.to_vec();
        capture::safe_path(&path)?;
        Ok(path)
    }
    fn observation(&mut self) -> Result<CheckpointObservation, SafetyError> {
        let worktree_root = self.path()?;
        let git_dir = self.path()?;
        let common_dir = self.path()?;
        let mut directory_identity = Vec::new();
        for _ in 0..self.count()? {
            directory_identity.push(self.text()?);
        }
        Ok(CheckpointObservation {
            worktree_root,
            git_dir,
            common_dir,
            directory_identity,
            head: self.bytes()?.to_vec(),
            index_digest: self.optional_oid()?,
            configuration_digest: self.text()?,
            platform: self.text()?,
        })
    }
}
