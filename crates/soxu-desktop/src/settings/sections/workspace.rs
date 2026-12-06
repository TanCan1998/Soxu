//! 分区 4：工作区与 Git。

use gpui::{ParentElement, Styled, AnyElement, IntoElement, div, px};
use soxu_protocol::WorktreeLocationMode;

use super::super::model::{BASE_BRANCH_PRESETS, worktree_label};
use super::super::state::SettingsPatch;
use super::{SectionCtx, chips_row, patch_handler, segmented_row, switch_row};
use crate::tokens::typography;

const WORKTREE_LABELS: [&str; 2] = ["同级目录", "集中管理"];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let preferences = ctx.dialog.preferences();
    let shell = ctx.shell.clone();
    let mut rows = Vec::new();

    let labels: Vec<(&'static str, bool)> = BASE_BRANCH_PRESETS
        .iter()
        .map(|branch| (*branch, preferences.default_branch == *branch))
        .collect();
    let shell_branch = shell.clone();
    rows.push(chips_row(
        "默认基准分支",
        "默认基准分支",
        Some(match preferences.default_branch.as_str() {
            "" => "未设置基准分支",
            branch => branch,
        }),
        &labels,
        move |index, window, cx| {
            if let Some(branch) = BASE_BRANCH_PRESETS.get(index).copied() {
                patch_handler(&shell_branch, SettingsPatch::DefaultBranch(branch.to_owned()))(
                    window, cx,
                );
            }
        },
    ));

    let selected = usize::from(preferences.worktree_location == WorktreeLocationMode::Central);
    let shell_worktree = shell.clone();
    rows.push(segmented_row(
        "隔离工作树创建目录规则",
        "隔离工作树创建目录规则",
        Some(worktree_label(preferences.worktree_location)),
        &WORKTREE_LABELS,
        selected,
        96.0,
        move |index, window, cx| {
            let mode = if index == 0 {
                WorktreeLocationMode::Sibling
            } else {
                WorktreeLocationMode::Central
            };
            patch_handler(&shell_worktree, SettingsPatch::WorktreeLocation(mode))(window, cx);
        },
    ));

    let shell_cargo = shell.clone();
    rows.push(switch_row(
        "跨工作树共享 Rust 编译缓存",
        "跨工作树共享 Rust 编译缓存",
        "共享后显著省盘，但并行写同一份缓存会串行化编译",
        preferences.shared_cargo_target,
        move |_, window, cx| {
            patch_handler(&shell_cargo, SettingsPatch::ToggleSharedCargoTarget)(window, cx)
        },
    ));

    let shell_warn = shell.clone();
    rows.push(switch_row(
        "关闭前未提交提醒",
        "关闭前未提交提醒",
        "窗口关闭前提示尚有未提交变更",
        preferences.warn_uncommitted_on_close,
        move |_, window, cx| {
            patch_handler(&shell_warn, SettingsPatch::ToggleWarnUncommitted)(window, cx)
        },
    ));

    let shell_checkpoint = shell.clone();
    rows.push(switch_row(
        "自动保存检查点",
        "自动保存检查点",
        "每回合结束写入可回退检查点（写入仍由守护进程执行）",
        preferences.auto_checkpoint,
        move |_, window, cx| {
            patch_handler(&shell_checkpoint, SettingsPatch::ToggleAutoCheckpoint)(window, cx)
        },
    ));

    let shell_emoji = shell.clone();
    rows.push(switch_row(
        "提交表情前缀",
        "提交表情前缀",
        "关闭后提交首行省略 emoji，但类型段保持不变",
        preferences.commit_emoji_prefix,
        move |_, window, cx| {
            patch_handler(&shell_emoji, SettingsPatch::ToggleCommitEmojiPrefix)(window, cx)
        },
    ));

    rows.push(
        div()
            .flex_none()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(ctx.palette.text_ghost)
            .child("以上开关只改偏好；实际写入仍需经过审批红线与票据校验")
            .into_any_element(),
    );
    rows
}
