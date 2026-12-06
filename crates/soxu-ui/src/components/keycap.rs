//! 键帽：纯装饰但具备读屏名称。

use super::common::*;

/// 键帽：纯装饰，但读屏朗读为「按键 X」。
#[derive(gpui::IntoElement)]
pub struct Keycap {
    keys: SharedString,
}

impl Keycap {
    /// 以已格式化的按键文案创建键帽。
    pub fn new(keys: impl Into<SharedString>) -> Self {
        Self { keys: keys.into() }
    }
}

impl RenderOnce for Keycap {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        div()
            .id(SharedString::from(format!("keycap-{}", self.keys)))
            .px(px(6.0))
            .py(px(1.0))
            .rounded(px(tokens::radius::RADIUS_XS_PX))
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.surface_control)
            .text_size(px(tokens::typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .a11y(
                gpui::Role::Label,
                SharedString::from(
                    crate::labels::current(cx)
                        .keycap_label
                        .replace("{}", self.keys.as_ref()),
                ),
            )
            .child(self.keys)
    }
}
