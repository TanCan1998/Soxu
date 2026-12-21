//! `Collapsible` 单元测试：从 `collapsible.rs` 拆出，保持渲染文件精简。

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
            move |bounds, window, _| prepaint.prepaint.set(Some(Geometry::read(bounds, window))),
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

#[gpui::test]
fn phase_opacity_maps_closing_from_one_to_zero(_cx: &mut TestAppContext) {
    assert_eq!(phase_opacity(Phase::Closed), 0.0);
    assert_eq!(phase_opacity(Phase::Open), 1.0);
    assert!((phase_opacity(Phase::Opening(0.25)) - 0.25).abs() < 1e-6);
    for (t, expected) in [(0.0, 1.0), (0.25, 0.75), (0.75, 0.25), (1.0, 0.0)] {
        let opacity = phase_opacity(Phase::Closing(t));
        assert!(
            (opacity - expected).abs() < 1e-6,
            "Closing({t}) 不透明度应为 {expected}，实际 {opacity}"
        );
    }
}

#[gpui::test]
fn fresh_collapsed_panel_stays_static_under_normal_motion(cx: &mut TestAppContext) {
    cx.update(|app| {
        crate::init(app);
        app.set_reduce_motion(false);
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
    cx.run_until_parked();

    let (settled, now_phase, measured) = cx.read(|app| {
        let state = state.read(app);
        let now = Instant::now();
        (
            phase(
                state,
                state.since + Duration::from_millis(COLLAPSIBLE_CLOSE_MS),
                false,
            ),
            phase(state, now, app.reduce_motion()),
            state.measured,
        )
    });
    assert_eq!(
        settled,
        Phase::Closed,
        "新建收起状态在首帧前也须保持 Closed"
    );
    assert_eq!(now_phase, Phase::Closed, "新建收起首帧不得误入 Closing");
    assert_eq!(phase_opacity(now_phase), 0.0);
    assert_eq!(measured, px(0.0), "静止收起不应挂载正文测量");
    assert_eq!(samples.paints.get(), 0, "静止收起不应绘制正文");
    let frames = window
        .update(cx, |_, window, cx| window.simulate_next_frame(cx))
        .expect("虚拟窗口帧驱动失败");
    assert_eq!(frames, 0, "静止收起不应请求动画帧");
}

#[gpui::test]
fn normal_motion_opening_and_closing_match_height_and_opacity(cx: &mut TestAppContext) {
    cx.update(|app| {
        crate::init(app);
        app.set_reduce_motion(false);
    });
    let state = cx.new(|_| CollapsibleState::new());
    let samples = Rc::new(Samples::default());
    let window = cx.open_window(size(px(320.0), px(240.0)), |_, _| Host {
        mode: Mode::Product {
            state: state.clone(),
            open: true,
            height: CONTENT,
        },
        samples: samples.clone(),
    });
    cx.run_until_parked();
    let (initial_phase, initial_measured) = cx.read(|app| {
        let state = state.read(app);
        (
            phase(state, Instant::now(), app.reduce_motion()),
            state.measured,
        )
    });
    assert!(
        matches!(initial_phase, Phase::Opening(_)),
        "展开首帧应进入 Opening，实际 {initial_phase:?}"
    );
    assert!(initial_measured > CONTENT, "展开首帧应完成正文测高");

    // 展开中段：高度按 ease_out_expo 裁切，不透明度随进度渐显。
    state.update(cx, |state, cx| {
        state.since = Instant::now() - Duration::from_millis(COLLAPSIBLE_OPEN_MS / 4);
        cx.notify();
    });
    cx.run_until_parked();
    let (opening, opening_opacity, measured) = cx.read(|app| {
        let state = state.read(app);
        let phase = phase(state, Instant::now(), app.reduce_motion());
        (phase, phase_opacity(phase), state.measured)
    });
    let Phase::Opening(t) = opening else {
        panic!("展开中段应处于 Opening，实际 {opening:?}");
    };
    assert!((0.15..0.45).contains(&t), "展开中段进度异常: {t}");
    assert!(
        (opening_opacity - t).abs() < 1e-6,
        "展开不透明度应等于进度: {opening_opacity} vs {t}"
    );
    let measured_f32: f32 = measured.into();
    let expected_open_clip = measured_f32 * ease_out_expo(t);
    let visible_f32: f32 = geometry(&samples).visible.into();
    assert!(
        (visible_f32 - expected_open_clip).abs() < 3.0,
        "展开裁切高度应遵循 ease_out_expo: 期望 {expected_open_clip}，实际 {visible_f32}"
    );

    // 展开完成：稳定展开由自然高度撑开，正文可点击。
    state.update(cx, |state, cx| {
        state.since = Instant::now() - Duration::from_millis(COLLAPSIBLE_OPEN_MS + 1);
        cx.notify();
    });
    cx.run_until_parked();
    let settled = cx.read(|app| phase(state.read(app), Instant::now(), app.reduce_motion()));
    assert_eq!(settled, Phase::Open);
    assert_eq!(geometry(&samples).visible, CONTENT);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let Some(content_center) = samples.content_center.get() else {
        panic!("展开完成时应得到正文几何");
    };
    visual.simulate_click(content_center, Modifiers::none());
    assert_eq!(samples.content_clicks.get(), 1, "展开正文是有效命中对照");

    // 开始收起：不透明度应从 1 渐隐且 inert 仍阻断正文点击。
    window
        .update(visual, |host, _, cx| {
            if let Mode::Product { open, .. } = &mut host.mode {
                *open = false;
                cx.notify();
            }
        })
        .expect("虚拟窗口更新失败");
    visual.run_until_parked();
    let (closing_start, start_opacity) = cx.read(|app| {
        let phase = phase(state.read(app), Instant::now(), app.reduce_motion());
        (phase, phase_opacity(phase))
    });
    let Phase::Closing(t_start) = closing_start else {
        panic!("收起首帧应处于 Closing，实际 {closing_start:?}");
    };
    assert!(t_start < 0.5, "收起首帧进度应接近 0: {t_start}");
    assert!(
        start_opacity > 0.75,
        "收起开始时应保持接近满不透明，实际 {start_opacity}"
    );
    visual.simulate_click(content_center, Modifiers::none());
    assert_eq!(
        samples.content_clicks.get(),
        1,
        "收起中 inert 应阻断正文点击"
    );

    // 收起中段：高度与不透明度都从满值线性收向 0。
    state.update(visual, |state, cx| {
        state.since = Instant::now() - Duration::from_millis(COLLAPSIBLE_CLOSE_MS / 4);
        cx.notify();
    });
    visual.run_until_parked();
    let (mid, mid_opacity, measured) = cx.read(|app| {
        let state = state.read(app);
        let phase = phase(state, Instant::now(), app.reduce_motion());
        (phase, phase_opacity(phase), state.measured)
    });
    let Phase::Closing(t) = mid else {
        panic!("收起中段应处于 Closing，实际 {mid:?}");
    };
    assert!((0.15..0.4).contains(&t), "收起中段进度异常: {t}");
    assert!(
        (mid_opacity - (1.0 - t)).abs() < 1e-6,
        "收起不透明度应为 1 - t: {mid_opacity} vs {}",
        1.0 - t
    );
    let measured_f32: f32 = measured.into();
    let expected_close_clip = measured_f32 * (1.0 - t);
    let visible_f32: f32 = geometry(&samples).visible.into();
    assert!(
        (visible_f32 - expected_close_clip).abs() < 3.0,
        "收起裁切高度应线性收拢: 期望 {expected_close_clip}，实际 {visible_f32}"
    );
    visual.simulate_click(content_center, Modifiers::none());
    assert_eq!(samples.content_clicks.get(), 1, "收起中段仍应阻断正文点击");

    // 收起完成：回到静止 Closed，卸载正文且不再请求动画帧。
    state.update(visual, |state, cx| {
        state.since = Instant::now() - Duration::from_millis(COLLAPSIBLE_CLOSE_MS + 1);
        cx.notify();
    });
    visual.run_until_parked();
    let closed = cx.read(|app| {
        let phase = phase(state.read(app), Instant::now(), app.reduce_motion());
        (phase, phase_opacity(phase))
    });
    assert_eq!(closed, (Phase::Closed, 0.0));
    // 先排空动画期间各过渡帧排入的下一帧回调，再确认静止 Closed 不再续帧。
    let pending = window
        .update(visual, |_, window, cx| window.simulate_next_frame(cx))
        .expect("虚拟窗口帧驱动失败");
    assert!(pending > 0, "过渡期间应排入过下一帧回调");
    visual.run_until_parked();
    let paints = samples.paints.get();
    let frames = window
        .update(visual, |_, window, cx| window.simulate_next_frame(cx))
        .expect("虚拟窗口帧驱动失败");
    assert_eq!(frames, 0, "收起完成后不应继续请求动画帧");
    visual.run_until_parked();
    assert_eq!(samples.paints.get(), paints, "收起完成后正文应卸载");
    visual.simulate_click(content_center, Modifiers::none());
    assert_eq!(
        samples.content_clicks.get(),
        1,
        "收起完成后正文不得响应点击"
    );
}
