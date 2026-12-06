//! 轮次导航轨悬停预览浮窗几何（`240px` 宽，贴导航轨左侧）。

use crate::timeline::geometry::{
    RAIL_HOVER_PREVIEW_GAP_PX, RAIL_HOVER_PREVIEW_HEIGHT_PX, RAIL_HOVER_PREVIEW_MARGIN_PX,
    RAIL_HOVER_PREVIEW_WIDTH_PX,
};
use crate::timeline::rail;

/// 悬停预览浮窗的绝对几何（相对时间线画布）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoverPreviewGeometry {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// 计算第 `turn_index` 轮的悬停预览浮窗几何。
///
/// 浮窗固定在**导航轨左侧**（不覆盖阅读列右缘），纵向以该轮刻度居中并钳制在
/// 画布安全边距内；空间不足时返回 `None`（宁可不显示也不越界遮挡输入舱）。
pub fn hover_preview_geometry(
    turn_index: usize,
    layout: &rail::RailLayout,
    canvas_width: f32,
    viewport_height: f32,
) -> Option<HoverPreviewGeometry> {
    if !layout.visible
        || viewport_height < RAIL_HOVER_PREVIEW_HEIGHT_PX + RAIL_HOVER_PREVIEW_MARGIN_PX * 2.0
        || viewport_height <= 0.0
    {
        return None;
    }
    let max_width = canvas_width
        - rail::RAIL_WIDTH_PX
        - RAIL_HOVER_PREVIEW_GAP_PX
        - RAIL_HOVER_PREVIEW_MARGIN_PX * 2.0;
    let width = RAIL_HOVER_PREVIEW_WIDTH_PX.min(max_width.max(RAIL_HOVER_PREVIEW_WIDTH_PX * 0.75));
    let left = (canvas_width - rail::RAIL_WIDTH_PX - RAIL_HOVER_PREVIEW_GAP_PX - width)
        .max(RAIL_HOVER_PREVIEW_MARGIN_PX);
    let center_y = layout.top + layout.tick_top(turn_index) + layout.slot / 2.0;
    let max_top = (viewport_height - RAIL_HOVER_PREVIEW_HEIGHT_PX - RAIL_HOVER_PREVIEW_MARGIN_PX)
        .max(RAIL_HOVER_PREVIEW_MARGIN_PX);
    let top = (center_y - RAIL_HOVER_PREVIEW_HEIGHT_PX / 2.0)
        .clamp(RAIL_HOVER_PREVIEW_MARGIN_PX, max_top);
    Some(HoverPreviewGeometry {
        left,
        top,
        width,
        height: RAIL_HOVER_PREVIEW_HEIGHT_PX,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_preview_is_240px_and_clamped_inside_canvas() {
        let rail_layout = rail::layout(5, 400.0);
        let first = hover_preview_geometry(0, &rail_layout, 800.0, 400.0).expect("首轮应可预览");
        let last = hover_preview_geometry(4, &rail_layout, 800.0, 400.0).expect("末轮应可预览");
        assert_eq!(first.width, RAIL_HOVER_PREVIEW_WIDTH_PX);
        assert_eq!(first.width, 240.0);
        // 浮窗整体位于导航轨左侧，不侵占阅读列右缘之外。
        assert!(first.left + first.width <= 800.0 - rail::RAIL_WIDTH_PX);
        assert!(first.left >= RAIL_HOVER_PREVIEW_MARGIN_PX);
        assert!(first.top >= RAIL_HOVER_PREVIEW_MARGIN_PX);
        assert!(
            last.top + RAIL_HOVER_PREVIEW_HEIGHT_PX <= 400.0 - RAIL_HOVER_PREVIEW_MARGIN_PX + 1e-3
        );

        // 窄画布收窄浮窗且仍贴右留白，不越过左侧安全边距。
        let narrow =
            hover_preview_geometry(2, &rail_layout, 360.0, 400.0).expect("窄画布仍应可预览");
        assert!(narrow.width <= RAIL_HOVER_PREVIEW_WIDTH_PX);
        assert!(narrow.left >= RAIL_HOVER_PREVIEW_MARGIN_PX);

        // 时间线比浮窗本身还矮时不渲染，避免越过边界盖住输入舱。
        assert!(
            hover_preview_geometry(
                0,
                &rail_layout,
                800.0,
                RAIL_HOVER_PREVIEW_HEIGHT_PX + RAIL_HOVER_PREVIEW_MARGIN_PX * 2.0 - 1.0,
            )
            .is_none()
        );
        // 不可见导航轨不产生浮窗。
        assert!(hover_preview_geometry(0, &rail::layout(2, 400.0), 800.0, 400.0).is_none());
    }
}
