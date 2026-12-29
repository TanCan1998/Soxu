//! `Files` 页签渲染：条目计数工具栏 + 虚拟化文件树。

use std::rc::Rc;

use gpui::{AnyElement, Context, Div, Entity, div, prelude::*, px, uniform_list};
use soxu_ui::{a11y::A11yExt, text_input::TextField};

use crate::i18n::right_panel_text as copy;
use crate::right_panel::files::tree::{FileRow, FileRowKind, ListingState};
use crate::right_panel::{
    PanelHost, RightPanelEmpty, RightPanelState, RowClick, ScrollSet, weak_act, widgets,
};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 目录层级缩进步长。
const TREE_INDENT_PX: f32 = 12.0;

/// Files 工具栏：条目计数 + `/` 过滤 + 刷新（无右键菜单与写操作）。
pub(crate) fn files_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    field: &Entity<TextField>,
    cx: &mut Context<V>,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::TABBAR_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .bg(widgets::bar_surface(palette))
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .child(
            div()
                .flex_none()
                .text_color(palette.text_tertiary)
                .child(copy::item_count(state.files.total_entries())),
        )
        .child(widgets::filter_slot(
            "files-filter",
            field,
            crate::i18n::text::shell::FILE_FILTER_PLACEHOLDER,
            palette,
        ))
        .child(widgets::toolbar_chip(
            "files-refresh",
            copy::COMMON_REFRESH,
            false,
            palette,
            WorkbenchAction::RetryFiles,
            cx,
        ))
}

/// 单行文件树（图标 + 名称 + 忽略标记）。
fn file_row(
    index: usize,
    row: &FileRow,
    expanded: bool,
    selected: bool,
    palette: &Palette,
    click: &RowClick,
) -> AnyElement {
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let mut element = div()
        .id(("file-row", index))
        .debug_selector({
            let path = row.path.clone();
            move || format!("file-row:{path}")
        })
        .a11y(gpui::Role::TreeItem, row.path.clone())
        .aria_selected(selected)
        .when(row.is_dir(), |element| element.aria_expanded(expanded))
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_1_5_PX))
        .h(px(sizing::SIDEBAR_ROW_HEIGHT_PX))
        .pl(px(spacing::SPACE_2_PX + row.depth as f32 * TREE_INDENT_PX))
        .pr(px(widgets::SCROLLBAR_SAFE_RIGHT_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .text_size(px(typography::TEXT_CAPTION_PX))
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .on_click({
            let click = click.clone();
            move |event, window, app| (click)(event, window, app)
        })
        .child(widgets::row_icon(
            row.kind.icon(expanded),
            palette.text_tertiary,
        ))
        .child(div().flex_1().min_w_0().truncate().child(row.label.clone()));
    if row.ignored {
        element = element.child(
            div()
                .flex_none()
                .text_color(palette.text_tertiary)
                .child(copy::FILE_IGNORED_BADGE),
        );
    }
    element = if selected {
        element
            .bg(palette.interaction_selected)
            .text_color(palette.text_primary)
    } else if row.is_dir() {
        element.text_color(palette.text_secondary)
    } else {
        element.text_color(palette.text_tertiary)
    };
    element.into_any_element()
}

/// `Files` 页签内容区：目录树、加载/失败/降级态、截断提示与过滤无结果态。
pub(crate) fn files_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let mut body = div().flex().flex_col().flex_1().min_h_0().w_full();

    // 根清单状态是唯一的事实来源：没请求过 ≠ 空目录。
    let Some(root) = state.files.root() else {
        let empty = RightPanelEmpty {
            title: copy::FILES_IDLE_TITLE.to_owned(),
            description: copy::FILES_IDLE_DESC.to_owned(),
            is_error: false,
            remediation: Some(copy::FILES_IDLE_HINT.to_owned()),
        };
        return body.p(px(spacing::SPACE_3_PX)).child(widgets::empty_card(
            &empty,
            palette,
            Some(WorkbenchAction::RetryFiles),
            cx,
        ));
    };

    if let Some((summary, remediation)) = root.state.error() {
        let unavailable = matches!(
            root.state,
            ListingState::Unavailable { .. } | ListingState::Localized(_)
        );
        let empty = RightPanelEmpty {
            title: if unavailable {
                copy::FILES_UNAVAILABLE_TITLE.to_owned()
            } else {
                copy::FILES_FAILED_TITLE.to_owned()
            },
            description: summary.to_owned(),
            is_error: !unavailable,
            remediation: Some(remediation.to_owned()),
        };
        return body.p(px(spacing::SPACE_3_PX)).child(widgets::empty_card(
            &empty,
            palette,
            Some(WorkbenchAction::RetryFiles),
            cx,
        ));
    }

    if root.state == ListingState::Loading && root.entries.is_empty() {
        let empty = RightPanelEmpty {
            title: copy::FILES_LOADING_TITLE.to_owned(),
            description: copy::FILES_LOADING_DESC.to_owned(),
            is_error: false,
            remediation: None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(widgets::empty_card(&empty, palette, None, cx));
    }

    if let Some(notice) = state.files.notice() {
        body = body.child(widgets::notice_banner(&notice, palette));
    }

    let rows = state.file_rows();
    if rows.is_empty() {
        let filtered = !state.file_filter.trim().is_empty();
        let empty = RightPanelEmpty {
            title: if filtered {
                copy::FILES_FILTERED_TITLE.to_owned()
            } else {
                copy::FILES_EMPTY_TITLE.to_owned()
            },
            description: if filtered {
                copy::FILES_FILTERED_DESC.to_owned()
            } else {
                copy::FILES_EMPTY_DESC.to_owned()
            },
            is_error: false,
            remediation: None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(widgets::empty_card(&empty, palette, None, cx));
    }

    let selected = state.file_selected;
    let palette = *palette;
    let tree = Rc::new(rows);
    let files = Rc::new(state.files.clone());
    let count = tree.len();
    let weak = cx.weak_entity();
    let list = uniform_list(
        "files-tree-list",
        count,
        move |range, _window, _cx| -> Vec<AnyElement> {
            let mut out = Vec::new();
            for index in range {
                if let Some(row) = tree.get(index) {
                    let expanded =
                        row.kind == FileRowKind::Directory && files.is_expanded(&row.path);
                    let click = weak_act(&weak, WorkbenchAction::SelectFileRow(index));
                    out.push(file_row(
                        index,
                        row,
                        expanded,
                        selected == Some(index),
                        &palette,
                        &click,
                    ));
                }
            }
            out
        },
    )
    .flex_1()
    .min_h_0()
    .min_w_0()
    .w_full()
    .track_scroll(&scrolls.files.handle);

    body.child(
        div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(list)
            .child(scrolls.files.overlay_element()),
    )
}
