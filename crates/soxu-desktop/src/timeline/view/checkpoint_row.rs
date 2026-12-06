//! 轮次检查点锚点横条：贯穿线 + 居中紫罗兰胶囊（03 §4）。

use gpui::prelude::*;
use gpui::{Div, Stateful, div, px};
use soxu_ui::a11y::A11yExt;
use soxu_ui::assets::Icon;

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::model::TimelineRow;
use crate::timeline::text;

use super::TimelineView;
use super::widgets::activate;

impl TimelineView {
    /// 检查点锚点：两侧细横线贯穿，中间嵌 `26px` 胶囊。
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

        let content = move |base: Div| {
            base.flex()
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
                    Icon::GitCommitHorizontal
                        .render(14.0, palette.semantic_handoff)
                        .flex_none(),
                )
                .child(row.title.clone())
                .child(
                    div()
                        .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(text::CHECKPOINT_VIEW_DIFF),
                )
        };

        match checkpoint_id {
            Some(checkpoint_id) => {
                let key = format!("checkpoint:{}", row.id);
                let focus = self.focus_for(&key, cx);
                let focus_ring = palette.border_focus_ring;
                let id = checkpoint_id.to_owned();
                let interactive: Stateful<Div> = div()
                    .id(("timeline-checkpoint", row.id as usize))
                    .a11y_button(row.title.clone())
                    .track_focus(&focus)
                    .tab_index(0)
                    .tab_stop(true)
                    .focus_visible(move |style| style.border_color(focus_ring))
                    .cursor_pointer()
                    .hover(|style| style.bg(palette.interaction_hover))
                    .active(|style| style.bg(palette.interaction_pressed));
                let element = activate(interactive, cx, move |_, _, cx| {
                    cx.emit(super::TimelineEvent::PreviewCheckpoint {
                        checkpoint_id: id.clone(),
                    });
                });
                root = root.child(content(div().flex().items_center().child(element)));
            }
            None => {
                root = root.child(content(div()));
            }
        }

        root.child(hairline())
    }
}
