//! 可交互输入舱视图（Soxu #307）。
//!
//! 本模块把协议会话、`soxu-ui` 多行输入、草稿、权限、移交、队列与
//! 请求反馈组合成一个可测试的 GPUI 实体。渲染线程只读内存状态；所有写命令
//! 都通过 [`ComposerEvent`] 交给壳层发往守护进程。
//!
//! 输入原语边界（与 `soxu_ui::text_input` 分工，禁止出现第三套编辑状态）：
//! - 本模块的 `TextEditor`/`TextEditorState` **只承载多行文档输入**：自动增高到上限、
//!   内部滚动、选区/剪贴板/撤销重做与 IME 组合都由组件负责；
//! - [`soxu_ui::text_input::TextField`] 仍是**单行输入的唯一原语**（搜索、设置项、
//!   审批拒绝指引、提问自定义补充），不得改用它渲染多行正文；
//! - 两者都只产出文本与事件，不新建 reducer：壳层仍由
//!   [`crate::ui::state::WorkbenchState`] / `ActionBus` 归约，输入舱只发
//!   [`ComposerEvent`]。
//!
//! IME 组合护栏（与 #306 `text_field` 等价）：组合期（`marked_text_range().is_some()`）
//! `Enter`/`Shift+Enter` 一律不提交，`Esc` 不被输入舱吞掉；事件路径见
//! [`ComposerView::on_input_press_enter`] 与 [`ComposerView::handle_capture_key`]。

use gpui::{
    App, AppContext, ClickEvent, Context, Div, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, IntoElement, KeyBinding, KeyDownEvent, ParentElement, PathPromptOptions, Render,
    SharedString, Styled, Window, actions, div, prelude::*, px,
};
use soxu_protocol::{
    ActiveTurnBehavior, AgentCapabilityDescriptor, ComposerChip, HandoffScopeOptions,
    HandoffSelection, ModelDescriptor, PermissionLevel, QueuedMessageItem, SessionSummary,
    SessionTarget, StateSnapshot, ThinkingEffort, TurnLifecycleState, WorkspaceSummary,
};
use soxu_ui::text_editor::{TextEditor, TextEditorEvent, TextEditorState};
use soxu_ui::{measure::PrepaintMeasure, scrollbar::ScrollArea};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use crate::composer::changes::ChangeSummary;
use crate::composer::chips::{ChipSet, PLUS_MENU_ITEMS, PlusMenuSection, filter_slash_commands};
use crate::composer::handoff::thinking_label;
use crate::composer::keys::{
    ComposerKey, KeyOutcome, KeyStroke, SubmitIntent, resolve as resolve_key,
};
use crate::composer::metrics::ComposerGeometry;
use crate::composer::permission::{CycleDirection, PermissionState};
use crate::composer::stats::{
    EMPTY_TELEMETRY_LABEL, FooterReadout, TelemetryRow, TelemetryView, UsageRing, telemetry_view,
};
use crate::composer::{
    BEHAVIOR_GLYPHS, FOOTER_HINT, PLACEHOLDER, band_color, hsla_transparent, send_button_look,
    tone_color, usage_ring_element, with_alpha,
};
use crate::layout::LayoutPlan;
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state;
use crate::tokens::{radius, spacing, typography};

const AUTOCOMPLETE_CONTEXT: &str = "ComposerAutocomplete > Input";

actions!(
    composer_autocomplete,
    [
        SelectNextEntry,
        SelectPreviousEntry,
        ConfirmEntry,
        DismissMenu
    ]
);

/// 注册输入舱补全键位。
///
/// 补全打开时，父级 `ComposerAutocomplete` 与编辑器 `Input` 共同限定这些键。
pub fn init_autocomplete_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("down", SelectNextEntry, Some(AUTOCOMPLETE_CONTEXT)),
        KeyBinding::new("up", SelectPreviousEntry, Some(AUTOCOMPLETE_CONTEXT)),
        KeyBinding::new("enter", ConfirmEntry, Some(AUTOCOMPLETE_CONTEXT)),
        KeyBinding::new("tab", ConfirmEntry, Some(AUTOCOMPLETE_CONTEXT)),
        KeyBinding::new("escape", DismissMenu, Some(AUTOCOMPLETE_CONTEXT)),
    ]);
}

/// 输入舱对壳层发出的动作事件。
#[derive(Clone, Debug, PartialEq)]
pub enum ComposerEvent {
    /// 提交新回合或运行中 Queue/Steer/Interrupt。
    Submit {
        session_id: String,
        text: String,
        chips: Vec<ComposerChip>,
        behavior: ActiveTurnBehavior,
        lifecycle: TurnLifecycleState,
        handoff: Option<HandoffSelection>,
        handoff_scope: Option<HandoffScopeOptions>,
    },
    /// 零页签输入舱提交首条消息，由壳层负责建聊及确认。
    SubmitQuickChat {
        /// 首条消息的原始草稿。
        text: String,
        /// 随首条消息发送的上下文标签。
        chips: Vec<ComposerChip>,
    },
    /// 运行中空草稿的停止键。
    Stop { session_id: String },
    /// 权限档位切换（壳层用 `SwitchSessionCapabilities` 落地，失败回滚）。
    SwitchPermission {
        session_id: String,
        previous: PermissionLevel,
        requested: PermissionLevel,
        agent_id: String,
        model_id: String,
        thinking: Option<ThinkingEffort>,
        behavior: ActiveTurnBehavior,
    },
    /// 取消队列条目；`refill` 为真是「回填」，成功后恢复文本和芯片。
    CancelQueued {
        session_id: String,
        queue_id: String,
        index: usize,
        item: QueuedMessageItem,
        refill: bool,
    },
    /// 将队列条目提级到 Steer/Interrupt。
    PromoteQueued {
        session_id: String,
        queue_id: String,
        behavior: ActiveTurnBehavior,
        queue: Vec<QueuedMessageItem>,
    },
    /// 变更药丸：切右栏 Diff 并聚焦。
    FocusDiff,
    /// 明确不可用或需要用户处理的内联提示。
    Notice { message: String },
    /// 断线时无法发送的操作，连接提示仍由连接状态派生。
    OfflineNotice { message: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComposerMenu {
    None,
    Plus,
    Permission,
    Handoff,
    Stats,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AutocompleteKind {
    Slash,
    Agent,
    HashUnavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Autocomplete {
    kind: AutocompleteKind,
    query: String,
    selected: usize,
    rows: Vec<(String, String)>,
}

struct SessionComposer {
    state: crate::composer::ComposerState,
    agent_id: String,
    model_id: String,
    thinking: Option<ThinkingEffort>,
    behavior: ActiveTurnBehavior,
    queue: Vec<QueuedMessageItem>,
    workspace_label: String,
    lifecycle: TurnLifecycleState,
    queue_seen: bool,
}

impl Default for SessionComposer {
    fn default() -> Self {
        Self {
            state: crate::composer::ComposerState::placeholder(),
            agent_id: "codex".to_owned(),
            model_id: String::new(),
            thinking: None,
            behavior: ActiveTurnBehavior::Queue,
            queue: Vec::new(),
            workspace_label: String::new(),
            lifecycle: TurnLifecycleState::Idle,
            queue_seen: false,
        }
    }
}

#[derive(Clone)]
struct CacheSlot {
    shell: gpui::EntityId,
    height: Rc<Cell<gpui::Pixels>>,
}

/// 输入舱 GPUI 实体。
pub struct ComposerView {
    editor: Entity<TextEditorState>,
    sessions: BTreeMap<String, SessionComposer>,
    active_session: Option<String>,
    sessionless_draft: String,
    sessionless_chips: ChipSet,
    allow_quick_chat_submit: bool,
    agents: Vec<AgentCapabilityDescriptor>,
    models: Vec<ModelDescriptor>,
    menu: ComposerMenu,
    autocomplete: Option<Autocomplete>,
    connected: bool,
    switch_pending: BTreeSet<String>,
    inline_status: Option<(bool, String)>,
    control_focuses: BTreeMap<String, FocusHandle>,
    cache_slot: Option<CacheSlot>,
    panel_geometry: Option<ComposerGeometry>,
}

impl EventEmitter<ComposerEvent> for ComposerView {}

impl ComposerView {
    /// 创建多行输入与事件订阅。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            TextEditorState::new(window, cx)
                .auto_grow(1, 9)
                .placeholder(PLACEHOLDER)
        });
        cx.subscribe_in(
            &editor,
            window,
            |this, editor, event: &TextEditorEvent, window, cx| match event {
                TextEditorEvent::Change => {
                    let text = editor.read(cx).value().to_string();
                    this.on_text_changed(text, cx);
                }
                TextEditorEvent::PressEnter { secondary, shift } => {
                    this.on_input_press_enter(*secondary, *shift, window, cx);
                }
                TextEditorEvent::Focus | TextEditorEvent::Blur => cx.notify(),
            },
        )
        .detach();
        Self {
            editor,
            sessions: BTreeMap::new(),
            active_session: None,
            sessionless_draft: String::new(),
            sessionless_chips: ChipSet::new(),
            allow_quick_chat_submit: false,
            agents: Vec::new(),
            models: Vec::new(),
            menu: ComposerMenu::None,
            autocomplete: None,
            connected: false,
            switch_pending: BTreeSet::new(),
            inline_status: None,
            control_focuses: BTreeMap::new(),
            cache_slot: None,
            panel_geometry: None,
        }
    }

    /// 绑定壳层的缓存占位；真实高度在预绘制阶段测得。
    pub(crate) fn with_cache_slot(mut self, shell: gpui::EntityId) -> Self {
        self.cache_slot = Some(CacheSlot {
            shell,
            height: Rc::new(Cell::new(px(112.0))),
        });
        self
    }

    pub(crate) fn cached_height(&self) -> gpui::Pixels {
        self.cache_slot
            .as_ref()
            .map_or(px(112.0), |slot| slot.height.get())
    }

    pub(crate) fn sync_geometry(&mut self, geometry: ComposerGeometry, cx: &mut Context<Self>) {
        if self.panel_geometry != Some(geometry) {
            self.panel_geometry = Some(geometry);
            cx.notify();
        }
    }

    /// 壳层连接状态（断线时禁用写动作并显示原因）。
    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        if self.connected != connected {
            self.connected = connected;
            cx.notify();
        }
    }

    /// 启用空态首条消息提交。常规会话继续走原有发送路径。
    pub fn set_allow_quick_chat_submit(&mut self, allow: bool, cx: &mut Context<Self>) {
        if self.allow_quick_chat_submit != allow {
            self.allow_quick_chat_submit = allow;
            cx.notify();
        }
    }

    /// 当前会话 ID。
    pub fn active_session(&self) -> Option<&str> {
        self.active_session.as_deref()
    }

    /// 当前草稿文本（测试与壳层请求上下文使用）。
    pub fn draft_text(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    /// 输入法组合期间保留窗口级取消键给正在聚焦的编辑器。
    pub(crate) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        let editor = self.editor.read(cx);
        editor.focus_handle(cx).is_focused(window) && editor.marked_text_range(cx).is_some()
    }

    #[cfg(test)]
    pub(crate) fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        let focus = self.editor.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    }

    /// 切换活动会话并把上一会话草稿保存到内存。
    pub fn set_active_session(
        &mut self,
        session_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_session.as_deref() == session_id {
            return;
        }
        let current = self.editor.read(cx).value().to_string();
        if let Some(old) = self.active_session.as_deref() {
            if let Some(session) = self.sessions.get_mut(old) {
                session.state.set_draft(current);
            }
        } else {
            self.sessionless_draft = current;
        }
        self.active_session = session_id.map(str::to_owned);
        let next = session_id.and_then(|id| self.sessions.get(id)).map_or_else(
            || self.sessionless_draft.clone(),
            |session| session.state.draft().to_owned(),
        );
        self.editor.update(cx, |editor, cx| {
            editor.set_value(next, window, cx);
        });
        self.autocomplete = None;
        self.menu = ComposerMenu::None;
        cx.notify();
    }

    /// 用真实快照同步会话、权限、模型、思考、生命周期、遥测与变更摘要。
    ///
    /// 队列没有快照字段，只由 `QueueUpdated` 事件维护；这里刻意不清空旧事件结果。
    pub fn sync_snapshot(
        &mut self,
        snapshot: &StateSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agents = snapshot.agents.clone();
        self.models = snapshot.models.clone();
        for summary in &snapshot.sessions {
            let agent = snapshot
                .agents
                .iter()
                .find(|agent| agent.agent_id == summary.agent_id);
            let available_permissions = agent
                .map(|agent| {
                    agent
                        .permissions
                        .iter()
                        .map(|permission| permission.id)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let diff_stat = workspace_for_session(snapshot, &summary.target)
                .map(|workspace| workspace.diff_stat.as_str())
                .unwrap_or("");
            let changes = parse_change_summary(diff_stat);
            let workspace_label = workspace_for_session(snapshot, &summary.target)
                .map(|workspace| workspace.branch.clone())
                .unwrap_or_else(|| "快速对话".to_owned());
            let session = self.sessions.entry(summary.session_id.clone()).or_default();
            session.agent_id = summary.agent_id.clone();
            session.model_id = summary.model_id.clone();
            session.thinking = summary.thinking;
            session.lifecycle = summary.lifecycle;
            session.workspace_label = workspace_label;
            session.state.phase = summary.lifecycle;
            session.state.changes = changes;
            session.state.handoff.set_diff_file_count(changes.files);
            if !available_permissions.is_empty() {
                let mut permission = PermissionState::for_agent(available_permissions);
                permission.try_set(summary.permission);
                session.state.permission = permission;
            } else {
                session.state.permission = PermissionState::new();
                session.state.permission.try_set(summary.permission);
            }
        }
        if self.active_session.is_none() && !snapshot.sessions.is_empty() {
            let first = snapshot.sessions[0].session_id.clone();
            self.set_active_session(Some(&first), window, cx);
        }
        cx.notify();
    }

    /// 服务端会话摘要更新。
    pub fn update_session(&mut self, summary: &SessionSummary, cx: &mut Context<Self>) {
        let session = self.sessions.entry(summary.session_id.clone()).or_default();
        session.agent_id = summary.agent_id.clone();
        session.model_id = summary.model_id.clone();
        session.thinking = summary.thinking;
        session.lifecycle = summary.lifecycle;
        session.state.phase = summary.lifecycle;
        if summary.permission != session.state.permission.current() {
            session.state.permission.try_set(summary.permission);
        }
        cx.notify();
    }

    /// 服务端队列事件是队列权威来源。
    pub fn update_queue(
        &mut self,
        session_id: &str,
        queued: Vec<QueuedMessageItem>,
        cx: &mut Context<Self>,
    ) {
        let session = self.sessions.entry(session_id.to_owned()).or_default();
        session.queue = queued;
        session.queue_seen = true;
        cx.notify();
    }

    /// 更新当前会话遥测。
    pub fn update_telemetry(
        &mut self,
        session_id: &str,
        stats: soxu_protocol::SessionTelemetryStats,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.state.stats = stats;
            cx.notify();
        }
    }

    /// 发送成功：仅当输入未被后续编辑改变时清空，避免覆盖用户新输入。
    pub fn submit_succeeded(
        &mut self,
        session_id: &str,
        submitted: &str,
        submitted_chips: &[ComposerChip],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_session.as_deref() != Some(session_id) {
            return;
        }
        let current = self.editor.read(cx).value().to_string();
        let next = strip_submitted_prefix(&current, submitted);
        self.editor.update(cx, |editor, cx| {
            editor.set_value(next.clone(), window, cx);
        });
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.state.set_draft(next);
            for chip in submitted_chips {
                session.state.chips.remove(&chip.id);
            }
        }
        self.inline_status = Some((true, "已发送".to_owned()));
        cx.notify();
    }

    /// 首条消息确认后清理已发送的空态草稿内容及标签，保留后续编辑。
    pub fn quick_chat_submit_succeeded(
        &mut self,
        submitted: &str,
        chips: &[ComposerChip],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = if self.active_session.is_none() {
            self.draft_text(cx)
        } else {
            self.sessionless_draft.clone()
        };
        let remaining = strip_submitted_prefix(&current, submitted);
        if self.active_session.is_none() {
            self.editor.update(cx, |editor, cx| {
                editor.set_value(remaining.clone(), window, cx);
            });
        }
        self.sessionless_draft = remaining;
        for chip in chips {
            self.sessionless_chips.remove(&chip.id);
        }
        cx.notify();
    }

    /// 发送失败：草稿原样保留，只更新内联状态。
    pub fn submit_failed(&mut self, message: &str, cx: &mut Context<Self>) {
        self.inline_status = Some((false, message.to_owned()));
        cx.notify();
    }

    /// 壳层级提示同步到输入舱可见区域，避免只写 Toast 队列却不可见。
    pub fn show_notice(&mut self, message: &str, cx: &mut Context<Self>) {
        self.inline_status = Some((false, message.to_owned()));
        cx.notify();
    }

    /// 两阶段打断等待期间的进度提示。
    pub fn show_pending(&mut self, message: &str, cx: &mut Context<Self>) {
        self.inline_status = Some((true, message.to_owned()));
        cx.notify();
    }

    /// 权限切换成功/失败。失败时只有仍停在请求档位才回滚，避免覆盖后续操作。
    pub fn permission_settled(
        &mut self,
        session_id: &str,
        requested: PermissionLevel,
        previous: Option<PermissionLevel>,
        succeeded: bool,
        cx: &mut Context<Self>,
    ) {
        self.switch_pending.remove(session_id);
        if !succeeded
            && let (Some(previous), Some(session)) = (previous, self.sessions.get_mut(session_id))
        {
            rollback_permission_if_unchanged(&mut session.state.permission, requested, previous);
        }
        self.inline_status = Some((
            succeeded,
            if succeeded {
                format!("权限已切换为 {}", permission_label(requested))
            } else {
                format!(
                    "权限切换失败，已回滚为 {}",
                    previous.map_or("原档位", permission_label)
                )
            },
        ));
        cx.notify();
    }

    /// 队列取消失败：按原始位置恢复服务端权威条目。
    pub fn restore_queue_item(
        &mut self,
        session_id: &str,
        index: usize,
        item: QueuedMessageItem,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            restore_queued_item_at(&mut session.queue, index, item);
        }
        cx.notify();
    }

    /// 队列提级失败：恢复整张事件权威快照。
    pub fn restore_queue(
        &mut self,
        session_id: &str,
        queue: Vec<QueuedMessageItem>,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            replace_queue_snapshot(&mut session.queue, queue);
        }
        cx.notify();
    }

    /// 把队列条目回填到输入舱。
    pub fn refill_queued(
        &mut self,
        session_id: &str,
        text: String,
        chips: Vec<ComposerChip>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_session = self.active_session.as_deref() == Some(session_id);
        if same_session {
            self.editor.update(cx, |editor, cx| {
                editor.set_value(text.clone(), window, cx);
            });
        }
        if let Some(session) = self.sessions.get_mut(session_id) {
            let mut chip_set = ChipSet::new();
            for chip in chips {
                chip_set.push(chip);
            }
            session.state.chips = chip_set;
            session.state.set_draft(text);
        }
        if same_session {
            self.inline_status = Some((true, "已回填待发任务".to_owned()));
        }
        cx.notify();
    }

    /// 队列条目加载完成但服务端尚未下发 `QueueUpdated` 时显示明确空态。
    pub fn queue_awaited(&self, session_id: &str) -> bool {
        self.sessions
            .get(session_id)
            .is_none_or(|session| !session.queue_seen)
    }

    #[cfg(test)]
    pub(crate) fn queued_messages(&self, session_id: &str) -> &[QueuedMessageItem] {
        self.sessions
            .get(session_id)
            .map_or(&[], |session| session.queue.as_slice())
    }

    fn current_session(&self) -> Option<&SessionComposer> {
        self.active_session
            .as_deref()
            .and_then(|id| self.sessions.get(id))
    }

    fn current_session_mut(&mut self) -> Option<&mut SessionComposer> {
        let id = self.active_session.clone()?;
        self.sessions.get_mut(&id)
    }

    fn focus_for(&mut self, key: impl Into<String>, cx: &mut Context<Self>) -> FocusHandle {
        let key = key.into();
        if let Some(handle) = self.control_focuses.get(&key) {
            return handle.clone();
        }
        let handle = cx.focus_handle();
        self.control_focuses.insert(key, handle.clone());
        handle
    }

    fn on_text_changed(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(session) = self.current_session_mut() {
            session.state.set_draft(text.clone());
        } else {
            self.sessionless_draft = text.clone();
        }
        self.autocomplete = self.compute_autocomplete(&text);
        self.inline_status = None;
        cx.notify();
    }

    fn on_input_press_enter(
        &mut self,
        secondary: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composing = self.editor.update(cx, |editor, cx| {
            EntityInputHandler::marked_text_range(editor, window, cx).is_some()
        });
        if composing {
            return;
        }
        // `Ctrl/Cmd+Enter` 由捕获层 `handle_capture_key` 统一裁决（需要区分
        // Ctrl+Shift/Alt 组合）；输入器此时仍会上报 `secondary=true` 的
        // `PressEnter`，必须丢弃，否则同一次按键会发出两条 `submit_turn`。
        if secondary {
            return;
        }
        let alt = window.modifiers().alt;
        if self.autocomplete.is_some() && !secondary && !shift && !alt {
            self.apply_autocomplete(window, cx);
            return;
        }
        if shift && !secondary && !alt {
            return;
        }
        let stroke = KeyStroke {
            key: ComposerKey::Enter,
            shift,
            ctrl_or_cmd: secondary,
            alt,
            ime_composing: false,
        };
        self.submit_from_stroke(&stroke, cx);
    }

    fn submit_from_stroke(&mut self, stroke: &KeyStroke, cx: &mut Context<Self>) {
        if self.can_submit_quick_chat() {
            let text = self.draft_text(cx);
            if matches!(
                resolve_key(stroke, TurnLifecycleState::Idle, text.trim().is_empty()),
                KeyOutcome::Submit(_)
            ) {
                self.emit_quick_chat_submit(text, cx);
            }
            return;
        }
        let Some(session) = self.current_session() else {
            cx.emit(ComposerEvent::Notice {
                message: "请先打开一个会话，再发送指令".to_owned(),
            });
            return;
        };
        let text = self.editor.read(cx).value().to_string();
        let outcome = resolve_key(stroke, session.lifecycle, text.trim().is_empty());
        match outcome {
            KeyOutcome::Submit(intent) => self.emit_submit(intent, text, cx),
            KeyOutcome::InsertNewline | KeyOutcome::ConsumedByIme | KeyOutcome::Ignored => {}
        }
    }

    fn can_submit_quick_chat(&self) -> bool {
        self.active_session.is_none() && self.allow_quick_chat_submit
    }

    fn emit_quick_chat_submit(&self, text: String, cx: &mut Context<Self>) {
        if text.trim().is_empty() || self.editor.read(cx).marked_text_range(cx).is_some() {
            return;
        }
        if !Self::can_send_connected(self.connected, cx) {
            return;
        }
        cx.emit(ComposerEvent::SubmitQuickChat {
            text,
            chips: self.sessionless_chips.iter().cloned().collect(),
        });
    }

    fn emit_submit(&mut self, intent: SubmitIntent, text: String, cx: &mut Context<Self>) {
        let Some(session_id) = self.active_session.clone() else {
            cx.emit(ComposerEvent::Notice {
                message: "请先打开一个会话，再发送指令".to_owned(),
            });
            return;
        };
        if text.trim().is_empty() {
            if self
                .sessions
                .get(&session_id)
                .is_some_and(|session| session.lifecycle == TurnLifecycleState::Running)
            {
                self.emit_stop(&session_id, cx);
            }
            return;
        }
        let Some(session) = self.sessions.get_mut(&session_id) else {
            return;
        };
        if session.lifecycle == TurnLifecycleState::Preparing {
            self.inline_status = Some((false, "运行环境准备中，暂不能提交".to_owned()));
            cx.notify();
            return;
        }
        if !Self::can_send_connected(self.connected, cx) {
            return;
        }
        let behavior = if session.lifecycle == TurnLifecycleState::Running {
            intent.behavior().unwrap_or(session.behavior)
        } else {
            ActiveTurnBehavior::Queue
        };
        session.behavior = behavior;
        let chips = session.state.chips.iter().cloned().collect::<Vec<_>>();
        let handoff = session.state.handoff.selection().cloned();
        let handoff_scope = handoff.as_ref().map(|_| session.state.handoff.scope());
        self.inline_status = Some((true, "请求已发送，等待守护进程确认".to_owned()));
        cx.emit(ComposerEvent::Submit {
            session_id,
            text,
            chips,
            behavior,
            lifecycle: session.lifecycle,
            handoff,
            handoff_scope,
        });
    }

    fn can_send_connected(connected: bool, cx: &mut Context<Self>) -> bool {
        if !connected {
            cx.emit(ComposerEvent::OfflineNotice {
                message: "守护进程未连接，指令未发出；草稿已保留",
            });
        }
        connected
    }

    fn emit_stop(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if !self.connected {
            cx.emit(ComposerEvent::OfflineNotice {
                message: "守护进程未连接，停止请求未发出",
            });
            return;
        }
        cx.emit(ComposerEvent::Stop {
            session_id: session_id.to_owned(),
        });
    }

    fn cycle_permission(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.active_session.clone() else {
            cx.emit(ComposerEvent::Notice {
                message: "请先打开一个会话，再切换权限".to_owned(),
            });
            return;
        };
        let _ = window;
        let connected = self.connected;
        let Some(session) = self.sessions.get_mut(&session_id) else {
            return;
        };
        if !connected {
            cx.emit(ComposerEvent::OfflineNotice {
                message: "守护进程未连接，权限未切换",
            });
            return;
        }
        let previous = session.state.permission.current();
        let requested = session.state.permission.cycle(CycleDirection::Forward);
        let Some(agent_id) = (!session.agent_id.is_empty()).then(|| session.agent_id.clone())
        else {
            return;
        };
        self.switch_pending.insert(session_id.clone());
        cx.emit(ComposerEvent::SwitchPermission {
            session_id,
            previous,
            requested,
            agent_id,
            model_id: session.model_id.clone(),
            thinking: session.thinking,
            behavior: session.behavior,
        });
        cx.notify();
    }

    fn compute_autocomplete(&self, text: &str) -> Option<Autocomplete> {
        let token = text.split_whitespace().last().unwrap_or_default();
        if token.starts_with('/') {
            let rows = filter_slash_commands(token)
                .into_iter()
                .map(|command| (command.name.to_owned(), command.description.to_owned()))
                .collect::<Vec<_>>();
            return (!rows.is_empty()).then_some(Autocomplete {
                kind: AutocompleteKind::Slash,
                query: token.to_owned(),
                selected: 0,
                rows,
            });
        }
        if token.starts_with('@') {
            let rows = self
                .agents
                .iter()
                .filter(|agent| agent.installed)
                .map(|agent| (agent.agent_id.clone(), agent.display_name.clone()))
                .collect::<Vec<_>>();
            return (!rows.is_empty()).then_some(Autocomplete {
                kind: AutocompleteKind::Agent,
                query: token.to_owned(),
                selected: 0,
                rows,
            });
        }
        if token.starts_with('#') {
            return Some(Autocomplete {
                kind: AutocompleteKind::HashUnavailable,
                query: token.to_owned(),
                selected: 0,
                rows: vec![(
                    "文件索引尚未接通".to_owned(),
                    "右栏文件树属于 #308；当前不伪造文件补全".to_owned(),
                )],
            });
        }
        None
    }

    fn apply_autocomplete(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // GPUI 先派发匹配的 Action，再派发键盘事件，必须在动作本身保护组合态。
        if self.editor.read(cx).marked_text_range(cx).is_some() {
            cx.propagate();
            return false;
        }
        let Some(auto) = self.autocomplete.clone() else {
            return false;
        };
        let Some((value, _)) = auto.rows.get(auto.selected) else {
            return false;
        };
        let current = self.editor.read(cx).value().to_string();
        let next = if auto.kind == AutocompleteKind::Agent {
            let Some(selection) = default_handoff_selection(value, &self.agents, &self.models)
            else {
                self.inline_status = Some((false, format!("{value} 未声明可用模型，无法创建移交")));
                self.autocomplete = None;
                cx.notify();
                return true;
            };
            self.set_handoff(
                &selection.target_agent,
                &selection.target_model,
                selection.target_thinking,
                cx,
            );
            remove_last_token(&current)
        } else {
            let Some(next) = replace_last_token(&current, &auto.kind, value) else {
                return false;
            };
            next
        };
        self.editor.update(cx, |editor, cx| {
            editor.set_value(next.clone(), window, cx);
        });
        if let Some(session) = self.current_session_mut() {
            session.state.set_draft(next);
        } else {
            self.sessionless_draft = next;
        }
        self.autocomplete = None;
        cx.notify();
        true
    }

    fn move_autocomplete(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.editor.read(cx).marked_text_range(cx).is_some() {
            cx.propagate();
            return;
        }
        let Some(auto) = self.autocomplete.as_mut() else {
            return;
        };
        auto.selected = move_autocomplete_selection(auto.selected, auto.rows.len(), delta);
        cx.notify();
    }

    fn dismiss_autocomplete(&mut self, cx: &mut Context<Self>) {
        if self.editor.read(cx).marked_text_range(cx).is_some() {
            cx.propagate();
            return;
        }
        if self.autocomplete.take().is_some() {
            cx.notify();
        }
    }

    fn open_plus(&mut self) {
        self.menu = if self.menu == ComposerMenu::Plus {
            ComposerMenu::None
        } else {
            ComposerMenu::Plus
        };
    }

    fn open_permission_menu(&mut self) {
        self.menu = if self.menu == ComposerMenu::Permission {
            ComposerMenu::None
        } else {
            ComposerMenu::Permission
        };
    }

    fn open_handoff(&mut self) {
        self.menu = if self.menu == ComposerMenu::Handoff {
            ComposerMenu::None
        } else {
            ComposerMenu::Handoff
        };
    }

    fn prompt_paths(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: true,
            prompt: Some(SharedString::from(if directories {
                "选择工作区目录"
            } else {
                "选择上下文文件"
            })),
        });
        self.menu = ComposerMenu::None;
        let kind = if directories {
            soxu_protocol::ComposerChipKind::Folder
        } else {
            soxu_protocol::ComposerChipKind::File
        };
        cx.spawn_in(window, async move |this, window| {
            let result = receiver.await;
            let _ = this.update_in(window, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        this.add_path_chips(kind, &paths, cx);
                    }
                    Ok(Ok(Some(_))) | Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        this.inline_status = Some((false, format!("文件选择器打开失败：{error}")));
                        cx.notify();
                    }
                    Err(error) => {
                        this.inline_status = Some((false, format!("文件选择结果丢失：{error}")));
                        cx.notify();
                    }
                }
                let _ = window;
            });
        })
        .detach();
    }

    fn add_path_chips(
        &mut self,
        kind: soxu_protocol::ComposerChipKind,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) {
        let chips = if self.can_submit_quick_chat() {
            &mut self.sessionless_chips
        } else if let Some(session) = self.current_session_mut() {
            &mut session.state.chips
        } else {
            return;
        };
        for (index, path) in paths.iter().enumerate() {
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
                .unwrap_or_else(|| path.display().to_string());
            let chip = ComposerChip {
                id: format!("{:?}-{}-{index}", kind, path.display()),
                kind,
                label,
                path_or_ref: Some(path.display().to_string()),
                target_agent: None,
                target_model: None,
                target_thinking: None,
            };
            chips.push(chip);
        }
        self.inline_status = Some((true, format!("已加入 {} 个上下文标签", paths.len())));
        cx.notify();
    }

    fn add_diff_chip(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.current_session_mut() else {
            return;
        };
        if session.state.changes.is_empty() {
            self.inline_status = Some((false, "当前会话没有可引用的 Git Diff".to_owned()));
            cx.notify();
            return;
        }
        let chip = ComposerChip {
            id: "git-diff-current".to_owned(),
            kind: soxu_protocol::ComposerChipKind::Diff,
            label: "Git Diff".to_owned(),
            path_or_ref: Some(session.workspace_label.clone()),
            target_agent: None,
            target_model: None,
            target_thinking: None,
        };
        if session.state.chips.push(chip) {
            self.inline_status = Some((true, "已引用当前 Git Diff".to_owned()));
        }
        cx.notify();
    }

    fn set_handoff(
        &mut self,
        agent_id: &str,
        model_id: &str,
        thinking: Option<ThinkingEffort>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.current_session_mut() else {
            return;
        };
        session.state.handoff.select(HandoffSelection {
            target_agent: agent_id.to_owned(),
            target_model: model_id.to_owned(),
            target_thinking: thinking,
        });
        let previous_handoff_chips = session
            .state
            .chips
            .iter()
            .filter(|chip| matches!(chip.kind, soxu_protocol::ComposerChipKind::Handoff))
            .map(|chip| chip.id.clone())
            .collect::<Vec<_>>();
        for chip_id in previous_handoff_chips {
            session.state.chips.remove(&chip_id);
        }
        if let Some(chip) = session.state.handoff.chip("composer-handoff") {
            session.state.chips.push(chip);
        }
        self.menu = ComposerMenu::None;
        cx.notify();
    }

    fn handle_capture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let composing = self.editor.update(cx, |editor, cx| {
            EntityInputHandler::marked_text_range(editor, window, cx).is_some()
        });
        let key = event.keystroke.key.as_str();
        if composing {
            return false;
        }
        if let Some(stroke) = ctrl_shift_enter_stroke(&event.keystroke, cx) {
            self.submit_from_stroke(&stroke, cx);
            return true;
        }
        if let Some(stroke) = ctrl_enter_stroke(&event.keystroke, cx) {
            self.submit_from_stroke(&stroke, cx);
            return true;
        }
        if let Some(stroke) = interrupt_enter_stroke(&event.keystroke) {
            self.submit_from_stroke(&stroke, cx);
            return true;
        }
        if key == "escape" {
            if self.menu != ComposerMenu::None {
                self.menu = ComposerMenu::None;
                cx.notify();
                return true;
            }
            return false;
        }
        if key == "p" && event.keystroke.modifiers.alt {
            self.cycle_permission(window, cx);
            return true;
        }
        false
    }

    fn queue_action_row(
        &mut self,
        session_id: &str,
        index: usize,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(session) = self.sessions.get(session_id) else {
            return div();
        };
        let Some(item) = session.queue.get(index).cloned() else {
            return div();
        };
        let can_steer = self
            .agents
            .iter()
            .find(|agent| agent.agent_id == session.agent_id)
            .is_some_and(|agent| agent.supports_live_steer);
        let row_id = item.queue_id.clone();
        let row_id_refill = row_id.clone();
        let row_id_delete = row_id.clone();
        let row_id_steer = row_id.clone();
        let row_id_interrupt = row_id.clone();
        let session_owned = session_id.to_owned();
        let session_refill = session_owned.clone();
        let session_delete = session_owned.clone();
        let session_steer = session_owned.clone();
        let session_interrupt = session_owned.clone();
        let text = item.text.lines().next().unwrap_or_default().to_owned();
        let mut buttons = div().flex().flex_row().items_center().gap(px(4.0));
        buttons = buttons.child(button_base(
            ElementId::Name(SharedString::from(format!("queue-up:{row_id}"))),
            "上移",
            false,
            palette,
        ));
        buttons = buttons.child(button_base(
            ElementId::Name(SharedString::from(format!("queue-down:{row_id}"))),
            "下移",
            false,
            palette,
        ));
        buttons = buttons.child(button_base(
            ElementId::Name(SharedString::from(format!("queue-pause:{row_id}"))),
            "暂停",
            false,
            palette,
        ));
        let refill_focus = self.focus_for(format!("queue-refill:{row_id}"), cx);
        buttons = buttons.child(activate_control(
            button_base(
                ElementId::Name(SharedString::from(format!("queue-refill:{row_id}"))),
                "回填",
                true,
                palette,
            ),
            true,
            0,
            &refill_focus,
            palette,
            cx,
            move |this, _window, cx| {
                let queued = this.sessions.get(&session_refill).and_then(|s| {
                    s.queue
                        .iter()
                        .position(|q| q.queue_id == row_id_refill)
                        .map(|index| (index, s.queue[index].clone()))
                });
                if let Some((index, item)) = queued {
                    if let Some(session) = this.sessions.get_mut(&session_refill) {
                        session.queue.remove(index);
                    }
                    cx.emit(ComposerEvent::CancelQueued {
                        session_id: session_refill.clone(),
                        queue_id: row_id_refill.clone(),
                        index,
                        item,
                        refill: true,
                    });
                    cx.notify();
                }
            },
        ));
        let delete_focus = self.focus_for(format!("queue-delete:{row_id}"), cx);
        buttons = buttons.child(activate_control(
            button_base(
                ElementId::Name(SharedString::from(format!("queue-delete:{row_id}"))),
                "删除",
                true,
                palette,
            ),
            true,
            1,
            &delete_focus,
            palette,
            cx,
            move |this, _window, cx| {
                let queued = this.sessions.get(&session_delete).and_then(|s| {
                    s.queue
                        .iter()
                        .position(|q| q.queue_id == row_id_delete)
                        .map(|index| (index, s.queue[index].clone()))
                });
                if let Some((index, item)) = queued {
                    if let Some(session) = this.sessions.get_mut(&session_delete) {
                        session.queue.remove(index);
                    }
                    cx.emit(ComposerEvent::CancelQueued {
                        session_id: session_delete.clone(),
                        queue_id: row_id_delete.clone(),
                        index,
                        item,
                        refill: false,
                    });
                    cx.notify();
                }
            },
        ));
        let steer = button_base(
            ElementId::Name(SharedString::from(format!("queue-steer:{row_id}"))),
            "纠偏",
            can_steer,
            palette,
        );
        buttons = buttons.child(if can_steer {
            let steer_focus = self.focus_for(format!("queue-steer:{row_id}"), cx);
            activate_control(
                steer,
                true,
                2,
                &steer_focus,
                palette,
                cx,
                move |this, _window, cx| {
                    let supports_live_steer = this
                        .sessions
                        .get(&session_steer)
                        .and_then(|session| {
                            this.agents
                                .iter()
                                .find(|agent| agent.agent_id == session.agent_id)
                        })
                        .is_some_and(|agent| agent.supports_live_steer);
                    if !supports_live_steer {
                        return;
                    }
                    let item = this.sessions.get(&session_steer).and_then(|s| {
                        s.queue
                            .iter()
                            .find(|q| q.queue_id == row_id_steer)
                            .cloned()
                            .map(|item| (item, s.queue.clone()))
                    });
                    if let Some((item, queue)) = item {
                        if let Some(session) = this.sessions.get_mut(&session_steer) {
                            session
                                .queue
                                .retain(|queued| queued.queue_id != item.queue_id);
                        }
                        cx.emit(ComposerEvent::PromoteQueued {
                            session_id: session_steer.clone(),
                            queue_id: row_id_steer.clone(),
                            behavior: ActiveTurnBehavior::Steer,
                            queue,
                        });
                        cx.notify();
                    }
                },
            )
        } else {
            steer
        });
        let interrupt_focus = self.focus_for(format!("queue-interrupt:{row_id}"), cx);
        buttons = buttons.child(activate_control(
            button_base(
                ElementId::Name(SharedString::from(format!("queue-interrupt:{row_id}"))),
                "打断",
                true,
                palette,
            ),
            true,
            3,
            &interrupt_focus,
            palette,
            cx,
            move |this, _window, cx| {
                let item = this.sessions.get(&session_interrupt).and_then(|s| {
                    s.queue
                        .iter()
                        .find(|q| q.queue_id == row_id_interrupt)
                        .cloned()
                        .map(|item| (item, s.queue.clone()))
                });
                if let Some((item, queue)) = item {
                    if let Some(session) = this.sessions.get_mut(&session_interrupt) {
                        session
                            .queue
                            .retain(|queued| queued.queue_id != item.queue_id);
                    }
                    cx.emit(ComposerEvent::PromoteQueued {
                        session_id: session_interrupt.clone(),
                        queue_id: row_id_interrupt.clone(),
                        behavior: ActiveTurnBehavior::Interrupt,
                        queue,
                    });
                    cx.notify();
                }
            },
        ));
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_1_5_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(palette.surface_card_muted)
            .border_1()
            .border_color(palette.border_hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(text),
            )
            .child(buttons)
    }
}

fn workspace_for_session<'a>(
    snapshot: &'a StateSnapshot,
    target: &SessionTarget,
) -> Option<&'a WorkspaceSummary> {
    let SessionTarget::Workspace { workspace_id } = target else {
        return None;
    };
    snapshot
        .workspaces
        .iter()
        .find(|workspace| &workspace.workspace_id == workspace_id)
}

fn parse_change_summary(stat: &str) -> ChangeSummary {
    let parts = stat
        .split_whitespace()
        .filter_map(|part| {
            let digits = part
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>();
            digits.parse::<u32>().ok()
        })
        .collect::<Vec<_>>();
    if stat.trim().is_empty() {
        return ChangeSummary::default();
    }
    let files = parts
        .first()
        .copied()
        .or_else(|| stat.split_whitespace().count().try_into().ok())
        .unwrap_or(0);
    let added = parts.get(1).copied().unwrap_or(0);
    let removed = parts.get(2).copied().unwrap_or(0);
    ChangeSummary::new(files, added, removed)
}

fn default_handoff_selection(
    agent_id: &str,
    agents: &[AgentCapabilityDescriptor],
    models: &[ModelDescriptor],
) -> Option<HandoffSelection> {
    let agent = agents
        .iter()
        .find(|agent| agent.agent_id == agent_id && agent.installed)?;
    let model_id = agent.supported_models.first()?.clone();
    let thinking = models
        .iter()
        .find(|model| model.model_id == model_id)
        .and_then(|model| model.thinking_options.first().copied());
    Some(HandoffSelection {
        target_agent: agent.agent_id.clone(),
        target_model: model_id,
        target_thinking: thinking,
    })
}

fn strip_submitted_prefix(current: &str, submitted: &str) -> String {
    if current == submitted {
        return String::new();
    }
    current
        .strip_prefix(submitted)
        .map(str::to_owned)
        .unwrap_or_else(|| current.to_owned())
}

fn replace_last_token(current: &str, kind: &AutocompleteKind, value: &str) -> Option<String> {
    let replacement = match kind {
        AutocompleteKind::Slash => format!("{value} "),
        AutocompleteKind::Agent => format!("@{value} "),
        AutocompleteKind::HashUnavailable => return None,
    };
    let range = last_token_range(current)?;
    Some(format!(
        "{}{}{}",
        &current[..range.start],
        replacement,
        &current[range.end..]
    ))
}

fn move_autocomplete_selection(current: usize, len: usize, delta: isize) -> usize {
    let Some(last) = len.checked_sub(1) else {
        return 0;
    };
    if delta.is_negative() {
        current.saturating_sub(delta.unsigned_abs()).min(last)
    } else {
        current.saturating_add(delta as usize).min(last)
    }
}

/// 删除最后一个非空白 token，用于把 `@agent` 转成芯片而不是留在正文里。
fn remove_last_token(current: &str) -> String {
    let Some(range) = last_token_range(current) else {
        return current.to_owned();
    };
    format!("{}{}", &current[..range.start], &current[range.end..])
}

fn is_activation_key(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space")
}

/// 捕获阶段识别裸 `Alt+Enter`，避免多行输入器只上报 secondary/shift 后丢失 Alt。
fn interrupt_enter_stroke(keystroke: &gpui::Keystroke) -> Option<KeyStroke> {
    let modifiers = keystroke.modifiers;
    (keystroke.key == "enter"
        && modifiers.alt
        && !modifiers.control
        && !modifiers.platform
        && !modifiers.shift)
        .then(KeyStroke::alt_enter)
}

/// 捕获阶段识别 `Ctrl/Cmd+Enter`（热纠偏）：`TextEditor` 只上报 secondary/shift，
/// 且不带 Alt 时不会产出 `PressEnter`，必须在捕获阶段补上。
fn ctrl_enter_stroke(keystroke: &gpui::Keystroke, cx: &App) -> Option<KeyStroke> {
    let modifiers = keystroke.modifiers;
    (keystroke.key == "enter" && modifiers.secondary(cx) && !modifiers.shift && !modifiers.alt)
        .then(KeyStroke::ctrl_enter)
}

/// 捕获阶段识别 `Ctrl/Cmd+Shift+Enter`，避免输入器未产出 `PressEnter`。
fn ctrl_shift_enter_stroke(keystroke: &gpui::Keystroke, cx: &App) -> Option<KeyStroke> {
    let modifiers = keystroke.modifiers;
    (keystroke.key == "enter" && modifiers.secondary(cx) && modifiers.shift && !modifiers.alt)
        .then(KeyStroke::ctrl_shift_enter)
}

#[allow(clippy::too_many_arguments)]
fn activate_control<F>(
    element: gpui::Stateful<Div>,
    enabled: bool,
    tab_order: usize,
    focus: &FocusHandle,
    palette: &Palette,
    cx: &mut Context<ComposerView>,
    action: F,
) -> gpui::Stateful<Div>
where
    F: Fn(&mut ComposerView, &mut Window, &mut Context<ComposerView>) + Clone + 'static,
{
    let focus_ring = palette.border_focus_ring;
    let element = element
        .track_focus(focus)
        .tab_index(tab_order as isize)
        .tab_stop(enabled)
        .focus_visible(move |style| style.border_color(focus_ring));
    if !enabled {
        return element;
    }
    let click_action = action.clone();
    element
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            click_action(this, window, cx);
            cx.stop_propagation();
        }))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            if is_activation_key(event) {
                action(this, window, cx);
                cx.stop_propagation();
            }
        }))
}

/// 最后一个非空白 token 的 UTF-8 绝对字节范围。
///
/// 只按字符边界扫描，绝不把 `/`、`@`、`#` 查询串按字节硬切；尾部空格不纳入
/// token，因此补全后能稳定保留光标前的空白。
fn last_token_range(text: &str) -> Option<std::ops::Range<usize>> {
    let end = text.trim_end().len();
    if end == 0 {
        return None;
    }
    let start = text[..end]
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map(|(index, ch)| index + ch.len_utf8())
        .unwrap_or(0);
    Some(start..end)
}

fn button_base(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.0))
        .px(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .border_1()
        .border_color(hsla_transparent())
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(if enabled {
            palette.text_secondary
        } else {
            palette.action_disabled_fg
        })
        .bg(if enabled {
            palette.surface_control
        } else {
            palette.action_disabled_bg
        })
        .cursor(if enabled {
            gpui::CursorStyle::PointingHand
        } else {
            gpui::CursorStyle::Arrow
        })
        .when(enabled, |button| {
            button
                .hover(|style| style.bg(palette.interaction_hover))
                .active(|style| style.bg(palette.interaction_pressed))
        })
        .child(label)
}

use gpui::ElementId;

impl Render for ComposerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(cx.entity_id());

        let palette = theme_state::current(cx).palette();
        let viewport = window.viewport_size();
        let width = viewport.width.as_f32();
        let plan = LayoutPlan::for_width(width);
        let geometry = self
            .panel_geometry
            .unwrap_or_else(|| ComposerGeometry::for_default_panels(width, &plan));
        let active_id = self.active_session.clone();
        let current = self.current_session();
        let active_known = current.is_some();
        let phase = current.map_or(TurnLifecycleState::Idle, |session| session.lifecycle);
        let draft_empty = self.editor.read(cx).value().trim().is_empty();
        let behavior = current.map_or(ActiveTurnBehavior::Queue, |session| session.behavior);
        let queue = current.map_or_else(Vec::new, |session| session.queue.clone());
        let queue_awaited = active_id
            .as_deref()
            .is_some_and(|id| self.queue_awaited(id));
        let changes = current
            .map(|session| session.state.changes)
            .unwrap_or_default();
        let chips = current
            .map(|session| &session.state.chips)
            .or_else(|| {
                self.can_submit_quick_chat()
                    .then_some(&self.sessionless_chips)
            })
            .map(|chips| chips.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let permission = current
            .map(|session| session.state.permission.clone())
            .unwrap_or_default();
        let stats = current
            .map(|session| session.state.stats.clone())
            .unwrap_or_default();
        let handoff_scope_rows = current
            .filter(|session| session.state.handoff.is_active())
            .map(|session| session.state.handoff.toggle_rows())
            .unwrap_or_default();
        let handoff_active = current.is_some_and(|session| session.state.handoff.is_active());
        let switch_pending = active_id
            .as_ref()
            .is_some_and(|id| self.switch_pending.contains(id));
        let inline_status = self.inline_status.clone();
        let autocomplete = self.autocomplete.clone();
        let menu = self.menu;
        let agents = self.agents.clone();
        let models = self.models.clone();

        let mut column = div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .gap(px(spacing::SPACE_1_5_PX))
            .py(px(spacing::SPACE_2_PX));

        if !changes.is_empty() {
            let change_focus = self.focus_for("composer-change-pill", cx);
            let pill = button_base(
                ElementId::Name(SharedString::from("composer-change-pill")),
                changes.pill_label(),
                true,
                &palette,
            )
            .rounded(px(radius::RADIUS_PILL_PX))
            .bg(palette.surface_floating)
            .border_1()
            .border_color(palette.border_strong)
            .aria_label(changes.aria_label());
            column = column.child(activate_control(
                pill,
                true,
                0,
                &change_focus,
                &palette,
                cx,
                |_this, _window, cx| {
                    cx.emit(ComposerEvent::FocusDiff);
                },
            ));
        }

        if let Some(session_id) = active_id.as_deref() {
            if !queue.is_empty() {
                let mut queue_column = div()
                    .flex()
                    .flex_col()
                    .w(px(geometry.content_width))
                    .gap(px(spacing::SPACE_1_PX));
                queue_column = queue_column.child(
                    div()
                        .px(px(spacing::SPACE_3_PX))
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child("队列重排与暂停：协议 v1 未提供，相关按钮保持禁用"),
                );
                for index in 0..queue.len() {
                    queue_column =
                        queue_column.child(self.queue_action_row(session_id, index, &palette, cx));
                }
                column = column.child(queue_column);
            } else if queue_awaited {
                column = column.child(
                    div()
                        .w(px(geometry.content_width))
                        .px(px(spacing::SPACE_3_PX))
                        .py(px(spacing::SPACE_1_5_PX))
                        .rounded(px(radius::RADIUS_SM_PX))
                        .bg(palette.surface_card_muted)
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child("等待当前会话的 QueueUpdated 队列事件"),
                );
            }
        }

        if !self.connected {
            column = column.child(
                div()
                    .debug_selector(|| "composer-disconnected".into())
                    .w(px(geometry.content_width))
                    .px(px(spacing::SPACE_3_PX))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.semantic_danger)
                    .child("守护进程未连接；草稿保留，恢复连接后可重试"),
            );
        }

        if let Some(status) = &inline_status {
            let color = if status.0 {
                palette.semantic_success
            } else {
                palette.semantic_danger
            };
            column = column.child(
                div()
                    .w(px(geometry.content_width))
                    .px(px(spacing::SPACE_3_PX))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(color)
                    .child(status.1.clone()),
            );
        }

        let mut frame = div()
            .relative()
            .flex()
            .flex_col()
            .w(px(geometry.content_width))
            .bg(palette.surface_composer)
            .border_1()
            .border_color(palette.border_subtle)
            .rounded(px(radius::RADIUS_COMPOSER_PX));

        if !chips.is_empty() {
            let mut chip_row = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap(px(spacing::SPACE_1_5_PX))
                .px(px(spacing::SPACE_2_PX))
                .pt(px(spacing::SPACE_2_PX));
            for (chip_index, chip) in chips.iter().enumerate() {
                let chip_id = chip.id.clone();
                let chip_is_handoff = matches!(chip.kind, soxu_protocol::ComposerChipKind::Handoff);
                let mut pill = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_1_PX))
                    .px(px(spacing::SPACE_1_5_PX))
                    .h(px(26.0))
                    .rounded(px(radius::RADIUS_SM_PX))
                    .bg(
                        if matches!(chip.kind, soxu_protocol::ComposerChipKind::Handoff) {
                            with_alpha(palette.semantic_handoff, 0.14)
                        } else {
                            palette.surface_card
                        },
                    )
                    .border_1()
                    .border_color(palette.border_subtle)
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(
                        if matches!(chip.kind, soxu_protocol::ComposerChipKind::Handoff) {
                            palette.semantic_handoff
                        } else {
                            palette.text_secondary
                        },
                    )
                    .child(chip.label.clone());
                let remove_focus = self.focus_for(format!("composer-chip-remove:{chip_id}"), cx);
                let remove = div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "composer-chip-{chip_id}"
                    ))))
                    .w(px(16.0))
                    .h(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(radius::RADIUS_XS_PX))
                    .border_1()
                    .border_color(hsla_transparent())
                    .cursor_pointer()
                    .text_color(palette.text_tertiary)
                    .aria_label(if chip_is_handoff {
                        "取消移交".to_owned()
                    } else {
                        format!("移除上下文标签 {}", chip.label)
                    })
                    .hover(|style| style.text_color(palette.text_primary))
                    .child("×");
                pill = pill.child(activate_control(
                    remove,
                    true,
                    100 + chip_index,
                    &remove_focus,
                    &palette,
                    cx,
                    move |this, _window, cx| {
                        if let Some(session) = this.current_session_mut() {
                            if chip_is_handoff {
                                session.state.handoff.clear();
                            }
                            session.state.chips.remove(&chip_id);
                        } else if this.can_submit_quick_chat() {
                            this.sessionless_chips.remove(&chip_id);
                        }
                        cx.notify();
                    },
                ));
                chip_row = chip_row.child(pill);
            }
            frame = frame.child(chip_row);
        }

        if !handoff_scope_rows.is_empty() {
            let mut scope_row = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap(px(spacing::SPACE_1_PX))
                .px(px(spacing::SPACE_2_PX))
                .pt(px(spacing::SPACE_1_5_PX));
            for (index, row) in handoff_scope_rows.into_iter().enumerate() {
                let toggle = row.toggle;
                let focus = self.focus_for(format!("handoff-scope:{toggle:?}"), cx);
                let label = format!("{} {}{}", row.mark, row.label, row.suffix);
                let button = button_base(
                    ElementId::Name(SharedString::from(format!("handoff-scope-{toggle:?}"))),
                    label,
                    true,
                    &palette,
                )
                .h(px(24.0))
                .text_size(px(typography::TEXT_MICRO_PX))
                .border_color(if row.enabled {
                    with_alpha(palette.semantic_handoff, 0.48)
                } else {
                    palette.border_subtle
                })
                .bg(if row.enabled {
                    with_alpha(palette.semantic_handoff, 0.14)
                } else {
                    palette.surface_card_muted
                })
                .text_color(if row.enabled {
                    palette.semantic_handoff
                } else {
                    palette.text_tertiary
                })
                .aria_label(format!(
                    "移交范围：{}，当前{}",
                    row.label,
                    if row.enabled {
                        "已开启"
                    } else {
                        "已关闭"
                    }
                ));
                scope_row = scope_row.child(activate_control(
                    button,
                    true,
                    80 + index,
                    &focus,
                    &palette,
                    cx,
                    move |this, _window, cx| {
                        if let Some(session) = this.current_session_mut() {
                            session.state.toggle_handoff_scope(toggle);
                        }
                        cx.notify();
                    },
                ));
            }
            frame = frame.child(scope_row);
        }

        frame = frame.child(
            div()
                .min_h(px(44.0))
                .max_h(px(220.0))
                .px(px(spacing::SPACE_3_PX))
                .py(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_BODY_PX))
                .text_color(palette.text_primary)
                .child(TextEditor::new("composer-editor", &self.editor)),
        );

        if let Some(auto) = &autocomplete {
            let mut rows = div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .p(px(spacing::SPACE_1_5_PX));
            for (index, (label, detail)) in auto.rows.iter().take(8).enumerate() {
                let selected = index == auto.selected;
                let value = label.clone();
                let autocomplete_focus =
                    self.focus_for(format!("composer-autocomplete:{index}"), cx);
                let row = div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "composer-auto-{index}"
                    ))))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .px(px(spacing::SPACE_2_PX))
                    .h(px(32.0))
                    .rounded(px(radius::RADIUS_SM_PX))
                    .border_1()
                    .border_color(hsla_transparent())
                    .bg(if selected {
                        palette.surface_control
                    } else {
                        hsla_transparent()
                    })
                    .cursor_pointer()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(if selected {
                        palette.text_primary
                    } else {
                        palette.text_secondary
                    })
                    .aria_label(format!("补全 {value}"))
                    .hover(|style| style.bg(palette.interaction_hover))
                    .child(value)
                    .child(
                        div()
                            .flex_1()
                            .text_color(palette.text_tertiary)
                            .child(detail.clone()),
                    );
                rows = rows.child(activate_control(
                    row,
                    true,
                    200 + index,
                    &autocomplete_focus,
                    &palette,
                    cx,
                    move |this, window, cx| {
                        if let Some(auto) = this.autocomplete.as_mut() {
                            auto.selected = index;
                        }
                        this.apply_autocomplete(window, cx);
                    },
                ));
            }
            frame = frame.child(
                div()
                    .mx(px(spacing::SPACE_2_PX))
                    .mb(px(spacing::SPACE_1_PX))
                    .rounded(px(radius::RADIUS_SM_PX))
                    .bg(palette.surface_floating)
                    .border_1()
                    .border_color(palette.border_strong)
                    .child(rows),
            );
        }

        let mut control_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_5_PX))
            .px(px(spacing::SPACE_2_PX))
            .pb(px(spacing::SPACE_2_PX));

        let plus_focus = self.focus_for("composer-plus", cx);
        control_row = control_row.child(activate_control(
            button_base(
                ElementId::Name(SharedString::from("composer-plus")),
                "+",
                true,
                &palette,
            )
            .rounded(px(radius::RADIUS_PILL_PX))
            .aria_label("添加上下文"),
            true,
            300,
            &plus_focus,
            &palette,
            cx,
            |this, _window, cx| {
                this.open_plus();
                cx.notify();
            },
        ));

        let permission_color = tone_color(permission.meta().tone, &palette);
        let permission_focus = self.focus_for("composer-permission", cx);
        let permission_enabled = !switch_pending;
        let permission_control = div()
            .id(ElementId::Name(SharedString::from("composer-permission")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .h(px(28.0))
            .px(px(spacing::SPACE_1_5_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .border_1()
            .border_color(hsla_transparent())
            .cursor(if switch_pending {
                gpui::CursorStyle::Arrow
            } else {
                gpui::CursorStyle::PointingHand
            })
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(permission_color)
            .opacity(if switch_pending { 0.55 } else { 1.0 })
            .child(permission.glyph().to_string())
            .child(permission.meta().label.to_string())
            .aria_label(permission.aria_label())
            .when(permission_enabled, |control| {
                control
                    .hover(|style| style.bg(palette.interaction_hover))
                    .active(|style| style.bg(palette.interaction_pressed))
            });
        control_row = control_row.child(activate_control(
            permission_control,
            permission_enabled,
            301,
            &permission_focus,
            &palette,
            cx,
            |this, window, cx| {
                if !this
                    .active_session
                    .as_ref()
                    .is_some_and(|id| this.switch_pending.contains(id))
                {
                    if this.menu == ComposerMenu::Permission {
                        this.cycle_permission(window, cx);
                    } else {
                        this.open_permission_menu();
                        cx.notify();
                    }
                }
            },
        ));

        let handoff_focus = self.focus_for("composer-handoff", cx);
        let handoff_button = button_base(
            ElementId::Name(SharedString::from("composer-handoff")),
            if handoff_active { "@ 移交" } else { "@" },
            true,
            &palette,
        )
        .text_color(if handoff_active {
            palette.semantic_handoff
        } else {
            palette.text_secondary
        })
        .aria_label("选择移交代理");
        control_row = control_row.child(activate_control(
            handoff_button,
            true,
            302,
            &handoff_focus,
            &palette,
            cx,
            |this, _window, cx| {
                this.open_handoff();
                cx.notify();
            },
        ));

        let mut behavior_group = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_HALF_PX))
            .px(px(spacing::SPACE_HALF_PX))
            .h(px(28.0))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(palette.surface_control);
        for (index, glyph) in BEHAVIOR_GLYPHS.iter().enumerate() {
            let item_behavior = match index {
                0 => ActiveTurnBehavior::Steer,
                2 => ActiveTurnBehavior::Interrupt,
                _ => ActiveTurnBehavior::Queue,
            };
            let selected = behavior == item_behavior;
            let color = match item_behavior {
                ActiveTurnBehavior::Steer => palette.semantic_running,
                ActiveTurnBehavior::Interrupt => palette.semantic_danger,
                ActiveTurnBehavior::Queue => palette.text_secondary,
            };
            let focus = self.focus_for(format!("composer-behavior-{index}"), cx);
            let item = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "composer-behavior-{index}"
                ))))
                .w(px(24.0))
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.0))
                .border_1()
                .border_color(hsla_transparent())
                .cursor(if active_known {
                    gpui::CursorStyle::PointingHand
                } else {
                    gpui::CursorStyle::Arrow
                })
                .bg(if selected {
                    with_alpha(color, 0.18)
                } else {
                    hsla_transparent()
                })
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(color)
                .aria_label(match item_behavior {
                    ActiveTurnBehavior::Steer => "投递方式：纠偏",
                    ActiveTurnBehavior::Interrupt => "投递方式：打断",
                    ActiveTurnBehavior::Queue => "投递方式：排队",
                })
                .when(active_known, |button| {
                    button
                        .hover(|style| style.bg(palette.interaction_hover))
                        .active(|style| style.bg(palette.interaction_pressed))
                })
                .child((*glyph).to_string());
            behavior_group = behavior_group.child(activate_control(
                item,
                active_known,
                303 + index,
                &focus,
                &palette,
                cx,
                move |this, _window, cx| {
                    if let Some(session) = this.current_session_mut() {
                        session.behavior = item_behavior;
                        current_behavior_changed(&session.state, item_behavior);
                    }
                    cx.notify();
                },
            ));
        }
        control_row = control_row.child(behavior_group);

        let (glyph, background, foreground) = send_button_look_for(phase, draft_empty, &palette);
        let can_send = (active_known || self.can_submit_quick_chat())
            && self.connected
            && (phase != TurnLifecycleState::Preparing)
            && (!draft_empty || phase == TurnLifecycleState::Running);
        let send_focus = self.focus_for("composer-send", cx);
        let send = div()
            .id(ElementId::Name(SharedString::from("composer-send")))
            .flex()
            .items_center()
            .justify_center()
            .w(px(28.0))
            .h(px(28.0))
            .rounded(px(radius::RADIUS_PILL_PX))
            .border_1()
            .border_color(hsla_transparent())
            .bg(background)
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(foreground)
            .opacity(if can_send { 1.0 } else { 0.55 })
            .cursor(if can_send {
                gpui::CursorStyle::PointingHand
            } else {
                gpui::CursorStyle::Arrow
            })
            .aria_label(if phase == TurnLifecycleState::Running && draft_empty {
                "停止当前回合"
            } else {
                "发送指令"
            })
            .when(can_send, |button| {
                button
                    .hover(|style| style.opacity(0.90))
                    .active(|style| style.opacity(0.80))
            })
            .child(glyph);
        control_row = control_row.child(activate_control(
            send,
            can_send,
            306,
            &send_focus,
            &palette,
            cx,
            move |this, _window, cx| {
                if this.can_submit_quick_chat() {
                    this.emit_quick_chat_submit(this.draft_text(cx), cx);
                    return;
                }
                let Some(session_id) = this.active_session.clone() else {
                    cx.emit(ComposerEvent::Notice {
                        message: "请先打开一个会话，再发送或停止".to_owned(),
                    });
                    return;
                };
                let text = this.editor.read(cx).value().to_string();
                let phase = this
                    .sessions
                    .get(&session_id)
                    .map_or(TurnLifecycleState::Idle, |s| s.lifecycle);
                if phase == TurnLifecycleState::Running && text.trim().is_empty() {
                    this.emit_stop(&session_id, cx);
                } else if text.trim().is_empty() {
                    this.inline_status = Some((false, "输入为空，未发送".to_owned()));
                    cx.notify();
                } else {
                    let behavior = this
                        .sessions
                        .get(&session_id)
                        .map_or(ActiveTurnBehavior::Queue, |s| s.behavior);
                    let intent = if phase == TurnLifecycleState::Running {
                        match behavior {
                            ActiveTurnBehavior::Queue => SubmitIntent::Queue,
                            ActiveTurnBehavior::Steer => SubmitIntent::Steer,
                            ActiveTurnBehavior::Interrupt => SubmitIntent::Interrupt,
                        }
                    } else {
                        SubmitIntent::NewTurn
                    };
                    this.emit_submit(intent, text, cx);
                }
            },
        ));
        frame = frame.child(control_row);

        let ring = UsageRing::from_stats(&stats);
        let telemetry_empty = telemetry_view(&stats).is_empty();
        let readout = FooterReadout::from_stats(&stats, geometry.content_width < 420.0);
        let stats_focus = self.focus_for("composer-stats", cx);
        let stats_control = div()
            .id(ElementId::Name(SharedString::from("composer-stats")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .px(px(spacing::SPACE_1_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .border_1()
            .border_color(hsla_transparent())
            .cursor_pointer()
            .aria_label("打开上下文与会话统计")
            .hover(|style| style.bg(palette.interaction_hover))
            .child(usage_ring_element(ring, &palette))
            .child(
                div()
                    .text_color(if telemetry_empty {
                        palette.text_tertiary
                    } else {
                        band_color(ring.band, &palette)
                    })
                    .child(if telemetry_empty {
                        EMPTY_TELEMETRY_LABEL.to_string()
                    } else {
                        ring.label()
                    }),
            )
            .child(
                div()
                    .text_color(palette.semantic_success)
                    .child(readout.text()),
            );
        frame = frame.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(spacing::SPACE_2_PX))
                .px(px(spacing::SPACE_3_PX))
                .py(px(spacing::SPACE_1_5_PX))
                .border_t_1()
                .border_color(palette.border_hairline)
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(FOOTER_HINT.to_string())
                .child(activate_control(
                    stats_control,
                    true,
                    307,
                    &stats_focus,
                    &palette,
                    cx,
                    |this, _window, cx| {
                        this.menu = if this.menu == ComposerMenu::Stats {
                            ComposerMenu::None
                        } else {
                            ComposerMenu::Stats
                        };
                        cx.notify();
                    },
                )),
        );

        if menu != ComposerMenu::None {
            frame = frame.child(render_menu(
                self,
                menu,
                &permission,
                &agents,
                &models,
                &stats,
                &palette,
                cx,
            ));
        }

        frame = frame.when(autocomplete.is_some(), |frame| {
            frame
                .key_context("ComposerAutocomplete")
                .on_action(cx.listener(|this, _: &SelectNextEntry, _window, cx| {
                    this.move_autocomplete(1, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectPreviousEntry, _window, cx| {
                    this.move_autocomplete(-1, cx)
                }))
                .on_action(cx.listener(|this, _: &ConfirmEntry, window, cx| {
                    this.apply_autocomplete(window, cx);
                }))
                .on_action(cx.listener(|this, _: &DismissMenu, _window, cx| {
                    this.dismiss_autocomplete(cx);
                }))
        });

        column = column.child(frame);

        div()
            .relative()
            .w_full()
            .flex()
            .flex_none()
            .justify_center()
            .child(column)
            .when_some(self.cache_slot.clone(), |root, slot| {
                root.child(PrepaintMeasure::new(move |bounds, window, _| {
                    let height = bounds.size.height;
                    if height > px(0.0) && (height - slot.height.get()).abs() > px(0.5) {
                        slot.height.set(height);
                        window.on_next_frame(move |_, cx| cx.notify(slot.shell));
                    }
                }))
            })
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_capture_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
    }
}

fn current_behavior_changed(
    _state: &crate::composer::ComposerState,
    _behavior: ActiveTurnBehavior,
) {
}

fn send_button_look_for(
    phase: TurnLifecycleState,
    draft_empty: bool,
    palette: &Palette,
) -> (String, gpui::Hsla, gpui::Hsla) {
    let state = composer_state_for_look(phase, draft_empty);
    let (glyph, bg, fg) = send_button_look(&state, palette);
    (glyph, bg, fg)
}

fn composer_state_for_look(
    phase: TurnLifecycleState,
    draft_empty: bool,
) -> crate::composer::ComposerState {
    let mut state = crate::composer::ComposerState::placeholder();
    state.phase = phase;
    if !draft_empty {
        state.set_draft("x");
    }
    state
}

#[allow(clippy::too_many_arguments)]
fn render_menu(
    view: &mut ComposerView,
    menu: ComposerMenu,
    permission: &PermissionState,
    agents: &[AgentCapabilityDescriptor],
    models: &[ModelDescriptor],
    stats: &soxu_protocol::SessionTelemetryStats,
    palette: &Palette,
    cx: &mut Context<ComposerView>,
) -> gpui::AnyElement {
    let mut panel = div()
        .id("composer-menu-content")
        .mx(px(spacing::SPACE_2_PX))
        .mb(px(spacing::SPACE_1_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_MD_PX))
        .bg(palette.surface_floating)
        .border_1()
        .border_color(palette.border_strong)
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX));
    match menu {
        ComposerMenu::Plus => {
            panel = panel.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child("添加上下文"),
            );
            for (index, item) in PLUS_MENU_ITEMS.iter().enumerate() {
                let id = match (item.section, item.label) {
                    (PlusMenuSection::Context, "选择文件") => 1,
                    (PlusMenuSection::Context, "选择目录") => 2,
                    (PlusMenuSection::Context, "Git Diff") => 3,
                    _ => 0,
                };
                let label = item.label.to_owned();
                let enabled = id != 0;
                let button = button_base(
                    ElementId::Name(SharedString::from(format!("plus-{}", item.label))),
                    if enabled {
                        label.clone()
                    } else {
                        format!("{}（协议未提供）", item.label)
                    },
                    enabled,
                    palette,
                )
                .justify_start()
                .w_full()
                .aria_label(if enabled {
                    label.clone()
                } else {
                    format!("{}，协议未提供", item.label)
                });
                panel = panel.child(if enabled {
                    let focus = view.focus_for(format!("plus-menu:{}", item.label), cx);
                    activate_control(
                        button,
                        true,
                        400 + index,
                        &focus,
                        palette,
                        cx,
                        move |this, window, cx| match id {
                            1 => this.prompt_paths(false, window, cx),
                            2 => this.prompt_paths(true, window, cx),
                            3 => {
                                this.add_diff_chip(cx);
                                this.menu = ComposerMenu::None;
                            }
                            _ => {
                                this.inline_status =
                                    Some((false, format!("{label} 尚无可接线协议")));
                                cx.notify();
                            }
                        },
                    )
                } else {
                    button
                });
            }
        }
        ComposerMenu::Permission => {
            panel = panel.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child("执行权限"),
            );
            let switch_pending = view
                .active_session
                .as_ref()
                .is_some_and(|id| view.switch_pending.contains(id));
            for (index, level) in permission.available().iter().copied().enumerate() {
                let selected = level == permission.current();
                let focus = view.focus_for(format!("permission-option:{level:?}"), cx);
                let option = div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "permission-option-{level:?}"
                    ))))
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(30.0))
                    .px(px(spacing::SPACE_2_PX))
                    .rounded(px(radius::RADIUS_SM_PX))
                    .border_1()
                    .border_color(hsla_transparent())
                    .cursor(if switch_pending {
                        gpui::CursorStyle::Arrow
                    } else {
                        gpui::CursorStyle::PointingHand
                    })
                    .bg(if selected {
                        palette.surface_control
                    } else {
                        hsla_transparent()
                    })
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(if selected {
                        palette.text_primary
                    } else {
                        palette.text_secondary
                    })
                    .aria_label(permission_label(level))
                    .when(!switch_pending, |control| {
                        control
                            .hover(|style| style.bg(palette.interaction_hover))
                            .active(|style| style.bg(palette.interaction_pressed))
                    })
                    .child(permission_label(level));
                panel = panel.child(activate_control(
                    option,
                    !switch_pending,
                    420 + index,
                    &focus,
                    palette,
                    cx,
                    move |this, _window, cx| {
                        let Some(session_id) = this.active_session.clone() else {
                            return;
                        };
                        if !this.connected {
                            cx.emit(ComposerEvent::Notice {
                                message: "守护进程未连接，权限未切换".to_owned(),
                            });
                            return;
                        }
                        let Some(session) = this.sessions.get_mut(&session_id) else {
                            return;
                        };
                        let previous = session.state.permission.current();
                        if previous == level {
                            this.menu = ComposerMenu::None;
                            cx.notify();
                            return;
                        }
                        session.state.permission.try_set(level);
                        this.switch_pending.insert(session_id.clone());
                        let agent_id = session.agent_id.clone();
                        let model_id = session.model_id.clone();
                        let thinking = session.thinking;
                        let behavior = session.behavior;
                        this.menu = ComposerMenu::None;
                        cx.emit(ComposerEvent::SwitchPermission {
                            session_id,
                            previous,
                            requested: level,
                            agent_id,
                            model_id,
                            thinking,
                            behavior,
                        });
                        cx.notify();
                    },
                ));
            }
        }
        ComposerMenu::Handoff => {
            let selected_handoff = view
                .current_session()
                .and_then(|session| session.state.handoff.selection().cloned());
            panel = panel.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child("移交目标：代理 · 模型 · 思考强度"),
            );
            let mut handoff_index = 0usize;
            for agent in agents.iter().filter(|agent| agent.installed) {
                if agent.supported_models.is_empty() {
                    panel = panel.child(
                        div()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.semantic_warning)
                            .child(format!("{} 未声明可用模型", agent.display_name)),
                    );
                    continue;
                }
                panel = panel.child(
                    div()
                        .mt(px(spacing::SPACE_1_PX))
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_primary)
                        .child(agent.display_name.clone()),
                );
                for model_id in &agent.supported_models {
                    let model = models.iter().find(|model| &model.model_id == model_id);
                    let model_label = model
                        .map(|model| model.display_name.clone())
                        .unwrap_or_else(|| model_id.clone());
                    let efforts = match model {
                        Some(model) if !model.thinking_options.is_empty() => model
                            .thinking_options
                            .iter()
                            .copied()
                            .map(|thinking| (Some(thinking), thinking_label(thinking).to_owned()))
                            .collect(),
                        _ => vec![(None, "默认".to_owned())],
                    };
                    for (thinking, thinking_label) in efforts {
                        let selected = selected_handoff.as_ref().is_some_and(|selection| {
                            selection.target_agent == agent.agent_id
                                && selection.target_model == *model_id
                                && selection.target_thinking == thinking
                        });
                        let label = format!(
                            "{} · {} · {}",
                            agent.display_name, model_label, thinking_label
                        );
                        let agent_id = agent.agent_id.clone();
                        let model_id = model_id.clone();
                        let focus = view
                            .focus_for(format!("handoff:{agent_id}:{model_id}:{thinking:?}"), cx);
                        let option = button_base(
                            ElementId::Name(SharedString::from(format!(
                                "handoff-{agent_id}-{model_id}-{thinking:?}"
                            ))),
                            if selected {
                                format!("✓ {label}")
                            } else {
                                label.clone()
                            },
                            true,
                            palette,
                        )
                        .justify_start()
                        .w_full()
                        .aria_label(format!("移交到 {label}"));
                        panel = panel.child(activate_control(
                            option,
                            true,
                            440 + handoff_index,
                            &focus,
                            palette,
                            cx,
                            move |this, _window, cx| {
                                this.set_handoff(&agent_id, &model_id, thinking, cx);
                            },
                        ));
                        handoff_index += 1;
                    }
                }
            }
            if agents.iter().all(|agent| !agent.installed) {
                panel = panel.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child("没有检测到可用的原生代理"),
                );
            }
        }
        ComposerMenu::Stats => {
            let telemetry: TelemetryView = telemetry_view(stats);
            panel = panel.child(
                div()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_primary)
                    .child("上下文与会话统计"),
            );
            if telemetry.is_empty() {
                panel = panel.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child("守护进程尚未下发遥测，显示为空态而非伪造数值"),
                );
            } else {
                let TelemetryView::Rows(rows) = telemetry else {
                    return ScrollArea::new("composer-menu-area", panel)
                        .max_height(px(300.0))
                        .into_any_element();
                };
                for row in rows.iter().take(11) {
                    panel = panel.child(telemetry_line(row, palette));
                }
            }
        }
        ComposerMenu::None => {}
    }
    ScrollArea::new("composer-menu-area", panel)
        .max_height(px(300.0))
        .into_any_element()
}

fn telemetry_line(row: &TelemetryRow, palette: &Palette) -> Div {
    div()
        .flex()
        .flex_row()
        .justify_between()
        .gap(px(spacing::SPACE_3_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_secondary)
        .child(row.label.to_owned())
        .child(
            div()
                .text_color(palette.text_primary)
                .child(row.value.clone()),
        )
}

fn permission_label(level: PermissionLevel) -> &'static str {
    crate::composer::PERMISSION_CATALOG
        .iter()
        .find(|meta| meta.level == level)
        .map_or("未知权限", |meta| meta.label)
}

fn rollback_permission_if_unchanged(
    permission: &mut PermissionState,
    requested: PermissionLevel,
    previous: PermissionLevel,
) {
    if permission.current() == requested {
        permission.try_set(previous);
    }
}

fn restore_queued_item_at(
    queue: &mut Vec<QueuedMessageItem>,
    index: usize,
    item: QueuedMessageItem,
) {
    if let Some(existing) = queue
        .iter()
        .position(|queued| queued.queue_id == item.queue_id)
    {
        queue.remove(existing);
    }
    let index = index.min(queue.len());
    queue.insert(index, item);
}

fn replace_queue_snapshot(queue: &mut Vec<QueuedMessageItem>, restored: Vec<QueuedMessageItem>) {
    *queue = restored;
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use gpui::{EntityInputHandler, KeyDownEvent, Keystroke, TestAppContext, WindowHandle};
    use soxu_protocol::{ComposerChipKind, QueuedMessageItem, WorkspaceBucket};

    /// 建立带一个空闲会话且已连接的真实输入舱窗口。
    fn open_composer(cx: &mut TestAppContext) -> WindowHandle<ComposerView> {
        cx.update(|cx| {
            soxu_ui::init(cx);
            init_autocomplete_keys(cx);
        });
        let handle = cx.add_window(ComposerView::new);
        handle
            .update(cx, |view, window, cx| {
                let summary = SessionSummary {
                    session_id: "s1".to_owned(),
                    target: SessionTarget::QuickChat {
                        chat_id: "chat-1".to_owned(),
                    },
                    title: "测试会话".to_owned(),
                    agent_id: "codex".to_owned(),
                    model_id: "gpt-6.2-sol".to_owned(),
                    thinking: None,
                    permission: PermissionLevel::default(),
                    lifecycle: TurnLifecycleState::Idle,
                    bucket: WorkspaceBucket::Done,
                    archived: false,
                    native_session_id: None,
                    created_at: Utc::now(),
                    updated_at: Utc::now(),
                };
                view.update_session(&summary, cx);
                view.set_active_session(Some("s1"), window, cx);
                view.set_connected(true, cx);
            })
            .expect("测试窗口应可更新");
        handle
    }

    #[gpui::test]
    fn connection_banner_tracks_disconnect_and_reconnect(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(ComposerView::new);
        let connected = |view: &mut ComposerView, value, cx: &mut Context<ComposerView>| {
            view.set_connected(value, cx);
            assert!(view.inline_status.is_none());
        };
        view.update(cx, |view, cx| connected(view, true, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("composer-disconnected").is_none());

        view.update(cx, |view, cx| connected(view, false, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("composer-disconnected").is_some());

        view.update(cx, |view, cx| connected(view, true, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("composer-disconnected").is_none());
    }

    #[gpui::test]
    fn sessionless_submit_checks_connection_and_keeps_draft(cx: &mut TestAppContext) {
        use std::cell::RefCell;

        let (view, cx) = cx.add_window_view(ComposerView::new);
        let events = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&events);
        let _subscription = view.update(cx, |view, cx| {
            view.set_allow_quick_chat_submit(true, cx);
            cx.subscribe_self(move |_, event: &ComposerEvent, _| {
                captured.borrow_mut().push(event.clone());
            })
        });
        view.update_in(cx, |view, window, cx| {
            view.set_connected(true, cx);
            view.on_input_press_enter(false, false, window, cx);
        });
        assert!(events.borrow().is_empty());

        view.update_in(cx, |view, window, cx| {
            view.editor.update(cx, |editor, cx| {
                editor.set_value("first message", window, cx)
            });
            view.add_path_chips(ComposerChipKind::File, &["main.rs".into()], cx);
            view.set_connected(false, cx);
            view.on_input_press_enter(false, false, window, cx);
        });
        assert!(matches!(
            events.borrow().as_slice(),
            [ComposerEvent::OfflineNotice { .. }]
        ));
        events.borrow_mut().clear();

        view.update_in(cx, |view, window, cx| {
            view.set_connected(true, cx);
            view.on_input_press_enter(false, false, window, cx);
            assert_eq!(view.draft_text(cx), "first message");
            assert_eq!(view.sessionless_chips.iter().count(), 1);
        });
        assert!(
            matches!(events.borrow().as_slice(), [ComposerEvent::SubmitQuickChat { text, chips }] if text == "first message" && chips.len() == 1 && chips[0].label == "main.rs")
        );
    }

    /// 真实 `EntityInputHandler` 组合期标记（等价于平台 IME 开始选词）。
    fn begin_composition(
        view: &mut ComposerView,
        text: &str,
        window: &mut Window,
        cx: &mut Context<ComposerView>,
    ) {
        let editor = view.editor.clone();
        let len = text.encode_utf16().count();
        editor.update(cx, |editor, cx| {
            EntityInputHandler::replace_and_mark_text_in_range(
                editor,
                None,
                text,
                Some(len..len),
                window,
                cx,
            );
        });
    }

    #[gpui::test]
    fn autocomplete_actions_preserve_ime_preedit_until_commit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            soxu_ui::init(cx);
            init_autocomplete_keys(cx);
        });
        let (view, cx) = cx.add_window_view(ComposerView::new);
        view.update_in(cx, |view, window, cx| {
            view.editor.update(cx, |editor, cx| {
                editor.set_value("/", window, cx);
                editor.focus_handle(cx).focus(window, cx);
            });
            begin_composition(view, "pl", window, cx);
            view.autocomplete = Some(Autocomplete {
                kind: AutocompleteKind::Slash,
                query: "pl".to_owned(),
                selected: 0,
                rows: vec![
                    ("/plan".to_owned(), String::new()),
                    ("/review".to_owned(), String::new()),
                ],
            });
            cx.notify();
        });
        cx.run_until_parked();
        cx.dispatch_action(ConfirmEntry);
        cx.dispatch_action(SelectNextEntry);
        cx.dispatch_action(DismissMenu);
        cx.simulate_keystrokes("enter down tab escape");
        view.update_in(cx, |view, window, cx| {
            assert_eq!(view.draft_text(cx), "/pl");
            assert_eq!(view.editor.read(cx).marked_text_range(cx), Some(1..3));
            assert_eq!(
                view.autocomplete.as_ref().map(|auto| auto.selected),
                Some(0)
            );
            finish_composition(view, window, cx);
        });
        // 显式恢复同一候选夹具，避免依赖开发机上的技能配置。
        view.update(cx, |view, cx| {
            view.autocomplete = Some(Autocomplete {
                kind: AutocompleteKind::Slash,
                query: "pl".to_owned(),
                selected: 0,
                rows: vec![("/plan".to_owned(), String::new())],
            });
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |view, cx| {
            assert_eq!(view.draft_text(cx), "/plan ");
            assert!(view.autocomplete.is_none());
        });
    }

    /// 平台 IME 选词上屏：保留文本、清除组合标记。
    fn finish_composition(
        view: &mut ComposerView,
        window: &mut Window,
        cx: &mut Context<ComposerView>,
    ) {
        let editor = view.editor.clone();
        editor.update(cx, |editor, cx| {
            EntityInputHandler::unmark_text(editor, window, cx);
        });
    }

    fn composition_active(
        view: &mut ComposerView,
        window: &mut Window,
        cx: &mut Context<ComposerView>,
    ) -> bool {
        let editor = view.editor.clone();
        editor.update(cx, |editor, cx| {
            EntityInputHandler::marked_text_range(editor, window, cx).is_some()
        })
    }

    fn inline_status(view: &ComposerView) -> Option<String> {
        view.inline_status
            .as_ref()
            .map(|(_, message)| message.clone())
    }

    /// 组合开始 → Enter：不得提交，草稿与内联状态保持不变。
    #[gpui::test]
    fn composition_enter_does_not_submit_on_composer_event_path(cx: &mut TestAppContext) {
        let handle = open_composer(cx);
        handle
            .update(cx, |view, window, cx| {
                begin_composition(view, "zhong", window, cx);
                assert!(composition_active(view, window, cx), "组合期标记应真实生效");

                view.on_input_press_enter(false, false, window, cx);

                assert_eq!(inline_status(view), None, "组合期 Enter 不得产生发送状态");
                assert_eq!(view.draft_text(cx), "zhong");
                assert!(
                    composition_active(view, window, cx),
                    "Enter 不得提前结束组合"
                );
            })
            .expect("测试窗口应可更新");
    }

    /// 组合结束 → Enter：走真实事件路径提交，内联状态更新为等待守护进程确认。
    #[gpui::test]
    fn composition_commit_then_enter_submits_on_composer_event_path(cx: &mut TestAppContext) {
        let handle = open_composer(cx);
        handle
            .update(cx, |view, window, cx| {
                begin_composition(view, "提交", window, cx);
                finish_composition(view, window, cx);
                assert!(!composition_active(view, window, cx));

                view.on_input_press_enter(false, false, window, cx);

                assert_eq!(
                    inline_status(view).as_deref(),
                    Some("请求已发送，等待守护进程确认")
                );
                assert_eq!(view.draft_text(cx), "提交");
            })
            .expect("测试窗口应可更新");
    }

    /// 组合期 Shift+Enter：只换行，不提交、不改内联状态。
    #[gpui::test]
    fn composition_shift_enter_only_inserts_newline(cx: &mut TestAppContext) {
        let handle = open_composer(cx);
        handle
            .update(cx, |view, window, cx| {
                begin_composition(view, "换行", window, cx);

                view.on_input_press_enter(false, true, window, cx);

                assert_eq!(inline_status(view), None);
                assert_eq!(view.draft_text(cx), "换行");
                assert!(composition_active(view, window, cx));
            })
            .expect("测试窗口应可更新");
    }

    /// 组合期 Esc：不得被当成取消/提交而误吞，菜单与草稿均保留。
    #[gpui::test]
    fn composition_escape_is_not_swallowed_and_does_not_submit(cx: &mut TestAppContext) {
        let handle = open_composer(cx);
        handle
            .update(cx, |view, window, cx| {
                begin_composition(view, "取消", window, cx);
                view.menu = ComposerMenu::Plus;

                let handled = view.handle_capture_key(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("escape").expect("escape 应可解析"),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );

                assert!(!handled, "组合期 Esc 不应被输入舱吞掉");
                assert_eq!(view.menu, ComposerMenu::Plus, "组合期 Esc 不得关闭菜单");
                assert_eq!(inline_status(view), None);
                assert_eq!(view.draft_text(cx), "取消");
            })
            .expect("测试窗口应可更新");
    }

    fn queued(queue_id: &str) -> QueuedMessageItem {
        QueuedMessageItem {
            queue_id: queue_id.to_owned(),
            session_id: "s1".to_owned(),
            text: format!("任务 {queue_id}"),
            chips: vec![ComposerChip {
                id: format!("chip-{queue_id}"),
                kind: ComposerChipKind::File,
                label: "main.rs".to_owned(),
                path_or_ref: Some("src/main.rs".to_owned()),
                target_agent: None,
                target_model: None,
                target_thinking: None,
            }],
            behavior: ActiveTurnBehavior::Queue,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn submitted_prefix_is_removed_without_losing_later_typing() {
        assert_eq!(strip_submitted_prefix("abc", "abc"), "");
        assert_eq!(strip_submitted_prefix("abc\n继续补充", "abc"), "\n继续补充");
        assert_eq!(
            strip_submitted_prefix("完全改为另一段", "abc"),
            "完全改为另一段"
        );
    }

    #[test]
    fn diff_stat_parser_keeps_files_and_line_counts() {
        let summary = parse_change_summary("3 files +47 -4");
        assert_eq!(summary.files, 3);
        assert_eq!(summary.additions, 47);
        assert_eq!(summary.deletions, 4);
        assert!(parse_change_summary("  ").is_empty());
    }

    #[test]
    fn last_token_range_is_utf8_safe_after_cjk() {
        assert_eq!(last_token_range("请检查 @cod"), Some(10..14));
        assert_eq!(last_token_range("中文 /he"), Some(7..10));
        assert_eq!(last_token_range("   "), None);
    }

    #[test]
    fn autocomplete_replaces_token_without_duplicating_sigils() {
        assert_eq!(
            replace_last_token("请检查 /", &AutocompleteKind::Slash, "/plan"),
            Some("请检查 /plan ".to_owned())
        );
        assert_eq!(
            replace_last_token("交给 @co", &AutocompleteKind::Agent, "codex"),
            Some("交给 @codex ".to_owned())
        );
        assert_eq!(
            replace_last_token(
                "#文",
                &AutocompleteKind::HashUnavailable,
                "文件索引尚未接通"
            ),
            None
        );
    }

    #[test]
    fn autocomplete_selection_clamps_at_both_edges() {
        assert_eq!(move_autocomplete_selection(0, 0, 1), 0);
        assert_eq!(move_autocomplete_selection(0, 1, 1), 0);
        assert_eq!(move_autocomplete_selection(0, 6, -1), 0);
        assert_eq!(move_autocomplete_selection(0, 6, 1), 1);
        assert_eq!(move_autocomplete_selection(5, 6, 1), 5);
        assert_eq!(move_autocomplete_selection(5, 6, -1), 4);
        assert_eq!(move_autocomplete_selection(usize::MAX, 6, 1), 5);
        assert_eq!(move_autocomplete_selection(2, 6, isize::MIN), 0);
        assert_eq!(move_autocomplete_selection(2, 6, isize::MAX), 5);
    }

    #[test]
    fn agent_completion_defaults_to_first_model_and_thinking_then_removes_token() {
        let agents = vec![AgentCapabilityDescriptor {
            agent_id: "codex".to_owned(),
            display_name: "Codex".to_owned(),
            binary_name: "codex".to_owned(),
            installed: true,
            version: Some("1.0".to_owned()),
            supported_models: vec!["gpt-6.2-sol".to_owned()],
            permissions: Vec::new(),
            supports_thinking: true,
            supports_live_steer: true,
        }];
        let models = vec![ModelDescriptor {
            model_id: "gpt-6.2-sol".to_owned(),
            display_name: "GPT-6.2 Sol".to_owned(),
            tier: "frontier".to_owned(),
            note: String::new(),
            context_window_limit: 200_000,
            thinking_options: vec![ThinkingEffort::High, ThinkingEffort::Low],
            native_direct_only_agent: None,
        }];
        let selection =
            default_handoff_selection("codex", &agents, &models).expect("应生成默认移交");
        assert_eq!(selection.target_agent, "codex");
        assert_eq!(selection.target_model, "gpt-6.2-sol");
        assert_eq!(selection.target_thinking, Some(ThinkingEffort::High));
        assert_eq!(remove_last_token("请检查 @co"), "请检查 ");
    }

    #[test]
    fn queue_cancel_rollback_restores_original_index_without_duplicates() {
        let mut queue = vec![queued("q1"), queued("q2"), queued("q3")];
        let removed = queue.remove(1);
        restore_queued_item_at(&mut queue, 1, removed.clone());
        assert_eq!(
            queue
                .iter()
                .map(|item| item.queue_id.as_str())
                .collect::<Vec<_>>(),
            vec!["q1", "q2", "q3"]
        );

        // 服务端事件或重试已把同一 ID 放回时，不得产生重复行。
        queue.push(removed);
        let retry = queued("q3");
        queue.pop();
        restore_queued_item_at(&mut queue, usize::MAX, retry);
        assert_eq!(queue.iter().filter(|item| item.queue_id == "q3").count(), 1);
        assert_eq!(queue.last().map(|item| item.queue_id.as_str()), Some("q3"));
    }

    #[test]
    fn promote_rollback_replaces_the_whole_authoritative_queue() {
        let mut queue = vec![queued("q1"), queued("q2")];
        replace_queue_snapshot(&mut queue, vec![queued("q2")]);
        assert_eq!(
            queue
                .iter()
                .map(|item| item.queue_id.as_str())
                .collect::<Vec<_>>(),
            vec!["q2"]
        );
    }

    #[test]
    fn permission_rollback_only_when_the_requested_level_is_still_current() {
        let mut permission = PermissionState::for_agent(vec![
            PermissionLevel::Ask,
            PermissionLevel::ReadOnly,
            PermissionLevel::AutoEdit,
        ]);
        permission.try_set(PermissionLevel::ReadOnly);
        rollback_permission_if_unchanged(
            &mut permission,
            PermissionLevel::ReadOnly,
            PermissionLevel::Ask,
        );
        assert_eq!(permission.current(), PermissionLevel::Ask);

        // 用户已继续切换到其它档位后，旧请求失败不得覆盖新选择。
        permission.try_set(PermissionLevel::AutoEdit);
        rollback_permission_if_unchanged(
            &mut permission,
            PermissionLevel::Ask,
            PermissionLevel::ReadOnly,
        );
        assert_eq!(permission.current(), PermissionLevel::AutoEdit);
    }

    /// 输入器为 Ctrl+Enter 补发的 `PressEnter(secondary=true)` 不得二次提交。
    #[gpui::test]
    fn secondary_press_enter_is_not_submitted_twice(cx: &mut TestAppContext) {
        let handle = open_composer(cx);
        handle
            .update(cx, |view, window, cx| {
                let editor = view.editor.clone();
                editor.update(cx, |editor, cx| {
                    editor.set_value("去重验证", window, cx);
                });
                view.on_input_press_enter(true, false, window, cx);
                assert_eq!(
                    inline_status(view),
                    None,
                    "Ctrl+Enter 只由捕获层提交一次，输入器事件必须丢弃"
                );
                assert_eq!(view.draft_text(cx), "去重验证");
            })
            .expect("测试窗口应可更新");
    }

    #[gpui::test]
    fn ctrl_enter_is_recognized_as_steer_without_shift_or_alt(cx: &mut TestAppContext) {
        cx.update(|cx| {
            for (chord, enabled) in [
                ("ctrl-enter", !cx.platform_info().is_mac()),
                ("cmd-enter", cx.platform_info().is_mac()),
            ] {
                assert_eq!(
                    ctrl_enter_stroke(&gpui::Keystroke::parse(chord).expect("组合键应可解析"), cx),
                    enabled.then(KeyStroke::ctrl_enter),
                    "{chord} 应映射为热纠偏"
                );
            }
            for chord in [
                "enter",
                "shift-enter",
                "ctrl-shift-enter",
                "alt-enter",
                "ctrl-alt-enter",
            ] {
                assert_eq!(
                    ctrl_enter_stroke(
                        &gpui::Keystroke::parse(chord).expect("测试键位应可解析"),
                        cx
                    ),
                    None,
                    "{chord} 不应被当作 Ctrl+Enter"
                );
            }
        });
    }

    #[test]
    fn alt_enter_is_recognized_only_without_other_modifiers() {
        assert_eq!(
            interrupt_enter_stroke(
                &gpui::Keystroke::parse("alt-enter").expect("Alt+Enter 应可解析")
            ),
            Some(KeyStroke::alt_enter())
        );
        for keystroke in [
            "enter",
            "shift-alt-enter",
            "ctrl-alt-enter",
            "cmd-alt-enter",
        ] {
            assert_eq!(
                interrupt_enter_stroke(
                    &gpui::Keystroke::parse(keystroke).expect("测试键位应可解析")
                ),
                None,
                "{keystroke} 不应走 Alt+Enter 捕获路径"
            );
        }
    }

    #[gpui::test]
    fn ctrl_shift_enter_is_recognized_only_with_primary_and_shift(cx: &mut TestAppContext) {
        cx.update(|cx| {
            for (keystroke, enabled) in [
                ("ctrl-shift-enter", !cx.platform_info().is_mac()),
                ("cmd-shift-enter", cx.platform_info().is_mac()),
            ] {
                assert_eq!(
                    ctrl_shift_enter_stroke(
                        &gpui::Keystroke::parse(keystroke).expect("测试键位应可解析"),
                        cx,
                    ),
                    enabled.then(KeyStroke::ctrl_shift_enter),
                    "{keystroke} 应走 Ctrl/Cmd+Shift+Enter 捕获路径"
                );
            }
            for keystroke in [
                "enter",
                "shift-enter",
                "ctrl-enter",
                "cmd-enter",
                "ctrl-alt-shift-enter",
                "cmd-alt-shift-enter",
            ] {
                assert_eq!(
                    ctrl_shift_enter_stroke(
                        &gpui::Keystroke::parse(keystroke).expect("测试键位应可解析"),
                        cx,
                    ),
                    None,
                    "{keystroke} 不应走 Ctrl/Cmd+Shift+Enter 捕获路径"
                );
            }
        });
    }
}
