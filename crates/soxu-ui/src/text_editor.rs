//! 多行编辑器：自动换行、按行数增高、内部滚动、选区与剪贴板、撤销重做、IME 组合护栏。
//!
//! 事件语义：`Change` 只代表真实编辑（键入、粘贴、菜单、IME 上屏、撤销重做），`set_value`
//! 不派发；`PressEnter` 只在非组合态派发，Shift+Enter 由编辑器自己插入换行；组合期
//! `Enter` / `Shift+Enter` / `Mod+Enter` / `Esc` 全部吞掉，绝不提交或取消。

/// 光标竖线宽度（亚像素宽度保证高 DPI 下不断线）。
const CARET_WIDTH_PX: f32 = 1.5;

mod layout;

use std::{cell::Cell, ops::Range, rc::Rc};

use layout::Layout;

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Pixels, Render, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, UTF16Selection, Window, canvas, div, fill, point, px, size,
};

use crate::popup;
use crate::text_input::{MoveDir, TextModel, byte_index_of_utf16, utf16_index_of_byte};
use crate::theme::state;

/// 多行编辑器发出的编辑、按键及焦点事件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEditorEvent {
    /// 真实编辑发生；`set_value` 不触发。
    Change,
    /// 非组合态下按下 Enter；`secondary` 为 Ctrl/Cmd。
    PressEnter {
        /// 是否按下当前平台的主快捷键修饰键。
        secondary: bool,
        /// 是否同时按下 Shift。
        shift: bool,
    },
    /// 焦点进入编辑器。
    Focus,
    /// 焦点离开编辑器。
    Blur,
}

/// 轻量视图壳。输入内容、滚动与焦点均保存在跨帧的 `TextEditorState` 实体中。
#[derive(gpui::IntoElement)]
pub struct TextEditor {
    id: gpui::ElementId,
    state: Entity<TextEditorState>,
}

impl TextEditor {
    /// 挂载既有编辑器实体；同一父容器下的 id 必须唯一。
    pub fn new(id: impl Into<gpui::ElementId>, state: &Entity<TextEditorState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
        }
    }
}

impl RenderOnce for TextEditor {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().id(self.id).min_w_0().w_full().child(self.state)
    }
}

/// 多行编辑状态、IME 平台输入处理和原生 GPUI 渲染。
pub struct TextEditorState {
    model: TextModel,
    placeholder: SharedString,
    focus: FocusHandle,
    scroll: gpui::ScrollHandle,
    min_rows: usize,
    max_rows: usize,
    menu: Option<gpui::Point<Pixels>>,
    layout: Option<Rc<Layout>>,
    width: Pixels,
    text_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    drag_anchor: Option<usize>,
    reveal_caret: bool,
    composition_start: Option<String>,
    bar: Rc<crate::scrollbar::ScrollbarState>,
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
    /// 创建编辑状态与随窗口管理的焦点订阅。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let subs = vec![
            cx.on_focus(&focus, window, |this, _, cx| {
                cx.emit(TextEditorEvent::Focus);
                this.caret_changed(cx);
            }),
            cx.on_blur(&focus, window, |this, _, cx| {
                this.drag_anchor = None;
                this.menu = None;
                cx.emit(TextEditorEvent::Blur);
                cx.notify();
            }),
        ];
        Self {
            model: TextModel::new(),
            placeholder: SharedString::default(),
            focus,
            scroll: gpui::ScrollHandle::new(),
            min_rows: 1,
            max_rows: 8,
            menu: None,
            layout: None,
            width: px(0.0),
            text_bounds: Rc::default(),
            drag_anchor: None,
            reveal_caret: true,
            composition_start: None,
            bar: crate::scrollbar::ScrollbarState::new(),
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
        self.composition_start = None;
        self.caret_changed(cx);
    }

    /// 返回编辑器内容。空文档的占位文案不属于内容。
    pub fn value(&self) -> &str {
        self.model.text()
    }

    /// 在当前选区插入文本并派发编辑事件。
    pub fn insert_text(&mut self, text: &str, _window: &mut Window, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        self.model.insert(text);
        self.edited(cx);
    }

    /// 清空文档并派发编辑事件。
    pub fn clear(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.model.is_empty() {
            return;
        }
        self.model.clear();
        self.edited(cx);
    }

    /// 返回可用于聚焦编辑区的稳定句柄。
    pub fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }

    /// 以 UTF-16 偏移返回当前 IME 预编辑区间。
    pub fn marked_text_range(&self, _cx: &App) -> Option<Range<usize>> {
        self.model.marked_range()
    }

    /// 以 UTF-16 偏移返回排序后的选区范围。
    pub fn selected_range(&self) -> Range<usize> {
        self.model.selection()
    }

    /// 空文档的提示文案，不进入实际文本、选区或撤销历史。
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// 设置可见行数范围，超出上限后在编辑区内滚动。
    pub fn auto_grow(mut self, min_rows: usize, max_rows: usize) -> Self {
        self.min_rows = min_rows.max(1);
        self.max_rows = max_rows.max(self.min_rows);
        self
    }

    /// 判断文档是否为空或只含空白。
    pub fn is_empty(&self) -> bool {
        self.model.text().trim().is_empty()
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        cx.emit(TextEditorEvent::Change);
        self.caret_changed(cx);
    }

    fn caret_changed(&mut self, cx: &mut Context<Self>) {
        self.reveal_caret = true;
        cx.notify();
    }

    fn ensure_cursor_visible(&self, y: Pixels, row: Pixels, height: Pixels, viewport: Pixels) {
        let offset = self.scroll.offset();
        let max = (height - viewport).max(px(0.0));
        let top = (-offset.y).clamp(px(0.0), max);
        let visible_top = if y < top {
            y
        } else {
            top.max(y + row - viewport)
        };
        self.scroll
            .set_offset(point(offset.x, -visible_top.clamp(px(0.0), max)));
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
    fn caret_position(&self, offset: usize) -> gpui::Point<Pixels> {
        self.layout
            .as_ref()
            .map_or_else(gpui::Point::default, |layout| {
                layout.position(byte_index_of_utf16(self.value(), offset))
            })
    }

    fn index_at(&self, position: gpui::Point<Pixels>) -> usize {
        if let (Some(bounds), Some(layout)) = (self.text_bounds.get(), &self.layout) {
            return utf16_index_of_byte(self.value(), layout.index(position - bounds.origin));
        }
        0
    }

    fn select_to(&mut self, target: usize, anchor: Option<usize>) {
        let anchor = anchor.unwrap_or(target);
        self.model
            .set_selection(anchor.min(target)..anchor.max(target));
    }
}

impl Render for TextEditorState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let focused = self.focus.is_focused(window);
        let empty = self.model.is_empty();
        let text = if empty {
            self.placeholder.clone()
        } else {
            SharedString::from(self.model.text().to_owned())
        };
        let row = self.row_height();
        let width = if self.width > px(0.0) {
            self.width
        } else {
            window.viewport_size().width.max(px(1.0))
        };
        // 空内容占位文案提高一档对比度（text_ghost 仅保留给禁用态）。
        let color = if empty {
            palette.text_tertiary
        } else {
            palette.text_primary
        };
        let layout =
            if let Some(cached) = self.layout.as_ref().filter(|cached| {
                cached.width == width && cached.text == text && cached.color == color
            }) {
                Rc::clone(cached)
            } else {
                let layout = Rc::new(Layout::new(text, width, color, row, window));
                self.layout = Some(layout.clone());
                layout
            };
        let height = if empty { row } else { layout.height() };
        let editor_height = height.clamp(row * self.min_rows, row * self.max_rows);
        let entity = cx.entity().clone();
        let focus = self.focus.clone();
        let selection = self.model.selection();
        let to_bytes = |range: Range<usize>| {
            byte_index_of_utf16(self.value(), range.start)
                ..byte_index_of_utf16(self.value(), range.end)
        };
        let caret = layout.position(byte_index_of_utf16(self.value(), self.model.caret()));
        let selection = to_bytes(selection);
        let marked = self.model.marked_range().map(to_bytes);
        if std::mem::take(&mut self.reveal_caret) {
            // 在 GPUI 计算内容偏移之前使用本帧的换行布局与限高。
            self.ensure_cursor_visible(caret.y, row, height, editor_height);
        }
        let text_bounds = self.text_bounds.clone();
        let menu = self.menu;
        let menu_palette = palette;

        let mut root = div()
            .id("soxu-text-editor")
            .relative()
            .w_full()
            .h(editor_height)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .track_focus(&self.focus)
            .tab_stop(true)
            .key_context("Input")
            .role(gpui::Role::MultilineTextInput)
            .aria_label(crate::labels::current(cx).editor_aria_label.clone())
            .cursor_text()
            .font_family(crate::theme::tokens::typography::FONT_SANS)
            .text_size(px(crate::theme::tokens::typography::TEXT_BODY_PX))
            .line_height(row)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.menu = None;
                    this.focus.focus(window, cx);
                    if !this.model.has_marked() {
                        let target = this.index_at(event.position);
                        let anchor = if event.modifiers.shift {
                            this.model.anchor()
                        } else {
                            target
                        };
                        this.drag_anchor = Some(anchor);
                        this.select_to(target, Some(anchor));
                    }
                    this.caret_changed(cx);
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
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(anchor) = this.drag_anchor
                {
                    this.select_to(this.index_at(event.position), Some(anchor));
                    this.caret_changed(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag_anchor = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag_anchor = None),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key(event, window, cx);
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        text_bounds.set(Some(bounds));
                        if focused {
                            layout.paint_range(
                                bounds.origin,
                                selection,
                                false,
                                palette.interaction_selection,
                                window,
                            );
                        }
                        layout.paint(bounds.origin, window, cx);
                        if let Some(marked) = marked {
                            layout.paint_range(
                                bounds.origin,
                                marked,
                                true,
                                palette.semantic_accent,
                                window,
                            );
                        }
                        if focused {
                            window.paint_quad(fill(
                                Bounds::new(
                                    bounds.origin + caret + point(px(0.0), px(2.0)),
                                    size(px(CARET_WIDTH_PX), row - px(4.0)),
                                ),
                                palette.text_primary,
                            ));
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity),
                                cx,
                            );
                        }
                    },
                )
                .w_full()
                .h(height)
                .flex_shrink_0(),
            );

        root = crate::scrollbar::chain_vertical(root, &self.scroll);
        if let Some(position) = menu {
            let labels = crate::labels::current(cx);
            let items = [
                (labels.cut.clone(), Action::Cut),
                (labels.copy.clone(), Action::Copy),
                (labels.paste.clone(), Action::Paste),
                (labels.select_all.clone(), Action::SelectAll),
                (labels.undo.clone(), Action::Undo),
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

        let weak = cx.weak_entity();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .child(root)
            .child(crate::measure::PrepaintMeasure::new(
                move |bounds: Bounds<Pixels>, window: &mut Window, _cx: &mut App| {
                    let measured = bounds.size.width;
                    if measured > px(0.0) && measured != width {
                        window.on_next_frame(move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.width = measured;
                                this.caret_changed(cx);
                            });
                        });
                    }
                },
            ))
            .child(crate::scrollbar::vertical(&self.scroll, &self.bar))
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
                self.caret_changed(cx);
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
    state.reveal_caret = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext as _;

    struct Harness {
        editor: Entity<TextEditorState>,
        events: Vec<TextEditorEvent>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(180.0))
                .child(TextEditor::new("test-editor", &self.editor))
        }
    }

    #[gpui::test]
    fn ime_preedit_blocks_shortcuts_and_emits_one_change_on_commit(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| TextEditorState::new(window, cx).placeholder("提示文案"));
            cx.subscribe(
                &editor,
                |this: &mut Harness, _, event: &TextEditorEvent, _| this.events.push(*event),
            )
            .detach();
            Harness {
                editor,
                events: Vec::new(),
            }
        });
        let editor = view.read_with(cx, |view, _| view.editor.clone());
        editor.update_in(cx, |editor, window, cx| {
            assert_eq!(editor.value(), "");
            editor.focus_handle(cx).focus(window, cx);
            editor.set_value("前😀\n", window, cx);
            editor.replace_and_mark_text_in_range(None, "ni", None, window, cx);
            assert_eq!(
                EntityInputHandler::marked_text_range(editor, window, cx),
                Some(4..6)
            );
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter shift-enter ctrl-enter escape");
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.value().to_owned()),
            "前😀\nni"
        );
        assert!(view.read_with(cx, |view, _| {
            view.events
                .iter()
                .all(|event| matches!(event, TextEditorEvent::Focus | TextEditorEvent::Blur))
        }));
        editor.update_in(cx, |editor, window, cx| {
            editor.replace_text_in_range(None, "你好", window, cx);
            assert_eq!(editor.value(), "前😀\n你好");
        });
        cx.simulate_keystrokes("enter");
        let events = view.read_with(cx, |view, _| {
            view.events
                .iter()
                .copied()
                .filter(|event| !matches!(event, TextEditorEvent::Focus | TextEditorEvent::Blur))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            events,
            [
                TextEditorEvent::Change,
                TextEditorEvent::PressEnter {
                    secondary: false,
                    shift: false
                }
            ]
        );
    }

    #[gpui::test]
    fn long_draft_keeps_the_caret_visible_after_insert_paste_and_navigation(
        cx: &mut gpui::TestAppContext,
    ) {
        let (view, cx) = cx.add_window_view(|window, cx| Harness {
            editor: cx.new(|cx| TextEditorState::new(window, cx).auto_grow(1, 9)),
            events: Vec::new(),
        });
        let editor = view.read_with(cx, |view, _| view.editor.clone());
        editor.update_in(cx, |editor, window, cx| {
            editor.focus_handle(cx).focus(window, cx);
            editor.insert_text(&"a\n".repeat(12), window, cx);
        });
        cx.run_until_parked();
        let offset = |editor: &TextEditorState| editor.scroll.offset().y;
        let row = editor.read_with(cx, |editor, _| editor.row_height());
        assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), -row * 4.0);
        cx.simulate_keystrokes("shift-enter");
        assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), -row * 5.0);
        cx.simulate_keystrokes(&vec!["up"; 13].join(" "));
        assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), px(0.0));
        cx.simulate_keystrokes(&vec!["down"; 13].join(" "));
        assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), -row * 5.0);
        editor.update_in(cx, |editor, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("\n粘贴".repeat(4)));
            editor.paste(cx);
        });
        cx.run_until_parked();
        assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), -row * 9.0);
    }

    #[gpui::test]
    fn editor_reports_the_active_end_and_adjusted_surrogate_range(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = cx.add_window_view(TextEditorState::new);
        editor.update_in(cx, |editor, window, cx| {
            editor.set_value("😀abc", window, cx);
            editor.focus_handle(cx).focus(window, cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("shift-left shift-left");
        editor.update_in(cx, |editor, window, cx| {
            let selection = editor
                .selected_text_range(false, window, cx)
                .expect("应返回平台选区");
            assert_eq!(selection.range, 3..5);
            assert!(selection.reversed);
            let mut adjusted = None;
            assert_eq!(
                editor
                    .text_for_range(1..2, &mut adjusted, window, cx)
                    .as_deref(),
                Some("😀")
            );
            assert_eq!(adjusted, Some(0..2));
        });
    }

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
