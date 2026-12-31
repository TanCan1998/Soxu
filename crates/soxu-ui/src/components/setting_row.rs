//! 设置行：标题 + 说明 + 右侧控件槽；作为设置卡片内部的行原语使用。

use super::common::*;
use crate::theme::{TypographyExt, rhythm};

/// 设置行布局变体。
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingRowLayout {
    /// 默认横向布局：标题说明在左，控件槽靠右。
    Inline,
    /// 纵向堆叠布局：标题说明整行在上，扩展内容（如卡片网格）在下。
    Stacked,
}

/// 设置行：标题 + 说明，右侧控件靠 `label_scope` 获得「行标题, 控件」名称。
///
/// 行本身透明且自带 `16px` 水平 / `20px` 垂直内边距，由外层分组卡片提供
/// `surface_card_muted` 底色、圆角与行间细分隔线。标题与说明始终跟随当前
/// `typography::current(cx)` 缩放；需要整行卡片类内容时用 [`SettingRow::stacked`]。
#[derive(gpui::IntoElement)]
pub struct SettingRow {
    id: ElementId,
    title: SharedString,
    description: Option<SharedString>,
    control: Option<AnyElement>,
    layout: SettingRowLayout,
    content: Option<AnyElement>,
}

impl SettingRow {
    /// 创建带标题和无障碍标签作用域的设置行。
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            control: None,
            layout: SettingRowLayout::Inline,
            content: None,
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

    /// 切换为纵向堆叠变体：标题与说明占满上方整行，扩展内容排在下方。
    pub fn stacked(mut self) -> Self {
        self.layout = SettingRowLayout::Stacked;
        self
    }

    /// 堆叠变体下方的扩展内容（如材质卡片网格）；默认横向布局请使用 [`SettingRow::control`]。
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let typo = crate::theme::typography::current(cx);
        let title = self.title.clone();
        let scope = crate::a11y::described_scope(title.clone(), self.description.clone());
        #[cfg(any(test, feature = "test-support"))]
        let selector = self.id.to_string();
        let label = div()
            .flex()
            .flex_col()
            .min_w_0()
            .overflow_hidden()
            .when(self.layout == SettingRowLayout::Inline, |label| {
                label.flex_1()
            })
            .when(self.layout == SettingRowLayout::Stacked, |label| {
                label.flex_none().w_full()
            })
            .map(|label| {
                #[cfg(any(test, feature = "test-support"))]
                let label = label.debug_selector(|| format!("setting-row-label:{selector}"));
                label
            })
            .gap(px(rhythm::GAP_TIGHT_PX))
            .child(
                div()
                    .map(|title_div| {
                        #[cfg(any(test, feature = "test-support"))]
                        let title_div =
                            title_div.debug_selector(|| format!("setting-row-title:{selector}"));
                        title_div
                    })
                    .text_body_strong(&palette, &typo)
                    .child(title),
            )
            .children(
                self.description
                    .clone()
                    .map(|description| div().text_meta(&palette, &typo).child(description)),
            );
        match self.layout {
            SettingRowLayout::Inline => div()
                .id(self.id)
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .min_h(px(tokens::spacing::SPACE_8_PX))
                .gap(px(rhythm::CARD_PAD_PX))
                .px(px(rhythm::CARD_PAD_PX))
                .py(px(rhythm::GAP_SECTION_PX))
                .child(scope)
                .child(label)
                .children(self.control.map(|control| {
                    let slot = div().flex_none().child(control);
                    #[cfg(any(test, feature = "test-support"))]
                    let slot = slot.debug_selector(|| format!("setting-row-control:{selector}"));
                    slot
                }))
                .child(crate::a11y::end_label_scope()),
            SettingRowLayout::Stacked => div()
                .id(self.id)
                .flex()
                .flex_col()
                .flex_none()
                .min_w_0()
                .w_full()
                .gap(px(rhythm::GAP_CARD_PX))
                .px(px(rhythm::CARD_PAD_PX))
                .py(px(rhythm::GAP_SECTION_PX))
                .child(scope)
                .child(label)
                .children(self.content)
                .child(crate::a11y::end_label_scope()),
        }
    }
}
