//! 待处理分诊面板：按来源/项目分组，一键跳转会话与标为已读。

use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{App, Div, ParentElement, SharedString, Styled, div, px};
use soxu_ui::components::{Badge, BadgeSize, BadgeTone, Button, ButtonSize, ButtonVariant};
use soxu_ui::{TypographyExt, rhythm};

use super::data::{InboxData, InboxFilter, InboxItem, OverlayContext};
use super::{Hooks, empty_line, note_line};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing};
use crate::ui::state::WorkbenchAction;

pub(super) fn render(
    data: &InboxData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
    cx: &App,
) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .p(px(rhythm::MODAL_PAD_PX))
        .min_h_0()
        .min_w_0();
    column = column.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(div().text_title_app(palette, cx).child(e2::INBOX_TITLE))
            .child(
                Badge::new(
                    e2::unread_count(data.unread(context)),
                    if data.unread(context) > 0 {
                        BadgeTone::Warning
                    } else {
                        BadgeTone::Neutral
                    },
                )
                .size(BadgeSize::Compact),
            ),
    );
    let mut filters = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(spacing::SPACE_1_5_PX));
    for filter in InboxFilter::ALL {
        let selected = data.filter == filter;
        let set = hooks.run(move |shell, _, cx| shell.set_inbox_filter(filter, cx));
        filters = filters.child(
            Button::new(
                SharedString::from(format!("inbox-filter:{}", filter.label())),
                filter.label(),
            )
            .variant(if selected {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Ghost
            })
            .size(ButtonSize::Md)
            .on_click(set),
        );
    }
    let all_read = hooks.run(|shell, _, cx| shell.acknowledge_all_inbox(cx));
    column = column.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(rhythm::GAP_CARD_PX))
            .mt(px(rhythm::CARD_PAD_PX))
            .child(filters)
            .child(
                div().flex_shrink_0().child(
                    Button::new("inbox-all-read", e2::INBOX_ALL_READ)
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Md)
                        .disabled(data.unread(context) == 0)
                        .on_click(all_read),
                ),
            ),
    );
    column = column.child(
        div()
            .mt(px(rhythm::GAP_CARD_PX))
            .text_meta_app(palette, cx)
            .child(e2::INBOX_ATTENTION_UNAVAILABLE),
    );
    let visible = data.visible(context);
    if visible.is_empty() {
        return column.child(
            div()
                .mt(px(rhythm::GAP_SECTION_PX))
                .p(px(rhythm::MODAL_PAD_LG_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .border_1()
                .border_color(palette.border_hairline)
                .bg(palette.surface_card)
                .child(empty_line(e2::INBOX_EMPTY, palette)),
        );
    }
    // 先按项目、再按会话分组：同一项目的多条待处理必须归于同一段。
    let mut groups: Vec<String> = Vec::new();
    for item in &visible {
        let group = item
            .project
            .clone()
            .unwrap_or_else(|| e2::INBOX_UNGROUPED.to_owned());
        if !groups.contains(&group) {
            groups.push(group);
        }
    }
    let mut list = div()
        .id("inbox-triage")
        .flex()
        .flex_col()
        .gap(px(rhythm::GAP_CARD_PX))
        .mt(px(rhythm::GAP_SECTION_PX))
        .pt(px(rhythm::GAP_CARD_PX))
        .border_t_1()
        .border_color(palette.border_hairline)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll();
    for group in groups {
        list = list.child(
            div()
                .text_meta_app(palette, cx)
                .child(SharedString::from(group.clone())),
        );
        for item in visible.iter().filter(|item| {
            item.project
                .clone()
                .unwrap_or_else(|| e2::INBOX_UNGROUPED.to_owned())
                == group
        }) {
            list = list.child(render_row(data, item, palette, hooks, cx));
        }
    }
    column.child(list)
}

fn render_row(
    data: &InboxData,
    item: &InboxItem,
    palette: &Palette,
    hooks: &Hooks,
    cx: &App,
) -> Div {
    let actions = hooks.chrome().clone();
    let session_id = item.session_id.clone();
    let row_id = item.key.clone();
    let acknowledge = hooks.run(move |shell, _, cx| shell.acknowledge_inbox(&row_id, cx));
    let acknowledged = data.is_acknowledged(&item.key);
    let selected = data.selected.as_deref() == Some(item.key.as_str());
    div()
        .flex()
        .flex_col()
        .gap(px(rhythm::GAP_INNER_PX))
        .p(px(rhythm::GAP_CARD_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(if selected {
            palette.interaction_selected
        } else {
            palette.surface_card_muted
        })
        .border_1()
        .border_color(palette.border_subtle)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_body_strong_app(palette, cx)
                        .text_color(if acknowledged {
                            palette.text_tertiary
                        } else {
                            palette.text_primary
                        })
                        .child(item.title.clone()),
                )
                .child(Badge::new(
                    if acknowledged { e2::READ } else { e2::UNREAD },
                    if acknowledged {
                        BadgeTone::Neutral
                    } else {
                        BadgeTone::Accent
                    },
                )),
        )
        .child(note_line(
            match &item.project {
                Some(project) => e2::inbox_project_session(project, &session_id),
                None => e2::inbox_session(&session_id),
            },
            palette,
        ))
        .child(Badge::new(item.kind.label(), BadgeTone::Neutral))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_1_PX))
                .child({
                    let actions = actions.clone();
                    Button::new(
                        SharedString::from(format!("inbox-jump:{}", item.key)),
                        e2::INBOX_JUMP,
                    )
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Md)
                    .on_click(move |window, cx| {
                        actions.send(
                            WorkbenchAction::ActivateSession(session_id.clone()),
                            window,
                            cx,
                        );
                    })
                })
                .child(
                    Button::new(
                        SharedString::from(format!("inbox-ack:{}", item.key)),
                        e2::INBOX_MARK_READ,
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Md)
                    .disabled(acknowledged)
                    .on_click(acknowledge),
                ),
        )
}
