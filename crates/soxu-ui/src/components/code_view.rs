//! 代码视图槽位：14 个 `syntax.*` 令牌角色 + 按行缓存的 `ShapedLine`。
//!
//! 仅整形可见行，文本或色板改变才作废缓存；宽度变化只改变裁切，不强行重整形。

use std::{cell::RefCell, rc::Rc};

use gpui::{
    App, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce, ShapedLine,
    SharedString, Styled, TextAlign, TextRun, Window, canvas, div, font, point, px,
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

struct LineCache {
    revision: u64,
    dark: bool,
    lines: Vec<Vec<CodeSpan>>,
    shaped: Vec<Option<ShapedLine>>,
}

/// 对一行按真实字宽整形；宽度裁切由容器负责，而不是强行改变测量宽度。
fn shape_line(window: &Window, spans: &[CodeSpan], size: Pixels, palette: &Palette) -> ShapedLine {
    let family = tokens::typography::FONT_MONO;
    let mut text = String::new();
    let mut runs = Vec::with_capacity(spans.len());
    for span in spans.iter().filter(|span| !span.text.is_empty()) {
        // GPUI 的单行整形拒绝换行；替换单字节换行，不改变 run 的长度。
        text.extend(span.text.chars().map(|ch| match ch {
            '\r' | '\n' => ' ',
            ch => ch,
        }));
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
    window
        .text_system()
        .shape_line(text.into(), size, &runs, None)
}

/// 只读代码表面：`lines` 的每一行由若干着色片段组成。
#[derive(gpui::IntoElement)]
pub struct CodeView {
    id: gpui::ElementId,
    lines: Vec<Vec<CodeSpan>>,
    revision: u64,
}

impl CodeView {
    pub fn new(id: impl Into<gpui::ElementId>, lines: Vec<Vec<CodeSpan>>) -> Self {
        Self {
            id: id.into(),
            lines,
            revision: 0,
        }
    }

    pub fn revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }
}

impl RenderOnce for CodeView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let cache = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            Rc::new(RefCell::new(LineCache {
                revision: 0,
                dark: palette.is_dark,
                lines: Vec::new(),
                shaped: Vec::new(),
            }))
        });
        let cache = cache.read(cx).clone();
        let lines = self.lines;
        let revision = self.revision;
        let font_size = px(tokens::typography::FONT_CODE_SIZE_PX);
        let row = px(tokens::typography::FONT_CODE_SIZE_PX * 1.55);
        let family = tokens::typography::FONT_MONO;
        let height = row * lines.len() as f32;

        div()
            .id(self.id.clone())
            .w_full()
            .h(height)
            .min_w_0()
            .overflow_hidden()
            .font_family(family)
            .text_size(font_size)
            .child(
                canvas(
                    move |bounds, window, _| {
                        let mut cache = cache.borrow_mut();
                        if cache.revision != revision
                            || cache.dark != palette.is_dark
                            || cache.lines != lines
                        {
                            cache.revision = revision;
                            cache.dark = palette.is_dark;
                            cache.shaped = vec![None; lines.len()];
                            cache.lines = lines;
                        }
                        let mask = window.content_mask().bounds;
                        let top = ((mask.top() - bounds.top()) / row).floor().max(0.0) as usize;
                        let end = (((mask.bottom() - bounds.top()) / row).ceil().max(0.0) as usize)
                            .min(cache.lines.len());
                        let LineCache { lines, shaped, .. } = &mut *cache;
                        (top..end)
                            .filter_map(|index| {
                                let spans = lines.get(index)?;
                                let line = shaped.get_mut(index)?.get_or_insert_with(|| {
                                    shape_line(window, spans, font_size, &palette)
                                });
                                Some((index, line.clone()))
                            })
                            .collect::<Vec<_>>()
                    },
                    move |bounds, lines, window, cx| {
                        for (index, line) in lines {
                            let _ = line.paint(
                                point(bounds.left(), bounds.top() + row * index as f32),
                                row,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                    },
                )
                .size_full(),
            )
    }
}
