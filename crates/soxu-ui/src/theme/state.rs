//! 全局主题状态：明暗模式解析、切换与跟随系统。
//!
//! 颜色本体一律来自 [`super::Palette`]（唯一真相源
//! `design-system/soxu/tokens.json`），本模块只持有「当前处于哪种模式」这一
//! 可变偏好与宿主发布的短暂显示色板，不定义任何额外色值。
//!
//! - [`ThemeMode::Dark`] / [`ThemeMode::Light`]：用户显式选择；
//! - [`ThemeMode::System`]：跟随操作系统外观（由宿主在窗口外观变化时刷新）。

use gpui::{App, BorrowAppContext, Global, Hsla, WindowAppearance};

use super::Palette;
use super::material::SurfaceMaterial;

/// 用户可选择的主题模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    /// 纯黑深色（ChatGPT Pure Black 对标，`tokens.json` defaultMode）。
    Dark,
    /// 纯净浅色。
    Light,
    /// 跟随操作系统外观变化。
    #[default]
    System,
}

impl ThemeMode {
    /// 全部模式，供设置页枚举（顺序即 UI 呈现顺序）。
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::System];

    /// 模式的 i18n key（`i18n` 模块负责翻译）。
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Dark => "settings.theme.dark",
            Self::Light => "settings.theme.light",
            Self::System => "settings.theme.system",
        }
    }

    /// 结合系统外观解析出实际明暗。
    pub fn resolves_to_dark(self, system_appearance: WindowAppearance) -> bool {
        match self {
            Self::Dark => true,
            Self::Light => false,
            Self::System => matches!(
                system_appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        }
    }
}

/// 全局主题状态（gpui `Global`）。
#[derive(Clone, Copy, Debug)]
pub struct ThemeState {
    /// 用户偏好模式（含 System）。
    pub preference: ThemeMode,
    /// 当前窗口表面材质（`Solid` 保持既有纯黑不透明契约）。
    pub material: SurfaceMaterial,
    /// 最近一次已解析的系统外观（System 模式刷新来源）。
    system_appearance: WindowAppearance,
    display_palette: Option<Palette>,
}

impl Global for ThemeState {}

impl ThemeState {
    /// 以解析后的初始模式创建全局状态；偏好默认跟随系统。
    pub fn new(initial_mode: ThemeMode) -> Self {
        let preference = ThemeMode::System;
        let system_appearance = match initial_mode {
            ThemeMode::Dark => WindowAppearance::Dark,
            _ => WindowAppearance::Light,
        };
        Self::with_preference(preference, system_appearance)
    }

    /// 以 Pure Black 深色为默认偏好的全局主题状态。
    ///
    /// 设计系统默认模式为深色（`tokens.json` `defaultMode = dark`），宿主在未读取用户
    /// 持久化偏好时应使用本入口，而不是回到跟随系统的 [`ThemeState::new`]。
    pub fn pure_black() -> Self {
        Self::with_preference(ThemeMode::Dark, WindowAppearance::Dark)
    }

    /// 直接以偏好 + 系统外观创建（测试与入口共用）。
    pub fn with_preference(preference: ThemeMode, system_appearance: WindowAppearance) -> Self {
        Self {
            preference,
            material: SurfaceMaterial::Solid,
            system_appearance,
            display_palette: None,
        }
    }

    /// 设置初始表面材质（宿主在启动时从持久化偏好装配）。
    pub fn with_material(mut self, material: SurfaceMaterial) -> Self {
        self.material = material;
        self
    }

    /// 切换表面材质；调用方随后需通知观察者并刷新窗口背景外观。
    pub fn set_material(&mut self, material: SurfaceMaterial) {
        self.material = material;
    }

    /// 系统外观变化回调（窗口 appearance observer 调用）。
    ///
    /// 跟随系统且已有展示色板（例如自定义强调色或主题过渡目标）时，按新明暗与
    /// 当前材质重建展示色板并保留强调色，避免深浅切换后仍停留在旧明暗色板。
    pub fn set_system_appearance(&mut self, appearance: WindowAppearance) {
        self.system_appearance = appearance;
        if self.preference == ThemeMode::System && self.display_palette.is_some() {
            let accent = retarget_accent(self.palette().semantic_accent, self.is_dark());
            let resolved = self.resolved_palette();
            self.display_palette = Some(if resolved.semantic_accent == accent {
                resolved
            } else {
                resolved.with_accent(accent)
            });
        }
    }

    /// 当前解析出的实际明暗。
    pub fn is_dark(&self) -> bool {
        self.preference.resolves_to_dark(self.system_appearance)
    }

    /// 当帧供全部控件使用的统一色板。
    pub fn palette(&self) -> Palette {
        self.display_palette
            .unwrap_or_else(|| self.resolved_palette())
    }

    /// 设置当帧过渡色板；结束过渡时回到由偏好解析的色板。
    pub fn set_display_palette(&mut self, palette: Option<Palette>) {
        self.display_palette = palette;
    }

    /// 不含过渡的目标色板。
    pub fn resolved_palette(&self) -> Palette {
        let base = if self.is_dark() {
            Palette::dark()
        } else {
            Palette::light()
        };
        base.with_material(self.material)
    }
}

/// 预设强调色随明暗切换到对应的深/浅变体；自定义强调色（不匹配任何预设）原样保留。
///
/// 与宿主 `resolve_accent` 的规则一致：预设强调色按当前模式取对应变体，自定义
/// 十六进制色不随明暗改写。
fn retarget_accent(accent: Hsla, dark: bool) -> Hsla {
    use super::palette::AccentPreset;
    for preset in AccentPreset::ALL {
        if accent == preset.dark() || accent == preset.light() {
            return if dark { preset.dark() } else { preset.light() };
        }
    }
    accent
}

/// 读取当前全局主题状态；未初始化时按纯黑深色兜底（设计默认模式）。
pub fn current(cx: &App) -> ThemeState {
    if cx.has_global::<ThemeState>() {
        *cx.global::<ThemeState>()
    } else {
        ThemeState::with_preference(ThemeMode::Dark, WindowAppearance::Dark)
    }
}

/// 切换用户偏好模式。
pub fn set_preference(preference: ThemeMode, cx: &mut App) {
    cx.update_global::<ThemeState, _>(|state, _| state.preference = preference);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_mode_always_resolves_dark() {
        for appearance in [
            WindowAppearance::Light,
            WindowAppearance::Dark,
            WindowAppearance::VibrantLight,
            WindowAppearance::VibrantDark,
        ] {
            assert!(ThemeMode::Dark.resolves_to_dark(appearance));
        }
    }

    #[test]
    fn light_mode_always_resolves_light() {
        for appearance in [
            WindowAppearance::Light,
            WindowAppearance::Dark,
            WindowAppearance::VibrantLight,
            WindowAppearance::VibrantDark,
        ] {
            assert!(!ThemeMode::Light.resolves_to_dark(appearance));
        }
    }

    #[test]
    fn system_mode_follows_appearance() {
        assert!(ThemeMode::System.resolves_to_dark(WindowAppearance::Dark));
        assert!(ThemeMode::System.resolves_to_dark(WindowAppearance::VibrantDark));
        assert!(!ThemeMode::System.resolves_to_dark(WindowAppearance::Light));
        assert!(!ThemeMode::System.resolves_to_dark(WindowAppearance::VibrantLight));
    }

    #[test]
    fn theme_state_palette_matches_resolution() {
        let dark_state = ThemeState::with_preference(ThemeMode::System, WindowAppearance::Dark);
        assert!(dark_state.is_dark());
        assert_eq!(dark_state.palette(), Palette::dark());

        let light_state = ThemeState::with_preference(ThemeMode::System, WindowAppearance::Light);
        assert!(!light_state.is_dark());
        assert_eq!(light_state.palette(), Palette::light());

        // 系统外观刷新后解析随动。
        let mut state = dark_state;
        state.set_system_appearance(WindowAppearance::Light);
        assert!(!state.is_dark());
    }

    #[test]
    fn default_preference_is_system() {
        let state = ThemeState::new(ThemeMode::Dark);
        assert_eq!(state.preference, ThemeMode::System);
    }

    #[test]
    fn system_appearance_refresh_repaints_display_palette_keeping_accent() {
        use crate::theme::palette::AccentPreset;

        let mut state = ThemeState::with_preference(ThemeMode::System, WindowAppearance::Dark)
            .with_material(SurfaceMaterial::Acrylic);
        state.set_display_palette(Some(
            Palette::dark()
                .with_material(SurfaceMaterial::Acrylic)
                .with_accent(AccentPreset::Ocean.dark()),
        ));
        state.set_system_appearance(WindowAppearance::Light);
        assert!(!state.is_dark());
        let palette = state.palette();
        assert!(!palette.is_dark);
        assert_eq!(palette.material, SurfaceMaterial::Acrylic);
        assert_eq!(palette.semantic_accent, AccentPreset::Ocean.light());
        assert_eq!(
            palette.surface_sidebar.a,
            Palette::light()
                .with_material(SurfaceMaterial::Acrylic)
                .surface_sidebar
                .a
        );

        // 显式偏好深色时，系统深浅变化不得改写展示色板。
        let fixed = Palette::dark().with_material(SurfaceMaterial::Acrylic);
        let mut fixed_state = ThemeState::with_preference(ThemeMode::Dark, WindowAppearance::Dark)
            .with_material(SurfaceMaterial::Acrylic);
        fixed_state.set_display_palette(Some(fixed));
        fixed_state.set_system_appearance(WindowAppearance::Light);
        assert!(fixed_state.is_dark());
        assert_eq!(fixed_state.palette(), fixed);
    }

    #[test]
    fn material_defaults_to_solid_and_resolves_glass_palette() {
        let state = ThemeState::with_preference(ThemeMode::Dark, WindowAppearance::Dark);
        assert_eq!(state.material, SurfaceMaterial::Solid);
        assert_eq!(state.resolved_palette(), Palette::dark());
        assert_eq!(ThemeState::pure_black().material, SurfaceMaterial::Solid);

        let mut glass = state.with_material(SurfaceMaterial::MicaAlt);
        assert_eq!(glass.material, SurfaceMaterial::MicaAlt);
        let resolved = glass.resolved_palette();
        assert_eq!(
            resolved,
            Palette::dark().with_material(SurfaceMaterial::MicaAlt)
        );
        assert!(resolved.surface_sidebar.a < 1.0);
        assert!(resolved.surface_canvas.a < 1.0);

        glass.set_material(SurfaceMaterial::Acrylic);
        assert_eq!(glass.material, SurfaceMaterial::Acrylic);
        assert_eq!(
            glass.resolved_palette(),
            Palette::dark().with_material(SurfaceMaterial::Acrylic)
        );
        glass.set_material(SurfaceMaterial::Solid);
        assert_eq!(glass.resolved_palette(), Palette::dark());
    }
}
