//! 滑块几何：把滚动偏移换算成滑块矩形，并把拖拽位置反算回偏移。

use gpui::{Bounds, Pixels, point, px, size};

use super::{EPSILON_PX, THUMB_MIN, TRACK_INSET};

/// 滑块几何：`travel` 是滑块可移动的距离。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub thumb: Bounds<Pixels>,
    pub travel: Pixels,
    pub max_offset: Pixels,
}

pub(crate) fn geometry(
    track: Bounds<Pixels>,
    viewport: Pixels,
    max_offset: Pixels,
    offset: Pixels,
    thumb_width: Pixels,
) -> Option<Geometry> {
    if viewport <= Pixels::ZERO || max_offset <= px(EPSILON_PX) || track.size.height <= Pixels::ZERO
    {
        return None;
    }
    let thumb_height = (track.size.height * (viewport / (viewport + max_offset)))
        .max(px(THUMB_MIN))
        .min(track.size.height);
    let travel = (track.size.height - thumb_height).max(Pixels::ZERO);
    let progress = (offset / max_offset).clamp(0.0, 1.0);
    Some(Geometry {
        thumb: Bounds::new(
            point(
                track.right() - thumb_width - px(TRACK_INSET),
                track.top() + travel * progress,
            ),
            size(thumb_width, thumb_height),
        ),
        travel,
        max_offset,
    })
}

pub(crate) fn geometry_h(
    track: Bounds<Pixels>,
    viewport: Pixels,
    max_offset: Pixels,
    offset: Pixels,
    thickness: Pixels,
) -> Option<Geometry> {
    if viewport <= Pixels::ZERO || max_offset <= px(EPSILON_PX) || track.size.width <= Pixels::ZERO
    {
        return None;
    }
    let thumb_width = (track.size.width * (viewport / (viewport + max_offset)))
        .max(px(THUMB_MIN))
        .min(track.size.width);
    let travel = (track.size.width - thumb_width).max(Pixels::ZERO);
    let progress = (offset / max_offset).clamp(0.0, 1.0);
    Some(Geometry {
        thumb: Bounds::new(
            point(
                track.left() + travel * progress,
                track.bottom() - thickness - px(TRACK_INSET),
            ),
            size(thumb_width, thickness),
        ),
        travel,
        max_offset,
    })
}

pub(crate) fn offset_at(start: Pixels, thumb_start: Pixels, geometry: &Geometry) -> Pixels {
    if geometry.travel <= Pixels::ZERO {
        return Pixels::ZERO;
    }
    geometry.max_offset * ((thumb_start - start) / geometry.travel).clamp(0.0, 1.0)
}
