//! 分区 6：移动遥控与配对。

use gpui::{ParentElement, Styled, AnyElement, IntoElement, SharedString, div, px};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

use super::super::model::REMOTE_IDLE_LOCK_CHOICES_MIN;
use super::super::state::SettingsPatch;
use super::{SectionCtx, field_row, patch_handler, segmented_row, switch_row};
use crate::tokens::{radius, spacing, typography};
use crate::ui::state::WorkbenchAction;

const IDLE_LOCK_LABELS: [&str; 3] = ["5 分钟", "15 分钟", "30 分钟"];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let preferences = ctx.dialog.preferences();
    let shell = ctx.shell.clone();
    let mut rows = Vec::new();

    let shell_lan = shell.clone();
    rows.push(switch_row(
        "局域网直连服务",
        "局域网直连服务",
        "关闭后移动端只能经加密中继连接",
        preferences.lan_remote_enabled,
        move |_, window, cx| {
            patch_handler(&shell_lan, SettingsPatch::ToggleLanRemote)(window, cx)
        },
    ));

    let selected = REMOTE_IDLE_LOCK_CHOICES_MIN
        .iter()
        .position(|minutes| *minutes == preferences.remote_idle_lock_min)
        .unwrap_or_default();
    let shell_lock = shell.clone();
    rows.push(segmented_row(
        "空闲自动锁定超时",
        "空闲自动锁定超时",
        Some("移动端无操作超过该时长后自动锁定并重新验证"),
        &IDLE_LOCK_LABELS,
        selected,
        88.0,
        move |index, window, cx| {
            if let Some(minutes) = REMOTE_IDLE_LOCK_CHOICES_MIN.get(index).copied() {
                patch_handler(&shell_lock, SettingsPatch::RemoteIdleLock(minutes))(window, cx);
            }
        },
    ));

    let chrome = ctx.chrome.clone();
    rows.push(field_row(
        "二维码与 6 位动态配对码",
        "二维码与 6 位动态配对码",
        Some("在配对弹窗中生成一次性载荷、查看倒计时并吊销设备"),
        Button::new("settings-remote-pairing-open", "打开配对弹窗")
            .variant(ButtonVariant::Secondary)
            .on_click(move |window, cx| {
                chrome.send(
                    WorkbenchAction::OpenModal(crate::modals::ModalKind::Pairing),
                    window,
                    cx,
                )
            }),
    ));

    rows.push(render_devices(ctx));
    rows
}

fn render_devices(ctx: &SectionCtx<'_>) -> AnyElement {
    let online = ctx.devices.iter().filter(|device| device.online).count();
    let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
    if ctx.devices.is_empty() {
        list = list.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(ctx.palette.text_ghost)
                .child("还没有已授权设备"),
        );
    } else {
        for device in ctx.devices {
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if device.revoked {
                                ctx.palette.text_ghost
                            } else {
                                ctx.palette.text_primary
                            })
                            .child(SharedString::from(format!(
                                "{} · {}",
                                device.device_name, device.platform
                            ))),
                    )
                    .child(Badge::new(
                        if device.revoked {
                            "已吊销"
                        } else if device.online {
                            "在线"
                        } else {
                            "离线"
                        },
                        if device.revoked {
                            BadgeTone::Neutral
                        } else if device.online {
                            BadgeTone::Success
                        } else {
                            BadgeTone::Warning
                        },
                    )),
            );
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(ctx.palette.surface_card_muted)
        .border_1()
        .border_color(ctx.palette.border_subtle)
        .child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(ctx.palette.text_secondary)
                .child(format!(
                    "已授权手机在线列表（{online} / {} 在线）",
                    ctx.devices.len()
                )),
        )
        .child(list)
        .into_any_element()
}
