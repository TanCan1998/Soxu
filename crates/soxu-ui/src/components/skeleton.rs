//! 中性灰脉冲骨架屏：1.2s 呼吸脉冲、`reduced_motion` 下静止呈现，空闲无额外帧请求。

use std::time::Duration;

use gpui::{
    Animation, App, ElementId, InteractiveElement, IntoElement, RenderOnce, SharedString, Styled,
    Window, div, px,
};

use crate::motion::AnimationExt;
use crate::theme::{state as theme_state, tokens};

/// 一次完整呼吸脉冲时长（毫秒）。
pub const SKELETON_PULSE_MS: u64 = 1200;
/// 脉冲最低不透明度（相对常态 1.0）。
const SKELETON_MIN_ALPHA: f32 = 0.55;
/// 默认圆角（`radius.sm = 8px`）。
const SKELETON_RADIUS_PX: f32 = tokens::radius::RADIUS_SM_PX;

/// 中性灰脉冲骨架屏占位块。
#[derive(gpui::IntoElement)]
pub struct Skeleton {
    id: ElementId,
    width: f32,
    height: f32,
    radius: f32,
}

impl Skeleton {
    /// 以稳定 id 与逻辑尺寸创建骨架屏占位块。
    pub fn new(id: impl Into<ElementId>, width: f32, height: f32) -> Self {
        Self {
            id: id.into(),
            width,
            height,
            radius: SKELETON_RADIUS_PX,
        }
    }

    /// 指定圆角半径（px）。
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for Skeleton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let animation_id = ElementId::Name(SharedString::from(format!(
            "skeleton-animation-{}",
            self.id
        )));
        let bar = div()
            .id(self.id)
            .debug_selector(|| "skeleton".into())
            .w(px(self.width))
            .h(px(self.height))
            .rounded(px(self.radius))
            .bg(palette.surface_card_muted);
        if cx.reduce_motion() || !window.is_visible() || !window.is_window_active() {
            return bar.into_any_element();
        }
        let pulse = Animation::new(Duration::from_millis(SKELETON_PULSE_MS))
            .repeat_synced()
            .with_easing(|t| 0.5 - 0.5 * (t * std::f32::consts::TAU).cos());
        bar.with_animation(animation_id, pulse, |bar, delta| {
            bar.opacity(1.0 - (1.0 - SKELETON_MIN_ALPHA) * delta)
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{ParentElement as _, TestAppContext, VisualTestContext, size};

    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().child(Skeleton::new("skeleton-test", 160.0, 12.0))
        }
    }

    #[test]
    fn skeleton_pulse_constants_match_contract() {
        assert_eq!(SKELETON_PULSE_MS, 1200);
        assert_eq!(SKELETON_MIN_ALPHA, 0.55);
        assert_eq!(SKELETON_RADIUS_PX, tokens::radius::RADIUS_SM_PX);
    }

    #[gpui::test]
    fn skeleton_pulses_when_active_and_stops_under_reduced_motion_or_inactive(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::init(app);
            app.set_reduce_motion(false);
        });
        let window = cx.open_window(size(px(320.0), px(120.0)), |_, _| Host);
        window
            .update(cx, |_, window, _| window.activate_window())
            .expect("测试窗口可激活");
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        visual.run_until_parked();
        let bounds = visual.debug_bounds("skeleton").expect("骨架屏应渲染");
        assert_eq!(bounds.size.width, px(160.0));
        assert_eq!(bounds.size.height, px(12.0));
        let frames = visual.update(|window, cx| window.simulate_next_frame(cx));
        assert!(frames > 0, "正常动效下脉冲应主动请求下一帧");

        cx.update(|app| app.set_reduce_motion(true));
        window
            .update(cx, |_, _, cx| cx.notify())
            .expect("窗口可更新");
        visual.run_until_parked();
        // 先排空减弱动效切换前已排队的单次回调，再验证稳态零补帧。
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
        for _ in 0..3 {
            visual.run_until_parked();
            let frames = visual.update(|window, cx| window.simulate_next_frame(cx));
            assert_eq!(frames, 0, "减弱动效下不得持续请求动画帧");
        }
        assert!(visual.debug_bounds("skeleton").is_some());

        cx.update(|app| app.set_reduce_motion(false));
        window
            .update(cx, |_, _, cx| cx.notify())
            .expect("窗口可更新");
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
        let frames = visual.update(|window, cx| window.simulate_next_frame(cx));
        assert!(frames > 0, "窗口激活时恢复正常脉冲");

        visual.deactivate_window();
        window
            .update(cx, |_, _, cx| cx.notify())
            .expect("窗口可更新");
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
        for _ in 0..3 {
            visual.run_until_parked();
            let frames = visual.update(|window, cx| window.simulate_next_frame(cx));
            assert_eq!(frames, 0, "窗口失活后不得持续请求动画帧");
        }
        assert!(visual.debug_bounds("skeleton").is_some());
    }
}
