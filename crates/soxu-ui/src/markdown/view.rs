//! Markdown 块级渲染：标题、段落、列表、引用、表格、代码块与规则线。

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, div, px,
};

use super::LinkHandler;
use super::code_block::{CodeBlockProps, code_block};
use super::inline::{RunStyle, flatten};
use super::parser::{Block, Inline};
use super::selection_host::SelectionHost;
use super::text_view::SelectableText;
use crate::theme::{Palette, state as theme_state, tokens};

/// 块之间的垂直间距。
const BLOCK_GAP_PX: f32 = 10.0;

/// Markdown 渲染视图：块级结构 + 行内样式 + 代码高亮。

#[derive(gpui::IntoElement)]
pub struct MarkdownView {
    id: ElementId,
    blocks: Vec<Block>,
    on_link_click: Option<LinkHandler>,
    on_selection_change: Option<LinkHandler>,
    on_code_copy: Option<LinkHandler>,
}

impl MarkdownView {
    /// 以已解析的块集合创建视图。
    pub fn new(id: impl Into<ElementId>, blocks: Vec<Block>) -> Self {
        Self {
            id: id.into(),
            blocks,
            on_link_click: None,
            on_selection_change: None,
            on_code_copy: None,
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

    /// 文档级选区变化回调（拖选结束 / 全选）；参数为拼接后的纯文本。
    pub fn on_selection_change(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_selection_change = Some(Rc::new(handler));
        self
    }

    /// 代码块复制回调（内容已写入剪贴板；参数为原始代码文本）。
    pub fn on_code_copy(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_code_copy = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MarkdownView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let fonts = crate::theme::typography::current(cx);
        let ctx = BlockContext {
            palette,
            code_family: fonts.effective_code_family(),
            code_features: fonts.code_font_features(),
            ui_family: fonts.ui_family,
            line_height: fonts.ui_line_height,
            body: px(tokens::typography::TEXT_BODY_PX),
            row: px(tokens::typography::TEXT_BODY_PX * fonts.ui_line_height),
            on_link: self.on_link_click.clone(),
            selection: None,
            on_selection: self.on_selection_change.clone(),
            on_code_copy: self.on_code_copy.clone(),
            copy_label: crate::labels::current(cx).copy,
        };
        let host = window.use_keyed_state(
            SharedString::from(format!("markdown-selection-{base:?}", base = self.id)),
            cx,
            |_, cx| SelectionHost::new(cx),
        );
        host.update(cx, |host, _| host.begin_document());
        let ctx = BlockContext {
            selection: Some(host.clone()),
            ..ctx
        };
        let host_focus = host.read(cx).focus_handle();
        let copy_host = host.clone();
        let all_host = host.clone();
        let change_handler = self.on_selection_change.clone();
        let base = self.id;
        let mut column = div().id(base.clone());
        if let Some(focus) = host_focus.as_ref() {
            column = column.track_focus(focus);
        }
        let mut column = column
            .on_key_down(move |event, window, cx| {
                let secondary =
                    event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                if !secondary {
                    return;
                }
                match event.keystroke.key.as_ref() {
                    "c" => {
                        let text = copy_host.update(cx, |host, cx| {
                            cx.notify();
                            host.selected_text()
                        });
                        if !text.is_empty() {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        }
                        cx.stop_propagation();
                    }
                    "a" => {
                        all_host.update(cx, |host, cx| {
                            host.select_all();
                            cx.notify();
                        });
                        if let Some(handler) = change_handler.as_ref() {
                            let text = all_host.read(cx).selected_text();
                            handler(&text, window, cx);
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            })
            .flex()
            .flex_col()
            .gap(px(BLOCK_GAP_PX))
            .min_w_0()
            .w_full()
            .text_size(ctx.body)
            .font_family(ctx.ui_family.clone())
            .text_color(palette.text_primary);
        for (index, block) in self.blocks.into_iter().enumerate() {
            let element = block_element(
                SharedString::from(format!("{base:?}-{index}")),
                block,
                &ctx,
                window,
                cx,
            );
            column = column.child(
                div()
                    .id(("markdown-block", index))
                    .debug_selector(move || format!("markdown-block-{index}"))
                    .child(element),
            );
        }
        column
    }
}

/// 块级渲染的共享上下文（配色、正文尺度与链接回调）。
#[derive(Clone)]
struct BlockContext {
    palette: Palette,
    ui_family: SharedString,
    code_family: SharedString,
    code_features: gpui::FontFeatures,
    line_height: f32,
    body: Pixels,
    row: Pixels,
    on_link: Option<LinkHandler>,
    selection: Option<gpui::Entity<SelectionHost>>,
    on_selection: Option<LinkHandler>,
    on_code_copy: Option<LinkHandler>,
    copy_label: SharedString,
}

fn block_element(
    id: SharedString,
    block: Block,
    ctx: &BlockContext,
    window: &mut Window,
    cx: &mut App,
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
                ..RunStyle::body_with_family(palette, &ctx.ui_family)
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
                    px(size * ctx.line_height),
                ))
                .into_any_element()
        }
        Block::Paragraph(content) => inline_element(
            id,
            &content,
            ctx,
            RunStyle::body_with_family(palette, &ctx.ui_family),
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
                let marker_id = SharedString::from(format!("{id:?}-li-marker-{index}"));
                let mut column = div().flex().flex_col().gap(px(4.0)).min_w_0();
                for (block_index, inner) in item.into_iter().enumerate() {
                    column = column.child(block_element(
                        SharedString::from(format!("{item_id:?}-{block_index}")),
                        inner,
                        ctx,
                        window,
                        cx,
                    ));
                }
                list = list.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            div()
                                .id(marker_id)
                                .debug_selector(|| "markdown-list-marker".to_owned())
                                .w(px(20.0))
                                .flex_shrink_0()
                                .line_height(ctx.row)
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
                    window,
                    cx,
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
        Block::CodeBlock { language, code } => code_block(
            CodeBlockProps {
                id,
                language: language.as_deref(),
                code,
                palette,
                copy_label: ctx.copy_label.clone(),
                on_code_copy: ctx.on_code_copy.clone(),
            },
            window,
            cx,
        )
        .into_any_element(),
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
    style: RunStyle<'_>,
    font_size: Pixels,
    row: Pixels,
) -> AnyElement {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut links = Vec::new();
    flatten(
        content,
        &ctx.palette,
        &ctx.code_family,
        style,
        &mut text,
        &mut runs,
        &mut links,
    );
    apply_inline_code_features(&mut runs, ctx);
    let mut view = SelectableText::new(id, text, runs, font_size, row, style.color).links(links);
    if let Some(handler) = ctx.on_link.clone() {
        view = view.on_link_click(move |target, window, cx| handler(target, window, cx));
    }
    if let Some(host) = ctx.selection.as_ref() {
        view = view.shared(host);
    }
    if let Some(handler) = ctx.on_selection.clone() {
        view = view.on_selection_change(move |text, window, cx| handler(text, window, cx));
    }
    view.into_any_element()
}

/// `flatten` 仅对行内代码赋予代码背景语义色；即使跟随界面字体也能区分正文。
fn apply_inline_code_features(runs: &mut [gpui::TextRun], ctx: &BlockContext) {
    for run in runs {
        if run.background_color == Some(ctx.palette.semantic_code_wash) {
            run.font.features = ctx.code_features.clone();
        }
    }
}

fn table_cell(id: SharedString, cell: &[Inline], ctx: &BlockContext, head: bool) -> AnyElement {
    let style = RunStyle {
        bold: head,
        color: if head {
            ctx.palette.text_secondary
        } else {
            ctx.palette.text_primary
        },
        ..RunStyle::body_with_family(&ctx.palette, &ctx.ui_family)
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
#[path = "view_tests.rs"]
mod tests;
