//! Soxu 桌面组件原语。只依赖 GPUI，不持有工作台会话、协议或持久化状态。

pub mod a11y;
pub mod assets;
pub mod components;
pub mod frame_probe;
pub mod keynav;
pub mod labels;
pub mod markdown;
pub mod measure;
pub mod motion;
pub mod popup;
pub mod press;
#[cfg(any(test, feature = "test-support"))]
pub mod redraw;
pub mod scrollbar;
pub mod splitter;
pub mod text_editor;
pub mod text_input;
pub mod text_wrap;
pub mod theme;

pub use assets::{BrandIcon, Icon, SoxuAssets};
pub use labels::UiLabels;
pub use theme::{
    Palette, SurfaceMaterial, ThemeMode, ThemeState, TypographyConfig, TypographyExt, px, rhythm,
    sp, window_background_appearance,
};

/// 应用级初始化：注册唯一的主题状态与排版 / 文案默认值，并装载菜单键位。
///
/// 菜单键位在 `text_input` 之后注册（宿主如另行注册输入框键位，应在本函数之前完成），
/// 保证浮层内的输入框优先消费文本编辑按键，且菜单键位不会抢走中文 IME 的组字按键。
pub fn init(cx: &mut gpui::App) {
    if !cx.has_global::<ThemeState>() {
        cx.set_global(ThemeState::with_preference(
            ThemeMode::System,
            cx.window_appearance(),
        ));
    }
    if !cx.has_global::<TypographyConfig>() {
        cx.set_global(TypographyConfig::default());
    }
    if !cx.has_global::<UiLabels>() {
        cx.set_global(UiLabels::zh_cn());
    }
    popup::init(cx);
}
