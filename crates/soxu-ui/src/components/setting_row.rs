//! 设置行：标题 + 说明 + 右侧控件槽；作为设置卡片内部的行原语使用。

use super::common::*;

/// 设置行：标题 + 说明，右侧控件靠 `label_scope` 获得「行标题, 控件」名称。
///
/// 行本身透明且自带 `12px` 水平 / `8px` 垂直内边距，由外层分组卡片提供
/// `surface_card_muted` 底色、圆角与行间细分隔线。
#[derive(gpui::IntoElement)]
pub struct SettingRow {
    id: ElementId,
    title: SharedString,
    description: Option<SharedString>,
    control: Option<AnyElement>,
}

impl SettingRow {
    /// 创建带标题和无障碍标签作用域的设置行。
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            control: None,
        }
    }

    /// 设置标题下的补充说明。
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 设置右侧控件槽位。
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let title = self.title.clone();
        #[cfg(any(test, feature = "test-support"))]
        let selector = self.id.to_string();
        div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .min_h(px(tokens::spacing::SPACE_8_PX))
            .gap(px(tokens::spacing::SPACE_3_PX))
            .px(px(tokens::spacing::SPACE_3_PX))
            .py(px(tokens::spacing::SPACE_2_PX))
            .child(crate::a11y::described_scope(
                title.clone(),
                self.description.clone(),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .map(|label| {
                        #[cfg(any(test, feature = "test-support"))]
                        let label =
                            label.debug_selector(|| format!("setting-row-label:{selector}"));
                        label
                    })
                    .gap(px(tokens::spacing::SPACE_HALF_PX))
                    .child(
                        div()
                            .text_size(px(tokens::typography::TEXT_BODY_PX))
                            .text_color(palette.text_primary)
                            .child(title),
                    )
                    .children(self.description.map(|description| {
                        div()
                            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                            .text_color(palette.text_secondary)
                            .child(description)
                    })),
            )
            .children(self.control.map(|control| {
                let slot = div().flex_none().child(control);
                #[cfg(any(test, feature = "test-support"))]
                let slot = slot.debug_selector(|| format!("setting-row-control:{selector}"));
                slot
            }))
            .child(crate::a11y::end_label_scope())
    }
}
