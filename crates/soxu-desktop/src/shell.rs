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
use crate::ui::easing::ease_out_expo;
use crate::ui::interrupt::{INTERRUPT_IDLE_TIMEOUT_MS, InterruptCoordinator, InterruptRequest};
use crate::ui::overlay::OverlayKind;
use crate::ui::requests::{PendingRequestKind, RequestContext, RequestResolution, RequestTracker};
use crate::ui::session_runtime::SessionRuntime;
use crate::ui::state::{
    ActionBus, Effect, FocusTarget, PanelId, ToastLevel, WorkbenchAction, WorkbenchState,
};
use crate::ui::tabs::{SessionTab, TabStatus};
use crate::ui::tree::SidebarRow;
use crate::ui::views::{self, ShellFocusHandles, WorkbenchHost};
use soxu_ui::text_input::{TextField, TextField as FilterField, TextInputEvent};
pub(crate) mod chrome;
mod chrome_theme;
mod composer_events;
mod context_projection;
mod daemon_events;
pub(crate) mod diagnostics_controls;
mod effects;
mod helpers;
mod host_impl;
mod inspector;
mod inspector_results;
#[cfg(test)]
mod interrupt_refresh_tests;
#[cfg(test)]
mod keybinding_tests;
mod keys;
mod lifecycle;
mod overlays;
pub(crate) use overlays::data::Load;
pub(crate) use overlays::inspector::{brand_icon, gateway_label, probe_label};
pub(crate) use overlays::inspector_summary::redact_export_text;
mod panels;
#[cfg(test)]
mod panels_tests;
mod periodic_probe;
#[cfg(test)]
mod preferences_tests;
mod quick_chat;
mod render;
mod request_results;
mod requests_out;
mod resolution_gate;
mod runtime_frame;
mod schedules;
pub mod snapshot_events;
mod snapshot_sync;
mod subagents;
mod symbol_search;
mod terminal;
#[cfg(test)]
mod wave_b_tests;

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
    /// 输入舱：真实多行文本、草稿、权限、队列与遥测。
    composer: Entity<ComposerView>,
    /// Daemon 快照/事件到时间线与会话状态的纯内存投影。
    runtime: SessionRuntime,
    /// 右栏持久状态由 `WorkbenchState` 唯一持有，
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
    /// 可随占位文案刷新而重建的输入框订阅。
    input_subscriptions: Vec<Subscription>,
    /// 左栏行缓存（快照变化时重建）。
    sidebar_rows: Vec<SidebarRow>,
    /// 命令面板纯内存目录。
    catalog: SearchCatalog,
    /// 只读符号目录（供输入舱 `#` 补全桥接）。
    symbol_catalog: crate::search::SymbolCatalog,
    /// `#` 符号检索防抖/代次状态。
    symbol_search: symbol_search::SymbolSearchRuntime,
    /// 符号检索防抖任务（新查询覆盖旧任务即取消）。
    symbol_search_task: Option<gpui::Task<()>>,
    /// 守护进程只读投影。
    daemon: DaemonViewState,
    /// 连接句柄；夹具预览路径为 `None`。
    connection: Option<DaemonConnection>,
    /// 在途请求登记。
    requests: RequestTracker,
    first_message: Option<quick_chat::FirstMessage>,
    /// 无窗口路径登记的待应用偏好。
    pending_preferences: bool,
    preference_rollback: Option<soxu_protocol::SoxuPreferences>,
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
    schedule_panel: Option<schedules::SchedulePanel>,
    schedule_return_focus: Option<FocusHandle>,
    pending_open_schedules: bool,
    overlay_trigger: Option<FocusHandle>,
    theme_frame_pending: bool,
    /// 当前毫秒时钟（由定时器推进）。
    now_ms: u64,
    /// 预览与普通测试夹具默认不启动周期探测。
    periodic_probe_enabled: bool,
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
    right_drawer_leaving: bool,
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

use helpers::{chunk_input, request_is_stale, session_workspace_pair, validate_approval_decision};

/// 把 `PanelVisibility` 收敛为「是否并排渲染该面板」。
fn rendered(vis: PanelVisibility) -> bool {
    matches!(vis, PanelVisibility::Docked)
}

#[cfg(test)]
mod tests;
