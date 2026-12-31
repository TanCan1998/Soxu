//! 右栏页签头：横向滚动页签槽与独立固定全宽审阅键。

use gpui::{Context, Div, div, prelude::*, px};
use soxu_ui::{Icon, TypographyExt, a11y::A11yExt, rhythm};

use crate::i18n::right_panel_text as copy;
use crate::right_panel::{
    PanelHost, RightPanelCommand, RightPanelState, RightPanelTab, TAB_HEADER_HEIGHT_PX, act,
    widgets,
};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 页签头图标尺寸（`14px` 内联档）。
const TAB_ICON_PX: f32 = sizing::ICON_SM_PX;
/// 单个页签点击区高度。
const TAB_BUTTON_HEIGHT_PX: f32 = 32.0;

/// 页签头（选中项浮起一档表面海拔，右侧带全宽审阅切换键）。
///
/// 五个页签都有真实点击处理器：点击立即切换，不做「画了不响应」的占位。
pub(crate) fn tab_header<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    drawer: bool,
    cx: &mut Context<V>,
) -> gpui::Stateful<Div> {
    let header = div()
        .id("right-tabs")
        .a11y(gpui::Role::TabList, copy::TAB_LIST_ARIA)
        .tab_group()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_1_PX))
        .h(px(TAB_HEADER_HEIGHT_PX))
        .flex_shrink_0()
        .min_w_0()
        .px(px(rhythm::GAP_INNER_PX))
        .bg(widgets::bar_surface(palette))
        .border_b_1()
        .border_color(palette.border_hairline);
    let mut tabs = div()
        .id("right-tab-scroll")
        .debug_selector(|| "right-tab-scroll".into())
        .flex()
        .flex_row()
        .flex_1()
        .min_w_0()
        .items_center()
        .overflow_x_scroll()
        .gap(px(rhythm::GAP_TIGHT_PX));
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
            .flex_shrink_0()
            .gap(px(6.0))
            .h(px(TAB_BUTTON_HEIGHT_PX))
            .px(px(spacing::SPACE_2_PX + spacing::SPACE_HALF_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .text_meta_app(palette, cx)
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg))
            .on_click(act(cx, WorkbenchAction::ActivateRightPanelTab(tab)))
            .child(Icon::render(tab.icon(), TAB_ICON_PX, icon_color))
            .child(tab.label());
        button = if selected {
            button
                .bg(palette.surface_raised)
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .border_1()
                .border_color(palette.border_subtle)
        } else {
            button.text_color(palette.text_tertiary)
        };
        tabs = tabs.child(button);
    }
    header.child(tabs).child(full_width_toggle(
        state.review_full_width,
        drawer,
        palette,
        cx,
    ))
}

/// 全宽审阅只在并排布局下有意义；窄窗抽屉会隐式吃掉整个工作区，
/// 此时按钮禁用并附一条可见原因，绝不画成可点却无效。
fn full_width_toggle<V: PanelHost>(
    full: bool,
    drawer: bool,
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
    let enabled = !drawer;
    let icon_color = if !enabled {
        palette.text_tertiary
    } else if full {
        palette.action_on_inverse
    } else {
        palette.text_secondary
    };
    let label = if enabled {
        copy::REVIEW_FULL_WIDTH_ARIA
    } else {
        copy::REVIEW_FULL_WIDTH_DRAWER_DISABLED
    };
    let mut button = div()
        .id("review-full-width")
        .debug_selector(|| "review-full-width".into())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(px(TAB_BUTTON_HEIGHT_PX))
        .h(px(TAB_BUTTON_HEIGHT_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .a11y_button(label)
        .a11y_disabled(!enabled)
        .tab_index(0)
        .tab_stop(enabled)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .when(enabled, |button| {
            button
                .when(full, |button| button.bg(palette.action_inverse))
                .hover(move |style| style.bg(hover_bg))
                .active(move |style| style.bg(pressed_bg))
                .cursor_pointer()
                .on_click(crate::right_panel::cmd(
                    cx,
                    RightPanelCommand::ToggleReviewFullWidth,
                ))
        })
        .child(Icon::render(icon, TAB_ICON_PX, icon_color));
    if !enabled {
        button = button.text_color(palette.text_tertiary);
    }
    button
}

/// 抽屉态下的全宽禁用原因（单行可见，不只依赖无障碍标签）。
pub(crate) fn full_width_drawer_hint(palette: &Palette) -> impl IntoElement {
    div()
        .id("review-full-width-hint")
        .debug_selector(|| "review-full-width-hint".into())
        .w_full()
        .px(px(spacing::SPACE_2_PX))
        .py(px(spacing::SPACE_HALF_PX))
        .bg(widgets::bar_surface(palette))
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_tertiary)
        .child(copy::REVIEW_FULL_WIDTH_DRAWER_DISABLED)
}

/// 兼容断言：确保页签头高度取自统一栏高令牌。
#[cfg(test)]
pub(crate) const _TAB_HEADER_ASSERT: f32 = TAB_HEADER_HEIGHT_PX;
