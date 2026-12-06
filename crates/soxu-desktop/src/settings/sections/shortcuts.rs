//! 分区 7：快捷键与关于（含 7 级色彩令牌自检与恢复默认）。

use gpui::prelude::*;
use gpui::{InteractiveElement, ParentElement, Styled, AnyElement, App, Global, IntoElement, Keystroke, RenderOnce, SharedString, Window, div, px};
use soxu_ui::components::{Button, ButtonVariant, ShortcutRecorder};

use super::super::state::SettingsPatch;
use super::{SectionCtx, field_row, patch_handler, shell_handler};
use crate::tokens::{radius, spacing, typography};

/// 用户录制的附加快捷键保留在本次 App 内，默认键仍然可用。
#[derive(Default)]
struct WorkspaceShortcuts(Option<Keystroke>);

impl Global for WorkspaceShortcuts {}

/// 是否与用户录制的附加组合一致。
pub fn is_recorded_search_chord(key: &Keystroke, cx: &App) -> bool {
    cx.try_global::<WorkspaceShortcuts>()
        .and_then(|set| set.0.as_ref())
        .is_some_and(|chord| chord.modifiers == key.modifiers && chord.key == key.key)
}

fn can_record(key: &Keystroke, cx: &App) -> bool {
    key.modifiers.secondary(cx)
        && key.modifiers.shift
        && key.modifiers.number_of_modifiers() == 2
        && key.key.len() == 1
        && key.key.bytes().all(|byte| byte.is_ascii_lowercase())
        && !matches!(key.key.as_str(), "a" | "m" | "n" | "z")
}

#[derive(Default)]
struct RecorderInteraction {
    recording: bool,
    invalid: bool,
}

#[derive(gpui::IntoElement)]
pub(crate) struct SearchShortcut;

impl RenderOnce for SearchShortcut {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let interaction = window.use_keyed_state("settings-search-recorder-state", cx, |_, _| {
            RecorderInteraction::default()
        });
        let recording = interaction.read(cx).recording;
        let invalid = interaction.read(cx).invalid;
        let chord = cx
            .try_global::<WorkspaceShortcuts>()
            .and_then(|set| set.0.as_ref());
        let os = cx.platform_info().os;
        let label = chord.map_or_else(
            || crate::search::open_chord_label(os == gpui::OperatingSystem::Mac).to_owned(),
            |key| key.unparse(os),
        );
        let reset_enabled = chord.is_some();
        let start = interaction.downgrade();
        let finish = interaction.downgrade();
        let reset = interaction.downgrade();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(spacing::SPACE_1_PX))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .child(
                        ShortcutRecorder::new("settings-search-recorder", label)
                            .recording(recording)
                            .on_start(move |_, cx| {
                                let _ = start.update(cx, |state, cx| {
                                    state.recording = true;
                                    state.invalid = false;
                                    cx.notify();
                                });
                            })
                            .on_record(move |key, _, cx| {
                                let invalid = key.as_ref().is_some_and(|key| !can_record(key, cx));
                                if !invalid && let Some(key) = key {
                                    cx.set_global(WorkspaceShortcuts(Some(key)));
                                }
                                let _ = finish.update(cx, |state, cx| {
                                    state.recording = false;
                                    state.invalid = invalid;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        div()
                            .debug_selector(|| "settings-search-reset".into())
                            .child(
                                Button::new("settings-search-shortcut-reset", "恢复默认")
                                    .variant(ButtonVariant::Secondary)
                                    .disabled(!reset_enabled)
                                    .on_click(move |_, cx| {
                                        cx.set_global(WorkspaceShortcuts::default());
                                        let _ = reset.update(cx, |state, cx| {
                                            *state = RecorderInteraction::default();
                                            cx.notify();
                                        });
                                    }),
                            ),
                    ),
            )
            .when(invalid, |row| {
                row.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .child("请选择未占用的主修饰键 + Shift + 字母"),
                )
            })
    }
}

/// 7 级色彩令牌自检表的行（名称, 说明, 颜色取值）。
fn token_rows(ctx: &SectionCtx<'_>) -> [(&'static str, &'static str, gpui::Hsla); 7] {
    let palette = ctx.palette;
    [
        ("surface_inset", "最底层画布内嵌", palette.surface_inset),
        ("surface_canvas", "主画布", palette.surface_canvas),
        ("surface_sidebar", "侧栏/导航轨", palette.surface_sidebar),
        ("surface_card", "卡片与面板", palette.surface_card),
        ("surface_raised", "浮起表面", palette.surface_raised),
        ("surface_floating", "浮层与对话框", palette.surface_floating),
        ("border_strong", "强边框", palette.border_strong),
    ]
}

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let mut rows = Vec::new();

    rows.push(field_row(
        "分类快捷键对照表",
        "分类快捷键对照表",
        Some("全局搜索默认快捷键始终可用；录制的附加键仅本次启动有效"),
        SearchShortcut,
    ));

    rows.push(field_row(
        "版本与协议信息",
        "版本与协议信息",
        Some("桌面端与守护进程协议版本必须一致，否则握手会失败"),
        div()
            .flex()
            .flex_col()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(ctx.palette.text_secondary)
            .child(format!("桌面端 {}", env!("CARGO_PKG_VERSION")))
            .child(format!(
                "协议 v{}",
                soxu_protocol::PROTOCOL_VERSION
            )),
    ));

    let reopen = shell_handler(ctx.shell, |shell, _, cx| shell.reopen_onboarding(cx));
    rows.push(field_row(
        "重开新手三步引导",
        "重开新手三步引导",
        Some("清除本机完成标记后立即重新展示引导卡片"),
        Button::new("settings-shortcuts-onboarding-button", "重新引导")
            .variant(ButtonVariant::Secondary)
            .on_click(reopen),
    ));

    rows.push(field_row(
        "7 级色彩令牌自检表",
        "7 级色彩令牌自检表",
        Some("仅供核对当前主题令牌是否被意外覆写"),
        render_tokens(ctx),
    ));

    let reset = patch_handler(ctx.shell, SettingsPatch::ResetAll);
    rows.push(field_row(
        "恢复全部默认设置",
        "恢复全部默认设置",
        Some("保留当前界面语言，其余偏好回到设计默认值"),
        Button::new("settings-shortcuts-reset-button", "恢复默认")
            .variant(ButtonVariant::Ghost)
            .on_click(reset),
    ));

    rows
}

fn render_tokens(ctx: &SectionCtx<'_>) -> AnyElement {
    let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
    for (name, description, color) in token_rows(ctx) {
        list = list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .child(
                    div()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded(px(radius::RADIUS_XS_PX))
                        .bg(color),
                )
                .child(
                    div()
                        .w(px(140.0))
                        .text_color(ctx.palette.text_primary)
                        .child(SharedString::from(name)),
                )
                .child(
                    div()
                        .text_color(ctx.palette.text_tertiary)
                        .child(SharedString::from(description)),
                ),
        );
    }
    list.into_any_element()
}
