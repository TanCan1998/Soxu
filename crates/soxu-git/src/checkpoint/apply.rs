//! Rewind 应用与验证（#187 切片 3）。
//!
//! 本模块只实现「先保存、后修改」的执行侧：授权校验通过后先捕获 durable Safety，
//! 进入破坏点前重新核对计划摘要、HEAD、主 index 摘要与逐路径组件/文件身份，再逐动作
//! 应用。每条路径独立记录 `Applied / Skipped / Failed / Unknown`，任何部分失败都如实
//! 返回 [`RewindApplyStatus::PartialNeedsRecovery`]；不自动回滚、不重试、不执行
//! `reset --hard` / `clean` / 切分支，也不在失败后自动执行逆操作。
//!
//! 写入边界只有两处：工作树文件（同目录受控临时文件 → fsync → 平台原子替换）与主
//! index（Safety 记录的原始字节 → 临时文件 → fsync → 原子替换）。HEAD、分支与私有
//! ref 都不在写入范围内。

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use super::capture;
use super::git::{self, Git};
use super::platform::{self, Directory, Entry};
use super::record;
use super::*;
use crate::GitProbe;

const APPLY_SCHEMA_VERSION: u32 = 1;
/// 与 `rewind.rs` 的预览硬上限一致：应用阶段不得放宽预览已受的预算。
const HARD_MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const HARD_MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const HARD_MAX_PATHS: usize = 10_000;
/// 主 index 字节与 Safety 捕获时的读取上限保持一致。
const HARD_MAX_MAIN_INDEX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CONSUMPTION_BYTES: u64 = 1024 * 1024;
const CONSUMPTION_MAGIC: &[u8] = b"SOXU-REWIND-CONSUMPTION\0";
const CONSUMPTION_MAGIC_V2: &[u8] = b"SOXU-REWIND-CONSUMPTION-V2\0";
const CONSUMPTION_PREFIX: &str = "rewind-consumed";
/// Safety 捕获写入的主 index 备份文件名；只接受这个受控名。
const MAIN_INDEX_BACKUP: &str = "main-index";

/// 应用预算。`rewind` 字段必须与签发票据时的预览策略一致，否则计划摘要无法复算；
/// `safety` 是本次应用前捕获 Safety 的零遗漏预算。
#[derive(Debug, Clone)]
pub struct RewindApplyOptions {
    pub state_directory: PathBuf,
    pub rewind: RewindPolicy,
    pub safety: SafetyPolicy,
}

impl RewindApplyOptions {
    #[must_use]
    pub fn new(state_directory: PathBuf) -> Self {
        Self {
            state_directory,
            rewind: RewindPolicy::default(),
            safety: SafetyPolicy::default(),
        }
    }
}

/// 单条路径的应用结果；`Unknown` 表示超时、中止或结果无法核实的现实状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindPathOutcome {
    Applied,
    Skipped,
    Failed,
    Unknown,
}

/// 应用后重新观测到的路径状态；`None` 表示未检查。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RewindObserved {
    Absent,
    Regular { digest: String },
    Special,
    Unreadable { detail: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindPathResult {
    /// 对应 `plan.actions` 的下标，便于宿主按动作分组展示。
    pub action_index: usize,
    pub path: Vec<u8>,
    pub change: RewindChangeKind,
    pub outcome: RewindPathOutcome,
    pub detail: Option<String>,
    /// 应用后现场复核结果；未复核或超时后未检查时为 `None`。
    pub observed_after: Option<RewindObserved>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindApplyStatus {
    /// 每个动作都达到 Applied/Skipped，且 index 恢复（若有）已核实。
    Completed,
    /// 至少一条动作失败/结果未知，或应用后 HEAD、主 index、仓库观察值发生漂移或无法复核；
    /// 必须按报告与 Safety 人工收口，绝不谎报 Completed。
    PartialNeedsRecovery,
    /// 在任何工作树/index 写入之前被拒绝。
    FailedBeforeApply,
}

/// 应用后仓库级观察值的漂移类别；只携带固定脱敏类别，不包含路径或原始 Git 输出。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindObservationDrift {
    /// 应用期间 HEAD 引用或 OID 发生变化。
    HeadChanged,
    /// 主 index 最终摘要与预期不符（非计划内恢复或恢复后被改变）。
    IndexChanged,
    /// 规范工作树根或 Git/公共目录路径发生变化。
    RepositoryPathsChanged,
    /// 目录身份发生变化（即使路径字符串相同）。
    DirectoryIdentityChanged,
    /// 平台能力描述变化。
    PlatformChanged,
    /// 仓库配置摘要变化。
    ConfigurationChanged,
    /// 应用后无法重新采集仓库观察值，HEAD 与主 index 终态未知。
    Unverified,
}

impl RewindObservationDrift {
    /// 固定脱敏详情短语，可安全写入操作记录或返回给宿主。
    #[must_use]
    pub const fn detail_zh(self) -> &'static str {
        match self {
            Self::HeadChanged => "HEAD 在应用期间发生变化",
            Self::IndexChanged => "主 index 在应用期间发生变化",
            Self::RepositoryPathsChanged => "仓库绑定目录路径在应用期间发生变化",
            Self::DirectoryIdentityChanged => "仓库目录身份在应用期间发生变化",
            Self::PlatformChanged => "仓库平台能力描述在应用期间发生变化",
            Self::ConfigurationChanged => "仓库配置摘要在应用期间发生变化",
            Self::Unverified => "应用后无法复核仓库观察值",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindActionOutcome {
    pub action: RewindTargetAction,
    pub status: RewindApplyStatus,
    pub applied: u32,
    pub skipped: u32,
    pub failed: u32,
    pub unknown: u32,
}

/// 应用报告。`safety_id` 在任何 Safety 捕获成功后必定存在，拒绝路径也如实返回。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindApplyReport {
    pub schema_version: u32,
    pub operation_id: String,
    pub plan_digest: String,
    pub approval_digest: Option<String>,
    pub idempotency_key: String,
    pub safety_id: Option<String>,
    pub safety_durable: bool,
    pub status: RewindApplyStatus,
    pub actions: Vec<RewindActionOutcome>,
    pub paths: Vec<RewindPathResult>,
    pub head_before: Option<String>,
    pub head_after: Option<String>,
    pub index_digest_before: Option<String>,
    pub index_digest_after: Option<String>,
    /// 应用后观察值漂移/未知的脱敏类别；非空时状态必为 `PartialNeedsRecovery`。
    #[serde(default)]
    pub observation_drift: Vec<RewindObservationDrift>,
    pub started_at: String,
    pub finished_at: String,
    pub detail: Option<String>,
}

impl std::fmt::Display for RewindApplyReport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = |outcome| {
            self.paths
                .iter()
                .filter(|path| path.outcome == outcome)
                .count()
        };
        write!(
            formatter,
            "{:?}（已应用 {} / 跳过 {} / 失败 {} / 未知 {}）",
            self.status,
            count(RewindPathOutcome::Applied),
            count(RewindPathOutcome::Skipped),
            count(RewindPathOutcome::Failed),
            count(RewindPathOutcome::Unknown),
        )?;
        match self.detail.as_deref() {
            Some(detail) => write!(formatter, "：{detail}"),
            None => Ok(()),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RewindApplyError {
    #[error("Rewind 应用被拒绝，未写入工作树或主 index：{0}")]
    Rejected(Box<RewindApplyReport>),
    #[error("同一工作树已有 Soxu 写操作")]
    Busy,
    #[error("Rewind 应用请求无效：{0}")]
    Invalid(&'static str),
    #[error(transparent)]
    Rewind(#[from] RewindError),
    #[error(transparent)]
    Safety(#[from] SafetyError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("Git 退出码 {code:?}: {stderr:?}")]
    Git { code: Option<i32>, stderr: Vec<u8> },
}

impl From<CheckpointError> for RewindApplyError {
    fn from(error: CheckpointError) -> Self {
        match error {
            CheckpointError::Busy => Self::Busy,
            other => Self::Rewind(RewindError::from(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewindApplyStage {
    /// 只读重显与授权校验已通过，尚未捕获 Safety。
    Authorized,
    /// Safety 已持久化并达到 durable。
    SafetyDurable,
    /// 单写者锁、执行期重核与仓库状态校验已通过，尚未写入任何路径。
    Rechecked,
    /// 已执行全部路径动作，尚未最终复核仓库绑定。
    Applied,
}

impl GitProbe {
    /// 应用一个已批准的 Rewind 计划。
    ///
    /// 顺序固定为：只读重显与授权校验 → 捕获 durable Safety → 取得单写者锁 →
    /// 执行期重核 → 持久化授权消费 → 逐动作应用 → 现场复核。前四步失败均为零写入
    /// 拒绝；进入应用后只如实记录部分失败，不自动回滚。
    pub async fn apply_rewind(
        &self,
        directory: impl AsRef<Path>,
        plan: &RewindPlan,
        ticket: &RewindApprovalTicket,
        options: &RewindApplyOptions,
    ) -> Result<RewindApplyReport, RewindApplyError> {
        self.apply_rewind_observed(directory, plan, ticket, options, |_| {})
            .await
    }

    /// 观测钩子仅用于宿主同步与测试；不得在这里写入应用目录或仓库。
    pub async fn apply_rewind_observed(
        &self,
        directory: impl AsRef<Path>,
        plan: &RewindPlan,
        ticket: &RewindApprovalTicket,
        options: &RewindApplyOptions,
        mut observe: impl FnMut(RewindApplyStage),
    ) -> Result<RewindApplyReport, RewindApplyError> {
        apply(
            self,
            directory.as_ref(),
            plan,
            ticket,
            options,
            &mut observe,
        )
        .await
    }
}

struct Attempt {
    outcome: RewindPathOutcome,
    detail: Option<String>,
}

impl Attempt {
    fn applied(detail: Option<String>) -> Self {
        Self {
            outcome: RewindPathOutcome::Applied,
            detail,
        }
    }
    fn skipped(detail: impl Into<String>) -> Self {
        Self {
            outcome: RewindPathOutcome::Skipped,
            detail: Some(detail.into()),
        }
    }
    fn failed(detail: impl Into<String>) -> Self {
        Self {
            outcome: RewindPathOutcome::Failed,
            detail: Some(detail.into()),
        }
    }
    fn unknown(detail: impl Into<String>) -> Self {
        Self {
            outcome: RewindPathOutcome::Unknown,
            detail: Some(detail.into()),
        }
    }
}

enum Current {
    Absent,
    Regular { digest: String },
    Special,
    TooLarge,
    Unreadable(String),
}

struct Located {
    parent: Directory,
    name: OsString,
}

struct TargetEntry {
    mode: String,
    oid: String,
    blob: bool,
}

struct ApplyContext<'a> {
    probe: &'a GitProbe,
    /// 只读命令使用不存在的占位 index，绝不触碰主 index。
    git: Git<'a>,
    admin: &'a Directory,
    /// 指向主 index 的只读句柄，仅用于 `ls-files` 与摘要复核。
    admin_git: Git<'a>,
    root: &'a Directory,
    state_path: &'a Path,
    indexed: BTreeSet<Vec<u8>>,
    policy: &'a RewindPolicy,
    deadline: Instant,
    workspace_id: &'a str,
    session_id: &'a str,
}

async fn apply(
    probe: &GitProbe,
    directory: &Path,
    plan: &RewindPlan,
    ticket: &RewindApprovalTicket,
    options: &RewindApplyOptions,
    observe: &mut impl FnMut(RewindApplyStage),
) -> Result<RewindApplyReport, RewindApplyError> {
    platform::platform_observation()?;
    validate_policy(&options.rewind)?;
    validate_segment(&plan.operation_id)
        .map_err(|_| RewindApplyError::Invalid("Rewind 操作 ID 不是受控单段标识"))?;
    if !directory.is_absolute() {
        return Err(RewindApplyError::Invalid("应用入口必须是绝对路径"));
    }
    if plan.schema_version != APPLY_SCHEMA_VERSION {
        return Err(RewindApplyError::Invalid("不支持的 Rewind 计划版本"));
    }
    if rewind_plan_digest(plan) != plan.plan_digest {
        return Err(RewindApplyError::Invalid("计划摘要与计划内容不一致"));
    }
    let state = record::state_directory(&options.state_directory)?;
    let root = Directory::open(directory)?;
    let mut report = skeleton(plan, ticket);

    // 1) 只读重显与授权校验：任何失败都在 Safety 捕获与写入之前。
    let revalidated = probe
        .preview_rewind(
            root.path(),
            &RewindPreviewRequest {
                workspace_id: plan.workspace_id.clone(),
                session_id: plan.session_id.clone(),
                actions: plan
                    .actions
                    .iter()
                    .map(|scope| scope.action.clone())
                    .collect(),
            },
            &RewindOptions {
                state_directory: options.state_directory.clone(),
                policy: options.rewind.clone(),
            },
        )
        .await?;
    let consumed = read_consumptions(&state, &plan.operation_id)?
        .into_iter()
        .map(|(entry, _)| entry)
        .collect::<Vec<_>>();
    let approval = match verify_rewind_approval(plan, &revalidated, ticket, &consumed, Utc::now()) {
        Ok(approval) => approval,
        Err(error) => return Err(reject(report, format!("授权校验未通过：{error}"))),
    };
    report.approval_digest = Some(approval.approval_digest.clone());
    if approval.actions.len() != plan.actions.len() {
        return Err(reject(report, "批准的动作集合与计划不一致".to_owned()));
    }
    observe(RewindApplyStage::Authorized);

    // 2) 先保存：Safety 必须零遗漏并达到 durable，否则整次拒绝且零写入。
    let safety_options = SafetyOptions {
        state_directory: options.state_directory.clone(),
        scope: CheckpointScope::from_ids(plan.workspace_id.clone(), plan.session_id.clone())?,
        policy: options.safety.clone(),
        retention: SafetyRetentionPolicy::UntilReleased,
        // 恢复域可能包含将被删除/覆盖的 untracked 路径；宁可整次阻断也不遗漏保护。
        untracked: SafetyUntrackedPolicy::IncludeUnignored,
    };
    let safety = match probe
        .capture_safety_snapshot(root.path(), &safety_options)
        .await
    {
        Ok(record) => record,
        Err(SafetyError::Busy) => return Err(RewindApplyError::Busy),
        Err(error) => {
            return Err(reject(
                report,
                format!("Safety 捕获失败，整次拒绝：{error}"),
            ));
        }
    };
    report.safety_id = Some(safety.operation_id.clone());
    report.safety_durable = safety.durable();
    if !safety.durable() {
        return Err(reject(
            report,
            "Safety 未达到 durable 状态，拒绝应用".to_owned(),
        ));
    }
    observe(RewindApplyStage::SafetyDurable);

    // 3) 单写者：与 Safety 捕获同用途的 `safety-<digest>` 锁。
    let placeholder = state.path().join(format!("apply-{}.index", git::id()));
    let git = Git {
        probe,
        root: root.path(),
        index: &placeholder,
        hooks: state.path(),
        deadline: Instant::now() + options.rewind.total_timeout,
        max_output: options.rewind.max_output_bytes,
        timeout: options.rewind.command_timeout,
    };
    let lock_digest = match git
        .digest(
            &platform::git_name(root.path().as_os_str())
                .ok_or(RewindApplyError::Invalid("工作树路径编码"))?,
        )
        .await
    {
        Ok(digest) => digest,
        Err(error) => return Err(reject(report, format!("无法计算单写者锁标识：{error}"))),
    };
    let _lock = match acquire_writer(&state, &lock_digest) {
        Ok(lock) => lock,
        Err(RewindApplyError::Busy) => return Err(RewindApplyError::Busy),
        Err(error) => return Err(reject(report, format!("无法取得单写者锁：{error}"))),
    };

    // 4) 执行期重核：计划摘要、HEAD、主 index、仓库身份与状态。
    let observation = match capture::observation(&git, &root).await {
        Ok(observation) => observation,
        Err(error) => return Err(reject(report, format!("执行期重核失败：{error}"))),
    };
    if let Err(detail) = bindings_match(&observation, &plan.bindings) {
        return Err(reject(report, format!("执行期重核失败：{detail}")));
    }
    if root.verify().is_err() {
        return Err(reject(
            report,
            "执行期重核失败：工作树目录身份已变化".to_owned(),
        ));
    }
    let admin = match Directory::open(&observation.git_dir) {
        Ok(admin) => admin,
        Err(error) => {
            return Err(reject(
                report,
                format!("无法打开 Git 目录：{}", error.kind()),
            ));
        }
    };
    if let Err(error) = capture::validate_repository(&git, &admin).await {
        return Err(reject(report, format!("仓库状态不支持 Rewind：{error}")));
    }
    report.head_before = head_oid(&observation);
    report.index_digest_before = observation.index_digest.clone();
    report.head_after = report.head_before.clone();
    report.index_digest_after = report.index_digest_before.clone();
    observe(RewindApplyStage::Rechecked);

    // 5) 消费授权：写入任何路径之前持久化，崩溃后也不会重放。
    let main_index_path = admin.path().join("index");
    let admin_git = Git {
        index: &main_index_path,
        ..git
    };
    let indexed = match index_paths(&admin_git).await {
        Ok(indexed) => indexed,
        Err(error) => return Err(reject(report, format!("无法枚举主 index：{error}"))),
    };
    if let Err(error) = record_consumption(&state, &approval, &safety.operation_id) {
        return Err(reject(report, format!("无法持久化授权消费：{error}")));
    }
    let context = ApplyContext {
        probe,
        git,
        admin: &admin,
        admin_git,
        root: &root,
        state_path: state.path(),
        indexed,
        policy: &options.rewind,
        deadline: Instant::now() + options.rewind.total_timeout,
        workspace_id: &plan.workspace_id,
        session_id: &plan.session_id,
    };

    let mut results: Vec<RewindPathResult> = Vec::new();
    let mut abort: Option<String> = None;
    // 计划内 RestoreIndex 成功恢复并核实后的目标摘要；None 表示主 index 预期保持不变。
    let mut expected_index_after: Option<Option<String>> = None;
    for (action_index, scope) in plan.actions.iter().enumerate() {
        if let Some(detail) = abort.as_deref() {
            push_remaining(scope, action_index, plan, &mut results, detail);
            continue;
        }
        let stop = match &scope.action {
            RewindTargetAction::RestoreWorktree { .. } => {
                worktree_action(&context, action_index, scope, plan, &mut results).await
            }
            RewindTargetAction::RestoreIndex { .. } => {
                index_action(
                    &context,
                    action_index,
                    scope,
                    plan,
                    &mut results,
                    &mut expected_index_after,
                )
                .await
            }
        };
        if stop.is_some() {
            abort = stop;
        }
    }

    // 6) 现场复核：先完成逐路径观测，再对所有仓库绑定进行最终复核。
    // 计划内 RestoreIndex 成功时，仅替换预期 index 摘要，其他绑定始终不变。
    for result in &mut results {
        if result.observed_after.is_none() {
            result.observed_after = Some(observe_after(&context, &result.path).await);
        }
    }
    observe(RewindApplyStage::Applied);
    match capture::observation(&context.git, context.root).await {
        Ok(after) => {
            report.head_after = head_oid(&after);
            report.index_digest_after = after.index_digest.clone();
            let expected_index =
                expected_index_after.unwrap_or_else(|| report.index_digest_before.clone());
            report.observation_drift = binding_drifts(&after, &plan.bindings, &expected_index);
        }
        Err(_) => {
            report.head_after = None;
            report.index_digest_after = None;
            report
                .observation_drift
                .push(RewindObservationDrift::Unverified);
        }
    }
    report.paths = results;
    report.actions = summarize(plan, &report.paths);
    let actions_clean = report.actions.iter().all(|action| {
        action.status == RewindApplyStatus::Completed && action.failed == 0 && action.unknown == 0
    });
    if actions_clean && report.observation_drift.is_empty() {
        report.status = RewindApplyStatus::Completed;
    } else {
        report.status = RewindApplyStatus::PartialNeedsRecovery;
    }
    if !report.observation_drift.is_empty() {
        let drift = report
            .observation_drift
            .iter()
            .map(|item| item.detail_zh())
            .collect::<Vec<_>>()
            .join("；");
        report.detail = Some(match report.detail.take() {
            Some(existing) => format!("{existing}；{drift}"),
            None => drift,
        });
    }
    if let Some(detail) = abort {
        report.detail = Some(match report.detail {
            Some(existing) => format!("{existing}；{detail}"),
            None => detail,
        });
    }
    report.finished_at = now();
    Ok(report)
}

fn skeleton(plan: &RewindPlan, ticket: &RewindApprovalTicket) -> RewindApplyReport {
    let stamp = now();
    RewindApplyReport {
        schema_version: APPLY_SCHEMA_VERSION,
        operation_id: plan.operation_id.clone(),
        plan_digest: plan.plan_digest.clone(),
        approval_digest: None,
        idempotency_key: ticket.idempotency_key.clone(),
        safety_id: None,
        safety_durable: false,
        status: RewindApplyStatus::FailedBeforeApply,
        actions: Vec::new(),
        paths: Vec::new(),
        head_before: None,
        head_after: None,
        index_digest_before: None,
        index_digest_after: None,
        observation_drift: Vec::new(),
        started_at: stamp.clone(),
        finished_at: stamp,
        detail: None,
    }
}

fn reject(mut report: RewindApplyReport, detail: String) -> RewindApplyError {
    report.status = RewindApplyStatus::FailedBeforeApply;
    report.detail = Some(detail);
    report.finished_at = now();
    RewindApplyError::Rejected(Box::new(report))
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn validate_policy(policy: &RewindPolicy) -> Result<(), RewindApplyError> {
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
    {
        return Err(RewindApplyError::Invalid("应用预算超过首版硬上限"));
    }
    Ok(())
}

fn validate_segment(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 128
        || value.contains(['/', '\\', '\0'])
        || value == "."
        || value == ".."
        || value.chars().any(char::is_control)
    {
        return Err("目标 ID 不是受控单段标识".to_owned());
    }
    Ok(())
}

fn head_oid(observation: &CheckpointObservation) -> Option<String> {
    let at = observation.head.iter().position(|byte| *byte == 0)?;
    let oid = &observation.head[at + 1..];
    (!oid.is_empty()).then(|| String::from_utf8_lossy(oid).into_owned())
}

fn bindings_match(
    observation: &CheckpointObservation,
    bindings: &RewindPlanBindings,
) -> Result<(), String> {
    match binding_drifts(observation, bindings, &bindings.index_digest).first() {
        Some(drift) => Err(drift.detail_zh().to_owned()),
        None => Ok(()),
    }
}

/// 写前与写后共享同一绑定矩阵；唯一可替换的期望值是批准的 index 恢复摘要。
fn binding_drifts(
    observation: &CheckpointObservation,
    bindings: &RewindPlanBindings,
    expected_index: &Option<String>,
) -> Vec<RewindObservationDrift> {
    use RewindObservationDrift as Drift;
    let mut drifts = Vec::new();
    if observation.worktree_root != bindings.worktree_root
        || observation.git_dir != bindings.git_dir
        || observation.common_dir != bindings.common_dir
    {
        drifts.push(Drift::RepositoryPathsChanged);
    }
    if observation.directory_identity != bindings.directory_identity {
        drifts.push(Drift::DirectoryIdentityChanged);
    }
    if observation.platform != bindings.platform {
        drifts.push(Drift::PlatformChanged);
    }
    if observation.configuration_digest != bindings.configuration_digest {
        drifts.push(Drift::ConfigurationChanged);
    }
    let (head_ref, head) = split_head(&observation.head);
    if head_ref != bindings.head_ref || head != bindings.head_oid {
        drifts.push(Drift::HeadChanged);
    }
    if &observation.index_digest != expected_index {
        drifts.push(Drift::IndexChanged);
    }
    drifts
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

fn consumption_label(operation_id: &str) -> String {
    format!("{CONSUMPTION_PREFIX}-{operation_id}")
}

fn read_consumptions(
    state: &Directory,
    operation_id: &str,
) -> Result<Vec<(RewindConsumption, Option<String>)>, RewindApplyError> {
    let label = consumption_label(operation_id);
    match state.entry(Path::new(&label))? {
        Entry::Absent => Ok(Vec::new()),
        Entry::Special => Err(RewindApplyError::Invalid("消费记录不是普通文件")),
        Entry::Regular(mut file) => {
            let (bytes, _) = platform::read_bounded(&mut file, MAX_CONSUMPTION_BYTES)?
                .ok_or(RewindApplyError::Invalid("消费记录超出上限"))?;
            decode_consumptions(&bytes)
        }
    }
}

fn decode_consumptions(
    bytes: &[u8],
) -> Result<Vec<(RewindConsumption, Option<String>)>, RewindApplyError> {
    let (body, has_safety) = if let Some(body) = bytes.strip_prefix(CONSUMPTION_MAGIC_V2) {
        (body, true)
    } else {
        (
            bytes
                .strip_prefix(CONSUMPTION_MAGIC)
                .ok_or(RewindApplyError::Invalid("消费记录格式无效"))?,
            false,
        )
    };
    let mut reader = body;
    let count = take_number(&mut reader)?;
    if count > 64 {
        return Err(RewindApplyError::Invalid("消费记录条目数异常"));
    }
    let mut entries = Vec::new();
    for _ in 0..count {
        let entry = RewindConsumption {
            operation_id: take_text(&mut reader)?,
            idempotency_key: take_text(&mut reader)?,
            approval_digest: take_text(&mut reader)?,
        };
        let safety = if has_safety {
            let id = take_text(&mut reader)?;
            if id.is_empty() {
                None
            } else {
                validate_segment(&id).map_err(|_| RewindApplyError::Invalid("Safety 标识无效"))?;
                Some(id)
            }
        } else {
            None
        };
        entries.push((entry, safety));
    }
    if !reader.is_empty() {
        return Err(RewindApplyError::Invalid("消费记录存在多余字节"));
    }
    Ok(entries)
}

fn take_number(bytes: &mut &[u8]) -> Result<u64, RewindApplyError> {
    if bytes.len() < 8 {
        return Err(RewindApplyError::Invalid("消费记录被截断"));
    }
    let mut value = [0_u8; 8];
    value.copy_from_slice(&bytes[..8]);
    *bytes = &bytes[8..];
    Ok(u64::from_be_bytes(value))
}

fn take_text(bytes: &mut &[u8]) -> Result<String, RewindApplyError> {
    let length = usize::try_from(take_number(bytes)?)
        .map_err(|_| RewindApplyError::Invalid("消费记录长度异常"))?;
    if bytes.len() < length {
        return Err(RewindApplyError::Invalid("消费记录被截断"));
    }
    let (value, rest) = bytes.split_at(length);
    *bytes = rest;
    String::from_utf8(value.to_vec()).map_err(|_| RewindApplyError::Invalid("消费记录编码无效"))
}

fn record_consumption(
    state: &Directory,
    approval: &RewindApproval,
    safety_id: &str,
) -> Result<(), RewindApplyError> {
    let mut entries = read_consumptions(state, &approval.operation_id)?;
    let consumption = approval.consumption();
    if entries.iter().any(|(entry, _)| entry == &consumption) {
        return Err(RewindApplyError::Invalid("授权票据已被消费"));
    }
    entries.push((consumption, Some(safety_id.to_owned())));
    let mut bytes = CONSUMPTION_MAGIC_V2.to_vec();
    bytes.extend_from_slice(&(entries.len() as u64).to_be_bytes());
    for (entry, safety) in &entries {
        for value in [
            entry.operation_id.as_str(),
            &entry.idempotency_key,
            &entry.approval_digest,
            safety.as_deref().unwrap_or(""),
        ] {
            bytes.extend_from_slice(&(value.len() as u64).to_be_bytes());
            bytes.extend_from_slice(value.as_bytes());
        }
    }
    write_state_payload(state, &consumption_label(&approval.operation_id), &bytes)
}

/// 查询已消费授权绑定的 durable Safety；旧格式没有 Safety 时返回 None。
pub fn rewind_consumed_safety(
    state_directory: &Path,
    operation_id: &str,
    idempotency_key: &str,
) -> Result<Option<String>, RewindApplyError> {
    validate_segment(operation_id).map_err(|_| RewindApplyError::Invalid("操作标识无效"))?;
    let state = record::state_directory(state_directory)?;
    Ok(read_consumptions(&state, operation_id)?
        .into_iter()
        .find_map(|(entry, safety)| {
            (entry.operation_id == operation_id && entry.idempotency_key == idempotency_key)
                .then_some(safety)
                .flatten()
        }))
}

/// 临时文件 → fsync → 原子替换 → 同步目录；中断只留上一个完整记录。
fn write_state_payload(
    state: &Directory,
    label: &str,
    payload: &[u8],
) -> Result<(), RewindApplyError> {
    state.verify()?;
    let temporary = state
        .anchored()
        .join(format!(".{label}.pending-{}", git::id()));
    let destination = state.anchored().join(label);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    if let Err(error) = file.write_all(payload).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    drop(file);
    if let Err(error) = fs::rename(&temporary, &destination) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    state.sync()?;
    Ok(())
}

/// 与 Safety 捕获同用途的 `safety-<digest>` 锁：第二个应用在破坏点之前得到 `Busy`。
fn acquire_writer(state: &Directory, digest: &str) -> Result<File, RewindApplyError> {
    let path = state.anchored().join(format!("safety-{digest}.lock"));
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(0o400000 | 0o4000);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(3).custom_flags(0x0020_0000);
    }
    let lock = options.open(path)?;
    if !platform::is_regular(&lock.metadata()?) {
        return Err(RewindApplyError::Invalid("无效的应用锁"));
    }
    lock.try_lock().map_err(|error| match error {
        std::fs::TryLockError::WouldBlock => RewindApplyError::Busy,
        std::fs::TryLockError::Error(error) => error.into(),
    })?;
    Ok(lock)
}

async fn index_paths(git: &Git<'_>) -> Result<BTreeSet<Vec<u8>>, RewindApplyError> {
    let listed = git.run(&git::strings(&["ls-files", "-z"]), None).await?;
    Ok(listed
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .map(<[u8]>::to_vec)
        .collect())
}

async fn tree_entries(
    git: &Git<'_>,
    tree: &str,
) -> Result<BTreeMap<Vec<u8>, TargetEntry>, RewindApplyError> {
    let listed = git
        .text(&["ls-tree", "-r", "-z", "--full-tree", tree])
        .await?;
    let mut entries = BTreeMap::new();
    for record in listed.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
        let at = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or(RewindApplyError::Invalid("tree 条目缺少路径分隔"))?;
        let fields = record[..at].split(|byte| *byte == b' ').collect::<Vec<_>>();
        if fields.len() != 3 {
            return Err(RewindApplyError::Invalid("tree 条目字段数不正确"));
        }
        let path = record[at + 1..].to_vec();
        capture::safe_path(&path)?;
        entries.insert(
            path,
            TargetEntry {
                mode: String::from_utf8(fields[0].to_vec())
                    .map_err(|_| RewindApplyError::Invalid("tree 模式编码"))?,
                oid: String::from_utf8(fields[2].to_vec())
                    .map_err(|_| RewindApplyError::Invalid("tree OID 编码"))?,
                blob: fields[1] == b"blob",
            },
        );
    }
    Ok(entries)
}

fn regular_mode(mode: &str) -> bool {
    mode == "100644" || mode == "100755"
}

fn push_remaining(
    scope: &RewindActionScope,
    action_index: usize,
    plan: &RewindPlan,
    results: &mut Vec<RewindPathResult>,
    detail: &str,
) {
    for path in &scope.paths {
        let change = preview_of(plan, &scope.action, path)
            .map(|preview| preview.change)
            .unwrap_or(RewindChangeKind::Unchanged);
        results.push(RewindPathResult {
            action_index,
            path: path.clone(),
            change,
            outcome: RewindPathOutcome::Unknown,
            detail: Some(format!("未执行（{detail}）")),
            observed_after: None,
        });
    }
}

fn preview_of<'a>(
    plan: &'a RewindPlan,
    action: &RewindTargetAction,
    path: &[u8],
) -> Option<&'a RewindPathPreview> {
    let previews = match action {
        RewindTargetAction::RestoreWorktree { .. } => &plan.worktree_changes,
        RewindTargetAction::RestoreIndex { .. } => &plan.index_changes,
    };
    previews.iter().find(|preview| preview.path == path)
}

async fn worktree_action(
    context: &ApplyContext<'_>,
    action_index: usize,
    scope: &RewindActionScope,
    plan: &RewindPlan,
    results: &mut Vec<RewindPathResult>,
) -> Option<String> {
    let RewindTargetAction::RestoreWorktree { target } = &scope.action else {
        return Some("动作与恢复域不一致".to_owned());
    };
    let tree = match target {
        RewindWorktreeTarget::Checkpoint { checkpoint_id } => {
            if let Err(detail) = validate_segment(checkpoint_id) {
                return Some(detail);
            }
            let directory = context.state_path.join(checkpoint_id);
            match context
                .probe
                .inspect_checkpoint(context.root.path(), &directory)
                .await
            {
                Ok(record) => {
                    if record.workspace_id != context.workspace_id
                        || record.session_id != context.session_id
                    {
                        return Some("Checkpoint 目标属于其他工作区或会话".to_owned());
                    }
                    if record.lifecycle != CheckpointLifecycle::Published {
                        return Some("Checkpoint 目标尚未发布".to_owned());
                    }
                    if !record.coverage.complete {
                        return Some("Checkpoint 目标覆盖不完整".to_owned());
                    }
                    record.worktree_tree_oid
                }
                Err(error) => return Some(format!("Checkpoint 目标不可用：{error}")),
            }
        }
        RewindWorktreeTarget::Safety { safety_id } => {
            if let Err(detail) = validate_segment(safety_id) {
                return Some(detail);
            }
            let directory = context.state_path.join(safety_id);
            match context
                .probe
                .inspect_safety_snapshot(context.root.path(), &directory)
                .await
            {
                Ok(record) => {
                    if record.workspace_id != context.workspace_id
                        || record.session_id != context.session_id
                    {
                        return Some("Safety 目标属于其他工作区或会话".to_owned());
                    }
                    if !record.durable() {
                        return Some("Safety 目标未达到 durable".to_owned());
                    }
                    if !record.coverage.complete {
                        return Some("Safety 目标覆盖不完整".to_owned());
                    }
                    record.worktree_tree_oid
                }
                Err(error) => return Some(format!("Safety 目标不可用：{error}")),
            }
        }
    };
    let entries = match tree_entries(&context.git, &tree).await {
        Ok(entries) => entries,
        Err(error) => return Some(format!("无法读取目标树：{error}")),
    };
    for path in &scope.paths {
        if Instant::now() >= context.deadline {
            return Some("超过应用总时限".to_owned());
        }
        let Some(preview) = preview_of(plan, &scope.action, path) else {
            results.push(failed(
                action_index,
                path,
                RewindChangeKind::Unchanged,
                "计划缺少该路径的预览",
            ));
            continue;
        };
        let target = entries.get(path);
        let target_oid = target.map(|entry| entry.oid.clone());
        if target_oid != preview.target_blob_oid {
            results.push(failed(
                action_index,
                path,
                preview.change,
                "目标树与计划预览的 OID 不一致",
            ));
            continue;
        }
        if let Some(entry) = target
            && (!entry.blob || !regular_mode(&entry.mode))
        {
            results.push(failed(
                action_index,
                path,
                preview.change,
                "目标条目不是普通文件，首版不能忠实恢复",
            ));
            continue;
        }
        let relative = match capture::safe_path(path) {
            Ok(relative) => relative,
            Err(_) => {
                results.push(failed(
                    action_index,
                    path,
                    preview.change,
                    "路径越界或含歧义组件",
                ));
                continue;
            }
        };
        if context.root.verify().is_err() {
            return Some("工作树目录身份发生变化".to_owned());
        }
        let attempt = worktree_path(context, &relative, preview, target).await;
        results.push(RewindPathResult {
            action_index,
            path: path.clone(),
            change: preview.change,
            outcome: attempt.outcome,
            detail: attempt.detail,
            observed_after: None,
        });
    }
    None
}

async fn worktree_path(
    context: &ApplyContext<'_>,
    relative: &Path,
    preview: &RewindPathPreview,
    target: Option<&TargetEntry>,
) -> Attempt {
    // ignored 且不在 index 中的路径属于域外内容，绝不写入或删除。
    if !context.indexed.contains(&preview.path) {
        match capture::ignored(&context.admin_git, &preview.path, false).await {
            Ok(true) => return Attempt::skipped("路径当前为 ignored，不在恢复域内"),
            Ok(false) => {}
            Err(error) => return Attempt::failed(format!("无法确认 ignore 规则：{error}")),
        }
    }
    let located = match locate(context.root, relative) {
        Ok(located) => located,
        Err(detail) => return Attempt::failed(detail),
    };
    if located.parent.verify().is_err() {
        return Attempt::failed("路径组件身份在应用前发生变化");
    }
    let current = current_state(context, &located).await;
    let expected = preview.current_content_digest.as_deref();
    match preview.change {
        RewindChangeKind::Unchanged => match (&current, preview.target_blob_oid.as_deref()) {
            (Current::Regular { digest }, Some(target)) if digest == target => {
                Attempt::skipped("恢复后保持不变")
            }
            (Current::Absent, None) => Attempt::skipped("恢复后保持不存在"),
            (Current::Unreadable(detail), _) => Attempt::failed(detail.clone()),
            (Current::Special, _) => {
                Attempt::failed("路径当前不是普通文件（符号链接/重解析点/特殊对象）")
            }
            (Current::TooLarge, _) => Attempt::failed("当前文件超过单文件预算"),
            _ => Attempt::failed("路径内容在计划之后发生变化"),
        },
        RewindChangeKind::Added | RewindChangeKind::Replaced => {
            match (&current, preview.change) {
                (Current::Unreadable(detail), _) => return Attempt::failed(detail.clone()),
                (Current::Special, _) => {
                    return Attempt::failed("路径当前不是普通文件（符号链接/重解析点/特殊对象）");
                }
                (Current::TooLarge, _) => return Attempt::failed("当前文件超过单文件预算"),
                (Current::Regular { .. }, RewindChangeKind::Added) => {
                    return Attempt::failed("计划之后出现同名文件，拒绝覆盖");
                }
                (Current::Absent, RewindChangeKind::Replaced) => {
                    return Attempt::failed("计划之后路径被删除，拒绝隐式重建");
                }
                (Current::Regular { digest, .. }, _) if Some(digest.as_str()) != expected => {
                    return Attempt::failed("当前内容与计划摘要不一致，拒绝覆盖");
                }
                (Current::Absent, RewindChangeKind::Added) if expected.is_some() => {
                    return Attempt::failed("预览记录与当前状态不一致");
                }
                _ => {}
            }
            let Some(oid) = preview.target_blob_oid.clone() else {
                return Attempt::failed("计划缺少目标 blob");
            };
            match capture::attributes_for(&context.admin_git, &preview.path).await {
                Ok(attributes) => {
                    if capture::transformation(&attributes).is_some() {
                        return Attempt::failed("目标路径配置了过滤器或编码转换，写入不可忠实");
                    }
                }
                Err(error) => return Attempt::failed(format!("无法确认路径属性：{error}")),
            }
            let bytes = match blob_bytes(&context.git, &oid, context.policy.max_file_bytes).await {
                Ok(bytes) => bytes,
                Err(detail) => return Attempt::failed(detail),
            };
            match context.git.digest(&bytes).await {
                Ok(digest) if digest == oid => {}
                Ok(_) => return Attempt::failed("目标 blob 内容与 OID 不一致"),
                Err(error) => return Attempt::failed(format!("无法核对目标 blob：{error}")),
            }
            if located.parent.verify().is_err() {
                return Attempt::failed("父目录身份在写入前发生变化");
            }
            // 写前最后一次逐路径重核：类型、内容摘要与占用。
            match (&current_state(context, &located).await, &current) {
                (Current::Regular { digest }, Current::Regular { digest: before })
                    if digest == before => {}
                (Current::Absent, Current::Absent) => {}
                (Current::Unreadable(detail), _) => return Attempt::failed(detail.clone()),
                (Current::Special, _) => {
                    return Attempt::failed("路径在核查后变为符号链接或特殊对象");
                }
                _ => return Attempt::failed("路径在核查后发生变化"),
            }
            let executable = target.is_some_and(|entry| entry.mode == "100755");
            if let Err(error) =
                write_replacement(&located.parent, &located.name, &bytes, executable)
            {
                let observed = observe_located(context, &located).await;
                return match observed {
                    RewindObserved::Regular { digest } if digest == oid => {
                        Attempt::applied(Some(format!("原子替换已完成（重命名返回 {error}）")))
                    }
                    other => {
                        Attempt::unknown(format!("替换结果无法核实（{error}），当前状态 {other:?}"))
                    }
                };
            }
            match observe_located(context, &located).await {
                RewindObserved::Regular { digest } if digest == oid => Attempt::applied(None),
                other => Attempt::failed(format!("写入后复核不一致，当前状态 {other:?}")),
            }
        }
        RewindChangeKind::Deleted => {
            match (&current, expected) {
                (Current::Unreadable(detail), _) => return Attempt::failed(detail.clone()),
                (Current::Special, _) => {
                    return Attempt::failed("路径当前不是普通文件（符号链接/重解析点/特殊对象）");
                }
                (Current::Absent, _) => return Attempt::failed("路径在计划之后已不存在"),
                (Current::TooLarge, _) => return Attempt::failed("当前文件超过单文件预算"),
                (Current::Regular { digest }, Some(expected)) if digest == expected => {}
                _ => return Attempt::failed("当前内容与计划摘要不一致，拒绝删除"),
            }
            if located.parent.verify().is_err() {
                return Attempt::failed("父目录身份在删除前发生变化");
            }
            match current_state(context, &located).await {
                Current::Regular { digest } if Some(digest.as_str()) == expected => {}
                _ => return Attempt::failed("路径在核查后发生变化，拒绝删除"),
            }
            // 只删这一条已授权且已被 Safety 备份的路径；不做目录级清理。
            let destination = located.parent.anchored().join(&located.name);
            if let Err(error) = fs::remove_file(&destination) {
                let observed = observe_located(context, &located).await;
                return match observed {
                    RewindObserved::Absent => {
                        Attempt::applied(Some(format!("删除已完成（返回 {error}）")))
                    }
                    other => {
                        Attempt::unknown(format!("删除结果无法核实（{error}），当前状态 {other:?}"))
                    }
                };
            }
            if let Err(error) = located.parent.sync() {
                return Attempt::unknown(format!("删除后无法同步目录：{error}"));
            }
            match observe_located(context, &located).await {
                RewindObserved::Absent => Attempt::applied(None),
                other => Attempt::failed(format!("删除后复核发现路径仍存在：{other:?}")),
            }
        }
    }
}

fn locate(root: &Directory, relative: &Path) -> Result<Located, String> {
    let mut parent = Directory::open(root.path())
        .map_err(|error| format!("无法重新打开工作树：{}", error.kind()))?;
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err("路径组件越界或含歧义".to_owned());
        };
        if components.peek().is_none() {
            return Ok(Located {
                parent,
                name: name.to_owned(),
            });
        }
        let child = parent.child(name).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => "路径父目录不存在".to_owned(),
            kind => format!("无法打开路径组件：{kind}"),
        })?;
        if platform::metadata_if_present(&child.anchored().join(".git"))
            .map_err(|error| format!("无法核对路径组件：{}", error.kind()))?
            .is_some()
        {
            return Err("路径穿过嵌套仓库，拒绝写入".to_owned());
        }
        parent = child;
    }
    Err("空路径".to_owned())
}

async fn current_state(context: &ApplyContext<'_>, located: &Located) -> Current {
    let path = Path::new(located.name.as_os_str());
    match located.parent.entry(path) {
        Ok(Entry::Absent) => Current::Absent,
        Ok(Entry::Special) => Current::Special,
        Ok(Entry::Regular(mut file)) => {
            match platform::read_bounded(&mut file, context.policy.max_file_bytes) {
                Ok(Some((bytes, _))) => match context.git.digest(&bytes).await {
                    Ok(digest) => Current::Regular { digest },
                    Err(error) => Current::Unreadable(format!("无法计算内容摘要：{error}")),
                },
                Ok(None) => Current::TooLarge,
                Err(CheckpointError::Drift) => {
                    Current::Unreadable("读取期间文件发生变化".to_owned())
                }
                Err(CheckpointError::Io(error)) => {
                    Current::Unreadable(format!("路径不可读或已被占用：{}", error.kind()))
                }
                Err(error) => Current::Unreadable(format!("路径不可读：{error}")),
            }
        }
        Err(error) => Current::Unreadable(format!("路径不可读或已被占用：{}", error.kind())),
    }
}

async fn observe_located(context: &ApplyContext<'_>, located: &Located) -> RewindObserved {
    match current_state(context, located).await {
        Current::Absent => RewindObserved::Absent,
        Current::Regular { digest } => RewindObserved::Regular { digest },
        Current::Special => RewindObserved::Special,
        Current::TooLarge => RewindObserved::Unreadable {
            detail: "超过单文件预算".to_owned(),
        },
        Current::Unreadable(detail) => RewindObserved::Unreadable { detail },
    }
}

async fn observe_after(context: &ApplyContext<'_>, path: &[u8]) -> RewindObserved {
    let Ok(relative) = capture::safe_path(path) else {
        return RewindObserved::Unreadable {
            detail: "路径越界或含歧义组件".to_owned(),
        };
    };
    match locate(context.root, &relative) {
        Ok(located) => observe_located(context, &located).await,
        Err(detail) => RewindObserved::Unreadable { detail },
    }
}

/// 同目录受控临时文件 → fsync → 平台原子替换 → 同步目录。
///
/// Windows 上重命名需要目标文件没有不共享删除的打开句柄；调用方必须已经释放
/// 读取句柄，并且把占用/独占导致的失败如实报告为 `Failed`/`Unknown`。
fn write_replacement(
    parent: &Directory,
    name: &OsStr,
    bytes: &[u8],
    executable: bool,
) -> io::Result<()> {
    let temporary = parent
        .anchored()
        .join(format!(".soxu-rewind-{}.tmp", git::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(if executable { 0o755 } else { 0o644 })
            .custom_flags(0o400000 | 0o4000);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x0020_0000);
    }
    let mut file = options.open(&temporary)?;
    let written = write_and_sync(&mut file, bytes, &temporary, executable);
    if let Err(error) = written {
        drop(file);
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    drop(file);
    let destination = parent.anchored().join(name);
    if let Err(error) = fs::rename(&temporary, &destination) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    parent.sync()
}

fn write_and_sync(file: &mut File, bytes: &[u8], path: &Path, executable: bool) -> io::Result<()> {
    file.write_all(bytes)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            path,
            fs::Permissions::from_mode(if executable { 0o755 } else { 0o644 }),
        )?;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (path, executable);
    file.sync_all()
}

async fn blob_bytes(git: &Git<'_>, oid: &str, limit: u64) -> Result<Vec<u8>, String> {
    let reader = Git {
        max_output: limit.saturating_add(1),
        ..*git
    };
    let bytes = reader
        .run(&git::strings(&["cat-file", "blob", oid]), None)
        .await
        .map_err(|error| format!("无法读取目标 blob：{error}"))?;
    if bytes.len() as u64 > limit {
        return Err("目标 blob 超过单文件预算，不降级为部分写入".to_owned());
    }
    Ok(bytes)
}

async fn index_action(
    context: &ApplyContext<'_>,
    action_index: usize,
    scope: &RewindActionScope,
    plan: &RewindPlan,
    results: &mut Vec<RewindPathResult>,
    expected_index_after: &mut Option<Option<String>>,
) -> Option<String> {
    let RewindTargetAction::RestoreIndex { safety_id } = &scope.action else {
        return Some("动作与恢复域不一致".to_owned());
    };
    if let Err(detail) = validate_segment(safety_id) {
        return Some(detail);
    }
    let directory = context.state_path.join(safety_id);
    let record = match context
        .probe
        .inspect_safety_snapshot(context.root.path(), &directory)
        .await
    {
        Ok(record) => record,
        Err(SafetyError::Invalid(detail)) => {
            return Some(format!("Safety 目标与当前工作树不一致：{detail}"));
        }
        Err(error) => return Some(format!("Safety 目标不可用：{error}")),
    };
    if record.workspace_id != context.workspace_id || record.session_id != context.session_id {
        return Some("Safety 目标属于其他工作区或会话".to_owned());
    }
    if !record.durable() {
        return Some("Safety 目标未达到 durable".to_owned());
    }
    let backup = match index_backup(context, &record).await {
        Ok(backup) => backup,
        Err(detail) => {
            for path in &scope.paths {
                let change = preview_of(plan, &scope.action, path)
                    .map(|preview| preview.change)
                    .unwrap_or(RewindChangeKind::Unchanged);
                results.push(failed(action_index, path, change, &detail));
            }
            return None;
        }
    };
    let expected = plan.bindings.index_digest.clone();
    match main_index_digest(context).await {
        Ok(current) if current == expected => {}
        Ok(_) => return Some("主 index 摘要与计划不一致，拒绝恢复".to_owned()),
        Err(detail) => return Some(detail),
    }
    let outcome = match write_index(context, backup.as_deref()) {
        Ok(()) => match main_index_digest(context).await {
            Ok(current) if current == record.before.index_digest => {
                // 仅当计划内恢复已写入且复核一致时，才允许最终摘要偏离应用前的值。
                *expected_index_after = Some(record.before.index_digest.clone());
                Attempt::applied(None)
            }
            Ok(_) => Attempt::failed("index 恢复后复核摘要不一致"),
            Err(detail) => Attempt::failed(detail),
        },
        Err(detail) => Attempt::failed(detail),
    };
    for path in &scope.paths {
        let change = preview_of(plan, &scope.action, path)
            .map(|preview| preview.change)
            .unwrap_or(RewindChangeKind::Unchanged);
        let (outcome, detail) = match (&outcome.outcome, &outcome.detail) {
            (RewindPathOutcome::Applied, _) if change == RewindChangeKind::Unchanged => (
                RewindPathOutcome::Skipped,
                Some("恢复后保持不变".to_owned()),
            ),
            (RewindPathOutcome::Applied, _) => (
                RewindPathOutcome::Applied,
                Some("随原 index 字节整体恢复".to_owned()),
            ),
            (other, detail) => (*other, detail.clone()),
        };
        results.push(RewindPathResult {
            action_index,
            path: path.clone(),
            change,
            outcome,
            detail,
            observed_after: None,
        });
    }
    None
}

async fn index_backup(
    context: &ApplyContext<'_>,
    record: &SafetySnapshotRecord,
) -> Result<Option<Vec<u8>>, String> {
    let Some(name) = record.main_index_backup.as_deref() else {
        if record.before.index_digest.is_some() {
            return Err("Safety 记录缺少主 index 备份".to_owned());
        }
        return Ok(None);
    };
    if name != MAIN_INDEX_BACKUP {
        return Err("Safety 记录的主 index 备份文件名不受控".to_owned());
    }
    let directory = Directory::open(&context.state_path.join(&record.operation_id))
        .map_err(|error| format!("无法打开 Safety 操作目录：{}", error.kind()))?;
    let bytes = match directory.entry(Path::new(name)) {
        Ok(Entry::Regular(mut file)) => {
            match platform::read_bounded(&mut file, HARD_MAX_MAIN_INDEX_BYTES) {
                Ok(Some((bytes, _))) => bytes,
                Ok(None) => return Err("主 index 备份超出上限".to_owned()),
                Err(error) => return Err(format!("主 index 备份不可读：{error}")),
            }
        }
        Ok(_) => return Err("主 index 备份缺失或不是普通文件".to_owned()),
        Err(error) => return Err(format!("主 index 备份不可读：{}", error.kind())),
    };
    if bytes.len() as u64 != record.main_index_bytes {
        return Err("主 index 备份长度与记录不一致".to_owned());
    }
    let digest = context
        .git
        .digest(&bytes)
        .await
        .map_err(|error| format!("无法计算主 index 备份摘要：{error}"))?;
    if Some(digest.as_str()) != record.before.index_digest.as_deref() {
        return Err("主 index 备份摘要与 Safety 记录不一致".to_owned());
    }
    Ok(Some(bytes))
}

async fn main_index_digest(context: &ApplyContext<'_>) -> Result<Option<String>, String> {
    match context.admin.entry(Path::new("index")) {
        Ok(Entry::Absent) => Ok(None),
        Ok(Entry::Special) => Err("主 index 不是普通文件".to_owned()),
        Ok(Entry::Regular(mut file)) => {
            let bounded = platform::read_bounded(&mut file, HARD_MAX_MAIN_INDEX_BYTES)
                .map_err(|error| format!("主 index 不可读：{error}"))?;
            let (bytes, _) = bounded.ok_or_else(|| "主 index 超出上限".to_owned())?;
            context
                .git
                .digest(&bytes)
                .await
                .map(Some)
                .map_err(|error| format!("无法计算主 index 摘要：{error}"))
        }
        Err(error) => Err(format!("主 index 不可读：{}", error.kind())),
    }
}

/// 用 Safety 记录的原始 index 字节恢复主 index：临时文件 → fsync → 原子替换 → 同步目录。
/// 原 index 不存在时恢复为“不存在”，绝不动 HEAD。
fn write_index(context: &ApplyContext<'_>, backup: Option<&[u8]>) -> Result<(), String> {
    context
        .admin
        .verify()
        .map_err(|error| format!("Git 目录身份发生变化：{error}"))?;
    let destination = context.admin.anchored().join("index");
    match backup {
        Some(bytes) => {
            let temporary = context
                .admin
                .anchored()
                .join(format!(".soxu-index-{}.tmp", git::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o644).custom_flags(0o400000 | 0o4000);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(1).custom_flags(0x0020_0000);
            }
            let mut file = options
                .open(&temporary)
                .map_err(|error| format!("无法创建 index 临时文件：{error}"))?;
            if let Err(error) = write_and_sync(&mut file, bytes, &temporary, false) {
                drop(file);
                let _ = fs::remove_file(&temporary);
                return Err(format!("无法写入 index 临时文件：{error}"));
            }
            drop(file);
            if let Err(error) = fs::rename(&temporary, &destination) {
                let _ = fs::remove_file(&temporary);
                return Err(format!("无法原子替换主 index：{error}"));
            }
        }
        None => match fs::symlink_metadata(&destination) {
            Ok(metadata) if metadata.is_file() => fs::remove_file(&destination)
                .map_err(|error| format!("无法移除主 index：{error}"))?,
            Ok(_) => return Err("主 index 不是普通文件".to_owned()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("无法核对主 index：{}", error.kind())),
        },
    }
    context
        .admin
        .sync()
        .map_err(|error| format!("无法同步 Git 目录：{error}"))
}

fn failed(
    action_index: usize,
    path: &[u8],
    change: RewindChangeKind,
    detail: &str,
) -> RewindPathResult {
    RewindPathResult {
        action_index,
        path: path.to_vec(),
        change,
        outcome: RewindPathOutcome::Failed,
        detail: Some(detail.to_owned()),
        observed_after: None,
    }
}

fn summarize(plan: &RewindPlan, results: &[RewindPathResult]) -> Vec<RewindActionOutcome> {
    plan.actions
        .iter()
        .enumerate()
        .map(|(action_index, scope)| {
            let mut outcome = RewindActionOutcome {
                action: scope.action.clone(),
                status: RewindApplyStatus::Completed,
                applied: 0,
                skipped: 0,
                failed: 0,
                unknown: 0,
            };
            for result in results
                .iter()
                .filter(|result| result.action_index == action_index)
            {
                match result.outcome {
                    RewindPathOutcome::Applied => outcome.applied += 1,
                    RewindPathOutcome::Skipped => outcome.skipped += 1,
                    RewindPathOutcome::Failed => outcome.failed += 1,
                    RewindPathOutcome::Unknown => outcome.unknown += 1,
                }
            }
            if outcome.failed > 0 || outcome.unknown > 0 {
                outcome.status = RewindApplyStatus::PartialNeedsRecovery;
            }
            outcome
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_binding_matrix_detects_directory_identity_and_other_drift() {
        let original = CheckpointObservation {
            worktree_root: PathBuf::from("fixture"),
            git_dir: PathBuf::from("fixture/.git"),
            common_dir: PathBuf::from("fixture/.git"),
            directory_identity: vec!["original-id".to_owned()],
            head: b"refs/heads/main\n\0oid".to_vec(),
            index_digest: Some("index".to_owned()),
            configuration_digest: "config".to_owned(),
            platform: "platform".to_owned(),
        };
        let bindings = RewindPlanBindings {
            worktree_root: original.worktree_root.clone(),
            git_dir: original.git_dir.clone(),
            common_dir: original.common_dir.clone(),
            directory_identity: original.directory_identity.clone(),
            head_ref: Some(b"refs/heads/main".to_vec()),
            head_oid: Some("oid".to_owned()),
            index_digest: original.index_digest.clone(),
            configuration_digest: original.configuration_digest.clone(),
            platform: original.platform.clone(),
            policy_version: "fixture".to_owned(),
        };
        use RewindObservationDrift as D;
        assert!(bindings_match(&original, &bindings).is_ok());
        type DriftCase = (fn(&mut CheckpointObservation), D);
        let cases: [DriftCase; 8] = [
            (|o| o.worktree_root.push("new"), D::RepositoryPathsChanged),
            (|o| o.git_dir.push("new"), D::RepositoryPathsChanged),
            (|o| o.common_dir.push("new"), D::RepositoryPathsChanged),
            (
                |o| o.directory_identity[0] = "new-id".to_owned(),
                D::DirectoryIdentityChanged,
            ),
            (|o| o.platform.push_str("new"), D::PlatformChanged),
            (
                |o| o.configuration_digest.push_str("new"),
                D::ConfigurationChanged,
            ),
            (|o| o.head.push(b'x'), D::HeadChanged),
            (
                |o| o.index_digest = Some("restored".to_owned()),
                D::IndexChanged,
            ),
        ];
        for (mutate, expected) in cases {
            let mut observation = original.clone();
            mutate(&mut observation);
            assert!(bindings_match(&observation, &bindings).is_err());
            assert_eq!(
                binding_drifts(&observation, &bindings, &bindings.index_digest),
                [expected]
            );
        }
        let mut restored = original;
        restored.index_digest = Some("restored".to_owned());
        assert!(binding_drifts(&restored, &bindings, &restored.index_digest).is_empty());
        restored.directory_identity.push("another".to_owned());
        assert_eq!(
            binding_drifts(&restored, &bindings, &restored.index_digest),
            [D::DirectoryIdentityChanged]
        );
    }

    #[test]
    fn consumption_round_trip() {
        let entries = vec![RewindConsumption {
            operation_id: "op".to_owned(),
            idempotency_key: "key".to_owned(),
            approval_digest: "digest".to_owned(),
        }];
        let mut bytes = CONSUMPTION_MAGIC.to_vec();
        bytes.extend_from_slice(&(entries.len() as u64).to_be_bytes());
        for entry in &entries {
            for value in [
                &entry.operation_id,
                &entry.idempotency_key,
                &entry.approval_digest,
            ] {
                bytes.extend_from_slice(&(value.len() as u64).to_be_bytes());
                bytes.extend_from_slice(value.as_bytes());
            }
        }
        assert_eq!(
            decode_consumptions(&bytes).expect("解码"),
            vec![(entries[0].clone(), None)]
        );
        assert!(decode_consumptions(b"SOXU-REWIND-CONSUMPTION\0").is_err());
    }

    #[test]
    fn rejects_uncontrolled_segments() {
        assert!(validate_segment("abc123").is_ok());
        for value in ["", "..", "a/b", "a\\b", "a\u{0}b", "a\nb"] {
            assert!(validate_segment(value).is_err(), "{value:?}");
        }
    }
}
