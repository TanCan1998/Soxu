//! 外观分区：表面材质四档可视化选择卡片行。
//!
//! 每档卡片含双层迷你预览（外框玻璃层 + 内嵌圆角纸面块 + 强调点），
//! 支持 Tab 焦点、Enter/Space 键盘激活与点击实时切换并持久化。

use gpui::{
    AnyElement, App, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use soxu_ui::SurfaceMaterial;
use soxu_ui::a11y::A11yExt;
use soxu_ui::keynav::{ActivationExt, KeyStop};
use soxu_ui::theme::elevation;

use super::SectionCtx;
use crate::i18n::wave_e2_text as e2;
use crate::settings::model::{field_row, material_label};
use crate::shell::chrome::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 卡片宽度：两格 32px 刻度加一格 12px 留白，四卡并排可落在设置行控件槽内。
const CARD_WIDTH_PX: f32 = spacing::SPACE_8_PX * 2.0 + spacing::SPACE_3_PX;
/// 迷你预览宽度：两格 32px 刻度。
const PREVIEW_WIDTH_PX: f32 = spacing::SPACE_8_PX * 2.0;

/// 外观分区「表面材质」行。
pub(super) fn row(ctx: &SectionCtx<'_>) -> AnyElement {
    field_row(
        e2::SETTING_MATERIAL,
        e2::SETTING_MATERIAL,
        Some(e2::MATERIAL_HINT),
        MaterialCards {
            selected: crate::preferences::ui_material(ctx.dialog.preferences().surface_material),
            base: *ctx.palette,
            chrome: ctx.chrome.clone(),
        },
    )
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
                let label = material_label(protocol_material(material));
                let selected = material == self.selected;
                let preview = preview_base.with_material(material);
                let focus = focus_state.read(cx).focus[index].clone();
                let focus_click = focus.clone();
                let chrome = self.chrome.clone();

                let preview_box = div()
                    .debug_selector(|| format!("settings-material-preview:{index}"))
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
                                    .debug_selector(|| format!("settings-material-dot:{index}"))
                                    .size(px(spacing::SPACE_1_5_PX))
                                    .rounded_full()
                                    .bg(preview.semantic_accent),
                            ),
                    );

                div()
                    .id(("settings-material-card", index))
                    .debug_selector(move || format!("settings-material-card:{index}:{selected}"))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(spacing::SPACE_1_PX))
                    .w(px(CARD_WIDTH_PX))
                    .p(px(spacing::SPACE_1_PX))
                    .rounded(px(radius::RADIUS_MD_PX))
                    .border_1()
                    .border_color(if selected {
                        preview.semantic_accent_border
                    } else {
                        preview.border_hairline
                    })
                    .bg(if selected {
                        preview.surface_raised
                    } else {
                        preview.surface_inset
                    })
                    .hover(move |style| {
                        style
                            .border_color(preview.border_strong)
                            .bg(preview.surface_raised)
                    })
                    .track_focus(&focus.clone().tab_stop(true))
                    .key_stop(preview.border_focus_ring)
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        focus_click.focus(window, cx);
                    })
                    .a11y(gpui::Role::RadioButton, label.text())
                    .aria_selected(selected)
                    .on_activate(move |window, cx| {
                        chrome.send(WorkbenchAction::SetSurfaceMaterial(material), window, cx);
                    })
                    .child(preview_box)
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(if selected {
                                preview.text_primary
                            } else {
                                preview.text_secondary
                            })
                            .child(label),
                    )
            })
            .collect::<Vec<_>>();

        div()
            .debug_selector(|| "settings-material-cards".into())
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(spacing::SPACE_2_PX))
            .children(cards)
    }
}

fn protocol_material(material: SurfaceMaterial) -> soxu_protocol::SurfaceMaterial {
    crate::preferences::protocol_material(material)
}
