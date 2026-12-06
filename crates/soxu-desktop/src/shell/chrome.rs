//! 壳层分域视图。动作经弱引用交回 WorkbenchShell，显示数据由各域独立比对。

use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, Div, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, WeakEntity, Window, div, prelude::*, px, uniform_list,
};
use soxu_ui::Icon;
use soxu_ui::components::{
    Badge, BadgeTone, Button, ButtonVariant, HoverExpandDock, IconButton, StatusDot,
};
use soxu_ui::motion::{FrameClock, Pulse, WidthTween};

use super::WorkbenchShell;
use crate::daemon::{ConnectionState, DaemonStatus, SnapshotCounts};
use crate::layout::{LayoutPlan, PanelVisibility, TitlebarLayout, chrome};
use crate::search;
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state::ThemeMode;
use crate::tokens::{layout, motion, radius, sizing, spacing, typography};
use crate::ui::state::{Density, ToastLevel, WorkbenchAction};
use crate::ui::tree::{SidebarRow, SidebarRowKind, TreeStatus};
use crate::ui::views::{ShellFocusHandles, WorkbenchHost};
use crate::ui::widgets::{status_color, status_dot};
use crate::ui::window_controls::{self, WindowChromePlan, WindowControls, current_platform};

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

pub(super) struct SidebarView {
    actions: ChromeActions,
    rows: std::rc::Rc<[SidebarRow]>,
    has_running_selection: bool,
    density: Density,
    palette: Palette,
    import_history_open: bool,
}

impl SidebarView {
    pub(super) fn new(actions: ChromeActions, palette: Palette) -> Self {
        Self {
            actions,
            rows: Default::default(),
            has_running_selection: false,
            density: Density::default(),
            palette,
            import_history_open: false,
        }
    }

    #[cfg(test)]
    pub(super) fn displayed_palette(&self) -> Palette {
        self.palette
    }

    pub(super) fn sync(
        &mut self,
        rows: &[SidebarRow],
        density: Density,
        palette: Palette,
        import_history_open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.rows.as_ref() != rows
            || self.density != density
            || self.palette != palette
            || self.import_history_open != import_history_open
        {
            self.import_history_open = import_history_open;
            if self.rows.as_ref() != rows {
                self.has_running_selection = rows
                    .iter()
                    .any(|row| row.active && row.status == TreeStatus::Running);
                self.rows = std::rc::Rc::from(rows);
            }
            self.density = density;
            self.palette = palette;
            cx.notify();
        }
    }
}

impl Render for SidebarView {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(_cx.entity_id());
        let palette = self.palette;
        let density = self.density;
        let rows = self.rows.clone();
        let actions = self.actions.clone();
        let list = uniform_list("sidebar-project-tree", rows.len(), move |range, _, _| {
            rows.get(range)
                .into_iter()
                .flatten()
                .map(|row| sidebar_row(row, density, &palette, &actions))
                .collect()
        })
        .flex_1()
        .min_h_0()
        .min_w_0();
        div()
            .debug_selector(|| "sidebar-view".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(palette.surface_sidebar)
            .border_r_1()
            .border_color(palette.border_hairline)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(sizing::TITLEBAR_HEIGHT_PX))
                    .px(px(spacing::SPACE_3_PX))
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_tertiary)
                    .child("快速对话与项目树")
                    .child(
                        IconButton::new("sidebar-new", Icon::Plus, "新建快速对话")
                            .on_click(self.actions.control(WorkbenchAction::CreateQuickChat)),
                    ),
            )
            .child(
                div().px(px(spacing::SPACE_2_PX)).child(
                    Button::new("sidebar-open-workspace", "打开工作区…")
                        .variant(ButtonVariant::Secondary)
                        .leading(Icon::Plus)
                        .on_click(self.actions.control(WorkbenchAction::OpenWorkspace)),
                ),
            )
            .child(list)
            .child(
                div()
                    .flex_none()
                    .px(px(spacing::SPACE_2_PX))
                    .pb(px(spacing::SPACE_2_PX))
                    .child(
                        Button::new("sidebar-import-history", "导入本地历史")
                            .variant(ButtonVariant::Ghost)
                            .leading(Icon::History)
                            .on_click(self.actions.control(WorkbenchAction::ToggleImportHistory)),
                    ),
            )
            .when(self.import_history_open, |column| {
                column.child(
                    div()
                        .debug_selector(|| "sidebar-import-empty".into())
                        .flex_none()
                        .mx(px(spacing::SPACE_2_PX))
                        .mb(px(spacing::SPACE_2_PX))
                        .p(px(spacing::SPACE_2_PX))
                        .rounded(px(radius::RADIUS_SM_PX))
                        .border_1()
                        .border_color(palette.border_subtle)
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(crate::i18n::text::IMPORT_EMPTY),
                )
            })
    }
}

fn sidebar_row(
    row: &SidebarRow,
    density: Density,
    palette: &Palette,
    actions: &ChromeActions,
) -> gpui::AnyElement {
    let action = match &row.kind {
        SidebarRowKind::QuickChatGroup => WorkbenchAction::ToggleTreeNode("quick-chat".into()),
        SidebarRowKind::ArchivedGroup => WorkbenchAction::ToggleTreeNode("archived".into()),
        SidebarRowKind::Project { project_id } => {
            WorkbenchAction::ToggleTreeNode(format!("project:{project_id}"))
        }
        SidebarRowKind::Workspace { workspace_id, .. } => {
            WorkbenchAction::ActivateWorkspace(workspace_id.clone())
        }
        SidebarRowKind::QuickChat { chat_id } => WorkbenchAction::ActivateSession(chat_id.clone()),
        SidebarRowKind::ArchivedWorkspace { workspace_id } => {
            WorkbenchAction::SetWorkspaceArchived {
                workspace_id: workspace_id.clone(),
                archived: false,
            }
        }
        SidebarRowKind::ArchivedSession { session_id } => WorkbenchAction::SetSessionArchived {
            session_id: session_id.clone(),
            archived: false,
        },
        SidebarRowKind::Empty { .. } => {
            return div()
                .h(px(density.row_height()))
                .px(px(spacing::SPACE_2_PX))
                .text_color(palette.text_tertiary)
                .child(row.label.clone())
                .into_any_element();
        }
    };
    let archive_action = match &row.kind {
        SidebarRowKind::QuickChat { chat_id } => Some(WorkbenchAction::SetSessionArchived {
            session_id: chat_id.clone(),
            archived: true,
        }),
        SidebarRowKind::Workspace { workspace_id, .. } => {
            Some(WorkbenchAction::SetWorkspaceArchived {
                workspace_id: workspace_id.clone(),
                archived: true,
            })
        }
        _ => None,
    };
    let mut button = Button::new(SharedString::from(row.id()), row.label.clone())
        .variant(if row.active {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Ghost
        })
        .on_click(actions.control(action));
    if row.expandable {
        button = button.leading(if row.expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        });
    }
    div()
        .debug_selector(|| format!("sidebar-row:{}", row.id()))
        .h(px(density.row_height()))
        .flex()
        .items_center()
        .gap(px(spacing::SPACE_1_PX))
        .pl(px(if row.depth == 0 {
            spacing::SPACE_2_PX
        } else {
            spacing::SPACE_4_PX
        }))
        .child(status_dot(status_color(row.status, palette), row.active))
        .child(div().flex_1().min_w_0().overflow_hidden().child(button))
        .children(
            row.badge
                .map(|count| Badge::new(count.to_string(), BadgeTone::Accent)),
        )
        .children(archive_action.map(|action| {
            IconButton::new(
                SharedString::from(format!("row-archive:{}", row.id())),
                Icon::X,
                "归档",
            )
            .on_click(actions.control(action))
        }))
        .into_any_element()
}

pub(super) struct PanelSlide {
    width: WidthTween,
    target: f32,
    clock: FrameClock,
}

impl PanelSlide {
    pub(super) fn new(width: f32) -> Self {
        Self {
            width: Self::settled_width(width, Instant::now()),
            target: width,
            clock: FrameClock::default(),
        }
    }

    fn settled_width(width: f32, now: Instant) -> WidthTween {
        WidthTween::new(width, Duration::from_millis(motion::PANEL_DURATION_MS), now)
    }

    pub(super) fn advance(
        &mut self,
        target: f32,
        immediate: bool,
        window: &Window,
        cx: &App,
    ) -> f32 {
        let now = cx.background_executor().now();
        if self.target != target {
            self.target = target;
            self.width.retarget(target, now);
            self.clock.lease(now);
        }
        let width = self.width.width(now, false);
        if !immediate && (width - target).abs() > 0.01 && self.clock.tick(now, window, cx) {
            return width;
        }
        self.clock.release();
        self.width = Self::settled_width(target, now);
        target
    }
}

pub(super) struct SidebarSlide {
    slide: PanelSlide,
    pulse: Entity<Pulse>,
}

impl SidebarSlide {
    pub(super) fn new(width: f32, palette: Palette, window: &mut Window, cx: &mut App) -> Self {
        Self {
            slide: PanelSlide::new(width),
            pulse: cx.new(|cx| Pulse::new(palette.semantic_success, window, cx)),
        }
    }

    pub(super) fn render(
        &mut self,
        tree: &Entity<SidebarView>,
        target: f32,
        content_width: f32,
        reduced: bool,
        window: &Window,
        cx: &mut App,
    ) -> Option<Div> {
        let width = self.slide.advance(target, reduced, window, cx);
        if width <= 0.01 && target == 0.0 {
            return None;
        }
        let active = tree.read(cx).has_running_selection;
        let color = tree.read(cx).palette.semantic_success;
        let reduced = reduced || cx.reduce_motion();
        self.pulse
            .update(cx, |pulse, cx| pulse.set(active, reduced, color, cx));
        let mut fixed = div().w(px(content_width)).h_full().flex_none();
        // GPUI 裁剪掩码随过渡变化，恒宽保持文本布局的宽度，静止后才复用缓存。
        Some(
            div()
                .relative()
                .overflow_hidden()
                .w(px(width))
                .h_full()
                .flex_none()
                .child(tree.clone().cached(fixed.style().clone()))
                .when(active, |sidebar| {
                    sidebar.child(
                        div()
                            .absolute()
                            .top(px(spacing::SPACE_4_PX))
                            .right(px(spacing::SPACE_8_PX))
                            .child(self.pulse.clone()),
                    )
                }),
        )
    }
}

#[derive(PartialEq)]
pub(super) struct StatusbarState {
    state: ConnectionState,
    message: String,
    counts: SnapshotCounts,
    requests: usize,
    latest_seq: Option<u64>,
    palette: Palette,
}

impl StatusbarState {
    pub(super) fn new(
        status: &DaemonStatus,
        i18n: &crate::i18n::I18n,
        requests: usize,
        palette: Palette,
    ) -> Self {
        Self {
            state: status.state.clone(),
            message: status.status_text(i18n),
            counts: status.counts,
            requests,
            latest_seq: status.latest_seq,
            palette,
        }
    }
}

pub(super) struct StatusbarView {
    actions: ChromeActions,
    state: Option<StatusbarState>,
}

impl StatusbarView {
    pub(super) fn new(actions: ChromeActions) -> Self {
        Self {
            actions,
            state: None,
        }
    }

    #[cfg(test)]
    pub(super) fn displayed_palette(&self) -> Option<Palette> {
        self.state.as_ref().map(|state| state.palette)
    }

    pub(super) fn sync(&mut self, state: StatusbarState, cx: &mut Context<Self>) {
        if self.state.as_ref() != Some(&state) {
            self.state = Some(state);
            cx.notify();
        }
    }
}

impl Render for StatusbarView {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(_cx.entity_id());
        let Some(state) = self.state.as_ref() else {
            return div();
        };
        let palette = state.palette;
        let tone = match state.state {
            ConnectionState::Offline => BadgeTone::Danger,
            ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => BadgeTone::Accent,
            ConnectionState::Online => BadgeTone::Success,
            ConnectionState::NeedsPairing => BadgeTone::Warning,
        };
        let online = matches!(state.state, ConnectionState::Online);
        let counts = state.counts;
        div()
            .flex()
            .items_center()
            .size_full()
            .overflow_hidden()
            .gap(px(spacing::SPACE_3_PX))
            .px(px(spacing::SPACE_3_PX))
            .bg(palette.surface_sidebar)
            .border_t_1()
            .border_color(palette.border_hairline)
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "statusbar-refresh".into())
                    .child(
                        Button::new("statusbar-refresh", "刷新")
                            .variant(ButtonVariant::Ghost)
                            .on_click(self.actions.control(WorkbenchAction::RefreshSnapshot)),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .child(StatusDot::new(tone, state.message.clone())),
            )
            .when(!online, |bar| {
                bar.child(
                    Button::new("statusbar-reconnect", "重试连接")
                        .variant(ButtonVariant::Ghost)
                        .on_click(self.actions.control(WorkbenchAction::ReconnectDaemon)),
                )
            })
            // 在线与离线都必须显示真实计数：离线只是连接断开，不是没有数据。
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_secondary)
                    .child(format!(
                        "项目 {} / 工作区 {} / 会话 {} / 待审批 {}",
                        counts.projects,
                        counts.workspaces,
                        counts.sessions,
                        counts.pending_approvals
                    )),
            )
            .when_some(state.latest_seq, |bar, seq| {
                bar.child(
                    div()
                        .flex_none()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(format!("事件 {seq}")),
                )
            })
            .child(Badge::new(
                format!("在途请求 {}", state.requests),
                BadgeTone::Neutral,
            ))
    }
}
