//! 补丁区等高虚拟列表：可视窗口增量渲染、共享底部横向滚动条、折叠块与行级右键菜单。

use std::rc::Rc;

use gpui::{AnyElement, Context, Div, ScrollEvent, WeakEntity, div, prelude::*, px, uniform_list};

use super::annotations::{AnnotationKey, AnnotationTarget};
use super::horizontal::SharedHScroll;
use super::menu::{RowMenuHandler, diff_context_menu, open_diff_menu_at};
use super::model::{DiffBase, DiffState, DiffViewMode};
use super::parse::{DiffLine, DiffSide, gutter_width_px};
use super::patch_cache::PatchRow;
use super::rows::{RowActions, RowContext, RowInput, SplitCell, patch_row, split_row};
use super::split::SplitRow;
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

fn code_viewport_width(panel_width: f32, gutter_width: f32, split: bool) -> f32 {
    if split {
        (panel_width / 2.0 - gutter_width - spacing::SPACE_3_PX).max(0.0)
    } else {
        (panel_width - gutter_width - spacing::SPACE_3_PX).max(0.0)
    }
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

fn patch_scroll_handler<V: PanelHost>(
    scroll: SharedHScroll,
    weak: WeakEntity<V>,
) -> impl Fn(&ScrollEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    move |event, window, cx| {
        let delta = event.delta.pixel_delta(window.line_height());
        let dx = delta.x.as_f32();
        let dy = delta.y.as_f32();
        let step = if dx.abs() > f32::EPSILON && dx.abs() >= dy.abs() {
            dx
        } else if event.modifiers.shift && dy.abs() > f32::EPSILON {
            -dy
        } else {
            0.0
        };
        if step == 0.0 || !scroll.scroll_by(step) {
            return;
        }
        cx.stop_propagation();
        let _ = weak.update(cx, |_, cx| cx.notify());
    }
}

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
    let fonts = soxu_ui::theme::typography::current(cx);
    let frame = diff.layout.frame(
        &lines,
        split,
        &diff.folded_hunks,
        fonts.code_size_px,
        fonts.tab_width(),
    );
    let gutter_digits = frame.gutter_digits;
    let gutter_width = if fonts.show_line_numbers {
        gutter_width_px(gutter_digits, fonts.code_size_px, if split { 1 } else { 2 })
    } else {
        0.0
    };
    let viewport_width = code_viewport_width(panel_width, gutter_width, split);
    diff.h_scroll
        .set_metrics(viewport_width, frame.content_width - viewport_width);
    let offset_px = diff.h_scroll.offset_px();
    let path = diff.selected_path().map(str::to_owned);
    let _ = diff.menu.ensure_entities(cx);
    diff.menu.reset_if_stale(cx);
    let weak = cx.weak_entity();
    let handler = row_menu_handler(diff, &weak);
    let annotations = build_patch_annotations(diff);
    let palette = *palette;
    let menu = diff_context_menu(&diff.menu, &diff.folded_hunks, &weak, cx);
    let hunk_ranges = frame.hunk_ranges;
    let visible_rows = frame.visible_rows;
    let count = visible_rows.len();
    let weak_rows = weak.clone();
    let list = uniform_list(
        "diff-patch-list",
        count,
        move |range, window, cx| -> Vec<AnyElement> {
            let context = RowContext {
                palette: &palette,
                gutter_digits,
                offset_px,
                path: path.as_deref(),
                hunk_ranges: &hunk_ranges,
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
        .on_scroll(patch_scroll_handler(diff.h_scroll.clone(), weak.clone()))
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
