//! 7 分区独立设置弹窗（`pages/07-settings-fonts-and-motion.md` §二 + §七）。
//!
//! 布局：
//! - `model`：几何常量、7 大分区表与取值文案；
//! - `state`：纯内存状态机、偏好补丁与自检；
//! - `sections`：7 个分区的真实控件（每个控件都绑定补丁或既有动作）；
//! - `view`：对话框外壳（导航轨、搜索、标题栏）；
//! - `onboarding_store`：首启引导完成标记（本机 `onboarding.json`）。

mod keybindings;
mod model;
pub(crate) mod onboarding_store;
mod sections;
mod state;
mod view;

pub use model::{
    BASE_BRANCH_PRESETS, SECTION_COUNT, SettingsGeometry, SettingsLayout, SettingsSection,
    accent_label, density_label, theme_mode_label,
};
pub use onboarding_store::OnboardingStore;
pub use state::{SettingsDialog, SettingsPatch};

#[cfg(test)]
pub(crate) use keybindings::WorkspaceShortcuts;
pub(crate) use keybindings::{
    SEARCH_OPEN_ACTION, ShortcutSink, install as install_keybindings, is_recorded_search_chord,
};
pub(crate) use state::FontPicker;
pub(crate) use view::{SettingsHooks, render_interactive};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod keybindings_tests;

#[cfg(test)]
pub(crate) fn last_accent_field_for_test() -> Option<gpui::Entity<soxu_ui::text_input::TextField>> {
    sections::appearance::last_accent_field_for_test()
}
