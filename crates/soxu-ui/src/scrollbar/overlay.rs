//! 叠加滚动条绘制：纵向贴右缘、横向贴底缘，含悬停/拖拽/淡出状态机。

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, BorderStyle, Bounds, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Styled, Window, canvas, px, quad,
};

use super::geometry::{geometry, geometry_h, offset_at};
use super::surface::{HorizontalScrollable, Scrollable};
use super::{
    HOLD, ScrollbarState, THUMB_WIDTH, THUMB_WIDTH_ACTIVE, TRACK_WIDTH, bar_opacity, opacity,
};
use crate::theme::Palette;

fn wake_for_fade(state: &Rc<ScrollbarState>, view: gpui::EntityId, delay: Duration, cx: &mut App) {
    if state.fade_armed.replace(true) {
        return;
    }
    let state = state.clone();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(delay + Duration::from_millis(16))
            .await;
        state.fade_armed.set(false);
        cx.update(|cx| cx.notify(view));
    })
    .detach();
}

fn thumb_color(active: bool, palette: Palette) -> gpui::Hsla {
    if active {
        palette.interaction_scrollbar_thumb_hover
    } else {
        palette.interaction_scrollbar_thumb
    }
}

/// 右侧叠加滚动条；父容器需要 `relative()`。
pub fn vertical<S>(surface: &S, state: &Rc<ScrollbarState>) -> impl IntoElement
where
    S: Scrollable + Clone + 'static,
{
    let surface = surface.clone();
    let bar = state.clone();
    canvas(
        |_, _, _| (),
        move |track: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
            let palette = crate::theme::state::current(cx).palette();
            let now = Instant::now();
            let owner = window.current_view();
            if !window.is_window_active() {
                bar.grab_offset.set(None);
                bar.hovered.set(false);
            }
            bar.observe(surface.scrolled(), now);
            let active = bar.hovered.get() || bar.is_grabbed();
            let thumb_width = px(if active {
                THUMB_WIDTH_ACTIVE
            } else {
                THUMB_WIDTH
            });
            let Some(geometry) = geometry(
                track,
                surface.viewport_height(),
                surface.max_offset(),
                surface.scrolled(),
                thumb_width,
            ) else {
                bar.grab_offset.set(None);
                bar.hovered.set(false);
                return;
            };
            let since = bar
                .last_scroll
                .get()
                .map(|last| now.saturating_duration_since(last));
            let pinned = bar.is_pinned();
            let alpha = bar_opacity(since, bar.hovered.get(), bar.is_grabbed(), pinned);
            if alpha > 0.0 {
                window.paint_quad(quad(
                    geometry.thumb,
                    thumb_width / 2.0,
                    thumb_color(active, palette).opacity(alpha),
                    px(0.0),
                    gpui::transparent_black(),
                    BorderStyle::default(),
                ));
                if !active && !pinned {
                    match since {
                        Some(elapsed) if elapsed < HOLD => {
                            wake_for_fade(&bar, window.current_view(), HOLD - elapsed, cx)
                        }
                        // 淡出期间逐帧重绘，透明度归零后自然停表。
                        _ if !cx.reduce_motion()
                            && window.is_window_active()
                            && window.is_visible() =>
                        {
                            window.request_animation_frame();
                        }
                        _ => {}
                    }
                }
            }

            window.on_mouse_event({
                let bar = bar.clone();
                move |event: &MouseMoveEvent, phase, _window, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    let hovering = track.contains(&event.position);
                    if bar.hovered.replace(hovering) != hovering {
                        cx.notify(owner);
                    }
                }
            });
            window.on_mouse_event({
                let bar = bar.clone();
                let surface = surface.clone();
                move |event: &MouseDownEvent, phase, _window, cx| {
                    if phase != gpui::DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !track.contains(&event.position)
                    {
                        return;
                    }
                    if geometry.thumb.contains(&event.position) {
                        bar.grab_offset
                            .set(Some(f32::from(event.position.y - geometry.thumb.top())));
                    } else {
                        let half = geometry.thumb.size.height / 2.0;
                        bar.grab_offset.set(Some(f32::from(half)));
                        surface.scroll_to(
                            offset_at(track.top(), event.position.y - half, &geometry)
                                .clamp(Pixels::ZERO, geometry.max_offset),
                        );
                    }
                    cx.notify(owner);
                }
            });
            window.on_mouse_event({
                let bar = bar.clone();
                let surface = surface.clone();
                move |event: &MouseMoveEvent, phase, _window, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    let Some(grab) = bar.grab_offset.get() else {
                        return;
                    };
                    if event.pressed_button != Some(MouseButton::Left) {
                        bar.grab_offset.set(None);
                        cx.notify(owner);
                        return;
                    }
                    surface.scroll_to(
                        offset_at(track.top(), event.position.y - px(grab), &geometry)
                            .clamp(Pixels::ZERO, geometry.max_offset),
                    );
                    cx.notify(owner);
                }
            });
            window.on_mouse_event({
                let bar = bar.clone();
                move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture
                        && event.button == MouseButton::Left
                        && bar.grab_offset.replace(None).is_some()
                    {
                        cx.notify(owner);
                    }
                }
            });
        },
    )
    .absolute()
    .top_0()
    .right_0()
    .h_full()
    .w(px(TRACK_WIDTH))
}

/// 底部叠加滚动条，用于关闭自动换行的代码表面。
pub fn horizontal<S>(surface: &S, state: &Rc<ScrollbarState>) -> impl IntoElement
where
    S: HorizontalScrollable + Clone + 'static,
{
    let surface = surface.clone();
    let bar = state.clone();
    canvas(
        |_, _, _| (),
        move |track: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
            let palette = crate::theme::state::current(cx).palette();
            let now = Instant::now();
            let owner = window.current_view();
            if !window.is_window_active() {
                bar.grab_offset.set(None);
                bar.hovered.set(false);
            }
            bar.observe(surface.scrolled_x(), now);
            let active = bar.hovered.get() || bar.is_grabbed();
            let thickness = px(if active {
                THUMB_WIDTH_ACTIVE
            } else {
                THUMB_WIDTH
            });
            let Some(geometry) = geometry_h(
                track,
                surface.viewport_width(),
                surface.max_offset_x(),
                surface.scrolled_x(),
                thickness,
            ) else {
                bar.grab_offset.set(None);
                bar.hovered.set(false);
                return;
            };
            let since = bar
                .last_scroll
                .get()
                .map(|last| now.saturating_duration_since(last));
            let alpha = opacity(since, bar.hovered.get(), bar.is_grabbed());
            if alpha > 0.0 {
                window.paint_quad(quad(
                    geometry.thumb,
                    thickness / 2.0,
                    thumb_color(active, palette).opacity(alpha),
                    px(0.0),
                    gpui::transparent_black(),
                    BorderStyle::default(),
                ));
                if !active {
                    match since {
                        Some(elapsed) if elapsed < HOLD => {
                            wake_for_fade(&bar, window.current_view(), HOLD - elapsed, cx)
                        }
                        _ if !cx.reduce_motion()
                            && window.is_window_active()
                            && window.is_visible() =>
                        {
                            window.request_animation_frame();
                        }
                        _ => {}
                    }
                }
            }
            window.on_mouse_event({
                let bar = bar.clone();
                move |event: &MouseMoveEvent, phase, _window, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    let hovering = track.contains(&event.position);
                    if bar.hovered.replace(hovering) != hovering {
                        cx.notify(owner);
                    }
                }
            });
            window.on_mouse_event({
                let bar = bar.clone();
                let surface = surface.clone();
                move |event: &MouseDownEvent, phase, _window, cx| {
                    if phase != gpui::DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !track.contains(&event.position)
                    {
                        return;
                    }
                    if geometry.thumb.contains(&event.position) {
                        bar.grab_offset
                            .set(Some(f32::from(event.position.x - geometry.thumb.left())));
                    } else {
                        let half = geometry.thumb.size.width / 2.0;
                        bar.grab_offset.set(Some(f32::from(half)));
                        surface.scroll_to_x(
                            offset_at(track.left(), event.position.x - half, &geometry)
                                .clamp(Pixels::ZERO, geometry.max_offset),
                        );
                    }
                    cx.notify(owner);
                }
            });
            window.on_mouse_event({
                let bar = bar.clone();
                let surface = surface.clone();
                move |event: &MouseMoveEvent, phase, _window, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    let Some(grab) = bar.grab_offset.get() else {
                        return;
                    };
                    if event.pressed_button != Some(MouseButton::Left) {
                        bar.grab_offset.set(None);
                        cx.notify(owner);
                        return;
                    }
                    surface.scroll_to_x(
                        offset_at(track.left(), event.position.x - px(grab), &geometry)
                            .clamp(Pixels::ZERO, geometry.max_offset),
                    );
                    cx.notify(owner);
                }
            });
            window.on_mouse_event({
                let bar = bar.clone();
                move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture
                        && event.button == MouseButton::Left
                        && bar.grab_offset.replace(None).is_some()
                    {
                        cx.notify(owner);
                    }
                }
            });
        },
    )
    .absolute()
    .bottom_0()
    .left_0()
    .w_full()
    .h(px(TRACK_WIDTH))
}
