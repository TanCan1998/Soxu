//! Diff 行渲染：统一单栏、真 Split 双栏与行级内联批注输入条。
//!
//! 全部行等高（[`DIFF_ROW_HEIGHT_PX`]），因为补丁区跑在 `uniform_list` 里：
//! 等高是虚拟化正确性的前提，行内批注以徽标形式出现，输入条固定在列表上方。

use gpui::{AnyElement, Context, Div, Entity, SharedString, div, prelude::*, px};
use soxu_ui::{
    Icon, a11y::A11yExt, components::CodeRole, components::CodeSpan, components::CodeView,
    text_input::TextField,
};

use crate::i18n::right_panel_text as copy;
use crate::right_panel::PanelHost;
use crate::right_panel::RightPanelCommand;
use crate::right_panel::RightPanelState;
use crate::right_panel::diff::DIFF_ROW_HEIGHT_PX;
use crate::right_panel::diff::model::{Annotation, AnnotationTarget, CheckpointListState};
use crate::right_panel::diff::parse::{DiffLine, DiffLineKind, gutter_side_width_px};
use crate::right_panel::widgets;
use crate::right_panel::{RowClick, cmd, on_row_click};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

/// 行内批注徽标尺寸。
const ANNOTATION_ICON_PX: f32 = 10.0;

/// 行底色与前景色（变更行使用语义色 10% 透明铺底）。
fn row_style(line: &DiffLine, palette: &Palette) -> (gpui::Hsla, CodeRole, gpui::Hsla) {
    match line.kind {
        DiffLineKind::Addition => (
            widgets::with_alpha(palette.semantic_success, 0.10),
            CodeRole::Plain,
            palette.semantic_success,
        ),
        DiffLineKind::Removal => (
            widgets::with_alpha(palette.semantic_danger, 0.10),
            CodeRole::Plain,
            palette.semantic_danger,
        ),
        DiffLineKind::Hunk => (
            palette.surface_card,
            CodeRole::Comment,
            palette.text_tertiary,
        ),
        DiffLineKind::Context => (
            palette.surface_canvas,
            CodeRole::Plain,
            palette.text_tertiary,
        ),
    }
}

/// 单栏行号槽 + 标记 + 代码。
fn line_cell(line_index: usize, line: &DiffLine, palette: &Palette) -> Div {
    let (_, role, gutter_color) = row_style(line, palette);
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_row()
                .flex_none()
                .w(px(gutter_side_width_px() * 2.0))
                .justify_end()
                .gap(px(spacing::SPACE_1_PX))
                .px(px(spacing::SPACE_1_PX))
                .border_r_1()
                .border_color(palette.border_hairline)
                .text_size(px(typography::TEXT_CODE_PX))
                .text_color(gutter_color)
                .child(line.old_gutter())
                .child(line.new_gutter()),
        )
        .child(
            div()
                .flex_none()
                .w(px(spacing::SPACE_3_PX))
                .text_size(px(typography::TEXT_CODE_PX))
                .text_color(gutter_color)
                .child(line.kind.marker()),
        )
        .child(div().flex_1().min_w_0().child(CodeView::new(
            ("diff-code-line", line_index),
            vec![vec![CodeSpan::new(line.text.clone(), role)]],
        )))
}

/// 行尾批注徽标（已有批注时可见，点击删除）。
fn annotation_badge(
    annotation: &Annotation,
    palette: &Palette,
    click: &RowClick,
) -> impl IntoElement {
    let line = annotation.line;
    div()
        .id(SharedString::from(format!("annotation-badge:{line}")))
        .flex_none()
        .flex()
        .items_center()
        .px(px(spacing::SPACE_1_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(palette.surface_raised)
        .a11y_button(copy::ann_row_aria(line))
        .tab_index(0)
        .cursor_pointer()
        .on_click(on_row_click(click))
        .child(Icon::render(
            Icon::MessageSquare,
            ANNOTATION_ICON_PX,
            palette.text_secondary,
        ))
}

/// 单栏（Unified）一行。
pub(crate) fn unified_row(
    line_index: usize,
    line: &DiffLine,
    palette: &Palette,
    annotation: Option<&Annotation>,
    targeted: bool,
    open_draft: &RowClick,
    remove: &RowClick,
) -> AnyElement {
    let (row_bg, _, _) = row_style(line, palette);
    let mut row = div()
        .id(("diff-row", line_index))
        .debug_selector(move || format!("diff-row:{line_index}"))
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(DIFF_ROW_HEIGHT_PX))
        .min_w_0()
        .bg(if targeted {
            palette.interaction_selected
        } else {
            row_bg
        })
        .child(line_cell(line_index, line, palette));
    if line.kind != DiffLineKind::Hunk {
        row = row.cursor_pointer().on_click(on_row_click(open_draft));
    }
    if let Some(annotation) = annotation {
        row = row.child(annotation_badge(annotation, palette, remove));
    }
    row.into_any_element()
}

/// 双栏（Split）一行：左旧右新，空位保留占位底纹。
pub(crate) fn split_row(
    row_index: usize,
    left: Option<usize>,
    right: Option<usize>,
    lines: &[DiffLine],
    palette: &Palette,
    targeted: Option<usize>,
    open_draft: &RowClick,
) -> AnyElement {
    let mut container = div()
        .id(("diff-split-row", row_index))
        .debug_selector(move || format!("diff-split-row:{row_index}"))
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(DIFF_ROW_HEIGHT_PX))
        .min_w_0();
    for (side, cell) in [left, right].into_iter().enumerate() {
        let half = div()
            .id(("diff-split-half", row_index * 2 + side))
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .when(side == 0, |half| {
                half.border_r_1().border_color(palette.border_hairline)
            });
        let half = match cell {
            Some(line_index) => match lines.get(line_index) {
                Some(line) => {
                    let (row_bg, _, _) = row_style(line, palette);
                    let mut half = half
                        .bg(if targeted == Some(line_index) {
                            palette.interaction_selected
                        } else {
                            row_bg
                        })
                        .child(line_cell(line_index, line, palette));
                    if line.kind != DiffLineKind::Hunk {
                        let click = open_draft.clone();
                        half = half
                            .cursor_pointer()
                            .on_click(move |event, window, app| (click)(event, window, app));
                    }
                    half
                }
                None => half.bg(palette.surface_sidebar),
            },
            None => half.bg(palette.surface_sidebar),
        };
        container = container.child(half);
    }
    container.into_any_element()
}

/// 行级内联批注输入条（固定在补丁列表上方，避免破坏等高虚拟化）。
pub(crate) fn annotation_bar<V: PanelHost>(
    target: &AnnotationTarget,
    field: &Entity<TextField>,
    palette: &Palette,
    cx: &mut Context<V>,
) -> gpui::Stateful<Div> {
    let action = |label: &'static str,
                  id: &'static str,
                  command: RightPanelCommand,
                  emphasis: bool,
                  cx: &mut Context<V>| {
        let mut chip = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .flex_none()
            .px(px(spacing::SPACE_1_5_PX))
            .py(px(spacing::SPACE_HALF_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .text_size(px(typography::TEXT_MICRO_PX))
            .a11y_button(label)
            .tab_index(0)
            .cursor_pointer()
            .on_click(cmd(cx, command))
            .child(label);
        chip = if emphasis {
            chip.bg(palette.action_inverse)
                .text_color(palette.action_on_inverse)
        } else {
            chip.text_color(palette.text_tertiary)
        };
        chip
    };
    div()
        .id("diff-annotation-bar")
        .debug_selector(|| "diff-annotation-bar".into())
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_1_5_PX))
        .bg(palette.surface_card)
        .border_b_1()
        .border_color(palette.border_hairline)
        .a11y(gpui::Role::Group, copy::ann_row_aria(target.line))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child(copy::ann_attached(&target.path, target.line)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(div().flex_1().min_w_0().child(field.clone()))
                .child(action(
                    copy::ANN_CONFIRM,
                    "annotation-commit",
                    RightPanelCommand::CommitAnnotationDraft,
                    true,
                    cx,
                ))
                .child(action(
                    copy::ANN_CANCEL,
                    "annotation-cancel",
                    RightPanelCommand::CancelAnnotationDraft,
                    false,
                    cx,
                )),
        )
}

/// 检查点清单状态 / 对比概览的一行提示（不打断工具栏密度）。
pub(crate) fn checkpoint_status_line(state: &RightPanelState, palette: &Palette) -> Option<Div> {
    let diff = &state.diff;
    let (text, is_error) = match &diff.checkpoint_load {
        CheckpointListState::Idle => return None,
        CheckpointListState::Loading => (copy::CKPT_LOADING.to_owned(), false),
        CheckpointListState::Ready if diff.checkpoints.is_empty() => {
            (copy::CKPT_EMPTY.to_owned(), false)
        }
        CheckpointListState::Ready => {
            let compare = &diff.compare;
            if let Some(error) = &compare.error {
                (error.clone(), true)
            } else if compare.loading {
                (copy::CKPT_LOADING.to_owned(), false)
            } else if compare.has_summary() {
                let summary =
                    copy::ckpt_compare_summary(compare.files, compare.added, compare.deleted);
                let text = if compare.incomplete {
                    format!(
                        "{}（{}）",
                        copy::CKPT_COMPARE_TITLE,
                        copy::CKPT_COMPARE_INCOMPLETE
                    )
                } else {
                    format!("{} · {summary}", copy::CKPT_COMPARE_TITLE)
                };
                (text, false)
            } else {
                (copy::CKPT_COMPARE_IDLE.to_owned(), false)
            }
        }
        CheckpointListState::Failed { summary, .. }
        | CheckpointListState::Unavailable { summary, .. } => (summary.clone(), true),
    };
    Some(
        div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_HALF_PX))
            .bg(palette.surface_card)
            .border_b_1()
            .border_color(palette.border_hairline)
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(if is_error {
                palette.semantic_danger
            } else {
                palette.text_tertiary
            })
            .child(text),
    )
}

/// 窄面板回落单栏时的可见提示（`pages/01` §8.3 硬约束）。
pub(crate) fn split_narrow_hint(palette: &Palette) -> Div {
    div()
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_HALF_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_secondary)
        .child(copy::DIFF_SPLIT_NARROW)
}
