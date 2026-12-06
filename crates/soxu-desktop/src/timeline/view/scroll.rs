//! 时间线滚动面：把 GPUI 滚动条几何适配到本模块的偏移模型。

use std::cell::Cell;
use std::rc::Rc;

use gpui::Pixels;

use soxu_ui::scrollbar::Scrollable;

/// 时间线滚动面（供 `soxu_ui::scrollbar::vertical` 读取几何与回写目标偏移）。
#[derive(Clone)]
pub(super) struct TimelineScroll {
    pub(super) viewport: Pixels,
    pub(super) maximum: Pixels,
    pub(super) offset: Pixels,
    pub(super) requested: Rc<Cell<Option<Pixels>>>,
}

impl Scrollable for TimelineScroll {
    fn viewport_height(&self) -> Pixels {
        self.viewport
    }
    fn max_offset(&self) -> Pixels {
        self.maximum
    }
    fn scrolled(&self) -> Pixels {
        self.offset
    }
    fn scroll_to(&self, offset: Pixels) {
        self.requested.set(Some(offset));
    }
}
