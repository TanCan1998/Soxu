//! 外观摘要与语言下标辅助（从状态机拆出，控制单文件体量）。

use super::*;

impl SettingsDialog {
    /// 外观摘要行（TOKEN 与回归证据共用；标签按当前界面语言渲染）。
    pub fn appearance_summary(&self) -> Vec<(String, String)> {
        let label = |key: &'static str| crate::i18n::LocalizedStr::new(key).to_owned();
        vec![
            (
                label("legacy.e2.setting_theme"),
                theme_mode_label(self.preferences.theme_mode).to_string(),
            ),
            (label("settings.language"), self.preferences.locale.clone()),
            (
                label("appearance.accentHeading"),
                accent_label(self.preferences.accent_preset).to_string(),
            ),
            (
                label("legacy.e2.setting_density"),
                density_label(self.preferences.density).to_string(),
            ),
            (
                label("legacy.e2.setting_line_height"),
                line_height_label(self.preferences.ui_line_height).to_string(),
            ),
            (
                label("legacy.e2.setting_timestamps"),
                timestamp_label(self.preferences.timestamp_format).to_string(),
            ),
            (
                label("legacy.e2.appearance_summary_worktree"),
                worktree_label(self.preferences.worktree_location).to_string(),
            ),
        ]
    }
}

/// 语言预设下标（`GetLocale` 缺失时回落到 0）。
pub fn locale_index(locale: &str) -> usize {
    LOCALE_PRESETS
        .iter()
        .position(|preset| *preset == locale)
        .unwrap_or_default()
}
