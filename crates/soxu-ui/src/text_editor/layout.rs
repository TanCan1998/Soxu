//! 绘制、命中测试和平台 IME 共用同一份换行布局。

use gpui::{
    App, Bounds, Hsla, Pixels, Point, SharedString, TextAlign, TextRun, Window, WrappedLine, fill,
    font, point, px, size,
};

use crate::theme::tokens::typography;

pub(crate) struct Layout {
    pub text: SharedString,
    pub(super) family: SharedString,
    pub width: Pixels,
    pub color: Hsla,
    lines: Vec<WrappedLine>,
    row: Pixels,
}

impl Layout {
    pub fn new(
        text: SharedString,
        width: Pixels,
        color: Hsla,
        row: Pixels,
        family: SharedString,
        window: &Window,
    ) -> Self {
        let run = TextRun {
            len: text.len(),
            font: font(family.clone()),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let lines = window
            .text_system()
            .shape_text(
                text.clone(),
                px(typography::TEXT_BODY_PX),
                &[run],
                Some(width),
                None,
            )
            .map(|lines| lines.into_vec())
            .unwrap_or_default();
        Self {
            text,
            family,
            width,
            color,
            lines,
            row,
        }
    }

    pub fn height(&self) -> Pixels {
        self.lines
            .iter()
            .map(|line| line.size(self.row).height)
            .sum::<Pixels>()
            .max(self.row)
    }

    pub fn position(&self, mut index: usize) -> Point<Pixels> {
        let mut y = px(0.0);
        for line in &self.lines {
            if index <= line.len() {
                let local = line.position_for_index(index, self.row).unwrap_or_default();
                return point(local.x, y + local.y);
            }
            index = index.saturating_sub(line.len() + 1);
            y += line.size(self.row).height;
        }
        point(px(0.0), (y - self.row).max(px(0.0)))
    }

    pub fn index(&self, position: Point<Pixels>) -> usize {
        let mut y = position.y.max(px(0.0));
        let mut start = 0;
        for line in &self.lines {
            let height = line.size(self.row).height;
            if y < height {
                let x = position.x.max(px(0.0));
                let ix = line
                    .closest_index_for_position(point(x, y), self.row)
                    .unwrap_or_else(|ix| ix);
                return (start + ix).min(self.text.len());
            }
            y -= height;
            start += line.len() + 1;
        }
        self.text.len()
    }

    pub fn paint(&self, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let mut y = origin.y;
        let clip = window.content_mask().bounds;
        for line in &self.lines {
            let height = line.size(self.row).height;
            if y < clip.bottom() && y + height > clip.top() {
                let _ = line.paint(
                    point(origin.x, y),
                    self.row,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            y += height;
            if y >= clip.bottom() {
                break;
            }
        }
    }

    pub fn paint_range(
        &self,
        origin: Point<Pixels>,
        range: std::ops::Range<usize>,
        underline: bool,
        color: Hsla,
        window: &mut Window,
    ) {
        if range.is_empty() {
            return;
        }
        let start = self.position(range.start);
        let end = self.position(range.end);
        let clip = window.content_mask().bounds;
        let first = start.y.max((clip.top() - origin.y - self.row).max(px(0.0)));
        let first = self.row * (first / self.row).floor();
        let last = end.y.min(clip.bottom() - origin.y);
        let mut y = first;
        while y <= last {
            let left = if y == start.y { start.x } else { px(0.0) };
            let right = if y == end.y { end.x } else { self.width };
            let top = if underline { y + self.row - px(2.0) } else { y };
            let height = if underline { px(1.0) } else { self.row };
            if right > left {
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + left, origin.y + top),
                        size(right - left, height),
                    ),
                    color,
                ));
            }
            y += self.row;
        }
    }
}
