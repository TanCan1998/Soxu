//! 键盘分发与平台输入接口：组合期吞键、剪贴板快捷键、IME 选区与命中测试。

use std::ops::Range;

use gpui::{
    Bounds, Context, EntityInputHandler, KeyDownEvent, Pixels, UTF16Selection, Window, px, size,
};

use super::{TextEditorEvent, TextEditorState};
use crate::text_input::{MoveDir, byte_index_of_utf16, utf16_index_of_byte};

impl TextEditorState {
    pub(crate) fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let composing = self.model.has_marked();
        let secondary = keystroke.modifiers.secondary(cx);
        let shift = keystroke.modifiers.shift;
        if composing {
            // 输入法先处理按键。应用若仍收到 Tab，不能让 GPUI 把它作为文本写进组合区。
            if matches!(keystroke.key.as_str(), "enter" | "escape" | "tab") {
                cx.stop_propagation();
            }
            return;
        }
        match keystroke.key.as_str() {
            "enter" => {
                cx.stop_propagation();
                if shift && !secondary {
                    self.model.insert("\n");
                    self.edited(cx);
                } else {
                    cx.emit(TextEditorEvent::PressEnter { secondary, shift });
                }
                let _ = window;
            }
            "escape" => {
                self.menu = None;
                cx.notify();
            }
            "backspace" => {
                if self.model.backspace() {
                    self.edited(cx);
                }
                cx.stop_propagation();
            }
            "delete" => {
                if self.model.delete_forward() {
                    self.edited(cx);
                }
                cx.stop_propagation();
            }
            "left" => {
                self.model.move_caret(MoveDir::Left, shift, false);
                self.caret_changed(cx);
            }
            "right" => {
                self.model.move_caret(MoveDir::Right, shift, false);
                self.caret_changed(cx);
            }
            "up" | "down" => {
                if let Some(layout) = &self.layout {
                    let caret = byte_index_of_utf16(self.value(), self.model.caret());
                    let mut position = layout.position(caret);
                    if keystroke.key == "up" {
                        position.y -= self.row_height();
                    } else {
                        position.y += self.row_height();
                    }
                    let target = utf16_index_of_byte(self.value(), layout.index(position));
                    self.select_to(target, shift.then_some(self.model.anchor()));
                    self.caret_changed(cx);
                }
            }
            "home" => {
                self.model.move_caret(MoveDir::Home, shift, true);
                self.caret_changed(cx);
            }
            "end" => {
                self.model.move_caret(MoveDir::End, shift, true);
                self.caret_changed(cx);
            }
            "a" if secondary => {
                self.model.select_all();
                self.caret_changed(cx);
            }
            "c" if secondary => {
                self.copy(cx);
            }
            "x" if secondary => self.cut(cx),
            "v" if secondary => self.paste(cx),
            "z" if secondary => {
                let changed = if shift {
                    self.model.redo()
                } else {
                    self.model.undo()
                };
                if changed {
                    self.edited(cx);
                }
            }
            _ => {}
        }
    }
}

impl EntityInputHandler for TextEditorState {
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
            let changed = self
                .composition_start
                .take()
                .is_some_and(|previous| previous != self.value());
            if changed {
                self.edited(cx);
            } else {
                cx.notify();
            }
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self
            .composition_start
            .take()
            .unwrap_or_else(|| self.value().to_owned());
        self.model
            .replace(range.or_else(|| self.model.marked_range()), text);
        window.notify_text_input_changed(&self.focus);
        if previous != self.value() {
            self.edited(cx);
        } else {
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composition_start.is_none() {
            self.composition_start = Some(self.value().to_owned());
        }
        self.model.replace_and_mark(
            range.or_else(|| self.model.marked_range()),
            new_text,
            new_selected_range,
        );
        window.notify_text_input_changed(&self.focus);
        self.caret_changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let position = self.caret_position(range_utf16.start);
        Some(Bounds::new(
            element_bounds.origin + position,
            size(px(1.0), self.row_height()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.index_at(point))
    }
}

impl TextEditorState {
    pub(crate) fn caret_position(&self, offset: usize) -> gpui::Point<Pixels> {
        self.layout
            .as_ref()
            .map_or_else(gpui::Point::default, |layout| {
                layout.position(byte_index_of_utf16(self.value(), offset))
            })
    }

    pub(crate) fn index_at(&self, position: gpui::Point<Pixels>) -> usize {
        if let (Some(bounds), Some(layout)) = (self.text_bounds.get(), &self.layout) {
            return utf16_index_of_byte(self.value(), layout.index(position - bounds.origin));
        }
        0
    }

    pub(crate) fn select_to(&mut self, target: usize, anchor: Option<usize>) {
        let anchor = anchor.unwrap_or(target);
        self.model
            .set_selection(anchor.min(target)..anchor.max(target));
    }
}
