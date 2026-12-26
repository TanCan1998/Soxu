//! 代码视图：保留语法令牌，交给 GPUI 按真实宽度整形与换行。

use gpui::{
    App, Div, Font, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, TextRun,
    Window, div, font, prelude::FluentBuilder, px,
};

use crate::scrollbar::{ScrollbarState, horizontal};
use crate::theme::typography;
use crate::theme::{Palette, state, tokens};

/// 等宽数字字宽与代码字号的比例（用于行号槽宽度估算）。
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;
/// 行号槽最小位数保底。
const MIN_GUTTER_DIGITS: usize = 3;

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
    static RENDERED_CODE_FEATURES: std::cell::RefCell<Vec<gpui::FontFeatures>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
struct CodeViewStyle {
    size_px: f32,
    line_height_px: f32,
    wrap: bool,
    show_line_numbers: bool,
    tab_width: usize,
    gutter_width_px: f32,
    line_numbers: Vec<String>,
}

#[cfg(test)]
thread_local! {
    static RENDERED_CODE_STYLES: std::cell::RefCell<Vec<CodeViewStyle>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static RENDERED_SCROLL_HANDLES: std::cell::RefCell<Vec<ScrollHandle>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn clear_rendered_code_styles() {
    RENDERED_CODE_STYLES.with_borrow_mut(Vec::clear);
    RENDERED_SCROLL_HANDLES.with_borrow_mut(Vec::clear);
}

#[cfg(test)]
fn rendered_code_styles() -> Vec<CodeViewStyle> {
    RENDERED_CODE_STYLES.with_borrow(Clone::clone)
}

#[cfg(test)]
fn last_rendered_scroll_handle() -> Option<ScrollHandle> {
    RENDERED_SCROLL_HANDLES.with_borrow(|handles| handles.last().cloned())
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

fn styled_line_with_font(
    spans: &[CodeSpan],
    palette: &Palette,
    typeface: &Font,
    tab_width: usize,
) -> (StyledText, SharedString) {
    let (text, runs) = expanded_runs(spans, tab_width);
    let mut styled_runs = Vec::with_capacity(runs.len());
    for (len, role) in runs {
        let run_font = typeface.clone();
        #[cfg(test)]
        {
            RENDERED_CODE_FAMILIES.with_borrow_mut(|(_, rendered)| {
                rendered.push(run_font.family.clone());
            });
            RENDERED_CODE_FEATURES
                .with_borrow_mut(|features| features.push(run_font.features.clone()));
        }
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

#[cfg(test)]
fn styled_line(
    spans: &[CodeSpan],
    palette: &Palette,
    family: &SharedString,
    tab_width: usize,
) -> (StyledText, SharedString) {
    styled_line_with_font(spans, palette, &font(family.clone()), tab_width)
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

/// 行号槽位数：按总行数位数并保留最小保底。
fn gutter_digits(line_count: usize) -> usize {
    line_count.max(1).to_string().len().max(MIN_GUTTER_DIGITS)
}

/// 行号槽宽度：按当前字号、最大位数与左右内边距动态计算。
fn gutter_width(size_px: f32, line_count: usize) -> gpui::Pixels {
    px(
        size_px.max(1.0) * MONO_CHAR_WIDTH_RATIO * gutter_digits(line_count) as f32
            + tokens::spacing::SPACE_2_PX,
    )
}

fn line_number_gutter(
    index: usize,
    label: &str,
    width: gpui::Pixels,
    line_height: gpui::Pixels,
    palette: &Palette,
    fill_column: bool,
) -> Stateful<Div> {
    div()
        .id(("code-view-gutter", index))
        .debug_selector(move || format!("code-view-gutter:{index}"))
        .flex_none()
        .flex()
        .justify_end()
        .items_start()
        .when(fill_column, |gutter| gutter.w_full())
        .when(!fill_column, |gutter| gutter.w(width))
        .h(line_height)
        .line_height(line_height)
        .px(px(tokens::spacing::SPACE_1_PX))
        .overflow_hidden()
        .whitespace_nowrap()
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
        let mut typeface = font(family.clone());
        typeface.features = typography.code_font_features();
        let size_px = typography.code_size_px;
        let line_height = typography.code_line_height();
        let wrap = typography.code_word_wrap;
        let show_numbers = typography.show_line_numbers;
        let tab_width = typography.tab_width();
        let numbers: Vec<String> = (1..=lines.len()).map(|index| index.to_string()).collect();
        let gutter_width = gutter_width(size_px, lines.len());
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
                    gutter_width_px: gutter_width.as_f32(),
                    line_numbers,
                });
            });
        }
        #[cfg(test)]
        RENDERED_CODE_FAMILIES.with_borrow_mut(|(roots, _)| roots.push(family.clone()));
        let root = div()
            .id(id.clone())
            .debug_selector(|| "code-view-root".to_owned())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .font_family(family.clone())
            .font_features(typeface.features.clone())
            .text_size(px(size_px))
            .line_height(line_height)
            .when(wrap, |root| root.whitespace_normal())
            .when(!wrap, |root| root.whitespace_nowrap());
        #[cfg(test)]
        let root = {
            let mut root = root;
            RENDERED_CODE_FEATURES.with_borrow_mut(|features| {
                features.push(root.style().text.font_features.clone().unwrap_or_default());
            });
            root
        };
        if wrap {
            let rows = lines.iter().enumerate().map(|(index, spans)| {
                let (line, text) = styled_line_with_font(spans, &palette, &typeface, tab_width);
                let row = div()
                    .id(("code-logical-line", index))
                    .debug_selector(move || format!("code-view-line:{index}"))
                    .role(Role::Label)
                    .aria_label(text)
                    .flex()
                    .flex_row()
                    .items_start()
                    .w_full()
                    .min_w_0();
                let row = if show_numbers {
                    let label = numbers.get(index).map(String::as_str).unwrap_or_default();
                    row.child(line_number_gutter(
                        index,
                        label,
                        gutter_width,
                        line_height,
                        &palette,
                        false,
                    ))
                } else {
                    row
                };
                row.child(div().flex_1().min_w_0().child(line))
            });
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
            #[cfg(test)]
            RENDERED_SCROLL_HANDLES.with_borrow_mut(|handles| handles.push(handle.clone()));
            let rows = lines.iter().enumerate().map(|(index, spans)| {
                let (line, text) = styled_line_with_font(spans, &palette, &typeface, tab_width);
                div()
                    .id(("code-logical-line", index))
                    .debug_selector(move || format!("code-view-line:{index}"))
                    .role(Role::Label)
                    .aria_label(text)
                    .flex()
                    .flex_row()
                    .items_start()
                    .flex_none()
                    .h(line_height)
                    .line_height(line_height)
                    .min_w_0()
                    .child(div().flex_none().child(line))
            });
            let scroll = div()
                .id(format!("code-view-scroll:{id:?}"))
                .debug_selector(|| "code-view-horizontal-scroll".to_owned())
                .flex()
                .flex_col()
                .items_start()
                .w_full()
                .min_w_0()
                .whitespace_nowrap()
                .overflow_x_scroll()
                .track_scroll(&handle)
                .children(rows);
            let scroller = div()
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(scroll)
                .child(
                    div()
                        .id("code-view-horizontal-bar")
                        .debug_selector(|| "code-view-horizontal-bar".to_owned())
                        .relative()
                        .w_full()
                        .child(horizontal(&handle, &bar_state)),
                );
            let body = div().flex().flex_row().items_start().w_full().min_w_0();
            let body = if show_numbers {
                let gutter = div()
                    .id("code-view-gutter-column")
                    .debug_selector(|| "code-view-gutter-column".to_owned())
                    .flex_none()
                    .flex()
                    .flex_col()
                    .w(gutter_width)
                    .bg(palette.surface_terminal)
                    .overflow_hidden()
                    .children((0..lines.len()).map(|index| {
                        let label = numbers.get(index).map(String::as_str).unwrap_or_default();
                        line_number_gutter(index, label, gutter_width, line_height, &palette, true)
                    }));
                body.child(gutter).child(scroller)
            } else {
                body.child(scroller)
            };
            root.child(body).into_any_element()
        }
    }
}

#[cfg(test)]
#[gpui::test]
fn code_view_applies_ligatures_to_root_and_explicit_runs(cx: &mut gpui::TestAppContext) {
    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            CodeView::new_with_family(
                "ligature-code",
                vec![vec![
                    CodeSpan::new("==", CodeRole::Operator),
                    CodeSpan::new(" =>", CodeRole::Plain),
                ]],
                "Fira Code",
            )
        }
    }
    let (host, visual) = cx.add_window_view(|_, _| Host);
    for wrap in [true, false] {
        for enabled in [true, false] {
            RENDERED_CODE_FEATURES.with_borrow_mut(Vec::clear);
            visual.update(|_, cx| {
                typography::set(
                    typography::TypographyConfig {
                        code_ligatures: enabled,
                        code_word_wrap: wrap,
                        ..Default::default()
                    },
                    cx,
                );
                host.update(cx, |_, cx| cx.notify());
            });
            visual.run_until_parked();
            let expected = [
                ("calt".to_owned(), u32::from(enabled)),
                ("liga".to_owned(), u32::from(enabled)),
            ];
            RENDERED_CODE_FEATURES.with_borrow(|features| {
                assert!(features.len() >= 3, "根节点与两个文本运行必须实际渲染");
                assert!(
                    features
                        .iter()
                        .all(|feature| feature.tag_value_list() == expected)
                );
            });
        }
    }
}

#[cfg(test)]
#[path = "code_view_tests.rs"]
mod tests;
