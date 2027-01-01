//! `Diff` 页签渲染：工具栏（基准下拉 / 单双栏 / `/` 过滤）、文件清单与补丁区。
//!
//! 文件清单与补丁行都跑在 `uniform_list` 上（等高行 + 叠加滚动条），
//! 因此万行级补丁与上千条文件清单都只渲染可视范围内的行。

use std::rc::Rc;

use gpui::{
    AnyElement, Context, Div, Entity, IntoElement, SharedString, Stateful, div, prelude::*, px,
    uniform_list,
};
use soxu_ui::{
    Icon, TypographyExt,
    a11y::A11yExt,
    components::{Dropdown, IconButton},
    rhythm,
    text_input::TextField,
};

use crate::i18n::right_panel_text as copy;
use crate::modals::ModalKind;
use crate::right_panel::diff::model::DiffFile;
use crate::right_panel::diff::patch_view::patch_list;
use crate::right_panel::diff::rows::{annotation_bar, split_narrow_hint};
use crate::right_panel::diff::status_line::checkpoint_status_line;
use crate::right_panel::diff::{DIFF_LIST_MAX_HEIGHT_PX, PatchState};
use crate::right_panel::{
    PanelHost, RightPanelCommand, RightPanelEmpty, RightPanelState, RowClick, ScrollSet, act, cmd,
    weak_act, widgets,
};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 窄面板只收拢次级操作的文字，始终保留单行操作区。
const DIFF_TOOLBAR_COMPACT_WIDTH_PX: f32 = 420.0;

/// 窄栏基准下拉宽度：容纳紧凑触发器内完整的「未提交改动」（5 个 14px 汉字）
/// + 左右 8px 内边距 + 6px 图文间距 + 14px 箭头 + 2px 边框（共 108px，留 2px 余量）。
const DIFF_BASE_WIDTH_COMPACT_PX: f32 = 110.0;

/// 宽栏基准下拉宽度：在紧凑基础上为「对比检查点 #04」等候选留出更多空间。
const DIFF_BASE_WIDTH_PX: f32 = 148.0;

/// 紧凑图标热区边长（与窄栏 `IconButton::compact` 一致）。
const DIFF_COMPACT_ICON_PX: f32 = 28.0;

/// 窄栏提交键水平内边距（保留「提交」二字完整单行）。
const DIFF_COMPACT_COMMIT_PAD_PX: f32 = 8.0;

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
    // 清单不可用/失败时，基准下拉旁直接给重试，不让用户重新去开页签。
    let base_retry = matches!(
        state.diff.checkpoint_load,
        crate::right_panel::CheckpointListState::Failed { .. }
            | crate::right_panel::CheckpointListState::Unavailable { .. }
            | crate::right_panel::CheckpointListState::Localized(_)
    );
    let compact = panel_width < DIFF_TOOLBAR_COMPACT_WIDTH_PX;
    let base_width = if compact {
        DIFF_BASE_WIDTH_COMPACT_PX
    } else {
        DIFF_BASE_WIDTH_PX
    };
    let base = div()
        .id("diff-base-group")
        .debug_selector(|| "diff-base-group".into())
        .flex_shrink_0()
        .w(px(base_width))
        .a11y(gpui::Role::Group, copy::DIFF_BASE_ARIA)
        .child(diff_base_dropdown(state, compact, cx));
    let retry = base_retry.then(|| diff_retry_chip(compact, palette, cx));
    let filter = diff_filter_slot(field, palette);
    let gap = if compact {
        spacing::SPACE_1_5_PX
    } else {
        rhythm::GAP_INNER_PX
    };
    let compact_retry = if compact { DIFF_COMPACT_ICON_PX } else { 32.0 };
    // 极窄栏允许左侧范围/过滤单行横滚，右侧提交键始终固定且完全可见；
    // 最小内容宽优先保证基准下拉完整、失败重试键次之，筛选槽至少留出 24px。
    let inner_min = base_width
        + if base_retry {
            gap + compact_retry + gap + 24.0
        } else {
            gap + 24.0
        };
    let inputs = div()
        .id("diff-toolbar-inputs")
        .debug_selector(|| "diff-toolbar-inputs".into())
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(gap))
                .w_full()
                .min_w(px(inner_min))
                .child(base)
                .children(retry)
                .child(filter),
        );
    let mode = widgets::diff_toolbar_action(
        "diff-mode",
        effective,
        Icon::FileDiff,
        compact,
        palette,
        WorkbenchAction::ToggleDiffViewMode,
        cx,
    );
    let refresh = widgets::diff_toolbar_action(
        "diff-refresh",
        copy::COMMON_REFRESH,
        Icon::RefreshCw,
        compact,
        palette,
        WorkbenchAction::RetryDiff,
        cx,
    );
    div()
        .flex()
        .flex_col()
        .w_full()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(if compact {
                    spacing::SPACE_1_5_PX
                } else {
                    rhythm::GAP_INNER_PX
                }))
                .px(px(if compact {
                    rhythm::GAP_INNER_PX
                } else {
                    rhythm::GAP_CARD_PX
                }))
                .bg(widgets::bar_surface(palette))
                .border_b_1()
                .border_color(palette.border_hairline)
                .debug_selector(|| "diff-toolbar".into())
                .min_h(px(40.0))
                .min_w_0()
                .flex_shrink_0()
                .child(inputs)
                .child(
                    div()
                        .debug_selector(|| "diff-toolbar-actions".into())
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .gap(px(if compact {
                            spacing::SPACE_1_5_PX
                        } else {
                            rhythm::GAP_INNER_PX
                        }))
                        .child(mode)
                        .child(refresh)
                        .child(diff_commit_button(palette, compact, cx)),
                ),
        )
        .children(checkpoint_status_line(state, palette, cx))
}

fn diff_base_dropdown<V: PanelHost>(
    state: &RightPanelState,
    compact: bool,
    cx: &mut Context<V>,
) -> Dropdown {
    let base_index = state
        .diff
        .base_candidates()
        .iter()
        .position(|candidate| *candidate == state.diff.base)
        .unwrap_or(0);
    let mut labels = state.diff.base_candidate_labels();
    let candidates = state.diff.base_candidates();
    let compare_retry = state.diff.compare.error.is_some() && state.diff.compare_request.is_some();
    if compare_retry {
        labels.push(copy::CKPT_COMPARE_RETRY.to_owned());
    }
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
        let command = match candidates.get(index) {
            Some(base) => RightPanelCommand::SelectDiffBase(base.clone()),
            None if compare_retry && index == candidates.len() => {
                RightPanelCommand::RetryCheckpointCompare
            }
            None => return,
        };
        let _ = weak.update(cx, |this, cx| {
            this.send_panel_command(command, window, cx);
        });
    };
    Dropdown::new("diff-base", state.diff.base.label(), labels)
        .compact(compact)
        .open(state.diff.base_menu_open)
        .selected(base_index)
        .on_toggle(toggle)
        .on_select(select)
}

fn diff_retry_chip<V: PanelHost>(compact: bool, palette: &Palette, cx: &mut Context<V>) -> Div {
    let weak = cx.weak_entity();
    let chip = if compact {
        IconButton::new("diff-base-retry", Icon::RefreshCw, copy::CKPT_RETRY)
            .compact(true)
            .on_click(move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.send_panel_command(RightPanelCommand::RetryCheckpoints, window, cx)
                });
            })
            .into_any_element()
    } else {
        widgets::toolbar_chip_state(
            "diff-base-retry",
            copy::CKPT_RETRY,
            false,
            true,
            palette,
            None,
            cx,
        )
        .on_click(cmd(cx, RightPanelCommand::RetryCheckpoints))
        .into_any_element()
    };
    div()
        .debug_selector(|| "diff-base-inline-retry".into())
        .flex_shrink_0()
        .child(chip)
}

fn diff_filter_slot(field: &Entity<TextField>, palette: &Palette) -> Stateful<Div> {
    widgets::filter_slot(
        "diff-filter",
        field,
        crate::i18n::text::shell::DIFF_FILTER_PLACEHOLDER,
        palette,
    )
}

fn diff_commit_button<V: PanelHost>(
    palette: &Palette,
    compact: bool,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    div()
        .id("diff-commit")
        .debug_selector(|| "diff-commit".into())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.0))
        .px(px(if compact {
            DIFF_COMPACT_COMMIT_PAD_PX
        } else {
            rhythm::PILL_PAD_X_PX
        }))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(palette.action_inverse)
        .text_body_strong_app(palette, cx)
        .whitespace_nowrap()
        .a11y_button(copy::COMMIT_ACTION)
        .tab_index(0)
        .tab_stop(true)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .text_color(palette.action_on_inverse)
        .cursor_pointer()
        .hover(move |style| style.opacity(0.9))
        .on_click(act(cx, WorkbenchAction::OpenModal(ModalKind::Commit)))
        .child(copy::COMMIT_ACTION)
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
        .pl(px(spacing::SPACE_3_PX))
        .pr(px(widgets::SCROLLBAR_SAFE_RIGHT_PX))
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

/// 补丁区加载骨架屏（单文件补丁读取中）。
fn patch_skeleton() -> Div {
    widgets::loading_skeleton("diff-patch-skeleton", &[220.0])
}

/// 补丁区的空/错状态。
fn patch_card<V: PanelHost>(patch: &PatchState, palette: &Palette, cx: &mut Context<V>) -> Div {
    if matches!(patch, PatchState::Loading) {
        return patch_skeleton();
    }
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
        PatchState::Localized(text) => (
            RightPanelEmpty {
                title: copy::PATCH_UNAVAILABLE_TITLE.to_owned(),
                description: text.summary.clone(),
                is_error: false,
                remediation: Some(text.remediation.clone()),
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

    if matches!(state.diff.load, crate::right_panel::DiffLoadState::Loading) {
        return body.child(widgets::loading_skeleton(
            "diff-loading-skeleton",
            &[220.0, 160.0, 196.0, 120.0],
        ));
    }

    if let Some(empty) = state.diff.empty_state() {
        let retry = match &state.diff.load {
            crate::right_panel::DiffLoadState::Failed { .. }
            | crate::right_panel::DiffLoadState::Unavailable { .. }
            | crate::right_panel::DiffLoadState::Localized(_) => Some(WorkbenchAction::RetryDiff),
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
