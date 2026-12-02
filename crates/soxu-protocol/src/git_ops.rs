//! M3 的 Checkpoint、固定端点 Diff、安全 Rewind 与结构化提交契约。
//!
//! 路径字段只携带仓库相对路径。摘要、风险和错误说明须由服务端脱敏，
//! 不得包含本机绝对路径、原始凭据或原始文件内容。ID 只供服务端目录查询。

use crate::error::ErrorCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// 从授权会话的目录解析的不透明 Checkpoint ID。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CheckpointId(pub String);

/// 由服务端签发的不透明操作 ID。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GitOperationId(pub String);

/// 从授权恢复目录解析的不透明 Safety ID。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SafetyId(pub String);

/// 完整 Git 对象名。反序列化拒绝缩写、引用及修订表达式，
/// 服务端仍须按仓库对象格式与授权目录复核。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct GitObjectId(String);

impl GitObjectId {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for GitObjectId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(Self(value))
        } else {
            Err("需要完整的 Git 对象 ID")
        }
    }
}

/// Checkpoint 按其声明的覆盖域评估完整性。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointState {
    Complete,
    Incomplete,
    Unavailable,
}

/// 覆盖清单的脱敏计数，省略明细仍计入 omitted_paths。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointCoverageSummary {
    pub tracked_paths: u32,
    pub untracked_paths: u32,
    pub omitted_paths: u32,
    pub manifest_digest: Option<String>,
}

/// 记录覆盖域中未捕获或未展示的路径及稳定原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointOmissionReason {
    Ignored,
    PolicyDenied,
    SizeLimit,
    UnsupportedEntry,
    PathEncoding,
    ReadFailed,
    BudgetExceeded,
}

/// 不能安全展示路径时，path 留空，仍保留遗漏原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointOmissionRecord {
    pub path: Option<String>,
    pub reason: CheckpointOmissionReason,
}

/// 会话 Checkpoint 的目录记录，与旧轮次消息中的轻量锚点并存。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointRecordSummary {
    pub workspace_id: String,
    pub session_id: String,
    pub checkpoint_id: CheckpointId,
    pub parent_oid: Option<String>,
    pub worktree_tree_oid: String,
    pub commit_oid: String,
    pub turn_index: u32,
    pub changed_files: u32,
    pub coverage: CheckpointCoverageSummary,
    pub omissions: Vec<CheckpointOmissionRecord>,
    pub state: CheckpointState,
    pub created_at: DateTime<Utc>,
}

/// 从当前工作树与会话的授权目录解析固定树。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CheckpointBaseline {
    AuthorizedBaseTree {
        /// OID 仅标识对象，服务端仍须验证归属、可达性和授权。
        tree_oid: GitObjectId,
    },
    Checkpoint {
        checkpoint_id: CheckpointId,
    },
}

/// 服务端已解析并固定的历史端点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixedDiffEndpoint {
    pub baseline: CheckpointBaseline,
    pub tree_oid: String,
    pub commit_oid: Option<String>,
    pub coverage: CheckpointCoverageSummary,
    pub omissions: Vec<CheckpointOmissionRecord>,
    pub state: CheckpointState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListCheckpointsRequest {
    pub workspace_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListCheckpointsResult {
    pub workspace_id: String,
    pub session_id: String,
    pub checkpoints: Vec<CheckpointRecordSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointDiffCompareRequest {
    pub workspace_id: String,
    pub session_id: String,
    pub from: CheckpointBaseline,
    pub to: CheckpointBaseline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitPathChangeKind {
    Added,
    Deleted,
    Modified,
    Renamed,
    Unchanged,
}

/// 重命名时 previous_path 和 path 分别描述源和目标。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPathChange {
    pub kind: GitPathChangeKind,
    pub path: String,
    pub previous_path: Option<String>,
}

/// Diff 区段的双侧行范围，只包含位置和计数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointDiffHunkSummary {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
}

/// 文件 Diff 摘要仅携带行计数和区段范围，不携带行文本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointDiffFileSummary {
    pub change: GitPathChange,
    pub binary: bool,
    pub added_lines: Option<u32>,
    pub deleted_lines: Option<u32>,
    pub hunks: Vec<CheckpointDiffHunkSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointDiffIncompleteReason {
    EndpointCoverage,
    DiffBudget,
    EndpointCoverageAndDiffBudget,
}

/// incomplete_reason 有值时，files 只代表已覆盖和成功展示的范围。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointDiffCompareResult {
    pub workspace_id: String,
    pub session_id: String,
    pub from: FixedDiffEndpoint,
    pub to: FixedDiffEndpoint,
    pub coverage: CheckpointCoverageSummary,
    pub omissions: Vec<CheckpointOmissionRecord>,
    pub incomplete_reason: Option<CheckpointDiffIncompleteReason>,
    pub files: Vec<CheckpointDiffFileSummary>,
}

/// 工作区 Diff 的基准：一端是固定提交树或已发布 Checkpoint，另一端恒为当前工作树。
///
/// 与 [`CheckpointBaseline`] 分开维护：后者的语义是「服务端已发布的固定端点」，
/// 把可变工作树混进去会破坏固定端点不变式，因此本枚举只服务新增的只读 RPC。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkspaceDiffBase {
    /// `HEAD` 提交 → 工作树（未提交改动，含已暂存内容）。
    Uncommitted,
    /// 指定本地 ref → 工作树；ref 白名单与 `check-ref-format` 在 Git 层校验。
    BaseRef { reference: String },
    /// 已发布 Checkpoint → 工作树。
    Checkpoint { checkpoint_id: CheckpointId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDiffRequest {
    pub workspace_id: String,
    /// 查询会话。非空时仍是既有单段标识校验；
    /// **空串表示「没有会话的工作区」**，只在 [`WorkspaceDiffBase::Uncommitted`]
    /// 与 [`WorkspaceDiffBase::BaseRef`] 下合法（结果按 `workspace_id` 解析）。
    /// [`WorkspaceDiffBase::Checkpoint`] 必须带会话作用域，空串一律拒绝。
    /// 结果原样回填同一取值，便于请求关联。
    pub session_id: String,
    pub base: WorkspaceDiffBase,
    /// 空集表示两端已跟踪集合的全集；非空时精确限定本次范围（≤128 条、总字节 ≤8 KiB）。
    #[serde(default)]
    pub paths: Vec<String>,
}

/// 单侧端点身份。工作树端没有固定提交与树，`commit_oid` / `tree_oid` 为 `None`，
/// 绝不伪造历史身份；`baseline` 仅在固定端点侧有值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDiffEndpoint {
    pub baseline: Option<CheckpointBaseline>,
    pub tree_oid: Option<String>,
    pub commit_oid: Option<String>,
    /// `None` 表示该端点根本没有覆盖清单（可变工作树）；完整性只看结果的 `incomplete_reason`。
    pub coverage: Option<CheckpointCoverageSummary>,
    pub omissions: Vec<CheckpointOmissionRecord>,
    pub state: CheckpointState,
    /// 未纳入比较的工作树路径数（未跟踪 + 被忽略）；只在工作树端非零。
    pub untracked_paths: u32,
}

/// `GetWorkspaceDiff` 结果：文件清单与覆盖/遗漏复用既有 Checkpoint 比较形状，
/// 但端点身份用 [`WorkspaceDiffEndpoint`]，从而不把可变工作树伪装成固定端点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDiffResult {
    pub workspace_id: String,
    pub session_id: String,
    pub base: WorkspaceDiffBase,
    pub from: WorkspaceDiffEndpoint,
    pub to: WorkspaceDiffEndpoint,
    pub coverage: CheckpointCoverageSummary,
    pub omissions: Vec<CheckpointOmissionRecord>,
    pub incomplete_reason: Option<CheckpointDiffIncompleteReason>,
    pub files: Vec<CheckpointDiffFileSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadDiffReviewRequest {
    pub workspace_id: String,
    /// 与 [`WorkspaceDiffRequest::session_id`] 同一语义：空串只在无会话的
    /// `Uncommitted` / `BaseRef` 基准下合法，`Checkpoint` 基准必须带会话。
    pub session_id: String,
    pub base: WorkspaceDiffBase,
    /// 仓库相对路径形态始终是 `/` 分隔的仓库相对路径，不接受绝对路径与 `..`。
    pub path: String,
}

/// `patch` 为 `None` 的稳定原因。行文本要么完整返回，要么显式说明为何不返回。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffReviewSkipReason {
    /// 补丁触及单文件 1 MiB 硬上限，整体不返回（不返回半份补丁）。
    ReviewBudget,
    /// 该文件在 Git 侧被判为二进制，行文本无意义。
    BinaryContent,
    /// 该路径在两端之间没有差异。
    Unchanged,
    /// 补丁含非 UTF-8 字节，无法作为行文本安全搬运。
    UnsupportedEncoding,
}

impl DiffReviewSkipReason {
    /// 服务端已持有内容但因预算或编码未能完整返回。
    #[must_use]
    pub const fn withholds_content(self) -> bool {
        matches!(self, Self::ReviewBudget | Self::UnsupportedEncoding)
    }
}

/// 单文件审阅结果：真实行文本 + 端点身份（供客户端丢弃陈旧响应）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffReviewPayload {
    pub workspace_id: String,
    pub session_id: String,
    pub base: WorkspaceDiffBase,
    pub path: String,
    pub previous_path: Option<String>,
    pub kind: GitPathChangeKind,
    pub binary: bool,
    /// `None` 时必须同时给出 `skip_reason`，不得用统计或空串冒充行文本。
    pub patch: Option<String>,
    /// 实际返回的补丁字节数；`patch` 为 `None` 时为 0。
    pub patch_bytes: u64,
    /// 严格等于 `skip_reason.is_some_and(withholds_content)`。
    pub truncated: bool,
    pub skip_reason: Option<DiffReviewSkipReason>,
    pub base_commit_oid: Option<String>,
    pub base_tree_oid: Option<String>,
    /// 工作树端没有固定提交，恒为 `None`。
    pub head_commit_oid: Option<String>,
    pub head_tree_oid: Option<String>,
    pub observed_at: DateTime<Utc>,
}

/// 文件树枚举请求。所有上限只能收紧：服务端硬上限为 20 000 条 / 2 MiB / 深度 32。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFileTreeRequest {
    pub workspace_id: String,
    /// 仓库相对目录前缀；`None` 或空串表示根，非空时必须以 `/` 结尾。
    #[serde(default)]
    pub directory_prefix: Option<String>,
    #[serde(default)]
    pub max_entries: Option<u32>,
    #[serde(default)]
    pub max_depth: Option<u32>,
    /// 被忽略项默认关闭：`ignored` 可能含密钥，需客户端显式开启。
    #[serde(default)]
    pub include_ignored: bool,
    /// 未跟踪项默认包含（设计稿要求未跟踪可见）。
    #[serde(default = "include_untracked_default")]
    pub include_untracked: bool,
}

const fn include_untracked_default() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileTreeEntryKind {
    File,
    /// 符号链接只标记，不跟随、不展开。
    Symlink,
    /// 子模块（gitlink）只标记，不递归。
    Submodule,
}

/// 单个条目只描述身份与位置，不携带文件内容。
///
/// 刻意不含 `has_children`：本协议的枚举单位是 Git 索引中的**文件**，目录是客户端按 `/`
/// 派生的结果，逐条 `has_children` 对于文件恒为 false。惰性展开由请求的
/// `directory_prefix` 承担，详见 `docs/dev/desktop-inspector-data-contract-2026-12-01.md`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFileEntry {
    pub path: String,
    pub kind: FileTreeEntryKind,
    pub tracked: bool,
    pub ignored: bool,
    /// 仓库相对深度：顶层文件为 1。
    pub depth: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileTreeIncomplete {
    /// 条目数触及本次上限。
    EntryBudget,
    /// 深度上限裁掉了更深条目。
    DepthBudget,
    /// 路径总字节触及本次上限。
    ByteBudget,
    /// 存在无法安全表示为目标平台原生路径的条目，已跳过并计数。
    PathNotRepresentable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFileTreeResult {
    pub workspace_id: String,
    pub entries: Vec<WorkspaceFileEntry>,
    /// 目录前缀过滤后、预算裁剪前的匹配条目计数。
    pub total_tracked: u32,
    pub total_untracked: u32,
    pub total_ignored: u32,
    /// 严格等于 `incomplete_reason` 非空。
    pub truncated: bool,
    pub incomplete_reason: Vec<FileTreeIncomplete>,
    pub observed_at: DateTime<Utc>,
}

/// 恢复 Safety 的工作树也须创建新计划及新的独立授权。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RewindWorktreeTarget {
    Checkpoint { checkpoint_id: CheckpointId },
    Safety { safety_id: SafetyId },
}

/// 分别指定两个授权域的恢复来源。组合申请时每种动作至多出现一次。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RewindTargetAction {
    /// 恢复指定目标的完整覆盖域，保留当前 index。
    RestoreWorktree { target: RewindWorktreeTarget },
    /// 恢复先前 Safety 的完整原暂存状态。
    RestoreIndex { safety_id: SafetyId },
}

/// 服务端预检得出的完整影响范围，客户端批准时须原样回传。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindActionScope {
    #[serde(flatten)]
    pub action: RewindTargetAction,
    pub paths: Vec<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SafetyRetentionPolicy {
    UntilReleased,
    Until { retain_until: DateTime<Utc> },
}

/// 恢复目录中的句柄，验证状态涵盖本次要求的保护产物和记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetySnapshotHandle {
    pub safety_id: SafetyId,
    pub worktree: SafetyProtectionState,
    pub index: SafetyProtectionState,
    pub retention: SafetyRetentionPolicy,
    pub verification: SafetyVerificationState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPlanBlocker {
    pub code: ErrorCode,
    pub path: Option<String>,
    pub summary: String,
}

/// 工作树和 index 各自预览，便于分别展示 staged 和 unstaged 影响。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPathPreview {
    pub change: GitPathChange,
    pub current_content_digest: Option<String>,
    pub target_blob_oid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPreviewRequest {
    pub workspace_id: String,
    pub session_id: String,
    pub actions: Vec<RewindTargetAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPlanPreview {
    pub operation_id: GitOperationId,
    pub workspace_id: String,
    pub session_id: String,
    pub actions: Vec<RewindActionScope>,
    pub worktree_changes: Vec<RewindPathPreview>,
    pub index_changes: Vec<RewindPathPreview>,
    pub blockers: Vec<GitPlanBlocker>,
    pub estimated_safety_bytes: u64,
    pub plan_digest: String,
    pub expires_at: DateTime<Utc>,
}

/// 仅批准显式列出的动作及其范围，服务端执行前重新核对计划和授权。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindApprovalTicket {
    pub operation_id: GitOperationId,
    pub workspace_id: String,
    pub session_id: String,
    pub approved_actions: Vec<RewindActionScope>,
    pub plan_digest: String,
    pub idempotency_key: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindStage {
    Planned,
    AwaitingApproval,
    Revalidating,
    CapturingSafety,
    SafetyDurable,
    Applying,
    Verifying,
    Completed,
    Rejected,
    Invalidated,
    FailedBeforeApply,
    PartialNeedsRecovery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitContentSource {
    Worktree,
    Index,
    Deletion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitPathRisk {
    SizeLimit,
    Binary,
    SensitiveContent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPathPreview {
    pub change: GitPathChange,
    pub source: CommitContentSource,
    pub content_digest: Option<String>,
    pub size_bytes: Option<u64>,
    pub risks: Vec<CommitPathRisk>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitHook {
    PreCommit,
    PrepareCommitMsg,
    CommitMsg,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitVerificationRequirements {
    pub hooks: Vec<CommitHook>,
    pub hook_adapter_available: bool,
    pub signature_required: bool,
}

/// 发布成功后同步选中文件的 index entry，并保留其余暂存内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitIndexSyncPlan {
    pub install_paths: Vec<String>,
    pub preserve_staged_paths: Vec<String>,
}

/// 以下路径是完整文件集合，包含每条选中重命名的源与目标。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPreviewRequest {
    pub workspace_id: String,
    pub selected_paths: Vec<String>,
    pub message: String,
}

/// 首版只处理完整文件，所有路径和内容来源都由计划摘要绑定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPlanPreview {
    pub operation_id: GitOperationId,
    pub workspace_id: String,
    pub parent_oid: String,
    pub target_branch_ref: String,
    pub selected_paths: Vec<String>,
    pub files: Vec<CommitPathPreview>,
    pub unselected_staged_paths: Vec<GitPathChange>,
    pub replaced_staged_paths: Vec<GitPathChange>,
    pub requirements: CommitVerificationRequirements,
    pub index_sync: CommitIndexSyncPlan,
    pub blockers: Vec<GitPlanBlocker>,
    pub plan_digest: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitApprovalTicket {
    pub operation_id: GitOperationId,
    pub workspace_id: String,
    pub selected_paths: Vec<String>,
    pub plan_digest: String,
    pub idempotency_key: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitStage {
    Planned,
    AwaitingApproval,
    Revalidating,
    StagingPrivateTree,
    PublishReady,
    RefPublished,
    IndexInstalled,
    Completed,
    Rejected,
    Invalidated,
    FailedBeforePublish,
    PartialNeedsRecovery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitOperationKind {
    Checkpoint,
    Rewind,
    StructuredCommit,
}

/// 阶段携带所属类别，避免跨操作混用状态机。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "stage", rename_all = "snake_case")]
pub enum GitOperationStage {
    Checkpoint(CheckpointState),
    Rewind(RewindStage),
    StructuredCommit(CommitStage),
}

impl GitOperationStage {
    #[must_use]
    pub const fn kind(self) -> GitOperationKind {
        match self {
            Self::Checkpoint(_) => GitOperationKind::Checkpoint,
            Self::Rewind(_) => GitOperationKind::Rewind,
            Self::StructuredCommit(_) => GitOperationKind::StructuredCommit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GitOperationLookup {
    OperationId { operation_id: GitOperationId },
    IdempotencyKey { idempotency_key: String },
}

/// 幂等键在授权工作树、会话和操作类别内查找。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitOperationStatusQuery {
    pub workspace_id: String,
    pub session_id: Option<String>,
    pub kind: GitOperationKind,
    pub lookup: GitOperationLookup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPublishedCommit {
    pub branch_ref: String,
    pub commit_oid: String,
    pub paths: Vec<String>,
}

/// 分开记录工作树与 index 的作用范围，以报告部分成功和待核验状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitOperationPathScope {
    pub worktree_paths: Vec<String>,
    pub index_paths: Vec<String>,
}

/// 查询与进度事件共享的脱敏快照，可在进程重启后用于引导恢复。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitOperationRecord {
    pub operation_id: GitOperationId,
    pub workspace_id: String,
    pub session_id: Option<String>,
    pub stage: GitOperationStage,
    pub error_code: Option<ErrorCode>,
    pub published_commit: Option<GitPublishedCommit>,
    pub applied: GitOperationPathScope,
    pub pending_recovery: GitOperationPathScope,
    pub unknown: GitOperationPathScope,
    pub safety: Option<SafetySnapshotHandle>,
    pub ref_published_index_pending: bool,
    pub summary: String,
}
