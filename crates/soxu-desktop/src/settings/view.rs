//! 设置中心的交互渲染。分区状态和偏好写入由工作台动作总线处理。

use gpui::{
    App, Entity, Global, IntoElement, Keystroke, ParentElement, Pixels, RenderOnce, SharedString,
    Size, Styled, Window, div, prelude::*, px,
};
use soxu_ui::Icon;
use soxu_ui::components::{
    Button, ButtonVariant, Checkbox, Dropdown, IconButton, Segmented, SettingRow, ShortcutRecorder,
    Switch,
};

use super::{SettingsDialog, SettingsGeometry, SettingsLayout, SettingsSection};
use crate::shell::chrome::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state::ThemeMode;
use crate::tokens::{sizing, spacing, typography};
use crate::ui::state::{Density, WorkbenchAction, theme_label};
use crate::ui::text_field::TextField;

#[derive(gpui::IntoElement)]
struct LocaleControl {
    selected: usize,
    actions: ChromeActions,
}

impl RenderOnce for LocaleControl {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = window.use_keyed_state("settings-locale-menu", cx, |_, _| false);
        let expanded = *open.read(cx);
        let open = open.downgrade();
        Dropdown::new("settings-locale", "界面语言", super::LOCALE_PRESETS)
            .selected(self.selected)
            .open(expanded)
            .on_toggle(move |expanded, _, cx| {
                let _ = open.update(cx, |open, cx| {
                    if *open != expanded {
                        *open = expanded;
                        cx.notify();
                    }
                });
            })
            .on_select(move |index, window, cx| {
                if let Some(locale) = super::LOCALE_PRESETS.get(index) {
                    self.actions
                        .send(WorkbenchAction::SetLocale((*locale).to_owned()), window, cx);
                }
            })
    }
}

#[derive(Default)]
struct WorkspaceShortcuts(Option<Keystroke>);

impl Global for WorkspaceShortcuts {}

/// 用户录制的附加快捷键保留在本次 App 内，默认键仍然可用。
pub(crate) fn is_recorded_search_chord(key: &Keystroke, cx: &App) -> bool {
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
struct SearchShortcut;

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
                                Button::new("settings-search-shortcut-reset", "恢复默认")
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
                        .child("请选择未占用的主修饰键 + Shift + 字母"),
                )
            })
    }
}

pub(crate) fn render_interactive(
    dialog: &SettingsDialog,
    (theme, locale, density, reduce_motion): (ThemeMode, &str, Density, bool),
    field: &Entity<TextField>,
    palette: &Palette,
    viewport: Size<Pixels>,
    actions: &ChromeActions,
) -> impl IntoElement {
    let geometry = SettingsGeometry::for_window(viewport.width.as_f32());
    let narrow = geometry.layout == SettingsLayout::MobileDrawer;
    let section = dialog.active_section();
    let segment_width = px(if narrow { 180.0 } else { 240.0 });
    let mut nav = div()
        .id("settings-navigation")
        .flex()
        .flex_none()
        .gap(px(spacing::SPACE_1_PX))
        .p(px(spacing::SPACE_2_PX))
        .bg(palette.surface_sidebar)
        .when(narrow, |rail| rail.flex_row().w_full().overflow_x_scroll())
        .when(!narrow, |rail| {
            rail.flex_col()
                .w(px(geometry.nav_width))
                .overflow_y_scroll()
        })
        .children(dialog.filtered_sections().into_iter().map(|item| {
            Button::new(
                SharedString::from(format!("settings-nav:{}", item.ordinal())),
                item.label(),
            )
            .variant(if item == section {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .on_click(actions.control(WorkbenchAction::SelectSettingsSection(item)))
        }));
    if dialog.filtered_sections().is_empty() {
        nav = nav.child("没有匹配的分区");
    }

    let section_padding = px(if narrow {
        spacing::SPACE_2_PX
    } else {
        spacing::SPACE_4_PX
    });
    let mut panel = div()
        .id("settings-section")
        .debug_selector(|| "settings-section".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_y_scroll()
        .p(section_padding)
        .child(
            div()
                .flex_none()
                .text_size(px(typography::TEXT_TITLE_PX))
                .child(section.label()),
        );
    for &field_name in section.fields() {
        let mut row = SettingRow::new(field_name, field_name);
        row = match (section, field_name) {
            (SettingsSection::Appearance, "主题模式") => {
                let selected = ThemeMode::ALL
                    .iter()
                    .position(|mode| *mode == theme)
                    .unwrap_or_default();
                let actions = actions.clone();
                row.control(
                    Segmented::new(
                        "settings-theme",
                        ThemeMode::ALL.map(theme_label),
                        selected,
                        segment_width,
                    )
                    .on_change(move |index, window, cx| {
                        if let Some(mode) = ThemeMode::ALL.get(index).copied() {
                            actions.send(WorkbenchAction::SetTheme(mode), window, cx);
                        }
                    }),
                )
            }
            (SettingsSection::Appearance, "界面语言") => row.control(LocaleControl {
                selected: super::LOCALE_PRESETS
                    .iter()
                    .position(|item| *item == locale)
                    .unwrap_or_default(),
                actions: actions.clone(),
            }),
            (SettingsSection::Appearance, "界面密度") => row.control(
                Button::new("settings-density", density.label())
                    .variant(ButtonVariant::Secondary)
                    .on_click(actions.control(WorkbenchAction::CycleDensity)),
            ),
            (SettingsSection::Appearance, "减弱动效") => {
                let toggle = actions.control(WorkbenchAction::ToggleReduceMotion);
                row.control(
                    Switch::new("settings-motion", "开关", reduce_motion)
                        .on_toggle(move |_, window, cx| toggle(window, cx)),
                )
            }
            (SettingsSection::Appearance, "侧栏宽度重置") => row.control(
                Button::new("settings-sidebar-width", "重置")
                    .variant(ButtonVariant::Secondary)
                    .on_click(actions.control(WorkbenchAction::ResetPanelWidth(
                        crate::ui::state::PanelId::Sidebar,
                    ))),
            ),
            (SettingsSection::Fonts, "代码字体跟随界面字体") => {
                let toggle = actions.control(WorkbenchAction::ToggleCodeFollowsUi);
                row.control(
                    Checkbox::new(
                        "settings-code-follows-ui",
                        "跟随",
                        !dialog.code_font_picker_enabled(),
                    )
                    .on_change(move |_, window, cx| toggle(window, cx)),
                )
            }
            (SettingsSection::Fonts, "代码字体") if !dialog.code_font_picker_enabled() => row
                .control(
                    Button::new(
                        "settings-code-font-inherited",
                        dialog.effective_code_family(),
                    )
                    .variant(ButtonVariant::Secondary)
                    .disabled(true),
                ),
            (SettingsSection::Fonts, "代码字体") => {
                row.description(dialog.effective_code_family())
            }
            (SettingsSection::Shortcuts, "分类快捷键对照表") => row
                .description("全局搜索：默认快捷键始终可用，附加组合仅本次启动有效。")
                .control(SearchShortcut),
            _ => row,
        };
        panel = panel.child(
            div()
                .flex_none()
                .debug_selector(move || format!("settings:{field_name}"))
                .child(row),
        );
    }

    let available_width =
        (viewport.width - px(spacing::SPACE_8_PX + spacing::SPACE_2_PX)).max(px(0.0));
    let available_height =
        (viewport.height - px(spacing::SPACE_8_PX + spacing::SPACE_2_PX)).max(px(0.0));
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .w(px(geometry.width).min(available_width))
        .h(if narrow {
            available_height
        } else {
            px(geometry.height).min(available_height)
        })
        .bg(palette.surface_card)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .h(px(sizing::TITLEBAR_HEIGHT_PX))
                .px(section_padding)
                .border_b_1()
                .border_color(palette.border_hairline)
                .child("设置")
                .child(div().flex_1().min_w_0().child(field.clone()))
                .child(
                    IconButton::new("settings-close", Icon::X, "关闭设置")
                        .on_click(actions.control(WorkbenchAction::CloseSettings)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .when(narrow, |body| body.flex_col())
                .child(nav)
                .child(panel),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            SearchShortcut
        }
    }

    #[gpui::test]
    fn shortcut_recorder_captures_and_restores_in_window(cx: &mut gpui::TestAppContext) {
        cx.set_platform_info(gpui::PlatformInfo {
            os: gpui::OperatingSystem::Windows,
            target: gpui::PlatformTarget::Native,
        });
        let (_, visual) = cx.add_window_view(|_, _| Host);
        visual.run_until_parked();
        let recorder = visual
            .debug_bounds("settings-search-recorder")
            .expect("录制按钮存在");
        visual.simulate_click(recorder.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        visual.simulate_keystrokes("ctrl-shift-p");
        visual.run_until_parked();
        let chord = Keystroke::parse("ctrl-shift-p").expect("合法组合");
        assert!(visual.update(|_, cx| is_recorded_search_chord(&chord, cx)));
        let reset = visual
            .debug_bounds("settings-search-reset")
            .expect("恢复默认按钮存在");
        visual.simulate_click(reset.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        assert!(!visual.update(|_, cx| is_recorded_search_chord(&chord, cx)));

        visual.update(|window, cx| window.focus_next(cx));
        let only = visual
            .update(|window, cx| window.focused(cx))
            .expect("录制控件可聚焦");
        visual.update(|window, cx| window.focus_next(cx));
        assert_eq!(
            visual.update(|window, cx| window.focused(cx)),
            Some(only),
            "无自定义键时跳过已禁用的恢复键"
        );
    }
}
