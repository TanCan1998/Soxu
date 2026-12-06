//! 轻提示：`status` 不打断读屏，`alert` 立即朗读。

use super::common::*;

/// 轻提示：`role=status` 时不打断读屏，`role=alert` 时立即朗读。
#[derive(gpui::IntoElement)]
pub struct Toast {
    message: SharedString,
    alert: bool,
}

impl Toast {
    /// 创建提示消息；警报模式会立即通过读屏播报。
    pub fn new(message: impl Into<SharedString>, alert: bool) -> Self {
        Self {
            message: message.into(),
            alert,
        }
    }
}

impl RenderOnce for Toast {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let role = if self.alert {
            gpui::Role::Alert
        } else {
            gpui::Role::Status
        };
        div()
            .id(SharedString::from(format!("toast-{}", self.message)))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(if self.alert {
                palette.semantic_danger
            } else {
                palette.border_strong
            })
            .bg(palette.surface_floating)
            .text_color(palette.text_primary)
            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
            .a11y_live(role, self.message.clone())
            .child(self.message)
    }
}
