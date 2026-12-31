//! 手机遥控配对：纯白二维码示意区、6 位动态码倒计时与已授权设备在线管理。

use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{
    App, Div, Entity, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, px,
};
use soxu_protocol::{
    PairedDeviceSummary, PairingCodeSnapshot, PairingOfferPayload, PairingTransportMode,
};
use soxu_ui::components::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, ProgressRing, Segmented,
};
use soxu_ui::text_input::TextField;
use soxu_ui::{Icon, TypographyExt, rhythm};

use super::data::{Load, OverlayContext, PairingData};
use super::pairing_lifecycle::displayed_url;
use super::{Hooks, note_line};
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
    div().min_h_0().child(PairingLayout {
        offer: render_offer(data, context.connected, palette, hooks),
        actions: render_actions(state, field, data, context, palette, hooks),
    })
}

/// 宽视口双栏，窄视口改为纵向滚动，避免固定分段栏和扫码卡互相挤压。
#[derive(gpui::IntoElement)]
struct PairingLayout {
    offer: Div,
    actions: Div,
}

impl RenderOnce for PairingLayout {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        let narrow = viewport.width
            < px(crate::modals::ModalKind::Pairing.width_px() + rhythm::MODAL_PAD_LG_PX * 2.0);
        let reserved = rhythm::BAR_HEIGHT_PX + rhythm::MODAL_PAD_LG_PX * 2.0 + rhythm::GAP_GROUP_PX;
        div()
            .id("pairing-scroll")
            .min_h_0()
            .min_w_0()
            .max_h((viewport.height - px(reserved)).max(px(0.0)))
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .items_start()
                    .min_w_0()
                    .gap(px(rhythm::GAP_SECTION_PX))
                    .when(narrow, |body| body.flex_col())
                    .when(!narrow, |body| body.flex_row())
                    .child(
                        div()
                            .flex_none()
                            .min_w_0()
                            .when(narrow, |column| column.w_full())
                            .when(!narrow, |column| column.w(gpui::relative(0.4)))
                            .child(self.offer),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(narrow, |column| column.w_full())
                            .child(self.actions),
                    ),
            )
    }
}

fn render_offer(data: &PairingData, connected: bool, palette: &Palette, hooks: &Hooks) -> Div {
    let regenerate = hooks.run(|shell, _, cx| shell.refresh_pairing_offer(cx));
    let mut column = div()
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .min_w_0()
        .gap(px(rhythm::CARD_PAD_PX))
        .p(px(rhythm::CARD_PAD_PX))
        .rounded(px(radius::RADIUS_MD_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
    column = column.child(div().text_meta_default(palette).child(e2::PAIRING_QR_TITLE));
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
            let digits: Vec<_> = offer.code.six_digit_code.chars().collect();
            let code = digits
                .chunks(3)
                .map(|part| part.iter().collect::<String>())
                .collect::<Vec<_>>()
                .join(" ");
            column = column
                .child(render_qr_matrix(offer))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(rhythm::GAP_INNER_PX))
                        .child(div().text_meta_default(palette).child(e2::PAIRING_CODE))
                        .child(
                            div()
                                .font_family(typography::FONT_MONO)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(typography::TEXT_DISPLAY_PX))
                                .text_color(palette.text_primary)
                                .child(code),
                        )
                        .child(render_countdown(
                            offer,
                            data.seconds_left().unwrap_or_default(),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .min_w_0()
                        .gap(px(rhythm::GAP_INNER_PX))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .p(px(rhythm::GAP_INNER_PX))
                                .rounded(px(radius::RADIUS_XS_PX))
                                .bg(palette.surface_inset)
                                .font_family(typography::FONT_MONO)
                                .text_size(px(typography::TEXT_CODE_PX))
                                .text_color(palette.text_code)
                                .child(displayed_url(&offer.code.offer_url)),
                        )
                        .child(div().text_meta_default(palette).child(e2::PAIRING_QR_HINT))
                        .child(
                            div()
                                .text_meta_default(palette)
                                .child(e2::PAIRING_QR_MATRIX_HINT),
                        ),
                );
        }
    }
    column.child(
        Button::new("pairing-regenerate", e2::PAIRING_REFRESH)
            .variant(ButtonVariant::Secondary)
            .size(ButtonSize::Nav)
            .full_width()
            .pill()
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
        .max_w_full()
        .min_w_0()
        .gap(px(rhythm::GAP_INNER_PX))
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
                .min_w_0()
                .max_w_full()
                .text_center()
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
    let mode_actions = actions.clone();
    let mut column =
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(rhythm::GAP_INNER_PX))
            .child(
                Segmented::new(
                    "pairing-transport-mode",
                    [e2::PAIRING_LAN, e2::PAIRING_RELAY],
                    usize::from(mode == PairingTransportMode::EncryptedRelay),
                    px(spacing::SPACE_8_PX * 8.0),
                )
                .on_change(move |index, window, cx| {
                    let mode_value = if index == 0 {
                        PairingTransportMode::LanDirect
                    } else {
                        PairingTransportMode::EncryptedRelay
                    };
                    mode_actions.send(WorkbenchAction::SetPairingMode(mode_value), window, cx);
                }),
            )
            .child(div().text_meta_default(palette).child(
                if mode == PairingTransportMode::LanDirect {
                    e2::PAIRING_LAN_HINT
                } else {
                    e2::PAIRING_RELAY_HINT
                },
            ))
            .child(
                div()
                    .mt(px(rhythm::GAP_INNER_PX))
                    .h(px(rhythm::INPUT_HEIGHT_LG_PX))
                    .px(px(rhythm::GAP_CARD_PX))
                    .flex()
                    .items_center()
                    .w_full()
                    .min_w_0()
                    .rounded(px(radius::RADIUS_SM_PX))
                    .border_1()
                    .border_color(palette.border_strong)
                    .bg(palette.surface_inset)
                    .child(crate::ui::input_refresh::PlaceholderInput::new(
                        field,
                        crate::i18n::text::shell::PAIRING_PLACEHOLDER,
                        palette,
                    )),
            );
    if let Some(message) = state.and_then(PairingModal::claim_message) {
        column = column.child(
            div()
                .text_meta_default(palette)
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
                .text_meta_default(palette)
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
            .items_center()
            .min_w_0()
            .gap(px(rhythm::GAP_CARD_PX))
            .child({
                let actions = actions.clone();
                Button::new("pairing-submit", e2::PAIRING_SUBMIT)
                    .size(ButtonSize::Nav)
                    .disabled(!submit_enabled)
                    .on_click(move |window, cx| {
                        actions.send(WorkbenchAction::PairingSubmit, window, cx)
                    })
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_meta_default(palette)
                    .child(e2::PAIRING_INPUT_HINT),
            ),
    );
    column = column.child(
        div()
            .mt(px(rhythm::GAP_CARD_PX + rhythm::GAP_TIGHT_PX))
            .child(render_devices(data, context, palette, hooks)),
    );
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
        .gap(px(rhythm::GAP_INNER_PX))
        .p(px(rhythm::CARD_PAD_PX))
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
            .text_body_strong_default(palette)
            .child(e2::paired_device_count(context.devices.len(), online)),
    );
    if context.devices.is_empty() {
        return block.child(div().text_meta_default(palette).child(e2::DEVICES_EMPTY));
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
