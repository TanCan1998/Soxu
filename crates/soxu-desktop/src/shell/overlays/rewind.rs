//! 检查点回退窗：候选清单 + 影响范围预演 + 安全快照确认 + 两阶段执行。

use gpui::prelude::*;
use gpui::{Div, ParentElement, SharedString, Styled, div, px};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};
use soxu_ui::sp;

use super::data::{Load, RewindData};
use super::{Hooks, empty_line, note_line};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

pub(super) fn render(
    data: &RewindData,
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
    column = column.child(
        div()
            .p(px(spacing::SPACE_2_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .bg(palette.interaction_selection)
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_secondary)
            .child("回退前服务端会先创建 Safety 快照；未阅读影响范围不得执行"),
    );
    column = column.child(render_list(data, palette, hooks));
    column = column.child(render_preview(data, palette, hooks));
    column.child(render_footer(data, palette, hooks))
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
            .child("选择回退目标检查点"),
    );
    match &data.checkpoints {
        Load::Idle => block.child(note_line("尚未加载检查点", palette)),
        Load::Loading => block.child(note_line("正在加载检查点…", palette)),
        Load::Failed(reason) => block.child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.semantic_danger)
                .child(reason.clone()),
        ),
        Load::Ready(rows) if rows.is_empty() => {
            block.child(empty_line("本次会话还没有可用检查点", palette))
        }
        Load::Ready(rows) => {
            let mut list = div()
                .id("rewind-checkpoints")
                .flex()
                .flex_col()
                .max_h(px(150.0))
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
                            .on_click(select),
                        )
                        .child(
                            div()
                                .text_size(px(typography::TEXT_MICRO_PX))
                                .text_color(palette.text_ghost)
                                .child(row.created_at.clone()),
                        ),
                );
            }
            block.child(list)
        }
    }
}

fn render_preview(data: &RewindData, palette: &Palette, _hooks: &Hooks) -> Div {
    match &data.preview {
        Load::Idle => note_line("尚未预演：选择检查点后生成影响范围", palette),
        Load::Loading => note_line("正在生成回退计划…", palette),
        Load::Failed(reason) => div()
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
                        format!("工作树 {} 个文件", plan.worktree_changes.len()),
                        BadgeTone::Neutral,
                    ))
                    .child(Badge::new(
                        format!("暂存区 {} 个文件", plan.index_changes.len()),
                        BadgeTone::Neutral,
                    ))
                    .child(Badge::new(
                        format!("安全快照 {} 字节", plan.estimated_safety_bytes),
                        BadgeTone::Accent,
                    )),
            );
            for blocker in &plan.blockers {
                block = block.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.semantic_warning)
                        .child(format!("阻断：{}", blocker.summary)),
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
                    .text_color(palette.text_ghost)
                    .child(format!("计划有效期至 {}", plan.expires_at.to_rfc3339())),
            )
        }
    }
}

fn render_footer(data: &RewindData, palette: &Palette, hooks: &Hooks) -> Div {
    let preview = hooks.run(|shell, window, cx| shell.preview_rewind(window, cx));
    let execute = hooks.run(|shell, window, cx| shell.execute_rewind(window, cx));
    let acknowledge = hooks.run(|shell, _, cx| shell.acknowledge_rewind(cx));
    let ready = matches!(data.preview, Load::Ready(_));
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .flex_none();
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
                            if data.acknowledged {
                                "已阅读影响范围"
                            } else {
                                "我已阅读影响范围"
                            },
                        )
                        .variant(if data.acknowledged {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .on_click(acknowledge),
                    )
                    .child(
                        Button::new("rewind-preview", "生成回退计划")
                            .variant(ButtonVariant::Secondary)
                            .disabled(!data.can_preview())
                            .on_click(preview),
                    ),
            )
            .child(
                Button::new("rewind-execute", "执行回退")
                    .disabled(!(ready && data.acknowledged))
                    .on_click(execute),
            ),
    );
    column.child(
        div()
            .p(sp(4.0))
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_ghost)
            .child("执行采用预演返回的审批票据；失败会保留 Safety 快照供恢复"),
    )
}
