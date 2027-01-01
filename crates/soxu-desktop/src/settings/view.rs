//! 设置中心的交互渲染：导航轨 + 分区表单 + 搜索框。

use crate::i18n::wave_e2_text as e2;
use gpui::{
    Entity, IntoElement, ParentElement, Pixels, SharedString, Size, Styled, WeakEntity, div,
    prelude::*, px,
};
use soxu_protocol::{EnvironmentDiagnostics, PairedDeviceSummary};
use soxu_ui::components::{Button, ButtonSize, ButtonVariant, IconButton};
use soxu_ui::text_input::TextField;
use soxu_ui::{Icon, TypographyExt, rhythm};

use super::model::{SettingsGeometry, SettingsLayout, SettingsSection};
use super::sections::{self, SectionCtx};
use super::state::SettingsDialog;
use crate::shell::chrome::ChromeActions;
use crate::shell::{Load, WorkbenchShell};
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state::ThemeMode;
use crate::tokens::{radius, sizing, spacing};
use crate::ui::state::{Density, WorkbenchAction};

/// 设置面板的渲染钩子：既有动作通道 + 壳层 RPC 通道 + 只读快照。
pub(crate) struct SettingsHooks<'a> {
    /// 既有工作台动作。
    pub(crate) chrome: ChromeActions,
    /// 壳层通道（偏好下发与引导重开）。
    pub(crate) shell: WeakEntity<WorkbenchShell>,
    /// 共享环境诊断状态（含失败原因）。
    pub(crate) diagnostics: &'a Load<EnvironmentDiagnostics>,
    /// 守护进程是否在线。
    pub(crate) connected: bool,
    pub(crate) endpoint_loopback: Option<bool>,
    /// 当前连接是否支持诊断。
    pub(crate) diagnostics_supported: bool,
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
    cx: &gpui::App,
) -> impl IntoElement {
    let geometry = SettingsGeometry::for_window(viewport.width.as_f32());
    let narrow = geometry.layout == SettingsLayout::MobileDrawer;
    let section = dialog.active_section();
    let section_padding = px(if narrow {
        spacing::SPACE_2_PX
    } else {
        spacing::SPACE_4_PX
    });
    let nav = render_nav(
        dialog,
        section,
        narrow,
        geometry.nav_width,
        palette,
        &hooks.chrome,
    );
    let ctx = SectionCtx {
        dialog,
        theme,
        locale,
        density,
        reduce_motion,
        chrome: &hooks.chrome,
        shell: &hooks.shell,
        diagnostics: hooks.diagnostics,
        connected: hooks.connected,
        endpoint_loopback: hooks.endpoint_loopback,
        diagnostics_supported: hooks.diagnostics_supported,
        devices: hooks.devices,
        palette,
        viewport_width_px: viewport.width.as_f32(),
    };
    let panel = render_section_panel(section, section_padding, palette, &ctx, cx);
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
        .rounded(px(radius::RADIUS_LG_PX))
        .overflow_hidden()
        .child(render_titlebar(
            field,
            palette,
            section_padding,
            &hooks.chrome,
        ))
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

fn render_nav(
    dialog: &SettingsDialog,
    section: SettingsSection,
    narrow: bool,
    nav_width: f32,
    palette: &Palette,
    chrome: &ChromeActions,
) -> impl IntoElement {
    let mut nav = div()
        .id("settings-navigation")
        .flex()
        .flex_none()
        .gap(px(rhythm::GAP_TIGHT_PX))
        .p(px(rhythm::GAP_INNER_PX))
        .bg(palette.surface_sidebar)
        .when(narrow, |rail| rail.flex_row().w_full().overflow_x_scroll())
        .when(!narrow, |rail| {
            rail.flex_col()
                .w(px(nav_width))
                .rounded_bl(px(radius::RADIUS_LG_PX))
                .overflow_y_scroll()
        })
        .children(dialog.filtered_sections().into_iter().map(|item| {
            let button = Button::new(
                SharedString::from(format!("settings-nav:{}", item.ordinal())),
                item.label(),
            )
            .variant(if item == section {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .size(ButtonSize::Nav)
            .align_left()
            .leading(section_icon(item));
            let button = if narrow { button } else { button.full_width() };
            button.on_click(chrome.control(WorkbenchAction::SelectSettingsSection(item)))
        }));
    if dialog.filtered_sections().is_empty() {
        nav = nav.child(e2::SETTINGS_NO_MATCH);
    }
    nav
}

fn render_section_panel(
    section: SettingsSection,
    section_padding: Pixels,
    palette: &Palette,
    ctx: &SectionCtx<'_>,
    cx: &gpui::App,
) -> impl IntoElement {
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
        .pb(px(rhythm::SCROLL_BOTTOM_PAD_PX))
        .child(
            div()
                .debug_selector(|| "settings-section-title".into())
                .flex_none()
                .mb(px(rhythm::CARD_PAD_PX))
                .text_title_app(palette, cx)
                .child(section.label()),
        );
    let rows = sections::render(section, ctx);
    if !rows.is_empty() {
        let mut card = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .rounded(px(radius::RADIUS_MD_PX))
            .bg(palette.surface_card_muted)
            .border_1()
            .border_color(palette.border_hairline)
            .overflow_hidden();
        for (index, row) in rows.into_iter().enumerate() {
            if index > 0 {
                card = card.child(div().flex_none().h(px(1.0)).bg(palette.border_hairline));
            }
            card = card.child(row);
        }
        panel = panel.child(card);
    }
    panel
}

fn render_titlebar(
    field: &Entity<TextField>,
    palette: &Palette,
    section_padding: Pixels,
    chrome: &ChromeActions,
) -> impl IntoElement {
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
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(crate::ui::input_refresh::PlaceholderInput::new(
                    field,
                    crate::i18n::text::shell::SETTINGS_SEARCH_PLACEHOLDER,
                    palette,
                )),
        )
        .child(
            IconButton::new("settings-close", Icon::X, e2::SETTINGS_CLOSE)
                .on_click(chrome.control(WorkbenchAction::CloseSettings)),
        )
}

/// 设置分区对应的 Lucide 矢量图标（与模型层 kebab-case 名称同源）。
fn section_icon(section: SettingsSection) -> Icon {
    match section.icon() {
        "palette" => Icon::Palette,
        "type" => Icon::Type,
        "cpu" => Icon::Cpu,
        "git-branch" => Icon::GitBranch,
        "shield-alert" => Icon::ShieldAlert,
        "smartphone" => Icon::Smartphone,
        "keyboard" => Icon::Keyboard,
        _ => Icon::Settings,
    }
}

#[cfg(test)]
mod tests {
    use super::super::is_recorded_search_chord;
    use super::super::model::SettingsSection;
    use super::super::sections::shortcuts::SearchShortcut;
    use super::section_icon;
    use gpui::{IntoElement, Keystroke, Window};
    use soxu_ui::Icon;

    #[test]
    fn every_settings_section_has_distinct_lucide_icon() {
        let mut icons: Vec<Icon> = SettingsSection::ALL
            .iter()
            .map(|section| section_icon(*section))
            .collect();
        icons.sort_by_key(|icon| icon.name());
        icons.dedup();
        assert_eq!(icons.len(), SettingsSection::ALL.len());
    }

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
