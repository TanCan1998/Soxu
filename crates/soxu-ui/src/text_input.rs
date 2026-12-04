//! 单行输入原语：UTF-16 选区、撤销重做、IME 组合护栏与只上报真实编辑的事件。

use std::ops::Range;

use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, Hsla, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Render,
    SharedString, Styled, TextRun, UTF16Selection, Window, canvas, div, fill, font, point,
    prelude::*, px, size,
};

use crate::theme::{Palette, state};

/// 单行输入事件：组合期绝不派发 `Submitted` / `Cancelled`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    Changed,
    Submitted,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveDir {
    Left,
    Right,
    Home,
    End,
}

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

pub fn utf16_index_of_byte(text: &str, byte_index: usize) -> usize {
    text.get(..text.floor_char_boundary(byte_index.min(text.len())))
        .map_or(0, utf16_len)
}

const UNDO_LIMIT: usize = 200;

/// 文本状态机：偏移全部为 UTF-16 码元，可直接与平台回调对齐。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextModel {
    content: String,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
    undo: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
}

impl TextModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_text(text: impl Into<String>) -> Self {
        let content = text.into();
        let end = utf16_len(&content);
        Self {
            content,
            selection: end..end,
            ..Self::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    pub fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub fn has_marked(&self) -> bool {
        self.marked.is_some()
    }

    /// 组合期禁止提交或取消（IME Guard）。
    pub fn can_submit(&self) -> bool {
        !self.has_marked()
    }

    pub fn set_selection(&mut self, range: Range<usize>) {
        let len = utf16_len(&self.content);
        let start = range.start.min(len);
        let end = range.end.min(len).max(start);
        self.selection = start..end;
        self.marked = None;
    }

    pub fn select_all(&mut self) {
        self.selection = 0..utf16_len(&self.content);
        self.marked = None;
    }

    pub fn text_for(&self, range: Range<usize>) -> String {
        let len = utf16_len(&self.content);
        let start = byte_index_of_utf16(&self.content, range.start.min(len));
        let end = byte_index_of_utf16(&self.content, range.end.min(len).max(range.start.min(len)));
        self.content.get(start..end).unwrap_or_default().to_owned()
    }

    /// 整段替换（`set_value` 语义）：不进入撤销栈，也不代表用户编辑。
    pub fn set_text(&mut self, text: &str) {
        self.content = text.to_owned();
        let end = utf16_len(text);
        self.selection = end..end;
        self.marked = None;
        self.undo.clear();
        self.redo.clear();
    }

    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        let target = range
            .or_else(|| self.marked_range())
            .unwrap_or_else(|| self.selection.clone());
        if !self.has_marked() {
            self.snapshot();
        }
        self.splice(target, text);
        self.marked = None;
    }

    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let target = range
            .or_else(|| self.marked_range())
            .unwrap_or_else(|| self.selection.clone());
        let start = utf16_index_of_byte(
            &self.content,
            byte_index_of_utf16(&self.content, target.start),
        );
        if !self.has_marked() {
            self.snapshot();
        }
        self.splice(target, text);
        let inserted = utf16_len(text);
        self.marked = Some(start..start + inserted);
        self.selection = match selected {
            Some(inner) => {
                let inner_start = start + inner.start.min(inserted);
                let inner_end = start + inner.end.min(inserted).max(inner.start.min(inserted));
                inner_start..inner_end
            }
            None => start + inserted..start + inserted,
        };
    }

    pub fn unmark(&mut self) -> bool {
        self.marked.take().is_some()
    }

    pub fn insert(&mut self, text: &str) {
        let selection = self.selection.clone();
        self.snapshot();
        self.splice(selection, text);
        self.marked = None;
    }

    pub fn backspace(&mut self) -> bool {
        if self.selection.start != self.selection.end {
            let selection = self.selection.clone();
            self.snapshot();
            self.splice(selection, "");
            self.marked = None;
            return true;
        }
        let cursor = self.selection.start;
        if cursor == 0 {
            return false;
        }
        let previous = previous_boundary(&self.content, cursor);
        self.snapshot();
        self.splice(previous..cursor, "");
        self.marked = None;
        true
    }

    pub fn delete_forward(&mut self) -> bool {
        if self.selection.start != self.selection.end {
            let selection = self.selection.clone();
            self.snapshot();
            self.splice(selection, "");
            self.marked = None;
            return true;
        }
        let cursor = self.selection.start;
        let next = next_boundary(&self.content, cursor);
        if next == cursor {
            return false;
        }
        self.snapshot();
        self.splice(cursor..next, "");
        self.marked = None;
        true
    }

    /// 光标/选区移动；`line` 为真时 Home/End 落在当前行首尾。
    pub fn move_caret(&mut self, dir: MoveDir, extend: bool, line: bool) {
        let anchor = if extend {
            self.selection.start
        } else {
            self.selection.end
        };
        let target = match dir {
            MoveDir::Left => {
                if self.selection.start != self.selection.end && !extend {
                    self.selection = self.selection.start..self.selection.start;
                    self.marked = None;
                    return;
                }
                previous_boundary(&self.content, self.selection.end)
            }
            MoveDir::Right => {
                if self.selection.start != self.selection.end && !extend {
                    self.selection = self.selection.end..self.selection.end;
                    self.marked = None;
                    return;
                }
                next_boundary(&self.content, self.selection.end)
            }
            MoveDir::Home => {
                if line {
                    self.line_bounds(self.selection.end).0
                } else {
                    0
                }
            }
            MoveDir::End => {
                if line {
                    self.line_bounds(self.selection.end).1
                } else {
                    utf16_len(&self.content)
                }
            }
        };
        self.marked = None;
        self.selection = if extend {
            anchor.min(target)..anchor.max(target)
        } else {
            target..target
        };
    }

    fn line_bounds(&self, cursor: usize) -> (usize, usize) {
        let byte = byte_index_of_utf16(&self.content, cursor);
        let start = self.content[..byte]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        let end = self.content[byte..]
            .find('\n')
            .map_or(self.content.len(), |offset| byte + offset);
        (
            utf16_index_of_byte(&self.content, start),
            utf16_index_of_byte(&self.content, end),
        )
    }

    pub fn clear(&mut self) {
        self.snapshot();
        self.content.clear();
        self.selection = 0..0;
        self.marked = None;
    }

    /// 行数（至少 1），用于自动增高计算。
    pub fn line_count(&self) -> usize {
        self.content.split('\n').count()
    }

    fn snapshot(&mut self) {
        self.undo
            .push((self.content.clone(), self.selection.clone()));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some((text, selection)) = self.undo.pop() else {
            return false;
        };
        self.redo.push((
            std::mem::replace(&mut self.content, text),
            self.selection.clone(),
        ));
        self.selection = selection;
        self.marked = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((text, selection)) = self.redo.pop() else {
            return false;
        };
        self.undo.push((
            std::mem::replace(&mut self.content, text),
            self.selection.clone(),
        ));
        self.selection = selection;
        self.marked = None;
        true
    }

    fn splice(&mut self, range: Range<usize>, text: &str) {
        let len = utf16_len(&self.content);
        let start = range.start.min(len);
        let end = range.end.min(len).max(start);
        let start_byte = byte_index_of_utf16(&self.content, start);
        let end_byte = byte_index_of_utf16(&self.content, end);
        self.content.replace_range(start_byte..end_byte, text);
        let caret = utf16_index_of_byte(&self.content, start_byte) + utf16_len(text);
        self.selection = caret..caret;
    }
}

fn previous_boundary(text: &str, cursor: usize) -> usize {
    if cursor == 0 {
        return 0;
    }
    let byte = byte_index_of_utf16(text, cursor);
    utf16_index_of_byte(
        text,
        text[..byte]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index),
    )
}

fn next_boundary(text: &str, cursor: usize) -> usize {
    let len = utf16_len(text);
    if cursor >= len {
        return len;
    }
    let byte = byte_index_of_utf16(text, cursor);
    utf16_index_of_byte(
        text,
        text[byte..]
            .char_indices()
            .nth(1)
            .map_or(text.len(), |(index, _)| byte + index),
    )
}

/// 单行输入实体：组合期 `Enter` / `Esc` 被吞掉且不派发事件。
pub struct TextField {
    model: TextModel,
    placeholder: SharedString,
    focus: FocusHandle,
    font_size: f32,
}

impl EventEmitter<TextInputEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            model: TextModel::new(),
            placeholder: placeholder.into(),
            focus: cx.focus_handle(),
            font_size: crate::theme::tokens::typography::TEXT_BODY_PX,
        }
    }

    pub fn model(&self) -> &TextModel {
        &self.model
    }

    pub fn text(&self) -> &str {
        self.model.text()
    }

    pub fn is_composing(&self) -> bool {
        self.model.has_marked()
    }

    pub fn is_empty(&self) -> bool {
        self.model.is_empty()
    }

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
        let modified = keystroke.modifiers.platform || keystroke.modifiers.control;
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
        let len = utf16_len(self.model.text());
        let clamped = range.start.min(len)..range.end.min(len).max(range.start.min(len));
        *adjusted_range = Some(clamped.clone());
        Some(self.model.text_for(clamped))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.model.selection(),
            reversed: false,
        })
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
        let prefix = self.model.text_for(0..range_utf16.start);
        let approx = element_bounds.origin.x + px(prefix.chars().count() as f32 * 7.0);
        Some(Bounds::new(
            point(approx, element_bounds.origin.y),
            size(px(1.0), element_bounds.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let approx = (point.x.max(px(0.0)) / px(7.0)).round() as usize;
        let text = self.model.text();
        for (counted, (byte, _)) in text.char_indices().enumerate() {
            if counted >= approx {
                return Some(utf16_index_of_byte(text, byte));
            }
        }
        Some(utf16_len(text))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let focused = self.focus.is_focused(window);
        let composing = self.model.has_marked();
        let text: SharedString = if self.model.is_empty() {
            self.placeholder.clone()
        } else {
            SharedString::from(self.model.text().to_owned())
        };
        let color = if self.model.is_empty() {
            palette.text_ghost
        } else {
            palette.text_primary
        };
        let family = crate::theme::tokens::typography::FONT_SANS;
        let font_size = px(self.font_size);
        let run = |len: usize, color: Hsla| TextRun {
            len,
            font: font(family),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let caret_x = if focused {
            let prefix = self.model.text_for(0..self.model.selection().end);
            let shaped = window.text_system().shape_line(
                SharedString::from(prefix.clone()),
                font_size,
                &[run(prefix.len(), color)],
                None,
            );
            shaped.width()
        } else {
            px(0.0)
        };
        let composing_width = if composing {
            let marked = self.model.marked_range().unwrap_or(0..0);
            let prefix = self.model.text_for(0..marked.end);
            window
                .text_system()
                .shape_line(
                    SharedString::from(prefix.clone()),
                    font_size,
                    &[run(prefix.len(), color)],
                    None,
                )
                .width()
        } else {
            px(0.0)
        };
        let caret_color = palette.text_primary;
        let composing_color = palette.semantic_accent;
        let entity = cx.entity().clone();
        let focus = self.focus.clone();

        div()
            .relative()
            .w_full()
            .h(px(20.0))
            .flex()
            .items_center()
            .font_family(family)
            .text_size(font_size)
            .text_color(color)
            .track_focus(&self.focus)
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus.focus(window, cx);
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.handle_key(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(div().child(text))
            .when(focused, |this| {
                this.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.origin.x + caret_x, bounds.origin.y + px(2.0)),
                                    size(px(1.5), px(16.0)),
                                ),
                                caret_color,
                            ));
                            if composing {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(bounds.origin.x, bounds.origin.y + px(18.0)),
                                        size(composing_width, px(1.0)),
                                    ),
                                    composing_color,
                                ));
                            }
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity.clone()),
                                cx,
                            );
                        },
                    )
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full(),
                )
            })
    }
}

pub fn placeholder_color(palette: &Palette) -> Hsla {
    palette.text_ghost
}

#[cfg(test)]
mod tests {
    use super::*;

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
