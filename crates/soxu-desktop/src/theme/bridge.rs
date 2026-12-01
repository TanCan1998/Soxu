//! 主题桥接：把 Soxu 已解析的明暗模式同步到 gpui-component 皮肤层。
//!
//! 颜色真相源仍是 [`crate::theme::gpui_colors::Palette`]；本模块只搬运「当前是什么
//! 模式」这一事实，不复制任何色值。三个生效点必须共用 [`sync_component_theme`]：
//!
//! 1. 启动路径：`main.rs` 发布全局 [`ThemeState`] 之后；
//! 2. 用户偏好路径：`shell.rs::begin_theme_transition`（CycleTheme / 设置页）；
//! 3. 系统外观路径：`main.rs` 的 `observe_window_appearance` 回调。
//!
//! 漏掉任何一处都会出现「Soxu 自绘骨架已换色、gpui-component 组件仍停在旧模式」。

use gpui::App;

/// 解析后的明暗 → gpui-component 主题模式（唯一映射点，禁止各处重复 if/else）。
pub fn component_mode(dark: bool) -> gpui_component::ThemeMode {
    if dark {
        gpui_component::ThemeMode::Dark
    } else {
        gpui_component::ThemeMode::Light
    }
}

/// 唯一同步入口：把解析模式写入 gpui-component 全局 `Theme`。
///
/// 幂等：已是目标模式时不重复加载主题，避免每次窗口外观回调都触发整窗刷新。
pub fn sync_component_theme(dark: bool, cx: &mut App) {
    let target = component_mode(dark);
    if cx.has_global::<gpui_component::Theme>() && gpui_component::Theme::global(cx).mode == target
    {
        return;
    }
    gpui_component::Theme::change(target, None, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::theme_state::{ThemeMode, ThemeState};
    use gpui::WindowAppearance;

    /// 两条生效路径共用的断言：解析模式与 gpui-component 当前模式必须一致。
    fn assert_synced(state: &ThemeState, cx: &mut gpui::TestAppContext) {
        let dark = state.is_dark();
        cx.update(|cx| sync_component_theme(dark, cx));
        cx.update(|cx| {
            let component = gpui_component::Theme::global(cx);
            assert_eq!(component.mode, component_mode(dark));
            assert_eq!(component.is_dark(), dark);
            assert_eq!(component.is_dark(), state.is_dark());
        });
    }

    /// 测试上下文里的 gpui-component 全局状态初始化（与 `main.rs` 启动顺序一致）。
    fn init_component(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            if !cx.has_global::<gpui_component::Theme>() {
                gpui_component::init(cx);
            }
        });
    }

    #[gpui::test]
    fn preference_change_dark_to_light_keeps_component_in_step(cx: &mut gpui::TestAppContext) {
        init_component(cx);
        let mut state = ThemeState::with_preference(ThemeMode::Dark, WindowAppearance::Dark);
        assert_synced(&state, cx);

        // 用户偏好路径：Dark → Light。
        state = ThemeState::with_preference(ThemeMode::Light, WindowAppearance::Dark);
        assert_synced(&state, cx);

        // 再切回 Dark，验证双向都收敛到目标模式而非残留。
        state = ThemeState::with_preference(ThemeMode::Dark, WindowAppearance::Light);
        assert_synced(&state, cx);
    }

    #[gpui::test]
    fn system_appearance_change_updates_component_mode(cx: &mut gpui::TestAppContext) {
        init_component(cx);
        let mut state = ThemeState::with_preference(ThemeMode::System, WindowAppearance::Dark);
        assert_synced(&state, cx);

        // 系统外观路径：跟随系统时切 Windows 明暗。
        state.set_system_appearance(WindowAppearance::Light);
        assert_synced(&state, cx);

        state.set_system_appearance(WindowAppearance::Dark);
        assert_synced(&state, cx);
    }

    /// 显式偏好不受系统外观影响：Light 偏好下切系统外观仍是 Light。
    #[gpui::test]
    fn explicit_preference_ignores_system_appearance(cx: &mut gpui::TestAppContext) {
        init_component(cx);
        let mut state = ThemeState::with_preference(ThemeMode::Light, WindowAppearance::Dark);
        assert_synced(&state, cx);
        state.set_system_appearance(WindowAppearance::VibrantDark);
        assert_synced(&state, cx);
        cx.update(|cx| assert!(!gpui_component::Theme::global(cx).is_dark()));
    }
}
