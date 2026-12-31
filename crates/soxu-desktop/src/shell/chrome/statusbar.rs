use super::ChromeActions;
use crate::daemon::{ConnectionState, DaemonStatus, SnapshotCounts};
use crate::i18n::text::shell as copy;
use crate::modals::ModalKind;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing};
use crate::ui::state::WorkbenchAction;
use gpui::{
    Context, Div, FocusHandle, IntoElement, ParentElement, Render, SharedString, Stateful, Styled,
    Window, div, prelude::*, px,
};
use soxu_ui::a11y::A11yExt;
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonSize, ButtonVariant, TooltipExt};
use soxu_ui::keynav::ActivationExt;
use soxu_ui::{TypographyExt, rhythm, sp};

#[derive(PartialEq)]
pub(in crate::shell) struct StatusbarState {
    state: ConnectionState,
    message: String,
    reason: Option<String>,
    counts: SnapshotCounts,
    requests: usize,
    latest_seq: Option<u64>,
    palette: Palette,
    online_devices: usize,
    magpie_managed: Option<bool>,
}

impl StatusbarState {
    pub(in crate::shell) fn new(
        status: &DaemonStatus,
        i18n: &crate::i18n::I18n,
        requests: usize,
        palette: Palette,
        online_devices: usize,
        magpie_managed: Option<bool>,
    ) -> Self {
        Self {
            state: status.state.clone(),
            message: status.status_text(i18n),
            reason: if matches!(status.state, ConnectionState::Online) {
                None
            } else {
                status.last_error.clone()
            },
            counts: status.counts,
            requests,
            latest_seq: status.latest_seq,
            palette,
            online_devices,
            magpie_managed,
        }
    }
}

pub(in crate::shell) struct StatusbarView {
    actions: ChromeActions,
    state: Option<StatusbarState>,
    devices_focus: FocusHandle,
    route_focus: FocusHandle,
    seq_focus: FocusHandle,
}

impl StatusbarView {
    pub(in crate::shell) fn new(actions: ChromeActions, cx: &mut Context<Self>) -> Self {
        let tab_stop = || cx.focus_handle().tab_stop(true).tab_index(0);
        Self {
            actions,
            state: None,
            devices_focus: tab_stop(),
            route_focus: tab_stop(),
            seq_focus: tab_stop(),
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

    #[cfg(test)]
    pub(in crate::shell) fn displayed_reason(&self) -> Option<&str> {
        self.state.as_ref()?.reason.as_deref()
    }

    #[cfg(test)]
    pub(in crate::shell) fn displayed_extras(&self) -> Option<(usize, Option<bool>)> {
        self.state
            .as_ref()
            .map(|state| (state.online_devices, state.magpie_managed))
    }

    #[cfg(test)]
    pub(in crate::shell) fn devices_focus(&self) -> FocusHandle {
        self.devices_focus.clone()
    }

    #[cfg(test)]
    pub(in crate::shell) fn route_focus(&self) -> FocusHandle {
        self.route_focus.clone()
    }

    pub(in crate::shell) fn sync(&mut self, state: StatusbarState, cx: &mut Context<Self>) {
        if self.state.as_ref() != Some(&state) {
            self.state = Some(state);
            cx.notify();
        }
    }
}

fn status_action_item(
    id: &'static str,
    label: SharedString,
    palette: &Palette,
    focus: &FocusHandle,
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
        .track_focus(focus)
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
        let Some(state) = self.state.as_ref() else {
            return div();
        };
        let online_devices = state.online_devices;
        let magpie_managed = state.magpie_managed;
        let palette = state.palette;
        let tone = match state.state {
            ConnectionState::Offline => palette.semantic_danger,
            ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => {
                palette.semantic_accent
            }
            ConnectionState::Online => palette.semantic_success,
            ConnectionState::NeedsPairing => palette.semantic_warning,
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
                div().min_w_0().overflow_hidden().child(
                    div()
                        .id(SharedString::from(format!("status-dot-{}", state.message)))
                        .flex()
                        .items_center()
                        .gap(px(rhythm::GAP_TIGHT_PX))
                        .child(div().size(px(6.0)).flex_none().rounded_full().bg(tone))
                        .child(div().min_w_0().truncate().child(state.message.clone())),
                ),
            )
            .when(!online, |bar| {
                bar.child(
                    div()
                        .flex_none()
                        .debug_selector(|| "statusbar-reconnect".into())
                        .child(
                            Button::new("statusbar-reconnect", copy::RECONNECT)
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(self.actions.control(WorkbenchAction::ReconnectDaemon)),
                        ),
                )
                .children(state.reason.as_ref().map(|reason| {
                    let selector = format!("statusbar-daemon-reason:{reason}");
                    div()
                        .id("statusbar-daemon-reason")
                        .debug_selector(move || selector)
                        .min_w_0()
                        .truncate()
                        .text_meta_app(&palette, _cx)
                        .with_tooltip(reason.clone())
                        .child(reason.clone())
                }))
            });
        let device_label = SharedString::from(crate::i18n::tf(
            "footer.devices",
            &[("count", online_devices.to_string())],
        ));
        let devices = status_action_item(
            "statusbar-devices",
            device_label,
            &palette,
            &self.devices_focus,
            self.actions
                .control(WorkbenchAction::OpenModal(ModalKind::Pairing)),
        );
        let route = status_action_item(
            "statusbar-route",
            route_label(magpie_managed),
            &palette,
            &self.route_focus,
            self.actions
                .control(WorkbenchAction::OpenModal(ModalKind::Inspector)),
        );
        let seq = state.latest_seq.map(|seq| {
            status_action_item(
                "statusbar-seq",
                SharedString::from(copy::event_sequence(seq)),
                &palette,
                &self.seq_focus,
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
                .gap(px(rhythm::GAP_CARD_PX))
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
            .gap(px(rhythm::GAP_CARD_PX))
            .text_meta_app(&palette, _cx)
            .font_features(gpui::FontFeatures(std::sync::Arc::new(vec![(
                "tnum".to_owned(),
                1,
            )])))
            .px(sp(spacing::SPACE_3_PX))
            .bg(palette.surface_sidebar)
            .border_t_1()
            .border_color(palette.border_hairline)
            .child(connection)
            .child(stats)
    }
}
