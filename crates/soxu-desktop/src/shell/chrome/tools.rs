//! 标题栏工具坞：菜单浮层挂在窗口层，避免影响控制簇命中区域。

use gpui::{
    InteractiveElement as _, IntoElement, ParentElement, Styled, anchored, deferred, div, point, px,
};
use soxu_ui::components::{Button, ButtonVariant, HoverExpandDock};
use soxu_ui::{Icon, Palette, sp};

use super::{ChromeActions, TitlebarLabels};
use crate::layout::chrome;
use crate::modals::ModalKind;
use crate::settings::SettingsSection;
use crate::tokens::{radius, sizing, spacing, z_index};
use crate::ui::state::WorkbenchAction;

pub(super) fn dock(
    actions: &ChromeActions,
    labels: &TitlebarLabels,
    palette: &Palette,
    compact: bool,
) -> impl IntoElement {
    let [route, schedules, pair, history, commit] = labels.entries.clone();
    let route_actions = actions.clone();
    let schedule_actions = actions.clone();
    let history_actions = actions.clone();
    let entry = |id: &'static str, label: gpui::SharedString, icon: Icon| {
        Button::new(id, label)
            .variant(ButtonVariant::Ghost)
            .leading(icon)
    };
    let panel = div()
        .id("topbar-tools-menu")
        .flex()
        .flex_col()
        .min_w(px(chrome::SEARCH_WIDTH_REGULAR_PX))
        .p(sp(spacing::SPACE_1_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.surface_floating)
        .child(
            entry("tb-route-diagnostics", route, Icon::Plug).on_click(move |window, cx| {
                route_actions.send(WorkbenchAction::OpenSettings, window, cx);
                route_actions.send(
                    WorkbenchAction::SelectSettingsSection(SettingsSection::Agents),
                    window,
                    cx,
                );
            }),
        )
        .child(
            entry("tb-scheduler", schedules, Icon::Clock).on_click(move |window, cx| {
                let _ = schedule_actions
                    .0
                    .update(cx, |shell, cx| shell.open_schedules(window, cx));
            }),
        )
        .child(
            entry("tb-pair", pair, Icon::QrCode)
                .on_click(actions.control(WorkbenchAction::OpenModal(ModalKind::Pairing))),
        )
        .child(
            entry("tb-history", history, Icon::History).on_click(move |window, cx| {
                let _ = history_actions
                    .0
                    .update(cx, |shell, cx| shell.open_history_from_titlebar(window, cx));
            }),
        )
        .child(
            entry("tb-commit", commit, Icon::GitCommitHorizontal)
                .on_click(actions.control(WorkbenchAction::OpenModal(ModalKind::Commit))),
        )
        .children(compact.then(|| {
            entry("tb-theme-compact", labels.theme.clone(), Icon::Monitor)
                .on_click(actions.control(WorkbenchAction::CycleTheme))
        }));
    div().flex_none().w(px(chrome::TITLEBAR_BUTTON_PX)).child(
        HoverExpandDock::new("tb-tools", Icon::LayoutGrid, labels.tools.clone()).child(
            deferred(
                anchored()
                    .offset(point(px(0.0), px(sizing::TITLEBAR_HEIGHT_PX)))
                    .snap_to_window()
                    .child(panel),
            )
            .with_priority(z_index::FLOATING as usize),
        ),
    )
}
