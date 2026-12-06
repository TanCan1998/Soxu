//! 结构化提交弹窗：三栏信息架构 + 文件勾选 + 门禁 + 两阶段预演/执行。

use gpui::prelude::*;
use gpui::{Div, Entity, ParentElement, SharedString, Styled, div, px};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};
use soxu_ui::text_input::TextField;

use super::data::{CommitData, Load};
use super::{Hooks, empty_line, note_line};
use crate::modals::CommitKind;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

pub(super) fn render(
    data: &CommitData,
    fields: (&Entity<TextField>, &Entity<TextField>),
    palette: &Palette,
    hooks: &Hooks,
    viewport: gpui::Size<gpui::Pixels>,
) -> Div {
    let (summary, scope) = fields;
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_3_PX))
        .min_h_0()
        .max_h(viewport.height * 0.7);
    column = column.child(render_types(data, palette, hooks));
    column = column.child(
        div()
            .flex()
            .flex_row()
            .gap(px(spacing::SPACE_2_PX))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(summary.clone()),
            )
            .child(
                div()
                    .w(px(160.0))
                    .flex_shrink_0()
                    .child(scope.clone()),
            ),
    );
    column = column.child(render_files(data, palette, hooks));
    column = column.child(render_gate(data, palette));
    column = column.child(render_preview(data, palette));
    column.child(render_footer(data, palette, hooks))
}

fn render_types(data: &CommitData, palette: &Palette, hooks: &Hooks) -> Div {
    let mut row = div().flex().flex_row().flex_wrap().gap(px(spacing::SPACE_1_PX));
    for kind in CommitKind::ALL {
        let selected = data.draft.kind == kind;
        let handler = hooks.run(move |shell, _, cx| shell.set_commit_kind(kind, cx));
        row = row.child(
            Button::new(
                SharedString::from(format!("commit-kind:{}", kind.type_name())),
                kind.label(),
            )
            .variant(if selected {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .on_click(handler),
        );
    }
    row.child(
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_ghost)
            .child(format!("首行：{}", data.draft.first_line())),
    )
}

fn render_files(data: &CommitData, palette: &Palette, hooks: &Hooks) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .p(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
    block = block.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(palette.text_secondary)
            .child(format!(
                "变更文件（{} / {} 已勾选）",
                data.selected_paths().len(),
                data.draft.files.len()
            )),
    );
    if data.draft.files.is_empty() {
        return block.child(empty_line(
            "右栏暂无可见变更：先在右栏 Diff 页签选择基准或刷新清单",
            palette,
        ));
    }
    let mut list = div()
        .id("commit-files")
        .flex()
        .flex_col()
        .max_h(px(180.0))
        .overflow_y_scroll();
    for file in &data.draft.files {
        let path = file.path.clone();
        let toggle = hooks.run(move |shell, _, cx| shell.toggle_commit_file(&path, cx));
        list = list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .py(px(spacing::SPACE_HALF_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .child(
                    Button::new(
                        SharedString::from(format!("commit-file:{}", file.path)),
                        if file.staged { "✓" } else { "·" },
                    )
                    .variant(ButtonVariant::Ghost)
                    .on_click(toggle),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(if file.staged {
                            palette.text_primary
                        } else {
                            palette.text_ghost
                        })
                        .child(file.path.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(palette.text_tertiary)
                        .child(file.stat_label()),
                ),
        );
    }
    block.child(list)
}

fn render_gate(data: &CommitData, palette: &Palette) -> Div {
    let gate = data.draft.gate();
    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(spacing::SPACE_1_PX));
    for (label, ok) in [
        ("首行格式", gate.first_line_ok),
        ("范围合法", gate.scope_ok),
        ("无个人路径", gate.no_private_path),
        ("密钥扫描", gate.secret_scan_ok),
    ] {
        row = row.child(Badge::new(
            label,
            if ok {
                BadgeTone::Success
            } else {
                BadgeTone::Warning
            },
        ));
    }
    row.child(
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_ghost)
            .child("范围仅允许 [a-z0-9_/-]；首行 4~72 字"),
    )
}

fn render_preview(data: &CommitData, palette: &Palette) -> Div {
    match &data.preview {
        Load::Idle => note_line("尚未生成提交计划：门禁通过后可预演", palette),
        Load::Loading => note_line("正在生成提交计划…", palette),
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
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(format!(
                        "计划 {} · 分支 {} · 父提交 {}",
                        plan.operation_id.0.get(..8).unwrap_or(&plan.operation_id.0),
                        plan.target_branch_ref,
                        plan.parent_oid.get(..8).unwrap_or(&plan.parent_oid)
                    )),
            );
            if !plan.blockers.is_empty() {
                let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
                for blocker in &plan.blockers {
                    list = list.child(
                        div()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.semantic_warning)
                            .child(format!("阻断：{}", blocker.summary)),
                    );
                }
                block = block.child(list);
            }
            if !plan.requirements.hooks.is_empty() || plan.requirements.signature_required {
                block = block.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(format!(
                            "提交校验：{} 个钩子 · 签名要求 {}",
                            plan.requirements.hooks.len(),
                            if plan.requirements.signature_required {
                                "是"
                            } else {
                                "否"
                            }
                        )),
                );
            }
            block.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_ghost)
                    .child(format!(
                        "计划有效期至 {}，过期需重新预演",
                        plan.expires_at.to_rfc3339()
                    )),
            )
        }
    }
}

fn render_footer(data: &CommitData, palette: &Palette, hooks: &Hooks) -> Div {
    let preview = hooks.run(|shell, window, cx| shell.preview_commit(window, cx));
    let execute = hooks.run(|shell, window, cx| shell.execute_commit(window, cx));
    let can_execute = matches!(data.preview, Load::Ready(_));
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .flex_none();
    if !can_execute {
        column = column.child(
            div()
                .p(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .bg(palette.interaction_selection)
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child("执行前必须先预演：预演会固化本计划的文件集合与提交消息摘要"),
        );
    }
    column.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_ghost)
                    .child("提交只影响勾选路径，未勾选的暂存变更保持原样"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(spacing::SPACE_2_PX))
                    .child(
                        Button::new("commit-preview", "生成预演")
                            .variant(ButtonVariant::Secondary)
                            .disabled(!data.can_preview())
                            .on_click(preview),
                    )
                    .child(
                        Button::new("commit-execute", "立即提交")
                            .disabled(!can_execute)
                            .on_click(execute),
                    ),
            ),
    )
}
