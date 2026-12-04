//! 可拖拽分栏条：捕获期起拖、仅拖拽期间挂全窗监听、移出释放兜底、双击重置。

use std::rc::Rc;
use std::time::Instant;

use gpui::{
    App, CursorStyle, Div, ElementId, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Stateful, StatefulInteractiveElement, Styled,
    Window, canvas, prelude::FluentBuilder, px,
};

use crate::press;

type Handler<E> = Rc<dyn Fn(&E, &mut Window, &mut App)>;

pub struct Splitter {
    id: ElementId,
    cursor: CursorStyle,
    dragging: bool,
    thickness: f32,
    start: Option<Handler<MouseDownEvent>>,
    double_click: Option<Handler<MouseDownEvent>>,
    drag: Option<Handler<MouseMoveEvent>>,
    end: Option<Handler<()>>,
    last_press: Rc<std::cell::Cell<Option<Instant>>>,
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
            last_press: Rc::new(std::cell::Cell::new(None)),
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
    pub fn render(self, hit: Div, line: Div) -> Stateful<Div> {
        let Self {
            id,
            cursor,
            dragging,
            thickness,
            start,
            double_click,
            drag,
            end,
            last_press,
        } = self;
        let released = end.clone();
        let up_id = id.clone();
        let hovered = Rc::new(std::cell::Cell::new(false));
        let hover_flag = hovered.clone();
        hit.id(id.clone())
            .cursor(cursor)
            .on_hover(move |is_hovered, window, _| {
                if hover_flag.replace(*is_hovered) != *is_hovered {
                    window.refresh();
                }
            })
            .capture_any_mouse_down(move |event, window, cx| {
                if event.button != MouseButton::Left {
                    return;
                }
                cx.stop_propagation();
                let now = Instant::now();
                let twice = last_press.replace(Some(now)).is_some_and(|previous| {
                    press::within_double_click_window(now.duration_since(previous))
                });
                if twice {
                    if let Some(f) = &double_click {
                        f(event, window, cx);
                    }
                } else if let Some(f) = &start {
                    f(event, window, cx);
                }
                window.refresh();
            })
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                if let Some(f) = &released {
                    f(&(), window, cx);
                    window.refresh();
                }
                let _ = &up_id;
            })
            .child(draw_line(dragging, hovered, line, thickness))
            .when(dragging, |d| d.child(drag_listeners(cursor, drag, end)))
    }
}

fn draw_line(dragging: bool, hovered: Rc<std::cell::Cell<bool>>, line: Div, thickness: f32) -> Div {
    let palette_dark = crate::theme::Palette::dark();
    let accent = palette_dark.semantic_accent;
    let subtle = palette_dark.border_subtle;
    let color = if dragging {
        accent
    } else if hovered.get() {
        palette_dark.semantic_accent_border
    } else {
        subtle
    };
    line.bg(color).w(px(thickness)).h_full()
}

/// 拖拽期间才存在的全窗监听：任何位置松开都结束，指针移出窗口也结束。
fn drag_listeners(
    cursor: CursorStyle,
    drag: Option<Handler<MouseMoveEvent>>,
    end: Option<Handler<()>>,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window: &mut Window, _cx: &mut App| {
            let _ = cursor;
            window.on_mouse_event({
                let drag = drag.clone();
                let end = end.clone();
                move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    if event.pressed_button != Some(MouseButton::Left) {
                        // 指针移出窗口后松开，移动事件才先到：这里兜底结束。
                        if let Some(f) = &end {
                            f(&(), window, cx);
                            window.refresh();
                        }
                        return;
                    }
                    if let Some(f) = &drag {
                        f(event, window, cx);
                    }
                }
            });
            window.on_mouse_event({
                let end = end.clone();
                move |_: &MouseUpEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    if let Some(f) = &end {
                        f(&(), window, cx);
                        window.refresh();
                    }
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
