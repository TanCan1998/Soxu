//! 调度看板渲染：定时/心跳双栏 + 定义列表 + 节奏表单 + 诚实运行摘要。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{AnyElement, Entity, IntoElement, ParentElement, SharedString, Styled, div, px};
use soxu_protocol::{ScheduleCadence, ScheduleSummary};
use soxu_ui::components::{Button, ButtonVariant};
use soxu_ui::text_input::TextField;

use super::CadenceKind;
use super::row::render_row;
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
/// 模板一键预填回调。
pub(crate) type TemplateCmd = std::rc::Rc<dyn Fn(BoardTemplate, &mut gpui::Window, &mut gpui::App)>;

/// 空看板时的三种常用模板（名称、节奏类型、取值、触发指令）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoardTemplate {
    /// 每日夜间整理。
    Nightly,
    /// 每周依赖巡检。
    Weekly,
    /// 空闲心跳自检。
    Idle,
}

impl BoardTemplate {
    /// 全部模板（顺序固定）。
    pub(crate) const ALL: [Self; 3] = [Self::Nightly, Self::Weekly, Self::Idle];

    /// 模板按钮文案。
    pub(crate) const fn label(self) -> LocalizedStr {
        match self {
            Self::Nightly => e2::SCHEDULE_TEMPLATE_NIGHTLY,
            Self::Weekly => e2::SCHEDULE_TEMPLATE_WEEKLY,
            Self::Idle => e2::SCHEDULE_TEMPLATE_IDLE,
        }
    }

    /// 预填内容：名称、节奏类型、取值、触发指令。
    pub(crate) fn prefill(self) -> (LocalizedStr, CadenceKind, &'static str, LocalizedStr) {
        match self {
            Self::Nightly => (
                e2::SCHEDULE_TEMPLATE_NIGHTLY,
                CadenceKind::Cron,
                "0 3 * * *",
                e2::SCHEDULE_TEMPLATE_NIGHTLY_PROMPT,
            ),
            Self::Weekly => (
                e2::SCHEDULE_TEMPLATE_WEEKLY,
                CadenceKind::Cron,
                "0 9 * * 1",
                e2::SCHEDULE_TEMPLATE_WEEKLY_PROMPT,
            ),
            Self::Idle => (
                e2::SCHEDULE_TEMPLATE_IDLE,
                CadenceKind::Heartbeat,
                "1800",
                e2::SCHEDULE_TEMPLATE_IDLE_PROMPT,
            ),
        }
    }
}

/// 看板能力门控（旧端缺能力时禁用入口并给中文原因）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct BoardCaps {
    /// 是否协商了调度能力。
    pub(crate) schedules: bool,
    /// 是否协商了心跳能力。
    pub(crate) heartbeats: bool,
}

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
    /// 编辑已有定义（预填表单）。
    pub(crate) edit: RowCmd,
    /// 打开/关闭新建表单。
    pub(crate) toggle_form: VoidCmd,
    /// 切换节奏类型。
    pub(crate) set_kind: KindCmd,
    /// 提交新建或更新。
    pub(crate) submit: VoidCmd,
    /// 用模板一键预填。
    pub(crate) template: TemplateCmd,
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

/// 看板输入（只读状态集合）。
pub(crate) struct BoardState<'a> {
    /// 定义行。
    pub(crate) rows: &'a [ScheduleSummary],
    /// 当前选中。
    pub(crate) selected: Option<&'a str>,
    /// 错误行。
    pub(crate) error: Option<&'a str>,
    /// 正在编辑的定义（`None` 为新建）。
    pub(crate) editing: Option<&'a str>,
    /// 表单预演（节奏类型 + 未来运行时间）。
    pub(crate) form: Option<(CadenceKind, Vec<String>)>,
    /// 能力门控。
    pub(crate) caps: BoardCaps,
}

pub(crate) fn render(
    state: &BoardState<'_>,
    fields: &BoardFields<'_>,
    handlers: &BoardHandlers,
    palette: &Palette,
) -> AnyElement {
    let (selected, error, editing, caps) = (state.selected, state.error, state.editing, state.caps);
    let rows = state.rows;
    let form = state.form.as_ref();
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
                    .disabled(!caps.schedules)
                    .on_click({
                        let handler = handlers.toggle_form.clone();
                        move |window, cx| handler(window, cx)
                    }),
            ),
    );
    if !caps.schedules {
        column = column.child(warn_line(e2::SCHEDULE_CAPABILITY_MISSING, palette));
    } else if !caps.heartbeats {
        column = column.child(warn_line(e2::SCHEDULE_HEARTBEAT_MISSING, palette));
    }
    if let Some(error) = error {
        column = column.child(warn_line(error, palette));
    }
    if rows.is_empty() {
        column = column.child(
            div()
                .p(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(e2::SCHEDULE_EMPTY),
        );
        column = column.child(render_templates(handlers, palette));
    } else {
        let timed: Vec<&ScheduleSummary> = rows
            .iter()
            .filter(|row| !matches!(row.cadence, ScheduleCadence::Heartbeat { .. }))
            .collect();
        let beats: Vec<&ScheduleSummary> = rows
            .iter()
            .filter(|row| matches!(row.cadence, ScheduleCadence::Heartbeat { .. }))
            .collect();
        let mut list = div().id("schedule-board").flex().flex_col().min_h_0();
        if !timed.is_empty() {
            list = list
                .child(section_header(e2::SCHEDULE_SECTION_TIMED, palette))
                .children(
                    timed
                        .iter()
                        .map(|row| render_row(row, selected, editing, handlers, palette)),
                );
        }
        if !beats.is_empty() {
            list = list
                .child(section_header(e2::SCHEDULE_SECTION_HEARTBEAT, palette))
                .children(
                    beats
                        .iter()
                        .map(|row| render_row(row, selected, editing, handlers, palette)),
                );
        }
        column = column.child(list);
        column = column.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(e2::SCHEDULE_RUN_LOG_UNAVAILABLE),
        );
    }
    if let Some((kind, preview)) = form {
        column = column.child(render_form(
            *kind,
            preview,
            editing.is_some(),
            caps,
            fields,
            handlers,
            palette,
        ));
    }
    column.into_any_element()
}

fn warn_line(text: impl AsRef<str>, palette: &Palette) -> AnyElement {
    let text = text.as_ref();
    div()
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.semantic_danger)
        .child(SharedString::from(text.to_owned()))
        .into_any_element()
}

fn section_header(text: impl AsRef<str>, palette: &Palette) -> AnyElement {
    let text = text.as_ref();
    div()
        .py(px(spacing::SPACE_HALF_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_tertiary)
        .child(SharedString::from(text.to_owned()))
        .into_any_element()
}

fn render_templates(handlers: &BoardHandlers, palette: &Palette) -> AnyElement {
    let mut row = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(palette.surface_raised);
    row = row.child(
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .child(e2::SCHEDULE_TEMPLATE_TITLE),
    );
    let mut buttons = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(spacing::SPACE_1_PX));
    for template in BoardTemplate::ALL {
        buttons = buttons.child(
            Button::new(template.label(), template.label())
                .variant(ButtonVariant::Ghost)
                .on_click({
                    let handler = handlers.template.clone();
                    move |window, cx| handler(template, window, cx)
                }),
        );
    }
    row.child(buttons).into_any_element()
}

fn render_form(
    kind: CadenceKind,
    preview: &[String],
    editing: bool,
    caps: BoardCaps,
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
    if editing {
        form = form.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child(e2::SCHEDULE_UPDATE_HINT),
        );
    }
    let mut kinds = div().flex().flex_row().gap(px(spacing::SPACE_1_PX));
    for option in CadenceKind::ALL {
        let disabled = option == CadenceKind::Heartbeat && !caps.heartbeats;
        kinds = kinds.child(
            Button::new(option.label(), option.label())
                .variant(if option == kind {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                })
                .disabled(disabled)
                .on_click({
                    let set_kind = handlers.set_kind.clone();
                    move |window, cx| set_kind(option, window, cx)
                }),
        );
    }
    form = form
        .child(kinds)
        .child(crate::ui::input_refresh::PlaceholderInput::new(
            fields.name,
            e2::SCHEDULE_NAME_PLACEHOLDER,
            palette,
        ))
        .child(crate::ui::input_refresh::PlaceholderInput::new(
            fields.value,
            e2::SCHEDULE_VALUE_PLACEHOLDER,
            palette,
        ))
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(kind.hint()),
        )
        .child(crate::ui::input_refresh::PlaceholderInput::new(
            fields.agent,
            e2::SCHEDULE_AGENT_PLACEHOLDER,
            palette,
        ))
        .child(crate::ui::input_refresh::PlaceholderInput::new(
            fields.prompt,
            e2::SCHEDULE_PROMPT_PLACEHOLDER,
            palette,
        ));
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
            .disabled(!caps.schedules)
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
