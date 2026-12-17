//! 右栏数据面映射（Soxu #308）：右栏视图选择 ↔ `GetWorkspaceDiff` / `ReadDiffReview` /
//! `ListWorkspaceFiles` 的请求与结果。
//!
//! 职责边界（**不改协议**）：
//! - 只做 1:1 适配：右栏 [`DiffBase`] ↔ 协议 `WorkspaceDiffBase`；
//! - 基准合法性（`check-ref-format`）、预算、二进制判定、编码判定全部由服务端裁决，
//!   本层不复制任何 Git 语义，也不对缺失字段做任何猜测；
//! - 缺失事实一律转成显式「不可用」状态：**不补 0、不补空串、不伪造提交/树身份**；
//! - 能力位未协商（`ErrorCode::Unsupported`）要能被识别为「可执行降级」而不是失败。

use crate::i18n::wave_f1_text as copy;
use soxu_protocol::{
    ActionableError, CheckpointDiffFileSummary, DiffReviewPayload, DiffReviewSkipReason, ErrorCode,
    GitPathChange, ReadDiffReviewRequest, RpcCommand, WorkspaceDiffBase, WorkspaceDiffRequest,
    WorkspaceDiffResult, WorkspaceFileTreeRequest, WorkspaceFileTreeResult,
};

use crate::right_panel::diff::{ParsedDiff, PatchState, parse_unified_diff};
use crate::right_panel::files::ROOT_LISTING_ENTRY_BUDGET;
use crate::right_panel::scripts::ScriptsLoadState;
use crate::right_panel::terminal::PtyState;
use crate::right_panel::{DiffBase, DiffFile, RightPanelEmpty};

/// 右栏基准 → 协议基准（1:1 适配）。
///
/// `BaseRef` 的引用名**原样透传**：合法性由服务端 `check-ref-format` 与引用白名单裁决，
/// 客户端不预判、不改写，避免两边判定漂移。
pub fn workspace_diff_base(base: &DiffBase) -> WorkspaceDiffBase {
    match base {
        DiffBase::Uncommitted => WorkspaceDiffBase::Uncommitted,
        DiffBase::BaseRef(reference) => WorkspaceDiffBase::BaseRef {
            reference: reference.clone(),
        },
        DiffBase::Checkpoint(checkpoint_id) => WorkspaceDiffBase::Checkpoint {
            checkpoint_id: soxu_protocol::CheckpointId(checkpoint_id.clone()),
        },
    }
}

/// 协议基准 → 右栏基准（结果身份回校验用）。
pub fn view_diff_base(base: &WorkspaceDiffBase) -> DiffBase {
    match base {
        WorkspaceDiffBase::Uncommitted => DiffBase::Uncommitted,
        WorkspaceDiffBase::BaseRef { reference } => DiffBase::BaseRef(reference.clone()),
        WorkspaceDiffBase::Checkpoint { checkpoint_id } => {
            DiffBase::Checkpoint(checkpoint_id.0.clone())
        }
    }
}

/// 组装 `GetWorkspaceDiff`（空 `paths` 表示两端已跟踪集合的全集）。
pub fn workspace_diff_command(workspace_id: &str, session_id: &str, base: &DiffBase) -> RpcCommand {
    RpcCommand::GetWorkspaceDiff(WorkspaceDiffRequest {
        workspace_id: workspace_id.to_owned(),
        session_id: session_id.to_owned(),
        base: workspace_diff_base(base),
        paths: Vec::new(),
    })
}

/// 组装 `ReadDiffReview`（单文件统一 patch）。
pub fn diff_review_command(
    workspace_id: &str,
    session_id: &str,
    base: &DiffBase,
    path: &str,
) -> RpcCommand {
    RpcCommand::ReadDiffReview(ReadDiffReviewRequest {
        workspace_id: workspace_id.to_owned(),
        session_id: session_id.to_owned(),
        base: workspace_diff_base(base),
        path: path.to_owned(),
    })
}

/// 组装 `ListWorkspaceFiles`。
///
/// - 根清单把 `max_entries` 收紧到 [`ROOT_LISTING_ENTRY_BUDGET`]（协议允许收紧，不允许放宽）；
/// - `max_depth` 保持服务端默认：`depth` 是**仓库相对**深度，用它推导“只含子目录的目录”
///   会得到空目录，因此惰性加载走 `directory_prefix` 而不是 `max_depth`；
/// - `include_ignored` 关闭（`ignored` 可能含密钥，协议要求显式开启），
///   `include_untracked` 保持默认开启（未跟踪可见是设计稿要求）。
pub fn workspace_files_command(workspace_id: &str, prefix: &str) -> RpcCommand {
    RpcCommand::ListWorkspaceFiles(WorkspaceFileTreeRequest {
        workspace_id: workspace_id.to_owned(),
        directory_prefix: (!prefix.is_empty()).then(|| prefix.to_owned()),
        max_entries: Some(ROOT_LISTING_ENTRY_BUDGET),
        max_depth: None,
        include_ignored: false,
        include_untracked: true,
    })
}

/// 协议文件摘要 → 右栏文件条目。
///
/// `added_lines` / `deleted_lines` 为 `None` 时保持 `None`：二进制或被预算省略的统计
/// 不是 0 行，补 0 会让用户看到错误的「无改动」。
pub fn diff_file(summary: &CheckpointDiffFileSummary) -> DiffFile {
    DiffFile::with_stats(
        summary.change.clone(),
        summary.added_lines,
        summary.deleted_lines,
        summary.binary,
        u32::try_from(summary.hunks.len()).unwrap_or(u32::MAX),
    )
}

/// 列表结果 → 右栏文件清单（保持服务端顺序：按路径升序）。
pub fn diff_files(result: &WorkspaceDiffResult) -> Vec<DiffFile> {
    result.files.iter().map(diff_file).collect()
}

/// 列表级提示：未纳入比较的未跟踪路径 + 预算截断原因。
///
/// 两者都是「清单不等于全集」的诚实说明，必须可见而不是静默。
pub fn list_notice(result: &WorkspaceDiffResult) -> Option<RightPanelEmpty> {
    list_notice_text(result).map(|notice| notice.render_empty())
}

/// 列表级提示的结构化来源（标题/分段说明/处置建议均可随语言重渲染）。
pub(crate) fn list_notice_text(
    result: &WorkspaceDiffResult,
) -> Option<crate::right_panel::widgets::LocalizedNoticeText> {
    let untracked = result.to.untracked_paths;
    let mut parts: Vec<crate::i18n::LocalizedSource> = Vec::new();
    if untracked > 0 {
        parts.push(
            crate::i18n::LocalizedSource::new("legacy.daemon.f.untracked_paths_note")
                .with_raw("count", untracked.to_string()),
        );
    }
    if let Some(reason) = result.incomplete_reason {
        use soxu_protocol::CheckpointDiffIncompleteReason as Incomplete;
        let label = match reason {
            Incomplete::EndpointCoverage => copy::daemon::INCOMPLETE_ENDPOINT,
            Incomplete::DiffBudget => copy::daemon::INCOMPLETE_DIFF_BUDGET,
            Incomplete::EndpointCoverageAndDiffBudget => copy::daemon::INCOMPLETE_BOTH,
        };
        parts.push(crate::i18n::LocalizedSource::from_localized(label));
    }
    if parts.is_empty() {
        return None;
    }
    Some(crate::right_panel::widgets::LocalizedNoticeText::new(
        crate::i18n::LocalizedSource::from_localized(copy::daemon::MANIFEST_INCOMPLETE_TITLE),
        parts,
        "legacy.daemon.notice_separator",
        Some(crate::i18n::LocalizedSource::from_localized(
            copy::daemon::MANIFEST_INCOMPLETE_REMEDIATION,
        )),
    ))
}

/// 单文件审阅结果的应用载荷：状态标签 + 已解析行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewView {
    /// 补丁状态（`Ready` / `Skipped` / `Failed`）。
    pub state: PatchState,
    /// 已解析行（仅 `Ready` 非空）。
    pub parsed: ParsedDiff,
}

/// 把协议载荷映射为视图状态。
///
/// 三条硬约束：
/// 1. `patch = None` **必须**带 `skip_reason`，否则判为服务端违约（`Failed`），
///    绝不当成「无变化」；
/// 2. `truncated` 只由 `skip_reason` 推导（`withholds_content()`），
///    与协议 `truncated` 严格等价，不额外造状态；
/// 3. `patch = Some` 时状态恒为 `Ready`，不因 `truncated` 而改判。
pub fn review_view(payload: &DiffReviewPayload) -> ReviewView {
    match (&payload.patch, payload.skip_reason) {
        (Some(patch), _) => ReviewView {
            state: PatchState::Ready,
            parsed: parse_unified_diff(patch),
        },
        (None, Some(reason)) => ReviewView {
            state: PatchState::Skipped(reason),
            parsed: ParsedDiff::default(),
        },
        (None, None) => ReviewView {
            state: PatchState::Localized(crate::i18n::LocalizedErrorText::from_strs(
                copy::daemon::PATCH_MISSING_SUMMARY,
                copy::daemon::RETRY_WITH_REQUEST_ID,
            )),
            parsed: ParsedDiff::default(),
        },
    }
}

/// 该载荷是否代表「服务端持有内容但未返回」（严格等价 `truncated`）。
pub fn withholds_content(payload: &DiffReviewPayload) -> bool {
    payload
        .skip_reason
        .is_some_and(DiffReviewSkipReason::withholds_content)
}

/// 能力位未协商：可执行降级而不是失败。
pub fn capability_missing(error: &ActionableError) -> bool {
    error.code == ErrorCode::Unsupported
}

/// 错误 → 清单加载态：`Unsupported` 落降级，其余落失败（两边都带修复建议）。
pub fn diff_load_state(error: &ActionableError) -> crate::right_panel::DiffLoadState {
    let (summary, remediation) = (error.summary_zh.clone(), error.remediation_zh.clone());
    if capability_missing(error) {
        crate::right_panel::DiffLoadState::Unavailable {
            summary,
            remediation,
        }
    } else {
        crate::right_panel::DiffLoadState::Failed {
            summary,
            remediation,
        }
    }
}

/// 错误 → 单文件补丁状态。
pub fn patch_state(error: &ActionableError) -> PatchState {
    let (summary, remediation) = (error.summary_zh.clone(), error.remediation_zh.clone());
    if capability_missing(error) {
        PatchState::Unavailable {
            summary,
            remediation,
        }
    } else {
        PatchState::Failed {
            summary,
            remediation,
        }
    }
}

/// 错误 → 脚本清单加载态（策略/身份拒绝走「权限不足」，能力缺失走降级）。
pub fn scripts_state_from_error(error: &ActionableError) -> ScriptsLoadState {
    let (summary, remediation) = (error.summary_zh.clone(), error.remediation_zh.clone());
    match error.code {
        ErrorCode::Unsupported => ScriptsLoadState::Unavailable {
            summary,
            remediation,
        },
        ErrorCode::PolicyDenied | ErrorCode::Unauthorized => ScriptsLoadState::Denied {
            summary,
            remediation,
        },
        _ => ScriptsLoadState::Failed {
            summary,
            remediation,
        },
    }
}

/// 错误 → 终端会话状态。
pub fn pty_state_from_error(error: &ActionableError) -> PtyState {
    let (summary, remediation) = (error.summary_zh.clone(), error.remediation_zh.clone());
    match error.code {
        ErrorCode::Unsupported => PtyState::Unavailable {
            summary,
            remediation,
        },
        ErrorCode::PolicyDenied | ErrorCode::Unauthorized => PtyState::Denied {
            summary,
            remediation,
        },
        _ => PtyState::Failed {
            summary,
            remediation,
        },
    }
}

/// `ListScripts`（工作区级）。
pub fn list_scripts_command(workspace_id: &str) -> RpcCommand {
    RpcCommand::ListScripts(soxu_protocol::ListScriptsRequest {
        workspace_id: workspace_id.to_owned(),
    })
}

/// `RunScript`：脚本标识必须能通过协议校验，否则返回 `None` 由调用方报错。
pub fn run_script_command(workspace_id: &str, script_id: &str) -> Option<RpcCommand> {
    let script_id = soxu_protocol::ScriptId::try_from(script_id.to_owned()).ok()?;
    Some(RpcCommand::RunScript(soxu_protocol::RunScriptRequest {
        workspace_id: workspace_id.to_owned(),
        script_id,
        user_arguments: soxu_protocol::ScriptUserArguments::default(),
        idempotency_key: None,
        // 高风险授权由服务端按清单风险再次判定；客户端不伪造 approval_id。
        approval_id: None,
    }))
}

/// `InspectScript`：按运行 ID 查询一次运行快照。
pub fn inspect_script_command(run_id: &str) -> RpcCommand {
    RpcCommand::InspectScript(soxu_protocol::InspectScriptRequest {
        run_id: run_id.to_owned(),
    })
}

/// `ResizePty`：列×行由渲染区像素换算而来（见 [`crate::right_panel::terminal::size_for_area`]）。
pub fn resize_pty_command(pty_id: &str, columns: u16, rows: u16) -> Option<RpcCommand> {
    let pty_id = soxu_protocol::PtySessionId::try_from(pty_id.to_owned()).ok()?;
    let size = soxu_protocol::PtySize::new(columns, rows).ok()?;
    Some(RpcCommand::ResizePty(soxu_protocol::ResizePtyRequest {
        pty_id,
        size,
    }))
}

/// `StopScript`：温和 / 强制由 `force` 唯一决定。
pub fn stop_script_command(run_id: &str, force: bool) -> RpcCommand {
    RpcCommand::StopScript(soxu_protocol::StopScriptRequest {
        run_id: run_id.to_owned(),
        force,
    })
}

/// `OpenPty`：固定工作区根 + 不继承父进程环境（协议默认值）。
pub fn open_pty_command(workspace_id: &str, columns: u16, rows: u16) -> Option<RpcCommand> {
    let size = soxu_protocol::PtySize::new(columns, rows).ok()?;
    Some(RpcCommand::OpenPty(soxu_protocol::OpenPtyRequest {
        workspace_id: workspace_id.to_owned(),
        size,
        workdir: soxu_protocol::PtyWorkdirPolicy::WorkspaceRoot,
        env_policy: soxu_protocol::PtyEnvPolicy::default(),
    }))
}

/// `WritePty`：空输入与超长输入都由协议拒绝，本层不截断也不补内容。
pub fn write_pty_command(pty_id: &str, data: &str) -> Option<RpcCommand> {
    let pty_id = soxu_protocol::PtySessionId::try_from(pty_id.to_owned()).ok()?;
    let data = soxu_protocol::PtyInputData::try_from(data.to_owned()).ok()?;
    Some(RpcCommand::WritePty(soxu_protocol::WritePtyRequest {
        pty_id,
        data,
    }))
}

/// `ClosePty`（客户端主动关闭）。
pub fn close_pty_command(pty_id: &str) -> Option<RpcCommand> {
    let pty_id = soxu_protocol::PtySessionId::try_from(pty_id.to_owned()).ok()?;
    Some(RpcCommand::ClosePty(soxu_protocol::ClosePtyRequest {
        pty_id,
        reason: soxu_protocol::PtyCloseReason::ClientRequest,
    }))
}

/// 错误 → 目录清单加载态。
pub fn listing_state(error: &ActionableError) -> crate::right_panel::ListingState {
    let (summary, remediation) = (error.summary_zh.clone(), error.remediation_zh.clone());
    if capability_missing(error) {
        crate::right_panel::ListingState::Unavailable {
            summary,
            remediation,
        }
    } else {
        crate::right_panel::ListingState::Failed {
            summary,
            remediation,
        }
    }
}

/// 文件清单结果级提示：预算截断原因（无则 `None`）。
pub fn files_notice(result: &WorkspaceFileTreeResult) -> Option<RightPanelEmpty> {
    if result.incomplete_reason.is_empty() {
        return None;
    }
    let mut labels: Vec<&'static str> = Vec::new();
    for reason in &result.incomplete_reason {
        use soxu_protocol::FileTreeIncomplete as Incomplete;
        let label = match reason {
            Incomplete::EntryBudget => copy::daemon::INCOMPLETE_ENTRY_BUDGET.text(),
            Incomplete::DepthBudget => copy::daemon::INCOMPLETE_DEPTH_BUDGET.text(),
            Incomplete::ByteBudget => copy::daemon::INCOMPLETE_BYTE_BUDGET.text(),
            Incomplete::PathNotRepresentable => {
                copy::daemon::INCOMPLETE_PATH_UNREPRESENTABLE.text()
            }
        };
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    Some(RightPanelEmpty {
        title: copy::daemon::MANIFEST_TRUNCATED_TITLE.to_owned(),
        description: labels.join(crate::i18n::tr("legacy.daemon.files_incomplete_separator")),
        is_error: false,
        remediation: Some(copy::daemon::MANIFEST_TRUNCATED_REMEDIATION.to_owned()),
    })
}

/// 路径变更的运行期校验：结果里的 `base` 与请求基准不一致时视为陈旧/串台。
pub fn result_matches_base(result: &WorkspaceDiffResult, base: &DiffBase) -> bool {
    view_diff_base(&result.base) == *base
}

/// 单文件结果与请求三元组（基准 + 路径）一致。
pub fn payload_matches_request(payload: &DiffReviewPayload, base: &DiffBase, path: &str) -> bool {
    view_diff_base(&payload.base) == *base && payload.path == path
}

/// `GitPathChange` 的展示辅助：重命名显示 `old → new`。
pub fn change_label(change: &GitPathChange) -> String {
    match &change.previous_path {
        Some(previous) => format!("{previous} → {}", change.path),
        None => change.path.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use soxu_protocol::{
        CheckpointDiffFileSummary, CheckpointDiffIncompleteReason, CheckpointState,
        DiffReviewSkipReason, FileTreeIncomplete, GitPathChangeKind, WorkspaceDiffEndpoint,
        WorkspaceFileEntry,
    };

    fn change(path: &str) -> GitPathChange {
        GitPathChange {
            kind: GitPathChangeKind::Modified,
            path: path.to_owned(),
            previous_path: None,
        }
    }

    fn summary(path: &str, added: Option<u32>, deleted: Option<u32>) -> CheckpointDiffFileSummary {
        CheckpointDiffFileSummary {
            change: change(path),
            binary: added.is_none(),
            added_lines: added,
            deleted_lines: deleted,
            hunks: Vec::new(),
        }
    }

    fn endpoint(untracked: u32) -> WorkspaceDiffEndpoint {
        WorkspaceDiffEndpoint {
            baseline: None,
            tree_oid: None,
            commit_oid: None,
            coverage: None,
            omissions: Vec::new(),
            state: CheckpointState::Unavailable,
            untracked_paths: untracked,
        }
    }

    fn payload(patch: Option<&str>, skip: Option<DiffReviewSkipReason>) -> DiffReviewPayload {
        DiffReviewPayload {
            workspace_id: "w1".to_owned(),
            session_id: "s1".to_owned(),
            base: WorkspaceDiffBase::Uncommitted,
            path: "src/lib.rs".to_owned(),
            previous_path: None,
            kind: GitPathChangeKind::Modified,
            binary: false,
            patch: patch.map(str::to_owned),
            patch_bytes: patch.map_or(0, |text| u64::try_from(text.len()).unwrap_or(0)),
            truncated: skip.is_some_and(DiffReviewSkipReason::withholds_content),
            skip_reason: skip,
            base_commit_oid: None,
            base_tree_oid: None,
            head_commit_oid: None,
            head_tree_oid: None,
            observed_at: Utc::now(),
        }
    }

    /// 基准适配是 1:1 的：三种形态双向无损，引用名原样透传。
    #[test]
    fn diff_base_mapping_round_trips() {
        for base in [
            DiffBase::Uncommitted,
            DiffBase::BaseRef("origin/main".to_owned()),
            DiffBase::BaseRef("feature/x".to_owned()),
            DiffBase::Checkpoint("#04".to_owned()),
        ] {
            assert_eq!(view_diff_base(&workspace_diff_base(&base)), base);
        }
    }

    /// 缺失的统计保持 `None`，不补 0；二进制由服务端标记。
    #[test]
    fn missing_line_counts_are_not_zeroed() {
        let binary = diff_file(&summary("assets/logo.png", None, None));
        assert!(binary.binary);
        assert_eq!(binary.additions, None);
        assert_eq!(binary.deletions, None);
        assert!(binary.stat_label().contains("不可用") || binary.stat_label().contains("二进制"));

        let text = diff_file(&summary("src/lib.rs", Some(3), Some(1)));
        assert!(!text.binary);
        assert_eq!(text.additions, Some(3));
        assert_eq!(text.stat_label(), "+3 -1");
    }

    /// 四种 `skip_reason` 各自成态，`truncated` 严格等价于「内容被扣留」。
    #[test]
    fn skip_reasons_map_one_to_one_and_truncated_is_consistent() {
        for reason in [
            DiffReviewSkipReason::ReviewBudget,
            DiffReviewSkipReason::BinaryContent,
            DiffReviewSkipReason::Unchanged,
            DiffReviewSkipReason::UnsupportedEncoding,
        ] {
            let view = review_view(&payload(None, Some(reason)));
            assert_eq!(view.state, PatchState::Skipped(reason));
            assert!(view.parsed.is_empty());

            let (title, description) = crate::right_panel::diff::skip_reason_copy(reason);
            assert!(!title.is_empty() && !description.is_empty());

            let withheld = withholds_content(&payload(None, Some(reason)));
            assert_eq!(
                withheld,
                reason.withholds_content(),
                "truncated 必须严格等价于 withholds_content"
            );
        }
    }

    /// 有补丁时恒为 `Ready`；`patch` 与 `skip_reason` 同时缺失判违约，不默认「无变化」。
    #[test]
    fn patch_payload_maps_to_ready_or_violation() {
        let ready = review_view(&payload(Some("@@ -1,1 +1,1 @@\n-a\n+b"), None));
        assert_eq!(ready.state, PatchState::Ready);
        assert!(!ready.parsed.is_empty());
        assert!(!ready.parsed.truncated);

        let violation = review_view(&payload(None, None));
        match violation.state {
            PatchState::Localized(text) => assert!(text.summary.contains("跳过原因")),
            other => panic!("违约必须判失败，实际 {other:?}"),
        }
    }

    /// 列表级提示：未跟踪未纳入 + 预算截断都必须出现在提示里。
    #[test]
    fn list_notice_reports_untracked_and_budget() {
        let result = WorkspaceDiffResult {
            workspace_id: "w1".to_owned(),
            session_id: "s1".to_owned(),
            base: WorkspaceDiffBase::Uncommitted,
            from: endpoint(0),
            to: endpoint(7),
            coverage: soxu_protocol::CheckpointCoverageSummary {
                tracked_paths: 1,
                untracked_paths: 7,
                omitted_paths: 0,
                manifest_digest: None,
            },
            omissions: Vec::new(),
            incomplete_reason: Some(CheckpointDiffIncompleteReason::DiffBudget),
            files: vec![summary("src/lib.rs", Some(1), Some(0))],
        };
        let notice = list_notice(&result).expect("必须给出提示");
        assert!(notice.description.contains('7'));
        assert!(notice.description.contains("预算"));
        assert!(!notice.is_error);
        assert!(notice.remediation.is_some());

        // 没有未跟踪路径、没有预算截断时不制造提示。
        let clean = WorkspaceDiffResult {
            to: endpoint(0),
            incomplete_reason: None,
            ..result
        };
        assert!(list_notice(&clean).is_none());
    }

    /// UI 生成的违约态与列表提示必须带结构化来源，跨语言就地重渲染且分隔符换语。
    #[test]
    fn ui_review_violation_and_diff_list_notice_relocalize_across_locales() {
        use crate::i18n::{lookup_str, set_runtime_locale};
        use crate::right_panel::RightPanelEmpty;
        use crate::right_panel::diff::DiffState;
        use crate::right_panel::diff::parse::{DiffListToken, PatchState};

        set_runtime_locale("zh-CN");
        let mut violation = review_view(&payload(None, None)).state;
        assert!(matches!(violation, PatchState::Localized(_)));
        let (violation_summary, violation_remediation) =
            violation.error().expect("违约必须给错误体");
        assert_eq!(
            violation_summary,
            copy::daemon::PATCH_MISSING_SUMMARY.text()
        );
        assert_eq!(
            violation_remediation,
            copy::daemon::RETRY_WITH_REQUEST_ID.text()
        );

        let result = WorkspaceDiffResult {
            workspace_id: "w1".to_owned(),
            session_id: "s1".to_owned(),
            base: WorkspaceDiffBase::Uncommitted,
            from: endpoint(0),
            to: endpoint(7),
            coverage: soxu_protocol::CheckpointCoverageSummary {
                tracked_paths: 1,
                untracked_paths: 7,
                omitted_paths: 0,
                manifest_digest: None,
            },
            omissions: Vec::new(),
            incomplete_reason: Some(CheckpointDiffIncompleteReason::DiffBudget),
            files: vec![summary("src/lib.rs", Some(1), Some(0))],
        };
        let token = DiffListToken {
            request_id: "r1".to_owned(),
            base: DiffBase::Uncommitted,
        };
        let mut diff = DiffState::default();
        diff.begin_list(Some(token.clone()));
        assert!(diff.apply_list_localized(&token, diff_files(&result), list_notice_text(&result)));
        let notice = diff.notice.clone().expect("zh-CN 提示");
        assert!(notice.description.contains('7'));
        assert!(notice.description.contains('；'), "zh-CN 分隔符");

        set_runtime_locale("en-US");
        violation.relocalize();
        let (violation_summary, violation_remediation) = violation.error().expect("违约错误保留");
        assert_eq!(
            violation_summary,
            lookup_str("en-US", "legacy.daemon.patch_missing_summary").expect("英文摘要")
        );
        assert_eq!(
            violation_remediation,
            lookup_str("en-US", "legacy.shell.unexpected_rpc_hint").expect("英文建议")
        );
        assert!(
            !violation_summary
                .chars()
                .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
            "en-US 违约摘要不得残留中文：{violation_summary}"
        );
        diff.relocalize();
        let notice = diff.notice.clone().expect("en-US 提示");
        assert_eq!(
            notice.title,
            lookup_str("en-US", "legacy.daemon.manifest_incomplete_title").expect("英文标题")
        );
        assert!(notice.description.contains('7'));
        assert!(notice.description.contains("; "), "en-US 分隔符");
        assert!(
            !notice.description.contains('；'),
            "en-US 提示不得沿用中文分号：{}",
            notice.description
        );

        set_runtime_locale("zh-TW");
        violation.relocalize();
        let (violation_summary, _) = violation.error().expect("zh-TW 违约错误保留");
        assert_eq!(
            violation_summary,
            lookup_str("zh-TW", "legacy.daemon.patch_missing_summary").expect("繁体摘要")
        );
        assert!(
            !violation_summary.contains("跳过原因"),
            "zh-TW 不得残留简体：{violation_summary}"
        );
        diff.relocalize();
        let notice = diff.notice.clone().expect("zh-TW 提示");
        assert!(notice.description.contains('7'));
        assert!(notice.description.contains('；'), "zh-TW 分隔符");

        // 外部原始提示不带来源：切换语言后逐字保留。
        let raw = RightPanelEmpty {
            title: "外部标题".to_owned(),
            description: "外部；描述".to_owned(),
            is_error: true,
            remediation: Some("外部建议".to_owned()),
        };
        let raw_token = DiffListToken {
            request_id: "r2".to_owned(),
            base: DiffBase::Uncommitted,
        };
        let mut raw_diff = DiffState::default();
        raw_diff.begin_list(Some(raw_token.clone()));
        assert!(raw_diff.apply_list(&raw_token, Vec::new(), Some(raw.clone())));
        set_runtime_locale("en-US");
        raw_diff.relocalize();
        assert_eq!(raw_diff.notice, Some(raw));

        set_runtime_locale("zh-CN");
    }

    /// 文件清单结果级截断提示去重后逐项列出。
    #[test]
    fn files_notice_lists_each_incomplete_reason_once() {
        let result = WorkspaceFileTreeResult {
            workspace_id: "w1".to_owned(),
            entries: vec![WorkspaceFileEntry {
                path: "src/lib.rs".to_owned(),
                kind: soxu_protocol::FileTreeEntryKind::File,
                tracked: true,
                ignored: false,
                depth: 2,
            }],
            total_tracked: 1,
            total_untracked: 0,
            total_ignored: 0,
            truncated: true,
            incomplete_reason: vec![
                FileTreeIncomplete::EntryBudget,
                FileTreeIncomplete::EntryBudget,
            ],
            observed_at: Utc::now(),
        };
        let notice = files_notice(&result).expect("必须给出截断提示");
        assert_eq!(notice.description.matches("条目数").count(), 1);
    }

    /// 能力位缺失识别为 `Unsupported`（可执行降级），其余错误仍是失败。
    #[test]
    fn capability_missing_only_matches_unsupported() {
        let unsupported = ActionableError::new(
            ErrorCode::Unsupported,
            "守护进程未协商 workspace_diff 能力",
            "该请求未执行",
            "声明能力位后重试",
        );
        assert!(capability_missing(&unsupported));

        let other = ActionableError::new(ErrorCode::InternalError, "内部错误", "未执行", "重试");
        assert!(!capability_missing(&other));
    }
}
