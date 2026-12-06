//! 三色 `ProgressRing`：12 点钟起点顺时针进度弧 + 低透明度整圈轨道。
//!
//! 纯 `canvas` 自绘，只读快照（`UsageRing` + 色板），零 I/O、零实体状态；
//! 轨道保证纯黑背景下圆环轮廓恒可见（`pages/02` §2.1）。

use gpui::{Hsla, IntoElement, PathBuilder, Styled, canvas, point, px};

use crate::composer::stats::{RING_RADIUS_PX, RING_STROKE_PX, UsageRing, ring_arc};
use crate::composer::{band_color, with_alpha};
use crate::theme::gpui_colors::Palette;

/// 渲染一枚三色上下文进度圆环（直径约 `18px`）。
pub fn progress_ring(ring: UsageRing, palette: &Palette) -> impl IntoElement {
    let color = band_color(ring.band, palette);
    let track = with_alpha(color, 0.24);
    let arc = ring_arc(ring.percent, RING_RADIUS_PX);
    let is_full = ring.is_full;
    let diameter = 2.0 * (RING_RADIUS_PX + RING_STROKE_PX);

    // 整圈路径闭合成两段半弧，供轨道与满量程复用。
    let full_circle = |builder: &mut PathBuilder, center_x: f32, center_y: f32| {
        let radius = point(px(RING_RADIUS_PX), px(RING_RADIUS_PX));
        builder.move_to(point(px(center_x), px(center_y - RING_RADIUS_PX)));
        builder.arc_to(
            radius,
            px(0.0),
            false,
            true,
            point(px(center_x), px(center_y + RING_RADIUS_PX)),
        );
        builder.arc_to(
            radius,
            px(0.0),
            false,
            true,
            point(px(center_x), px(center_y - RING_RADIUS_PX)),
        );
    };

    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            let center_x = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0;
            let center_y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;

            let mut track_builder = PathBuilder::stroke(px(RING_STROKE_PX));
            full_circle(&mut track_builder, center_x, center_y);
            if let Ok(path) = track_builder.build() {
                window.paint_path(path, track);
            }

            let mut builder = PathBuilder::stroke(px(RING_STROKE_PX));
            if is_full {
                full_circle(&mut builder, center_x, center_y);
            } else {
                builder.move_to(point(
                    px(center_x + arc.start.0),
                    px(center_y + arc.start.1),
                ));
                builder.arc_to(
                    point(px(RING_RADIUS_PX), px(RING_RADIUS_PX)),
                    px(0.0),
                    arc.large_arc,
                    true,
                    point(px(center_x + arc.end.0), px(center_y + arc.end.1)),
                );
            }
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w(px(diameter))
    .h(px(diameter))
}

/// 圆环档位色（供页脚读数文本与图标准色共用）。
pub fn ring_color(ring: UsageRing, palette: &Palette) -> Hsla {
    band_color(ring.band, palette)
}
