//! 折叠面板：受控 / 非受控展开、200ms 入 / 150ms 出高度过渡与减弱动效降级。

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, RenderOnce, SharedString, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::common::*;
use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::motion::inert;
use crate::theme::{state as theme_state, tokens};

/// 展开时长。
pub const COLLAPSIBLE_OPEN_MS: u64 = 200;
/// 收起时长。
pub const COLLAPSIBLE_CLOSE_MS: u64 = 150;

/// 折叠动画阶段。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Closed,
    Opening(f32),
    Open,
    Closing(f32),
}

/// 折叠面板跨帧状态：目标开关、计时、已测内容高度。
pub struct CollapsibleState {
    open: bool,
    since: Instant,
    measured: Pixels,
}

impl CollapsibleState {
    /// 创建收起状态。
    ///
    /// 以静止的 [`Phase::Closed`] 起步：将计时起点前移一个收起时长，避免首帧
    /// 误入 [`Phase::Closing`] 而挂出退场遮罩、正文与无效动画帧请求
    /// （与 `PresenceClock::new` 的收起态同义）。
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            open: false,
            since: now
                .checked_sub(Duration::from_millis(COLLAPSIBLE_CLOSE_MS))
                .unwrap_or(now),
            measured: px(0.0),
        }
    }

    /// 记录内容自然高度（由 `PrepaintMeasure` 回传）。
    pub fn set_measured(&mut self, height: Pixels) {
        if height > px(0.0) {
            self.measured = height;
        }
    }
}

impl Default for CollapsibleState {
    fn default() -> Self {
        Self::new()
    }
}

fn phase(state: &CollapsibleState, now: Instant, reduced: bool) -> Phase {
    if reduced {
        return if state.open {
            Phase::Open
        } else {
            Phase::Closed
        };
    }
    if state.open {
        let progress = elapsed(state.since, now, COLLAPSIBLE_OPEN_MS);
        if progress >= 1.0 {
            Phase::Open
        } else {
            Phase::Opening(progress)
        }
    } else {
        let progress = elapsed(state.since, now, COLLAPSIBLE_CLOSE_MS);
        if progress >= 1.0 {
            Phase::Closed
        } else {
            Phase::Closing(progress)
        }
    }
}

fn elapsed(started: Instant, now: Instant, total_ms: u64) -> f32 {
    if total_ms == 0 {
        return 1.0;
    }
    (now.saturating_duration_since(started).as_secs_f32() * 1000.0 / total_ms as f32)
        .clamp(0.0, 1.0)
}

/// 可折叠分区：标题行常驻，内容按高度过渡展开 / 收起。
#[derive(gpui::IntoElement)]
pub struct Collapsible {
    id: ElementId,
    state: gpui::Entity<CollapsibleState>,
    title: SharedString,
    icon: Option<Icon>,
    on_toggle: Option<ToggleHandler>,
    content: Option<AnyElement>,
    controlled: Option<bool>,
}

impl Collapsible {
    /// 以稳定 id、标题与跨帧状态创建折叠面板。
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        state: &gpui::Entity<CollapsibleState>,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            title: title.into(),
            icon: None,
            on_toggle: None,
            content: None,
            controlled: None,
        }
    }

    /// 受控开关：由宿主决定展开状态。
    pub fn open(mut self, open: bool) -> Self {
        self.controlled = Some(open);
        self
    }

    /// 标题前导图标。
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 展开 / 收起请求回调。
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    /// 折叠内容。
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
}

impl RenderOnce for Collapsible {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let reduced = cx.reduce_motion();
        let now = Instant::now();
        if let Some(target) = self.controlled
            && self.state.read(cx).open != target
        {
            self.state.update(cx, |state, cx| {
                state.open = target;
                state.since = Instant::now();
                cx.notify();
            });
        }
        let phase = phase(self.state.read(cx), now, reduced);
        let measured = self.state.read(cx).measured;
        let opacity = phase_opacity(phase);
        let measured_px: f32 = measured.into();
        let clip_height = match phase {
            Phase::Closed => Some(px(0.0)),
            // 稳定展开由内容撑开，不必等预绘制回传高度（包括减弱动效的首帧）。
            Phase::Open => None,
            Phase::Opening(t) => Some(px(measured_px * ease_out_expo(t))),
            Phase::Closing(t) => Some(px(measured_px * (1.0 - t))),
        };
        if phase != Phase::Closed && phase != Phase::Open {
            window.request_animation_frame();
        }
        let on_toggle = self.on_toggle.clone();
        let state = self.state.clone();
        let open = state.read(cx).open;
        let content_state = state.downgrade();

        div()
            .id(self.id.clone())
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .id(SharedString::from(format!(
                        "collapsible-header-{:?}",
                        self.id
                    )))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(tokens::sizing::DOCK_PILL_HEIGHT_PX))
                    .px(px(8.0))
                    .rounded(px(tokens::radius::RADIUS_SM_PX))
                    .cursor_pointer()
                    .a11y_button(self.title.clone())
                    .hover(|style| style.bg(palette.interaction_hover))
                    .child(
                        Icon::ChevronRight
                            .render(14.0, palette.text_tertiary)
                            .flex_none(),
                    )
                    .when_some(self.icon, |row, icon| {
                        row.child(icon.render(16.0, palette.text_secondary))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(tokens::typography::TEXT_BODY_PX))
                            .text_color(palette.text_primary)
                            .child(self.title.clone()),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        let next = !open;
                        state.update(cx, |state, cx| {
                            state.open = next;
                            state.since = Instant::now();
                            cx.notify();
                        });
                        if let Some(handler) = on_toggle.clone() {
                            handler(next, window, cx);
                        }
                    }),
            )
            .child(
                div()
                    .when_some(clip_height, |slot, height| slot.h(height))
                    .overflow_hidden()
                    .w_full()
                    .min_w_0()
                    .opacity(opacity)
                    .when(phase != Phase::Closed, |slot| {
                        slot.child(
                            // 内层按自然高度布局；只有外层随动画裁切。
                            div()
                                .relative()
                                .px(px(8.0))
                                .pb(px(6.0))
                                .child(self.content.unwrap_or_else(|| div().into_any_element()))
                                .child(crate::measure::PrepaintMeasure::new(
                                    move |bounds, _, cx| {
                                        // 开合过渡本来就请求下一帧；测量缓存不额外触发重绘。
                                        let _ = content_state.update(cx, |state, _| {
                                            state.set_measured(bounds.size.height);
                                        });
                                    },
                                )),
                        )
                    })
                    .when(matches!(phase, Phase::Closing(_)), |slot| {
                        slot.child(inert())
                    }),
            )
    }
}

/// 内容不透明度：展开渐显，收起从 `1` 渐隐到 `0`（与 `motion::Presence` 退场同义）。
fn phase_opacity(phase: Phase) -> f32 {
    match phase {
        Phase::Closed => 0.0,
        Phase::Opening(t) => t.clamp(0.0, 1.0),
        Phase::Open => 1.0,
        Phase::Closing(t) => (1.0 - t).clamp(0.0, 1.0),
    }
}

fn ease_out_expo(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * t)
    }
}

#[cfg(test)]
#[path = "collapsible_tests.rs"]
mod tests;
