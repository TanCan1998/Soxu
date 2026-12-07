//! 7 分区表单渲染：每个控件都绑定到真实偏好补丁或既有工作台动作。

pub(super) mod agents;
pub(super) mod appearance;
pub(super) mod fonts;
pub(super) mod remote;
pub(super) mod security;
pub(super) mod shortcuts;
pub(super) mod workspace;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, Styled, WeakEntity, Window, div, px,
};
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

/// 以最宽标签为基准估算等宽分段的总宽度，包含每格水平留白。
pub(crate) fn compute_segmented_width(labels: &[&str], min_cell_px: f32) -> f32 {
    const ASCII_PX: f32 = 7.5;
    const WIDE_PX: f32 = 13.0;
    const HORIZONTAL_PADDING_PX: f32 = 18.0;

    let cell_width = labels
        .iter()
        .map(|label| {
            HORIZONTAL_PADDING_PX
                + label
                    .chars()
                    .map(|ch| if ch.is_ascii() { ASCII_PX } else { WIDE_PX })
                    .sum::<f32>()
        })
        .fold(min_cell_px, f32::max);
    (cell_width * labels.len() as f32).ceil()
}

/// 分区内「分段选择」行。最小宽度按单格传入。
pub(super) fn segmented_row(
    id: &'static str,
    title: &'static str,
    description: Option<&'static str>,
    labels: &'static [&'static str],
    selected: usize,
    min_cell_px: f32,
    on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let selected = selected.min(labels.len().saturating_sub(1));
    let total_width = compute_segmented_width(labels, min_cell_px);
    field_row(
        id,
        title,
        description,
        soxu_ui::components::Segmented::new(id, labels.iter().copied(), selected, px(total_width))
            .on_change(move |index, window, cx| on_change(index, window, cx)),
    )
}

/// 分区内「胶囊预设」多按钮组。
pub(super) fn chips_row(
    id: &'static str,
    title: &'static str,
    description: Option<&str>,
    labels: &[(&'static str, bool)],
    max_width: Option<Pixels>,
    on_click: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let mut group = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .when_some(max_width, |group, width| group.max_w(width))
        .gap(px(spacing::SPACE_1_PX));
    for (index, &(label, selected)) in labels.iter().enumerate() {
        let handler = on_click.clone();
        group = group.child(
            div()
                .flex_none()
                .debug_selector(move || format!("settings-chip:{id}:{index}:{selected}"))
                .child(
                    Button::new(label.to_string(), label)
                        .variant(if selected {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .on_click(move |window, cx| handler(index, window, cx)),
                ),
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

#[cfg(test)]
mod tests {
    use super::compute_segmented_width;
    use crate::i18n::wave_e2_text as e2;

    #[test]
    fn segmented_width_reserves_space_for_every_label() {
        let cases: &[(&[&str], f32, f32)] = &[
            (
                &[e2::THEME_DARK, e2::THEME_LIGHT, e2::THEME_SYSTEM],
                76.0,
                228.0,
            ),
            (&["Pure Black", "Pure Light", "Follow System"], 76.0, 347.0),
            (
                &[
                    e2::DENSITY_COMPACT,
                    e2::DENSITY_STANDARD,
                    e2::DENSITY_RELAXED,
                ],
                52.0,
                156.0,
            ),
            (&[e2::TIME_RELATIVE, e2::TIME_ABSOLUTE], 76.0, 152.0),
            (&["12", "13", "14", "15", "16", "17"], 34.0, 204.0),
            (&["11", "12", "13", "14", "15", "16", "17"], 32.0, 231.0),
        ];
        for &(labels, min_cell, expected) in cases {
            let total = compute_segmented_width(labels, min_cell);
            assert_eq!(total, expected, "{labels:?}");
            let cell = total / labels.len() as f32;
            assert!(cell >= min_cell);
            for label in labels {
                let ascii = label.chars().filter(char::is_ascii).count() as f32;
                let wide = label.chars().count() as f32 - ascii;
                assert!(cell >= 18.0 + 7.5 * ascii + 13.0 * wide, "{label}");
            }
        }
        assert_eq!(compute_segmented_width(&["A中"], 0.0), 39.0);
        assert_eq!(compute_segmented_width(&[], 76.0), 0.0);
    }
}
