//! 空态：柔和微光分割线 + 居中图标块 + 标题 + 说明 + 可选快捷操作，用于列表 / 面板零状态。

use gpui::{
    App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, canvas, div, fill, point, px, size,
};

use crate::assets::Icon;
use crate::theme::{TypographyExt, rhythm, state as theme_state, tokens};

/// 说明文案最大宽度，避免长句撑满整块面板。
const EMPTY_STATE_MAX_WIDTH_PX: f32 = 320.0;
/// 微光分割线宽度。
const GLOW_WIDTH_PX: f32 = 192.0;
/// 微光分割线绘制段数（两端渐隐）。
const GLOW_SEGMENTS: usize = 24;

/// 居中空态占位。
#[derive(gpui::IntoElement)]
pub struct EmptyState {
    id: ElementId,
    icon: Icon,
    title: SharedString,
    description: Option<SharedString>,
    actions: Vec<gpui::AnyElement>,
}

impl EmptyState {
    /// 以稳定 id、图标与标题创建空态。
    pub fn new(id: impl Into<ElementId>, icon: Icon, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            title: title.into(),
            description: None,
            actions: Vec::new(),
        }
    }

    /// 补充一行说明。
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 挂载主操作（如「打开工作区」按钮）。
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    /// 追加一组快捷操作（最多 3 个的布局容量，由调用方控制数量）。
    pub fn actions(mut self, actions: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.actions
            .extend(actions.into_iter().map(IntoElement::into_any_element));
        self
    }
}

/// 柔和水平微光分割线：中间最亮、两端透明淡出，不抢主标题层次。
fn glow_divider(palette_color: gpui::Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(GLOW_WIDTH_PX))
        .h(px(1.0))
        .child(canvas(
            |_, _, _| (),
            move |bounds: Bounds<gpui::Pixels>, (), window, _| {
                let width = bounds.size.width.as_f32();
                if width <= 0.0 {
                    return;
                }
                let segment = width / GLOW_SEGMENTS as f32;
                for index in 0..GLOW_SEGMENTS {
                    let distance = (index as f32 + 0.5) / GLOW_SEGMENTS as f32;
                    let edge = 1.0 - ((distance - 0.5).abs() * 2.0);
                    let mut color = palette_color;
                    color.a *= edge.clamp(0.0, 1.0).powf(1.5);
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(
                                bounds.origin.x + px(segment * index as f32),
                                bounds.origin.y,
                            ),
                            size: size(px(segment), bounds.size.height),
                        },
                        color,
                    ));
                }
            },
        ))
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let typo = crate::theme::typography::current(cx);
        let mut text_group = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(tokens::spacing::SPACE_1_5_PX))
            .child(div().text_title(&palette, &typo).child(self.title));
        if let Some(description) = self.description {
            text_group = text_group.child(
                div()
                    .max_w(px(EMPTY_STATE_MAX_WIDTH_PX))
                    .text_meta(&palette, &typo)
                    .child(description),
            );
        }
        let mut column = div()
            .id(self.id)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(rhythm::GAP_CARD_PX))
            .size_full()
            .min_h_0()
            .p(px(rhythm::GAP_GROUP_PX))
            .text_center()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(tokens::spacing::SPACE_12_PX))
                    .rounded(px(tokens::radius::RADIUS_MD_PX))
                    .bg(palette.surface_card_muted)
                    .border_1()
                    .border_color(palette.border_hairline)
                    .child(
                        self.icon
                            .render(tokens::sizing::ICON_LG_PX, palette.text_tertiary),
                    ),
            )
            .child(glow_divider(palette.border_subtle))
            .child(text_group);
        if !self.actions.is_empty() {
            column = column.child(
                div()
                    .mt(px(rhythm::CARD_PAD_PX))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(rhythm::GAP_INNER_PX))
                    .children(self.actions),
            );
        }
        column
    }
}
