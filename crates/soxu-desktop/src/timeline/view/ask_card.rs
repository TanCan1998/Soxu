//! 结构化提问卡渲染：进度头、选项网格、数字快选与自定义补充。

use gpui::prelude::*;
use gpui::{Div, Hsla, KeyDownEvent, SharedString, Window, div, px};
use soxu_protocol::PendingUserInputAnswerItem;
use soxu_ui::a11y::A11yExt;
use soxu_ui::assets::Icon;
use soxu_ui::components::Collapsible;
use soxu_ui::measure::PrepaintMeasure;

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::gate::AskQuestion;
use crate::timeline::model::{AskTarget, TimelineRow};
use crate::timeline::text;

use super::TimelineView;
use super::widgets::{activate, card_button, tab_focus};

impl TimelineView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ask_card(
        &mut self,
        window: &mut Window,
        row: &TimelineRow,
        expanded: bool,
        target: &AskTarget,
        accent: &Hsla,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let card_heights = self.pending_card_heights.clone();
        if let Some(submitted_at) = &target.submitted_at {
            let options = target
                .questions
                .first()
                .map_or(0, |question| question.options.len());
            let start_height = crate::timeline::model::estimate_height_px(
                crate::timeline::model::TimelineRowKind::AskQuestion,
                true,
                options,
            );
            return self.ask_audit_row(
                window,
                row,
                &target.request_id,
                submitted_at,
                *accent,
                palette,
                start_height,
                cx,
            );
        }

        let mut ui = self
            .ask_ui
            .entry(target.request_id.clone())
            .or_default()
            .clone();
        if target.questions.is_empty() {
            ui.current = 0;
        } else {
            ui.current = ui.current.min(target.questions.len() - 1);
        }
        let row_id = row.id;
        let head_key = format!("ask-head:{}", target.request_id);
        let head_focus = self.focus_for(&head_key, cx);
        let head_tracked = tab_focus(&head_focus, 0, true);
        let header = div()
            .id(("ask-head", row_id as usize))
            .a11y_button(row.title.clone())
            .aria_expanded(expanded)
            .track_focus(&head_tracked)
            .focus_visible(|style| style.border_1().border_color(palette.border_focus_ring))
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(crate::timeline::model::TOOL_CARD_FOLDED_HEIGHT_PX))
            .cursor_pointer()
            .hover(|style| style.bg(palette.interaction_hover))
            .child(Icon::MessageSquare.render(14.0, *accent).flex_none())
            .child(row.title.clone());
        let header = activate(header, cx, move |this, _, cx| {
            this.toggle_row(row_id);
            cx.notify();
        });
        let state = self.collapsible_for(row_id, expanded, cx);
        let mut details = div().flex().flex_col().w_full();
        let Some(question) = target.questions.get(ui.current).cloned() else {
            let collapsible = Collapsible::new(
                ("ask-collapsible", row_id as usize),
                row.title.clone(),
                &state,
            )
            .open(expanded)
            .headerless()
            .content(details.child(text::ASK_EMPTY));
            return div()
                .flex()
                .flex_col()
                .w_full()
                .bg(palette.surface_card)
                .rounded(px(radius::RADIUS_MD_PX))
                .border_1()
                .border_color(*accent)
                .px(px(spacing::SPACE_3_PX))
                .py(px(spacing::SPACE_2_PX))
                .child(header)
                .child(collapsible);
        };
        details = details
            .child(
                div()
                    .mt(px(spacing::SPACE_1_PX))
                    .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
                    .text_color(palette.text_tertiary)
                    .child(text::ask_progress(
                        ui.current,
                        target.questions.len(),
                        &question.prompt,
                    )),
            )
            .child(
                div()
                    .mt(px(spacing::SPACE_1_PX))
                    .text_size(px(crate::timeline::geometry::TEXT_BODY_SM_PX))
                    .text_color(palette.text_primary)
                    .child(question.prompt.clone()),
            );

        if let Some(error) = &ui.error {
            details = details.child(
                div()
                    .mt(px(spacing::SPACE_1_PX))
                    .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
                    .text_color(palette.semantic_danger)
                    .child(error.clone()),
            );
        }

        let selected = ui
            .selections
            .get(&question.question_id)
            .cloned()
            .unwrap_or_default();
        let mut options = div()
            .mt(px(spacing::SPACE_2_PX))
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_1_PX));
        for (index, option) in question.options.iter().enumerate() {
            let key = format!(
                "ask-option:{}:{}:{index}",
                target.request_id, question.question_id
            );
            let focus = self.focus_for(&key, cx);
            let is_selected = selected.contains(&option.option_id);
            let request_id = target.request_id.clone();
            let question_id = question.question_id.clone();
            let option_id = option.option_id.clone();
            let multi = question.multi_select;
            let disabled = ui.pending;
            let shortcut_options = question
                .options
                .iter()
                .map(|option| option.option_id.clone())
                .collect::<Vec<_>>();
            let shortcut_request_id = request_id.clone();
            let shortcut_question_id = question.question_id.clone();
            let option_selector = format!("ask-option:{request_id}:{index}");
            let option_focus = tab_focus(&focus, index as isize, !disabled);
            let row_element = div()
                .id(SharedString::from(format!("ask-option-{row_id}-{index}")))
                .debug_selector(move || option_selector.clone())
                .role(gpui::Role::ListBoxOption)
                .aria_selected(is_selected)
                .a11y_disabled(disabled)
                .track_focus(&option_focus)
                .focus_visible(|style| style.border_color(palette.border_focus_ring))
                .flex()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .min_h(px(crate::timeline::model::ASK_OPTION_HEIGHT_PX))
                .px(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .border_1()
                .border_color(if is_selected {
                    palette.semantic_accent
                } else {
                    palette.border_subtle
                })
                .bg(if is_selected {
                    palette.interaction_selected
                } else {
                    palette.surface_raised
                })
                .text_size(px(12.0))
                .text_color(palette.text_primary)
                .aria_label(text::ask_option_label(index, &option.label))
                .cursor(if disabled {
                    gpui::CursorStyle::Arrow
                } else {
                    gpui::CursorStyle::PointingHand
                })
                .when(!disabled, |element| {
                    element
                        .hover(|style| style.bg(palette.interaction_hover))
                        .active(|style| style.bg(palette.interaction_pressed))
                })
                .child(
                    div()
                        .w(px(spacing::SPACE_4_PX))
                        .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(
                            AskQuestion::digit_shortcut(index)
                                .map_or_else(String::new, |digit| digit.to_string()),
                        ),
                )
                .child(div().flex_none().child(Icon::Check.render(
                    12.0,
                    if is_selected {
                        palette.semantic_accent
                    } else {
                        palette.text_tertiary
                    },
                )))
                .child(div().flex_1().min_w_0().child(option.label.clone()))
                .when(option.recommended, |element| {
                    element.child(
                        div()
                            .text_size(px(crate::timeline::geometry::TEXT_MICRO_PX))
                            .text_color(palette.semantic_success)
                            .child(text::ASK_RECOMMENDED),
                    )
                });
            options = options.child(if disabled {
                row_element
            } else {
                let row_element = activate(row_element, cx, move |this, _, cx| {
                    this.ask_selection(&request_id, &question_id, &option_id, multi);
                    if let Some(state) = this.ask_ui.get_mut(&request_id) {
                        state.error = None;
                        state.error_source = None;
                    }
                    cx.notify();
                });
                row_element.on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                    let Some(index) = event
                        .keystroke
                        .key
                        .chars()
                        .next()
                        .and_then(|digit| digit.to_digit(10))
                        .filter(|digit| (1..=9).contains(digit))
                        .map(|digit| digit as usize - 1)
                    else {
                        return;
                    };
                    let Some(option_id) = shortcut_options.get(index) else {
                        return;
                    };
                    if this
                        .ask_ui
                        .get(&shortcut_request_id)
                        .is_some_and(|state| state.pending)
                    {
                        return;
                    }
                    this.ask_selection(
                        &shortcut_request_id,
                        &shortcut_question_id,
                        option_id,
                        multi,
                    );
                    if let Some(state) = this.ask_ui.get_mut(&shortcut_request_id) {
                        state.error = None;
                        state.error_source = None;
                    }
                    cx.notify();
                    cx.stop_propagation();
                }))
            });
        }
        details = details.child(options);

        let custom_key = format!("ask-custom:{}:{}", target.request_id, question.question_id);
        let custom_field = self.text_field_for(&custom_key, text::ASK_OTHER_PLACEHOLDER, cx);
        details = details.child(
            div()
                .mt(px(spacing::SPACE_2_PX))
                .px(px(spacing::SPACE_2_PX))
                .py(px(spacing::SPACE_1_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .border_1()
                .border_color(palette.border_strong)
                .bg(palette.surface_canvas)
                .child(crate::ui::input_refresh::PlaceholderInput::new(
                    &custom_field,
                    text::ASK_OTHER_PLACEHOLDER,
                    palette,
                )),
        );

        let mut nav = div()
            .mt(px(spacing::SPACE_2_PX))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(spacing::SPACE_2_PX));
        let previous_key = format!("ask-previous:{}", target.request_id);
        let previous_focus = self.focus_for(&previous_key, cx);
        let previous_enabled = ui.current > 0 && !ui.pending;
        let previous = card_button(
            ("ask-previous", row_id as usize),
            text::ASK_PREV,
            previous_enabled,
            false,
            false,
            0,
            &previous_focus,
            palette,
        );
        let request_id = target.request_id.clone();
        nav = nav.child(if previous_enabled {
            activate(previous, cx, move |this, _, cx| {
                if this
                    .ask_ui
                    .get(&request_id)
                    .is_some_and(|state| state.pending || state.current == 0)
                {
                    return;
                }
                if let Some(state) = this.ask_ui.get_mut(&request_id) {
                    state.current = state.current.saturating_sub(1);
                    state.error = None;
                    state.error_source = None;
                    cx.notify();
                }
            })
        } else {
            previous
        });

        if ui.current + 1 < target.questions.len() {
            let next_key = format!("ask-next:{}", target.request_id);
            let next_focus = self.focus_for(&next_key, cx);
            let next_enabled = !ui.pending;
            let next = card_button(
                ("ask-next", row_id as usize),
                text::ASK_NEXT,
                next_enabled,
                true,
                false,
                1,
                &next_focus,
                palette,
            );
            let request_id = target.request_id.clone();
            let max = target.questions.len().saturating_sub(1);
            nav = nav.child(if next_enabled {
                activate(next, cx, move |this, _, cx| {
                    if this
                        .ask_ui
                        .get(&request_id)
                        .is_some_and(|state| state.pending || state.current >= max)
                    {
                        return;
                    }
                    if let Some(state) = this.ask_ui.get_mut(&request_id) {
                        state.current = (state.current + 1).min(max);
                        state.error = None;
                        state.error_source = None;
                        cx.notify();
                    }
                })
            } else {
                next
            });
        }

        let submit_key = format!("ask-submit:{}", target.request_id);
        let submit_focus = self.focus_for(&submit_key, cx);
        let submit_enabled = !ui.pending;
        let submit_selector = target.request_id.clone();
        let submit = card_button(
            ("ask-submit", row_id as usize),
            if ui.pending {
                text::ASK_SUBMIT_PENDING
            } else {
                text::ASK_SUBMIT
            },
            submit_enabled,
            true,
            false,
            2,
            &submit_focus,
            palette,
        )
        .debug_selector(move || format!("ask-submit:{submit_selector}"));
        let request_id = target.request_id.clone();
        let questions = target.questions.clone();
        nav = nav.child(if submit_enabled {
            activate(submit, cx, move |this, _, cx| {
                if this
                    .ask_ui
                    .get(&request_id)
                    .is_some_and(|state| state.pending)
                {
                    return;
                }
                let fields = questions
                    .iter()
                    .map(|question| {
                        this.text_field_for(
                            &format!("ask-custom:{request_id}:{}", question.question_id),
                            text::ASK_OTHER_PLACEHOLDER,
                            cx,
                        )
                    })
                    .collect::<Vec<_>>();
                let state = this.ask_ui.get(&request_id).cloned().unwrap_or_default();
                let mut answers = Vec::with_capacity(questions.len());
                for (index, question) in questions.iter().enumerate() {
                    let selected_option_ids = state
                        .selections
                        .get(&question.question_id)
                        .map(|selected| selected.iter().cloned().collect::<Vec<_>>())
                        .unwrap_or_default();
                    let custom_note = fields
                        .get(index)
                        .map(|field| field.read(cx).text().trim().to_owned())
                        .filter(|note| !note.is_empty());
                    if selected_option_ids.is_empty() && custom_note.is_none() {
                        let state = this.ask_ui.entry(request_id.clone()).or_default();
                        let source =
                            crate::i18n::LocalizedSource::from_localized(text::ASK_ANSWER_REQUIRED);
                        state.error = Some(source.render());
                        state.error_source = Some(source);
                        cx.notify();
                        return;
                    }
                    answers.push(PendingUserInputAnswerItem {
                        question_id: question.question_id.clone(),
                        selected_option_ids,
                        custom_note,
                    });
                }
                let state = this.ask_ui.entry(request_id.clone()).or_default();
                state.pending = true;
                state.error = None;
                state.error_source = None;
                cx.emit(super::TimelineEvent::SubmitAsk {
                    request_id: request_id.clone(),
                    answers,
                });
                cx.notify();
            })
        } else {
            submit
        });

        let collapsible = Collapsible::new(
            ("ask-collapsible", row_id as usize),
            row.title.clone(),
            &state,
        )
        .open(expanded)
        .headerless()
        .content(details.child(nav));
        div()
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .bg(palette.surface_card)
            .rounded(px(radius::RADIUS_MD_PX))
            .border_1()
            .border_color(*accent)
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_2_PX))
            .child(header)
            .child(collapsible)
            .child(PrepaintMeasure::new(move |bounds, _, _| {
                card_heights
                    .borrow_mut()
                    .insert(row_id, bounds.size.height.as_f32());
            }))
    }
}
