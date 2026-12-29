//! 提示气泡：永不抢焦。

use super::common::*;

/// 提示气泡：内容为纯文本，读屏朗读为 `Role::Tooltip` 节点名称。
#[derive(gpui::IntoElement)]
pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    /// 创建文本提示气泡。
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for Tooltip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        div()
            .id(SharedString::from(format!("tooltip-{}", self.text)))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(tokens::radius::RADIUS_SM_PX))
            .bg(palette.surface_floating)
            .shadow(crate::theme::elevation::tooltip_elevation(&palette))
            .border_1()
            .border_color(palette.border_strong)
            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
            .text_color(palette.text_primary)
            .a11y(gpui::Role::Tooltip, self.text.clone())
            .child(self.text)
    }
}
