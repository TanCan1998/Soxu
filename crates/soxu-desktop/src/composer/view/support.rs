//! 输入舱视图的纯函数支撑：快照解析、回滚、队列恢复与文案投影。
//!
//! 全部为无副作用函数，供视图与单测共用；不持有 `Context`/`Window`。

use soxu_protocol::{
    AgentCapabilityDescriptor, HandoffSelection, ModelDescriptor, PermissionLevel,
    QueuedMessageItem, SessionTarget, StateSnapshot, WorkspaceSummary,
};

use crate::composer::changes::ChangeSummary;
use crate::composer::permission::PermissionState;
use crate::i18n::LocalizedStr;
use crate::i18n::composer_text as copy;

/// 会话目标 → 所属工作区摘要（快速对话返回 `None`）。
pub(crate) fn workspace_for_session<'a>(
    snapshot: &'a StateSnapshot,
    target: &SessionTarget,
) -> Option<&'a WorkspaceSummary> {
    let SessionTarget::Workspace { workspace_id } = target else {
        return None;
    };
    snapshot
        .workspaces
        .iter()
        .find(|workspace| &workspace.workspace_id == workspace_id)
}

/// 解析 `3 files +47 -4` 形态的变更统计；空串返回零值。
pub(crate) fn parse_change_summary(stat: &str) -> ChangeSummary {
    let parts = stat
        .split_whitespace()
        .filter_map(|part| {
            let digits = part
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>();
            digits.parse::<u32>().ok()
        })
        .collect::<Vec<_>>();
    if stat.trim().is_empty() {
        return ChangeSummary::default();
    }
    let files = parts
        .first()
        .copied()
        .or_else(|| stat.split_whitespace().count().try_into().ok())
        .unwrap_or(0);
    let added = parts.get(1).copied().unwrap_or(0);
    let removed = parts.get(2).copied().unwrap_or(0);
    ChangeSummary::new(files, added, removed)
}

/// `@agent` 补全的默认移交目标：首个受支持模型 + 其首个思考档位。
pub(crate) fn default_handoff_selection(
    agent_id: &str,
    agents: &[AgentCapabilityDescriptor],
    models: &[ModelDescriptor],
) -> Option<HandoffSelection> {
    let agent = agents
        .iter()
        .find(|agent| agent.agent_id == agent_id && agent.installed)?;
    let model_id = agent.supported_models.first()?.clone();
    let thinking = models
        .iter()
        .find(|model| model.model_id == model_id)
        .and_then(|model| model.thinking_options.first().copied());
    Some(HandoffSelection {
        target_agent: agent.agent_id.clone(),
        target_model: model_id,
        target_thinking: thinking,
    })
}

/// 发送成功后仅剥离已提交前缀，保留用户在确认期间继续输入的内容。
pub(crate) fn strip_submitted_prefix(current: &str, submitted: &str) -> String {
    if current == submitted {
        return String::new();
    }
    current
        .strip_prefix(submitted)
        .map(str::to_owned)
        .unwrap_or_else(|| current.to_owned())
}

/// 队列取消失败时按原始位置恢复条目，并避免同一 `queue_id` 重复。
pub(crate) fn restore_queued_item_at(
    queue: &mut Vec<QueuedMessageItem>,
    index: usize,
    item: QueuedMessageItem,
) {
    if let Some(existing) = queue
        .iter()
        .position(|queued| queued.queue_id == item.queue_id)
    {
        queue.remove(existing);
    }
    let index = index.min(queue.len());
    queue.insert(index, item);
}

/// 提级失败时整表恢复事件权威快照。
pub(crate) fn replace_queue_snapshot(
    queue: &mut Vec<QueuedMessageItem>,
    restored: Vec<QueuedMessageItem>,
) {
    *queue = restored;
}

/// 权限切换失败回滚：只有仍停在请求档位才回滚，避免覆盖用户后续选择。
pub(crate) fn rollback_permission_if_unchanged(
    permission: &mut PermissionState,
    requested: PermissionLevel,
    previous: PermissionLevel,
) {
    if permission.current() == requested {
        permission.try_set(previous);
    }
}

/// 权限档位中文标签。
pub(crate) fn permission_label(level: PermissionLevel) -> LocalizedStr {
    crate::composer::PERMISSION_CATALOG
        .iter()
        .find(|meta| meta.level == level)
        .map_or(LocalizedStr::new("unknown"), |meta| meta.label)
}

/// 快速对话（无工作区）会话的显示标签。
pub(crate) fn quick_chat_label() -> String {
    copy::QUICK_CHAT_LABEL.to_owned()
}

/// 已发送内联状态。
pub(crate) fn status_sent() -> String {
    copy::STATUS_SENT.to_owned()
}

/// 无会话时的提示。
pub(crate) fn status_no_session() -> String {
    copy::STATUS_NO_SESSION.to_owned()
}

/// 无会话时发送/停止的提示。
pub(crate) fn status_no_session_stop() -> String {
    copy::STATUS_NO_SESSION_STOP.to_owned()
}

/// 无会话时切换权限的提示。
pub(crate) fn status_no_session_permission() -> String {
    copy::STATUS_NO_SESSION_PERMISSION.to_owned()
}

/// 离线下发送被阻断的提示。
pub(crate) fn status_offline_send() -> LocalizedStr {
    copy::STATUS_OFFLINE_SEND
}

/// 离线下停止被阻断的提示。
pub(crate) fn status_offline_stop() -> LocalizedStr {
    copy::STATUS_OFFLINE_STOP
}

/// 离线下权限切换被阻断的提示。
pub(crate) fn status_offline_permission() -> LocalizedStr {
    copy::STATUS_OFFLINE_PERMISSION
}

/// 准备期禁止重复提交的提示。
pub(crate) fn status_preparing() -> String {
    copy::STATUS_PREPARING.to_owned()
}

/// 空草稿不发送的提示。
pub(crate) fn status_empty() -> String {
    copy::STATUS_EMPTY.to_owned()
}

/// 队列回填完成提示。
pub(crate) fn status_queue_refilled() -> String {
    copy::STATUS_QUEUE_REFILLED.to_owned()
}

/// 权限切换成功提示。
pub(crate) fn permission_changed(level: PermissionLevel) -> String {
    format!(
        "{}{}",
        copy::STATUS_PERMISSION_CHANGED,
        permission_label(level)
    )
}

/// 权限切换失败回滚提示。
pub(crate) fn permission_rolled_back(previous: Option<PermissionLevel>) -> String {
    format!(
        "{}{}",
        copy::STATUS_PERMISSION_ROLLED_BACK,
        previous.map_or(copy::STATUS_PERMISSION_PREVIOUS, permission_label)
    )
}
