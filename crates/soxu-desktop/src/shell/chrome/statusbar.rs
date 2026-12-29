use super::ChromeActions;
use crate::daemon::{ConnectionState, DaemonStatus, SnapshotCounts};
use crate::i18n::text::shell as copy;
use crate::modals::ModalKind;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing};
use crate::ui::state::WorkbenchAction;
use gpui::{
    Context, Div, IntoElement, ParentElement, Render, SharedString, Stateful, Styled, Window, div,
    prelude::*,
};
use soxu_ui::a11y::A11yExt;
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonSize, ButtonVariant, StatusDot};
use soxu_ui::keynav::ActivationExt;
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
    online_devices: usize,
    magpie_managed: Option<bool>,
}

impl StatusbarView {
    pub(in crate::shell) fn new(actions: ChromeActions) -> Self {
        Self {
            actions,
            state: None,
            online_devices: 0,
            magpie_managed: None,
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

    fn shell_extras(&mut self, cx: &mut Context<Self>) -> (usize, Option<bool>) {
        let Some(shell) = self.actions.shell() else {
            return (self.online_devices, self.magpie_managed);
        };
        let devices = shell
            .read(cx)
            .daemon
            .projection
            .snapshot()
            .map_or(0, |snapshot| {
                snapshot
                    .paired_devices
                    .iter()
                    .filter(|device| device.online && !device.revoked)
                    .count()
            });
        let magpie = shell.read(cx).overlay_host.read(cx).magpie_managed();
        self.online_devices = devices;
        self.magpie_managed = magpie;
        (devices, magpie)
    }
}

fn status_action_item(
    id: &'static str,
    label: SharedString,
    palette: &Palette,
    action: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let hover = palette.interaction_hover;
    let ring = palette.border_focus_ring;
    let label_for_aria = label.clone();
    let debug = id;
    div()
        .id(id)
        .debug_selector(move || debug.to_owned())
        .role(gpui::Role::Button)
        .a11y_button(label_for_aria)
        .tab_index(0)
        .cursor_pointer()
        .flex_none()
        .px(sp(spacing::SPACE_1_PX))
        .rounded(sp(radius::RADIUS_XS_PX))
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(move |style| style.border_color(ring))
        .hover(move |style| style.bg(hover))
        .on_activate(action)
        .child(label)
}

fn route_label(magpie_managed: Option<bool>) -> SharedString {
    let key = match magpie_managed {
        Some(true) => "shell.sidebar.gateway_managed",
        Some(false) => "shell.sidebar.gateway_direct",
        None => "magpie.title",
    };
    SharedString::from(crate::i18n::tr(key))
}

impl Render for StatusbarView {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(_cx.entity_id());
        let (online_devices, magpie_managed) = self.shell_extras(_cx);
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
        let device_label = SharedString::from(crate::i18n::tf(
            "footer.devices",
            &[("count", online_devices.to_string())],
        ));
        let devices = status_action_item(
            "statusbar-devices",
            device_label,
            &palette,
            self.actions
                .control(WorkbenchAction::OpenModal(ModalKind::Pairing)),
        );
        let route = status_action_item(
            "statusbar-route",
            route_label(magpie_managed),
            &palette,
            self.actions
                .control(WorkbenchAction::OpenModal(ModalKind::Inspector)),
        );
        let seq = state.latest_seq.map(|seq| {
            status_action_item(
                "statusbar-seq",
                SharedString::from(copy::event_sequence(seq)),
                &palette,
                self.actions
                    .control(WorkbenchAction::OpenModal(ModalKind::Inspector)),
            )
            .into_any_element()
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
                .child(devices)
                .child(route)
                .children(seq)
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
