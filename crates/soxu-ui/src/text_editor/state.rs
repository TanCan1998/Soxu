//! 编辑状态与文本操作：设值、插入、清空、滚动揭示与剪贴板。

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, Pixels, SharedString,
    Window, point, px,
};

use super::{TextEditorEvent, TextEditorState};
use crate::text_input::TextModel;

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

    pub(crate) fn edited(&mut self, cx: &mut Context<Self>) {
        cx.emit(TextEditorEvent::Change);
        self.caret_changed(cx);
    }

    pub(crate) fn caret_changed(&mut self, cx: &mut Context<Self>) {
        self.reveal_caret = true;
        cx.notify();
    }

    pub(crate) fn ensure_cursor_visible(
        &self,
        y: Pixels,
        row: Pixels,
        height: Pixels,
        viewport: Pixels,
    ) {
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

    pub(crate) fn row_height(&self) -> Pixels {
        px(crate::theme::tokens::typography::TEXT_BODY_PX * 1.5)
    }

    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(text) = item.text()
        {
            let text = text.clone();
            self.model.insert(&text);
            self.edited(cx);
        }
    }

    pub(crate) fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let selection = self.model.selection();
        if selection.start == selection.end {
            return false;
        }
        let text = self.model.text_for(selection);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    pub(crate) fn cut(&mut self, cx: &mut Context<Self>) {
        if self.copy(cx) {
            let selection = self.model.selection();
            self.model.replace(Some(selection), "");
            self.edited(cx);
        }
    }
}
