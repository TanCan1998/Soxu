//! 四栏自适应工作台壳层（Soxu #306：可交互壳层、全局状态与 Daemon 请求通道）。
//!
//! 结构（`pages/01-desktop-workbench.md` §1）：
//!
//! ```text
//! ┌ Titlebar (48px) ──────────────────────────────────────────────┐
//! ├ 左栏 (260px) ┬ 页签条 (40px) + 中栏 (canvas) ┬ 右栏 (380px) ──┤
//! ├ Statusbar (30px) ─────────────────────────────────────────────┤
//! └───────────────────────────────────────────────────────────────┘
//! ```
//!
//! 线程模型铁律：
//! - 渲染线程只读内存快照，零文件系统 / SQLite / Git / 子进程调用；
//! - UI → Daemon 请求经 [`DaemonConnection::request`] 非阻塞投递并拿回 `request_id`，
//!   结局从后台同一读循环回来，按 ID 分派到发起它的控件；
//! - 所有动作统一经过 [`ActionBus`]，副作用由 [`Effect`] 显式交给壳层执行。
//!
//! 主题短过渡：`Effect::SyncTheme` 记录「旧色板 → 新色板 + 起始时刻」，渲染时按
//! `tokens.motion.themeTransitionDuration`（340ms）与 `ease_out_expo` 逐帧混合；
//! 「减弱动效」只把插值直接推到终点（`t = 1`），**不影响主题本身是否生效**。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, prelude::*, px,
};

use crate::composer::render_for_window;
use crate::daemon::{
    ConnectionState, DaemonConnection, DaemonEndpoint, DaemonProjection, DaemonStatus,
    DaemonUpdate, RequestOutcome, RetryPolicy,
};
use crate::i18n::I18n;
use crate::layout::{PanelVisibility, WorkbenchGeometry};
use crate::preview::PreviewTimeline;
use crate::right_panel;
use crate::search::{SearchAction, SearchCatalog, SearchItem, SearchSection};
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state::{self};
use crate::timeline::TimelineView;
use crate::ui::requests::{PendingRequestKind, RequestResolution, RequestTracker};
use crate::ui::state::{
    ActionBus, ActionContext, Effect, ToastLevel, WorkbenchAction, WorkbenchState,
};
use crate::ui::tabs::{SessionTab, TabStatus};
use crate::ui::text_field::{TextField, TextFieldEvent};
use crate::ui::tree::SidebarRow;
use crate::ui::views::{self, ShellFocusHandles, WorkbenchHost};
use crate::ui::widgets::ease_out_expo;
use crate::ui::window_controls::{WindowChromePlan, WindowControls, current_platform};

use soxu_protocol::{RpcResultData, StateSnapshot};

/// 主题过渡的逐帧状态。
struct ThemeTransition {
    from: Palette,
    to: Palette,
    started: Instant,
}

/// 工作台壳层根视图。
pub struct WorkbenchShell {
    /// 可测试状态（面板/页签/覆盖层/Toast/外观）。
    pub(crate) state: WorkbenchState,
    /// 动作总线（记录最近动作，便于证据与回归）。
    bus: ActionBus,
    /// 覆盖层关闭后要还焦的句柄。
    focus_handles: ShellFocusHandles,
    /// i18n（语言切换即时生效）。
    i18n: I18n,
    /// 中栏主对话时间线（M5-A）。
    timeline: Entity<TimelineView>,
    /// 命令面板输入框。
    search_field: Entity<TextField>,
    /// 设置面板搜索框。
    settings_field: Entity<TextField>,
    /// 配对输入框。
    pairing_field: Entity<TextField>,
    /// 输入框事件订阅（保持存活）。
    _subscriptions: Vec<Subscription>,
    /// 左栏行缓存（快照变化时重建）。
    sidebar_rows: Vec<SidebarRow>,
    /// 命令面板纯内存目录。
    catalog: SearchCatalog,
    /// 守护进程只读投影。
    daemon: DaemonViewState,
    /// 连接句柄；夹具预览路径为 `None`。
    connection: Option<DaemonConnection>,
    /// 在途请求登记。
    requests: RequestTracker,
    /// 主题过渡（`None` 表示无过渡）。
    theme_transition: Option<ThemeTransition>,
    /// 当前毫秒时钟（由定时器推进）。
    now_ms: u64,
    /// 最近一次渲染用的色板（主题过渡起点）。
    last_palette: Palette,
    /// 待还焦目标（无窗口路径登记，下一帧 render 执行）。
    pending_focus: Option<crate::ui::overlay::FocusReturn>,
    /// 壳层根焦点句柄：全局快捷键（`Ctrl+K` 等）必须挂在持有焦点的元素上才会派发。
    root_focus: gpui::FocusHandle,
    /// 首帧是否已完成根焦点接管。
    root_focused: bool,
    /// 窗口 chrome 三键（Issue #316）：首帧渲染时才创建（需要 `Window` 读取平台能力）。
    window_controls: Option<Entity<WindowControls>>,
}

/// 守护进程连接的 UI 侧只读状态。
#[derive(Default)]
struct DaemonViewState {
    status: DaemonStatus,
    projection: DaemonProjection,
    applied_events: u64,
}

impl WorkbenchShell {
    /// 创建壳层状态。
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut daemon = DaemonViewState::default();
        let connection = if cx.try_global::<PreviewTimeline>().is_some() {
            None
        } else {
            Self::start_daemon(&mut daemon, cx)
        };

        let focus_handles = ShellFocusHandles {
            search_trigger: cx.focus_handle(),
            settings: cx.focus_handle(),
            sidebar: cx.focus_handle(),
            inspector: cx.focus_handle(),
        };
        let search_field = cx.new(|cx| TextField::new("搜索会话 / 文件 / 命令...", cx));
        let settings_field = cx.new(|cx| TextField::new("搜索设置分区与配置项", cx));
        let pairing_field = cx.new(|cx| TextField::new("6 位配对码或 #offer= 链接", cx));

        let mut shell = Self {
            state: WorkbenchState::new(),
            bus: ActionBus::new(),
            focus_handles,
            i18n: I18n::new(),
            timeline: cx.new(TimelineView::new),
            search_field,
            settings_field,
            pairing_field,
            _subscriptions: Vec::new(),
            sidebar_rows: Vec::new(),
            catalog: SearchCatalog::seeded(),
            daemon,
            connection,
            requests: RequestTracker::new(),
            theme_transition: None,
            now_ms: 0,
            last_palette: theme_state::current(cx).palette(),
            pending_focus: None,
            root_focus: cx.focus_handle(),
            root_focused: false,
            window_controls: None,
        };

        // 输入框 → reducer：所有输入都走同一条动作通道。
        // 事件到动作的映射集中在 [`crate::ui::keyboard`]（唯一映射点，可无窗口单测）。
        let search_sub = cx.subscribe(
            &shell.search_field,
            |this, entity, event: &TextFieldEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::search_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        // 设置搜索框：`Changed` 只更新过滤词；`Cancelled` 必须进入 Esc 动作链，
        // 否则输入框吞掉 Esc 之后覆盖层永远收不到关闭信号（返工缺陷 6）。
        let settings_sub = cx.subscribe(
            &shell.settings_field,
            |this, entity, event: &TextFieldEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::settings_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        let pairing_sub = cx.subscribe(
            &shell.pairing_field,
            |this, entity, event: &TextFieldEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::pairing_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        shell._subscriptions = vec![search_sub, settings_sub, pairing_sub];

        // 时钟：Toast 自动消退 + 命令面板 90ms 防抖推进。
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                if this.update(cx, |shell, cx| shell.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        cx.notify();
        shell
    }

    /// 启动后台连接线程并把更新泵入 UI。
    fn start_daemon(
        daemon: &mut DaemonViewState,
        cx: &mut Context<Self>,
    ) -> Option<DaemonConnection> {
        let endpoint = match DaemonEndpoint::from_env() {
            Ok(endpoint) => endpoint,
            Err(error) => {
                daemon.status.last_error = Some(error.to_string());
                return None;
            }
        };
        let (connection, mut updates) =
            match DaemonConnection::start(endpoint, RetryPolicy::default()) {
                Ok(pair) => pair,
                Err(error) => {
                    daemon.status.last_error = Some(error.to_string());
                    return None;
                }
            };

        cx.spawn(async move |this, cx| {
            while let Some(update) = updates.recv().await {
                let alive = this
                    .update(cx, |shell: &mut Self, cx| {
                        shell.apply_daemon_update(update);
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        Some(connection)
    }

    /// 应用一批后台更新（纯内存，无阻塞调用）。
    fn apply_daemon_update(&mut self, update: DaemonUpdate) {
        match update {
            DaemonUpdate::Snapshot { snapshot, status } => {
                self.daemon.projection.apply_snapshot(snapshot);
                self.daemon.status = status;
                self.sync_snapshot_state();
            }
            DaemonUpdate::Events { events, status } => {
                for event in &events {
                    self.daemon.projection.apply_event(&event.payload);
                }
                self.daemon.applied_events = self
                    .daemon
                    .applied_events
                    .saturating_add(u64::try_from(events.len()).unwrap_or(u64::MAX));
                self.daemon.status = status;
                self.sync_snapshot_state();
            }
            DaemonUpdate::Status(status) => {
                self.daemon.status = status;
            }
            DaemonUpdate::Response {
                request_id,
                outcome,
            } => {
                if let Some(resolution) = self.requests.resolve(&request_id, outcome) {
                    self.report_resolutions(vec![resolution]);
                }
            }
            DaemonUpdate::RequestsFailed {
                request_ids,
                outcome,
            } => {
                let resolutions = self.requests.resolve_many(&request_ids, outcome);
                self.report_resolutions(resolutions);
            }
        }
        if self.daemon.projection.has_snapshot() {
            self.daemon.status.counts = self.daemon.projection.counts();
        }
    }

    /// 快照/事件到达后同步页签、左栏与检索目录（真实驱动，不做静态占位）。
    fn sync_snapshot_state(&mut self) {
        let Some(snapshot) = self.daemon.projection.snapshot().map(Arc::clone) else {
            return;
        };
        self.state.tabs.sync_from_sessions(&snapshot.sessions);
        self.rebuild_rows(Some(&snapshot));
        self.rebuild_catalog(Some(&snapshot));
    }

    fn rebuild_rows(&mut self, snapshot: Option<&StateSnapshot>) {
        let snapshot = snapshot.or_else(|| self.daemon.projection.snapshot().map(Arc::as_ref));
        self.sidebar_rows = views::build_sidebar_rows(&self.state, snapshot);
    }

    /// 命令面板目录：在 seeded 命令项之上追加真实会话与工作区。
    fn rebuild_catalog(&mut self, snapshot: Option<&StateSnapshot>) {
        let mut catalog = SearchCatalog::seeded();
        if let Some(snapshot) = snapshot {
            for session in &snapshot.sessions {
                catalog.push(
                    SearchItem::new(
                        format!("session:{}", session.session_id),
                        SearchSection::Sessions,
                        session.title.clone(),
                        SearchAction::OpenSession {
                            session_id: session.session_id.clone(),
                        },
                    )
                    .with_subtitle(session.agent_id.clone()),
                );
            }
            for workspace in &snapshot.workspaces {
                catalog.push(
                    SearchItem::new(
                        format!("workspace:{}", workspace.workspace_id),
                        SearchSection::Sessions,
                        workspace.branch.clone(),
                        SearchAction::OpenFile {
                            path: workspace.display_path.clone(),
                        },
                    )
                    .with_subtitle(workspace.project_name.clone()),
                );
            }
        }
        self.catalog = catalog;
    }

    fn report_resolutions(&mut self, resolutions: Vec<RequestResolution>) {
        for resolution in resolutions {
            match &resolution.outcome {
                RequestOutcome::Ok(result) => self.on_request_ok(resolution.kind, result.as_ref()),
                RequestOutcome::Failed(error) | RequestOutcome::Transport(error) => {
                    let (title, summary, remediation) = (
                        resolution.kind.failure_title().to_owned(),
                        error.summary_zh.clone(),
                        error.remediation_zh.clone(),
                    );
                    self.push_error_toast(&title, summary, remediation);
                }
            }
        }
    }

    fn on_request_ok(&mut self, kind: PendingRequestKind, result: &RpcResultData) {
        if let RpcResultData::QuickChatCreated(chat) = result {
            self.state.tabs.open(SessionTab::new(
                chat.chat_id.clone(),
                chat.title.clone(),
                chat.agent_id.clone(),
                TabStatus::Idle,
            ));
        }
        let label = kind.success_label().to_owned();
        self.toasts_push(ToastLevel::Success, label, None);
    }

    fn push_error_toast(&mut self, title: &str, summary: String, remediation: String) {
        self.toasts_push(
            ToastLevel::Danger,
            format!("{title}：{summary}"),
            Some(remediation),
        );
    }

    fn toasts_push(&mut self, level: ToastLevel, title: String, detail: Option<String>) {
        self.state.toasts.push(level, title, detail, self.now_ms);
    }

    /// 纯逻辑切片：当前连接状态（供测试与视图消费）。
    pub fn daemon_status(&self) -> &DaemonStatus {
        &self.daemon.status
    }

    /// 请求立即重连。
    pub fn retry_daemon_connection(&self) {
        if let Some(connection) = &self.connection {
            connection.request_reconnect();
        }
    }

    /// 纯逻辑切片：按当前覆盖层取有效 key context。
    pub fn effective_focus_context(&self) -> &'static str {
        self.state.overlay.effective_context()
    }

    /// 无窗口入口：只推进状态（输入框事件、定时器走这里）。
    fn dispatch_action(&mut self, action: WorkbenchAction, cx: &mut Context<Self>) {
        let effects = {
            let ctx = ActionContext {
                now_ms: self.now_ms,
                catalog: &self.catalog,
                connected: matches!(self.daemon.status.state, ConnectionState::Online),
                snapshot: self.daemon.projection.snapshot().map(Arc::as_ref),
            };
            self.bus.dispatch(&mut self.state, action, &ctx)
        };
        self.apply_effects_without_window(effects, cx);
        self.rebuild_rows(None);
        self.sync_fields(cx);
        cx.notify();
    }

    /// 把状态回填到输入框（例如 Esc 清空、面板打开时聚焦）。
    fn sync_fields(&mut self, cx: &mut Context<Self>) {
        let palette_query = self.state.overlay.palette().query().to_owned();
        if palette_query.is_empty() {
            let field = self.search_field.clone();
            field.update(cx, |field, cx| field.clear(cx));
        }
        if !self.state.overlay.settings().is_open() {
            let field = self.settings_field.clone();
            field.update(cx, |field, cx| field.clear(cx));
        }
        if self.state.overlay.modals().kind() != Some(crate::modals::ModalKind::Pairing) {
            let field = self.pairing_field.clone();
            field.update(cx, |field, cx| field.clear(cx));
        }
    }

    fn apply_effects_without_window(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                Effect::Daemon { kind, command } => self.send_request(kind, command),
                Effect::RestoreFocus(target) => {
                    let handle = match target {
                        crate::ui::overlay::FocusReturn::SearchTrigger => {
                            self.focus_handles.search_trigger.clone()
                        }
                        crate::ui::overlay::FocusReturn::SettingsButton => {
                            self.focus_handles.settings.clone()
                        }
                        crate::ui::overlay::FocusReturn::SidebarToggle => {
                            self.focus_handles.sidebar.clone()
                        }
                        crate::ui::overlay::FocusReturn::InspectorToggle => {
                            self.focus_handles.inspector.clone()
                        }
                        crate::ui::overlay::FocusReturn::WorkspaceRow => {
                            self.focus_handles.sidebar.clone()
                        }
                    };
                    // 无窗口路径（输入框事件）里把还焦登记下来，在下一帧 render 中执行。
                    let _ = handle;
                    self.pending_focus = Some(target);
                }
                Effect::SyncTheme(mode) => self.begin_theme_transition(mode, cx),
                Effect::SyncLocale(locale) => {
                    self.i18n.set_locale(&locale);
                }
                Effect::SearchAction(action) => {
                    let action = WorkbenchAction::RunSearchAction(action);
                    let nested = {
                        let ctx = ActionContext {
                            now_ms: self.now_ms,
                            catalog: &self.catalog,
                            connected: matches!(self.daemon.status.state, ConnectionState::Online),
                            snapshot: self.daemon.projection.snapshot().map(Arc::as_ref),
                        };
                        self.bus.dispatch(&mut self.state, action, &ctx)
                    };
                    self.apply_effects_without_window(nested, cx);
                }
            }
        }
    }

    fn apply_effects(&mut self, effects: Vec<Effect>, window: &mut Window, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                Effect::Daemon { kind, command } => self.send_request(kind, command),
                Effect::RestoreFocus(target) => {
                    let handle = match target {
                        crate::ui::overlay::FocusReturn::SearchTrigger => {
                            self.focus_handles.search_trigger.clone()
                        }
                        crate::ui::overlay::FocusReturn::SettingsButton => {
                            self.focus_handles.settings.clone()
                        }
                        crate::ui::overlay::FocusReturn::SidebarToggle => {
                            self.focus_handles.sidebar.clone()
                        }
                        crate::ui::overlay::FocusReturn::InspectorToggle => {
                            self.focus_handles.inspector.clone()
                        }
                        crate::ui::overlay::FocusReturn::WorkspaceRow => {
                            self.focus_handles.sidebar.clone()
                        }
                    };
                    handle.focus(window, cx);
                }
                Effect::SyncTheme(mode) => self.begin_theme_transition(mode, cx),
                Effect::SyncLocale(locale) => {
                    self.i18n.set_locale(&locale);
                }
                Effect::SearchAction(action) => {
                    let action = WorkbenchAction::RunSearchAction(action);
                    let nested = {
                        let ctx = ActionContext {
                            now_ms: self.now_ms,
                            catalog: &self.catalog,
                            connected: matches!(self.daemon.status.state, ConnectionState::Online),
                            snapshot: self.daemon.projection.snapshot().map(Arc::as_ref),
                        };
                        self.bus.dispatch(&mut self.state, action, &ctx)
                    };
                    self.apply_effects(nested, window, cx);
                }
            }
        }
    }

    /// 开始主题短过渡：记录旧/新色板与起始时刻（减弱动效时直接跳过）。
    fn begin_theme_transition(&mut self, mode: crate::theme::theme_state::ThemeMode, cx: &mut App) {
        let from = self.last_palette;
        theme_state::set_preference(mode, cx);
        let to = theme_state::current(cx).palette();
        self.theme_transition = if self.state.reduce_motion || from == to {
            None
        } else {
            Some(ThemeTransition {
                from,
                to,
                started: Instant::now(),
            })
        };
    }

    /// 覆盖层打开时把键盘焦点交给它自己的输入框（否则输入事件无处可去）。
    fn sync_overlay_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (entity, handle) = if self.state.overlay.palette().is_open() {
            (
                self.search_field.clone(),
                self.search_field.read(cx).focus_handle(cx),
            )
        } else if self.state.overlay.settings().is_open() {
            (
                self.settings_field.clone(),
                self.settings_field.read(cx).focus_handle(cx),
            )
        } else if self.state.overlay.modals().kind() == Some(crate::modals::ModalKind::Pairing) {
            (
                self.pairing_field.clone(),
                self.pairing_field.read(cx).focus_handle(cx),
            )
        } else {
            return;
        };
        let _ = entity;
        if !handle.is_focused(window) {
            handle.focus(window, cx);
        }
    }

    fn send_request(&mut self, kind: PendingRequestKind, command: soxu_protocol::RpcCommand) {
        let Some(connection) = &self.connection else {
            self.push_error_toast(
                kind.failure_title(),
                "守护进程连接线程未启动".to_owned(),
                "确认本机守护进程可访问；预览模式（--preview-fixture）不连接守护进程".to_owned(),
            );
            return;
        };
        match connection.request(command) {
            Ok(request_id) => self.requests.begin(request_id, kind),
            Err(error) => {
                let actionable = error.actionable();
                let (summary, remediation) = (
                    actionable.summary_zh.clone(),
                    actionable.remediation_zh.clone(),
                );
                let title = kind.failure_title().to_owned();
                self.push_error_toast(&title, summary, remediation);
            }
        }
    }

    /// 推进时钟：Toast 自动消退与命令面板防抖。
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.now_ms = self.now_ms.saturating_add(120);
        let expired = self.state.toasts.tick(self.now_ms);
        let recomputed = self
            .state
            .overlay
            .palette_mut()
            .poll(self.now_ms, &self.catalog);
        if expired > 0 || recomputed {
            cx.notify();
        }
    }

    /// 焦点目标 → 真实句柄。
    fn handle_for(&self, target: crate::ui::overlay::FocusReturn) -> Option<gpui::FocusHandle> {
        Some(match target {
            crate::ui::overlay::FocusReturn::SearchTrigger => {
                self.focus_handles.search_trigger.clone()
            }
            crate::ui::overlay::FocusReturn::SettingsButton => self.focus_handles.settings.clone(),
            crate::ui::overlay::FocusReturn::SidebarToggle => self.focus_handles.sidebar.clone(),
            crate::ui::overlay::FocusReturn::InspectorToggle => {
                self.focus_handles.inspector.clone()
            }
            crate::ui::overlay::FocusReturn::WorkspaceRow => self.focus_handles.sidebar.clone(),
        })
    }

    /// 当前帧使用的色板（主题短过渡在此逐帧混合）。
    fn palette_for_frame(&mut self, window: &mut Window, cx: &App) -> Palette {
        let base = theme_state::current(cx).palette();
        let Some(transition) = &self.theme_transition else {
            self.last_palette = base;
            return base;
        };
        if self.state.reduce_motion {
            self.theme_transition = None;
            self.last_palette = base;
            return base;
        }
        let elapsed_ms = transition.started.elapsed().as_secs_f32() * 1000.0;
        let ratio = (elapsed_ms / crate::ui::widgets::THEME_MS as f32).clamp(0.0, 1.0);
        if ratio >= 1.0 {
            self.theme_transition = None;
            self.last_palette = base;
            return base;
        }
        // 请求下一帧：形成 340ms 的真实短过渡，而不是瞬时切换。
        window.request_animation_frame();
        let blended = Palette::lerp(&transition.from, &transition.to, ease_out_expo(ratio));
        self.last_palette = blended;
        blended
    }
}

impl WorkbenchHost for WorkbenchShell {
    fn workbench_state(&self) -> &WorkbenchState {
        &self.state
    }

    fn dispatch_workbench(
        &mut self,
        action: WorkbenchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let effects = {
            let ctx = ActionContext {
                now_ms: self.now_ms,
                catalog: &self.catalog,
                connected: matches!(self.daemon.status.state, ConnectionState::Online),
                snapshot: self.daemon.projection.snapshot().map(Arc::as_ref),
            };
            self.bus.dispatch(&mut self.state, action, &ctx)
        };
        self.apply_effects(effects, window, cx);
        self.rebuild_rows(None);
        self.sync_fields(cx);
        self.sync_overlay_focus(window, cx);
        cx.notify();
    }

    fn workbench_daemon_status(&self) -> &DaemonStatus {
        &self.daemon.status
    }

    fn search_field(&self) -> &Entity<TextField> {
        &self.search_field
    }

    fn settings_field(&self) -> &Entity<TextField> {
        &self.settings_field
    }

    fn pairing_field(&self) -> &Entity<TextField> {
        &self.pairing_field
    }

    fn refresh_sidebar_rows(&mut self, _cx: &mut Context<Self>) {
        self.rebuild_rows(None);
    }
}

/// 把 `PanelVisibility` 收敛为「是否并排渲染该面板」。
fn rendered(vis: PanelVisibility) -> bool {
    matches!(vis, PanelVisibility::Docked)
}

impl Render for WorkbenchShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(handle) = self.pending_focus.take().and_then(|t| self.handle_for(t)) {
            handle.focus(window, cx);
        }
        // 首帧把焦点交给壳层根：否则窗口级快捷键（Ctrl+K / Ctrl+B / Esc）永远不会派发。
        if !self.root_focused {
            self.root_focused = true;
            self.root_focus.focus(window, cx);
        }
        let palette = self.palette_for_frame(window, cx);
        let viewport = window.viewport_size();
        let geometry =
            WorkbenchGeometry::for_logical_size(viewport.width.as_f32(), viewport.height.as_f32());
        let plan = geometry.plan;
        let tabs_empty = self.state.tabs.is_empty();
        let modal_open = self.state.overlay.modals().is_open();
        let palette_open = self.state.overlay.palette().is_open();
        let settings_open = self.state.overlay.settings().is_open();
        let any_overlay = self.state.any_overlay_open();

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(palette.surface_canvas)
            .text_color(palette.text_primary)
            .font_family(crate::font::UiFontPreset::InterNoto.primary_family());

        // 窗口 chrome 三键（Issue #316）：首帧创建（需要 `Window` 读取平台能力与装饰归属）。
        if self.window_controls.is_none() {
            self.window_controls = Some(cx.new(|cx| WindowControls::new(window, cx)));
        }
        let window_controls = self.window_controls.clone().expect("首帧已创建窗口控制簇");
        let chrome_plan = WindowChromePlan::resolve(
            current_platform(),
            matches!(
                window.window_decorations(),
                gpui::Decorations::Client { .. }
            ),
        );

        root = root.child(views::render_titlebar(
            &self.state,
            &palette,
            &self.i18n,
            cfg!(target_os = "macos"),
            viewport.width.as_f32(),
            chrome_plan,
            &self.focus_handles,
            &window_controls,
            cx,
        ));

        let mut body = div()
            .flex()
            .flex_row()
            .h(px(geometry.body_height))
            .flex_shrink_0()
            .min_h_0();

        if rendered(plan.sidebar) && self.state.sidebar.visible {
            body = body.child(views::render_sidebar(
                &self.state,
                &self.sidebar_rows,
                &palette,
                cx,
            ));
        }

        let mut canvas = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(palette.surface_canvas);
        if tabs_empty {
            canvas = canvas.child(views::render_empty_canvas(&palette));
        } else {
            canvas = canvas
                .child(views::render_tab_strip(
                    &self.state.tabs,
                    &palette,
                    geometry.canvas_width,
                    cx,
                ))
                .child(self.timeline.clone())
                .child(render_for_window(&plan, &palette, viewport.width.as_f32()));
        }
        body = body.child(canvas);

        if rendered(plan.inspector) && self.state.inspector.visible {
            body = body.child(
                div()
                    .w(px(self.state.inspector.width))
                    .h_full()
                    .child(right_panel::render_default(&palette)),
            );
        }
        root = root.child(body);

        root = root.child(views::render_statusbar(
            &self.state,
            &self.daemon.status,
            &self.i18n,
            &palette,
            cx,
        ));

        if any_overlay {
            if palette_open {
                root = root.child(views::render_palette(
                    &self.state,
                    &self.search_field,
                    &palette,
                    cx,
                ));
            }
            if settings_open {
                root = root.child(views::render_settings(
                    &self.state,
                    &self.settings_field,
                    &palette,
                    cx,
                ));
            }
            if modal_open {
                root = root.child(views::render_modal(
                    &self.state,
                    &self.pairing_field,
                    &palette,
                    cx,
                ));
            }
        }

        root = root.child(views::render_toasts(&self.state, &palette, cx));

        root.track_focus(&self.root_focus).on_key_down(cx.listener(
            |this, event: &gpui::KeyDownEvent, window, cx| {
                this.on_key_down(event, window, cx);
            },
        ))
    }
}

impl WorkbenchShell {
    /// 覆盖层列表导航键：只有对应覆盖层打开时才产出动作（否则放行给全局键位）。
    ///
    /// `composing` 取自当前持有焦点的输入框：IME 组合期的 `↑↓` 属于候选窗选词，
    /// 不能被列表导航吞掉。
    fn overlay_nav_action(&self, keystroke: &gpui::Keystroke, cx: &App) -> Option<WorkbenchAction> {
        if self.state.overlay.palette().is_open() {
            let composing = self.search_field.read(cx).is_composing();
            return crate::ui::keyboard::palette_action(keystroke, true, composing);
        }
        if self.state.overlay.settings().is_open() {
            let composing = self.settings_field.read(cx).is_composing();
            return crate::ui::keyboard::settings_action(keystroke, true, composing);
        }
        None
    }

    /// 全局键位：覆盖层先裁决，再走 `WorkbenchGlobal`。
    fn on_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        // 第一优先：覆盖层列表导航（`↑↓` / `Ctrl+P` / `Ctrl+N` / `⇥` / `⇧⇥`）。
        // 输入框只消费文本键，这些键冒泡到这里才被裁决（对照 padu 的
        // `CommandPalette > TextInput` 键位上下文）。
        if let Some(action) = self.overlay_nav_action(keystroke, cx) {
            self.dispatch_workbench(action, window, cx);
            cx.stop_propagation();
            return;
        }
        let cmd = keystroke.modifiers.platform || keystroke.modifiers.control;
        let action = match (cmd, keystroke.key.as_str()) {
            (true, "k") => Some(WorkbenchAction::OpenSearch),
            (true, "b") => Some(WorkbenchAction::ToggleSidebar),
            (true, "j") => Some(WorkbenchAction::ToggleInspector),
            (true, ",") => Some(WorkbenchAction::OpenSettings),
            (true, "w") => Some(WorkbenchAction::CloseActiveTab),
            (true, "pagedown") => Some(WorkbenchAction::CycleTab(1)),
            (true, "pageup") => Some(WorkbenchAction::CycleTab(-1)),
            (false, "escape") => Some(WorkbenchAction::Escape),
            _ => None,
        };
        if let Some(action) = action {
            self.dispatch_workbench(action, window, cx);
            cx.stop_propagation();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::FocusStack;
    use crate::layout::Breakpoint;
    use crate::layout::LayoutPlan;
    use crate::tokens::{layout, sizing};
    #[test]
    fn shell_focus_slice_defaults_to_global() {
        let shell_state = FocusStack::new();
        assert_eq!(shell_state.effective_context(), "WorkbenchGlobal");
    }

    #[test]
    fn panel_rendering_matches_plan() {
        let wide = LayoutPlan::for_breakpoint(Breakpoint::Wide);
        assert!(rendered(wide.sidebar));
        assert!(rendered(wide.inspector));

        let compact = LayoutPlan::for_breakpoint(Breakpoint::Compact);
        assert!(!rendered(compact.sidebar));
        assert!(!rendered(compact.inspector));

        let ultra = LayoutPlan::for_breakpoint(Breakpoint::UltraCompact);
        assert!(!rendered(ultra.sidebar));
        assert!(!rendered(ultra.inspector));
    }

    #[test]
    fn vertical_stack_matches_viewport_for_all_evidence_sizes() {
        for (width, height) in [
            (1280.0, 720.0),
            (1120.0, 720.0),
            (800.0, 600.0),
            (800.0, 480.0),
        ] {
            let geometry = WorkbenchGeometry::for_logical_size(width, height);
            assert!(
                geometry.vertical_stack_matches_viewport(),
                "{width}x{height} 三段高度必须等于逻辑视口"
            );
            assert!(geometry.canvas_width > 0.0);
        }
        // 常量级联守卫改用运行时取值比较，避免 `assert!` 常量断言告警。
        let tabbar: f32 = sizing::TABBAR_HEIGHT_PX;
        let (default_sidebar, min_sidebar): (f32, f32) =
            (layout::SIDEBAR_DEFAULT_PX, layout::SIDEBAR_MIN_PX);
        assert!(tabbar <= 40.0);
        assert!(default_sidebar >= min_sidebar);
    }
}
