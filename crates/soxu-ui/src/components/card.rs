//! 视觉卡片容器。

use super::common::*;

/// 承载一个内容槽位的视觉卡片。
#[derive(gpui::IntoElement)]
pub struct Card {
    id: ElementId,
    body: Option<AnyElement>,
    selected: bool,
}

impl Card {
    /// 创建带稳定 id 的卡片容器。
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            body: None,
            selected: false,
        }
    }

    /// 设置卡片的选中外观。
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 设置卡片主体。
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.body = Some(child.into_any_element());
        self
    }
}

impl RenderOnce for Card {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .p(px(tokens::spacing::SPACE_4_PX))
            .rounded(px(tokens::radius::RADIUS_LG_PX))
            .border_1()
            .border_color(if self.selected {
                palette.border_strong
            } else {
                palette.border_subtle
            })
            .bg(if self.selected {
                palette.surface_raised
            } else {
                palette.surface_card
            })
            .children(self.body)
    }
}
