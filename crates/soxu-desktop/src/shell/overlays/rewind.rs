//! 检查点回退窗：候选清单 + 影响范围预演 + 安全快照确认 + 两阶段执行。

use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{Div, Entity, ParentElement, SharedString, Styled, div, px};
use soxu_ui::components::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, NoticeBanner, NoticeTone,
};
use soxu_ui::{sp, text_input::TextField};

use super::data::{Load, OverlayContext, RewindData, RewindScope};
use super::{Hooks, empty_line, note_line};
use crate::modals::{ModalKind, commit::git_write_blocker};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

pub(super) fn render(
    data: &RewindData,
    safety_field: &Entity<TextField>,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
    viewport: gpui::Size<gpui::Pixels>,
) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_3_PX))
        .min_h_0()
        .max_h(viewport.height * 0.62);
    column = column.child(NoticeBanner::new(
        "rewind-safety-hint",
        NoticeTone::Warning,
        e2::REWIND_SAFETY_HINT,
    ));
    if data.execution.is_some() {
        return column
            .child(render_preview(data, palette, hooks, context.redact_home))
            .child(render_footer(data, context, palette, hooks));
    }
    column = column.child(render_scopes(data, hooks));
    column = if data.scope == RewindScope::Checkpoint {
        column.child(render_list(data, palette, hooks))
    } else {
        column.child(crate::ui::input_refresh::PlaceholderInput::new(
            safety_field,
            e2::REWIND_SAFETY_ID,
            palette,
        ))
    };
    column = column.child(render_preview(data, palette, hooks, context.redact_home));
    column.child(render_footer(data, context, palette, hooks))
}

fn render_scopes(data: &RewindData, hooks: &Hooks) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(spacing::SPACE_1_PX))
        .children(
            RewindScope::ALL
                .into_iter()
                .enumerate()
                .map(|(index, scope)| {
                    Button::new(("rewind-scope", index), scope.label())
                        .variant(if data.scope == scope {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .size(ButtonSize::Md)
                        .on_click(hooks.run(move |shell, _, cx| shell.set_rewind_scope(scope, cx)))
                }),
        )
}

fn render_list(data: &RewindData, palette: &Palette, hooks: &Hooks) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .min_h_0()
        .p(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
    block = block.child(
        div()
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(palette.text_secondary)
            .child(e2::REWIND_SELECT),
    );
    match &data.checkpoints {
        Load::Idle => block.child(note_line(e2::REWIND_CHECKPOINT_IDLE, palette)),
        Load::Loading => block.child(note_line(e2::REWIND_CHECKPOINT_LOADING, palette)),
        Load::Failed(reason) | Load::Localized { text: reason, .. } => block.child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.semantic_danger)
                .child(reason.clone()),
        ),
        Load::Ready(rows) if rows.is_empty() => {
            block.child(empty_line(e2::REWIND_CHECKPOINT_EMPTY, palette))
        }
        Load::Ready(rows) => {
            let mut list = div()
                .id("rewind-checkpoints")
                .flex()
                .flex_col()
                .max_h(px(crate::tokens::sizing::SIDEBAR_ROW_HEIGHT_PX * 4.0))
                .overflow_y_scroll();
            for row in rows {
                let id = row.id.clone();
                let selected = data.selected.as_deref() == Some(row.id.as_str());
                let select = hooks.run(move |shell, _, cx| shell.select_rewind_checkpoint(&id, cx));
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(spacing::SPACE_2_PX))
                        .when(selected, |line| line.bg(palette.interaction_selected))
                        .child(
                            Button::new(
                                SharedString::from(format!("rewind-row:{}", row.id)),
                                row.label(),
                            )
                            .variant(if selected {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Ghost
                            })
                            .size(ButtonSize::Md)
                            .on_click(select),
                        )
                        .child(
                            div()
                                .text_size(px(typography::TEXT_MICRO_PX))
                                .text_color(palette.text_tertiary)
                                .child(row.created_at.clone()),
                        ),
                );
            }
            block.child(list)
        }
    }
}

fn render_preview(data: &RewindData, palette: &Palette, _hooks: &Hooks, redact_home: bool) -> Div {
    match &data.preview {
        Load::Idle => note_line(e2::REWIND_PLAN_IDLE, palette),
        Load::Loading => note_line(e2::REWIND_PLAN_LOADING, palette),
        Load::Failed(reason) | Load::Localized { text: reason, .. } => div()
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(palette.semantic_danger)
            .child(reason.clone()),
        Load::Ready(plan) => {
            let mut block = div()
                .flex()
                .flex_col()
                .gap(px(spacing::SPACE_1_PX))
                .p(px(spacing::SPACE_3_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .bg(palette.surface_card_muted)
                .border_1()
                .border_color(palette.border_subtle);
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(Badge::new(
                        e2::rewind_worktree_count(plan.worktree_changes.len()),
                        BadgeTone::Neutral,
                    ))
                    .child(Badge::new(
                        e2::rewind_index_count(plan.index_changes.len()),
                        BadgeTone::Neutral,
                    ))
                    .child(Badge::new(
                        e2::rewind_safety_size(plan.estimated_safety_bytes),
                        BadgeTone::Accent,
                    )),
            );
            for blocker in &plan.blockers {
                block = block.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.semantic_warning)
                        .child(e2::plan_blocker(&crate::shell::redact_export_text(
                            &blocker.summary,
                            redact_home,
                        ))),
                );
            }
            for change in plan.worktree_changes.iter().take(8) {
                block = block.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(format!("{:?} {}", change.change.kind, change.change.path)),
                );
            }
            block.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(e2::rewind_plan_expiry(plan.expires_at.to_rfc3339())),
            )
        }
    }
}

fn render_footer(
    data: &RewindData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let preview = hooks.run(|shell, window, cx| shell.preview_rewind(window, cx));
    let execute = hooks.run(|shell, window, cx| shell.execute_rewind(window, cx));
    let acknowledge = hooks.run(|shell, _, cx| shell.acknowledge_rewind(cx));
    let ready = matches!(data.preview, Load::Ready(_));
    let blocker = git_write_blocker(ModalKind::Rewind, context.connected, context.git_write);
    let acknowledged = data.is_acknowledged();
    let can_execute = data.execution.is_none()
        && blocker.is_none()
        && acknowledged
        && data
            .preview
            .ready()
            .is_some_and(|plan| plan.blockers.is_empty() && plan.expires_at > chrono::Utc::now());
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .flex_none();
    if let Some(reason) = blocker {
        let selector = format!("rewind-git-write-blocker:{reason}");
        column = column.child(note_line(reason, palette).debug_selector(move || selector.clone()));
    }
    if let Some(error) = &data.error {
        column = column.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_danger)
                .child(error.clone()),
        );
    }
    column = column.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(spacing::SPACE_2_PX))
                    .child(
                        Button::new(
                            "rewind-ack",
                            if acknowledged {
                                e2::REWIND_ACKNOWLEDGED
                            } else {
                                e2::REWIND_ACKNOWLEDGE
                            },
                        )
                        .variant(if acknowledged {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .size(ButtonSize::Md)
                        .disabled(!ready || data.execution.is_some())
                        .on_click(acknowledge),
                    )
                    .child(
                        Button::new("rewind-preview", e2::REWIND_PREVIEW)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Md)
                            .disabled(!data.can_preview())
                            .on_click(preview),
                    ),
            )
            .child(
                Button::new("rewind-execute", e2::REWIND_EXECUTE)
                    .size(ButtonSize::Md)
                    .disabled(!can_execute)
                    .on_click(execute),
            ),
    );
    column.child(
        div()
            .p(sp(spacing::SPACE_1_PX))
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .child(e2::REWIND_EXECUTION_HINT),
    )
}
