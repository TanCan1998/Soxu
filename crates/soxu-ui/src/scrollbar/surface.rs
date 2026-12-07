//! 可滚动表面的最小契约：纵向与横向各一套，偏移一律报告为「已向下/向右的距离」。

use gpui::{ListState, Pixels, Point, ScrollHandle, point};

/// 可滚动表面需要暴露的最小契约；偏移一律报告为「已向下/向右的距离」。
pub trait Scrollable {
    fn viewport_height(&self) -> Pixels;
    fn max_offset(&self) -> Pixels;
    fn scrolled(&self) -> Pixels;
    fn scroll_to(&self, offset: Pixels);
}

impl Scrollable for ListState {
    fn viewport_height(&self) -> Pixels {
        self.viewport_bounds().size.height
    }

    fn max_offset(&self) -> Pixels {
        self.max_offset_for_scrollbar().y
    }

    fn scrolled(&self) -> Pixels {
        -self.scroll_px_offset_for_scrollbar().y
    }

    fn scroll_to(&self, offset: Pixels) {
        self.set_offset_from_scrollbar(point(Pixels::ZERO, -offset));
    }
}

impl Scrollable for ScrollHandle {
    fn viewport_height(&self) -> Pixels {
        self.bounds().size.height
    }

    fn max_offset(&self) -> Pixels {
        ScrollHandle::max_offset(self).y
    }

    fn scrolled(&self) -> Pixels {
        -self.offset().y
    }

    fn scroll_to(&self, offset: Pixels) {
        let x = self.offset().x;
        self.set_offset(Point::new(x, -offset));
    }
}

pub trait HorizontalScrollable {
    fn viewport_width(&self) -> Pixels;
    fn max_offset_x(&self) -> Pixels;
    fn scrolled_x(&self) -> Pixels;
    fn scroll_to_x(&self, offset: Pixels);
}

impl HorizontalScrollable for ScrollHandle {
    fn viewport_width(&self) -> Pixels {
        self.bounds().size.width
    }

    fn max_offset_x(&self) -> Pixels {
        ScrollHandle::max_offset(self).x
    }

    fn scrolled_x(&self) -> Pixels {
        -self.offset().x
    }

    fn scroll_to_x(&self, offset: Pixels) {
        let y = self.offset().y;
        self.set_offset(Point::new(-offset, y));
    }
}
