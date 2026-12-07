//! 可选中文本视图：字形级拖选、复制与链接命中。

use std::{ops::Range, rc::Rc};

use gpui::{
    App, ClipboardItem, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, RenderOnce, SharedString, Styled, TextRun, Window, canvas, div, px,
};

use super::LinkHandler;
use super::selection::{SelectableState, TextLayout};
use super::selection_host::SelectionHost;
use crate::theme::state as theme_state;

/// 一段可选中、可复制的文本；链接以字节区间映射到目标地址。
#[derive(gpui::IntoElement)]
pub struct SelectableText {
    id: ElementId,
    text: SharedString,
    runs: Vec<TextRun>,
    links: Vec<(Range<usize>, String)>,
    font_size: Pixels,
    row: Pixels,
    color: Hsla,
    on_link_click: Option<LinkHandler>,
    shared: Option<gpui::Entity<SelectionHost>>,
    on_selection_change: Option<LinkHandler>,
}

impl SelectableText {
    /// 以稳定 id、文本与文本运行创建可选中文本。
    pub fn new(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        runs: Vec<TextRun>,
        font_size: Pixels,
        row: Pixels,
        color: Hsla,
    ) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            runs,
            links: Vec::new(),
            font_size,
            row,
            color,
            on_link_click: None,
            shared: None,
            on_selection_change: None,
        }
    }

    /// 共享文档级选区宿主：跨块拖选与整篇复制由此承接。
    pub fn shared(mut self, host: &gpui::Entity<SelectionHost>) -> Self {
        self.shared = Some(host.clone());
        self
    }

    /// 选区变化回调（拖选结束、全选、清空）。
    pub fn on_selection_change(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_selection_change = Some(Rc::new(handler));
        self
    }

    /// 声明可点击的链接区间。
    pub fn links(mut self, links: Vec<(Range<usize>, String)>) -> Self {
        self.links = links;
        self
    }

    /// 链接点击回调。
    pub fn on_link_click(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_link_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SelectableText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| SelectableState::new(cx));
        let text = self.text;
        let len = text.len();
        let runs = self.runs;
        let font_size = self.font_size;
        let row = self.row;
        let links = self.links;
        let on_link = self.on_link_click;
        let focus = state.read(cx).focus_handle();

        {
            let window_ref: &Window = window;
            let text = text.clone();
            state.update(cx, |state, _| {
                let width = state.width();
                // 样式敏感判定：主题切换只改变颜色，文本与宽度都不变，
                // 若只看文本与宽度就会继续复用深色主题的旧字形（白底白字）。
                let stale = state.layout_ref().is_none_or(|layout| {
                    !layout.matches_styled(text.as_ref(), &runs, font_size, width, row)
                });
                if stale && width > px(0.0) {
                    let layout =
                        TextLayout::new(text.clone(), &runs, font_size, width, row, window_ref);
                    #[cfg(test)]
                    layout_probe::record(layout.first_run_color());
                    state.set_layout(Rc::new(layout));
                }
            });
        }

        let shared = self.shared.clone();
        let host_focus = shared
            .as_ref()
            .and_then(|host| host.read(cx).focus_handle());
        let focus = host_focus.clone().unwrap_or(focus);
        let (selected_local, shared_start) = match shared.as_ref() {
            Some(host) => {
                let start = host.update(cx, |host, _| host.register(text.as_ref()));
                (host.read(cx).local_range(start, len), start)
            }
            None => (state.read(cx).selection().range(), 0),
        };
        let layout = state.read(cx).layout_ref();
        let height = layout.as_ref().map_or(row, |layout| layout.height());
        let selection_color = palette.interaction_selection;
        let shared_down = shared.clone();
        let shared_drag = shared.clone();
        let shared_up = shared.clone();
        let shared_notify = self.on_selection_change.clone();
        let shared_copy_text = text.clone();

        let down = state.downgrade();
        let drag = state.downgrade();
        let up = state.downgrade();
        let paint_state = state.clone();
        let paint = layout.clone();
        let key_state = state.downgrade();
        let key_text = text.clone();
        let _click_state = state.downgrade();
        let click_links = links;

        div()
            .id(self.id)
            .relative()
            .w_full()
            .min_w_0()
            .h(height)
            .cursor_text()
            .text_color(self.color)
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let _ = down.update(cx, |state, cx| {
                    focus.focus(window, cx);
                    let index = state.index_at(event.position);
                    if let Some(host) = shared_down.as_ref() {
                        host.update(cx, |host, cx| {
                            host.begin(shared_start + index);
                            cx.notify();
                        });
                    } else {
                        state.begin_drag(index, len);
                        cx.notify();
                    }
                });
            })
            .on_mouse_move(move |event, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    let _ = drag.update(cx, |state, cx| {
                        let index = state.index_at(event.position);
                        if let Some(host) = shared_drag.as_ref() {
                            host.update(cx, |host, cx| {
                                host.drag_to(shared_start + index);
                                cx.notify();
                            });
                        } else {
                            state.drag_to(index, len);
                            cx.notify();
                        }
                    });
                }
            })
            .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                if let Some(host) = shared_up.as_ref() {
                    let selected = host.update(cx, |host, cx| {
                        host.end_drag();
                        cx.notify();
                        host.selected_text()
                    });
                    if let Some(notify) = shared_notify.as_ref() {
                        notify(&selected, window, cx);
                    }
                }
                let _ = up.update(cx, |state, cx| {
                    state.end_drag();
                    let index = state.index_at(event.position);
                    cx.notify();
                    if state.selection().is_empty()
                        && let Some((_, target)) =
                            click_links.iter().find(|(range, _)| range.contains(&index))
                        && let Some(handler) = on_link.as_ref()
                    {
                        handler(target, window, cx);
                    }
                });
            })
            .on_key_down(move |event, _, cx| {
                if shared_copy_text.is_empty() {
                    return;
                }
                let is_copy = event.keystroke.key == "c";
                let secondary =
                    event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                let _ = key_state.update(cx, |state, cx| {
                    if !secondary {
                        return;
                    }
                    if is_copy {
                        let selected = state.selection().text(key_text.as_ref());
                        if !selected.is_empty() {
                            cx.write_to_clipboard(ClipboardItem::new_string(selected));
                        }
                    } else if event.keystroke.key == "a" {
                        let len = key_text.len();
                        state.selection_mut().select_all(len);
                        cx.notify();
                    }
                });
            })
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let width = bounds.size.width;
                        paint_state.update(cx, |state, cx| {
                            state.set_origin(bounds.origin);
                            if state.width() != width {
                                state.set_width(width);
                                cx.notify();
                            }
                        });
                    },
                    move |bounds, _, window, cx| {
                        if let Some(layout) = paint.as_ref() {
                            if !selected_local.is_empty() {
                                layout.paint_range(
                                    bounds.origin,
                                    selected_local.clone(),
                                    selection_color,
                                    window,
                                );
                            }
                            layout.paint(bounds.origin, window, cx);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

/// 实窗回归测试专用的整形观测点：只在 `cfg(test)` 下编译，生产与 `test-support`
/// 库构建均为零开销。
///
/// 观测点落在元素渲染路径（[`SelectableText`] 的 `render`）而非 [`TextLayout::new`]
/// 生产构造函数上：核心排版逻辑保持零测试污染，长期维护不会把测试探针当成布局职责。
#[cfg(test)]
pub(crate) mod layout_probe {
    use std::cell::Cell;

    use gpui::Hsla;

    thread_local! {
        /// 最近一次重新整形后的首段前景色。
        static LAST_COLOR: Cell<Option<Hsla>> = const { Cell::new(None) };
        /// 自上次 [`reset`] 以来重新整形的次数。
        static SHAPED_COUNT: Cell<usize> = const { Cell::new(0) };
    }

    /// 清空记录（每次断言前调用）。
    pub(crate) fn reset() {
        LAST_COLOR.with(|slot| slot.set(None));
        SHAPED_COUNT.with(|count| count.set(0));
    }

    /// 最近一次重新整形后的首段前景色。
    pub(crate) fn last_color() -> Option<Hsla> {
        LAST_COLOR.with(Cell::get)
    }

    /// 自上次 [`reset`] 以来发生的重新整形次数。
    pub(crate) fn shaped_count() -> usize {
        SHAPED_COUNT.with(Cell::get)
    }

    /// 记录一次真实重新整形（仅由渲染路径在缓存失效时调用）。
    pub(super) fn record(color: Option<Hsla>) {
        LAST_COLOR.with(|slot| slot.set(color));
        SHAPED_COUNT.with(|count| count.set(count.get() + 1));
    }
}
