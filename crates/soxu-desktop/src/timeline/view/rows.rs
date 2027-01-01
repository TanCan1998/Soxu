//! 行分派：按 [`TimelineRowKind`] 套用 03 页规定的骨架。

use gpui::prelude::*;
use gpui::{Div, Hsla, SharedString, Window, div, px};
use soxu_ui::markdown::MarkdownView;
#[cfg(test)]
use soxu_ui::measure::PrepaintMeasure;
use soxu_ui::{TypographyConfig, TypographyExt};

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::model::{TimelineRow, TimelineRowKind, TimelineRowTarget};
use crate::timeline::text;

use super::TimelineView;
use super::widgets::{activate, tone_color};

impl TimelineView {
    /// 单行渲染：按行类别套用设计页规定的卡片骨架。
    pub(super) fn row_element(
        &mut self,
        window: &mut Window,
        palette: &Palette,
        row: &TimelineRow,
        measure: f32,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let expanded = self.is_row_expanded(row);
        let accent = tone_color(palette, row.tone);
        let base = div().w_full().flex().flex_col();
        let target = self.snapshot.target(row.id).cloned();

        match (&row.kind, target) {
            (TimelineRowKind::UserMessage, _) => {
                let base = base.items_end().child(user_bubble(
                    palette,
                    row,
                    measure,
                    &soxu_ui::theme::typography::current(cx),
                ));
                self.message_row_wrapper(row.id, palette, cx, base)
                    .into_any_element()
            }
            (TimelineRowKind::AssistantMessage, _) => {
                let body = self.assistant_body(window, palette, row, cx);
                let base = base.child(body);
                self.message_row_wrapper(row.id, palette, cx, base)
                    .into_any_element()
            }
            (
                TimelineRowKind::Checkpoint,
                Some(TimelineRowTarget::Checkpoint { checkpoint_id }),
            ) => base
                .items_center()
                .child(self.checkpoint_row(row, Some(checkpoint_id.as_str()), palette, cx))
                .into_any_element(),
            (TimelineRowKind::Checkpoint, _) => base
                .items_center()
                .child(self.checkpoint_row(row, None, palette, cx))
                .into_any_element(),
            (TimelineRowKind::LiveSteps, _) => base
                .child(self.live_steps_row(window, row, palette, cx))
                .into_any_element(),
            (TimelineRowKind::ToolCard, Some(TimelineRowTarget::Tool(target))) => base
                .items_start()
                .child(self.tool_card(row, expanded, &target, &accent, palette, cx))
                .into_any_element(),
            (TimelineRowKind::ApprovalGate, Some(TimelineRowTarget::Approval(target))) => base
                .items_start()
                .child(self.approval_card(window, row, expanded, &target, &accent, palette, cx))
                .into_any_element(),
            (TimelineRowKind::AskQuestion, Some(TimelineRowTarget::Ask(target))) => base
                .items_start()
                .child(self.ask_card(window, row, expanded, &target, &accent, palette, cx))
                .into_any_element(),
            (
                TimelineRowKind::ToolCard
                | TimelineRowKind::ApprovalGate
                | TimelineRowKind::AskQuestion,
                _,
            ) => base
                .items_start()
                .child(self.generic_card(row, expanded, &accent, palette, cx))
                .into_any_element(),
        }
    }

    /// Agent 回复：Markdown 渲染 + 文档级选区引用。
    fn assistant_body(
        &mut self,
        window: &mut Window,
        palette: &Palette,
        row: &TimelineRow,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let row_id = row.id;
        let group: SharedString = format!("timeline-msg-{row_id}").into();
        let header = super::message_header::assistant_header(
            self, row_id, &row.title, group, window, palette, cx,
        );
        let mut column = div().flex().flex_col().gap(px(6.0)).min_w_0().child(header);
        if let Some(body) = row.subtitle.clone() {
            let link_view = cx.weak_entity();
            let copy_view = cx.weak_entity();
            let markdown = MarkdownView::from_markdown(
                SharedString::from(format!("timeline-md-{row_id}")),
                &body,
            )
            .on_link_click(move |target, _window, cx| {
                let target = target.to_owned();
                let _ = link_view.update(cx, |_, cx| {
                    cx.emit(super::TimelineEvent::OpenLink { target });
                });
            })
            .on_code_copy(move |code, _window, cx| {
                let text = code.to_owned();
                let _ = copy_view.update(cx, |_, cx| {
                    cx.emit(super::TimelineEvent::CopyCode { text });
                });
            })
            .on_selection_change(cx.listener(
                move |this, selected: &str, _window, cx| {
                    let trimmed = selected.trim();
                    if trimmed.is_empty() {
                        return;
                    }
                    this.set_quote_selection(trimmed.to_owned(), None, cx);
                },
            ));
            column = column.child(markdown);
            #[cfg(test)]
            {
                column = column.child(PrepaintMeasure::new(move |bounds, window, _| {
                    super::ASSISTANT_LAYOUTS.with_borrow_mut(|rows| {
                        rows.insert(
                            row_id,
                            (bounds.origin, bounds, window.content_mask().bounds),
                        );
                    });
                }));
            }
        }
        column
    }

    /// 兜底卡片（协议缺目标时仍给出可点击折叠骨架，不伪造内容）。
    fn generic_card(
        &mut self,
        row: &TimelineRow,
        expanded: bool,
        accent: &Hsla,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let row_id = row.id;
        let focus = self.focus_for(&format!("generic-card:{row_id}"), cx);
        let tracked_focus = super::widgets::tab_focus(&focus, 0, true);
        let clickable = div()
            .id(("timeline-card", row_id as usize))
            .role(gpui::Role::Button)
            .aria_expanded(expanded)
            .track_focus(&tracked_focus)
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .border_1()
            .border_color(super::widgets::transparent_border())
            .rounded(px(radius::RADIUS_XS_PX))
            .cursor_pointer()
            .aria_label(row.title.clone())
            .hover(|style| style.bg(palette.interaction_hover))
            .active(|style| style.bg(palette.interaction_pressed));
        let clickable = activate(clickable, cx, move |this, _window, cx| {
            this.toggle_row(row_id);
            cx.notify();
        });
        let mut card = div()
            .flex()
            .flex_col()
            .w_full()
            .bg(palette.surface_card)
            .rounded(px(radius::RADIUS_MD_PX))
            .border_1()
            .border_color(*accent)
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_2_PX))
            .child(
                clickable
                    .flex()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .h(px(crate::timeline::model::TOOL_CARD_FOLDED_HEIGHT_PX))
                    .text_size(px(12.5))
                    .text_color(palette.text_primary)
                    .child(row.title.clone()),
            );
        if expanded && row.body_lines > 0 {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(spacing::SPACE_1_PX))
                    .pb(px(spacing::SPACE_2_PX))
                    .text_size(px(12.0))
                    .text_color(palette.text_secondary)
                    .child(
                        row.subtitle
                            .clone()
                            .unwrap_or_else(|| text::detail_line_count(row.body_lines)),
                    ),
            );
        }
        card
    }
}

/// 用户消息：右对齐 `#212121` 胶囊（03 §1 第 1 条）。
fn user_bubble(palette: &Palette, row: &TimelineRow, measure: f32, typo: &TypographyConfig) -> Div {
    let row_id = row.id;
    div()
        .debug_selector(move || format!("timeline-user-bubble:{row_id}"))
        .max_w(px(measure * 0.78))
        .px(px(spacing::SPACE_4_PX))
        .py(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_LG_PX))
        .bg(palette.surface_raised)
        .border_1()
        .border_color(palette.border_subtle)
        .text_body(palette, typo)
        .text_color(palette.text_primary)
        .child(row.title.clone())
}
