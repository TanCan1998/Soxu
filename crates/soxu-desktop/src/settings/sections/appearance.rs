//! 分区 1：外观与主题。

use crate::i18n::wave_e2_text as e2;
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};
use soxu_protocol::{AccentPresetId, LineHeightMode, TimestampFormatMode};
use soxu_ui::components::{Button, ButtonVariant};

use super::super::model::{accent_label, line_height_label, timestamp_label};
use super::super::state::SettingsPatch;
use super::{SectionCtx, chips_row, field_row, patch_handler, segmented_row, switch_row};
use crate::tokens::spacing;
use crate::ui::state::{PanelId, WorkbenchAction};

/// 强调色预设顺序（含「自定义」占位，`Custom` 需拾色器，本波只保留已有自定义值）。
const ACCENT_ORDER: [AccentPresetId; 6] = [
    AccentPresetId::Emerald,
    AccentPresetId::Ocean,
    AccentPresetId::Violet,
    AccentPresetId::Amber,
    AccentPresetId::Rose,
    AccentPresetId::Cyan,
];

const THEME_LABELS: [&str; 3] = [e2::THEME_DARK, e2::THEME_LIGHT, e2::THEME_SYSTEM];
const LINE_HEIGHT_LABELS: [&str; 3] = [
    e2::DENSITY_COMPACT,
    e2::DENSITY_STANDARD,
    e2::DENSITY_RELAXED,
];
const TIMESTAMP_LABELS: [&str; 2] = [e2::TIME_RELATIVE, e2::TIME_ABSOLUTE];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let preferences = ctx.dialog.preferences();
    let chrome = ctx.chrome;
    let mut rows = Vec::new();

    let theme_selected = crate::theme::theme_state::ThemeMode::ALL
        .iter()
        .position(|mode| *mode == ctx.theme)
        .unwrap_or_default();
    let chrome_theme = chrome.clone();
    rows.push(segmented_row(
        e2::SETTING_THEME,
        e2::SETTING_THEME,
        Some(e2::THEME_MODE_HINT),
        &THEME_LABELS,
        theme_selected,
        120.0,
        move |index, window, cx| {
            if let Some(mode) = crate::theme::theme_state::ThemeMode::ALL
                .get(index)
                .copied()
            {
                chrome_theme.send(WorkbenchAction::SetTheme(mode), window, cx);
            }
        },
    ));

    let chrome_locale = chrome.clone();
    let locales = super::super::model::LOCALE_PRESETS;
    let locale_index = super::super::state::locale_index(ctx.locale);
    let next_locale = locales[(locale_index + 1) % locales.len()];
    rows.push(field_row(
        e2::SETTING_LOCALE,
        e2::SETTING_LOCALE,
        Some(e2::LOCALE_HINT),
        Button::new("settings-appearance-locale-button", ctx.locale.to_owned())
            .variant(ButtonVariant::Secondary)
            .on_click(move |window, cx| {
                chrome_locale.send(
                    WorkbenchAction::SetLocale(next_locale.to_owned()),
                    window,
                    cx,
                )
            }),
    ));

    let accent_labels: Vec<(&'static str, bool)> = ACCENT_ORDER
        .iter()
        .map(|preset| (accent_label(*preset), preferences.accent_preset == *preset))
        .collect();
    let chrome_accent = chrome.clone();
    rows.push(chips_row(
        e2::SETTING_ACCENT,
        e2::SETTING_ACCENT,
        Some(if preferences.accent_preset == AccentPresetId::Custom {
            e2::ACCENT_CUSTOM_HINT
        } else {
            e2::ACCENT_PRESET_HINT
        }),
        &accent_labels,
        move |index, window, cx| {
            if let Some(preset) = ACCENT_ORDER.get(index).copied() {
                chrome_accent.send(WorkbenchAction::SetAccentPreset(preset), window, cx);
            }
        },
    ));

    let chrome_density = chrome.clone();
    rows.push(field_row(
        e2::SETTING_DENSITY,
        e2::SETTING_DENSITY,
        Some(e2::DENSITY_HINT),
        Button::new(
            "settings-appearance-density-button",
            ctx.density.label().to_owned(),
        )
        .variant(ButtonVariant::Secondary)
        .on_click(move |window, cx| chrome_density.send(WorkbenchAction::CycleDensity, window, cx)),
    ));

    let selected = match preferences.ui_line_height {
        LineHeightMode::Compact => 0,
        LineHeightMode::Normal => 1,
        LineHeightMode::Relaxed => 2,
    };
    let shell = ctx.shell.clone();
    rows.push(segmented_row(
        e2::SETTING_LINE_HEIGHT,
        e2::SETTING_LINE_HEIGHT,
        Some(line_height_label(preferences.ui_line_height)),
        &LINE_HEIGHT_LABELS,
        selected,
        88.0,
        move |index, window, cx| {
            let mode = match index {
                0 => LineHeightMode::Compact,
                2 => LineHeightMode::Relaxed,
                _ => LineHeightMode::Normal,
            };
            patch_handler(&shell, SettingsPatch::LineHeight(mode))(window, cx);
        },
    ));

    let selected = match preferences.timestamp_format {
        TimestampFormatMode::Relative => 0,
        TimestampFormatMode::Absolute => 1,
    };
    let shell = ctx.shell.clone();
    rows.push(segmented_row(
        e2::SETTING_TIMESTAMPS,
        e2::SETTING_TIMESTAMPS,
        Some(timestamp_label(preferences.timestamp_format)),
        &TIMESTAMP_LABELS,
        selected,
        104.0,
        move |index, window, cx| {
            let mode = if index == 0 {
                TimestampFormatMode::Relative
            } else {
                TimestampFormatMode::Absolute
            };
            patch_handler(&shell, SettingsPatch::TimestampFormat(mode))(window, cx);
        },
    ));

    let chrome_width = chrome.clone();
    rows.push(field_row(
        e2::SETTING_PANEL_WIDTH,
        e2::SETTING_PANEL_WIDTH,
        Some(e2::PANEL_WIDTH_HINT),
        Button::new("settings-appearance-sidebar-width-button", e2::RESET)
            .variant(ButtonVariant::Secondary)
            .on_click(move |window, cx| {
                chrome_width.send(
                    WorkbenchAction::ResetPanelWidth(PanelId::Sidebar),
                    window,
                    cx,
                )
            }),
    ));

    let chrome_motion = chrome.clone();
    rows.push(switch_row(
        e2::SETTING_REDUCE_MOTION,
        e2::SETTING_REDUCE_MOTION,
        e2::REDUCE_MOTION_HINT,
        ctx.reduce_motion,
        move |_, window, cx| chrome_motion.send(WorkbenchAction::ToggleReduceMotion, window, cx),
    ));

    rows.push(note(ctx, e2::PALETTE_PREVIEW_HINT));
    rows
}

fn note(ctx: &SectionCtx<'_>, text: &'static str) -> AnyElement {
    div()
        .flex_none()
        .px(px(spacing::SPACE_2_PX))
        .text_size(px(crate::tokens::typography::TEXT_MICRO_PX))
        .text_color(ctx.palette.text_tertiary)
        .child(text)
        .into_any_element()
}
