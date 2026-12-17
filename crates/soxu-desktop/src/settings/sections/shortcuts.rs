//! 分区 7：快捷键与关于（含 7 级色彩令牌自检与恢复默认）。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Global, InteractiveElement, IntoElement, Keystroke, ParentElement, RenderOnce,
    Styled, Window, div, px,
};
use soxu_ui::Icon;
use soxu_ui::components::{Button, ButtonVariant, Keycap, ShortcutRecorder};

use super::super::state::SettingsPatch;
use super::{SectionCtx, field_row, patch_handler, shell_handler};
use crate::shell::WorkbenchShell;
use crate::theme::gpui_colors::{Palette, solid_hsla};
use crate::tokens::{color::dark, radius, sizing, spacing, typography};

/// 用户录制的附加快捷键保留在本次 App 内，默认键仍然可用。
#[derive(Default)]
struct WorkspaceShortcuts(Option<Keystroke>);

impl Global for WorkspaceShortcuts {}

/// 是否与用户录制的附加组合一致。
pub fn is_recorded_search_chord(key: &Keystroke, cx: &App) -> bool {
    cx.try_global::<WorkspaceShortcuts>()
        .and_then(|set| set.0.as_ref())
        .is_some_and(|chord| chord.modifiers == key.modifiers && chord.key == key.key)
}

fn can_record(key: &Keystroke, cx: &App) -> bool {
    key.modifiers.secondary(cx)
        && key.modifiers.shift
        && key.modifiers.number_of_modifiers() == 2
        && key.key.len() == 1
        && key.key.bytes().all(|byte| byte.is_ascii_lowercase())
        && !matches!(key.key.as_str(), "a" | "m" | "n" | "z")
}

#[derive(Default)]
struct RecorderInteraction {
    recording: bool,
    invalid: bool,
}

#[derive(gpui::IntoElement)]
pub(crate) struct SearchShortcut;

impl RenderOnce for SearchShortcut {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let interaction = window.use_keyed_state("settings-search-recorder-state", cx, |_, _| {
            RecorderInteraction::default()
        });
        let recording = interaction.read(cx).recording;
        let invalid = interaction.read(cx).invalid;
        let chord = cx
            .try_global::<WorkspaceShortcuts>()
            .and_then(|set| set.0.as_ref());
        let os = cx.platform_info().os;
        let label = chord.map_or_else(
            || crate::search::open_chord_label(os == gpui::OperatingSystem::Mac).to_owned(),
            |key| key.unparse(os),
        );
        let reset_enabled = chord.is_some();
        let start = interaction.downgrade();
        let finish = interaction.downgrade();
        let reset = interaction.downgrade();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(spacing::SPACE_1_PX))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .child(
                        ShortcutRecorder::new("settings-search-recorder", label)
                            .recording(recording)
                            .on_start(move |_, cx| {
                                let _ = start.update(cx, |state, cx| {
                                    state.recording = true;
                                    state.invalid = false;
                                    cx.notify();
                                });
                            })
                            .on_record(move |key, _, cx| {
                                let invalid = key.as_ref().is_some_and(|key| !can_record(key, cx));
                                if !invalid && let Some(key) = key {
                                    cx.set_global(WorkspaceShortcuts(Some(key)));
                                }
                                let _ = finish.update(cx, |state, cx| {
                                    state.recording = false;
                                    state.invalid = invalid;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        div()
                            .debug_selector(|| "settings-search-reset".into())
                            .child(
                                Button::new("settings-search-shortcut-reset", e2::RESET_DEFAULTS)
                                    .variant(ButtonVariant::Secondary)
                                    .disabled(!reset_enabled)
                                    .on_click(move |_, cx| {
                                        cx.set_global(WorkspaceShortcuts::default());
                                        let _ = reset.update(cx, |state, cx| {
                                            *state = RecorderInteraction::default();
                                            cx.notify();
                                        });
                                    }),
                            ),
                    ),
            )
            .when(invalid, |row| {
                row.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .child(e2::SHORTCUT_RECORD_HINT),
                )
            })
    }
}

const DARK_SURFACES: [(&str, LocalizedStr, u32); 7] = [
    ("surface_inset", e2::SURFACE_INSET, dark::SURFACE_INSET),
    ("surface_canvas", e2::SURFACE_CANVAS, dark::SURFACE_CANVAS),
    (
        "surface_terminal",
        e2::SURFACE_TERMINAL,
        dark::SURFACE_TERMINAL,
    ),
    (
        "surface_sidebar",
        e2::SURFACE_SIDEBAR,
        dark::SURFACE_SIDEBAR,
    ),
    ("surface_card", e2::SURFACE_CARD, dark::SURFACE_CARD),
    ("surface_raised", e2::SURFACE_RAISED, dark::SURFACE_RAISED),
    (
        "surface_floating",
        e2::SURFACE_FLOATING,
        dark::SURFACE_FLOATING,
    ),
];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let mut rows = Vec::new();

    rows.push(field_row(
        e2::SETTING_SHORTCUTS,
        e2::SETTING_SHORTCUTS,
        Some(e2::SHORTCUT_EXTRA_HINT),
        SearchShortcut,
    ));

    rows.push(field_row(
        e2::SETTING_VERSIONS,
        e2::SETTING_VERSIONS,
        Some(e2::VERSIONS_HINT),
        div()
            .flex()
            .flex_col()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(ctx.palette.text_secondary)
            .child(e2::desktop_version(env!("CARGO_PKG_VERSION")))
            .child(e2::protocol_version(soxu_protocol::PROTOCOL_VERSION)),
    ));

    let reopen = shell_handler(ctx.shell, WorkbenchShell::reopen_onboarding);
    rows.push(field_row(
        e2::SETTING_ONBOARDING,
        e2::SETTING_ONBOARDING,
        Some(e2::ONBOARDING_REOPEN_HINT),
        Button::new(
            "settings-shortcuts-onboarding-button",
            e2::ONBOARDING_REOPEN,
        )
        .variant(ButtonVariant::Secondary)
        .on_click(reopen),
    ));

    rows.push(
        div()
            .flex_none()
            .child(PaletteDisclosure(*ctx.palette))
            .into_any_element(),
    );

    let reset = patch_handler(ctx.shell, SettingsPatch::ResetAll);
    rows.push(field_row(
        e2::SETTING_RESET_ALL,
        e2::SETTING_RESET_ALL,
        Some(e2::RESET_ALL_HINT),
        Button::new("settings-shortcuts-reset-button", e2::RESET_DEFAULTS)
            .variant(ButtonVariant::Ghost)
            .on_click(reset),
    ));

    rows.push(
        div()
            .flex_none()
            .child(ShortcutReference(*ctx.palette))
            .into_any_element(),
    );
    rows
}

#[derive(gpui::IntoElement)]
struct PaletteDisclosure(Palette);

impl RenderOnce for PaletteDisclosure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("settings-palette-expanded", cx, |_, _| false);
        let expanded = *state.read(cx);
        let toggle = state.downgrade();
        div()
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_1_PX))
            .child(field_row(
                e2::SETTING_PALETTE,
                e2::SETTING_PALETTE,
                Some(e2::PALETTE_SELF_CHECK_HINT),
                div()
                    .debug_selector(|| "settings-palette-toggle".into())
                    .child(
                        Button::new(
                            "settings-palette-toggle",
                            if expanded {
                                e2::PALETTE_COLLAPSE
                            } else {
                                e2::PALETTE_EXPAND
                            },
                        )
                        .leading(if expanded {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        })
                        .variant(ButtonVariant::Secondary)
                        .on_click(move |_, cx| {
                            let _ = toggle.update(cx, |value, cx| {
                                *value = !*value;
                                cx.notify();
                            });
                        }),
                    ),
            ))
            .when(expanded, |panel| panel.child(render_tokens(&self.0)))
    }
}

fn render_tokens(palette: &Palette) -> impl IntoElement {
    div()
        .debug_selector(|| "settings-dark-surfaces".into())
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .p(px(spacing::SPACE_2_PX))
        .children(DARK_SURFACES.map(|(name, description, rgb)| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .child(
                    div()
                        .size(px(sizing::ICON_SM_PX))
                        .rounded(px(radius::RADIUS_XS_PX))
                        .border_1()
                        .border_color(palette.border_strong)
                        .bg(solid_hsla(rgb)),
                )
                .child(div().text_color(palette.text_primary).child(name))
                .child(
                    div()
                        .text_color(palette.text_secondary)
                        .child(format!("#{rgb:06X}")),
                )
                .child(div().text_color(palette.text_tertiary).child(description))
        }))
}

#[derive(gpui::IntoElement)]
struct ShortcutReference(Palette);

impl RenderOnce for ShortcutReference {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mac = cx.platform_info().os == gpui::OperatingSystem::Mac;
        let primary = if mac { "Cmd" } else { "Ctrl" };
        let key = |suffix| format!("{primary}+{suffix}");
        let categories = [
            (
                e2::SHORTCUT_GROUP_SEARCH,
                vec![
                    (
                        e2::SHORTCUT_SEARCH,
                        crate::search::open_chord_label(mac).to_owned(),
                    ),
                    (e2::SHORTCUT_RESULT_MOVE, "Up / Down".into()),
                    (e2::SHORTCUT_RESULT_GROUP, "Tab / Shift+Tab".into()),
                ],
            ),
            (
                e2::SHORTCUT_GROUP_NAVIGATION,
                vec![
                    (e2::SETTINGS_TITLE, key(",")),
                    (e2::SHORTCUT_TOGGLE_SIDEBAR, key("B")),
                    (e2::SHORTCUT_TOGGLE_INSPECTOR, key("J")),
                    (
                        e2::SHORTCUT_CYCLE_TABS,
                        format!("{} / {}", key("PageUp"), key("PageDown")),
                    ),
                    (e2::SHORTCUT_CLOSE_TAB, key("W")),
                ],
            ),
            (
                e2::SHORTCUT_GROUP_COMPOSER,
                vec![
                    (e2::SHORTCUT_SEND, "Enter".into()),
                    (e2::SHORTCUT_NEWLINE, "Shift+Enter".into()),
                    (e2::SHORTCUT_QUEUE, key("Shift+Enter")),
                    (e2::SHORTCUT_STEER, key("Enter")),
                    (e2::SHORTCUT_INTERRUPT, "Alt+Enter".into()),
                    (e2::SHORTCUT_REVIEW_TAB, "Left / Right".into()),
                    (e2::SHORTCUT_REVIEW_FILTER, "/".into()),
                ],
            ),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_2_PX))
            .p(px(spacing::SPACE_2_PX))
            .children(categories.map(|(title, rows)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(spacing::SPACE_HALF_PX))
                    .child(div().text_color(self.0.text_secondary).child(title))
                    .children(rows.into_iter().map(|(label, shortcut)| {
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(spacing::SPACE_1_PX))
                            .text_color(self.0.text_primary)
                            .child(label)
                            .child(Keycap::new(shortcut))
                    }))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Host;

    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            PaletteDisclosure(Palette::light())
        }
    }

    #[gpui::test]
    fn dark_palette_starts_collapsed_and_toggles(cx: &mut gpui::TestAppContext) {
        let (_, visual) = cx.add_window_view(|_, _| Host);
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-dark-surfaces").is_none());
        let toggle = visual
            .debug_bounds("settings-palette-toggle")
            .expect("色板展开按钮");
        visual.simulate_click(toggle.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-dark-surfaces").is_some());
        assert_eq!(DARK_SURFACES[2].0, "surface_terminal");
        assert_eq!(DARK_SURFACES[2].2, 0x050505);
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-dark-surfaces").is_none());
    }
}
