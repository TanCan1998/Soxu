//! 单条调度行渲染（从 `view.rs` 拆出，守住单文件体量红线）。

use crate::i18n::wave_e2_text as e2;
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, px};
use soxu_protocol::{ScheduleState, ScheduleSummary};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

use super::SCHEDULE_HIT_TARGET_MIN_PX;
use super::view::{BoardHandlers, cadence_label};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

pub(super) fn render_row(
    row: &ScheduleSummary,
    selected: Option<&str>,
    editing: Option<&str>,
    handlers: &BoardHandlers,
    palette: &Palette,
) -> AnyElement {
    let is_selected = selected == Some(row.schedule_id.as_str());
    let is_editing = editing == Some(row.schedule_id.as_str());
    let mut line = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(if is_selected || is_editing {
            palette.interaction_selected
        } else {
            palette.surface_card_muted
        })
        .border_1()
        .border_color(palette.border_subtle);
    line = line.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                Button::new(
                    SharedString::from(format!("schedule-row:{}", row.schedule_id.as_str())),
                    row.name.as_str().to_owned(),
                )
                .variant(ButtonVariant::Ghost)
                .on_click({
                    let id = row.schedule_id.as_str().to_owned();
                    let select = handlers.select.clone();
                    move |window, cx| select(id.clone(), window, cx)
                }),
            )
            .child(Badge::new(
                match row.state {
                    ScheduleState::Active => e2::SCHEDULE_ACTIVE,
                    ScheduleState::Paused => e2::SCHEDULE_DISABLED,
                    ScheduleState::Expired => e2::SCHEDULE_EXPIRED,
                },
                match row.state {
                    ScheduleState::Active => BadgeTone::Success,
                    ScheduleState::Paused => BadgeTone::Warning,
                    ScheduleState::Expired => BadgeTone::Neutral,
                },
            )),
    );
    line = line.child(
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .child(e2::schedule_timing(
                cadence_label(&row.cadence),
                row.next_run_at
                    .map_or_else(|| e2::SCHEDULE_UNPLANNED.to_owned(), |at| at.to_rfc3339()),
                row.last_run_at
                    .map_or_else(String::new, |at| e2::schedule_last_run(at.to_rfc3339())),
            )),
    );
    let mut actions = div()
        .flex()
        .flex_row()
        .gap(px(spacing::SPACE_1_PX))
        .h(px(SCHEDULE_HIT_TARGET_MIN_PX));
    actions = actions.child(
        Button::new(
            SharedString::from(format!("schedule-edit:{}", row.schedule_id.as_str())),
            e2::SCHEDULE_EDIT,
        )
        .variant(ButtonVariant::Ghost)
        .on_click({
            let summary = row.clone();
            let edit = handlers.edit.clone();
            move |window, cx| edit(summary.clone(), window, cx)
        }),
    );
    actions = actions.child(
        Button::new(
            SharedString::from(format!("schedule-pause:{}", row.schedule_id.as_str())),
            match row.state {
                ScheduleState::Active => e2::SCHEDULE_DISABLE,
                ScheduleState::Paused | ScheduleState::Expired => e2::SCHEDULE_RESUME,
            },
        )
        .variant(ButtonVariant::Ghost)
        .on_click({
            let summary = row.clone();
            let toggle = handlers.toggle_pause.clone();
            move |window, cx| toggle(summary.clone(), window, cx)
        }),
    );
    actions = actions.child(
        Button::new(
            SharedString::from(format!("schedule-trigger:{}", row.schedule_id.as_str())),
            e2::SCHEDULE_RUN_NOW,
        )
        .variant(ButtonVariant::Secondary)
        .on_click({
            let summary = row.clone();
            let trigger = handlers.trigger.clone();
            move |window, cx| trigger(summary.clone(), window, cx)
        }),
    );
    actions = actions.child(
        Button::new(
            SharedString::from(format!("schedule-delete:{}", row.schedule_id.as_str())),
            e2::SCHEDULE_DELETE,
        )
        .variant(ButtonVariant::Ghost)
        .on_click({
            let summary = row.clone();
            let delete = handlers.delete.clone();
            move |window, cx| delete(summary.clone(), window, cx)
        }),
    );
    line.child(actions).into_any_element()
}
