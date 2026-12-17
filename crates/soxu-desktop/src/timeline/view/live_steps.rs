//! 实时步骤焦点条（`LiveSteps`）：默认折叠单行，展开后按 `1 → N` 单列垂直呈现。

use gpui::prelude::*;
use gpui::{Div, div, px};
use soxu_ui::a11y::A11yExt;
use soxu_ui::assets::Icon;

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::model::TimelineRow;
use crate::timeline::text;

use super::TimelineView;
use super::widgets::{activate, tab_focus};

impl TimelineView {
    /// `LiveSteps` 行：折叠态 `30px` 脉冲条，展开态逐条列出步骤。
    pub(super) fn live_steps_row(
        &mut self,
        row: &TimelineRow,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let expanded = self.live_steps_expanded;
        let row_id = row.id;
        let focus = self.focus_for(&format!("live-steps:{row_id}"), cx);
        let tracked_focus = tab_focus(&focus, 0, true);
        let focus_ring = palette.border_focus_ring;
        let toggle = div()
            .id(("live-steps-head", row_id as usize))
            .a11y_button(row.title.clone())
            .aria_expanded(expanded)
            .track_focus(&tracked_focus)
            .focus_visible(move |style| style.border_color(focus_ring))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(crate::timeline::model::LIVE_STEPS_HEIGHT_PX))
            .px(px(spacing::SPACE_3_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(palette.surface_card_muted)
            .text_size(px(12.0))
            .text_color(palette.text_secondary)
            .hover(|style| style.bg(palette.interaction_hover))
            .child(
                Icon::LoaderCircle
                    .render(12.0, palette.semantic_running)
                    .flex_none(),
            )
            .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
            .child(
                Icon::ChevronDown
                    .render(14.0, palette.text_tertiary)
                    .flex_none(),
            );
        let toggle = activate(toggle, cx, move |this, _window, cx| {
            this.toggle_live_steps(cx);
        });

        let mut column = div().flex().flex_col().w_full().child(toggle);
        if expanded {
            let mut list = div()
                .flex()
                .flex_col()
                .gap(px(spacing::SPACE_1_PX))
                .pt(px(spacing::SPACE_2_PX))
                .pb(px(spacing::SPACE_1_PX))
                .px(px(spacing::SPACE_3_PX))
                .border_l_1()
                .border_color(palette.border_subtle)
                .text_size(px(12.0))
                .text_color(palette.text_secondary);
            let steps = row
                .subtitle
                .clone()
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            if steps.is_empty() {
                list = list.child(text::live_steps_no_detail());
            } else {
                for (index, step) in steps.iter().enumerate() {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(spacing::SPACE_2_PX))
                            .child(
                                div()
                                    .w(px(spacing::SPACE_4_PX))
                                    .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                                    .text_color(palette.text_tertiary)
                                    .child(format!("{}", index + 1)),
                            )
                            .child(div().flex_1().min_w_0().child(step.clone())),
                    );
                }
            }
            column = column.child(list);
        }
        column
    }
}
