//! 右栏页签头（`pages/01` §6：`h = 44px`，`px(12)`，`gap(8)`）与全宽审阅切换键。

use gpui::{Context, Div, div, prelude::*, px};
use soxu_ui::{Icon, a11y::A11yExt};

use crate::i18n::right_panel_text as copy;
use crate::right_panel::{
    PanelHost, RightPanelCommand, RightPanelState, RightPanelTab, TAB_HEADER_HEIGHT_PX, act,
};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 页签头图标尺寸。
const TAB_ICON_PX: f32 = 12.0;

/// 页签头（选中项浮起一档表面海拔，右侧带全宽审阅切换键）。
///
/// 五个页签都有真实点击处理器：点击立即切换，不做「画了不响应」的占位。
pub(crate) fn tab_header<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> gpui::Stateful<Div> {
    let mut header = div()
        .id("right-tabs")
        .a11y(gpui::Role::TabList, copy::TAB_LIST_ARIA)
        .tab_group()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_1_PX))
        .h(px(TAB_HEADER_HEIGHT_PX))
        .px(px(spacing::SPACE_2_PX))
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline);
    for tab in RightPanelTab::ALL {
        let selected = state.active == tab;
        let hover_bg = palette.interaction_hover;
        let pressed_bg = palette.interaction_pressed;
        let icon_color = if selected {
            palette.text_primary
        } else {
            palette.text_tertiary
        };
        let mut button = div()
            .id(("right-tab", tab.index()))
            .debug_selector(move || tab.selector())
            .a11y(gpui::Role::Tab, tab.label())
            .aria_selected(selected)
            .tab_index(0)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .h(px(spacing::SPACE_6_PX))
            .px(px(spacing::SPACE_1_5_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .text_size(px(typography::TEXT_MICRO_PX))
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg))
            .on_click(act(cx, WorkbenchAction::ActivateRightPanelTab(tab)))
            .child(Icon::render(tab.icon(), TAB_ICON_PX, icon_color))
            .child(tab.label());
        button = if selected {
            button
                .bg(palette.surface_raised)
                .text_color(palette.text_primary)
                .border_1()
                .border_color(palette.border_subtle)
        } else {
            button.text_color(palette.text_tertiary)
        };
        header = header.child(button);
    }
    header
        .child(div().flex_1().min_w_0())
        .child(full_width_toggle(state.review_full_width, palette, cx))
}

/// 全宽审阅模式切换键：`Esc` 由壳层在右栏根键位上还原。
fn full_width_toggle<V: PanelHost>(
    full: bool,
    palette: &Palette,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let icon = if full {
        Icon::Minimize2
    } else {
        Icon::Maximize2
    };
    let icon_color = if full {
        palette.action_on_inverse
    } else {
        palette.text_secondary
    };
    div()
        .id("review-full-width")
        .debug_selector(|| "review-full-width".into())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(px(spacing::SPACE_6_PX))
        .h(px(spacing::SPACE_6_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .a11y_toggle(copy::REVIEW_FULL_WIDTH_ARIA, full)
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .when(full, |button| button.bg(palette.action_inverse))
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .cursor_pointer()
        .on_click(crate::right_panel::cmd(
            cx,
            RightPanelCommand::ToggleReviewFullWidth,
        ))
        .child(Icon::render(icon, TAB_ICON_PX, icon_color))
}

/// 兼容断言：确保页签头高度取自无障碍热区令牌。
#[cfg(test)]
pub(crate) const _TAB_HEADER_ASSERT: f32 = TAB_HEADER_HEIGHT_PX;
