//! 加载指示器：900ms 线性旋转，原生场景动画在减弱动效 / 失活 / 不可见时自动停表。

use std::time::Duration;

use gpui::{
    App, Easing, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    Styled, TimedTransformation, Transformation, Window, div, prelude::FluentBuilder, px, radians,
};

use crate::assets::Icon;
use crate::theme::state as theme_state;

/// 一圈旋转时长。
pub const SPINNER_PERIOD_MS: u64 = 900;

/// 旋转中的加载环。
#[derive(gpui::IntoElement)]
pub struct Spinner {
    id: ElementId,
    size: f32,
    color: Option<Hsla>,
}

impl Spinner {
    /// 以 16px 默认尺寸创建加载环。
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            size: 16.0,
            color: None,
        }
    }

    /// 指定逻辑尺寸。
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// 指定前景色（默认取 `text_secondary`）。
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let color = self.color.unwrap_or(palette.text_secondary);
        let icon = Icon::LoaderCircle.render(self.size, color);
        let animate = !cx.reduce_motion() && window.is_visible() && window.is_window_active();
        div()
            .id(self.id)
            .debug_selector(|| "spinner".into())
            .size(px(self.size))
            .flex_none()
            .when(animate, |slot| {
                let spin = TimedTransformation::new(Duration::from_millis(SPINNER_PERIOD_MS))
                    .from(Transformation::rotate(radians(0.0)))
                    .to(Transformation::rotate(radians(std::f32::consts::TAU)))
                    .with_easing(Easing::Linear);
                let icon = Icon::LoaderCircle
                    .render(self.size, color)
                    .with_timed_transformation(spin);
                slot.child(icon)
            })
            .when(!animate, |slot| slot.child(icon))
    }
}
