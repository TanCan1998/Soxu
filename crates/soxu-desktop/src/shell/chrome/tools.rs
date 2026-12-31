//! 标题栏工具坞：菜单浮层挂在窗口层，避免影响控制簇命中区域。

use gpui::{
    Anchor, InteractiveElement as _, IntoElement, ParentElement, Styled, anchored, deferred, div,
    point, px,
};
use soxu_ui::components::{Button, ButtonSize, ButtonVariant, HoverExpandDock};
use soxu_ui::{Icon, Palette, rhythm};

use super::{ChromeActions, TitlebarLabels};
use crate::layout::chrome;
use crate::layout::{Breakpoint, TitlebarLayout};
use crate::modals::ModalKind;
use crate::settings::SettingsSection;
use crate::tokens::{radius, sizing, z_index};
use crate::ui::state::WorkbenchAction;

/// 触发键在窗口坐标系中的右缘：标题栏布局按 `width - inset` 计算，锚点必须补回
/// macOS 红绿灯左内边距，否则浮层触发键会与实际标题栏按钮错位。
fn dock_anchor_right_edge(titlebar: &TitlebarLayout, inset: f32) -> f32 {
    inset + titlebar.right_cluster_left() + chrome::TITLEBAR_BUTTON_PX
}

/// 工具坞锚点纵坐标：触发键在 42px 标题栏内垂直居中（`(42 - 32) / 2 = 5px`）。
fn dock_anchor_top() -> f32 {
    (sizing::TITLEBAR_HEIGHT_PX - chrome::TITLEBAR_BUTTON_PX) / 2.0
}

pub(super) fn dock(
    actions: &ChromeActions,
    labels: &TitlebarLabels,
    palette: &Palette,
    compact: bool,
    titlebar: &TitlebarLayout,
    inset: f32,
    drawer_occluded: bool,
) -> impl IntoElement {
    // 抽屉挂载期间只在正常标题栏层保留静态图标；不创建可命中、可聚焦或延迟绘制的工具坞。
    let slot = div()
        .debug_selector(|| "titlebar-tools".into())
        .relative()
        .flex_none()
        .size(px(chrome::TITLEBAR_BUTTON_PX));
    if drawer_occluded {
        return slot
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::LayoutGrid.render(16.0, palette.text_secondary));
    }
    let [route, schedules, pair, history, commit] = labels.entries.clone();
    let route_actions = actions.clone();
    let schedule_actions = actions.clone();
    let history_actions = actions.clone();
    let wide = titlebar.breakpoint == Breakpoint::Wide;
    let entry = |id: &'static str, label: gpui::SharedString, icon: Icon| {
        let button = Button::new(id, label)
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Md)
            .leading(icon);
        if wide {
            button
        } else {
            button.align_left().full_width()
        }
    };
    let mut panel = div()
        .id("topbar-tools-menu")
        .debug_selector(|| "topbar-tools-menu".into())
        .flex()
        .occlude()
        .flex_none()
        .px(px(rhythm::GAP_INNER_PX))
        .gap(px(rhythm::GAP_TIGHT_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .border_1()
        .border_color(palette.border_strong)
        .bg(palette.surface_floating)
        .shadow(soxu_ui::theme::elevation::float_elevation(palette));
    panel = if wide {
        panel.flex_row().items_center().h(px(rhythm::BAR_HEIGHT_PX))
    } else {
        // pages/01 §1.2：`< 1024px` 悬停工具坞转为下拉胶囊浮层。
        panel
            .flex_col()
            .py(px(rhythm::GAP_TIGHT_PX))
            .w(px(chrome::SEARCH_WIDTH_REGULAR_PX))
    };
    let panel = panel
        .child(div().debug_selector(|| "dock-entry-route".into()).child(
            entry("tb-route-diagnostics", route, Icon::Plug).on_click(move |window, cx| {
                route_actions.send(WorkbenchAction::OpenSettings, window, cx);
                route_actions.send(
                    WorkbenchAction::SelectSettingsSection(SettingsSection::Agents),
                    window,
                    cx,
                );
            }),
        ))
        .child(div().debug_selector(|| "dock-schedule-entry".into()).child(
            entry("tb-scheduler", schedules, Icon::Clock).on_click(move |window, cx| {
                let _ = schedule_actions
                    .0
                    .update(cx, |shell, cx| shell.open_schedules(window, cx));
            }),
        ))
        .child(
            div().debug_selector(|| "dock-entry-pair".into()).child(
                entry("tb-pair", pair, Icon::QrCode)
                    .on_click(actions.control(WorkbenchAction::OpenModal(ModalKind::Pairing))),
            ),
        )
        .child(div().debug_selector(|| "dock-entry-history".into()).child(
            entry("tb-history", history, Icon::History).on_click(move |window, cx| {
                let _ = history_actions
                    .0
                    .update(cx, |shell, cx| shell.open_history_from_titlebar(window, cx));
            }),
        ))
        .child(
            div().debug_selector(|| "dock-entry-commit".into()).child(
                entry("tb-commit", commit, Icon::GitCommitHorizontal)
                    .on_click(actions.control(WorkbenchAction::OpenModal(ModalKind::Commit))),
            ),
        )
        .children(compact.then(|| {
            entry("tb-theme-compact", labels.theme.clone(), Icon::Monitor)
                .on_click(actions.control(WorkbenchAction::CycleTheme))
        }));
    // 两档均从触发键下方展开：延迟绘制脱离标题栏布局，不遮挡搜索输入。
    let right_edge = dock_anchor_right_edge(titlebar, inset);
    let top = dock_anchor_top();
    let dock = HoverExpandDock::new("tb-tools", Icon::LayoutGrid, labels.tools.clone())
        .panel_below()
        .child(panel);
    slot.child(
        deferred(
            anchored()
                .anchor(Anchor::TopRight)
                .position(point(px(right_edge), px(top)))
                .snap_to_window_with_margin(px(rhythm::GAP_TIGHT_PX))
                .child(dock),
        )
        .with_priority(z_index::POPOVER as usize),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// macOS 红绿灯左内边距必须计入锚点，且不同 `inset` 下右缘仍与窗口控制簇预留区一致。
    #[test]
    fn dock_anchor_top_centers_trigger_inside_titlebar() {
        assert_eq!(dock_anchor_top(), 5.0);
        assert_eq!(
            dock_anchor_top() + chrome::TITLEBAR_BUTTON_PX,
            crate::tokens::sizing::TITLEBAR_HEIGHT_PX - dock_anchor_top(),
            "触发键上下留白必须对称"
        );
    }

    #[test]
    fn dock_anchor_includes_macos_traffic_light_inset() {
        for (window_width, inset) in [
            (360.0_f32, 0.0_f32),
            (520.0, crate::tokens::layout::MACOS_TRAFFIC_LIGHTS_INSET_PX),
            (800.0, 0.0),
            (800.0, crate::tokens::layout::MACOS_TRAFFIC_LIGHTS_INSET_PX),
            (1280.0, 0.0),
            (1280.0, crate::tokens::layout::MACOS_TRAFFIC_LIGHTS_INSET_PX),
        ] {
            let titlebar = TitlebarLayout::for_width((window_width - inset).max(0.0));
            let expected = window_width
                - (titlebar.dock_width
                    + chrome::DOCK_TO_CONTROLS_GAP_PX
                    + chrome::WINDOW_CONTROL_SEPARATOR_PX
                    + chrome::WINDOW_CONTROL_CLUSTER_WIDTH_PX)
                + chrome::TITLEBAR_BUTTON_PX;
            let actual = dock_anchor_right_edge(&titlebar, inset);
            assert!(
                (actual - expected).abs() <= 0.01,
                "width={window_width} inset={inset}: {actual} vs {expected}"
            );
            let placeholder_left = inset + titlebar.right_cluster_left();
            assert!(
                (actual - placeholder_left - chrome::TITLEBAR_BUTTON_PX).abs() <= 0.01,
                "width={window_width} inset={inset}: 锚点须与标题栏占位按钮右缘一致"
            );
        }
    }
}
