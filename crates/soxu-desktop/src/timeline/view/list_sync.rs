//! `gpui::list` 与像素滚动模型的双向镜像。
//!
//! `TimelineView::scroll_offset` 仍是导航/贴底/测试的唯一像素契约；`ListState` 负责
//! 真实逐项测量与虚拟化。本模块提供两者之间的精确换算，避免"两套偏移"漂移：
//!
//! - 程序化滚动（`scroll_by` / `jump_to_turn` / `jump_to_bottom` / 快照追加）置
//!   `list_sync_pending`，下一帧把像素偏移经 [`list_offset_for`] 推给 `ListState`；
//! - 用户滚轮由 `ListState` 处理，帧首读取 `logical_scroll_top()` 经
//!   [`pixel_for_list_offset`] 回写镜像，保证 `scroll_offset()` 与真实视口一致。

use gpui::{ListOffset, px};

use crate::timeline::geometry::LIST_OVERDRAW_PX;
use crate::timeline::window::RowMetrics;

use super::TimelineView;

impl TimelineView {
    /// 为新行数重建 `ListState`（行数不变时保留既有滚动锚点）。
    pub(super) fn sync_row_count(&mut self) {
        let count = self.snapshot.rows().len();
        if self.list_state.item_count() == count {
            return;
        }
        self.list_state =
            gpui::ListState::new(count, gpui::ListAlignment::Top, px(LIST_OVERDRAW_PX));
        self.list_ready = false;
        self.list_sync_pending = true;
    }

    /// 像素偏移 → `ListOffset`（越界钳制到末行起点）。
    pub(super) fn list_offset_for(&self, pixel: f32) -> ListOffset {
        let metrics = &self.metrics;
        if metrics.is_empty() {
            return ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            };
        }
        let pixel = pixel.max(0.0);
        // `top_of` 单调不减：二分找到「顶部不超过 pixel」的最后一行。
        let mut lo = 0usize;
        let mut hi = metrics.len();
        while lo < hi {
            let mid = (lo + hi) / 2;
            if metrics.top_of(mid) <= pixel {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let item_ix = lo.saturating_sub(1).min(metrics.len() - 1);
        let offset = (pixel - metrics.top_of(item_ix)).max(0.0);
        ListOffset {
            item_ix,
            offset_in_item: px(offset),
        }
    }

    /// `ListOffset` → 像素偏移（用于把用户滚动回写为镜像）。
    pub(super) fn pixel_for_list_offset(&self, offset: ListOffset) -> f32 {
        let metrics: &RowMetrics = &self.metrics;
        if metrics.is_empty() {
            return 0.0;
        }
        let index = offset.item_ix.min(metrics.len() - 1);
        metrics.top_of(index) + offset.offset_in_item.as_f32().max(0.0)
    }

    /// 帧首同步：程序化变更优先推送，否则收养用户滚动。
    pub(super) fn sync_list_state(&mut self) {
        if self.list_sync_pending {
            self.list_state
                .scroll_to(self.list_offset_for(self.scroll_offset));
            self.list_sync_pending = false;
            return;
        }
        if !self.list_ready {
            return;
        }
        let actual = self.pixel_for_list_offset(self.list_state.logical_scroll_top());
        if (actual - self.scroll_offset).abs() > 0.5 {
            self.scroll_offset = actual;
        }
    }
}
