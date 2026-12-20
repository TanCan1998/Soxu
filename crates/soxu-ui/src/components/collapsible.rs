//! 折叠面板：受控 / 非受控展开、200ms 入 / 150ms 出高度过渡与减弱动效降级。

use std::{rc::Rc, time::Instant};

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
    pub fn new() -> Self {
        Self {
            open: false,
            since: Instant::now(),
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
        let progress = match phase {
            Phase::Closed => 0.0,
            Phase::Opening(t) | Phase::Closing(t) => t,
            Phase::Open => 1.0,
        };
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
                    .opacity(progress.clamp(0.0, 1.0))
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

fn ease_out_expo(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::PrepaintMeasure;
    use gpui::{
        AppContext, Bounds, Context, Entity, Modifiers, Point, Render, TestAppContext,
        VisualTestContext, canvas, size,
    };
    use std::{cell::Cell, time::Duration};

    const CONTENT: Pixels = px(64.0);
    const PARTIAL_CLIP: Pixels = px(24.0);

    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Geometry {
        layout: Pixels,
        mask: Pixels,
        visible: Pixels,
    }

    impl Geometry {
        fn read(bounds: Bounds<Pixels>, window: &Window) -> Self {
            let mask = window.content_mask().bounds;
            Self {
                layout: bounds.size.height,
                mask: mask.size.height,
                visible: if bounds.right().min(mask.right()) > bounds.left().max(mask.left()) {
                    bounds.intersect(&mask).size.height
                } else {
                    px(0.0)
                },
            }
        }
    }

    #[derive(Default)]
    struct Samples {
        prepaint: Cell<Option<Geometry>>,
        paint: Cell<Option<Geometry>>,
        measure_layer: Cell<Option<Pixels>>,
        paints: Cell<usize>,
        content_center: Cell<Option<Point<Pixels>>>,
        content_clicks: Cell<usize>,
    }

    enum Mode {
        Control(Option<Pixels>),
        Product {
            state: Entity<CollapsibleState>,
            open: bool,
            height: Pixels,
        },
    }

    struct Host {
        mode: Mode,
        samples: Rc<Samples>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let prepaint = self.samples.clone();
            let paint = self.samples.clone();
            let height = match &self.mode {
                Mode::Control(_) => CONTENT,
                Mode::Product { height, .. } => *height,
            };
            let content = canvas(
                move |bounds, window, _| {
                    prepaint.prepaint.set(Some(Geometry::read(bounds, window)))
                },
                move |bounds, (), window, _| {
                    paint.paint.set(Some(Geometry::read(bounds, window)));
                    paint.content_center.set(Some(bounds.center()));
                    paint.paints.set(paint.paints.get() + 1);
                },
            )
            .h(height)
            .w(px(100.0));
            div().w(px(200.0)).child(match &self.mode {
                Mode::Control(clip) => {
                    let sink = self.samples.clone();
                    div()
                        .when_some(*clip, |slot, height| slot.h(height).overflow_hidden())
                        .child(content)
                        .child(PrepaintMeasure::new(move |bounds, _, _| {
                            sink.measure_layer.set(Some(bounds.size.height));
                        }))
                        .into_any_element()
                }
                Mode::Product { state, open, .. } => {
                    let sink = self.samples.clone();
                    Collapsible::new("g2b-vis", "Synthetic title", state)
                        .open(*open)
                        .content(
                            div().relative().child(content).child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .child("Synthetic details")
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        sink.content_clicks.set(sink.content_clicks.get() + 1);
                                    }),
                            ),
                        )
                        .into_any_element()
                }
            })
        }
    }

    fn geometry(samples: &Samples) -> Geometry {
        let painted = samples.paint.get();
        assert_eq!(samples.prepaint.get(), painted, "预绘和绘制裁切须一致");
        match painted {
            Some(geometry) => geometry,
            None => panic!("探针没有经过绘制"),
        }
    }

    #[gpui::test]
    fn controlled_open_visibility_probe(cx: &mut TestAppContext) {
        let viewport = size(px(320.0), px(240.0));
        cx.update(|app| {
            crate::init(app);
            app.set_reduce_motion(true);
        });

        // 先验证同一自然尺寸可被虚拟布局区分为完全可见、部分裁切和完全裁切。
        for (clip, expected) in [
            (None, CONTENT),
            (Some(PARTIAL_CLIP), PARTIAL_CLIP),
            (Some(px(0.0)), px(0.0)),
        ] {
            let samples = Rc::new(Samples::default());
            cx.open_window(viewport, |_, _| Host {
                mode: Mode::Control(clip),
                samples: samples.clone(),
            });
            cx.run_until_parked();
            let g = geometry(&samples);
            let layer = samples.measure_layer.get();
            eprintln!("control clip={clip:?}: {g:?}, PrepaintMeasure={layer:?}");
            assert_eq!(g.layout, CONTENT);
            assert_eq!(g.visible, expected);
            assert_eq!(layer, Some(expected));
        }

        let mut settled = Vec::new();
        for reduced in [true, false] {
            cx.update(|app| app.set_reduce_motion(reduced));
            let state = cx.new(|_| CollapsibleState::new());
            assert_eq!(cx.read(|app| state.read(app).measured), px(0.0));
            let samples = Rc::new(Samples::default());
            let window = cx.open_window(viewport, |_, _| Host {
                mode: Mode::Product {
                    state: state.clone(),
                    open: true,
                    height: CONTENT,
                },
                samples: samples.clone(),
            });
            let initial = geometry(&samples);
            let initial_measured = cx.read(|app| state.read(app).measured);
            eprintln!(
                "product reduced={reduced} initial: {initial:?}, paints={}, measured={initial_measured:?}",
                samples.paints.get(),
            );
            assert!(initial_measured > CONTENT, "首帧测量应包含正文和内边距");
            if reduced {
                assert_eq!(initial.visible, CONTENT, "减弱动效首帧无需历史测量");
            }

            if !reduced {
                // 组件使用 std::time::Instant；虚拟执行器时钟无法推进它。
                // 仅回拨本测试实体的计时起点，随后验证真实 render 已进入 Open。
                state.update(cx, |state, cx| {
                    state.since = Instant::now() - Duration::from_millis(COLLAPSIBLE_OPEN_MS + 1);
                    cx.notify();
                });
            }
            cx.run_until_parked();
            let mut callbacks = [0; 4];
            for count in &mut callbacks {
                let result = window.update(cx, |_, window, cx| window.simulate_next_frame(cx));
                let Ok(value) = result else {
                    panic!("虚拟窗口帧驱动失败")
                };
                *count = value;
                cx.run_until_parked();
            }
            let before = samples.paints.get();
            let before_geometry = geometry(&samples);
            // 即使不依赖组件自己的下一帧请求，也再验证一次真实布局和绘制。
            assert!(window.update(cx, |_, _, cx| cx.notify()).is_ok());
            cx.run_until_parked();
            let g = geometry(&samples);
            let (phase, measured) = cx.read(|app| {
                let state = state.read(app);
                (
                    phase(state, Instant::now(), app.reduce_motion()),
                    state.measured,
                )
            });
            eprintln!(
                "product reduced={reduced} settled: {before_geometry:?} -> {g:?}, phase={phase:?}, measured={measured:?}, callbacks={callbacks:?}, paints={before}->{}",
                samples.paints.get(),
            );
            assert_eq!(phase, Phase::Open);
            assert!(samples.paints.get() > before, "宿主通知后须完成新一轮绘制");
            assert_eq!(g.layout, CONTENT);
            settled.push((reduced, g.visible));
        }
        assert_eq!(
            settled,
            [(true, CONTENT), (false, CONTENT)],
            "受控打开的内容应完整可见"
        );
    }

    #[gpui::test]
    fn controlled_toggle_hides_and_reopens_at_natural_height(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::init(app);
            app.set_reduce_motion(true);
        });
        let state = cx.new(|_| CollapsibleState::new());
        let samples = Rc::new(Samples::default());
        let window = cx.open_window(size(px(320.0), px(240.0)), |_, _| Host {
            mode: Mode::Product {
                state: state.clone(),
                open: false,
                height: CONTENT,
            },
            samples: samples.clone(),
        });
        assert_eq!(samples.paints.get(), 0, "初始折叠不绘制正文");
        assert_eq!(cx.read(|app| state.read(app).measured), px(0.0));

        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        let set_content = |visual: &mut VisualTestContext, target: bool, content_height: Pixels| {
            assert!(
                window
                    .update(visual, |host, _, cx| {
                        if let Mode::Product { open, height, .. } = &mut host.mode {
                            *open = target;
                            *height = content_height;
                            cx.notify();
                        }
                    })
                    .is_ok()
            );
            visual.run_until_parked();
        };
        set_content(visual, true, CONTENT);
        assert_eq!(geometry(&samples).visible, CONTENT);
        let Some(content_center) = samples.content_center.get() else {
            panic!("展开时应得到正文几何");
        };
        visual.simulate_click(content_center, Modifiers::none());
        assert_eq!(samples.content_clicks.get(), 1, "展开正文是有效命中对照");

        let paints = samples.paints.get();
        set_content(visual, false, CONTENT);
        assert_eq!(samples.paints.get(), paints, "收起后不绘制正文");
        visual.simulate_click(content_center, Modifiers::none());
        assert_eq!(samples.content_clicks.get(), 1, "收起后的正文不得响应点击");

        // 折叠期间保留旧测量，但再次展开以及展开中缩短均应采用新自然高度。
        let taller = px(96.0);
        set_content(visual, true, taller);
        assert_eq!(geometry(&samples).visible, taller);
        set_content(visual, true, CONTENT);
        assert_eq!(geometry(&samples).visible, CONTENT);
        eprintln!(
            "toggle: closed=0px, open={CONTENT:?}, closed=0px, reopen={taller:?}, resized={CONTENT:?}"
        );
    }
}
