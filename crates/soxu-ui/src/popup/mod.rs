//! 浮层子系统：锚点定位、点外关闭、两帧取焦、单活互斥与入退场动画。
//!
//! 分层：
//! - [`place`] / [`floating`] / [`dismissible`] / [`focus_after_layout`]：既有公共函数，
//!   签名与行为完全兼容；
//! - [`PopupState`]：浮层开关、触发器矩形豁免、还焦句柄、退场期与 IME 组合态守卫；
//! - [`PopupSurface`]：把 `PopupState` 渲染成 `deferred(anchored(..))` 浮层，自动四边翻转、
//!   工作区钳制、`.occlude()` 穿透阻断、160ms / 120ms 入退场与退场 `inert()`；
//! - [`Menu`] / [`MenuItem`]：完整菜单（Entry / Submenu / Header / Separator / Custom）；
//! - [`ActivePopover`]：进程级单活互斥槽，打开新浮层时自动关闭上一个非父子浮层。

mod context_menu;
mod focus;
mod menu;
mod popover;

pub use self::context_menu::ContextMenu;
pub(crate) use self::focus::focus_after_layout_if;
pub use self::focus::{focus_after_layout, restore_focus};
pub use self::menu::{Menu, MenuItem, MenuItemKind, MenuState};
pub use self::popover::{
    ActivePopover, DismissOutcome, KeyOutcome, POPUP_ENTER_MS, POPUP_EXIT_MS, PopupKey, PopupPhase,
    PopupRadius, PopupState, PopupSurface, ToggleOutcome, activate_popover,
};

/// 注册菜单键位上下文（`SoxuMenu` 与 `SoxuMenu > TextInput`）。
///
/// 必须在 `text_input` 的键位之后调用，保证浮层内的输入框优先消费文本编辑按键。
pub fn init(cx: &mut App) {
    menu::init(cx);
}

use gpui::{
    App, Bounds, Deferred, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Point, Size, Window, anchored, deferred, div, point, px,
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

    #[gpui::test]
    fn opening_a_popover_does_not_redraw_cached_siblings(cx: &mut gpui::TestAppContext) {
        use crate::redraw::{drawing, renders};
        use gpui::{AppContext as _, Context, Entity, Render, StyleRefinement, Styled as _, size};

        struct Cached;

        impl Render for Cached {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                drawing(cx.entity_id());
                div().child("static sibling")
            }
        }

        struct Host {
            cached: Entity<Cached>,
            state: Entity<PopupState>,
        }

        impl Render for Host {
            fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .child(self.cached.clone().cached(StyleRefinement::default()))
                    .child(PopupSurface::new(
                        "redraw-popup",
                        self.state.clone(),
                        point(px(24.0), px(24.0)),
                        size(px(160.0), px(120.0)),
                        |_, _| div().size(px(120.0)).into_any_element(),
                    ))
            }
        }

        let cached = cx.new(|_| Cached);
        let id = cached.entity_id();
        let (host, cx) = cx.add_window_view(|_, cx| Host {
            cached,
            state: cx.new(PopupState::new),
        });
        cx.run_until_parked();
        let before = renders(id);
        assert!(before >= 1, "首帧必须真实渲染一次");

        let state = host.read_with(cx, |host, _| host.state.clone());
        cx.update(|_, app| state.update(app, |state, cx| state.open_at(None, None, cx)));
        cx.run_until_parked();
        assert_eq!(
            renders(id),
            before,
            "开关轻量 Popover 时兄弟 `.cached()` 视图渲染增量必须为 0"
        );

        cx.update(|_, app| state.update(app, |state, cx| state.begin_close(cx)));
        cx.run_until_parked();
        assert_eq!(renders(id), before, "退场同样不得击穿兄弟缓存");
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
        assert_eq!(placed.y, px(6.0), "超高浮层钳制到工作区上边缘内侧");
    }
}
