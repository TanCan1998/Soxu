//! 7 分区表单渲染：每个控件都绑定到真实偏好补丁或既有工作台动作。

pub(super) mod agents;
pub(super) mod appearance;
pub(super) mod fonts;
pub(super) mod remote;
pub(super) mod security;
pub(super) mod shortcuts;
pub(super) mod workspace;

use gpui::prelude::*;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, WeakEntity, Window, div, px};
use soxu_protocol::{EnvironmentDiagnostics, PairedDeviceSummary};
use soxu_ui::components::{Button, ButtonVariant, SettingRow};

use super::model::{SettingsSection, field_row};
use super::state::{SettingsDialog, SettingsPatch};
use crate::shell::WorkbenchShell;
use crate::shell::chrome::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::tokens::spacing;
use crate::ui::state::Density;

/// 分区渲染上下文（全部只读 + 两条动作通道）。
pub(super) struct SectionCtx<'a> {
    /// 设置草稿（唯一可写状态来源）。
    pub(super) dialog: &'a SettingsDialog,
    /// 当前主题（壳层真值）。
    pub(super) theme: crate::theme::theme_state::ThemeMode,
    /// 当前语言。
    pub(super) locale: &'a str,
    /// 当前密度。
    pub(super) density: Density,
    /// 是否减弱动效。
    pub(super) reduce_motion: bool,
    /// 既有工作台动作通道。
    pub(super) chrome: &'a ChromeActions,
    /// 壳层通道（RPC 与偏好下发）。
    pub(super) shell: &'a WeakEntity<WorkbenchShell>,
    /// 最近一次环境诊断（未就绪为 `None`）。
    pub(super) diagnostics: Option<&'a EnvironmentDiagnostics>,
    /// 已配对设备快照。
    pub(super) devices: &'a [PairedDeviceSummary],
    /// 当帧色板。
    pub(super) palette: &'a Palette,
}

/// 把一条偏好补丁包装成点击处理器。
pub(super) fn patch_handler(
    shell: &WeakEntity<WorkbenchShell>,
    patch: SettingsPatch,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let shell = shell.clone();
    move |window, cx| {
        let _ = shell.update(cx, |shell, cx| {
            shell.apply_settings_patch(patch.clone(), window, cx)
        });
    }
}

/// 把壳层方法包装成点击处理器。
pub(super) fn shell_handler<F>(
    shell: &WeakEntity<WorkbenchShell>,
    handler: F,
) -> impl Fn(&mut Window, &mut App) + 'static
where
    F: Fn(&mut WorkbenchShell, &mut Window, &mut gpui::Context<WorkbenchShell>) + 'static,
{
    let shell = shell.clone();
    move |window, cx| {
        let _ = shell.update(cx, |shell, cx| handler(shell, window, cx));
    }
}

/// 分区内「开关」行（`id` 同时作为 `debug_selector` 与控件键）。
pub(super) fn switch_row(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    on: bool,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    field_row(
        id,
        title,
        Some(description),
        soxu_ui::components::Switch::new(id, title, on)
            .on_toggle(move |state, window, cx| on_toggle(state, window, cx)),
    )
}

/// 分区内「下拉」行。
pub(super) fn dropdown_row(
    id: &'static str,
    title: &'static str,
    description: Option<&str>,
    options: &'static [&'static str],
    selected: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let selected = selected.min(options.len().saturating_sub(1));
    field_row(
        id,
        title,
        description,
        soxu_ui::components::Dropdown::new(id, title, options.iter().copied())
            .selected(selected)
            .on_select(move |index, window, cx| on_select(index, window, cx)),
    )
}

/// 分区内「分段选择」行。
pub(super) fn segmented_row(
    id: &'static str,
    title: &'static str,
    description: Option<&'static str>,
    labels: &'static [&'static str],
    selected: usize,
    width_px: f32,
    on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let selected = selected.min(labels.len().saturating_sub(1));
    field_row(
        id,
        title,
        description,
        soxu_ui::components::Segmented::new(id, labels.iter().copied(), selected, px(width_px))
            .on_change(move |index, window, cx| on_change(index, window, cx)),
    )
}

/// 分区内「胶囊预设」多按钮组。
pub(super) fn chips_row(
    id: &'static str,
    title: &'static str,
    description: Option<&str>,
    labels: &[(&'static str, bool)],
    on_click: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let mut group = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(spacing::SPACE_1_PX));
    for (index, (label, selected)) in labels.iter().enumerate() {
        let handler = on_click.clone();
        let text = *label;
        group = group.child(
            Button::new(text.to_string(), text)
                .variant(if *selected {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                })
                .on_click(move |window, cx| handler(index, window, cx)),
        );
    }
    let mut row = SettingRow::new(id, title);
    if let Some(text) = description {
        row = row.description(text);
    }
    div()
        .flex_none()
        .debug_selector(move || format!("settings:{id}"))
        .child(row.control(group))
        .into_any_element()
}

/// 分区正文（标题 + 行列表）。
pub(super) fn render(section: SettingsSection, ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    match section {
        SettingsSection::Appearance => appearance::rows(ctx),
        SettingsSection::Fonts => fonts::rows(ctx),
        SettingsSection::Agents => agents::rows(ctx),
        SettingsSection::Workspace => workspace::rows(ctx),
        SettingsSection::Security => security::rows(ctx),
        SettingsSection::Remote => remote::rows(ctx),
        SettingsSection::Shortcuts => shortcuts::rows(ctx),
    }
}
