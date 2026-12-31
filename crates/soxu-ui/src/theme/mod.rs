//! 令牌、唯一主题状态和两套独立的几何尺度。

pub mod elevation;
pub mod material;
pub mod palette;
pub mod state;
pub mod tokens;
pub mod typography;

pub use gpui::px;
pub use material::{SurfaceMaterial, opaque_over, over_material, window_background_appearance};
pub use palette::Palette;
pub use state::{ThemeMode, ThemeState};
pub use typography::{TypographyConfig, TypographyExt, rhythm};

/// 将界面铬层的设计像素转换为 rem。宿主窗口的 rem 大小应为当前 UI 字号。
///
/// 需要跟随宿主 `TypographyConfig::ui_size_px` 时改用
/// [`TypographyConfig::sp`]；本函数保留旧签名以兼容既有调用。
pub fn sp(design_px: f32) -> gpui::Rems {
    gpui::rems(design_px / tokens::typography::FONT_UI_SIZE_PX)
}
