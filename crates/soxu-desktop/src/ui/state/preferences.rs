//! 主题、语言、字号及其他外观偏好。

use super::*;
use crate::i18n::text::state as copy;

impl WorkbenchState {
    pub(super) fn dispatch_preferences(
        &mut self,
        action: WorkbenchAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        match action {
            WorkbenchAction::CycleTheme => {
                let next = match self.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::System,
                    ThemeMode::System => ThemeMode::Dark,
                };
                self.theme = next;
                self.overlay
                    .settings_mut()
                    .set_theme_mode(theme_mode_to_protocol(next));
                // 必须给出可辨识反馈：同域主题（System→Dark）画面可能几乎不变，
                // 只靠色板无法向用户/验收证明按钮已生效。
                self.toasts.push_ui(
                    ToastLevel::Info,
                    copy::theme_changed_source(theme_label(next)),
                    Some(crate::i18n::LocalizedSource::from_localized(
                        copy::THEME_CHANGED_HINT,
                    )),
                    ctx.now_ms,
                );
                vec![Effect::SyncTheme(next)]
            }
            WorkbenchAction::SetTheme(mode) => {
                self.theme = mode;
                self.overlay
                    .settings_mut()
                    .set_theme_mode(theme_mode_to_protocol(mode));
                vec![Effect::SyncTheme(mode)]
            }
            WorkbenchAction::SetLocale(locale) => {
                self.locale = locale.clone();
                self.overlay.settings_mut().set_locale_preference(&locale);
                vec![Effect::SyncLocale(locale)]
            }
            WorkbenchAction::CycleDensity => {
                self.density = self.density.cycled();
                let density = if self.density == crate::ui::state::Density::Compact {
                    DensityMode::Compact
                } else {
                    DensityMode::Comfortable
                };
                self.overlay.settings_mut().set_density(density);
                vec![Effect::ApplyPreferences]
            }
            WorkbenchAction::ToggleCodeFollowsUi => {
                self.overlay.settings_mut().toggle_code_follows_ui();
                vec![Effect::ApplyPreferences]
            }
            WorkbenchAction::ToggleReduceMotion => {
                self.reduce_motion = !self.reduce_motion;
                self.overlay
                    .settings_mut()
                    .set_reduce_motion(self.reduce_motion);
                vec![Effect::ApplyPreferences]
            }
            WorkbenchAction::SetUiFontSize(size) => {
                let size = self.overlay.settings_mut().set_ui_font_size(size);
                vec![Effect::ApplyPreferencesWithFontSize(size)]
            }
            WorkbenchAction::SetAccentPreset(preset) => {
                self.overlay.settings_mut().set_accent_preset(preset);
                vec![Effect::ApplyPreferences]
            }
            WorkbenchAction::SetSurfaceMaterial(material) => {
                self.overlay
                    .settings_mut()
                    .set_surface_material(crate::preferences::protocol_material(material));
                vec![Effect::ApplyPreferences]
            }
            WorkbenchAction::PersistPreferences => vec![Effect::ApplyPreferences],
            _ => unreachable!("action routed to the wrong domain"),
        }
    }
}
