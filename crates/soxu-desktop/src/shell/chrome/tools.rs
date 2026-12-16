//! 标题栏工具坞：菜单浮层挂在窗口层，避免影响控制簇命中区域。

use gpui::{
    Anchor, InteractiveElement as _, IntoElement, ParentElement, Styled, anchored, deferred, div,
    point, px,
};
use soxu_ui::components::{Button, ButtonVariant, HoverExpandDock};
use soxu_ui::{Icon, Palette, sp};

use super::{ChromeActions, TitlebarLabels};
use crate::layout::chrome;
use crate::layout::{Breakpoint, TitlebarLayout};
use crate::modals::ModalKind;
use crate::settings::SettingsSection;
use crate::tokens::{radius, sizing, spacing, z_index};
use crate::ui::state::WorkbenchAction;

pub(super) fn dock(
    actions: &ChromeActions,
    labels: &TitlebarLabels,
    palette: &Palette,
    compact: bool,
    titlebar: &TitlebarLayout,
) -> impl IntoElement {
    let [route, schedules, pair, history, commit] = labels.entries.clone();
    let route_actions = actions.clone();
    let schedule_actions = actions.clone();
    let history_actions = actions.clone();
    let wide = titlebar.breakpoint == Breakpoint::Wide;
    let entry = |id: &'static str, label: gpui::SharedString, icon: Icon| {
        Button::new(id, label)
            .variant(ButtonVariant::Ghost)
            .leading(icon)
    };
    let mut panel = div()
        .id("topbar-tools-menu")
        .debug_selector(|| "topbar-tools-menu".into())
        .flex()
        .occlude()
        .flex_none()
        .p(sp(spacing::SPACE_1_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.surface_floating);
    panel = if wide {
        panel.flex_row()
    } else {
        // pages/01 §1.2：`< 1024px` 悬停工具坞转为下拉胶囊浮层。
        panel.flex_col().w(px(chrome::SEARCH_WIDTH_REGULAR_PX))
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
    // 延迟绘制并锚定在触发键右缘：宽屏向左横展、窄屏向下展开，控制簇始终不被覆盖。
    let right_edge = titlebar.right_cluster_left() + chrome::TITLEBAR_BUTTON_PX;
    let top = (sizing::TITLEBAR_HEIGHT_PX - sizing::STATUSBAR_HEIGHT_PX) / 2.0;
    let dock =
        HoverExpandDock::new("tb-tools", Icon::LayoutGrid, labels.tools.clone()).child(panel);
    let dock = if wide { dock } else { dock.panel_below() };
    div()
        .debug_selector(|| "titlebar-tools".into())
        .relative()
        .flex_none()
        .size(px(chrome::TITLEBAR_BUTTON_PX))
        .child(
            deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .position(point(px(right_edge), px(top)))
                    .snap_to_window_with_margin(px(spacing::SPACE_2_PX))
                    .child(dock),
            )
            .with_priority(z_index::POPOVER as usize),
        )
}
