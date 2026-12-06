//! 选区引用浮层（`QuoteSelectionPopover`）：框选消息正文后的「引用回复 / 旁路解释」。
//!
//! 设计基准：`pages/03-timeline-tools-and-checkpoints.md` §7 第 3 条——细指针桌面端
//! 浮层定位在选区上方（贴近顶栏自动下翻），粗指针触屏端锚定输入舱上方。
//!
//! **边界**：`soxu-ui` 未提供 `QuoteSelectionPopover`，本波在 `timeline/view` 内用
//! `soxu_ui::popup::{floating, place, dismissible}` 原语自行组装，不改动 `soxu-ui`。
//!
//! 纯逻辑（锚点解算、开合状态、单活互斥）在本模块，渲染在同名 `popover` 方法。

/// 浮层宽度（px）：与 §4 HoverCard 同族尺寸，避免遮挡阅读列。
pub const QUOTE_POPOVER_WIDTH_PX: f32 = 320.0;
/// 浮层高度（px）：单行按钮条。
pub const QUOTE_POPOVER_HEIGHT_PX: f32 = 40.0;
/// 浮层与锚点之间的间隙（px）。
pub const QUOTE_POPOVER_GAP_PX: f32 = 8.0;
/// 距可见区边缘的最小安全边距（px）。
pub const QUOTE_POPOVER_MARGIN_PX: f32 = 8.0;

/// 选区引用浮层的纯状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuotePopoverState {
    text: Option<String>,
    anchor: Option<(f32, f32)>,
}

impl QuotePopoverState {
    /// 写入选区文本与锚点（`None` 锚点表示沿用上一次或默认位置）。
    pub fn set(&mut self, text: String, anchor: Option<(f32, f32)>) {
        if let Some(anchor) = anchor {
            self.anchor = Some(anchor);
        }
        self.text = Some(text);
    }

    /// 关闭浮层。
    pub fn clear(&mut self) {
        self.text = None;
    }

    /// 是否处于打开态。
    pub fn is_open(&self) -> bool {
        self.text.is_some()
    }

    /// 当前选区文本。
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// 当前锚点。
    pub fn anchor(&self) -> Option<(f32, f32)> {
        self.anchor
    }

    /// 浮层左上角：锚点上方居中，越界时按可见区钳制并自动下翻。
    pub fn position(&self, work_area: (f32, f32, f32, f32)) -> Option<(f32, f32)> {
        let anchor = self.anchor?;
        Some(place(
            anchor,
            (
                QUOTE_POPOVER_WIDTH_PX,
                QUOTE_POPOVER_HEIGHT_PX,
                work_area.0,
                work_area.1,
            ),
            work_area.2,
            work_area.3,
        ))
    }
}

/// 把浮层钳制在可见区内；上方放不下时翻到锚点下方。
///
/// `work_area` = `(左, 上, 右, 下)` 可见边界；`panel` = `(宽, 高)`。
pub fn place(
    anchor: (f32, f32),
    panel: (f32, f32, f32, f32),
    work_right: f32,
    work_bottom: f32,
) -> (f32, f32) {
    let (width, height, work_left, work_top) = panel;
    let max_left = (work_right - width - QUOTE_POPOVER_MARGIN_PX).max(work_left);
    let left = (anchor.0 - width / 2.0).clamp(work_left, max_left);
    let above = anchor.1 - height - QUOTE_POPOVER_GAP_PX;
    let below = anchor.1 + QUOTE_POPOVER_GAP_PX;
    let top = if above >= work_top {
        above
    } else {
        below.min((work_bottom - height - QUOTE_POPOVER_MARGIN_PX).max(work_top))
    };
    (left, top)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_and_clears() {
        let mut state = QuotePopoverState::default();
        assert!(!state.is_open());
        assert_eq!(state.position((0.0, 0.0, 800.0, 600.0)), None);
        state.set("引用文本".to_string(), Some((400.0, 300.0)));
        assert!(state.is_open());
        assert_eq!(state.text(), Some("引用文本"));
        // 锚点为 None 时沿用已有锚点。
        state.set("第二段".to_string(), None);
        assert_eq!(state.anchor(), Some((400.0, 300.0)));
        state.clear();
        assert!(!state.is_open());
    }

    #[test]
    fn position_flips_down_when_no_room_above() {
        let mut state = QuotePopoverState::default();
        // 锚点贴近顶栏：上方放不下 → 翻到下方。
        state.set("x".to_string(), Some((400.0, 30.0)));
        let (left, top) = state.position((0.0, 0.0, 800.0, 600.0)).expect("应有位置");
        assert_eq!(top, 30.0 + QUOTE_POPOVER_GAP_PX);
        assert!((left - (400.0 - QUOTE_POPOVER_WIDTH_PX / 2.0)).abs() < 1e-3);

        // 锚点在纵向中部：浮层在锚点上方。
        state.set("x".to_string(), Some((400.0, 400.0)));
        let (_, top) = state.position((0.0, 0.0, 800.0, 600.0)).expect("应有位置");
        assert!((top - (400.0 - QUOTE_POPOVER_HEIGHT_PX - QUOTE_POPOVER_GAP_PX)).abs() < 1e-3);
    }

    #[test]
    fn position_clamps_inside_narrow_work_area() {
        let mut state = QuotePopoverState::default();
        // 极窄可见区：浮层仍完全落在区内（贴右留边距）。
        state.set("x".to_string(), Some((700.0, 300.0)));
        let (left, top) = state.position((0.0, 0.0, 800.0, 600.0)).expect("应有位置");
        assert!(left + QUOTE_POPOVER_WIDTH_PX <= 800.0);
        assert!(left >= 0.0);
        assert!(top >= 0.0);

        // 锚点坐标贴左边：左侧不越界。
        state.set("x".to_string(), Some((10.0, 300.0)));
        let (left, _) = state.position((0.0, 0.0, 800.0, 600.0)).expect("应有位置");
        assert_eq!(left, 0.0);
    }
}
