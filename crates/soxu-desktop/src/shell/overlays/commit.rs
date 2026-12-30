//! 结构化提交弹窗：三栏信息架构 + 文件勾选 + 门禁 + 两阶段预演/执行。

use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{Div, ParentElement, SharedString, Styled, div, px};
use soxu_ui::Icon;
use soxu_ui::components::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, IconButton, NoticeBanner, NoticeTone,
};
use soxu_ui::text_editor::TextEditor;

use super::data::{CommitData, Load, OverlayContext};
use super::{Hooks, OverlayFields, empty_line, note_line};
use crate::modals::{CommitKind, ModalKind, commit::git_write_blocker};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

pub(super) fn render(
    data: &CommitData,
    fields: &OverlayFields,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
    viewport: gpui::Size<gpui::Pixels>,
    cx: &gpui::App,
) -> Div {
    let ui_family = soxu_ui::theme::typography::current(cx).ui_family;
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_3_PX))
        .min_h_0()
        .max_h(viewport.height * 0.7);
    if data.execution.is_some() {
        return column
            .child(note_line(data.message(), palette))
            .child(render_preview(data, palette, context.redact_home))
            .child(render_footer(data, context, palette, hooks));
    }
    column = column.child(render_types(data, palette, hooks));
    column =
        column.child(
            div()
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .child(div().flex_1().min_w_0().child(
                    crate::ui::input_refresh::PlaceholderInput::new(
                        &fields.commit_summary,
                        e2::COMMIT_SUMMARY_PLACEHOLDER,
                        palette,
                    ),
                ))
                .child(div().w(gpui::relative(0.35)).flex_shrink_0().child(
                    crate::ui::input_refresh::PlaceholderInput::new(
                        &fields.commit_scope,
                        e2::COMMIT_SCOPE_PLACEHOLDER,
                        palette,
                    ),
                )),
        );
    column = column.child(render_scopes(data, hooks));
    let body_placeholder = data
        .draft
        .body
        .is_empty()
        .then(|| e2::COMMIT_BODY_PLACEHOLDER.text());
    column = column.child(
        div()
            .relative()
            .w_full()
            .when_some(body_placeholder, |container, placeholder| {
                record_commit_placeholder_family(&ui_family);
                container.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .font_family(ui_family.clone())
                        .text_size(px(typography::TEXT_BODY_PX))
                        .line_height(px(typography::TEXT_BODY_PX * 1.5))
                        .text_color(palette.text_tertiary)
                        .child(SharedString::from(placeholder.to_owned())),
                )
            })
            .child(TextEditor::new("commit-body", &fields.commit_body)),
    );
    column = column.child(render_files(data, palette, hooks));
    column = column.child(render_gate(data, palette));
    column = column.child(render_preview(data, palette, context.redact_home));
    column.child(render_footer(data, context, palette, hooks))
}

fn render_scopes(data: &CommitData, hooks: &Hooks) -> Div {
    use crate::modals::commit::{SCOPE_NONE_LABEL, SCOPE_PRESETS};
    let mut row = div().flex().flex_wrap().gap(px(spacing::SPACE_1_PX));
    for (label, scope) in std::iter::once((SCOPE_NONE_LABEL, ""))
        .chain(SCOPE_PRESETS.map(|scope| (crate::i18n::LocalizedStr::new(scope), scope)))
    {
        let selected = data.draft.scope == scope;
        row = row.child(
            Button::new(SharedString::from(format!("commit-scope:{scope}")), label)
                .variant(if selected {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                })
                .size(ButtonSize::Md)
                .on_click(hooks.run(move |shell, _, cx| shell.set_commit_scope(scope, cx))),
        );
    }
    row
}

fn render_types(data: &CommitData, palette: &Palette, hooks: &Hooks) -> Div {
    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(spacing::SPACE_1_PX));
    for kind in CommitKind::ALL {
        let selected = data.draft.kind == kind;
        let handler = hooks.run(move |shell, _, cx| shell.set_commit_kind(kind, cx));
        row = row.child(
            Button::new(
                SharedString::from(format!("commit-kind:{}", kind.type_name())),
                if data.draft.emoji_prefix {
                    kind.label()
                } else {
                    kind.type_name().to_owned()
                },
            )
            .variant(if selected {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .size(ButtonSize::Md)
            .on_click(handler),
        );
    }
    row.child(
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .child(e2::commit_first_line(data.draft.first_line())),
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
            .child(e2::commit_file_count(
                data.selected_paths().len(),
                data.draft.files.len(),
            )),
    );
    if data.draft.files.is_empty() {
        return block.child(empty_line(e2::COMMIT_FILES_EMPTY, palette));
    }
    let mut list = div()
        .id("commit-files")
        .flex()
        .flex_col()
        .max_h(px(crate::tokens::sizing::SIDEBAR_ROW_HEIGHT_PX * 5.0))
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
                    IconButton::new(
                        SharedString::from(format!("commit-file:{}", file.path)),
                        if file.staged {
                            Icon::Check
                        } else {
                            Icon::Square
                        },
                        e2::commit_toggle_file(&file.path),
                    )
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
                            palette.text_tertiary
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
        (e2::COMMIT_FIRST_LINE_GATE, gate.first_line_ok),
        (e2::COMMIT_SCOPE_GATE, gate.scope_ok),
        (e2::COMMIT_PATH_GATE, gate.no_private_path),
        (e2::COMMIT_SECRET_GATE, gate.secret_scan_ok),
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
            .text_color(palette.text_tertiary)
            .child(e2::COMMIT_FORMAT_HINT),
    )
}

fn render_preview(data: &CommitData, palette: &Palette, redact_home: bool) -> Div {
    match &data.preview {
        Load::Idle => note_line(e2::COMMIT_PLAN_IDLE, palette),
        Load::Loading => note_line(e2::COMMIT_PLAN_LOADING, palette),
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
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(e2::commit_plan_identity(
                        plan.operation_id.0.get(..8).unwrap_or(&plan.operation_id.0),
                        &plan.target_branch_ref,
                        plan.parent_oid.get(..8).unwrap_or(&plan.parent_oid),
                    )),
            );
            if !plan.blockers.is_empty() {
                let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
                for blocker in &plan.blockers {
                    list = list.child(
                        div()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.semantic_warning)
                            .child(e2::plan_blocker(&crate::shell::redact_export_text(
                                &blocker.summary,
                                redact_home,
                            ))),
                    );
                }
                block = block.child(list);
            }
            if !plan.requirements.hooks.is_empty() || plan.requirements.signature_required {
                block = block.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(e2::commit_plan_requirements(
                            plan.requirements.hooks.len(),
                            if plan.requirements.signature_required {
                                e2::YES
                            } else {
                                e2::NO
                            },
                        )),
                );
            }
            block.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(e2::commit_plan_expiry(plan.expires_at.to_rfc3339())),
            )
        }
    }
}

fn render_footer(
    data: &CommitData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let preview = hooks.run(|shell, window, cx| shell.preview_commit(window, cx));
    let execute = hooks.run(|shell, window, cx| shell.execute_commit(window, cx));
    let blocker = git_write_blocker(ModalKind::Commit, context.connected, context.git_write);
    let can_execute = data.execution.is_none()
        && blocker.is_none()
        && data.draft.can_submit()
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
        let selector = format!("commit-git-write-blocker:{reason}");
        column = column.child(note_line(reason, palette).debug_selector(move || selector.clone()));
    } else if !can_execute {
        column = column.child(NoticeBanner::new(
            "commit-preview-gate-hint",
            NoticeTone::Info,
            e2::COMMIT_PREVIEW_GATE_HINT,
        ));
    }
    if let Some(status) = &data.error {
        column = column.child(note_line(status.clone(), palette));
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
                    .text_color(palette.text_tertiary)
                    .child(e2::COMMIT_SELECTION_HINT),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(spacing::SPACE_2_PX))
                    .child(
                        Button::new("commit-preview", e2::COMMIT_PREVIEW)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Md)
                            .disabled(!data.can_preview())
                            .on_click(preview),
                    )
                    .child(
                        Button::new("commit-execute", e2::COMMIT_EXECUTE)
                            .size(ButtonSize::Md)
                            .disabled(!can_execute)
                            .on_click(execute),
                    ),
            ),
    )
}

fn record_commit_placeholder_family(family: &SharedString) {
    #[cfg(test)]
    test_hooks::record(family);
    #[cfg(not(test))]
    let _ = family;
}

#[cfg(test)]
pub(super) fn last_rendered_commit_placeholder_family() -> Option<String> {
    test_hooks::last_rendered_family()
}

#[cfg(test)]
mod test_hooks {
    use std::cell::RefCell;

    use gpui::SharedString;

    thread_local! {
        static RENDERED_COMMIT_PLACEHOLDER_FAMILY: RefCell<Option<SharedString>> =
            const { RefCell::new(None) };
    }

    pub(super) fn record(family: &SharedString) {
        RENDERED_COMMIT_PLACEHOLDER_FAMILY.with_borrow_mut(|slot| *slot = Some(family.clone()));
    }

    pub(super) fn last_rendered_family() -> Option<String> {
        RENDERED_COMMIT_PLACEHOLDER_FAMILY
            .with_borrow(|slot| slot.as_ref().map(ToString::to_string))
    }
}
