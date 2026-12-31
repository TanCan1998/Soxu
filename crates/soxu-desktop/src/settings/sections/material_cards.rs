//! 外观分区：表面材质四档可视化选择卡片行。
//!
//! 每档卡片含双层迷你预览（外框玻璃层 + 内嵌圆角纸面块 + 强调点）、材质名称与
//! 说明，2×2 等宽网格排布；支持 Tab 焦点、Enter/Space 键盘激活与点击实时切换
//! 并持久化。

use gpui::{
    AnyElement, App, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, px,
};
use soxu_ui::a11y::A11yExt;
use soxu_ui::keynav::{ActivationExt, KeyStop};
use soxu_ui::theme::elevation;
use soxu_ui::{SurfaceMaterial, TypographyExt, rhythm};

use super::SectionCtx;
use crate::i18n::UiTextId;
use crate::i18n::wave_e2_text as e2;
use crate::settings::model::{material_description, material_label};
use crate::shell::chrome::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing};
use crate::ui::state::WorkbenchAction;

/// 迷你预览宽度：两格 32px 刻度。
const PREVIEW_WIDTH_PX: f32 = spacing::SPACE_8_PX * 2.0;

/// 外观分区「表面材质」行。
pub(super) fn row(ctx: &SectionCtx<'_>) -> AnyElement {
    let id = e2::SETTING_MATERIAL.ui_id();
    let title = e2::SETTING_MATERIAL.to_string();
    let description = e2::MATERIAL_HINT.to_string();
    div()
        .debug_selector(move || format!("settings:{id}"))
        .flex()
        .flex_col()
        .flex_none()
        .min_w_0()
        .w_full()
        .px(px(rhythm::CARD_PAD_PX))
        .py(px(rhythm::GAP_SECTION_PX))
        .gap(px(rhythm::GAP_CARD_PX))
        .child(soxu_ui::a11y::described_scope(
            title.clone(),
            Some(description.clone().into()),
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(rhythm::GAP_TIGHT_PX))
                .child(div().text_body_strong_default(ctx.palette).child(title))
                .child(div().text_meta_default(ctx.palette).child(description)),
        )
        .child(MaterialCards {
            selected: crate::preferences::ui_material(ctx.dialog.preferences().surface_material),
            base: *ctx.palette,
            chrome: ctx.chrome.clone(),
        })
        .child(soxu_ui::a11y::end_label_scope())
        .into_any_element()
}

struct MaterialCardFocus {
    focus: [FocusHandle; 4],
}

impl MaterialCardFocus {
    fn new(cx: &mut gpui::Context<Self>) -> Self {
        Self {
            focus: [
                cx.focus_handle(),
                cx.focus_handle(),
                cx.focus_handle(),
                cx.focus_handle(),
            ],
        }
    }
}

#[derive(gpui::IntoElement)]
struct MaterialCards {
    selected: SurfaceMaterial,
    base: Palette,
    chrome: ChromeActions,
}

impl RenderOnce for MaterialCards {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus_state = window.use_keyed_state(
            SharedString::from("settings-material-cards"),
            cx,
            |_, cx| MaterialCardFocus::new(cx),
        );
        let preview_base = if self.base.is_dark {
            Palette::dark()
        } else {
            Palette::light()
        };
        let preview_base = if preview_base.semantic_accent == self.base.semantic_accent {
            preview_base
        } else {
            preview_base.with_accent(self.base.semantic_accent)
        };
        let cards = SurfaceMaterial::ALL
            .into_iter()
            .enumerate()
            .map(|(index, material)| {
                let focus = focus_state.read(cx).focus[index].clone();
                material_card(
                    index,
                    material,
                    material == self.selected,
                    self.base,
                    preview_base.with_material(material),
                    focus,
                    &self.chrome,
                )
            })
            .collect::<Vec<_>>();

        div()
            .debug_selector(|| "settings-material-cards".into())
            .grid()
            .grid_cols(2)
            .gap(px(rhythm::GAP_CARD_PX))
            .w_full()
            .min_w_0()
            .children(cards)
    }
}

/// 单档材质卡片：外框底色/边框/文字全部取当前主题 `base`，仅内部迷你预览取该档 `preview`。
fn material_card(
    index: usize,
    material: SurfaceMaterial,
    selected: bool,
    base: Palette,
    preview: Palette,
    focus: FocusHandle,
    chrome: &ChromeActions,
) -> Stateful<Div> {
    let label = material_label(protocol_material(material));
    let description = material_description(protocol_material(material));
    let focus_click = focus.clone();
    let chrome = chrome.clone();
    let label_color = if selected {
        base.text_primary
    } else {
        base.text_secondary
    };
    let description_color = if selected {
        base.text_secondary
    } else {
        base.text_tertiary
    };
    let hover_border = base.border_strong;
    let hover_bg = base.surface_raised;

    div()
        .id(("settings-material-card", index))
        .debug_selector(move || format!("settings-material-card:{index}:{selected}"))
        .flex()
        .flex_col()
        .items_center()
        .min_w_0()
        .gap(px(spacing::SPACE_1_5_PX))
        // 水平内边距收窄到 12px（与网格间距同刻度），把卡片宽度让给说明文案，
        // 避免 12px 的「Windows 11 Mica Alt，多标签工作台默认推荐」末字孤字折行。
        .px(px(rhythm::GAP_CARD_PX))
        .py(px(rhythm::CARD_PAD_PX))
        .rounded(px(radius::RADIUS_MD_PX))
        .border_1()
        .border_color(if selected {
            base.semantic_accent_border
        } else {
            base.border_hairline
        })
        .bg(if selected {
            base.surface_raised
        } else {
            base.surface_card_muted
        })
        .hover(move |style| style.border_color(hover_border).bg(hover_bg))
        .track_focus(&focus.tab_stop(true))
        .key_stop(base.border_focus_ring)
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
            focus_click.focus(window, cx);
        })
        .a11y(gpui::Role::RadioButton, label.text())
        .aria_selected(selected)
        .on_activate(move |window, cx| {
            chrome.send(WorkbenchAction::SetSurfaceMaterial(material), window, cx);
        })
        .child(preview_box(index, preview))
        .child(
            div()
                .flex_none()
                .w_full()
                .text_center()
                .text_body_strong_default(&base)
                .text_color(label_color)
                .child(label),
        )
        .child(
            div()
                .debug_selector(move || format!("settings-material-desc:{index}"))
                .flex_none()
                .w_full()
                .text_center()
                .text_meta_default(&base)
                .text_color(description_color)
                .child(description),
        )
}

/// 双层迷你预览：外框玻璃层（材质外框透明度）+ 内嵌圆角纸面块 + 强调点。
fn preview_box(index: usize, preview: Palette) -> Div {
    div()
        .debug_selector(move || format!("settings-material-preview:{index}"))
        .flex_none()
        .w(px(PREVIEW_WIDTH_PX))
        .h(px(sizing::SIDEBAR_ROW_HEIGHT_PX))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(radius::RADIUS_SM_PX))
        .border_1()
        .border_color(preview.border_hairline)
        .bg(preview.surface_sidebar)
        .shadow(elevation::paper_elevation(&preview))
        .child(
            div()
                .w(px(sizing::DOCK_PILL_HEIGHT_PX))
                .h(px(spacing::SPACE_6_PX))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius::RADIUS_XS_PX))
                .border_1()
                .border_color(preview.border_subtle)
                .bg(preview.surface_canvas)
                .child(
                    div()
                        .debug_selector(move || format!("settings-material-dot:{index}"))
                        .size(px(spacing::SPACE_1_5_PX))
                        .rounded_full()
                        .bg(preview.semantic_accent),
                ),
        )
}

fn protocol_material(material: SurfaceMaterial) -> soxu_protocol::SurfaceMaterial {
    crate::preferences::protocol_material(material)
}
