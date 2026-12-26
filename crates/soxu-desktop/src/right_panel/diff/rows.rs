//! Diff 行渲染：统一单栏、真 Split 双栏与行级内联批注输入条。
//!
//! 全部行等高（[`DIFF_ROW_HEIGHT_PX`]），因为补丁区跑在 `uniform_list` 里：
//! 等高是虚拟化正确性的前提，行内批注以徽标形式出现，输入条固定在列表上方。
use crate::i18n::right_panel_text as copy;
use crate::right_panel::PanelHost;
use crate::right_panel::RightPanelCommand;
use crate::right_panel::RightPanelState;
use crate::right_panel::diff::DIFF_ROW_HEIGHT_PX;
use crate::right_panel::diff::annotations::{AnnotationKey, AnnotationTarget};
use crate::right_panel::diff::model::CheckpointListState;
use crate::right_panel::diff::parse::{
    DiffLine, DiffLineKind, DiffSide, expand_diff_tabs, format_gutter, gutter_width_px,
};
use crate::right_panel::widgets;
use crate::right_panel::{RowClick, cmd, on_row_click};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use gpui::{AnyElement, App, Context, Div, Entity, SharedString, div, prelude::*, px};
use soxu_ui::{Icon, a11y::A11yExt, text_input::TextField, theme::typography as font};
/// 行内批注徽标尺寸。
const ANNOTATION_ICON_PX: f32 = 10.0;
/// 行底色与行号槽颜色（变更行使用语义色 10% 透明铺底）。
fn row_style(line: &DiffLine, palette: &Palette) -> (gpui::Hsla, gpui::Hsla) {
    match line.kind {
        DiffLineKind::Addition => (
            widgets::with_alpha(palette.semantic_success, 0.10),
            palette.semantic_success,
        ),
        DiffLineKind::Removal => (
            widgets::with_alpha(palette.semantic_danger, 0.10),
            palette.semantic_danger,
        ),
        DiffLineKind::Hunk => (palette.surface_card, palette.text_tertiary),
        DiffLineKind::Context => (palette.surface_canvas, palette.text_tertiary),
    }
}
/// 正文采用高对比文本色，增删由行底色及正负标记区分。
fn code_line(line: &DiffLine, palette: &Palette, cx: &App) -> gpui::Stateful<Div> {
    let typography = font::current(cx);
    let text = expand_diff_tabs(&line.text, typography.tab_width());
    #[cfg(test)]
    RENDERED_DIFF_CODE_TEXTS.with_borrow_mut(|texts| texts.push(text.clone()));
    let text_color = match line.kind {
        DiffLineKind::Hunk => palette.text_secondary,
        DiffLineKind::Addition | DiffLineKind::Removal | DiffLineKind::Context => {
            palette.text_primary
        }
    };
    div()
        .id("diff-code-line")
        .a11y(gpui::Role::Label, text.clone())
        .flex_1()
        .min_w_0()
        .h(px(DIFF_ROW_HEIGHT_PX))
        .font_family(typography.effective_code_family())
        .font_features(typography.code_font_features())
        .text_size(px(typography.code_size_px))
        .text_color(text_color)
        .line_height(px(DIFF_ROW_HEIGHT_PX))
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(text)
}
/// 行号槽、增删标记和代码文本。
///
/// 补丁区跑在等高 `uniform_list` 中，行高固定为 [`DIFF_ROW_HEIGHT_PX`]；字号、行号
/// 显隐与行号槽宽读取当前 `TypographyConfig` 与补丁最大行号位数，换行保持关闭以免
/// 破坏等高虚拟化前提。
fn line_cell(
    line: &DiffLine,
    side: Option<DiffSide>,
    palette: &Palette,
    gutter_digits: usize,
    cx: &App,
) -> Div {
    let typography = font::current(cx);
    let code_size = px(typography.code_size_px);
    let show_line_numbers = typography.show_line_numbers;
    let (_, gutter_color) = row_style(line, palette);
    let numbers = match side {
        None => vec![line.old_gutter(), line.new_gutter()],
        Some(side) => vec![format_gutter(line.line_on(side))],
    };
    let gutter_width = gutter_width_px(gutter_digits, typography.code_size_px, numbers.len());
    #[cfg(test)]
    RENDERED_DIFF_GUTTERS.with_borrow_mut(|gutters| {
        gutters.push(RenderedDiffGutter {
            show_line_numbers,
            numbers: if show_line_numbers {
                numbers.clone()
            } else {
                Vec::new()
            },
            gutter_size_px: typography.code_size_px,
            code_size_px: typography.code_size_px,
            gutter_width_px: gutter_width,
        });
    });
    let mut cell = div().flex().items_center().flex_1().min_w_0();
    if show_line_numbers {
        cell = cell.child(
            div()
                .flex()
                .flex_none()
                .w(px(gutter_width))
                .justify_end()
                .gap(px(spacing::SPACE_1_PX))
                .px(px(spacing::SPACE_1_PX))
                .border_r_1()
                .border_color(palette.border_hairline)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(code_size)
                .text_color(gutter_color)
                .children(numbers),
        );
    }
    cell.child(
        div()
            .flex_none()
            .w(px(spacing::SPACE_3_PX))
            .text_size(code_size)
            .text_color(gutter_color)
            .child(line.kind.marker()),
    )
    .child(code_line(line, palette, cx))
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
        let (row_bg, _) = row_style(line, palette);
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
    gutter_digits: usize,
    cx: &App,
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
        .child(line_cell(line, None, palette, gutter_digits, cx));
    actions.render(row, line, palette).into_any_element()
}
/// 双栏中的一格及其独立行级动作。
pub(crate) struct SplitCell<'a> {
    pub line: &'a DiffLine,
    pub actions: RowActions,
}
/// 双栏（Split）一行：左旧右新，空位保留占位底纹。
pub(crate) fn split_row(
    row_index: usize,
    cells: [Option<SplitCell<'_>>; 2],
    palette: &Palette,
    gutter_digits: usize,
    cx: &App,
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
                    let half =
                        half.child(line_cell(cell.line, Some(side), palette, gutter_digits, cx));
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
    let action = |label: crate::i18n::LocalizedStr,
                  id: &'static str,
                  command: RightPanelCommand,
                  emphasis: bool,
                  cx: &mut Context<V>| {
        let label = label.text();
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
                        .child(crate::ui::input_refresh::PlaceholderInput::new(
                            field,
                            copy::ANN_PLACEHOLDER,
                            palette,
                        )),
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
        CheckpointListState::Localized(text) => (text.summary.clone(), true),
    };
    let endpoints = diff
        .compare_request
        .as_ref()
        .map(|(from, to)| copy::ckpt_endpoints(from, to));
    let retry = if matches!(
        diff.checkpoint_load,
        CheckpointListState::Failed { .. }
            | CheckpointListState::Unavailable { .. }
            | CheckpointListState::Localized(_)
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
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
struct RenderedDiffGutter {
    show_line_numbers: bool,
    numbers: Vec<String>,
    gutter_size_px: f32,
    code_size_px: f32,
    gutter_width_px: f32,
}
#[cfg(test)]
thread_local! {
    static RENDERED_DIFF_GUTTERS: std::cell::RefCell<Vec<RenderedDiffGutter>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static RENDERED_DIFF_CODE_TEXTS: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}
#[cfg(test)]
fn clear_rendered_diff_gutters() {
    RENDERED_DIFF_GUTTERS.with_borrow_mut(Vec::clear);
    RENDERED_DIFF_CODE_TEXTS.with_borrow_mut(Vec::clear);
}
#[cfg(test)]
fn rendered_diff_gutters() -> Vec<RenderedDiffGutter> {
    RENDERED_DIFF_GUTTERS.with_borrow(Clone::clone)
}
#[cfg(test)]
fn rendered_diff_code_texts() -> Vec<String> {
    RENDERED_DIFF_CODE_TEXTS.with_borrow(Clone::clone)
}
#[cfg(test)]
#[gpui::test]
fn diff_code_line_applies_ligature_features(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let palette = Palette::dark();
        let line = DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(1),
            new_line: Some(1),
            text: "a == b => c".into(),
        };
        for enabled in [true, false] {
            font::set(
                font::TypographyConfig {
                    code_ligatures: enabled,
                    ..Default::default()
                },
                cx,
            );
            let mut element = code_line(&line, &palette, cx);
            let features = element
                .style()
                .text
                .font_features
                .as_ref()
                .expect("Diff 必须设置连字样式");
            assert_eq!(
                features.tag_value_list(),
                &[
                    ("calt".into(), u32::from(enabled)),
                    ("liga".into(), u32::from(enabled))
                ]
            );
        }
    });
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
