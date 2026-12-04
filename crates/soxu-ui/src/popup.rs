//! 锚点浮层：原生 `deferred(anchored(..))` 定位，点外关闭，两帧后取焦，按工作区边界钳制。

use gpui::{
    App, Bounds, Deferred, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Pixels, Point, Size, Window, anchored, deferred, div, point, px,
};

/// 把浮层左上角钳制在可见工作区内；下方放不下时向上翻转。
pub fn place(
    anchor: Point<Pixels>,
    panel: Size<Pixels>,
    work_area: Bounds<Pixels>,
    gap: Pixels,
) -> Point<Pixels> {
    let x = anchor
        .x
        .min(work_area.right() - panel.width - gap)
        .max(work_area.left() + gap);
    let below = anchor.y + gap;
    let above = anchor.y - panel.height - gap;
    let y = if below + panel.height > work_area.bottom() - gap && above > work_area.top() + gap {
        above
    } else {
        below
            .min(work_area.bottom() - panel.height - gap)
            .max(work_area.top() + gap)
    };
    point(x, y)
}

/// 锚在 `position` 的浮层；定位由原生 `anchored` 完成，并留 8px 屏幕边距。
pub fn floating(position: Point<Pixels>, panel: impl IntoElement) -> Deferred {
    deferred(
        anchored()
            .position(position)
            .snap_to_window_with_margin(px(8.0))
            .child(panel),
    )
}

/// 点外关闭：只有带 `id` 的元素能接收该事件，因此浮层内容统一经此包装。
pub fn dismissible(
    id: impl Into<ElementId>,
    panel: impl IntoElement,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .occlude()
        .on_mouse_down_out(move |_, window, cx| on_dismiss(window, cx))
        .child(panel)
}

/// 两帧后再取焦：首帧完成布局，第二帧焦点才稳定落在浮层内部。
pub fn focus_after_layout(focus: FocusHandle, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, cx| {
            if focus.is_rendered(window) && !focus.contains_focused(window, cx) {
                focus.focus(window, cx);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn area() -> Bounds<Pixels> {
        Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)))
    }

    #[gpui::test]
    fn floating_menu_blocks_clicks_and_scroll_at_the_underlying_surface(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{
            Context, Modifiers, MouseButton, Render, ScrollDelta, ScrollEvent, ScrollSource,
            Styled, TouchPhase,
        };

        #[derive(Default)]
        struct Host {
            clicks: usize,
            scrolls: usize,
            dismissed: usize,
        }
        impl Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let host = cx.weak_entity();
                div()
                    .size_full()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.clicks += 1),
                    )
                    .on_scroll(cx.listener(|this, _: &ScrollEvent, _, _| this.scrolls += 1))
                    .child(floating(
                        point(px(50.0), px(50.0)),
                        dismissible("test-menu", div().size(px(80.0)), move |_, cx| {
                            let _ = host.update(cx, |host, _| host.dismissed += 1);
                        }),
                    ))
            }
        }
        let (host, cx) = cx.add_window_view(|_, _| Host::default());
        let inside = point(px(70.0), px(70.0));
        let outside = point(px(10.0), px(10.0));
        let wheel = |cx: &mut gpui::VisualTestContext, position| {
            cx.simulate_mouse_move(position, None, Modifiers::default());
            cx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.0), px(-20.0))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                source: ScrollSource::Pointer,
            });
        };
        cx.simulate_click(inside, Modifiers::default());
        wheel(cx, inside);
        assert_eq!(
            host.read_with(cx, |host, _| (host.clicks, host.scrolls, host.dismissed)),
            (0, 0, 0)
        );
        wheel(cx, outside);
        cx.simulate_click(outside, Modifiers::default());
        assert_eq!(
            host.read_with(cx, |host, _| (host.clicks, host.scrolls, host.dismissed)),
            (1, 1, 1)
        );
    }

    #[test]
    fn panel_stays_inside_the_work_area_on_both_axes() {
        let placed = place(
            point(px(780.0), px(20.0)),
            size(px(200.0), px(120.0)),
            area(),
            px(6.0),
        );
        assert!(placed.x + px(200.0) <= px(800.0));
        assert_eq!(placed.y, px(26.0), "空间足够时在锚点下方展开");
    }

    #[test]
    fn panel_flips_above_when_there_is_no_room_below() {
        let placed = place(
            point(px(100.0), px(560.0)),
            size(px(200.0), px(150.0)),
            area(),
            px(6.0),
        );
        assert!(
            placed.y + px(150.0) <= px(600.0),
            "必须是向上翻转而不是越界"
        );
        assert!(placed.y >= px(0.0));
    }

    #[test]
    fn panel_taller_than_the_area_is_pinned_to_the_top() {
        let placed = place(
            point(px(10.0), px(300.0)),
            size(px(200.0), px(900.0)),
            area(),
            px(6.0),
        );
        assert_eq!(placed.y, px(6.0));
    }
}
