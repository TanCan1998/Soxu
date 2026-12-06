//! 文档级选区：把同一 `MarkdownView` 内的所有可选块串成一条扁平文本。
//!
//! 每帧渲染前由 [`SelectionHost::begin_document`] 重置登记游标，各文本块按渲染顺序调用
//! [`SelectionHost::register`] 登记自身文本并取得全局起点；选区因此可以跨段落、列表、
//! 引用与表格单元格。复制与全选都基于同一条扁平文本做 UTF-8 安全切片。

use std::ops::Range;

use gpui::FocusHandle;

use super::selection::floor_boundary;

/// 一段已登记的可选文本块。
#[derive(Clone, Debug, PartialEq, Eq)]
struct Segment {
    start: usize,
    len: usize,
}

/// 文档级选区宿主；由 `MarkdownView` 以 `use_keyed_state` 持有。
pub struct SelectionHost {
    segments: Vec<Segment>,
    text: String,
    cursor: usize,
    anchor: usize,
    head: usize,
    dragging: bool,
    focus: Option<FocusHandle>,
}

impl SelectionHost {
    /// 纯模型构造器（无窗口 / 焦点），供文档级选区单测使用。
    pub fn empty() -> Self {
        Self {
            segments: Vec::new(),
            text: String::new(),
            cursor: 0,
            anchor: 0,
            head: 0,
            dragging: false,
            focus: None,
        }
    }

    /// 创建空选区宿主。
    pub fn new(cx: &mut gpui::Context<Self>) -> Self {
        Self {
            segments: Vec::new(),
            text: String::new(),
            cursor: 0,
            anchor: 0,
            head: 0,
            dragging: false,
            focus: Some(cx.focus_handle()),
        }
    }

    /// 选区宿主的焦点句柄（各文本块共用）；纯模型测试中为空。
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.focus.clone()
    }

    /// 每帧渲染入口：清空登记表，准备按渲染顺序重新登记。
    pub fn begin_document(&mut self) {
        self.segments.clear();
        self.text.clear();
        self.cursor = 0;
    }

    /// 登记一个文本块，返回其全局起点。
    ///
    /// 同一帧内按渲染顺序调用；块之间以 `\n` 分隔，保证跨块复制保留换行。
    pub fn register(&mut self, text: &str) -> usize {
        if !self.text.is_empty() {
            self.text.push('\n');
            self.cursor += 1;
        }
        let start = self.cursor;
        self.text.push_str(text);
        self.cursor += text.len();
        self.segments.push(Segment {
            start,
            len: text.len(),
        });
        start
    }

    /// 扁平文本总长度。
    pub fn document_len(&self) -> usize {
        self.text.len()
    }

    /// 归一化的全局选区。
    pub fn range(&self) -> Range<usize> {
        if self.anchor <= self.head {
            self.anchor..self.head
        } else {
            self.head..self.anchor
        }
    }

    /// 选区是否为空。
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// 把全局选区裁剪到单个文本块并转换为块内偏移。
    pub fn local_range(&self, start: usize, len: usize) -> Range<usize> {
        let range = self.range();
        let block = start..start + len;
        let from = range.start.max(block.start);
        let to = range.end.min(block.end);
        if from >= to {
            return 0..0;
        }
        (from - start)..(to - start)
    }

    /// 开始一次拖选（参数为全局偏移）。
    pub fn begin(&mut self, global: usize) {
        let clamped = global.min(self.text.len());
        self.anchor = clamped;
        self.head = clamped;
        self.dragging = true;
    }

    /// 拖动到新的全局偏移。
    pub fn drag_to(&mut self, global: usize) {
        if self.dragging {
            self.head = global.min(self.text.len());
        }
    }

    /// 结束拖动。
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// 全选文档。
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.head = self.text.len();
    }

    /// 清空选区。
    pub fn clear(&mut self) {
        self.anchor = self.head;
    }

    /// 当前选区文本（UTF-8 安全，绝不 panic）。
    pub fn selected_text(&self) -> String {
        let range = self.range();
        if range.is_empty() {
            return String::new();
        }
        let start = floor_boundary(&self.text, range.start);
        let end = floor_boundary(&self.text, range.end);
        self.text.get(start..end).unwrap_or_default().to_string()
    }

    /// 整篇扁平文本（宿主导出 / 回归测试共用）。
    pub fn document_text(&self) -> &str {
        &self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host_with(blocks: &[&str]) -> SelectionHost {
        let mut host = SelectionHost::empty();
        host.begin_document();
        for block in blocks {
            host.register(block);
        }
        host
    }

    #[test]
    fn registration_concatenates_blocks_with_newlines() {
        let mut host = host_with(&["第一段", "第二段 😀"]);
        assert_eq!(host.document_text(), "第一段\n第二段 😀");
        assert_eq!(host.register("x"), 25, "第三块起点必须紧跟上一条分隔符");
    }

    #[test]
    fn selection_spans_multiple_blocks_and_copies_with_newline() {
        let mut host = host_with(&["第一段", "第二段", "第三段"]);
        // "第一段" 0..9，"第二段" 10..19，"第三段" 20..29
        host.begin(3);
        host.drag_to(23);
        host.end_drag();
        let expected = host
            .document_text()
            .get(3..23)
            .unwrap_or_default()
            .to_string();
        assert_eq!(host.selected_text(), expected);
        assert!(expected.contains('\n'), "跨块复制必须保留换行");
        let first = host.local_range(0, 9);
        let second = host.local_range(10, 9);
        assert_eq!(&"第一段"[first], "一段");
        assert_eq!(&"第二段"[second], "第二段");
    }

    #[test]
    fn local_ranges_are_clamped_and_utf8_safe() {
        let mut host = host_with(&["前😀后"]);
        host.begin(1);
        host.drag_to(3);
        let local = host.local_range(0, 10);
        assert_eq!(local, 1..3);
        assert_eq!(
            host.selected_text(),
            "前",
            "落在代理对中间必须回退到字符边界而不是 panic"
        );
        host.begin(0);
        host.drag_to(10);
        assert_eq!(host.selected_text(), "前😀后");
    }

    #[test]
    fn select_all_and_clear_operate_on_the_whole_document() {
        let mut host = host_with(&["a", "b"]);
        host.select_all();
        assert_eq!(host.selected_text(), "a\nb");
        host.clear();
        assert!(host.is_empty());
        assert_eq!(host.selected_text(), "");
        assert_eq!(host.document_len(), 3);
    }
}
