//! `Diff` 页签渲染：工具栏（基准下拉 / 单双栏 / `/` 过滤）、文件清单与补丁区。
//!
//! 文件清单与补丁行都跑在 `uniform_list` 上（等高行 + 叠加滚动条），
//! 因此 400 行补丁与上千条文件清单都只渲染可视范围内的行。

use std::rc::Rc;

use gpui::{
    AnyElement, Context, Div, Entity, IntoElement, SharedString, div, prelude::*, px, uniform_list,
};
use soxu_ui::{a11y::A11yExt, components::Dropdown, text_input::TextField};

use crate::i18n::right_panel_text as copy;
use crate::modals::ModalKind;
use crate::right_panel::diff::model::{DiffFile, DiffState};
use crate::right_panel::diff::rows::{
    annotation_bar, checkpoint_status_line, split_narrow_hint, split_row, unified_row,
};
use crate::right_panel::diff::{DIFF_LIST_MAX_HEIGHT_PX, PatchState, SplitRow, split_rows};
use crate::right_panel::{
    PanelHost, RightPanelCommand, RightPanelEmpty, RightPanelState, RowClick, ScrollSet, act,
    weak_act, weak_cmd, widgets,
};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// Diff 工具栏：基准下拉、单双栏切换、`/` 过滤、刷新与提交入口（只开模态）。
pub(crate) fn diff_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    panel_width: f32,
    field: &Entity<TextField>,
    cx: &mut Context<V>,
) -> Div {
    // 视图形态显示按宽度**收敛后**的实际形态：窄屏强制单栏，
    // 但点击切的是用户原始选择，所以拉宽窗口后能恢复双栏。
    let effective = state.diff.effective_mode(panel_width).label();
    let base_index = state
        .diff
        .base_candidates()
        .iter()
        .position(|candidate| *candidate == state.diff.base)
        .unwrap_or(0);
    let labels = state.diff.base_candidate_labels();
    let candidates = state.diff.base_candidates();
    let weak = cx.weak_entity();
    let toggle = {
        let weak = weak.clone();
        move |open: bool, window: &mut gpui::Window, cx: &mut gpui::App| {
            let _ = weak.update(cx, |this, cx| {
                this.send_panel_command(RightPanelCommand::SetDiffBaseMenu(open), window, cx);
            });
        }
    };
    let select = move |index: usize, window: &mut gpui::Window, cx: &mut gpui::App| {
        let Some(base) = candidates.get(index).cloned() else {
            return;
        };
        let _ = weak.update(cx, |this, cx| {
            this.send_panel_command(RightPanelCommand::SelectDiffBase(base), window, cx);
        });
    };
    let dropdown = Dropdown::new("diff-base", state.diff.base.label(), labels)
        .open(state.diff.base_menu_open)
        .selected(base_index)
        .on_toggle(toggle)
        .on_select(select);

    div()
        .flex()
        .flex_col()
        .w_full()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .h(px(sizing::TABBAR_HEIGHT_PX))
                .px(px(spacing::SPACE_3_PX))
                .bg(palette.surface_sidebar)
                .border_b_1()
                .border_color(palette.border_hairline)
                .text_size(px(typography::TEXT_MICRO_PX))
                .child(
                    div()
                        .id("diff-base-group")
                        .flex_none()
                        .a11y(gpui::Role::Group, copy::DIFF_BASE_ARIA)
                        .child(dropdown),
                )
                .child(widgets::toolbar_chip(
                    "diff-mode",
                    effective,
                    false,
                    palette,
                    WorkbenchAction::ToggleDiffViewMode,
                    cx,
                ))
                .child(widgets::filter_slot("diff-filter", field))
                .child(widgets::toolbar_chip(
                    "diff-refresh",
                    copy::COMMON_REFRESH,
                    false,
                    palette,
                    WorkbenchAction::RetryDiff,
                    cx,
                ))
                // 提交入口：只打开模态，绝不在此发起写入。
                .child(
                    div()
                        .id("diff-commit")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(spacing::SPACE_5_PX))
                        .px(px(spacing::SPACE_2_PX))
                        .rounded(px(radius::RADIUS_XS_PX))
                        .bg(palette.action_inverse)
                        .text_color(palette.action_on_inverse)
                        .hover(move |style| style.opacity(0.9))
                        .on_click(act(cx, WorkbenchAction::OpenModal(ModalKind::Commit)))
                        .child(copy::COMMIT_ACTION),
                ),
        )
        .children(checkpoint_status_line(state, palette))
}

/// 文件清单行：路径 + 行统计（点击选中该文件）。
fn diff_file_row(
    index: usize,
    file: &DiffFile,
    selected: bool,
    palette: &Palette,
    click: &RowClick,
) -> impl IntoElement {
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let mut row = div()
        .id(SharedString::from(format!("diff-file:{index}")))
        .a11y(gpui::Role::ListBoxOption, file.path().to_owned())
        .aria_selected(selected)
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::SIDEBAR_ROW_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .text_size(px(typography::TEXT_CAPTION_PX))
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .on_click({
            let click = click.clone();
            move |event, window, app| (click)(event, window, app)
        });
    row = if selected {
        row.bg(palette.interaction_selected)
            .text_color(palette.text_primary)
    } else {
        row.text_color(palette.text_secondary)
    };
    row.child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(file.path().to_string()),
    )
    .child(
        div()
            .flex_none()
            .text_color(palette.text_tertiary)
            .child(file.stat_label()),
    )
}

/// 补丁区的空/错状态。
fn patch_card<V: PanelHost>(patch: &PatchState, palette: &Palette, cx: &mut Context<V>) -> Div {
    let (empty, retry) = match patch {
        PatchState::Idle => (
            RightPanelEmpty {
                title: copy::PATCH_IDLE_TITLE.to_owned(),
                description: copy::PATCH_IDLE_DESC.to_owned(),
                is_error: false,
                remediation: None,
            },
            None,
        ),
        PatchState::Loading => (
            RightPanelEmpty {
                title: copy::PATCH_LOADING_TITLE.to_owned(),
                description: copy::PATCH_LOADING_DESC.to_owned(),
                is_error: false,
                remediation: None,
            },
            None,
        ),
        PatchState::Skipped(reason) => {
            let (title, description) = crate::right_panel::diff::skip_reason_copy(*reason);
            (
                RightPanelEmpty {
                    title: title.to_string(),
                    description: description.to_string(),
                    is_error: false,
                    remediation: None,
                },
                None,
            )
        }
        PatchState::Failed {
            summary,
            remediation,
        } => (
            RightPanelEmpty {
                title: copy::PATCH_FAILED_TITLE.to_owned(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            },
            Some(WorkbenchAction::RetryDiffReview),
        ),
        PatchState::Unavailable {
            summary,
            remediation,
        } => (
            RightPanelEmpty {
                title: copy::PATCH_UNAVAILABLE_TITLE.to_owned(),
                description: summary.clone(),
                is_error: false,
                remediation: Some(remediation.clone()),
            },
            Some(WorkbenchAction::RetryDiffReview),
        ),
        PatchState::Ready => {
            debug_assert!(false, "{}", copy::PATCH_READY_DEBUG);
            (
                RightPanelEmpty {
                    title: copy::PATCH_READY_TITLE.to_owned(),
                    description: String::new(),
                    is_error: false,
                    remediation: None,
                },
                None,
            )
        }
    };
    div()
        .p(px(spacing::SPACE_3_PX))
        .child(widgets::empty_card(&empty, palette, retry, cx))
}

/// 变更文件清单（`uniform_list` 虚拟化 + 叠加滚动条）。
fn diff_file_list<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let visible: Vec<(usize, DiffFile)> = state
        .diff
        .files
        .iter()
        .enumerate()
        .filter(|(_, file)| state.diff.matches_filter(file))
        .map(|(index, file)| (index, file.clone()))
        .collect();
    let selected = state.diff.selected;
    let palette = *palette;
    let rows = Rc::new(visible);
    let count = rows.len();
    let weak = cx.weak_entity();
    let list = uniform_list(
        "diff-file-list",
        count,
        move |range, _window, _cx| -> Vec<AnyElement> {
            rows.get(range)
                .into_iter()
                .flatten()
                .map(|(index, file)| {
                    let click = weak_act(&weak, WorkbenchAction::SelectDiffFile(*index));
                    diff_file_row(*index, file, selected == Some(*index), &palette, &click)
                        .into_any_element()
                })
                .collect()
        },
    )
    .h(px(DIFF_LIST_MAX_HEIGHT_PX))
    .w_full()
    .track_scroll(&scrolls.diff_list.handle);
    div()
        .relative()
        .w_full()
        .flex_none()
        .child(list)
        .child(scrolls.diff_list.overlay_element())
}

/// Diff 页签内容区：空态 / 错误态 / 文件清单 + 行列表 + 截断提示。
pub(crate) fn diff_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    panel_width: f32,
    annotation_field: &Entity<TextField>,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let mut body = div().flex().flex_col().flex_1().min_h_0().w_full();

    if let Some(empty) = state.diff.empty_state() {
        let retry = match &state.diff.load {
            crate::right_panel::DiffLoadState::Failed { .. }
            | crate::right_panel::DiffLoadState::Unavailable { .. } => {
                Some(WorkbenchAction::RetryDiff)
            }
            crate::right_panel::DiffLoadState::Loading
            | crate::right_panel::DiffLoadState::Ready => None,
            crate::right_panel::DiffLoadState::Idle => Some(WorkbenchAction::RetryDiff),
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(widgets::empty_card(&empty, palette, retry, cx));
    }

    if let Some(notice) = &state.diff.notice {
        body = body.child(widgets::notice_banner(notice, palette));
    }
    // 拉宽/收窄窗口导致双栏被强制回落时给出可见原因，而不是默默变单栏。
    if state.diff.mode == crate::right_panel::DiffViewMode::Split
        && state.diff.effective_mode(panel_width) == crate::right_panel::DiffViewMode::Unified
    {
        body = body.child(split_narrow_hint(palette));
    }

    // 过滤后无命中：过滤无结果态（与「暂无变更」文案区分）。
    if state.diff.filtered_files().is_empty() {
        let empty = RightPanelEmpty {
            title: copy::DIFF_FILTERED_TITLE.to_owned(),
            description: copy::DIFF_FILTERED_DESC.to_owned(),
            is_error: false,
            remediation: None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(widgets::empty_card(&empty, palette, None, cx));
    }

    body = body.child(diff_file_list(state, palette, scrolls, cx));

    // 选中文件的补丁区。
    if state.diff.patch != PatchState::Ready {
        return body.child(patch_card(&state.diff.patch, palette, cx));
    }
    if let Some(target) = &state.diff.annotation_target {
        body = body.child(annotation_bar(target, annotation_field, palette, cx));
    }
    body.child(patch_list(state, palette, panel_width, scrolls, cx))
}

/// 补丁行列表（`uniform_list`；单栏与双栏共用等高虚拟化）。
fn patch_list<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    panel_width: f32,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let diff: &DiffState = &state.diff;
    let mode = diff.effective_mode(panel_width);
    let lines = Rc::new(diff.parsed.lines.clone());
    let targeted = diff
        .annotation_target
        .as_ref()
        .map(|target| target.line_index);
    let annotations = Rc::new(
        diff.annotations
            .iter()
            .map(|annotation| (annotation.line, annotation.clone()))
            .collect::<Vec<_>>(),
    );
    let split = Rc::new(split_rows(&diff.parsed.lines));
    let truncated = diff.parsed.truncation_notice();
    let count = if mode == crate::right_panel::DiffViewMode::Split {
        split.len()
    } else {
        lines.len()
    };
    let split_mode = mode == crate::right_panel::DiffViewMode::Split;
    let palette = *palette;
    let weak = cx.weak_entity();
    let list = uniform_list(
        "diff-patch-list",
        count,
        move |range, _window, _cx| -> Vec<AnyElement> {
            let mut rows = Vec::new();
            for index in range {
                let open = weak_cmd(&weak, RightPanelCommand::ToggleAnnotationDraft(index));
                if split_mode {
                    let row: SplitRow = split[index];
                    let (left, right) = row.indices();
                    rows.push(split_row(
                        index, left, right, &lines, &palette, targeted, &open,
                    ));
                } else if let Some(line) = lines.get(index) {
                    let annotation = annotations
                        .iter()
                        .find(|(number, _)| *number == line.line_number())
                        .map(|(_, annotation)| annotation);
                    let remove = weak_cmd(
                        &weak,
                        RightPanelCommand::RemoveAnnotation(line.line_number()),
                    );
                    rows.push(unified_row(
                        index,
                        line,
                        &palette,
                        annotation,
                        targeted == Some(index),
                        &open,
                        &remove,
                    ));
                }
            }
            rows
        },
    )
    .flex_1()
    .min_h_0()
    .min_w_0()
    .w_full()
    .track_scroll(&scrolls.diff_patch.handle);

    let mut container = div()
        .relative()
        .flex()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(palette.surface_canvas)
        .font_family(crate::font::FontConfig::default().effective_code_family())
        .child(list)
        .child(scrolls.diff_patch.overlay_element());
    if let Some(notice) = truncated {
        container = container.child(
            div()
                .px(px(spacing::SPACE_3_PX))
                .py(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(notice),
        );
    }
    if mode == crate::right_panel::DiffViewMode::Split {
        return container;
    }
    container
}
