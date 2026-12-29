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

fn phase_at(cx: &mut TestAppContext, state: &Entity<CollapsibleState>) -> (Phase, Pixels) {
    cx.read(|app| {
        let state = state.read(app);
        (
            phase(state, app.background_executor().now(), app.reduce_motion()),
            state.measured,
        )
    })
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
        } else {
            // 通过虚拟执行器时钟推进展开过渡，不触碰组件内部计时字段。
            cx.executor()
                .advance_clock(Duration::from_millis(COLLAPSIBLE_OPEN_MS + 1));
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
        let (phase, measured) = phase_at(cx, &state);
        eprintln!(
            "product reduced={reduced} settled: {before_geometry:?} -> {g:?}, phase={phase:?}, measured={measured:?}, callbacks={callbacks:?}, paints={before}->{}",
            samples.paints.get(),
        );
        assert_eq!(phase, Phase::Open);
        if reduced {
            assert_eq!(callbacks, [0; 4], "减弱动效不应请求补帧");
        } else {
            assert_eq!(
                callbacks,
                [1, 0, 0, 0],
                "展开过渡仅首帧请求一次补帧，进入稳定 Open 后停止续帧"
            );
        }
        let frames = window.update(cx, |_, window, cx| window.simulate_next_frame(cx));
        let Ok(frames) = frames else {
            panic!("虚拟窗口帧驱动失败")
        };
        assert_eq!(frames, 0, "稳定 Open 不应继续请求动画帧");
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

#[test]
fn chevron_rotates_ninety_degrees_when_expanded() {
    assert!(chevron_angle(false).0.abs() < 1e-6, "收起必须朝右");
    assert!(
        (chevron_angle(true).0 - std::f32::consts::FRAC_PI_2).abs() < 1e-6,
        "展开必须顺时针旋转 90° 朝下"
    );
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

    let (since_unset, now_phase, measured) = cx.read(|app| {
        let state = state.read(app);
        (
            state.since.is_none(),
            phase(state, app.background_executor().now(), app.reduce_motion()),
            state.measured,
        )
    });
    assert!(since_unset, "初始收起态不应捕获计时起点");
    assert_eq!(now_phase, Phase::Closed, "新建收起首帧不得误入 Closing");
    assert_eq!(phase_opacity(now_phase), 0.0);
    assert_eq!(measured, px(0.0), "静止收起不应挂载正文测量");
    assert_eq!(samples.paints.get(), 0, "静止收起不应绘制正文");
    let frames = window.update(cx, |_, window, cx| window.simulate_next_frame(cx));
    let Ok(frames) = frames else {
        panic!("虚拟窗口帧驱动失败")
    };
    assert_eq!(frames, 0, "静止收起不应请求动画帧");

    // 推进虚拟时钟仍保持静止 Closed，不产生退场过渡。
    cx.executor()
        .advance_clock(Duration::from_millis(COLLAPSIBLE_CLOSE_MS + 1));
    cx.run_until_parked();
    let (later, _) = phase_at(cx, &state);
    assert_eq!(later, Phase::Closed, "静止收起推进时间后仍为 Closed");
    assert_eq!(samples.paints.get(), 0, "静止收起全程不绘制正文");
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
    let (initial_phase, initial_measured) = phase_at(cx, &state);
    assert!(
        matches!(initial_phase, Phase::Opening(t) if t.abs() < 1e-6),
        "展开首帧应处于 Opening(0)，实际 {initial_phase:?}"
    );
    assert!(initial_measured > CONTENT, "展开首帧应完成正文测高");

    // 展开中段：仅推进虚拟时钟，高度按 ease_out_expo 裁切，不透明度随进度渐显。
    let open_quarter = COLLAPSIBLE_OPEN_MS / 4;
    cx.executor()
        .advance_clock(Duration::from_millis(open_quarter));
    state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let (opening, measured) = phase_at(cx, &state);
    let Phase::Opening(t) = opening else {
        panic!("展开中段应处于 Opening，实际 {opening:?}");
    };
    let expected_t = open_quarter as f32 / COLLAPSIBLE_OPEN_MS as f32;
    assert!(
        (t - expected_t).abs() < 1e-4,
        "展开中段进度应等于虚拟时钟推进比例: 期望 {expected_t}，实际 {t}"
    );
    let opening_opacity = phase_opacity(opening);
    assert!(
        (opening_opacity - t).abs() < 1e-6,
        "展开不透明度应等于进度: {opening_opacity} vs {t}"
    );
    let measured_f32: f32 = measured.into();
    let expected_open_clip = measured_f32 * ease_out_expo(t);
    let visible_f32: f32 = geometry(&samples).visible.into();
    assert!(
        (visible_f32 - expected_open_clip).abs() < 0.5,
        "展开裁切高度应遵循 ease_out_expo: 期望 {expected_open_clip}，实际 {visible_f32}"
    );

    // 展开完成：稳定展开由自然高度撑开，正文可点击。
    cx.executor().advance_clock(Duration::from_millis(
        COLLAPSIBLE_OPEN_MS - open_quarter + 1,
    ));
    state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let (settled, _) = phase_at(cx, &state);
    assert_eq!(settled, Phase::Open);
    assert_eq!(geometry(&samples).visible, CONTENT);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let Some(content_center) = samples.content_center.get() else {
        panic!("展开完成时应得到正文几何");
    };
    visual.simulate_click(content_center, Modifiers::none());
    assert_eq!(samples.content_clicks.get(), 1, "展开正文是有效命中对照");

    // 开始收起：不透明度应从 1 渐隐且 inert 仍阻断正文点击。
    assert!(
        window
            .update(visual, |host, _, cx| {
                if let Mode::Product { open, .. } = &mut host.mode {
                    *open = false;
                    cx.notify();
                }
            })
            .is_ok(),
        "虚拟窗口更新失败"
    );
    visual.run_until_parked();
    let (closing_start, _) = phase_at(cx, &state);
    let Phase::Closing(t_start) = closing_start else {
        panic!("收起首帧应处于 Closing，实际 {closing_start:?}");
    };
    assert!(t_start.abs() < 1e-6, "收起首帧进度应为 0，实际 {t_start}");
    let start_opacity = phase_opacity(closing_start);
    assert!(
        (start_opacity - 1.0).abs() < 1e-6,
        "收起开始时应保持满不透明，实际 {start_opacity}"
    );
    visual.simulate_click(content_center, Modifiers::none());
    assert_eq!(
        samples.content_clicks.get(),
        1,
        "收起中 inert 应阻断正文点击"
    );

    // 收起中段：高度与不透明度都从满值线性收向 0。
    let close_quarter = COLLAPSIBLE_CLOSE_MS / 4;
    cx.executor()
        .advance_clock(Duration::from_millis(close_quarter));
    state.update(visual, |_, cx| cx.notify());
    visual.run_until_parked();
    let (mid, measured) = phase_at(cx, &state);
    let Phase::Closing(t) = mid else {
        panic!("收起中段应处于 Closing，实际 {mid:?}");
    };
    let expected_close_t = close_quarter as f32 / COLLAPSIBLE_CLOSE_MS as f32;
    assert!(
        (t - expected_close_t).abs() < 1e-4,
        "收起中段进度应等于虚拟时钟推进比例: 期望 {expected_close_t}，实际 {t}"
    );
    let mid_opacity = phase_opacity(mid);
    assert!(
        (mid_opacity - (1.0 - t)).abs() < 1e-6,
        "收起不透明度应为 1 - t: {mid_opacity} vs {}",
        1.0 - t
    );
    let measured_f32: f32 = measured.into();
    let expected_close_clip = measured_f32 * (1.0 - t);
    let visible_f32: f32 = geometry(&samples).visible.into();
    assert!(
        (visible_f32 - expected_close_clip).abs() < 0.5,
        "收起裁切高度应线性收拢: 期望 {expected_close_clip}，实际 {visible_f32}"
    );
    visual.simulate_click(content_center, Modifiers::none());
    assert_eq!(samples.content_clicks.get(), 1, "收起中段仍应阻断正文点击");

    // 收起完成：回到静止 Closed，卸载正文且不再请求动画帧。
    cx.executor()
        .advance_clock(Duration::from_millis(COLLAPSIBLE_CLOSE_MS));
    state.update(visual, |_, cx| cx.notify());
    visual.run_until_parked();
    let (closed, _) = phase_at(cx, &state);
    assert_eq!(closed, Phase::Closed);
    assert_eq!(phase_opacity(closed), 0.0);
    // 先排空动画期间各过渡帧排入的下一帧回调，再确认静止 Closed 不再续帧。
    let pending = window.update(visual, |_, window, cx| window.simulate_next_frame(cx));
    let Ok(pending) = pending else {
        panic!("虚拟窗口帧驱动失败")
    };
    assert!(pending > 0, "过渡期间应排入过下一帧回调");
    visual.run_until_parked();
    let paints = samples.paints.get();
    let frames = window.update(visual, |_, window, cx| window.simulate_next_frame(cx));
    let Ok(frames) = frames else {
        panic!("虚拟窗口帧驱动失败")
    };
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
