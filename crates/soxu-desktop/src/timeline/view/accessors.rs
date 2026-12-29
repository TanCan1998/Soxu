//! 时间线视图只读访问器（从 `mod.rs` 拆出，保持单文件体量预算）。

use super::{QuotePopoverState, TimelineView};
use crate::timeline::cadence::StreamCadence;
use crate::timeline::model::TimelineSnapshot;

impl TimelineView {
    /// 当前快照（只读）。
    pub fn snapshot(&self) -> &TimelineSnapshot {
        &self.snapshot
    }

    /// 当前滚动偏移（px）。
    pub fn scroll_offset(&self) -> f32 {
        self.scroll_offset
    }

    /// 最近一次渲染记录的中栏可用高度（px）。
    pub fn viewport_height(&self) -> f32 {
        self.viewport_height
    }

    /// 当前可视活跃轮次下标。
    pub fn active_turn(&self) -> Option<usize> {
        self.active_turn
    }

    /// 合批节拍器（只读）。
    pub fn cadence(&self) -> &StreamCadence {
        &self.cadence
    }

    /// 选区引用浮层状态（只读）。
    pub fn quote(&self) -> &QuotePopoverState {
        &self.quote
    }

    /// `LiveSteps` 是否展开。
    pub fn live_steps_expanded(&self) -> bool {
        self.live_steps_expanded
    }
}
