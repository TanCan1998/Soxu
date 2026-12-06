//! 5 类结构化工具卡：折叠/展开、限流截断与「构建一次」快照（纯逻辑）。
//!
//! 设计基准：`pages/03-timeline-tools-and-checkpoints.md` §2（5 类卡片）与 §6（限流表）。
//! 参考 Padu `apps/desktop/src/app/transcript_view.rs` 的
//! `CHANGED_FILES_PREVIEW_LIMIT / CHANGED_FILES_EXPANDED_LIMIT / ACTIVITY_PREVIEW_LIMIT /
//! ACTIVITY_DIFF_MAX_HEIGHT` 结构，但常量与语义全部取自本仓设计页：
//!
//! | 限额 | 值 | 出处 |
//! | :--- | :--- | :--- |
//! | 工具卡折叠态单行 | `34px` | 03 §2 表头 |
//! | 内联 Diff 预览 | 最多 `400` 行 | 03 §2 第 2 行 / §6 第 3 行 |
//! | 只读活动组预览 | `4` 条 | 03 §6 第 1 行 |
//! | 本轮变更文件列表 | 折叠 `3` / 展开 `12` | 03 §6 第 2 行 |
//! | 失败终端默认展开 | 末尾 `25` 行 | 03 §2 第 3 行 |
//!
//! **逐帧禁则**：展开的 Diff 快照只在点击时构建一次
//! （[`EditCard::diff_preview`] 用 `Rc` 缓存），虚拟列表逐帧渲染不得重复解析工具输出。
//!
//! Wave C 拆解后按卡片类别分子模块；`ToolKind` 已下沉到 [`crate::timeline::row_target`]，
//! 此处仅保留类别无关的限流常量与装配逻辑。

mod diff;
mod edit;
mod mcp;
mod oryn;
mod project;
mod read_group;
mod subagent;
mod terminal;
mod visibility;

#[cfg(test)]
mod tests;

pub use self::diff::DiffPreview;
pub use self::edit::EditCard;
pub use self::mcp::{McpCard, McpRoute};
pub use self::oryn::ToolHeadline;
pub use self::project::project_tool_target;
pub use self::read_group::ReadGroupCard;
pub use self::subagent::SubagentCard;
pub use self::terminal::TerminalCard;
pub use self::visibility::ChangedFilesVisibility;
pub use crate::timeline::row_target::ToolKind;

/// 工具卡折叠态单行高度（px）。
pub const CARD_FOLDED_HEIGHT_PX: f32 = crate::timeline::geometry::TOOL_CARD_FOLDED_HEIGHT_PX;

/// 内联 Diff 直接渲染的最大行数（超出部分折叠为「展开剩余 N 行」）。
pub const DIFF_PREVIEW_MAX_LINES: usize = 400;

/// 只读活动组折叠态预览条数。
pub const ACTIVITY_PREVIEW_LIMIT: usize = 4;

/// 本轮变更文件列表折叠态条数。
pub const CHANGED_FILES_PREVIEW_LIMIT: usize = 3;

/// 本轮变更文件列表展开态上限。
pub const CHANGED_FILES_EXPANDED_LIMIT: usize = 12;

/// 终端命令失败时默认展开的末尾行数。
pub const TERMINAL_FAILURE_TAIL_LINES: usize = 25;

/// 子代理卡折叠态保留的最近活动条数。
pub const SUBAGENT_RECENT_ACTIVITY_LIMIT: usize = 3;

/// 把一段连续的工具类别合并为活动组（连续同类只读自动折叠成 1 行）。
///
/// 规范（03 §2）：连续发生的同类轻量只读工具自动折叠成「活动组」，
/// 写操作与命令执行独立成卡。返回值按出现顺序给出 `(类别, 归并数量)`。
pub fn merge_activity_groups(kinds: &[ToolKind]) -> Vec<(ToolKind, usize)> {
    let mut groups: Vec<(ToolKind, usize)> = Vec::new();
    for kind in kinds {
        match groups.last_mut() {
            Some((last, count)) if last == kind => *count += 1,
            _ => groups.push((*kind, 1)),
        }
    }
    groups
}

/// 卡片折叠态高度（px）：统一下限 34px，保证单行不塌陷。
pub fn folded_height_px(kind: ToolKind) -> f32 {
    match kind {
        ToolKind::ReadGroup
        | ToolKind::FileEdit
        | ToolKind::Terminal
        | ToolKind::Mcp
        | ToolKind::Subagent => CARD_FOLDED_HEIGHT_PX,
    }
}
