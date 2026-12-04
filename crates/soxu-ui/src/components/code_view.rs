//! 代码视图：保留语法令牌，交给 GPUI 按真实宽度整形与换行。

use gpui::{
    App, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, StyledText, TextRun, Window, div, font, px,
};

use crate::theme::{Palette, state, tokens};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeRole {
    Plain,
    Keyword,
    Function,
    Type,
    String,
    Number,
    Comment,
    Operator,
    Property,
    Macro,
    DiffAdd,
    DiffAddGutter,
    DiffDelete,
    DiffDeleteGutter,
}

impl CodeRole {
    fn color(self, palette: &Palette) -> Hsla {
        use tokens::color::{dark, light};
        let dark_mode = palette.is_dark;
        let token = match (self, dark_mode) {
            (Self::Plain, true) => dark::SYNTAX_PLAIN,
            (Self::Plain, false) => light::SYNTAX_PLAIN,
            (Self::Keyword, true) => dark::SYNTAX_KEYWORD,
            (Self::Keyword, false) => light::SYNTAX_KEYWORD,
            (Self::Function, true) => dark::SYNTAX_FUNCTION,
            (Self::Function, false) => light::SYNTAX_FUNCTION,
            (Self::Type, true) => dark::SYNTAX_TYPE,
            (Self::Type, false) => light::SYNTAX_TYPE,
            (Self::String, true) => dark::SYNTAX_STRING,
            (Self::String, false) => light::SYNTAX_STRING,
            (Self::Number, true) => dark::SYNTAX_NUMBER,
            (Self::Number, false) => light::SYNTAX_NUMBER,
            (Self::Comment, true) => dark::SYNTAX_COMMENT,
            (Self::Comment, false) => light::SYNTAX_COMMENT,
            (Self::Operator, true) => dark::SYNTAX_OPERATOR,
            (Self::Operator, false) => light::SYNTAX_OPERATOR,
            (Self::Property, true) => dark::SYNTAX_PROPERTY,
            (Self::Property, false) => light::SYNTAX_PROPERTY,
            (Self::Macro, true) => dark::SYNTAX_MACRO,
            (Self::Macro, false) => light::SYNTAX_MACRO,
            (Self::DiffAdd, true) => dark::SYNTAX_DIFF_ADD_BG,
            (Self::DiffAdd, false) => light::SYNTAX_DIFF_ADD_BG,
            (Self::DiffDelete, true) => dark::SYNTAX_DIFF_DEL_BG,
            (Self::DiffDelete, false) => light::SYNTAX_DIFF_DEL_BG,
            (Self::DiffAddGutter, true) => dark::SYNTAX_DIFF_ADD_GUTTER,
            (Self::DiffAddGutter, false) => light::SYNTAX_DIFF_ADD_GUTTER,
            (Self::DiffDeleteGutter, true) => dark::SYNTAX_DIFF_DEL_GUTTER,
            (Self::DiffDeleteGutter, false) => light::SYNTAX_DIFF_DEL_GUTTER,
        };
        if self.is_diff() {
            crate::theme::palette::translucent_hsla(token)
        } else {
            crate::theme::palette::solid_hsla(token)
        }
    }

    fn is_diff(self) -> bool {
        matches!(
            self,
            Self::DiffAdd | Self::DiffAddGutter | Self::DiffDelete | Self::DiffDeleteGutter
        )
    }
}

/// 一行内的着色片段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSpan {
    pub text: SharedString,
    pub role: CodeRole,
}

impl CodeSpan {
    pub fn new(text: impl Into<SharedString>, role: CodeRole) -> Self {
        Self {
            text: text.into(),
            role,
        }
    }
}

fn styled_line(spans: &[CodeSpan], palette: &Palette) -> (StyledText, SharedString) {
    let family = tokens::typography::FONT_MONO;
    let mut text = String::new();
    let mut runs = Vec::with_capacity(spans.len());
    for span in spans.iter().filter(|span| !span.text.is_empty()) {
        text.push_str(&span.text);
        runs.push(TextRun {
            len: span.text.len(),
            font: font(family),
            color: if span.role.is_diff() {
                CodeRole::Plain
            } else {
                span.role
            }
            .color(palette),
            background_color: span.role.is_diff().then(|| span.role.color(palette)),
            underline: None,
            strikethrough: None,
        });
    }
    let text = SharedString::from(text);
    (StyledText::new(text.clone()).with_runs(runs), text)
}

/// 只读代码表面：`lines` 的每一行由若干着色片段组成。
#[derive(gpui::IntoElement)]
pub struct CodeView {
    id: gpui::ElementId,
    lines: Vec<Vec<CodeSpan>>,
}

impl CodeView {
    pub fn new(id: impl Into<gpui::ElementId>, lines: Vec<Vec<CodeSpan>>) -> Self {
        Self {
            id: id.into(),
            lines,
        }
    }
}

impl RenderOnce for CodeView {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        div()
            .id(self.id)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .font_family(tokens::typography::FONT_MONO)
            .text_size(px(tokens::typography::FONT_CODE_SIZE_PX))
            .line_height(px(tokens::typography::FONT_CODE_SIZE_PX * 1.55))
            .whitespace_normal()
            .children(self.lines.iter().enumerate().map(|(index, spans)| {
                let (line, text) = styled_line(spans, &palette);
                div()
                    .id(("code-logical-line", index))
                    .role(Role::Label)
                    .aria_label(text)
                    .w_full()
                    .min_w_0()
                    .child(line)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render};
    use std::{cell::Cell, rc::Rc};

    struct Fixture(Rc<Cell<bool>>);

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let prefix = "中英混排ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".repeat(8);
            let spans = [
                CodeSpan::new(prefix.clone(), CodeRole::Plain),
                CodeSpan::new("可读末尾", CodeRole::Keyword),
            ];
            let (line, _) = styled_line(&spans, &state::current(cx).palette());
            let layout = line.layout().clone();
            let result = self.0.clone();
            div()
                .w(px(140.0))
                .whitespace_normal()
                .text_size(px(13.0))
                .child(line)
                .child(crate::measure::PrepaintMeasure::new(move |_, _, _| {
                    if let (Some(first), Some(tail)) = (
                        layout.position_for_index(0),
                        layout.position_for_index(prefix.len()),
                    ) {
                        let bounds = layout.bounds();
                        result.set(
                            tail.y > first.y && tail.y < bounds.bottom() && tail.x < bounds.right(),
                        );
                    }
                }))
        }
    }

    #[gpui::test]
    fn mixed_code_tail_wraps_inside_the_layout(cx: &mut gpui::TestAppContext) {
        let wrapped = Rc::new(Cell::new(false));
        let (_, window) = cx.add_window_view(|_, _| Fixture(wrapped.clone()));
        window.run_until_parked();
        assert!(wrapped.get());
    }
}
