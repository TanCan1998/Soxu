//! Framed Paper 纸面浮岛辅助：材质判定、外侧呼吸间隙与圆角纸面容器。

use gpui::{Div, ParentElement, Styled, div, prelude::*, px};
use soxu_ui::SurfaceMaterial;
use soxu_ui::theme::elevation;

use crate::theme::gpui_colors::Palette;
use crate::tokens::{layout, material};

/// 纸面容器描边宽度（`.border_1()` 单边 1px；四边各占 1px 内容宽度/高度）。
pub(super) const PAPER_BORDER_PX: f32 = 1.0;

/// 是否为毛玻璃纸面布局（`Solid` 保持零间隙纯色画布）。
pub(super) fn is_framed(material: SurfaceMaterial) -> bool {
    material != SurfaceMaterial::Solid
}

/// 纸面浮岛外侧呼吸间隙：常规 `6px`，窄视口 `< 640px` 收敛到 `2px` 防挤压。
pub(super) fn gap_px(framed: bool, logical_width: f32) -> f32 {
    if !framed {
        return 0.0;
    }
    if logical_width < layout::BREAKPOINT_REGULAR_PX {
        material::PAPER_GAP_NARROW_PX
    } else {
        material::PAPER_GAP_PX
    }
}

/// 中栏纸面浮岛：四边留呼吸间隙，内部圆角 12px + 1px 高光边 + 纸面双层光影。
pub(super) fn canvas_island(palette: &Palette, gap: f32, canvas: Div) -> Div {
    let paper = paper_surface(palette).child(canvas);
    div()
        .debug_selector(|| "paper-canvas".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .p(px(gap))
        .child(paper)
}

/// 圆角纸面容器（右栏并排岛等场景共用）。
pub(super) fn paper_surface(palette: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .rounded(px(material::PAPER_RADIUS_PX))
        .border_1()
        .border_color(palette.border_subtle)
        .shadow(elevation::paper_elevation(palette))
}
