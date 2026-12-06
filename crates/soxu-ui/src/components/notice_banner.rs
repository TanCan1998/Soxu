//! 提示横幅：信息 / 成功 / 警告 / 危险四档语义色，读屏按 `alert` 或 `status` 播报。

use std::rc::Rc;

use gpui::{
    App, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::common::*;
use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::labels::current as current_labels;
use crate::theme::{Palette, state as theme_state, tokens};

/// 横幅语义档位。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoticeTone {
    /// 中性信息。
    #[default]
    Info,
    /// 成功。
    Success,
    /// 警告。
    Warning,
    /// 危险（读屏立即播报）。
    Danger,
}

impl NoticeTone {
    fn colors(self, palette: &Palette) -> (Hsla, Hsla, Icon) {
        match self {
            Self::Info => (palette.semantic_running, palette.text_secondary, Icon::Info),
            Self::Success => (
                palette.semantic_success,
                palette.text_secondary,
                Icon::CheckCircle2,
            ),
            Self::Warning => (
                palette.semantic_warning,
                palette.text_secondary,
                Icon::AlertTriangle,
            ),
            Self::Danger => (
                palette.semantic_danger,
                palette.text_secondary,
                Icon::OctagonX,
            ),
        }
    }
}

/// 顶部 / 卡片内提示横幅。
#[derive(gpui::IntoElement)]
pub struct NoticeBanner {
    id: ElementId,
    tone: NoticeTone,
    message: SharedString,
    dismiss: Option<ClickHandler>,
}

impl NoticeBanner {
    /// 以稳定 id、档位与正文创建横幅。
    pub fn new(
        id: impl Into<ElementId>,
        tone: NoticeTone,
        message: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            tone,
            message: message.into(),
            dismiss: None,
        }
    }

    /// 提供关闭按钮。
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NoticeBanner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let labels = current_labels(cx);
        let (accent, text, icon) = self.tone.colors(&palette);
        let role = if self.tone == NoticeTone::Danger {
            Role::Alert
        } else {
            Role::Status
        };
        let message = self.message.clone();
        let mut banner = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .min_w_0()
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(accent)
            .bg(palette.surface_card_muted)
            .a11y_live(role, message.clone())
            .child(icon.render(16.0, accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(tokens::typography::TEXT_BODY_PX))
                    .text_color(text)
                    .child(message),
            );
        if let Some(dismiss) = self.dismiss {
            banner = banner.child(
                div()
                    .id(SharedString::from(format!("notice-dismiss-{:?}", self.id)))
                    .size(px(20.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded(px(tokens::radius::RADIUS_XS_PX))
                    .a11y_button(labels.close.clone())
                    .hover(|style| style.bg(palette.interaction_hover))
                    .on_click(move |_, window, cx| dismiss(window, cx))
                    .child(Icon::X.render(14.0, palette.text_tertiary)),
            );
        }
        banner
    }
}
