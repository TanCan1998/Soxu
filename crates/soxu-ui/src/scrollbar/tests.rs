//! 滚动条纯几何、透明度与嵌套滚轮边界回归。

use std::time::{Duration, Instant};

use gpui::{Bounds, Pixels, ScrollEvent, ScrollHandle, Window, point, px, size};

use super::chain::{chain_vertical, scroll_result};
use super::geometry::{geometry, geometry_h, offset_at};
use super::{FADE, HOLD, THUMB_MIN, TRACK_INSET, bar_opacity, opacity};

use super::*;

fn track() -> Bounds<Pixels> {
    Bounds::new(point(px(500.0), px(100.0)), size(px(11.0), px(400.0)))
}

#[test]
fn bar_rests_hidden_and_holds_after_scrolling() {
    assert_eq!(opacity(None, false, false), 0.0);
    assert_eq!(opacity(Some(Duration::ZERO), false, false), 1.0);
    assert_eq!(
        opacity(Some(HOLD - Duration::from_millis(1)), false, false),
        1.0
    );
    let fading = opacity(Some(HOLD + FADE / 2), false, false);
    assert!(
        (0.4..0.6).contains(&fading),
        "淡出中段应约半透明，实际 {fading}"
    );
    assert_eq!(opacity(Some(HOLD + FADE * 10), false, false), 0.0);
}

#[test]
fn pinned_bar_stays_visible_without_scrolling() {
    assert_eq!(bar_opacity(None, false, false, true), 1.0);
    assert_eq!(bar_opacity(Some(HOLD + FADE * 10), false, false, true), 1.0);
    let state = ScrollbarState::default();
    assert!(!state.is_pinned());
    state.pin_visible();
    assert!(state.is_pinned());
}

#[test]
fn hovering_or_dragging_pins_the_bar() {
    assert_eq!(opacity(Some(HOLD + FADE * 10), true, false), 1.0);
    assert_eq!(opacity(Some(HOLD + FADE * 10), false, true), 1.0);
    assert_eq!(opacity(None, false, true), 1.0);
}

#[test]
fn first_offset_only_seeds_the_baseline() {
    let state = ScrollbarState::default();
    let now = Instant::now();
    state.observe(px(4000.0), now);
    assert!(state.last_scroll.get().is_none(), "首帧不应闪烁滚动条");
    state.observe(px(3900.0), now);
    assert!(state.last_scroll.get().is_some());
    state.last_scroll.set(None);
    state.observe(px(3900.2), now);
    assert!(state.last_scroll.get().is_none());
}

#[test]
fn non_scrolling_surface_has_no_thumb() {
    assert!(geometry(track(), px(400.0), Pixels::ZERO, Pixels::ZERO, px(5.0)).is_none());
    assert!(geometry(track(), Pixels::ZERO, px(900.0), Pixels::ZERO, px(5.0)).is_none());
}

#[test]
fn thumb_reflects_visible_fraction_and_round_trips() {
    let track = track();
    let geometry =
        geometry(track, px(400.0), px(1200.0), px(600.0), px(5.0)).expect("夹具必须产生可滚动几何");
    assert_eq!(geometry.thumb.size.height, px(100.0));
    assert_eq!(geometry.travel, px(300.0));
    assert_eq!(geometry.thumb.top(), track.top() + px(150.0));
    assert_eq!(
        offset_at(track.top(), geometry.thumb.top(), &geometry),
        px(600.0)
    );
}

#[test]
fn tiny_fraction_keeps_a_grabbable_thumb_and_clamps_ends() {
    let track = track();
    let geometry = geometry(track, px(400.0), px(100_000.0), px(50_000.0), px(5.0))
        .expect("夹具必须产生可滚动几何");
    assert_eq!(geometry.thumb.size.height, px(THUMB_MIN));
    assert_eq!(
        offset_at(track.top(), track.top() - px(9999.0), &geometry),
        Pixels::ZERO
    );
    assert_eq!(
        offset_at(track.top(), track.bottom() + px(9999.0), &geometry),
        px(100_000.0)
    );
}

#[test]
fn horizontal_mirrors_the_vertical_mapping() {
    let track = Bounds::new(point(px(100.0), px(500.0)), size(px(400.0), px(11.0)));
    let geometry = geometry_h(track, px(400.0), px(1200.0), px(600.0), px(5.0))
        .expect("夹具必须产生可滚动几何");
    assert_eq!(geometry.thumb.size.width, px(100.0));
    assert_eq!(geometry.thumb.left(), track.left() + px(150.0));
    assert_eq!(
        offset_at(track.left(), geometry.thumb.left(), &geometry),
        px(600.0)
    );
    assert_eq!(geometry.thumb.bottom(), track.bottom() - px(TRACK_INSET));
}

#[gpui::test]
fn wheel_reaching_inner_edge_does_not_move_the_outer_surface(cx: &mut gpui::TestAppContext) {
    use gpui::{
        Context, InteractiveElement as _, Modifiers, ParentElement as _, Render, ScrollDelta,
        StatefulInteractiveElement as _, TouchPhase, div,
    };

    struct Host {
        outer: ScrollHandle,
        inner: ScrollHandle,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let inner = div()
                .id("inner")
                .h(px(100.0))
                .w(px(120.0))
                .overflow_y_scroll()
                .track_scroll(&self.inner)
                .child(div().h(px(400.0)));
            div()
                .id("outer")
                .h(px(160.0))
                .w(px(160.0))
                .overflow_y_scroll()
                .track_scroll(&self.outer)
                .child(chain_vertical(inner, &self.inner))
                .child(div().h(px(350.0)))
        }
    }

    let (host, cx) = cx.add_window_view(|_, _| Host {
        outer: ScrollHandle::new(),
        inner: ScrollHandle::new(),
    });
    let (outer, inner) = host.read_with(cx, |host, _| (host.outer.clone(), host.inner.clone()));
    let position = point(px(20.0), px(20.0));
    cx.simulate_mouse_move(position, None, Modifiers::default());
    let scroll = |cx: &mut gpui::VisualTestContext, delta: f32| {
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.0), px(delta))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        })
    };
    scroll(cx, -50.0);
    assert_eq!(inner.offset().y, px(-50.0));
    scroll(cx, -400.0);
    assert_eq!(inner.offset().y, -inner.max_offset().y);
    assert_eq!(outer.offset().y, px(0.0));
    scroll(cx, -40.0);
    assert_eq!(inner.offset().y, -inner.max_offset().y);
    assert_eq!(outer.offset().y, px(-40.0), "下一笔向外滚应交给外层");
}

/// 常亮滚动条独占右侧留白：内容视口停在轨道左侧并保留净距；未 pin 的既有布局不变。
#[gpui::test]
fn pinned_scroll_area_reserves_gutter_and_unpinned_layout_is_unchanged(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, div};

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let pinned_content = div()
                .id("pinned-content")
                .debug_selector(|| "pinned-content".into())
                .child(div().w_full().h(px(400.0)));
            let plain_content = div()
                .id("plain-content")
                .debug_selector(|| "plain-content".into())
                .child(div().w_full().h(px(400.0)));
            div()
                .flex()
                .flex_row()
                .gap(px(20.0))
                .child(
                    div().w(px(240.0)).child(
                        ScrollArea::new("pinned-area", pinned_content)
                            .max_height(px(100.0))
                            .always_show_scrollbar()
                            .debug_track_selector("pinned-track"),
                    ),
                )
                .child(
                    div()
                        .w(px(240.0))
                        .child(ScrollArea::new("plain-area", plain_content).max_height(px(100.0))),
                )
        }
    }

    let (_host, cx) = cx.add_window_view(|_, _| Host);
    cx.run_until_parked();
    let pinned_content = cx.debug_bounds("pinned-content").expect("常亮内容视口");
    let pinned_track = cx.debug_bounds("pinned-track").expect("常亮轨道");
    let plain_content = cx.debug_bounds("plain-content").expect("普通内容视口");
    assert!(
        pinned_content.right() <= pinned_track.left(),
        "常亮内容右缘 {} 不得进入轨道左缘 {}",
        pinned_content.right(),
        pinned_track.left()
    );
    assert!(
        (pinned_content.size.width - px(240.0 - PINNED_GUTTER_WIDTH)).abs() <= px(0.01),
        "常亮内容必须预留轨道与净距：width={}",
        pinned_content.size.width
    );
    assert!(
        (pinned_track.left() - pinned_content.right() - px(PINNED_GUTTER_WIDTH - TRACK_WIDTH))
            .abs()
            <= px(0.01),
        "内容与轨道之间必须保留 2px 净距：content={pinned_content:?} track={pinned_track:?}"
    );
    assert!(
        (plain_content.size.width - px(240.0)).abs() <= px(0.01),
        "未 pin 的滚动区不得被改变宽度：width={}",
        plain_content.size.width
    );
}

#[test]
fn nesting_chains_only_at_the_boundary() {
    let max = px(400.0);
    assert_eq!(
        scroll_result(px(-100.0), px(-900.0), max),
        (px(-400.0), true)
    );
    assert_eq!(
        scroll_result(px(-400.0), px(-900.0), max),
        (px(-400.0), false)
    );
    assert_eq!(
        scroll_result(px(-400.0), px(-300.0), max),
        (px(-300.0), true)
    );
    assert_eq!(scroll_result(px(0.0), px(200.0), max), (px(0.0), false));
    assert_eq!(
        scroll_result(px(0.0), px(-200.0), px(0.0)),
        (px(0.0), false)
    );
}
