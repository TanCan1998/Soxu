//! 审批 / 提问卡消解后的审计行与 200ms 坍缩方向：自展开态高度平滑收拢至 `34px`。

use gpui::prelude::*;
use gpui::{Div, Hsla, Window, div, px};
use soxu_ui::assets::Icon;

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::geometry::TOOL_CARD_FOLDED_HEIGHT_PX;
use crate::timeline::model::TimelineRow;
use crate::timeline::text;

use super::TimelineView;

impl TimelineView {
    /// 已消解审批卡：自展开态高度平滑坍缩至单行 `34px` 审计记录。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn approval_audit_row(
        &mut self,
        window: &mut Window,
        row: &TimelineRow,
        approval_id: &str,
        audit: &str,
        border: Hsla,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let progress = self.collapse_progress_for(
            approval_id,
            cx.reduce_motion(),
            cx.background_executor().now(),
        );
        if progress < 1.0 {
            window.request_animation_frame();
        }
        let selector = approval_id.to_owned();
        let start_height = self
            .pending_card_heights
            .borrow()
            .get(&row.id)
            .copied()
            .unwrap_or(crate::timeline::geometry::APPROVAL_CARD_EXPANDED_HEIGHT_PX)
            .min(crate::timeline::geometry::APPROVAL_CARD_HEIGHT_PX);
        audit_row_shell(start_height, progress, border, palette)
            .debug_selector(move || format!("approval-audit:{selector}"))
            .child(
                Icon::Check
                    .render(14.0, palette.semantic_success)
                    .flex_none(),
            )
            .child(format!("{} · {audit}", row.title))
    }

    /// 已提交提问卡：自展开态高度平滑坍缩至单行 `34px` 审计记录。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ask_audit_row(
        &mut self,
        window: &mut Window,
        row: &TimelineRow,
        request_id: &str,
        submitted_at: &str,
        accent: Hsla,
        palette: &Palette,
        start_height: f32,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let progress = self.collapse_progress_for(
            request_id,
            cx.reduce_motion(),
            cx.background_executor().now(),
        );
        if progress < 1.0 {
            window.request_animation_frame();
        }
        let selector = request_id.to_owned();
        let start_height = self
            .pending_card_heights
            .borrow()
            .get(&row.id)
            .copied()
            .unwrap_or(start_height);
        audit_row_shell(start_height, progress, accent, palette)
            .debug_selector(move || format!("ask-audit:{selector}"))
            .child(
                Icon::Check
                    .render(14.0, palette.semantic_success)
                    .flex_none(),
            )
            .child(text::ask_submitted(&row.title, submitted_at))
    }
}

fn audit_row_shell(start_height: f32, progress: f32, border: Hsla, palette: &Palette) -> Div {
    let folded = TOOL_CARD_FOLDED_HEIGHT_PX;
    let height = folded + (start_height - folded).max(0.0) * (1.0 - progress.clamp(0.0, 1.0));
    div()
        .flex()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .w_full()
        .h(px(height))
        .overflow_hidden()
        .px(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(border)
        .text_size(px(12.0))
        .text_color(palette.text_secondary)
        .opacity((0.25 + 0.75 * progress).clamp(0.0, 1.0))
}
