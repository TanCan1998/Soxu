//! 手机遥控配对：纯白二维码示意区、6 位动态码倒计时与已授权设备在线管理。

use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{Div, Entity, ParentElement, SharedString, Styled, div, px};
use soxu_protocol::{
    PairedDeviceSummary, PairingCodeSnapshot, PairingOfferPayload, PairingTransportMode,
};
use soxu_ui::Icon;
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonSize, ButtonVariant, ProgressRing};
use soxu_ui::text_input::TextField;

use super::data::{Load, OverlayContext, PairingData};
use super::pairing_lifecycle::displayed_url;
use super::{Hooks, empty_line, note_line};
use crate::modals::PairingModal;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use crate::ui::state::{ToastLevel, WorkbenchAction};
use crate::ui::views::WorkbenchHost;
use soxu_protocol::RpcResultData;

/// 二维码示意矩阵边长（同源矢量图标，非逐像素编码库）。
const QR_MATRIX_PX: f32 = 96.0;

/// 纯白 Quiet Zone（`pages/06` §3.1 要求 ≥ 16px 留白）。
const QR_QUIET_ZONE_PX: f32 = spacing::SPACE_4_PX;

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
    data: &PairingData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(spacing::SPACE_4_PX))
        .min_h_0()
        .child(render_offer(data, context.connected, palette, hooks))
        .child(render_actions(state, field, data, context, palette, hooks))
}

fn render_offer(data: &PairingData, connected: bool, palette: &Palette, hooks: &Hooks) -> Div {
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
            .child(e2::PAIRING_QR_TITLE),
    );
    match &data.offer {
        Load::Idle | Load::Loading => {
            column = column.child(note_line(e2::PAIRING_LOADING, palette));
        }
        Load::Failed(reason) | Load::Localized { text: reason, .. } => {
            column = column.child(
                div()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.semantic_danger)
                    .child(reason.clone()),
            );
        }
        Load::Ready(offer) => {
            column = column
                .child(render_qr_matrix(offer))
                .child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(e2::PAIRING_CODE),
                )
                .child(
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
                )
                .child(render_countdown(
                    offer,
                    data.seconds_left().unwrap_or_default(),
                ))
                .child(note_line(e2::PAIRING_QR_HINT, palette))
                .child(
                    div()
                        .w_full()
                        .p(px(spacing::SPACE_2_PX))
                        .rounded(px(radius::RADIUS_XS_PX))
                        .bg(palette.surface_terminal)
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_code)
                        .child(displayed_url(&offer.code.offer_url)),
                )
                .child(note_line(e2::PAIRING_QR_MATRIX_HINT, palette));
        }
    }
    column.child(
        Button::new("pairing-regenerate", e2::PAIRING_REFRESH)
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Md)
            .disabled(!connected || data.offer.is_loading())
            .on_click(regenerate),
    )
}

/// 纯白高对比扫码区：`#FFFFFF` 底 + `p(16)` Quiet Zone + `rounded(12)`。
///
/// 矩阵图样为同源 Lucide 矢量示意，载荷本身是真实脱敏后的 `#offer=` 地址；
/// 逐像素编码库需另开依赖 PR（`WAVE-E2-DECISION-2` 选项 A）。
fn render_qr_matrix(offer: &PairingOffer) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .p(px(QR_QUIET_ZONE_PX))
        .rounded(px(radius::RADIUS_MD_PX))
        .bg(gpui::white())
        .child(Icon::QrCode.render(QR_MATRIX_PX, gpui::black()))
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(gpui::black())
                .child(e2::PAIRING_OFFER_PAYLOAD),
        )
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(gpui::black())
                .child(displayed_url(&offer.code.offer_url)),
        )
}

fn render_countdown(offer: &PairingOffer, remaining: u64) -> Div {
    let percent = if offer.code.ttl_seconds == 0 {
        0.0
    } else {
        (remaining as f64 / offer.code.ttl_seconds as f64).clamp(0.0, 1.0)
    };
    div().child(
        ProgressRing::new("pairing-countdown", percent * 100.0)
            .diameter(56.0)
            .label(format!("{remaining}s")),
    )
}

fn render_actions(
    state: Option<&PairingModal>,
    field: &Entity<TextField>,
    data: &PairingData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let actions = hooks.chrome().clone();
    let mode = state.map_or(PairingTransportMode::LanDirect, |state| state.mode);
    let pending = state.is_some_and(|state| state.claim_pending);
    let submit_enabled = context.connected && !pending;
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
                        .size(ButtonSize::Md)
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
    column = column.child(crate::ui::input_refresh::PlaceholderInput::new(
        field,
        crate::i18n::text::shell::PAIRING_PLACEHOLDER,
        palette,
    ));
    if let Some(message) = state.and_then(PairingModal::claim_message) {
        column = column.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(if state.is_some_and(|state| state.claim_error.is_some()) {
                    palette.semantic_danger
                } else {
                    palette.text_secondary
                })
                .child(message.to_owned()),
        );
    }
    if let Some(device) = state.and_then(|state| state.claimed_device.as_ref()) {
        column = column.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_success)
                .child(e2::pairing_claimed_device(device)),
        );
    }
    if !pending && !context.connected {
        column = column.child(note_line(e2::PAIRING_CLAIM_OFFLINE_HINT, palette));
    }
    column = column.child(
        div()
            .flex()
            .flex_row()
            .gap(px(spacing::SPACE_2_PX))
            .child({
                let actions = actions.clone();
                Button::new("pairing-submit", e2::PAIRING_SUBMIT)
                    .size(ButtonSize::Md)
                    .disabled(!submit_enabled)
                    .on_click(move |window, cx| {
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
    column = column.child(render_devices(data, context, palette, hooks));
    column
}

fn render_devices(
    data: &PairingData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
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
    if !context.connected {
        block = block.child(note_line(e2::DEVICE_REVOKE_OFFLINE_HINT, palette));
    }
    let mut list = div().id("pairing-devices").flex().flex_col();
    for device in &context.devices {
        list = list.child(render_device_row(device, data, context, palette, hooks));
    }
    block.child(list)
}

fn render_device_row(
    device: &PairedDeviceSummary,
    data: &PairingData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let device_id = device.device_id.clone();
    let revoke =
        hooks.run(move |shell, window, cx| shell.revoke_paired_device(&device_id, window, cx));
    let revoking = data.is_revoking(&device.device_id);
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .min_w_0()
        .py(px(spacing::SPACE_HALF_PX))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .min_w_0()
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
                    .size(ButtonSize::Md)
                    .disabled(device.revoked || !context.connected || revoking)
                    .on_click(revoke),
                ),
        )
        .when(revoking, |row| {
            row.child(note_line(e2::DEVICE_REVOKE_BUSY_HINT, palette))
        })
}

impl super::super::WorkbenchShell {
    /// 认领回包：成功后登记设备、清空输入并刷新快照；回包类型不符按元数据缺失处理。
    pub(in crate::shell) fn settle_claim_pairing(
        &mut self,
        result: &RpcResultData,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if let RpcResultData::PairingClaimed(response) = result {
            let device_id = response.device_id.clone();
            self.state.pairing.claim_settled(Ok(device_id.clone()));
            self.toasts_push_ui(
                ToastLevel::Success,
                e2::pairing_claimed_device_source(device_id.clone()),
                None,
                cx,
            );
            // 设备清单只由快照刷新收敛，不在本地伪造在线状态。
            self.dispatch_workbench(WorkbenchAction::RefreshSnapshot, window, cx);
        } else {
            self.state.pairing.claim_settled_with_source(
                Err(e2::PAIRING_CLAIM_ACK_MISSING.to_owned()),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::PAIRING_CLAIM_ACK_MISSING,
                )),
            );
        }
    }

    /// 吊销回包：只收口同一设备的在途门控。
    pub(in crate::shell) fn settle_pairing_revoke(
        &mut self,
        device_id: Option<&str>,
        cx: &mut gpui::Context<Self>,
    ) {
        self.overlay_host.update(cx, |host, cx| {
            host.pairing_mut().finish_revoke(device_id);
            cx.notify();
        });
    }
}
