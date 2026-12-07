//! 单行文本状态机：UTF-16 码元索引、选区、撤销重做与 IME 预编辑区间。

use std::ops::Range;

use gpui::UTF16Selection;

use super::MoveDir;

/// 计算平台使用的 UTF-16 码元数。
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// UTF-16 偏移 → UTF-8 字节偏移；落在代理对中间时向前对齐。
pub fn byte_index_of_utf16(text: &str, utf16_index: usize) -> usize {
    let mut seen = 0usize;
    for (byte, ch) in text.char_indices() {
        seen += ch.len_utf16();
        if seen > utf16_index {
            return byte;
        }
    }
    text.len()
}

/// 将字节偏移向前对齐到字符边界，再换算为 UTF-16 偏移。
pub fn utf16_index_of_byte(text: &str, byte_index: usize) -> usize {
    text.get(..text.floor_char_boundary(byte_index.min(text.len())))
        .map_or(0, utf16_len)
}

const UNDO_LIMIT: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Selection {
    anchor: usize,
    head: usize,
}

impl Selection {
    fn at(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

/// 文本状态机。光标、选区端点和组合区间以 UTF-16 码元计数。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextModel {
    content: String,
    selection: Selection,
    marked: Option<Range<usize>>,
    undo: Vec<(String, Selection)>,
    redo: Vec<(String, Selection)>,
}

impl TextModel {
    /// 创建空文档。
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建文档并把光标放在文末。
    pub fn with_text(text: impl Into<String>) -> Self {
        let content = text.into();
        let selection = Selection::at(utf16_len(&content));
        Self {
            content,
            selection,
            ..Self::default()
        }
    }

    /// 返回文档内容。
    pub fn text(&self) -> &str {
        &self.content
    }

    /// 文档是否为空。
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    /// 返回排好序的选区，适合切片和绘制。
    pub fn selection(&self) -> Range<usize> {
        self.selection.range()
    }

    /// 返回选区及其活动端方向，供平台输入法使用。
    pub fn platform_selection(&self) -> UTF16Selection {
        UTF16Selection {
            range: self.selection(),
            reversed: self.selection.head < self.selection.anchor,
        }
    }

    pub(crate) fn caret(&self) -> usize {
        self.selection.head
    }

    pub(crate) fn anchor(&self) -> usize {
        self.selection.anchor
    }

    /// 返回正在组合的范围。
    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    /// 是否在 IME 预编辑中。
    pub fn has_marked(&self) -> bool {
        self.marked.is_some()
    }

    /// 组合期内禁用提交和取消。
    pub fn can_submit(&self) -> bool {
        !self.has_marked()
    }

    /// 设置正向选区，端点向前对齐到合法字符边界。
    pub fn set_selection(&mut self, range: Range<usize>) {
        self.select(range.start, range.end.max(range.start));
    }

    pub(crate) fn select(&mut self, anchor: usize, head: usize) {
        self.selection = Selection {
            anchor: utf16_boundary(&self.content, anchor),
            head: utf16_boundary(&self.content, head),
        };
        self.marked = None;
    }

    /// 选中全文，活动端在文末。
    pub fn select_all(&mut self) {
        self.set_selection(0..utf16_len(&self.content));
    }

    /// 从指定范围取文本。
    pub fn text_for(&self, range: Range<usize>) -> String {
        self.text_with_adjusted_range(range).0
    }

    pub(crate) fn text_with_adjusted_range(&self, range: Range<usize>) -> (String, Range<usize>) {
        let (bytes, adjusted) = aligned_range(&self.content, range);
        (
            self.content.get(bytes).unwrap_or_default().to_owned(),
            adjusted,
        )
    }

    /// 整段替换文档并重置撤销历史。
    pub fn set_text(&mut self, text: &str) {
        *self = Self::with_text(text);
    }

    /// 替换指定范围。平台未指定时优先替换已标记的预编辑区域。
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        let target = range
            .or_else(|| self.marked_range())
            .unwrap_or_else(|| self.selection());
        if !self.has_marked() {
            self.snapshot();
        }
        self.splice(target, text);
        self.marked = None;
    }

    /// 更新 IME 预编辑区，并设置组合文本内的选区。
    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let target = range
            .or_else(|| self.marked_range())
            .unwrap_or_else(|| self.selection());
        let start = utf16_boundary(&self.content, target.start);
        if !self.has_marked() {
            self.snapshot();
        }
        self.splice(target, text);
        let end = start + utf16_len(text);
        if let Some(inner) = selected {
            let anchor = start + utf16_boundary(text, inner.start);
            let head = start + utf16_boundary(text, inner.end.max(inner.start));
            self.selection = Selection { anchor, head };
        }
        self.marked = Some(start..end);
    }

    /// 结束预编辑，保留已组合的文本。
    pub fn unmark(&mut self) -> bool {
        self.marked.take().is_some()
    }

    /// 在当前选区插入文本。
    pub fn insert(&mut self, text: &str) {
        self.replace(Some(self.selection()), text);
    }

    /// 删除选区或光标左侧的字符。
    pub fn backspace(&mut self) -> bool {
        let mut selection = self.selection();
        if selection.is_empty() {
            selection.start = previous_boundary(&self.content, self.caret());
        }
        if selection.is_empty() {
            return false;
        }
        self.replace(Some(selection), "");
        true
    }

    /// 删除选区或光标右侧的字符。
    pub fn delete_forward(&mut self) -> bool {
        let mut selection = self.selection();
        if selection.is_empty() {
            selection.end = next_boundary(&self.content, self.caret());
        }
        if selection.is_empty() {
            return false;
        }
        self.replace(Some(selection), "");
        true
    }

    /// 移动选区的活动端；`line` 为真时 Home/End 落在当前行首尾。
    pub fn move_caret(&mut self, dir: MoveDir, extend: bool, line: bool) {
        let range = self.selection();
        let head = self.caret();
        let target = match dir {
            MoveDir::Left if !extend && !range.is_empty() => range.start,
            MoveDir::Right if !extend && !range.is_empty() => range.end,
            MoveDir::Left => previous_boundary(&self.content, head),
            MoveDir::Right => next_boundary(&self.content, head),
            MoveDir::Home if line => self.line_bounds(head).0,
            MoveDir::End if line => self.line_bounds(head).1,
            MoveDir::Home => 0,
            MoveDir::End => utf16_len(&self.content),
        };
        self.select(if extend { self.anchor() } else { target }, target);
    }

    fn line_bounds(&self, cursor: usize) -> (usize, usize) {
        let byte = byte_index_of_utf16(&self.content, cursor);
        let start = self
            .content
            .get(..byte)
            .unwrap_or_default()
            .rfind('\n')
            .map_or(0, |index| index + 1);
        let end = self
            .content
            .get(byte..)
            .unwrap_or_default()
            .find('\n')
            .map_or(self.content.len(), |index| byte + index);
        (
            utf16_index_of_byte(&self.content, start),
            utf16_index_of_byte(&self.content, end),
        )
    }

    /// 清空文档，保留可撤销记录。
    pub fn clear(&mut self) {
        self.replace(Some(0..utf16_len(&self.content)), "");
    }

    /// 行数（至少 1），用于自动增高计算。
    pub fn line_count(&self) -> usize {
        self.content.split('\n').count()
    }

    fn snapshot(&mut self) {
        self.undo.push((self.content.clone(), self.selection));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// 撤销一次编辑，同时恢复光标与选区方向。
    pub fn undo(&mut self) -> bool {
        let Some((text, selection)) = self.undo.pop() else {
            return false;
        };
        self.redo
            .push((std::mem::replace(&mut self.content, text), self.selection));
        self.selection = selection;
        self.marked = None;
        true
    }

    /// 重做一次编辑。
    pub fn redo(&mut self) -> bool {
        let Some((text, selection)) = self.redo.pop() else {
            return false;
        };
        self.undo
            .push((std::mem::replace(&mut self.content, text), self.selection));
        self.selection = selection;
        self.marked = None;
        true
    }

    fn splice(&mut self, range: Range<usize>, text: &str) {
        let (bytes, adjusted) = aligned_range(&self.content, range);
        self.content.replace_range(bytes, text);
        self.selection = Selection::at(adjusted.start + utf16_len(text));
    }
}

fn utf16_boundary(text: &str, cursor: usize) -> usize {
    utf16_index_of_byte(text, byte_index_of_utf16(text, cursor))
}

fn aligned_range(text: &str, range: Range<usize>) -> (Range<usize>, Range<usize>) {
    let start = byte_index_of_utf16(text, range.start);
    let start_offset = utf16_index_of_byte(text, start);
    if range.end <= range.start {
        return (start..start, start_offset..start_offset);
    }
    let mut end = byte_index_of_utf16(text, range.end);
    let mut end_offset = utf16_index_of_byte(text, end);
    if end_offset < range.end
        && let Some(ch) = text.get(end..).and_then(|tail| tail.chars().next())
    {
        end += ch.len_utf8();
        end_offset += ch.len_utf16();
    }
    (start..end, start_offset..end_offset)
}

fn previous_boundary(text: &str, cursor: usize) -> usize {
    let byte = byte_index_of_utf16(text, cursor);
    let start = text
        .get(..byte)
        .unwrap_or_default()
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index);
    utf16_index_of_byte(text, start)
}

fn next_boundary(text: &str, cursor: usize) -> usize {
    let byte = byte_index_of_utf16(text, cursor);
    let step = text
        .get(byte..)
        .unwrap_or_default()
        .chars()
        .next()
        .map_or(0, char::len_utf16);
    utf16_boundary(text, cursor) + step
}

impl TextModel {
    /// IME 组合期取消：回滚到组合前快照并清空组合标记。
    pub(crate) fn rollback_composition(&mut self) {
        if let Some((text, selection)) = self.undo.pop() {
            self.content = text;
            self.selection = selection;
        }
        self.marked = None;
    }
}
