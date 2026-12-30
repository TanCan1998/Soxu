//! 检查点清单状态与对比概览行：窄栏不挤压，失败时给出可执行重试入口。

use crate::i18n::right_panel_text as copy;
use crate::right_panel::diff::model::CheckpointListState;
use crate::right_panel::{PanelHost, RightPanelCommand, RightPanelState, cmd, widgets};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{spacing, typography};
use gpui::{Context, div, prelude::*, px};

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
        CheckpointListState::Ready if diff.checkpoints.is_empty() => (
            crate::i18n::LocalizedStr::new("diff.checkpoint_empty_state").to_owned(),
            false,
        ),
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
