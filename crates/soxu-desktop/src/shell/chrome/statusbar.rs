use super::ChromeActions;
use crate::daemon::{ConnectionState, DaemonStatus, SnapshotCounts};
use crate::i18n::text::shell as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::spacing;
use crate::ui::state::WorkbenchAction;
use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonSize, ButtonVariant, StatusDot};
use soxu_ui::sp;

const STATUSBAR_FONT_PX: f32 = 11.5;

#[derive(PartialEq)]
pub(in crate::shell) struct StatusbarState {
    state: ConnectionState,
    message: String,
    counts: SnapshotCounts,
    requests: usize,
    latest_seq: Option<u64>,
    palette: Palette,
}

impl StatusbarState {
    pub(in crate::shell) fn new(
        status: &DaemonStatus,
        i18n: &crate::i18n::I18n,
        requests: usize,
        palette: Palette,
    ) -> Self {
        Self {
            state: status.state.clone(),
            message: status.status_text(i18n),
            counts: status.counts,
            requests,
            latest_seq: status.latest_seq,
            palette,
        }
    }
}

pub(in crate::shell) struct StatusbarView {
    actions: ChromeActions,
    state: Option<StatusbarState>,
}

impl StatusbarView {
    pub(in crate::shell) fn new(actions: ChromeActions) -> Self {
        Self {
            actions,
            state: None,
        }
    }

    #[cfg(test)]
    pub(in crate::shell) fn displayed_palette(&self) -> Option<Palette> {
        self.state.as_ref().map(|state| state.palette)
    }

    #[cfg(test)]
    pub(in crate::shell) fn displayed_message(&self) -> Option<&str> {
        self.state.as_ref().map(|state| state.message.as_str())
    }

    pub(in crate::shell) fn sync(&mut self, state: StatusbarState, cx: &mut Context<Self>) {
        if self.state.as_ref() != Some(&state) {
            self.state = Some(state);
            cx.notify();
        }
    }
}

impl Render for StatusbarView {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(_cx.entity_id());
        let Some(state) = self.state.as_ref() else {
            return div();
        };
        let palette = state.palette;
        let tone = match state.state {
            ConnectionState::Offline => BadgeTone::Danger,
            ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => BadgeTone::Accent,
            ConnectionState::Online => BadgeTone::Success,
            ConnectionState::NeedsPairing => BadgeTone::Warning,
        };
        let online = matches!(state.state, ConnectionState::Online);
        let connection = div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(sp(spacing::SPACE_2_PX))
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "statusbar-refresh".into())
                    .child(
                        Button::new("statusbar-refresh", copy::REFRESH)
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(self.actions.control(WorkbenchAction::RefreshSnapshot)),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .child(StatusDot::new(tone, state.message.clone())),
            )
            .when(!online, |bar| {
                bar.child(
                    Button::new("statusbar-reconnect", copy::RECONNECT)
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(self.actions.control(WorkbenchAction::ReconnectDaemon)),
                )
            });
        let stats =
            div()
                .flex()
                .items_center()
                .min_w_0()
                .gap(sp(spacing::SPACE_4_PX))
                .text_size(sp(STATUSBAR_FONT_PX))
                .font_features(gpui::FontFeatures(std::sync::Arc::new(vec![(
                    "tnum".to_owned(),
                    1,
                )])))
                .text_color(palette.text_secondary)
                .when(!online, |row| {
                    row.child(
                        div()
                            .debug_selector(|| "statusbar-counts".into())
                            .min_w_0()
                            .truncate()
                            .child(copy::status_counts(state.counts)),
                    )
                })
                .when_some(state.latest_seq, |bar, seq| {
                    bar.child(div().flex_none().child(copy::event_sequence(seq)))
                })
                .children((state.requests > 0).then(|| {
                    Badge::new(copy::pending_requests(state.requests), BadgeTone::Neutral)
                }));
        div()
            .flex()
            .items_center()
            .justify_between()
            .size_full()
            .overflow_hidden()
            .gap(sp(spacing::SPACE_4_PX))
            .px(sp(spacing::SPACE_3_PX))
            .bg(palette.surface_sidebar)
            .border_t_1()
            .border_color(palette.border_hairline)
            .child(connection)
            .child(stats)
    }
}
