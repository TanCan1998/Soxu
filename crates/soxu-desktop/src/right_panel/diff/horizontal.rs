//! 补丁区共享横向滚动状态：底部唯一横向滚动条 + 行内代码偏移（行号槽固定不漂移）。
//!
//! `HorizontalScrollable` 由 `soxu_ui::scrollbar::horizontal` 驱动；滚动偏移以共享
//! `Rc<Cell>` 传递，各行在下一帧按相同偏移平移代码文本，行号槽位于偏移区域之外保持粘性。

use std::cell::Cell;
use std::rc::Rc;

use gpui::{IntoElement, Pixels, px};
use soxu_ui::scrollbar::{HorizontalScrollable, ScrollbarState, horizontal};

use super::parse::DiffLine;

/// 等宽字符宽度相对代码字号的估算比例（与解析行号槽保持同一基准）。
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;

/// 补丁区共享横向滚动状态（`Clone` 共享同一份偏移与滚动条）。
#[derive(Clone, Default)]
pub(crate) struct SharedHScroll {
    offset_px: Rc<Cell<f32>>,
    max_offset_px: Rc<Cell<f32>>,
    viewport_width_px: Rc<Cell<f32>>,
    bar: Rc<ScrollbarState>,
}

impl std::fmt::Debug for SharedHScroll {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedHScroll")
            .field("offset_px", &self.offset_px.get())
            .field("max_offset_px", &self.max_offset_px.get())
            .finish()
    }
}

impl PartialEq for SharedHScroll {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for SharedHScroll {}

impl SharedHScroll {
    /// 当前横向滚动偏移（正值，单位 px）。
    pub(crate) fn offset_px(&self) -> f32 {
        self.offset_px.get()
    }

    /// 视口与可滚动范围变化时同步几何并夹紧当前偏移。
    pub(crate) fn set_metrics(&self, viewport_width_px: f32, max_offset_px: f32) {
        let viewport = viewport_width_px.max(0.0);
        let max_offset = max_offset_px.max(0.0);
        self.viewport_width_px.set(viewport);
        self.max_offset_px.set(max_offset);
        if self.offset_px.get() > max_offset {
            self.offset_px.set(max_offset);
        }
    }

    /// 重置到最左端（切换文件/基准/工作区时调用）。
    pub(crate) fn reset(&self) {
        self.offset_px.set(0.0);
    }

    /// 横向滚轮 / `Shift+滚轮` 增量平移（正值向右），返回是否有可滚动范围。
    pub(crate) fn scroll_by(&self, delta_px: f32) -> bool {
        let max_offset = self.max_offset_px.get();
        if max_offset <= 0.0 {
            return false;
        }
        let next = (self.offset_px.get() + delta_px).clamp(0.0, max_offset);
        self.offset_px.set(next);
        true
    }

    /// 底部唯一横向滚动条的叠加元素。
    pub(crate) fn horizontal_bar(&self) -> impl IntoElement {
        horizontal(self, &self.bar)
    }
}

impl HorizontalScrollable for SharedHScroll {
    fn viewport_width(&self) -> Pixels {
        px(self.viewport_width_px.get())
    }

    fn max_offset_x(&self) -> Pixels {
        px(self.max_offset_px.get())
    }

    fn scrolled_x(&self) -> Pixels {
        px(self.offset_px.get())
    }

    fn scroll_to_x(&self, offset: Pixels) {
        let max_offset = self.max_offset_px.get();
        let next = offset.as_f32().clamp(0.0, max_offset);
        self.offset_px.set(next);
    }
}

/// 估算一行代码展开 Tab 后的像素宽度（不分配字符串，供万行补丁求最大宽度）。
pub(crate) fn estimated_line_width_px(text: &str, code_size_px: f32, tab_width: usize) -> f32 {
    let tab_width = tab_width.max(1);
    let mut column = 0usize;
    for ch in text.chars() {
        if ch == '\t' {
            column += tab_width - (column % tab_width);
        } else {
            column += 1;
        }
    }
    column as f32 * code_size_px.max(1.0) * MONO_CHAR_WIDTH_RATIO
}

/// 可见行中的最大代码宽度（仅遍历一次；万行级补丁不分配中间字符串）。
pub(crate) fn max_line_width_px(
    lines: &[DiffLine],
    visible: &[bool],
    code_size_px: f32,
    tab_width: usize,
) -> f32 {
    lines
        .iter()
        .zip(visible.iter())
        .filter(|(_, shown)| **shown)
        .map(|(line, _)| estimated_line_width_px(&line.text, code_size_px, tab_width))
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_h_scroll_clamps_offset_and_reports_progress() {
        let scroll = SharedHScroll::default();
        scroll.set_metrics(320.0, 480.0);
        assert_eq!(scroll.max_offset_x(), px(480.0));
        assert_eq!(scroll.viewport_width(), px(320.0));
        scroll.scroll_to_x(px(999.0));
        assert_eq!(scroll.scrolled_x(), px(480.0));
        scroll.scroll_to_x(px(-40.0));
        assert_eq!(scroll.scrolled_x(), px(0.0));
        scroll.scroll_to_x(px(120.0));
        scroll.set_metrics(200.0, 60.0);
        assert_eq!(scroll.offset_px(), 60.0, "缩窄后偏移必须夹紧到新上限");
        assert_eq!(scroll.clone().offset_px(), 60.0, "克隆共享同一偏移状态");
        scroll.reset();
        assert_eq!(scroll.offset_px(), 0.0);
        assert!(scroll.scroll_by(40.0), "有可滚动范围时必须消费横向滚轮");
        assert_eq!(scroll.offset_px(), 40.0);
        scroll.set_metrics(200.0, 0.0);
        assert!(!scroll.scroll_by(40.0), "无横向溢出时不得吞掉滚轮事件");
    }

    #[test]
    fn width_estimation_expands_tabs_and_skips_hidden_lines() {
        let tab = estimated_line_width_px("a\tb", 10.0, 4);
        let spaces = estimated_line_width_px("a   b", 10.0, 4);
        assert!((tab - spaces).abs() < f32::EPSILON);
        let lines = vec![
            DiffLine {
                kind: super::super::parse::DiffLineKind::Context,
                old_line: Some(1),
                new_line: Some(1),
                text: "x".repeat(200),
            },
            DiffLine {
                kind: super::super::parse::DiffLineKind::Context,
                old_line: Some(2),
                new_line: Some(2),
                text: "x".repeat(10),
            },
        ];
        let max_visible = max_line_width_px(&lines, &[true, false], 10.0, 4);
        let expected = estimated_line_width_px(&lines[0].text, 10.0, 4);
        assert!((max_visible - expected).abs() < f32::EPSILON);
    }
}
