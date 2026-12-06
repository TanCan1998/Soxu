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

use chrono::Utc;
use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, Styled, Subscription, Window, div,
    prelude::*, px,
};

use crate::composer::{ComposerEvent, ComposerView};
use crate::daemon::{
    ConnectionState, DaemonConnection, DaemonEndpoint, DaemonProjection, DaemonStatus,
    DaemonUpdate, RequestOutcome, RetryPolicy,
};
use crate::i18n::I18n;
use crate::layout::{PanelVisibility, WorkbenchGeometry};
use crate::preview::PreviewTimeline;
use crate::right_panel::TerminalGate;
use crate::search::{SearchAction, SearchCatalog, SearchItem, SearchSection};
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state::{self};
use crate::timeline::{TimelineView, model::TimelineSnapshot};
use crate::ui::interrupt::{INTERRUPT_IDLE_TIMEOUT_MS, InterruptCoordinator, InterruptRequest};
use crate::ui::overlay::OverlayKind;
use crate::ui::requests::{PendingRequestKind, RequestContext, RequestResolution, RequestTracker};
use crate::ui::session_runtime::SessionRuntime;
use crate::ui::state::{
    ActionBus, Effect, FocusTarget, PanelId, ToastLevel, WorkbenchAction, WorkbenchState,
};
use crate::ui::tabs::{SessionTab, TabStatus};
use crate::ui::text_field::{TextField, TextFieldEvent};
use crate::ui::tree::SidebarRow;
use crate::ui::views::{self, ShellFocusHandles, WorkbenchHost};
use crate::ui::widgets::ease_out_expo;
use soxu_ui::text_input::{TextField as FilterField, TextInputEvent};
pub(crate) mod chrome;
#[cfg(test)]
mod interrupt_refresh_tests;
mod overlays;
mod panels;
#[cfg(test)]
mod panels_tests;
#[cfg(test)]
mod preferences_tests;
mod quick_chat;
mod subagents;

use self::chrome::{
    ChromeActions, PanelSlide, SidebarSlide, SidebarView, StatusbarState, StatusbarView,
    TitlebarState, TitlebarView,
};
use self::overlays::OverlayHost;
use self::panels::{PanelDrag, RightPanelView};

use soxu_protocol::{
    ActiveTurnBehavior, ApprovalResolutionKind, DaemonFeature, PendingUserInputAnswer, RpcCommand,
    RpcResultData, StateSnapshot, TurnLifecycleState,
};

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
    /// 输入舱（#307）：真实多行文本、草稿、权限、队列与遥测。
    composer: Entity<ComposerView>,
    /// Daemon 快照/事件到时间线与会话状态的纯内存投影。
    runtime: SessionRuntime,
    /// 右栏持久状态由 `WorkbenchState` 唯一持有（#308 状态归位），
    /// 壳层不再保存第二份副本，也不每帧构造空态。
    /// 右栏根焦点句柄。
    diff_focus: FocusHandle,
    /// Diff `/` 过滤输入框（真实 IME 输入）。
    diff_filter_field: Entity<FilterField>,
    /// Files `/` 过滤输入框。
    file_filter_field: Entity<FilterField>,
    scripts_filter_field: Entity<FilterField>,
    /// 右栏的独立缓存视图，拥有滚动句柄；业务真值仍归工作台状态。
    right_panel: Entity<RightPanelView>,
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
    first_message: Option<quick_chat::FirstMessage>,
    /// 无窗口路径登记的待应用偏好。
    pending_preferences: bool,
    /// 唯一偏好存储（在线权威回填与离线落盘的唯一入口）。
    preferences: crate::preferences::PreferencesStore,
    /// 运行中打断的客户端两阶段协调（停止确认 + 空闲事件）。
    interrupts: InterruptCoordinator,
    /// 快照到达后待应用给输入舱的会话/权限/能力。
    pending_composer_snapshot: Option<Arc<StateSnapshot>>,
    /// 已应用到输入舱的会话 ID，用于检测页签切换。
    composer_session: Option<String>,
    /// 快速对话页签 ID（`chat_id`）→ 真实可提交 `session_id` 的映射。
    ///
    /// 新建快速对话返回的 `QuickChatCreated` 只有 `chat_id`，而写命令必须使用
    /// `snapshot.sessions[].session_id`；不解析就会出现「页签已打开但没有活动会话」。
    chat_sessions: std::collections::BTreeMap<String, String>,
    /// 时间线是否需要按 120ms 节拍提交。
    timeline_dirty: bool,
    /// 最近一次时间线提交时刻（120ms 合批上限）。
    last_timeline_flush_ms: u64,
    /// 首屏/会话切换需要绕过节拍立即提交。
    force_timeline_flush: bool,
    /// 主题过渡（`None` 表示无过渡）。
    theme_transition: Option<ThemeTransition>,
    theme_frame_pending: bool,
    /// 当前毫秒时钟（由定时器推进）。
    now_ms: u64,
    /// 最近一帧的逻辑视口（宽, 高），供 reducer 判定窄屏与抽屉形态。
    last_viewport: (f32, f32),
    /// 最近测得的终端尺寸。布局缓存命中时无需重复测量。
    pending_terminal_size: Option<(u16, u16)>,
    /// 待还焦目标（无窗口路径登记，下一帧 render 执行）。
    pending_focus: Option<crate::ui::overlay::FocusReturn>,
    /// 待进入的面板焦点（无窗口路径登记）。
    pending_panel_focus: Option<FocusTarget>,
    left_drawer_focus: FocusHandle,
    /// 壳层根焦点句柄：全局快捷键（`Ctrl+K` 等）必须挂在持有焦点的元素上才会派发。
    root_focus: gpui::FocusHandle,
    /// 首帧是否已完成根焦点接管。
    root_focused: bool,
    titlebar: Entity<TitlebarView>,
    sidebar: Entity<SidebarView>,
    sidebar_slide: SidebarSlide,
    left_drawer_slide: PanelSlide,
    left_drawer_leaving: bool,
    restore_left_drawer_focus: bool,
    panel_drag: Option<PanelDrag>,
    statusbar: Entity<StatusbarView>,
    overlay_host: Entity<OverlayHost>,
}

enum SnapshotSource {
    Handshake,
    Refresh { snapshot_floor_seq: u64 },
}

/// 守护进程连接的 UI 侧只读状态。
#[derive(Default)]
struct DaemonViewState {
    status: DaemonStatus,
    projection: DaemonProjection,
    /// 同一时间只允许一次全量刷新，按请求 ID 结算。
    snapshot_refresh: Option<String>,
}

impl WorkbenchShell {
    /// 创建壳层状态。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<theme_state::ThemeState>(|shell, cx| {
            shell.sync_chrome(cx);
            cx.notify();
        })
        .detach();
        let mut daemon = DaemonViewState::default();
        let connection = if cx.try_global::<PreviewTimeline>().is_some() {
            None
        } else {
            Self::start_daemon(&mut daemon, window, cx)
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
        let owner = cx.entity_id();
        let composer = cx.new(|cx| ComposerView::new(window, cx).with_cache_slot(owner));
        let timeline = cx.new(TimelineView::new);
        let actions = ChromeActions::new(cx);
        let palette = theme_state::current(cx).palette();
        let titlebar =
            cx.new(|cx| TitlebarView::new(actions.clone(), focus_handles.clone(), window, cx));
        let sidebar = cx.new(|_| SidebarView::new(actions.clone(), palette));
        let statusbar = cx.new(|_| StatusbarView::new(actions.clone()));
        let overlay_host = cx.new(|_| {
            OverlayHost::new(
                actions,
                [
                    search_field.clone(),
                    settings_field.clone(),
                    pairing_field.clone(),
                ],
                palette,
            )
        });
        let geometry = WorkbenchGeometry::for_logical_size(
            window.viewport_size().width.as_f32(),
            window.viewport_size().height.as_f32(),
        );
        let sidebar_width = if rendered(geometry.plan.sidebar) {
            crate::tokens::layout::SIDEBAR_DEFAULT_PX
        } else {
            0.0
        };
        let sidebar_slide = SidebarSlide::new(sidebar_width, palette, window, cx);
        let diff_focus = cx.focus_handle().tab_stop(true);
        let diff_filter_field = cx.new(|cx| FilterField::new("过滤变更文件路径", cx));
        let file_filter_field = cx.new(|cx| FilterField::new("过滤工作区文件路径", cx));
        let scripts_filter_field = cx.new(|cx| FilterField::new("过滤脚本名称或标识", cx));
        let shell_handle = cx.weak_entity();
        let right_panel = cx.new(|cx| {
            RightPanelView::new(
                shell_handle,
                diff_focus.clone(),
                [
                    diff_filter_field.clone(),
                    file_filter_field.clone(),
                    scripts_filter_field.clone(),
                ],
                palette,
                cx,
            )
        });

        let mut shell = Self {
            state: WorkbenchState::new(),
            bus: ActionBus::new(),
            focus_handles,
            i18n: I18n::new(),
            timeline,
            composer,
            runtime: SessionRuntime::new(),
            diff_focus,
            diff_filter_field,
            file_filter_field,
            scripts_filter_field,
            right_panel,
            search_field,
            settings_field,
            pairing_field,
            _subscriptions: Vec::new(),
            sidebar_rows: Vec::new(),
            catalog: SearchCatalog::seeded(),
            daemon,
            connection,
            requests: RequestTracker::new(),
            first_message: None,
            pending_preferences: false,
            preferences: crate::preferences::PreferencesStore::new(offline_data_dir()),
            interrupts: InterruptCoordinator::new(),
            pending_composer_snapshot: None,
            composer_session: None,
            chat_sessions: std::collections::BTreeMap::new(),
            timeline_dirty: false,
            last_timeline_flush_ms: 0,
            force_timeline_flush: true,
            theme_transition: None,
            theme_frame_pending: false,
            now_ms: 0,
            last_viewport: (geometry.logical_width, geometry.logical_height),
            pending_terminal_size: None,
            pending_focus: None,
            pending_panel_focus: None,
            left_drawer_focus: cx.focus_handle().tab_stop(true),
            root_focus: cx.focus_handle(),
            root_focused: false,
            titlebar,
            sidebar,
            sidebar_slide,
            left_drawer_slide: PanelSlide::new(0.0),
            left_drawer_leaving: false,
            restore_left_drawer_focus: false,
            panel_drag: None,
            statusbar,
            overlay_host,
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
        let composer_sub = cx.subscribe_in(
            &shell.composer,
            window,
            |this, _entity, event: &ComposerEvent, window, cx| {
                this.on_composer_event(event, window, cx);
            },
        );
        let timeline_sub = cx.subscribe_in(
            &shell.timeline,
            window,
            |this, _entity, event: &crate::timeline::view::TimelineEvent, window, cx| {
                this.on_timeline_event(event, window, cx);
            },
        );
        use crate::right_panel::FilterFocus;
        let filters = [
            (FilterFocus::Diff, &shell.diff_filter_field),
            (FilterFocus::Files, &shell.file_filter_field),
            (FilterFocus::Scripts, &shell.scripts_filter_field),
        ]
        .map(|(target, field)| {
            cx.subscribe_in(
                field,
                window,
                move |this, entity, event: &TextInputEvent, window, cx| {
                    if this.state.right_panel.filter_target() != Some(target) {
                        return;
                    }
                    let text = entity.read(cx).text().to_owned();
                    match event {
                        TextInputEvent::Changed => {
                            this.set_inspector_filter(target, text, window, cx)
                        }
                        TextInputEvent::Cancelled if !text.is_empty() => {
                            this.set_inspector_filter(target, String::new(), window, cx)
                        }
                        TextInputEvent::Cancelled | TextInputEvent::Submitted => {
                            this.state.right_panel.filter_focus = None;
                            this.diff_focus.focus(window, cx);
                        }
                    }
                },
            )
        });
        let cancel_drag = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.panel_drag.take().is_some() {
                cx.notify();
            }
        });
        shell._subscriptions = vec![
            cancel_drag,
            search_sub,
            settings_sub,
            pairing_sub,
            composer_sub,
            timeline_sub,
        ];
        shell._subscriptions.extend(filters);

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

        shell.rebuild_rows(None);
        shell.sync_chrome(cx);
        cx.notify();
        shell
    }

    /// 启动后台连接线程并把更新泵入 UI。
    fn start_daemon(
        daemon: &mut DaemonViewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<DaemonConnection> {
        let endpoint = match DaemonEndpoint::from_env() {
            Ok(endpoint) => endpoint,
            Err(error) => {
                daemon.status.last_error = Some(error.to_string());
                return None;
            }
        };
        let (connection, updates) = match DaemonConnection::start(endpoint, RetryPolicy::default())
        {
            Ok(pair) => pair,
            Err(error) => {
                daemon.status.last_error = Some(error.to_string());
                return None;
            }
        };

        Self::pump_daemon_updates(updates, window, cx);
        Some(connection)
    }

    fn pump_daemon_updates(
        mut updates: tokio::sync::mpsc::Receiver<DaemonUpdate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, window| {
            while let Some(update) = updates.recv().await {
                let alive = this
                    .update_in(window, |shell: &mut Self, window, cx| {
                        shell.apply_daemon_update(update, window, cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    /// 应用一批后台更新（纯内存，无阻塞调用）。
    fn apply_daemon_update(
        &mut self,
        update: DaemonUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match update {
            DaemonUpdate::Snapshot { snapshot, status } => {
                self.daemon.status = status;
                self.apply_authoritative_snapshot(snapshot, SnapshotSource::Handshake, window, cx);
            }
            DaemonUpdate::Events { events, status } => {
                let mut idle_sessions = Vec::new();
                for event in &events {
                    if !self.runtime.is_covered_request(event.seq, &event.payload) {
                        self.daemon.projection.apply_event(&event.payload);
                    }
                    if self
                        .runtime
                        .apply_sequenced_event(event.seq, &event.payload)
                    {
                        self.timeline_dirty = true;
                    }
                    match &event.payload {
                        soxu_protocol::DaemonEvent::SnapshotSynced(snapshot) => {
                            idle_sessions
                                .extend(self.pending_idle_sessions(snapshot).map(str::to_owned));
                        }
                        soxu_protocol::DaemonEvent::SessionUpdated(summary) => {
                            self.composer.update(cx, |composer, cx| {
                                composer.update_session(summary, cx);
                            });
                            if summary.lifecycle == TurnLifecycleState::Idle {
                                idle_sessions.push(summary.session_id.clone());
                            }
                        }
                        soxu_protocol::DaemonEvent::QueueUpdated { session_id, queued } => {
                            self.composer.update(cx, |composer, cx| {
                                composer.update_queue(session_id, queued.clone(), cx);
                            });
                        }
                        soxu_protocol::DaemonEvent::SessionTelemetryUpdated {
                            session_id,
                            stats,
                        } => {
                            self.composer.update(cx, |composer, cx| {
                                composer.update_telemetry(session_id, stats.clone(), cx);
                            });
                        }
                        soxu_protocol::DaemonEvent::PreferencesChanged(preferences) => {
                            self.sync_preferences(preferences.clone(), window, cx);
                        }
                        soxu_protocol::DaemonEvent::ScriptLifecycleChanged(event) => {
                            // 生命周期事件是运行态的唯一事实来源：到达即覆盖乐观态。
                            self.state.right_panel.scripts.apply_event(event);
                        }
                        soxu_protocol::DaemonEvent::PtyActivity(event) => {
                            self.state.right_panel.terminal.apply_event(event);
                        }
                        soxu_protocol::DaemonEvent::ErrorRaised { session_id, error } => {
                            let detail = session_id.as_ref().map_or_else(
                                || Some(error.remediation_zh.clone()),
                                |session_id| {
                                    Some(format!("会话 {session_id}：{}", error.remediation_zh))
                                },
                            );
                            self.toasts_push(
                                ToastLevel::Danger,
                                error.summary_zh.clone(),
                                detail,
                                cx,
                            );
                        }
                        _ => {}
                    }
                }
                self.daemon.status = status;
                self.sync_snapshot_state(cx);
                for session_id in idle_sessions {
                    self.on_session_idle(&session_id, cx);
                }
            }
            DaemonUpdate::Status(status) => {
                self.daemon.status = status;
            }
            DaemonUpdate::Response {
                request_id,
                outcome,
            } => {
                if let Some(resolution) = self.requests.resolve(&request_id, outcome) {
                    self.report_resolutions(std::iter::once(resolution), window, cx);
                }
            }
            DaemonUpdate::RequestsFailed {
                request_ids,
                outcome,
            } => {
                let resolutions = self.requests.resolve_many(&request_ids, outcome);
                self.report_resolutions(resolutions, window, cx);
            }
        }
        if self.daemon.projection.has_snapshot() {
            self.daemon.status.counts = self.daemon.projection.counts();
        }
        self.sync_composer_connection(cx);
        self.advance_first_message(cx);
        self.sync_chrome(cx);
        self.publish_right_panel(cx);
        cx.notify();
    }

    /// 建连首屏和已通过修订号校验的刷新共享同一快照应用路径。
    fn apply_authoritative_snapshot(
        &mut self,
        snapshot: Arc<StateSnapshot>,
        source: SnapshotSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.daemon.projection.apply_snapshot(Arc::clone(&snapshot));
        self.daemon.status.counts = self.daemon.projection.counts();
        match source {
            SnapshotSource::Handshake => self.runtime.apply_snapshot(&snapshot),
            SnapshotSource::Refresh { snapshot_floor_seq } => self
                .runtime
                .reconcile_snapshot(&snapshot, snapshot_floor_seq),
        }
        self.sync_snapshot_state(cx);
        self.pending_composer_snapshot = Some(Arc::clone(&snapshot));
        let preferences = snapshot.preferences.clone();
        self.sync_preferences(preferences, window, cx);
        self.timeline_dirty = true;
        self.force_timeline_flush = true;
        self.flush_runtime_bindings(window, cx);
        if matches!(source, SnapshotSource::Refresh { .. }) {
            // 副快照覆盖旧 SessionUpdated，空闲信号仍需驱动两阶段打断。
            let idle_sessions = self
                .pending_idle_sessions(&snapshot)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            for session_id in idle_sessions {
                self.on_session_idle(&session_id, cx);
            }
        }
    }

    /// 快照/事件到达后同步页签、左栏与检索目录（真实驱动，不做静态占位）。
    ///
    /// 同时做一次工作区对账：`ForgetWorkspace` 之后选中可能指向已消失的行，
    /// 必须当场清选中并失效右栏，而不是等用户点到空行才发现。
    fn sync_snapshot_state(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.daemon.projection.snapshot().map(Arc::clone) else {
            return;
        };
        self.record_chat_sessions(&snapshot);
        self.state.tabs.sync_from_sessions(&snapshot.sessions);
        self.rebuild_rows(Some(&snapshot));
        self.rebuild_catalog(Some(&snapshot));
        let known: Vec<String> = snapshot
            .workspaces
            .iter()
            .map(|workspace| workspace.workspace_id.clone())
            .collect();
        if self.state.reconcile_workspaces(&known) {
            self.toasts_push(
                ToastLevel::Info,
                "选中的工作区已移除".to_owned(),
                Some("已在左栏清除选中并失效右栏数据；需要时可以重新打开该目录".to_owned()),
                cx,
            );
        }
    }

    /// 记录快速对话「页签 ID → 真实会话 ID」映射。
    ///
    /// 页签用 `chat_id` 标识（新建时只拿得到它），而 `SubmitTurn` / `StopTurn`
    /// 必须使用会话 ID；未建立映射时输入舱会被当成「没有活动会话」。
    fn record_chat_sessions(&mut self, snapshot: &StateSnapshot) {
        self.chat_sessions.clear();
        for session in &snapshot.sessions {
            if let soxu_protocol::SessionTarget::QuickChat { chat_id } = &session.target {
                self.chat_sessions
                    .insert(chat_id.clone(), session.session_id.clone());
            }
        }
    }

    /// 无窗口路径：偏好已变化时登记下一帧再写窗口级状态。
    fn apply_preferences(&mut self, cx: &mut Context<Self>) {
        if self.preferences.current() != self.state.settings().preferences() {
            self.pending_preferences = true;
        }
        cx.notify();
    }

    /// 把设置页当前偏好同步进存储，并只应用真正变化的全局状态。
    fn apply_preferences_with_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_preferences = false;
        let preferences = self.state.settings().preferences().clone();
        let changed = preferences != *self.preferences.current();
        let mut i18n = std::mem::take(&mut self.i18n);
        self.preferences.sync(preferences, window, cx, &mut i18n);
        self.i18n = i18n;
        if changed {
            let snapshot = self.preferences.current().clone();
            self.preferences.persist();
            if self.daemon.status.state == ConnectionState::Online {
                self.send_request(
                    PendingRequestKind::UpdatePreferences,
                    RpcCommand::UpdatePreferences(snapshot),
                    cx,
                );
            }
        }
        self.sync_chrome(cx);
        cx.notify();
    }

    /// 用权威偏好回填并只应用真正变化的全局状态。
    fn sync_preferences(
        &mut self,
        preferences: soxu_protocol::SoxuPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut i18n = std::mem::take(&mut self.i18n);
        self.preferences.sync(preferences, window, cx, &mut i18n);
        self.i18n = i18n;
    }

    fn sync_composer_connection(&mut self, cx: &mut Context<Self>) {
        let connected = matches!(self.daemon.status.state, ConnectionState::Online);
        self.composer
            .update(cx, |composer, cx| composer.set_connected(connected, cx));
        if !connected {
            for request in self.interrupts.drain() {
                let message = "连接中断，打断未完成；原草稿已保留，恢复连接后可重试".to_owned();
                self.composer
                    .update(cx, |composer, cx| composer.submit_failed(&message, cx));
                self.toasts_push(
                    ToastLevel::Warning,
                    format!("会话 {} 的打断已取消", request.session_id),
                    Some(message.clone()),
                    cx,
                );
            }
        }
    }

    fn rebuild_rows(&mut self, snapshot: Option<&StateSnapshot>) {
        let snapshot = snapshot.or_else(|| self.daemon.projection.snapshot().map(Arc::as_ref));
        self.sidebar_rows = views::build_sidebar_rows(&self.state, snapshot);
    }

    /// 发布各域的显示投影。必须在布局开始前通知，避免缓存仍回放上一帧。
    fn sync_chrome(&mut self, cx: &mut Context<Self>) {
        if (self.state.reduce_motion || cx.reduce_motion())
            && self.theme_transition.take().is_some()
        {
            cx.update_global::<theme_state::ThemeState, _>(|state, _| {
                state.set_display_palette(None)
            });
        }
        let palette = theme_state::current(cx).palette();
        self.titlebar.update(cx, |titlebar, cx| {
            titlebar.sync(
                TitlebarState {
                    sidebar_visible: self.state.sidebar.visible,
                    left_drawer_open: self.state.overlay.left_drawer_open(),
                    inspector_visible: self.state.inspector.visible,
                    workspace: self.state.active_workspace().map(str::to_owned),
                    theme: self.state.theme,
                    brand: self.i18n.t("app.name").to_string(),
                    palette,
                },
                cx,
            );
        });
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.sync(
                &self.sidebar_rows,
                self.state.density,
                palette,
                self.state.import_history_open,
                cx,
            );
        });
        self.sync_statusbar(cx);
        self.overlay_host
            .update(cx, |host, cx| host.sync(&self.state, palette, cx));
    }

    fn sync_statusbar(&self, cx: &mut Context<Self>) {
        let palette = theme_state::current(cx).palette();
        self.statusbar.update(cx, |statusbar, cx| {
            statusbar.sync(
                StatusbarState::new(
                    &self.daemon.status,
                    &self.i18n,
                    self.requests.len(),
                    palette,
                ),
                cx,
            );
        });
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

    fn report_resolutions(
        &mut self,
        resolutions: impl IntoIterator<Item = RequestResolution>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for resolution in resolutions {
            if self.daemon.snapshot_refresh.as_deref() == Some(resolution.request_id.as_str()) {
                self.daemon.snapshot_refresh = None;
            }
            match resolution.outcome {
                RequestOutcome::SnapshotReconciled {
                    snapshot,
                    status,
                    snapshot_floor_seq,
                } => {
                    self.daemon.status = *status;
                    self.apply_authoritative_snapshot(
                        snapshot,
                        SnapshotSource::Refresh { snapshot_floor_seq },
                        window,
                        cx,
                    );
                    self.sync_chrome(cx);
                    self.toasts_push(
                        ToastLevel::Success,
                        resolution.kind.success_label().to_owned(),
                        None,
                        cx,
                    );
                }
                RequestOutcome::Ok(result) => self.on_request_ok(
                    resolution.kind,
                    result.as_ref(),
                    resolution.context,
                    &resolution.request_id,
                    window,
                    cx,
                ),
                RequestOutcome::Failed(error) | RequestOutcome::Transport(error) => {
                    self.on_request_failed(
                        resolution.kind,
                        resolution.context,
                        Some(&resolution.request_id),
                        &error,
                        cx,
                    );
                    let (title, summary, remediation) = (
                        resolution.kind.failure_title().to_owned(),
                        error.summary_zh.clone(),
                        error.remediation_zh.clone(),
                    );
                    self.push_error_toast(&title, summary, remediation, cx);
                }
            }
        }
    }

    fn on_request_failed(
        &mut self,
        kind: PendingRequestKind,
        context: Option<RequestContext>,
        request_id: Option<&str>,
        error: &soxu_protocol::ActionableError,
        cx: &mut Context<Self>,
    ) {
        let message = format!(
            "{}；{}",
            error.summary_zh.trim(),
            error.remediation_zh.trim()
        );
        match (kind, context) {
            (_, Some(RequestContext::QuickChatFirstMessage)) => {
                self.fail_first_message(&message, cx)
            }
            (PendingRequestKind::SubmitTurn, _) => {
                self.composer
                    .update(cx, |composer, cx| composer.submit_failed(&message, cx));
            }
            (
                PendingRequestKind::Archive
                | PendingRequestKind::ForgetWorkspace
                | PendingRequestKind::DetachSubagent,
                _,
            ) => {
                // 服务端状态未被改动：只用快照重对齐，不做本地回滚猜测。
                self.dispatch_action(WorkbenchAction::RefreshSnapshot, cx);
            }
            (PendingRequestKind::StopTurn, Some(RequestContext::InterruptStop { request })) => {
                self.interrupts.stop_failed(&request.session_id);
                self.composer.update(cx, |composer, cx| {
                    composer.submit_failed(&format!("打断准备失败，草稿保留：{message}"), cx);
                });
            }
            (
                PendingRequestKind::SwitchSessionCapabilities,
                Some(RequestContext::PermissionSwitch {
                    session_id,
                    requested,
                    previous,
                }),
            ) => {
                self.composer.update(cx, |composer, cx| {
                    composer.permission_settled(&session_id, requested, Some(previous), false, cx);
                });
            }
            (
                PendingRequestKind::CancelQueuedTurn,
                Some(RequestContext::CancelQueued {
                    session_id,
                    index,
                    item,
                    refill,
                }),
            ) => {
                let action = if refill { "回填" } else { "取消" };
                let notice = format!("{action}待发任务失败，已按服务端快照恢复队列：{message}");
                self.composer.update(cx, |composer, cx| {
                    composer.restore_queue_item(&session_id, index, item, cx);
                    composer.show_notice(&notice, cx);
                });
            }
            (
                PendingRequestKind::PromoteQueuedTurn,
                Some(RequestContext::PromoteQueued { session_id, queue }),
            ) => {
                let notice = format!("提级待发任务失败，已恢复队列：{message}");
                self.composer.update(cx, |composer, cx| {
                    composer.restore_queue(&session_id, queue, cx);
                    composer.show_notice(&notice, cx);
                });
            }
            (
                PendingRequestKind::ResolveApproval,
                Some(RequestContext::ResolveApproval { approval_id, .. }),
            ) => {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.approval_settled(&approval_id, Some(message), cx);
                });
            }
            (
                PendingRequestKind::SubmitUserInput,
                Some(RequestContext::SubmitUserInput { request_id }),
            ) => {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.ask_settled(&request_id, Some(message), cx);
                });
            }
            (
                PendingRequestKind::WorkspaceDiff
                | PendingRequestKind::DiffReview
                | PendingRequestKind::WorkspaceFiles
                | PendingRequestKind::ScriptsList
                | PendingRequestKind::ScriptRun
                | PendingRequestKind::ScriptStop
                | PendingRequestKind::PtyOpen
                | PendingRequestKind::PtyWrite
                | PendingRequestKind::PtyResize
                | PendingRequestKind::ScriptInspect,
                Some(context),
            ) => self.apply_inspector_failure(&context, request_id, error, cx),
            _ => {}
        }
    }

    fn on_request_ok(
        &mut self,
        kind: PendingRequestKind,
        result: &RpcResultData,
        context: Option<RequestContext>,
        request_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == PendingRequestKind::GetStateSnapshot {
            let error = unexpected_result_error();
            self.push_error_toast(
                kind.failure_title(),
                error.summary_zh,
                error.remediation_zh,
                cx,
            );
            return;
        }
        if matches!(context, Some(RequestContext::QuickChatFirstMessage)) {
            self.settle_first_message(kind, result, window, cx);
            return;
        }
        if let RpcResultData::QuickChatCreated(chat) = result {
            self.state.tabs.open(SessionTab::new(
                chat.chat_id.clone(),
                chat.title.clone(),
                chat.agent_id.clone(),
                TabStatus::Idle,
            ));
        }
        match (kind, context) {
            (
                PendingRequestKind::SubmitTurn,
                Some(RequestContext::SubmitTurn {
                    session_id,
                    text,
                    chips,
                    ..
                }),
            ) => {
                if matches!(result, RpcResultData::TurnSubmitted { .. }) {
                    self.composer.update(cx, |composer, cx| {
                        composer.submit_succeeded(&session_id, &text, &chips, window, cx);
                    });
                } else {
                    self.push_error_toast(
                        kind.failure_title(),
                        "守护进程未返回回合提交确认，草稿保持不变".to_owned(),
                        "检查守护进程版本与 RpcResultData::TurnSubmitted 兼容性后重试".to_owned(),
                        cx,
                    );
                    return;
                }
            }
            (
                PendingRequestKind::Archive
                | PendingRequestKind::ForgetWorkspace
                | PendingRequestKind::DetachSubagent,
                _,
            ) => {
                if let RpcResultData::SubagentDetached(session) = result {
                    self.state.tabs.open(SessionTab::from_summary(session));
                }
                self.dispatch_action(WorkbenchAction::RefreshSnapshot, cx);
                self.toasts_push(
                    ToastLevel::Success,
                    kind.success_label().to_owned(),
                    None,
                    cx,
                );
            }
            (PendingRequestKind::StopTurn, Some(RequestContext::InterruptStop { request })) => {
                if !matches!(result, RpcResultData::Ack) {
                    self.interrupts.stop_failed(&request.session_id);
                    self.push_error_toast(
                        kind.failure_title(),
                        "守护进程未返回停止确认，打断未继续".to_owned(),
                        "草稿保持不变；请等待会话空闲或恢复连接后重试".to_owned(),
                        cx,
                    );
                    return;
                }
                if let Some(next) = self.interrupts.stop_succeeded(&request.session_id) {
                    self.send_interrupt_submit(next, cx);
                } else {
                    self.composer.update(cx, |composer, cx| {
                        composer.show_pending("已请求停止当前回合，等待会话空闲后自动发送", cx);
                    });
                }
                return;
            }
            (
                PendingRequestKind::SwitchSessionCapabilities,
                Some(RequestContext::PermissionSwitch {
                    session_id,
                    requested,
                    previous,
                }),
            ) => {
                self.composer.update(cx, |composer, cx| {
                    composer.permission_settled(&session_id, requested, Some(previous), true, cx);
                });
            }
            (
                PendingRequestKind::CancelQueuedTurn,
                Some(RequestContext::CancelQueued {
                    session_id,
                    item,
                    refill,
                    ..
                }),
            ) if refill => {
                self.composer.update(cx, |composer, cx| {
                    composer.refill_queued(
                        &session_id,
                        item.text.clone(),
                        item.chips.clone(),
                        window,
                        cx,
                    );
                });
            }
            (
                PendingRequestKind::ResolveApproval,
                Some(RequestContext::ResolveApproval { approval_id, .. }),
            ) => {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.approval_settled(&approval_id, None, cx);
                });
            }
            (PendingRequestKind::SubmitUserInput, Some(RequestContext::SubmitUserInput { .. }))
                if matches!(result, RpcResultData::Ack) =>
            {
                self.toasts_push(
                    ToastLevel::Info,
                    "回答已送达守护进程，等待 UserInputSubmitted 事件确认".to_owned(),
                    None,
                    cx,
                );
                return;
            }
            (
                PendingRequestKind::WorkspaceDiff
                | PendingRequestKind::DiffReview
                | PendingRequestKind::WorkspaceFiles
                | PendingRequestKind::ScriptsList
                | PendingRequestKind::ScriptRun
                | PendingRequestKind::ScriptStop
                | PendingRequestKind::PtyOpen
                | PendingRequestKind::PtyWrite
                | PendingRequestKind::PtyResize
                | PendingRequestKind::ScriptInspect,
                Some(context),
            ) => {
                // 右栏数据回填：走右栏状态机，不弹成功 Toast。
                self.apply_inspector_result(&context, request_id, result, cx);
                return;
            }
            (PendingRequestKind::OpenWorkspace, Some(RequestContext::OpenWorkspace { path })) => {
                if let RpcResultData::WorkspaceOpened(workspace) = result {
                    // 只选中：展开所属项目 + 选中该工作区都交给 reducer 的
                    // `RevealWorkspace`（唯一状态持有者，纯内存可测），不新建第二份状态。
                    self.dispatch_workbench(
                        WorkbenchAction::RevealWorkspace {
                            project_id: workspace.project_id.clone(),
                            workspace_id: workspace.workspace_id.clone(),
                        },
                        window,
                        cx,
                    );
                    // 新行由既有快照刷新通道收敛，不重建面板与页签。
                    self.dispatch_workbench(WorkbenchAction::RefreshSnapshot, window, cx);
                    let (project, branch, display) = (
                        workspace.project_name.clone(),
                        workspace.branch.clone(),
                        workspace.display_path.clone(),
                    );
                    self.toasts_push(
                        ToastLevel::Success,
                        format!("已打开工作区「{project}」"),
                        Some(format!("{display} · 分支 {branch} · {path}")),
                        cx,
                    );
                }
                return;
            }
            _ => {}
        }
        let label = kind.success_label().to_owned();
        self.toasts_push(ToastLevel::Success, label, None, cx);
    }

    fn push_error_toast(
        &mut self,
        title: &str,
        summary: String,
        remediation: String,
        cx: &mut Context<Self>,
    ) {
        self.toasts_push(
            ToastLevel::Danger,
            format!("{title}：{summary}"),
            Some(remediation),
            cx,
        );
    }

    fn toasts_push(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.state.toasts.push(level, title, detail, self.now_ms);
        let palette = theme_state::current(cx).palette();
        self.overlay_host
            .update(cx, |host, cx| host.sync(&self.state, palette, cx));
        cx.notify();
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
            let ctx = views::action_context(
                self.now_ms,
                &self.catalog,
                self.daemon.status.state == ConnectionState::Online,
                self.daemon.projection.snapshot().map(Arc::as_ref),
                self.current_plan(),
                self.daemon.status.capabilities.as_ref(),
            );
            self.bus.dispatch(&mut self.state, action, &ctx)
        };
        self.apply_effects_without_window(effects, cx);
        self.rebuild_rows(None);
        self.sync_fields(cx);
        self.sync_chrome(cx);
        self.publish_right_panel(cx);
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
        // reducer 的过滤词是权威值；程序化回填不派发第二次 Changed 事件。
        let panel = &self.state.right_panel;
        self.diff_filter_field
            .update(cx, |field, cx| field.set_value(&panel.diff.filter, cx));
        self.file_filter_field
            .update(cx, |field, cx| field.set_value(&panel.file_filter, cx));
        self.scripts_filter_field
            .update(cx, |field, cx| field.set_value(&panel.scripts.filter, cx));
    }

    fn set_inspector_filter(
        &mut self,
        target: crate::right_panel::FilterFocus,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::right_panel::FilterFocus;
        let action = match target {
            FilterFocus::Diff => WorkbenchAction::SetDiffFilter(text),
            FilterFocus::Files => WorkbenchAction::SetFileFilter(text),
            FilterFocus::Scripts => WorkbenchAction::SetScriptFilter(text),
        };
        self.dispatch_workbench(action, window, cx);
    }

    fn apply_effects_without_window(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                Effect::ResyncSnapshot => self.resync_snapshot(cx),
                Effect::Daemon { kind, command } => self.send_request(kind, command, cx),
                Effect::DaemonWithContext {
                    kind,
                    command,
                    context,
                } => self.send_request_with_context(kind, command, Some(context), cx),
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
                Effect::RestoreLeftDrawerFocus => {
                    self.restore_left_drawer_focus = true;
                    if self.pending_panel_focus == Some(FocusTarget::LeftDrawer) {
                        self.pending_panel_focus = None;
                    }
                }
                Effect::Focus(target) => {
                    if target == FocusTarget::LeftDrawer {
                        self.restore_left_drawer_focus = false;
                    }
                    self.pending_panel_focus = Some(target);
                }
                // 目录选择器需要 `Window`：本路径只承载输入框/定时器事件，
                // 「打开工作区」是点击控件，不会走到这里；显式忽略而不伪造请求。
                Effect::PickWorkspaceDirectory => {}
                Effect::LoadDiff => self.request_diff_list(cx),
                Effect::LoadDiffReview => self.request_diff_review(cx),
                Effect::LoadDirectory(prefix) => self.request_directory(prefix, cx),
                Effect::LoadScripts => self.request_scripts_list(cx),
                Effect::RunScript { script_id } => self.request_script_run(script_id, cx),
                Effect::StopScript { run_id, force } => {
                    self.request_script_stop(run_id, force, cx);
                }
                Effect::OpenPty => self.request_open_pty(cx),
                Effect::ClosePty => self.request_close_pty(cx),
                Effect::WritePty { data } => self.request_write_pty(data, cx),
                Effect::CopyTerminalBuffer => self.copy_terminal_buffer(cx),
                Effect::PasteIntoTerminal => self.paste_into_terminal(cx),
                Effect::ResizePty { columns, rows } => {
                    self.request_resize_pty(columns, rows, cx);
                }
                Effect::InspectScript { run_id } => self.request_inspect_script(run_id, cx),
                Effect::ReconnectDaemon => {
                    self.retry_daemon_connection();
                    self.toasts_push(
                        ToastLevel::Info,
                        "已请求重连守护进程".to_owned(),
                        Some("状态栏会显示新的连接状态；在途请求不会被当成已完成".to_owned()),
                        cx,
                    );
                }
                Effect::SyncTheme(mode) => self.begin_theme_transition(mode, cx),
                Effect::SyncLocale(locale) => {
                    self.i18n.set_locale(&locale);
                }
                Effect::ApplyPreferences | Effect::ApplyPreferencesWithFontSize(_) => {
                    self.apply_preferences(cx);
                }
                Effect::SearchAction(action) => {
                    let action = WorkbenchAction::RunSearchAction(action);
                    let nested = {
                        let ctx = views::action_context(
                            self.now_ms,
                            &self.catalog,
                            self.daemon.status.state == ConnectionState::Online,
                            self.daemon.projection.snapshot().map(Arc::as_ref),
                            self.current_plan(),
                            self.daemon.status.capabilities.as_ref(),
                        );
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
                Effect::ResyncSnapshot => self.resync_snapshot(cx),
                Effect::Daemon { kind, command } => self.send_request(kind, command, cx),
                Effect::DaemonWithContext {
                    kind,
                    command,
                    context,
                } => self.send_request_with_context(kind, command, Some(context), cx),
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
                Effect::RestoreLeftDrawerFocus => self.restore_left_drawer_focus = true,
                Effect::Focus(target) => {
                    if target == FocusTarget::LeftDrawer {
                        self.restore_left_drawer_focus = false;
                    }
                    let handle = self.panel_focus_handle(target, cx);
                    handle.focus(window, cx);
                }
                Effect::PickWorkspaceDirectory => self.prompt_workspace_directory(window, cx),
                Effect::LoadDiff => self.request_diff_list(cx),
                Effect::LoadDiffReview => self.request_diff_review(cx),
                Effect::LoadDirectory(prefix) => self.request_directory(prefix, cx),
                Effect::LoadScripts => self.request_scripts_list(cx),
                Effect::RunScript { script_id } => self.request_script_run(script_id, cx),
                Effect::StopScript { run_id, force } => {
                    self.request_script_stop(run_id, force, cx);
                }
                Effect::OpenPty => self.request_open_pty(cx),
                Effect::ClosePty => self.request_close_pty(cx),
                Effect::WritePty { data } => self.request_write_pty(data, cx),
                Effect::CopyTerminalBuffer => self.copy_terminal_buffer(cx),
                Effect::PasteIntoTerminal => self.paste_into_terminal(cx),
                Effect::ResizePty { columns, rows } => {
                    self.request_resize_pty(columns, rows, cx);
                }
                Effect::InspectScript { run_id } => self.request_inspect_script(run_id, cx),
                Effect::ReconnectDaemon => {
                    self.retry_daemon_connection();
                    self.toasts_push(
                        ToastLevel::Info,
                        "已请求重连守护进程".to_owned(),
                        Some("状态栏会显示新的连接状态；在途请求不会被当成已完成".to_owned()),
                        cx,
                    );
                }
                Effect::SyncTheme(mode) => self.begin_theme_transition(mode, cx),
                Effect::SyncLocale(locale) => {
                    self.i18n.set_locale(&locale);
                }
                Effect::ApplyPreferences | Effect::ApplyPreferencesWithFontSize(_) => {
                    self.apply_preferences_with_window(window, cx);
                }
                Effect::SearchAction(action) => {
                    let action = WorkbenchAction::RunSearchAction(action);
                    let nested = {
                        let ctx = views::action_context(
                            self.now_ms,
                            &self.catalog,
                            self.daemon.status.state == ConnectionState::Online,
                            self.daemon.projection.snapshot().map(Arc::as_ref),
                            self.current_plan(),
                            self.daemon.status.capabilities.as_ref(),
                        );
                        self.bus.dispatch(&mut self.state, action, &ctx)
                    };
                    self.apply_effects(nested, window, cx);
                }
            }
        }
    }

    // ---------------------------------------------------------------------
    // 右栏数据面（#308）：工作区 Diff / 单文件补丁 / 文件树清单
    // ---------------------------------------------------------------------

    /// 当前活动工作区会话 `(workspace_id, session_id)`。
    ///
    /// 会话 → 工作区的唯一映射是 `SessionTarget::Workspace`：协议要求
    /// `GetWorkspaceDiff` 同时带 `workspace_id` 与 `session_id`，缺一个就如实降级，
    /// 不猜、不伪造一个不存在的会话身份。
    fn active_workspace_session(&self) -> Option<(String, String)> {
        let snapshot = self.daemon.projection.snapshot()?;
        let tab_id = self.state.tabs.active_id()?.to_owned();
        let session_id = self.chat_sessions.get(&tab_id).cloned().unwrap_or(tab_id);
        let session = snapshot
            .sessions
            .iter()
            .find(|session| session.session_id == session_id)?;
        session_workspace_pair(
            &session.target,
            &session.session_id,
            self.state.active_workspace.as_deref(),
        )
    }

    /// 本帧布局计划（仅供 reducer 上下文与渲染共用同一判定）。
    fn current_plan(&self) -> crate::layout::LayoutPlan {
        let viewport = self.last_viewport;
        WorkbenchGeometry::for_logical_size(viewport.0, viewport.1).plan
    }

    /// 当前权威工作区的请求作用域：`(workspace_id, 会话 id)`。
    ///
    /// 会话 id 只有在「当前页签会话属于该工作区」时才非空；否则返回**空串**，
    /// 由 #332 契约按工作区维度解析（空串只对 `Uncommitted` / `BaseRef` 合法）。
    fn active_workspace_scope(&self) -> Option<(String, String)> {
        let workspace_id = self.active_workspace_id()?;
        let session_id = self
            .active_workspace_session()
            .map(|(_, session_id)| session_id)
            .unwrap_or_default();
        Some((workspace_id, session_id))
    }

    /// 当前工作区 ID（文件清单只需要工作区，不需要会话）。
    fn active_workspace_id(&self) -> Option<String> {
        // 工作区级请求（文件清单 / 脚本 / 终端）只看选中，不靠会话推断：
        // `RevealWorkspace` 之后即使该工作区还没有会话，选中也必须就是权威目标。
        self.state.active_workspace.clone().or_else(|| {
            self.active_workspace_session()
                .map(|(workspace_id, _)| workspace_id)
        })
    }

    /// 发起 Diff 清单请求；无工作区会话时降级为可执行空态。
    ///
    /// 两道前置门控：能力位（`workspace_diff`）+ 契约（当前协议要求 `workspace_id +
    /// session_id` 同时存在）。无会话工作区的普通 Diff 由独立契约 PR 提供，
    /// 这里不自行降级成其他接口，只给出如实的可执行空态。
    fn request_diff_list(&mut self, cx: &mut Context<Self>) {
        let base = self.state.right_panel.diff.base.clone();
        if !self.daemon.status.supports(DaemonFeature::WorkspaceDiff) {
            self.state.right_panel.diff.begin_list(None);
            self.state.right_panel.diff.fail_list(
                &base,
                crate::right_panel::DiffLoadState::Unavailable {
                    summary: "守护进程未协商工作区 Diff 能力".to_owned(),
                    remediation: "请在宿主配置中声明 workspace_diff 能力位后重启守护进程；旧版守护进程不支持该能力".to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some((workspace_id, session_id)) = self.active_workspace_scope() else {
            self.state.right_panel.diff.begin_list(None);
            self.state.right_panel.diff.fail_list(
                &base,
                crate::right_panel::DiffLoadState::Unavailable {
                    summary: "尚未选中工作区".to_owned(),
                    remediation: "在左栏选中工作区后重试；快速对话没有工作树".to_owned(),
                },
            );
            cx.notify();
            return;
        };
        // 契约（#332）：空会话只适用于不依赖会话作用域的基准；Checkpoint 仍需会话。
        if session_id.is_empty() && matches!(base, crate::right_panel::DiffBase::Checkpoint(_)) {
            self.state.right_panel.diff.begin_list(None);
            self.state.right_panel.diff.fail_list(
                &base,
                crate::right_panel::DiffLoadState::Unavailable {
                    summary: "Checkpoint 基准必须绑定会话".to_owned(),
                    remediation:
                        "切回「未提交」或「基准引用」可按工作区查看；Checkpoint 请在会话内查看"
                            .to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let command =
            crate::daemon::inspector::workspace_diff_command(&workspace_id, &session_id, &base);
        let context = RequestContext::DiffList {
            workspace_id,
            session_id,
            base: base.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::WorkspaceDiff, command, context, cx)
        {
            self.state
                .right_panel
                .diff
                .begin_list(Some(crate::right_panel::DiffListToken { request_id, base }));
        }
        cx.notify();
    }

    /// 发起当前选中文件的补丁请求。
    fn request_diff_review(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self
            .state
            .right_panel
            .diff
            .selected_path()
            .map(str::to_owned)
        else {
            return;
        };
        let base = self.state.right_panel.diff.base.clone();
        if !self.daemon.status.supports(DaemonFeature::WorkspaceDiff) {
            self.state.right_panel.diff.fail_review_unbound(
                &base,
                &path,
                crate::right_panel::PatchState::Unavailable {
                    summary: "守护进程未协商工作区 Diff 能力".to_owned(),
                    remediation: "请在宿主配置中声明 workspace_diff 能力位后重启守护进程"
                        .to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some((workspace_id, session_id)) = self.active_workspace_scope() else {
            self.state.right_panel.diff.fail_review_unbound(
                &base,
                &path,
                crate::right_panel::PatchState::Unavailable {
                    summary: "尚未选中工作区".to_owned(),
                    remediation: "在左栏选中工作区后重试".to_owned(),
                },
            );
            cx.notify();
            return;
        };
        if session_id.is_empty() && matches!(base, crate::right_panel::DiffBase::Checkpoint(_)) {
            self.state.right_panel.diff.fail_review_unbound(
                &base,
                &path,
                crate::right_panel::PatchState::Unavailable {
                    summary: "Checkpoint 基准必须绑定会话".to_owned(),
                    remediation:
                        "切回「未提交」或「基准引用」可按工作区查看补丁；Checkpoint 请在会话内查看"
                            .to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let command =
            crate::daemon::inspector::diff_review_command(&workspace_id, &session_id, &base, &path);
        let context = RequestContext::DiffReview {
            workspace_id,
            session_id,
            base: base.clone(),
            path: path.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::DiffReview, command, context, cx)
        {
            self.state
                .right_panel
                .diff
                .begin_review(crate::right_panel::DiffReviewToken {
                    request_id,
                    base,
                    path,
                });
        }
        cx.notify();
    }

    /// 按目录前缀发起文件清单请求（`""` 为根）。
    fn request_directory(&mut self, prefix: String, cx: &mut Context<Self>) {
        if !self
            .daemon
            .status
            .supports(DaemonFeature::WorkspaceFileTree)
        {
            let token = format!("capability:{prefix}");
            self.state.right_panel.files.begin(&prefix, token.clone());
            self.state.right_panel.files.settle(
                &token,
                crate::right_panel::ListingState::Unavailable {
                    summary: "守护进程未协商工作区文件清单能力".to_owned(),
                    remediation: "请在宿主配置中声明 workspace_file_tree 能力位后重启守护进程"
                        .to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some(workspace_id) = self.active_workspace_id() else {
            self.state.right_panel.files.settle(
                "",
                crate::right_panel::ListingState::Unavailable {
                    summary: "尚未选中工作区".to_owned(),
                    remediation: "在左栏选中一个工作区后重试；快速对话没有工作区".to_owned(),
                },
            );
            cx.notify();
            return;
        };
        let command = crate::daemon::inspector::workspace_files_command(&workspace_id, &prefix);
        let context = RequestContext::DirectoryListing {
            workspace_id,
            prefix: prefix.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::WorkspaceFiles, command, context, cx)
        {
            self.state.right_panel.files.begin(&prefix, request_id);
        }
        cx.notify();
    }

    /// 发送一条右栏只读请求：成功时把 `request_id` 登记进在途表（供陈旧响应比对）。
    /// 弹出工作区目录选择器并提交 `open_workspace`（#322）。
    ///
    /// 选择器与输入舱 `+` → 「选择目录」完全同源（`cx.prompt_for_paths` 的原生
    /// 目录对话框），不引入第二套选择器。成功后只走 `ActivateWorkspace` 选中，
    /// 再用既有快照刷新通道收敛左栏，不重建工作台状态。
    fn prompt_workspace_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from("选择工作区目录")),
        });
        cx.spawn_in(window, async move |this, window| {
            let result = receiver.await;
            let _ = this.update_in(window, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            let path_text = path.to_string_lossy().into_owned();
                            this.send_request_with_context(
                                PendingRequestKind::OpenWorkspace,
                                RpcCommand::OpenWorkspace {
                                    path: path_text.clone(),
                                    label: None,
                                },
                                Some(RequestContext::OpenWorkspace { path: path_text }),
                                cx,
                            );
                        }
                    }
                    // 用户取消：不产生请求、不打扰。
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        this.push_error_toast(
                            PendingRequestKind::OpenWorkspace.failure_title(),
                            format!("目录选择器打开失败：{error}"),
                            "确认桌面端可访问系统文件对话框后重试；也可用 `soxu` CLI 直接提交打开工作区请求"
                                .to_owned(),
                            cx,
                        );
                    }
                    Err(error) => {
                        this.push_error_toast(
                            PendingRequestKind::OpenWorkspace.failure_title(),
                            format!("目录选择结果丢失：{error}"),
                            "重试一次；本次没有提交任何打开工作区请求".to_owned(),
                            cx,
                        );
                    }
                }
                let _ = window;
            });
        })
        .detach();
    }

    fn send_inspector_request(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        context: RequestContext,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let Some(connection) = &self.connection else {
            let error = crate::daemon::transport_error(
                "守护进程连接线程未启动",
                "确认本机守护进程可访问；预览模式（--preview-fixture）不连接守护进程",
            );
            self.apply_inspector_failure(&context, None, &error, cx);
            return None;
        };
        match connection.request(command) {
            Ok(request_id) => {
                self.requests
                    .begin_with_context(request_id.clone(), kind, Some(context));
                Some(request_id)
            }
            Err(error) => {
                let actionable = error.actionable();
                self.apply_inspector_failure(&context, None, &actionable, cx);
                None
            }
        }
    }

    /// 右栏响应的权威校验：上下文里的工作区若已不是当前选中，判为陈旧并丢弃。
    ///
    /// 请求令牌只能挡住「同一工作区内的旧请求」；用户刚切换选中、新请求尚未发出时，
    /// 旧工作区的响应仍可能先到，因此必须再按**权威目标**兜一层，迟到响应不得覆盖新选择。
    fn context_is_stale(&self, context: &RequestContext) -> bool {
        request_is_stale(context, self.active_workspace_id().as_deref())
    }

    /// 把右栏请求失败写回视图状态（能力缺失 → 可执行降级，其余 → 失败）。
    fn apply_inspector_failure(
        &mut self,
        context: &RequestContext,
        request_id: Option<&str>,
        error: &soxu_protocol::ActionableError,
        cx: &mut Context<Self>,
    ) {
        use crate::daemon::inspector;
        if self.context_is_stale(context) {
            cx.notify();
            return;
        }
        match context {
            RequestContext::DiffList { base, .. } => {
                self.state
                    .right_panel
                    .diff
                    .fail_list(base, inspector::diff_load_state(error));
            }
            RequestContext::DiffReview { base, path, .. } => {
                let state = inspector::patch_state(error);
                match request_id {
                    Some(id) => {
                        let token = crate::right_panel::DiffReviewToken {
                            request_id: id.to_owned(),
                            base: base.clone(),
                            path: path.clone(),
                        };
                        self.state.right_panel.diff.fail_review(&token, state);
                    }
                    None => {
                        self.state
                            .right_panel
                            .diff
                            .fail_review_unbound(base, path, state);
                    }
                }
            }
            RequestContext::DirectoryListing { .. } => {
                self.state
                    .right_panel
                    .files
                    .settle(request_id.unwrap_or(""), inspector::listing_state(error));
            }
            RequestContext::ScriptList { .. } => {
                self.state
                    .right_panel
                    .scripts
                    .fail_list(request_id, inspector::scripts_state_from_error(error));
            }
            RequestContext::ScriptAction { script_id } => {
                // 乐观态收敛为失败终态，并给出可执行 Toast（脚本动作必须可见）。
                self.state
                    .right_panel
                    .scripts
                    .mark_failed(script_id, error.summary_zh.clone());
                self.push_error_toast(
                    "脚本操作失败",
                    error.summary_zh.clone(),
                    error.remediation_zh.clone(),
                    cx,
                );
            }
            RequestContext::PtyOpen { session_id } | RequestContext::PtyWrite { session_id } => {
                self.state
                    .right_panel
                    .terminal
                    .fail(session_id, inspector::pty_state_from_error(error));
            }
            RequestContext::PtyResize { session_id } => {
                // 尺寸同步是次要能力：失败**不**把终端打成 Failed，
                // 只清掉去抖并留一条软提示，输入与进程保持可用。
                self.state
                    .right_panel
                    .terminal
                    .fail_resize(session_id, request_id);
                self.toasts_push(
                    ToastLevel::Info,
                    "终端尺寸同步失败".to_owned(),
                    Some(format!(
                        "{}；输入仍可用，下一次布局变化会重试",
                        error.summary_zh
                    )),
                    cx,
                );
            }
            RequestContext::ScriptInspect { .. } => {
                self.state.right_panel.scripts.fail_inspected(
                    request_id,
                    error.summary_zh.clone(),
                    error.remediation_zh.clone(),
                );
            }
            _ => {}
        }
        cx.notify();
    }

    /// 把右栏请求结果写回视图状态；陈旧结果一律丢弃且**不**回退当前选择。
    fn apply_inspector_result(
        &mut self,
        context: &RequestContext,
        request_id: &str,
        result: &RpcResultData,
        cx: &mut Context<Self>,
    ) {
        use crate::daemon::inspector;
        if self.context_is_stale(context) {
            cx.notify();
            return;
        }
        match context {
            RequestContext::DiffList { base, .. } => {
                let RpcResultData::WorkspaceDiff(diff) = result else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                // 结果自报基准与请求基准不一致 → 串台/陈旧，直接丢弃。
                if !inspector::result_matches_base(diff, base) {
                    return;
                }
                let token = crate::right_panel::DiffListToken {
                    request_id: request_id.to_owned(),
                    base: base.clone(),
                };
                let files = inspector::diff_files(diff);
                let notice = inspector::list_notice(diff);
                if !self
                    .state
                    .right_panel
                    .diff
                    .apply_list(&token, files, notice)
                {
                    return;
                }
                if self.state.right_panel.diff.selected.is_some() {
                    self.request_diff_review(cx);
                }
            }
            RequestContext::DiffReview { base, path, .. } => {
                let RpcResultData::DiffReview(payload) = result else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                if !inspector::payload_matches_request(payload, base, path) {
                    return;
                }
                let token = crate::right_panel::DiffReviewToken {
                    request_id: request_id.to_owned(),
                    base: base.clone(),
                    path: path.clone(),
                };
                let view = inspector::review_view(payload);
                self.state.right_panel.diff.apply_review(&token, view);
            }
            RequestContext::DirectoryListing { .. } => {
                let RpcResultData::WorkspaceFileTree(tree) = result else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                self.state.right_panel.files.apply(request_id, tree);
            }
            RequestContext::ScriptList { .. } => {
                let RpcResultData::ManagedScript(soxu_protocol::ScriptCommandResult::Listed(
                    listing,
                )) = result
                else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                self.state
                    .right_panel
                    .scripts
                    .apply_listing(request_id, listing);
            }
            RequestContext::ScriptAction { .. } => {
                let snapshot = match result {
                    RpcResultData::ManagedScript(
                        soxu_protocol::ScriptCommandResult::Accepted(snapshot)
                        | soxu_protocol::ScriptCommandResult::Snapshot(snapshot),
                    ) => Some(snapshot),
                    _ => None,
                };
                let Some(snapshot) = snapshot else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                // 响应快照只是乐观态的第一次覆盖；后续以生命周期事件为准。
                self.state.right_panel.scripts.apply_run(snapshot);
            }
            RequestContext::PtyOpen { session_id } => {
                let RpcResultData::ControlledPty(soxu_protocol::PtyCommandResult::Opened(response)) =
                    result
                else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                self.state
                    .right_panel
                    .terminal
                    .apply_opened(session_id, &response.session);
            }
            RequestContext::PtyWrite { .. } => {
                // 写入/关闭的 ack 不需要回填：状态由事件与响应快照驱动。
            }
            RequestContext::PtyResize { session_id } => {
                if let RpcResultData::ControlledPty(soxu_protocol::PtyCommandResult::Resized(
                    response,
                )) = result
                {
                    // 只接受当前在途请求：旧尺寸的晚到响应不得覆盖新尺寸。
                    self.state.right_panel.terminal.apply_resized(
                        session_id,
                        request_id,
                        &response.session,
                    );
                }
            }
            RequestContext::ScriptInspect { .. } => {
                let RpcResultData::ManagedScript(soxu_protocol::ScriptCommandResult::Snapshot(
                    snapshot,
                )) = result
                else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                self.state
                    .right_panel
                    .scripts
                    .apply_inspected(request_id, snapshot);
            }
            _ => {}
        }
        cx.notify();
    }

    /// 右栏数据的“首次进入即加载”触发器（渲染前调用，不阻塞）。
    ///
    /// 两条触发条件：
    /// 1. 从未加载过（`Idle` / 无根清单）；
    /// 2. 上次因「还没有工作区会话/工作区」而降级，但**现在有了** → 自动重试一次。
    ///    首屏快照可能晚于右栏渲染，不重试就会一直停在降级空态（真实缺陷，实机复现过）。
    fn sidebar_is_docked(&self, plan: crate::layout::LayoutPlan) -> bool {
        rendered(plan.sidebar) && self.state.sidebar.visible
    }

    fn inspector_is_docked(&self, plan: crate::layout::LayoutPlan) -> bool {
        rendered(plan.inspector)
            && self.state.inspector.visible
            && !self.state.overlay.right_drawer_open()
    }

    fn inspector_is_visible(&self) -> bool {
        self.inspector_is_docked(self.current_plan()) || self.state.overlay.right_drawer_open()
    }

    fn ensure_inspector_data(&mut self, cx: &mut Context<Self>) {
        if !self.inspector_is_visible() {
            return;
        }
        let has_workspace = self.active_workspace_id().is_some();
        let has_workspace_session = self
            .active_workspace_scope()
            .is_some_and(|(_, session_id)| !session_id.is_empty());
        // 契约（#332）：Checkpoint 基准必须有会话，其余基准只看工作区。
        let diff_ready = if matches!(
            self.state.right_panel.diff.base,
            crate::right_panel::DiffBase::Checkpoint(_)
        ) {
            has_workspace_session
        } else {
            has_workspace
        };
        match self.state.right_panel.active {
            crate::right_panel::RightPanelTab::Diff
                if self.state.right_panel.diff.load == crate::right_panel::DiffLoadState::Idle
                    || (matches!(
                        self.state.right_panel.diff.load,
                        crate::right_panel::DiffLoadState::Unavailable { .. }
                    ) && diff_ready) =>
            {
                self.state.right_panel.diff.begin_list(None);
                self.request_diff_list(cx);
            }
            crate::right_panel::RightPanelTab::Files
                if self.state.right_panel.files.root().is_none()
                    || (self.state.right_panel.files.root().is_some_and(|root| {
                        matches!(
                            root.state,
                            crate::right_panel::ListingState::Unavailable { .. }
                        )
                    }) && has_workspace) =>
            {
                self.request_directory(String::new(), cx);
            }
            crate::right_panel::RightPanelTab::Scripts
                if self.state.right_panel.scripts.load
                    == crate::right_panel::ScriptsLoadState::Idle
                    || (matches!(
                        self.state.right_panel.scripts.load,
                        crate::right_panel::ScriptsLoadState::Unavailable { .. }
                    ) && has_workspace) =>
            {
                self.state.right_panel.scripts.begin_list(None);
                self.request_scripts_list(cx);
            }
            crate::right_panel::RightPanelTab::Terminal
                if self.terminal_gate() == TerminalGate::Ready =>
            {
                if let Some((workspace_id, session_id)) = self.terminal_scope() {
                    // 工作区级终端不要求先发一轮对话。长度前缀隔离不同作用域；不进协议。
                    let key = format!("{}:{workspace_id}:{session_id}", workspace_id.len());
                    if self.state.right_panel.terminal.active_key() != Some(key.as_str()) {
                        self.pending_terminal_size = None;
                        self.state.right_panel.terminal.activate(&key);
                    }
                    if self
                        .state
                        .right_panel
                        .terminal
                        .active()
                        .is_some_and(|view| view.state == crate::right_panel::PtyState::Idle)
                    {
                        self.state.right_panel.terminal.begin_open(&key);
                        self.request_open_pty(cx);
                    }
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------------
    // 脚本与终端（#308 第 5–6 步）
    // ---------------------------------------------------------------------

    /// 读取受管脚本清单。
    fn request_scripts_list(&mut self, cx: &mut Context<Self>) {
        if !self.daemon.status.supports(DaemonFeature::ManagedScripts) {
            self.state.right_panel.scripts.fail_list(
                None,
                crate::right_panel::ScriptsLoadState::Unavailable {
                    summary: "守护进程未协商受管脚本能力".to_owned(),
                    remediation: "请在宿主配置中声明 managed_scripts 能力位后重启守护进程"
                        .to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some(workspace_id) = self.active_workspace_id() else {
            self.state.right_panel.scripts.fail_list(
                None,
                crate::right_panel::ScriptsLoadState::Unavailable {
                    summary: "尚未选中工作区".to_owned(),
                    remediation: "在左栏选中工作区后重试；脚本按工作区隔离".to_owned(),
                },
            );
            cx.notify();
            return;
        };
        let command = crate::daemon::inspector::list_scripts_command(&workspace_id);
        let context = RequestContext::ScriptList { workspace_id };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::ScriptsList, command, context, cx)
        {
            self.state.right_panel.scripts.list_token = Some(request_id);
        }
        cx.notify();
    }

    /// 启动脚本（高风险授权由服务端复核，客户端不伪造 `approval_id`）。
    fn request_script_run(&mut self, script_id: String, cx: &mut Context<Self>) {
        let Some(workspace_id) = self.active_workspace_id() else {
            self.state
                .right_panel
                .scripts
                .mark_failed(&script_id, "尚未选中工作区，无法启动脚本".to_owned());
            cx.notify();
            return;
        };
        let Some(command) = crate::daemon::inspector::run_script_command(&workspace_id, &script_id)
        else {
            self.state
                .right_panel
                .scripts
                .mark_failed(&script_id, "脚本标识不合法，无法启动".to_owned());
            cx.notify();
            return;
        };
        let context = RequestContext::ScriptAction {
            script_id: script_id.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::ScriptRun, command, context, cx)
        {
            self.state
                .right_panel
                .scripts
                .action_tokens
                .insert(script_id, request_id);
        }
        cx.notify();
    }

    /// 停止脚本：`force` 唯一决定温和 / 强制。
    fn request_script_stop(&mut self, run_id: String, force: bool, cx: &mut Context<Self>) {
        let script_id = self
            .state
            .right_panel
            .scripts
            .entries
            .iter()
            .find(|entry| entry.run.as_ref().is_some_and(|run| run.run_id == run_id))
            .map(|entry| entry.script.script_id.as_str().to_owned())
            .unwrap_or_default();
        let command = crate::daemon::inspector::stop_script_command(&run_id, force);
        let context = RequestContext::ScriptAction {
            script_id: script_id.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::ScriptStop, command, context, cx)
        {
            self.state
                .right_panel
                .scripts
                .action_tokens
                .insert(script_id, request_id);
        }
        cx.notify();
    }

    fn publish_right_panel(&self, cx: &mut Context<Self>) {
        let gate = self.terminal_gate();
        let palette = theme_state::current(cx).palette();
        self.right_panel.update(cx, |panel, cx| {
            panel.sync_state(&self.state.right_panel, gate, palette, cx)
        });
    }

    fn terminal_workspace(&self) -> Option<&str> {
        let selected = self.state.active_workspace()?;
        self.daemon
            .projection
            .snapshot()?
            .workspaces
            .iter()
            .any(|workspace| {
                workspace.workspace_id == selected
                    && !workspace.archived
                    && !workspace.needs_recovery
            })
            .then_some(selected)
    }

    fn terminal_scope(&self) -> Option<(&str, String)> {
        let workspace = self.terminal_workspace()?;
        let session = self
            .active_workspace_session()
            .map_or_else(String::new, |(_, session)| session);
        Some((workspace, session))
    }

    fn terminal_gate(&self) -> TerminalGate {
        if self.terminal_workspace().is_none() {
            TerminalGate::Workspace
        } else if self.daemon.status.state != ConnectionState::Online {
            TerminalGate::Connection
        } else if !self.daemon.status.supports(DaemonFeature::ControlledPty) {
            TerminalGate::Capability
        } else {
            TerminalGate::Ready
        }
    }

    /// 打开（或重连）当前作用域的终端。
    fn request_open_pty(&mut self, cx: &mut Context<Self>) {
        if self.terminal_gate() != TerminalGate::Ready {
            return;
        }
        let Some((workspace_id, session_id)) = self.terminal_scope() else {
            return;
        };
        let expected = format!("{}:{workspace_id}:{session_id}", workspace_id.len());
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .filter(|key| *key == expected.as_str())
            .map(str::to_owned)
        else {
            return;
        };
        let (columns, rows) = self
            .state
            .right_panel
            .terminal
            .view(&session_id)
            .map_or((80, 24), |view| (view.columns, view.rows));
        let Some(command) = crate::daemon::inspector::open_pty_command(workspace_id, columns, rows)
        else {
            self.state.right_panel.terminal.fail(
                &session_id,
                crate::right_panel::PtyState::Failed {
                    summary: "终端尺寸不合法，无法打开会话".to_owned(),
                    remediation: "重试一次；若持续失败请查看守护进程日志".to_owned(),
                },
            );
            cx.notify();
            return;
        };
        let context = RequestContext::PtyOpen { session_id };
        self.send_inspector_request(PendingRequestKind::PtyOpen, command, context, cx);
        cx.notify();
    }

    /// 写入终端输入（单次不超过协议上限，由调用方保证切片）。
    fn request_write_pty(&mut self, data: String, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .map(str::to_owned)
        else {
            return;
        };
        let Some(pty_id) = self.state.right_panel.terminal.active_pty_id() else {
            return;
        };
        let Some(command) = crate::daemon::inspector::write_pty_command(&pty_id, &data) else {
            return;
        };
        let context = RequestContext::PtyWrite { session_id };
        self.send_inspector_request(PendingRequestKind::PtyWrite, command, context, cx);
    }

    /// 主动关闭终端会话。
    fn request_close_pty(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .map(str::to_owned)
        else {
            return;
        };
        let Some(pty_id) = self.state.right_panel.terminal.active_pty_id() else {
            self.toasts_push(
                ToastLevel::Warning,
                "还没有可关闭的终端会话".to_owned(),
                Some("先点「重连」打开一个终端".to_owned()),
                cx,
            );
            return;
        };
        let Some(command) = crate::daemon::inspector::close_pty_command(&pty_id) else {
            return;
        };
        self.state.right_panel.terminal.begin_close(&session_id);
        let context = RequestContext::PtyWrite {
            session_id: session_id.clone(),
        };
        self.send_inspector_request(PendingRequestKind::PtyWrite, command, context, cx);
        cx.notify();
    }

    /// 下发终端尺寸（列×行由渲染区像素换算，状态层已去抖）。
    fn request_resize_pty(&mut self, columns: u16, rows: u16, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .map(str::to_owned)
        else {
            return;
        };
        let Some(pty_id) = self.state.right_panel.terminal.active_pty_id() else {
            return;
        };
        let Some(command) = crate::daemon::inspector::resize_pty_command(&pty_id, columns, rows)
        else {
            return;
        };
        let context = RequestContext::PtyResize {
            session_id: session_id.clone(),
        };
        match self.send_inspector_request(PendingRequestKind::PtyResize, command, context, cx) {
            Some(request_id) => {
                self.state
                    .right_panel
                    .terminal
                    .set_resize_token(&session_id, request_id);
            }
            None => {
                self.state
                    .right_panel
                    .terminal
                    .fail_resize(&session_id, None);
            }
        }
    }

    /// 读取一次脚本运行详情（只读快照）。
    fn request_inspect_script(&mut self, run_id: String, cx: &mut Context<Self>) {
        let command = crate::daemon::inspector::inspect_script_command(&run_id);
        let context = RequestContext::ScriptInspect {
            run_id: run_id.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::ScriptInspect, command, context, cx)
        {
            // 令牌必须是 RPC `request_id`；`run_id` 只用于查询与展示。
            self.state.right_panel.scripts.set_inspect_token(request_id);
        }
    }

    /// 终端渲染区测量：换算列×行并派发去抖后的尺寸动作。
    fn on_terminal_measured(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let measured = crate::right_panel::terminal::size_for_area(width, height);
        // 缓存命中没有第二次预绘制；只对新尺寸派发，近似尺寸由 reducer 死区滤除。
        if !self.state.right_panel.terminal.accepts_input()
            || !self.state.overlay.right_drawer_open() && !self.state.inspector.visible
            || self.pending_terminal_size == Some(measured)
        {
            return;
        }
        self.pending_terminal_size = Some(measured);
        let (columns, rows) = measured;
        self.dispatch_workbench(
            WorkbenchAction::TerminalResize { columns, rows },
            window,
            cx,
        );
    }

    /// 复制终端本地缓冲（不改服务端状态）。
    fn copy_terminal_buffer(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .map(str::to_owned)
        else {
            return;
        };
        let Some(text) = self.state.right_panel.terminal.copy_text(&session_id) else {
            return;
        };
        if text.is_empty() {
            self.toasts_push(
                ToastLevel::Info,
                "终端缓冲为空，没有可复制的内容".to_owned(),
                None,
                cx,
            );
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.toasts_push(ToastLevel::Info, "已复制终端缓冲".to_owned(), None, cx);
    }

    /// 粘贴系统剪贴板：按协议 8 KiB 上限切片写入。
    fn paste_into_terminal(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.toasts_push(
                ToastLevel::Warning,
                "剪贴板没有可粘贴的文本".to_owned(),
                Some("先复制一段文本，再按 Ctrl+V".to_owned()),
                cx,
            );
            return;
        };
        if !self.state.right_panel.terminal.accepts_input() {
            self.toasts_push(
                ToastLevel::Info,
                "终端当前不接受输入".to_owned(),
                Some("会话未运行：点「重连」重新打开终端".to_owned()),
                cx,
            );
            return;
        }
        for chunk in chunk_input(&text, soxu_protocol::PTY_INPUT_CHUNK_MAX_BYTES) {
            self.request_write_pty(chunk, cx);
        }
    }

    /// 将面板焦点目标映射到稳定句柄。
    fn panel_focus_handle(&self, target: FocusTarget, cx: &App) -> FocusHandle {
        match target {
            FocusTarget::LeftDrawer => self.left_drawer_focus.clone(),
            FocusTarget::RightPanelRoot => self.diff_focus.clone(),
            FocusTarget::DiffFilter => self.diff_filter_field.read(cx).focus_handle(cx),
            FocusTarget::FileFilter => self.file_filter_field.read(cx).focus_handle(cx),
            FocusTarget::ScriptFilter => self.scripts_filter_field.read(cx).focus_handle(cx),
        }
    }

    /// 开始主题短过渡：记录旧/新色板与起始时刻（减弱动效时直接跳过）。
    fn begin_theme_transition(&mut self, mode: crate::theme::theme_state::ThemeMode, cx: &mut App) {
        let from = theme_state::current(cx).palette();
        theme_state::set_preference(mode, cx);
        let to = theme_state::current(cx).resolved_palette();
        self.theme_transition = if cx.reduce_motion() || self.state.reduce_motion || from == to {
            None
        } else {
            Some(ThemeTransition {
                from,
                to,
                started: Instant::now(),
            })
        };
        let initial = self
            .theme_transition
            .as_ref()
            .map(|transition| transition.from);
        cx.update_global::<theme_state::ThemeState, _>(|state, _| {
            state.set_display_palette(initial)
        });
    }

    fn send_request(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        cx: &mut Context<Self>,
    ) {
        self.send_request_with_context(kind, command, None, cx);
    }

    fn resync_snapshot(&mut self, cx: &mut Context<Self>) {
        if self.daemon.snapshot_refresh.is_some() {
            return;
        }
        let kind = PendingRequestKind::GetStateSnapshot;
        let Some(connection) = &self.connection else {
            self.push_error_toast(
                kind.failure_title(),
                "守护进程连接线程未启动".to_owned(),
                "请尝试重新连接守护进程".to_owned(),
                cx,
            );
            return;
        };
        match connection.resync_snapshot() {
            Ok(request_id) => {
                self.daemon.snapshot_refresh = Some(request_id.clone());
                self.requests.begin_with_context(request_id, kind, None);
                self.sync_statusbar(cx);
            }
            Err(error) => {
                let error = error.actionable();
                self.push_error_toast(
                    kind.failure_title(),
                    error.summary_zh,
                    error.remediation_zh,
                    cx,
                );
            }
        }
    }

    fn send_request_with_context(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        context: Option<RequestContext>,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = &self.connection else {
            let error = crate::daemon::transport_error(
                "守护进程连接线程未启动",
                "确认本机守护进程可访问；预览模式（--preview-fixture）不连接守护进程",
            );
            self.on_request_failed(kind, context, None, &error, cx);
            self.push_error_toast(
                kind.failure_title(),
                error.summary_zh,
                error.remediation_zh,
                cx,
            );
            return;
        };
        match connection.request(command) {
            Ok(request_id) => {
                self.requests.begin_with_context(request_id, kind, context);
                self.sync_statusbar(cx);
            }
            Err(error) => {
                let actionable = error.actionable();
                let (summary, remediation) = (
                    actionable.summary_zh.clone(),
                    actionable.remediation_zh.clone(),
                );
                self.on_request_failed(kind, context, None, &actionable, cx);
                let title = kind.failure_title().to_owned();
                self.push_error_toast(&title, summary, remediation, cx);
            }
        }
    }

    fn begin_interrupt(&mut self, request: InterruptRequest, cx: &mut Context<Self>) {
        let session_id = request.session_id.clone();
        let deadline = self.now_ms.saturating_add(INTERRUPT_IDLE_TIMEOUT_MS);
        if !self.interrupts.begin(request.clone(), deadline) {
            let message = "该会话已有打断请求在等待；未重复发送，也未覆盖原草稿".to_owned();
            self.composer.update(cx, |composer, cx| {
                composer.show_pending(&message, cx);
            });
            self.toasts_push(
                ToastLevel::Warning,
                "打断请求已在等待".to_owned(),
                Some(message),
                cx,
            );
            return;
        }
        self.composer.update(cx, |composer, cx| {
            composer.show_pending("正在停止当前回合；确认并收到空闲事件后将自动发送", cx);
        });
        self.send_request_with_context(
            PendingRequestKind::StopTurn,
            crate::ui::commands::stop_turn(session_id),
            Some(RequestContext::InterruptStop { request }),
            cx,
        );
    }

    fn send_interrupt_submit(&mut self, request: InterruptRequest, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| {
            composer.show_pending("当前回合已停止，正在发送新指令", cx);
        });
        // 已确认空闲时发送 `Queue`：正常情况下立即开启新回合；若其它客户端
        // 恰好抢先开启回合，服务端会安全排队而不是再次拒绝 Interrupt。
        let behavior = ActiveTurnBehavior::Queue;
        self.send_request_with_context(
            PendingRequestKind::SubmitTurn,
            crate::ui::commands::submit_turn(
                request.session_id.clone(),
                request.text.clone(),
                request.chips.clone(),
                behavior,
                request.handoff.clone(),
                request.handoff_scope,
            ),
            Some(RequestContext::SubmitTurn {
                session_id: request.session_id,
                text: request.text,
                chips: request.chips,
                behavior,
            }),
            cx,
        );
    }

    fn pending_idle_sessions<'a>(
        &self,
        snapshot: &'a StateSnapshot,
    ) -> impl Iterator<Item = &'a str> {
        snapshot
            .sessions
            .iter()
            .filter(|session| {
                session.lifecycle == TurnLifecycleState::Idle
                    && self.interrupts.is_pending(&session.session_id)
            })
            .map(|session| session.session_id.as_str())
    }

    fn on_session_idle(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if let Some(request) = self.interrupts.observe_idle(session_id) {
            self.send_interrupt_submit(request, cx);
        }
    }

    fn on_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::SubmitQuickChat { text, chips } => {
                self.submit_first_message(text.clone(), chips.clone(), cx);
            }
            ComposerEvent::Submit {
                session_id,
                text,
                chips,
                behavior,
                lifecycle,
                handoff,
                handoff_scope,
            } => {
                if *behavior == ActiveTurnBehavior::Interrupt
                    && *lifecycle == TurnLifecycleState::Running
                {
                    self.begin_interrupt(
                        InterruptRequest {
                            session_id: session_id.clone(),
                            text: text.clone(),
                            chips: chips.clone(),
                            handoff: handoff.clone(),
                            handoff_scope: *handoff_scope,
                        },
                        cx,
                    );
                    return;
                }
                self.send_request_with_context(
                    PendingRequestKind::SubmitTurn,
                    crate::ui::commands::submit_turn(
                        session_id.clone(),
                        text.clone(),
                        chips.clone(),
                        *behavior,
                        handoff.clone(),
                        *handoff_scope,
                    ),
                    Some(RequestContext::SubmitTurn {
                        session_id: session_id.clone(),
                        text: text.clone(),
                        chips: chips.clone(),
                        behavior: *behavior,
                    }),
                    cx,
                );
            }
            ComposerEvent::Stop { session_id } => {
                if self.interrupts.is_pending(session_id) {
                    self.composer.update(cx, |composer, cx| {
                        composer.show_pending("正在等待当前回合退出，不重复发送停止请求", cx);
                    });
                    return;
                }
                self.send_request_with_context(
                    PendingRequestKind::StopTurn,
                    crate::ui::commands::stop_turn(session_id.clone()),
                    Some(RequestContext::StopTurn {
                        session_id: session_id.clone(),
                    }),
                    cx,
                );
            }
            ComposerEvent::SwitchPermission {
                session_id,
                previous,
                requested,
                agent_id,
                model_id,
                thinking,
                behavior,
            } => {
                self.send_request_with_context(
                    PendingRequestKind::SwitchSessionCapabilities,
                    crate::ui::commands::switch_session_capabilities(
                        session_id.clone(),
                        agent_id.clone(),
                        model_id.clone(),
                        *requested,
                        *thinking,
                        *behavior,
                    ),
                    Some(RequestContext::PermissionSwitch {
                        session_id: session_id.clone(),
                        requested: *requested,
                        previous: *previous,
                    }),
                    cx,
                );
            }
            ComposerEvent::CancelQueued {
                session_id,
                queue_id,
                index,
                item,
                refill,
            } => {
                self.send_request_with_context(
                    PendingRequestKind::CancelQueuedTurn,
                    crate::ui::commands::cancel_queued_turn(session_id.clone(), queue_id.clone()),
                    Some(RequestContext::CancelQueued {
                        session_id: session_id.clone(),
                        index: *index,
                        item: item.clone(),
                        refill: *refill,
                    }),
                    cx,
                );
            }
            ComposerEvent::PromoteQueued {
                session_id,
                queue_id,
                behavior,
                queue,
            } => {
                self.send_request_with_context(
                    PendingRequestKind::PromoteQueuedTurn,
                    crate::ui::commands::promote_queued_turn(
                        session_id.clone(),
                        queue_id.clone(),
                        *behavior,
                    ),
                    Some(RequestContext::PromoteQueued {
                        session_id: session_id.clone(),
                        queue: queue.clone(),
                    }),
                    cx,
                );
            }
            ComposerEvent::FocusDiff => {
                self.state.inspector.visible = true;
                // 变更摘要只携带聚合计数（无逐文件载荷）：打开 Diff 页签、
                // 保留当前选择并给焦点；不重复请求已就绪的补丁。
                self.dispatch_workbench(WorkbenchAction::RevealDiff { path: None }, window, cx);
                let viewport = window.viewport_size();
                let plan = WorkbenchGeometry::for_logical_size(
                    viewport.width.as_f32(),
                    viewport.height.as_f32(),
                )
                .plan;
                if rendered(plan.inspector) {
                    self.diff_focus.focus(window, cx);
                } else {
                    self.toasts_push(
                        ToastLevel::Info,
                        "当前窄视口不并排右栏".to_owned(),
                        Some(
                            "已切到变更对比页签；拉宽窗口或使用后续 #308 的抽屉接线后可直接聚焦"
                                .to_owned(),
                        ),
                        cx,
                    );
                }
                cx.notify();
            }
            ComposerEvent::Notice { message } => {
                self.composer.update(cx, |composer, cx| {
                    composer.show_notice(message, cx);
                });
                self.toasts_push(ToastLevel::Warning, message.clone(), None, cx);
            }
            ComposerEvent::OfflineNotice { message } => {
                self.toasts_push(ToastLevel::Warning, (*message).to_owned(), None, cx);
            }
        }
    }

    fn on_timeline_event(
        &mut self,
        event: &crate::timeline::view::TimelineEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            crate::timeline::view::TimelineEvent::ResolveApproval {
                approval_id,
                action,
                guidance_note,
            } => {
                let Some(approval) = self.runtime.pending_approval(approval_id).cloned() else {
                    let message = "该审批已被其它端处理，当前状态已保留先到结果".to_owned();
                    self.timeline.update(cx, |timeline, cx| {
                        timeline.approval_settled(approval_id, Some(message.clone()), cx);
                    });
                    self.toasts_push(ToastLevel::Warning, message, None, cx);
                    return;
                };
                let note = match validate_approval_decision(
                    *action,
                    approval.high_risk,
                    approval.allow_session_permitted,
                    guidance_note.as_deref(),
                ) {
                    Ok(note) => note,
                    Err(message) => {
                        let message = message.to_owned();
                        self.timeline.update(cx, |timeline, cx| {
                            timeline.approval_settled(approval_id, Some(message.clone()), cx);
                        });
                        self.toasts_push(ToastLevel::Danger, message, None, cx);
                        return;
                    }
                };
                self.send_request_with_context(
                    PendingRequestKind::ResolveApproval,
                    crate::ui::commands::resolve_approval(approval_id.clone(), *action, note),
                    Some(RequestContext::ResolveApproval {
                        approval_id: approval_id.clone(),
                        action: *action,
                        guidance_note: guidance_note.clone(),
                    }),
                    cx,
                );
            }
            crate::timeline::view::TimelineEvent::SubmitAsk {
                request_id,
                answers,
            } => {
                if self.runtime.pending_input(request_id).is_none() {
                    let message = "该结构化提问已被处理；未重复提交答案".to_owned();
                    self.timeline.update(cx, |timeline, cx| {
                        timeline.ask_settled(request_id, Some(message.clone()), cx);
                    });
                    self.toasts_push(ToastLevel::Warning, message, None, cx);
                    return;
                }
                if answers.is_empty()
                    || answers.iter().any(|answer| {
                        answer.selected_option_ids.is_empty()
                            && answer
                                .custom_note
                                .as_ref()
                                .is_none_or(|note| note.trim().is_empty())
                    })
                {
                    let message = "每道题至少选择一个选项或填写自定义补充".to_owned();
                    self.timeline.update(cx, |timeline, cx| {
                        timeline.ask_settled(request_id, Some(message.clone()), cx);
                    });
                    self.toasts_push(ToastLevel::Warning, message, None, cx);
                    return;
                }
                self.send_request_with_context(
                    PendingRequestKind::SubmitUserInput,
                    crate::ui::commands::submit_user_input(PendingUserInputAnswer {
                        request_id: request_id.clone(),
                        answers: answers.clone(),
                        submitted_at: Utc::now(),
                    }),
                    Some(RequestContext::SubmitUserInput {
                        request_id: request_id.clone(),
                    }),
                    cx,
                );
            }
            crate::timeline::view::TimelineEvent::PreviewCheckpoint { checkpoint_id } => {
                self.toasts_push(
                    ToastLevel::Info,
                    format!("打开检查点 {checkpoint_id} 的回退预览"),
                    Some("仅预览，不执行任何写操作；执行能力仍受 M3 授权边界约束".to_owned()),
                    cx,
                );
                self.dispatch_workbench(
                    WorkbenchAction::OpenModal(crate::modals::ModalKind::Rewind),
                    window,
                    cx,
                );
                // 联动：把 Diff 切到该检查点基准（并提示候选列表尚未接入）。
                self.dispatch_workbench(
                    WorkbenchAction::RevealCheckpointDiff {
                        checkpoint_id: checkpoint_id.clone(),
                    },
                    window,
                    cx,
                );
            }
            crate::timeline::view::TimelineEvent::CopyToolText { text } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                self.toasts_push(ToastLevel::Info, "已复制工具卡内容".to_owned(), None, cx);
            }
        }
    }

    fn terminal_accepts_keys(&self) -> bool {
        self.state.right_panel.active == crate::right_panel::RightPanelTab::Terminal
            && self.terminal_gate() == TerminalGate::Ready
            && self.state.right_panel.terminal.accepts_input()
    }

    fn restore_inspector_focus(&self, window: &mut Window, cx: &mut App) {
        let terminal_focused = self
            .right_panel
            .read(cx)
            .terminal_focus()
            .is_focused(window);
        if !self.inspector_is_visible() {
            if terminal_focused || self.diff_focus.contains_focused(window, cx) {
                self.focus_handles.inspector.focus(window, cx);
            }
        } else if terminal_focused && !self.terminal_accepts_keys() {
            self.diff_focus.focus(window, cx);
        }
    }

    fn flush_runtime_bindings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        self.last_viewport = (viewport.width.as_f32(), viewport.height.as_f32());
        let plan = self.current_plan();
        if rendered(plan.sidebar) && self.state.overlay.left_drawer_open() {
            self.state.overlay.close_drawer(OverlayKind::LeftDrawer);
            if self.left_drawer_focus.contains_focused(window, cx) {
                self.focus_handles.sidebar.focus(window, cx);
            }
            self.sync_chrome(cx);
        }
        if rendered(plan.inspector) && self.state.overlay.right_drawer_open() {
            self.state.overlay.close_drawer(OverlayKind::RightDrawer);
        }
        // 右栏首次进入即加载：会话/快照到位后自动发起一次只读请求（不阻塞渲染）。
        self.ensure_inspector_data(cx);
        // 在新一帧卸载或禁用终端输入节点前，将仍停在该句柄上的焦点送回可见控件。
        self.restore_inspector_focus(window, cx);
        if let Some(snapshot) = self.pending_composer_snapshot.take() {
            self.composer.update(cx, |composer, cx| {
                composer.sync_snapshot(&snapshot, window, cx);
            });
        }

        if self.pending_preferences {
            self.apply_preferences_with_window(window, cx);
        }
        let tab_active = self.state.tabs.active_id().map(str::to_owned);
        self.composer.update(cx, |composer, cx| {
            composer.set_allow_quick_chat_submit(tab_active.is_none(), cx);
        });
        // 快速对话页签以 `chat_id` 标识，写命令必须落到它的 `session_id`。
        let active = tab_active.map(|id| self.chat_sessions.get(&id).cloned().unwrap_or(id));
        if self.composer.read(cx).active_session() != active.as_deref() {
            self.composer.update(cx, |composer, cx| {
                composer.set_active_session(active.as_deref(), window, cx);
            });
        }
        if self.composer_session != active {
            if let Some(session_id) = active.as_deref() {
                let stats = self.runtime.telemetry(session_id);
                self.composer.update(cx, |composer, cx| {
                    composer.update_telemetry(session_id, stats, cx);
                });
            }
            self.composer_session = active.clone();
            self.timeline_dirty = true;
            self.force_timeline_flush = true;
            // 终端只在终端页签内位于可用作用域时打开，不随输入舱切换后台建窗。
        }

        let due = self.force_timeline_flush
            || self.now_ms.saturating_sub(self.last_timeline_flush_ms) >= 120;
        if self.timeline_dirty && due {
            let preview_mode = cx.try_global::<PreviewTimeline>().is_some();
            match active.as_deref() {
                Some(session_id) if self.runtime.has_session(session_id) => {
                    let snapshot = self.runtime.timeline_snapshot(session_id);
                    self.timeline.update(cx, |timeline, cx| {
                        timeline.apply_snapshot(snapshot, cx);
                    });
                }
                None if !preview_mode => {
                    self.timeline.update(cx, |timeline, cx| {
                        timeline.apply_snapshot(TimelineSnapshot::default(), cx);
                    });
                }
                _ => {}
            }
            self.timeline_dirty = false;
            self.last_timeline_flush_ms = self.now_ms;
            self.force_timeline_flush = false;
        }
    }

    /// 推进时钟：Toast 自动消退与命令面板防抖。
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.now_ms = self.now_ms.saturating_add(120);
        self.expire_first_message(cx);
        for request in self.interrupts.expire(self.now_ms) {
            let message = format!(
                "等待会话 {} 空闲超时，打断未自动发送；原草稿已保留",
                request.session_id
            );
            self.composer
                .update(cx, |composer, cx| composer.submit_failed(&message, cx));
            self.toasts_push(
                ToastLevel::Danger,
                "打断未完成".to_owned(),
                Some(message),
                cx,
            );
        }
        let expired = self.state.toasts.tick(self.now_ms);
        let recomputed = self
            .state
            .overlay
            .palette_mut()
            .poll(self.now_ms, &self.catalog);
        if expired > 0 || recomputed {
            let palette = theme_state::current(cx).palette();
            self.overlay_host
                .update(cx, |host, cx| host.sync(&self.state, palette, cx));
            cx.notify();
        }
        if self.timeline_dirty
            && (self.force_timeline_flush
                || self.now_ms.saturating_sub(self.last_timeline_flush_ms) >= 120)
        {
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

    /// 在布局前推进全窗共享色板，缓存实体和组件读取同一个值。
    fn advance_theme_frame(&mut self, now: Instant, cx: &mut Context<Self>) {
        let Some(transition) = &self.theme_transition else {
            return;
        };
        let elapsed_ms = now
            .saturating_duration_since(transition.started)
            .as_secs_f32()
            * 1000.0;
        let ratio = (elapsed_ms / crate::ui::widgets::THEME_MS as f32).clamp(0.0, 1.0);
        let target = theme_state::current(cx).resolved_palette();
        let palette = if ratio >= 1.0
            || cx.reduce_motion()
            || self.state.reduce_motion
            || target != transition.to
        {
            self.theme_transition = None;
            None
        } else {
            Some(Palette::lerp(
                &transition.from,
                &transition.to,
                ease_out_expo(ratio),
            ))
        };
        cx.update_global::<theme_state::ThemeState, _>(|state, _| {
            state.set_display_palette(palette)
        });
        self.sync_chrome(cx);
        cx.notify();
    }

    fn schedule_theme_frame(&mut self, window: &Window, cx: &Context<Self>) {
        if self.theme_transition.is_none() || self.theme_frame_pending {
            return;
        }
        self.theme_frame_pending = true;
        let shell = cx.weak_entity();
        window.on_next_frame(move |_, cx| {
            let _ = shell.update(cx, |shell, cx| {
                shell.theme_frame_pending = false;
                shell.advance_theme_frame(Instant::now(), cx);
            });
        });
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
            let ctx = views::action_context(
                self.now_ms,
                &self.catalog,
                self.daemon.status.state == ConnectionState::Online,
                self.daemon.projection.snapshot().map(Arc::as_ref),
                self.current_plan(),
                self.daemon.status.capabilities.as_ref(),
            );
            self.bus.dispatch(&mut self.state, action, &ctx)
        };
        self.apply_effects(effects, window, cx);
        self.rebuild_rows(None);
        self.sync_fields(cx);
        self.sync_chrome(cx);
        self.flush_runtime_bindings(window, cx);
        self.publish_right_panel(cx);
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

    fn terminal_measured(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_terminal_measured(width, height, window, cx);
    }

    fn focus_right_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.diff_focus.is_focused(window) {
            self.diff_focus.focus(window, cx);
        }
    }
}

/// 把 `PanelVisibility` 收敛为「是否并排渲染该面板」。
fn rendered(vis: PanelVisibility) -> bool {
    matches!(vis, PanelVisibility::Docked)
}

impl Render for WorkbenchShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(cx.entity_id());
        soxu_ui::a11y::sync(window);
        soxu_ui::frame_probe::frame_started();
        self.flush_runtime_bindings(window, cx);
        if let Some(handle) = self.pending_focus.take().and_then(|t| self.handle_for(t)) {
            handle.focus(window, cx);
        }
        if let Some(target) = self.pending_panel_focus.take() {
            let handle = self.panel_focus_handle(target, cx);
            handle.focus(window, cx);
        }
        // 首帧把焦点交给壳层根：否则窗口级快捷键（Ctrl+K / Ctrl+B / Esc）永远不会派发。
        if !self.root_focused {
            self.root_focused = true;
            self.root_focus.focus(window, cx);
        }
        self.schedule_theme_frame(window, cx);
        let palette = theme_state::current(cx).palette();
        let drawer_open = self.state.overlay.right_drawer_open();
        let geometry =
            WorkbenchGeometry::for_logical_size(self.last_viewport.0, self.last_viewport.1);
        let plan = geometry.plan;
        let sidebar_docked = self.sidebar_is_docked(plan);
        let left_drawer_open = self.state.overlay.left_drawer_open();
        // 保留可点击遮罩，并让固定宽度的内层跟随裁剪边界横向滑动。
        let drawer_limit = (geometry.logical_width - crate::tokens::spacing::SPACE_8_PX).max(0.0);
        let drawer_width = self.state.sidebar.width.min(drawer_limit);
        let drawer_extent = self
            .left_drawer_slide
            .advance(
                if left_drawer_open { drawer_width } else { 0.0 },
                rendered(plan.sidebar) || self.state.reduce_motion,
                window,
                cx,
            )
            .min(drawer_width);
        self.left_drawer_leaving = !left_drawer_open && drawer_extent > 0.0;
        let mount_left_drawer = left_drawer_open || self.left_drawer_leaving;
        if self.restore_left_drawer_focus && !mount_left_drawer {
            let shell = cx.weak_entity();
            // 与抽屉卸载使用同一帧，等布局提交后再交还可交互焦点。
            window.defer(cx, move |window, cx| {
                let _ = shell.update(cx, |this, cx| {
                    if this.restore_left_drawer_focus && !this.state.overlay.left_drawer_open() {
                        this.restore_left_drawer_focus = false;
                        this.focus_handles.sidebar.focus(window, cx);
                    }
                });
            });
        }
        let inspector_docked = self.inspector_is_docked(plan);
        let (left_width, right_width) =
            self.docked_widths(self.last_viewport.0, sidebar_docked, inspector_docked);
        let inspector_width = if drawer_open {
            // 抽屉在最窄窗口也不得超过视口；选择宽度不写回并排偏好。
            let max = (self.last_viewport.0 - 380.0).max(crate::tokens::layout::INSPECTOR_MIN_PX);
            self.state
                .inspector
                .width
                .min(max)
                .min(self.last_viewport.0)
        } else {
            right_width
        };
        let terminal_gate = self.terminal_gate();
        self.right_panel.update(cx, |panel, cx| {
            panel.sync(
                &self.state.right_panel,
                terminal_gate,
                inspector_width,
                drawer_open,
                palette,
                cx,
            )
        });
        let tabs_empty = self.state.tabs.is_empty();
        let preview_mode = cx.try_global::<PreviewTimeline>().is_some();

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(palette.surface_canvas)
            .text_color(palette.text_primary)
            .font_family(crate::font::UiFontPreset::InterNoto.primary_family());

        let mut titlebar_bounds = div()
            .w_full()
            .h(px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX))
            .flex_none();
        root = root.child(
            self.titlebar
                .clone()
                .cached(titlebar_bounds.style().clone()),
        );

        let mut body = div()
            .flex()
            .flex_row()
            .h(px(geometry.body_height))
            .flex_shrink_0()
            .min_h_0();

        let sidebar_width = if sidebar_docked {
            left_width
        } else {
            self.state.sidebar.width
        };
        if !mount_left_drawer
            && let Some(sidebar) = self.sidebar_slide.render(
                &self.sidebar,
                left_width,
                sidebar_width,
                !rendered(plan.sidebar) || self.state.reduce_motion || self.panel_drag.is_some(),
                window,
                cx,
            )
        {
            let mut slot = div().relative().flex_none().h_full().child(sidebar);
            if sidebar_docked {
                slot = slot.child(self.splitter(PanelId::Sidebar, left_width, window, cx));
            }
            body = body.child(slot);
        }

        let mut canvas = div()
            .debug_selector(|| "workbench-canvas".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .px(px(0.0))
            .overflow_hidden()
            .bg(palette.surface_canvas);
        let composer_geometry = crate::composer::ComposerGeometry::new(
            geometry.logical_width,
            &plan,
            left_width,
            right_width,
        );
        let composer_height = self.composer.update(cx, |composer, cx| {
            composer.sync_geometry(composer_geometry, cx);
            composer.cached_height()
        });
        let mut composer_bounds = div()
            .w_full()
            .h(composer_height.min(px(geometry.body_height)))
            .flex_none()
            .min_w_0();
        let composer = self
            .composer
            .clone()
            .cached(composer_bounds.style().clone());
        if tabs_empty && !preview_mode {
            canvas = canvas.child(views::render_empty_canvas(
                &palette, &self.i18n, composer, cx,
            ));
        } else {
            if !tabs_empty {
                canvas = canvas.child(views::render_tab_strip(
                    &self.state.tabs,
                    &palette,
                    (geometry.logical_width - left_width - right_width).max(0.0),
                    cx,
                ));
            }
            if let Some(rail) = self.subagent_rail(&palette, cx) {
                canvas = canvas.child(rail);
            }
            let mut layout = div().flex_1().min_h_0().min_w_0();
            canvas = canvas
                .child(self.timeline.clone().cached(layout.style().clone()))
                .child(composer);
        }
        body = body.child(canvas);

        let mut inspector_bounds = div().w(px(inspector_width)).h_full().flex_none();
        let inspector_style = inspector_bounds.style().clone();
        if inspector_docked {
            body = body.child(
                div()
                    .relative()
                    .w(px(right_width))
                    .h_full()
                    .flex_none()
                    .child(self.right_panel.clone().cached(inspector_style.clone()))
                    .child(self.splitter(PanelId::Inspector, right_width, window, cx)),
            );
        }
        root = root.child(body);

        if mount_left_drawer {
            let mut sidebar_bounds = div().w(px(drawer_width)).h_full().flex_none();
            let sidebar_style = sidebar_bounds.style().clone();
            let mut scrim = palette.surface_scrim;
            scrim.a *= if drawer_width > 0.0 {
                drawer_extent / drawer_width
            } else {
                0.0
            };
            root = root.child(
                div()
                    .id("left-drawer")
                    .debug_selector(|| "left-drawer".into())
                    .occlude()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_row()
                    .tab_group()
                    .child(
                        div()
                            .debug_selector(|| "left-drawer-clip".into())
                            .relative()
                            .overflow_hidden()
                            .h_full()
                            .w(px(drawer_extent))
                            .flex_none()
                            .child(
                                sidebar_bounds
                                    .id("left-drawer-panel")
                                    .absolute()
                                    .top_0()
                                    .right_0()
                                    .track_focus(&self.left_drawer_focus)
                                    .role(gpui::Role::Group)
                                    .aria_label("左侧抽屉")
                                    .child(self.sidebar.clone().cached(sidebar_style)),
                            ),
                    )
                    .child(
                        div()
                            .id("left-drawer-scrim")
                            .debug_selector(|| "left-drawer-scrim".into())
                            .flex_1()
                            .h_full()
                            .bg(scrim)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dispatch_workbench(
                                    WorkbenchAction::ToggleDrawer(OverlayKind::LeftDrawer),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    // 退场保留缓存视图和像素，鼠标不得再触发其中的按钮。
                    .when(self.left_drawer_leaving, |drawer| {
                        drawer.child(soxu_ui::motion::inert())
                    }),
            );
        }

        // 窄屏：右栏以抽屉覆盖层出现（遮罩点击或 Esc 关闭，焦点由覆盖层宿主统一裁决）。
        if drawer_open {
            let close = WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer);
            root = root.child(
                div()
                    .id("right-drawer")
                    .debug_selector(|| "right-drawer".into())
                    .occlude()
                    .absolute()
                    .top_0()
                    .right_0()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id("right-drawer-scrim")
                            .flex_1()
                            .h_full()
                            .bg(palette.surface_scrim)
                            .on_click(cx.listener(
                                move |this, _event: &gpui::ClickEvent, window, cx| {
                                    this.dispatch_workbench(close.clone(), window, cx);
                                },
                            )),
                    )
                    .child(self.right_panel.clone().cached(inspector_style)),
            );
        }

        let mut statusbar_bounds = div()
            .w_full()
            .h(px(crate::tokens::sizing::STATUSBAR_HEIGHT_PX))
            .flex_none();
        root = root.child(
            self.statusbar
                .clone()
                .cached(statusbar_bounds.style().clone()),
        );

        if self.overlay_host.read(cx).is_visible() {
            let mut overlay_bounds = div().absolute().inset_0();
            root = root.child(
                self.overlay_host
                    .clone()
                    .cached(overlay_bounds.style().clone()),
            );
        }

        root.children(soxu_ui::frame_probe::marker())
            .id("workbench-root")
            .role(gpui::Role::Main)
            .aria_label("Soxu 工作台")
            .track_focus(&self.root_focus)
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let key = &event.keystroke;
                let toggle = key.key == "b"
                    && key.modifiers.secondary(cx)
                    && key.modifiers.number_of_modifiers() == 1;
                if this.restore_left_drawer_focus && !toggle {
                    cx.stop_propagation();
                }
            }))
            .capture_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, cx| {
                if this.restore_left_drawer_focus {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.on_key_down(event, window, cx);
            }))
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
        // 第二优先：终端键位。终端页签里的方向键/Ctrl 组合属于 PTY，不是页签导航。
        if self.terminal_accepts_keys()
            && self
                .right_panel
                .read(cx)
                .terminal_focus()
                .is_focused(window)
        {
            if keystroke.key == "escape" && !keystroke.modifiers.modified() {
                self.diff_focus.focus(window, cx);
                cx.stop_propagation();
                return;
            }
            if !(keystroke.key == "tab" && keystroke.modifiers.modified())
                && let Some(action) = crate::ui::keyboard::terminal_action(keystroke, false)
            {
                self.dispatch_workbench(WorkbenchAction::TerminalKey(action), window, cx);
                cx.stop_propagation();
                return;
            }
        }
        // 第三优先：右栏键位。只有在焦点确实落在右栏（含 `/` 过滤框）时才裁决，
        // 否则输入舱里的 `←/→` 会被错误地当成页签切换。
        use crate::right_panel::FilterFocus;
        let panel = &self.state.right_panel;
        let focused_filter = panel.filter_target().and_then(|target| {
            let field = match target {
                FilterFocus::Diff => &self.diff_filter_field,
                FilterFocus::Files => &self.file_filter_field,
                FilterFocus::Scripts => &self.scripts_filter_field,
            }
            .read(cx);
            field.focus_handle(cx).is_focused(window).then_some(field)
        });
        if self.diff_focus.contains_focused(window, cx)
            && !focused_filter.is_some_and(FilterField::is_composing)
            && let Some(action) = crate::ui::keyboard::right_panel_action(
                keystroke,
                panel.active,
                focused_filter.is_some(),
            )
        {
            self.dispatch_workbench(action, window, cx);
            cx.stop_propagation();
            return;
        }
        let modifiers = keystroke.modifiers;
        let secondary = modifiers.secondary(cx) && modifiers.number_of_modifiers() == 1;
        let action = match (secondary, keystroke.key.as_str()) {
            (true, "k") => Some(WorkbenchAction::OpenSearch),
            _ if crate::settings::is_recorded_search_chord(keystroke, cx) => {
                Some(WorkbenchAction::OpenSearch)
            }
            (true, "b") => Some(WorkbenchAction::ToggleSidebar),
            (true, "j") => Some(WorkbenchAction::ToggleInspector),
            (true, ",") => Some(WorkbenchAction::OpenSettings),
            (true, "w") => Some(WorkbenchAction::CloseActiveTab),
            (true, "pagedown") => Some(WorkbenchAction::CycleTab(1)),
            (true, "pageup") => Some(WorkbenchAction::CycleTab(-1)),
            (false, "escape") if !modifiers.modified() => Some(WorkbenchAction::Escape),
            _ => None,
        };
        if matches!(action, Some(WorkbenchAction::Escape))
            && self.composer.read(cx).is_composing(window, cx)
        {
            return;
        }
        if let Some(action) = action {
            self.dispatch_workbench(action, window, cx);
            cx.stop_propagation();
        } else if keystroke.key == "tab"
            && !(gpui::Modifiers {
                shift: false,
                ..modifiers
            })
            .modified()
        {
            let overlay = &self.state.overlay;
            let drawer_scope = if overlay.modal_open() || overlay.palette().is_open() {
                None
            } else if overlay.right_drawer_open() {
                Some(&self.diff_focus)
            } else if overlay.left_drawer_open() {
                Some(&self.left_drawer_focus)
            } else {
                None
            };
            if let Some(scope) = drawer_scope {
                soxu_ui::keynav::step_within(scope, !modifiers.shift, window, cx);
            } else if modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
        }
    }
}

/// 按协议上限把文本切成不超过 `max_bytes` 的片段（严格落在 UTF-8 字符边界）。
fn chunk_input(text: &str, max_bytes: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if !current.is_empty() && current.len() + ch.len_utf8() > max_bytes {
            chunks.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// 离线偏好目录：`%LOCALAPPDATA%\Soxu` 一类系统应用数据目录，绝不写用户配置文件目录。
///
/// 以平台环境变量直接派生，不引入新的第三方依赖；目录不可用时不落盘。
fn offline_data_dir() -> Option<std::path::PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|home| std::path::PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|home| std::path::PathBuf::from(home).join(".local/share"))
            })
    };
    base.map(|base| base.join("Soxu"))
}

fn unexpected_result_error() -> soxu_protocol::ActionableError {
    crate::daemon::transport_error(
        "守护进程返回了与请求不匹配的结果",
        "重试一次；若持续失败请查看守护进程日志中的 request_id",
    )
}

fn validate_approval_decision(
    action: ApprovalResolutionKind,
    high_risk: bool,
    allow_session_permitted: bool,
    guidance_note: Option<&str>,
) -> Result<Option<String>, &'static str> {
    if action == ApprovalResolutionKind::AllowSession && (high_risk || !allow_session_permitted) {
        return Err("高危审批禁止会话级放行；请选择「允许一次」或「拒绝并指导修改」");
    }
    let note = guidance_note
        .map(str::trim)
        .filter(|note| !note.is_empty())
        .map(str::to_owned);
    if action == ApprovalResolutionKind::RejectWithGuidance && note.is_none() {
        return Err("拒绝审批必须填写非空指导意见");
    }
    Ok(note)
}

/// 工作区级请求的权威目标裁决。
///
/// `selected` 是用户在左栏选中的工作区（`RevealWorkspace` 的选中），它是**唯一权威**：
/// 当前页签的会话若属于别的工作区，返回 `None` 表示「不得拿它的身份代答」；
/// 快速对话没有工作树，同样返回 `None`。
fn session_workspace_pair(
    target: &soxu_protocol::SessionTarget,
    session_id: &str,
    selected: Option<&str>,
) -> Option<(String, String)> {
    let workspace_id = match target {
        soxu_protocol::SessionTarget::Workspace { workspace_id } => workspace_id.clone(),
        soxu_protocol::SessionTarget::QuickChat { .. } => return None,
    };
    if selected.is_some_and(|selected| selected != workspace_id) {
        return None;
    }
    Some((workspace_id, session_id.to_owned()))
}

/// 请求上下文所属的工作区（只有工作区级请求才带）。
fn request_workspace(context: &RequestContext) -> Option<&str> {
    match context {
        RequestContext::DiffList { workspace_id, .. }
        | RequestContext::DiffReview { workspace_id, .. }
        | RequestContext::DirectoryListing { workspace_id, .. }
        | RequestContext::ScriptList { workspace_id } => Some(workspace_id.as_str()),
        _ => None,
    }
}

/// 上下文是否已不属于当前权威工作区：陈旧响应一律丢弃，不写回视图。
fn request_is_stale(context: &RequestContext, current: Option<&str>) -> bool {
    request_workspace(context).is_some_and(|workspace_id| current != Some(workspace_id))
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

    /// 阻断 5：选中工作区是权威目标；别的会话不得替它作答。
    #[gpui::test]
    fn composer_typing_preserves_cached_chrome(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        cx.run_until_parked();
        let (siblings, composer) = window
            .update(cx, |shell, window, cx| {
                shell
                    .composer
                    .update(cx, |composer, cx| composer.focus_editor(window, cx));
                (
                    [
                        shell.titlebar.entity_id(),
                        shell.sidebar.entity_id(),
                        shell.statusbar.entity_id(),
                        shell.timeline.entity_id(),
                        shell.right_panel.entity_id(),
                    ],
                    shell.composer.entity_id(),
                )
            })
            .expect("完整工作台已挂载");
        // GPUI 切换到键盘输入模式时全窗刷新一次以更新焦点环，先稳定该帧。
        cx.simulate_keystrokes(*window, "end");
        cx.run_until_parked();
        let initial = siblings.map(soxu_ui::redraw::renders);
        let composer_initial = soxu_ui::redraw::renders(composer);
        assert!(initial.iter().all(|count| *count > 0));
        assert!(composer_initial > 0);

        for text in ["一", "轮", "文本"] {
            cx.simulate_input(*window, text);
            cx.run_until_parked();
            assert_eq!(siblings.map(soxu_ui::redraw::renders), initial);
        }
        assert!(soxu_ui::redraw::renders(composer) >= composer_initial + 3);
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.composer.read(cx).draft_text(cx), "一轮文本")
            })
            .expect("输入舱可读");
    }

    #[gpui::test]
    fn refresh_button_reports_offline_and_applies_online_snapshots(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        visual.run_until_parked();
        assert!(visual.debug_bounds("workbench-toasts").is_none());

        let click_refresh = |visual: &mut gpui::VisualTestContext| {
            let button = visual
                .debug_bounds("statusbar-refresh")
                .expect("状态栏刷新入口始终存在");
            visual.simulate_click(button.center(), gpui::Modifiers::none());
            visual.run_until_parked();
        };
        let (connection, mut request) = DaemonConnection::recording();
        let (feed, updates) = tokio::sync::mpsc::channel(4);
        window
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                WorkbenchShell::pump_daemon_updates(updates, window, cx);
            })
            .expect("安装双向通道夹具");
        click_refresh(visual);
        assert!(
            visual.debug_bounds("workbench-toasts").is_some(),
            "无需推进时钟即显示"
        );
        assert!(request().is_none());
        window
            .update(cx, |shell, _, _| {
                let toast = shell.state.toasts.latest().expect("离线点击即时生成 Toast");
                assert_eq!(toast.title, "守护进程未连接");
            })
            .expect("离线提示");

        window
            .update(cx, |shell, _, cx| {
                shell.now_ms = ToastLevel::Warning.dwell_ms();
                shell.tick(cx);
            })
            .expect("到期后应卸载提示容器");
        visual.run_until_parked();
        assert!(visual.debug_bounds("workbench-toasts").is_none());

        feed.try_send(DaemonUpdate::Snapshot {
            snapshot: Arc::new(refresh_fixture("before")),
            status: DaemonStatus {
                state: ConnectionState::Online,
                latest_seq: Some(10),
                last_applied: Some(10),
                ..DaemonStatus::default()
            },
        })
        .expect("后台发送在线首屏");
        visual.run_until_parked();
        click_refresh(visual);
        assert!(visual.debug_bounds("sidebar-row:project:before").is_some());
        let outgoing = request().expect("按钮实际投递命令");
        assert_eq!(
            outgoing.operation,
            crate::daemon::WorkerRequest::ResyncSnapshot
        );
        assert!(request().is_none());
        assert!(visual.debug_bounds("workbench-toasts").is_none());
        feed.try_send(reconciled_response(outgoing, refresh_fixture("after"), 12))
            .expect("后台发送刷新回包");
        visual.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.state.tabs.active_id(), Some("after"));
                assert_eq!(shell.composer.read(cx).active_session(), Some("after"));
                assert_eq!(
                    shell.daemon.status.last_applied,
                    Some(12),
                    "投影跟随同步快照的游标"
                );
                let toast = shell.state.toasts.latest().expect("应用之后才显示成功");
                assert_eq!(
                    (toast.level, toast.title.as_str()),
                    (ToastLevel::Success, "已刷新工作台状态")
                );
            })
            .expect("回包进入真实结算路径");
        visual.run_until_parked();
        assert!(visual.debug_bounds("sidebar-row:project:before").is_none());
        assert!(visual.debug_bounds("sidebar-row:project:after").is_some());
        assert!(visual.debug_bounds("workbench-toasts").is_some());
    }

    pub(super) fn refresh_fixture(id: &str) -> StateSnapshot {
        StateSnapshot {
            projects: vec![soxu_protocol::ProjectSummary {
                project_id: id.into(),
                name: format!("测试项目 {id}"),
                display_path: "~/fixture".into(),
                root_path: "fixture".into(),
                is_git_repo: false,
                default_branch: None,
                aggregated_bucket: soxu_protocol::WorkspaceBucket::Done,
                workspace_count: 0,
            }],
            sessions: vec![soxu_protocol::SessionSummary {
                session_id: id.into(),
                target: soxu_protocol::SessionTarget::QuickChat { chat_id: id.into() },
                title: format!("测试会话 {id}"),
                agent_id: "pi".into(),
                model_id: String::new(),
                thinking: None,
                permission: Default::default(),
                lifecycle: TurnLifecycleState::Idle,
                bucket: soxu_protocol::WorkspaceBucket::Done,
                archived: false,
                native_session_id: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            }],
            ..StateSnapshot::default()
        }
    }

    fn reconciled_response(
        request: crate::daemon::RecordedRequest,
        snapshot: StateSnapshot,
        baseline: u64,
    ) -> DaemonUpdate {
        assert_eq!(
            request.operation,
            crate::daemon::WorkerRequest::ResyncSnapshot
        );
        DaemonUpdate::Response {
            request_id: request.request_id,
            outcome: RequestOutcome::SnapshotReconciled {
                snapshot_floor_seq: baseline,
                snapshot: Arc::new(snapshot),
                status: Box::new(DaemonStatus {
                    state: ConnectionState::Online,
                    latest_seq: Some(baseline),
                    last_applied: Some(baseline),
                    ..DaemonStatus::default()
                }),
            },
        }
    }

    #[gpui::test]
    fn late_snapshot_response_cannot_overwrite_newer_event_projection(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        let (connection, mut request) = DaemonConnection::recording();
        let status = DaemonStatus {
            state: ConnectionState::Online,
            latest_seq: Some(10),
            last_applied: Some(10),
            ..DaemonStatus::default()
        };
        window
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(refresh_fixture("before")),
                        status: status.clone(),
                    },
                    window,
                    cx,
                );
            })
            .expect("先建立 seq=10 的投影");
        visual.run_until_parked();
        let refresh = visual
            .debug_bounds("statusbar-refresh")
            .expect("存在刷新入口");
        visual.simulate_click(refresh.center(), gpui::Modifiers::none());
        let outgoing = request().expect("点击触发刷新");
        window
            .update(cx, |shell, window, cx| {
                let mut updated = refresh_fixture("newer");
                // 同批保留现行输入会话，验证晚到快照不会改写侧栏/会话。
                updated.sessions = refresh_fixture("before").sessions;
                shell.apply_daemon_update(
                    DaemonUpdate::Events {
                        events: vec![soxu_protocol::EventEnvelope::new(
                            11,
                            soxu_protocol::DaemonEvent::SnapshotSynced(updated),
                        )],
                        status: DaemonStatus {
                            last_applied: Some(11),
                            latest_seq: Some(11),
                            ..status
                        },
                    },
                    window,
                    cx,
                );
                shell.apply_daemon_update(
                    DaemonUpdate::Response {
                        request_id: outgoing.request_id,
                        outcome: RequestOutcome::Ok(Box::new(RpcResultData::StateSnapshot(
                            refresh_fixture("stale"),
                        ))),
                    },
                    window,
                    cx,
                );
                assert_eq!(shell.daemon.status.last_applied, Some(11));
                assert_eq!(shell.state.tabs.active_id(), Some("before"));
                let projection = shell.daemon.projection.snapshot().expect("仍有有效投影");
                assert_eq!(
                    projection
                        .projects
                        .first()
                        .map(|project| project.project_id.as_str()),
                    Some("newer")
                );
                assert!(
                    shell
                        .state
                        .toasts
                        .iter()
                        .all(|toast| toast.level != ToastLevel::Success)
                );
            })
            .expect("更高 seq 到达后，原刷新结果不可覆盖");
        visual.run_until_parked();
        assert!(visual.debug_bounds("sidebar-row:project:newer").is_some());
        assert!(visual.debug_bounds("sidebar-row:project:stale").is_none());
    }

    #[gpui::test]
    fn worker_backpressure_delivers_newer_event_before_refresh_response(
        cx: &mut gpui::TestAppContext,
    ) {
        use futures_util::{SinkExt, StreamExt};
        use soxu_protocol::{
            ClientHello, DaemonEvent, EventEnvelope, RpcRequest, RpcResponse, ServerHello,
        };
        use tokio_tungstenite::tungstenite::Message;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("隔离回环端口");
        listener.set_nonblocking(true).expect("非阻塞回环监听");
        let endpoint = DaemonEndpoint::parse(&listener.local_addr().expect("测试端口").to_string())
            .expect("端点合法");
        let (worker_read, pong) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("测试服务运行时");
            runtime.block_on(async move {
                tokio::time::timeout(Duration::from_secs(5), async move {
                    let listener = tokio::net::TcpListener::from_std(listener).expect("回环监听");
                    let (stream, _) = listener.accept().await.expect("接受客户端");
                    let mut socket = tokio_tungstenite::accept_async(stream)
                        .await
                        .expect("WebSocket 握手");
                    let hello = socket.next().await.expect("客户端握手").expect("读取握手");
                    let _: ClientHello = serde_json::from_str(hello.to_text().expect("文本握手"))
                        .expect("ClientHello");
                    let hello = ServerHello {
                        daemon_version: "test".into(),
                        daemon_fingerprint: "test".into(),
                        protocol_version: soxu_protocol::PROTOCOL_VERSION,
                        magpie_detected: false,
                        capabilities: None,
                        snapshot_seq: Some(10),
                        latest_seq: 10,
                        snapshot: refresh_fixture("before"),
                    };
                    socket
                        .send(Message::Text(
                            serde_json::to_string(&hello).expect("握手 JSON").into(),
                        ))
                        .await
                        .expect("发送握手");
                    let request = socket
                        .next()
                        .await
                        .expect("来自刷新按钮的 RPC")
                        .expect("读取刷新 RPC");
                    let request: RpcRequest =
                        serde_json::from_str(request.to_text().expect("文本 RPC"))
                            .expect("刷新请求 JSON");
                    assert_eq!(request.command, RpcCommand::GetStateSnapshot);
                    let event = EventEnvelope::new(
                        11,
                        DaemonEvent::SnapshotSynced(refresh_fixture("newer")),
                    );
                    let response = RpcResponse::ok(
                        request.request_id,
                        RpcResultData::StateSnapshot(refresh_fixture("stale")),
                    );
                    for json in [
                        serde_json::to_string(&event),
                        serde_json::to_string(&response),
                    ] {
                        socket
                            .send(Message::Text(json.expect("更新 JSON").into()))
                            .await
                            .expect("发送更新");
                    }
                    socket
                        .send(Message::Ping(vec![11].into()))
                        .await
                        .expect("发送读取屏障");
                    let reply = socket
                        .next()
                        .await
                        .expect("收到 worker 的 Pong")
                        .expect("读取 Pong");
                    assert!(matches!(reply, Message::Pong(bytes) if bytes.as_ref() == [11]));
                    worker_read.send(()).expect("通知测试释放背压");
                    assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
                })
                .await
                .expect("夹具必须在预算内完成");
            });
        });
        let (connection, backpressure, mut updates) =
            DaemonConnection::single_slot_worker(endpoint);
        let reader = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("测试接收运行时");
        let next_update = |updates: &mut tokio::sync::mpsc::Receiver<DaemonUpdate>| {
            reader.block_on(async {
                tokio::time::timeout(Duration::from_secs(3), updates.recv())
                    .await
                    .expect("收到后台更新")
                    .expect("通道仍连接")
            })
        };
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        assert!(matches!(next_update(&mut updates), DaemonUpdate::Status(_)));
        let snapshot = next_update(&mut updates);
        assert!(matches!(snapshot, DaemonUpdate::Snapshot { .. }));
        let status = next_update(&mut updates);
        assert!(matches!(status, DaemonUpdate::Status(_)));
        window
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                shell.apply_daemon_update(snapshot, window, cx);
                shell.apply_daemon_update(status, window, cx);
                assert_eq!(shell.daemon.status.last_applied, Some(10));
            })
            .expect("UI 建立 seq=10 的投影");
        backpressure
            .try_send(DaemonUpdate::Response {
                request_id: "occupied-slot".into(),
                outcome: RequestOutcome::Ok(Box::new(RpcResultData::Ack)),
            })
            .expect("占满唯一投递槽");
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        visual.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                // 保留普通 RPC 的背压顺序回归。状态栏刷新另行覆盖带游标的副握手。
                shell.send_request(
                    PendingRequestKind::GetStateSnapshot,
                    RpcCommand::GetStateSnapshot,
                    cx,
                );
            })
            .expect("直接发送普通 RPC");
        pong.recv_timeout(Duration::from_secs(3))
            .expect("放开 UI 通道前，worker 已读完事件与回包");
        assert_eq!(backpressure.capacity(), 0);
        assert!(
            matches!(next_update(&mut updates), DaemonUpdate::Response { request_id, .. } if request_id == "occupied-slot")
        );
        let event = next_update(&mut updates);
        assert!(
            matches!(&event, DaemonUpdate::Events { events, .. } if events.first().is_some_and(|event| event.seq == 11))
        );
        let response = next_update(&mut updates);
        assert!(
            matches!(&response, DaemonUpdate::Response { outcome: RequestOutcome::Ok(payload), .. } if matches!(payload.as_ref(), RpcResultData::StateSnapshot(_)))
        );
        window
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(event, window, cx);
                shell.apply_daemon_update(response, window, cx);
                let projection = shell.daemon.projection.snapshot().expect("保留更新的投影");
                assert_eq!(
                    projection.projects.first().expect("存在项目").project_id,
                    "newer"
                );
                assert_eq!(shell.daemon.status.last_applied, Some(11));
                assert!(
                    shell
                        .state
                        .toasts
                        .iter()
                        .all(|toast| toast.title != "已刷新工作台状态")
                );
                if let Some(mut connection) = shell.connection.take() {
                    connection.shutdown();
                }
            })
            .expect("按 worker 实际投递顺序消费更新");
        visual.run_until_parked();
        assert!(visual.debug_bounds("sidebar-row:project:newer").is_some());
        assert!(visual.debug_bounds("sidebar-row:project:stale").is_none());
        server.join().expect("测试服务正常结束");
    }

    #[gpui::test]
    fn refresh_side_handshake_preserves_streams_and_ignores_covered_broadcasts(
        cx: &mut gpui::TestAppContext,
    ) {
        refresh_with_late_events(cx, LateEvents::Pty, false);
        refresh_with_late_events(cx, LateEvents::Queue, false);
    }

    #[gpui::test]
    fn covered_requests_rebuild_history_without_reopening_pending_items(
        cx: &mut gpui::TestAppContext,
    ) {
        refresh_with_late_events(cx, LateEvents::Approval, false);
        refresh_with_late_events(cx, LateEvents::Question, false);
    }

    #[gpui::test]
    fn settlements_after_snapshot_floor_restore_history_without_reopening_pending(
        cx: &mut gpui::TestAppContext,
    ) {
        refresh_with_late_events(cx, LateEvents::ApprovalAfterFloor, false);
        refresh_with_late_events(cx, LateEvents::QuestionAfterFloor, false);
    }

    #[gpui::test]
    fn live_snapshot_broadcast_keeps_history_and_requests_awaiting_settlement(
        cx: &mut gpui::TestAppContext,
    ) {
        refresh_with_late_events(cx, LateEvents::ApprovalAfterFloor, true);
        refresh_with_late_events(cx, LateEvents::QuestionAfterFloor, true);
    }

    #[derive(Clone, Copy)]
    enum LateEvents {
        Pty,
        Queue,
        Approval,
        Question,
        ApprovalAfterFloor,
        QuestionAfterFloor,
    }

    impl LateEvents {
        fn waits_for_settlement(self) -> bool {
            matches!(
                self,
                Self::Approval
                    | Self::Question
                    | Self::ApprovalAfterFloor
                    | Self::QuestionAfterFloor
            )
        }

        fn crosses_floor(self) -> bool {
            matches!(self, Self::ApprovalAfterFloor | Self::QuestionAfterFloor)
        }
    }

    fn refresh_with_late_events(
        cx: &mut gpui::TestAppContext,
        scenario: LateEvents,
        broadcast: bool,
    ) {
        use crate::timeline::model::TimelineRowTarget;
        use futures_util::{SinkExt, StreamExt};
        use soxu_protocol::{
            ApprovalAuditRecord, ApprovalItemSnapshot, ClientHello, DaemonEvent, EventEnvelope,
            PendingUserInputRequest, PtyCommandResult, PtyEvent, PtyExitStatus, PtyInputData,
            PtyOutputChunk, PtySessionId, PtySessionSnapshot, PtySessionState, PtySize,
            QueuedMessageItem, RpcRequest, RpcResponse, ServerHello, WorkspaceIsolation,
            WorkspaceSummary, WritePtyRequest, WritePtyResponse,
        };
        use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
        type TestSocket = WebSocketStream<tokio::net::TcpStream>;

        async fn send(socket: &mut TestSocket, value: &impl serde::Serialize) {
            let raw = serde_json::to_string(value).expect("测试帧可序列化");
            socket
                .send(Message::Text(raw.into()))
                .await
                .expect("发送测试帧");
        }
        async fn accept(listener: &tokio::net::TcpListener) -> TestSocket {
            let (stream, _) = listener.accept().await.expect("回环连接");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("WebSocket 握手");
            let hello = socket
                .next()
                .await
                .expect("ClientHello")
                .expect("读取 ClientHello");
            let hello: ClientHello =
                serde_json::from_str(hello.to_text().expect("握手文本")).expect("解析 ClientHello");
            assert_eq!(hello.after_seq, None);
            socket
        }
        fn hello(seq: u64, snapshot: StateSnapshot) -> ServerHello {
            ServerHello {
                daemon_version: "fixture".into(),
                daemon_fingerprint: "same-daemon".into(),
                protocol_version: soxu_protocol::PROTOCOL_VERSION,
                magpie_detected: false,
                capabilities: None,
                snapshot_seq: Some(seq),
                latest_seq: seq,
                snapshot,
            }
        }
        fn registry(id: &str) -> StateSnapshot {
            let mut snapshot = refresh_fixture(id);
            snapshot.sessions = refresh_fixture("history").sessions;
            snapshot.workspaces.push(WorkspaceSummary {
                workspace_id: id.into(),
                project_id: id.into(),
                project_name: id.into(),
                display_path: "~/fixture".into(),
                branch: "main".into(),
                isolation: WorkspaceIsolation::Local,
                agent_id: "pi".into(),
                model_id: "fixture".into(),
                bucket: soxu_protocol::WorkspaceBucket::Done,
                summary: String::new(),
                diff_stat: String::new(),
                label: None,
                archived: false,
                needs_recovery: false,
                recovery_reason: None,
                updated_at: Utc::now(),
            });
            snapshot
        }

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("隔离回环端口");
        listener.set_nonblocking(true).expect("非阻塞监听");
        let endpoint = DaemonEndpoint::parse(&listener.local_addr().expect("测试端口").to_string())
            .expect("端点合法");
        let (release, wait) = tokio::sync::oneshot::channel();
        let settlement_seq = 6 + u64::from(scenario.crosses_floor()) + u64::from(broadcast);
        let (allow_settlement, wait_for_request) = tokio::sync::oneshot::channel();
        let mut allow_settlement = Some(allow_settlement);
        let server = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("回环服务运行时");
            runtime.block_on(async move {
                tokio::time::timeout(Duration::from_secs(12), async move {
                    let listener = tokio::net::TcpListener::from_std(listener).expect("回环监听");
                    let mut main = accept(&listener).await;
                    send(&mut main, &hello(4, registry("old"))).await;
                    let request = main
                        .next()
                        .await
                        .expect("主连接保留普通请求")
                        .expect("读取在途请求");
                    let request: RpcRequest =
                        serde_json::from_str(request.to_text().expect("RPC 文本"))
                            .expect("RPC 请求");
                    let RpcCommand::WritePty(pty_request) = request.command else {
                        panic!("主连接应收到正在途的 PTY 写入")
                    };

                    // 每个回环用独立的一对主事件序号覆盖不同的快照外副作用。
                    let [five, six] = match scenario {
                        LateEvents::Pty => {
                            let output =
                                PtyOutputChunk::split_output(&pty_request.pty_id, 1, "输出保留")
                                    .pop()
                                    .expect("单个输出块");
                            [
                                DaemonEvent::PtyActivity(PtyEvent::Output(output)),
                                DaemonEvent::PtyActivity(PtyEvent::Exited {
                                    pty_id: pty_request.pty_id.clone(),
                                    exit: PtyExitStatus {
                                        exit_code: Some(4),
                                        exit_signal: None,
                                    },
                                    last_sequence: 1,
                                }),
                            ]
                        }
                        LateEvents::Queue => [
                            DaemonEvent::SnapshotSynced(registry("old")),
                            DaemonEvent::QueueUpdated {
                                session_id: "history".into(),
                                queued: vec![QueuedMessageItem {
                                    queue_id: "retained".into(),
                                    session_id: "history".into(),
                                    text: "待发消息保留".into(),
                                    chips: Vec::new(),
                                    behavior: ActiveTurnBehavior::Queue,
                                    created_at: Utc::now(),
                                }],
                            },
                        ],
                        LateEvents::Approval | LateEvents::ApprovalAfterFloor => [
                            DaemonEvent::ApprovalRequested(ApprovalItemSnapshot {
                                approval_id: "late-approval".into(),
                                session_id: "history".into(),
                                target: soxu_protocol::SessionTarget::QuickChat {
                                    chat_id: "history".into(),
                                },
                                branch_label: "main".into(),
                                agent_id: "pi".into(),
                                tool_kind: "shell".into(),
                                command_or_target: "git status".into(),
                                risk_note: String::new(),
                                high_risk: false,
                                allow_session_permitted: true,
                                diff_preview: Vec::new(),
                                audit: None,
                                created_at: Utc::now(),
                            }),
                            DaemonEvent::ApprovalResolved {
                                approval_id: "late-approval".into(),
                                session_id: "history".into(),
                                audit: ApprovalAuditRecord {
                                    resolution: ApprovalResolutionKind::ApproveOnce,
                                    resolved_by: "fixture".into(),
                                    guidance_note: None,
                                    resolved_at: Utc::now(),
                                },
                            },
                        ],
                        LateEvents::Question | LateEvents::QuestionAfterFloor => [
                            DaemonEvent::UserInputRequested(PendingUserInputRequest {
                                request_id: "late-question".into(),
                                session_id: "history".into(),
                                title: "迟到的原题".into(),
                                questions: Vec::new(),
                                created_at: Utc::now(),
                            }),
                            DaemonEvent::UserInputSubmitted(PendingUserInputAnswer {
                                request_id: "late-question".into(),
                                answers: Vec::new(),
                                submitted_at: Utc::now(),
                            }),
                        ],
                    };
                    let five = if broadcast {
                        send(&mut main, &EventEnvelope::new(5, five)).await;
                        None
                    } else {
                        Some(five)
                    };
                    let mut side = accept(&listener).await;
                    let mut refreshed = registry("new");
                    if broadcast {
                        refreshed.projects.extend(registry("unrelated").projects);
                        refreshed
                            .workspaces
                            .extend(registry("unrelated").workspaces);
                    }
                    send(&mut side, &hello(6, refreshed)).await;
                    assert!(
                        matches!(side.next().await, Some(Ok(Message::Close(_)))),
                        "副连接只做握手并优雅关闭"
                    );
                    wait.await.expect("客户端先应用副握手快照");
                    if let Some(five) = five {
                        send(&mut main, &EventEnvelope::new(5, five)).await;
                    }
                    if scenario.crosses_floor() {
                        send(
                            &mut main,
                            &EventEnvelope::new(
                                6,
                                DaemonEvent::CatchUpCompleted {
                                    from_seq: 6,
                                    to_seq: 6,
                                    count: 1,
                                },
                            ),
                        )
                        .await;
                    }
                    if broadcast {
                        send(
                            &mut main,
                            &EventEnvelope::new(7, DaemonEvent::SnapshotSynced(registry("new"))),
                        )
                        .await;
                    }
                    if scenario.waits_for_settlement() {
                        wait_for_request
                            .await
                            .expect("先核验请求帧及相应游标才放行结算");
                    }
                    send(&mut main, &EventEnvelope::new(settlement_seq, six)).await;
                    send(
                        &mut main,
                        &RpcResponse::ok(
                            request.request_id,
                            RpcResultData::ControlledPty(PtyCommandResult::Written(
                                WritePtyResponse {
                                    pty_id: pty_request.pty_id,
                                    accepted_bytes: 1,
                                },
                            )),
                        ),
                    )
                    .await;
                    let next_project = registry("next").projects.pop().expect("新事件项目");
                    send(
                        &mut main,
                        &EventEnvelope::new(
                            settlement_seq + 1,
                            DaemonEvent::ProjectUpdated(next_project),
                        ),
                    )
                    .await;

                    // 第二次副握手返回落后于主连接的头部，必须可重试失败。
                    let mut stale_side = accept(&listener).await;
                    send(&mut stale_side, &hello(6, registry("old"))).await;
                    assert!(matches!(
                        stale_side.next().await,
                        Some(Ok(Message::Close(_)))
                    ));
                    // 第三次副握手挂起时主动关闭主连接，刷新必须以原请求 ID 失败。
                    let _waiting_side = accept(&listener).await;
                    main.send(Message::Close(None))
                        .await
                        .expect("夹具关闭主连接");
                })
                .await
                .expect("回环测试在预算内完成");
            });
        });
        let (connection, _producer, mut updates) = DaemonConnection::single_slot_worker(endpoint);
        let reader = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("接收运行时");
        let next = |updates: &mut tokio::sync::mpsc::Receiver<DaemonUpdate>| {
            reader.block_on(async {
                tokio::time::timeout(Duration::from_secs(4), updates.recv())
                    .await
                    .expect("收到后台更新")
                    .expect("后台仍连接")
            })
        };
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        assert!(matches!(next(&mut updates), DaemonUpdate::Status(_)));
        let initial = next(&mut updates);
        assert!(matches!(initial, DaemonUpdate::Snapshot { .. }));
        let apply = |update, cx: &mut gpui::TestAppContext| {
            window
                .update(cx, |shell, window, cx| {
                    shell.apply_daemon_update(update, window, cx)
                })
                .expect("投递到完整工作台");
        };
        let confirm_history = |shell: &WorkbenchShell, cx: &App| {
            let timeline = shell.timeline.read(cx).snapshot();
            assert!(timeline.rows().iter().any(|row| matches!(timeline.target(row.id), Some(TimelineRowTarget::Ask(ask)) if ask.request_id == "known-answer" && ask.submitted_at.is_some())));
            assert!(timeline.rows().iter().any(|row| matches!(timeline.target(row.id), Some(TimelineRowTarget::Approval(approval)) if approval.approval_id == "known-approval" && approval.audit.is_some())));
        };
        let pty_id = PtySessionId::try_from("pty-history".to_owned()).expect("合法 PTY 测试 ID");
        let rpc_id = connection
            .request(RpcCommand::WritePty(WritePtyRequest {
                pty_id: pty_id.clone(),
                data: PtyInputData::try_from("x".to_owned()).expect("合法 PTY 输入"),
            }))
            .expect("队列接收在途 PTY 请求");
        window
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                shell.state.expanded.extend([
                    "project:old".to_owned(),
                    "project:new".to_owned(),
                    "project:unrelated".to_owned(),
                ]);
                shell.apply_daemon_update(initial, window, cx);
                assert_eq!(shell.daemon.status.last_applied, Some(4));
                let terminal = &mut shell.state.right_panel.terminal;
                terminal.begin_open("history");
                assert!(terminal.apply_opened(
                    "history",
                    &PtySessionSnapshot {
                        pty_id,
                        workspace_id: "history".into(),
                        state: PtySessionState::Running,
                        size: PtySize {
                            columns: 80,
                            rows: 24
                        },
                        exit: None,
                        created_at: Utc::now(),
                        updated_at: Utc::now(),
                    }
                ));
                shell
                    .runtime
                    .apply_event(&DaemonEvent::ApprovalRequested(ApprovalItemSnapshot {
                        approval_id: "known-approval".into(),
                        session_id: "history".into(),
                        target: soxu_protocol::SessionTarget::QuickChat {
                            chat_id: "history".into(),
                        },
                        branch_label: "main".into(),
                        agent_id: "pi".into(),
                        tool_kind: "shell".into(),
                        command_or_target: "git status".into(),
                        risk_note: String::new(),
                        high_risk: false,
                        allow_session_permitted: true,
                        diff_preview: Vec::new(),
                        audit: None,
                        created_at: Utc::now(),
                    }));
                shell.runtime.apply_event(&DaemonEvent::ApprovalResolved {
                    approval_id: "known-approval".into(),
                    session_id: "history".into(),
                    audit: ApprovalAuditRecord {
                        resolution: ApprovalResolutionKind::ApproveOnce,
                        resolved_by: "fixture".into(),
                        guidance_note: None,
                        resolved_at: Utc::now(),
                    },
                });
                shell.runtime.apply_event(&DaemonEvent::UserInputRequested(
                    PendingUserInputRequest {
                        request_id: "known-answer".into(),
                        session_id: "history".into(),
                        title: "先前已答问题".into(),
                        questions: Vec::new(),
                        created_at: Utc::now(),
                    },
                ));
                shell.runtime.apply_event(&DaemonEvent::UserInputSubmitted(
                    PendingUserInputAnswer {
                        request_id: "known-answer".into(),
                        answers: Vec::new(),
                        submitted_at: Utc::now(),
                    },
                ));
                shell.timeline_dirty = true;
                shell.force_timeline_flush = true;
                shell.flush_runtime_bindings(window, cx);
                confirm_history(shell, cx);
            })
            .expect("装载初始投影和会话历史");
        visual.run_until_parked();
        let click_refresh = |visual: &mut gpui::VisualTestContext| {
            let button = visual
                .debug_bounds("statusbar-refresh")
                .expect("状态栏刷新入口");
            visual.simulate_click(button.center(), gpui::Modifiers::none());
        };
        assert!(visual.debug_bounds("sidebar-row:workspace:old").is_some());
        if broadcast {
            loop {
                let update = next(&mut updates);
                let request_applied = matches!(&update, DaemonUpdate::Events { events, .. } if events.iter().any(|event| event.seq == 5));
                apply(update, cx);
                if request_applied {
                    break;
                }
            }
            window
                .update(cx, |shell, _, _| {
                    assert_eq!(shell.daemon.status.last_applied, Some(5));
                    assert!(
                        shell.runtime.pending_approval("late-approval").is_some()
                            || shell.runtime.pending_input("late-question").is_some()
                    );
                })
                .expect("刷新前已存在待办，副快照会将原载荷移入缓存");
        }
        click_refresh(visual);
        assert!(visual.debug_bounds("workbench-toasts").is_none());
        loop {
            let update = next(&mut updates);
            let done = if let DaemonUpdate::Response {
                outcome: RequestOutcome::SnapshotReconciled { status, .. },
                ..
            } = &update
            {
                assert_eq!(
                    status.last_applied,
                    Some(if broadcast { 5 } else { 4 }),
                    "副快照不能推进主游标"
                );
                assert_eq!(status.latest_seq, Some(6));
                true
            } else {
                false
            };
            apply(update, cx);
            if done {
                break;
            }
        }
        visual.run_until_parked();
        assert!(visual.debug_bounds("sidebar-row:workspace:new").is_some());
        assert!(visual.debug_bounds("sidebar-row:workspace:old").is_none());
        if broadcast {
            assert!(
                visual
                    .debug_bounds("sidebar-row:workspace:unrelated")
                    .is_some()
            );
        }
        assert!(visual.debug_bounds("workbench-toasts").is_some());
        window
            .update(cx, |shell, _, cx| {
                confirm_history(shell, cx);
                assert_eq!(
                    shell.state.toasts.latest().expect("快照已应用").title,
                    "已刷新工作台状态"
                );
            })
            .expect("核对成功反馈与历史");
        let assert_no_pending = |shell: &WorkbenchShell| {
            assert!(shell.runtime.pending_approval("late-approval").is_none());
            assert!(shell.runtime.pending_input("late-question").is_none());
            let snapshot = shell.daemon.projection.snapshot().expect("快照已应用");
            assert!(snapshot.pending_approvals.is_empty() && snapshot.pending_inputs.is_empty());
            assert_eq!(shell.daemon.status.counts.pending_approvals, 0);
        };
        if broadcast {
            window
                .update(cx, |shell, _, _| assert_no_pending(shell))
                .expect("副快照先清除待办");
        }
        release.send(()).expect("投递主连接积压事件");
        let final_seq = settlement_seq + 1;
        let release_at = settlement_seq - 1;
        let mut rpc_finished = false;
        let mut delivered_seqs = Vec::new();
        loop {
            let update = next(&mut updates);
            if let DaemonUpdate::Response {
                request_id,
                outcome,
            } = &update
                && *request_id == rpc_id
            {
                assert!(
                    matches!(outcome, RequestOutcome::Ok(result) if matches!(result.as_ref(), RpcResultData::ControlledPty(PtyCommandResult::Written(reply)) if reply.accepted_bytes == 1))
                );
                rpc_finished = true;
            }
            let done = if let DaemonUpdate::Events { events, .. } = &update {
                delivered_seqs.extend(events.iter().map(|event| event.seq));
                delivered_seqs.last() == Some(&final_seq)
            } else {
                false
            };
            apply(update, cx);
            if scenario.waits_for_settlement() {
                window
                    .update(cx, |shell, _, _| {
                        assert_no_pending(shell);
                        if delivered_seqs.last() == Some(&release_at) {
                            assert_eq!(shell.daemon.status.last_applied, Some(release_at));
                        }
                    })
                    .expect("校验迟到帧没有复活待办，并且主游标已达到预期水位");
                if delivered_seqs.last() == Some(&release_at)
                    && let Some(release) = allow_settlement.take()
                {
                    if broadcast {
                        visual.run_until_parked();
                        assert!(
                            visual
                                .debug_bounds("sidebar-row:workspace:unrelated")
                                .is_none()
                        );
                    }
                    release
                        .send(())
                        .expect("达到指定水位并应用广播后才发送结算帧");
                }
            }
            if done {
                break;
            }
        }
        assert!(rpc_finished, "主连接在途 RPC 仍得到正常回包");
        assert_eq!(
            delivered_seqs,
            if broadcast || matches!(scenario, LateEvents::Queue) {
                (6..=final_seq).collect::<Vec<_>>()
            } else {
                (5..=final_seq).collect::<Vec<_>>()
            }
        );
        window
            .update(cx, |shell, window, cx| match scenario {
                LateEvents::Pty => {
                    let terminal = shell
                        .state
                        .right_panel
                        .terminal
                        .active()
                        .expect("原 PTY 仍在");
                    assert_eq!(terminal.buffer.text(), "输出保留");
                    assert!(!terminal.state.accepts_input(), "退出后禁止输入");
                    assert!(matches!(
                        terminal.state,
                        crate::right_panel::PtyState::Exited { .. }
                    ));
                }
                LateEvents::Queue => {
                    let queued = shell.composer.read(cx).queued_messages("history");
                    assert_eq!(queued.len(), 1);
                    assert_eq!(queued[0].queue_id, "retained");
                    assert_eq!(queued[0].text, "待发消息保留");
                }
                LateEvents::Approval | LateEvents::Question | LateEvents::ApprovalAfterFloor | LateEvents::QuestionAfterFloor => {
                    assert_no_pending(shell);
                    shell.force_timeline_flush = true;
                    shell.flush_runtime_bindings(window, cx);
                    confirm_history(shell, cx);
                    let timeline = shell.timeline.read(cx).snapshot();
                    let targets = timeline.rows().iter().filter_map(|row| timeline.target(row.id));
                    match scenario {
                        LateEvents::Approval | LateEvents::ApprovalAfterFloor => assert!(targets.clone().any(|target| matches!(target, TimelineRowTarget::Approval(approval) if approval.approval_id == "late-approval" && approval.audit.is_some() && approval.command == "git status"))),
                        LateEvents::Question | LateEvents::QuestionAfterFloor => assert!(targets.clone().any(|target| matches!(target, TimelineRowTarget::Ask(ask) if ask.request_id == "late-question" && ask.submitted_at.is_some() && ask.title == "迟到的原题"))),
                        LateEvents::Pty | LateEvents::Queue => unreachable!(),
                    }
                }
            })
            .expect("快照未承载的事件实际更新了 UI 状态");
        visual.run_until_parked();
        assert!(visual.debug_bounds("sidebar-row:workspace:new").is_some());
        assert!(visual.debug_bounds("sidebar-row:workspace:old").is_none());
        click_refresh(visual);
        let failure = next(&mut updates);
        assert!(
            matches!(&failure, DaemonUpdate::Response { outcome: RequestOutcome::Transport(error), .. } if error.summary_zh.contains("主连接已收到更新"))
        );
        apply(failure, cx);
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.daemon.status.last_applied, Some(final_seq));
                assert_eq!(
                    shell.daemon.status.counts.projects, 2,
                    "新连续事件已更新投影计数"
                );
                assert_eq!(
                    shell
                        .daemon
                        .projection
                        .snapshot()
                        .expect("刷新投影")
                        .workspaces[0]
                        .workspace_id,
                    "new"
                );
                assert!(
                    shell
                        .state
                        .toasts
                        .latest()
                        .is_some_and(|toast| toast.level == ToastLevel::Danger)
                );
                confirm_history(shell, cx);
            })
            .expect("拒绝落后副握手并保持主连接的新投影");
        click_refresh(visual);
        let pending_id = window
            .update(cx, |shell, _, _| {
                shell
                    .daemon
                    .snapshot_refresh
                    .clone()
                    .expect("第三次刷新已登记")
            })
            .expect("读取刷新请求 ID");
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let update = reader.block_on(async {
                tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), updates.recv())
                    .await
                    .expect("断线后必须在预算内结算指定刷新")
                    .expect("结算前更新通道仍连接")
            });
            let outcome = match &update {
                DaemonUpdate::RequestsFailed {
                    request_ids,
                    outcome,
                } if request_ids.contains(&pending_id) => Some(outcome),
                DaemonUpdate::Response {
                    request_id,
                    outcome,
                } if request_id == &pending_id => Some(outcome),
                _ => None,
            };
            if let Some(outcome) = outcome {
                assert!(
                    matches!(outcome, RequestOutcome::Transport(_)),
                    "断线刷新只能以传输失败结算，实际为 {outcome:?}"
                );
                apply(update, cx);
                break;
            }
            apply(update, cx);
        }
        window
            .update(cx, |shell, _, _| {
                assert!(shell.daemon.snapshot_refresh.is_none());
                assert!(
                    shell
                        .state
                        .toasts
                        .latest()
                        .is_some_and(|toast| toast.level == ToastLevel::Danger)
                );
                if let Some(mut connection) = shell.connection.take() {
                    connection.shutdown();
                }
            })
            .expect("主连接断开明确结算副握手请求");
        server.join().expect("回环服务正常结束");
    }

    #[gpui::test]
    fn online_refresh_reconciles_pending_items_and_keeps_settled_timeline_history(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::timeline::model::TimelineRowTarget;
        use soxu_protocol::{
            ApprovalAuditRecord, ApprovalItemSnapshot, DaemonEvent, EventEnvelope,
            PendingUserInputRequest, SessionTarget,
        };
        let approval = |id: &str| ApprovalItemSnapshot {
            approval_id: id.into(),
            session_id: "active".into(),
            target: SessionTarget::QuickChat {
                chat_id: "active".into(),
            },
            branch_label: "main".into(),
            agent_id: "pi".into(),
            tool_kind: "shell".into(),
            command_or_target: "git status".into(),
            risk_note: String::new(),
            high_risk: false,
            allow_session_permitted: true,
            diff_preview: Vec::new(),
            audit: None,
            created_at: Utc::now(),
        };
        let question = |id: &str| PendingUserInputRequest {
            request_id: id.into(),
            session_id: "active".into(),
            title: format!("问题 {id}"),
            questions: Vec::new(),
            created_at: Utc::now(),
        };
        let online = DaemonStatus {
            state: ConnectionState::Online,
            last_applied: Some(10),
            ..DaemonStatus::default()
        };
        let (connection, mut request) = DaemonConnection::recording();
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let mut initial = refresh_fixture("active");
        initial.sessions.extend(refresh_fixture("removed").sessions);
        initial.pending_approvals = vec![approval("resolved"), approval("obsolete")];
        initial.pending_inputs = vec![question("answered"), question("obsolete")];
        let mut refreshed = refresh_fixture("active");
        refreshed.pending_approvals = vec![approval("new-pending")];
        refreshed.pending_inputs = vec![question("new-pending")];
        let assert_history = |shell: &WorkbenchShell, cx: &App| {
            let timeline = shell.timeline.read(cx).snapshot();
            let targets = || {
                timeline
                    .rows()
                    .iter()
                    .filter_map(|row| timeline.target(row.id))
            };
            assert!(targets().any(|target| matches!(target, TimelineRowTarget::Approval(approval) if approval.approval_id == "resolved" && approval.audit.is_some())));
            assert!(targets().any(|target| matches!(target, TimelineRowTarget::Ask(ask) if ask.request_id == "answered" && ask.submitted_at.is_some() && ask.title == "问题 answered")));
        };
        window
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(initial),
                        status: online.clone(),
                    },
                    window,
                    cx,
                );
                shell.apply_daemon_update(
                    DaemonUpdate::Events {
                        events: vec![
                            EventEnvelope::new(
                                11,
                                DaemonEvent::ApprovalResolved {
                                    approval_id: "resolved".into(),
                                    session_id: "active".into(),
                                    audit: ApprovalAuditRecord {
                                        resolution: ApprovalResolutionKind::ApproveOnce,
                                        resolved_by: "fixture".into(),
                                        guidance_note: None,
                                        resolved_at: Utc::now(),
                                    },
                                },
                            ),
                            EventEnvelope::new(
                                12,
                                DaemonEvent::UserInputSubmitted(PendingUserInputAnswer {
                                    request_id: "answered".into(),
                                    answers: Vec::new(),
                                    submitted_at: Utc::now(),
                                }),
                            ),
                        ],
                        status: DaemonStatus {
                            last_applied: Some(12),
                            ..online
                        },
                    },
                    window,
                    cx,
                );
                shell.force_timeline_flush = true;
                shell.flush_runtime_bindings(window, cx);
                assert_history(shell, cx);
            })
            .expect("先生成已结算的审批和问答");
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        visual.run_until_parked();
        let button = visual
            .debug_bounds("statusbar-refresh")
            .expect("状态栏刷新入口");
        visual.simulate_click(button.center(), gpui::Modifiers::none());
        let outgoing = request().expect("同会话在线刷新");
        window.update(cx, |shell, window, cx| {
            shell.apply_daemon_update(reconciled_response(outgoing, refreshed, 12), window, cx);
            assert_history(shell, cx);
            assert!(!shell.runtime.has_session("removed"));
            assert!(shell.runtime.pending_approval("obsolete").is_none());
            assert!(shell.runtime.pending_input("obsolete").is_none());
            let timeline = shell.timeline.read(cx).snapshot();
            let targets = || timeline.rows().iter().filter_map(|row| timeline.target(row.id));
            assert!(targets().any(|target| matches!(target, TimelineRowTarget::Approval(approval) if approval.approval_id == "new-pending" && approval.audit.is_none())));
            assert!(targets().any(|target| matches!(target, TimelineRowTarget::Ask(ask) if ask.request_id == "new-pending" && ask.submitted_at.is_none())));
        }).expect("按新快照替换待办并保留历史");
    }

    #[gpui::test]
    fn search_tab_jumps_sections_without_stealing_focus_or_ime(cx: &mut gpui::TestAppContext) {
        use gpui::EntityInputHandler;
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        let (field, initial) = window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(WorkbenchAction::OpenSearch, window, cx);
                (
                    shell.search_field.clone(),
                    shell.state.overlay.palette().active_id().map(str::to_owned),
                )
            })
            .expect("搜索已打开");
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
        }
        visual.run_until_parked();
        let focus = field.read_with(visual, |field, cx| field.focus_handle(cx));
        visual.simulate_keystrokes("tab");
        window
            .update(cx, |shell, window, _| {
                assert_ne!(
                    shell.state.overlay.palette().active_id(),
                    initial.as_deref()
                );
                assert!(matches!(
                    shell.bus.history().last(),
                    Some(WorkbenchAction::SearchSectionJump(1))
                ));
                assert!(focus.is_focused(window));
            })
            .expect("正向分区跳转");
        visual.simulate_keystrokes("shift-tab");
        window
            .update(cx, |shell, window, cx| {
                assert_eq!(
                    shell.state.overlay.palette().active_id(),
                    initial.as_deref()
                );
                assert!(matches!(
                    shell.bus.history().last(),
                    Some(WorkbenchAction::SearchSectionJump(-1))
                ));
                field.update(cx, |field, cx| {
                    field.replace_and_mark_text_in_range(None, "中", Some(1..1), window, cx);
                });
            })
            .expect("逆向跳转并开始输入法组合");
        let jump_count = |shell: &WorkbenchShell| {
            shell
                .bus
                .history()
                .filter(|action| matches!(action, WorkbenchAction::SearchSectionJump(_)))
                .count()
        };
        let before = window
            .update(cx, |shell, _, _| jump_count(shell))
            .expect("已记录组合前的导航动作");
        for key in ["tab", "shift-tab"] {
            visual.simulate_keystrokes(key);
            window
                .update(cx, |shell, window, cx| {
                    assert_eq!(
                        shell.state.overlay.palette().active_id(),
                        initial.as_deref(),
                        "{key}"
                    );
                    assert_eq!(jump_count(shell), before, "{key} 不应派发分区动作");
                    assert!(field.read(cx).is_composing());
                    assert!(focus.is_focused(window));
                })
                .expect("组合期间每次按键均不跳分区也不移动焦点");
        }
    }

    #[gpui::test]
    fn application_reduce_motion_stops_running_sidebar_pulse(cx: &mut gpui::TestAppContext) {
        use crate::ui::tree::SidebarRowKind;
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_reduce_motion(false);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let visuals = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        let running = SidebarRow {
            kind: SidebarRowKind::QuickChat {
                chat_id: "running".into(),
            },
            label: "运行中".into(),
            subtitle: None,
            status: TabStatus::Running,
            depth: 1,
            expandable: false,
            expanded: false,
            badge: None,
            active: true,
            archived: false,
        };
        window
            .update(cx, |shell, window, cx| {
                window.activate_window();
                shell.sidebar_rows = vec![running.clone()];
                shell.sync_chrome(cx);
            })
            .expect("运行中的侧栏");
        visuals.run_until_parked();
        let frames = |visuals: &mut gpui::VisualTestContext| {
            let pending = visuals.update(|window, cx| window.simulate_next_frame(cx));
            visuals.run_until_parked();
            pending
        };
        let is_animated = |visuals: &mut gpui::VisualTestContext| {
            visuals.debug_bounds("pulse-animated").is_some()
        };
        // 清空窗口启动和首帧焦点同步的有限回调，再测稳态。
        for _ in 0..3 {
            frames(visuals);
        }
        assert!(is_animated(visuals), "运行中的会话应挂载原生场景动画");
        let ids = window
            .update(cx, |shell, _, cx| {
                [
                    cx.entity_id(),
                    shell.composer.entity_id(),
                    shell.titlebar.entity_id(),
                    shell.sidebar.entity_id(),
                    shell.statusbar.entity_id(),
                ]
            })
            .expect("完整工作台已挂载");
        let initial = ids.map(soxu_ui::redraw::renders);
        for _ in 0..3 {
            assert_eq!(frames(visuals), 0, "只有场景动画，不应有视图级回调");
            assert_eq!(ids.map(soxu_ui::redraw::renders), initial);
        }
        window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(WorkbenchAction::ToggleReduceMotion, window, cx);
                shell.sidebar_rows = vec![running];
                shell.sync_chrome(cx);
            })
            .expect("运行中打开应用内减弱动效");
        visuals.run_until_parked();
        assert!(!is_animated(visuals), "开启偏好后移除原生场景动画");
        assert_eq!(frames(visuals), 0, "开启偏好后不得继续请求动画帧");
    }

    #[gpui::test]
    fn theme_frame_updates_all_chrome_and_snaps_when_motion_is_reduced(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::theme::theme_state::ThemeMode;
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_reduce_motion(false);
            theme_state::set_preference(ThemeMode::Dark, cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        window
            .update(cx, |shell, window, cx| {
                fn assert_shared(shell: &WorkbenchShell, cx: &App, palette: Palette) {
                    assert_eq!(theme_state::current(cx).palette(), palette);
                    assert_eq!(shell.titlebar.read(cx).displayed_palette(), Some(palette));
                    assert_eq!(shell.sidebar.read(cx).displayed_palette(), palette);
                    assert_eq!(shell.statusbar.read(cx).displayed_palette(), Some(palette));
                    assert_eq!(shell.overlay_host.read(cx).displayed_palette(), palette);
                }
                shell.dispatch_workbench(WorkbenchAction::SetTheme(ThemeMode::Light), window, cx);
                assert_shared(shell, cx, Palette::dark());
                let start = shell.theme_transition.as_ref().expect("应启动过渡").started;
                shell.advance_theme_frame(
                    start + Duration::from_millis(crate::ui::widgets::THEME_MS / 2),
                    cx,
                );
                assert_shared(
                    shell,
                    cx,
                    Palette::lerp(&Palette::dark(), &Palette::light(), ease_out_expo(0.5)),
                );
                shell.dispatch_workbench(WorkbenchAction::ToggleReduceMotion, window, cx);
                assert!(shell.theme_transition.is_none());
                assert_shared(shell, cx, Palette::light());
                shell.dispatch_workbench(WorkbenchAction::SetTheme(ThemeMode::Dark), window, cx);
                assert!(shell.theme_transition.is_none());
                assert_shared(shell, cx, Palette::dark());
            })
            .expect("测试工作台可用");
    }

    #[gpui::test]
    fn settings_keyboard_tab_traverses_controls_but_arrows_change_section(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::settings::SettingsSection;
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        let search = window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
                shell.settings_field.read(cx).focus_handle(cx)
            })
            .expect("设置打开");
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
        }
        visual.run_until_parked();
        visual.update(|window, _| assert!(search.is_focused(window)));
        visual.simulate_keystrokes("enter");
        window
            .update(cx, |shell, _, _| {
                let detail = shell
                    .state
                    .toasts
                    .latest()
                    .and_then(|toast| toast.detail.as_deref());
                assert!(detail.is_some_and(|detail| detail.contains("↑↓ 切换分区，Tab 遍历控件")));
            })
            .expect("检查键位提示");
        let walk = |visual: &mut gpui::VisualTestContext, section| {
            let mut focused = Vec::new();
            for _ in 0..30 {
                visual.simulate_keystrokes("tab");
                visual.run_until_parked();
                assert!(
                    visual.debug_bounds("focused-dialog").is_some(),
                    "焦点留在设置窗口"
                );
                if visual.update(|window, _| search.is_focused(window)) {
                    return focused;
                }
                if let Some(control) = visual.debug_bounds("focused-control") {
                    focused.push(control);
                }
            }
            panic!("{section:?} 的控件未回绕到搜索框");
        };
        visual.simulate_keystrokes("tab");
        visual.run_until_parked();
        let close = visual
            .debug_bounds("focused-control")
            .expect("搜索框之后是关闭按钮");
        let panel = visual.debug_bounds("settings-section").expect("设置内容区");
        assert!(close.bottom() <= panel.top() && close.left() >= panel.left());
        visual.simulate_keystrokes("shift-tab");
        visual.update(|window, _| assert!(search.is_focused(window)));
        let appearance = walk(visual, SettingsSection::Appearance);
        for (selector, count) in [
            ("setting-row-control:主题模式", 3),
            ("setting-row-control:界面语言", 1),
            ("setting-row-control:减弱动效", 1),
        ] {
            let slot = visual.debug_bounds(selector).expect(selector);
            assert_eq!(
                appearance
                    .iter()
                    .filter(|focus| slot.contains(&focus.center()))
                    .count(),
                count,
                "{selector}"
            );
        }
        visual.simulate_keystrokes("down");
        window
            .update(cx, |shell, window, _| {
                assert!(search.is_focused(window));
                assert_eq!(
                    shell.state.overlay.settings().active_section(),
                    SettingsSection::Fonts
                );
            })
            .expect("方向键切换分区且保留焦点");
        window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(WorkbenchAction::ToggleCodeFollowsUi, window, cx);
            })
            .expect("开启代码字体跟随以展示禁用值");
        visual.run_until_parked();
        let fonts = walk(visual, SettingsSection::Fonts);
        let checkbox = visual
            .debug_bounds("setting-row-control:代码字体跟随界面字体")
            .expect("字体复选框");
        let disabled = visual
            .debug_bounds("setting-row-control:代码字体")
            .expect("禁用的独立字体值");
        assert_eq!(
            fonts
                .iter()
                .filter(|focus| checkbox.contains(&focus.center()))
                .count(),
            1
        );
        assert!(
            fonts
                .iter()
                .all(|focus| !disabled.contains(&focus.center())),
            "跳过禁用字体控件"
        );
    }

    #[gpui::test]
    fn settings_reuses_overlay_and_restores_trigger_focus(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_reduce_motion(true);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        for (width, height) in [(1280.0, 720.0), (800.0, 600.0), (480.0, 560.0)] {
            let window = cx.open_window(gpui::size(px(width), px(height)), WorkbenchShell::new);
            let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
            let (search, trigger) = window
                .update(cx, |shell, window, cx| {
                    shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
                    (
                        shell.settings_field.read(cx).focus_handle(cx),
                        shell.focus_handles.settings.clone(),
                    )
                })
                .expect("设置可打开");
            for _ in 0..3 {
                visual.run_until_parked();
                visual.update(|window, cx| {
                    window.simulate_next_frame(cx);
                });
            }
            visual.run_until_parked();
            visual.update(|window, _| assert!(search.is_focused(window)));
            use crate::settings::SettingsSection;
            let sections = [
                (
                    SettingsSection::Appearance,
                    "setting-row-label:主题模式",
                    &[
                        ("setting-row-label:主题模式", "setting-row-control:主题模式"),
                        ("setting-row-label:界面语言", "setting-row-control:界面语言"),
                        ("setting-row-label:减弱动效", "setting-row-control:减弱动效"),
                    ][..],
                ),
                (
                    SettingsSection::Fonts,
                    "setting-row-label:界面字体",
                    &[(
                        "setting-row-label:代码字体跟随界面字体",
                        "setting-row-control:代码字体跟随界面字体",
                    )][..],
                ),
                (
                    SettingsSection::Agents,
                    "setting-row-label:协同与原生直连检测",
                    &[][..],
                ),
                (
                    SettingsSection::Workspace,
                    "setting-row-label:默认基准分支",
                    &[][..],
                ),
                (
                    SettingsSection::Security,
                    "setting-row-label:默认权限档位",
                    &[][..],
                ),
                (
                    SettingsSection::Remote,
                    "setting-row-label:局域网直连服务",
                    &[][..],
                ),
                (
                    SettingsSection::Shortcuts,
                    "setting-row-label:分类快捷键对照表",
                    &[(
                        "setting-row-label:分类快捷键对照表",
                        "setting-row-control:分类快捷键对照表",
                    )][..],
                ),
            ];
            for (section, first, slots) in sections {
                window
                    .update(cx, |shell, window, cx| {
                        shell.dispatch_workbench(
                            WorkbenchAction::SelectSettingsSection(section),
                            window,
                            cx,
                        );
                    })
                    .expect("设置分区可切换");
                visual.run_until_parked();
                let panel = visual
                    .debug_bounds("settings-section")
                    .expect("内容区已布局");
                let first = visual
                    .debug_bounds(first)
                    .expect("该分区首行必须由 SettingRow 渲染");
                assert!(first.left() >= panel.left() && first.right() <= panel.right());
                for &(label, control) in slots {
                    let label = visual.debug_bounds(label).expect(label);
                    let control = visual.debug_bounds(control).expect(control);
                    assert!(
                        label.right() <= control.left() && control.right() <= panel.right(),
                        "{width}×{height} · {section:?}"
                    );
                }
            }
            assert!(visual.debug_bounds("setting-row-label:主题模式").is_none());

            visual.simulate_keystrokes("escape");
            visual.run_until_parked();
            assert!(visual.debug_bounds("settings-section").is_none());
            visual.update(|window, _| assert!(trigger.is_focused(window)));
        }
    }

    #[test]
    fn session_pair_follows_the_selected_workspace() {
        let target = soxu_protocol::SessionTarget::Workspace {
            workspace_id: "workspace:a".to_owned(),
        };
        assert_eq!(
            session_workspace_pair(&target, "s1", None),
            Some(("workspace:a".to_owned(), "s1".to_owned())),
            "未选中时允许用会话推断"
        );
        assert_eq!(
            session_workspace_pair(&target, "s1", Some("workspace:a")),
            Some(("workspace:a".to_owned(), "s1".to_owned()))
        );
        assert_eq!(
            session_workspace_pair(&target, "s1", Some("workspace:b")),
            None,
            "选中别的工作区时不得用旧会话代答"
        );
    }

    /// 阻断 5：切换选中后，旧工作区的响应（含失败）必须被判为陈旧。
    #[test]
    fn stale_request_contexts_are_detected_by_workspace_authority() {
        let context = RequestContext::DirectoryListing {
            workspace_id: "workspace:a".to_owned(),
            prefix: String::new(),
        };
        assert!(!request_is_stale(&context, Some("workspace:a")));
        assert!(request_is_stale(&context, Some("workspace:b")));
        assert!(request_is_stale(&context, None), "无选中时旧响应也算陈旧");

        // 非工作区级上下文（如审批、终端写入）不参与该判定。
        let approval = RequestContext::ResolveApproval {
            approval_id: "a1".to_owned(),
            action: ApprovalResolutionKind::ApproveOnce,
            guidance_note: None,
        };
        assert!(!request_is_stale(&approval, None));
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

    #[test]
    fn approval_guard_rejects_redline_session_allow_and_empty_guidance() {
        assert_eq!(
            validate_approval_decision(ApprovalResolutionKind::AllowSession, true, true, None,),
            Err("高危审批禁止会话级放行；请选择「允许一次」或「拒绝并指导修改」")
        );
        assert_eq!(
            validate_approval_decision(ApprovalResolutionKind::AllowSession, false, false, None,),
            Err("高危审批禁止会话级放行；请选择「允许一次」或「拒绝并指导修改」")
        );
        assert_eq!(
            validate_approval_decision(
                ApprovalResolutionKind::RejectWithGuidance,
                false,
                true,
                Some("   "),
            ),
            Err("拒绝审批必须填写非空指导意见")
        );
    }

    #[test]
    fn approval_guard_trims_guidance_and_allows_routine_session_scope() {
        assert_eq!(
            validate_approval_decision(
                ApprovalResolutionKind::RejectWithGuidance,
                false,
                true,
                Some("  改用只读命令  "),
            ),
            Ok(Some("改用只读命令".to_owned()))
        );
        assert_eq!(
            validate_approval_decision(ApprovalResolutionKind::AllowSession, false, true, None,),
            Ok(None)
        );
    }
}
