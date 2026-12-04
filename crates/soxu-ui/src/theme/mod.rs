//! 令牌、唯一主题状态和两套独立的几何尺度。

pub mod palette;
pub mod state;
pub mod tokens;

pub use gpui::px;
pub use palette::Palette;
pub use state::{ThemeMode, ThemeState};

/// 将界面铬层的设计像素转换为 rem。宿主窗口的 rem 大小应为当前 UI 字号。
pub fn sp(design_px: f32) -> gpui::Rems {
    gpui::rems(design_px / tokens::typography::FONT_UI_SIZE_PX)
}
