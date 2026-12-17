//! 单行输入控件的本地化占位叠加层。
//!
//! `soxu-ui` 的 `TextField` 占位文案在构造时固定；桌面端统一以空占位创建输入实体，
//! 由渲染层在文本为空时叠加当前界面的占位文案。这样语言切换只触发重新渲染，
//! 不重建实体，也不会丢失文本、光标/选区、撤销栈、IME 预编辑与焦点。

use gpui::prelude::*;
use gpui::{
    App, Entity, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, px,
};
use soxu_ui::text_input::{TextField, placeholder_color};

use crate::i18n::LocalizedStr;
use crate::theme::gpui_colors::Palette;
use crate::tokens::typography;

/// 带本地化占位叠加层的单行输入视图。
#[derive(IntoElement)]
pub(crate) struct PlaceholderInput {
    field: Entity<TextField>,
    placeholder: LocalizedStr,
    palette: Palette,
}

impl PlaceholderInput {
    /// 包装一个桌面端单行输入实体；`placeholder` 每次渲染按当前界面语言解析。
    pub(crate) fn new(
        field: &Entity<TextField>,
        placeholder: LocalizedStr,
        palette: &Palette,
    ) -> Self {
        Self {
            field: field.clone(),
            placeholder,
            palette: *palette,
        }
    }
}

impl RenderOnce for PlaceholderInput {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let empty = self.field.read(cx).is_empty();
        div()
            .relative()
            .w_full()
            .when(empty, |container| {
                container.child(
                    div()
                        .debug_selector(move || {
                            format!("input-placeholder:{}", self.placeholder.key())
                        })
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .right(px(0.0))
                        .h(px(20.0))
                        .font_family(typography::FONT_SANS)
                        .text_size(px(typography::TEXT_BODY_PX))
                        .line_height(px(20.0))
                        .text_color(placeholder_color(&self.palette))
                        .child(SharedString::from(self.placeholder.text().to_owned())),
                )
            })
            .child(self.field)
    }
}
