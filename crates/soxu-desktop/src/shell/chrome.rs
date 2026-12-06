//! 壳层分域视图。动作经弱引用交回 WorkbenchShell，显示数据由各域独立比对。

use super::WorkbenchShell;
use crate::layout::{LayoutPlan, PanelVisibility, TitlebarLayout, chrome};
use crate::search;
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state::ThemeMode;
use crate::tokens::layout;
use crate::ui::state::{ToastLevel, WorkbenchAction};
use crate::ui::views::{ShellFocusHandles, WorkbenchHost};
use crate::ui::window_controls::{self, WindowChromePlan, WindowControls, current_platform};
use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    WeakEntity, Window, div, prelude::*, px,
};
use soxu_ui::Icon;
use soxu_ui::components::{Button, ButtonVariant, HoverExpandDock, IconButton};

mod sidebar;
mod statusbar;
pub(super) use sidebar::{PanelSlide, SidebarSlide, SidebarView};
pub(super) use statusbar::{StatusbarState, StatusbarView};

#[derive(Clone)]
pub(crate) struct ChromeActions(WeakEntity<WorkbenchShell>);

impl ChromeActions {
    pub(super) fn new(cx: &Context<WorkbenchShell>) -> Self {
        Self(cx.weak_entity())
    }

    pub(crate) fn send(&self, action: WorkbenchAction, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |shell, cx| shell.dispatch_workbench(action, window, cx));
    }

    pub(crate) fn control(
        &self,
        action: WorkbenchAction,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let actions = self.clone();
        move |window, cx| actions.send(action.clone(), window, cx)
    }
}

#[derive(PartialEq)]
pub(super) struct TitlebarState {
    pub(super) sidebar_visible: bool,
    pub(super) left_drawer_open: bool,
    pub(super) inspector_visible: bool,
    pub(super) workspace: Option<String>,
    pub(super) theme: ThemeMode,
    pub(super) brand: String,
    pub(super) palette: Palette,
}

pub(super) struct TitlebarView {
    actions: ChromeActions,
    focus: ShellFocusHandles,
    controls: Entity<WindowControls>,
    state: Option<TitlebarState>,
    _activation: Subscription,
}

impl TitlebarView {
    pub(super) fn new(
        actions: ChromeActions,
        focus: ShellFocusHandles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let controls = cx.new(|cx| WindowControls::new(window, cx));
        Self {
            actions,
            focus,
            controls,
            state: None,
            _activation: cx.observe_window_activation(window, |_, _, cx| cx.notify()),
        }
    }

    #[cfg(test)]
    pub(super) fn displayed_palette(&self) -> Option<Palette> {
        self.state.as_ref().map(|state| state.palette)
    }

    pub(super) fn sync(&mut self, state: TitlebarState, cx: &mut Context<Self>) {
        if self.state.as_ref() != Some(&state) {
            self.state = Some(state);
            cx.notify();
        }
    }
}

impl Render for TitlebarView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(_cx.entity_id());
        let Some(state) = self.state.as_ref() else {
            return div();
        };
        let palette = &state.palette;
        let mac_like = cfg!(target_os = "macos");
        let inset = if mac_like {
            layout::MACOS_TRAFFIC_LIGHTS_INSET_PX
        } else {
            0.0
        };
        let window_width = window.viewport_size().width.as_f32();
        let titlebar = TitlebarLayout::for_width((window_width - inset).max(0.0));
        let plan = WindowChromePlan::resolve(
            current_platform(),
            matches!(
                window.window_decorations(),
                gpui::Decorations::Client { .. }
            ),
        );
        let sidebar_visible = match LayoutPlan::for_width(window_width).sidebar {
            PanelVisibility::Docked => state.sidebar_visible,
            PanelVisibility::Drawer | PanelVisibility::Hidden => state.left_drawer_open,
        };
        let toggle_sidebar = IconButton::new("tb-sidebar", Icon::PanelLeft, "切换左侧栏")
            .focus(self.focus.sidebar.clone())
            .selected(sidebar_visible)
            .on_click(self.actions.control(WorkbenchAction::ToggleSidebar));
        let brand = div()
            .flex()
            .items_center()
            .flex_none()
            .w(px(titlebar.left_width))
            .gap(px(chrome::CLUSTER_GAP_PX))
            .pl(px(chrome::LEFT_INSET_PX))
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "titlebar-sidebar-toggle".into())
                    .child(toggle_sidebar),
            )
            .when(titlebar.show_brand, |row| {
                row.child(
                    div()
                        .flex_none()
                        .w(px(chrome::BRAND_WIDTH_PX))
                        .child(state.brand.clone()),
                )
            })
            .when(titlebar.show_workspace_capsule, |row| {
                row.child(
                    div()
                        .min_w_0()
                        .max_w(px(chrome::CAPSULE_MAX_WIDTH_PX))
                        .truncate()
                        .child(
                            state
                                .workspace
                                .clone()
                                .unwrap_or_else(|| "未选择工作区".to_owned()),
                        ),
                )
            });
        let search = if titlebar.search_icon_only {
            IconButton::new("tb-search-icon", Icon::Search, "搜索会话、文件与命令")
                .focus(self.focus.search_trigger.clone())
                .on_click(self.actions.control(WorkbenchAction::OpenSearch))
                .into_any_element()
        } else {
            Button::new("tb-search-trigger", search::TRIGGER_PLACEHOLDER)
                .variant(ButtonVariant::Secondary)
                .focus(self.focus.search_trigger.clone())
                .leading(Icon::Search)
                .kbd(search::open_chord_label(mac_like))
                .on_click(self.actions.control(WorkbenchAction::OpenSearch))
                .into_any_element()
        };
        let theme_icon = match state.theme {
            ThemeMode::Dark => Icon::Moon,
            ThemeMode::Light => Icon::Sun,
            ThemeMode::System => Icon::Square,
        };
        let dock = HoverExpandDock::new("tb-tools", Icon::LayoutGrid, "更多工具").child(
            IconButton::new("tb-scheduler", Icon::Info, "自动化调度").on_click(
                self.actions.control(WorkbenchAction::Notify {
                    level: ToastLevel::Warning,
                    title: "自动化调度面板尚未接入".to_owned(),
                    detail: None,
                }),
            ),
        );
        div()
            .flex()
            .items_center()
            .h_full()
            .w_full()
            .bg(palette.surface_sidebar)
            .border_b_1()
            .border_color(palette.border_hairline)
            .child(div().w(px(inset)).flex_none())
            .child(brand)
            .child(window_controls::drag_slot(
                "tb-drag-left",
                titlebar.left_gap,
                plan,
            ))
            .child(
                div()
                    .w(px(titlebar.search_width))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .overflow_hidden()
                    .child(search),
            )
            .child(window_controls::drag_slot(
                "tb-drag-right",
                titlebar.right_gap,
                plan,
            ))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .w(px(titlebar.dock_width))
                    .gap(px(chrome::CLUSTER_GAP_PX))
                    .child(
                        IconButton::new("tb-settings", Icon::Settings, "设置")
                            .focus(self.focus.settings.clone())
                            .on_click(self.actions.control(WorkbenchAction::OpenSettings)),
                    )
                    .child(
                        IconButton::new("tb-inspector", Icon::PanelRight, "切换右侧栏")
                            .focus(self.focus.inspector.clone())
                            .selected(state.inspector_visible)
                            .on_click(self.actions.control(WorkbenchAction::ToggleInspector)),
                    )
                    .when(!titlebar.dock_compact, |row| {
                        row.child(
                            IconButton::new("tb-theme", theme_icon, "切换主题")
                                .on_click(self.actions.control(WorkbenchAction::CycleTheme)),
                        )
                    })
                    .child(dock),
            )
            .child(window_controls::drag_slot(
                "tb-drag-controls",
                chrome::DOCK_TO_CONTROLS_GAP_PX,
                plan,
            ))
            .child(self.controls.clone())
    }
}
