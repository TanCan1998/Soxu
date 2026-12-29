//! 时间线卡片通用控件：按钮、激活语义、色调映射与 Oryn 图标方块。

use gpui::prelude::*;
use gpui::{Div, FocusHandle, Hsla, MouseButton, SharedString, div, px};
use soxu_ui::a11y::A11yExt;
use soxu_ui::assets::Icon;
use soxu_ui::keynav::ActivationExt;

use crate::theme::gpui_colors;
use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::model::ToolKind;
use crate::timeline::{rail, row};
use crate::tokens::typography;

use super::TimelineView;

/// 行语义色 → GPUI 颜色。
pub(super) fn tone_color(palette: &Palette, tone: row::RowTone) -> Hsla {
    gpui_colors::solid_hsla(if palette.is_dark {
        tone.dark_token()
    } else {
        tone.light_token()
    })
}

/// 导航轨刻度色 → GPUI 颜色。
pub(super) fn tick_color(palette: &Palette, tone: rail::TickTone) -> Hsla {
    gpui_colors::solid_hsla(if palette.is_dark {
        tone.dark_token()
    } else {
        tone.light_token()
    })
}

/// 工具类别 → Lucide 结构图标（禁止 Unicode/Emoji 冒充图标）。
pub(super) const fn tool_icon(kind: ToolKind) -> Icon {
    match kind {
        ToolKind::ReadGroup => Icon::Search,
        ToolKind::FileEdit => Icon::FileDiff,
        ToolKind::Terminal => Icon::Terminal,
        ToolKind::Mcp => Icon::Plug,
        ToolKind::Subagent => Icon::Bot,
    }
}

/// 工具类别图标方块底色 → GPUI 颜色。
pub(super) fn tool_tile_color(palette: &Palette, kind: ToolKind) -> Hsla {
    gpui_colors::solid_hsla(if palette.is_dark {
        kind.dark_accent_token()
    } else {
        kind.light_accent_token()
    })
}

/// `22×22px` 圆角图标方块（03 §7 第 1 条）。
pub(super) fn tool_tile(kind: ToolKind, palette: &Palette) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(crate::timeline::geometry::TOOL_ICON_TILE_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(tool_tile_color(palette, kind))
        .child(tool_icon(kind).render(14.0, palette.text_primary))
}

/// 将 Tab 顺序与可停靠属性写入 `FocusHandle` 本体。
///
/// `Div::track_focus` 接收显式句柄时不会再把 `.tab_index/.tab_stop` 写回句柄，
/// 因此所有卡片控件必须在 `track_focus` 前通过本函数生成已配置的句柄，Tab 导航才可达。
pub(super) fn tab_focus(focus: &FocusHandle, index: isize, stop: bool) -> FocusHandle {
    focus.clone().tab_index(index).tab_stop(stop)
}

/// 为卡片动作统一提供鼠标、键盘和辅助技术的激活入口。
pub(super) fn activate<F>(
    element: gpui::Stateful<Div>,
    cx: &mut gpui::Context<TimelineView>,
    action: F,
) -> gpui::Stateful<Div>
where
    F: Fn(&mut TimelineView, &mut gpui::Window, &mut gpui::Context<TimelineView>) + Clone + 'static,
{
    element.on_activation(cx, action)
}

/// 卡片内联按钮（统一尺寸、禁用态、主 CTA 与绯红危险态）。
#[allow(clippy::too_many_arguments)]
pub(super) fn card_button(
    id: impl Into<gpui::ElementId>,
    label: impl AsRef<str>,
    enabled: bool,
    primary: bool,
    danger: bool,
    tab_order: usize,
    focus: &gpui::FocusHandle,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let label = label.as_ref();
    let bg = if !enabled {
        palette.action_disabled_bg
    } else if primary {
        palette.action_inverse
    } else {
        palette.surface_raised
    };
    let fg = if !enabled {
        palette.action_disabled_fg
    } else if danger {
        palette.semantic_danger
    } else if primary {
        palette.action_on_inverse
    } else {
        palette.text_secondary
    };
    let border = if danger && enabled {
        palette.semantic_danger
    } else {
        palette.border_subtle
    };
    let hover_bg = if primary {
        palette.action_inverse_hover
    } else {
        palette.interaction_hover
    };
    let pressed_bg = palette.interaction_pressed;
    let focus_ring = palette.border_focus_ring;
    let tracked_focus = tab_focus(focus, tab_order as isize, enabled);

    div()
        .id(id)
        .track_focus(&tracked_focus)
        .flex()
        .items_center()
        .justify_center()
        .h(px(crate::theme::tokens::sizing::DOCK_PILL_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(fg)
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .active(move |style| style.bg(pressed_bg))
        })
        .focus_visible(move |style| style.border_color(focus_ring))
        .a11y_button(label.to_owned())
        .a11y_disabled(!enabled)
        .child(SharedString::from(label.to_owned()))
}

/// 卡片标题行内紧凑按钮（工具卡复制键）：高 `28px`（`ButtonSize::Sm`），
/// 透明底 + 悬停高亮，避免把 `40px` 卡片按钮塞进 `34px` 标题行撑爆单行。
pub(super) fn compact_card_button(
    id: impl Into<gpui::ElementId>,
    label: impl AsRef<str>,
    tab_order: usize,
    focus: &gpui::FocusHandle,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let label = label.as_ref();
    let fg = palette.text_secondary;
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let focus_ring = palette.border_focus_ring;
    let tracked_focus = tab_focus(focus, tab_order as isize, true);
    div()
        .id(id)
        .track_focus(&tracked_focus)
        .flex()
        .items_center()
        .justify_center()
        .h(px(soxu_ui::components::ButtonSize::Sm.height_px()))
        .px(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(transparent_border())
        .border_1()
        .border_color(transparent_border())
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(fg)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .focus_visible(move |style| style.border_color(focus_ring))
        // 复制键嵌在可点击标题行内：按下阶段即止住冒泡，避免误触发展开/收起。
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .a11y_button(label.to_owned())
        .child(SharedString::from(label.to_owned()))
}

/// 透明描边占位（避免按钮位跳动）。
pub(super) fn transparent_border() -> Hsla {
    gpui::transparent_black()
}

/// 毛玻璃模式下时间线不再重复绘制半透明画布底，由外层纸面浮岛统一着色。
pub(super) fn timeline_surface(palette: &Palette) -> Hsla {
    if palette.material == soxu_ui::SurfaceMaterial::Solid {
        palette.surface_canvas
    } else {
        gpui::transparent_black()
    }
}
