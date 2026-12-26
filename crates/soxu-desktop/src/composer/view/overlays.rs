//! 输入舱浮层外壳：锚定定位、点外关闭、补全弹层与共用的行/分组构件。
//!
//! 浮层四要素（`soxu_gui_visual_spec` §4）：`deferred(anchored(..))` 脱离裁切、
//! `.occlude()` 拦截穿透、点外关闭（`popup::dismissible`）、边缘钳制并向上翻转。
//! 键盘隔离由输入舱捕获层保证：`Esc` 关闭当前浮层且不冒泡到底层 `StopTurn`。
//!
//! 具体面板：一体化选择器与统计详单在 `panels.rs`，`+`/权限/移交在 `menus.rs`。

use gpui::{
    Anchor, AnyElement, Div, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled,
    Window, anchored, deferred, div, point, prelude::*, px,
};
use soxu_ui::a11y::{A11yExt, toggled};
use soxu_ui::scrollbar::ScrollArea;
use soxu_ui::{Icon, popup};

use super::keys::activate_control;
use super::render::ViewSnapshot;
use super::{ComposerMenu, ComposerView};
use crate::composer::Autocomplete;
use crate::composer::autocomplete::AutocompleteKind;
use crate::composer::{picker, spec};
use crate::i18n::LocalizedStr;
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};

pub(super) const OVERLAY_KEY_CONTEXT: &str = "ComposerOverlay";

impl ComposerView {
    /// 打开中的浮层统一出口：`None` 表示没有浮层。
    pub(crate) fn render_overlay(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> Option<AnyElement> {
        let placement = place_overlay(
            window.viewport_size(),
            self.cached_height(),
            spec::POPOVER_WIDTH_PX,
        );
        if let Some(auto) = self.autocomplete.clone() {
            let panel = self.autocomplete_panel(&auto, palette, cx);
            return Some(anchored_panel(
                "composer-autocomplete",
                placement,
                panel,
                palette,
                "composer-autocomplete-surface",
                cx,
            ));
        }
        let (id, debug) = match self.menu {
            ComposerMenu::None => return None,
            ComposerMenu::Picker => ("composer-picker-popover", "composer-picker-surface"),
            ComposerMenu::Stats => ("composer-stats-popover", "composer-stats-surface"),
            ComposerMenu::Plus | ComposerMenu::Permission | ComposerMenu::Handoff => {
                ("composer-menu-popover", "composer-menu-surface")
            }
        };
        let panel = match self.menu {
            ComposerMenu::Picker => self.picker_panel(snap, palette, cx).into_any_element(),
            ComposerMenu::Stats => self
                .stats_panel(&snap.stats, palette, cx)
                .into_any_element(),
            _ => self.menu_panel(snap, palette, cx)?.into_any_element(),
        };
        Some(anchored_panel(id, placement, panel, palette, debug, cx))
    }

    /// 补全弹层：最多 8 行、每行 34px，命中项高亮。
    fn autocomplete_panel(
        &mut self,
        auto: &Autocomplete,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::Stateful<Div> {
        let mut panel = autocomplete_shell(auto)
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_HALF_PX))
            .p(px(spacing::SPACE_1_5_PX))
            .child(
                div()
                    .px(px(spacing::SPACE_1_PX))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(SharedString::from(auto.kind.title())),
            );
        for index in 0..auto.visible_rows() {
            panel = panel.child(self.autocomplete_row(auto, index, palette, cx));
        }
        panel
    }

    fn autocomplete_row(
        &mut self,
        auto: &Autocomplete,
        index: usize,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::Stateful<Div> {
        let (value, detail) = &auto.rows[index];
        let selectable = auto.is_selectable();
        let selected = selectable && index == auto.selected;
        let row = div()
            .id(ElementId::Name(SharedString::from(format!(
                "composer-auto-{index}"
            ))))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .px(px(spacing::SPACE_2_PX))
            .h(px(spec::AUTOCOMPLETE_ROW_HEIGHT_PX))
            .rounded(px(radius::RADIUS_SM_PX))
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
            .child(sigil_icon(auto.kind).render(spec::INLINE_ICON_PX, palette.text_tertiary))
            .child(SharedString::from(value.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(palette.text_tertiary)
                    .child(SharedString::from(detail.clone())),
            );
        if !selectable {
            // `#` 空态只是说明块：不可聚焦、不可确认，也不吞掉 `Enter`。
            return row.role(gpui::Role::Label).aria_value(format!(
                "{} · {}",
                copy::AUTOCOMPLETE_HASH_UNAVAILABLE,
                copy::AUTOCOMPLETE_HASH_HINT
            ));
        }

        let row = row
            .role(gpui::Role::ListBoxOption)
            .aria_label(value.clone())
            .aria_description(detail.clone())
            .aria_selected(selected)
            .cursor_pointer()
            .hover(|style| style.bg(palette.interaction_hover));
        let focus = self.focus_for(format!("composer-autocomplete:{index}"), cx);
        activate_control(
            row,
            true,
            200 + index,
            &focus,
            palette,
            cx,
            move |this, window, cx| {
                if let Some(state) = this.autocomplete.as_mut() {
                    state.selected = index;
                }
                this.apply_autocomplete(window, cx);
            },
        )
    }
}

fn autocomplete_shell(auto: &Autocomplete) -> gpui::Stateful<Div> {
    div()
        .id("composer-autocomplete-content")
        .when(auto.is_selectable(), |panel| {
            panel
                .role(gpui::Role::ListBox)
                .aria_label(auto.kind.title())
        })
}

/// 输入舱锚定浮层的窗口内几何：底边锚在输入舱上沿上方，高度受安全顶边约束。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OverlayPlacement {
    /// 浮层左上角横坐标（视口居中并保留两侧边距）。
    pub(super) x: Pixels,
    /// 浮层底边纵坐标（`BottomLeft` 锚点位置）。
    pub(super) bottom: Pixels,
    /// 浮层稳定宽度（不超视口可用宽度）。
    pub(super) width: Pixels,
    /// 浮层内容最大高度；超出后由内部滚动条承接。
    pub(super) max_height: Pixels,
}

/// 计算输入舱浮层位置：水平居中，底边贴近输入舱上沿，顶部避开标题栏与控制簇。
///
/// 工作台宿主中输入舱位于状态横梁之上，因此输入舱上沿 = 视口高 − 状态栏 − 输入舱实测高。
/// 安全顶边保留标题栏高度与 `8px` 边距，确保浮层不会盖住标题栏/窗口控制簇。
pub(super) fn place_overlay(
    viewport: gpui::Size<Pixels>,
    composer_height: Pixels,
    preferred_width_px: f32,
) -> OverlayPlacement {
    let margin = px(spacing::SPACE_2_PX);
    let safe_top = px(sizing::TITLEBAR_HEIGHT_PX) + margin;
    let composer_top =
        (viewport.height - px(sizing::STATUSBAR_HEIGHT_PX) - composer_height).max(px(0.0));
    let bottom = (composer_top - px(spec::POPOVER_GAP_PX)).max(safe_top);
    // 外框上下各 `1px` 描边计入总高，从可用高度中预留 `2px`。
    let available = (bottom - safe_top - px(spacing::SPACE_HALF_PX)).max(px(0.0));
    let inner_width = (viewport.width - px(spacing::SPACE_4_PX)).max(px(0.0));
    let width = px(preferred_width_px).min(inner_width);
    let x = margin + ((inner_width - width) / 2.0).max(px(0.0));
    OverlayPlacement {
        x,
        bottom,
        width,
        max_height: available,
    }
}

/// 把面板包成统一表面外壳 + 内部滚动 + 点外关闭 + 穿透阻断的锚定浮层。
///
/// 表面令牌：`surface_floating` 底、`border_strong` 1px 内聚描边、`radius.md` 圆角；
/// 纯黑规范禁止外阴影，层级由亮度阶差与描边表达。全部输入舱浮层（`+`/权限/移交/
/// 补全/选择器/统计）共用此入口，保证背景、边界与宽度一致。
fn anchored_panel(
    id: &'static str,
    placement: OverlayPlacement,
    panel: impl IntoElement,
    palette: &Palette,
    debug_selector: &'static str,
    cx: &mut gpui::Context<ComposerView>,
) -> AnyElement {
    let weak = cx.weak_entity();
    let content = div()
        .id(ElementId::Name(SharedString::from(format!("{id}-scroll"))))
        .flex()
        .flex_col()
        .min_w_0()
        .w_full()
        .child(panel);
    let surface = div()
        .key_context(OVERLAY_KEY_CONTEXT)
        .occlude()
        .flex()
        .flex_col()
        .min_w_0()
        .w(placement.width)
        .bg(palette.surface_floating)
        .border_1()
        .border_color(palette.border_strong)
        .rounded(px(radius::RADIUS_MD_PX))
        .overflow_hidden()
        .text_color(palette.text_primary)
        .debug_selector(move || debug_selector.to_owned())
        .child(
            ScrollArea::new(SharedString::from(format!("{id}-scroll-area")), content)
                .max_height(placement.max_height),
        );
    let dismissible = popup::dismissible(
        ElementId::Name(SharedString::from(id)),
        surface,
        move |_window, cx| {
            let _ = weak.update(cx, |view, cx| view.close_menu(cx));
        },
    );
    deferred(
        anchored()
            .anchor(Anchor::BottomLeft)
            .position(point(placement.x, placement.bottom))
            .snap_to_window_with_margin(px(spacing::SPACE_2_PX))
            .child(dismissible),
    )
    .into_any_element()
}

/// 菜单外壳：标题 + 纵向分组。
/// 菜单节点须与行同处 deferred 子树，预绘制时才会建立父子关系。
pub(crate) fn menu_shell(title: LocalizedStr, palette: &Palette) -> gpui::Stateful<Div> {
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
pub(super) fn picker_group(title: LocalizedStr, palette: &Palette) -> gpui::Stateful<Div> {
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
pub(super) fn picker_empty(text: LocalizedStr, palette: &Palette) -> gpui::Stateful<Div> {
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
) -> gpui::Stateful<Div> {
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
) -> gpui::Stateful<Div> {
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
pub(super) fn permission_row(
    level: soxu_protocol::PermissionLevel,
    enabled: bool,
    selected: bool,
    palette: &Palette,
) -> gpui::Stateful<Div> {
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
pub(super) fn handoff_row(
    id: String,
    agent: &str,
    label: &str,
    palette: &Palette,
) -> gpui::Stateful<Div> {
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
) -> gpui::Stateful<Div> {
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
pub(crate) fn agent_mark(agent_id: &str, palette: &Palette) -> AnyElement {
    match picker::brand_for(agent_id) {
        Some(brand) => brand.render(spec::INLINE_ICON_PX).into_any_element(),
        None => Icon::Bot
            .render(spec::INLINE_ICON_PX, palette.text_secondary)
            .into_any_element(),
    }
}

/// 补全类别图标（`/`、`@`、`#` 三枚签名符）。
fn sigil_icon(kind: AutocompleteKind) -> Icon {
    match kind {
        AutocompleteKind::Slash => Icon::Slash,
        AutocompleteKind::Agent => Icon::AtSign,
        AutocompleteKind::HashUnavailable => Icon::Hash,
    }
}

#[cfg(test)]
mod tests;
