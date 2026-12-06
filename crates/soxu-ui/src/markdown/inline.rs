//! 行内样式与文本运行摊平：把 `Inline` 序列转换为可绘制的 `TextRun`。

use std::ops::Range;

use gpui::{Hsla, StrikethroughStyle, TextRun, UnderlineStyle, font, px};

use super::parser::Inline;
use crate::theme::{Palette, tokens};

#[derive(Clone, Copy)]
pub(super) struct RunStyle {
    pub(super) family: &'static str,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) strike: bool,
    pub(super) underline: bool,
    pub(super) color: Hsla,
    pub(super) background: Option<Hsla>,
}

impl RunStyle {
    pub(super) fn body(palette: &Palette) -> Self {
        Self {
            family: tokens::typography::FONT_SANS,
            bold: false,
            italic: false,
            strike: false,
            underline: false,
            color: palette.text_primary,
            background: None,
        }
    }
}

pub(super) fn text_run(text: &str, style: RunStyle) -> TextRun {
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
    style: RunStyle,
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
                        family: tokens::typography::FONT_MONO,
                        background: Some(palette.semantic_code_wash),
                        ..style
                    },
                ));
            }
            Inline::Strong(inner) => flatten(
                inner,
                palette,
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
