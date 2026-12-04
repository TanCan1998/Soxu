//! 叠加式滚动条与嵌套滚轮边界传递。
//!
//! 滚动条不参与布局，只按几何绘制一个滑块；滑块在滚动后短暂停留再淡出，指针悬停或拖拽时
//! 常亮。几何与透明度都是纯函数，可直接单测。嵌套滚轮到达末端时把事件交回外层容器，
//! 内容不足一屏时同样放行，避免短区块把页面滚轮吃掉。

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, BorderStyle, Bounds, IntoElement, ListState, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollEvent, ScrollHandle, Styled, Window, canvas, point, px,
    quad, size,
};

use crate::theme::Palette;

const TRACK_WIDTH: f32 = 11.0;
const THUMB_WIDTH: f32 = 5.0;
const THUMB_WIDTH_ACTIVE: f32 = 8.0;
const THUMB_MIN: f32 = 28.0;
const TRACK_INSET: f32 = 2.0;

/// 滚动后保持常亮的时间，以及随后淡出的时长。
pub const HOLD: Duration = Duration::from_millis(900);
pub const FADE: Duration = Duration::from_millis(350);

/// 独立于滚动内容的滚动条叠加层，随宿主 id 保留滚动条与原生滚动句柄。
#[derive(gpui::IntoElement)]
pub struct ScrollArea {
    id: gpui::ElementId,
    content: gpui::Stateful<gpui::Div>,
    handle: Option<ScrollHandle>,
    state: Option<Rc<ScrollbarState>>,
    max_height: Option<Pixels>,
    measure: Option<gpui::AnyElement>,
}

impl ScrollArea {
    /// 填满父容器剩余高度；可用 `max_height` 改为按内容增高。
    pub fn new(id: impl Into<gpui::ElementId>, content: gpui::Stateful<gpui::Div>) -> Self {
        Self {
            id: id.into(),
            content,
            handle: None,
            state: None,
            max_height: None,
            measure: None,
        }
    }

    /// 复用宿主持有的句柄，例如终端自动滚到底。
    pub fn track(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// 绑定宿主持久持有的滚动条状态，跨卸载保留滚动反馈。
    pub fn scrollbar_state(mut self, state: &Rc<ScrollbarState>) -> Self {
        self.state = Some(state.clone());
        self
    }

    /// 高度随内容增长，达到上限后开启内部滚动。
    pub fn max_height(mut self, max_height: Pixels) -> Self {
        self.max_height = Some(max_height);
        self
    }

    /// 在与滚动内容隔离的外层测量可视区。
    pub fn measure(mut self, measure: impl IntoElement) -> Self {
        self.measure = Some(measure.into_any_element());
        self
    }
}

impl gpui::RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui::{ParentElement as _, StatefulInteractiveElement as _};
        let saved = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            (ScrollHandle::new(), ScrollbarState::new())
        });
        let (saved_handle, state) = saved.read(cx);
        let handle = self.handle.unwrap_or_else(|| saved_handle.clone());
        let state = self.state.as_ref().unwrap_or(state);
        let mut content = self.content.overflow_y_scroll().track_scroll(&handle);
        let mut viewport = gpui::div().relative().w_full().min_w_0();
        if let Some(height) = self.max_height {
            content = content.max_h(height);
        } else {
            viewport = viewport.flex_1().min_h_0().flex().flex_col();
            content = content.flex_1().min_h_0();
        }
        viewport
            .child(chain_vertical(content, &handle))
            .children(self.measure)
            .child(vertical(&handle, state))
    }
}

/// 每个可滚动区域持有一个，跨帧保存拖拽、悬停与揭示计时。
#[derive(Debug, Default)]
pub struct ScrollbarState {
    grab_offset: Cell<Option<f32>>,
    hovered: Cell<bool>,
    last_scroll: Cell<Option<Instant>>,
    last_offset: Cell<Option<Pixels>>,
    fade_armed: Cell<bool>,
}

impl ScrollbarState {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    pub fn is_grabbed(&self) -> bool {
        self.grab_offset.get().is_some()
    }

    /// 拖拽或悬停期间，下层滚轮监听必须忽略这些事件。
    pub fn engaged(&self) -> bool {
        self.hovered.get() || self.is_grabbed()
    }

    fn observe(&self, offset: Pixels, now: Instant) {
        if let Some(previous) = self.last_offset.replace(Some(offset))
            && (offset - previous).abs() > px(0.5)
        {
            self.last_scroll.set(Some(now));
        }
    }
}

/// 常亮、停留或淡出中的透明度。
pub fn opacity(since_scroll: Option<Duration>, hovered: bool, grabbed: bool) -> f32 {
    if hovered || grabbed {
        return 1.0;
    }
    let Some(elapsed) = since_scroll else {
        return 0.0;
    };
    if elapsed < HOLD {
        return 1.0;
    }
    (1.0 - (elapsed - HOLD).as_secs_f32() / FADE.as_secs_f32()).clamp(0.0, 1.0)
}

/// 滑块几何：`travel` 是滑块可移动的距离。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub thumb: Bounds<Pixels>,
    pub travel: Pixels,
    pub max_offset: Pixels,
}

fn geometry(
    track: Bounds<Pixels>,
    viewport: Pixels,
    max_offset: Pixels,
    offset: Pixels,
    thumb_width: Pixels,
) -> Option<Geometry> {
    if viewport <= Pixels::ZERO || max_offset <= px(0.5) || track.size.height <= Pixels::ZERO {
        return None;
    }
    let thumb_height = (track.size.height * (viewport / (viewport + max_offset)))
        .max(px(THUMB_MIN))
        .min(track.size.height);
    let travel = (track.size.height - thumb_height).max(Pixels::ZERO);
    let progress = (offset / max_offset).clamp(0.0, 1.0);
    Some(Geometry {
        thumb: Bounds::new(
            point(
                track.right() - thumb_width - px(TRACK_INSET),
                track.top() + travel * progress,
            ),
            size(thumb_width, thumb_height),
        ),
        travel,
        max_offset,
    })
}

fn geometry_h(
    track: Bounds<Pixels>,
    viewport: Pixels,
    max_offset: Pixels,
    offset: Pixels,
    thickness: Pixels,
) -> Option<Geometry> {
    if viewport <= Pixels::ZERO || max_offset <= px(0.5) || track.size.width <= Pixels::ZERO {
        return None;
    }
    let thumb_width = (track.size.width * (viewport / (viewport + max_offset)))
        .max(px(THUMB_MIN))
        .min(track.size.width);
    let travel = (track.size.width - thumb_width).max(Pixels::ZERO);
    let progress = (offset / max_offset).clamp(0.0, 1.0);
    Some(Geometry {
        thumb: Bounds::new(
            point(
                track.left() + travel * progress,
                track.bottom() - thickness - px(TRACK_INSET),
            ),
            size(thumb_width, thickness),
        ),
        travel,
        max_offset,
    })
}

fn offset_at(start: Pixels, thumb_start: Pixels, geometry: &Geometry) -> Pixels {
    if geometry.travel <= Pixels::ZERO {
        return Pixels::ZERO;
    }
    geometry.max_offset * ((thumb_start - start) / geometry.travel).clamp(0.0, 1.0)
}

/// 可滚动表面需要暴露的最小契约；偏移一律报告为「已向下/向右的距离」。
pub trait Scrollable {
    fn viewport_height(&self) -> Pixels;
    fn max_offset(&self) -> Pixels;
    fn scrolled(&self) -> Pixels;
    fn scroll_to(&self, offset: Pixels);
}

impl Scrollable for ListState {
    fn viewport_height(&self) -> Pixels {
        self.viewport_bounds().size.height
    }

    fn max_offset(&self) -> Pixels {
        self.max_offset_for_scrollbar().y
    }

    fn scrolled(&self) -> Pixels {
        -self.scroll_px_offset_for_scrollbar().y
    }

    fn scroll_to(&self, offset: Pixels) {
        self.set_offset_from_scrollbar(point(Pixels::ZERO, -offset));
    }
}

impl Scrollable for ScrollHandle {
    fn viewport_height(&self) -> Pixels {
        self.bounds().size.height
    }

    fn max_offset(&self) -> Pixels {
        ScrollHandle::max_offset(self).y
    }

    fn scrolled(&self) -> Pixels {
        -self.offset().y
    }

    fn scroll_to(&self, offset: Pixels) {
        let x = self.offset().x;
        self.set_offset(Point::new(x, -offset));
    }
}

pub trait HorizontalScrollable {
    fn viewport_width(&self) -> Pixels;
    fn max_offset_x(&self) -> Pixels;
    fn scrolled_x(&self) -> Pixels;
    fn scroll_to_x(&self, offset: Pixels);
}

impl HorizontalScrollable for ScrollHandle {
    fn viewport_width(&self) -> Pixels {
        self.bounds().size.width
    }

    fn max_offset_x(&self) -> Pixels {
        ScrollHandle::max_offset(self).x
    }

    fn scrolled_x(&self) -> Pixels {
        -self.offset().x
    }

    fn scroll_to_x(&self, offset: Pixels) {
        let y = self.offset().y;
        self.set_offset(Point::new(-offset, y));
    }
}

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
            let alpha = opacity(since, bar.hovered.get(), bar.is_grabbed());
            if alpha > 0.0 {
                window.paint_quad(quad(
                    geometry.thumb,
                    thumb_width / 2.0,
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

fn scroll_result(before: Pixels, native: Pixels, max: Pixels) -> (Pixels, bool) {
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
    if max <= px(0.5) {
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

#[cfg(test)]
mod tests {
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
        let geometry = geometry(track, px(400.0), px(1200.0), px(600.0), px(5.0))
            .expect("夹具必须产生可滚动几何");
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
}
