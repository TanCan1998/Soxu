//! 可拖拽分栏条：捕获期起拖、仅拖拽期间挂全窗监听、移出释放兜底、双击重置。

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, CursorStyle, Div, ElementId, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Stateful, StatefulInteractiveElement, Styled,
    Window, canvas, prelude::FluentBuilder, px,
};

use crate::press;

type Handler<E> = Rc<dyn Fn(&E, &mut Window, &mut App)>;

/// 宿主控制尺寸与拖拽状态的分隔条，绘制线与命中区可分别布局。
pub struct Splitter {
    id: ElementId,
    cursor: CursorStyle,
    dragging: bool,
    thickness: f32,
    start: Option<Handler<MouseDownEvent>>,
    double_click: Option<Handler<MouseDownEvent>>,
    drag: Option<Handler<MouseMoveEvent>>,
    end: Option<Handler<()>>,
}

impl Splitter {
    pub fn new(id: impl Into<ElementId>, cursor: CursorStyle, thickness: f32) -> Self {
        Self {
            id: id.into(),
            cursor,
            dragging: false,
            thickness,
            start: None,
            double_click: None,
            drag: None,
            end: None,
        }
    }

    /// 由宿主声明本分栏条是否正被拖拽；只有这时才挂全窗监听。
    pub const fn dragging(mut self, dragging: bool) -> Self {
        self.dragging = dragging;
        self
    }

    pub fn on_start(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.start = Some(Rc::new(f));
        self
    }

    pub fn on_double_click(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.double_click = Some(Rc::new(f));
        self
    }

    pub fn on_drag(mut self, f: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static) -> Self {
        self.drag = Some(Rc::new(f));
        self
    }

    pub fn on_end(mut self, f: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.end = Some(Rc::new(f));
        self
    }

    /// 命中区 `hit` 包住可见线 `line`，悬停只改线的颜色。
    pub fn render(self, hit: Div, line: Div, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let Self {
            id,
            cursor,
            dragging,
            thickness,
            start,
            double_click,
            drag,
            end,
        } = self;
        let owner = window.current_view();
        let palette = crate::theme::state::current(cx).palette();
        let state = window.use_keyed_state(id.clone(), cx, |_, _| {
            (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)))
        });
        let (hover_flag, grabbed) = state.read(cx).clone();
        if !window.is_window_active() {
            hover_flag.set(false);
        }
        if !dragging {
            grabbed.set(false);
        }
        let hovered = hover_flag.get();
        let release = Rc::new(move |window: &mut Window, cx: &mut App| {
            if grabbed.replace(false) {
                if let Some(end) = &end {
                    end(&(), window, cx);
                }
                cx.notify(owner);
            }
        });
        if dragging && !window.is_window_active() {
            let release = release.clone();
            window.on_next_frame(move |window, cx| release(window, cx));
        }
        let state = state.read(cx).1.clone();
        let released_here = release.clone();
        let released_outside = release.clone();
        let outside_hover = hover_flag.clone();
        let name = id.to_string();
        hit.debug_selector(move || name)
            .id(id)
            .cursor(cursor)
            .on_hover(move |is_hovered, window, cx| {
                let is_hovered = *is_hovered && window.is_window_active();
                if hover_flag.replace(is_hovered) != is_hovered {
                    cx.notify(owner);
                }
            })
            .capture_any_mouse_down(move |event, window, cx| {
                if event.button != MouseButton::Left {
                    return;
                }
                cx.stop_propagation();
                if press::is_double_click(event.click_count) {
                    release(window, cx);
                    if let Some(f) = &double_click {
                        f(event, window, cx);
                    }
                } else if let Some(f) = &start {
                    state.set(true);
                    f(event, window, cx);
                }
                cx.notify(owner);
            })
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                released_here(window, cx)
            })
            .on_mouse_up_out(MouseButton::Left, {
                let release = released_outside.clone();
                move |_, window, cx| {
                    if outside_hover.replace(false) {
                        cx.notify(owner);
                    }
                    release(window, cx);
                }
            })
            .child(
                line.bg(if dragging {
                    palette.semantic_accent
                } else if hovered {
                    palette.semantic_accent_border
                } else {
                    palette.border_subtle
                })
                .w(px(thickness))
                .h_full(),
            )
            .when(dragging, |d| {
                d.child(drag_listeners(drag, released_outside))
            })
    }
}

type Release = Rc<dyn Fn(&mut Window, &mut App)>;

/// 拖拽期间才存在的全窗监听：任何位置松开都结束，指针移出窗口也结束。
fn drag_listeners(drag: Option<Handler<MouseMoveEvent>>, release: Release) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window: &mut Window, _cx: &mut App| {
            window.on_mouse_event({
                let release = release.clone();
                move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture {
                        return;
                    }
                    if event.pressed_button != Some(MouseButton::Left) || !window.is_window_active()
                    {
                        release(window, cx);
                        return;
                    }
                    if let Some(f) = &drag {
                        f(event, window, cx);
                    }
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture && event.button == MouseButton::Left {
                    release(window, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// 拖拽后的宽度：夹在中栏最小宽度与容器上限之间。
pub fn clamp_drag(start: f32, delta: f32, min: f32, max: f32) -> f32 {
    (start + delta).clamp(min, max.max(min))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_clamps_to_both_limits() {
        assert_eq!(clamp_drag(300.0, 50.0, 220.0, 480.0), 350.0);
        assert_eq!(clamp_drag(300.0, -500.0, 220.0, 480.0), 220.0);
        assert_eq!(clamp_drag(300.0, 900.0, 220.0, 480.0), 480.0);
    }

    #[test]
    fn degenerate_max_never_inverts_the_range() {
        assert_eq!(
            clamp_drag(300.0, 0.0, 260.0, 100.0),
            260.0,
            "上限小于下限时收敛到下限，不得产生反向区间"
        );
    }
}
