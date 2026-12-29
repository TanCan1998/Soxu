//! 浮层渲染壳：`deferred(anchored(..))` + 四边翻转 + 穿透阻断 + 入退场动画。

use std::{rc::Rc, time::Instant};

use gpui::{
    Anchor, AnyElement, App, Bounds, ElementId, Entity, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, MouseDownEvent, ParentElement, Pixels, Point, RenderOnce,
    SharedString, Size, Styled, Window, anchored, deferred, div, prelude::FluentBuilder, px,
};

use super::{
    KeyOutcome, POPUP_MIN_HEIGHT_PX, PanelRenderer, PopupKey, PopupPhase, PopupRadius, PopupState,
    record_popup_family,
};
use crate::motion::inert;
use crate::popup::focus::focus_after_layout;
use crate::popup::place;
use crate::theme::{state as theme_state, tokens};

/// 浮层渲染壳：`deferred(anchored(..))` + 四边翻转 + 穿透阻断 + 入退场动画。
#[derive(gpui::IntoElement)]
pub struct PopupSurface {
    id: ElementId,
    state: Entity<PopupState>,
    anchor: Point<Pixels>,
    size: Size<Pixels>,
    gap: f32,
    priority: usize,
    radius: PopupRadius,
    panel: PanelRenderer,
    debug: Option<String>,
}

impl PopupSurface {
    /// 以锚点、估测面板尺寸与内容构造器创建浮层壳。
    ///
    /// 内容用闭包延迟到真正渲染帧再构造，避免浮层关闭时仍构建整棵子树。
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<PopupState>,
        anchor: Point<Pixels>,
        size: Size<Pixels>,
        panel: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            anchor,
            size,
            gap: 6.0,
            priority: 95,
            radius: PopupRadius::default(),
            panel: Rc::new(panel),
            debug: None,
        }
    }

    /// 触发器与浮层之间的间距。
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// 绘制层级；菜单 / 下拉默认 95，高于 `Dialog` 的 70。
    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }

    /// 面板圆角档位（默认 [`PopupRadius::Sm`]）。
    pub fn radius(mut self, radius: PopupRadius) -> Self {
        self.radius = radius;
        self
    }

    /// 为渲染面断言登记调试选择器（只影响测试）。
    pub fn debug_selector(mut self, selector: impl Into<String>) -> Self {
        self.debug = Some(selector.into());
        self
    }
}

fn request_popup_focus(
    state: &Entity<PopupState>,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if !state.read(cx).wants_focus() {
        return;
    }
    if focus.is_rendered(window) {
        let taken = state.update(cx, |state, _| state.take_focus_request());
        if let Some(pending) = taken {
            focus_after_layout(pending, window);
        }
    } else {
        // 减弱动效时没有入场动画帧兜底；首帧布局尚未提交也需要再渲染一帧，
        // 否则取焦请求永远不会被消费，Esc / 方向键无处可去。
        window.request_animation_frame();
        state.update(cx, |_, cx| cx.notify());
    }
}

impl RenderOnce for PopupSurface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduced = cx.reduce_motion();
        let now = Instant::now();
        let phase = self.state.read(cx).phase(now, reduced);
        if matches!(phase, PopupPhase::Closed) {
            let finished = self.state.read(cx).is_leaving();
            if finished {
                let state = self.state.clone();
                state.update(cx, |state, cx| {
                    state.finish_close(window, cx);
                });
            }
            return div().into_any_element();
        }

        if phase.is_animating() {
            window.request_animation_frame();
        }
        let palette = theme_state::current(cx).palette();
        let ui_family = crate::theme::typography::current(cx).ui_family;
        record_popup_family(&ui_family);
        let work_area = Bounds::new(Point::default(), window.viewport_size());
        let placed = place(self.anchor, self.size, work_area, px(self.gap));
        let leaving = matches!(phase, PopupPhase::Leaving(_));

        let state = self.state.clone();
        let focus = state.read(cx).focus_handle();
        // 首帧布局尚未提交时 `is_rendered` 为假；此时保留请求，下一帧再消费，
        // 否则浮层永远不会取得焦点、Esc / 方向键也就无处可去。
        request_popup_focus(&state, &focus, window, cx);
        let weak_dismiss = state.downgrade();
        let weak_keys = state.downgrade();
        // 视口高度决定菜单可用高度：扣除上下 8px 边距，超出后由内部滚动条承接。
        let max_height = (work_area.size.height - px(2.0 * self.gap)).max(px(POPUP_MIN_HEIGHT_PX));
        let debug = self.debug.clone();
        let scroll_id = SharedString::from(format!("popup-scroll-{:?}", self.id));
        let body = div()
            .id(scroll_id.clone())
            .flex()
            .flex_col()
            .min_w_0()
            .w_full()
            .debug_selector(|| "popup-scroll".into())
            .child((self.panel.as_ref())(window, cx));
        let mut surface = div()
            .id(self.id)
            .occlude()
            .flex()
            .flex_col()
            .min_w_0()
            .bg(palette.surface_floating)
            .border_1()
            .border_color(palette.border_strong)
            .shadow(crate::theme::elevation::menu_elevation(&palette))
            .rounded(self.radius.px())
            .text_color(palette.text_primary)
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .font_family(ui_family)
            .opacity(phase.opacity())
            .track_focus(&focus)
            .key_context("SoxuMenu")
            .when_some(debug, |surface, selector| {
                surface.debug_selector(move || selector.clone())
            })
            .on_mouse_down_out(move |event: &MouseDownEvent, _, cx| {
                let _ = weak_dismiss.update(cx, |state, cx| {
                    state.dismiss_on_outside(event.position, cx);
                });
            })
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                let key = match event.keystroke.key.as_ref() {
                    "escape" => Some(PopupKey::Escape),
                    "enter" => Some(PopupKey::Enter),
                    "up" => Some(PopupKey::Up),
                    "down" => Some(PopupKey::Down),
                    "home" => Some(PopupKey::Home),
                    "end" => Some(PopupKey::End),
                    "left" => Some(PopupKey::Left),
                    "right" => Some(PopupKey::Right),
                    _ => None,
                };
                let Some(key) = key else {
                    return;
                };
                let outcome = weak_keys.update(cx, |state, cx| state.handle_key(key, cx));
                if matches!(outcome, Ok(KeyOutcome::Dismissed) | Ok(KeyOutcome::Handled)) {
                    // 浮层用掉的 Esc / 方向键不再传给底层（例如时间线的 StopTurn）。
                    cx.stop_propagation();
                }
            })
            .child(
                crate::scrollbar::ScrollArea::new(
                    SharedString::from(format!("popup-scroll-area-{:?}", scroll_id)),
                    body,
                )
                .max_height(max_height),
            );
        if leaving {
            surface = surface.child(inert());
        }
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .position(placed)
                .snap_to_window_with_margin(px(8.0))
                .child(surface),
        )
        .with_priority(self.priority)
        .into_any_element()
    }
}
