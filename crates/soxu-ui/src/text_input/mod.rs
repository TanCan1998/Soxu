//! 单行输入原语：UTF-16 选区、撤销重做、IME 组合护栏与只上报真实编辑的事件。
//!
//! 模块边界：`model` 持有纯文本状态机与 UTF-16 偏移换算，本模块只负责实体、
//! 平台输入处理与渲染，`tests` 覆盖文本状态机与交互回归。

use std::{cell::Cell, ops::Range, rc::Rc};

use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Pixels, Render, Role, ShapedLine, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TextAlign, TextRun, UTF16Selection, Window, canvas, div, fill, font, point, px,
    size,
};

use crate::{
    a11y::A11yExt,
    theme::{Palette, state},
};

mod model;
#[cfg(test)]
mod tests;

pub use model::{TextModel, byte_index_of_utf16, utf16_index_of_byte, utf16_len};

/// 光标竖线宽度（亚像素宽度保证高 DPI 下不断线）。
const CARET_WIDTH_PX: f32 = 1.5;

/// 插入符与占位首字之间的水平净距（px）。
const CARET_PLACEHOLDER_GAP_PX: f32 = 2.5;

/// 聚焦且为空时，占位文案相对文本绘制原点需要让出的左偏移（插入符宽 + 净距）。
///
/// 供桌面端占位叠加层与 [`TextField`] 内部的占位绘制共用，保证两者原点一致且在
/// 聚焦空态下插入符不压住占位首字；未聚焦时偏移为 0，与输入文本起点对齐。
pub const FOCUSED_PLACEHOLDER_INSET_PX: f32 = CARET_WIDTH_PX + CARET_PLACEHOLDER_GAP_PX;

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

/// 单行输入实体：组合期 `Enter` / `Esc` 被吞掉且不派发事件。
pub struct TextField {
    model: TextModel,
    placeholder: SharedString,
    focus: FocusHandle,
    font_size: f32,
    shaped: Option<(Hsla, SharedString, ShapedLine)>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    scroll_x: Rc<Cell<Pixels>>,
    /// 焦点进入/离开时通知观察者（桌面端占位层据此更新空态左偏移）。
    focus_subscriptions: Option<(Subscription, Subscription)>,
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
            focus_subscriptions: None,
        }
    }

    /// 当前是否持有键盘焦点。
    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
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
                    self.model.rollback_composition();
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
            .map_or(px(0.0), |(_, _, line)| line.x_for_index(byte));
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
        let (_, _, line) = self.shaped.as_ref()?;
        let index = line.closest_index_for_x(position.x - bounds.origin.x + self.scroll_x.get());
        Some(utf16_index_of_byte(self.model.text(), index))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let ui_family = crate::theme::typography::current(cx).ui_family;
        if self.focus_subscriptions.is_none() {
            let handle = self.focus.clone();
            let on_focus = cx.on_focus(&handle, window, |_, _, cx| cx.notify());
            let on_blur = cx.on_blur(&handle, window, |_, _, cx| cx.notify());
            self.focus_subscriptions = Some((on_focus, on_blur));
        }
        let focused = self.focus.is_focused(window);
        let font_size = px(self.font_size);
        let (display, color) = if self.model.is_empty() {
            (self.placeholder.as_ref(), placeholder_color(&palette))
        } else {
            (self.model.text(), palette.text_primary)
        };
        // 换行显示为空格，保持 UTF-8 字节偏移与文档一致。
        let display = SharedString::from(display.replace(['\r', '\n'], " "));
        if self
            .shaped
            .as_ref()
            .is_none_or(|(cached_color, cached_family, line)| {
                *cached_color != color || cached_family != &ui_family || line.text != display
            })
        {
            let run = TextRun {
                len: display.len(),
                font: font(ui_family.clone()),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(display, font_size, &[run], None);
            self.shaped = Some((color, ui_family, line));
        }
        let shaped = self.shaped.as_ref().map(|(_, _, line)| line.clone());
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
                        let usable_width = (bounds.size.width - px(CARET_WIDTH_PX)).max(px(0.0));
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
                                        px(CARET_WIDTH_PX)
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
                            // 聚焦空态：占位文案让出插入符宽度与净距，避免插入符压住首字；
                            // 未聚焦或已有文本时与文本绘制原点保持一致。
                            let paint_origin = if focused && empty {
                                origin + point(px(FOCUSED_PLACEHOLDER_INSET_PX), px(0.0))
                            } else {
                                origin
                            };
                            let _ = line.paint(
                                paint_origin,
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
