//! 手机遥控配对：二维码位、6 位动态码倒计时与已授权设备在线管理。

use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{Div, Entity, ParentElement, SharedString, Styled, div, px};
use soxu_protocol::{
    PairedDeviceSummary, PairingCodeSnapshot, PairingOfferPayload, PairingTransportMode,
};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant, ProgressRing};
use soxu_ui::text_input::TextField;

use super::data::{Load, OverlayContext};
use super::inspector::mask_private_ipv4;
use super::{Hooks, empty_line, note_line};
use crate::modals::PairingModal;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 一次成功下发的配对载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell) struct PairingOffer {
    /// 一次性扫码载荷。
    pub(super) offer: PairingOfferPayload,
    /// 6 位动态码。
    pub(super) code: PairingCodeSnapshot,
}

pub(super) fn render(
    state: Option<&PairingModal>,
    field: &Entity<TextField>,
    offer: &Load<PairingOffer>,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let mut row = div()
        .flex()
        .flex_row()
        .gap(px(spacing::SPACE_4_PX))
        .min_h_0();
    row = row.child(render_code(offer, palette, hooks));
    row = row.child(render_actions(state, field, context, palette, hooks));
    row
}

fn render_code(offer: &Load<PairingOffer>, palette: &Palette, hooks: &Hooks) -> Div {
    let regenerate = hooks.run(|shell, _, cx| shell.refresh_pairing_offer(cx));
    let mut column = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .w(gpui::relative(0.4))
        .flex_none()
        .p(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_MD_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
    column = column.child(
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .child(e2::PAIRING_CODE),
    );
    match offer {
        Load::Idle | Load::Loading => {
            column = column.child(note_line(e2::PAIRING_LOADING, palette));
        }
        Load::Failed(reason) => {
            column = column.child(
                div()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.semantic_danger)
                    .child(reason.clone()),
            );
        }
        Load::Ready(offer) => {
            column = column.child(
                div()
                    .text_size(px(typography::TEXT_DISPLAY_PX))
                    .text_color(palette.text_primary)
                    .child(
                        offer
                            .code
                            .six_digit_code
                            .chars()
                            .map(|digit| digit.to_string())
                            .collect::<Vec<_>>()
                            .join(" "),
                    ),
            );
            let remaining = (offer.code.expires_at - chrono::Utc::now())
                .num_seconds()
                .max(0);
            let percent = if offer.code.ttl_seconds == 0 {
                0.0
            } else {
                (remaining as f64 / offer.code.ttl_seconds as f64).clamp(0.0, 1.0)
            };
            column = column.child(
                ProgressRing::new("pairing-countdown", percent * 100.0)
                    .diameter(56.0)
                    .label(format!("{remaining}s")),
            );
            column = column.child(
                div()
                    .w_full()
                    .p(px(spacing::SPACE_2_PX))
                    .rounded(px(radius::RADIUS_XS_PX))
                    .bg(palette.surface_terminal)
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_code)
                    .child(mask_private_ipv4(&offer.code.offer_url)),
            );
            column = column.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(e2::PAIRING_QR_HINT),
            );
        }
    }
    column.child(
        Button::new("pairing-regenerate", e2::PAIRING_REFRESH)
            .variant(ButtonVariant::Ghost)
            .on_click(regenerate),
    )
}

fn render_actions(
    state: Option<&PairingModal>,
    field: &Entity<TextField>,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let actions = hooks.chrome().clone();
    let mode = state.map_or(PairingTransportMode::LanDirect, |state| state.mode);
    let mut column = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(spacing::SPACE_2_PX));
    column = column.child(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(spacing::SPACE_1_PX))
            .children(
                [
                    (PairingTransportMode::LanDirect, e2::PAIRING_LAN),
                    (PairingTransportMode::EncryptedRelay, e2::PAIRING_RELAY),
                ]
                .map(|(mode_value, label)| {
                    let actions = actions.clone();
                    Button::new(label, label)
                        .variant(if mode == mode_value {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .on_click(move |window, cx| {
                            actions.send(WorkbenchAction::SetPairingMode(mode_value), window, cx)
                        })
                }),
            ),
    );
    column = column.child(note_line(
        if mode == PairingTransportMode::LanDirect {
            e2::PAIRING_LAN_HINT
        } else {
            e2::PAIRING_RELAY_HINT
        },
        palette,
    ));
    column = column.child(field.clone());
    if let Some(error) = state.and_then(|state| state.error) {
        column = column.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_danger)
                .child(error.message()),
        );
    }
    column = column.child(
        div()
            .flex()
            .flex_row()
            .gap(px(spacing::SPACE_2_PX))
            .child({
                let actions = actions.clone();
                Button::new("pairing-submit", e2::PAIRING_SUBMIT).on_click(move |window, cx| {
                    actions.send(WorkbenchAction::PairingSubmit, window, cx)
                })
            })
            .child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(e2::PAIRING_INPUT_HINT),
            ),
    );
    column = column.child(render_devices(context, palette, hooks));
    column
}

fn render_devices(context: &OverlayContext, palette: &Palette, hooks: &Hooks) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
    let online = context
        .devices
        .iter()
        .filter(|device| device.online)
        .count();
    block = block.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_secondary)
            .child(e2::paired_device_count(context.devices.len(), online)),
    );
    if context.devices.is_empty() {
        return block.child(empty_line(e2::DEVICES_EMPTY, palette));
    }
    let mut list = div().id("pairing-devices").flex().flex_col();
    for device in &context.devices {
        list = list.child(render_device_row(device, palette, hooks));
    }
    block.child(list)
}

fn render_device_row(device: &PairedDeviceSummary, palette: &Palette, hooks: &Hooks) -> Div {
    let device_id = device.device_id.clone();
    let revoke =
        hooks.run(move |shell, window, cx| shell.revoke_paired_device(&device_id, window, cx));
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .min_w_0()
        .py(px(spacing::SPACE_HALF_PX))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(if device.revoked {
                    palette.text_tertiary
                } else {
                    palette.text_primary
                })
                .child(SharedString::from(format!(
                    "{} · {}",
                    device.device_name, device.platform
                ))),
        )
        .child(Badge::new(
            if device.revoked {
                e2::DEVICE_REVOKED
            } else if device.online {
                e2::ONLINE
            } else {
                e2::OFFLINE
            },
            if device.revoked {
                BadgeTone::Neutral
            } else if device.online {
                BadgeTone::Success
            } else {
                BadgeTone::Warning
            },
        ))
        .child(
            Button::new(
                SharedString::from(format!("pairing-revoke:{}", device.device_id)),
                e2::DEVICE_REVOKE,
            )
            .variant(ButtonVariant::Ghost)
            .disabled(device.revoked)
            .on_click(revoke),
        )
}
