//! 真实 GPUI 文本输入控件（Soxu #306）：UTF-16 选区 + 中文 IME 组合护栏。
//!
//! 原语边界：本控件是**单行输入的唯一原语**（搜索、配对码、设置搜索、审批拒绝指引、
//! 提问自定义补充）。多行正文由 `soxu_ui::text_editor` 承载，两者不互相替代：
//! 事件仍由 `ui::state::WorkbenchState` / `ActionBus` 归约。
//!
//! 为什么自己实现：[`gpui`] 本身不提供文本输入元素，任何输入框都必须实现
//! [`EntityInputHandler`]。这里只需要
//! 单行检索/配对码/设置搜索三种用途，因此实现一个可完整单测的精简模型：
//!
//! - **UTF-16 偏移**：平台（Windows IMM32 / macOS NSTextInputClient）传进来的范围都是
//!   UTF-16 码元偏移，模型内部统一按 UTF-16 记录选区与组合区间，渲染时再换算到 UTF-8 字节；
//! - **IME 组合护栏**：`replace_and_mark_text_in_range` 记录 `marked` 区间；组合期
//!   （`has_marked()`）内 [`TextFieldEvent::Submitted`] / [`TextFieldEvent::Cancelled`]
//!   **绝不派发**，因此中文选词按 `Enter` 上屏不会误提交（`pages/02` §六 IME Guard）；
//! - **无 GPU 可测**：[`TextFieldModel`] 是纯状态机，键位与平台回调都可直接单测；
//!   GPUI 实体只负责渲染、焦点与事件转发。

use std::ops::Range;

use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, Hsla, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Render,
    SharedString, Styled, TextRun, UTF16Selection, Window, canvas, div, fill, font, prelude::*, px,
    size,
};

use crate::theme::gpui_colors::Palette;
use crate::tokens::typography;

/// 单行输入控件的事件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    /// 文本（或选区）发生变化。
    Changed,
    /// 用户按 `Enter` 提交（组合期不派发）。
    Submitted,
    /// 用户按 `Esc`（组合期不派发）。
    Cancelled,
}

/// 光标移动方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveDir {
    /// 左移一个码元边界（按 UTF-16 码点边界对齐）。
    Left,
    /// 右移。
    Right,
    /// 行首。
    Home,
    /// 行尾。
    End,
}

/// UTF-8 字节数 → UTF-16 码元数。
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// UTF-16 码元偏移 → UTF-8 字节偏移（越界或落在代理对中间时向前对齐到合法边界）。
pub fn byte_index_of_utf16(text: &str, utf16_index: usize) -> usize {
    let mut utf16_seen = 0usize;
    for (byte_index, ch) in text.char_indices() {
        if utf16_seen >= utf16_index {
            return byte_index;
        }
        utf16_seen += ch.len_utf16();
    }
    text.len()
}

/// UTF-8 字节偏移 → UTF-16 码元偏移。
pub fn utf16_index_of_byte(text: &str, byte_index: usize) -> usize {
    let clamped = byte_index.min(text.len());
    text[..clamped].encode_utf16().count()
}

/// 纯文本输入状态机（UTF-16 偏移语义）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFieldModel {
    content: String,
    /// 选区（UTF-16 码元偏移，`start == end` 表示光标）。
    selection: Range<usize>,
    /// IME 组合区间（UTF-16 码元偏移）。
    marked: Option<Range<usize>>,
}

impl Default for TextFieldModel {
    fn default() -> Self {
        Self::new()
    }
}

impl TextFieldModel {
    /// 空模型。
    pub fn new() -> Self {
        Self {
            content: String::new(),
            selection: 0..0,
            marked: None,
        }
    }

    /// 以既有文本构造（光标落在行尾）。
    pub fn with_text(text: impl Into<String>) -> Self {
        let content = text.into();
        let end = utf16_len(&content);
        Self {
            content,
            selection: end..end,
            marked: None,
        }
    }

    /// 当前文本。
    pub fn text(&self) -> &str {
        &self.content
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    /// 选区（UTF-16）。
    pub fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    /// 组合区间（UTF-16）。
    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    /// 是否处于 IME 组合期。
    pub fn has_marked(&self) -> bool {
        self.marked.is_some()
    }

    /// 组合期禁止提交/取消（`pages/02` §六 IME Guard）。
    pub fn can_submit(&self) -> bool {
        !self.has_marked()
    }

    /// 把选区设为给定 UTF-16 范围（越界会被钳制）。
    pub fn set_selection(&mut self, range: Range<usize>) {
        let len = utf16_len(&self.content);
        let start = range.start.min(len);
        let end = range.end.min(len).max(start);
        self.selection = start..end;
        self.marked = None;
    }

    /// 全选。
    pub fn select_all(&mut self) {
        let len = utf16_len(&self.content);
        self.selection = 0..len;
        self.marked = None;
    }

    /// 取指定 UTF-16 范围的文本（平台 `text_for_range`）。
    pub fn text_for(&self, range: Range<usize>) -> String {
        let len = utf16_len(&self.content);
        let start = range.start.min(len);
        let end = range.end.min(len).max(start);
        let start_byte = byte_index_of_utf16(&self.content, start);
        let end_byte = byte_index_of_utf16(&self.content, end);
        self.content[start_byte..end_byte].to_owned()
    }

    /// 平台回调：普通文本替换（输入法上屏、粘贴、软键盘输入）。
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) -> bool {
        let target = range.unwrap_or_else(|| self.selection.clone());
        self.splice(target, text);
        self.marked = None;
        true
    }

    /// 平台回调：带组合标记的文本替换（IME 组合中）。
    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) -> bool {
        let target = range.unwrap_or_else(|| self.selection.clone());
        let start = target.start.min(utf16_len(&self.content));
        self.splice(target, text);
        let inserted_len = utf16_len(text);
        self.marked = Some(start..start + inserted_len);
        self.selection = match selected {
            Some(inner) => {
                let inner_start = start + inner.start.min(inserted_len);
                let inner_end = start
                    + inner
                        .end
                        .min(inserted_len)
                        .max(inner.start.min(inserted_len));
                inner_start..inner_end
            }
            None => start + inserted_len..start + inserted_len,
        };
        true
    }

    /// 平台回调：结束组合（上屏）。
    pub fn unmark(&mut self) -> bool {
        let had = self.marked.take();
        had.is_some()
    }

    /// 在选区处插入文本（代替选区）。
    pub fn insert(&mut self, text: &str) {
        let selection = self.selection.clone();
        self.splice(selection, text);
        self.marked = None;
    }

    /// 退格：有选区则删选区，否则删光标前一个码点。
    pub fn backspace(&mut self) -> bool {
        if self.selection.start != self.selection.end {
            let selection = self.selection.clone();
            self.splice(selection, "");
            self.marked = None;
            return true;
        }
        let cursor = self.selection.start;
        if cursor == 0 {
            return false;
        }
        let byte_start = byte_index_of_utf16(&self.content, cursor);
        let prev_byte = self.content[..byte_start]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index);
        let prev_utf16 = utf16_index_of_byte(&self.content, prev_byte);
        self.splice(prev_utf16..cursor, "");
        self.marked = None;
        true
    }

    /// 前向删除。
    pub fn delete_forward(&mut self) -> bool {
        if self.selection.start != self.selection.end {
            let selection = self.selection.clone();
            self.splice(selection, "");
            self.marked = None;
            return true;
        }
        let cursor = self.selection.start;
        let len = utf16_len(&self.content);
        if cursor >= len {
            return false;
        }
        let byte_cursor = byte_index_of_utf16(&self.content, cursor);
        let next_byte = self.content[byte_cursor..]
            .char_indices()
            .nth(1)
            .map_or(self.content.len(), |(index, _)| byte_cursor + index);
        let next_utf16 = utf16_index_of_byte(&self.content, next_byte);
        self.splice(cursor..next_utf16, "");
        self.marked = None;
        true
    }

    /// 光标/选区移动。
    pub fn move_caret(&mut self, dir: MoveDir, extend: bool) {
        let len = utf16_len(&self.content);
        let anchor = if extend {
            self.selection.start
        } else {
            self.selection.end
        };
        let target = match dir {
            MoveDir::Left => {
                if self.selection.start != self.selection.end && !extend {
                    return self.collapse_to(self.selection.start);
                }
                previous_boundary(&self.content, self.selection.end)
            }
            MoveDir::Right => {
                if self.selection.start != self.selection.end && !extend {
                    return self.collapse_to(self.selection.end);
                }
                next_boundary(&self.content, self.selection.end)
            }
            MoveDir::Home => 0,
            MoveDir::End => len,
        };
        self.marked = None;
        self.selection = if extend {
            anchor.min(target)..anchor.max(target)
        } else {
            target..target
        };
    }

    /// 清空全部文本（`Esc` 第一段语义）。
    pub fn clear(&mut self) {
        self.content.clear();
        self.selection = 0..0;
        self.marked = None;
    }

    fn collapse_to(&mut self, position: usize) {
        self.selection = position..position;
    }

    fn splice(&mut self, range: Range<usize>, text: &str) {
        let len = utf16_len(&self.content);
        let start = range.start.min(len);
        let end = range.end.min(len).max(start);
        let start_byte = byte_index_of_utf16(&self.content, start);
        let end_byte = byte_index_of_utf16(&self.content, end);
        self.content.replace_range(start_byte..end_byte, text);
        let caret = start + utf16_len(text);
        self.selection = caret..caret;
    }
}

fn previous_boundary(text: &str, cursor: usize) -> usize {
    if cursor == 0 {
        return 0;
    }
    let byte = byte_index_of_utf16(text, cursor);
    let prev = text[..byte]
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index);
    utf16_index_of_byte(text, prev)
}

fn next_boundary(text: &str, cursor: usize) -> usize {
    let len = utf16_len(text);
    if cursor >= len {
        return len;
    }
    let byte = byte_index_of_utf16(text, cursor);
    let next = text[byte..]
        .char_indices()
        .nth(1)
        .map_or(text.len(), |(index, _)| byte + index);
    utf16_index_of_byte(text, next)
}

/// GPUI 文本输入实体。
pub struct TextField {
    model: TextFieldModel,
    placeholder: SharedString,
    focus: FocusHandle,
    font_size: f32,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    /// 以占位文案创建。
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            model: TextFieldModel::new(),
            placeholder: placeholder.into(),
            focus: cx.focus_handle().tab_stop(true),
            font_size: typography::TEXT_BODY_PX,
        }
    }

    /// 文本模型只读视图（测试与壳层读取查询串）。
    pub fn model(&self) -> &TextFieldModel {
        &self.model
    }

    /// 当前文本。
    pub fn text(&self) -> &str {
        self.model.text()
    }

    /// 是否处于 IME 组合期。
    pub fn is_composing(&self) -> bool {
        self.model.has_marked()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.model.is_empty()
    }

    /// 清空。
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.model.is_empty() {
            return;
        }
        self.model.clear();
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    /// 处理一个按键；返回 `true` 表示已消费（调用方应 `stop_propagation`）。
    ///
    /// IME 组合期内 `Enter` / `Esc` 直接吞掉且**不派发**提交/取消事件。
    pub fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let keystroke = &event.keystroke;
        let composing = self.model.has_marked();
        match keystroke.key.as_str() {
            "enter" => {
                if composing {
                    // 组合期 Enter 属于输入法上屏，绝不提交。
                    return true;
                }
                cx.emit(TextFieldEvent::Submitted);
                cx.notify();
                true
            }
            "escape" => {
                if composing {
                    return true;
                }
                cx.emit(TextFieldEvent::Cancelled);
                cx.notify();
                true
            }
            "backspace" => {
                if self.model.backspace() {
                    cx.emit(TextFieldEvent::Changed);
                    cx.notify();
                }
                true
            }
            "delete" => {
                if self.model.delete_forward() {
                    cx.emit(TextFieldEvent::Changed);
                    cx.notify();
                }
                true
            }
            "left" => {
                self.model
                    .move_caret(MoveDir::Left, keystroke.modifiers.shift);
                cx.notify();
                true
            }
            "right" => {
                self.model
                    .move_caret(MoveDir::Right, keystroke.modifiers.shift);
                cx.notify();
                true
            }
            "home" => {
                self.model
                    .move_caret(MoveDir::Home, keystroke.modifiers.shift);
                cx.notify();
                true
            }
            "end" => {
                self.model
                    .move_caret(MoveDir::End, keystroke.modifiers.shift);
                cx.notify();
                true
            }
            "a" if keystroke.modifiers.secondary(cx) => {
                self.model.select_all();
                cx.notify();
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
            cx.emit(TextFieldEvent::Changed);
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
        cx.emit(TextFieldEvent::Changed);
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
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // 返回组合文本左缘的窄矩形：IME 候选窗据此定位，不精确到像素也无害。
        let prefix = self
            .model
            .text_for(0..range_utf16.start.min(utf16_len(self.model.text())));
        let approx = element_bounds.origin.x + px(prefix.chars().count() as f32 * 7.0);
        Some(Bounds::new(
            gpui::point(approx, element_bounds.origin.y),
            size(px(1.0), element_bounds.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let approx_chars = (point.x.max(px(0.0)) / px(7.0)).round() as usize;
        let text = self.model.text();
        for (counted, (byte_index, _ch)) in text.char_indices().enumerate() {
            if counted >= approx_chars {
                return Some(utf16_index_of_byte(text, byte_index));
            }
        }
        Some(utf16_len(text))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::theme::theme_state::current(cx).palette();
        let focused = self.focus.is_focused(window);
        let composing = self.model.has_marked();
        let text: SharedString = if self.model.is_empty() {
            self.placeholder.clone()
        } else {
            SharedString::from(self.model.text().to_owned())
        };
        let text_color = if self.model.is_empty() {
            palette.text_ghost
        } else {
            palette.text_primary
        };
        let family = crate::font::UiFontPreset::InterNoto.primary_family();
        let font_size = px(self.font_size);
        let caret_x = if focused {
            let prefix = self
                .model
                .text_for(0..self.model.selection().end.min(utf16_len(self.model.text())));
            let run = TextRun {
                len: prefix.len(),
                font: font(family),
                color: text_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(SharedString::from(prefix), font_size, &[run], None)
                .width()
        } else {
            px(0.0)
        };
        let caret_color = palette.text_primary;
        let composing_color = palette.semantic_accent;
        let composing_width = if composing {
            let marked = self.model.marked_range().unwrap_or(0..0);
            let text = self.model.text_for(0..marked.end);
            let run = TextRun {
                len: text.len(),
                font: font(family),
                color: caret_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(SharedString::from(text), font_size, &[run], None)
                .width()
        } else {
            px(0.0)
        };
        let entity = cx.entity().clone();
        let focus = self.focus.clone();

        div()
            .id("desktop-single-line")
            .relative()
            .w_full()
            .h(px(20.0))
            .flex()
            .items_center()
            .font_family(family)
            .text_size(font_size)
            .text_color(text_color)
            .track_focus(&self.focus)
            .tab_index(0)
            .role(gpui::Role::TextInput)
            .aria_label(self.placeholder.clone())
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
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
            .when(focused, |field| {
                field.child(
                    canvas(
                        move |_bounds, _window, _cx| (),
                        move |bounds, _, window, cx| {
                            // 光标（1.5px 竖线）与 IME 组合下划线。
                            window.paint_quad(fill(
                                Bounds::new(
                                    gpui::point(
                                        bounds.origin.x + caret_x,
                                        bounds.origin.y + px(2.0),
                                    ),
                                    size(px(1.5), px(16.0)),
                                ),
                                caret_color,
                            ));
                            if composing {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        gpui::point(bounds.origin.x, bounds.origin.y + px(18.0)),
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

/// 供视图层取占位色（避免重复判断）。
pub fn placeholder_color(palette: &Palette) -> Hsla {
    palette.text_ghost
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_offsets_round_trip_for_cjk_and_emoji() {
        let text = "设置abc😀";
        assert_eq!(utf16_len(text), 2 + 3 + 2);
        assert_eq!(byte_index_of_utf16(text, 0), 0);
        assert_eq!(byte_index_of_utf16(text, 2), 6, "两个汉字各 3 字节");
        assert_eq!(byte_index_of_utf16(text, 5), 9);
        assert_eq!(byte_index_of_utf16(text, 7), text.len(), "越界钳制到末尾");
        assert_eq!(utf16_index_of_byte(text, 9), 5);
        assert_eq!(utf16_index_of_byte(text, 10_000), 7);
    }

    #[test]
    fn typing_inserts_at_caret_and_moves_selection() {
        let mut model = TextFieldModel::new();
        model.replace(None, "设置");
        assert_eq!(model.text(), "设置");
        assert_eq!(model.selection(), 2..2);

        model.replace(None, "面板");
        assert_eq!(model.text(), "设置面板");
        assert_eq!(model.selection(), 4..4);

        model.move_caret(MoveDir::Home, false);
        assert_eq!(model.selection(), 0..0);
        model.replace(None, "打开");
        assert_eq!(model.text(), "打开设置面板");
        assert!(!model.has_marked());
    }

    #[test]
    fn selection_is_replaced_wholesale() {
        let mut model = TextFieldModel::with_text("设置面板命令");
        model.set_selection(2..4);
        assert_eq!(model.text_for(2..4), "面板");
        model.replace(None, "主题");
        assert_eq!(model.text(), "设置主题命令");
        assert_eq!(model.selection(), 4..4);
    }

    #[test]
    fn ime_composition_marks_then_commits() {
        let mut model = TextFieldModel::new();

        // 组合开始：拼音 "shezhi"。
        model.replace_and_mark(None, "shezhi", None);
        assert!(model.has_marked());
        assert_eq!(model.marked_range(), Some(0..6));
        assert_eq!(model.text(), "shezhi");

        // 组合推进：候选更新为 "设置"。
        model.replace_and_mark(Some(0..6), "设置", Some(2..2));
        assert!(model.has_marked());
        assert_eq!(model.text(), "设置");
        assert_eq!(model.marked_range(), Some(0..2));

        // 上屏：unmark 清除组合区间。
        assert!(model.unmark());
        assert!(!model.has_marked());
        assert_eq!(model.text(), "设置");
        assert!(!model.unmark(), "重复 unmark 必须是无害的");
    }

    /// 核心验收：组合期不得提交，也不得被 Esc 取消。
    #[test]
    fn composition_blocks_submit_and_cancel() {
        let mut model = TextFieldModel::new();
        model.replace_and_mark(None, "ni", None);
        assert!(!model.can_submit(), "组合期 can_submit 必须为假");

        model.unmark();
        assert!(model.can_submit(), "上屏后恢复可提交");
    }

    #[test]
    fn backspace_respects_utf16_boundaries() {
        let mut model = TextFieldModel::with_text("设置😀");
        assert!(model.backspace());
        assert_eq!(model.text(), "设置", "退格必须整码点删除 emoji");
        assert!(model.backspace());
        assert_eq!(model.text(), "设");
        assert!(model.backspace());
        assert_eq!(model.text(), "");
        assert!(!model.backspace(), "空文本退格必须返回 false 而不是 panic");
    }

    #[test]
    fn delete_forward_and_shift_selection() {
        let mut model = TextFieldModel::with_text("abc");
        model.set_selection(0..0);
        assert!(model.delete_forward());
        assert_eq!(model.text(), "bc");

        model.set_selection(0..0);
        model.move_caret(MoveDir::Right, true);
        assert_eq!(model.selection(), 0..1, "shift+right 必须扩选区");
        model.move_caret(MoveDir::End, true);
        assert_eq!(model.selection(), 0..2);
        model.move_caret(MoveDir::Left, false);
        assert_eq!(model.selection(), 0..0, "无 shift 的左移折叠到选区起点");
    }

    #[test]
    fn clear_and_select_all_are_consistent() {
        let mut model = TextFieldModel::with_text("检索词");
        model.select_all();
        assert_eq!(model.selection(), 0..3);
        model.clear();
        assert!(model.is_empty());
        assert_eq!(model.selection(), 0..0);
        assert!(model.text_for(0..99).is_empty());
    }

    #[test]
    fn selection_clamps_out_of_range_offsets() {
        let mut model = TextFieldModel::with_text("ab");
        model.set_selection(1..99);
        assert_eq!(model.selection(), 1..2);
        model.set_selection(5..9);
        assert_eq!(model.selection(), 2..2);
        model.replace(Some(0..99), "x");
        assert_eq!(model.text(), "x");
    }
}
