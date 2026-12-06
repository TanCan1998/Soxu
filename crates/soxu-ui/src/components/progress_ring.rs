//! 进度圆环：12 点钟起始、三段语义色（绿 / 琥珀 / 绯红）与中性读数槽。

use gpui::{
    App, Bounds, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, Styled, Window, canvas, div, fill, point, px, size,
};

use crate::theme::{Palette, state as theme_state, tokens};

/// 低水位阈值（< 65% 绿）。
pub const RING_WARN_PERCENT: f64 = 65.0;
/// 高水位阈值（>= 88% 绯红）。
pub const RING_DANGER_PERCENT: f64 = 88.0;

/// 按百分比选择语义色。
pub fn ring_color(percent: f64, palette: &Palette) -> Hsla {
    if percent >= RING_DANGER_PERCENT {
        palette.semantic_danger
    } else if percent >= RING_WARN_PERCENT {
        palette.semantic_warning
    } else {
        palette.semantic_success
    }
}

/// 用量圆环 + 中性文本槽。
#[derive(gpui::IntoElement)]
pub struct ProgressRing {
    id: ElementId,
    percent: f64,
    diameter: f32,
    label: Option<gpui::SharedString>,
}

impl ProgressRing {
    /// 以 0..=100 的百分比创建 20px 圆环。
    pub fn new(id: impl Into<ElementId>, percent: f64) -> Self {
        Self {
            id: id.into(),
            percent: percent.clamp(0.0, 100.0),
            diameter: 20.0,
            label: None,
        }
    }

    /// 指定直径。
    pub fn diameter(mut self, diameter: f32) -> Self {
        self.diameter = diameter;
        self
    }

    /// 右侧中性读数（如 `62%`）。
    pub fn label(mut self, label: impl Into<gpui::SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl RenderOnce for ProgressRing {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let color = ring_color(self.percent, &palette);
        let track = palette.border_subtle;
        let ratio = (self.percent / 100.0) as f32;
        let diameter = self.diameter;
        let thickness = (diameter / 8.0).max(2.0);

        let ring = canvas(
            move |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, cx| {
                let _ = cx;
                paint_ring(bounds, ratio, thickness, track, color, window);
            },
        )
        .size(px(diameter));

        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(ring);
        if let Some(label) = self.label {
            row = row.child(
                div()
                    .text_size(px(tokens::typography::TEXT_MICRO_PX))
                    .text_color(palette.text_secondary)
                    .child(label),
            );
        }
        row
    }
}

/// 沿圆周均匀绘制线段：12 点钟方向为 0°，顺时针增长。
fn paint_ring(
    bounds: Bounds<Pixels>,
    ratio: f32,
    thickness: f32,
    track: Hsla,
    color: Hsla,
    window: &mut Window,
) {
    const SEGMENTS: usize = 60;
    let side = if bounds.size.width < bounds.size.height {
        bounds.size.width
    } else {
        bounds.size.height
    };
    let radius = f32::from(side - px(thickness)) / 2.0;
    let center = point(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    );
    let _ = &center;
    let filled = (ratio.clamp(0.0, 1.0) * SEGMENTS as f32).round() as usize;
    for segment in 0..SEGMENTS {
        let angle = -std::f32::consts::FRAC_PI_2
            + std::f32::consts::TAU * (segment as f32 / SEGMENTS as f32);
        let x = center.x + px(radius * angle.cos());
        let y = center.y + px(radius * angle.sin());
        let quad = Bounds::new(
            point(x - px(thickness / 2.0), y - px(thickness / 2.0)),
            size(px(thickness), px(thickness)),
        );
        window.paint_quad(fill(quad, if segment < filled { color } else { track }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_colors_follow_the_three_band_thresholds() {
        let palette = Palette::dark();
        assert_eq!(ring_color(0.0, &palette), palette.semantic_success);
        assert_eq!(ring_color(64.9, &palette), palette.semantic_success);
        assert_eq!(ring_color(65.0, &palette), palette.semantic_warning);
        assert_eq!(ring_color(87.9, &palette), palette.semantic_warning);
        assert_eq!(ring_color(88.0, &palette), palette.semantic_danger);
        assert_eq!(ring_color(100.0, &palette), palette.semantic_danger);
    }
}
