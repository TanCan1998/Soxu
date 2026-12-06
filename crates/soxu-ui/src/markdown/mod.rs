//! Markdown 渲染底座：解析、代码高亮、可选中文本与块级渲染。
//!
//! 纯解析层（[`parser`]）与高亮层（[`highlight`]）零 GPUI 依赖，可完全单测；
//! 渲染层（[`MarkdownView`] / [`SelectableText`]）只消费解析结果，渲染期零 I/O。

mod highlight;
mod parser;
mod render;
mod selection;
mod selection_host;

pub use self::highlight::highlight;
pub use self::parser::{Block, Inline, block_plain_text, parse, plain_text};
pub use self::render::{MarkdownView, SelectableText, markdown_plain_text};
pub use self::selection::{SelectableState, TextLayout, TextSelection, floor_boundary};
pub use self::selection_host::SelectionHost;
