//! 分区 2：字体与排版。

use gpui::{ParentElement, Styled, AnyElement, IntoElement, div, px};
use soxu_protocol::{CodeFontPresetId, UiFontPresetId};

use super::super::model::{CODE_FONT_SIZE_RANGE, UI_FONT_SIZE_RANGE};
use super::super::state::SettingsPatch;
use super::{SectionCtx, field_row, patch_handler, segmented_row, switch_row};
use crate::tokens::{spacing, typography};
use crate::ui::state::WorkbenchAction;

const UI_FONT_LABELS: [&str; 5] = [
    "Inter + Noto",
    "IBM Plex + Noto",
    "Jakarta + Noto",
    "霞鹜文楷",
    "系统无衬线",
];
const CODE_FONT_LABELS: [&str; 5] = [
    "JetBrains Mono",
    "Fira Code",
    "Maple Mono",
    "IBM Plex Mono",
    "Cascadia Code",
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
const TAB_LABELS: [&str; 2] = ["2 空格", "4 空格"];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let preferences = ctx.dialog.preferences();
    let shell = ctx.shell.clone();
    let mut rows = Vec::new();

    let selected = UI_FONT_IDS
        .iter()
        .position(|id| *id == preferences.ui_font_preset)
        .unwrap_or_default();
    let shell_ui = shell.clone();
    rows.push(super::dropdown_row(
        "界面字体",
        "界面字体",
        Some("字体族改变会立即刷新全局排版配置"),
        &UI_FONT_LABELS,
        selected,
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
        "UI 字号",
        "UI 字号",
        Some("12~17px，改动同时刷新窗口 rem 基准"),
        &["12", "13", "14", "15", "16", "17"],
        selected,
        44.0,
        move |index, window, cx| {
            if let Some(size) = UI_SIZES.get(index).copied() {
                chrome.send(WorkbenchAction::SetUiFontSize(size), window, cx);
            }
        },
    ));

    let chrome = ctx.chrome.clone();
    rows.push(field_row(
        "代码字体跟随界面字体",
        "代码字体跟随界面字体",
        Some(if preferences.code_follows_ui {
            "已跟随：代码区使用界面字体族"
        } else {
            "独立选择代码字体"
        }),
        soxu_ui::components::Checkbox::new(
            "settings-fonts-code-follows-checkbox",
            "跟随",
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
    let described = format!("当前生效：{}", ctx.dialog.effective_code_family());
    let enabled = ctx.dialog.code_font_picker_enabled();
    let shell_code = shell.clone();
    rows.push(if enabled {
        super::dropdown_row(
            "代码字体",
            "代码字体",
            Some(described.as_str()),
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
            "代码字体",
            "代码字体",
            Some("跟随界面字体时置淡禁用"),
            soxu_ui::components::Button::new(
                "settings-fonts-code-family-locked",
                ctx.dialog.effective_code_family().to_owned(),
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
        "代码字号",
        "代码字号",
        Some("11~17px；超出区间会被钳制而非静默接受"),
        &["11", "12", "13", "14", "15", "16", "17"],
        selected,
        38.0,
        move |index, window, cx| {
            if let Some(size) = CODE_SIZES.get(index).copied() {
                patch_handler(&shell_size, SettingsPatch::CodeFontSize(size))(window, cx);
            }
        },
    ));

    let selected = usize::from(preferences.tab_size != 2);
    let shell_tab = shell.clone();
    rows.push(segmented_row(
        "制表符宽度",
        "制表符宽度",
        None,
        &TAB_LABELS,
        selected,
        80.0,
        move |index, window, cx| {
            let size = if index == 0 { 2 } else { 4 };
            patch_handler(&shell_tab, SettingsPatch::TabSize(size))(window, cx);
        },
    ));

    let shell_line = shell.clone();
    rows.push(switch_row(
        "显示代码行号",
        "显示代码行号",
        "仅影响代码视图，不改变文件内容",
        preferences.show_line_numbers,
        move |_, window, cx| {
            patch_handler(&shell_line, SettingsPatch::ToggleLineNumbers)(window, cx)
        },
    ));

    let shell_wrap = shell.clone();
    rows.push(switch_row(
        "自动换行",
        "自动换行",
        "关闭时出现横向滚动条",
        preferences.code_word_wrap,
        move |_, window, cx| {
            patch_handler(&shell_wrap, SettingsPatch::ToggleWordWrap)(window, cx)
        },
    ));

    let shell_lig = shell.clone();
    rows.push(switch_row(
        "连字",
        "连字",
        "需所选代码字体支持连字特性",
        preferences.code_ligatures,
        move |_, window, cx| {
            patch_handler(&shell_lig, SettingsPatch::ToggleLigatures)(window, cx)
        },
    ));

    rows.push(
        div()
            .flex_none()
            .px(px(spacing::SPACE_2_PX))
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(ctx.palette.text_ghost)
            .child(format!(
                "字号区间：UI {}~{}px · 代码 {}~{}px",
                UI_FONT_SIZE_RANGE.0,
                UI_FONT_SIZE_RANGE.1,
                CODE_FONT_SIZE_RANGE.0,
                CODE_FONT_SIZE_RANGE.1
            ))
            .into_any_element(),
    );
    rows
}
