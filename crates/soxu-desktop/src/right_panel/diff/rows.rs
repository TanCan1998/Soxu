//! Diff 行渲染：统一单栏、真 Split 双栏与行级内联批注入口。
//!
//! 全部行等高（[`DIFF_ROW_HEIGHT_PX`]），因为补丁区跑在 `uniform_list` 里：
//! 等高是虚拟化正确性的前提，行内批注以徽标形式出现，输入条固定在列表上方。
//! 行号槽位于横向滚动区域之外保持粘性；代码文本按共享横向偏移整体平移。
use crate::i18n::right_panel_text as copy;
use crate::right_panel::diff::DIFF_ROW_HEIGHT_PX;
use crate::right_panel::diff::annotations::AnnotationKey;
use crate::right_panel::diff::menu::{RowMenuHandler, RowMenuPayload};
use crate::right_panel::diff::parse::{
    DiffLine, DiffLineKind, DiffSide, expand_diff_tabs, format_gutter, gutter_width_px,
};
use crate::right_panel::diff::virtualize::hunk_for_line;
use crate::right_panel::widgets;
use crate::right_panel::{RowClick, on_row_click};
use crate::theme::gpui_colors::{Palette, translucent_hsla};
use crate::theme::tokens::color::{dark, light};
use crate::tokens::{radius, spacing, typography};
use gpui::{
    AnyElement, App, Div, FocusHandle, Hsla, InteractiveElement, IntoElement, SharedString,
    Stateful, StatefulInteractiveElement, Window, div, prelude::*, px,
};
use soxu_ui::{Icon, a11y::A11yExt, theme::typography as font};

pub(super) use super::annotation_bar::annotation_bar;

/// 行内批注徽标尺寸。
const ANNOTATION_ICON_PX: f32 = 10.0;

/// 行底色与行号槽文字颜色（变更行使用语义色 10% 透明铺底）。
fn row_style(line: &DiffLine, palette: &Palette) -> (Hsla, Hsla) {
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

/// 增/删行号槽底色：使用 `SYNTAX_DIFF_*_GUTTER` 双倍浓度语义令牌（比正文底色更清晰）。
pub(crate) fn gutter_background(kind: DiffLineKind, palette: &Palette) -> Option<Hsla> {
    let token = match (kind, palette.is_dark) {
        (DiffLineKind::Addition, true) => dark::SYNTAX_DIFF_ADD_GUTTER,
        (DiffLineKind::Addition, false) => light::SYNTAX_DIFF_ADD_GUTTER,
        (DiffLineKind::Removal, true) => dark::SYNTAX_DIFF_DEL_GUTTER,
        (DiffLineKind::Removal, false) => light::SYNTAX_DIFF_DEL_GUTTER,
        _ => return None,
    };
    Some(translucent_hsla(token))
}

fn side_tag(side: Option<DiffSide>) -> &'static str {
    match side {
        None => "both",
        Some(DiffSide::Old) => "old",
        Some(DiffSide::New) => "new",
    }
}

/// 正文采用高对比文本色，增删由行底色及正负标记区分；长行由底部横向滚动条平移。
fn code_line(
    line: &DiffLine,
    side: Option<DiffSide>,
    palette: &Palette,
    offset_px: f32,
    row_index: usize,
    cx: &App,
) -> Stateful<Div> {
    let typography = font::current(cx);
    let text = expand_diff_tabs(&line.text, typography.tab_width());
    #[cfg(test)]
    tests::record_code_text(text.clone());
    let text_color = match line.kind {
        DiffLineKind::Hunk => palette.text_secondary,
        DiffLineKind::Addition | DiffLineKind::Removal | DiffLineKind::Context => {
            palette.text_primary
        }
    };
    let tag = side_tag(side);
    let line_id = SharedString::from(format!("diff-code-line:{row_index}:{tag}"));
    let line_selector = SharedString::from(format!("diff-code-line:{row_index}:{tag}"));
    let text_id = SharedString::from(format!("diff-code-text:{row_index}:{tag}"));
    let text_selector = SharedString::from(format!("diff-code-text:{row_index}:{tag}"));
    div()
        .id(line_id)
        .debug_selector(move || line_selector.to_string())
        .a11y(gpui::Role::Label, text.clone())
        .flex_1()
        .min_w_0()
        .h(px(DIFF_ROW_HEIGHT_PX))
        .overflow_hidden()
        .font_family(typography.effective_code_family())
        .font_features(typography.code_font_features())
        .text_size(px(typography.code_size_px))
        .text_color(text_color)
        .line_height(px(DIFF_ROW_HEIGHT_PX))
        .whitespace_nowrap()
        .pr(px(widgets::SCROLLBAR_SAFE_RIGHT_PX))
        .child(
            div()
                .id(text_id)
                .debug_selector(move || text_selector.to_string())
                .relative()
                .left(px(-offset_px))
                .flex_none()
                .whitespace_nowrap()
                .child(text),
        )
}

/// 行号槽、增删标记和代码文本。
///
/// 补丁区跑在等高 `uniform_list` 中，行高固定为 [`DIFF_ROW_HEIGHT_PX`]；字号、行号
/// 显隐与行号槽宽读取当前 `TypographyConfig` 与补丁最大行号位数，换行保持关闭以免
/// 破坏等高虚拟化前提；行号槽不随代码横向偏移移动。
fn line_cell(
    line: &DiffLine,
    side: Option<DiffSide>,
    palette: &Palette,
    gutter_digits: usize,
    offset_px: f32,
    row_index: usize,
    cx: &App,
) -> Div {
    let typography = font::current(cx);
    let code_size = px(typography.code_size_px);
    let show_line_numbers = typography.show_line_numbers;
    let (_, gutter_color) = row_style(line, palette);
    let gutter_bg = gutter_background(line.kind, palette);
    let side_tag = side_tag(side);
    let numbers = match side {
        None => vec![line.old_gutter(), line.new_gutter()],
        Some(side) => vec![format_gutter(line.line_on(side))],
    };
    let gutter_width = gutter_width_px(gutter_digits, typography.code_size_px, numbers.len());
    #[cfg(test)]
    tests::record_gutter(tests::RenderedDiffGutter {
        show_line_numbers,
        numbers: if show_line_numbers {
            numbers.clone()
        } else {
            Vec::new()
        },
        gutter_size_px: typography.code_size_px,
        code_size_px: typography.code_size_px,
        gutter_width_px: gutter_width,
        gutter_bg,
    });
    let mut cell = div().flex().items_center().flex_1().min_w_0();
    if show_line_numbers {
        let gutter_id = SharedString::from(format!("diff-gutter:{row_index}:{side_tag}"));
        let gutter_selector = SharedString::from(format!("diff-gutter:{row_index}:{side_tag}"));
        let mut gutter = div()
            .id(gutter_id)
            .debug_selector(move || gutter_selector.to_string())
            .flex()
            .flex_none()
            .w(px(gutter_width))
            .h(px(DIFF_ROW_HEIGHT_PX))
            .justify_end()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .px(px(spacing::SPACE_1_PX))
            .border_r_1()
            .border_color(palette.border_hairline)
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(code_size)
            .text_color(gutter_color);
        if let Some(background) = gutter_bg {
            gutter = gutter.bg(background);
        }
        cell = cell.child(gutter.children(numbers));
    }
    cell.child(
        div()
            .flex_none()
            .w(px(spacing::SPACE_3_PX))
            .text_size(code_size)
            .text_color(gutter_color)
            .child(line.kind.marker()),
    )
    .child(code_line(line, side, palette, offset_px, row_index, cx))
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
    fn render(self, row: Stateful<Div>, line: &DiffLine, palette: &Palette) -> Stateful<Div> {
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

/// 行渲染输入（统一行 / Split 跨栏区段头）。
pub(crate) struct RowInput<'a> {
    /// 可见行下标（元素 ID 与调试选择器用）。
    pub row_index: usize,
    /// 原始补丁行下标（批注与折叠归属用）。
    pub line_index: usize,
    /// 行数据。
    pub line: &'a DiffLine,
    /// 是否为跨双栏的区段头。
    pub split_header: bool,
    /// 行级批注动作。
    pub actions: RowActions,
}

/// 行渲染上下文（颜色、行号槽位数、横向偏移与右键菜单）。
pub(crate) struct RowContext<'a> {
    /// 当前主题色板。
    pub palette: &'a Palette,
    /// 行号槽最大数字位数。
    pub gutter_digits: usize,
    /// 当前共享横向滚动偏移（px）。
    pub offset_px: f32,
    /// 当前选中文件路径。
    pub path: Option<&'a str>,
    /// 区段范围表（用于定位行所属折叠块）。
    pub hunk_ranges: &'a [(usize, usize)],
    /// 右键菜单打开回调。
    pub menu: &'a RowMenuHandler,
}

fn row_focus(id: &'static str, row_index: usize, window: &mut Window, cx: &mut App) -> FocusHandle {
    let key = SharedString::from(format!("{id}-focus:{row_index}"));
    window
        .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

fn row_payload(
    line_index: usize,
    side: Option<DiffSide>,
    line: &DiffLine,
    context: &RowContext<'_>,
) -> RowMenuPayload {
    let line_number = match side {
        Some(side) => line.line_on(side),
        None => line.new_line.or(line.old_line),
    };
    RowMenuPayload {
        line_index,
        side,
        hunk: hunk_for_line(context.hunk_ranges, line_index),
        path: context.path.map(str::to_owned),
        line_number,
        text: line.text.clone(),
    }
}

fn attach_key_menu(
    row: Stateful<Div>,
    focus: &FocusHandle,
    payload: RowMenuPayload,
    handler: &RowMenuHandler,
    palette: &Palette,
) -> Stateful<Div> {
    let handler = handler.clone();
    let ring = palette.border_focus_ring;
    row.track_focus(&focus.clone().tab_stop(true))
        .tab_index(0)
        .focus_visible(move |style| style.border_color(ring))
        .on_key_down(move |event, window, cx| {
            if event.keystroke.key == "f10" && event.keystroke.modifiers.shift {
                cx.stop_propagation();
                let position = window.mouse_position();
                handler(payload.clone(), position, window, cx);
            }
        })
}

fn attach_aux_menu(
    row: Stateful<Div>,
    payload: RowMenuPayload,
    handler: &RowMenuHandler,
) -> Stateful<Div> {
    let handler = handler.clone();
    row.on_aux_click(move |event, window, cx| {
        cx.stop_propagation();
        handler(payload.clone(), event.position(), window, cx);
    })
}

/// 单栏行或跨双栏的区段头。
pub(crate) fn patch_row(
    input: RowInput<'_>,
    context: &RowContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let RowInput {
        row_index,
        line_index,
        line,
        split_header,
        actions,
    } = input;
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
        .border_1()
        .border_color(gpui::transparent_black())
        .child(line_cell(
            line,
            None,
            context.palette,
            context.gutter_digits,
            context.offset_px,
            row_index,
            cx,
        ));
    let focus = row_focus(id, row_index, window, cx);
    let payload = row_payload(line_index, None, line, context);
    let row = attach_key_menu(row, &focus, payload.clone(), context.menu, context.palette);
    let row = attach_aux_menu(row, payload, context.menu);
    actions
        .render(row, line, context.palette)
        .into_any_element()
}

/// 双栏中的一格及其独立行级动作。
pub(crate) struct SplitCell<'a> {
    /// 行数据。
    pub line: &'a DiffLine,
    /// 行级批注动作。
    pub actions: RowActions,
    /// 原始补丁行下标。
    pub line_index: usize,
}

/// 双栏（Split）一行：左旧右新，空位保留占位底纹；行号槽保持粘性。
pub(crate) fn split_row(
    row_index: usize,
    cells: [Option<SplitCell<'_>>; 2],
    context: &RowContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let focus = row_focus("diff-split-row", row_index, window, cx);
    let default_payload = cells
        .iter()
        .flatten()
        .next()
        .map(|cell| row_payload(cell.line_index, None, cell.line, context));
    let mut row = div()
        .id(("diff-split-row", row_index))
        .debug_selector(move || format!("diff-split-row:{row_index}"))
        .flex()
        .items_center()
        .w_full()
        .h(px(DIFF_ROW_HEIGHT_PX))
        .min_w_0()
        .border_1()
        .border_color(gpui::transparent_black());
    if let Some(payload) = default_payload {
        row = attach_key_menu(row, &focus, payload, context.menu, context.palette);
    }
    row.children(cells.into_iter().enumerate().map(|(column, cell)| {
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
            .h(px(DIFF_ROW_HEIGHT_PX))
            .min_w_0()
            .when(side == DiffSide::Old, |half| {
                half.border_r_1()
                    .border_color(context.palette.border_hairline)
            });
        match cell {
            Some(cell) => {
                let payload = row_payload(cell.line_index, Some(side), cell.line, context);
                let half = attach_aux_menu(half, payload, context.menu).child(line_cell(
                    cell.line,
                    Some(side),
                    context.palette,
                    context.gutter_digits,
                    context.offset_px,
                    row_index,
                    cx,
                ));
                cell.actions.render(half, cell.line, context.palette)
            }
            None => half.bg(context.palette.surface_sidebar),
        }
    }))
    .into_any_element()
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
#[path = "rows_tests.rs"]
mod tests;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use tests::{clear_rendered_diff_code_count, rendered_diff_code_text_count};
