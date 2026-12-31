//! 分区 6：移动遥控与配对。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, div, px,
};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

use super::super::model::REMOTE_IDLE_LOCK_CHOICES_MIN;
use super::super::state::SettingsPatch;
use super::{SectionCtx, field_row, patch_handler, segmented_row, shell_handler, switch_row};
use crate::shell::WorkbenchShell;
use crate::tokens::{radius, spacing, typography};

const IDLE_LOCK_LABELS: [LocalizedStr; 3] = [e2::MINUTES_5, e2::MINUTES_15, e2::MINUTES_30];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let preferences = ctx.dialog.preferences();
    let shell = ctx.shell.clone();
    let mut rows = Vec::new();

    let shell_lan = shell.clone();
    rows.push(switch_row(
        e2::SETTING_LAN,
        e2::SETTING_LAN,
        lan_description(ctx.endpoint_loopback),
        preferences.lan_remote_enabled,
        move |_, window, cx| patch_handler(&shell_lan, SettingsPatch::ToggleLanRemote)(window, cx),
    ));

    let selected = REMOTE_IDLE_LOCK_CHOICES_MIN
        .iter()
        .position(|minutes| *minutes == preferences.remote_idle_lock_min)
        .unwrap_or_default();
    let shell_lock = shell.clone();
    rows.push(segmented_row(
        e2::SETTING_IDLE_LOCK,
        e2::SETTING_IDLE_LOCK,
        Some(e2::IDLE_LOCK_HINT),
        &IDLE_LOCK_LABELS,
        selected,
        56.0,
        move |index, window, cx| {
            if let Some(minutes) = REMOTE_IDLE_LOCK_CHOICES_MIN.get(index).copied() {
                patch_handler(&shell_lock, SettingsPatch::RemoteIdleLock(minutes))(window, cx);
            }
        },
    ));

    let open_pairing = shell_handler(ctx.shell, WorkbenchShell::open_pairing_from_settings);
    rows.push(field_row(
        e2::SETTING_PAIRING,
        e2::SETTING_PAIRING,
        Some(e2::PAIRING_SETTING_HINT),
        div()
            .debug_selector(|| "settings-remote-pairing-open".into())
            .child(
                Button::new("settings-remote-pairing-open", e2::OPEN_PAIRING)
                    .variant(ButtonVariant::Secondary)
                    .on_click(open_pairing),
            ),
    ));

    rows.push(render_devices(ctx));
    rows
}

fn lan_description(loopback: Option<bool>) -> LocalizedStr {
    use crate::i18n::MsgKey;
    LocalizedStr::new(
        match loopback {
            Some(true) => MsgKey::SettingsLanLoopbackHint,
            Some(false) => MsgKey::SettingsLanNonLoopbackHint,
            None => MsgKey::SettingsLanUnknownHint,
        }
        .as_str(),
    )
}

fn render_devices(ctx: &SectionCtx<'_>) -> AnyElement {
    let online = ctx.devices.iter().filter(|device| device.online).count();
    let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
    if ctx.devices.is_empty() {
        list = list.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(ctx.palette.text_tertiary)
                .child(e2::DEVICES_EMPTY),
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
                                ctx.palette.text_tertiary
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
                .child(e2::authorized_phone_list(online, ctx.devices.len())),
        )
        .child(list)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lan_hint_distinguishes_endpoint_scope() {
        assert_eq!(
            lan_description(Some(true)).key(),
            "settings.lan_loopback_hint"
        );
        assert_eq!(
            lan_description(Some(false)).key(),
            "settings.lan_non_loopback_hint"
        );
        assert_eq!(lan_description(None).key(), "settings.lan_unknown_hint");
    }
}
