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
use soxu_ui::components::SettingRow;
use soxu_ui::keynav::{ActivationExt, KeyStop};
use soxu_ui::theme::elevation;
use soxu_ui::{SurfaceMaterial, TypographyExt, rhythm};

use super::SectionCtx;
use crate::i18n::UiTextId;
use crate::i18n::wave_e2_text as e2;
use crate::settings::model::{material_description, material_description_width_px, material_label};
use crate::shell::chrome::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 迷你预览宽度：两格 32px 刻度。
const PREVIEW_WIDTH_PX: f32 = spacing::SPACE_8_PX * 2.0;
/// 受控折行的宽度安全余量：吸收盒模型取整误差，确保折出的行永不触发二次自动换行。
const WRAP_SAFETY_MARGIN_PX: f32 = 1.0;

/// 外观分区「表面材质」行：复用 `SettingRow` 的堆叠变体承载标题、说明与下方卡片网格。
pub(super) fn row(ctx: &SectionCtx<'_>) -> AnyElement {
    let id = e2::SETTING_MATERIAL.ui_id();
    let title = e2::SETTING_MATERIAL.to_string();
    let description = e2::MATERIAL_HINT.to_string();
    let cards = MaterialCards {
        selected: crate::preferences::ui_material(ctx.dialog.preferences().surface_material),
        base: *ctx.palette,
        chrome: ctx.chrome.clone(),
        desc_width_px: material_description_width_px(ctx.viewport_width_px),
    };
    let row = SettingRow::new(id, title)
        .description(description)
        .stacked()
        .content(cards);
    div()
        .flex_none()
        .debug_selector(move || format!("settings:{id}"))
        .child(row)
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
    /// 卡片说明文案的可用行宽（px），随设置弹窗几何变化。
    desc_width_px: f32,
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
        let typo = soxu_ui::theme::typography::current(cx);
        let text_system = window.text_system().clone();
        let cards = SurfaceMaterial::ALL
            .into_iter()
            .enumerate()
            .map(|(index, material)| {
                let focus = focus_state.read(cx).focus[index].clone();
                material_card(MaterialCardSpec {
                    index,
                    material,
                    selected: material == self.selected,
                    base: self.base,
                    preview: preview_base.with_material(material),
                    focus,
                    chrome: &self.chrome,
                    typo: &typo,
                    text_system: &text_system,
                    desc_width_px: self.desc_width_px,
                })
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

/// 单档材质卡片的渲染入参（避免位置参数过多导致含义漂移）。
struct MaterialCardSpec<'a> {
    index: usize,
    material: SurfaceMaterial,
    selected: bool,
    base: Palette,
    preview: Palette,
    focus: FocusHandle,
    chrome: &'a ChromeActions,
    typo: &'a soxu_ui::theme::typography::TypographyConfig,
    text_system: &'a gpui::WindowTextSystem,
    desc_width_px: f32,
}

/// 单档材质卡片：外框底色/边框/文字全部取当前主题 `base`，仅内部迷你预览取该档 `preview`。
fn material_card(spec: MaterialCardSpec<'_>) -> Stateful<Div> {
    let MaterialCardSpec {
        index,
        material,
        selected,
        base,
        preview,
        focus,
        chrome,
        typo,
        text_system,
        desc_width_px,
    } = spec;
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
    // 说明文案按卡片真实可用行宽做受控均衡折行：整段放得下时保持单行，
    // 放大字号后优先在标点/空格后折成均衡多行，避免自动换行留下单字尾行。
    let description_font = gpui::font(typo.ui_family.clone());
    let description_font_size = typo.scaled_px(typography::TEXT_CAPTION_PX);
    let wrap_width_px = (desc_width_px - WRAP_SAFETY_MARGIN_PX).max(1.0);
    let mut measure = |line: &str| -> f32 {
        let run = gpui::TextRun {
            len: line.len(),
            font: description_font.clone(),
            color: description_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        text_system
            .shape_line(
                SharedString::from(line.to_owned()),
                description_font_size,
                &[run],
                None,
            )
            .width()
            .as_f32()
    };
    let description_lines: Vec<String> =
        soxu_ui::text_wrap::balanced_lines(description.text(), wrap_width_px, &mut measure);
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
        // 水平内边距收窄到 12px（与网格间距同刻度），把卡片宽度让给说明文案；
        // 配合 `text_wrap::balanced_lines` 的受控均衡折行，12–17px 全档位都不会出现
        // 自动换行留下的末字孤行（单行放得下时仍保持原样单行）。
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
                .text_body_strong(&base, typo)
                .text_color(label_color)
                .child(label),
        )
        .child(
            div()
                .debug_selector(move || format!("settings-material-desc:{index}"))
                .flex()
                .flex_col()
                .items_center()
                .flex_none()
                .w_full()
                .text_meta(&base, typo)
                .text_color(description_color)
                .children(description_lines.into_iter().enumerate().map(
                    move |(line_index, line)| {
                        div()
                            .debug_selector(move || {
                                format!("settings-material-desc-line:{index}:{line_index}")
                            })
                            .flex_none()
                            .child(line)
                    },
                )),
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
