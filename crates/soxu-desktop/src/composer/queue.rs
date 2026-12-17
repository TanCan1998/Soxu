//! 挂耳待发队列条（`MultiQueueBar`）的纯模型层：动作集合、标题与预览裁剪。
//!
//! 规范来源：`pages/02-composer-and-handoff.md` §2.1 与 §6.1——
//! 队列条较主输入舱左右内缩 `12px–16px`，去除全黄外框，仅保留细边框与输入舱上沿
//! 无缝衔接；所有控制钮为 `28×28px` **纯图标**（扩框至 `44px` 触控热区），
//! 独立支持「提级为热纠偏」「上移/下移优先级」「回填编辑器」「撤回排队」。
//!
//! 协议 v1 未提供重排与暂停能力时，按钮以禁用态呈现并给出中文说明，
//! 绝不渲染「点击后弹占位 Toast」的死按钮。

use soxu_ui::Icon;

use crate::i18n::LocalizedStr;
use crate::i18n::composer_text as copy;

/// 队列条相对输入舱的左右内缩（`12px`）。
pub const QUEUE_INSET_PX: f32 = 12.0;

/// 队列控制钮边长（`28×28px`）。
pub const QUEUE_CONTROL_PX: f32 = 28.0;

/// 队列控制钮之间的间距（`6px`）。
pub const QUEUE_CONTROL_GAP_PX: f32 = 6.0;

/// 队列条单行高度（`32px`，与子代理轨同一刻度）。
pub const QUEUE_ROW_HEIGHT_PX: f32 = 32.0;

/// 摘要预览的最大字符数（超长截断，避免撑破单行）。
pub const QUEUE_PREVIEW_MAX_CHARS: usize = 80;

/// 一条队列控制动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueActionKind {
    /// 上移优先级。
    MoveUp,
    /// 下移优先级。
    MoveDown,
    /// 暂停队列。
    Pause,
    /// 回填编辑器。
    Refill,
    /// 提级为热纠偏。
    Promote,
    /// 撤回排队。
    Withdraw,
}

/// 队列控制动作的呈现数据（图标 + 文案 + 快捷键徽标）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueAction {
    /// 语义动作。
    pub kind: QueueActionKind,
    /// Lucide 线性图标。
    pub icon: Icon,
    /// 中文标签（同时作为无障碍标签）。
    pub label: LocalizedStr,
    /// 快捷键徽标（无绑定时为 `None`）。
    pub kbd: Option<&'static str>,
    /// 当前代理能力下是否可点击。
    pub enabled: bool,
}

/// 当前会话可用的队列动作集合。
///
/// `supports_live_steer` 由代理能力矩阵决定：不支持热注入时保留「提级纠偏」按钮但
/// 以禁用态呈现，避免用户以为功能消失。
pub fn actions(supports_live_steer: bool) -> Vec<QueueAction> {
    let action = |kind, icon, label, kbd| QueueAction {
        kind,
        icon,
        label,
        kbd,
        enabled: is_enabled(kind, supports_live_steer),
    };
    vec![
        action(
            QueueActionKind::MoveUp,
            Icon::ArrowUp,
            copy::QUEUE_MOVE_UP,
            None,
        ),
        action(
            QueueActionKind::MoveDown,
            Icon::ChevronDown,
            copy::QUEUE_MOVE_DOWN,
            None,
        ),
        action(QueueActionKind::Pause, Icon::Pause, copy::QUEUE_PAUSE, None),
        action(
            QueueActionKind::Refill,
            Icon::MessageSquare,
            copy::QUEUE_REFILL,
            Some("Esc"),
        ),
        action(
            QueueActionKind::Promote,
            Icon::Zap,
            copy::QUEUE_PROMOTE,
            Some("Ctrl+Enter"),
        ),
        action(
            QueueActionKind::Withdraw,
            Icon::X,
            copy::QUEUE_WITHDRAW,
            None,
        ),
    ]
}

/// 某项动作在该代理能力下是否可点击。
///
/// 协议 v1 未提供队列重排与暂停 RPC，因此这三项保持禁用并给出说明；提级/回填/撤回
/// 已有真实 RPC（`PromoteQueuedTurn` / `CancelQueuedTurn`）。
pub fn is_enabled(kind: QueueActionKind, supports_live_steer: bool) -> bool {
    match kind {
        QueueActionKind::MoveUp | QueueActionKind::MoveDown | QueueActionKind::Pause => false,
        QueueActionKind::Refill | QueueActionKind::Withdraw => true,
        QueueActionKind::Promote => supports_live_steer,
    }
}

/// 队列条标题：`待发指令队列 (N)`。
pub fn title(count: usize) -> String {
    copy::queue_title(count)
}

/// 单行预览：取首行并裁剪到 [`QUEUE_PREVIEW_MAX_CHARS`] 个字符（按字符而非字节）。
pub fn preview(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let mut chars = line.chars();
    let head = chars
        .by_ref()
        .take(QUEUE_PREVIEW_MAX_CHARS)
        .collect::<String>();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_set_covers_reorder_pause_refill_promote_withdraw() {
        let action_set = actions(true);
        let kinds = action_set
            .iter()
            .map(|action| action.kind)
            .collect::<Vec<_>>();
        for kind in [
            QueueActionKind::MoveUp,
            QueueActionKind::MoveDown,
            QueueActionKind::Pause,
            QueueActionKind::Refill,
            QueueActionKind::Promote,
            QueueActionKind::Withdraw,
        ] {
            assert!(kinds.contains(&kind), "{kind:?} 必须出现在队列条上");
        }
        assert!(action_set.iter().all(|action| !action.label.is_empty()));
        // 不支持热注入时动作集合仍保留提级按钮（禁用态），不隐藏功能入口。
        let disabled_promote = actions(false)
            .into_iter()
            .find(|action| action.kind == QueueActionKind::Promote)
            .expect("提级按钮必须存在");
        assert!(!disabled_promote.enabled);
    }

    #[test]
    fn promote_requires_live_steer_while_reorder_stays_disabled() {
        assert!(is_enabled(QueueActionKind::Promote, true));
        assert!(!is_enabled(QueueActionKind::Promote, false));
        assert!(is_enabled(QueueActionKind::Refill, false));
        assert!(is_enabled(QueueActionKind::Withdraw, false));
        assert!(!is_enabled(QueueActionKind::Pause, true));
        assert!(!is_enabled(QueueActionKind::MoveUp, true));
        assert!(!is_enabled(QueueActionKind::MoveDown, true));
        // 不支持热注入时动作集合仍保留提级按钮（禁用态），不隐藏功能入口。
        assert_eq!(actions(false).len(), actions(true).len());
    }

    #[test]
    fn preview_keeps_first_line_and_truncates_by_chars() {
        assert_eq!(
            preview("跑完单测后更新认知索引\n第二行"),
            "跑完单测后更新认知索引"
        );
        let long = "中".repeat(QUEUE_PREVIEW_MAX_CHARS + 5);
        let trimmed = preview(&long);
        assert_eq!(trimmed.chars().count(), QUEUE_PREVIEW_MAX_CHARS + 1);
        assert!(trimmed.ends_with('…'));
        assert_eq!(title(1), "待发指令队列 (1)");
    }
}
