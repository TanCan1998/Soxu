//! 可交互输入舱视图（Soxu #307 → #357 Wave D）。
//!
//! 本模块把协议会话、`soxu-ui` 多行输入、草稿、权限、移交、队列与请求反馈组合成一个
//! 可测试的 GPUI 实体。渲染线程只读内存状态；所有写命令都通过 [`ComposerEvent`]
//! 交给壳层发往守护进程。
//!
//! 输入原语边界（与 `soxu_ui::text_input` 分工，禁止出现第三套编辑状态）：
//! - 本模块的 `TextEditor`/`TextEditorState` **只承载多行文档输入**；
//! - [`soxu_ui::text_input::TextField`] 仍是单行输入的唯一原语；
//! - 两者都只产出文本与事件，壳层仍由 `WorkbenchState` / `ActionBus` 归约。
//!
//! IME 组合护栏：组合期（`marked_text_range().is_some()`）`Enter`/`Shift+Enter` 一律
//! 不提交，`Esc` 不被输入舱吞掉。
//!
//! 子模块分工：`session`（同步与开关）、`keys`（按键裁决）、`render`（落图）、
//! `controls` / `controls_right` / `chips` / `queue`（分区控件）、`overlays` /
//! `overlay_rows` / `panels` / `menus`（浮层）与 `support`（纯函数支撑）。

mod chips;
mod controls;
mod controls_right;
mod footer;
mod keys;
mod menus;
mod overlay_rows;
mod overlays;
mod panels;
mod queue;
mod render;
mod session;
mod support;

#[cfg(test)]
mod tests;

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, KeyBinding, Task, Window, actions,
};
use soxu_protocol::{
    ActiveTurnBehavior, AgentCapabilityDescriptor, ComposerChip, DraftSnapshot, HandoffSelection,
    ModelDescriptor, PermissionLevel, QueuedMessageItem, SessionTarget, ThinkingEffort,
    TurnLifecycleState,
};
use soxu_ui::text_editor::{TextEditorEvent, TextEditorState};

use super::draft::DraftDebounce;
use super::picker::LostControlsHint;
use super::state::ComposerState;
use super::{
    Autocomplete, ChipSet, ComposerGeometry, PermissionState, autocomplete as autocomplete_model,
};
use crate::i18n::LocalizedStr;

/// 输入舱补全键位上下文（父级作用域必须包住编辑器 `Input`）。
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
        handoff_scope: Option<soxu_protocol::HandoffScopeOptions>,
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
    /// 权限/代理/模型/思考切换（壳层用 `SwitchSessionCapabilities` 落地，失败回滚）。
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
    /// 草稿落盘（`250ms` 防抖，静默成功、失败可追踪）。
    SaveDraft(DraftSnapshot),
    /// 变更药丸：切右栏 Diff 并聚焦。
    FocusDiff,
    /// 明确不可用或需要用户处理的内联提示。
    Notice { message: LocalizedStr },
    /// 断线时无法发送的操作，连接提示仍由连接状态派生。
    OfflineNotice { message: LocalizedStr },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComposerMenu {
    None,
    Plus,
    Permission,
    Handoff,
    Stats,
    Picker,
}

impl ComposerMenu {
    pub(crate) const PLUS_TRIGGER: &'static str = "composer-plus";
    pub(crate) const PERMISSION_TRIGGER: &'static str = "composer-permission";
    pub(crate) const HANDOFF_TRIGGER: &'static str = "composer-handoff";
    pub(crate) const STATS_TRIGGER: &'static str = "composer-stats";
    pub(crate) const PICKER_TRIGGER: &'static str = "composer-picker";

    pub(crate) const fn trigger_control_id(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Plus => Some(Self::PLUS_TRIGGER),
            Self::Permission => Some(Self::PERMISSION_TRIGGER),
            Self::Handoff => Some(Self::HANDOFF_TRIGGER),
            Self::Stats => Some(Self::STATS_TRIGGER),
            Self::Picker => Some(Self::PICKER_TRIGGER),
        }
    }
}

/// 单会话输入舱状态。
pub(crate) struct SessionComposer {
    pub(crate) state: ComposerState,
    pub(crate) target: Option<SessionTarget>,
    pub(crate) agent_id: String,
    pub(crate) model_id: String,
    pub(crate) thinking: Option<ThinkingEffort>,
    pub(crate) behavior: ActiveTurnBehavior,
    pub(crate) queue: Vec<QueuedMessageItem>,
    pub(crate) workspace_label: String,
    pub(crate) lifecycle: TurnLifecycleState,
    pub(crate) queue_seen: bool,
}

impl Default for SessionComposer {
    fn default() -> Self {
        Self {
            state: ComposerState::placeholder(),
            target: None,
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
pub(crate) struct CacheSlot {
    shell: gpui::EntityId,
    height: Rc<Cell<gpui::Pixels>>,
    bounds: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
}

/// 输入舱 GPUI 实体。
pub struct ComposerView {
    editor: Entity<TextEditorState>,
    pub(crate) sessions: BTreeMap<String, SessionComposer>,
    pub(crate) active_session: Option<String>,
    pub(crate) sessionless_draft: String,
    pub(crate) sessionless_chips: ChipSet,
    pub(crate) allow_quick_chat_submit: bool,
    pub(crate) agents: Vec<AgentCapabilityDescriptor>,
    pub(crate) models: Vec<ModelDescriptor>,
    pub(crate) menu: ComposerMenu,
    pub(crate) autocomplete: Option<Autocomplete>,
    pub(crate) connected: bool,
    pub(crate) switch_pending: BTreeSet<String>,
    pub(crate) inline_status: Option<(bool, String)>,
    /// 内联状态的显式结构化来源；`None` 表示原始/外部文本。
    pub(crate) inline_status_source: Option<crate::i18n::LocalizedSource>,
    pub(crate) control_focuses: BTreeMap<String, FocusHandle>,
    cache_slot: Option<CacheSlot>,
    panel_geometry: Option<ComposerGeometry>,
    lost_controls: Option<LostControlsHint>,
    lost_controls_task: Option<Task<()>>,
    lost_controls_generation: u64,
    pub(crate) stats_more: bool,
    pub(crate) draft: DraftDebounce,
    pub(crate) draft_task: Option<Task<()>>,
    overlay_phase: Option<(&'static str, std::time::Instant)>,
}

impl EventEmitter<ComposerEvent> for ComposerView {}

impl ComposerView {
    /// 创建多行输入与事件订阅。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            // 占位文案由渲染层按当前语言叠加，语言切换无需重建编辑器状态。
            TextEditorState::new(window, cx).auto_grow(1, 9)
        });
        cx.subscribe_in(
            &editor,
            window,
            |this, editor, event: &TextEditorEvent, window, cx| match event {
                TextEditorEvent::Change => {
                    let text = editor.read(cx).value().to_string();
                    this.on_text_changed(text, window, cx);
                }
                TextEditorEvent::PressEnter { secondary, shift } => {
                    this.on_input_press_enter(*secondary, *shift, window, cx);
                }
                TextEditorEvent::Focus | TextEditorEvent::Blur => cx.notify(),
            },
        )
        .detach();
        // 全局主题（含 340ms 过渡帧）变化时通知输入舱重绘，避免缓存卡住旧主题色。
        cx.observe_global::<soxu_ui::ThemeState>(|_, cx| cx.notify())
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
            inline_status_source: None,
            control_focuses: BTreeMap::new(),
            cache_slot: None,
            panel_geometry: None,
            lost_controls: None,
            lost_controls_task: None,
            lost_controls_generation: 0,
            stats_more: false,
            draft: DraftDebounce::new(),
            draft_task: None,
            overlay_phase: None,
        }
    }

    /// 绑定壳层的缓存占位；真实高度在预绘制阶段测得。
    pub(crate) fn with_cache_slot(mut self, shell: gpui::EntityId) -> Self {
        self.cache_slot = Some(CacheSlot {
            shell,
            height: Rc::new(Cell::new(gpui::px(super::spec::EDITOR_MAX_HEIGHT_PX / 2.0))),
            bounds: Rc::new(Cell::new(None)),
        });
        self
    }

    /// 写入带结构化来源的内联状态（切换语言时按当前语言重渲染）。
    pub(crate) fn set_inline_status_source(
        &mut self,
        ok: bool,
        source: crate::i18n::LocalizedSource,
        cx: &mut Context<Self>,
    ) {
        let text = source.render();
        self.inline_status = Some((ok, text));
        self.inline_status_source = Some(source);
        cx.notify();
    }

    /// 写入原始内联状态（外部/用户文本，不随语言切换重渲染）。
    pub(crate) fn set_inline_status_raw(&mut self, ok: bool, message: impl Into<String>) {
        self.inline_status = Some((ok, message.into()));
        self.inline_status_source = None;
    }

    /// 清空内联状态及来源。
    pub(crate) fn clear_inline_status(&mut self) {
        self.inline_status = None;
        self.inline_status_source = None;
    }

    /// 语言切换后就地重渲染输入舱已存储的提示文案（不重建编辑器/草稿/焦点）。
    pub(crate) fn relocalize(&mut self, cx: &mut Context<Self>) {
        if let Some(source) = &self.inline_status_source
            && let Some((_, message)) = &mut self.inline_status
        {
            *message = source.render();
        }
        if let Some(hint) = &mut self.lost_controls {
            hint.relocalize();
        }
        cx.notify();
    }

    pub(crate) fn cached_height(&self) -> gpui::Pixels {
        self.cache_slot.as_ref().map_or_else(
            || gpui::px(super::spec::EDITOR_MAX_HEIGHT_PX / 2.0),
            |slot| slot.height.get(),
        )
    }

    pub(crate) fn cache_slot_ref(&self) -> Option<CacheSlot> {
        self.cache_slot.clone()
    }

    pub(crate) fn sync_geometry(&mut self, geometry: ComposerGeometry, cx: &mut Context<Self>) {
        if self.panel_geometry != Some(geometry) {
            self.panel_geometry = Some(geometry);
            cx.notify();
        }
    }

    pub(crate) fn panel_geometry(&self) -> Option<ComposerGeometry> {
        self.panel_geometry
    }

    pub(crate) fn default_geometry(&self, width: f32) -> ComposerGeometry {
        let plan = crate::layout::LayoutPlan::for_width(width);
        ComposerGeometry::for_default_panels(width, &plan)
    }

    /// 壳层连接状态（断线时禁用写动作并显示原因）。
    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        if self.connected != connected {
            self.connected = connected;
            cx.notify();
        }
    }

    pub(crate) fn connected(&self) -> bool {
        self.connected
    }

    pub(crate) fn switch_pending(&self) -> bool {
        self.active_session
            .as_ref()
            .is_some_and(|id| self.switch_pending.contains(id))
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

    pub(crate) fn editor(&self) -> &Entity<TextEditorState> {
        &self.editor
    }

    pub(crate) fn editor_entity(&self) -> Entity<TextEditorState> {
        self.editor.clone()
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

    /// 追加一段引用文本（Wave C 选区引用入口）：以引用块形式插入草稿末尾。
    pub fn append_quote(&mut self, quoted: &str, window: &mut Window, cx: &mut Context<Self>) {
        let trimmed = quoted.trim();
        if trimmed.is_empty() {
            return;
        }
        let current = self.editor.read(cx).value().to_string();
        let mut next = current;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        for line in trimmed.lines() {
            next.push_str("> ");
            next.push_str(line);
            next.push('\n');
        }
        self.editor.update(cx, |editor, cx| {
            editor.set_value(next.clone(), window, cx);
        });
        if let Some(session) = self.current_session_mut() {
            session.state.set_draft(next.clone());
        } else {
            self.sessionless_draft = next.clone();
        }
        self.autocomplete = autocomplete_model::compute(&next, &self.agents);
        self.clear_inline_status();
        self.note_draft_changed(window, cx);
        cx.notify();
    }

    /// 切换活动会话并把上一会话草稿保存到内存（禁止同步 `fs::stat`）。
    pub fn set_active_session(
        &mut self,
        session_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_session.as_deref() == session_id {
            return;
        }
        self.flush_pending_draft(cx);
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
        self.clear_lost_controls();
        self.draft.cancel();
        cx.notify();
    }

    fn on_text_changed(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.current_session_mut() {
            session.state.set_draft(value.clone());
        } else {
            self.sessionless_draft = value.clone();
        }
        self.autocomplete = autocomplete_model::compute(&value, &self.agents);
        self.clear_inline_status();
        self.note_draft_changed(window, cx);
        cx.notify();
    }
}
