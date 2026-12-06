//! 分区 5：安全与审批红线。

use gpui::{ParentElement, Styled, AnyElement, IntoElement, div, px};
use soxu_protocol::PermissionLevel;

use super::super::model::{COMMAND_TIMEOUT_CHOICES_SECS, permission_label};
use super::super::state::SettingsPatch;
use super::{SectionCtx, patch_handler, segmented_row, switch_row};
use crate::tokens::typography;

const PERMISSION_ORDER: [PermissionLevel; 6] = [
    PermissionLevel::Plan,
    PermissionLevel::ReadOnly,
    PermissionLevel::Ask,
    PermissionLevel::AutoEdit,
    PermissionLevel::FullAccess,
    PermissionLevel::Turbo,
];
const PERMISSION_LABELS: [&str; 6] = ["计划", "只读", "询问", "自动编辑", "完全访问", "Turbo"];
const TIMEOUT_LABELS: [&str; 4] = ["30 秒", "120 秒", "300 秒", "无限制"];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let preferences = ctx.dialog.preferences();
    let shell = ctx.shell.clone();
    let mut rows = Vec::new();

    let selected = PERMISSION_ORDER
        .iter()
        .position(|level| *level == preferences.default_perm_mode)
        .unwrap_or(2);
    let shell_perm = shell.clone();
    rows.push(segmented_row(
        "默认权限档位",
        "默认权限档位",
        Some(permission_label(preferences.default_perm_mode)),
        &PERMISSION_LABELS,
        selected,
        72.0,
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
        "命令执行超时限制",
        "命令执行超时限制",
        Some("超时后由守护进程终止进程树；「无限制」仍需审批"),
        &TIMEOUT_LABELS,
        selected,
        88.0,
        move |index, window, cx| {
            if let Some(seconds) = COMMAND_TIMEOUT_CHOICES_SECS.get(index).copied() {
                patch_handler(&shell_timeout, SettingsPatch::CommandTimeout(seconds))(window, cx);
            }
        },
    ));

    let shell_redact = shell.clone();
    rows.push(switch_row(
        "界面主目录脱敏折叠",
        "界面主目录脱敏折叠",
        "把用户主目录替换为 ~，避免截图与日志泄露真实用户名",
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
                    .child("高危破坏性命令只读锁（不可关闭）"),
            )
            .child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(ctx.palette.text_secondary)
                    .child(
                        "删除、格式化、重置未合并提交等动作固定走审批票据与 Safety 快照，不提供偏好开关",
                    ),
            )
            .into_any_element(),
    );
    rows
}
