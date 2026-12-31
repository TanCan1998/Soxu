//! 分区 5：安全与审批红线。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};
use soxu_protocol::PermissionLevel;

use super::super::model::{COMMAND_TIMEOUT_CHOICES_SECS, permission_label};
use super::super::state::SettingsPatch;
use super::{SectionCtx, chips_row, patch_handler, segmented_row, switch_row};
use crate::tokens::{spacing, typography};

const PERMISSION_ORDER: [PermissionLevel; 6] = [
    PermissionLevel::Plan,
    PermissionLevel::ReadOnly,
    PermissionLevel::Ask,
    PermissionLevel::AutoEdit,
    PermissionLevel::FullAccess,
    PermissionLevel::Turbo,
];
const PERMISSION_LABELS: [LocalizedStr; 6] = [
    permission_label(PermissionLevel::Plan),
    permission_label(PermissionLevel::ReadOnly),
    permission_label(PermissionLevel::Ask),
    permission_label(PermissionLevel::AutoEdit),
    permission_label(PermissionLevel::FullAccess),
    permission_label(PermissionLevel::Turbo),
];
const TIMEOUT_LABELS: [LocalizedStr; 4] = [
    e2::SECONDS_30,
    e2::SECONDS_120,
    e2::SECONDS_300,
    e2::TIME_UNLIMITED,
];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let preferences = ctx.dialog.preferences();
    let shell = ctx.shell.clone();
    let mut rows = Vec::new();

    let permission_chips: Vec<(LocalizedStr, bool)> = PERMISSION_LABELS
        .iter()
        .enumerate()
        .map(|(index, label)| {
            (
                *label,
                PERMISSION_ORDER[index] == preferences.default_perm_mode,
            )
        })
        .collect();
    let shell_perm = shell.clone();
    rows.push(chips_row(
        e2::SETTING_PERMISSION,
        e2::SETTING_PERMISSION,
        Some(crate::i18n::LocalizedStr::new(
            crate::i18n::MsgKey::SettingsDefaultPermissionHint.as_str(),
        )),
        &permission_chips,
        // 控件槽按内容取宽，限制胶囊组宽度才能给左侧说明和窄窗留出空间。
        Some(px(spacing::SPACE_8_PX * 8.0)),
        move |index, window, cx| {
            if let Some(level) = PERMISSION_ORDER.get(index).copied() {
                patch_handler(&shell_perm, SettingsPatch::PermissionLevel(level))(window, cx);
            }
        },
    ));

    let selected = COMMAND_TIMEOUT_CHOICES_SECS
        .iter()
        .position(|seconds| *seconds == preferences.command_timeout_sec)
        .unwrap_or(1);
    let shell_timeout = shell.clone();
    rows.push(segmented_row(
        e2::SETTING_COMMAND_TIMEOUT,
        e2::SETTING_COMMAND_TIMEOUT,
        Some(e2::PERSISTENCE_ONLY),
        &TIMEOUT_LABELS,
        selected,
        56.0,
        move |index, window, cx| {
            if let Some(seconds) = COMMAND_TIMEOUT_CHOICES_SECS.get(index).copied() {
                patch_handler(&shell_timeout, SettingsPatch::CommandTimeout(seconds))(window, cx);
            }
        },
    ));

    let shell_redact = shell.clone();
    rows.push(switch_row(
        e2::SETTING_REDACT_HOME,
        e2::SETTING_REDACT_HOME,
        crate::i18n::LocalizedStr::new(crate::i18n::MsgKey::SettingsRedactHomeHint.as_str()),
        preferences.redact_home_path,
        move |_, window, cx| {
            patch_handler(&shell_redact, SettingsPatch::ToggleRedactHome)(window, cx)
        },
    ));

    rows.push(
        div()
            .flex()
            .flex_col()
            .gap(px(crate::tokens::spacing::SPACE_HALF_PX))
            .p(px(crate::tokens::spacing::SPACE_2_PX))
            .rounded(px(crate::tokens::radius::RADIUS_SM_PX))
            .bg(ctx.palette.surface_card_muted)
            .child(
                div()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(ctx.palette.semantic_danger)
                    .child(e2::REDLINE_LOCKED),
            )
            .child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(ctx.palette.text_secondary)
                    .child(e2::REDLINE_HINT),
            )
            .into_any_element(),
    );
    rows
}
