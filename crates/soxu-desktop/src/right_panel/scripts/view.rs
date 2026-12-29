//! `Scripts` 页签渲染：工具栏、确认栏、只读详情与脚本行。

use gpui::{AnyElement, Context, Div, Entity, SharedString, div, prelude::*, px};
use soxu_ui::{a11y::A11yExt, scrollbar::ScrollArea, text_input::TextField};

use crate::i18n::right_panel_text as copy;
use crate::right_panel::scripts::model::{ScriptsLoadState, ScriptsState};
use crate::right_panel::{PanelHost, RightPanelEmpty, RightPanelState, ScrollSet, act, widgets};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 详情字段名的定宽列。
const DETAIL_LABEL_WIDTH_PX: f32 = 64.0;

/// Scripts 工具栏：清单文件名 + 刷新。
pub(crate) fn scripts_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    filter: &Entity<TextField>,
    cx: &mut Context<V>,
) -> Div {
    let manifest = state.scripts.manifest_file.as_str();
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
        .child(widgets::filter_slot(
            "scripts-filter",
            filter,
            crate::i18n::text::shell::SCRIPT_FILTER_PLACEHOLDER,
            palette,
        ))
        .when(!manifest.is_empty(), |bar| {
            bar.child(
                div()
                    .flex_none()
                    .text_color(palette.text_tertiary)
                    .child(manifest.to_owned()),
            )
        })
        .child(widgets::toolbar_chip(
            "scripts-refresh",
            copy::COMMON_REFRESH,
            false,
            palette,
            WorkbenchAction::RetryScripts,
            cx,
        ))
}

/// 确认栏：高风险启动 / 强制停止必须先看后果再决定。
fn confirm_bar<V: PanelHost>(
    title: String,
    detail: String,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_2_PX))
        .bg(widgets::with_alpha(palette.semantic_warning, 0.12))
        .border_b_1()
        .border_color(palette.semantic_warning)
        .child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_primary)
                .child(title),
        )
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child(detail),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .child(widgets::toolbar_chip(
                    "confirm-accept",
                    copy::COMMON_CONFIRM,
                    true,
                    palette,
                    WorkbenchAction::ConfirmScriptPending,
                    cx,
                ))
                .child(widgets::toolbar_chip(
                    "confirm-cancel",
                    copy::COMMON_CANCEL,
                    false,
                    palette,
                    WorkbenchAction::CancelScriptPending,
                    cx,
                )),
        )
}

/// 脚本详情（只读）：清单字段 + 最近一次运行 + 在途错误。
///
/// 字段缺失一律显示「未知」，不补默认值；`InspectScript` 的结果按 `request_id` 回填，
/// 陈旧响应由 `ScriptsState::apply_inspected` 丢弃。
fn script_detail_panel<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    let detail = state.scripts.detail.as_ref()?;
    let entry = state.scripts.entries.get(detail.index)?;
    let run = state.scripts.detail_run();
    let mut rows: Vec<(String, String)> = vec![
        (copy::SCRIPT_FIELD_NAME.to_owned(), entry.name().to_owned()),
        (copy::SCRIPT_FIELD_COMMAND.to_owned(), entry.command_label()),
        (
            copy::SCRIPT_FIELD_RISK.to_owned(),
            copy::risk_level(entry.risk_label().text()),
        ),
        (copy::SCRIPT_FIELD_WORKDIR.to_owned(), entry.workdir_label()),
        (
            copy::SCRIPT_FIELD_KIND.to_owned(),
            if entry.script.service {
                copy::SCRIPT_KIND_SERVICE.to_owned()
            } else {
                copy::SCRIPT_KIND_ONESHOT.to_owned()
            },
        ),
        (
            copy::SCRIPT_FIELD_TIMEOUT.to_owned(),
            entry.script.timeout_seconds.map_or_else(
                || copy::SCRIPT_TIMEOUT_NONE.to_owned(),
                |seconds| copy::script_timeout_seconds(u64::from(seconds)),
            ),
        ),
    ];
    match &run {
        Some(snapshot) => {
            rows.push((
                copy::SCRIPT_FIELD_RUN_ID.to_owned(),
                snapshot.run_id.clone(),
            ));
            rows.push((
                copy::SCRIPT_FIELD_STATE.to_owned(),
                format!("{:?}", snapshot.state),
            ));
            rows.push((
                copy::SCRIPT_FIELD_EXIT_CODE.to_owned(),
                snapshot.exit_code.map_or_else(
                    || copy::SCRIPT_EXIT_CODE_UNKNOWN.to_owned(),
                    |code| code.to_string(),
                ),
            ));
            let duration = match (snapshot.started_at, snapshot.finished_at) {
                (Some(start), Some(end)) => crate::right_panel::scripts::state::format_duration(
                    (end - start).num_milliseconds(),
                ),
                _ => copy::SCRIPT_DURATION_UNKNOWN_DETAIL.to_owned(),
            };
            rows.push((copy::SCRIPT_FIELD_DURATION.to_owned(), duration));
        }
        None => rows.push((
            copy::SCRIPT_FIELD_RUN.to_owned(),
            copy::SCRIPT_RUN_NONE.to_owned(),
        )),
    }
    if let Some((summary, remediation)) = &detail.error {
        rows.push((
            copy::SCRIPT_DETAIL_ERROR.to_owned(),
            crate::i18n::text::shell::error_detail(summary, remediation),
        ));
    }

    let mut panel = div()
        .id("script-detail-panel")
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_2_PX))
        .bg(palette.surface_card)
        .border_b_1()
        .border_color(palette.border_hairline);
    panel = panel.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(copy::SCRIPT_DETAIL_TITLE),
            )
            .child(widgets::toolbar_chip(
                "script-detail-close",
                copy::COMMON_CLOSE,
                false,
                palette,
                WorkbenchAction::CloseScriptDetail,
                cx,
            )),
    );
    for (label, value) in rows {
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .child(
                    div()
                        .flex_none()
                        .w(px(DETAIL_LABEL_WIDTH_PX))
                        .text_color(palette.text_tertiary)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(palette.text_secondary)
                        .child(value),
                ),
        );
    }
    Some(panel.into_any_element())
}

/// Scripts 页签内容区：空态 / 确认栏 / 脚本行（含运行态与操作）。
pub(crate) fn scripts_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let mut body = div().flex().flex_col().flex_1().min_h_0().w_full();

    if state.scripts.load == ScriptsLoadState::Loading {
        return body.child(widgets::loading_skeleton(
            "scripts-loading-skeleton",
            &[188.0, 156.0, 204.0, 140.0],
        ));
    }
    if let Some(empty) = state.scripts.empty_state() {
        let retry = match &state.scripts.load {
            ScriptsLoadState::Idle
            | ScriptsLoadState::Failed { .. }
            | ScriptsLoadState::Unavailable { .. }
            | ScriptsLoadState::Denied { .. }
            | ScriptsLoadState::Localized(_) => Some(WorkbenchAction::RetryScripts),
            ScriptsLoadState::Loading | ScriptsLoadState::Ready => None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(widgets::empty_card(&empty, palette, retry, cx));
    }

    if let Some((title, detail)) = state.scripts.confirm_copy() {
        body = body.child(confirm_bar(title, detail, palette, cx));
    }
    if let Some(panel) = script_detail_panel(state, palette, cx) {
        body = body.child(panel);
    }

    let mut list = div()
        .id("scripts-list-scroll")
        .flex()
        .flex_col()
        .w_full()
        .flex_1()
        .min_h_0()
        .track_scroll(&scrolls.scripts.handle);
    let selected = state.scripts.selected;
    let visible = state.scripts.filtered_indices();
    for &index in &visible {
        let Some(entry) = state.scripts.entries.get(index) else {
            continue;
        };
        let is_selected = selected == Some(index);
        let active = entry.run_active();
        let hover_bg = palette.interaction_hover;
        let mut row = div()
            .id(SharedString::from(format!("script-row:{index}")))
            .debug_selector(move || format!("script-row:{index}"))
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_HALF_PX))
            .w_full()
            .pl(px(spacing::SPACE_3_PX))
            .pr(px(widgets::SCROLLBAR_SAFE_RIGHT_PX))
            .py(px(spacing::SPACE_1_5_PX))
            .border_b_1()
            .border_color(palette.border_hairline)
            .hover(move |style| style.bg(hover_bg))
            .child(
                div()
                    .id(SharedString::from(format!(
                        "script-head:{}",
                        entry.script.script_id.as_str()
                    )))
                    .a11y_button(copy::script_detail_aria(entry.name()))
                    .tab_index(0)
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(|style| style.border_color(palette.border_focus_ring))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .on_click(act(cx, WorkbenchAction::InspectScriptRow(index)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(typography::TEXT_CAPTION_PX))
                            .text_color(if is_selected {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .child(entry.name().to_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(if entry.requires_approval() {
                                palette.semantic_warning
                            } else {
                                palette.text_tertiary
                            })
                            .child(copy::risk_badge(entry.risk_label().text())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.text_tertiary)
                            .child(
                                entry
                                    .run
                                    .as_ref()
                                    .map_or(copy::SCRIPT_NOT_RUNNING, |run| run.state_label())
                                    .to_owned(),
                            ),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("script-command:{index}")))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .truncate()
                    .on_click(act(cx, WorkbenchAction::InspectScriptRow(index)))
                    .child(format!(
                        "{} · {}",
                        entry.command_label(),
                        entry.workdir_label()
                    )),
            );
        let details = ScriptsState::run_details(entry);
        if !details.is_empty() {
            row = row.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(details.join(" · ")),
            );
        }
        let buttons = if active {
            div()
                .id(SharedString::from(format!("script-actions:{index}")))
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .child(widgets::toolbar_chip(
                    SharedString::from(format!("script-detail:{index}")),
                    copy::SCRIPT_ACTION_DETAIL,
                    false,
                    palette,
                    WorkbenchAction::InspectScriptRow(index),
                    cx,
                ))
                .child(widgets::toolbar_chip(
                    SharedString::from(format!("script-stop:{index}")),
                    copy::SCRIPT_ACTION_STOP,
                    false,
                    palette,
                    WorkbenchAction::RequestScriptStop {
                        index,
                        force: false,
                    },
                    cx,
                ))
                .child(widgets::toolbar_chip(
                    SharedString::from(format!("script-force-stop:{index}")),
                    copy::SCRIPT_ACTION_FORCE_STOP,
                    false,
                    palette,
                    WorkbenchAction::RequestScriptStop { index, force: true },
                    cx,
                ))
        } else {
            div()
                .id(SharedString::from(format!("script-actions:{index}")))
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .child(widgets::toolbar_chip(
                    SharedString::from(format!("script-detail:{index}")),
                    copy::SCRIPT_ACTION_DETAIL,
                    false,
                    palette,
                    WorkbenchAction::InspectScriptRow(index),
                    cx,
                ))
                .child(widgets::toolbar_chip(
                    SharedString::from(format!("script-run:{index}")),
                    copy::SCRIPT_ACTION_RUN,
                    true,
                    palette,
                    WorkbenchAction::RequestScriptRun(index),
                    cx,
                ))
        };
        row = row.child(buttons.on_click(act(cx, WorkbenchAction::SelectScriptRow(index))));
        list = list.child(row);
    }
    if visible.is_empty() && !state.scripts.filter.trim().is_empty() {
        let empty = RightPanelEmpty {
            title: copy::SCRIPT_FILTERED_TITLE.to_owned(),
            description: copy::SCRIPT_FILTERED_DESC.to_owned(),
            is_error: false,
            remediation: None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(widgets::empty_card(&empty, palette, None, cx));
    }
    body.child(
        scrolls
            .scripts
            .attach(ScrollArea::new("scripts-list-area", list)),
    )
}
