//! 代码视图：保留语法令牌，交给 GPUI 按真实宽度整形与换行。

use gpui::{
    App, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, StyledText, TextRun, Window, div, font,
    prelude::FluentBuilder, px,
};

use crate::scrollbar::{ScrollbarState, horizontal};
use crate::theme::typography;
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

#[cfg(test)]
thread_local! {
    /// 测试辅助：记录真实渲染路径里根节点与各 `TextRun` 实际使用的字体族。
    static RENDERED_CODE_FAMILIES: std::cell::RefCell<(Vec<SharedString>, Vec<SharedString>)> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
struct CodeViewStyle {
    size_px: f32,
    line_height_px: f32,
    wrap: bool,
    show_line_numbers: bool,
    tab_width: usize,
    line_numbers: Vec<String>,
}

#[cfg(test)]
thread_local! {
    static RENDERED_CODE_STYLES: std::cell::RefCell<Vec<CodeViewStyle>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn clear_rendered_code_styles() {
    RENDERED_CODE_STYLES.with_borrow_mut(Vec::clear);
}

#[cfg(test)]
fn rendered_code_styles() -> Vec<CodeViewStyle> {
    RENDERED_CODE_STYLES.with_borrow(Clone::clone)
}

#[cfg(test)]
fn clear_rendered_code_families() {
    RENDERED_CODE_FAMILIES.with_borrow_mut(|(roots, runs)| {
        roots.clear();
        runs.clear();
    });
}

#[cfg(test)]
fn rendered_code_families() -> (Vec<String>, Vec<String>) {
    RENDERED_CODE_FAMILIES.with_borrow(|(roots, runs)| {
        (
            roots.iter().map(ToString::to_string).collect(),
            runs.iter().map(ToString::to_string).collect(),
        )
    })
}

/// 按 `tab_width` 把各行内 Tab 展开为空格，同时保留每个输入片段的角色边界。
///
/// 列号跨片段连续累计，换行符重置列号；返回的每个 run 长度为展开后该片段的
/// UTF-8 字节数，拼接后恰好等于 `text` 的完整字节长度。
fn expanded_runs(spans: &[CodeSpan], tab_width: usize) -> (String, Vec<(usize, CodeRole)>) {
    let width = tab_width.max(1);
    let mut column = 0usize;
    let mut text = String::new();
    let mut runs = Vec::new();
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        let mut expanded = String::with_capacity(span.text.len());
        let mut changed = false;
        for ch in span.text.chars() {
            if ch == '\t' {
                changed = true;
                let spaces = width - (column % width);
                for _ in 0..spaces {
                    expanded.push(' ');
                }
                column += spaces;
            } else {
                expanded.push(ch);
                column = if ch == '\n' {
                    0
                } else {
                    column.saturating_add(1)
                };
            }
        }
        let chunk = if changed {
            expanded
        } else {
            span.text.to_string()
        };
        if chunk.is_empty() {
            continue;
        }
        text.push_str(&chunk);
        runs.push((chunk.len(), span.role));
    }
    (text, runs)
}

fn styled_line(
    spans: &[CodeSpan],
    palette: &Palette,
    family: &SharedString,
    tab_width: usize,
) -> (StyledText, SharedString) {
    let (text, runs) = expanded_runs(spans, tab_width);
    let mut styled_runs = Vec::with_capacity(runs.len());
    for (len, role) in runs {
        let run_font = font(family.clone());
        #[cfg(test)]
        RENDERED_CODE_FAMILIES.with_borrow_mut(|(_, rendered)| {
            rendered.push(run_font.family.clone());
        });
        styled_runs.push(TextRun {
            len,
            font: run_font,
            color: if role.is_diff() {
                CodeRole::Plain
            } else {
                role
            }
            .color(palette),
            background_color: role.is_diff().then(|| role.color(palette)),
            underline: None,
            strikethrough: None,
        });
    }
    let text = SharedString::from(text);
    (StyledText::new(text.clone()).with_runs(styled_runs), text)
}

/// 只读代码表面：`lines` 的每一行由若干着色片段组成。
#[derive(gpui::IntoElement)]
pub struct CodeView {
    id: gpui::ElementId,
    lines: Vec<Vec<CodeSpan>>,
    font_family: Option<SharedString>,
}

impl CodeView {
    /// 省略字体族时采用当前全局排版配置的有效代码字体族；未安装全局配置时回落到默认等宽字体。
    pub fn new(id: impl Into<gpui::ElementId>, lines: Vec<Vec<CodeSpan>>) -> Self {
        Self {
            id: id.into(),
            lines,
            font_family: None,
        }
    }

    /// opt-in 显式字体族：同一族同时作用于根节点与每个 `TextRun`。
    pub fn new_with_family(
        id: impl Into<gpui::ElementId>,
        lines: Vec<Vec<CodeSpan>>,
        family: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            lines,
            font_family: Some(family.into()),
        }
    }
}

fn line_number_gutter(
    index: usize,
    label: &str,
    gutter_width: gpui::Pixels,
    palette: &Palette,
) -> impl IntoElement {
    div()
        .id(("code-view-gutter", index))
        .debug_selector(move || format!("code-view-gutter:{index}"))
        .flex_none()
        .flex()
        .justify_end()
        .w(gutter_width)
        .pr(px(tokens::spacing::SPACE_1_PX))
        .text_color(palette.text_tertiary)
        .child(label.to_owned())
}

impl RenderOnce for CodeView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let typography = typography::current(cx);
        let CodeView {
            id,
            lines,
            font_family,
        } = self;
        let family = font_family.unwrap_or_else(|| typography.effective_code_family());
        let size_px = typography.code_size_px;
        let line_height = typography.code_line_height();
        let wrap = typography.code_word_wrap;
        let show_numbers = typography.show_line_numbers;
        let tab_width = typography.tab_width();
        let numbers: Vec<String> = (1..=lines.len()).map(|index| index.to_string()).collect();
        #[cfg(test)]
        {
            let line_numbers = if show_numbers {
                numbers.clone()
            } else {
                Vec::new()
            };
            RENDERED_CODE_STYLES.with_borrow_mut(|styles| {
                styles.push(CodeViewStyle {
                    size_px,
                    line_height_px: line_height.as_f32(),
                    wrap,
                    show_line_numbers: show_numbers,
                    tab_width,
                    line_numbers,
                });
            });
        }
        #[cfg(test)]
        RENDERED_CODE_FAMILIES.with_borrow_mut(|(roots, _)| roots.push(family.clone()));
        let gutter_width = px(size_px * 2.6);
        let rows = lines.iter().enumerate().map(|(index, spans)| {
            let (line, text) = styled_line(spans, &palette, &family, tab_width);
            let row = div()
                .id(("code-logical-line", index))
                .debug_selector(move || format!("code-view-line:{index}"))
                .role(Role::Label)
                .aria_label(text)
                .flex()
                .flex_row()
                .items_start()
                .when(wrap, |row| row.w_full())
                .min_w_0();
            let row = if show_numbers {
                let label = numbers.get(index).map(String::as_str).unwrap_or_default();
                row.child(line_number_gutter(index, label, gutter_width, &palette))
            } else {
                row
            };
            row.child(
                div()
                    .when(wrap, |cell| cell.flex_1().min_w_0())
                    .when(!wrap, |cell| cell.flex_none())
                    .child(line),
            )
        });
        let root = div()
            .id(id.clone())
            .debug_selector(|| "code-view-root".to_owned())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .font_family(family.clone())
            .text_size(px(size_px))
            .line_height(line_height)
            .when(wrap, |root| root.whitespace_normal())
            .when(!wrap, |root| root.whitespace_nowrap());
        if wrap {
            root.child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .children(rows),
            )
            .into_any_element()
        } else {
            let saved = window.use_keyed_state(id.clone(), cx, |_, _| {
                (ScrollHandle::new(), ScrollbarState::new())
            });
            let (handle, bar_state) = saved.read(cx).clone();
            let content = div()
                .id(format!("code-view-scroll:{id:?}"))
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .whitespace_nowrap()
                .overflow_x_scroll()
                .track_scroll(&handle)
                .children(rows);
            root.child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(content)
                    .child(horizontal(&handle, &bar_state)),
            )
            .into_any_element()
        }
    }
}

#[cfg(test)]
#[path = "code_view_tests.rs"]
mod tests;
