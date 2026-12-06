//! 空态：居中图标 + 标题 + 说明 + 可选主操作，用于列表 / 面板零状态。

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, px,
};

use crate::assets::Icon;
use crate::theme::{state as theme_state, tokens};

/// 说明文案最大宽度，避免长句撑满整块面板。
const EMPTY_STATE_MAX_WIDTH_PX: f32 = 320.0;

/// 居中空态占位。
#[derive(gpui::IntoElement)]
pub struct EmptyState {
    id: ElementId,
    icon: Icon,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<gpui::AnyElement>,
}

impl EmptyState {
    /// 以稳定 id、图标与标题创建空态。
    pub fn new(id: impl Into<ElementId>, icon: Icon, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            title: title.into(),
            description: None,
            action: None,
        }
    }

    /// 补充一行说明。
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 挂载主操作（如「打开工作区」按钮）。
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let mut column = div()
            .id(self.id)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .size_full()
            .min_h_0()
            .text_center()
            .child(self.icon.render(28.0, palette.text_tertiary))
            .child(
                div()
                    .text_size(px(tokens::typography::TEXT_TITLE_PX))
                    .text_color(palette.text_primary)
                    .child(self.title),
            );
        if let Some(description) = self.description {
            column = column.child(
                div()
                    .max_w(px(EMPTY_STATE_MAX_WIDTH_PX))
                    .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(description),
            );
        }
        if let Some(action) = self.action {
            column = column.child(div().mt(px(4.0)).child(action));
        }
        column
    }
}
