//! 设置中心的交互渲染：导航轨 + 分区表单 + 搜索框。

use crate::i18n::wave_e2_text as e2;
use gpui::{
    Entity, IntoElement, ParentElement, Pixels, SharedString, Size, Styled, WeakEntity, div,
    prelude::*, px,
};
use soxu_protocol::{EnvironmentDiagnostics, PairedDeviceSummary};
use soxu_ui::Icon;
use soxu_ui::components::{Button, ButtonVariant, IconButton};
use soxu_ui::text_input::TextField;

use super::model::{SettingsGeometry, SettingsLayout};
use super::sections::{self, SectionCtx};
use super::state::SettingsDialog;
use crate::shell::WorkbenchShell;
use crate::shell::chrome::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state::ThemeMode;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::{Density, WorkbenchAction};

/// 设置面板的渲染钩子：既有动作通道 + 壳层 RPC 通道 + 只读快照。
pub(crate) struct SettingsHooks<'a> {
    /// 既有工作台动作。
    pub(crate) chrome: ChromeActions,
    /// 壳层通道（偏好下发与引导重开）。
    pub(crate) shell: WeakEntity<WorkbenchShell>,
    /// 最近一次环境诊断（未就绪为 `None`）。
    pub(crate) diagnostics: Option<&'a EnvironmentDiagnostics>,
    /// 已配对设备快照。
    pub(crate) devices: &'a [PairedDeviceSummary],
}

pub(crate) fn render_interactive(
    dialog: &SettingsDialog,
    (theme, locale, density, reduce_motion): (ThemeMode, &str, Density, bool),
    field: &Entity<TextField>,
    palette: &Palette,
    viewport: Size<Pixels>,
    hooks: &SettingsHooks<'_>,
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
                .rounded_bl(px(radius::RADIUS_LG_PX))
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
            .on_click(
                hooks
                    .chrome
                    .control(WorkbenchAction::SelectSettingsSection(item)),
            )
        }));
    if dialog.filtered_sections().is_empty() {
        nav = nav.child(e2::SETTINGS_NO_MATCH);
    }

    let section_padding = px(if narrow {
        spacing::SPACE_2_PX
    } else {
        spacing::SPACE_4_PX
    });
    let ctx = SectionCtx {
        dialog,
        theme,
        locale,
        density,
        reduce_motion,
        chrome: &hooks.chrome,
        shell: &hooks.shell,
        diagnostics: hooks.diagnostics,
        devices: hooks.devices,
        palette,
    };
    let mut panel = div()
        .id("settings-section")
        .debug_selector(|| "settings-section".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .gap(px(spacing::SPACE_1_PX))
        .overflow_y_scroll()
        .p(section_padding)
        .child(
            div()
                .flex_none()
                .text_size(px(typography::TEXT_TITLE_PX))
                .child(section.label()),
        );
    for row in sections::render(section, &ctx) {
        panel = panel.child(row);
    }

    let available_width =
        (viewport.width - px(spacing::SPACE_8_PX + spacing::SPACE_2_PX)).max(px(0.0));
    let available_height =
        (viewport.height - px(spacing::SPACE_8_PX + spacing::SPACE_2_PX)).max(px(0.0));
    let _ = segment_width;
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
        .rounded(px(radius::RADIUS_LG_PX))
        .overflow_hidden()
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
                .child(e2::SETTINGS_TITLE)
                .child(div().flex_1().min_w_0().child(
                    crate::ui::input_refresh::PlaceholderInput::new(
                        field,
                        crate::i18n::text::shell::SETTINGS_SEARCH_PLACEHOLDER,
                        palette,
                    ),
                ))
                .child(
                    IconButton::new("settings-close", Icon::X, e2::SETTINGS_CLOSE)
                        .on_click(hooks.chrome.control(WorkbenchAction::CloseSettings)),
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
    use super::super::is_recorded_search_chord;
    use super::super::sections::shortcuts::SearchShortcut;
    use gpui::{IntoElement, Keystroke, Window};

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
    }
}
