//! Oryn 结构化工具卡：两段式头部（`22×22` 图标块 + 标题 + 箭头 + 指标 + 紧凑复制键）
//! 与 `Collapsible` 全宽展开详情。

use gpui::prelude::*;
use gpui::{Div, Hsla, MouseButton, div, px};
use soxu_ui::a11y::A11yExt;
use soxu_ui::assets::Icon;
use soxu_ui::components::{CodeRole, CodeSpan, CodeView, Collapsible};

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::cards::ToolHeadline;
use crate::timeline::model::{RowId, TimelineRow, ToolTarget};
use crate::timeline::text;

use super::TimelineView;
use super::resolved_code;
use super::widgets::{activate, compact_card_button, tool_tile};
#[cfg(test)]
use super::{
    CARD_FONT_SURFACE_TOOL_PREVIEW, CARD_FONT_SURFACE_TOOL_PSEUDO, card_code_features_probe,
    record_card_code_family,
};

impl TimelineView {
    /// 五类结构化工具卡：顶部单行标题（`34px`）与下半部全宽 `Collapsible` 详情。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tool_card(
        &mut self,
        row: &TimelineRow,
        expanded: bool,
        target: &ToolTarget,
        accent: &Hsla,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let row_id = row.id;
        let headline = ToolHeadline::of(target);
        let state = self.collapsible_for(row_id, expanded, cx);
        let weak = cx.weak_entity();
        let toggle_state = state.clone();
        let details = self.tool_details(row_id, target, palette, cx);
        let title = headline.title.clone();

        let chevron = Icon::ChevronRight
            .render(14.0, palette.text_tertiary)
            .flex_none();
        let chevron = if expanded {
            chevron.with_transformation(gpui::Transformation::rotate(gpui::radians(
                std::f32::consts::FRAC_PI_2,
            )))
        } else {
            chevron
        };

        // 上段标题行：唯一一枚 `22×22` 图标块、标题、展开箭头、指标/状态与紧凑复制键。
        let mut head = div()
            .id(("tool-header", row_id as usize))
            .debug_selector(move || format!("tool-header:{row_id}"))
            .a11y_button(title.clone())
            .aria_expanded(expanded)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(crate::timeline::geometry::TOOL_CARD_FOLDED_HEIGHT_PX))
            .px(px(spacing::SPACE_2_PX))
            .cursor_pointer()
            .hover(|style| style.bg(palette.interaction_hover))
            .child(tool_tile(target.kind, palette))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(crate::timeline::geometry::TEXT_BODY_SM_PX))
                    .text_color(palette.text_primary)
                    .child(title.clone()),
            )
            .child(chevron);

        if let Some(metric) = &headline.metric {
            head = head.child(
                div()
                    .flex_none()
                    .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                    .text_color(if target.shows_diff_tally() {
                        if headline.failed {
                            palette.semantic_danger
                        } else {
                            palette.semantic_success
                        }
                    } else {
                        palette.text_tertiary
                    })
                    .child(metric.clone()),
            );
        }
        head = head.child(
            div()
                .flex_none()
                .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                .text_color(if headline.failed {
                    palette.semantic_danger
                } else if headline.pending_approval {
                    palette.semantic_warning
                } else {
                    palette.text_tertiary
                })
                .child(headline.status.clone()),
        );

        if let Some(summary) = target.copy_summary() {
            let focus = self.focus_for(&format!("tool-copy:{row_id}:summary"), cx);
            let copy = compact_card_button(
                ("tool-copy-summary", row_id as usize),
                text::COPY_SUMMARY,
                0,
                &focus,
                palette,
            )
            .flex_none()
            .debug_selector(move || format!("tool-copy-summary:{row_id}"));
            head = head.child(activate(copy, cx, move |_, _, cx| {
                cx.emit(super::TimelineEvent::CopyToolText {
                    text: summary.clone(),
                });
            }));
        }
        if let Some(output) = target.copy_output() {
            let focus = self.focus_for(&format!("tool-copy:{row_id}:output"), cx);
            let copy = compact_card_button(
                ("tool-copy-output", row_id as usize),
                text::COPY_OUTPUT,
                1,
                &focus,
                palette,
            )
            .flex_none()
            .debug_selector(move || format!("tool-copy-output:{row_id}"));
            head = head.child(activate(copy, cx, move |_, _, cx| {
                cx.emit(super::TimelineEvent::CopyToolText {
                    text: output.clone(),
                });
            }));
        }

        let head = head.on_mouse_down(MouseButton::Left, move |_, _, cx| {
            let next = toggle_state.update(cx, |state, cx| {
                let next = !state.is_open();
                state.set_open(next, cx.background_executor().now(), cx);
                next
            });
            let _ = weak.update(cx, |this, cx| this.set_row_expanded(row_id, next, cx));
        });

        // 下段：无独立标题头的 `Collapsible` 只承载全宽详情的高度 / 透明度过渡。
        let collapsible = Collapsible::new(("tool-collapsible", row_id as usize), title, &state)
            .open(expanded)
            .headerless()
            .content(details);

        div()
            .flex()
            .flex_col()
            .w_full()
            .bg(palette.surface_card)
            .rounded(px(radius::RADIUS_MD_PX))
            .border_1()
            .border_color(*accent)
            .overflow_hidden()
            .child(head)
            .child(collapsible)
    }

    /// 展开态详情：意图、伪命令行、摘要、输出预览与 artifact 产出卡。
    fn tool_details(
        &mut self,
        row_id: RowId,
        target: &ToolTarget,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let mut details = div()
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_2_PX))
            .w_full();

        if !target.intent.trim().is_empty() {
            details = details.child(
                div()
                    .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
                    .text_color(palette.text_secondary)
                    .child(target.intent.clone()),
            );
        }

        let (code_family, code_size, code_features) = resolved_code(cx);
        if !target.pseudo_lines.is_empty() {
            #[cfg(test)]
            record_card_code_family(
                cx.entity_id(),
                row_id,
                CARD_FONT_SURFACE_TOOL_PSEUDO,
                &code_family,
                code_size,
            );
            let lines = div()
                .flex()
                .flex_col()
                .gap(px(spacing::SPACE_1_PX))
                .p(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .bg(output_surface(palette, target))
                .font_family(code_family.clone())
                .font_features(code_features.clone())
                .text_size(px(code_size))
                .text_color(palette.text_primary);
            #[cfg(test)]
            let lines = lines.child(card_code_features_probe(
                cx.entity_id(),
                row_id,
                CARD_FONT_SURFACE_TOOL_PSEUDO,
            ));
            let mut lines = lines;
            for line in &target.pseudo_lines {
                lines = lines.child(line.clone());
            }
            details = details.child(lines);
        }

        if !target.summary.trim().is_empty() && target.pseudo_lines.is_empty() {
            details = details.child(
                div()
                    .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
                    .text_color(palette.text_secondary)
                    .child(target.summary.clone()),
            );
        }

        if !target.preview_lines.is_empty() {
            #[cfg(test)]
            record_card_code_family(
                cx.entity_id(),
                row_id,
                CARD_FONT_SURFACE_TOOL_PREVIEW,
                &code_family,
                code_size,
            );
            let preview = div()
                .id("tool-output-content")
                .debug_selector(|| "tool-output-content".into())
                .p(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .bg(output_surface(palette, target))
                .font_features(code_features)
                .text_size(px(code_size))
                .text_color(palette.text_primary)
                .child(CodeView::new_with_family(
                    ("tool-output-code", row_id as usize),
                    target
                        .preview_lines
                        .iter()
                        .map(|line| vec![CodeSpan::new(line.clone(), CodeRole::Plain)])
                        .collect(),
                    code_family.clone(),
                ));
            #[cfg(test)]
            let preview = preview.child(card_code_features_probe(
                cx.entity_id(),
                row_id,
                CARD_FONT_SURFACE_TOOL_PREVIEW,
            ));
            details = details.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(
                        div()
                            .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                            .text_color(palette.text_tertiary)
                            .child(text::tool_preview_heading(target)),
                    )
                    .child(
                        soxu_ui::scrollbar::ScrollArea::new(
                            ("tool-output-area", row_id as usize),
                            preview,
                        )
                        .max_height(px(crate::timeline::model::TOOL_DETAIL_MAX_HEIGHT_PX)),
                    ),
            );
        }

        if let Some((artifact_id, artifact_title)) = target.artifact() {
            details = details.child(super::artifact_card::artifact_card(
                row_id,
                artifact_id,
                artifact_title,
                palette,
            ));
        }

        if target.hidden_lines_count > 0 {
            details = details.child(
                div()
                    .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(text::tool_hidden_lines(target.hidden_lines_count)),
            );
        }
        if target.summary.trim().is_empty() && target.preview_lines.is_empty() {
            details = details.child(
                div()
                    .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(text::tool_no_payload()),
            );
        }
        details
    }
}

/// 工具输出区底色：终端命令用 `#050505` 黑匣子令牌，其余卡片用画布底色。
///
/// 设计基准：`pages/03-timeline-tools-and-checkpoints.md` §2 第 3 条（`#050505` 终端黑匣子）。
fn output_surface(palette: &Palette, target: &ToolTarget) -> gpui::Hsla {
    if matches!(target.kind, crate::timeline::model::ToolKind::Terminal) {
        palette.surface_terminal
    } else {
        palette.surface_canvas
    }
}
