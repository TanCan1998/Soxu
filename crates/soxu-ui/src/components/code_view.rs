//! 代码视图槽位：14 个 `syntax.*` 令牌角色 + 按行缓存的 `ShapedLine`。
//!
//! 行缓存实体是独立微叶：只有文本或宽度变化时重新整形，其余帧直接复用已整形结果。

use std::collections::HashMap;

use gpui::{
    App, Context, Entity, Hsla, InteractiveElement, IntoElement, ParentElement, Render, RenderOnce,
    SharedString, Styled, TextRun, Window, canvas, div, font, point, px,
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
    width: gpui::Pixels,
    dark: bool,
    shaped: HashMap<u64, gpui::ShapedLine>,
}

impl Render for LineCache {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_0()
    }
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
        let cache: Entity<LineCache> =
            window.use_keyed_state(self.id.clone(), cx, |_, _| LineCache {
                revision: u64::MAX,
                width: px(0.0),
                dark: palette.is_dark,
                shaped: HashMap::new(),
            });
        let lines = self.lines.clone();
        let revision = self.revision;
        let font_size = px(tokens::typography::FONT_CODE_SIZE_PX);
        let row = px(tokens::typography::FONT_CODE_SIZE_PX * 1.55);
        let family = tokens::typography::FONT_MONO;
        let height = row * lines.len() as f32;

        div()
            .id(self.id.clone())
            .w_full()
            .h(height)
            .font_family(family)
            .text_size(font_size)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let entity = cache.clone();
                        let palette = palette;
                        let lines = lines.clone();
                        let need_reshape = entity.read(cx).revision != revision
                            || entity.read(cx).width != bounds.size.width
                            || entity.read(cx).dark != palette.is_dark;
                        if need_reshape {
                            entity.update(cx, |cache, _| {
                                cache.revision = revision;
                                cache.width = bounds.size.width;
                                cache.dark = palette.is_dark;
                                cache.shaped.clear();
                                for (index, spans) in lines.iter().enumerate() {
                                    let mut text = String::new();
                                    let mut runs = Vec::new();
                                    for span in spans {
                                        text.push_str(&span.text);
                                        runs.push(TextRun {
                                            len: span.text.len(),
                                            font: font(family),
                                            color: if span.role.is_diff() {
                                                CodeRole::Plain.color(&palette)
                                            } else {
                                                span.role.color(&palette)
                                            },
                                            background_color: span
                                                .role
                                                .is_diff()
                                                .then(|| span.role.color(&palette)),
                                            underline: None,
                                            strikethrough: None,
                                        });
                                    }
                                    let shaped = window.text_system().shape_line(
                                        SharedString::from(text),
                                        font_size,
                                        &runs,
                                        Some(bounds.size.width),
                                    );
                                    cache.shaped.insert(index as u64, shaped);
                                }
                            });
                        }
                        let origin_y = bounds.origin.y;
                        let lines_at_paint = entity
                            .read(cx)
                            .shaped
                            .iter()
                            .map(|(index, line)| (*index, line.clone()))
                            .collect::<Vec<_>>();
                        for (index, line) in lines_at_paint {
                            let _ = line.paint(
                                point(bounds.origin.x, origin_y + row * index as f32),
                                row,
                                gpui::TextAlign::Left,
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
