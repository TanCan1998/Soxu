//! 行内样式与文本运行摊平：把 `Inline` 序列转换为可绘制的 `TextRun`。

use std::ops::Range;

use gpui::{Hsla, StrikethroughStyle, TextRun, UnderlineStyle, font, px};

use super::parser::Inline;
use crate::theme::Palette;

#[derive(Clone, Copy)]
pub(super) struct RunStyle<'a> {
    pub(super) family: &'a str,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) strike: bool,
    pub(super) underline: bool,
    pub(super) color: Hsla,
    pub(super) background: Option<Hsla>,
}

#[cfg(test)]
impl RunStyle<'static> {
    pub(super) fn body(palette: &Palette) -> Self {
        Self::body_with_family(palette, crate::theme::tokens::typography::FONT_SANS)
    }
}

impl<'a> RunStyle<'a> {
    pub(super) fn body_with_family(palette: &Palette, family: &'a str) -> Self {
        Self {
            family,
            bold: false,
            italic: false,
            strike: false,
            underline: false,
            color: palette.text_primary,
            background: None,
        }
    }
}

pub(super) fn text_run(text: &str, style: RunStyle<'_>) -> TextRun {
    let mut typeface = font(style.family);
    if style.bold {
        typeface = typeface.bold();
    }
    if style.italic {
        typeface = typeface.italic();
    }
    TextRun {
        len: text.len(),
        font: typeface,
        color: style.color,
        background_color: style.background,
        underline: style.underline.then(|| UnderlineStyle {
            thickness: px(1.0),
            color: Some(style.color),
            wavy: false,
        }),
        strikethrough: style.strike.then(|| StrikethroughStyle {
            thickness: px(1.0),
            color: Some(style.color),
        }),
    }
}

/// 把行内序列摊平成「文本 + 文本运行 + 链接区间」。
pub(super) fn flatten(
    inlines: &[Inline],
    palette: &Palette,
    code_family: &str,
    style: RunStyle<'_>,
    text: &mut String,
    runs: &mut Vec<TextRun>,
    links: &mut Vec<(Range<usize>, String)>,
) {
    for inline in inlines {
        match inline {
            Inline::Text(value) => {
                text.push_str(value);
                runs.push(text_run(value, style));
            }
            Inline::Code(value) => {
                text.push_str(value);
                runs.push(text_run(
                    value,
                    RunStyle {
                        family: code_family,
                        background: Some(palette.semantic_code_wash),
                        ..style
                    },
                ));
            }
            Inline::Strong(inner) => flatten(
                inner,
                palette,
                code_family,
                RunStyle {
                    bold: true,
                    ..style
                },
                text,
                runs,
                links,
            ),
            Inline::Emphasis(inner) => flatten(
                inner,
                palette,
                code_family,
                RunStyle {
                    italic: true,
                    ..style
                },
                text,
                runs,
                links,
            ),
            Inline::Strike(inner) => flatten(
                inner,
                palette,
                code_family,
                RunStyle {
                    strike: true,
                    ..style
                },
                text,
                runs,
                links,
            ),
            Inline::Link { label, target } => {
                let start = text.len();
                flatten(
                    label,
                    palette,
                    code_family,
                    RunStyle {
                        color: palette.semantic_accent,
                        underline: true,
                        ..style
                    },
                    text,
                    runs,
                    links,
                );
                links.push((start..text.len(), target.clone()));
            }
            Inline::Break => {
                text.push('\n');
                runs.push(text_run("\n", style));
            }
        }
    }
}
