//! `Artifact` 产出卡：计划/报告摘要与审阅状态（只读展示，不伪造不可用动作）。

use gpui::prelude::*;
use gpui::{Div, div, px};
use soxu_ui::assets::Icon;

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::model::RowId;
use crate::timeline::text;

/// 工具卡展开区内的 artifact 产出卡。
///
/// **边界**：`右栏预览` 与 `批准执行` 需要独立 RPC 事件；当前壳层事件面只开放
/// `PreviewCheckpoint` / `SubmitAsk` / `ResolveApproval` / `CopyToolText` / `QuoteSelection`，
/// 因此本卡只呈现**真实存在**的审阅状态，不放置点击即死的占位按钮（MASTER §UI 禁令 7）。
pub(super) fn artifact_card(
    _row_id: RowId,
    artifact_id: &str,
    artifact_title: &str,
    palette: &Palette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(
                    Icon::FileCode
                        .render(12.0, palette.semantic_handoff)
                        .flex_none(),
                )
                .child(text::ARTIFACT_LABEL),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(palette.text_primary)
                .child(artifact_title.to_owned()),
        )
        .child(
            div()
                .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(text::artifact_review_pending(artifact_id)),
        )
}
