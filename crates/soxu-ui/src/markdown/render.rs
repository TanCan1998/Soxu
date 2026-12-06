//! Markdown 渲染与可选中文本：零业务依赖、零 I/O，布局按内容与宽度缓存。

use std::{ops::Range, rc::Rc};

use gpui::{
    AnyElement, App, ClipboardItem, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, RenderOnce, SharedString, StrikethroughStyle, Styled, TextRun,
    UnderlineStyle, Window, canvas, div, font, px,
};

use super::parser::{Block, Inline};
use super::selection::{SelectableState, TextLayout};
use crate::components::CodeView;
use crate::theme::{Palette, state as theme_state, tokens};

/// 行内链接点击回调：参数为目标地址（URL 或 `path:line`）。
type LinkHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

#[derive(Clone, Copy)]
struct RunStyle {
    family: &'static str,
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    color: Hsla,
    background: Option<Hsla>,
}

impl RunStyle {
    fn body(palette: &Palette) -> Self {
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

fn text_run(text: &str, style: RunStyle) -> TextRun {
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
fn flatten(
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

/// 一段可选中、可复制的文本；链接以字节区间映射到目标地址。
#[derive(gpui::IntoElement)]
pub struct SelectableText {
    id: ElementId,
    text: SharedString,
    runs: Vec<TextRun>,
    links: Vec<(Range<usize>, String)>,
    font_size: Pixels,
    row: Pixels,
    color: Hsla,
    on_link_click: Option<LinkHandler>,
}

impl SelectableText {
    /// 以稳定 id、文本与文本运行创建可选中文本。
    pub fn new(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        runs: Vec<TextRun>,
        font_size: Pixels,
        row: Pixels,
        color: Hsla,
    ) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            runs,
            links: Vec::new(),
            font_size,
            row,
            color,
            on_link_click: None,
        }
    }

    /// 声明可点击的链接区间。
    pub fn links(mut self, links: Vec<(Range<usize>, String)>) -> Self {
        self.links = links;
        self
    }

    /// 链接点击回调。
    pub fn on_link_click(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_link_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SelectableText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| SelectableState::new(cx));
        let text = self.text;
        let len = text.len();
        let runs = self.runs;
        let font_size = self.font_size;
        let row = self.row;
        let links = self.links;
        let on_link = self.on_link_click;
        let focus = state.read(cx).focus_handle();

        {
            let window_ref: &Window = window;
            let text = text.clone();
            state.update(cx, |state, _| {
                let width = state.width();
                let stale = state
                    .layout_ref()
                    .is_none_or(|layout| !layout.matches(text.as_ref(), width));
                if stale && width > px(0.0) {
                    let layout =
                        TextLayout::new(text.clone(), &runs, font_size, width, row, window_ref);
                    state.set_layout(Rc::new(layout));
                }
            });
        }

        let selection = state.read(cx).selection();
        let layout = state.read(cx).layout_ref();
        let height = layout.as_ref().map_or(row, |layout| layout.height());
        let selection_color = palette.interaction_selection;

        let down = state.downgrade();
        let drag = state.downgrade();
        let up = state.downgrade();
        let paint_state = state.clone();
        let paint = layout.clone();
        let key_state = state.downgrade();
        let key_text = text.clone();
        let _click_state = state.downgrade();
        let click_links = links;

        div()
            .id(self.id)
            .relative()
            .w_full()
            .min_w_0()
            .h(height)
            .cursor_text()
            .text_color(self.color)
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let _ = down.update(cx, |state, cx| {
                    state.focus_handle().focus(window, cx);
                    let index = state.index_at(event.position);
                    state.begin_drag(index, len);
                    cx.notify();
                });
            })
            .on_mouse_move(move |event, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    let _ = drag.update(cx, |state, cx| {
                        let index = state.index_at(event.position);
                        state.drag_to(index, len);
                        cx.notify();
                    });
                }
            })
            .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                let _ = up.update(cx, |state, cx| {
                    state.end_drag();
                    let index = state.index_at(event.position);
                    cx.notify();
                    if state.selection().is_empty()
                        && let Some((_, target)) =
                            click_links.iter().find(|(range, _)| range.contains(&index))
                        && let Some(handler) = on_link.as_ref()
                    {
                        handler(target, window, cx);
                    }
                });
            })
            .on_key_down(move |event, _, cx| {
                let is_copy = event.keystroke.key == "c";
                let secondary =
                    event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                let _ = key_state.update(cx, |state, cx| {
                    if !secondary {
                        return;
                    }
                    if is_copy {
                        let selected = state.selection().text(key_text.as_ref());
                        if !selected.is_empty() {
                            cx.write_to_clipboard(ClipboardItem::new_string(selected));
                        }
                    } else if event.keystroke.key == "a" {
                        let len = key_text.len();
                        state.selection_mut().select_all(len);
                        cx.notify();
                    }
                });
            })
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let width = bounds.size.width;
                        paint_state.update(cx, |state, cx| {
                            state.set_origin(bounds.origin);
                            if state.width() != width {
                                state.set_width(width);
                                cx.notify();
                            }
                        });
                    },
                    move |bounds, _, window, cx| {
                        if let Some(layout) = paint.as_ref() {
                            if !selection.is_empty() {
                                layout.paint_range(
                                    bounds.origin,
                                    selection.range(),
                                    selection_color,
                                    window,
                                );
                            }
                            layout.paint(bounds.origin, window, cx);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

/// Markdown 渲染视图：块级结构 + 行内样式 + 代码高亮。
#[derive(gpui::IntoElement)]
pub struct MarkdownView {
    id: ElementId,
    blocks: Vec<Block>,
    on_link_click: Option<LinkHandler>,
}

impl MarkdownView {
    /// 以已解析的块集合创建视图。
    pub fn new(id: impl Into<ElementId>, blocks: Vec<Block>) -> Self {
        Self {
            id: id.into(),
            blocks,
            on_link_click: None,
        }
    }

    /// 直接从 Markdown 源码渲染。
    pub fn from_markdown(id: impl Into<ElementId>, source: &str) -> Self {
        Self::new(id, super::parser::parse(source))
    }

    /// 链接（URL 或文件行号）点击回调。
    pub fn on_link_click(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_link_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MarkdownView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let ctx = BlockContext {
            palette,
            body: px(tokens::typography::TEXT_BODY_PX),
            row: px(tokens::typography::TEXT_BODY_PX * 1.6),
            on_link: self.on_link_click,
        };
        let base = self.id;
        let mut column = div()
            .id(base.clone())
            .flex()
            .flex_col()
            .gap(px(10.0))
            .min_w_0()
            .w_full()
            .text_size(ctx.body)
            .font_family(tokens::typography::FONT_SANS)
            .text_color(palette.text_primary);
        for (index, block) in self.blocks.into_iter().enumerate() {
            column = column.child(block_element(
                SharedString::from(format!("{base:?}-{index}")),
                block,
                &ctx,
                window,
                cx,
            ));
        }
        column
    }
}

/// 块级渲染的共享上下文（配色、正文尺度与链接回调）。
#[derive(Clone)]
struct BlockContext {
    palette: Palette,
    body: Pixels,
    row: Pixels,
    on_link: Option<LinkHandler>,
}

fn block_element(
    id: SharedString,
    block: Block,
    ctx: &BlockContext,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let palette = &ctx.palette;
    match block {
        Block::Heading { level, content } => {
            let size = match level {
                1 => 24.0_f32,
                2 => 20.0,
                3 => 18.0,
                4 => 16.0,
                5 => 15.0,
                _ => 14.0,
            };
            let style = RunStyle {
                bold: true,
                ..RunStyle::body(palette)
            };
            div()
                .id(id.clone())
                .pt(px(6.0))
                .min_w_0()
                .child(inline_element(
                    id,
                    &content,
                    ctx,
                    style,
                    px(size),
                    px(size * 1.6),
                ))
                .into_any_element()
        }
        Block::Paragraph(content) => inline_element(
            id,
            &content,
            ctx,
            RunStyle::body(palette),
            ctx.body,
            ctx.row,
        ),
        Block::List {
            ordered,
            start,
            items,
        } => {
            let mut list = div()
                .id(id.clone())
                .flex()
                .flex_col()
                .gap(px(4.0))
                .min_w_0();
            for (index, item) in items.into_iter().enumerate() {
                let marker = if ordered {
                    format!("{}.", start.saturating_add(index as u64))
                } else {
                    "•".to_string()
                };
                let item_id = SharedString::from(format!("{id:?}-i{index}"));
                let mut column = div().flex().flex_col().gap(px(4.0)).min_w_0();
                for (block_index, inner) in item.into_iter().enumerate() {
                    column = column.child(block_element(
                        SharedString::from(format!("{item_id:?}-{block_index}")),
                        inner,
                        ctx,
                        _window,
                        _cx,
                    ));
                }
                list = list.child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            div()
                                .w(px(20.0))
                                .flex_shrink_0()
                                .text_color(palette.text_tertiary)
                                .child(marker),
                        )
                        .child(div().flex_1().min_w_0().child(column)),
                );
            }
            list.into_any_element()
        }
        Block::Quote(blocks) => {
            let mut inner = div().flex().flex_col().gap(px(8.0)).min_w_0();
            for (index, block) in blocks.into_iter().enumerate() {
                inner = inner.child(block_element(
                    SharedString::from(format!("{id:?}-q{index}")),
                    block,
                    ctx,
                    _window,
                    _cx,
                ));
            }
            div()
                .id(id)
                .flex()
                .min_w_0()
                .pl(px(12.0))
                .border_l_2()
                .border_color(palette.border_strong)
                .child(inner)
                .into_any_element()
        }
        Block::Table { header, rows } => {
            let mut table = div().id(id.clone()).flex().flex_col().min_w_0();
            if !header.is_empty() {
                let mut head = div()
                    .flex()
                    .min_w_0()
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .py(px(4.0));
                for (index, cell) in header.into_iter().enumerate() {
                    head = head.child(table_cell(
                        SharedString::from(format!("{id:?}-h{index}")),
                        &cell,
                        ctx,
                        true,
                    ));
                }
                table = table.child(head);
            }
            for (row_index, cells) in rows.into_iter().enumerate() {
                let mut line = div()
                    .flex()
                    .min_w_0()
                    .border_b_1()
                    .border_color(palette.border_hairline)
                    .py(px(4.0));
                for (index, cell) in cells.into_iter().enumerate() {
                    line = line.child(table_cell(
                        SharedString::from(format!("{id:?}-r{row_index}c{index}")),
                        &cell,
                        ctx,
                        false,
                    ));
                }
                table = table.child(line);
            }
            table.into_any_element()
        }
        Block::CodeBlock { language, code } => {
            let lines = super::highlight::highlight(language.as_deref(), &code);
            div()
                .id(id.clone())
                .w_full()
                .min_w_0()
                .rounded(px(tokens::radius::RADIUS_MD_PX))
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.surface_terminal)
                .p(px(12.0))
                .child(CodeView::new(id, lines))
                .into_any_element()
        }
        Block::Rule => div()
            .id(id)
            .w_full()
            .h(px(1.0))
            .bg(palette.border_hairline)
            .into_any_element(),
    }
}

fn inline_element(
    id: SharedString,
    content: &[Inline],
    ctx: &BlockContext,
    style: RunStyle,
    font_size: Pixels,
    row: Pixels,
) -> AnyElement {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut links = Vec::new();
    flatten(
        content,
        &ctx.palette,
        style,
        &mut text,
        &mut runs,
        &mut links,
    );
    let mut view = SelectableText::new(id, text, runs, font_size, row, style.color).links(links);
    if let Some(handler) = ctx.on_link.clone() {
        view = view.on_link_click(move |target, window, cx| handler(target, window, cx));
    }
    view.into_any_element()
}

fn table_cell(id: SharedString, cell: &[Inline], ctx: &BlockContext, head: bool) -> AnyElement {
    let style = RunStyle {
        bold: head,
        color: if head {
            ctx.palette.text_secondary
        } else {
            ctx.palette.text_primary
        },
        ..RunStyle::body(&ctx.palette)
    };
    div()
        .id(id.clone())
        .flex_1()
        .min_w_0()
        .px(px(8.0))
        .child(inline_element(id, cell, ctx, style, ctx.body, ctx.row))
        .into_any_element()
}

/// 整段 Markdown 的纯文本投影（复制全部与测试共用）。
pub fn markdown_plain_text(blocks: &[Block]) -> String {
    blocks
        .iter()
        .map(super::parser::block_plain_text)
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatten_tracks_utf8_byte_ranges_for_links() {
        let palette = Palette::dark();
        let blocks = super::super::parser::parse("见 [main.rs:12](main.rs:12) 与 😀");
        let Block::Paragraph(content) = &blocks[0] else {
            panic!("必须是段落");
        };
        let mut text = String::new();
        let mut runs = Vec::new();
        let mut links = Vec::new();
        flatten(
            content,
            &palette,
            RunStyle::body(&palette),
            &mut text,
            &mut runs,
            &mut links,
        );
        assert_eq!(links.len(), 1);
        let (range, target) = &links[0];
        assert_eq!(target, "main.rs:12");
        assert_eq!(text.get(range.clone()), Some("main.rs:12"));
        assert_eq!(runs.iter().map(|run| run.len).sum::<usize>(), text.len());
    }

    #[test]
    fn markdown_plain_text_drops_inline_markup() {
        let blocks = super::super::parser::parse("# 标题\n\n正文**加粗**。\n");
        assert_eq!(markdown_plain_text(&blocks), "标题\n\n正文加粗。");
    }
}
