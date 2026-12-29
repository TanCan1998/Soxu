//! 输入舱浮层外壳：锚定定位、点外关闭、补全弹层与 100ms 快淡入。
//!
//! 浮层四要素（`soxu_gui_visual_spec` §4）：`deferred(anchored(..))` 脱离裁切、
//! `.occlude()` 拦截穿透、点外关闭（`popup::dismissible`）、边缘钳制并向上翻转。
//! 定位以输入舱实测根边界为触发源：横向居中于输入舱所在列，纵向紧贴输入舱上沿，
//! 同时覆盖常规底部输入舱与空画布居中输入舱。键盘隔离由输入舱捕获层保证：
//! `Esc` 关闭当前浮层且不冒泡到底层 `StopTurn`。
//!
//! 具体面板：一体化选择器与统计详单在 `panels.rs`，`+`/权限/移交在 `menus.rs`；
//! 共用行构件在 `overlay_rows.rs`。

use gpui::{
    Anchor, AnyElement, Bounds, Div, ElementId, IntoElement, ParentElement, Pixels, SharedString,
    Styled, Window, anchored, deferred, div, point, prelude::*, px,
};
use soxu_ui::motion::ease_out_expo;
use soxu_ui::scrollbar::ScrollArea;
use soxu_ui::{Icon, popup};

use super::keys::activate_control;
use super::render::ViewSnapshot;
use super::{ComposerMenu, ComposerView};
use crate::composer::Autocomplete;
use crate::composer::autocomplete::AutocompleteKind;
use crate::composer::spec;
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};

pub(crate) use super::overlay_rows::{
    agent_mark, handoff_row, menu_row, menu_row_with_reason, menu_shell, permission_row,
    picker_empty, picker_group, picker_row, section_empty,
};

pub(super) const OVERLAY_KEY_CONTEXT: &str = "ComposerOverlay";
/// 浮层快淡入时长（`80–120ms` 档位）。
pub(super) const OVERLAY_FADE_MS: u64 = 100;

impl ComposerView {
    /// 打开中的浮层统一出口：`None` 表示没有浮层。
    pub(crate) fn render_overlay(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> Option<AnyElement> {
        let anchor = self.cache_slot_ref().and_then(|slot| slot.bounds.get());
        let placement = place_overlay(
            window.viewport_size(),
            anchor,
            self.cached_height(),
            spec::POPOVER_WIDTH_PX,
        );
        let overlay_id = if self.autocomplete.is_some() {
            "composer-autocomplete"
        } else {
            match self.menu {
                ComposerMenu::None => {
                    self.overlay_phase = None;
                    return None;
                }
                ComposerMenu::Picker => "composer-picker",
                ComposerMenu::Stats => "composer-stats",
                ComposerMenu::Plus | ComposerMenu::Permission | ComposerMenu::Handoff => {
                    "composer-menu"
                }
            }
        };
        let now = cx.background_executor().now();
        let started = match self.overlay_phase {
            Some((id, started)) if id == overlay_id => started,
            _ => {
                self.overlay_phase = Some((overlay_id, now));
                now
            }
        };
        let opacity = if cx.reduce_motion() {
            1.0
        } else {
            let elapsed = now.saturating_duration_since(started).as_secs_f32() * 1000.0;
            let t = (elapsed / OVERLAY_FADE_MS as f32).clamp(0.0, 1.0);
            if t < 1.0 {
                window.request_animation_frame();
            }
            ease_out_expo(t)
        };
        if let Some(auto) = self.autocomplete.clone() {
            let panel = self.autocomplete_panel(&auto, palette, cx);
            return Some(anchored_panel(
                "composer-autocomplete",
                placement,
                panel,
                palette,
                "composer-autocomplete-surface",
                opacity,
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
        Some(anchored_panel(
            id, placement, panel, palette, debug, opacity, cx,
        ))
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
            let aria = if auto.kind == AutocompleteKind::HashUnavailable {
                format!(
                    "{} · {}",
                    copy::AUTOCOMPLETE_HASH_UNAVAILABLE,
                    copy::AUTOCOMPLETE_HASH_HINT
                )
            } else {
                let detail = auto
                    .rows
                    .first()
                    .map(|(_, detail)| detail.as_str())
                    .unwrap_or_default();
                format!("{} · {detail}", auto.kind.title())
            };
            return row.role(gpui::Role::Label).aria_value(aria);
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
    /// 浮层左上角横坐标（锚定输入舱中心并保留两侧边距）。
    pub(super) x: Pixels,
    /// 浮层底边纵坐标（`BottomLeft` 锚点位置）。
    pub(super) bottom: Pixels,
    /// 浮层稳定宽度（不超视口可用宽度）。
    pub(super) width: Pixels,
    /// 浮层内容最大高度；超出后由内部滚动条承接。
    pub(super) max_height: Pixels,
}

/// 计算输入舱浮层位置：横向锚定输入舱实测中心，底边贴近输入舱上沿。
///
/// `anchor` 是输入舱根节点的实测边界（常规布局贴在状态栏上方，空画布布局垂直居中），
/// 保证两种布局下浮层都严格贴着真实触发源而不是屏幕底部；缺省时回落到旧的视口居中口径。
/// 安全顶边保留标题栏高度与 `8px` 边距，确保浮层不会盖住标题栏/窗口控制簇。
pub(super) fn place_overlay(
    viewport: gpui::Size<Pixels>,
    anchor: Option<Bounds<Pixels>>,
    composer_height: Pixels,
    preferred_width_px: f32,
) -> OverlayPlacement {
    let margin = px(spacing::SPACE_2_PX);
    let safe_top = px(sizing::TITLEBAR_HEIGHT_PX) + margin;
    let (center_x, composer_top) = match anchor {
        Some(bounds) => (bounds.center().x, bounds.top()),
        None => (
            viewport.width / 2.0,
            (viewport.height - px(sizing::STATUSBAR_HEIGHT_PX) - composer_height).max(px(0.0)),
        ),
    };
    let bottom = (composer_top - px(spec::POPOVER_GAP_PX)).max(safe_top);
    // 外框上下各 `1px` 描边计入总高，从可用高度中预留 `2px`。
    let available = (bottom - safe_top - px(spacing::SPACE_HALF_PX)).max(px(0.0));
    let inner_width = (viewport.width - px(spacing::SPACE_4_PX)).max(px(0.0));
    let width = px(preferred_width_px).min(inner_width);
    let max_x = (viewport.width - margin - width).max(margin);
    let x = (center_x - width / 2.0).clamp(margin, max_x);
    OverlayPlacement {
        x,
        bottom,
        width,
        max_height: available,
    }
}

/// 把面板包成统一表面外壳 + 内部滚动 + 点外关闭 + 穿透阻挡的锚定浮层。
///
/// 表面令牌：`surface_floating` 底、`border_strong` 1px 内聚描边、`radius.md` 圆角；
/// 纯黑规范禁止外阴影，层级由亮度阶差与描边表达。全部输入舱浮层（`+`/权限/移交/
/// 补全/选择器/统计）共用此入口，保证背景、边界与宽度一致。
#[allow(clippy::too_many_arguments)]
fn anchored_panel(
    id: &'static str,
    placement: OverlayPlacement,
    panel: impl IntoElement,
    palette: &Palette,
    debug_selector: &'static str,
    opacity: f32,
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
        .opacity(opacity)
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

/// 补全类别图标（`/`、`@`、`#` 三枚签名符）。
fn sigil_icon(kind: AutocompleteKind) -> Icon {
    match kind {
        AutocompleteKind::Slash => Icon::Slash,
        AutocompleteKind::Agent => Icon::AtSign,
        AutocompleteKind::Hash
        | AutocompleteKind::HashEmpty
        | AutocompleteKind::HashUnavailable => Icon::Hash,
    }
}

#[cfg(test)]
mod tests;
