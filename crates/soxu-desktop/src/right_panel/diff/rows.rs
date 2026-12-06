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
use crate::right_panel::diff::annotations::{AnnotationKey, AnnotationTarget};
use crate::right_panel::diff::model::CheckpointListState;
use crate::right_panel::diff::parse::{
    DiffLine, DiffLineKind, DiffSide, format_gutter, gutter_side_width_px,
};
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

/// 行号槽、增删标记和代码文本。
fn line_cell(line_index: usize, line: &DiffLine, side: Option<DiffSide>, palette: &Palette) -> Div {
    let (_, role, gutter_color) = row_style(line, palette);
    let numbers = match side {
        None => vec![line.old_gutter(), line.new_gutter()],
        Some(side) => vec![format_gutter(line.line_on(side))],
    };
    div()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_none()
                .w(px(gutter_side_width_px() * numbers.len() as f32))
                .justify_end()
                .gap(px(spacing::SPACE_1_PX))
                .px(px(spacing::SPACE_1_PX))
                .border_r_1()
                .border_color(palette.border_hairline)
                .text_size(px(typography::TEXT_CODE_PX))
                .text_color(gutter_color)
                .children(numbers),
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

fn annotation_badge(key: AnnotationKey, palette: &Palette, click: RowClick) -> impl IntoElement {
    let name = match key.side {
        DiffSide::Old => "old",
        DiffSide::New => "new",
    };
    let selector = SharedString::from(format!("annotation-badge:{name}:{}", key.line));
    div()
        .id(selector.clone())
        .debug_selector(move || selector.to_string())
        .flex_none()
        .flex()
        .items_center()
        .px(px(spacing::SPACE_1_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(palette.surface_raised)
        .a11y_button(copy::ann_remove(&key.anchor()))
        .tab_index(0)
        .cursor_pointer()
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            click(event, window, cx);
        })
        .child(Icon::render(
            Icon::MessageSquare,
            ANNOTATION_ICON_PX,
            palette.text_secondary,
        ))
}

#[derive(Default)]
pub(crate) struct RowActions {
    pub open: Option<RowClick>,
    pub removals: Vec<(AnnotationKey, RowClick)>,
    pub targeted: bool,
}

impl RowActions {
    fn render(
        self,
        row: gpui::Stateful<Div>,
        line: &DiffLine,
        palette: &Palette,
    ) -> gpui::Stateful<Div> {
        let (row_bg, _, _) = row_style(line, palette);
        let row = row.bg(if self.targeted {
            palette.interaction_selected
        } else {
            row_bg
        });
        row.when_some(self.open, |row, click| {
            row.cursor_pointer().on_click(on_row_click(&click))
        })
        .children(
            self.removals
                .into_iter()
                .map(|(key, click)| annotation_badge(key, palette, click)),
        )
    }
}

/// 单栏行或跨双栏的区段头。
pub(crate) fn patch_row(
    row_index: usize,
    line: &DiffLine,
    palette: &Palette,
    actions: RowActions,
    split_header: bool,
) -> AnyElement {
    let id = if split_header {
        "diff-split-row"
    } else {
        "diff-row"
    };
    let row = div()
        .id((id, row_index))
        .debug_selector(move || format!("{id}:{row_index}"))
        .flex()
        .items_center()
        .w_full()
        .h(px(DIFF_ROW_HEIGHT_PX))
        .min_w_0()
        .child(line_cell(row_index, line, None, palette));
    actions.render(row, line, palette).into_any_element()
}

/// 双栏中的一格及其独立行级动作。
pub(crate) struct SplitCell<'a> {
    pub index: usize,
    pub line: &'a DiffLine,
    pub actions: RowActions,
}

/// 双栏（Split）一行：左旧右新，空位保留占位底纹。
pub(crate) fn split_row(
    row_index: usize,
    cells: [Option<SplitCell<'_>>; 2],
    palette: &Palette,
) -> AnyElement {
    div()
        .id(("diff-split-row", row_index))
        .debug_selector(move || format!("diff-split-row:{row_index}"))
        .flex()
        .w_full()
        .h(px(DIFF_ROW_HEIGHT_PX))
        .min_w_0()
        .children(cells.into_iter().enumerate().map(|(column, cell)| {
            let side = if column == 0 {
                DiffSide::Old
            } else {
                DiffSide::New
            };
            let half = div()
                .id(("diff-split-half", row_index * 2 + column))
                .debug_selector(move || format!("diff-split-half:{row_index}:{column}"))
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .when(side == DiffSide::Old, |half| {
                    half.border_r_1().border_color(palette.border_hairline)
                });
            match cell {
                Some(cell) => {
                    let half = half.child(line_cell(cell.index, cell.line, Some(side), palette));
                    cell.actions.render(half, cell.line, palette)
                }
                None => half.bg(palette.surface_sidebar),
            }
        }))
        .into_any_element()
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
        .a11y(gpui::Role::Group, copy::ann_row_aria(target.key.line))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child(target.key.anchor()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .id("annotation-input")
                        .debug_selector(|| "annotation-input".into())
                        .flex_1()
                        .min_w_0()
                        .child(field.clone()),
                )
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
///
/// 失败不提供无路可走的死胡同：右端始终有重试入口（清单刷新 / 重发当前对比）。
pub(crate) fn checkpoint_status_line<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Option<gpui::AnyElement> {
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
    let endpoints = diff
        .compare_request
        .as_ref()
        .map(|(from, to)| copy::ckpt_endpoints(from, to));
    let retry = if matches!(
        diff.checkpoint_load,
        CheckpointListState::Failed { .. } | CheckpointListState::Unavailable { .. }
    ) {
        Some(RightPanelCommand::RetryCheckpoints)
    } else if diff.compare.error.is_some() && diff.compare_request.is_some() {
        Some(RightPanelCommand::RetryCheckpointCompare)
    } else {
        None
    };
    let line = div()
        .id("checkpoint-status")
        .debug_selector(|| "checkpoint-status".into())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_HALF_PX))
        .bg(palette.surface_card)
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(if is_error {
                    palette.semantic_danger
                } else {
                    palette.text_tertiary
                })
                .child(text),
        )
        .when_some(endpoints, |line, endpoints| {
            line.child(
                div()
                    .id("checkpoint-endpoints")
                    .debug_selector(|| "checkpoint-endpoints".into())
                    .flex_none()
                    .text_color(palette.text_secondary)
                    .child(endpoints),
            )
        })
        .when_some(retry, |line, command| {
            line.child(
                widgets::toolbar_chip_state(
                    "checkpoint-retry",
                    copy::CKPT_RETRY,
                    false,
                    true,
                    palette,
                    None,
                    cx,
                )
                .debug_selector(|| "checkpoint-retry".into())
                .on_click(cmd(cx, command)),
            )
        });
    Some(line.into_any_element())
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
