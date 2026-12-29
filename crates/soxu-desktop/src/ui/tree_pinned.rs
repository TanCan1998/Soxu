//! 左栏树辅助：路径脱敏、状态映射、运行意图与异常恢复判定（从 `tree.rs` 拆分）。

use soxu_protocol::{StateSnapshot, TurnLifecycleState, WorkspaceBucket, WorkspaceSummary};

use crate::i18n::wave_f1_text as copy;
use crate::ui::tabs::TabStatus;
use crate::ui::tree::{EmptyReason, SidebarRow, SidebarRowKind, TreeStatus};

/// 工作区行的状态点：优先用其会话的活跃回合生命周期覆盖状态桶。
pub(super) fn workspace_status(
    snapshot: &StateSnapshot,
    workspace: &WorkspaceSummary,
) -> TreeStatus {
    let lifecycle = snapshot
        .sessions
        .iter()
        .filter(|session| {
            !session.archived
                && matches!(
                    &session.target,
                    soxu_protocol::SessionTarget::Workspace { workspace_id }
                        if workspace_id == &workspace.workspace_id
                )
        })
        .map(|session| session.lifecycle)
        .min_by_key(|lifecycle| match lifecycle {
            TurnLifecycleState::Running => 0,
            TurnLifecycleState::Preparing => 1,
            TurnLifecycleState::Idle => 2,
        })
        .unwrap_or(TurnLifecycleState::Idle);
    match workspace.bucket {
        WorkspaceBucket::NeedsInput | WorkspaceBucket::Failed => {
            TabStatus::from_bucket(workspace.bucket)
        }
        bucket => TabStatus::resolve(bucket, lifecycle),
    }
}

pub(super) fn empty_row(reason: EmptyReason) -> SidebarRow {
    SidebarRow {
        kind: SidebarRowKind::Empty { reason },
        label: reason.label().to_owned(),
        subtitle: None,
        intent: None,
        status: TreeStatus::Idle,
        depth: 0,
        expandable: false,
        expanded: false,
        badge: None,
        active: false,
        archived: false,
        needs_recovery: false,
        recovery_reason: None,
    }
}

/// 左栏路径副标题：折叠主目录并保留简称路径，绝不暴露真实用户名。
pub(super) fn sidebar_display_path(path: &str) -> String {
    let redacted = crate::modals::inspector::redact_home_in_paths(path);
    if let Some(rest) = redacted.strip_prefix("~/") {
        let last = rest.split(['/', '\\']).rfind(|segment| !segment.is_empty());
        return last.map_or_else(|| "~".to_owned(), |segment| format!("~/{segment}"));
    }
    let segments: Vec<&str> = redacted
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty() && !is_drive_segment(segment))
        .collect();
    if segments.is_empty() {
        redacted
    } else {
        let start = segments.len().saturating_sub(2);
        segments[start..].join("/")
    }
}

pub(super) fn is_drive_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// 运行中 / 待输入工作区的第二行意图：优先非空摘要，否则回落现有本地化状态文案。
pub(super) fn workspace_recovery(
    workspace: &WorkspaceSummary,
    status: TreeStatus,
) -> (bool, Option<String>) {
    let reason = workspace
        .recovery_reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(str::to_owned);
    let needs_recovery =
        status == TreeStatus::Failed || workspace.needs_recovery || reason.is_some();
    (needs_recovery, reason)
}

pub(super) fn workspace_intent(workspace: &WorkspaceSummary, status: TreeStatus) -> Option<String> {
    if !matches!(status, TreeStatus::Running | TreeStatus::NeedsInput) {
        return None;
    }
    let summary = workspace.summary.trim();
    if !summary.is_empty() {
        return Some(summary.to_owned());
    }
    Some(match status {
        TreeStatus::Running => copy::ui::STATUS_RUNNING.to_owned(),
        TreeStatus::NeedsInput => copy::ui::STATUS_NEEDS_INPUT.to_owned(),
        _ => return None,
    })
}
