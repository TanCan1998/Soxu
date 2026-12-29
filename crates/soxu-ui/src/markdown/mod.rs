//! Markdown 渲染底座：解析、代码高亮、可选中文本与块级渲染。
//!
//! 纯解析层（[`parser`]）与高亮层（[`highlight`]）零 GPUI 依赖，可完全单测；
//! 渲染层（[`MarkdownView`] / [`SelectableText`]）只消费解析结果，渲染期零 I/O。

mod code_block;
mod highlight;
mod inline;
mod parser;
mod selection;
mod selection_host;
mod text_view;
mod view;

pub use self::highlight::highlight;
pub use self::parser::{Block, Inline, block_plain_text, parse, plain_text};
pub use self::selection::{SelectableState, TextLayout, TextSelection, floor_boundary};
pub use self::selection_host::SelectionHost;
pub use self::text_view::SelectableText;
pub use self::view::{MarkdownView, markdown_plain_text};

/// 行内链接 / 选区回调签名。
pub(crate) type LinkHandler = std::rc::Rc<dyn Fn(&str, &mut gpui::Window, &mut gpui::App)>;
