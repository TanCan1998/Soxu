//! 悬停展开坞，支持键盘激活、触控固定、浮层锁定与 220ms 横展 / 收起过渡。

use std::time::{Duration, Instant};

use gpui::{
    App, Div, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::components::tooltip::TooltipExt;
use crate::keynav::{ActivationExt, KeyStop};
use crate::measure::PrepaintMeasure;
use crate::motion::ease_out_expo;
use crate::theme::{rhythm, state, tokens};

const ENTER_DELAY: Duration = Duration::from_millis(tokens::motion::HOVER_EXPAND_DELAY_MS);
const LEAVE_DELAY: Duration = Duration::from_millis(tokens::motion::HOVER_COLLAPSE_DELAY_MS);
const DOCK_EXPAND_MS: f32 = tokens::motion::PANEL_DURATION_MS as f32;
const DOCK_TRIGGER_PX: f32 = 28.0;
const DOCK_SLIDE_PX: f32 = 4.0;

struct DockState {
    pinned: bool,
    hovered: bool,
    focus: FocusHandle,
    task: Option<gpui::Task<()>>,
    target: f32,
    from: f32,
    started: Option<Instant>,
    natural: (f32, f32),
    natural_known: bool,
    snap_next: bool,
}

impl DockState {
    fn openness(&self, now: Instant, reduced: bool) -> f32 {
        if reduced || self.started.is_none() || DOCK_EXPAND_MS <= 0.0 {
            return self.target;
        }
        let elapsed_ms = now
            .saturating_duration_since(self.started.unwrap_or(now))
            .as_secs_f32()
            * 1000.0;
        let t = (elapsed_ms / DOCK_EXPAND_MS).clamp(0.0, 1.0);
        if t >= 1.0 {
            self.target
        } else {
            self.from + (self.target - self.from) * ease_out_expo(t)
        }
    }
}

/// 单帧解析出的展开状态。
struct DockFrame {
    focus: FocusHandle,
    target: f32,
    openness: f32,
    natural: (f32, f32),
    natural_known: bool,
}

/// 悬停 40ms 后打开，移出 160ms 后关闭；展开 / 收起以 220ms 横展过渡完成。
/// 触控和键盘可直接切换固定状态。
#[derive(gpui::IntoElement)]
pub struct HoverExpandDock {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    children: Vec<gpui::AnyElement>,
    locked: bool,
    panel_below: bool,
}

impl HoverExpandDock {
    /// 使用稳定 id 创建展开坞。
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            children: Vec::new(),
            locked: false,
            panel_below: false,
        }
    }

    /// 子面板排在触发键下方（窄视口下拉胶囊）；缺省排在触发键左侧同一行。
    pub fn panel_below(mut self) -> Self {
        self.panel_below = true;
        self
    }

    /// 子浮层打开期间保留展开状态。
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    /// 追加展开后显示的控件。
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl RenderOnce for HoverExpandDock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let locked = self.locked;
        let panel_below = self.panel_below;
        let trigger_size = DOCK_TRIGGER_PX;
        let dock = window.use_keyed_state(self.id.clone(), cx, move |_, cx| DockState {
            pinned: false,
            hovered: false,
            // 显式 `track_focus` 不会自动登记标签停靠，必须把 `tab_stop` 写在焦点句柄本身。
            focus: cx.focus_handle().tab_stop(true).tab_index(0),
            task: None,
            target: 0.0,
            from: 0.0,
            started: None,
            natural: (trigger_size, trigger_size),
            natural_known: false,
            snap_next: false,
        });
        let now = cx.background_executor().now();
        let reduced = cx.reduce_motion();
        let frame = dock.update(cx, |state, _| resolve_frame(state, now, reduced, locked));
        if frame.openness != frame.target {
            window.request_animation_frame();
        }
        let expanded = frame.target > 0.5;
        let trigger = dock_trigger(
            &self.label,
            self.icon,
            dock.downgrade(),
            &frame,
            expanded,
            window,
            &palette,
        );
        let show_children = expanded || frame.openness > 0.001;
        let content = dock_content(
            trigger,
            self.children,
            show_children,
            panel_below,
            &frame,
            &dock,
            &palette,
        );
        let clip_w =
            trigger_size + (frame.natural.0.max(trigger_size) - trigger_size) * frame.openness;
        let clip_h =
            trigger_size + (frame.natural.1.max(trigger_size) - trigger_size) * frame.openness;
        let auto_size = !frame.natural_known && frame.openness >= 1.0;
        let hover_state = dock.downgrade();
        let dismiss = dock.downgrade();
        let escape = dock.downgrade();
        div()
            .id(self.id.clone())
            .debug_selector(|| "dock-root".into())
            .flex()
            .flex_row()
            .items_start()
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(if !panel_below && (expanded || frame.openness > 0.001) {
                palette.border_subtle
            } else {
                gpui::transparent_black()
            })
            .on_hover(move |hovered, _, cx| {
                let hovered = *hovered;
                let delay = if hovered { ENTER_DELAY } else { LEAVE_DELAY };
                let _ = hover_state.update(cx, |state, cx| {
                    state.task = Some(cx.spawn(async move |weak, cx| {
                        cx.background_executor().timer(delay).await;
                        let _ = weak.update(cx, |state, cx| {
                            state.hovered = hovered;
                            cx.notify();
                        });
                    }));
                });
            })
            .on_mouse_down_out(move |_, window, cx| {
                if expanded && !locked {
                    close(&dismiss, false, window, cx);
                }
            })
            .on_key_down(move |event, window, cx| {
                if expanded && !locked && event.keystroke.key == "escape" {
                    close(&escape, true, window, cx);
                    cx.stop_propagation();
                }
            })
            .child(dock_clip(content, auto_size, clip_w, clip_h))
    }
}

fn resolve_frame(state: &mut DockState, now: Instant, reduced: bool, locked: bool) -> DockFrame {
    let expanded_target = state.hovered || state.pinned || locked;
    let next_target = if expanded_target { 1.0 } else { 0.0 };
    if state.snap_next {
        // 触控 / 键盘显式固定切换立即到位，避免点击子项时被展开过渡裁切。
        state.snap_next = false;
        state.from = next_target;
        state.target = next_target;
        state.started = None;
    } else if state.target != next_target {
        state.from = state.openness(now, reduced);
        state.target = next_target;
        state.started = (!reduced).then_some(now);
    }
    let openness = state.openness(now, reduced);
    if openness == state.target {
        state.started = None;
    }
    DockFrame {
        focus: state.focus.clone(),
        target: state.target,
        openness,
        natural: state.natural,
        natural_known: state.natural_known,
    }
}

fn dock_trigger(
    label: &SharedString,
    icon: Icon,
    dock: gpui::WeakEntity<DockState>,
    frame: &DockFrame,
    expanded: bool,
    window: &Window,
    palette: &crate::theme::Palette,
) -> Stateful<Div> {
    let focus = frame.focus.clone();
    let trigger_focused = focus.is_focused(window);
    div()
        .id("dock-trigger")
        .flex()
        .items_center()
        .justify_center()
        .size(px(DOCK_TRIGGER_PX))
        .flex_none()
        .border_1()
        .border_color(gpui::transparent_black())
        .key_stop(palette.border_focus_ring)
        .track_focus(&focus)
        .debug_selector(move || {
            if trigger_focused {
                "dock-trigger-focused".into()
            } else {
                String::new()
            }
        })
        .cursor_pointer()
        .a11y_button(label.clone())
        .with_tooltip(label.clone())
        .aria_expanded(expanded)
        .on_activate(move |_, cx| {
            let _ = dock.update(cx, |state, cx| {
                state.pinned = !state.pinned;
                state.snap_next = true;
                cx.notify();
            });
        })
        .child(icon.render(16.0, palette.text_secondary))
}

fn dock_content(
    trigger: Stateful<Div>,
    children: Vec<gpui::AnyElement>,
    show_children: bool,
    panel_below: bool,
    frame: &DockFrame,
    dock: &gpui::Entity<DockState>,
    palette: &crate::theme::Palette,
) -> Div {
    let openness = frame.openness;
    let children = div()
        .debug_selector(|| "dock-panel".into())
        .flex()
        .when(panel_below, |children| {
            children
                .flex_col()
                .items_end()
                .when(show_children, |panel| {
                    panel
                        .p(px(tokens::spacing::SPACE_1_PX))
                        .rounded(px(tokens::radius::RADIUS_MD_PX))
                        .bg(palette.surface_floating)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .shadow(crate::theme::elevation::menu_elevation(palette))
                })
        })
        .when(!panel_below, |children| {
            children
                .flex_row()
                .items_start()
                .relative()
                .left(px(-DOCK_SLIDE_PX * (1.0 - openness)))
        })
        .gap(px(tokens::spacing::SPACE_1_PX))
        .opacity(openness)
        .children(if show_children { children } else { Vec::new() });
    let measure = dock.downgrade();
    let base = div()
        .relative()
        .flex()
        .flex_none()
        .when(panel_below, |content| {
            content.flex_col().items_end().gap(px(rhythm::GAP_INNER_PX))
        })
        .when(!panel_below, |content| {
            content
                .flex_row()
                .items_start()
                .gap(px(tokens::spacing::SPACE_1_PX))
        });
    let content = if panel_below {
        base.child(trigger).child(children)
    } else {
        base.child(children).child(trigger)
    };
    content.child(PrepaintMeasure::new(
        move |bounds: gpui::Bounds<Pixels>, _, cx| {
            if !show_children {
                return;
            }
            let size = (
                bounds.size.width.as_f32().max(DOCK_TRIGGER_PX),
                bounds.size.height.as_f32().max(DOCK_TRIGGER_PX),
            );
            let _ = measure.update(cx, |state, cx| {
                if !state.natural_known
                    || (state.natural.0 - size.0).abs() > 0.5
                    || (state.natural.1 - size.1).abs() > 0.5
                {
                    state.natural = size;
                    state.natural_known = true;
                    cx.notify();
                }
            });
        },
    ))
}

fn dock_clip(content: Div, auto_size: bool, clip_w: f32, clip_h: f32) -> Div {
    let clip = div()
        .debug_selector(|| "dock-clip".into())
        .relative()
        .overflow_hidden()
        .flex_none();
    if auto_size {
        clip.child(content)
    } else {
        clip.w(px(clip_w))
            .h(px(clip_h))
            .child(content.absolute().top_0().right_0())
    }
}

fn close(dock: &gpui::WeakEntity<DockState>, refocus: bool, window: &mut Window, cx: &mut App) {
    let _ = dock.update(cx, |state, cx| {
        state.task = None;
        state.pinned = false;
        state.hovered = false;
        if refocus {
            state.focus.focus(window, cx);
        }
        cx.notify();
    });
}
