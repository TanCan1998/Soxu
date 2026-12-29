//! 输入舱浮层共用的菜单 / 选择器行构件。

use gpui::{Div, ElementId, ParentElement, SharedString, Stateful, Styled, div, prelude::*, px};
use soxu_ui::Icon;
use soxu_ui::a11y::{A11yExt, toggled};

use crate::composer::{picker, spec};
use crate::i18n::LocalizedStr;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

/// 菜单外壳：标题 + 纵向分组。
/// 菜单节点须与行同处 deferred 子树，预绘制时才会建立父子关系。
pub(crate) fn menu_shell(title: LocalizedStr, palette: &Palette) -> Stateful<Div> {
    div()
        .id(title.key())
        .role(gpui::Role::Menu)
        .aria_label(title)
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .p(px(spacing::SPACE_2_PX))
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(SharedString::from(title)),
        )
}

/// 每一组独立声明单选关系，同时保留原有的行间距。
pub(crate) fn picker_group(title: LocalizedStr, palette: &Palette) -> Stateful<Div> {
    div()
        .id(title.key())
        .role(gpui::Role::RadioGroup)
        .aria_label(title)
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .child(section_header(title, palette))
}

/// 面板分组标题。
fn section_header(title: LocalizedStr, palette: &Palette) -> Div {
    div()
        .px(px(spacing::SPACE_1_PX))
        .pt(px(spacing::SPACE_1_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_tertiary)
        .child(SharedString::from(title))
}

/// 选择器空态只提供说明，不占用焦点或提供激活动作。
pub(crate) fn picker_empty(text: LocalizedStr, palette: &Palette) -> Stateful<Div> {
    section_empty(text, palette)
        .id(text.key())
        .role(gpui::Role::Label)
        .aria_value(text)
}

/// 面板空态说明（警示色 + 明确文案，不隐藏入口）。
pub(crate) fn section_empty(text: LocalizedStr, palette: &Palette) -> Div {
    div()
        .px(px(spacing::SPACE_2_PX))
        .py(px(spacing::SPACE_1_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.semantic_warning)
        .child(SharedString::from(text))
}

/// 选择器行：左侧勾选/箭头语义 + 文案。
pub(crate) fn picker_row(
    id: String,
    selected: bool,
    label: impl AsRef<str>,
    palette: &Palette,
) -> Stateful<Div> {
    let label = label.as_ref();
    div()
        .id(ElementId::Name(SharedString::from(id)))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_1_5_PX))
        .h(px(spec::MENU_ROW_HEIGHT_PX))
        .px(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .cursor_pointer()
        .bg(if selected {
            palette.surface_control
        } else {
            crate::composer::hsla_transparent()
        })
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(if selected {
            palette.text_primary
        } else {
            palette.text_secondary
        })
        .role(gpui::Role::RadioButton)
        .aria_label(label.to_owned())
        .aria_toggled(toggled(selected))
        .hover(|style| style.bg(palette.interaction_hover))
        .child(if selected {
            Icon::Check.render(spec::INLINE_ICON_PX, palette.semantic_success)
        } else {
            Icon::ChevronRight.render(spec::INLINE_ICON_PX, palette.text_tertiary)
        })
        .child(SharedString::from(label.to_owned()))
}

/// 菜单行：可选禁用态与选中态。
pub(crate) fn menu_row(
    id: String,
    label: impl AsRef<str>,
    enabled: bool,
    selected: bool,
    palette: &Palette,
) -> Stateful<Div> {
    let label = label.as_ref();
    let text_color = if !enabled {
        palette.action_disabled_fg
    } else if selected {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    div()
        .id(ElementId::Name(SharedString::from(id)))
        .flex()
        .flex_row()
        .items_center()
        .h(px(spec::MENU_ROW_HEIGHT_PX))
        .px(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(if selected {
            palette.surface_control
        } else {
            crate::composer::hsla_transparent()
        })
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(text_color)
        .role(gpui::Role::MenuItem)
        .aria_label(label.to_owned())
        .a11y_disabled(!enabled)
        .when(enabled, |row| {
            row.cursor_pointer()
                .hover(|style| style.bg(palette.interaction_hover))
        })
        .child(SharedString::from(label.to_owned()))
}

/// 权限选项互斥，未选项也需要显式提供未勾选状态。
pub(crate) fn permission_row(
    level: soxu_protocol::PermissionLevel,
    enabled: bool,
    selected: bool,
    palette: &Palette,
) -> Stateful<Div> {
    menu_row(
        format!("permission-option-{level:?}"),
        super::support::permission_label(level),
        enabled,
        selected,
        palette,
    )
    .role(gpui::Role::MenuItemRadio)
    .aria_toggled(toggled(selected))
}

/// 移交行的视觉分组标题不在行内，读屏名称补齐代理以区分同名模型。
pub(crate) fn handoff_row(
    id: String,
    agent: &str,
    label: &str,
    palette: &Palette,
) -> Stateful<Div> {
    menu_row(id, label, true, false, palette).aria_label(format!("{agent} · {label}"))
}

/// 带禁用原因的多行菜单行：标签与原因分行且允许自动换行，保证原因完整可读。
///
/// 固定单行高度会把长原因在右缘截断；此处行高随内容增长，标签与原因各自独占
/// 一行并在 `320px` 浮层内换行，`aria_label` 保留完整「标签（原因）」文本。
pub(crate) fn menu_row_with_reason(
    id: String,
    label: impl AsRef<str>,
    reason: impl AsRef<str>,
    key: &'static str,
    palette: &Palette,
) -> Stateful<Div> {
    let label = label.as_ref();
    let reason = reason.as_ref();
    let full = format!("{label}（{reason}）");
    let label_selector = format!("plus-label:{key}");
    let reason_selector = format!("plus-reason:{key}");
    div()
        .id(ElementId::Name(SharedString::from(id)))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(spacing::SPACE_HALF_PX))
        .w_full()
        .min_w_0()
        .min_h(px(spec::MENU_ROW_HEIGHT_PX))
        .py(px(spacing::SPACE_1_PX))
        .px(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(crate::composer::hsla_transparent())
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(palette.action_disabled_fg)
        .role(gpui::Role::MenuItem)
        .aria_label(full)
        .a11y_disabled(true)
        .child(
            div()
                .min_w_0()
                .w_full()
                .whitespace_normal()
                .debug_selector(move || label_selector.clone())
                .child(SharedString::from(label.to_owned())),
        )
        .child(
            div()
                .min_w_0()
                .w_full()
                .whitespace_normal()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .debug_selector(move || reason_selector.clone())
                .child(SharedString::from(reason.to_owned())),
        )
}

/// 代理品牌标记：7 大原生 CLI 用官方矢量，未知代理回落 `bot` 图标。
pub(crate) fn agent_mark(agent_id: &str, palette: &Palette) -> gpui::AnyElement {
    match picker::brand_for(agent_id) {
        Some(brand) => brand.render(spec::INLINE_ICON_PX).into_any_element(),
        None => Icon::Bot
            .render(spec::INLINE_ICON_PX, palette.text_secondary)
            .into_any_element(),
    }
}
