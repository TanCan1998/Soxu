//! 调度看板渲染：定义列表 + 节奏表单 + 未来运行预览 + 行内动作。

use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{AnyElement, Entity, IntoElement, ParentElement, SharedString, Styled, div, px};
use soxu_protocol::{ScheduleCadence, ScheduleState, ScheduleSummary};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};
use soxu_ui::text_input::TextField;

use super::{CadenceKind, SCHEDULE_HIT_TARGET_MIN_PX};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

/// 一行选择回调。
pub(crate) type SelectCmd = std::rc::Rc<dyn Fn(String, &mut gpui::Window, &mut gpui::App)>;
/// 单条定义动作回调。
pub(crate) type RowCmd = std::rc::Rc<dyn Fn(ScheduleSummary, &mut gpui::Window, &mut gpui::App)>;
/// 无参动作回调。
pub(crate) type VoidCmd = std::rc::Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>;
/// 节奏类型切换回调。
pub(crate) type KindCmd = std::rc::Rc<dyn Fn(CadenceKind, &mut gpui::Window, &mut gpui::App)>;

/// 看板动作回调（由壳层注入，全部经 `WeakEntity::update` 落到 `WorkbenchShell`）。
pub(crate) struct BoardHandlers {
    /// 选中一行。
    pub(crate) select: SelectCmd,
    /// 停用/恢复。
    pub(crate) toggle_pause: RowCmd,
    /// 立即运行。
    pub(crate) trigger: RowCmd,
    /// 删除。
    pub(crate) delete: RowCmd,
    /// 打开/关闭新建表单。
    pub(crate) toggle_form: VoidCmd,
    /// 切换节奏类型。
    pub(crate) set_kind: KindCmd,
    /// 提交新建。
    pub(crate) submit: VoidCmd,
}

/// 表单输入控件集合。
pub(crate) struct BoardFields<'a> {
    /// 名称。
    pub(crate) name: &'a Entity<TextField>,
    /// 节奏取值。
    pub(crate) value: &'a Entity<TextField>,
    /// 目标 agent。
    pub(crate) agent: &'a Entity<TextField>,
    /// 触发指令。
    pub(crate) prompt: &'a Entity<TextField>,
}

pub(crate) fn render(
    rows: &[ScheduleSummary],
    selected: Option<&str>,
    error: Option<&str>,
    form: Option<(CadenceKind, Vec<String>)>,
    fields: &BoardFields<'_>,
    handlers: &BoardHandlers,
    palette: &Palette,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .min_h_0()
        .max_h(px(420.0));
    column = column.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(e2::schedule_total(rows.len())),
            )
            .child(
                Button::new("schedule-board-new", e2::SCHEDULE_CREATE)
                    .variant(ButtonVariant::Secondary)
                    .on_click({
                        let handler = handlers.toggle_form.clone();
                        move |window, cx| handler(window, cx)
                    }),
            ),
    );
    if let Some(error) = error {
        column = column.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_danger)
                .child(SharedString::from(error.to_owned())),
        );
    }
    if rows.is_empty() {
        column = column.child(
            div()
                .p(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(e2::SCHEDULE_EMPTY),
        );
    } else {
        let mut list = div().id("schedule-board").flex().flex_col().min_h_0();
        for row in rows {
            list = list.child(render_row(row, selected, handlers, palette));
        }
        column = column.child(list);
    }
    if let Some((kind, preview)) = form {
        column = column.child(render_form(kind, &preview, fields, handlers, palette));
    }
    column.into_any_element()
}

fn render_row(
    row: &ScheduleSummary,
    selected: Option<&str>,
    handlers: &BoardHandlers,
    palette: &Palette,
) -> AnyElement {
    let is_selected = selected == Some(row.schedule_id.as_str());
    let mut line = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(if is_selected {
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

fn render_form(
    kind: CadenceKind,
    preview: &[String],
    fields: &BoardFields<'_>,
    handlers: &BoardHandlers,
    palette: &Palette,
) -> AnyElement {
    let mut form = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .p(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
    let mut kinds = div().flex().flex_row().gap(px(spacing::SPACE_1_PX));
    for option in CadenceKind::ALL {
        kinds = kinds.child(
            Button::new(option.label(), option.label())
                .variant(if option == kind {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                })
                .on_click({
                    let set_kind = handlers.set_kind.clone();
                    move |window, cx| set_kind(option, window, cx)
                }),
        );
    }
    form = form
        .child(kinds)
        .child(fields.name.clone())
        .child(fields.value.clone())
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(kind.hint()),
        )
        .child(fields.agent.clone())
        .child(fields.prompt.clone());
    if preview.is_empty() {
        form = form.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(e2::SCHEDULE_CRON_TIMING),
        );
    } else {
        let mut list = div().flex().flex_col();
        for at in preview {
            list = list.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(SharedString::from(e2::schedule_expected_run(at))),
            );
        }
        form = form.child(list);
    }
    form.child(
        Button::new("schedule-board-submit", e2::SCHEDULE_SUBMIT)
            .variant(ButtonVariant::Secondary)
            .on_click({
                let handler = handlers.submit.clone();
                move |window, cx| handler(window, cx)
            }),
    )
    .into_any_element()
}

/// 节奏可读文案。
pub(crate) fn cadence_label(cadence: &ScheduleCadence) -> String {
    match cadence {
        ScheduleCadence::Interval { every_seconds } => e2::schedule_every_seconds(every_seconds),
        ScheduleCadence::Heartbeat { every_seconds, .. } => {
            e2::schedule_heartbeat_seconds(every_seconds)
        }
        ScheduleCadence::Cron { expression, .. } => format!("cron {}", expression.as_str()),
    }
}
