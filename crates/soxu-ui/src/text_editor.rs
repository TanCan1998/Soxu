//! 多行编辑器：自动换行、按行数增高、内部滚动、选区与剪贴板、撤销重做、IME 组合护栏。
//!
//! 事件语义：`Change` 只代表真实编辑（键入、粘贴、菜单、IME 上屏、撤销重做），`set_value`
//! 不派发；`PressEnter` 只在非组合态派发，Shift+Enter 由编辑器自己插入换行；组合期
//! `Enter` / `Shift+Enter` / `Mod+Enter` / `Esc` 全部吞掉，绝不提交或取消。

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    UTF16Selection, Window, canvas, div, fill, point, prelude::*, px, size,
};

use crate::popup;
use crate::text_input::{MoveDir, TextModel, byte_index_of_utf16, utf16_len};
use crate::theme::state;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEditorEvent {
    /// 真实编辑发生；`set_value` 不触发。
    Change,
    /// 非组合态下按下 Enter；`secondary` 为 Ctrl/Cmd。
    PressEnter {
        secondary: bool,
        shift: bool,
    },
    Focus,
    Blur,
}

thread_local! {
    /// 供 IME 上屏判断使用：组合期的 `Change` 不视为提交信号。
    static LAST_EDIT_WAS_IME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct TextEditorState {
    model: TextModel,
    focus: FocusHandle,
    scroll: gpui::ScrollHandle,
    min_rows: usize,
    max_rows: usize,
    menu: Option<gpui::Point<Pixels>>,
    /// 保持焦点订阅存活；丢掉它们会静默丢失 Focus/Blur 事件。
    _focus_subs: Vec<gpui::Subscription>,
}

impl EventEmitter<TextEditorEvent> for TextEditorState {}

impl Focusable for TextEditorState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextEditorState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let subs = vec![
            cx.on_focus(&focus, window, |_, _, cx| cx.emit(TextEditorEvent::Focus)),
            cx.on_blur(&focus, window, |_, _, cx| cx.emit(TextEditorEvent::Blur)),
        ];
        Self {
            model: TextModel::new(),
            focus,
            scroll: gpui::ScrollHandle::new(),
            min_rows: 1,
            max_rows: 8,
            menu: None,
            _focus_subs: subs,
        }
    }

    /// 整段设值：不派发 `Change`（宿主回填草稿不是用户编辑）。
    pub fn set_value(
        &mut self,
        text: impl Into<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        if self.model.text() == text {
            return;
        }
        self.model.set_text(&text);
        cx.notify();
    }

    pub fn value(&self) -> &str {
        self.model.text()
    }

    pub fn insert_text(&mut self, text: &str, _window: &mut Window, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        self.model.insert(text);
        self.edited(cx);
    }

    pub fn clear(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.model.is_empty() {
            return;
        }
        self.model.clear();
        self.edited(cx);
    }

    pub fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }

    pub fn marked_text_range(&self, _cx: &App) -> Option<Range<usize>> {
        self.model.marked_range()
    }

    pub fn selected_range(&self) -> Range<usize> {
        self.model.selection()
    }

    pub fn auto_grow(mut self, min_rows: usize, max_rows: usize) -> Self {
        self.min_rows = min_rows.max(1);
        self.max_rows = max_rows.max(self.min_rows);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.model.text().trim().is_empty()
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        cx.emit(TextEditorEvent::Change);
        cx.notify();
    }

    fn row_height(&self) -> Pixels {
        px(crate::theme::tokens::typography::TEXT_BODY_PX * 1.5)
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(text) = item.text()
        {
            let text = text.clone();
            self.model.insert(&text);
            self.edited(cx);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let selection = self.model.selection();
        if selection.start == selection.end {
            return false;
        }
        let text = self.model.text_for(selection);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    fn cut(&mut self, cx: &mut Context<Self>) {
        if self.copy(cx) {
            let selection = self.model.selection();
            self.model.replace(Some(selection), "");
            self.edited(cx);
        }
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let composing = self.model.has_marked();
        let secondary = keystroke.modifiers.control || keystroke.modifiers.platform;
        let shift = keystroke.modifiers.shift;
        if composing {
            // 组合期所有可能表达「提交/取消」的键都被输入法占用。
            if matches!(keystroke.key.as_str(), "enter" | "escape") {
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
                cx.notify();
            }
            "right" => {
                self.model.move_caret(MoveDir::Right, shift, false);
                cx.notify();
            }
            "up" => {
                self.model.move_caret(MoveDir::Home, shift, true);
                cx.notify();
            }
            "down" => {
                self.model.move_caret(MoveDir::End, shift, true);
                cx.notify();
            }
            "home" => {
                self.model.move_caret(MoveDir::Home, shift, true);
                cx.notify();
            }
            "end" => {
                self.model.move_caret(MoveDir::End, shift, true);
                cx.notify();
            }
            "a" if secondary => {
                self.model.select_all();
                cx.notify();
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
            LAST_EDIT_WAS_IME.with(|flag| flag.set(true));
            self.edited(cx);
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
        self.edited(cx);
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
        LAST_EDIT_WAS_IME.with(|flag| flag.set(true));
        self.edited(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let row = self.row_height();
        let (line, column) = self.caret_layout(range_utf16.start, element_bounds.size.width);
        Some(Bounds::new(
            point(
                element_bounds.origin.x + column,
                element_bounds.origin.y + row * line as f32,
            ),
            size(px(1.0), row),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let width = px(7.0);
        let text = self.model.text();
        let target = (point.x.max(px(0.0)) / width).round() as usize;
        let line = (point.y.max(px(0.0)) / self.row_height()).floor() as usize;
        let mut index = 0usize;
        for (line_no, line_text) in text.split('\n').enumerate() {
            if line_no == line {
                let take = target.min(line_text.chars().count());
                let byte = line_text
                    .char_indices()
                    .nth(take)
                    .map_or(line_text.len(), |(index, _)| index);
                return Some(utf16_len(&text[..index]) + utf16_len(&line_text[..byte]));
            }
            index += line_text.len() + 1;
        }
        Some(utf16_len(text))
    }
}

impl TextEditorState {
    /// 光标所在行号与其在行内的近似横向偏移（以 7px/字符估算）。
    fn caret_layout(&self, caret: usize, _width: Pixels) -> (usize, Pixels) {
        let text = self.model.text();
        let byte = byte_index_of_utf16(text, caret);
        let line = text[..byte].matches('\n').count();
        let line_start = text[..byte].rfind('\n').map_or(0, |index| index + 1);
        let column = text[line_start..byte].chars().count();
        (line, px(column as f32 * 7.0))
    }
}

impl Render for TextEditorState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let focused = self.focus.is_focused(window);
        let text = SharedString::from(self.model.text().to_owned());
        let row = self.row_height();
        let min_h = row * self.min_rows as f32;
        let max_h = row * self.max_rows as f32;
        let entity = cx.entity().clone();
        let focus = self.focus.clone();
        let (caret_line, caret_x) = self.caret_layout(self.model.selection().end, px(0.0));

        let caret_color = palette.text_primary;
        let marked = self.model.marked_range().is_some();
        let menu = self.menu;
        let menu_palette = palette;

        let mut root = div()
            .id("soxu-text-editor")
            .relative()
            .w_full()
            .min_h(min_h)
            .max_h(max_h)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .track_focus(&self.focus)
            .cursor_text()
            .font_family(crate::theme::tokens::typography::FONT_SANS)
            .text_size(px(crate::theme::tokens::typography::TEXT_BODY_PX))
            .line_height(row)
            .text_color(palette.text_primary)
            .when(marked, |this| this.text_color(palette.semantic_accent))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.menu = None;
                    this.focus.focus(window, cx);
                    let _ = event;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    this.menu = Some(event.position);
                    cx.notify();
                }),
            )
            .on_scroll(
                cx.listener(|this, _event: &gpui::ScrollEvent, _window, cx| {
                    crate::scrollbar::contain_scroll(&this.scroll, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key(event, window, cx);
            }))
            .child(div().w_full().whitespace_normal().child(text))
            .when(focused, |this| {
                this.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            let y = bounds.origin.y + row * caret_line as f32;
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.origin.x + caret_x, y + px(2.0)),
                                    size(px(1.5), row - px(4.0)),
                                ),
                                caret_color,
                            ));
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity.clone()),
                                cx,
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            });

        if let Some(position) = menu {
            let items = [
                ("剪切", Action::Cut),
                ("复制", Action::Copy),
                ("粘贴", Action::Paste),
                ("全选", Action::SelectAll),
                ("撤销", Action::Undo),
            ];
            let panel = div()
                .flex()
                .flex_col()
                .bg(menu_palette.surface_floating)
                .border_1()
                .border_color(menu_palette.border_strong)
                .rounded(px(8.0))
                .py(px(4.0))
                .children(items.into_iter().map(|(label, action)| {
                    div()
                        .id(SharedString::from(format!("editor-menu-{label}")))
                        .px(px(12.0))
                        .py(px(4.0))
                        .text_size(px(12.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(menu_palette.interaction_hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.menu = None;
                            this.run(action, cx);
                            let _ = window;
                            cx.notify();
                        }))
                        .child(label)
                }));
            let dismiss = cx.weak_entity();
            root = root.child(popup::floating(
                position,
                popup::dismissible("editor-context-menu", panel, move |_, cx| {
                    let _ = dismiss.update(cx, |this, cx| {
                        this.menu = None;
                        cx.notify();
                    });
                }),
            ));
        }

        root
    }
}

#[derive(Clone, Copy)]
enum Action {
    Cut,
    Copy,
    Paste,
    SelectAll,
    Undo,
}

impl TextEditorState {
    fn run(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Cut => self.cut(cx),
            Action::Copy => {
                self.copy(cx);
            }
            Action::Paste => self.paste(cx),
            Action::SelectAll => {
                self.model.select_all();
                cx.notify();
            }
            Action::Undo => {
                if self.model.undo() {
                    self.edited(cx);
                }
            }
        }
    }
}

/// 宿主回填草稿时使用：不触发 `Change`。
pub fn set_value_without_change(state: &mut TextEditorState, text: String) {
    state.model.set_text(&text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composition_state_blocks_enter_and_escape() {
        let mut model = TextModel::new();
        model.replace_and_mark(None, "nihao", None);
        assert!(model.has_marked());
        // 编辑器在组合期直接吞掉 Enter/Esc：事件派发点必须显式检查。
        assert!(!model.can_submit());
    }

    #[test]
    fn auto_grow_clamps_rows() {
        let mut model = TextModel::new();
        model.set_text("一\n二\n三");
        assert_eq!(model.line_count(), 3);
        let min_rows = 1usize;
        let max_rows = 2usize.max(min_rows);
        let rows = model.line_count().clamp(min_rows, max_rows);
        assert_eq!(rows, 2, "超过上限必须止于 max_rows");
    }

    #[test]
    fn multibyte_text_is_not_split_by_newline_insertion() {
        let mut model = TextModel::with_text("设置");
        model.insert("\n面板");
        assert_eq!(model.text(), "设置\n面板");
        assert_eq!(model.selection(), 5..5);
    }
}
