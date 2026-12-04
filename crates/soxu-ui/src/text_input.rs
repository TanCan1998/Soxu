//! 单行输入原语：UTF-16 选区、撤销重做、IME 组合护栏与只上报真实编辑的事件。

use std::{cell::Cell, ops::Range, rc::Rc};

use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Pixels, Render, Role, ShapedLine, SharedString, StatefulInteractiveElement, Styled, TextAlign,
    TextRun, UTF16Selection, Window, canvas, div, fill, font, point, px, size,
};

use crate::{
    a11y::A11yExt,
    theme::{Palette, state},
};

/// 单行输入事件：组合期绝不派发 `Submitted` / `Cancelled`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    /// 输入内容或预编辑内容已变化。
    Changed,
    /// 用户按 Enter 提交。
    Submitted,
    /// 用户按 Escape 取消。
    Cancelled,
}

/// 光标移动方向或行内边界。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveDir {
    Left,
    Right,
    Home,
    End,
}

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

/// 单行输入实体：组合期 `Enter` / `Esc` 被吞掉且不派发事件。
pub struct TextField {
    model: TextModel,
    placeholder: SharedString,
    focus: FocusHandle,
    font_size: f32,
    shaped: Option<(Hsla, ShapedLine)>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    scroll_x: Rc<Cell<Pixels>>,
}

impl EventEmitter<TextInputEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    /// 创建单行输入，空值时显示占位文案。
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            model: TextModel::new(),
            placeholder: placeholder.into(),
            focus: cx.focus_handle().tab_stop(true),
            font_size: crate::theme::tokens::typography::TEXT_BODY_PX,
            shaped: None,
            bounds: Rc::default(),
            scroll_x: Rc::default(),
        }
    }

    /// 返回当前文档的只读模型。
    pub fn model(&self) -> &TextModel {
        &self.model
    }

    /// 返回实际输入内容。
    pub fn text(&self) -> &str {
        self.model.text()
    }

    /// 用宿主值替换文档，不派发编辑事件。相同值不会重置选区或撤销历史。
    pub fn set_value(&mut self, value: &str, cx: &mut Context<Self>) {
        if self.model.text() != value {
            self.model.set_text(value);
            cx.notify();
        }
    }

    /// 当前是否正在 IME 预编辑。
    pub fn is_composing(&self) -> bool {
        self.model.has_marked()
    }

    /// 实际输入内容是否为空。
    pub fn is_empty(&self) -> bool {
        self.model.is_empty()
    }

    /// 清空已有内容并通知订阅者。
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.model.is_empty() {
            return;
        }
        self.model.clear();
        cx.emit(TextInputEvent::Changed);
        cx.notify();
    }

    /// 返回 `true` 表示该键已被消费。
    pub fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let keystroke = &event.keystroke;
        let composing = self.model.has_marked();
        let modified = keystroke.modifiers.secondary(cx);
        match keystroke.key.as_str() {
            "enter" => {
                if composing {
                    return true;
                }
                cx.emit(TextInputEvent::Submitted);
                cx.notify();
                true
            }
            "escape" => {
                if composing {
                    if let Some((text, selection)) = self.model.undo.pop() {
                        self.model.content = text;
                        self.model.selection = selection;
                    }
                    self.model.marked = None;
                    cx.emit(TextInputEvent::Changed);
                    cx.notify();
                    return true;
                }
                cx.emit(TextInputEvent::Cancelled);
                cx.notify();
                true
            }
            "backspace" => {
                if self.model.backspace() {
                    cx.emit(TextInputEvent::Changed);
                    cx.notify();
                }
                true
            }
            "delete" => {
                if self.model.delete_forward() {
                    cx.emit(TextInputEvent::Changed);
                    cx.notify();
                }
                true
            }
            "left" => {
                self.model
                    .move_caret(MoveDir::Left, keystroke.modifiers.shift, false);
                cx.notify();
                true
            }
            "right" => {
                self.model
                    .move_caret(MoveDir::Right, keystroke.modifiers.shift, false);
                cx.notify();
                true
            }
            "home" => {
                self.model
                    .move_caret(MoveDir::Home, keystroke.modifiers.shift, false);
                cx.notify();
                true
            }
            "end" => {
                self.model
                    .move_caret(MoveDir::End, keystroke.modifiers.shift, false);
                cx.notify();
                true
            }
            "a" if modified => {
                self.model.select_all();
                cx.notify();
                true
            }
            "z" if modified => {
                let changed = if keystroke.modifiers.shift {
                    self.model.redo()
                } else {
                    self.model.undo()
                };
                if changed {
                    cx.emit(TextInputEvent::Changed);
                    cx.notify();
                }
                true
            }
            _ => false,
        }
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let (text, actual) = self.model.text_with_adjusted_range(range);
        *adjusted_range = Some(actual);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(self.model.platform_selection())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.model.marked_range()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.unmark() {
            window.notify_text_input_changed(&self.focus);
            cx.emit(TextInputEvent::Changed);
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model.replace(range, text);
        window.notify_text_input_changed(&self.focus);
        cx.emit(TextInputEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model
            .replace_and_mark(range, new_text, new_selected_range);
        window.notify_text_input_changed(&self.focus);
        cx.emit(TextInputEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let bounds = self.bounds.get().unwrap_or(element_bounds);
        let byte = byte_index_of_utf16(self.model.text(), range_utf16.start);
        let x = self
            .shaped
            .as_ref()
            .map_or(px(0.0), |(_, line)| line.x_for_index(byte));
        let width = px(1.0).min(bounds.size.width);
        let visible_x = (x - self.scroll_x.get()).clamp(px(0.0), bounds.size.width - width);
        Some(Bounds::new(
            point(bounds.origin.x + visible_x, bounds.origin.y),
            size(width, bounds.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.bounds.get()?;
        let (_, line) = self.shaped.as_ref()?;
        let index = line.closest_index_for_x(position.x - bounds.origin.x + self.scroll_x.get());
        Some(utf16_index_of_byte(self.model.text(), index))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let focused = self.focus.is_focused(window);
        let font_size = px(self.font_size);
        let (display, color) = if self.model.is_empty() {
            (self.placeholder.as_ref(), palette.text_ghost)
        } else {
            (self.model.text(), palette.text_primary)
        };
        // 换行显示为空格，保持 UTF-8 字节偏移与文档一致。
        let display = SharedString::from(display.replace(['\r', '\n'], " "));
        if self
            .shaped
            .as_ref()
            .is_none_or(|(cached_color, line)| *cached_color != color || line.text != display)
        {
            let run = TextRun {
                len: display.len(),
                font: font("Inter"),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(display, font_size, &[run], None);
            self.shaped = Some((color, line));
        }
        let shaped = self.shaped.as_ref().map(|(_, line)| line.clone());
        let text = self.model.text();
        let selection = self.model.selection();
        let selection =
            byte_index_of_utf16(text, selection.start)..byte_index_of_utf16(text, selection.end);
        let caret = byte_index_of_utf16(text, self.model.caret());
        let marked = self.model.marked_range().map(|range| {
            byte_index_of_utf16(text, range.start)..byte_index_of_utf16(text, range.end)
        });
        let entity = cx.entity();
        let focus = self.focus.clone();
        let measured = self.bounds.clone();
        let scroll_x = self.scroll_x.clone();
        let empty = self.model.is_empty();
        let caret_x = shaped
            .as_ref()
            .map_or(px(0.0), |line| line.x_for_index(caret));
        let content_width = shaped
            .as_ref()
            .map_or(px(0.0), ShapedLine::width)
            .max(caret_x);
        div()
            .id("text-input")
            .relative()
            .w_full()
            .h(px(20.0))
            .overflow_hidden()
            .track_focus(&self.focus)
            .tab_index(0)
            .a11y(Role::TextInput, self.placeholder.clone())
            .aria_value(SharedString::from(text.to_owned()))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    if !this.model.has_marked()
                        && let Some(index) =
                            this.character_index_for_point(event.position, window, cx)
                    {
                        let anchor = if event.modifiers.shift {
                            this.model.anchor()
                        } else {
                            index
                        };
                        this.model.select(anchor, index);
                    }
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.handle_key(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                canvas(
                    move |bounds, _, _| {
                        measured.set(Some(bounds));
                        let usable_width = (bounds.size.width - px(1.5)).max(px(0.0));
                        let max_scroll = (content_width - usable_width).max(px(0.0));
                        let offset = if empty {
                            px(0.0)
                        } else if focused {
                            // 只滚到活动端刚好可见，给整个光标留出绘制宽度。
                            scroll_x
                                .get()
                                .clamp((caret_x - usable_width).max(px(0.0)), caret_x)
                        } else {
                            scroll_x.get()
                        }
                        .clamp(px(0.0), max_scroll);
                        scroll_x.set(offset);
                        offset
                    },
                    move |bounds, offset, window, cx| {
                        if let Some(line) = shaped {
                            let origin = bounds.origin - point(offset, px(0.0));
                            let mut paint =
                                |range: Range<usize>, y: Pixels, height: Pixels, color: Hsla| {
                                    let left = line.x_for_index(range.start);
                                    let right = line.x_for_index(range.end);
                                    let width = if range.is_empty() {
                                        px(1.5)
                                    } else {
                                        right - left
                                    };
                                    window.paint_quad(fill(
                                        Bounds::new(origin + point(left, y), size(width, height)),
                                        color,
                                    ));
                                };
                            if focused {
                                if !selection.is_empty() {
                                    paint(
                                        selection,
                                        px(0.0),
                                        bounds.size.height,
                                        palette.interaction_selection,
                                    );
                                }
                                if let Some(marked) = marked.filter(|range| !range.is_empty()) {
                                    paint(
                                        marked,
                                        bounds.size.height - px(2.0),
                                        px(1.0),
                                        palette.semantic_accent,
                                    );
                                }
                                paint(
                                    caret..caret,
                                    px(2.0),
                                    bounds.size.height - px(4.0),
                                    palette.text_primary,
                                );
                            }
                            let _ = line.paint(
                                origin,
                                bounds.size.height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                        if focused {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity),
                                cx,
                            );
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

/// 返回当前色板的输入占位色。
pub fn placeholder_color(palette: &Palette) -> Hsla {
    palette.text_ghost
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_selection_keeps_the_anchor_when_reversing() {
        let mut model = TextModel::with_text("abc");
        model.move_caret(MoveDir::Left, true, false);
        model.move_caret(MoveDir::Left, true, false);
        assert_eq!(model.platform_selection().range, 1..3);
        assert!(model.platform_selection().reversed);
        model.move_caret(MoveDir::Right, true, false);
        assert_eq!(model.selection(), 2..3);
        model.move_caret(MoveDir::Right, false, false);
        assert_eq!(model.selection(), 3..3);
        model.set_selection(1..1);
        model.move_caret(MoveDir::Left, true, false);
        model.move_caret(MoveDir::Right, true, false);
        model.move_caret(MoveDir::Right, true, false);
        assert_eq!(model.platform_selection().range, 1..2);
        assert!(!model.platform_selection().reversed);
        model.move_caret(MoveDir::Left, false, false);
        assert_eq!(model.selection(), 1..1);
    }

    #[gpui::test]
    fn placeholder_never_enters_the_edit_buffer(cx: &mut gpui::TestAppContext) {
        cx.set_platform_info(gpui::PlatformInfo {
            os: gpui::OperatingSystem::Windows,
            target: gpui::PlatformTarget::Native,
        });
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("过滤文件路径", cx));
        field.update_in(cx, |field, window, cx| field.focus.focus(window, cx));
        cx.run_until_parked();
        assert!(field.read_with(cx, |field, _| field.is_empty()));
        cx.simulate_input("中文.rs");
        assert_eq!(
            field.read_with(cx, |field, _| field.text().to_owned()),
            "中文.rs"
        );
        cx.simulate_keystrokes("ctrl-a backspace");
        assert!(field.read_with(cx, |field, _| field.is_empty()));
        cx.simulate_input("源文件");
        assert_eq!(
            field.read_with(cx, |field, _| field.text().to_owned()),
            "源文件"
        );
    }

    #[gpui::test]
    fn single_line_ime_uses_adjusted_utf16_and_window_coordinates(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;

        struct Host(gpui::Entity<TextField>);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .pl(px(90.0))
                    .pt(px(30.0))
                    .w(px(360.0))
                    .child(self.0.clone())
            }
        }

        let (host, cx) = cx.add_window_view(|_, cx| {
            Host(cx.new(|cx| {
                let mut field = TextField::new("占位", cx);
                field.model.set_text("😀Wi");
                field.model.move_caret(MoveDir::Left, true, false);
                field
            }))
        });
        cx.run_until_parked();
        let field = host.read_with(cx, |host, _| host.0.clone());
        field.update_in(cx, |field, window, cx| {
            let mut adjusted = None;
            assert_eq!(
                field
                    .text_for_range(1..2, &mut adjusted, window, cx)
                    .as_deref(),
                Some("😀")
            );
            assert_eq!(adjusted, Some(0..2));
            let selection = field
                .selected_text_range(false, window, cx)
                .expect("应返回平台选区");
            assert_eq!(selection.range, 3..4);
            assert!(selection.reversed);
            let bounds = field.bounds.get().expect("应已测量单行输入区");
            assert!(bounds.origin.x >= px(90.0));
            let start = field
                .bounds_for_range(0..0, bounds, window, cx)
                .expect("应定位行首");
            let next = field
                .bounds_for_range(2..2, bounds, window, cx)
                .expect("应定位代理对之后");
            assert_eq!(start.origin, bounds.origin);
            assert!(next.origin.x > start.origin.x);
            assert_eq!(
                field.character_index_for_point(start.origin, window, cx),
                Some(0)
            );
            assert_eq!(
                field.character_index_for_point(next.origin, window, cx),
                Some(2)
            );
        });
    }

    #[gpui::test]
    fn long_single_line_scrolls_to_typing_selection_and_ime_geometry(
        cx: &mut gpui::TestAppContext,
    ) {
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("占位", cx));
        cx.simulate_resize(size(px(118.0), px(80.0)));
        field.update_in(cx, |field, window, cx| field.focus.focus(window, cx));
        cx.simulate_input(&"中文😀Wi".repeat(18));
        let assert_geometry =
            |field: &mut TextField, window: &mut Window, cx: &mut Context<TextField>| {
                let bounds = field.bounds.get().expect("输入框已布局");
                let caret = field.model.caret();
                let candidate = field
                    .bounds_for_range(caret..caret, bounds, window, cx)
                    .expect("应返回候选框坐标");
                assert!(candidate.left() >= bounds.left());
                assert!(candidate.right() <= bounds.right());
                assert_eq!(
                    field.character_index_for_point(candidate.origin, window, cx),
                    Some(caret)
                );
            };
        let initial_scroll = field.read_with(cx, |field, _| field.scroll_x.get());
        assert!(initial_scroll > px(0.0));
        field.update_in(cx, assert_geometry);

        cx.simulate_input("继续输入");
        assert!(field.read_with(cx, |field, _| field.scroll_x.get()) > initial_scroll);
        cx.simulate_keystrokes("shift-home");
        assert_eq!(
            field.read_with(cx, |field, _| field.scroll_x.get()),
            px(0.0)
        );
        assert!(field.read_with(cx, |field, _| field.model.platform_selection().reversed));
        field.update_in(cx, assert_geometry);

        cx.simulate_keystrokes("end");
        field.update_in(cx, |field, window, cx| {
            field.replace_and_mark_text_in_range(None, "组合", None, window, cx);
        });
        cx.run_until_parked();
        field.update_in(cx, |field, window, cx| {
            assert_geometry(field, window, cx);
            let bounds = field.bounds.get().expect("输入框已布局");
            let marked = field.model.marked_range().expect("仍处于组合态");
            let candidate = field
                .bounds_for_range(marked, bounds, window, cx)
                .expect("应返回组合区间坐标");
            assert!(candidate.left() >= bounds.left());
            assert!(candidate.right() <= bounds.right());
            let clipped_range = field
                .bounds_for_range(0..0, bounds, window, cx)
                .expect("应提供可见区边缘坐标");
            assert_eq!(clipped_range.left(), bounds.left());
        });
    }

    #[gpui::test]
    fn single_line_shortcuts_use_the_platform_secondary_modifier(cx: &mut gpui::TestAppContext) {
        cx.set_platform_info(gpui::PlatformInfo {
            os: gpui::OperatingSystem::Mac,
            target: gpui::PlatformTarget::Native,
        });
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("占位", cx));
        let insert = |field: &mut TextField, window: &mut Window, cx: &mut Context<TextField>| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, "abc", window, cx);
        };
        field.update_in(cx, insert);
        cx.simulate_keystrokes("ctrl-a ctrl-z");
        field.read_with(cx, |field, _| {
            assert_eq!(field.text(), "abc");
            assert_eq!(field.model.selection(), 3..3);
        });
        cx.simulate_keystrokes("cmd-a");
        assert_eq!(
            field.read_with(cx, |field, _| field.model.selection()),
            0..3
        );
        cx.simulate_keystrokes("cmd-z");
        assert!(field.read_with(cx, |field, _| field.is_empty()));

        cx.set_platform_info(gpui::PlatformInfo {
            os: gpui::OperatingSystem::Windows,
            target: gpui::PlatformTarget::Native,
        });
        field.update_in(cx, insert);
        cx.simulate_keystrokes("ctrl-a");
        assert_eq!(
            field.read_with(cx, |field, _| field.model.selection()),
            0..3
        );
        cx.simulate_keystrokes("ctrl-z");
        assert!(field.read_with(cx, |field, _| field.is_empty()));
    }

    #[test]
    fn utf16_offsets_round_trip_for_cjk_and_emoji() {
        let text = "设置abc😀";
        assert_eq!(utf16_len(text), 7);
        assert_eq!(byte_index_of_utf16(text, 2), 6);
        assert_eq!(byte_index_of_utf16(text, 7), text.len());
        assert_eq!(utf16_index_of_byte(text, 10_000), 7);
    }

    #[test]
    fn typing_replaces_selection_and_moves_caret() {
        let mut model = TextModel::with_text("设置面板命令");
        model.set_selection(2..4);
        assert_eq!(model.text_for(2..4), "面板");
        model.replace(None, "主题");
        assert_eq!(model.text(), "设置主题命令");
        assert_eq!(model.selection(), 4..4);
    }

    #[test]
    fn ime_composition_marks_then_commits() {
        let mut model = TextModel::new();
        model.replace_and_mark(None, "shezhi", None);
        assert!(model.has_marked());
        assert!(!model.can_submit());
        model.replace_and_mark(Some(0..6), "设置", Some(2..2));
        assert_eq!(model.text(), "设置");
        assert!(model.unmark());
        assert!(model.can_submit());
        assert!(!model.unmark());
    }

    #[test]
    fn backspace_and_delete_respect_code_points() {
        let mut model = TextModel::with_text("设置😀");
        assert!(model.backspace());
        assert_eq!(model.text(), "设置");
        model.set_selection(0..0);
        assert!(model.delete_forward());
        assert_eq!(model.text(), "置");
        model.clear();
        assert!(!model.backspace());
        assert!(!model.delete_forward());
    }

    #[test]
    fn undo_and_redo_walk_real_edits_only() {
        let mut model = TextModel::new();
        model.set_text("草稿");
        model.insert("一");
        model.insert("二");
        assert_eq!(model.text(), "草稿一二");
        assert!(model.undo());
        assert_eq!(model.text(), "草稿一");
        assert!(model.undo());
        assert_eq!(model.text(), "草稿");
        assert!(!model.undo(), "set_text 不进入撤销栈");
        assert!(model.redo());
        assert_eq!(model.text(), "草稿一");
    }

    #[test]
    fn line_relative_home_and_end() {
        let mut model = TextModel::with_text("第一行\n第二行");
        assert_eq!(model.line_count(), 2);
        model.set_selection(5..5);
        model.move_caret(MoveDir::Home, false, true);
        assert_eq!(model.selection(), 4..4);
        model.move_caret(MoveDir::End, false, true);
        assert_eq!(model.selection(), 7..7);
        model.move_caret(MoveDir::Home, false, false);
        assert_eq!(model.selection(), 0..0);
    }

    #[test]
    fn shift_selection_extends_from_anchor() {
        let mut model = TextModel::with_text("abc");
        model.set_selection(0..0);
        model.move_caret(MoveDir::Right, true, false);
        assert_eq!(model.selection(), 0..1);
        model.move_caret(MoveDir::End, true, false);
        assert_eq!(model.selection(), 0..3);
        model.move_caret(MoveDir::Left, false, false);
        assert_eq!(model.selection(), 0..0);
    }
}
