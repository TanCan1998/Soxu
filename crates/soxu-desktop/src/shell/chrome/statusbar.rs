use super::ChromeActions;
use crate::daemon::{ConnectionState, DaemonStatus, SnapshotCounts};
use crate::i18n::text::shell as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{spacing, typography};
use crate::ui::state::WorkbenchAction;
use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant, StatusDot};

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
        let counts = state.counts;
        div()
            .flex()
            .items_center()
            .size_full()
            .overflow_hidden()
            .gap(px(spacing::SPACE_3_PX))
            .px(px(spacing::SPACE_3_PX))
            .bg(palette.surface_sidebar)
            .border_t_1()
            .border_color(palette.border_hairline)
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "statusbar-refresh".into())
                    .child(
                        Button::new("statusbar-refresh", copy::REFRESH)
                            .variant(ButtonVariant::Ghost)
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
                        .on_click(self.actions.control(WorkbenchAction::ReconnectDaemon)),
                )
            })
            // 在线与离线都必须显示真实计数：离线只是连接断开，不是没有数据。
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_secondary)
                    .child(copy::status_counts(counts)),
            )
            .when_some(state.latest_seq, |bar, seq| {
                bar.child(
                    div()
                        .flex_none()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(copy::event_sequence(seq)),
                )
            })
            .child(Badge::new(
                copy::pending_requests(state.requests),
                BadgeTone::Neutral,
            ))
    }
}
