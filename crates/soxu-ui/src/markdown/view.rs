//! Markdown 块级渲染：标题、段落、列表、引用、表格、代码块与规则线。

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, div, px,
};

use super::LinkHandler;
use super::inline::{RunStyle, flatten};
use super::parser::{Block, Inline};
use super::selection_host::SelectionHost;
use super::text_view::SelectableText;
use crate::components::CodeView;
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
}

impl MarkdownView {
    /// 以已解析的块集合创建视图。
    pub fn new(id: impl Into<ElementId>, blocks: Vec<Block>) -> Self {
        Self {
            id: id.into(),
            blocks,
            on_link_click: None,
            on_selection_change: None,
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
}

impl RenderOnce for MarkdownView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let ctx = BlockContext {
            palette,
            body: px(tokens::typography::TEXT_BODY_PX),
            row: px(tokens::typography::TEXT_BODY_PX * 1.6),
            on_link: self.on_link_click.clone(),
            selection: None,
            on_selection: self.on_selection_change.clone(),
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
            .font_family(tokens::typography::FONT_SANS)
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
    body: Pixels,
    row: Pixels,
    on_link: Option<LinkHandler>,
    selection: Option<gpui::Entity<SelectionHost>>,
    on_selection: Option<LinkHandler>,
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
    if let Some(host) = ctx.selection.as_ref() {
        view = view.shared(host);
    }
    if let Some(handler) = ctx.on_selection.clone() {
        view = view.on_selection_change(move |text, window, cx| handler(text, window, cx));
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

    #[gpui::test]
    fn dragging_across_blocks_copies_the_combined_document_text(cx: &mut gpui::TestAppContext) {
        use gpui::{
            Context, IntoElement, Modifiers, MouseButton, ParentElement as _, Render, Window, div,
            point, px,
        };
        use std::cell::RefCell;
        use std::rc::Rc;

        struct Host {
            selected: Rc<RefCell<String>>,
        }

        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let sink = self.selected.clone();
                div().size_full().w(px(480.0)).child(
                    MarkdownView::from_markdown("md-drag", "第一段落文本\n\n第二段落文本\n")
                        .on_selection_change(move |text, _, _| {
                            *sink.borrow_mut() = text.to_string();
                        }),
                )
            }
        }

        let selected = Rc::new(RefCell::new(String::new()));
        let sink = selected.clone();
        let (_host, cx) = cx.add_window_view(move |_, _| Host { selected: sink });
        cx.run_until_parked();
        // 文本块需要先完成一次宽度测量，布局高度才非零、命中测试才生效。
        for _ in 0..2 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        let first = cx.debug_bounds("markdown-block-0").expect("第一段必须渲染");
        let second = cx.debug_bounds("markdown-block-1").expect("第二段必须渲染");
        assert!(
            first.size.height > px(4.0),
            "文本块必须完成布局才有命中区域"
        );
        let start = point(first.left() + px(30.0), first.center().y);
        let end = point(second.left() + px(70.0), second.center().y);
        cx.simulate_mouse_move(start, None, Modifiers::default());
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let copied = selected.borrow().clone();
        assert!(
            copied.contains('\n'),
            "跨块选区必须保留块间换行，实际：{copied:?}"
        );
        assert!(
            copied.starts_with("文本"),
            "选区必须从第一段内部开始，实际：{copied:?}"
        );
        assert!(
            copied.ends_with("第二段落文本"),
            "选区必须跨越到第二段末尾，实际：{copied:?}"
        );
    }

    /// 仅切换主题（窗口尺寸不变）必须重建 `TextLayout`，否则深色近白字会残留在浅色背景上。
    #[gpui::test]
    fn theme_switch_reshapes_markdown_text_with_light_palette(cx: &mut gpui::TestAppContext) {
        use gpui::{Context, IntoElement, ParentElement as _, Render, Window, div, px};

        use super::super::selection::shape_probe;
        use crate::theme::state::{ThemeMode, ThemeState};

        cx.update(|cx| cx.set_global(ThemeState::pure_black()));

        struct Host;

        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(480.0))
                    .child(MarkdownView::from_markdown("md-theme", "深色转浅色正文\n"))
            }
        }

        let (host, visual) = cx.add_window_view(|_, _| Host);
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        visual.run_until_parked();

        let dark = Palette::dark();
        let light = Palette::light();
        assert_ne!(
            dark.text_primary, light.text_primary,
            "两套色板前景色必须不同"
        );
        let shaped_dark = shape_probe::last_shaped().expect("深色主题必须完成一次整形");
        assert_eq!(
            shaped_dark.1,
            Some(dark.text_primary),
            "深色主题正文必须使用深色色板前景"
        );

        shape_probe::reset();

        // 关键：只切主题、不改窗口尺寸。旧实现此处不会重排，白字会一直残留。
        visual.update(|_, cx| theme_state::set_preference(ThemeMode::Light, cx));
        visual.update(|_, cx| host.update(cx, |_, cx| cx.notify()));
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        visual.run_until_parked();

        assert!(
            shape_probe::shaped_count() > 0,
            "主题切换后必须重新整形可选中文本布局"
        );
        let shaped_light = shape_probe::last_shaped().expect("浅色主题必须完成整形");
        assert_eq!(
            shaped_light.1,
            Some(light.text_primary),
            "浅色主题正文必须改用浅色色板前景"
        );
    }
}
