//! 结构化提交的只读预检与不可变计划（#188 / C1）。
//!
//! 本模块只回答「如果现在按用户选中集提交，会产生什么」：父 OID、目标 ref、
//! 逐路径内容来源（worktree/staged）、增删改与重命名影响、大小/二进制/敏感风险、
//! 已暂存但未选中的内容、将被替代的选中文件旧暂存内容、hooks/签名要求摘要与
//! 主 index 同步计划。`plan_digest` 绑定全部可复算的观察值，HEAD、目标 ref、
//! 主 index、选中集、内容摘要、策略版本或 hooks/签名摘要任一项漂移都会使旧计划失效。
//!
//! 选中集语义：选中一个完整文件，等于提交该文件**当前批准的完整版本**，不是它的
//! 部分暂存内容；没有选中的 staged 内容不得进入计划，只在「未选中暂存清单」中单列。
//!
//! 严格只读：不写 ref、不改主 index、不动 HEAD、不创建 Git 对象。允许的 Git 命令
//! 只有 `rev-parse`、`symbolic-ref`、`config`、`ls-files`、`ls-tree`、
//! `hash-object --stdin`（不带 `-w`）、`cat-file`、`check-attr` 与 `check-ignore`；
//! `GIT_OPTIONAL_LOCKS=0`、`--no-optional-locks`、`core.fsmonitor=false` 由
//! [`GitProbe`] 的命令底座统一注入。隔离构树、hooks 适配器、CAS 与主 index 安装
//! 属于后续发布切片，本模块不提供任何执行入口。

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::hash::BuildHasher;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

use crate::probe::{self, GitProbe};
use crate::status::StatusEntry;
use crate::{GitError, HeadState, RepositorySnapshot, StatusSnapshot};

const SCHEMA_VERSION: u32 = 1;
const PLAN_MAGIC: &[u8] = b"SOXU-COMMIT-PLAN\0";
const HOOKS_MAGIC: &[u8] = b"SOXU-COMMIT-HOOKS\0";
const PLAN_POLICY_VERSION: &str = "soxu-commit-plan-v1";
const HARD_MAX_PATHS: usize = 10_000;
const HARD_MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const HARD_MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const HARD_MAX_OUTPUT_BYTES: u64 = 32 * 1024 * 1024;
const HARD_MAX_INDEX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_POLICY_VERSION_BYTES: usize = 160;
/// 与本模块相关的常规提交 hooks；`reference-transaction` 由分支更新触发。
const HOOK_NAMES: [&str; 6] = [
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-merge-commit",
    "reference-transaction",
];
/// 未完成的 Git 操作标记；存在任一项都拒绝产出可执行计划。
const OPERATION_MARKERS: [&str; 7] = [
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "REBASE_HEAD",
    "rebase-apply",
    "rebase-merge",
    "sequencer",
];

/// 预检预算；任何一项超过首版硬上限都拒绝执行，而不是静默降级。
#[derive(Debug, Clone)]
pub struct CommitPolicy {
    /// 单文件提示阈值，只产生风险标记，不构成跳过许可。
    pub warning_bytes: u64,
    /// 单文件读取上限；超过即阻断，不计算计划内容。
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_paths: usize,
    pub max_output_bytes: u64,
    pub command_timeout: Duration,
    pub total_timeout: Duration,
    /// 默认阻断凭据/私钥/本机配置等敏感命中；开启只是把阻断降级为风险标记。
    pub allow_sensitive: bool,
    /// 二进制内容默认允许提交，但始终产生风险标记。
    pub allow_binary: bool,
    /// 调用方的策略版本标识；与预算一起进入计划摘要。
    pub version: String,
}

impl Default for CommitPolicy {
    fn default() -> Self {
        Self {
            warning_bytes: 1024 * 1024,
            max_file_bytes: 8 * 1024 * 1024,
            max_total_bytes: 64 * 1024 * 1024,
            max_paths: HARD_MAX_PATHS,
            max_output_bytes: 16 * 1024 * 1024,
            command_timeout: Duration::from_secs(15),
            total_timeout: Duration::from_secs(120),
            allow_sensitive: false,
            allow_binary: true,
            version: PLAN_POLICY_VERSION.to_owned(),
        }
    }
}

impl CommitPolicy {
    /// 绑定到计划摘要的策略指纹：版本标识与全部可调预算。
    #[must_use]
    pub fn fingerprint(&self) -> String {
        format!(
            "{};warning={};file={};total={};paths={};output={};allow_sensitive={};allow_binary={}",
            self.version,
            self.warning_bytes,
            self.max_file_bytes,
            self.max_total_bytes,
            self.max_paths,
            self.max_output_bytes,
            self.allow_sensitive,
            self.allow_binary
        )
    }
}

/// 单个选中文件的内容来源：工作树当前版本或主 index 中已暂存的 blob。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitContentSource {
    Worktree,
    Staged,
}

/// 一条选中记录；路径是 Git 原始字节，不以有损 UTF-8 替代。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitSelection {
    pub path: Vec<u8>,
    pub source: CommitContentSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPreviewRequest {
    pub selections: Vec<CommitSelection>,
}

impl CommitPreviewRequest {
    #[must_use]
    pub fn new(selections: Vec<CommitSelection>) -> Self {
        Self { selections }
    }

    /// 便捷构造：全部按工作树内容提交。
    #[must_use]
    pub fn worktree(paths: impl IntoIterator<Item = Vec<u8>>) -> Self {
        Self {
            selections: paths
                .into_iter()
                .map(|path| CommitSelection {
                    path,
                    source: CommitContentSource::Worktree,
                })
                .collect(),
        }
    }
}

/// 选中路径在新树中相对 HEAD 的影响。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitChangeKind {
    Added,
    Modified,
    Deleted,
    /// mode 变化（100644 ↔ 100755）。
    TypeChanged,
    Unchanged,
    /// 当前输入无法形成可执行计划（阻断已记录）。
    Unsupported,
}

/// 预检得出的风险标记；与阻断分离，便于宿主展示后由用户裁决。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitRisk {
    Binary,
    SensitivePath,
    SensitiveContent,
    LargeFile,
    IgnoredPath,
}

/// 阻断码；宿主可按 [`CommitBlockerCode::error_code`] 映射稳定协议错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitBlockerCode {
    DetachedHead,
    UnbornHead,
    OperationInProgress,
    UnmergedIndex,
    IntentToAdd,
    SkipWorktree,
    AssumeUnchanged,
    SparseIndex,
    SplitIndex,
    PathMissing,
    PathNotStaged,
    TypeConflict,
    UnsupportedFileType,
    UnsupportedFilter,
    UnsupportedEncoding,
    UnsupportedNormalization,
    SensitivePath,
    SensitiveContent,
    BinaryNotAuthorized,
    FileBudget,
    TotalBudget,
}

impl CommitBlockerCode {
    #[must_use]
    pub fn summary(self) -> &'static str {
        match self {
            Self::DetachedHead => "detached HEAD 不在本版提交能力内",
            Self::UnbornHead => "unborn HEAD 没有可绑定的父提交",
            Self::OperationInProgress => "工作树有未完成的合并/变基/拣选/回退",
            Self::UnmergedIndex => "主 index 存在未合并条目",
            Self::IntentToAdd => "主 index 存在 intent-to-add 条目",
            Self::SkipWorktree => "主 index 存在 skip-worktree 条目",
            Self::AssumeUnchanged => "主 index 存在 assume-unchanged 条目",
            Self::SparseIndex => "不支持 sparse checkout / sparse index",
            Self::SplitIndex => "不支持 split index",
            Self::PathMissing => "选中路径在工作树和 index 中都不存在",
            Self::PathNotStaged => "选中界面按暂存内容提交，但该路径没有暂存条目",
            Self::TypeConflict => "路径当前不是普通文件",
            Self::UnsupportedFileType => "首版只支持 100644/100755 普通 blob",
            Self::UnsupportedFilter => "仓库配置了内容过滤器，拒绝以原始字节冒充规范 blob",
            Self::UnsupportedEncoding => "路径使用 working-tree-encoding/ident，首版不执行该转换",
            Self::UnsupportedNormalization => {
                "工作树内容含 CRLF 且启用了文本归一化，提交内容会与批准字节不同"
            }
            Self::SensitivePath => "路径命中凭据/私钥/本机配置策略",
            Self::SensitiveContent => "内容命中凭据特征策略",
            Self::BinaryNotAuthorized => "策略不允许自动包含二进制内容",
            Self::FileBudget => "单文件超出预检预算",
            Self::TotalBudget => "选中总量超出预检预算",
        }
    }

    /// 与 `soxu-protocol::ErrorCode` 的稳定映射，供后续发布切片直接消费。
    #[must_use]
    pub fn error_code(self) -> &'static str {
        match self {
            Self::DetachedHead
            | Self::UnbornHead
            | Self::PathMissing
            | Self::PathNotStaged
            | Self::UnsupportedFileType
            | Self::UnsupportedFilter
            | Self::UnsupportedEncoding
            | Self::UnsupportedNormalization => "validation_failed",
            Self::OperationInProgress
            | Self::UnmergedIndex
            | Self::IntentToAdd
            | Self::SkipWorktree
            | Self::AssumeUnchanged
            | Self::SparseIndex
            | Self::SplitIndex
            | Self::TypeConflict => "conflict",
            Self::SensitivePath | Self::SensitiveContent | Self::BinaryNotAuthorized => {
                "policy_denied"
            }
            Self::FileBudget | Self::TotalBudget => "workspace_damaged",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitBlocker {
    pub code: CommitBlockerCode,
    pub path: Option<Vec<u8>>,
}

/// 计划内单个路径的目标条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitTreeEntry {
    pub mode: String,
    pub blob_oid: String,
}

/// 选中路径提交后对主 index 需要的动作；`Retain` 表示无需变更。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitIndexAction {
    Retain,
    Add,
    Replace,
    Remove,
}

/// 逐路径预检结果。`planned` 是新提交中该路径的最终条目，删除时为 `None`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPathPreview {
    pub path: Vec<u8>,
    pub source: CommitContentSource,
    pub change: CommitChangeKind,
    pub planned: Option<CommitTreeEntry>,
    /// HEAD 中该路径的旧条目；新增路径为 `None`。
    pub head_before: Option<CommitTreeEntry>,
    /// 计划内容的字节数；删除、暂存来源或阻断时为 `None`。
    pub planned_bytes: Option<u64>,
    /// 选中文件当前已暂存的旧内容；与 `planned` 不同即为「将被替代」。
    pub staged_before: Option<CommitTreeEntry>,
    pub index_action: CommitIndexAction,
    pub risks: Vec<CommitRisk>,
    /// 重命名对端的另一端路径：源删与目标增成对确认。
    pub rename_peer: Option<Vec<u8>>,
}

/// 选中集内部的重命名对：旧路径删除 + 新路径新增，且内容 blob 相同。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitRenamePreview {
    pub from: Vec<u8>,
    pub to: Vec<u8>,
    pub blob_oid: String,
}

/// 未选中暂存内容相对 HEAD 的变化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitStagedChange {
    Added,
    Modified,
    Deleted,
    ModeChanged,
}

/// 已暂存但未选中的内容：本次提交不会包含它，提交后仍原样留在主 index。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitStagedLeftover {
    pub path: Vec<u8>,
    pub change: CommitStagedChange,
    pub staged: Option<CommitTreeEntry>,
    pub head: Option<CommitTreeEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPlanTotals {
    pub selected_paths: usize,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub renamed: usize,
    pub type_changed: usize,
    pub unchanged: usize,
    pub unsupported: usize,
    pub binary: usize,
    pub sensitive: usize,
    pub large: usize,
    pub planned_bytes: u64,
    pub unselected_staged: usize,
}

/// hooks 路径与签名配置的配置来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitConfigSource {
    Worktree,
    Local,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitHookPresence {
    pub name: String,
    pub present: bool,
    /// Windows 不保留执行位，文件存在即可执行；Unix 需任一执行位。
    pub executable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitSigningSummary {
    /// `commit.gpgSign=true`：真实提交必须由受控签名器产出签名对象。
    pub required: bool,
    pub format: Option<String>,
    pub signing_key_configured: bool,
    pub signer_configured: bool,
}

/// hooks/签名要求摘要。
///
/// # 观测范围
///
/// 只读取仓库本地与（启用时）worktree 配置，以及解析后的 hooks 目录；全局与
/// system 配置不参与，因此 [`Self::complete`] 恒为 `false`。预览只能声明「已观测到
/// 哪些要求」，发布切片必须另行解析完整生效范围后才能落盘。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitHooksSummary {
    pub hooks_path: PathBuf,
    pub hooks_path_source: CommitConfigSource,
    pub hooks: Vec<CommitHookPresence>,
    pub signing: CommitSigningSummary,
    /// 首版没有受审定的 hooks 适配器；恒为 `false`。
    pub adapter_available: bool,
    /// 存在任何适用 hook 时为 `true`：没有适配器就不能声称满足 hooks 约束。
    pub requires_hooks_adapter: bool,
    pub global_config_consulted: bool,
    pub system_config_consulted: bool,
    pub complete: bool,
}

/// 主 index 同步计划：提交后主 index 从原 `I` 变成 `I'`，`S` 外的暂存内容必须保留。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitIndexSyncPlan {
    /// 预检时主 index 原始字节的 SHA-256；无 index 时为 `None`。
    pub base_index_digest: Option<String>,
    /// 当前 stage-0 条目指纹。
    pub base_entries_digest: String,
    /// 计划后的 stage-0 条目指纹；不声称等于未来 index 文件字节。
    pub resulting_entries_digest: String,
    /// `S` 内需要改写或删除的主 index 条目。
    pub updates: Vec<CommitIndexUpdate>,
    /// `S` 内无需变更的路径。
    pub retained_selected: Vec<Vec<u8>>,
    /// `S` 外提交后仍保留的暂存路径（含已暂存的删除）。
    pub retained_staged: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitIndexUpdate {
    pub path: Vec<u8>,
    pub staged_before: Option<CommitTreeEntry>,
    pub planned_after: Option<CommitTreeEntry>,
}

/// 计划绑定的观察值；任何一项变化都使旧计划摘要失效。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPlanBindings {
    pub worktree_root: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    /// HEAD 的完整 symbolic ref；detached 时为 `None`。
    pub head_ref: Option<Vec<u8>>,
    pub head_oid: Option<String>,
    pub index_digest: Option<String>,
    pub configuration_digest: String,
    pub hooks_digest: String,
    pub platform: String,
    pub policy_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPlanPreview {
    pub schema_version: u32,
    pub operation_id: String,
    /// 仅当 HEAD attached 时给出；detached/unborn 不伪造父提交。
    pub parent_oid: Option<String>,
    /// 提交目标 ref（完整 `refs/heads/...`）；不隐式建分支。
    pub target_ref: Option<Vec<u8>>,
    pub selections: Vec<CommitPathPreview>,
    pub renames: Vec<CommitRenamePreview>,
    pub staged_leftovers: Vec<CommitStagedLeftover>,
    pub blockers: Vec<CommitBlocker>,
    pub totals: CommitPlanTotals,
    pub hooks: CommitHooksSummary,
    pub index_sync: CommitIndexSyncPlan,
    pub plan_digest: String,
    pub bindings: CommitPlanBindings,
    pub created_at: DateTime<Utc>,
}

impl CommitPlanPreview {
    /// 阻断项非空时不产出可执行计划。
    #[must_use]
    pub fn executable(&self) -> bool {
        self.blockers.is_empty()
    }

    /// 摘要是否仍与当前内容一致（拒绝被外部改写或截断的计划）。
    #[must_use]
    pub fn digest_is_current(&self) -> bool {
        commit_plan_digest(self) == self.plan_digest
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CommitPreviewError {
    #[error("提交预检请求无效：{0}")]
    Invalid(&'static str),
    #[error("提交预检预算不受支持：{0}")]
    Budget(&'static str),
    #[error("预检存在阻断项，不能作为可执行计划")]
    Blocked(Box<CommitPlanPreview>),
    #[error("计划摘要不匹配：观察值已漂移，旧批准失效")]
    DigestMismatch,
    #[error("工作树或输入在预检过程中发生漂移，请重试")]
    Drift,
    #[error("提交预检超时")]
    Timeout,
    #[error("Git 退出码 {code:?}: {stderr:?}")]
    Git { code: Option<i32>, stderr: Vec<u8> },
    #[error(transparent)]
    Probe(#[from] GitError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl GitProbe {
    /// 只读预检：返回完整计划与摘要，不写 ref、不改 index、不动 HEAD、不创建对象。
    pub async fn preview_commit(
        &self,
        directory: impl AsRef<Path>,
        request: &CommitPreviewRequest,
        policy: &CommitPolicy,
    ) -> Result<CommitPlanPreview, CommitPreviewError> {
        let directory = directory.as_ref();
        if !directory.is_absolute() {
            return Err(CommitPreviewError::Invalid("预览入口必须是绝对路径"));
        }
        let directory = directory.canonicalize()?;
        if !directory.is_dir() {
            return Err(CommitPreviewError::Invalid("预览入口必须是工作树根目录"));
        }
        validate_policy(policy)?;
        let selections = normalize_selections(request, policy.max_paths)?;
        let snapshot = self.probe(&directory).await?;
        if snapshot.root != directory {
            return Err(CommitPreviewError::Invalid("预览入口必须是工作树根目录"));
        }
        let runner = Runner {
            probe: self,
            root: &snapshot.root,
            deadline: Instant::now() + policy.total_timeout,
            max_output: policy.max_output_bytes,
            timeout: policy.command_timeout,
        };
        plan(&snapshot, &runner, &selections, policy).await
    }
}

/// 纯校验：旧计划与重新预检的计划必须逐项一致，否则旧批准失效。
///
/// 摘要只绑定可由当前观察值独立复算的字段（不含 `operation_id`、`created_at`），
/// 因此摘要一致就证明父 OID、目标 ref、选中路径与内容、主 index、策略版本与
/// hooks/签名摘要均未漂移。
pub fn verify_commit_plan(
    plan: &CommitPlanPreview,
    revalidated: &CommitPlanPreview,
) -> Result<(), CommitPreviewError> {
    if !plan.executable() {
        return Err(CommitPreviewError::Blocked(Box::new(plan.clone())));
    }
    if !revalidated.executable() {
        return Err(CommitPreviewError::Blocked(Box::new(revalidated.clone())));
    }
    if !plan.digest_is_current() || commit_plan_digest(revalidated) != plan.plan_digest {
        return Err(CommitPreviewError::DigestMismatch);
    }
    Ok(())
}

struct Runner<'a> {
    probe: &'a GitProbe,
    root: &'a Path,
    deadline: Instant,
    max_output: u64,
    timeout: Duration,
}

impl Runner<'_> {
    async fn output(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<Output, CommitPreviewError> {
        let remaining = self
            .deadline
            .checked_duration_since(Instant::now())
            .ok_or(CommitPreviewError::Timeout)?;
        let mut command = self.probe.command(self.root);
        command
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .env("GIT_PAGER", "cat")
            .args(args)
            .stdin(Stdio::piped());
        let mut child = command.spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or(CommitPreviewError::Invalid("缺少 stdin 管道"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or(CommitPreviewError::Invalid("缺少 stdout 管道"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or(CommitPreviewError::Invalid("缺少 stderr 管道"))?;
        let result = tokio::time::timeout(remaining.min(self.timeout), async {
            let write = async {
                if let Some(bytes) = input {
                    stdin.write_all(bytes).await?;
                }
                stdin.shutdown().await?;
                drop(stdin);
                Ok::<(), CommitPreviewError>(())
            };
            let (_, stdout, stderr, status) = tokio::try_join!(
                write,
                bounded(stdout, self.max_output),
                bounded(stderr, self.max_output.min(65536)),
                async { child.wait().await.map_err(CommitPreviewError::from) }
            )?;
            Ok::<Output, CommitPreviewError>(Output {
                status,
                stdout,
                stderr,
            })
        })
        .await
        .unwrap_or(Err(CommitPreviewError::Timeout));
        if result.is_err() {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        result
    }

    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, CommitPreviewError> {
        let output = self.output(args, None).await?;
        success(output)
    }

    /// 接受约定退出码（如 `config --get` 未命中返回 1）的只读查询。
    async fn accepted(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
        codes: &[i32],
    ) -> Result<Vec<u8>, CommitPreviewError> {
        let output = self.output(args, input).await?;
        if output.status.success()
            || output
                .status
                .code()
                .is_some_and(|code| codes.contains(&code))
        {
            return Ok(output.stdout);
        }
        Err(CommitPreviewError::Git {
            code: output.status.code(),
            stderr: output.stderr,
        })
    }

    async fn value(&self, scope: &str, key: &str) -> Result<Option<Vec<u8>>, CommitPreviewError> {
        let bytes = self
            .accepted(&["config", scope, "--get", key], None, &[1])
            .await?;
        Ok(strip_newline(&bytes).map(<[u8]>::to_vec))
    }

    async fn boolean(&self, scope: &str, key: &str) -> Result<bool, CommitPreviewError> {
        let bytes = self
            .accepted(&["config", scope, "--type=bool", "--get", key], None, &[1])
            .await?;
        Ok(strip_newline(&bytes).is_some_and(|value| value == b"true"))
    }

    async fn git_path(&self, name: &str) -> Result<PathBuf, CommitPreviewError> {
        let bytes = self
            .run(&["rev-parse", "--path-format=absolute", "--git-path", name])
            .await?;
        let bytes =
            strip_newline(&bytes).ok_or(CommitPreviewError::Invalid("Git 未返回 git-path 结果"))?;
        probe::native_path(bytes).map_err(CommitPreviewError::Probe)
    }

    async fn blob_size(&self, oid: &str) -> Result<u64, CommitPreviewError> {
        let bytes = self.run(&["cat-file", "-s", oid]).await?;
        let value = std::str::from_utf8(strip_newline(&bytes).unwrap_or(&[]))
            .map_err(|_| CommitPreviewError::Invalid("blob 大小不是 ASCII"))?;
        value
            .parse::<u64>()
            .map_err(|_| CommitPreviewError::Invalid("blob 大小非法"))
    }

    async fn hash_blob(&self, bytes: &[u8]) -> Result<String, CommitPreviewError> {
        let output = self.hash_stdin(bytes).await?;
        oid(&output)
    }

    /// `hash-object --stdin` 不带 `-w`：只计算对象标识，不写入对象库。
    async fn hash_stdin(&self, bytes: &[u8]) -> Result<Vec<u8>, CommitPreviewError> {
        let output = self
            .output(&["hash-object", "--stdin"], Some(bytes))
            .await?;
        success(output)
    }
}

async fn bounded(
    reader: impl AsyncRead + Unpin,
    limit: u64,
) -> Result<Vec<u8>, CommitPreviewError> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 > limit {
        return Err(CommitPreviewError::Budget("Git 输出超出预检预算"));
    }
    Ok(bytes)
}

fn success(output: Output) -> Result<Vec<u8>, CommitPreviewError> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(CommitPreviewError::Git {
            code: output.status.code(),
            stderr: output.stderr,
        })
    }
}

fn strip_newline(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.is_empty() {
        return None;
    }
    Some(bytes.strip_suffix(b"\n").unwrap_or(bytes))
}

async fn plan(
    snapshot: &RepositorySnapshot,
    runner: &Runner<'_>,
    selections: &[CommitSelection],
    policy: &CommitPolicy,
) -> Result<CommitPlanPreview, CommitPreviewError> {
    let mut blockers = BlockerSink::default();
    let head_ref = runner
        .accepted(&["symbolic-ref", "-q", "HEAD"], None, &[1])
        .await?;
    let head_ref = strip_newline(&head_ref).map(<[u8]>::to_vec);
    let (parent_oid, target_ref) = match &snapshot.head {
        HeadState::Attached { oid, .. } => (Some(oid.clone()), head_ref.clone()),
        HeadState::Detached { .. } => {
            blockers.push(CommitBlockerCode::DetachedHead, None);
            (None, None)
        }
        HeadState::Unborn { .. } => {
            blockers.push(CommitBlockerCode::UnbornHead, None);
            (None, None)
        }
    };
    let head_oid = parent_oid.clone();

    for marker in OPERATION_MARKERS {
        if runner.git_path(marker).await?.symlink_metadata().is_ok() {
            blockers.push(CommitBlockerCode::OperationInProgress, None);
            break;
        }
    }

    let worktree_config = runner
        .boolean("--local", "extensions.worktreeConfig")
        .await?;
    let sparse = runner.boolean("--local", "core.sparseCheckout").await?
        || runner.boolean("--local", "index.sparse").await?
        || (worktree_config && runner.boolean("--worktree", "core.sparseCheckout").await?);
    if sparse {
        blockers.push(CommitBlockerCode::SparseIndex, None);
    }
    let split = runner.boolean("--local", "core.splitIndex").await?
        || (worktree_config && runner.boolean("--worktree", "core.splitIndex").await?);
    if split {
        blockers.push(CommitBlockerCode::SplitIndex, None);
    }
    if strip_newline(&runner.run(&["rev-parse", "--shared-index-path"]).await?).is_some() {
        blockers.push(CommitBlockerCode::SplitIndex, None);
    }

    let index_listed = runner.run(&["ls-files", "--stage", "-z"]).await?;
    let (mut index, unmerged_stages) = parse_index(&index_listed)?;
    if !unmerged_stages.is_empty()
        || snapshot
            .status
            .entries
            .iter()
            .any(|entry| matches!(entry, StatusEntry::Unmerged(_)))
        || !runner
            .run(&["ls-files", "--unmerged", "-z"])
            .await?
            .is_empty()
    {
        blockers.push(CommitBlockerCode::UnmergedIndex, None);
    }

    let intent_to_add = intent_to_add(&snapshot.status);
    for path in &intent_to_add {
        blockers.push(CommitBlockerCode::IntentToAdd, Some(path.clone()));
        index.remove(path);
    }

    let tagged = runner.run(&["ls-files", "-v", "-z"]).await?;
    for (tag, path) in parse_tags(&tagged)? {
        if tag == b'S' {
            blockers.push(CommitBlockerCode::SkipWorktree, Some(path));
        } else if tag.is_ascii_lowercase() {
            blockers.push(CommitBlockerCode::AssumeUnchanged, Some(path));
        }
    }

    let tree = match &head_oid {
        Some(oid) => parse_tree(
            &runner
                .run(&["ls-tree", "-r", "-z", "--full-tree", oid.as_str()])
                .await?,
        )?,
        None => BTreeMap::new(),
    };

    let index_path = runner.git_path("index").await?;
    let index_digest = match fs::metadata(&index_path) {
        Ok(metadata) if metadata.is_file() => {
            if metadata.len() > HARD_MAX_INDEX_BYTES {
                return Err(CommitPreviewError::Budget("主 index 超出预检预算"));
            }
            Some(hex(&Sha256::digest(fs::read(&index_path)?)))
        }
        Ok(_) => return Err(CommitPreviewError::Invalid("主 index 不是普通文件")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };

    let mut configuration = runner
        .run(&["config", "--local", "--null", "--list", "--includes"])
        .await?;
    if runner
        .boolean("--local", "extensions.worktreeConfig")
        .await?
    {
        configuration.extend(
            runner
                .run(&["config", "--worktree", "--null", "--list", "--includes"])
                .await?,
        );
    }

    let hooks = hooks_summary(runner, snapshot).await?;
    let attributes = attributes(runner, selections).await?;
    let ignored = ignored_paths(runner, selections, &tree, &index).await?;

    let mut previews = Vec::with_capacity(selections.len());
    let mut planned_bytes = 0_u64;
    for selection in selections {
        let relative = safe_path(&selection.path)?;
        let head = tree.get(&selection.path);
        let staged = index.get(&selection.path);
        let mut risks = Vec::new();
        let mut planned: Option<CommitTreeEntry> = None;
        let mut planned_size: Option<u64> = None;
        let mut change = CommitChangeKind::Unsupported;

        if let Some(entry) = head
            && !supported_mode(&entry.mode)
        {
            blockers.push(
                CommitBlockerCode::UnsupportedFileType,
                Some(selection.path.clone()),
            );
        }
        if let Some(entry) = staged
            && !supported_mode(&entry.mode)
        {
            blockers.push(
                CommitBlockerCode::UnsupportedFileType,
                Some(selection.path.clone()),
            );
        }

        match selection.source {
            CommitContentSource::Worktree => {
                if let Some(attrs) = attributes.get(&selection.path)
                    && let Some(code) = transformation(attrs)
                {
                    blockers.push(code, Some(selection.path.clone()));
                }
                match read_worktree(&snapshot.root, &relative, policy.max_file_bytes)? {
                    WorktreeRead::Absent => {
                        if head.is_none() && staged.is_none() {
                            blockers
                                .push(CommitBlockerCode::PathMissing, Some(selection.path.clone()));
                        } else {
                            change = CommitChangeKind::Deleted;
                        }
                    }
                    WorktreeRead::Special => {
                        blockers.push(
                            CommitBlockerCode::TypeConflict,
                            Some(selection.path.clone()),
                        );
                    }
                    WorktreeRead::Oversized(bytes) => {
                        planned_size = Some(bytes);
                        blockers.push(CommitBlockerCode::FileBudget, Some(selection.path.clone()));
                    }
                    WorktreeRead::Regular { bytes, executable } => {
                        planned_size = Some(bytes.len() as u64);
                        planned_bytes = planned_bytes.saturating_add(bytes.len() as u64);
                        if planned_bytes > policy.max_total_bytes {
                            blockers.push(CommitBlockerCode::TotalBudget, None);
                        }
                        let binary = binary(&bytes);
                        if binary {
                            risks.push(CommitRisk::Binary);
                            if !policy.allow_binary {
                                blockers.push(
                                    CommitBlockerCode::BinaryNotAuthorized,
                                    Some(selection.path.clone()),
                                );
                            }
                        }
                        if sensitive_path(&selection.path) {
                            risks.push(CommitRisk::SensitivePath);
                            if !policy.allow_sensitive {
                                blockers.push(
                                    CommitBlockerCode::SensitivePath,
                                    Some(selection.path.clone()),
                                );
                            }
                        }
                        if sensitive_content(&bytes) {
                            risks.push(CommitRisk::SensitiveContent);
                            if !policy.allow_sensitive {
                                blockers.push(
                                    CommitBlockerCode::SensitiveContent,
                                    Some(selection.path.clone()),
                                );
                            }
                        }
                        if let Some(attrs) = attributes.get(&selection.path)
                            && normalization_applies(attrs)
                            && bytes.windows(2).any(|window| window == b"\r\n")
                        {
                            blockers.push(
                                CommitBlockerCode::UnsupportedNormalization,
                                Some(selection.path.clone()),
                            );
                        }
                        if bytes.len() as u64 >= policy.warning_bytes {
                            risks.push(CommitRisk::LargeFile);
                        }
                        if ignored.contains(&selection.path) {
                            risks.push(CommitRisk::IgnoredPath);
                        }
                        let mode = if executable { "100755" } else { "100644" };
                        let blob = runner.hash_blob(&bytes).await?;
                        planned = Some(CommitTreeEntry {
                            mode: mode.to_owned(),
                            blob_oid: blob,
                        });
                        change = change_kind(head, planned.as_ref());
                    }
                }
            }
            CommitContentSource::Staged => match staged {
                Some(entry) => {
                    let size = runner.blob_size(&entry.oid).await?;
                    planned_size = Some(size);
                    planned_bytes = planned_bytes.saturating_add(size);
                    if planned_bytes > policy.max_total_bytes {
                        blockers.push(CommitBlockerCode::TotalBudget, None);
                    }
                    if size > policy.max_file_bytes {
                        blockers.push(CommitBlockerCode::FileBudget, Some(selection.path.clone()));
                    } else {
                        let bytes = runner
                            .accepted(&["cat-file", "blob", &entry.oid], None, &[])
                            .await?;
                        if bytes.len() as u64 != size {
                            return Err(CommitPreviewError::Drift);
                        }
                        if binary(&bytes) {
                            risks.push(CommitRisk::Binary);
                            if !policy.allow_binary {
                                blockers.push(
                                    CommitBlockerCode::BinaryNotAuthorized,
                                    Some(selection.path.clone()),
                                );
                            }
                        }
                        if sensitive_path(&selection.path) {
                            risks.push(CommitRisk::SensitivePath);
                            if !policy.allow_sensitive {
                                blockers.push(
                                    CommitBlockerCode::SensitivePath,
                                    Some(selection.path.clone()),
                                );
                            }
                        }
                        if sensitive_content(&bytes) {
                            risks.push(CommitRisk::SensitiveContent);
                            if !policy.allow_sensitive {
                                blockers.push(
                                    CommitBlockerCode::SensitiveContent,
                                    Some(selection.path.clone()),
                                );
                            }
                        }
                        if size >= policy.warning_bytes {
                            risks.push(CommitRisk::LargeFile);
                        }
                    }
                    planned = Some(CommitTreeEntry {
                        mode: entry.mode.clone(),
                        blob_oid: entry.oid.clone(),
                    });
                    change = change_kind(head, planned.as_ref());
                }
                None => {
                    if head.is_some() {
                        change = CommitChangeKind::Deleted;
                    } else {
                        blockers.push(
                            CommitBlockerCode::PathNotStaged,
                            Some(selection.path.clone()),
                        );
                    }
                }
            },
        }

        let index_action = match (&staged, &planned) {
            (None, None) => CommitIndexAction::Retain,
            (Some(_), None) => CommitIndexAction::Remove,
            (None, Some(_)) => CommitIndexAction::Add,
            (Some(before), Some(after)) => {
                if before.mode == after.mode && before.oid == after.blob_oid {
                    CommitIndexAction::Retain
                } else {
                    CommitIndexAction::Replace
                }
            }
        };

        previews.push(CommitPathPreview {
            path: selection.path.clone(),
            source: selection.source,
            change,
            planned,
            head_before: head.map(|entry| CommitTreeEntry {
                mode: entry.mode.clone(),
                blob_oid: entry.oid.clone(),
            }),
            planned_bytes: planned_size,
            staged_before: staged.map(|entry| CommitTreeEntry {
                mode: entry.mode.clone(),
                blob_oid: entry.oid.clone(),
            }),
            index_action,
            risks,
            rename_peer: None,
        });
    }

    let renames = pair_renames(&mut previews);
    let staged_leftovers = staged_leftovers(&index, &tree, selections);
    let index_sync = index_sync(&index, &previews, index_digest.clone(), &staged_leftovers);

    let totals = CommitPlanTotals {
        selected_paths: previews.len(),
        added: count(&previews, CommitChangeKind::Added),
        modified: count(&previews, CommitChangeKind::Modified),
        deleted: count(&previews, CommitChangeKind::Deleted),
        renamed: renames.len(),
        type_changed: count(&previews, CommitChangeKind::TypeChanged),
        unchanged: count(&previews, CommitChangeKind::Unchanged),
        unsupported: count(&previews, CommitChangeKind::Unsupported),
        binary: previews
            .iter()
            .filter(|preview| preview.risks.contains(&CommitRisk::Binary))
            .count(),
        sensitive: previews
            .iter()
            .filter(|preview| {
                preview.risks.contains(&CommitRisk::SensitivePath)
                    || preview.risks.contains(&CommitRisk::SensitiveContent)
            })
            .count(),
        large: previews
            .iter()
            .filter(|preview| preview.risks.contains(&CommitRisk::LargeFile))
            .count(),
        planned_bytes,
        unselected_staged: staged_leftovers.len(),
    };

    let hooks_digest = hooks_digest(&hooks);
    let mut preview = CommitPlanPreview {
        schema_version: SCHEMA_VERSION,
        operation_id: operation_id(),
        parent_oid,
        target_ref,
        selections: previews,
        renames,
        staged_leftovers,
        blockers: blockers.into_vec(),
        totals,
        hooks,
        index_sync,
        plan_digest: String::new(),
        bindings: CommitPlanBindings {
            worktree_root: snapshot.root.clone(),
            git_dir: snapshot.git_dir.clone(),
            common_dir: snapshot.common_dir.clone(),
            head_ref,
            head_oid,
            index_digest,
            configuration_digest: hex(&Sha256::digest(&configuration)),
            hooks_digest,
            platform: format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH),
            policy_version: policy.fingerprint(),
        },
        created_at: Utc::now(),
    };
    preview.plan_digest = commit_plan_digest(&preview);
    Ok(preview)
}

#[derive(Default)]
struct BlockerSink {
    entries: BTreeMap<(u8, Option<Vec<u8>>), CommitBlockerCode>,
}

impl BlockerSink {
    fn push(&mut self, code: CommitBlockerCode, path: Option<Vec<u8>>) {
        self.entries
            .entry((blocker_rank(code), path))
            .or_insert(code);
    }

    fn into_vec(self) -> Vec<CommitBlocker> {
        self.entries
            .into_iter()
            .map(|((_, path), code)| CommitBlocker { code, path })
            .collect()
    }
}

struct IndexEntry {
    mode: String,
    oid: String,
}

type IndexMap = BTreeMap<Vec<u8>, IndexEntry>;

enum WorktreeRead {
    Absent,
    Special,
    Oversized(u64),
    Regular { bytes: Vec<u8>, executable: bool },
}

fn validate_policy(policy: &CommitPolicy) -> Result<(), CommitPreviewError> {
    if policy.max_paths == 0
        || policy.max_paths > HARD_MAX_PATHS
        || policy.max_file_bytes == 0
        || policy.max_file_bytes > HARD_MAX_FILE_BYTES
        || policy.max_total_bytes == 0
        || policy.max_total_bytes > HARD_MAX_TOTAL_BYTES
        || policy.max_output_bytes == 0
        || policy.max_output_bytes > HARD_MAX_OUTPUT_BYTES
        || policy.total_timeout.is_zero()
        || policy.total_timeout > Duration::from_secs(600)
        || policy.command_timeout.is_zero()
        || policy.command_timeout > Duration::from_secs(60)
    {
        return Err(CommitPreviewError::Invalid("预算超过首版硬上限"));
    }
    if policy.version.is_empty()
        || policy.version.len() > MAX_POLICY_VERSION_BYTES
        || policy
            .version
            .chars()
            .any(|character| character.is_control())
    {
        return Err(CommitPreviewError::Invalid("策略版本标识无效"));
    }
    Ok(())
}

fn normalize_selections(
    request: &CommitPreviewRequest,
    max_paths: usize,
) -> Result<Vec<CommitSelection>, CommitPreviewError> {
    if request.selections.is_empty() {
        return Err(CommitPreviewError::Invalid("提交预检至少需要一个选中路径"));
    }
    if request.selections.len() > max_paths {
        return Err(CommitPreviewError::Budget("选中路径数量超出预检预算"));
    }
    let mut selections = request.selections.clone();
    selections.sort_by(|left, right| left.path.cmp(&right.path));
    for selection in &selections {
        // 结构上不可落盘的路径必须在任何 Git 查询之前失败。
        safe_path(&selection.path)?;
    }
    for pair in selections.windows(2) {
        if pair[0].path == pair[1].path {
            return Err(CommitPreviewError::Invalid("选中集包含重复路径"));
        }
        let folded = |path: &[u8]| match std::str::from_utf8(path) {
            Ok(text) => text.to_lowercase().into_bytes(),
            Err(_) => path.to_ascii_lowercase(),
        };
        if folded(&pair[0].path) == folded(&pair[1].path) {
            return Err(CommitPreviewError::Invalid("选中集存在大小写碰撞路径"));
        }
    }
    Ok(selections)
}

/// 路径必须以 Git 原始字节进入，但落到本机文件系统前必须逐段确认无逃逸或歧义。
fn safe_path(path: &[u8]) -> Result<PathBuf, CommitPreviewError> {
    if path.is_empty()
        || path.len() > 4096
        || path.contains(&0)
        || path.contains(&b'\\')
        || path.starts_with(b"/")
    {
        return Err(CommitPreviewError::Invalid("路径为空、越界或含歧义字符"));
    }
    let mut result = PathBuf::new();
    for segment in path.split(|byte| *byte == b'/') {
        if segment.is_empty()
            || segment == b"."
            || segment == b".."
            || segment.eq_ignore_ascii_case(b".git")
            || segment.contains(&b':')
            || segment.ends_with(b".")
            || segment.ends_with(b" ")
        {
            return Err(CommitPreviewError::Invalid("路径组件不安全"));
        }
        let stem = segment
            .split(|byte| *byte == b'.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        if matches!(
            stem.as_slice(),
            b"CON" | b"PRN" | b"AUX" | b"NUL" | b"CONIN$" | b"CONOUT$"
        ) || stem.starts_with(b"GIT~")
            || (stem.len() == 4
                && (stem.starts_with(b"COM") || stem.starts_with(b"LPT"))
                && matches!(stem[3], b'1'..=b'9'))
        {
            return Err(CommitPreviewError::Invalid("路径命中保留名称"));
        }
        result.push(
            probe::native_path(segment).map_err(|_| {
                CommitPreviewError::Invalid("非 UTF-8 路径不受当前平台文件系统支持")
            })?,
        );
    }
    if !result
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(CommitPreviewError::Invalid("路径越界"));
    }
    Ok(result)
}

fn parse_index(listed: &[u8]) -> Result<(IndexMap, BTreeSet<Vec<u8>>), CommitPreviewError> {
    let mut entries = BTreeMap::new();
    let mut unmerged = BTreeSet::new();
    for record in listed.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
        let (meta, path) = record
            .iter()
            .position(|byte| *byte == b'\t')
            .map(|at| (&record[..at], &record[at + 1..]))
            .ok_or(CommitPreviewError::Invalid("index 条目缺少路径分隔符"))?;
        let fields = meta.split(|byte| *byte == b' ').collect::<Vec<_>>();
        if fields.len() != 3 {
            return Err(CommitPreviewError::Invalid("index 条目字段数量错误"));
        }
        let mode = ascii(fields[0])?;
        let stage = ascii(fields[2])?;
        let entry = IndexEntry {
            mode,
            oid: oid(fields[1])?,
        };
        if path.is_empty() {
            return Err(CommitPreviewError::Invalid("index 条目路径为空"));
        }
        match stage.as_str() {
            "0" => {
                if entries.insert(path.to_vec(), entry).is_some() {
                    return Err(CommitPreviewError::Invalid("index 含重复 stage-0 条目"));
                }
            }
            "1" | "2" | "3" => {
                unmerged.insert(path.to_vec());
            }
            _ => return Err(CommitPreviewError::Invalid("index 阶段不是 0/1/2/3")),
        }
    }
    Ok((entries, unmerged))
}

fn parse_tree(listed: &[u8]) -> Result<IndexMap, CommitPreviewError> {
    let mut entries = BTreeMap::new();
    for record in listed.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
        let (meta, path) = record
            .iter()
            .position(|byte| *byte == b'\t')
            .map(|at| (&record[..at], &record[at + 1..]))
            .ok_or(CommitPreviewError::Invalid("tree 条目缺少路径分隔符"))?;
        let fields = meta.split(|byte| *byte == b' ').collect::<Vec<_>>();
        if fields.len() != 3 || fields[1] != b"blob" {
            return Err(CommitPreviewError::Invalid("tree 条目不是普通 blob"));
        }
        if path.is_empty() {
            return Err(CommitPreviewError::Invalid("tree 条目路径为空"));
        }
        entries.insert(
            path.to_vec(),
            IndexEntry {
                mode: ascii(fields[0])?,
                oid: oid(fields[2])?,
            },
        );
    }
    Ok(entries)
}

fn parse_tags(listed: &[u8]) -> Result<Vec<(u8, Vec<u8>)>, CommitPreviewError> {
    let mut tagged = Vec::new();
    for record in listed.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
        if record.len() < 3 || record[1] != b' ' {
            return Err(CommitPreviewError::Invalid("ls-files -v 条目格式非法"));
        }
        tagged.push((record[0], record[2..].to_vec()));
    }
    Ok(tagged)
}

fn intent_to_add(status: &StatusSnapshot) -> BTreeSet<Vec<u8>> {
    status
        .entries
        .iter()
        .filter_map(|entry| match entry {
            StatusEntry::Ordinary(change)
                if change.status.index == '.'
                    && change.status.worktree == 'A'
                    && change
                        .oids
                        .iter()
                        .all(|oid| oid.bytes().all(|byte| byte == b'0')) =>
            {
                Some(change.path.as_bytes().to_vec())
            }
            _ => None,
        })
        .collect()
}

async fn attributes(
    runner: &Runner<'_>,
    selections: &[CommitSelection],
) -> Result<BTreeMap<Vec<u8>, BTreeMap<String, String>>, CommitPreviewError> {
    let mut input = Vec::new();
    for selection in selections {
        if selection.source == CommitContentSource::Worktree {
            input.extend_from_slice(&selection.path);
            input.push(0);
        }
    }
    if input.is_empty() {
        return Ok(BTreeMap::new());
    }
    let listed = runner
        .accepted(
            &[
                "check-attr",
                "-z",
                "--stdin",
                "filter",
                "working-tree-encoding",
                "ident",
                "text",
                "eol",
            ],
            Some(&input),
            &[],
        )
        .await?;
    let fields = listed.split(|byte| *byte == 0).collect::<Vec<_>>();
    let mut result = BTreeMap::<Vec<u8>, BTreeMap<String, String>>::new();
    for triple in fields.as_chunks::<3>().0 {
        if triple[2].is_empty() {
            continue;
        }
        let attribute = ascii(triple[1])?;
        let value = ascii(triple[2])?;
        result
            .entry(triple[0].to_vec())
            .or_default()
            .insert(attribute, value);
    }
    Ok(result)
}

/// 返回需要阻断的属性转换；`text`/`eol` 归一化仅在内容含 CRLF 时另行判定。
fn transformation(attributes: &BTreeMap<String, String>) -> Option<CommitBlockerCode> {
    for (name, value) in attributes {
        if value == "unspecified" || value == "unset" {
            continue;
        }
        match name.as_str() {
            "filter" => return Some(CommitBlockerCode::UnsupportedFilter),
            "working-tree-encoding" | "ident" => {
                return Some(CommitBlockerCode::UnsupportedEncoding);
            }
            _ => {}
        }
    }
    None
}

fn normalization_applies(attributes: &BTreeMap<String, String>) -> bool {
    ["text", "eol"].iter().any(|name| {
        attributes
            .get(*name)
            .is_some_and(|value| value != "unspecified" && value != "unset")
    })
}

async fn ignored_paths(
    runner: &Runner<'_>,
    selections: &[CommitSelection],
    tree: &IndexMap,
    index: &IndexMap,
) -> Result<BTreeSet<Vec<u8>>, CommitPreviewError> {
    let mut input = Vec::new();
    for selection in selections {
        if selection.source == CommitContentSource::Worktree
            && !tree.contains_key(&selection.path)
            && !index.contains_key(&selection.path)
        {
            input.extend_from_slice(&selection.path);
            input.push(0);
        }
    }
    if input.is_empty() {
        return Ok(BTreeSet::new());
    }
    let listed = runner
        .accepted(
            &["check-ignore", "--no-index", "-z", "--stdin"],
            Some(&input),
            &[1],
        )
        .await?;
    Ok(listed
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(<[u8]>::to_vec)
        .collect())
}

fn read_worktree(
    root: &Path,
    relative: &Path,
    limit: u64,
) -> Result<WorktreeRead, CommitPreviewError> {
    let target = root.join(relative);
    let metadata = match fs::symlink_metadata(&target) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(WorktreeRead::Absent),
        Err(error) => return Err(error.into()),
    };
    if metadata.file_type().is_symlink() || reparse_point(&metadata) || !metadata.is_file() {
        return Ok(WorktreeRead::Special);
    }
    if metadata.len() > limit {
        return Ok(WorktreeRead::Oversized(metadata.len()));
    }
    let mut bytes = Vec::new();
    fs::File::open(&target)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Ok(WorktreeRead::Oversized(bytes.len() as u64));
    }
    // 读取期间被改写时不能把撕裂内容写进计划摘要。
    let after = fs::symlink_metadata(&target)?;
    if after.len() != bytes.len() as u64 {
        return Err(CommitPreviewError::Drift);
    }
    let executable = executable(&metadata);
    Ok(WorktreeRead::Regular { bytes, executable })
}

#[cfg(unix)]
fn executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_metadata: &fs::Metadata) -> bool {
    false
}

#[cfg(windows)]
fn reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

fn change_kind(head: Option<&IndexEntry>, planned: Option<&CommitTreeEntry>) -> CommitChangeKind {
    match (head, planned) {
        (None, None) => CommitChangeKind::Unsupported,
        (None, Some(_)) => CommitChangeKind::Added,
        (Some(_), None) => CommitChangeKind::Deleted,
        (Some(head), Some(planned)) => {
            if !supported_mode(&head.mode) || !supported_mode(&planned.mode) {
                CommitChangeKind::Unsupported
            } else if head.mode != planned.mode {
                CommitChangeKind::TypeChanged
            } else if head.oid != planned.blob_oid {
                CommitChangeKind::Modified
            } else {
                CommitChangeKind::Unchanged
            }
        }
    }
}

fn supported_mode(mode: &str) -> bool {
    matches!(mode, "100644" | "100755")
}

fn count(previews: &[CommitPathPreview], kind: CommitChangeKind) -> usize {
    previews
        .iter()
        .filter(|preview| preview.change == kind)
        .count()
}

/// 选中的「删除」与「新增」在内容 blob 相同时成对确认为重命名。
fn pair_renames(previews: &mut [CommitPathPreview]) -> Vec<CommitRenamePreview> {
    let mut deleted: Vec<(Vec<u8>, String)> = previews
        .iter()
        .filter(|preview| preview.change == CommitChangeKind::Deleted)
        .filter_map(|preview| {
            preview
                .head_before
                .as_ref()
                .map(|entry| (preview.path.clone(), entry.blob_oid.clone()))
        })
        .collect();
    deleted.sort();
    let added = previews
        .iter()
        .enumerate()
        .filter(|(_, preview)| preview.change == CommitChangeKind::Added)
        .filter_map(|(index, preview)| {
            preview
                .planned
                .as_ref()
                .map(|entry| (index, preview.path.clone(), entry.blob_oid.clone()))
        })
        .collect::<Vec<_>>();
    let mut renames = Vec::new();
    for (index, to, blob) in added {
        let Some(position) = deleted.iter().position(|(_, candidate)| *candidate == blob) else {
            continue;
        };
        let (from, blob) = deleted.remove(position);
        previews[index].rename_peer = Some(from.clone());
        if let Some(peer) = previews.iter_mut().find(|preview| preview.path == from) {
            peer.rename_peer = Some(to.clone());
        }
        renames.push(CommitRenamePreview {
            from,
            to,
            blob_oid: blob,
        });
    }
    renames.sort_by(|left, right| left.from.cmp(&right.from));
    renames
}

/// 未选中却已暂存的内容：本次提交不包含，提交后仍保留在主 index。
fn staged_leftovers(
    index: &IndexMap,
    tree: &IndexMap,
    selections: &[CommitSelection],
) -> Vec<CommitStagedLeftover> {
    let selected = selections
        .iter()
        .map(|selection| selection.path.as_slice())
        .collect::<BTreeSet<&[u8]>>();
    let mut leftovers = Vec::new();
    for (path, entry) in index {
        if selected.contains(path.as_slice()) {
            continue;
        }
        let head = tree.get(path);
        let change = match head {
            None => CommitStagedChange::Added,
            Some(head) if head.mode != entry.mode => CommitStagedChange::ModeChanged,
            Some(head) if head.oid != entry.oid => CommitStagedChange::Modified,
            Some(_) => continue,
        };
        leftovers.push(CommitStagedLeftover {
            path: path.clone(),
            change,
            staged: Some(CommitTreeEntry {
                mode: entry.mode.clone(),
                blob_oid: entry.oid.clone(),
            }),
            head: head.map(|entry| CommitTreeEntry {
                mode: entry.mode.clone(),
                blob_oid: entry.oid.clone(),
            }),
        });
    }
    for (path, head) in tree {
        if selected.contains(path.as_slice()) || index.contains_key(path) {
            continue;
        }
        leftovers.push(CommitStagedLeftover {
            path: path.clone(),
            change: CommitStagedChange::Deleted,
            staged: None,
            head: Some(CommitTreeEntry {
                mode: head.mode.clone(),
                blob_oid: head.oid.clone(),
            }),
        });
    }
    leftovers.sort_by(|left, right| left.path.cmp(&right.path));
    leftovers
}

fn index_sync(
    index: &IndexMap,
    previews: &[CommitPathPreview],
    base_index_digest: Option<String>,
    leftovers: &[CommitStagedLeftover],
) -> CommitIndexSyncPlan {
    let mut base = BTreeMap::new();
    for (path, entry) in index {
        base.insert(
            path.clone(),
            CommitTreeEntry {
                mode: entry.mode.clone(),
                blob_oid: entry.oid.clone(),
            },
        );
    }
    let mut resulting = base.clone();
    let mut updates = Vec::new();
    let mut retained_selected = Vec::new();
    for preview in previews {
        if preview.change == CommitChangeKind::Unsupported {
            continue;
        }
        match (&preview.planned, preview.change) {
            (Some(planned), _) => {
                resulting.insert(preview.path.clone(), planned.clone());
            }
            (None, CommitChangeKind::Deleted) => {
                resulting.remove(&preview.path);
            }
            (None, _) => {}
        }
        if preview.index_action == CommitIndexAction::Retain {
            retained_selected.push(preview.path.clone());
        } else {
            updates.push(CommitIndexUpdate {
                path: preview.path.clone(),
                staged_before: preview.staged_before.clone(),
                planned_after: preview.planned.clone(),
            });
        }
    }
    let retained_staged = leftovers
        .iter()
        .map(|leftover| leftover.path.clone())
        .collect();
    CommitIndexSyncPlan {
        base_index_digest,
        base_entries_digest: entries_digest(&base),
        resulting_entries_digest: entries_digest(&resulting),
        updates,
        retained_selected,
        retained_staged,
    }
}

fn entries_digest(entries: &BTreeMap<Vec<u8>, CommitTreeEntry>) -> String {
    let mut bytes = Vec::with_capacity(entries.len() * 96);
    bytes.extend_from_slice(b"SOXU-COMMIT-INDEX\0");
    bytes.extend_from_slice(&(entries.len() as u64).to_be_bytes());
    for (path, entry) in entries {
        push_field(&mut bytes, path);
        push_field(&mut bytes, entry.mode.as_bytes());
        push_field(&mut bytes, entry.blob_oid.as_bytes());
    }
    hex(&Sha256::digest(&bytes))
}

async fn worktree_value(
    runner: &Runner<'_>,
    enabled: bool,
    key: &str,
) -> Result<Option<Vec<u8>>, CommitPreviewError> {
    if enabled {
        runner.value("--worktree", key).await
    } else {
        Ok(None)
    }
}

fn prefer_worktree(worktree: Option<Vec<u8>>, local: Option<Vec<u8>>) -> Option<Vec<u8>> {
    worktree.or(local)
}

async fn hooks_summary(
    runner: &Runner<'_>,
    snapshot: &RepositorySnapshot,
) -> Result<CommitHooksSummary, CommitPreviewError> {
    let worktree_config = runner
        .boolean("--local", "extensions.worktreeConfig")
        .await?;
    let hooks_path_worktree = worktree_value(runner, worktree_config, "core.hooksPath").await?;
    let hooks_path_local = runner.value("--local", "core.hooksPath").await?;
    let configured = prefer_worktree(hooks_path_worktree.clone(), hooks_path_local);
    let (hooks_path, hooks_path_source) = match configured {
        Some(value) if !value.is_empty() => {
            let path = probe::native_path(&value)
                .map_err(|_| CommitPreviewError::Invalid("core.hooksPath 编码无效"))?;
            let source = if hooks_path_worktree.is_some() {
                CommitConfigSource::Worktree
            } else {
                CommitConfigSource::Local
            };
            let resolved = if path.is_absolute() {
                path
            } else {
                snapshot.root.join(path)
            };
            (resolved, source)
        }
        _ => (
            snapshot.common_dir.join("hooks"),
            CommitConfigSource::Default,
        ),
    };

    let mut hooks = Vec::with_capacity(HOOK_NAMES.len());
    for name in HOOK_NAMES {
        let candidate = hooks_path.join(name);
        let present = candidate.is_file();
        let hook_executable = present && executable_file(&candidate);
        hooks.push(CommitHookPresence {
            name: name.to_owned(),
            present,
            executable: hook_executable,
        });
    }
    let requires_hooks_adapter = hooks.iter().any(|hook| hook.present);

    let gpg_sign_worktree = worktree_value(runner, worktree_config, "commit.gpgSign").await?;
    let signing_required = match &gpg_sign_worktree {
        Some(_) => runner.boolean("--worktree", "commit.gpgSign").await?,
        None => runner.boolean("--local", "commit.gpgSign").await?,
    };
    let format = prefer_worktree(
        worktree_value(runner, worktree_config, "gpg.format").await?,
        runner.value("--local", "gpg.format").await?,
    );
    let signing_key_configured = prefer_worktree(
        worktree_value(runner, worktree_config, "user.signingKey").await?,
        runner.value("--local", "user.signingKey").await?,
    )
    .is_some();
    let signer_configured = prefer_worktree(
        worktree_value(runner, worktree_config, "gpg.program").await?,
        runner.value("--local", "gpg.program").await?,
    )
    .is_some();

    Ok(CommitHooksSummary {
        hooks_path,
        hooks_path_source,
        hooks,
        signing: CommitSigningSummary {
            required: signing_required,
            format: format.map(|value| String::from_utf8_lossy(&value).into_owned()),
            signing_key_configured,
            signer_configured,
        },
        // 首版没有受审定的 hooks 适配器。
        adapter_available: false,
        requires_hooks_adapter,
        global_config_consulted: false,
        system_config_consulted: false,
        complete: false,
    })
}

fn executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        // Windows 不保留执行位；文件存在即被视为可执行。
        path.is_file()
    }
}

fn hooks_digest(hooks: &CommitHooksSummary) -> String {
    let mut bytes = Vec::with_capacity(1024);
    bytes.extend_from_slice(HOOKS_MAGIC);
    push_field(&mut bytes, hooks.hooks_path.as_os_str().as_encoded_bytes());
    bytes.push(source_rank(hooks.hooks_path_source));
    bytes.push(u8::from(hooks.adapter_available));
    bytes.push(u8::from(hooks.requires_hooks_adapter));
    bytes.push(u8::from(hooks.global_config_consulted));
    bytes.push(u8::from(hooks.system_config_consulted));
    bytes.push(u8::from(hooks.complete));
    for hook in &hooks.hooks {
        push_field(&mut bytes, hook.name.as_bytes());
        bytes.push(u8::from(hook.present));
        bytes.push(u8::from(hook.executable));
    }
    bytes.push(u8::from(hooks.signing.required));
    push_optional(
        &mut bytes,
        hooks.signing.format.as_deref().map(str::as_bytes),
    );
    bytes.push(u8::from(hooks.signing.signing_key_configured));
    bytes.push(u8::from(hooks.signing.signer_configured));
    hex(&Sha256::digest(&bytes))
}

fn source_rank(source: CommitConfigSource) -> u8 {
    match source {
        CommitConfigSource::Worktree => 0,
        CommitConfigSource::Local => 1,
        CommitConfigSource::Default => 2,
    }
}

fn blocker_rank(code: CommitBlockerCode) -> u8 {
    match code {
        CommitBlockerCode::DetachedHead => 0,
        CommitBlockerCode::UnbornHead => 1,
        CommitBlockerCode::OperationInProgress => 2,
        CommitBlockerCode::UnmergedIndex => 3,
        CommitBlockerCode::IntentToAdd => 4,
        CommitBlockerCode::SkipWorktree => 5,
        CommitBlockerCode::AssumeUnchanged => 6,
        CommitBlockerCode::SparseIndex => 7,
        CommitBlockerCode::SplitIndex => 8,
        CommitBlockerCode::PathMissing => 9,
        CommitBlockerCode::PathNotStaged => 10,
        CommitBlockerCode::TypeConflict => 11,
        CommitBlockerCode::UnsupportedFileType => 12,
        CommitBlockerCode::UnsupportedFilter => 13,
        CommitBlockerCode::UnsupportedEncoding => 14,
        CommitBlockerCode::UnsupportedNormalization => 15,
        CommitBlockerCode::SensitivePath => 16,
        CommitBlockerCode::SensitiveContent => 17,
        CommitBlockerCode::BinaryNotAuthorized => 18,
        CommitBlockerCode::FileBudget => 19,
        CommitBlockerCode::TotalBudget => 20,
    }
}

fn ascii(value: &[u8]) -> Result<String, CommitPreviewError> {
    if !value.is_ascii() {
        return Err(CommitPreviewError::Invalid("Git 元数据不是 ASCII"));
    }
    std::str::from_utf8(value)
        .map(str::to_owned)
        .map_err(|_| CommitPreviewError::Invalid("Git 元数据编码错误"))
}

fn oid(bytes: &[u8]) -> Result<String, CommitPreviewError> {
    let value = strip_newline(bytes).unwrap_or(bytes);
    if !matches!(value.len(), 40 | 64) || !value.iter().all(u8::is_ascii_hexdigit) {
        return Err(CommitPreviewError::Invalid("无效的完整 OID"));
    }
    ascii(value)
}

fn sensitive_path(path: &[u8]) -> bool {
    path.split(|byte| *byte == b'/').any(|component| {
        let component = component.to_ascii_lowercase();
        component == b".env"
            || (component.starts_with(b".env.") && component != b".env.example")
            || matches!(
                component.as_slice(),
                b".ssh"
                    | b".aws"
                    | b".gnupg"
                    | b".azure"
                    | b".kube"
                    | b".git-credentials"
                    | b".netrc"
                    | b"id_rsa"
                    | b"id_ed25519"
                    | b"credentials"
                    | b"redact.key"
                    | b"local-credential"
                    | b"daemon-keypair.json"
            )
            || component.ends_with(b".p12")
            || component.ends_with(b".pfx")
            || component.ends_with(b".key")
    })
}

fn sensitive_content(bytes: &[u8]) -> bool {
    let lower = bytes.iter().map(u8::to_ascii_lowercase).collect::<Vec<_>>();
    [
        b"private key-----".as_slice(),
        b"aws_secret_access_key",
        b"api_key=",
        b"api_key:",
        b"apikey=",
        b"access_token=",
        b"password=",
        b"authorization: bearer",
        b"ghp_",
        b"github_pat_",
        b"sk-proj-",
        b"akia",
    ]
    .iter()
    .any(|pattern| {
        lower
            .windows(pattern.len())
            .any(|window| window == *pattern)
    })
}

fn binary(bytes: &[u8]) -> bool {
    bytes.contains(&0) || std::str::from_utf8(bytes).is_err()
}

fn operation_id() -> String {
    let seed = (
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id(),
        RandomState::new().hash_one(std::thread::current().id()),
    );
    format!(
        "{:016x}{:016x}",
        RandomState::new().hash_one(seed),
        RandomState::new().hash_one(seed)
    )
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

fn push_entry(out: &mut Vec<u8>, entry: Option<&CommitTreeEntry>) {
    match entry {
        None => out.push(0),
        Some(entry) => {
            out.push(1);
            push_field(out, entry.mode.as_bytes());
            push_field(out, entry.blob_oid.as_bytes());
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

/// 计划摘要绑定父 OID、目标 ref、选中路径与内容摘要、未选中暂存内容、
/// 主 index 摘要与同步计划、策略版本以及 hooks/签名摘要。
///
/// 摘要不包含 `operation_id` 与 `created_at`，因此可由当前观察值独立复算：
/// 改 HEAD、改主 index、换选中集、改工作树内容、改策略或改 hooks/签名配置
/// 都会使旧摘要失效。
#[must_use]
pub fn commit_plan_digest(plan: &CommitPlanPreview) -> String {
    digest_plan(plan)
}

fn digest_plan(plan: &CommitPlanPreview) -> String {
    let mut bytes = Vec::with_capacity(8192);
    bytes.extend_from_slice(PLAN_MAGIC);
    push_field(&mut bytes, &plan.schema_version.to_be_bytes());
    push_field(&mut bytes, plan.bindings.policy_version.as_bytes());
    push_optional(&mut bytes, plan.parent_oid.as_deref().map(str::as_bytes));
    push_optional(&mut bytes, plan.target_ref.as_deref());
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
    push_optional(&mut bytes, bindings.head_ref.as_deref());
    push_optional(&mut bytes, bindings.head_oid.as_deref().map(str::as_bytes));
    push_optional(
        &mut bytes,
        bindings.index_digest.as_deref().map(str::as_bytes),
    );
    push_field(&mut bytes, bindings.configuration_digest.as_bytes());
    push_field(&mut bytes, bindings.hooks_digest.as_bytes());
    push_field(&mut bytes, bindings.platform.as_bytes());
    for preview in &plan.selections {
        push_field(&mut bytes, &preview.path);
        bytes.push(source_rank_preview(preview.source));
        bytes.push(change_rank(preview.change));
        push_entry(&mut bytes, preview.planned.as_ref());
        push_entry(&mut bytes, preview.head_before.as_ref());
        let planned_bytes = preview.planned_bytes.map(u64::to_be_bytes);
        push_optional(
            &mut bytes,
            planned_bytes.as_ref().map(|value| value.as_slice()),
        );
        push_entry(&mut bytes, preview.staged_before.as_ref());
        bytes.push(index_action_rank(preview.index_action));
        for risk in &preview.risks {
            bytes.push(risk_rank(*risk));
        }
        bytes.push(0xff);
        push_optional(&mut bytes, preview.rename_peer.as_deref());
    }
    for rename in &plan.renames {
        push_field(&mut bytes, &rename.from);
        push_field(&mut bytes, &rename.to);
        push_field(&mut bytes, rename.blob_oid.as_bytes());
    }
    for leftover in &plan.staged_leftovers {
        push_field(&mut bytes, &leftover.path);
        bytes.push(staged_change_rank(leftover.change));
        push_entry(&mut bytes, leftover.staged.as_ref());
        push_entry(&mut bytes, leftover.head.as_ref());
    }
    for blocker in &plan.blockers {
        bytes.push(blocker_rank(blocker.code));
        push_optional(&mut bytes, blocker.path.as_deref());
    }
    let sync = &plan.index_sync;
    push_optional(
        &mut bytes,
        sync.base_index_digest.as_deref().map(str::as_bytes),
    );
    push_field(&mut bytes, sync.base_entries_digest.as_bytes());
    push_field(&mut bytes, sync.resulting_entries_digest.as_bytes());
    for update in &sync.updates {
        push_field(&mut bytes, &update.path);
        push_entry(&mut bytes, update.staged_before.as_ref());
        push_entry(&mut bytes, update.planned_after.as_ref());
    }
    for path in &sync.retained_selected {
        bytes.push(b's');
        push_field(&mut bytes, path);
    }
    for path in &sync.retained_staged {
        bytes.push(b't');
        push_field(&mut bytes, path);
    }
    push_field(&mut bytes, &plan.totals.planned_bytes.to_be_bytes());
    push_field(
        &mut bytes,
        &(plan.totals.unselected_staged as u64).to_be_bytes(),
    );
    hex(&Sha256::digest(&bytes))
}

fn source_rank_preview(source: CommitContentSource) -> u8 {
    match source {
        CommitContentSource::Worktree => 0,
        CommitContentSource::Staged => 1,
    }
}

fn change_rank(change: CommitChangeKind) -> u8 {
    match change {
        CommitChangeKind::Added => 0,
        CommitChangeKind::Modified => 1,
        CommitChangeKind::Deleted => 2,
        CommitChangeKind::TypeChanged => 3,
        CommitChangeKind::Unchanged => 4,
        CommitChangeKind::Unsupported => 5,
    }
}

fn staged_change_rank(change: CommitStagedChange) -> u8 {
    match change {
        CommitStagedChange::Added => 0,
        CommitStagedChange::Modified => 1,
        CommitStagedChange::Deleted => 2,
        CommitStagedChange::ModeChanged => 3,
    }
}

fn index_action_rank(action: CommitIndexAction) -> u8 {
    match action {
        CommitIndexAction::Retain => 0,
        CommitIndexAction::Add => 1,
        CommitIndexAction::Replace => 2,
        CommitIndexAction::Remove => 3,
    }
}

fn risk_rank(risk: CommitRisk) -> u8 {
    match risk {
        CommitRisk::Binary => 0,
        CommitRisk::SensitivePath => 1,
        CommitRisk::SensitiveContent => 2,
        CommitRisk::LargeFile => 3,
        CommitRisk::IgnoredPath => 4,
    }
}
