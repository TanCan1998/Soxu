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
//! 预检严格只读：不写 ref、不改主 index、不动 HEAD、不创建 Git 对象。允许的 Git 命令
//! 只有 `rev-parse`、`symbolic-ref`、`config`、`ls-files`、`ls-tree`、
//! `hash-object --stdin`（不带 `-w`）、`cat-file`、`check-attr` 与 `check-ignore`；
//! `GIT_OPTIONAL_LOCKS=0`、`--no-optional-locks`、`core.fsmonitor=false` 由
//! [`GitProbe`] 的命令底座统一注入。
//!
//! 隔离构树（C2）由 [`GitProbe::build_commit_tree`] 提供：在应用状态目录下随机独占
//! 创建私有 index 与私有对象库，从固定父树 `H` 出发只写入授权路径，`write-tree` 得到
//! `C` 后按树级不变量逐 entry 复核，再产出主 index 后继 `I'` 的影子模型。构树全程不写
//! ref、不动主 index、不改工作树；私有 index 与临时对象在成功或失败后都清理。
//!
//! 发布（C3）由 [`GitProbe::publish_commit`] 提供：先 fail-closed 拒绝存在的 hooks 与
//! 签名要求，在真实对象库中重建选中树 `C` 并生成提交 `H'`，把 `H`、`H'` 与 `I'` 摘要
//! 持久化为 `PublishReady` Intent，再独占原生 `index.lock`、复核全部观察值后用
//! `update-ref <ref> H' H` 做 CAS。CAS 成功后把 `I'` 原子安装为主 index；安装失败返回
//! [`CommitPublishError::PartialNeedsRecovery`] 并保留 Intent 与备份，**不回滚已发布的
//! ref**。CAS 失败与任何前置拒绝都不改动 ref 与主 index。

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::hash::BuildHasher;
use std::io::{self, Read, Write};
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
/// 私有 index 构树：逐 entry 树摘要域与影子 index 摘要域。
const TREE_MAGIC: &[u8] = b"SOXU-COMMIT-TREE\0";
const TREE_INDEX_MAGIC: &[u8] = b"SOXU-COMMIT-INDEX-SHADOW\0";
const TREE_SCHEMA_VERSION: u32 = 1;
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
    /// 应用状态目录（绝对路径）：私有 index、临时对象与发布 Intent 在此随机独占创建。
    ///
    /// 构树必须显式指定，不做隐式回退；该路径是机器本地位置，不进入
    /// [`CommitPolicy::fingerprint`]，因此计划摘要不绑定具体目录。
    pub state_directory: PathBuf,
    /// 仅用于故障注入测试的发布阶段强制失败点。
    ///
    /// 不进入 [`CommitPolicy::fingerprint`]，因此不影响计划摘要：同一个策略指纹下
    /// 注入与否只改变发布路径的可观测失败阶段，不改变任何已批准内容。
    pub fault: CommitPublishFault,
    /// 宿主持久化终态之后才释放成功发布的恢复产物。
    pub retain_completed_intent: bool,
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
            state_directory: PathBuf::new(),
            fault: CommitPublishFault::None,
            retain_completed_intent: false,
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

// ---------------------------------------------------------------------------
// C2：私有选中树
// ---------------------------------------------------------------------------

/// 一段条目集合的验证证据：条数、逐 entry 摘要与是否逐条核对通过。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitTreeScope {
    pub entries: usize,
    pub digest: String,
    pub verified: bool,
}

/// `S` 内单个路径：批准内容与树中实际条目逐条对照；删除时两侧同为 `None`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitSelectedTreeEntry {
    pub path: Vec<u8>,
    pub expected: Option<CommitTreeEntry>,
    pub actual: Option<CommitTreeEntry>,
    pub verified: bool,
}

/// 重命名在树上的成对确认：源路径在 `C` 中消失，目标路径以同一 blob 出现。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitRenameConfirmation {
    pub from: Vec<u8>,
    pub to: Vec<u8>,
    pub blob_oid: String,
    pub source_removed: bool,
    pub target_added: bool,
}

/// `I'` 相对主 index `I` 的逐条差异；只覆盖 `S` 内实际变化的路径。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitIndexEntryChange {
    pub path: Vec<u8>,
    pub before: Option<CommitTreeEntry>,
    pub after: Option<CommitTreeEntry>,
}

/// 主 index 后继 `I'` 的影子模型：不落盘，只给出摘要与逐条差异。
///
/// `I'` 从原 `I` 复制：`S` 内换成 `C` 的 entry，`S` 外保留原暂存条目与其受支持标志
/// （`ls-files -v` 可见的 assume-unchanged / skip-worktree 等标记）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitIndexSuccessor {
    pub base_index_digest: Option<String>,
    pub base_entries_digest: String,
    pub entries_digest: String,
    pub changes: Vec<CommitIndexEntryChange>,
    /// `S` 外：`I'` 与 `I` 的暂存条目和标志逐条相同。
    pub unselected_index: CommitTreeScope,
}

/// 私有 index 构树的只读结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitTreePreview {
    pub schema_version: u32,
    pub operation_id: String,
    pub plan_digest: String,
    pub parent_oid: String,
    /// `H`：固定父提交的树。
    pub parent_tree_oid: String,
    /// `C`：私有对象库中的选中树；返回时临时对象已被清理，OID 只用于本次观测。
    pub tree_oid: String,
    pub tree_digest: String,
    pub parent_tree_digest: String,
    /// `S` 外：`C` 与 `H` 逐 entry 相等。
    pub unselected_tree: CommitTreeScope,
    /// `S` 内：`C` 等于批准内容。
    pub selected: Vec<CommitSelectedTreeEntry>,
    pub renames: Vec<CommitRenameConfirmation>,
    pub index_successor: CommitIndexSuccessor,
    /// 私有 index 与临时对象已在返回前清理。
    pub private_state_cleaned: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, thiserror::Error)]
pub enum CommitTreeError {
    #[error("提交选中树请求无效：{0}")]
    Invalid(&'static str),
    #[error("提交选中树超出构树预算：{0}")]
    Budget(&'static str),
    #[error(transparent)]
    Preview(#[from] CommitPreviewError),
    #[error("计划摘要与当前观察值不一致：旧批准已失效")]
    DigestMismatch,
    #[error("构树过程中观察值发生漂移，私有 index 已丢弃")]
    Drift,
    #[error("树级不变量不成立：{0}")]
    Invariant(&'static str),
    #[error("提交选中树构树超时，私有 index 已丢弃")]
    Timeout,
    #[error("Git 返回的数据不可信：{0}")]
    Output(&'static str),
    #[error("Git 退出码 {code:?}: {stderr:?}")]
    Git { code: Option<i32>, stderr: Vec<u8> },
    #[error(transparent)]
    Probe(#[from] GitError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl GitProbe {
    /// 在私有 index 中从固定父树 `H` 构造选中树 `C`，返回树级不变量证据与 `I'` 影子。
    ///
    /// # 步骤
    ///
    /// 1. 复算预检并对比 [`commit_plan_digest`]：HEAD、目标 ref、主 index、选中内容、策略与
    ///    hooks/签名摘要任一漂移都使旧批准失效。
    /// 2. 在应用状态目录下随机独占创建私有 index 与私有对象库；私有 index 由 `H` 初始化，
    ///    只写入授权路径的最终版本，删除也只作用于授权路径。
    /// 3. `write-tree` 得到 `C` 后逐 entry 复核：`S` 外与 `H` 完全相等，`S` 内等于批准内容，
    ///    重命名按源删/目标增成对确认。
    /// 4. 影子构造主 index 后继 `I'`：`S` 内取 `C` 的 entry，`S` 外保留原暂存与受支持标志，
    ///    返回摘要与逐条差异。
    /// 5. 无论成功或失败都清理私有 index 与临时对象；不写 ref、不改主 index、不建用户分支、
    ///    不动工作树，也不调用任何常规提交 hooks。
    pub async fn build_commit_tree(
        &self,
        directory: impl AsRef<Path>,
        plan: &CommitPlanPreview,
        policy: &CommitPolicy,
    ) -> Result<CommitTreePreview, CommitTreeError> {
        let directory = directory.as_ref();
        if !directory.is_absolute() {
            return Err(CommitTreeError::Invalid("构树入口必须是绝对路径"));
        }
        let root = directory.canonicalize()?;
        if !root.is_dir() {
            return Err(CommitTreeError::Invalid("构树入口必须是工作树根目录"));
        }
        validate_policy(policy)?;
        if !plan.executable() {
            return Err(CommitTreeError::Preview(CommitPreviewError::Blocked(
                Box::new(plan.clone()),
            )));
        }
        if !plan.digest_is_current() {
            return Err(CommitTreeError::DigestMismatch);
        }
        if plan.parent_oid.is_none() || plan.target_ref.is_none() {
            return Err(CommitTreeError::Invalid("计划缺少固定的父提交或目标 ref"));
        }
        let state = commit_state_directory(policy, &root, &plan.bindings)?;
        // 复算预检：任一观察值漂移都会改变摘要，因此不必信任调用方持有的旧计划内容。
        let request = CommitPreviewRequest::new(
            plan.selections
                .iter()
                .map(|selection| CommitSelection {
                    path: selection.path.clone(),
                    source: selection.source,
                })
                .collect(),
        );
        let approved = self.preview_commit(&root, &request, policy).await?;
        verify_commit_plan(plan, &approved)?;
        let snapshot = self.probe(&root).await?;
        if snapshot.root != root {
            return Err(CommitTreeError::Invalid("构树入口必须是工作树根目录"));
        }
        if let HeadState::Attached { oid, .. } = &snapshot.head
            && Some(oid.as_str()) == plan.parent_oid.as_deref()
        {
        } else {
            return Err(CommitTreeError::Drift);
        }
        let main = Runner {
            probe: self,
            root: &root,
            deadline: Instant::now() + policy.total_timeout,
            max_output: policy.max_output_bytes,
            timeout: policy.command_timeout,
        };
        let objects = main.git_path("objects").await?;
        let private = CommitPrivate::create(
            &state,
            &root,
            &approved.bindings.git_dir,
            &approved.bindings.common_dir,
            &objects,
        )?;
        let result = build_selected_tree(&main, &private, &approved, plan, policy).await;
        // 无论成功或失败都清理私有 index 与临时对象；清理失败不掩盖原始错误。
        let cleanup = private.cleanup();
        let mut preview = result?;
        cleanup?;
        preview.private_state_cleaned = true;
        Ok(preview)
    }
}

/// 私有 index 与私有对象库：随机独占创建在应用状态目录下，返回前整体删除。
struct CommitPrivate {
    path: PathBuf,
    index: PathBuf,
    objects: PathBuf,
    alternates: OsString,
}

impl CommitPrivate {
    fn create(
        state: &Path,
        root: &Path,
        git_dir: &Path,
        common_dir: &Path,
        objects: &Path,
    ) -> Result<Self, CommitTreeError> {
        for directory in [root, git_dir, common_dir] {
            if state_conflicts(state, directory) {
                return Err(CommitTreeError::Invalid(
                    "应用状态目录不能位于工作树或 Git 元数据内",
                ));
            }
        }
        let path = state.join(format!("commit-tree-{}", operation_id()));
        // 随机名独占创建：同名目录已存在时失败，而不是复用一个来历不明的 index。
        fs::create_dir(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        }
        let objects_dir = path.join("objects");
        if let Err(error) = fs::create_dir(&objects_dir) {
            let _ = remove_private(&path);
            return Err(error.into());
        }
        let alternates = match alternate_objects(objects) {
            Ok(alternates) => alternates,
            Err(error) => {
                let _ = remove_private(&path);
                return Err(error);
            }
        };
        Ok(Self {
            index: path.join("index"),
            objects: objects_dir,
            alternates,
            path,
        })
    }

    fn cleanup(&self) -> io::Result<()> {
        remove_private(&self.path)
    }
}

impl Drop for CommitPrivate {
    fn drop(&mut self) {
        // 显式清理失败或提前返回时仍要移除私有 index 与临时对象。
        let _ = remove_private(&self.path);
    }
}

/// 只作用于私有 index 与私有对象库的 Git 命令：主 index 与真实对象库都不参与写入。
struct TreeRunner<'a> {
    probe: &'a GitProbe,
    root: &'a Path,
    index: &'a Path,
    objects: &'a Path,
    alternates: &'a OsStr,
    deadline: Instant,
    max_output: u64,
    timeout: Duration,
}

impl TreeRunner<'_> {
    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, CommitTreeError> {
        self.run_input(args, None).await
    }

    async fn run_input(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, CommitTreeError> {
        let output = self.output(args, input).await?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(CommitTreeError::Git {
                code: output.status.code(),
                stderr: output.stderr,
            })
        }
    }

    async fn write_blob(&self, bytes: &[u8]) -> Result<Vec<u8>, CommitTreeError> {
        self.run_input(&["hash-object", "-w", "--stdin"], Some(bytes))
            .await
    }

    async fn output(&self, args: &[&str], input: Option<&[u8]>) -> Result<Output, CommitTreeError> {
        let remaining = self
            .deadline
            .checked_duration_since(Instant::now())
            .ok_or(CommitTreeError::Timeout)?;
        // Windows 的 `\\?\` verbatim 前缀不能可靠交给 Git 做 index/objects 路径。
        #[cfg(windows)]
        let index = crate::worktree_lifecycle::native_command_path(self.index)
            .map_err(|_| CommitTreeError::Invalid("私有 index 路径无法无损传给 Git"))?;
        #[cfg(not(windows))]
        let index = self.index;
        #[cfg(windows)]
        let objects = crate::worktree_lifecycle::native_command_path(self.objects)
            .map_err(|_| CommitTreeError::Invalid("私有对象目录无法无损传给 Git"))?;
        #[cfg(not(windows))]
        let objects = self.objects.to_path_buf();
        // 同一个私有对象库同时用作主对象目录与 quarantine 目录；
        // 两条 `.env` 各自拿走一个所有值，避免 Windows/Unix 的借用差异触发 Clippy。
        let quarantine = objects.clone();
        let mut command = self.probe.command(self.root);
        command
            .env("GIT_INDEX_FILE", index)
            .env("GIT_OBJECT_DIRECTORY", objects)
            // 真实对象库只作为只读 alternate 参与查询；新对象一律写进私有对象库。
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", self.alternates)
            // 与参考实现一致：临时对象库不得因 filter/hooks 发布依赖它的 ref。
            .env("GIT_QUARANTINE_PATH", quarantine)
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .env("GIT_PAGER", "cat")
            .env("GIT_EXTERNAL_DIFF", "")
            .args([
                "-c",
                "core.splitIndex=false",
                "-c",
                "index.sparse=false",
                "-c",
                "core.sparseCheckout=false",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.untrackedCache=false",
                "-c",
                "core.ignoreStat=false",
                "-c",
                "gc.auto=0",
                "-c",
                "maintenance.auto=false",
                "-c",
                "core.hooksPath=",
            ])
            .args(args)
            .stdin(Stdio::piped());
        let mut child = command.spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or(CommitTreeError::Invalid("缺少 stdin 管道"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or(CommitTreeError::Invalid("缺少 stdout 管道"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or(CommitTreeError::Invalid("缺少 stderr 管道"))?;
        let result = tokio::time::timeout(remaining.min(self.timeout), async {
            let write = async {
                if let Some(bytes) = input {
                    stdin.write_all(bytes).await?;
                }
                stdin.shutdown().await?;
                drop(stdin);
                Ok::<(), CommitTreeError>(())
            };
            let (_, stdout, stderr, status) = tokio::try_join!(
                write,
                tree_bounded(stdout, self.max_output),
                tree_bounded(stderr, self.max_output.min(65536)),
                async { child.wait().await.map_err(CommitTreeError::from) }
            )?;
            Ok::<Output, CommitTreeError>(Output {
                status,
                stdout,
                stderr,
            })
        })
        .await
        .unwrap_or(Err(CommitTreeError::Timeout));
        if result.is_err() {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        result
    }
}

async fn tree_bounded(
    reader: impl AsyncRead + Unpin,
    limit: u64,
) -> Result<Vec<u8>, CommitTreeError> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 > limit {
        return Err(CommitTreeError::Budget("Git 输出超出构树预算"));
    }
    Ok(bytes)
}

async fn build_selected_tree(
    main: &Runner<'_>,
    private: &CommitPrivate,
    approved: &CommitPlanPreview,
    plan: &CommitPlanPreview,
    policy: &CommitPolicy,
) -> Result<CommitTreePreview, CommitTreeError> {
    let root = main.root;
    let parent = plan
        .parent_oid
        .clone()
        .ok_or(CommitTreeError::Invalid("计划缺少固定的父提交"))?;
    let parent_tree_ref = format!("{parent}^{{tree}}");
    let parent_tree = oid(&main
        .run(&["rev-parse", "--verify", &parent_tree_ref])
        .await?)
    .map_err(CommitTreeError::Preview)?;
    let runner = TreeRunner {
        probe: main.probe,
        root,
        index: &private.index,
        objects: &private.objects,
        alternates: private.alternates.as_os_str(),
        deadline: main.deadline,
        max_output: main.max_output,
        timeout: main.timeout,
    };
    runner.run(&["read-tree", &parent_tree]).await?;

    // 只写入授权路径：新增/修改取批准内容，删除只作用于被授权的路径。
    let zeros = "0".repeat(parent_tree.len());
    let mut records = Vec::new();
    let mut selected_bytes = 0_u64;
    for selection in &approved.selections {
        if Instant::now() >= main.deadline {
            return Err(CommitTreeError::Timeout);
        }
        let relative = safe_path(&selection.path)?;
        match (&selection.planned, selection.change) {
            (Some(entry), _) => {
                if selection.source == CommitContentSource::Worktree {
                    match read_worktree(root, &relative, policy.max_file_bytes)? {
                        WorktreeRead::Regular { bytes, executable } => {
                            selected_bytes = selected_bytes.saturating_add(bytes.len() as u64);
                            if selected_bytes > policy.max_total_bytes {
                                return Err(CommitTreeError::Budget("选中内容超出构树预算"));
                            }
                            let mode = if executable { "100755" } else { "100644" };
                            // 读取到的字节与审批时不一致，或权限位已变化，都不能进树。
                            if mode != entry.mode {
                                return Err(CommitTreeError::Drift);
                            }
                            let blob = oid(&runner.write_blob(&bytes).await?)
                                .map_err(CommitTreeError::Preview)?;
                            if blob != entry.blob_oid {
                                return Err(CommitTreeError::Drift);
                            }
                            push_index_record(&mut records, mode, &blob, &selection.path);
                        }
                        WorktreeRead::Absent
                        | WorktreeRead::Special
                        | WorktreeRead::Oversized(_) => return Err(CommitTreeError::Drift),
                    }
                } else {
                    // 暂存来源：blob 已在对象库中，其 OID 已被主 index 摘要绑定。
                    push_index_record(&mut records, &entry.mode, &entry.blob_oid, &selection.path);
                }
            }
            (None, CommitChangeKind::Deleted) => {
                if selection.source == CommitContentSource::Worktree
                    && !matches!(
                        read_worktree(root, &relative, policy.max_file_bytes)?,
                        WorktreeRead::Absent
                    )
                {
                    return Err(CommitTreeError::Drift);
                }
                push_removal_record(&mut records, &zeros, &selection.path);
            }
            (None, _) => {
                return Err(CommitTreeError::Invalid("选中路径没有可提交的批准内容"));
            }
        }
    }
    if records.len() as u64 > policy.max_output_bytes {
        return Err(CommitTreeError::Budget("私有 index 写入清单超出预算"));
    }
    runner
        .run_input(
            &["update-index", "-z", "--add", "--index-info"],
            Some(&records),
        )
        .await?;
    let tree = oid(&runner.run(&["write-tree"]).await?).map_err(CommitTreeError::Preview)?;

    // 树级不变量：用实际树对象复核，而不是只看 `write-tree` 的返回码。
    let parent_entries = parse_tree_entries(
        &runner
            .run(&["ls-tree", "-r", "-z", "--full-tree", &parent_tree])
            .await?,
    )?;
    let tree_entries = parse_tree_entries(
        &runner
            .run(&["ls-tree", "-r", "-z", "--full-tree", &tree])
            .await?,
    )?;
    let selected_paths = approved
        .selections
        .iter()
        .map(|selection| selection.path.clone())
        .collect::<BTreeSet<Vec<u8>>>();

    let mut selected = Vec::with_capacity(approved.selections.len());
    for selection in &approved.selections {
        let actual = tree_entries.get(&selection.path).cloned();
        let verified = match (&selection.planned, &actual) {
            (Some(expected), Some(actual)) => expected == actual,
            (None, None) => selection.change == CommitChangeKind::Deleted,
            _ => false,
        };
        if !verified {
            return Err(CommitTreeError::Invariant(
                "选中路径在私有树中不等于批准内容",
            ));
        }
        selected.push(CommitSelectedTreeEntry {
            path: selection.path.clone(),
            expected: selection.planned.clone(),
            actual,
            verified,
        });
    }

    let mut unselected_tree = BTreeMap::new();
    let mut unselected_parent = BTreeMap::new();
    for (path, entry) in &tree_entries {
        if selected_paths.contains(path) {
            continue;
        }
        let Some(head) = parent_entries.get(path) else {
            return Err(CommitTreeError::Invariant("私有树出现 S 外新条目"));
        };
        if head != entry {
            return Err(CommitTreeError::Invariant("S 外条目与父树不一致"));
        }
        unselected_tree.insert(path.clone(), entry.clone());
        unselected_parent.insert(path.clone(), head.clone());
    }
    for (path, entry) in &parent_entries {
        if selected_paths.contains(path) {
            continue;
        }
        if tree_entries.get(path) != Some(entry) {
            return Err(CommitTreeError::Invariant("S 外条目在私有树中缺失或被改写"));
        }
    }
    let unselected_digest = tree_digest(&unselected_tree);
    if tree_digest(&unselected_parent) != unselected_digest {
        return Err(CommitTreeError::Invariant("S 外条目摘要不一致"));
    }

    let mut renames = Vec::with_capacity(approved.renames.len());
    for rename in &approved.renames {
        let source_removed = !tree_entries.contains_key(&rename.from);
        let target_added = tree_entries
            .get(&rename.to)
            .is_some_and(|entry| entry.blob_oid == rename.blob_oid);
        if !source_removed || !target_added {
            return Err(CommitTreeError::Invariant(
                "重命名未在树上按源删/目标增成对确认",
            ));
        }
        renames.push(CommitRenameConfirmation {
            from: rename.from.clone(),
            to: rename.to.clone(),
            blob_oid: rename.blob_oid.clone(),
            source_removed,
            target_added,
        });
    }

    // 主 index 后继 `I'`：从原 `I` 复制，`S` 内换成 `C` 的 entry，`S` 外原样保留。
    let index_path = main.git_path("index").await?;
    let base_index_digest = read_index_digest(&index_path)?;
    if base_index_digest != plan.bindings.index_digest {
        return Err(CommitTreeError::Drift);
    }
    let listed = main.run(&["ls-files", "--stage", "-v", "-z"]).await?;
    let base = parse_index_entries(&listed)?;
    let mut before = BTreeMap::new();
    let mut tags = BTreeMap::new();
    for (path, (entry, tag)) in &base {
        before.insert(path.clone(), entry.clone());
        tags.insert(path.clone(), *tag);
    }
    let mut after = before.clone();
    let mut changes = Vec::new();
    for selection in &approved.selections {
        match tree_entries.get(&selection.path) {
            Some(entry) => {
                after.insert(selection.path.clone(), entry.clone());
            }
            None => {
                after.remove(&selection.path);
            }
        }
        let (before_entry, after_entry) = (
            before.get(&selection.path).cloned(),
            after.get(&selection.path).cloned(),
        );
        if before_entry != after_entry {
            changes.push(CommitIndexEntryChange {
                path: selection.path.clone(),
                before: before_entry,
                after: after_entry,
            });
        }
    }
    changes.sort_by(|left, right| left.path.cmp(&right.path));
    let (unselected_entries, unselected_digest_index) =
        shadow_index_scope(&before, &tags, &selected_paths)?;
    let (successor_entries, successor_digest) = shadow_index_scope(&after, &tags, &selected_paths)?;
    if unselected_entries != successor_entries || unselected_digest_index != successor_digest {
        return Err(CommitTreeError::Invariant(
            "I' 没有保留 S 外的暂存内容或受支持标志",
        ));
    }

    // 收口漂移核验：HEAD、目标 ref、父树与主 index 在构树期间都没有变化。
    let head = oid(&main.run(&["rev-parse", "--verify", "HEAD"]).await?)
        .map_err(CommitTreeError::Preview)?;
    if head != parent {
        return Err(CommitTreeError::Drift);
    }
    let symbolic = main
        .accepted(&["symbolic-ref", "-q", "HEAD"], None, &[1])
        .await?;
    if strip_newline(&symbolic).map(<[u8]>::to_vec) != plan.target_ref.clone() {
        return Err(CommitTreeError::Drift);
    }
    let parent_tree_again = oid(&main
        .run(&["rev-parse", "--verify", &parent_tree_ref])
        .await?)
    .map_err(CommitTreeError::Preview)?;
    if parent_tree_again != parent_tree {
        return Err(CommitTreeError::Drift);
    }
    if read_index_digest(&index_path)? != plan.bindings.index_digest {
        return Err(CommitTreeError::Drift);
    }

    Ok(CommitTreePreview {
        schema_version: TREE_SCHEMA_VERSION,
        operation_id: operation_id(),
        plan_digest: plan.plan_digest.clone(),
        parent_oid: parent,
        parent_tree_oid: parent_tree,
        tree_digest: tree_digest(&tree_entries),
        parent_tree_digest: tree_digest(&parent_entries),
        tree_oid: tree,
        unselected_tree: CommitTreeScope {
            entries: unselected_tree.len(),
            digest: unselected_digest,
            verified: true,
        },
        selected,
        renames,
        index_successor: CommitIndexSuccessor {
            base_index_digest,
            base_entries_digest: entries_digest(&before),
            entries_digest: entries_digest(&after),
            changes,
            unselected_index: CommitTreeScope {
                entries: successor_entries,
                digest: successor_digest,
                verified: true,
            },
        },
        private_state_cleaned: false,
        created_at: Utc::now(),
    })
}

/// 应用状态目录必须显式、绝对、已存在，且不能落在工作树或 Git 元数据里。
fn commit_state_directory(
    policy: &CommitPolicy,
    root: &Path,
    bindings: &CommitPlanBindings,
) -> Result<PathBuf, CommitTreeError> {
    if policy.state_directory.as_os_str().is_empty() {
        return Err(CommitTreeError::Invalid("必须显式指定应用状态目录"));
    }
    if !policy.state_directory.is_absolute() {
        return Err(CommitTreeError::Invalid("应用状态目录必须为绝对路径"));
    }
    let state = policy.state_directory.canonicalize()?;
    if !state.is_dir() {
        return Err(CommitTreeError::Invalid("应用状态目录必须是已存在的目录"));
    }
    for directory in [
        root,
        bindings.git_dir.as_path(),
        bindings.common_dir.as_path(),
    ] {
        if state_conflicts(&state, directory) {
            return Err(CommitTreeError::Invalid(
                "应用状态目录不能位于工作树或 Git 元数据内",
            ));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if state.metadata()?.mode() & 0o077 != 0 {
            return Err(CommitTreeError::Invalid("应用状态目录必须为独占权限"));
        }
    }
    Ok(state)
}

fn state_conflicts(state: &Path, directory: &Path) -> bool {
    let Ok(directory) = directory.canonicalize() else {
        return false;
    };
    state.starts_with(directory)
}

/// `GIT_ALTERNATE_OBJECT_DIRECTORIES` 里只有真实对象库一项。
///
/// 分隔符随平台不同（Windows `;`、其它 `:`），且 Git 会对双引号条目做 C 风格反转义，
/// 因此含分隔符或引号的对象目录直接失败关闭，而不是拼一个可能被误解析的路径。
fn alternate_objects(objects: &Path) -> Result<OsString, CommitTreeError> {
    let text = objects
        .to_str()
        .ok_or(CommitTreeError::Invalid("Git 对象目录无法无损表示"))?;
    let separator = if cfg!(windows) { ';' } else { ':' };
    if text.is_empty() || text.contains(separator) || text.contains('"') {
        return Err(CommitTreeError::Invalid(
            "Git 对象目录路径包含环境变量分隔符",
        ));
    }
    Ok(OsString::from(text))
}

/// 删除私有目录；Git 的松散对象是只读文件，先解除只读再删除。
fn remove_private(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            remove_private(&entry?.path())?;
        }
        make_writable(path, &metadata)?;
        fs::remove_dir(path)
    } else {
        make_writable(path, &metadata)?;
        fs::remove_file(path)
    }
}

/// Git 在 Windows 上把松散对象标成只读；删除前必须解除该属性。
///
/// Unix 下只读位不影响目录项删除，所以不对文件权限做任何额外改写。
#[allow(clippy::permissions_set_readonly_false)] // 仅 Windows 分支执行：清除 Git 设置的只读属性
fn make_writable(path: &Path, metadata: &fs::Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        let mut permissions = metadata.permissions();
        if permissions.readonly() {
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions)?;
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (path, metadata);
    }
    Ok(())
}

fn push_index_record(records: &mut Vec<u8>, mode: &str, blob_oid: &str, path: &[u8]) {
    records.extend_from_slice(mode.as_bytes());
    records.push(b' ');
    records.extend_from_slice(blob_oid.as_bytes());
    records.push(b'\t');
    records.extend_from_slice(path);
    records.push(0);
}

fn push_removal_record(records: &mut Vec<u8>, zeros: &str, path: &[u8]) {
    records.extend_from_slice(b"0 ");
    records.extend_from_slice(zeros.as_bytes());
    records.push(b'\t');
    records.extend_from_slice(path);
    records.push(0);
}

fn parse_tree_entries(
    listed: &[u8],
) -> Result<BTreeMap<Vec<u8>, CommitTreeEntry>, CommitTreeError> {
    Ok(parse_tree(listed)?
        .into_iter()
        .map(|(path, entry)| {
            (
                path,
                CommitTreeEntry {
                    mode: entry.mode,
                    blob_oid: entry.oid,
                },
            )
        })
        .collect())
}

/// `ls-files --stage -v -z`：`<tag> <mode> <oid> <stage>\t<path>`。
fn parse_index_entries(
    listed: &[u8],
) -> Result<BTreeMap<Vec<u8>, (CommitTreeEntry, u8)>, CommitTreeError> {
    let mut entries = BTreeMap::new();
    for record in listed
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let (meta, path) = record
            .iter()
            .position(|byte| *byte == b'\t')
            .map(|at| (&record[..at], &record[at + 1..]))
            .ok_or(CommitTreeError::Output("index 条目缺少路径分隔符"))?;
        let fields = meta.split(|byte| *byte == b' ').collect::<Vec<_>>();
        if fields.len() != 4 || fields[0].len() != 1 || path.is_empty() {
            return Err(CommitTreeError::Output("index 条目字段数量错误"));
        }
        let tag = fields[0][0];
        let mode = ascii(fields[1])?;
        let blob_oid = oid(fields[2]).map_err(CommitTreeError::Preview)?;
        if ascii(fields[3])? != "0" {
            return Err(CommitTreeError::Output("index 存在非 stage-0 条目"));
        }
        if entries
            .insert(path.to_vec(), (CommitTreeEntry { mode, blob_oid }, tag))
            .is_some()
        {
            return Err(CommitTreeError::Output("index 含重复 stage-0 条目"));
        }
    }
    Ok(entries)
}

/// 一段树的逐 entry 摘要：路径、模式与 blob OID 全部参与。
fn tree_digest(entries: &BTreeMap<Vec<u8>, CommitTreeEntry>) -> String {
    let mut bytes = Vec::with_capacity(entries.len() * 96);
    bytes.extend_from_slice(TREE_MAGIC);
    bytes.extend_from_slice(&(entries.len() as u64).to_be_bytes());
    for (path, entry) in entries {
        push_field(&mut bytes, path);
        push_field(&mut bytes, entry.mode.as_bytes());
        push_field(&mut bytes, entry.blob_oid.as_bytes());
    }
    hex(&Sha256::digest(&bytes))
}

/// `S` 外的暂存条目摘要，标志位（`ls-files -v` 标签）同样参与。
fn shadow_index_scope(
    entries: &BTreeMap<Vec<u8>, CommitTreeEntry>,
    tags: &BTreeMap<Vec<u8>, u8>,
    selected: &BTreeSet<Vec<u8>>,
) -> Result<(usize, String), CommitTreeError> {
    let mut bytes = Vec::with_capacity(entries.len() * 96);
    bytes.extend_from_slice(TREE_INDEX_MAGIC);
    let mut count = 0usize;
    for (path, entry) in entries {
        if selected.contains(path) {
            continue;
        }
        let tag = tags
            .get(path)
            .ok_or(CommitTreeError::Invariant("I' 的 S 外条目不在 I 中"))?;
        push_field(&mut bytes, path);
        push_field(&mut bytes, entry.mode.as_bytes());
        push_field(&mut bytes, entry.blob_oid.as_bytes());
        bytes.push(*tag);
        count += 1;
    }
    bytes.extend_from_slice(&(count as u64).to_be_bytes());
    Ok((count, hex(&Sha256::digest(&bytes))))
}

fn read_index_digest(path: &Path) -> Result<Option<String>, CommitTreeError> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            if metadata.len() > HARD_MAX_INDEX_BYTES {
                return Err(CommitTreeError::Budget("主 index 超出构树预算"));
            }
            Ok(Some(hex(&Sha256::digest(fs::read(path)?))))
        }
        Ok(_) => Err(CommitTreeError::Invalid("主 index 不是普通文件")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

// ---------------------------------------------------------------------------
// C3：发布、CAS 与主 index 同步
// ---------------------------------------------------------------------------

const PUBLISH_SCHEMA_VERSION: u32 = 1;
const PUBLISH_INTENT_VERSION: u32 = 1;
const MAX_PUBLISH_MESSAGE_BYTES: usize = 64 * 1024;
const PUBLISH_TICKET_TTL_MINUTES: i64 = 15;

/// 发布阶段：失败时指出卡在哪一步，成功时表示已完成的最高阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitPublishStage {
    /// 前置检查或 CAS 之前就被拒绝；ref、主 index 与工作树均未改变。
    Rejected,
    /// 已持久化写前 Intent，对象尚未全部生成。
    PreparingObjects,
    /// `PublishReady` Intent 已持久化，尚未执行 CAS。
    Prepared,
    /// `update-ref` 的 CAS 失败，index 与工作树未改变。
    CasConflict,
    /// ref 已更新到 `H'`，主 index 尚未安装。
    RefPublished,
    /// ref、主 index 与 Intent 全部确认完成。
    Completed,
    /// ref 已发布但主 index 安装或核验失败；需要按 Intent 恢复。
    PartialNeedsRecovery,
}

impl CommitPublishStage {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Rejected => "rejected",
            Self::PreparingObjects => "preparing_objects",
            Self::Prepared => "prepared",
            Self::CasConflict => "cas_conflict",
            Self::RefPublished => "ref_published",
            Self::Completed => "completed",
            Self::PartialNeedsRecovery => "partial_needs_recovery",
        }
    }
}

/// 主 index 安装结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitIndexInstallState {
    NotAttempted,
    Installed,
    Failed,
}

/// 主 index 安装证据：只含摘要与固定短语，不含机器本地路径或文件内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitIndexInstall {
    pub state: CommitIndexInstallState,
    /// `I'` 的 stage-0 条目摘要（由 [`CommitTreePreview`] 批准）。
    pub expected_entries_digest: String,
    pub installed_entries_digest: Option<String>,
    /// 安装后的主 index 文件字节摘要。
    pub installed_index_digest: Option<String>,
    /// 安装前原 `I` 的字节摘要（备份文件的内容摘要）。
    pub backup_index_digest: Option<String>,
    /// 固定短语或 Git 原始 stderr，不含文件内容。
    pub detail: Option<String>,
}

impl CommitIndexInstall {
    fn not_attempted(expected: &str) -> Self {
        Self {
            state: CommitIndexInstallState::NotAttempted,
            expected_entries_digest: expected.to_owned(),
            installed_entries_digest: None,
            installed_index_digest: None,
            backup_index_digest: None,
            detail: None,
        }
    }
}

/// `PublishReady` Intent：CAS 之前必须落盘，供崩溃后按设计表恢复。
///
/// 文本格式逐行 `key=value`，二进制字段（ref 名与路径）用十六进制编码，
/// 以便在不引入额外序列化依赖的前提下稳定落盘与人工审阅。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPublishIntent {
    pub schema_version: u32,
    pub operation_id: String,
    pub stage: CommitPublishStage,
    pub plan_digest: String,
    pub target_ref: Vec<u8>,
    pub branch: Vec<u8>,
    /// `H`：CAS 期望的旧 ref 值。
    pub old_oid: String,
    /// `H'`：已生成并验证过的提交对象；对象准备阶段为空。
    pub new_oid: String,
    /// `C`：`H'` 的选中树。
    pub tree_oid: String,
    pub base_index_digest: Option<String>,
    /// `I'` 的 stage-0 条目摘要。
    pub successor_entries_digest: String,
    /// `I'` 候选文件位置：安装失败时按此恢复，不重新生成未经批准的 `I'`。
    pub successor_index_path: PathBuf,
    pub created_at: DateTime<Utc>,
}

/// 发布结果：含旧/新 OID、分支、index 安装结果与失败阶段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPublishReport {
    pub schema_version: u32,
    pub operation_id: String,
    pub plan_digest: String,
    pub stage: CommitPublishStage,
    pub target_ref: Vec<u8>,
    pub branch: Vec<u8>,
    /// `H`：被替代的父提交。
    pub old_oid: String,
    /// `H'`：新提交；前置拒绝时为 `None`。
    pub new_oid: Option<String>,
    /// `C`：新提交的选中树。
    pub tree_oid: String,
    pub index: CommitIndexInstall,
    /// 需要恢复或等待宿主确认终态时给出 Intent 位置。
    pub intent_path: Option<PathBuf>,
    pub created_at: DateTime<Utc>,
}

impl CommitPublishReport {
    /// 仅在宿主已持久化成功终态后调用；不触碰仓库路径。
    pub fn release_completed_intent(&self, state_directory: &Path) {
        if self.stage != CommitPublishStage::Completed {
            return;
        }
        if let Some(work) = self.intent_path.as_deref().and_then(Path::parent)
            && work.parent() == state_directory.canonicalize().ok().as_deref()
            && work
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("commit-publish-"))
        {
            let _ = remove_private(work);
        }
    }
}

/// 发布授权票据：绑定已批准的计划摘要、提交消息与授权期限。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitPublishTicket {
    pub message: Vec<u8>,
    pub approved_plan_digest: String,
    pub expires_at: DateTime<Utc>,
}

impl CommitPublishTicket {
    /// 为已批准计划签发默认 15 分钟有效期的发布票据。
    #[must_use]
    pub fn approve(plan: &CommitPlanPreview, message: impl Into<Vec<u8>>) -> Self {
        Self {
            message: message.into(),
            approved_plan_digest: plan.plan_digest.clone(),
            expires_at: Utc::now() + chrono::Duration::minutes(PUBLISH_TICKET_TTL_MINUTES),
        }
    }
}

/// 仅用于故障注入测试的发布阶段失败点；不进入计划摘要。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CommitPublishFault {
    #[default]
    None,
    /// 在首次 Intent 落盘前失败：真实对象库必须不变。
    InitialIntentPersist,
    /// 在持久化 Intent 之后、CAS 之前强制失败：ref、主 index 与工作树必须零改动。
    BeforeCas,
    /// 在锁内复核通过后、CAS 之前用一次真实 `update-ref` 模拟并发外部推进，
    /// 使随后带 old 的 CAS 必然冲突。
    CasConflict,
    /// 在 CAS 成功之后强制主 index 安装失败：必须返回部分完成并保留 Intent。
    IndexInstall,
    /// 在 CAS 与主 index 安装完成后、最终 ref 核验查询时强制失败：
    /// 必须返回部分完成/未知并保留 Intent，不得误报“未发布”。
    FinalVerify,
    /// 在完成阶段持久化 Intent 前强制失败：不得报告完成或清理恢复产物。
    FinalIntentPersist,
}

#[derive(Debug, thiserror::Error)]
pub enum CommitPublishError {
    #[error("提交发布请求无效：{0}")]
    Invalid(&'static str),
    #[error("提交发布超出预算：{0}")]
    Budget(&'static str),
    #[error(transparent)]
    Preview(#[from] CommitPreviewError),
    #[error(transparent)]
    Tree(#[from] CommitTreeError),
    #[error("计划摘要或发布绑定不一致：旧批准已失效")]
    DigestMismatch,
    #[error("发布过程中观察值发生漂移，未写入任何 ref 或 index")]
    Drift,
    #[error("仓库存在 {hook} hook，首版没有受审定的 hooks 适配器")]
    HooksUnsupported { hook: String },
    #[error("仓库要求签名提交，首版没有受控签名器")]
    SigningUnsupported,
    #[error("仓库未配置可用的提交身份：{0}")]
    IdentityMissing(&'static str),
    #[error("提交消息被拒绝：{0}")]
    MessageRejected(&'static str),
    #[error("发布授权票据已过期")]
    TicketExpired,
    #[error("目标 ref 已被外部更新：期望 {expected}，实际 {actual:?}")]
    CasConflict {
        expected: String,
        actual: Option<String>,
    },
    #[error("主 index.lock 已被占用，未发布任何提交")]
    IndexLocked,
    #[error("ref 已发布但主 index 未完成，需要按 Intent 恢复")]
    PartialNeedsRecovery(Box<CommitPublishReport>),
    #[error("提交发布在阶段 {0} 被注入故障")]
    Injected(&'static str),
    #[error("提交发布超时")]
    Timeout,
    #[error("Git 返回的数据不可信：{0}")]
    Output(&'static str),
    #[error("Git 退出码 {code:?}: {stderr:?}")]
    Git { code: Option<i32>, stderr: Vec<u8> },
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// 发布时读到的原主 index 字节与摘要。
struct BaseIndex {
    bytes: Vec<u8>,
    digest: String,
}

/// 已构造并验证过的 `I'` 候选。
struct PreparedIndex {
    entries_digest: String,
}

impl GitProbe {
    /// 发布已批准的结构化提交：fail-closed 检查 hooks、签名、身份与消息，在真实对象库
    /// 中重建选中树 `C` 并生成提交 `H'`，持久化 `PublishReady` Intent，独占原生
    /// `index.lock` 复核全部观察值后用 `update-ref <branch> H' H` 做 CAS，最后把 `I'`
    /// 原子安装为主 index。
    ///
    /// # 零写入边界
    ///
    /// 任何前置拒绝（计划漂移、hooks、签名、身份、消息、票据过期）、`index.lock` 争用与
    /// CAS 失败都不会改动 ref、主 index 或工作树；唯一的仓库副作用是对象库中可能留下未
    /// 被引用的候选对象。
    ///
    /// # 部分完成
    ///
    /// CAS 成功后安装 `I'` 失败时返回 [`CommitPublishError::PartialNeedsRecovery`]，保留
    /// Intent、`I'` 候选与原 index 备份，**不回滚已发布的 ref**。
    pub async fn publish_commit(
        &self,
        directory: impl AsRef<Path>,
        plan: &CommitPlanPreview,
        tree: &CommitTreePreview,
        ticket: &CommitPublishTicket,
        policy: &CommitPolicy,
    ) -> Result<CommitPublishReport, CommitPublishError> {
        let directory = directory.as_ref();
        if !directory.is_absolute() {
            return Err(CommitPublishError::Invalid("发布入口必须是绝对路径"));
        }
        let root = directory.canonicalize()?;
        if !root.is_dir() {
            return Err(CommitPublishError::Invalid("发布入口必须是工作树根目录"));
        }
        validate_policy(policy)?;
        if !plan.executable() {
            return Err(CommitPublishError::Preview(CommitPreviewError::Blocked(
                Box::new(plan.clone()),
            )));
        }
        if !plan.digest_is_current() {
            return Err(CommitPublishError::DigestMismatch);
        }
        let parent = plan
            .parent_oid
            .clone()
            .ok_or(CommitPublishError::Invalid("计划缺少固定的父提交"))?;
        let target_ref = plan
            .target_ref
            .clone()
            .ok_or(CommitPublishError::Invalid("计划缺少固定的目标 ref"))?;
        let branch = branch_of(&target_ref)?;
        let target_ref_arg = ref_arg(&target_ref)?.to_owned();
        if ticket.approved_plan_digest != plan.plan_digest {
            return Err(CommitPublishError::DigestMismatch);
        }
        if ticket.expires_at <= Utc::now() {
            return Err(CommitPublishError::TicketExpired);
        }
        // 构树结果必须属于同一个已批准计划，并绑定同一个原 index。
        if tree.plan_digest != plan.plan_digest
            || tree.parent_oid != parent
            || tree.index_successor.base_index_digest != plan.bindings.index_digest
        {
            return Err(CommitPublishError::DigestMismatch);
        }
        check_message(&ticket.message)?;

        let state = commit_state_directory(policy, &root, &plan.bindings)?;
        // 复算预检：HEAD、目标 ref、主 index、选中内容、策略与 hooks 摘要必须仍产出同一计划。
        let request = CommitPreviewRequest::new(
            plan.selections
                .iter()
                .map(|selection| CommitSelection {
                    path: selection.path.clone(),
                    source: selection.source,
                })
                .collect(),
        );
        let approved = self.preview_commit(&root, &request, policy).await?;
        verify_commit_plan(plan, &approved)?;
        // 首版没有受审定的 hooks 适配器与签名器：存在即失败关闭，不发布任何东西。
        reject_hooks(&approved.hooks)?;

        let main = Runner {
            probe: self,
            root: &root,
            deadline: Instant::now() + policy.total_timeout,
            max_output: policy.max_output_bytes,
            timeout: policy.command_timeout,
        };
        let (name, email) = commit_identity(&main).await?;

        let index_path = main.git_path("index").await?;
        let lock_path = sibling(&index_path, "lock")?;
        let operation = operation_id();
        let work = state.join(format!("commit-publish-{operation}"));
        fs::create_dir(&work)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&work, fs::Permissions::from_mode(0o700))?;
        }
        let successor_path = sibling(&index_path, &format!("soxu-publish-{operation}"))?;
        let work_index = work.join("index");
        let backup_path = work.join("index.backup");
        let intent_path = work.join("intent.txt");

        let publish = PublishRunner {
            read: Runner {
                probe: self,
                root: &root,
                deadline: main.deadline,
                max_output: main.max_output,
                timeout: main.timeout,
            },
            index: &work_index,
            hooks_path: &approved.hooks.hooks_path,
        };

        let base = read_base_index(&index_path)?;
        if plan.bindings.index_digest.as_deref() != Some(base.digest.as_str()) {
            cleanup_publish_artifacts(&work, &successor_path);
            return Err(CommitPublishError::Drift);
        }
        let mut intent = CommitPublishIntent {
            schema_version: PUBLISH_INTENT_VERSION,
            operation_id: plan.operation_id.clone(),
            stage: CommitPublishStage::PreparingObjects,
            plan_digest: plan.plan_digest.clone(),
            target_ref: target_ref.clone(),
            branch: branch.clone(),
            old_oid: parent.clone(),
            new_oid: String::new(),
            tree_oid: tree.tree_oid.clone(),
            base_index_digest: Some(base.digest.clone()),
            successor_entries_digest: tree.index_successor.entries_digest.clone(),
            successor_index_path: successor_path.clone(),
            created_at: Utc::now(),
        };
        if policy.fault == CommitPublishFault::InitialIntentPersist {
            cleanup_publish_artifacts(&work, &successor_path);
            return Err(CommitPublishError::Injected("initial_intent_persist"));
        }
        persist_stage(
            &intent_path,
            &mut intent,
            CommitPublishStage::PreparingObjects,
        )?;
        sync_directory(&state)?;

        let prepared = prepare_index_successor(&publish, tree, &base, &successor_path).await?;
        // 设计步骤 1：保存原 `I`，供安装失败时人工恢复，不覆盖用户后续暂存。
        write_synced(&backup_path, &base.bytes)?;
        sync_directory(&work)?;

        // 在真实对象库中重建 `C` 并生成 `H'`。
        let (tree_oid, tree_digest_value) = build_publish_tree(&publish, &approved, policy).await?;
        if tree_oid != tree.tree_oid || tree_digest_value != tree.tree_digest {
            if !policy.retain_completed_intent {
                cleanup_publish_artifacts(&work, &successor_path);
            }
            return Err(CommitPublishError::Drift);
        }
        let commit_oid = publish
            .commit_tree(&tree_oid, &parent, &name, &email, &ticket.message)
            .await?;
        // 提交对象的父与树必须是批准内容，而不是只信任 commit-tree 的退出码。
        let commit_tree_oid = publish_oid(
            &publish
                .run(&["rev-parse", "--verify", &format!("{commit_oid}^{{tree}}")])
                .await?,
        )?;
        let commit_parent_oid = publish_oid(
            &publish
                .run(&["rev-parse", "--verify", &format!("{commit_oid}^")])
                .await?,
        )?;
        if commit_tree_oid != tree_oid || commit_parent_oid != parent {
            if !policy.retain_completed_intent {
                cleanup_publish_artifacts(&work, &successor_path);
            }
            return Err(CommitPublishError::Output(
                "提交对象的父或树与批准内容不一致",
            ));
        }

        let durable_successor = work.join("index.successor");
        let successor_bytes = read_base_index(&successor_path)?;
        write_synced(&durable_successor, &successor_bytes.bytes)?;
        intent.successor_index_path = durable_successor;
        intent.new_oid = commit_oid.clone();
        persist_stage(&intent_path, &mut intent, CommitPublishStage::Prepared)?;

        if policy.fault == CommitPublishFault::BeforeCas {
            if !policy.retain_completed_intent {
                cleanup_publish_artifacts(&work, &successor_path);
            }
            return Err(CommitPublishError::Injected("before_cas"));
        }

        // 独占原生 index.lock：没有锁时不发布。
        let mut lock = match IndexLock::acquire(&lock_path) {
            Ok(lock) => Some(lock),
            Err(error) => {
                if !policy.retain_completed_intent {
                    cleanup_publish_artifacts(&work, &successor_path);
                }
                return Err(error);
            }
        };

        // 锁内复核：HEAD、目标 ref、主 index 字节与选中工作树内容必须仍是批准值。
        if let Err(error) = verify_publish_bindings(
            &publish,
            &approved,
            &parent,
            &target_ref,
            &index_path,
            policy,
        )
        .await
        {
            let _ = lock.take();
            if !policy.retain_completed_intent {
                cleanup_publish_artifacts(&work, &successor_path);
            }
            return Err(error);
        }

        let mut report = CommitPublishReport {
            schema_version: PUBLISH_SCHEMA_VERSION,
            operation_id: plan.operation_id.clone(),
            plan_digest: plan.plan_digest.clone(),
            stage: CommitPublishStage::Prepared,
            target_ref: target_ref.clone(),
            branch,
            old_oid: parent.clone(),
            new_oid: Some(commit_oid.clone()),
            tree_oid: tree_oid.clone(),
            index: CommitIndexInstall {
                backup_index_digest: Some(base.digest.clone()),
                ..CommitIndexInstall::not_attempted(&prepared.entries_digest)
            },
            intent_path: None,
            created_at: Utc::now(),
        };

        // CAS：`update-ref <ref> H' H` 是原子比较交换。
        if policy.fault == CommitPublishFault::CasConflict {
            // 真实模拟并发外部推进：让随后的带 old 的 CAS 必然冲突。
            let decoy = publish
                .commit_tree(&tree_oid, &parent, &name, &email, b"concurrent\n")
                .await?;
            let advanced = publish.update_ref(&target_ref_arg, &decoy, &parent).await?;
            if !advanced.status.success() {
                let _ = lock.take();
                if !policy.retain_completed_intent {
                    cleanup_publish_artifacts(&work, &successor_path);
                }
                return Err(CommitPublishError::Git {
                    code: advanced.status.code(),
                    stderr: advanced.stderr,
                });
            }
        }
        let cas = match publish
            .update_ref(&target_ref_arg, &commit_oid, &parent)
            .await
        {
            Ok(cas) => cas,
            Err(_) => {
                let _ = lock.take();
                return Err(partial_after_write(
                    &mut report,
                    &intent_path,
                    &mut intent,
                    "分支更新命令结果未知，需要按 Intent 核验 ref 与主 index",
                ));
            }
        };
        if !cas.status.success() {
            let actual = match publish.optional_oid(&target_ref_arg).await {
                Ok(actual) => actual,
                Err(_) => {
                    let _ = lock.take();
                    return Err(partial_after_write(
                        &mut report,
                        &intent_path,
                        &mut intent,
                        "分支更新后复核查询失败，ref 与主 index 状态未知",
                    ));
                }
            };
            let _ = lock.take();
            if actual.as_deref() != Some(parent.as_str()) {
                // 外部已推进或删除分支：CAS 冲突，ref、主 index 与工作树保持原样，
                // 候选对象、`I'` 候选与 Intent 均保留供审计。
                let _ = persist_stage(&intent_path, &mut intent, CommitPublishStage::CasConflict);
                report.stage = CommitPublishStage::CasConflict;
                report.intent_path = Some(intent_path);
                return Err(CommitPublishError::CasConflict {
                    expected: parent,
                    actual,
                });
            }
            let _ = persist_stage(&intent_path, &mut intent, CommitPublishStage::CasConflict);
            if !policy.retain_completed_intent {
                cleanup_publish_artifacts(&work, &successor_path);
            }
            return Err(CommitPublishError::Git {
                code: cas.status.code(),
                stderr: cas.stderr,
            });
        }
        report.stage = CommitPublishStage::RefPublished;
        if persist_stage(&intent_path, &mut intent, CommitPublishStage::RefPublished).is_err() {
            let _ = lock.take();
            return Err(partial_after_write(
                &mut report,
                &intent_path,
                &mut intent,
                "ref 已发布但 Intent 更新失败",
            ));
        }

        // 安装 `I'`：临时文件已在同目录，fsync 后用 rename 原子替换主 index。
        let install = if policy.fault == CommitPublishFault::IndexInstall {
            Err(io::Error::other("注入的 index 安装失败"))
        } else {
            install_index(&successor_path, &index_path)
        };
        let _ = lock.take();
        let install = match install {
            Ok(()) => verify_installed_index(&publish, &index_path, tree).await,
            Err(error) => Err(CommitPublishError::Io(error)),
        };
        match install {
            Ok((entries_digest, index_digest)) => {
                report.index.state = CommitIndexInstallState::Installed;
                report.index.installed_entries_digest = Some(entries_digest);
                report.index.installed_index_digest = Some(index_digest);
            }
            Err(error) => {
                report.stage = CommitPublishStage::PartialNeedsRecovery;
                report.index.state = CommitIndexInstallState::Failed;
                report.index.detail = Some(publish_error_detail(&error));
                report.intent_path = Some(intent_path.clone());
                let _ = persist_stage(
                    &intent_path,
                    &mut intent,
                    CommitPublishStage::PartialNeedsRecovery,
                );
                return Err(CommitPublishError::PartialNeedsRecovery(Box::new(report)));
            }
        }

        // 最终核验：ref 仍指向 `H'`，否则状态未知，不自动恢复也不重复提交。
        let final_ref = if policy.fault == CommitPublishFault::FinalVerify {
            Err(CommitPublishError::Timeout)
        } else {
            publish.optional_oid(&target_ref_arg).await
        };
        let final_ref = match final_ref {
            Ok(value) => value,
            Err(_) => {
                return Err(partial_after_write(
                    &mut report,
                    &intent_path,
                    &mut intent,
                    "发布后最终核验查询失败，ref 与 index 状态未知",
                ));
            }
        };
        if final_ref.as_deref() != Some(commit_oid.as_str()) {
            report.stage = CommitPublishStage::PartialNeedsRecovery;
            report.index.state = CommitIndexInstallState::Failed;
            report.index.detail = Some("ref 在发布后被外部改写，状态未知".to_owned());
            report.intent_path = Some(intent_path.clone());
            let _ = persist_stage(
                &intent_path,
                &mut intent,
                CommitPublishStage::PartialNeedsRecovery,
            );
            return Err(CommitPublishError::PartialNeedsRecovery(Box::new(report)));
        }

        let completed_persist = if policy.fault == CommitPublishFault::FinalIntentPersist {
            Err(io::Error::other("注入的完成阶段 Intent 持久化失败"))
        } else {
            persist_stage(&intent_path, &mut intent, CommitPublishStage::Completed)
        };
        if completed_persist.is_err() {
            return Err(partial_after_write(
                &mut report,
                &intent_path,
                &mut intent,
                "完成阶段 Intent 未能持久化，需要按 Intent 核验",
            ));
        }
        report.stage = CommitPublishStage::Completed;
        // 完成后 Intent 使命结束；只清理状态目录，不碰 ref、主 index 或工作树。
        if policy.retain_completed_intent {
            report.intent_path = Some(intent_path);
        } else {
            cleanup_publish_artifacts(&work, &successor_path);
        }
        Ok(report)
    }
}

/// 发布侧的 Git 命令底座：私有 index（构树用）、真实对象库与真实 hooksPath。
///
/// 与构树的隔离底座不同，发布会把 blob/tree/commit 写入真实对象库，并且不设置空
/// `core.hooksPath`：若探测与发布之间新增了 `reference-transaction` hook，`update-ref`
/// 会真实执行它并可能拒绝，而不是被静默跳过。
struct PublishRunner<'a> {
    read: Runner<'a>,
    index: &'a Path,
    hooks_path: &'a Path,
}

impl PublishRunner<'_> {
    async fn output(
        &self,
        index: Option<&Path>,
        args: &[&str],
        input: Option<&[u8]>,
        envs: &[(&str, &OsStr)],
    ) -> Result<Output, CommitPublishError> {
        let remaining = self
            .read
            .deadline
            .checked_duration_since(Instant::now())
            .ok_or(CommitPublishError::Timeout)?;
        let mut command = self.read.probe.command(self.read.root);
        if let Some(index) = index {
            #[cfg(windows)]
            let index = crate::worktree_lifecycle::native_command_path(index)
                .map_err(|_| CommitPublishError::Invalid("index 路径无法无损传给 Git"))?;
            #[cfg(not(windows))]
            let index = index.to_path_buf();
            command.env("GIT_INDEX_FILE", index);
        }
        let hooks_config = format!(
            "core.hooksPath={}",
            self.hooks_path.to_string_lossy().replace('\\', "/")
        );
        command
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .env("GIT_PAGER", "cat")
            .env("GIT_EXTERNAL_DIFF", "")
            .envs(envs.iter().copied())
            .args([
                "-c",
                "core.splitIndex=false",
                "-c",
                "index.sparse=false",
                "-c",
                "core.sparseCheckout=false",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.untrackedCache=false",
                "-c",
                "core.ignoreStat=false",
                "-c",
                "gc.auto=0",
                "-c",
                "maintenance.auto=false",
                "-c",
                hooks_config.as_str(),
            ])
            .args(args)
            .stdin(Stdio::piped());
        let mut child = command.spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or(CommitPublishError::Invalid("缺少 stdin 管道"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or(CommitPublishError::Invalid("缺少 stdout 管道"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or(CommitPublishError::Invalid("缺少 stderr 管道"))?;
        let max_output = self.read.max_output;
        let timeout = self.read.timeout;
        let result = tokio::time::timeout(remaining.min(timeout), async {
            let write = async {
                if let Some(bytes) = input {
                    stdin.write_all(bytes).await?;
                }
                stdin.shutdown().await?;
                drop(stdin);
                Ok::<(), CommitPublishError>(())
            };
            let (_, stdout, stderr, status) = tokio::try_join!(
                write,
                publish_bounded(stdout, max_output),
                publish_bounded(stderr, max_output.min(65536)),
                async { child.wait().await.map_err(CommitPublishError::from) }
            )?;
            Ok::<Output, CommitPublishError>(Output {
                status,
                stdout,
                stderr,
            })
        })
        .await
        .unwrap_or(Err(CommitPublishError::Timeout));
        if result.is_err() {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        result
    }

    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, CommitPublishError> {
        self.run_input(args, None).await
    }

    async fn run_input(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, CommitPublishError> {
        let output = self.output(Some(self.index), args, input, &[]).await?;
        publish_success(output)
    }

    async fn run_on_index(
        &self,
        index: &Path,
        args: &[&str],
    ) -> Result<Vec<u8>, CommitPublishError> {
        self.run_input_on_index(index, args, None).await
    }

    async fn run_input_on_index(
        &self,
        index: &Path,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, CommitPublishError> {
        let output = self.output(Some(index), args, input, &[]).await?;
        publish_success(output)
    }

    /// 只读查询：不注入 `GIT_INDEX_FILE`，读取真实主 index。
    async fn run_repository(&self, args: &[&str]) -> Result<Vec<u8>, CommitPublishError> {
        let output = self.output(None, args, None, &[]).await?;
        publish_success(output)
    }

    async fn optional_oid(&self, refname: &str) -> Result<Option<String>, CommitPublishError> {
        let output = self
            .output(
                None,
                &["rev-parse", "--verify", "--quiet", refname],
                None,
                &[],
            )
            .await?;
        if !output.status.success() {
            if output.stderr.is_empty() {
                return Ok(None);
            }
            return Err(CommitPublishError::Git {
                code: output.status.code(),
                stderr: output.stderr,
            });
        }
        Ok(Some(publish_oid(&output.stdout)?))
    }

    async fn update_ref(
        &self,
        refname: &str,
        new: &str,
        old: &str,
    ) -> Result<Output, CommitPublishError> {
        self.output(None, &["update-ref", refname, new, old], None, &[])
            .await
    }

    async fn commit_tree(
        &self,
        tree: &str,
        parent: &str,
        name: &str,
        email: &str,
        message: &[u8],
    ) -> Result<String, CommitPublishError> {
        let output = self
            .output(
                None,
                &["commit-tree", tree, "-p", parent],
                Some(message),
                &[
                    ("GIT_AUTHOR_NAME", OsStr::new(name)),
                    ("GIT_AUTHOR_EMAIL", OsStr::new(email)),
                    ("GIT_COMMITTER_NAME", OsStr::new(name)),
                    ("GIT_COMMITTER_EMAIL", OsStr::new(email)),
                ],
            )
            .await?;
        publish_oid(&publish_success(output)?)
    }
}

async fn publish_bounded(
    reader: impl AsyncRead + Unpin,
    limit: u64,
) -> Result<Vec<u8>, CommitPublishError> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 > limit {
        return Err(CommitPublishError::Budget("Git 输出超出发布预算"));
    }
    Ok(bytes)
}

fn publish_success(output: Output) -> Result<Vec<u8>, CommitPublishError> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(CommitPublishError::Git {
            code: output.status.code(),
            stderr: output.stderr,
        })
    }
}

fn publish_oid(bytes: &[u8]) -> Result<String, CommitPublishError> {
    oid(bytes).map_err(|_| CommitPublishError::Output("Git 返回的 OID 无效"))
}

fn ref_arg(refname: &[u8]) -> Result<&str, CommitPublishError> {
    std::str::from_utf8(refname).map_err(|_| CommitPublishError::Invalid("目标 ref 不是合法 UTF-8"))
}

fn branch_of(target_ref: &[u8]) -> Result<Vec<u8>, CommitPublishError> {
    target_ref
        .strip_prefix(b"refs/heads/")
        .filter(|branch| !branch.is_empty())
        .map(<[u8]>::to_vec)
        .ok_or(CommitPublishError::Invalid("目标 ref 不是本地分支"))
}

/// 主 index 的兄弟路径：`index` → `index.lock`，或 `.index.soxu-publish-<op>`。
fn sibling(index_path: &Path, suffix: &str) -> Result<PathBuf, CommitPublishError> {
    let name = index_path
        .file_name()
        .ok_or(CommitPublishError::Invalid("主 index 没有文件名"))?
        .to_string_lossy()
        .into_owned();
    let parent = index_path
        .parent()
        .ok_or(CommitPublishError::Invalid("主 index 没有父目录"))?;
    Ok(parent.join(format!("{name}.{suffix}")))
}

fn reject_hooks(hooks: &CommitHooksSummary) -> Result<(), CommitPublishError> {
    if let Some(hook) = hooks.hooks.iter().find(|hook| hook.present) {
        return Err(CommitPublishError::HooksUnsupported {
            hook: hook.name.clone(),
        });
    }
    if hooks.signing.required {
        return Err(CommitPublishError::SigningUnsupported);
    }
    Ok(())
}

async fn commit_identity(runner: &Runner<'_>) -> Result<(String, String), CommitPublishError> {
    let worktree = runner
        .boolean("--local", "extensions.worktreeConfig")
        .await?;
    let name = prefer_worktree(
        worktree_value(runner, worktree, "user.name").await?,
        runner.value("--local", "user.name").await?,
    );
    let email = prefer_worktree(
        worktree_value(runner, worktree, "user.email").await?,
        runner.value("--local", "user.email").await?,
    );
    Ok((
        identity_value(name, "user.name")?,
        identity_value(email, "user.email")?,
    ))
}

fn identity_value(value: Option<Vec<u8>>, key: &'static str) -> Result<String, CommitPublishError> {
    let bytes = value.ok_or(CommitPublishError::IdentityMissing(key))?;
    let text = String::from_utf8(bytes).map_err(|_| CommitPublishError::IdentityMissing(key))?;
    let text = text.trim().to_owned();
    if text.is_empty()
        || text.contains(['<', '>', '\n', '\r', '\0'])
        || text.chars().any(char::is_control)
    {
        return Err(CommitPublishError::IdentityMissing(key));
    }
    Ok(text)
}

/// 消息检查：必填、UTF-8、无控制字符，且不命中受控隐私模式。
fn check_message(message: &[u8]) -> Result<(), CommitPublishError> {
    if message.is_empty() {
        return Err(CommitPublishError::MessageRejected("提交消息不能为空"));
    }
    if message.len() > MAX_PUBLISH_MESSAGE_BYTES {
        return Err(CommitPublishError::Budget("提交消息超出发布预算"));
    }
    let text = std::str::from_utf8(message)
        .map_err(|_| CommitPublishError::MessageRejected("提交消息必须是 UTF-8"))?;
    if text.trim().is_empty() {
        return Err(CommitPublishError::MessageRejected("提交消息不能只有空白"));
    }
    if text
        .chars()
        .any(|character| character != '\n' && character != '\t' && character.is_control())
    {
        return Err(CommitPublishError::MessageRejected(
            "提交消息不能包含控制字符",
        ));
    }
    if sensitive_content(message) {
        return Err(CommitPublishError::MessageRejected(
            "提交消息疑似包含凭据或密钥",
        ));
    }
    Ok(())
}

fn read_base_index(path: &Path) -> Result<BaseIndex, CommitPublishError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(CommitPublishError::Invalid("主 index 不存在，无法构造 I'"));
        }
        Err(error) => return Err(error.into()),
    };
    if !metadata.is_file() {
        return Err(CommitPublishError::Invalid("主 index 不是普通文件"));
    }
    if metadata.len() > HARD_MAX_INDEX_BYTES {
        return Err(CommitPublishError::Budget("主 index 超出发布预算"));
    }
    let bytes = fs::read(path)?;
    let digest = hex(&Sha256::digest(&bytes));
    Ok(BaseIndex { bytes, digest })
}

/// 从原 `I` 复制构造 `I'` 候选：`S` 内换成 `C` 的条目，`S` 外保留原暂存与标志，
/// 再用 `ls-files` 逐条复核摘要，证明安装前的候选真的等于已批准的影子模型。
async fn prepare_index_successor(
    publish: &PublishRunner<'_>,
    tree: &CommitTreePreview,
    base: &BaseIndex,
    successor_path: &Path,
) -> Result<PreparedIndex, CommitPublishError> {
    if tree.index_successor.base_index_digest.as_deref() != Some(base.digest.as_str()) {
        return Err(CommitPublishError::Drift);
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(successor_path)?;
    file.write_all(&base.bytes)?;
    file.sync_all()?;
    drop(file);

    let zeros = "0".repeat(tree.parent_oid.len());
    let mut records = Vec::with_capacity(tree.selected.len() * 96);
    for selected in &tree.selected {
        match &selected.actual {
            Some(entry) => {
                push_index_record(&mut records, &entry.mode, &entry.blob_oid, &selected.path);
            }
            None => push_removal_record(&mut records, &zeros, &selected.path),
        }
    }
    if !records.is_empty() {
        publish
            .run_input_on_index(
                successor_path,
                &["update-index", "-z", "--add", "--index-info"],
                Some(&records),
            )
            .await?;
    }
    let listed = publish
        .run_on_index(successor_path, &["ls-files", "--stage", "-v", "-z"])
        .await?;
    let parsed = parse_index_entries(&listed)?;
    let mut entries = BTreeMap::new();
    let mut tags = BTreeMap::new();
    for (path, (entry, tag)) in parsed {
        entries.insert(path.clone(), entry);
        tags.insert(path, tag);
    }
    if entries_digest(&entries) != tree.index_successor.entries_digest {
        return Err(CommitPublishError::Tree(CommitTreeError::Invariant(
            "I' 的选中条目与批准的 C 不一致",
        )));
    }
    let selected_paths = tree
        .selected
        .iter()
        .map(|selected| selected.path.clone())
        .collect::<BTreeSet<_>>();
    let (count, scope_digest) = shadow_index_scope(&entries, &tags, &selected_paths)?;
    if count != tree.index_successor.unselected_index.entries
        || scope_digest != tree.index_successor.unselected_index.digest
    {
        return Err(CommitPublishError::Tree(CommitTreeError::Invariant(
            "I' 没有保留 S 外的暂存内容或受支持标志",
        )));
    }
    Ok(PreparedIndex {
        entries_digest: tree.index_successor.entries_digest.clone(),
    })
}

/// 在真实对象库中重建 `C`：私有 index 只用于构树，对象写入主对象库。
async fn build_publish_tree(
    publish: &PublishRunner<'_>,
    approved: &CommitPlanPreview,
    policy: &CommitPolicy,
) -> Result<(String, String), CommitPublishError> {
    let root = publish.read.root;
    let parent = approved
        .parent_oid
        .clone()
        .ok_or(CommitPublishError::Invalid("计划缺少固定的父提交"))?;
    let parent_tree_ref = format!("{parent}^{{tree}}");
    let parent_tree = publish_oid(
        &publish
            .run(&["rev-parse", "--verify", &parent_tree_ref])
            .await?,
    )?;
    publish.run(&["read-tree", &parent_tree]).await?;

    let zeros = "0".repeat(parent_tree.len());
    let mut records = Vec::new();
    let mut selected_bytes = 0_u64;
    for selection in &approved.selections {
        if Instant::now() >= publish.read.deadline {
            return Err(CommitPublishError::Timeout);
        }
        let relative = safe_path(&selection.path)?;
        match (&selection.planned, selection.change) {
            (Some(entry), _) => {
                if selection.source == CommitContentSource::Worktree {
                    match read_worktree(root, &relative, policy.max_file_bytes)? {
                        WorktreeRead::Regular { bytes, executable } => {
                            selected_bytes = selected_bytes.saturating_add(bytes.len() as u64);
                            if selected_bytes > policy.max_total_bytes {
                                return Err(CommitPublishError::Budget("选中内容超出发布预算"));
                            }
                            let mode = if executable { "100755" } else { "100644" };
                            if mode != entry.mode {
                                return Err(CommitPublishError::Drift);
                            }
                            let blob = publish_oid(
                                &publish
                                    .run_input(&["hash-object", "-w", "--stdin"], Some(&bytes))
                                    .await?,
                            )?;
                            if blob != entry.blob_oid {
                                return Err(CommitPublishError::Drift);
                            }
                            push_index_record(&mut records, mode, &blob, &selection.path);
                        }
                        WorktreeRead::Absent
                        | WorktreeRead::Special
                        | WorktreeRead::Oversized(_) => return Err(CommitPublishError::Drift),
                    }
                } else {
                    push_index_record(&mut records, &entry.mode, &entry.blob_oid, &selection.path);
                }
            }
            (None, CommitChangeKind::Deleted) => {
                if selection.source == CommitContentSource::Worktree
                    && !matches!(
                        read_worktree(root, &relative, policy.max_file_bytes)?,
                        WorktreeRead::Absent
                    )
                {
                    return Err(CommitPublishError::Drift);
                }
                push_removal_record(&mut records, &zeros, &selection.path);
            }
            (None, _) => {
                return Err(CommitPublishError::Invalid("选中路径没有可提交的批准内容"));
            }
        }
    }
    if !records.is_empty() {
        publish
            .run_input(
                &["update-index", "-z", "--add", "--index-info"],
                Some(&records),
            )
            .await?;
    }
    let tree = publish_oid(&publish.run(&["write-tree"]).await?)?;
    let entries = parse_tree_entries(
        &publish
            .run(&["ls-tree", "-r", "-z", "--full-tree", &tree])
            .await?,
    )?;
    for selection in &approved.selections {
        let verified = match (&selection.planned, entries.get(&selection.path)) {
            (Some(expected), Some(actual)) => expected == actual,
            (None, None) => true,
            _ => false,
        };
        if !verified {
            return Err(CommitPublishError::Drift);
        }
    }
    Ok((tree, tree_digest(&entries)))
}

/// 锁内复核：HEAD、目标 ref、主 index 字节与选中工作树内容必须仍是批准值。
async fn verify_publish_bindings(
    publish: &PublishRunner<'_>,
    approved: &CommitPlanPreview,
    parent: &str,
    target_ref: &[u8],
    index_path: &Path,
    policy: &CommitPolicy,
) -> Result<(), CommitPublishError> {
    let head = publish_oid(&publish.run(&["rev-parse", "--verify", "HEAD"]).await?)?;
    if head != parent {
        return Err(CommitPublishError::Drift);
    }
    let symbolic = publish
        .run_repository(&["symbolic-ref", "-q", "HEAD"])
        .await;
    match symbolic {
        Ok(bytes) => {
            if strip_newline(&bytes) != Some(target_ref) {
                return Err(CommitPublishError::Drift);
            }
        }
        Err(CommitPublishError::Git { code: Some(1), .. }) => {
            return Err(CommitPublishError::Drift);
        }
        Err(error) => return Err(error),
    }
    if read_index_digest(index_path)? != approved.bindings.index_digest {
        return Err(CommitPublishError::Drift);
    }
    for selection in &approved.selections {
        if selection.source != CommitContentSource::Worktree {
            continue;
        }
        let relative = safe_path(&selection.path)?;
        match (
            &selection.planned,
            read_worktree(publish.read.root, &relative, policy.max_file_bytes)?,
        ) {
            (Some(entry), WorktreeRead::Regular { bytes, executable }) => {
                let mode = if executable { "100755" } else { "100644" };
                if mode != entry.mode {
                    return Err(CommitPublishError::Drift);
                }
                let blob = publish_oid(
                    &publish
                        .run_input(&["hash-object", "--stdin"], Some(&bytes))
                        .await?,
                )?;
                if blob != entry.blob_oid {
                    return Err(CommitPublishError::Drift);
                }
            }
            (None, WorktreeRead::Absent) => {}
            _ => return Err(CommitPublishError::Drift),
        }
    }
    Ok(())
}

/// 用 rename 原子替换主 index；候选文件已在同一目录保证同卷。
fn install_index(successor: &Path, index: &Path) -> io::Result<()> {
    fs::rename(successor, index)?;
    sync_directory(
        index
            .parent()
            .ok_or_else(|| io::Error::other("主 index 没有父目录"))?,
    )
}

/// 安装后核验：主 index 的 stage-0 条目与 `S` 外暂存必须等于已批准的 `I'`。
async fn verify_installed_index(
    publish: &PublishRunner<'_>,
    index_path: &Path,
    tree: &CommitTreePreview,
) -> Result<(String, String), CommitPublishError> {
    let listed = publish
        .run_repository(&["ls-files", "--stage", "-v", "-z"])
        .await?;
    let parsed = parse_index_entries(&listed)?;
    let mut entries = BTreeMap::new();
    let mut tags = BTreeMap::new();
    for (path, (entry, tag)) in parsed {
        entries.insert(path.clone(), entry);
        tags.insert(path, tag);
    }
    let entries_digest_value = entries_digest(&entries);
    if entries_digest_value != tree.index_successor.entries_digest {
        return Err(CommitPublishError::Output(
            "安装后的主 index 条目与批准的 I' 不一致",
        ));
    }
    let selected_paths = tree
        .selected
        .iter()
        .map(|selected| selected.path.clone())
        .collect::<BTreeSet<_>>();
    let (count, scope_digest) = shadow_index_scope(&entries, &tags, &selected_paths)?;
    if count != tree.index_successor.unselected_index.entries
        || scope_digest != tree.index_successor.unselected_index.digest
    {
        return Err(CommitPublishError::Output(
            "安装后的主 index 未保留 S 外暂存内容",
        ));
    }
    let index_digest = read_index_digest(index_path)?
        .ok_or(CommitPublishError::Output("安装后的主 index 不存在"))?;
    Ok((entries_digest_value, index_digest))
}

fn publish_error_detail(error: &CommitPublishError) -> String {
    match error {
        CommitPublishError::Io(error) => format!("index 安装失败：{}", error.kind()),
        CommitPublishError::Output(detail) => (*detail).to_owned(),
        CommitPublishError::Tree(CommitTreeError::Invariant(detail)) => (*detail).to_owned(),
        CommitPublishError::Git { code, .. } => format!("Git 退出码 {code:?}"),
        _ => "index 安装或核验失败".to_owned(),
    }
}

fn cleanup_publish_artifacts(work: &Path, successor: &Path) {
    let _ = remove_private(work);
    let _ = fs::remove_file(successor);
}

/// 发布侧独占的原生 `index.lock`：任何返回路径都由 [`Drop`] 释放。
struct IndexLock {
    path: PathBuf,
    _file: Option<fs::File>,
}

impl IndexLock {
    fn acquire(path: &Path) -> Result<Self, CommitPublishError> {
        let file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(CommitPublishError::IndexLocked);
            }
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            path: path.to_path_buf(),
            _file: Some(file),
        })
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        self._file = None;
        let _ = fs::remove_file(&self.path);
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

fn persist_stage(
    path: &Path,
    intent: &mut CommitPublishIntent,
    stage: CommitPublishStage,
) -> io::Result<()> {
    intent.stage = stage;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Intent 缺少父目录"))?;
    let temp = parent.join(format!(".intent-{}.tmp", operation_id()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&encode_intent(intent))?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)?;
        sync_directory(parent)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Git 发布/写入副作用已开始后的失败统一收口为部分完成/未知：
/// 保留 Intent、备份与后继 index 候选，绝不报告“未发布”或清理恢复产物。
fn partial_after_write(
    report: &mut CommitPublishReport,
    intent_path: &Path,
    intent: &mut CommitPublishIntent,
    detail: &'static str,
) -> CommitPublishError {
    report.stage = CommitPublishStage::PartialNeedsRecovery;
    report.index.detail = Some(detail.to_owned());
    report.intent_path = Some(intent_path.to_path_buf());
    let _ = persist_stage(
        intent_path,
        intent,
        CommitPublishStage::PartialNeedsRecovery,
    );
    CommitPublishError::PartialNeedsRecovery(Box::new(report.clone()))
}

/// Intent 的确定性文本编码：二进制字段用十六进制，便于人工审阅与后续恢复切片解析。
fn encode_intent(intent: &CommitPublishIntent) -> Vec<u8> {
    let mut out = Vec::with_capacity(1024);
    out.extend_from_slice(b"soxu-commit-publish-intent\n");
    for line in [
        format!("schema={}", intent.schema_version),
        format!("operation={}", intent.operation_id),
        format!("stage={}", intent.stage.as_str()),
        format!("plan_digest={}", intent.plan_digest),
        format!("target_ref={}", hex(&intent.target_ref)),
        format!("branch={}", hex(&intent.branch)),
        format!("old_oid={}", intent.old_oid),
        format!("new_oid={}", intent.new_oid),
        format!("tree_oid={}", intent.tree_oid),
        format!(
            "base_index_digest={}",
            intent.base_index_digest.as_deref().unwrap_or("-")
        ),
        format!(
            "successor_entries_digest={}",
            intent.successor_entries_digest
        ),
        format!(
            "successor_index_path={}",
            hex(intent.successor_index_path.as_os_str().as_encoded_bytes())
        ),
        format!("created_at={}", intent.created_at.to_rfc3339()),
    ] {
        out.extend_from_slice(line.as_bytes());
        out.push(b'\n');
    }
    out
}
