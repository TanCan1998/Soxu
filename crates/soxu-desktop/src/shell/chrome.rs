//! 壳层分域视图。动作经弱引用交回 WorkbenchShell，显示数据由各域独立比对。

use super::WorkbenchShell;
use crate::i18n::{I18n, MsgKey};
use crate::layout::{LayoutPlan, PanelVisibility, TitlebarLayout, chrome};
use crate::search;
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state::ThemeMode;
use crate::tokens::layout;
use crate::ui::state::WorkbenchAction;
use crate::ui::views::{ShellFocusHandles, WorkbenchHost};
use crate::ui::window_controls::{self, WindowChromePlan, WindowControls, current_platform};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use soxu_ui::components::IconButton;
use soxu_ui::sp;
use soxu_ui::{Icon, TypographyExt, rhythm};

mod sidebar;
mod statusbar;
mod tools;
#[cfg(test)]
pub(crate) use sidebar::sidebar_surface;
pub(super) use sidebar::{PanelSlide, SidebarInbox, SidebarSlide, SidebarView};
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

    pub(crate) fn confirm_search_item(
        &self,
        id: String,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let shell = self.0.clone();
        move |window, cx| {
            let _ = shell.update(cx, |shell, cx| {
                let palette = shell.state.overlay.palette_mut();
                if palette.is_open() && palette.select(&id) {
                    shell.dispatch_workbench(WorkbenchAction::SearchConfirm, window, cx);
                }
            });
        }
    }

    pub(crate) fn control(
        &self,
        action: WorkbenchAction,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let actions = self.clone();
        move |window, cx| actions.send(action.clone(), window, cx)
    }

    /// 左栏「导入历史」直达诊断/历史透视器模态（与标题栏入口同一路径）。
    pub(crate) fn open_import_history(&self) -> impl Fn(&mut Window, &mut App) + 'static {
        let shell = self.0.clone();
        move |window, cx| {
            let _ = shell.update(cx, |shell, cx| shell.open_history_from_titlebar(window, cx));
        }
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
    pub(super) labels: TitlebarLabels,
}

#[derive(PartialEq)]
pub(super) struct TitlebarLabels {
    sidebar: SharedString,
    idle: SharedString,
    search: SharedString,
    compact_search: SharedString,
    search_icon: SharedString,
    tools: SharedString,
    theme: SharedString,
    settings: SharedString,
    inspector: SharedString,
    entries: [SharedString; 5],
}

impl TitlebarLabels {
    #[cfg(test)]
    pub(in crate::shell) fn search_label(&self) -> &str {
        self.search.as_ref()
    }

    pub(super) fn new(i18n: &I18n) -> Self {
        Self {
            sidebar: i18n.msg(MsgKey::ShellTitlebarToggleLeft),
            idle: i18n.msg(MsgKey::HeaderIdleWorkbench),
            search: i18n.msg(MsgKey::HeaderSearchPlaceholder),
            compact_search: i18n.msg(MsgKey::CommonSearch),
            search_icon: i18n.msg(MsgKey::ShellTitlebarCommandPalette),
            tools: i18n.msg(MsgKey::HeaderMoreTools),
            theme: i18n.msg(MsgKey::ShellTitlebarTheme),
            settings: i18n.msg(MsgKey::HeaderSettings),
            inspector: i18n.msg(MsgKey::ShellTitlebarToggleRight),
            entries: [
                i18n.msg(MsgKey::MagpieTitle),
                i18n.msg(MsgKey::SchedulesTitle),
                i18n.msg(MsgKey::HeaderPair),
                i18n.msg(MsgKey::ShellSidebarImportHistory),
                i18n.msg(MsgKey::PopupCommitTitle),
            ],
        }
    }
}

pub(super) struct TitlebarView {
    actions: ChromeActions,
    focus: ShellFocusHandles,
    controls: Entity<WindowControls>,
    theme_focus: FocusHandle,
    drawer_occluded: bool,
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
            theme_focus: cx.focus_handle(),
            drawer_occluded: false,
            state: None,
            _activation: cx.observe_window_activation(window, |_, _, cx| cx.notify()),
        }
    }

    #[cfg(test)]
    pub(super) fn displayed_palette(&self) -> Option<Palette> {
        self.state.as_ref().map(|state| state.palette)
    }

    #[cfg(test)]
    pub(in crate::shell) fn displayed_labels(&self) -> Option<&TitlebarLabels> {
        self.state.as_ref().map(|state| &state.labels)
    }

    /// 以抽屉实际挂载状态为准，含动画退场，禁止标题栏浮层越级。
    pub(super) fn set_drawer_occluded(&mut self, occluded: bool, cx: &mut Context<Self>) {
        if self.drawer_occluded != occluded {
            self.drawer_occluded = occluded;
            self.controls.update(cx, |controls, cx| {
                controls.set_drawer_occluded(occluded, cx)
            });
            cx.notify();
        }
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
        let show_tooltips = !self.drawer_occluded;
        let mac_like = cfg!(target_os = "macos");
        let inset = if mac_like {
            layout::MACOS_TRAFFIC_LIGHTS_INSET_PX
        } else {
            0.0
        };
        let window_width = window.viewport_size().width.as_f32();
        let plan = WindowChromePlan::resolve(
            current_platform(),
            matches!(
                window.window_decorations(),
                gpui::Decorations::Client { .. }
            ),
        );
        let titlebar = TitlebarLayout::for_width_with_controls(
            (window_width - inset).max(0.0),
            window_controls::cluster_width(window, plan),
        );
        let sidebar_visible = match LayoutPlan::for_width(window_width).sidebar {
            PanelVisibility::Docked => state.sidebar_visible,
            PanelVisibility::Drawer | PanelVisibility::Hidden => state.left_drawer_open,
        };
        let toggle_sidebar =
            IconButton::new("tb-sidebar", Icon::PanelLeft, state.labels.sidebar.clone())
                .focus(self.focus.sidebar.clone())
                .show_tooltip(show_tooltips)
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
                        .debug_selector(|| "titlebar-brand".into())
                        .w(px(chrome::BRAND_WIDTH_PX))
                        .whitespace_nowrap()
                        .text_title_app(palette, _cx)
                        .child(state.brand.clone()),
                )
            })
            .when(titlebar.show_workspace_capsule, |row| {
                row.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(px(rhythm::PILL_HEIGHT_PX))
                        .ml(px(chrome::BRAND_CAPSULE_GAP_PX - chrome::CLUSTER_GAP_PX))
                        .min_w_0()
                        .max_w(px(chrome::CAPSULE_MAX_WIDTH_PX))
                        .rounded(px(crate::theme::tokens::radius::RADIUS_PILL_PX))
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.surface_card)
                        .px(px(rhythm::PILL_PAD_X_PX))
                        .text_meta_app(palette, _cx)
                        .child(
                            div().min_w_0().truncate().child(
                                state
                                    .workspace
                                    .clone()
                                    .map(SharedString::from)
                                    .unwrap_or_else(|| state.labels.idle.clone()),
                            ),
                        ),
                )
            });
        let search = if titlebar.search_icon_only {
            IconButton::new(
                "tb-search-icon",
                Icon::Search,
                state.labels.search_icon.clone(),
            )
            .focus(self.focus.search_trigger.clone())
            .show_tooltip(show_tooltips)
            .on_click(self.actions.control(WorkbenchAction::OpenSearch))
            .into_any_element()
        } else {
            soxu_ui::components::Button::new(
                "tb-search-trigger",
                if titlebar.show_workspace_capsule {
                    state.labels.search.clone()
                } else {
                    state.labels.compact_search.clone()
                },
            )
            .variant(soxu_ui::components::ButtonVariant::Secondary)
            .size(soxu_ui::components::ButtonSize::Md)
            .bordered(palette.border_subtle)
            .full_width()
            .focus(self.focus.search_trigger.clone())
            .leading(Icon::Search)
            .kbd(search::open_chord_label(mac_like))
            .on_click(self.actions.control(WorkbenchAction::OpenSearch))
            .into_any_element()
        };
        let dock = tools::dock(
            &self.actions,
            &state.labels,
            palette,
            titlebar.dock_compact,
            &titlebar,
            inset,
            self.drawer_occluded,
        );
        let theme = soxu_ui::components::IconButton::new(
            "tb-theme",
            match state.theme {
                ThemeMode::Dark => Icon::Moon,
                ThemeMode::Light => Icon::Sun,
                ThemeMode::System => Icon::Monitor,
            },
            state.labels.theme.clone(),
        )
        .focus(self.theme_focus.clone())
        .show_tooltip(show_tooltips)
        .on_click(self.actions.control(WorkbenchAction::CycleTheme));
        div()
            .flex()
            .items_center()
            .h_full()
            .w_full()
            .bg(palette.surface_sidebar)
            .text_size(sp(crate::tokens::typography::TEXT_DESKTOP_BASE_PX))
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
                    .debug_selector(|| "titlebar-search-slot".into())
                    .w(px(titlebar.search_width))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .overflow_hidden()
                    // 32px 搜索胶囊：surface_card 纸面 + border_subtle 描边由 Secondary/Md 承载。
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
                    .child(dock)
                    .when(!titlebar.dock_compact, |row| row.child(theme))
                    .child(
                        IconButton::new(
                            "tb-settings",
                            Icon::Settings,
                            state.labels.settings.clone(),
                        )
                        .focus(self.focus.settings.clone())
                        .show_tooltip(show_tooltips)
                        .on_click(self.actions.control(WorkbenchAction::OpenSettings)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(|| "titlebar-inspector-toggle".into())
                            .child(
                                IconButton::new(
                                    "tb-inspector",
                                    Icon::PanelRight,
                                    state.labels.inspector.clone(),
                                )
                                .focus(self.focus.inspector.clone())
                                .show_tooltip(show_tooltips)
                                .selected(state.inspector_visible)
                                .on_click(self.actions.control(WorkbenchAction::ToggleInspector)),
                            ),
                    ),
            )
            .child(window_controls::drag_slot(
                "tb-drag-controls",
                chrome::DOCK_TO_CONTROLS_GAP_PX,
                plan,
            ))
            .child(self.controls.clone())
    }
}
