//! Soxu 桌面组件原语。只依赖 GPUI，不持有工作台会话、协议或持久化状态。

pub mod a11y;
pub mod assets;
pub mod components;
pub mod frame_probe;
pub mod keynav;
pub mod measure;
pub mod motion;
pub mod popup;
pub mod press;
#[cfg(test)]
pub mod redraw;
pub mod scrollbar;
pub mod splitter;
pub mod text_editor;
pub mod text_input;
pub mod theme;

pub use assets::{Icon, SoxuAssets};
pub use theme::{Palette, ThemeMode, ThemeState, px, sp};

/// 应用级初始化：注册帧探针；资源源由宿主在构建 `Application` 时挂载。
pub fn init(cx: &mut gpui::App) {
    frame_probe::init();
    if !cx.has_global::<ThemeState>() {
        cx.set_global(ThemeState::with_preference(
            ThemeMode::System,
            cx.window_appearance(),
        ));
    }
}
