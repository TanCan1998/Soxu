//! Markdown 解析：把 `pulldown-cmark` 事件流转换为与渲染无关的块 / 行内模型。
//!
//! 解析层零 I/O、零 GPUI 依赖，可完全单测；渲染层只消费 [`Block`]。
//! 支持范围（Wave A2 契约）：标题 H1–H6、段落、加粗 / 斜体 / 删除线、有序 / 无序列表、
//! 引用块、表格、行内代码、Fenced 代码块、规则线与链接。

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// 行内片段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    /// 普通文本。
    Text(String),
    /// 行内代码（独占一段背景底）。
    Code(String),
    /// 加粗。
    Strong(Vec<Self>),
    /// 斜体。
    Emphasis(Vec<Self>),
    /// 删除线。
    Strike(Vec<Self>),
    /// 链接：可见标签 + 目标（URL 或 `path:line` 形式的文件行号）。
    Link {
        /// 可见标签。
        label: Vec<Self>,
        /// 目标地址。
        target: String,
    },
    /// 软换行 / 硬换行。
    Break,
}

/// 块级节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// 标题，`level` 为 1..=6。
    Heading {
        /// 层级。
        level: u8,
        /// 行内内容。
        content: Vec<Inline>,
    },
    /// 段落。
    Paragraph(Vec<Inline>),
    /// 列表；`start` 为有序列表首编号。
    List {
        /// 是否有序。
        ordered: bool,
        /// 起始编号。
        start: u64,
        /// 每项自身的块集合。
        items: Vec<Vec<Self>>,
    },
    /// 引用块。
    Quote(Vec<Self>),
    /// 表格。
    Table {
        /// 表头单元格。
        header: Vec<Vec<Inline>>,
        /// 表体行。
        rows: Vec<Vec<Vec<Inline>>>,
    },
    /// Fenced / 缩进代码块。
    CodeBlock {
        /// 语言标识（如 `rust`）。
        language: Option<String>,
        /// 原始代码文本。
        code: String,
    },
    /// 分隔线。
    Rule,
}

impl Block {
    /// 该块是否包含文件行号链接（供宿主决定是否接线点击回调）。
    pub fn has_link(&self) -> bool {
        match self {
            Self::Heading { content, .. } | Self::Paragraph(content) => inlines_have_link(content),
            Self::List { items, .. } => items.iter().flatten().any(Self::has_link),
            Self::Quote(blocks) => blocks.iter().any(Self::has_link),
            Self::Table { header, rows } => {
                header.iter().any(|cell| inlines_have_link(cell))
                    || rows.iter().flatten().any(|cell| inlines_have_link(cell))
            }
            Self::CodeBlock { .. } | Self::Rule => false,
        }
    }
}

fn inlines_have_link(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Link { .. } => true,
        Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Strike(inner) => {
            inlines_have_link(inner)
        }
        Inline::Text(_) | Inline::Code(_) | Inline::Break => false,
    })
}

/// 解析完整 Markdown 文档。
pub fn parse(text: &str) -> Vec<Block> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let events: Vec<Event<'_>> = Parser::new_ext(text, options).collect();
    let mut cursor = Cursor {
        events,
        index: 0,
        quote_depth: 0,
    };
    cursor.blocks()
}

struct Cursor<'a> {
    events: Vec<Event<'a>>,
    index: usize,
    quote_depth: usize,
}

impl<'a> Cursor<'a> {
    fn next(&mut self) -> Option<Event<'a>> {
        let event = self.events.get(self.index).cloned();
        if event.is_some() {
            self.index += 1;
        }
        event
    }

    fn blocks(&mut self) -> Vec<Block> {
        let mut out = Vec::new();
        while let Some(event) = self.next() {
            match event {
                Event::End(_) => break,
                Event::Rule => out.push(Block::Rule),
                Event::Start(Tag::Paragraph) => out.push(Block::Paragraph(self.inlines())),
                Event::Start(Tag::Heading { level, .. }) => {
                    out.push(Block::Heading {
                        level: heading_level(level),
                        content: self.inlines(),
                    });
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    self.quote_depth += 1;
                    let inner = self.blocks();
                    self.quote_depth = self.quote_depth.saturating_sub(1);
                    out.push(Block::Quote(inner));
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    let language = match kind {
                        CodeBlockKind::Fenced(info) => {
                            let name = info.split_whitespace().next().unwrap_or_default();
                            (!name.is_empty()).then(|| name.to_string())
                        }
                        CodeBlockKind::Indented => None,
                    };
                    out.push(Block::CodeBlock {
                        language,
                        code: self.code_text(),
                    });
                }
                Event::Start(Tag::List(start)) => out.push(self.list(start)),
                Event::Start(Tag::Table(_)) => out.push(self.table()),
                Event::Text(text) => {
                    out.push(Block::Paragraph(vec![Inline::Text(text.to_string())]))
                }
                Event::Html(text) | Event::InlineHtml(text) => {
                    out.push(Block::Paragraph(vec![Inline::Text(text.to_string())]));
                }
                _ => {}
            }
        }
        out
    }

    fn code_text(&mut self) -> String {
        let mut code = String::new();
        while let Some(event) = self.next() {
            match event {
                Event::Text(text) => code.push_str(&text),
                Event::End(TagEnd::CodeBlock) => break,
                _ => {}
            }
        }
        code
    }

    fn list(&mut self, start: Option<u64>) -> Block {
        let mut items = Vec::new();
        while let Some(event) = self.next() {
            match event {
                Event::Start(Tag::Item) => items.push(self.blocks()),
                Event::End(TagEnd::List(_)) => break,
                _ => {}
            }
        }
        Block::List {
            ordered: start.is_some(),
            start: start.unwrap_or(1),
            items,
        }
    }

    fn table(&mut self) -> Block {
        let mut header = Vec::new();
        let mut rows: Vec<Vec<Vec<Inline>>> = Vec::new();
        let mut in_head = false;
        while let Some(event) = self.next() {
            match event {
                Event::Start(Tag::TableHead) => in_head = true,
                Event::End(TagEnd::TableHead) => in_head = false,
                Event::Start(Tag::TableRow) => rows.push(Vec::new()),
                Event::Start(Tag::TableCell) => {
                    let cell = self.inlines();
                    if in_head {
                        header.push(cell);
                    } else if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        Block::Table { header, rows }
    }

    fn inlines(&mut self) -> Vec<Inline> {
        let mut out = Vec::new();
        while let Some(event) = self.next() {
            match event {
                Event::End(_) => break,
                Event::Text(text) => out.push(Inline::Text(text.to_string())),
                Event::Code(code) => out.push(Inline::Code(code.to_string())),
                Event::SoftBreak | Event::HardBreak => out.push(Inline::Break),
                Event::Start(Tag::Strong) => out.push(Inline::Strong(self.inlines())),
                Event::Start(Tag::Emphasis) => out.push(Inline::Emphasis(self.inlines())),
                Event::Start(Tag::Strikethrough) => out.push(Inline::Strike(self.inlines())),
                Event::Start(Tag::Link { dest_url, .. })
                | Event::Start(Tag::Image { dest_url, .. }) => {
                    let label = self.inlines();
                    out.push(Inline::Link {
                        label,
                        target: dest_url.to_string(),
                    });
                }
                Event::Html(text) | Event::InlineHtml(text) => {
                    out.push(Inline::Text(text.to_string()));
                }
                _ => {}
            }
        }
        out
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// 行内序列的纯文本投影（复制、测量与无障碍名称共用）。
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(value) | Inline::Code(value) => text.push_str(value),
            Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Strike(inner) => {
                text.push_str(&plain_text(inner));
            }
            Inline::Link { label, .. } => text.push_str(&plain_text(label)),
            Inline::Break => text.push('\n'),
        }
    }
    text
}

/// 块的纯文本投影（含表格单元格）。
pub fn block_plain_text(block: &Block) -> String {
    match block {
        Block::Heading { content, .. } | Block::Paragraph(content) => plain_text(content),
        Block::List { items, .. } => items
            .iter()
            .map(|item| {
                item.iter()
                    .map(block_plain_text)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Block::Quote(blocks) => blocks
            .iter()
            .map(block_plain_text)
            .collect::<Vec<_>>()
            .join("\n"),
        Block::Table { header, rows } => {
            let mut lines = vec![
                header
                    .iter()
                    .map(|c| plain_text(c))
                    .collect::<Vec<_>>()
                    .join(" | "),
            ];
            lines.extend(rows.iter().map(|row| {
                row.iter()
                    .map(|c| plain_text(c))
                    .collect::<Vec<_>>()
                    .join(" | ")
            }));
            lines.join("\n")
        }
        Block::CodeBlock { code, .. } => code.clone(),
        Block::Rule => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_paragraphs_and_emphasis_are_parsed() {
        let blocks = parse("# 标题一\n\n正文**加粗**与*斜体*与~~删除~~。\n");
        assert_eq!(blocks.len(), 2);
        match &blocks[0] {
            Block::Heading { level, content } => {
                assert_eq!(*level, 1);
                assert_eq!(plain_text(content), "标题一");
            }
            other => panic!("首块必须是标题：{other:?}"),
        }
        assert_eq!(
            block_plain_text(&blocks[1]),
            "正文加粗与斜体与删除。",
            "行内标记必须从纯文本投影里剥离"
        );
    }

    #[test]
    fn lists_quotes_tables_and_code_blocks_keep_their_structure() {
        let source = "- 一\n- 二\n\n> 引用\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n";
        let blocks = parse(source);
        assert!(matches!(&blocks[0], Block::List { ordered: false, .. }));
        assert!(matches!(&blocks[1], Block::Quote(_)));
        match &blocks[2] {
            Block::Table { header, rows } => {
                assert_eq!(header.len(), 2);
                assert_eq!(rows.len(), 1);
                assert_eq!(plain_text(&header[0]), "A");
            }
            other => panic!("第三块必须是表格：{other:?}"),
        }
        match &blocks[3] {
            Block::CodeBlock { language, code } => {
                assert_eq!(language.as_deref(), Some("rust"));
                assert!(code.contains("fn main"));
            }
            other => panic!("第四块必须是代码块：{other:?}"),
        }
    }

    #[test]
    fn links_and_chinese_emoji_are_preserved_byte_for_byte() {
        let blocks = parse("见 [`main.rs:12`](main.rs:12) 与 😀\n");
        match &blocks[0] {
            Block::Paragraph(content) => {
                assert!(matches!(content[1], Inline::Link { .. }));
                assert_eq!(plain_text(content), "见 main.rs:12 与 😀");
            }
            other => panic!("必须是段落：{other:?}"),
        }
        assert!(blocks[0].has_link());
    }

    #[test]
    fn ordered_list_keeps_its_start_number() {
        let blocks = parse("3. 三\n4. 四\n");
        match &blocks[0] {
            Block::List {
                ordered,
                start,
                items,
            } => {
                assert!(*ordered);
                assert_eq!(*start, 3);
                assert_eq!(items.len(), 2);
            }
            other => panic!("必须是有序列表：{other:?}"),
        }
    }
}
