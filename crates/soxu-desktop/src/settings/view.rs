//! 设置中心的交互渲染。分区状态和偏好写入由工作台动作总线处理。

use gpui::{
    App, Entity, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Size, Styled,
    Window, div, prelude::*, px,
};
use soxu_ui::Icon;
use soxu_ui::components::{
    Button, ButtonVariant, Checkbox, Dropdown, IconButton, Segmented, SettingRow, Switch,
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
            (SettingsSection::Shortcuts, "分类快捷键对照表") => {
                row.control(soxu_ui::components::Keycap::new(
                    crate::search::open_chord_label(cfg!(target_os = "macos")),
                ))
            }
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
