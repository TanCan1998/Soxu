//! 嵌套滚轮的边界传递：内层只有在本次手势确实被消费时才拦截事件。

use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, Pixels, ScrollEvent, ScrollHandle, Styled, Window, canvas, point, px};

use super::EPSILON_PX;

/// 为原生纵向滚动容器启用边界传递。内层只要在本次滚动方向上还有余量，就独占整个事件。
pub fn chain_vertical(
    content: gpui::Stateful<gpui::Div>,
    handle: &ScrollHandle,
) -> gpui::Stateful<gpui::Div> {
    use gpui::{DispatchPhase, InteractiveElement as _, ParentElement as _};

    let start = Rc::new(Cell::new(px(0.0)));
    let capture_start = start.clone();
    let capture_handle = handle.clone();
    let bubble_handle = handle.clone();
    content
        .relative()
        .child(
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    window.on_mouse_event(move |_: &ScrollEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture {
                            capture_start.set(capture_handle.offset().y);
                        }
                    });
                },
            )
            .absolute()
            .size_0(),
        )
        .on_scroll(move |_, _, cx| contain_scroll(&bubble_handle, start.get(), cx))
}

fn contain_scroll(handle: &ScrollHandle, before: Pixels, cx: &mut App) {
    // GPUI 的原生滚动先在冒泡阶段应用未裁剪的增量，下一次布局才钳制。捕获阶段保存
    // 原始偏移，因此一笔滚到端点仍由内层消费，下一笔向外滚才交给父容器。
    let mut offset = handle.offset();
    let (next, consumed) = scroll_result(before, offset.y, handle.max_offset().y);
    if next != offset.y {
        offset.y = next;
        handle.set_offset(offset);
    }
    if consumed {
        cx.stop_propagation();
    }
}

pub(crate) fn scroll_result(before: Pixels, native: Pixels, max: Pixels) -> (Pixels, bool) {
    let next = native.clamp(-max, px(0.0));
    (next, next != before.clamp(-max, px(0.0)))
}

/// 横向滚动面的边界传递：仅当这次手势确实由本面消费时才拦截。
pub fn contain_horizontal_scroll(
    handle: &ScrollHandle,
    event: &ScrollEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let max = handle.max_offset().x;
    if max <= px(EPSILON_PX) {
        return;
    }
    let delta = event.delta.pixel_delta(window.line_height());
    if delta.x != Pixels::ZERO {
        if delta.x.abs() > delta.y.abs() {
            let offset = handle.offset().x;
            let taken = if delta.x > Pixels::ZERO {
                offset < px(0.0)
            } else {
                offset > -max
            };
            if taken {
                cx.stop_propagation();
            }
        }
        return;
    }
    if !event.modifiers.shift {
        return;
    }
    let offset = handle.offset();
    let scrolled = -offset.x;
    let next = (scrolled - delta.y).clamp(Pixels::ZERO, max);
    if next == scrolled {
        return;
    }
    handle.set_offset(point(-next, offset.y));
    cx.stop_propagation();
    window.request_animation_frame();
}
