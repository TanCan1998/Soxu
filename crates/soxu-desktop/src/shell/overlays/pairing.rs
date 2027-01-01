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
use crate::modals::{ModalKind, PairingModal};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use crate::ui::state::{ToastLevel, WorkbenchAction};
use crate::ui::views::WorkbenchHost;
use soxu_protocol::RpcResultData;

/// 二维码示意矩阵边长（同源矢量图标，非逐像素编码库）。
const QR_MATRIX_PX: f32 = 96.0;

/// 纯白 Quiet Zone（`pages/06` §3.1 要求 ≥ 16px 留白）。
const QR_QUIET_ZONE_PX: f32 = spacing::SPACE_4_PX;

/// 配对弹窗与视口四周保留的最小留白（px）。
pub(super) const VIEWPORT_MARGIN_PX: f32 = 20.0;

/// 弹窗标题行高度：与 32px 关闭按钮同高。
const TITLE_ROW_PX: f32 = 32.0;

/// 弹窗面板外框描边总占宽（左右各 1px，内容盒模型下计入外框）。
const MODAL_BORDER_PX: f32 = 2.0;

/// 高度不足以完整容纳双栏时切为纵向堆叠并滚动的阈值（px）。
///
/// 双栏左栏自然高度约 560px，加上内边距与标题行，低于 700px 的视口
/// 若保持双栏会把倒计时环拦腰裁切；此时改为纵向堆叠 + 明确滚动条。
const TWO_COLUMN_MIN_HEIGHT_PX: f32 = 700.0;

/// 配对弹窗内容区在给定视口宽度下的宽度：左右各留视口边距与弹窗内边距。
pub(super) fn modal_content_width(viewport_width: f32) -> f32 {
    let available =
        viewport_width - VIEWPORT_MARGIN_PX * 2.0 - rhythm::MODAL_PAD_LG_PX * 2.0 - MODAL_BORDER_PX;
    ModalKind::Pairing.width_px().min(available.max(0.0))
}

/// 配对正文滚动区在给定视口高度下的最大高度：面板上下各留视口边距。
pub(super) fn max_body_height(viewport_height: f32) -> f32 {
    let reserved = TITLE_ROW_PX
        + rhythm::GAP_SECTION_PX
        + rhythm::MODAL_PAD_LG_PX * 2.0
        + VIEWPORT_MARGIN_PX * 2.0
        + MODAL_BORDER_PX;
    (viewport_height - reserved).max(0.0)
}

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
    cx: &App,
) -> Div {
    div().min_h_0().child(PairingLayout {
        offer: render_offer(data, context.connected, palette, hooks, cx),
        actions: render_actions(state, field, data, context, palette, hooks, cx),
    })
}

/// 宽且高的视口双栏；窄视口或高度不足时改为纵向堆叠并整体滚动。
///
/// 滚动区使用 `ScrollArea` 的常亮滚动条：内容溢出时首屏即可见滑块，
/// 让被视口边界截断的内容呈现为「可继续滚动」而非裁切故障。
#[derive(gpui::IntoElement)]
struct PairingLayout {
    offer: Div,
    actions: Div,
}

impl RenderOnce for PairingLayout {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        let viewport_width = viewport.width.as_f32();
        let viewport_height = viewport.height.as_f32();
        let narrow = viewport_width < ModalKind::Pairing.width_px() + rhythm::MODAL_PAD_LG_PX * 2.0;
        let stacked = narrow || viewport_height < TWO_COLUMN_MIN_HEIGHT_PX;
        let max_h = px(max_body_height(viewport_height));
        let body = div()
            .debug_selector(|| "pairing-scroll-content".into())
            .flex()
            .items_start()
            .min_w_0()
            .gap(px(rhythm::GAP_SECTION_PX))
            .when(stacked, |body| body.flex_col())
            .when(!stacked, |body| body.flex_row())
            .child(
                div()
                    .min_w_0()
                    .when(stacked, |column| column.flex_none().w_full())
                    .when(!stacked, |column| column.flex_none().w(gpui::relative(0.4)))
                    .child(self.offer),
            )
            .child(
                div()
                    .min_w_0()
                    .when(stacked, |column| column.flex_none().w_full())
                    .when(!stacked, |column| column.flex_1())
                    .child(self.actions),
            );
        soxu_ui::scrollbar::ScrollArea::new(
            "pairing-scroll",
            div()
                .id("pairing-scroll")
                .debug_selector(|| "pairing-scroll".into())
                .min_w_0()
                .child(body),
        )
        .max_height(max_h)
        .always_show_scrollbar()
        .debug_track_selector("pairing-scroll-track")
    }
}

fn render_offer(
    data: &PairingData,
    connected: bool,
    palette: &Palette,
    hooks: &Hooks,
    cx: &App,
) -> Div {
    let regenerate = hooks.run(|shell, _, cx| shell.refresh_pairing_offer(cx));
    let mut column = div()
        .debug_selector(|| "pairing-offer-card".into())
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
    column = column.child(div().text_meta_app(palette, cx).child(e2::PAIRING_QR_TITLE));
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
                        .child(div().text_meta_app(palette, cx).child(e2::PAIRING_CODE))
                        .child(
                            div()
                                .debug_selector(|| "pairing-code".into())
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
                        .debug_selector(|| "pairing-offer-details".into())
                        .flex()
                        .flex_col()
                        .w_full()
                        .min_w_0()
                        .gap(px(rhythm::GAP_INNER_PX))
                        .child(
                            div()
                                .debug_selector(|| "pairing-url-box".into())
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
                        .child(div().text_meta_app(palette, cx).child(e2::PAIRING_QR_HINT))
                        .child(
                            div()
                                .text_meta_app(palette, cx)
                                .child(e2::PAIRING_QR_MATRIX_HINT),
                        ),
                );
        }
    }
    column.child(
        div()
            .debug_selector(|| "pairing-regenerate".into())
            .w_full()
            .child(
                Button::new("pairing-regenerate", e2::PAIRING_REFRESH)
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Nav)
                    .full_width()
                    .pill()
                    .disabled(!connected || data.offer.is_loading())
                    .on_click(regenerate),
            ),
    )
}

/// 纯白高对比扫码区：`#FFFFFF` 底 + `p(16)` Quiet Zone + `rounded(12)`。
///
/// 矩阵图样为同源 Lucide 矢量示意，载荷本身是真实脱敏后的 `#offer=` 地址；
/// 逐像素编码库需另开依赖 PR（`WAVE-E2-DECISION-2` 选项 A）。
fn render_qr_matrix(offer: &PairingOffer) -> Div {
    div()
        .debug_selector(|| "pairing-qr-matrix".into())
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
    div()
        .debug_selector(|| "pairing-countdown-ring".into())
        .child(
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
    cx: &App,
) -> Div {
    let actions = hooks.chrome().clone();
    let mode = state.map_or(PairingTransportMode::LanDirect, |state| state.mode);
    let pending = state.is_some_and(|state| state.claim_pending);
    let submit_enabled = context.connected && !pending;
    let mode_actions = actions.clone();
    let mut column =
        div()
            .debug_selector(|| "pairing-actions".into())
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
            .child(div().text_meta_app(palette, cx).child(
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
                .text_meta_app(palette, cx)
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
                .text_meta_app(palette, cx)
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
                div()
                    .debug_selector(|| "pairing-submit".into())
                    .flex_none()
                    .child(
                        Button::new("pairing-submit", e2::PAIRING_SUBMIT)
                            .size(ButtonSize::Nav)
                            .disabled(!submit_enabled)
                            .on_click(move |window, cx| {
                                actions.send(WorkbenchAction::PairingSubmit, window, cx)
                            }),
                    )
            }),
    );
    // 输入提示独占整行排在提交按钮下方：宽窗双栏下右列较窄，
    // 与按钮同行会把中文提示挤成单字孤行；整行可用宽度足以稳定单行显示。
    column = column.child(
        div()
            .debug_selector(|| "pairing-input-hint".into())
            .w_full()
            .min_w_0()
            .text_meta_app(palette, cx)
            .child(e2::PAIRING_INPUT_HINT),
    );
    column = column.child(
        div()
            .mt(px(rhythm::GAP_CARD_PX + rhythm::GAP_TIGHT_PX))
            .child(render_devices(data, context, palette, hooks, cx)),
    );
    column
}

fn render_devices(
    data: &PairingData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
    cx: &App,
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
            .text_body_strong_app(palette, cx)
            .child(e2::paired_device_count(context.devices.len(), online)),
    );
    if context.devices.is_empty() {
        return block.child(div().text_meta_app(palette, cx).child(e2::DEVICES_EMPTY));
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
