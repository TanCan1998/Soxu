//! 分区 1：外观与主题。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled,
    Subscription, WeakEntity, Window, div, prelude::*, px,
};
use soxu_protocol::{AccentPresetId, LineHeightMode, TimestampFormatMode};
use soxu_ui::components::{Button, ButtonSize, ButtonVariant};
use soxu_ui::text_input::{TextField, TextInputEvent};
use soxu_ui::{TypographyExt, rhythm};

use super::super::model::{accent_label, validated_accent_hex};
use super::super::state::SettingsPatch;
use super::{SectionCtx, chips_row, field_row, patch_handler, segmented_row, switch_row};
use crate::shell::WorkbenchShell;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing};
use crate::ui::state::{PanelId, WorkbenchAction};

/// 强调色预设顺序，独立于自定义 Hex 输入。
const ACCENT_ORDER: [AccentPresetId; 6] = [
    AccentPresetId::Emerald,
    AccentPresetId::Ocean,
    AccentPresetId::Violet,
    AccentPresetId::Amber,
    AccentPresetId::Rose,
    AccentPresetId::Cyan,
];

const THEME_LABELS: [LocalizedStr; 3] = [e2::THEME_DARK, e2::THEME_LIGHT, e2::THEME_SYSTEM];
const LINE_HEIGHT_LABELS: [LocalizedStr; 3] = [
    e2::DENSITY_COMPACT,
    e2::DENSITY_STANDARD,
    e2::DENSITY_RELAXED,
];
const TIMESTAMP_LABELS: [LocalizedStr; 2] = [e2::TIME_RELATIVE, e2::TIME_ABSOLUTE];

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
        76.0,
        move |index, window, cx| {
            if let Some(mode) = crate::theme::theme_state::ThemeMode::ALL
                .get(index)
                .copied()
            {
                chrome_theme.send(WorkbenchAction::SetTheme(mode), window, cx);
            }
        },
    ));

    rows.push(super::material_cards::row(ctx));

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
            .size(ButtonSize::Pill)
            .pill()
            .on_click(move |window, cx| {
                chrome_locale.send(
                    WorkbenchAction::SetLocale(next_locale.to_owned()),
                    window,
                    cx,
                )
            }),
    ));

    let accent_labels: Vec<(LocalizedStr, bool)> = ACCENT_ORDER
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
        Some(px(spacing::SPACE_8_PX * 9.0)),
        move |index, window, cx| {
            if let Some(preset) = ACCENT_ORDER.get(index).copied() {
                chrome_accent.send(WorkbenchAction::SetAccentPreset(preset), window, cx);
            }
        },
    ));

    rows.push(field_row(
        e2::ACCENT_CUSTOM,
        e2::ACCENT_CUSTOM,
        Some(e2::ACCENT_HEX_HINT),
        CustomAccentField {
            saved: preferences.custom_accent_hex.clone(),
            palette: *ctx.palette,
            shell: ctx.shell.clone(),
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
        Some(e2::LINE_HEIGHT_HINT),
        &LINE_HEIGHT_LABELS,
        selected,
        52.0,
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
        Some(LocalizedStr::new(
            crate::i18n::MsgKey::SettingsTimestampFormatHint.as_str(),
        )),
        &TIMESTAMP_LABELS,
        selected,
        76.0,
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

    rows
}

#[derive(gpui::IntoElement)]
struct CustomAccentField {
    saved: String,
    palette: Palette,
    shell: WeakEntity<WorkbenchShell>,
}

struct AccentInteraction {
    field: Entity<TextField>,
    saved: String,
    _observation: Subscription,
    _events: Subscription,
}

impl RenderOnce for CustomAccentField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shell = self.shell.clone();
        // 键与语言无关：切换语言复用同一输入实体，保留未提交草稿与焦点。
        let field_key = gpui::SharedString::from("settings-accent-field");
        let interaction = window.use_keyed_state(field_key, cx, |window, cx| {
            let field = cx.new(|cx| {
                let mut field = TextField::new("", cx);
                field.set_value(&self.saved, cx);
                field
            });
            let observation = cx.observe(&field, |_, _, cx| cx.notify());
            let events =
                cx.subscribe_in(
                    &field,
                    window,
                    move |_, field, event, window, cx| match event {
                        TextInputEvent::Submitted => apply_accent(&shell, field, window, cx),
                        TextInputEvent::Cancelled => {
                            let _ = shell.update(cx, |shell, cx| {
                                use crate::ui::views::WorkbenchHost;
                                shell.dispatch_workbench(
                                    WorkbenchAction::CloseSettings,
                                    window,
                                    cx,
                                );
                            });
                        }
                        TextInputEvent::Changed => {}
                    },
                );
            AccentInteraction {
                field,
                saved: self.saved.clone(),
                _observation: observation,
                _events: events,
            }
        });
        let state = interaction.read(cx);
        let field = state.field.clone();
        #[cfg(test)]
        LAST_ACCENT_FIELD.with(|slot| {
            *slot.borrow_mut() = Some(field.downgrade());
        });
        if state.saved != self.saved {
            // 同步复位或外部回填，同时保留输入实体及其焦点。
            interaction.update(cx, |state, _| state.saved.clone_from(&self.saved));
            field.update(cx, |field, cx| field.set_value(&self.saved, cx));
        }
        let input = field.read(cx);
        let valid = validated_accent_hex(input.text()).is_some();
        let composing = input.is_composing();
        let weak = field.downgrade();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(spacing::SPACE_1_PX))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .child(
                        div()
                            .debug_selector(|| "settings-accent-hex".into())
                            .w(px(spacing::SPACE_8_PX * 4.0))
                            .h(px(rhythm::INPUT_HEIGHT_PX))
                            .px(px(rhythm::GAP_CARD_PX))
                            .flex()
                            .items_center()
                            .rounded(px(radius::RADIUS_SM_PX))
                            .border_1()
                            .border_color(if !valid && !composing {
                                self.palette.semantic_danger_border
                            } else {
                                self.palette.border_strong
                            })
                            .bg(self.palette.surface_inset)
                            .child(crate::ui::input_refresh::PlaceholderInput::new(
                                &field,
                                e2::ACCENT_HEX_FORMAT,
                                &self.palette,
                            )),
                    )
                    .child(
                        div()
                            .debug_selector(|| "settings-accent-apply".into())
                            .child(
                                Button::new("settings-accent-apply", e2::ACCENT_HEX_APPLY)
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Nav)
                                    .pill()
                                    .disabled(!valid || composing)
                                    .on_click(move |window, cx| {
                                        if let Some(field) = weak.upgrade() {
                                            apply_accent(&self.shell, &field, window, cx);
                                        }
                                    }),
                            ),
                    ),
            )
            .when(!valid && !composing, |column| {
                column.child(
                    div()
                        .debug_selector(|| "settings-accent-error".into())
                        .text_meta_app(&self.palette, cx)
                        .text_color(self.palette.semantic_danger)
                        .child(e2::ACCENT_HEX_INVALID),
                )
            })
    }
}

#[cfg(test)]
thread_local! {
    static LAST_ACCENT_FIELD: std::cell::RefCell<Option<gpui::WeakEntity<TextField>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn last_accent_field_for_test() -> Option<gpui::Entity<TextField>> {
    LAST_ACCENT_FIELD.with(|slot| slot.borrow().as_ref().and_then(gpui::WeakEntity::upgrade))
}

fn apply_accent(
    shell: &WeakEntity<WorkbenchShell>,
    field: &Entity<TextField>,
    window: &mut Window,
    cx: &mut App,
) {
    let input = field.read(cx);
    if !input.is_composing()
        && let Some(hex) = validated_accent_hex(input.text())
    {
        patch_handler(shell, SettingsPatch::CustomAccent(hex.to_owned()))(window, cx);
    }
}
