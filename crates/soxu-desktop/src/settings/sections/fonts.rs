//! 分区 2：字体与排版。

use crate::i18n::wave_e2_text as e2;
use crate::i18n::{LocalizedStr, UiTextId};
use gpui::{
    AnyElement, App, Hsla, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px,
};
use soxu_protocol::{CodeFontPresetId, UiFontPresetId};

use super::super::state::{FontPicker, SettingsPatch};
use super::{SectionCtx, field_row, patch_handler, segmented_row, switch_row};
use crate::tokens::{radius, spacing};
use crate::ui::state::WorkbenchAction;

const UI_FONT_LABELS: [LocalizedStr; 5] = [
    LocalizedStr::new("Inter + Noto"),
    LocalizedStr::new("IBM Plex + Noto"),
    LocalizedStr::new("Jakarta + Noto"),
    e2::FONT_LXGW,
    e2::FONT_SYSTEM_SANS,
];
const CODE_FONT_LABELS: [LocalizedStr; 5] = [
    LocalizedStr::new("JetBrains Mono"),
    LocalizedStr::new("Fira Code"),
    LocalizedStr::new("Maple Mono"),
    LocalizedStr::new("IBM Plex Mono"),
    LocalizedStr::new("Cascadia Code"),
];
const UI_FONT_IDS: [UiFontPresetId; 5] = [
    UiFontPresetId::InterNoto,
    UiFontPresetId::IbmPlexNoto,
    UiFontPresetId::JakartaNoto,
    UiFontPresetId::LxgwWenkai,
    UiFontPresetId::SystemSans,
];
const CODE_FONT_IDS: [CodeFontPresetId; 5] = [
    CodeFontPresetId::JetbrainsMono,
    CodeFontPresetId::FiraCode,
    CodeFontPresetId::MapleMono,
    CodeFontPresetId::IbmPlexMono,
    CodeFontPresetId::CascadiaCode,
];
const UI_SIZES: [u8; 6] = [12, 13, 14, 15, 16, 17];
const CODE_SIZES: [u8; 7] = [11, 12, 13, 14, 15, 16, 17];
const TAB_LABELS: [LocalizedStr; 2] = [e2::TAB_TWO_SPACES, e2::TAB_FOUR_SPACES];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let preferences = ctx.dialog.preferences();
    let shell = ctx.shell.clone();
    let mut rows = Vec::new();

    let ui_selected = UI_FONT_IDS
        .iter()
        .position(|id| *id == preferences.ui_font_preset)
        .unwrap_or_default();
    let shell_ui = shell.clone();
    rows.push(super::font_dropdown_row(
        ctx,
        FontPicker::Interface,
        e2::SETTING_UI_FONT,
        Some(e2::UI_FONT_HINT),
        &UI_FONT_LABELS,
        ui_selected,
        move |index, window, cx| {
            let Some(id) = UI_FONT_IDS.get(index).copied() else {
                return;
            };
            patch_handler(&shell_ui, SettingsPatch::UiFontPreset(id))(window, cx);
        },
    ));

    let selected = UI_SIZES
        .iter()
        .position(|size| *size == preferences.ui_font_size)
        .unwrap_or(2);
    let chrome = ctx.chrome.clone();
    rows.push(segmented_row(
        e2::SETTING_UI_FONT_SIZE,
        e2::SETTING_UI_FONT_SIZE,
        Some(e2::UI_FONT_SIZE_HINT),
        &["12", "13", "14", "15", "16", "17"],
        selected,
        34.0,
        move |index, window, cx| {
            if let Some(size) = UI_SIZES.get(index).copied() {
                chrome.send(WorkbenchAction::SetUiFontSize(size), window, cx);
            }
        },
    ));

    let chrome = ctx.chrome.clone();
    rows.push(field_row(
        e2::SETTING_CODE_FOLLOW,
        e2::SETTING_CODE_FOLLOW,
        Some(if preferences.code_follows_ui {
            e2::CODE_FOLLOWS_UI
        } else {
            e2::CODE_INDEPENDENT
        }),
        soxu_ui::components::Checkbox::new(
            "settings-fonts-code-follows-checkbox",
            e2::FOLLOW,
            preferences.code_follows_ui,
        )
        .on_change(move |_, window, cx| {
            chrome.send(WorkbenchAction::ToggleCodeFollowsUi, window, cx)
        }),
    ));

    let selected = CODE_FONT_IDS
        .iter()
        .position(|id| *id == preferences.code_font_preset)
        .unwrap_or_default();
    let enabled = ctx.dialog.code_font_picker_enabled();
    let shell_code = shell.clone();
    rows.push(if enabled {
        super::font_dropdown_row(
            ctx,
            FontPicker::Code,
            e2::SETTING_CODE_FONT,
            None,
            &CODE_FONT_LABELS,
            selected,
            move |index, window, cx| {
                let Some(id) = CODE_FONT_IDS.get(index).copied() else {
                    return;
                };
                patch_handler(&shell_code, SettingsPatch::CodeFontPreset(id))(window, cx);
            },
        )
    } else {
        field_row(
            e2::SETTING_CODE_FONT,
            e2::SETTING_CODE_FONT,
            Some(e2::CODE_FOLLOW_DISABLED_HINT),
            soxu_ui::components::Button::new(
                "settings-fonts-code-family-locked",
                UI_FONT_LABELS[ui_selected],
            )
            .variant(soxu_ui::components::ButtonVariant::Secondary)
            .disabled(true),
        )
    });

    let selected = CODE_SIZES
        .iter()
        .position(|size| *size == preferences.code_font_size)
        .unwrap_or(2);
    let shell_size = shell.clone();
    rows.push(segmented_row(
        e2::SETTING_CODE_FONT_SIZE,
        e2::SETTING_CODE_FONT_SIZE,
        Some(e2::CODE_SIZE_HINT),
        &["11", "12", "13", "14", "15", "16", "17"],
        selected,
        32.0,
        move |index, window, cx| {
            if let Some(size) = CODE_SIZES.get(index).copied() {
                patch_handler(&shell_size, SettingsPatch::CodeFontSize(size))(window, cx);
            }
        },
    ));

    let selected = usize::from(preferences.tab_size != 2);
    let shell_tab = shell.clone();
    rows.push(segmented_row(
        e2::SETTING_TAB_SIZE,
        e2::SETTING_TAB_SIZE,
        Some(e2::TAB_SIZE_HINT),
        &TAB_LABELS,
        selected,
        56.0,
        move |index, window, cx| {
            let size = if index == 0 { 2 } else { 4 };
            patch_handler(&shell_tab, SettingsPatch::TabSize(size))(window, cx);
        },
    ));

    let shell_line = shell.clone();
    rows.push(switch_row(
        e2::SETTING_LINE_NUMBERS,
        e2::SETTING_LINE_NUMBERS,
        e2::LINE_NUMBERS_HINT,
        preferences.show_line_numbers,
        move |_, window, cx| {
            patch_handler(&shell_line, SettingsPatch::ToggleLineNumbers)(window, cx)
        },
    ));

    let shell_wrap = shell.clone();
    rows.push(switch_row(
        e2::SETTING_WRAP,
        e2::SETTING_WRAP,
        e2::WRAP_HINT,
        preferences.code_word_wrap,
        move |_, window, cx| patch_handler(&shell_wrap, SettingsPatch::ToggleWordWrap)(window, cx),
    ));

    let shell_lig = shell.clone();
    rows.push(ligatures_row(
        preferences.code_ligatures,
        move |_, window, cx| patch_handler(&shell_lig, SettingsPatch::ToggleLigatures)(window, cx),
    ));

    rows.push(
        FontPreview(ctx.palette.surface_card_muted, ctx.palette.text_primary).into_any_element(),
    );
    rows
}

pub(in crate::settings) fn ligatures_row(
    enabled: bool,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let title = e2::SETTING_LIGATURES;
    field_row(
        title,
        title,
        None,
        soxu_ui::components::Switch::new(title.ui_id(), title.to_string(), enabled)
            .on_toggle(on_toggle),
    )
}

/// 样张与工作台共用已经解析过的排版配置；不直接把预设名交给平台字体系统。
#[derive(gpui::IntoElement)]
struct FontPreview(Hsla, Hsla);

impl RenderOnce for FontPreview {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let fonts = soxu_ui::theme::typography::current(cx);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            .gap(px(spacing::SPACE_2_PX))
            .p(px(spacing::SPACE_3_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(self.0)
            .text_color(self.1)
            .child(
                div()
                    .font_family(fonts.ui_family.clone())
                    .text_size(px(fonts.ui_size_px))
                    .line_height(fonts.ui_line_height_px())
                    .child(e2::FONT_PREVIEW_UI),
            )
            .child(code_preview(cx))
    }
}

pub(in crate::settings) fn code_preview(cx: &App) -> gpui::Div {
    let fonts = soxu_ui::theme::typography::current(cx);
    div()
        .font_family(fonts.effective_code_family())
        .font_features(fonts.code_font_features())
        .text_size(px(fonts.code_size_px))
        .child(format!("{}\n== != => -> <= >=", e2::FONT_PREVIEW_CODE))
}
