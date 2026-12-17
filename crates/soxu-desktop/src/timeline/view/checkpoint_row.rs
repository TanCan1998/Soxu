//! 轮次检查点锚点横条：贯穿线 + 居中紫罗兰胶囊（03 §4）。

use gpui::prelude::*;
use gpui::{Div, div, px};
use soxu_ui::a11y::A11yExt;
use soxu_ui::assets::Icon;

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::model::{RowId, TimelineRow};
use crate::timeline::text;

use super::TimelineView;
use super::widgets::{activate, tab_focus};

impl TimelineView {
    /// 检查点锚点：两侧细横线贯穿，中间嵌 `26px` 胶囊。
    ///
    /// 胶囊整体（图标 + 文字 + 「查看本轮 Diff」）都是同一个可点击/可键盘激活区域，
    /// 仅发出只读 `PreviewCheckpoint`，不解锁任何 Rewind/Commit 写入口。
    pub(super) fn checkpoint_row(
        &mut self,
        row: &TimelineRow,
        checkpoint_id: Option<&str>,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let hairline = || {
            div()
                .flex_1()
                .h(px(1.0))
                .min_w(px(spacing::SPACE_2_PX))
                .bg(palette.border_subtle)
        };
        let mut root = div()
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .w_full()
            .child(hairline());

        match checkpoint_id {
            Some(checkpoint_id) => {
                let key = format!("checkpoint:{}", row.id);
                let focus = self.focus_for(&key, cx);
                let focus_ring = palette.border_focus_ring;
                let id = checkpoint_id.to_owned();
                let row_id = row.id;
                let title = row.title.clone();
                let tracked_focus = tab_focus(&focus, 0, true);
                let pill = checkpoint_pill(row_id, &title, palette)
                    .id(("timeline-checkpoint", row_id as usize))
                    .a11y_button(title)
                    .track_focus(&tracked_focus)
                    .focus_visible(move |style| style.border_color(focus_ring))
                    .cursor_pointer()
                    .hover(|style| style.bg(palette.interaction_hover))
                    .active(|style| style.bg(palette.interaction_pressed));
                let element = activate(pill, cx, move |_, _, cx| {
                    cx.emit(super::TimelineEvent::PreviewCheckpoint {
                        checkpoint_id: id.clone(),
                    });
                });
                root = root.child(element);
            }
            None => {
                let row_id = row.id;
                root = root.child(checkpoint_pill(row_id, &row.title, palette));
            }
        }

        root.child(hairline())
    }
}

/// 检查点胶囊视觉外壳：图标与文字均落在胶囊内部，随整个胶囊一起命中点击。
fn checkpoint_pill(row_id: RowId, title: &str, palette: &Palette) -> Div {
    div()
        .debug_selector(move || format!("checkpoint-pill:{row_id}"))
        .flex()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(crate::timeline::checkpoint::ANCHOR_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_PILL_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle)
        .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
        .text_color(palette.text_secondary)
        .child(
            div()
                .debug_selector(move || format!("checkpoint-icon:{row_id}"))
                .flex_none()
                .child(
                    Icon::GitCommitHorizontal
                        .render(14.0, palette.semantic_handoff)
                        .flex_none(),
                ),
        )
        .child(
            div()
                .debug_selector(move || format!("checkpoint-label:{row_id}"))
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(text::CHECKPOINT_VIEW_DIFF),
        )
}
