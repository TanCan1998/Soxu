//! 补丁区等高虚拟列表。每个可点侧使用解析所得的行坐标。

use gpui::{AnyElement, Context, Div, WeakEntity, div, prelude::*, px, uniform_list};

use super::annotations::{AnnotationKey, AnnotationTarget};
use super::model::{DiffBase, DiffViewMode};
use super::parse::{DiffLine, DiffSide, gutter_digits_for_lines};
use super::rows::{RowActions, SplitCell, patch_row, split_row};
use super::{SplitRow, split_rows};
use crate::right_panel::{PanelHost, RightPanelCommand, RightPanelState, ScrollSet, weak_cmd};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{spacing, typography};

struct PatchAnnotations {
    path: Option<String>,
    base: DiffBase,
    active: Option<AnnotationTarget>,
    attached: Vec<AnnotationKey>,
}

impl PatchAnnotations {
    fn actions<V: PanelHost>(
        &self,
        index: usize,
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
                line_index: index,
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

pub(super) fn patch_list<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    panel_width: f32,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let diff = &state.diff;
    let split = (diff.effective_mode(panel_width) == DiffViewMode::Split)
        .then(|| split_rows(&diff.parsed.lines));
    let lines = diff.parsed.lines.clone();
    let gutter_digits = gutter_digits_for_lines(&lines);
    let count = split.as_ref().map_or(lines.len(), Vec::len);
    let annotations = PatchAnnotations {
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
    };
    let palette = *palette;
    let weak = cx.weak_entity();
    let fonts = soxu_ui::theme::typography::current(cx);
    let list = uniform_list(
        "diff-patch-list",
        count,
        move |range, _, cx| -> Vec<AnyElement> {
            let cell = |index: Option<usize>, side| {
                let index = index?;
                let line = lines.get(index)?;
                let actions = annotations.actions(index, line, Some(side), &weak);
                Some(SplitCell { line, actions })
            };
            range
                .filter_map(
                    |index| match split.as_ref().and_then(|rows| rows.get(index)) {
                        Some(SplitRow::Span(line)) => lines.get(*line).map(|line| {
                            patch_row(
                                index,
                                line,
                                &palette,
                                RowActions::default(),
                                true,
                                gutter_digits,
                                cx,
                            )
                        }),
                        Some(SplitRow::Pair { left, right }) => Some(split_row(
                            index,
                            [cell(*left, DiffSide::Old), cell(*right, DiffSide::New)],
                            &palette,
                            gutter_digits,
                            cx,
                        )),
                        None => lines.get(index).map(|line| {
                            let actions = annotations.actions(index, line, None, &weak);
                            patch_row(index, line, &palette, actions, false, gutter_digits, cx)
                        }),
                    },
                )
                .collect()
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
                .child(scrolls.diff_patch.overlay_element()),
        )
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
