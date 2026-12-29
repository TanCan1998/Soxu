//! 补丁区等高虚拟列表：可视窗口增量渲染、共享底部横向滚动条、折叠块与行级右键菜单。

use std::rc::Rc;

use gpui::{AnyElement, Context, Div, WeakEntity, div, prelude::*, px, uniform_list};

use super::annotations::{AnnotationKey, AnnotationTarget};
use super::horizontal::max_line_width_px;
use super::menu::{RowMenuHandler, diff_context_menu, open_diff_menu_at};
use super::model::{DiffBase, DiffState, DiffViewMode};
use super::parse::{DiffLine, DiffSide, gutter_digits_for_lines, gutter_width_px};
use super::rows::{RowActions, RowContext, RowInput, SplitCell, patch_row, split_row};
use super::split::{SplitRow, split_rows};
use super::virtualize::{hidden_line_flags, hunk_ranges};
use crate::right_panel::{PanelHost, RightPanelCommand, RightPanelState, ScrollSet, weak_cmd};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{spacing, typography};

#[derive(Clone)]
struct PatchAnnotations {
    path: Option<String>,
    base: DiffBase,
    active: Option<AnnotationTarget>,
    attached: Vec<AnnotationKey>,
}

impl PatchAnnotations {
    fn actions<V: PanelHost>(
        &self,
        line_index: usize,
        line: &DiffLine,
        side: Option<DiffSide>,
        weak: &WeakEntity<V>,
    ) -> RowActions {
        let Some(path) = &self.path else {
            return RowActions::default();
        };
        let mut actions = RowActions::default();
        for candidate in [DiffSide::New, DiffSide::Old] {
            if side.is_some_and(|side| side != candidate) {
                continue;
            }
            let Some(key) = AnnotationKey::for_line(path, &self.base, line, candidate) else {
                continue;
            };
            let target = AnnotationTarget {
                line_index,
                key: key.clone(),
            };
            actions.targeted |= self.active.as_ref() == Some(&target);
            if actions.open.is_none() {
                actions.open = Some(weak_cmd(
                    weak,
                    RightPanelCommand::ToggleAnnotationDraft(target),
                ));
            }
            if self.attached.contains(&key) {
                let remove = weak_cmd(weak, RightPanelCommand::RemoveAnnotation(key.clone()));
                actions.removals.push((key, remove));
            }
        }
        actions
    }
}

/// 可见补丁行：统一行下标，或 Split 配对后的整行/双栏行。
enum PatchRow {
    Unified(usize),
    Split(SplitRow),
}

fn build_visible_rows(lines: &[DiffLine], hidden: &[bool], split: bool) -> Vec<PatchRow> {
    if split {
        return split_rows(lines)
            .into_iter()
            .filter_map(|row| match row {
                SplitRow::Span(index) => Some(PatchRow::Split(SplitRow::Span(index))),
                SplitRow::Pair { left, right } => {
                    let visible = left.is_some_and(|index| !hidden[index])
                        || right.is_some_and(|index| !hidden[index]);
                    visible.then_some(PatchRow::Split(SplitRow::Pair { left, right }))
                }
            })
            .collect();
    }
    (0..lines.len())
        .filter(|index| !hidden[*index])
        .map(PatchRow::Unified)
        .collect()
}

fn code_viewport_width(panel_width: f32, gutter_width: f32, split: bool) -> f32 {
    if split {
        (panel_width / 2.0 - gutter_width - spacing::SPACE_3_PX).max(0.0)
    } else {
        (panel_width - gutter_width - spacing::SPACE_3_PX).max(0.0)
    }
}

fn visible_patch_rows(
    diff: &DiffState,
    lines: &[DiffLine],
    split: bool,
) -> (Rc<Vec<PatchRow>>, Vec<bool>) {
    let ranges = hunk_ranges(lines);
    let folded = diff.folded_hunks.snapshot();
    let hidden = hidden_line_flags(lines, &ranges, &folded);
    let visible_flags: Vec<bool> = hidden.iter().map(|flag| !flag).collect();
    (
        Rc::new(build_visible_rows(lines, &hidden, split)),
        visible_flags,
    )
}

fn build_patch_annotations(diff: &DiffState) -> PatchAnnotations {
    PatchAnnotations {
        path: diff.selected_path().map(str::to_owned),
        base: diff.base.clone(),
        active: diff.annotation_target.clone(),
        attached: diff
            .annotations
            .iter()
            .filter(|annotation| {
                Some(annotation.key.path.as_str()) == diff.selected_path()
                    && annotation.key.base == diff.base
            })
            .map(|annotation| annotation.key.clone())
            .collect(),
    }
}

fn row_menu_handler<V: PanelHost>(diff: &DiffState, weak: &WeakEntity<V>) -> RowMenuHandler {
    let host = diff.menu.clone();
    let folded_action = diff.folded_hunks.clone();
    let weak = weak.clone();
    Rc::new(move |payload, position, window, app| {
        open_diff_menu_at(&host, &folded_action, &weak, payload, position, window, app);
    })
}

struct PatchBatch<'a, V: PanelHost> {
    rows: &'a [PatchRow],
    lines: &'a [DiffLine],
    context: &'a RowContext<'a>,
    annotations: &'a PatchAnnotations,
    weak: &'a WeakEntity<V>,
}

fn build_row_elements<V: PanelHost>(
    batch: PatchBatch<'_, V>,
    range: std::ops::Range<usize>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> Vec<AnyElement> {
    let patch_cell = |index: Option<usize>, side| {
        let index = index?;
        let line = batch.lines.get(index)?;
        let actions = batch
            .annotations
            .actions(index, line, Some(side), batch.weak);
        Some(SplitCell {
            line,
            actions,
            line_index: index,
        })
    };
    range
        .filter_map(|row_index| match batch.rows.get(row_index)? {
            PatchRow::Unified(line_index) => {
                let line = batch.lines.get(*line_index)?;
                let actions = batch
                    .annotations
                    .actions(*line_index, line, None, batch.weak);
                Some(patch_row(
                    RowInput {
                        row_index,
                        line_index: *line_index,
                        line,
                        split_header: false,
                        actions,
                    },
                    batch.context,
                    window,
                    cx,
                ))
            }
            PatchRow::Split(SplitRow::Span(line_index)) => {
                let line = batch.lines.get(*line_index)?;
                Some(patch_row(
                    RowInput {
                        row_index,
                        line_index: *line_index,
                        line,
                        split_header: true,
                        actions: RowActions::default(),
                    },
                    batch.context,
                    window,
                    cx,
                ))
            }
            PatchRow::Split(SplitRow::Pair { left, right }) => Some(split_row(
                row_index,
                [
                    patch_cell(*left, DiffSide::Old),
                    patch_cell(*right, DiffSide::New),
                ],
                batch.context,
                window,
                cx,
            )),
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn patch_list<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    panel_width: f32,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let diff = &state.diff;
    let split = diff.effective_mode(panel_width) == DiffViewMode::Split;
    let lines = diff.parsed.lines.clone();
    let ranges = Rc::new(hunk_ranges(&lines));
    let (visible_rows, visible_flags) = visible_patch_rows(diff, &lines, split);
    let gutter_digits = gutter_digits_for_lines(&lines);
    let fonts = soxu_ui::theme::typography::current(cx);
    let gutter_width = if fonts.show_line_numbers {
        gutter_width_px(gutter_digits, fonts.code_size_px, if split { 1 } else { 2 })
    } else {
        0.0
    };
    let viewport_width = code_viewport_width(panel_width, gutter_width, split);
    let content_width = max_line_width_px(
        &lines,
        &visible_flags,
        fonts.code_size_px,
        fonts.tab_width(),
    );
    diff.h_scroll
        .set_metrics(viewport_width, content_width - viewport_width);
    let offset_px = diff.h_scroll.offset_px();
    let path = diff.selected_path().map(str::to_owned);
    let _ = diff.menu.ensure_entities(cx);
    let weak = cx.weak_entity();
    let handler = row_menu_handler(diff, &weak);
    let annotations = build_patch_annotations(diff);
    let palette = *palette;
    let menu = diff_context_menu(&diff.menu, &diff.folded_hunks, &weak);
    let count = visible_rows.len();
    let weak_rows = weak;
    let list = uniform_list(
        "diff-patch-list",
        count,
        move |range, window, cx| -> Vec<AnyElement> {
            let context = RowContext {
                palette: &palette,
                gutter_digits,
                offset_px,
                path: path.as_deref(),
                hunk_ranges: &ranges,
                menu: &handler,
            };
            build_row_elements(
                PatchBatch {
                    rows: &visible_rows,
                    lines: &lines,
                    context: &context,
                    annotations: &annotations,
                    weak: &weak_rows,
                },
                range,
                window,
                cx,
            )
        },
    )
    .flex_1()
    .min_h_0()
    .min_w_0()
    .w_full()
    .track_scroll(&scrolls.diff_patch.handle);

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(palette.surface_canvas)
        .font_family(fonts.effective_code_family())
        .font_features(fonts.code_font_features())
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(list)
                .child(scrolls.diff_patch.overlay_element())
                .child(
                    div()
                        .id("diff-horizontal-bar-slot")
                        .debug_selector(|| "diff-horizontal-bar".into())
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .w_full()
                        .h(px(spacing::SPACE_3_PX))
                        .child(diff.h_scroll.horizontal_bar()),
                ),
        )
        .when_some(menu, |container, menu| container.child(menu))
        .when_some(diff.parsed.truncation_notice(), |container, notice| {
            container.child(
                div()
                    .id("diff-patch-truncated")
                    .debug_selector(|| "diff-patch-truncated".into())
                    .flex_none()
                    .px(px(spacing::SPACE_3_PX))
                    .py(px(spacing::SPACE_2_PX))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(notice),
            )
        })
}
