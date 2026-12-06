//! 分区 4：工作区与 Git。

use crate::i18n::wave_e2_text as e2;
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};
use soxu_protocol::WorktreeLocationMode;

use super::super::model::{BASE_BRANCH_PRESETS, worktree_label};
use super::super::state::SettingsPatch;
use super::{SectionCtx, chips_row, patch_handler, segmented_row, switch_row};
use crate::tokens::typography;

const WORKTREE_LABELS: [&str; 2] = [e2::WORKTREE_SIBLING, e2::WORKTREE_CENTRAL];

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
        e2::SETTING_DEFAULT_BRANCH,
        e2::SETTING_DEFAULT_BRANCH,
        Some(match preferences.default_branch.as_str() {
            "" => e2::DEFAULT_BRANCH_UNSET,
            branch => branch,
        }),
        &labels,
        move |index, window, cx| {
            if let Some(branch) = BASE_BRANCH_PRESETS.get(index).copied() {
                patch_handler(
                    &shell_branch,
                    SettingsPatch::DefaultBranch(branch.to_owned()),
                )(window, cx);
            }
        },
    ));

    let selected = usize::from(preferences.worktree_location == WorktreeLocationMode::Central);
    let shell_worktree = shell.clone();
    rows.push(segmented_row(
        e2::SETTING_WORKTREE_LOCATION,
        e2::SETTING_WORKTREE_LOCATION,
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
        e2::SETTING_SHARED_CARGO,
        e2::SETTING_SHARED_CARGO,
        e2::SHARED_CARGO_HINT,
        preferences.shared_cargo_target,
        move |_, window, cx| {
            patch_handler(&shell_cargo, SettingsPatch::ToggleSharedCargoTarget)(window, cx)
        },
    ));

    let shell_warn = shell.clone();
    rows.push(switch_row(
        e2::SETTING_CLOSE_WARNING,
        e2::SETTING_CLOSE_WARNING,
        e2::CLOSE_WARNING_HINT,
        preferences.warn_uncommitted_on_close,
        move |_, window, cx| {
            patch_handler(&shell_warn, SettingsPatch::ToggleWarnUncommitted)(window, cx)
        },
    ));

    let shell_checkpoint = shell.clone();
    rows.push(switch_row(
        e2::SETTING_AUTO_CHECKPOINT,
        e2::SETTING_AUTO_CHECKPOINT,
        e2::AUTO_CHECKPOINT_HINT,
        preferences.auto_checkpoint,
        move |_, window, cx| {
            patch_handler(&shell_checkpoint, SettingsPatch::ToggleAutoCheckpoint)(window, cx)
        },
    ));

    let shell_emoji = shell.clone();
    rows.push(switch_row(
        e2::SETTING_COMMIT_EMOJI,
        e2::SETTING_COMMIT_EMOJI,
        e2::COMMIT_EMOJI_HINT,
        preferences.commit_emoji_prefix,
        move |_, window, cx| {
            patch_handler(&shell_emoji, SettingsPatch::ToggleCommitEmojiPrefix)(window, cx)
        },
    ));

    rows.push(
        div()
            .flex_none()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(ctx.palette.text_tertiary)
            .child(e2::WORKSPACE_WRITE_HINT)
            .into_any_element(),
    );
    rows
}
