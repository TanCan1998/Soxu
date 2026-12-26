//! 时间线视图（GPUI 渲染层）：虚拟滚动对话流 + 结构化卡片行 + 20px 轮次导航轨。
//!
//! 渲染线程零阻塞铁律：`render` 只读内存快照（[`TimelineSnapshot`]），
//! 无文件系统、SQLite、Git 或子进程调用；行高度量与轮次偏移在快照构建时算好，
//! 每帧只做 `O(log n)` 的可视区间查询（[`crate::timeline::window`]）。
//!
//! 交互全部落在纯逻辑层并有单测覆盖：滚动（[`TimelineView::scroll_by`]）、
//! 轮次跳转（[`TimelineView::jump_to_turn`]）、行展开（[`TimelineView::toggle_row`]）、
//! 合批提交（[`TimelineView::commit_due`]）。视图层只负责把状态画出来。
//!
//! Wave C 拆解：本目录按职责分为
//! [`widgets`]（控件原语）、[`scroll`]（滚动面）、[`hover`]（悬停预览几何）、
//! [`rows`]（行分派）、[`tool_card`]（Oryn 工具卡）、[`approval_card`]、
//! [`ask_card`]、[`checkpoint_row`]、[`live_steps`]、[`artifact_card`]、
//! [`quote_popover`]（选区引用浮层）与 [`render`]（帧装配）。
//! 每个渲染文件均低于 500 行软上限。

mod approval_card;
mod artifact_card;
mod ask_card;
mod checkpoint_row;
mod focus_guard;
mod hover;
mod list_sync;
mod live_steps;
mod quote_popover;
mod render;
mod rows;
mod scroll;
mod state;
mod tool_card;
mod widgets;

#[cfg(test)]
mod tests;

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
    time::Instant,
};

use gpui::{AppContext, Context, Entity, EventEmitter, FocusHandle, Render, Window};
use soxu_protocol::{ApprovalResolutionKind, PendingUserInputAnswerItem};
use soxu_ui::components::CollapsibleState;
use soxu_ui::scrollbar::ScrollbarState;
use soxu_ui::text_input::TextField;

use crate::timeline::cadence::StreamCadence;
use crate::timeline::focus_scope::CardFocusScope;
use crate::timeline::model::{
    RowId, TURN_GAP_PX, TimelineRow, TimelineSnapshot, estimate_height_px,
};
use crate::timeline::window;

pub use self::quote_popover::QuotePopoverState;

/// 时间线卡片对壳层发出的写命令或只读动作。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineEvent {
    /// 审批决议（壳层复核高危与空指引后发送 RPC）。
    ResolveApproval {
        approval_id: String,
        action: ApprovalResolutionKind,
        guidance_note: Option<String>,
    },
    /// 结构化提问答案（壳层补充 `submitted_at` 并发送 RPC）。
    SubmitAsk {
        request_id: String,
        answers: Vec<PendingUserInputAnswerItem>,
    },
    /// 检查点只预览，不执行写操作。
    PreviewCheckpoint { checkpoint_id: String },
    /// 复制工具卡的摘要/输出。
    CopyToolText { text: String },
    /// 选区引用：壳层把引用芯片注入输入舱（Wave C）。
    QuoteSelection { text: String },
}

#[derive(Clone, Debug, Default)]
pub(super) struct ApprovalUiState {
    pub(super) guidance_open: bool,
    pub(super) pending: bool,
    pub(super) pending_action: Option<ApprovalResolutionKind>,
    pub(super) error: Option<String>,
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub(super) error_source: Option<crate::i18n::LocalizedSource>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct AskUiState {
    pub(super) current: usize,
    pub(super) selections: BTreeMap<String, BTreeSet<String>>,
    pub(super) pending: bool,
    pub(super) error: Option<String>,
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub(super) error_source: Option<crate::i18n::LocalizedSource>,
}

/// 首帧布局前的保守高度估算。
///
/// 输入舱的实际高度会随草稿、队列、状态提示和移交开关变化，只能通过
/// [`soxu_ui::measure::PrepaintMeasure`] 测量。这里仅用于首帧，且主动
/// 扣除 Tab 条和默认输入舱，避免在实测值到达前高估虚拟视口。
pub(super) fn fallback_viewport_height(window_height: f32) -> f32 {
    (window_height
        - crate::theme::tokens::sizing::TITLEBAR_HEIGHT_PX
        - crate::theme::tokens::sizing::STATUSBAR_HEIGHT_PX
        - crate::theme::tokens::sizing::TABBAR_HEIGHT_PX
        - 112.0)
        .max(0.0)
}

pub(super) const VIEWPORT_HEIGHT_EPSILON_PX: f32 = 0.5;

/// 当前视图展开态下的行高度量与轮次顶部偏移。
pub(super) fn layout_for(
    snapshot: &TimelineSnapshot,
    expanded: &HashMap<RowId, bool>,
) -> (window::RowMetrics, Vec<f32>) {
    let rows = snapshot.rows();
    let metrics = window::RowMetrics::from_heights(
        rows.iter()
            .enumerate()
            .map(|(index, row)| {
                estimate_height_px(
                    row.kind,
                    expanded.get(&row.id).copied().unwrap_or(row.expanded),
                    row.body_lines,
                ) + if index + 1 < rows.len() {
                    TURN_GAP_PX
                } else {
                    0.0
                }
            })
            .collect(),
    );
    let turn_tops = snapshot
        .turns()
        .iter()
        .map(|turn| metrics.top_of(turn.first_row))
        .collect();
    (metrics, turn_tops)
}

pub use focus_guard::TimelineFocusGuard;

/// 主对话画布时间线视图。
///
/// 由 `shell` 以 `cx.new` 创建并挂载；M5-B 共享 `shell.rs` 时只需换挂载点，不需要
/// 触碰本模块内部状态。
pub struct TimelineView {
    /// 渲染就绪的对话流快照。
    snapshot: TimelineSnapshot,
    /// 流式合批节拍器（`<= 8.3Hz`）。
    cadence: StreamCadence,
    /// `gpui::list` 虚拟化状态（真实逐项测量与滚动）。
    list_state: gpui::ListState,
    /// 程序化滚动后待推送给 `ListState` 的脏标记。
    list_sync_pending: bool,
    /// `ListState` 是否已完成首帧布局（未布局时不得收养其滚动值）。
    list_ready: bool,
    /// 滚动偏移（px）。
    scroll_offset: f32,
    scrollbar: Rc<ScrollbarState>,
    scroll_request: Rc<Cell<Option<gpui::Pixels>>>,
    /// 最近一次渲染时的中栏可用高度（px）。
    viewport_height: f32,
    /// 时间线容器实测高度；首帧尚未测量时为 `None`。
    measured_viewport_height: Option<f32>,
    /// 时间线容器实测宽度；悬停浮窗必须相对真实画布定位，不能用窗口总宽。
    measured_viewport_width: Option<f32>,
    /// 逐行展开态（只存与快照默认值不同的行）。
    expanded: HashMap<RowId, bool>,
    /// 当前视图展开态下的行高度量（只在快照或展开态变化时重算）。
    metrics: window::RowMetrics,
    /// 当前视图展开态下的轮次顶部偏移。
    turn_tops: Vec<f32>,
    /// 导航轨悬停轮次。
    hovered_turn: Option<usize>,
    /// 当前可视活跃轮次。
    active_turn: Option<usize>,
    /// 导航轨焦点作用域（卡片内焦点不逃逸）。
    rail_focus: CardFocusScope,
    /// 审批卡临时交互态（按 `approval_id`，协议事件到达后以审计行为准）。
    approval_ui: BTreeMap<String, ApprovalUiState>,
    /// 壳层同步的权威焦点上下文（默认允许，独立测试/预览无壳层时等价于普通场景）。
    focus_guard: TimelineFocusGuard,
    /// 高危审批卡是否已真正完成默认聚焦（仅在 `is_focused` 成立后写入）。
    approval_focus_attempted: BTreeSet<String>,
    /// 正在等待布局后取焦的高危审批卡（防止同卡重复调度帧回调）。
    approval_focus_pending: BTreeSet<String>,
    /// 结构化提问的当前题与选择态（按 `request_id`）。
    ask_ui: BTreeMap<String, AskUiState>,
    /// 卡片内真实单行输入（指导意见 / 自定义补充）。
    text_fields: BTreeMap<String, Entity<TextField>>,
    /// 动态按钮/标题的稳定焦点句柄。
    card_focuses: BTreeMap<String, FocusHandle>,
    /// 工具卡折叠动效状态（`Collapsible` 的跨帧状态）。
    collapsibles: BTreeMap<RowId, Entity<CollapsibleState>>,
    /// 审批/提问卡消解坍缩的起始时刻（`200ms` `ease_in_out`）。
    collapse_started: BTreeMap<String, Instant>,
    /// 选区引用浮层状态（当前选区文本 + 锚点）。
    quote: QuotePopoverState,
    /// `LiveSteps` 是否展开（默认折叠单行）。
    live_steps_expanded: bool,
}

impl TimelineView {
    /// 审批/提问卡消解坍缩进度（`200ms` 缓动）。
    ///
    /// 起始时刻只在首次观测到已消解状态时写入一次；后续帧只读该起点，直到
    /// 进度到 `1.0` 后不再请求动画帧，保证远端消解与静置状态都不会持续重绘。
    pub(super) fn collapse_progress_for(&mut self, key: &str, reduce_motion: bool) -> f32 {
        if reduce_motion {
            return 1.0;
        }
        let started = *self
            .collapse_started
            .entry(key.to_owned())
            .or_insert_with(Instant::now);
        crate::timeline::gate::collapse_progress(started.elapsed().as_millis() as u64)
    }
}

impl EventEmitter<TimelineEvent> for TimelineView {}

/// 时间线渲染消费的排版签名字段；未消费字段（如 `ui_size_px`）不参与比较。
#[derive(PartialEq)]
struct RenderedTypography {
    ui_family: gpui::SharedString,
    code_family: gpui::SharedString,
    ui_line_height: f32,
    code_size_px: f32,
    tab_size: u8,
    code_word_wrap: bool,
    show_line_numbers: bool,
    code_ligatures: bool,
}

fn rendered_typography(cx: &gpui::App) -> RenderedTypography {
    let typography = soxu_ui::theme::typography::current(cx);
    let code_family = typography.effective_code_family();
    RenderedTypography {
        ui_family: typography.ui_family,
        code_family,
        ui_line_height: typography.ui_line_height,
        code_size_px: typography.code_size_px,
        tab_size: typography.tab_size,
        code_word_wrap: typography.code_word_wrap,
        show_line_numbers: typography.show_line_numbers,
        code_ligatures: typography.code_ligatures,
    }
}

/// 工具卡伪命令行/输出预览与审批命令块共用的已解析代码字体族、字号及连字。
fn resolved_code(cx: &gpui::App) -> (gpui::SharedString, f32, gpui::FontFeatures) {
    let typography = soxu_ui::theme::typography::current(cx);
    (
        typography.effective_code_family(),
        typography.code_size_px,
        typography.code_font_features(),
    )
}

impl TimelineView {
    /// 创建空时间线视图（壳层挂载用）。
    pub fn new(cx: &mut Context<Self>) -> Self {
        let snapshot = cx
            .try_global::<crate::preview::PreviewTimeline>()
            .map(|preview| preview.0.clone())
            .unwrap_or_default();
        let expanded = HashMap::new();
        let (metrics, turn_tops) = layout_for(&snapshot, &expanded);
        let snapshot_rows_len = snapshot.rows().len();
        cx.observe_global::<crate::theme::theme_state::ThemeState>(|_, cx| cx.notify())
            .detach();
        // Markdown 正文/行内代码/代码块与工具卡、审批卡都读取这些排版字段；
        // 只有消费字段真的变化才使缓存的时间线重绘。
        let mut signature = rendered_typography(cx);
        cx.observe_global::<soxu_ui::TypographyConfig>(move |_, cx| {
            let next = rendered_typography(cx);
            if next != signature {
                signature = next;
                cx.notify();
            }
        })
        .detach();
        Self {
            snapshot,
            cadence: StreamCadence::new(),
            list_state: gpui::ListState::new(
                snapshot_rows_len,
                gpui::ListAlignment::Top,
                gpui::px(crate::timeline::geometry::LIST_OVERDRAW_PX),
            ),
            list_sync_pending: false,
            list_ready: false,
            scroll_offset: 0.0,
            scrollbar: ScrollbarState::new(),
            scroll_request: Rc::default(),
            viewport_height: 0.0,
            measured_viewport_height: None,
            measured_viewport_width: None,
            expanded,
            metrics,
            turn_tops,
            hovered_turn: None,
            active_turn: None,
            rail_focus: CardFocusScope::composer_level(0),
            approval_ui: BTreeMap::new(),
            focus_guard: TimelineFocusGuard::default(),
            approval_focus_attempted: BTreeSet::new(),
            approval_focus_pending: BTreeSet::new(),
            ask_ui: BTreeMap::new(),
            text_fields: BTreeMap::new(),
            card_focuses: BTreeMap::new(),
            collapsibles: BTreeMap::new(),
            collapse_started: BTreeMap::new(),
            quote: QuotePopoverState::default(),
            live_steps_expanded: false,
        }
    }

    /// 当前快照（只读）。
    pub fn snapshot(&self) -> &TimelineSnapshot {
        &self.snapshot
    }

    /// 当前滚动偏移（px）。
    pub fn scroll_offset(&self) -> f32 {
        self.scroll_offset
    }

    /// 最近一次渲染记录的中栏可用高度（px）。
    pub fn viewport_height(&self) -> f32 {
        self.viewport_height
    }

    /// 当前可视活跃轮次下标。
    pub fn active_turn(&self) -> Option<usize> {
        self.active_turn
    }

    /// 合批节拍器（只读）。
    pub fn cadence(&self) -> &StreamCadence {
        &self.cadence
    }

    /// 选区引用浮层状态（只读）。
    pub fn quote(&self) -> &QuotePopoverState {
        &self.quote
    }

    /// `LiveSteps` 是否展开。
    pub fn live_steps_expanded(&self) -> bool {
        self.live_steps_expanded
    }

    /// 审批请求结束：失败时保留选择与可执行错误；成功时解除 loading 并启动消解坍缩。
    pub fn approval_settled(
        &mut self,
        approval_id: &str,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let state = self.approval_ui.entry(approval_id.to_owned()).or_default();
        state.pending = false;
        state.pending_action = None;
        state.error = error;
        state.error_source = None;
        if state.error.is_none() {
            self.collapse_started
                .entry(approval_id.to_owned())
                .or_insert_with(Instant::now);
        }
        cx.notify();
    }

    /// 结构化提问请求结束：失败保留已选答案，等待用户修正后重试。
    pub fn ask_settled(&mut self, request_id: &str, error: Option<String>, cx: &mut Context<Self>) {
        let state = self.ask_ui.entry(request_id.to_owned()).or_default();
        state.pending = false;
        state.error = error;
        state.error_source = None;
        if state.error.is_none() {
            self.collapse_started
                .entry(request_id.to_owned())
                .or_insert_with(Instant::now);
        }
        cx.notify();
    }

    /// 审批请求失败（结构化 UI 来源）。
    pub fn approval_settled_source(
        &mut self,
        approval_id: &str,
        source: Option<crate::i18n::LocalizedSource>,
        cx: &mut Context<Self>,
    ) {
        let state = self.approval_ui.entry(approval_id.to_owned()).or_default();
        state.pending = false;
        state.pending_action = None;
        state.error = source.as_ref().map(crate::i18n::LocalizedSource::render);
        state.error_source = source;
        if state.error.is_none() {
            self.collapse_started
                .entry(approval_id.to_owned())
                .or_insert_with(Instant::now);
        }
        cx.notify();
    }

    /// 结构化提问请求失败（结构化 UI 来源）。
    pub fn ask_settled_source(
        &mut self,
        request_id: &str,
        source: Option<crate::i18n::LocalizedSource>,
        cx: &mut Context<Self>,
    ) {
        let state = self.ask_ui.entry(request_id.to_owned()).or_default();
        state.pending = false;
        state.error = source.as_ref().map(crate::i18n::LocalizedSource::render);
        state.error_source = source;
        if state.error.is_none() {
            self.collapse_started
                .entry(request_id.to_owned())
                .or_insert_with(Instant::now);
        }
        cx.notify();
    }

    pub(super) fn focus_for(&mut self, key: &str, cx: &mut Context<Self>) -> FocusHandle {
        if let Some(handle) = self.card_focuses.get(key) {
            return handle.clone();
        }
        let handle = cx.focus_handle();
        self.card_focuses.insert(key.to_owned(), handle.clone());
        handle
    }

    pub(super) fn text_field_for(
        &mut self,
        key: &str,
        _placeholder: impl Into<gpui::SharedString>,
        cx: &mut Context<Self>,
    ) -> Entity<TextField> {
        if let Some(field) = self.text_fields.get(key) {
            return field.clone();
        }
        // 占位文案由渲染层按当前语言叠加，避免语言切换时重建实体丢失编辑态。
        let field = cx.new(|cx| TextField::new("", cx));
        self.text_fields.insert(key.to_owned(), field.clone());
        field
    }

    #[cfg(test)]
    pub(crate) fn text_field_for_test(
        &mut self,
        key: &str,
        placeholder: impl Into<gpui::SharedString>,
        cx: &mut Context<Self>,
    ) -> Entity<TextField> {
        self.text_field_for(key, placeholder, cx)
    }

    /// 语言切换后就地重渲染卡片内已存储的错误文案与卡片输入占位（保留输入文本/焦点）。
    pub fn relocalize(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        for state in self.approval_ui.values_mut() {
            if let (Some(source), Some(error)) = (&state.error_source, &mut state.error) {
                *error = source.render();
            }
        }
        for state in self.ask_ui.values_mut() {
            if let (Some(source), Some(error)) = (&state.error_source, &mut state.error) {
                *error = source.render();
            }
        }
        cx.notify();
    }

    /// 取（必要时创建）某行的折叠动效状态。
    pub(super) fn collapsible_for(
        &mut self,
        row_id: RowId,
        _open: bool,
        cx: &mut Context<Self>,
    ) -> Entity<CollapsibleState> {
        if let Some(state) = self.collapsibles.get(&row_id) {
            return state.clone();
        }
        let state = cx.new(|_| CollapsibleState::default());
        self.collapsibles.insert(row_id, state.clone());
        state
    }

    /// 设置某行的展开态（`Collapsible` 回调入口，幂等）。
    pub(super) fn set_row_expanded(&mut self, id: RowId, open: bool, cx: &mut Context<Self>) {
        if self.expanded.get(&id).copied().unwrap_or(false) != open {
            self.toggle_row(id);
            cx.notify();
        }
    }

    pub(super) fn ask_selection(
        &mut self,
        request_id: &str,
        question_id: &str,
        option_id: &str,
        multi_select: bool,
    ) {
        let state = self.ask_ui.entry(request_id.to_owned()).or_default();
        let selected = state.selections.entry(question_id.to_owned()).or_default();
        if multi_select {
            if !selected.remove(option_id) {
                selected.insert(option_id.to_owned());
            }
        } else {
            let already = selected.contains(option_id);
            selected.clear();
            if !already {
                selected.insert(option_id.to_owned());
            }
        }
    }

    /// 某行当前是否展开（行自身默认值 + 视图覆盖）。
    pub fn is_row_expanded(&self, row: &TimelineRow) -> bool {
        self.expanded.get(&row.id).copied().unwrap_or(row.expanded)
    }

    /// 设置导航轨悬停轮次。
    pub fn set_hovered_turn(&mut self, index: Option<usize>) {
        self.hovered_turn = index;
    }

    /// 导航轨焦点作用域（只读）。
    pub fn rail_focus(&self) -> &CardFocusScope {
        &self.rail_focus
    }

    /// 点击导航轨第 `index` 条刻度：跳转并重绘。返回是否发生跳转。
    pub fn on_rail_tick_clicked(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.jump_to_turn(index) {
            self.hovered_turn = Some(index);
            cx.notify();
            return true;
        }
        false
    }

    /// 切换 `LiveSteps` 展开态并重绘。
    pub(super) fn toggle_live_steps(&mut self, cx: &mut Context<Self>) {
        self.live_steps_expanded = !self.live_steps_expanded;
        cx.notify();
    }

    /// 记录选区引用（浮层打开）并重绘。
    pub(super) fn set_quote_selection(
        &mut self,
        text: String,
        anchor: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        self.quote.set(text, anchor);
        cx.notify();
    }

    /// 关闭选区浮层。
    pub(super) fn clear_quote(&mut self, cx: &mut Context<Self>) {
        if self.quote.is_open() {
            self.quote.clear();
            cx.notify();
        }
    }
}

#[cfg(test)]
type AssistantLayout = (
    gpui::Point<gpui::Pixels>,
    gpui::Bounds<gpui::Pixels>,
    gpui::Bounds<gpui::Pixels>,
);

#[cfg(test)]
thread_local! {
    static ASSISTANT_LAYOUTS: std::cell::RefCell<BTreeMap<RowId, AssistantLayout>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

#[cfg(test)]
pub(crate) fn assistant_layout(row_id: RowId) -> Option<AssistantLayout> {
    ASSISTANT_LAYOUTS.with_borrow(|rows| rows.get(&row_id).copied())
}

#[cfg(test)]
pub(super) const CARD_FONT_SURFACE_TOOL_PSEUDO: &str = "tool-pseudo";
#[cfg(test)]
pub(super) const CARD_FONT_SURFACE_TOOL_PREVIEW: &str = "tool-preview";
#[cfg(test)]
pub(super) const CARD_FONT_SURFACE_APPROVAL_COMMAND: &str = "approval-command";

#[cfg(test)]
thread_local! {
    /// 测试辅助：记录工具卡/审批卡各代码表面在真实渲染路径里实际采用的字体族与字号。
    static CARD_CODE_FAMILIES: std::cell::RefCell<BTreeMap<(gpui::EntityId, RowId, &'static str), String>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
    static CARD_CODE_SIZES: std::cell::RefCell<BTreeMap<(gpui::EntityId, RowId, &'static str), f32>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
    static CARD_CODE_FEATURES: std::cell::RefCell<BTreeMap<(gpui::EntityId, RowId, &'static str), gpui::FontFeatures>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

#[cfg(test)]
fn card_code_features_probe(
    view: gpui::EntityId,
    row_id: RowId,
    surface: &'static str,
) -> impl gpui::IntoElement {
    soxu_ui::measure::PrepaintMeasure::new(move |_, window, _| {
        CARD_CODE_FEATURES.with_borrow_mut(|features| {
            features.insert((view, row_id, surface), window.text_style().font_features);
        });
    })
}

#[cfg(test)]
pub(super) fn record_card_code_family(
    view: gpui::EntityId,
    row_id: RowId,
    surface: &'static str,
    family: &gpui::SharedString,
    size_px: f32,
) {
    CARD_CODE_FAMILIES.with_borrow_mut(|families| {
        families.insert((view, row_id, surface), family.to_string());
    });
    CARD_CODE_SIZES.with_borrow_mut(|sizes| {
        sizes.insert((view, row_id, surface), size_px);
    });
}

#[cfg(test)]
pub(crate) fn rendered_card_code_family(
    view: gpui::EntityId,
    row_id: RowId,
    surface: &'static str,
) -> Option<String> {
    CARD_CODE_FAMILIES.with_borrow(|families| families.get(&(view, row_id, surface)).cloned())
}

#[cfg(test)]
pub(crate) fn rendered_card_code_size(
    view: gpui::EntityId,
    row_id: RowId,
    surface: &'static str,
) -> Option<f32> {
    CARD_CODE_SIZES.with_borrow(|sizes| sizes.get(&(view, row_id, surface)).copied())
}

#[cfg(test)]
pub(crate) fn clear_card_code_families() {
    CARD_CODE_FAMILIES.with_borrow_mut(BTreeMap::clear);
    CARD_CODE_SIZES.with_borrow_mut(BTreeMap::clear);
    CARD_CODE_FEATURES.with_borrow_mut(BTreeMap::clear);
}

impl Render for TimelineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        self.render_frame(window, cx)
    }
}
