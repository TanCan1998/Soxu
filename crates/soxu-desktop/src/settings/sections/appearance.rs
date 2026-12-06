//! 分区 1：外观与主题。

use gpui::{ParentElement, Styled, AnyElement, div, px, IntoElement};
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

const THEME_LABELS: [&str; 3] = ["纯黑深色", "纯净浅色", "跟随系统"];
const LINE_HEIGHT_LABELS: [&str; 3] = ["紧凑", "标准", "宽松"];
const TIMESTAMP_LABELS: [&str; 2] = ["相对时间", "绝对时间"];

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
        "主题模式",
        "主题模式",
        Some("纯黑深色 / 纯净浅色 / 跟随系统"),
        &THEME_LABELS,
        theme_selected,
        120.0,
        move |index, window, cx| {
            if let Some(mode) = crate::theme::theme_state::ThemeMode::ALL.get(index).copied() {
                chrome_theme.send(WorkbenchAction::SetTheme(mode), window, cx);
            }
        },
    ));

    let chrome_locale = chrome.clone();
    let locales = super::super::model::LOCALE_PRESETS;
    let locale_index = super::super::state::locale_index(ctx.locale);
    let next_locale = locales[(locale_index + 1) % locales.len()];
    rows.push(field_row(
        "界面语言",
        "界面语言",
        Some("可扩展语言注册表；点击切换并随偏好持久化"),
        Button::new("settings-appearance-locale-button", ctx.locale.to_owned())
            .variant(ButtonVariant::Secondary)
            .on_click(move |window, cx| {
                chrome_locale.send(WorkbenchAction::SetLocale(next_locale.to_owned()), window, cx)
            }),
    ));

    let accent_labels: Vec<(&'static str, bool)> = ACCENT_ORDER
        .iter()
        .map(|preset| {
            (
                accent_label(*preset),
                preferences.accent_preset == *preset,
            )
        })
        .collect();
    let chrome_accent = chrome.clone();
    rows.push(chips_row(
        "主题强调色",
        "主题强调色",
        Some(if preferences.accent_preset == AccentPresetId::Custom {
            "当前为自定义色值（拾色器在 Wave F 补齐）"
        } else {
            "6 款预设与 Web/移动端同源"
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
        "界面密度",
        "界面密度",
        Some("紧凑适合小屏与长列表"),
        Button::new(
            "settings-appearance-density-button",
            ctx.density.label().to_owned(),
        )
        .variant(ButtonVariant::Secondary)
        .on_click(move |window, cx| {
            chrome_density.send(WorkbenchAction::CycleDensity, window, cx)
        }),
    ));

    let selected = match preferences.ui_line_height {
        LineHeightMode::Compact => 0,
        LineHeightMode::Normal => 1,
        LineHeightMode::Relaxed => 2,
    };
    let shell = ctx.shell.clone();
    rows.push(segmented_row(
        "正文行距",
        "正文行距",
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
        "时间戳显示风格",
        "时间戳显示风格",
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
        "侧栏宽度重置",
        "侧栏宽度重置",
        Some("恢复设计令牌默认宽度"),
        Button::new("settings-appearance-sidebar-width-button", "重置")
            .variant(ButtonVariant::Secondary)
            .on_click(move |window, cx| {
                chrome_width.send(WorkbenchAction::ResetPanelWidth(PanelId::Sidebar), window, cx)
            }),
    ));

    let chrome_motion = chrome.clone();
    rows.push(switch_row(
        "减弱动效",
        "减弱动效",
        "关闭主题过渡与位移动效，仅保留即时状态变化",
        ctx.reduce_motion,
        move |_, window, cx| {
            chrome_motion.send(WorkbenchAction::ToggleReduceMotion, window, cx)
        },
    ));

    rows.push(note(ctx, "预览区仅读取当前令牌，不写入任何新色值"));
    rows
}

fn note(ctx: &SectionCtx<'_>, text: &'static str) -> AnyElement {
    div()
        .flex_none()
        .px(px(spacing::SPACE_2_PX))
        .text_size(px(crate::tokens::typography::TEXT_MICRO_PX))
        .text_color(ctx.palette.text_ghost)
        .child(text)
        .into_any_element()
}
