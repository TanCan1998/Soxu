//! 时间线视图（GPUI 渲染层）：虚拟滚动对话流 + 结构化卡片行 + 20px 轮次导航轨。
//!
//! 渲染线程零阻塞铁律：`render` 只读内存快照（[`TimelineSnapshot`]），
//! 无文件系统、SQLite、Git 或子进程调用；行高度量与轮次偏移在快照构建时算好，
//! 每帧只做 `O(log n)` 的可视区间查询（[`crate::timeline::window`]）。
//!
//! 交互全部落在纯逻辑层并有单测覆盖：滚动（[`TimelineView::scroll_by`]）、
//! 轮次跳转（[`TimelineView::jump_to_turn`]）、行展开（[`TimelineView::toggle_row`]）、
//! 合批提交（[`TimelineView::commit_due`]）。视图层只负责把状态画出来。

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use gpui::prelude::*;
use gpui::{
    AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Hsla, KeyDownEvent, Render,
    ScrollDelta, ScrollEvent, SharedString, Window, div, px,
};
use soxu_protocol::{ApprovalResolutionKind, PendingUserInputAnswerItem, ToolCallStatus};
use soxu_ui::{
    a11y::A11yExt,
    components::{CodeRole, CodeSpan, CodeView},
    keynav::ActivationExt,
    measure::PrepaintMeasure,
    scrollbar::{self, ScrollArea, Scrollable, ScrollbarState},
};

use crate::composer::hsla_transparent;
use crate::layout::WorkbenchGeometry;
use crate::theme::gpui_colors::{self, Palette};
use crate::theme::theme_state;
use crate::theme::tokens::{radius, sizing, spacing};
use crate::timeline::cadence::{DeltaKind, StreamCadence};
use crate::timeline::focus_scope::CardFocusScope;
use crate::timeline::model::{
    BODY_LINE_HEIGHT_PX, LIVE_STEPS_HEIGHT_PX, RowId, RowTone, TURN_GAP_PX, TimelineRow,
    TimelineRowKind, TimelineRowTarget, TimelineSnapshot, estimate_height_px,
};
use crate::timeline::{cards, rail, text, window};
use crate::tokens::typography;
use crate::ui::text_field::TextField;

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
}

#[derive(Clone, Debug, Default)]
struct ApprovalUiState {
    guidance_open: bool,
    pending: bool,
    pending_action: Option<ApprovalResolutionKind>,
    error: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct AskUiState {
    current: usize,
    selections: BTreeMap<String, BTreeSet<String>>,
    pending: bool,
    error: Option<String>,
}

/// 首帧布局前的保守高度估算。
///
/// 输入舱的实际高度会随草稿、队列、状态提示和移交开关变化，只能通过
/// [`PrepaintMeasure`] 测量。这里仅用于首帧，且主动
/// 扣除 Tab 条和默认输入舱，避免在实测值到达前高估虚拟视口。
fn fallback_viewport_height(window_height: f32) -> f32 {
    (window_height
        - sizing::TITLEBAR_HEIGHT_PX
        - sizing::STATUSBAR_HEIGHT_PX
        - sizing::TABBAR_HEIGHT_PX
        - 112.0)
        .max(0.0)
}

const HOVER_PREVIEW_WIDTH_PX: f32 = 320.0;
const HOVER_PREVIEW_HEIGHT_PX: f32 = 126.0;
const HOVER_PREVIEW_GAP_PX: f32 = 8.0;
const HOVER_PREVIEW_MARGIN_PX: f32 = 12.0;
const VIEWPORT_HEIGHT_EPSILON_PX: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
struct HoverPreviewGeometry {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

fn hover_preview_geometry(
    turn_index: usize,
    layout: &rail::RailLayout,
    canvas_width: f32,
    viewport_height: f32,
) -> Option<HoverPreviewGeometry> {
    if !layout.visible || viewport_height < HOVER_PREVIEW_HEIGHT_PX + HOVER_PREVIEW_MARGIN_PX * 2.0
    {
        return None;
    }
    if viewport_height <= 0.0 {
        return None;
    }
    let max_width =
        canvas_width - rail::RAIL_WIDTH_PX - HOVER_PREVIEW_GAP_PX - HOVER_PREVIEW_MARGIN_PX * 2.0;
    let width = HOVER_PREVIEW_WIDTH_PX.min(max_width.max(180.0));
    let left = (canvas_width - rail::RAIL_WIDTH_PX - HOVER_PREVIEW_GAP_PX - width)
        .max(HOVER_PREVIEW_MARGIN_PX);
    let center_y = layout.top + layout.tick_top(turn_index) + layout.slot / 2.0;
    let max_top = (viewport_height - HOVER_PREVIEW_HEIGHT_PX - HOVER_PREVIEW_MARGIN_PX)
        .max(HOVER_PREVIEW_MARGIN_PX);
    let top = (center_y - HOVER_PREVIEW_HEIGHT_PX / 2.0).clamp(HOVER_PREVIEW_MARGIN_PX, max_top);
    Some(HoverPreviewGeometry {
        left,
        top,
        width,
        height: HOVER_PREVIEW_HEIGHT_PX,
    })
}

fn layout_for(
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

/// 行语义色 → GPUI 颜色。
fn tone_color(palette: &Palette, tone: RowTone) -> Hsla {
    gpui_colors::solid_hsla(if palette.is_dark {
        tone.dark_token()
    } else {
        tone.light_token()
    })
}

/// 导航轨刻度色 → GPUI 颜色。
fn tick_color(palette: &Palette, tone: rail::TickTone) -> Hsla {
    gpui_colors::solid_hsla(if palette.is_dark {
        tone.dark_token()
    } else {
        tone.light_token()
    })
}

fn tool_status_label(status: ToolCallStatus) -> &'static str {
    match status {
        ToolCallStatus::Running => "运行中",
        ToolCallStatus::Succeeded => "成功",
        ToolCallStatus::Failed => "失败",
        ToolCallStatus::PendingApproval => "待审批",
        ToolCallStatus::Cancelled => "已取消",
    }
}

/// 为卡片动作统一提供鼠标、键盘和辅助技术的激活入口。
fn activate<F>(
    element: gpui::Stateful<Div>,
    cx: &mut Context<TimelineView>,
    action: F,
) -> gpui::Stateful<Div>
where
    F: Fn(&mut TimelineView, &mut Window, &mut Context<TimelineView>) + Clone + 'static,
{
    element.on_activation(cx, action)
}

#[allow(clippy::too_many_arguments)]
fn card_button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    enabled: bool,
    primary: bool,
    danger: bool,
    tab_order: usize,
    focus: &FocusHandle,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let bg = if !enabled {
        palette.action_disabled_bg
    } else if primary {
        palette.action_inverse
    } else {
        palette.surface_raised
    };
    let fg = if !enabled {
        palette.action_disabled_fg
    } else if danger {
        palette.semantic_danger
    } else if primary {
        palette.action_on_inverse
    } else {
        palette.text_secondary
    };
    let border = if danger && enabled {
        palette.semantic_danger
    } else {
        palette.border_subtle
    };
    let hover_bg = if primary {
        palette.action_inverse_hover
    } else {
        palette.interaction_hover
    };
    let pressed_bg = palette.interaction_pressed;
    let focus_ring = palette.border_focus_ring;

    div()
        .id(id)
        .track_focus(focus)
        .tab_index(tab_order as isize)
        .tab_stop(enabled)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.0))
        .px(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(fg)
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .active(move |style| style.bg(pressed_bg))
        })
        .focus_visible(move |style| style.border_color(focus_ring))
        .a11y_button(label.to_owned())
        .a11y_disabled(!enabled)
        .child(SharedString::from(label.to_owned()))
}

#[derive(Clone)]
struct TimelineScroll {
    viewport: gpui::Pixels,
    maximum: gpui::Pixels,
    offset: gpui::Pixels,
    requested: Rc<Cell<Option<gpui::Pixels>>>,
}

impl Scrollable for TimelineScroll {
    fn viewport_height(&self) -> gpui::Pixels {
        self.viewport
    }
    fn max_offset(&self) -> gpui::Pixels {
        self.maximum
    }
    fn scrolled(&self) -> gpui::Pixels {
        self.offset
    }
    fn scroll_to(&self, offset: gpui::Pixels) {
        self.requested.set(Some(offset));
    }
}

/// 主对话画布时间线视图。
///
/// 由 `shell` 以 `cx.new` 创建并挂载；M5-B 共享 `shell.rs` 时只需换挂载点，不需要
/// 触碰本模块内部状态。
pub struct TimelineView {
    /// 渲染就绪的对话流快照。
    snapshot: TimelineSnapshot,
    /// 流式合批节拍器（`<= 8.3Hz`）。
    cadence: StreamCadence,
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
    /// 结构化提问的当前题与选择态（按 `request_id`）。
    ask_ui: BTreeMap<String, AskUiState>,
    /// 卡片内真实单行输入（指导意见 / 自定义补充）。
    text_fields: BTreeMap<String, Entity<TextField>>,
    /// 动态按钮/标题的稳定焦点句柄。
    card_focuses: BTreeMap<String, FocusHandle>,
}

impl EventEmitter<TimelineEvent> for TimelineView {}

impl TimelineView {
    /// 创建空时间线视图（壳层挂载用）。
    pub fn new(cx: &mut Context<Self>) -> Self {
        let snapshot = cx
            .try_global::<crate::preview::PreviewTimeline>()
            .map(|preview| preview.0.clone())
            .unwrap_or_default();
        let expanded = HashMap::new();
        let (metrics, turn_tops) = layout_for(&snapshot, &expanded);
        cx.observe_global::<theme_state::ThemeState>(|_, cx| cx.notify())
            .detach();
        Self {
            snapshot,
            cadence: StreamCadence::new(),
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
            ask_ui: BTreeMap::new(),
            text_fields: BTreeMap::new(),
            card_focuses: BTreeMap::new(),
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

    /// 写入新快照。
    ///
    /// - 与当前快照指针相同（`Rc::ptr_eq`）时直接返回 `false`，**不触发重绘**；
    /// - 原本贴底时保持尾部跟随，否则保持当前滚动位置（流式追加不推动视口）；
    /// - 会话重置（`reset_generation` 变化）时清空行展开态缓存。
    pub fn apply_snapshot(&mut self, snapshot: TimelineSnapshot, cx: &mut Context<Self>) -> bool {
        if self.snapshot == snapshot {
            return false;
        }
        let live_rows = snapshot
            .rows()
            .iter()
            .map(|row| row.id)
            .collect::<BTreeSet<_>>();
        let live_approvals = snapshot
            .rows()
            .iter()
            .filter_map(|row| match snapshot.target(row.id) {
                Some(TimelineRowTarget::Approval(target)) => Some(target.approval_id.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let live_asks = snapshot
            .rows()
            .iter()
            .filter_map(|row| match snapshot.target(row.id) {
                Some(TimelineRowTarget::Ask(target)) => Some(target.request_id.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let viewport = self.viewport_height;
        let follow_tail =
            window::is_at_bottom(self.scroll_offset, self.metrics.total_height(), viewport);
        let reset = self.snapshot.reset_generation() != snapshot.reset_generation();
        let live_turn_count = snapshot.turns().len();
        self.snapshot = snapshot;
        if reset {
            self.expanded.clear();
            self.hovered_turn = None;
            self.approval_ui.clear();
            self.ask_ui.clear();
            self.text_fields.clear();
            self.card_focuses.clear();
        } else {
            self.expanded.retain(|row_id, _| live_rows.contains(row_id));
            self.approval_ui
                .retain(|approval_id, _| live_approvals.contains(approval_id));
            self.ask_ui
                .retain(|request_id, _| live_asks.contains(request_id));
            self.text_fields.retain(|key, _| {
                if let Some(approval_id) = key.strip_prefix("approval-guidance:") {
                    live_approvals.contains(approval_id)
                } else if let Some(rest) = key.strip_prefix("ask-custom:") {
                    live_asks.iter().any(|request_id| {
                        rest.strip_prefix(request_id)
                            .is_some_and(|suffix| suffix.starts_with(':'))
                    })
                } else {
                    false
                }
            });
            self.card_focuses.retain(|key, _| {
                for prefix in ["checkpoint:", "tool-head:", "tool-copy:", "generic-card:"] {
                    if let Some(value) = key.strip_prefix(prefix) {
                        return value
                            .split(':')
                            .next()
                            .and_then(|value| value.parse::<RowId>().ok())
                            .is_some_and(|row_id| live_rows.contains(&row_id));
                    }
                }
                for prefix in [
                    "approval-head:",
                    "approval-reject:",
                    "approval-session:",
                    "approval-once:",
                    "approval-confirm-reject:",
                ] {
                    if let Some(approval_id) = key.strip_prefix(prefix) {
                        return live_approvals.contains(approval_id);
                    }
                }
                for prefix in [
                    "ask-head:",
                    "ask-option:",
                    "ask-previous:",
                    "ask-next:",
                    "ask-submit:",
                ] {
                    if let Some(rest) = key.strip_prefix(prefix) {
                        return live_asks.iter().any(|request_id| {
                            rest == request_id
                                || rest
                                    .strip_prefix(request_id)
                                    .is_some_and(|suffix| suffix.starts_with(':'))
                        });
                    }
                }
                if let Some(index) = key.strip_prefix("rail-tick:") {
                    return index
                        .parse::<usize>()
                        .is_ok_and(|index| index < live_turn_count);
                }
                false
            });
        }
        (self.metrics, self.turn_tops) = layout_for(&self.snapshot, &self.expanded);
        self.scroll_offset = window::offset_after_append(
            self.scroll_offset,
            follow_tail,
            self.metrics.total_height(),
            viewport,
        );
        self.rail_focus
            .set_target_count(self.snapshot.turns().len());
        cx.notify();
        true
    }

    /// 记录一条流式增量（不重绘）。
    pub fn observe_delta(&mut self, at_ms: u64, kind: DeltaKind, bytes: usize) {
        self.cadence.observe(at_ms, kind, bytes);
    }

    /// 到达量化窗口边界时提交一次：返回是否真的产生了一次提交（调用方据此 `notify`）。
    pub fn commit_due(&mut self, now_ms: u64) -> bool {
        self.cadence.try_commit(now_ms).is_some()
    }

    /// 更新渲染高度，并在原视口贴底时让新视口继续贴住尾部。
    fn sync_viewport_height(&mut self, height: f32) -> bool {
        let height = height.max(0.0);
        if (self.viewport_height - height).abs() <= VIEWPORT_HEIGHT_EPSILON_PX {
            self.viewport_height = height;
            return false;
        }
        let total = self.metrics.total_height();
        let follow_tail = window::is_at_bottom(self.scroll_offset, total, self.viewport_height);
        self.viewport_height = height;
        self.scroll_offset =
            window::offset_after_append(self.scroll_offset, follow_tail, total, height);
        true
    }

    /// 按像素滚动；返回是否发生变化。
    pub fn scroll_by(&mut self, delta: f32) -> bool {
        let total = self.metrics.total_height();
        let next = window::clamped_offset(self.scroll_offset + delta, total, self.viewport_height);
        if (next - self.scroll_offset).abs() <= f32::EPSILON {
            return false;
        }
        self.scroll_offset = next;
        true
    }

    /// 跳转到底部。
    pub fn jump_to_bottom(&mut self) -> bool {
        let total = self.metrics.total_height();
        let next = window::offset_after_append(0.0, true, total, self.viewport_height);
        if (next - self.scroll_offset).abs() <= f32::EPSILON {
            return false;
        }
        self.scroll_offset = next;
        true
    }

    /// 跳转到第 `index` 轮顶部；越界返回 `false` 且保持原位置。
    pub fn jump_to_turn(&mut self, index: usize) -> bool {
        let total = self.metrics.total_height();
        let Some(next) = rail::jump_offset(&self.turn_tops, index, self.viewport_height, total)
        else {
            return false;
        };
        let changed = (next - self.scroll_offset).abs() > f32::EPSILON;
        self.scroll_offset = next;
        self.active_turn = Some(index);
        changed
    }

    /// 切换某行的展开态；返回新的展开态。
    pub fn toggle_row(&mut self, id: RowId) -> bool {
        let (row_index, current) = self
            .snapshot
            .rows()
            .iter()
            .enumerate()
            .find(|(_, row)| row.id == id)
            .map(|(index, row)| (index, self.is_row_expanded(row)))
            .unwrap_or((usize::MAX, false));
        let next = !current;
        self.expanded.insert(id, next);
        let old_top = self.metrics.top_of(row_index);
        let old_height = self.metrics.height(row_index);
        (self.metrics, self.turn_tops) = layout_for(&self.snapshot, &self.expanded);
        let height_delta = self.metrics.height(row_index) - old_height;
        if row_index != usize::MAX && old_top < self.scroll_offset - 0.5 {
            self.scroll_offset = window::anchor_offset(
                self.scroll_offset,
                height_delta,
                self.metrics.total_height(),
                self.viewport_height,
            );
        } else {
            self.scroll_offset = window::clamped_offset(
                self.scroll_offset,
                self.metrics.total_height(),
                self.viewport_height,
            );
        }
        next
    }

    /// 审批请求结束：失败时保留选择与可执行错误；成功时解除 loading。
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
        cx.notify();
    }

    /// 结构化提问请求结束：失败保留已选答案，等待用户修正后重试。
    pub fn ask_settled(&mut self, request_id: &str, error: Option<String>, cx: &mut Context<Self>) {
        let state = self.ask_ui.entry(request_id.to_owned()).or_default();
        state.pending = false;
        state.error = error;
        cx.notify();
    }

    fn focus_for(&mut self, key: &str, cx: &mut Context<Self>) -> FocusHandle {
        if let Some(handle) = self.card_focuses.get(key) {
            return handle.clone();
        }
        let handle = cx.focus_handle();
        self.card_focuses.insert(key.to_owned(), handle.clone());
        handle
    }

    fn text_field_for(
        &mut self,
        key: &str,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> Entity<TextField> {
        if let Some(field) = self.text_fields.get(key) {
            return field.clone();
        }
        let field = cx.new(|cx| TextField::new(placeholder, cx));
        self.text_fields.insert(key.to_owned(), field.clone());
        field
    }

    fn ask_selection(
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

    /// 滚轮事件：换算为像素偏移并滚动。
    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = match event.delta {
            ScrollDelta::Pixels(point) => -point.y.as_f32(),
            ScrollDelta::Lines(point) => -point.y * BODY_LINE_HEIGHT_PX,
        };
        if self.scroll_by(delta) {
            cx.notify();
        }
    }

    /// 单行渲染：按行类别套用 03 页规定的卡片骨架。
    fn row_element(
        &mut self,
        window: &mut Window,
        palette: &Palette,
        row: &TimelineRow,
        measure: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let expanded = self.is_row_expanded(row);
        let accent = tone_color(palette, row.tone);
        let base = div().w_full().flex().flex_col();
        let target = self.snapshot.target(row.id).cloned();

        match (&row.kind, target) {
            (TimelineRowKind::UserMessage, _) => base.items_end().child(
                div()
                    .max_w(px(measure * 0.78))
                    .px(px(spacing::SPACE_4_PX))
                    .py(px(spacing::SPACE_3_PX))
                    .rounded(px(radius::RADIUS_LG_PX))
                    .bg(palette.surface_raised)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .text_size(px(14.0))
                    .text_color(palette.text_primary)
                    .child(row.title.clone()),
            ),
            (TimelineRowKind::AssistantMessage, _) => base
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(22.0))
                        .gap(px(spacing::SPACE_2_PX))
                        .text_size(px(12.0))
                        .text_color(palette.text_tertiary)
                        .child(row.title.clone()),
                )
                .when_some(row.subtitle.clone(), |column, subtitle| {
                    let text = gpui::StyledText::new(subtitle);
                    #[cfg(test)]
                    let (row_id, layout) = (row.id, text.layout().clone());
                    let body = div()
                        .text_size(px(14.0))
                        .text_color(palette.text_primary)
                        .child(text);
                    #[cfg(test)]
                    let body = body.child(PrepaintMeasure::new(move |_, window, _| {
                        if let Some(origin) = layout.position_for_index(0) {
                            ASSISTANT_LAYOUTS.with_borrow_mut(|rows| {
                                rows.insert(
                                    row_id,
                                    (origin, layout.bounds(), window.content_mask().bounds),
                                );
                            });
                        }
                    }));
                    column.child(body)
                }),
            (
                TimelineRowKind::Checkpoint,
                Some(TimelineRowTarget::Checkpoint { checkpoint_id }),
            ) => {
                let key = format!("checkpoint:{}", row.id);
                let focus = self.focus_for(&key, cx);
                let id = checkpoint_id.clone();
                let pill = div()
                    .id(("timeline-checkpoint", row.id as usize))
                    .a11y_button(format!("预览{}", row.title))
                    .track_focus(&focus)
                    .tab_index(0)
                    .tab_stop(true)
                    .focus_visible(|style| style.border_color(palette.border_focus_ring))
                    .flex()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .px(px(spacing::SPACE_3_PX))
                    .h(px(crate::timeline::checkpoint::ANCHOR_HEIGHT_PX))
                    .rounded(px(radius::RADIUS_PILL_PX))
                    .bg(palette.surface_card_muted)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .text_size(px(11.5))
                    .text_color(palette.text_secondary)
                    .hover(|style| style.bg(palette.interaction_hover))
                    .active(|style| style.bg(palette.interaction_pressed))
                    .cursor_pointer()
                    .child("⊶")
                    .child(row.title.clone())
                    .child(div().text_color(palette.text_tertiary).child("预览"));
                base.items_center()
                    .child(activate(pill, cx, move |this, _, cx| {
                        cx.emit(TimelineEvent::PreviewCheckpoint {
                            checkpoint_id: id.clone(),
                        });
                        let _ = this;
                    }))
            }
            (TimelineRowKind::Checkpoint, _) => base.items_center().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .px(px(spacing::SPACE_3_PX))
                    .h(px(crate::timeline::checkpoint::ANCHOR_HEIGHT_PX))
                    .rounded(px(radius::RADIUS_PILL_PX))
                    .bg(palette.surface_card_muted)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .text_size(px(11.5))
                    .text_color(palette.text_secondary)
                    .child("⊶")
                    .child(row.title.clone()),
            ),
            (TimelineRowKind::LiveSteps, _) => base.child(
                div()
                    .flex()
                    .items_center()
                    .px(px(spacing::SPACE_3_PX))
                    .h(px(LIVE_STEPS_HEIGHT_PX))
                    .rounded(px(radius::RADIUS_SM_PX))
                    .bg(palette.surface_card_muted)
                    .text_size(px(12.0))
                    .text_color(palette.text_secondary)
                    .child(row.title.clone()),
            ),
            (TimelineRowKind::ToolCard, Some(TimelineRowTarget::Tool(target))) => {
                let row_id = row.id;
                let head_key = format!("tool-head:{row_id}");
                let head_focus = self.focus_for(&head_key, cx);
                let status_label = tool_status_label(target.status);
                let header = div()
                    .id(("tool-head", row_id as usize))
                    .a11y_button(row.title.clone())
                    .aria_expanded(expanded)
                    .track_focus(&head_focus)
                    .tab_index(0)
                    .tab_stop(true)
                    .focus_visible(|style| style.border_1().border_color(palette.border_focus_ring))
                    .flex()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .h(px(cards::CARD_FOLDED_HEIGHT_PX))
                    .rounded(px(radius::RADIUS_XS_PX))
                    .cursor_pointer()
                    .hover(|style| style.bg(palette.interaction_hover))
                    .active(|style| style.bg(palette.interaction_pressed))
                    .child(if expanded { "▾" } else { "▸" })
                    .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(10.5))
                            .text_color(if matches!(target.status, ToolCallStatus::Failed) {
                                palette.semantic_danger
                            } else {
                                palette.text_tertiary
                            })
                            .child(status_label),
                    )
                    .when_some(target.exit_code, |header, code| {
                        header.child(
                            div()
                                .flex_none()
                                .text_size(px(10.5))
                                .text_color(if code == 0 {
                                    palette.text_tertiary
                                } else {
                                    palette.semantic_danger
                                })
                                .child(format!("退出 {code}")),
                        )
                    });
                let header = activate(header, cx, move |this, _, cx| {
                    this.toggle_row(row_id);
                    cx.notify();
                })
                .flex_1()
                .min_w_0();
                let mut header_row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .child(header);
                if let Some(summary) = target.copy_summary() {
                    let focus = self.focus_for(&format!("tool-copy:{row_id}:summary"), cx);
                    let copy = card_button(
                        ("tool-copy-summary", row_id as usize),
                        "复制摘要",
                        true,
                        false,
                        false,
                        0,
                        &focus,
                        palette,
                    )
                    .flex_none();
                    header_row = header_row.child(activate(copy, cx, move |this, _, cx| {
                        let _ = this;
                        cx.emit(TimelineEvent::CopyToolText {
                            text: summary.clone(),
                        });
                    }));
                }
                if let Some(output) = target.copy_output() {
                    let focus = self.focus_for(&format!("tool-copy:{row_id}:output"), cx);
                    let copy = card_button(
                        ("tool-copy-output", row_id as usize),
                        "复制输出",
                        true,
                        false,
                        false,
                        1,
                        &focus,
                        palette,
                    )
                    .flex_none();
                    header_row = header_row.child(activate(copy, cx, move |this, _, cx| {
                        let _ = this;
                        cx.emit(TimelineEvent::CopyToolText {
                            text: output.clone(),
                        });
                    }));
                }
                let mut card = div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .bg(palette.surface_card)
                    .rounded(px(radius::RADIUS_MD_PX))
                    .border_1()
                    .border_color(accent)
                    .px(px(spacing::SPACE_3_PX))
                    .py(px(spacing::SPACE_2_PX))
                    .child(header_row);
                if expanded {
                    if !target.summary.trim().is_empty() {
                        card = card.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(spacing::SPACE_1_PX))
                                .pt(px(spacing::SPACE_2_PX))
                                .text_size(px(11.5))
                                .text_color(palette.text_secondary)
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(palette.text_tertiary)
                                        .child("摘要"),
                                )
                                .child(target.summary.clone()),
                        );
                    }
                    if !target.preview_lines.is_empty() {
                        card = card.child(
                            div()
                                .mt(px(spacing::SPACE_2_PX))
                                .flex()
                                .flex_col()
                                .gap(px(spacing::SPACE_1_PX))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(
                                            if matches!(target.status, ToolCallStatus::Failed) {
                                                palette.semantic_danger
                                            } else {
                                                palette.text_tertiary
                                            },
                                        )
                                        .child(
                                            if matches!(target.status, ToolCallStatus::Failed) {
                                                "失败输出尾部（协议预览）"
                                            } else {
                                                "输出预览"
                                            },
                                        ),
                                )
                                .child(
                                    ScrollArea::new(
                                        ("tool-output-area", row.id as usize),
                                        div()
                                            .id("tool-output-content")
                                            .p(px(spacing::SPACE_2_PX))
                                            .rounded(px(radius::RADIUS_XS_PX))
                                            .bg(palette.surface_canvas)
                                            .font_family(
                                                crate::font::FontConfig::default()
                                                    .effective_code_family(),
                                            )
                                            .text_size(px(11.0))
                                            .text_color(palette.text_primary)
                                            .child(CodeView::new(
                                                ("tool-output-code", row.id as usize),
                                                target
                                                    .preview_lines
                                                    .iter()
                                                    .map(|line| {
                                                        vec![CodeSpan::new(
                                                            line.clone(),
                                                            CodeRole::Plain,
                                                        )]
                                                    })
                                                    .collect(),
                                            )),
                                    )
                                    .max_height(px(
                                        crate::timeline::model::TOOL_DETAIL_MAX_HEIGHT_PX,
                                    )),
                                ),
                        );
                    }
                    card = card.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(spacing::SPACE_1_PX))
                            .mt(px(spacing::SPACE_2_PX))
                            .pb(px(spacing::SPACE_2_PX))
                            .text_size(px(10.5))
                            .text_color(palette.text_tertiary)
                            .when(target.hidden_lines_count > 0, |details| {
                                details.child(format!(
                                    "另有 {} 行未由协议下发；当前仅展示真实预览，不补造输出",
                                    target.hidden_lines_count
                                ))
                            })
                            .when(
                                target.summary.trim().is_empty() && target.preview_lines.is_empty(),
                                |details| details.child("协议未提供摘要或输出预览"),
                            ),
                    );
                }
                base.items_start().child(card)
            }
            (TimelineRowKind::ApprovalGate, Some(TimelineRowTarget::Approval(target))) => base
                .items_start()
                .child(self.approval_card(window, row, expanded, &target, &accent, palette, cx)),
            (TimelineRowKind::AskQuestion, Some(TimelineRowTarget::Ask(target))) => base
                .items_start()
                .child(self.ask_card(window, row, expanded, &target, &accent, palette, cx)),
            (
                TimelineRowKind::ToolCard
                | TimelineRowKind::ApprovalGate
                | TimelineRowKind::AskQuestion,
                _,
            ) => base
                .items_start()
                .child(self.generic_card(row, expanded, &accent, palette, cx)),
        }
    }

    fn generic_card(
        &mut self,
        row: &TimelineRow,
        expanded: bool,
        accent: &Hsla,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let row_id = row.id;
        let focus = self.focus_for(&format!("generic-card:{row_id}"), cx);
        let clickable = div()
            .id(("timeline-card", row_id as usize))
            .role(gpui::Role::Button)
            .aria_expanded(expanded)
            .track_focus(&focus)
            .tab_index(0)
            .tab_stop(true)
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .border_1()
            .border_color(hsla_transparent())
            .rounded(px(radius::RADIUS_XS_PX))
            .cursor_pointer()
            .aria_label(row.title.clone())
            .hover(|style| style.bg(palette.interaction_hover))
            .active(|style| style.bg(palette.interaction_pressed));
        let clickable = activate(clickable, cx, move |this, _window, cx| {
            this.toggle_row(row_id);
            cx.notify();
        });
        let mut card = div()
            .flex()
            .flex_col()
            .w_full()
            .bg(palette.surface_card)
            .rounded(px(radius::RADIUS_MD_PX))
            .border_1()
            .border_color(*accent)
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_2_PX))
            .child(
                clickable
                    .flex()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .h(px(cards::CARD_FOLDED_HEIGHT_PX))
                    .text_size(px(12.5))
                    .text_color(palette.text_primary)
                    .child(if expanded { "▾" } else { "▸" })
                    .child(row.title.clone()),
            );
        if expanded && row.body_lines > 0 {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(spacing::SPACE_1_PX))
                    .pb(px(spacing::SPACE_2_PX))
                    .text_size(px(12.0))
                    .text_color(palette.text_secondary)
                    .child(
                        row.subtitle
                            .clone()
                            .unwrap_or_else(|| format!("{} 行详情", row.body_lines)),
                    ),
            );
        }
        card
    }

    #[allow(clippy::too_many_arguments)]
    fn approval_card(
        &mut self,
        _window: &mut Window,
        row: &TimelineRow,
        expanded: bool,
        target: &crate::timeline::model::ApprovalTarget,
        accent: &Hsla,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let approval_id = target.approval_id.clone();
        if let Some(audit) = &target.audit {
            return div()
                .flex()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .w_full()
                .px(px(spacing::SPACE_3_PX))
                .py(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .bg(palette.surface_card_muted)
                .border_1()
                .border_color(palette.border_subtle)
                .text_size(px(12.0))
                .text_color(palette.text_secondary)
                .child("✓")
                .child(format!("{} · {}", row.title, audit));
        }

        let ui = self
            .approval_ui
            .get(&approval_id)
            .cloned()
            .unwrap_or_default();
        let pending = ui.pending;
        let pending_action = ui.pending_action;
        let row_id = row.id;
        let head_key = format!("approval-head:{approval_id}");
        let head_focus = self.focus_for(&head_key, cx);
        let header = div()
            .id(("approval-head", row_id as usize))
            .a11y_button(row.title.clone())
            .aria_expanded(expanded)
            .track_focus(&head_focus)
            .tab_index(0)
            .tab_stop(true)
            .focus_visible(|style| style.border_1().border_color(palette.border_focus_ring))
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(cards::CARD_FOLDED_HEIGHT_PX))
            .cursor_pointer()
            .hover(|style| style.bg(palette.interaction_hover))
            .child(if expanded { "▾" } else { "▸" })
            .child(row.title.clone());
        let header = activate(header, cx, move |this, _, cx| {
            this.toggle_row(row_id);
            cx.notify();
        });

        let mut card = div()
            .flex()
            .flex_col()
            .w_full()
            .bg(palette.surface_card)
            .rounded(px(radius::RADIUS_MD_PX))
            .border_1()
            .border_color(*accent)
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_2_PX))
            .child(header);

        if !expanded {
            return card;
        }

        if target.high_risk {
            card = card.child(
                div()
                    .mb(px(spacing::SPACE_2_PX))
                    .px(px(spacing::SPACE_2_PX))
                    .py(px(spacing::SPACE_1_PX))
                    .rounded(px(radius::RADIUS_XS_PX))
                    .bg(palette.surface_card_muted)
                    .border_1()
                    .border_color(palette.semantic_danger)
                    .text_size(px(11.5))
                    .text_color(palette.semantic_danger)
                    .child("高危红线：本会话允许已禁用，确认键默认落到拒绝"),
            );
        }

        card = card
            .child(
                ScrollArea::new(
                    ("approval-command-area", row_id as usize),
                    div()
                        .id("approval-command-content")
                        .p(px(spacing::SPACE_2_PX))
                        .rounded(px(radius::RADIUS_XS_PX))
                        .bg(palette.surface_canvas)
                        .font_family(crate::font::FontConfig::default().effective_code_family())
                        .text_size(px(11.5))
                        .text_color(palette.text_primary)
                        .child(target.command.clone()),
                )
                .max_height(px(crate::timeline::gate::DETAIL_MAX_HEIGHT_PX)),
            )
            .child(
                div()
                    .mt(px(spacing::SPACE_2_PX))
                    .flex()
                    .flex_wrap()
                    .gap(px(spacing::SPACE_2_PX))
                    .text_size(px(11.0))
                    .text_color(palette.text_tertiary)
                    .child(format!("工作区: {}", target.branch))
                    .child(format!("来源: {}", target.source))
                    .child(target.created_at.clone()),
            );

        if !target.warning.trim().is_empty() {
            card = card.child(
                div()
                    .mt(px(spacing::SPACE_1_PX))
                    .text_size(px(11.5))
                    .text_color(palette.text_secondary)
                    .child(target.warning.clone()),
            );
        }
        if let Some(error) = &ui.error {
            card = card.child(
                div()
                    .mt(px(spacing::SPACE_2_PX))
                    .text_size(px(11.5))
                    .text_color(palette.semantic_danger)
                    .child(error.clone()),
            );
        }

        let guidance_key = format!("approval-guidance:{approval_id}");
        let guidance_field = self.text_field_for(&guidance_key, "填写拒绝原因与下一步修改建议", cx);
        if ui.guidance_open {
            card = card.child(
                div()
                    .mt(px(spacing::SPACE_2_PX))
                    .px(px(spacing::SPACE_2_PX))
                    .py(px(spacing::SPACE_1_PX))
                    .rounded(px(radius::RADIUS_XS_PX))
                    .border_1()
                    .border_color(palette.border_strong)
                    .bg(palette.surface_canvas)
                    .child(guidance_field.clone()),
            );
        }

        let mut actions = div()
            .mt(px(spacing::SPACE_2_PX))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(spacing::SPACE_2_PX));

        let reject_key = format!("approval-reject:{approval_id}");
        let reject_focus = self.focus_for(&reject_key, cx);
        let reject_rank = if target.high_risk { 0 } else { 2 };
        let reject = card_button(
            ("approval-reject", row_id as usize),
            if pending_action == Some(ApprovalResolutionKind::RejectWithGuidance) {
                "拒绝 · 提交中…"
            } else if ui.guidance_open {
                "收起拒绝指引"
            } else {
                "拒绝并指导"
            },
            !pending,
            false,
            true,
            reject_rank,
            &reject_focus,
            palette,
        );
        let reject_id = approval_id.clone();
        actions = actions.child(if pending {
            reject
        } else {
            activate(reject, cx, move |this, _, cx| {
                if this
                    .approval_ui
                    .get(&reject_id)
                    .is_some_and(|state| state.pending)
                {
                    return;
                }
                let state = this.approval_ui.entry(reject_id.clone()).or_default();
                state.guidance_open = !state.guidance_open;
                state.error = None;
                cx.notify();
            })
        });

        if target.allow_session_permitted && !target.high_risk {
            let session_key = format!("approval-session:{approval_id}");
            let session_focus = self.focus_for(&session_key, cx);
            let session = card_button(
                ("approval-session", row_id as usize),
                if pending_action == Some(ApprovalResolutionKind::AllowSession) {
                    "本会话 · 提交中…"
                } else {
                    "允许本会话"
                },
                !pending,
                false,
                false,
                if target.high_risk { 2 } else { 1 },
                &session_focus,
                palette,
            );
            let id = approval_id.clone();
            let high_risk = target.high_risk;
            actions = actions.child(if pending {
                session
            } else {
                activate(session, cx, move |this, _, cx| {
                    if high_risk || this.approval_ui.get(&id).is_some_and(|state| state.pending) {
                        return;
                    }
                    let state = this.approval_ui.entry(id.clone()).or_default();
                    state.pending = true;
                    state.pending_action = Some(ApprovalResolutionKind::AllowSession);
                    state.error = None;
                    cx.emit(TimelineEvent::ResolveApproval {
                        approval_id: id.clone(),
                        action: ApprovalResolutionKind::AllowSession,
                        guidance_note: None,
                    });
                    cx.notify();
                })
            });
        }

        let once_key = format!("approval-once:{approval_id}");
        let once_focus = self.focus_for(&once_key, cx);
        let once = card_button(
            ("approval-once", row_id as usize),
            if pending_action == Some(ApprovalResolutionKind::ApproveOnce) {
                "允许一次 · 提交中…"
            } else {
                "允许一次"
            },
            !pending,
            true,
            false,
            if target.high_risk { 1 } else { 0 },
            &once_focus,
            palette,
        );
        let once_id = approval_id.clone();
        actions = actions.child(if pending {
            once
        } else {
            activate(once, cx, move |this, _, cx| {
                if this
                    .approval_ui
                    .get(&once_id)
                    .is_some_and(|state| state.pending)
                {
                    return;
                }
                let state = this.approval_ui.entry(once_id.clone()).or_default();
                state.pending = true;
                state.pending_action = Some(ApprovalResolutionKind::ApproveOnce);
                state.error = None;
                cx.emit(TimelineEvent::ResolveApproval {
                    approval_id: once_id.clone(),
                    action: ApprovalResolutionKind::ApproveOnce,
                    guidance_note: None,
                });
                cx.notify();
            })
        });

        if ui.guidance_open {
            let confirm_key = format!("approval-confirm-reject:{approval_id}");
            let confirm_focus = self.focus_for(&confirm_key, cx);
            let confirm = card_button(
                ("approval-confirm-reject", row_id as usize),
                if pending_action == Some(ApprovalResolutionKind::RejectWithGuidance) {
                    "确认拒绝 · 提交中…"
                } else {
                    "确认拒绝"
                },
                !pending,
                false,
                true,
                0,
                &confirm_focus,
                palette,
            );
            let id = approval_id.clone();
            actions = actions.child(if pending {
                confirm
            } else {
                let field = guidance_field;
                activate(confirm, cx, move |this, _, cx| {
                    if this.approval_ui.get(&id).is_some_and(|state| state.pending) {
                        return;
                    }
                    let note = field.read(cx).text().trim().to_owned();
                    if note.is_empty() {
                        let state = this.approval_ui.entry(id.clone()).or_default();
                        state.error = Some("拒绝审批必须填写非空指导意见".to_owned());
                        cx.notify();
                        return;
                    }
                    let state = this.approval_ui.entry(id.clone()).or_default();
                    state.pending = true;
                    state.pending_action = Some(ApprovalResolutionKind::RejectWithGuidance);
                    state.error = None;
                    cx.emit(TimelineEvent::ResolveApproval {
                        approval_id: id.clone(),
                        action: ApprovalResolutionKind::RejectWithGuidance,
                        guidance_note: Some(note),
                    });
                    cx.notify();
                })
            });
        }

        card.child(actions)
    }

    #[allow(clippy::too_many_arguments)]
    fn ask_card(
        &mut self,
        _window: &mut Window,
        row: &TimelineRow,
        expanded: bool,
        target: &crate::timeline::model::AskTarget,
        accent: &Hsla,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(submitted_at) = &target.submitted_at {
            return div()
                .flex()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .w_full()
                .px(px(spacing::SPACE_3_PX))
                .py(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .bg(palette.surface_card_muted)
                .border_1()
                .border_color(palette.border_subtle)
                .text_size(px(12.0))
                .text_color(palette.text_secondary)
                .child("✓")
                .child(format!("{} · 已提交 {submitted_at}", target.title));
        }

        let mut ui = self
            .ask_ui
            .entry(target.request_id.clone())
            .or_default()
            .clone();
        if target.questions.is_empty() {
            ui.current = 0;
        } else {
            ui.current = ui.current.min(target.questions.len() - 1);
        }
        let row_id = row.id;
        let head_key = format!("ask-head:{}", target.request_id);
        let head_focus = self.focus_for(&head_key, cx);
        let header = div()
            .id(("ask-head", row_id as usize))
            .a11y_button(row.title.clone())
            .aria_expanded(expanded)
            .track_focus(&head_focus)
            .tab_index(0)
            .tab_stop(true)
            .focus_visible(|style| style.border_1().border_color(palette.border_focus_ring))
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(cards::CARD_FOLDED_HEIGHT_PX))
            .cursor_pointer()
            .hover(|style| style.bg(palette.interaction_hover))
            .child(if expanded { "▾" } else { "▸" })
            .child(row.title.clone());
        let header = activate(header, cx, move |this, _, cx| {
            this.toggle_row(row_id);
            cx.notify();
        });
        let mut card = div()
            .flex()
            .flex_col()
            .w_full()
            .bg(palette.surface_card)
            .rounded(px(radius::RADIUS_MD_PX))
            .border_1()
            .border_color(*accent)
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_2_PX))
            .child(header);
        if !expanded {
            return card;
        }

        let Some(question) = target.questions.get(ui.current).cloned() else {
            return card.child("提问数据为空，未伪造选项");
        };
        card = card
            .child(
                div()
                    .mt(px(spacing::SPACE_1_PX))
                    .text_size(px(11.5))
                    .text_color(palette.text_tertiary)
                    .child(format!(
                        "问题 {} / {} · 需你确认",
                        ui.current + 1,
                        target.questions.len()
                    )),
            )
            .child(
                div()
                    .mt(px(spacing::SPACE_1_PX))
                    .text_size(px(12.5))
                    .text_color(palette.text_primary)
                    .child(question.prompt.clone()),
            );

        if let Some(error) = &ui.error {
            card = card.child(
                div()
                    .mt(px(spacing::SPACE_1_PX))
                    .text_size(px(11.5))
                    .text_color(palette.semantic_danger)
                    .child(error.clone()),
            );
        }

        let selected = ui
            .selections
            .get(&question.question_id)
            .cloned()
            .unwrap_or_default();
        let mut options = div()
            .mt(px(spacing::SPACE_2_PX))
            .flex()
            .flex_col()
            .gap(px(4.0));
        for (index, option) in question.options.iter().enumerate() {
            let key = format!(
                "ask-option:{}:{}:{index}",
                target.request_id, question.question_id
            );
            let focus = self.focus_for(&key, cx);
            let is_selected = selected.contains(&option.option_id);
            let request_id = target.request_id.clone();
            let question_id = question.question_id.clone();
            let option_id = option.option_id.clone();
            let multi = question.multi_select;
            let disabled = ui.pending;
            let shortcut_options = question
                .options
                .iter()
                .map(|option| option.option_id.clone())
                .collect::<Vec<_>>();
            let shortcut_request_id = request_id.clone();
            let shortcut_question_id = question.question_id.clone();
            let row = div()
                .id(SharedString::from(format!("ask-option-{row_id}-{index}")))
                .role(gpui::Role::ListBoxOption)
                .aria_selected(is_selected)
                .a11y_disabled(disabled)
                .track_focus(&focus)
                .tab_index(index as isize)
                .tab_stop(!disabled)
                .focus_visible(|style| style.border_color(palette.border_focus_ring))
                .flex()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .min_h(px(crate::timeline::model::ASK_OPTION_HEIGHT_PX))
                .px(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .border_1()
                .border_color(if is_selected {
                    palette.semantic_accent
                } else {
                    palette.border_subtle
                })
                .bg(if is_selected {
                    palette.interaction_selected
                } else {
                    palette.surface_raised
                })
                .text_size(px(12.0))
                .text_color(palette.text_primary)
                .aria_label(format!("选项 {}：{}", index + 1, option.label))
                .cursor(if disabled {
                    gpui::CursorStyle::Arrow
                } else {
                    gpui::CursorStyle::PointingHand
                })
                .when(!disabled, |row| {
                    row.hover(|style| style.bg(palette.interaction_hover))
                        .active(|style| style.bg(palette.interaction_pressed))
                })
                .child(div().w(px(18.0)).text_color(palette.text_tertiary).child(
                    option.label.chars().next().filter(|_| false).map_or_else(
                        || {
                            crate::timeline::gate::AskQuestion::digit_shortcut(index)
                                .map_or_else(String::new, |digit| digit.to_string())
                        },
                        |c| c.to_string(),
                    ),
                ))
                .child(if is_selected { "●" } else { "○" })
                .child(div().flex_1().child(option.label.clone()))
                .when(option.recommended, |row| {
                    row.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(palette.semantic_success)
                            .child("推荐"),
                    )
                });
            options = options.child(if disabled {
                row
            } else {
                let row = activate(row, cx, move |this, _, cx| {
                    this.ask_selection(&request_id, &question_id, &option_id, multi);
                    if let Some(state) = this.ask_ui.get_mut(&request_id) {
                        state.error = None;
                    }
                    cx.notify();
                });
                row.on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                    let Some(index) = event
                        .keystroke
                        .key
                        .chars()
                        .next()
                        .and_then(|digit| digit.to_digit(10))
                        .filter(|digit| (1..=9).contains(digit))
                        .map(|digit| digit as usize - 1)
                    else {
                        return;
                    };
                    let Some(option_id) = shortcut_options.get(index) else {
                        return;
                    };
                    if this
                        .ask_ui
                        .get(&shortcut_request_id)
                        .is_some_and(|state| state.pending)
                    {
                        return;
                    }
                    this.ask_selection(
                        &shortcut_request_id,
                        &shortcut_question_id,
                        option_id,
                        multi,
                    );
                    if let Some(state) = this.ask_ui.get_mut(&shortcut_request_id) {
                        state.error = None;
                    }
                    cx.notify();
                    cx.stop_propagation();
                }))
            });
        }
        card = card.child(options);

        let custom_key = format!("ask-custom:{}:{}", target.request_id, question.question_id);
        let custom_field = self.text_field_for(&custom_key, "自定义补充（可选）", cx);
        card = card.child(
            div()
                .mt(px(spacing::SPACE_2_PX))
                .px(px(spacing::SPACE_2_PX))
                .py(px(spacing::SPACE_1_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .border_1()
                .border_color(palette.border_strong)
                .bg(palette.surface_canvas)
                .child(custom_field),
        );

        let mut nav = div()
            .mt(px(spacing::SPACE_2_PX))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(spacing::SPACE_2_PX));
        let previous_key = format!("ask-previous:{}", target.request_id);
        let previous_focus = self.focus_for(&previous_key, cx);
        let previous_enabled = ui.current > 0 && !ui.pending;
        let previous = card_button(
            ("ask-previous", row_id as usize),
            "上一题",
            previous_enabled,
            false,
            false,
            0,
            &previous_focus,
            palette,
        );
        let request_id = target.request_id.clone();
        nav = nav.child(if previous_enabled {
            activate(previous, cx, move |this, _, cx| {
                if this
                    .ask_ui
                    .get(&request_id)
                    .is_some_and(|state| state.pending || state.current == 0)
                {
                    return;
                }
                if let Some(state) = this.ask_ui.get_mut(&request_id) {
                    state.current = state.current.saturating_sub(1);
                    state.error = None;
                    cx.notify();
                }
            })
        } else {
            previous
        });

        if ui.current + 1 < target.questions.len() {
            let next_key = format!("ask-next:{}", target.request_id);
            let next_focus = self.focus_for(&next_key, cx);
            let next_enabled = !ui.pending;
            let next = card_button(
                ("ask-next", row_id as usize),
                "下一题",
                next_enabled,
                true,
                false,
                1,
                &next_focus,
                palette,
            );
            let request_id = target.request_id.clone();
            let max = target.questions.len().saturating_sub(1);
            nav = nav.child(if next_enabled {
                activate(next, cx, move |this, _, cx| {
                    if this
                        .ask_ui
                        .get(&request_id)
                        .is_some_and(|state| state.pending || state.current >= max)
                    {
                        return;
                    }
                    if let Some(state) = this.ask_ui.get_mut(&request_id) {
                        state.current = (state.current + 1).min(max);
                        state.error = None;
                        cx.notify();
                    }
                })
            } else {
                next
            });
        }

        let submit_key = format!("ask-submit:{}", target.request_id);
        let submit_focus = self.focus_for(&submit_key, cx);
        let submit_enabled = !ui.pending;
        let submit = card_button(
            ("ask-submit", row_id as usize),
            if ui.pending {
                "提交中…"
            } else {
                "提交回答"
            },
            submit_enabled,
            true,
            false,
            2,
            &submit_focus,
            palette,
        );
        let request_id = target.request_id.clone();
        let questions = target.questions.clone();
        nav = nav.child(if submit_enabled {
            activate(submit, cx, move |this, _, cx| {
                if this
                    .ask_ui
                    .get(&request_id)
                    .is_some_and(|state| state.pending)
                {
                    return;
                }
                let fields = questions
                    .iter()
                    .map(|question| {
                        this.text_field_for(
                            &format!("ask-custom:{request_id}:{}", question.question_id),
                            "自定义补充（可选）",
                            cx,
                        )
                    })
                    .collect::<Vec<_>>();
                let state = this.ask_ui.get(&request_id).cloned().unwrap_or_default();
                let mut answers = Vec::with_capacity(questions.len());
                for (index, question) in questions.iter().enumerate() {
                    let selected_option_ids = state
                        .selections
                        .get(&question.question_id)
                        .map(|selected| selected.iter().cloned().collect::<Vec<_>>())
                        .unwrap_or_default();
                    let custom_note = fields
                        .get(index)
                        .map(|field| field.read(cx).text().trim().to_owned())
                        .filter(|note| !note.is_empty());
                    if selected_option_ids.is_empty() && custom_note.is_none() {
                        let state = this.ask_ui.entry(request_id.clone()).or_default();
                        state.error = Some("每道题至少选择一个选项或填写自定义补充".to_owned());
                        cx.notify();
                        return;
                    }
                    answers.push(PendingUserInputAnswerItem {
                        question_id: question.question_id.clone(),
                        selected_option_ids,
                        custom_note,
                    });
                }
                let state = this.ask_ui.entry(request_id.clone()).or_default();
                state.pending = true;
                state.error = None;
                cx.emit(TimelineEvent::SubmitAsk {
                    request_id: request_id.clone(),
                    answers,
                });
                cx.notify();
            })
        } else {
            submit
        });

        card.child(nav)
    }
}

impl Render for TimelineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            soxu_ui::redraw::drawing(cx.entity_id());
            ASSISTANT_LAYOUTS.with_borrow_mut(BTreeMap::clear);
        }
        let palette = theme_state::current(cx).palette();
        let size = window.viewport_size();
        let canvas_width = self.measured_viewport_width.unwrap_or_else(|| {
            WorkbenchGeometry::for_logical_size(size.width.as_f32(), size.height.as_f32())
                .canvas_width
        });
        let available = self
            .measured_viewport_height
            .unwrap_or_else(|| fallback_viewport_height(size.height.as_f32()));
        self.sync_viewport_height(available);
        if let Some(offset) = self.scroll_request.take() {
            self.scroll_by(offset.as_f32() - self.scroll_offset);
        }
        let rail_layout = rail::layout(self.snapshot.turns().len(), available);
        // 导航轨与阅读列同排占宽，先扣除再钳制，避免 760px 固定宽度在中栏变窄时两侧溢出被裁。
        let rail_gutter = if rail_layout.visible {
            rail::RAIL_WIDTH_PX
        } else {
            0.0
        };
        let gutter = spacing::SPACE_4_PX;
        let measure = (canvas_width - rail_gutter - 2.0 * gutter)
            .clamp(0.0, crate::tokens::layout::TRANSCRIPT_MAX_WIDTH_PX);

        let (virtual_window, at_bottom) = {
            let metrics = &self.metrics;
            let total = metrics.total_height();
            let math = window::for_metrics(metrics, available, self.scroll_offset);
            (
                math,
                window::is_at_bottom(self.scroll_offset, total, available),
            )
        };
        self.scroll_offset = virtual_window.offset;
        self.active_turn = rail::active_turn_index(&self.turn_tops, self.scroll_offset, at_bottom);

        // 空态：与 M4 壳层保持一致的中栏引导页。
        if self.snapshot.rows().is_empty() {
            return div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .items_center()
                .justify_center()
                .bg(palette.surface_canvas)
                .child(
                    div()
                        .text_size(px(17.0))
                        .text_color(palette.text_secondary)
                        .child(text::CANVAS_EMPTY),
                );
        }

        // 对话列：限宽 760px，上下占位撑开滚动高度（虚拟列表）。
        // 可视区间只渲染窗口内行；整列按滚动偏移上移，顶部占位负责把首行
        // 放到它在完整对话流中的真实位置。缺少这一步时，首行会被推出容器，
        // 窗口越小越容易表现为整块空白。
        let mut column = div()
            .debug_selector(|| "timeline-content".into())
            .relative()
            .top(px(-self.scroll_offset))
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .max_w(px(measure));
        if let Some(label) = self.snapshot.live_steps() {
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .px(px(spacing::SPACE_3_PX))
                    .h(px(LIVE_STEPS_HEIGHT_PX))
                    .rounded(px(radius::RADIUS_SM_PX))
                    .bg(palette.surface_card_muted)
                    .text_size(px(12.0))
                    .text_color(palette.text_secondary)
                    .pb(px(TURN_GAP_PX))
                    .child(format!("● {label}")),
            );
        }
        let mut body = div().flex().flex_col().w_full();
        if virtual_window.top_spacer > 0.0 {
            body = body.child(div().h(px(virtual_window.top_spacer)));
        }
        let (start, window_rows) = {
            let rows = self.snapshot.rows();
            let start = virtual_window.first_row.min(rows.len());
            let end = virtual_window.end_row().min(rows.len());
            (start, rows.get(start..end).unwrap_or_default().to_vec())
        };
        let total_rows = self.snapshot.rows().len();
        let mut rows = div().flex().flex_col().w_full();
        for (index, row) in window_rows.iter().enumerate() {
            let global_index = start + index;
            let mut rendered = div()
                .debug_selector(move || format!("timeline-row:{global_index}"))
                .w_full()
                .min_w_0()
                .child(self.row_element(window, &palette, row, measure, cx));
            if global_index + 1 < total_rows {
                rendered = rendered.pb(px(TURN_GAP_PX));
            }
            rows = rows.child(rendered);
        }
        body = body.child(rows);
        if virtual_window.bottom_spacer > 0.0 {
            body = body.child(div().h(px(virtual_window.bottom_spacer)));
        }
        column = column.child(body);

        // 轮次导航轨：20px，右侧贴边，不挤占阅读列。
        let mut rail_ticks = div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .h(px(rail_layout.height));
        let turn_flags = self
            .snapshot
            .turns()
            .iter()
            .map(rail::TurnFlags::of)
            .collect::<Vec<_>>();
        for (index, flags) in turn_flags.into_iter().enumerate() {
            let (tone, tick_width) =
                rail::tick_style(index, self.active_turn, self.hovered_turn, flags);
            let color = tick_color(&palette, tone);
            let focus = self.focus_for(&format!("rail-tick:{index}"), cx);
            let focus_ring = palette.border_focus_ring;
            let tick = div()
                .id(("timeline-rail-tick", index))
                .track_focus(&focus)
                .tab_index(1000 + index as isize)
                .tab_stop(true)
                .focus_visible(move |style| style.bg(focus_ring))
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(format!("跳转到第 {} 轮", index + 1))
                .w(px(tick_width))
                .h(px(rail_layout.tick_height))
                .rounded(px(1.5))
                .bg(color);
            let tick = activate(tick, cx, move |this, _window, cx| {
                this.on_rail_tick_clicked(index, cx);
            });
            let slot = div()
                .id(("timeline-rail-slot", index))
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .w_full()
                .h(px(rail_layout.slot))
                .on_hover(cx.listener(move |this, hovering: &bool, _window, cx| {
                    if *hovering {
                        this.hovered_turn = Some(index);
                    } else if this.hovered_turn == Some(index) {
                        this.hovered_turn = None;
                    }
                    cx.notify();
                }))
                .child(tick);
            rail_ticks = rail_ticks.child(slot);
        }

        let hover_preview = self.hovered_turn.and_then(|index| {
            let turn = self.snapshot.turns().get(index)?;
            let geometry = hover_preview_geometry(index, &rail_layout, canvas_width, available)?;
            Some(
                div()
                    .absolute()
                    .left(px(geometry.left))
                    .top(px(geometry.top))
                    .w(px(geometry.width))
                    .h(px(geometry.height))
                    .overflow_hidden()
                    .rounded(px(radius::RADIUS_MD_PX))
                    .border_1()
                    .border_color(palette.border_strong)
                    .bg(palette.surface_floating)
                    .shadow_lg()
                    .px(px(spacing::SPACE_3_PX))
                    .py(px(spacing::SPACE_2_PX))
                    .flex()
                    .flex_col()
                    .gap(px(spacing::SPACE_1_5_PX))
                    .child(
                        div()
                            .text_size(px(typography::TEXT_CAPTION_PX))
                            .text_color(palette.text_tertiary)
                            .child(format!("第 {} 轮", index + 1)),
                    )
                    .child(
                        div()
                            .min_h_0()
                            .overflow_hidden()
                            .text_size(px(13.0))
                            .line_height(px(19.0))
                            .text_color(palette.text_primary)
                            .child(turn.prompt_preview.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(spacing::SPACE_1_PX))
                            .text_size(px(10.5))
                            .text_color(palette.text_tertiary)
                            .when(turn.needs_input, |meta| {
                                meta.child("待人工确认")
                                    .text_color(palette.semantic_warning)
                            })
                            .when_some(turn.checkpoint, |meta, ordinal| {
                                meta.child(format!("检查点 #{ordinal}"))
                            }),
                    ),
            )
        });

        let weak_view = cx.weak_entity();
        let view_id = cx.entity_id();
        let scroll_surface = TimelineScroll {
            viewport: px(available),
            maximum: px((self.metrics.total_height() - available).max(0.0)),
            offset: px(self.scroll_offset),
            requested: self.scroll_request.clone(),
        };

        div()
            .debug_selector(|| "timeline-viewport".into())
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(palette.surface_canvas)
            .child(
                div()
                    .relative()
                    .px(px(gutter))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .overflow_hidden()
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                        this.on_scroll(event, cx);
                    }))
                    .child(column)
                    .child(scrollbar::vertical(&scroll_surface, &self.scrollbar)),
            )
            .when(rail_layout.visible, |root| {
                root.child(
                    div()
                        .debug_selector(|| "timeline-rail".into())
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .w(px(rail::RAIL_WIDTH_PX))
                        .min_w(px(rail::RAIL_WIDTH_PX))
                        .h_full()
                        .flex_shrink_0()
                        .child(rail_ticks),
                )
            })
            .children(hover_preview)
            .child(PrepaintMeasure::new(
                move |bounds: gpui::Bounds<gpui::Pixels>,
                      window: &mut Window,
                      cx: &mut gpui::App| {
                    let height = bounds.size.height.as_f32();
                    let width = bounds.size.width.as_f32();
                    if height <= VIEWPORT_HEIGHT_EPSILON_PX || width <= f32::EPSILON {
                        return;
                    }
                    let changed = weak_view
                        .update(cx, |this, _| {
                            let height_changed =
                                this.measured_viewport_height.is_none_or(|previous| {
                                    (previous - height).abs() > VIEWPORT_HEIGHT_EPSILON_PX
                                });
                            let width_changed = this
                                .measured_viewport_width
                                .is_none_or(|previous| (previous - width).abs() > f32::EPSILON);
                            this.measured_viewport_height = Some(height);
                            this.measured_viewport_width = Some(width);
                            height_changed || width_changed
                        })
                        .unwrap_or(false);
                    if changed {
                        window.on_next_frame(move |_, cx| cx.notify(view_id));
                    }
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::model::TurnSnapshot;

    fn view_with(rows: Vec<TimelineRow>, turns: Vec<TurnSnapshot>) -> TimelineView {
        // 测试不需要 GPUI 上下文：直接构造结构体字段（同模块可见）。
        let snapshot = TimelineSnapshot::new(turns, rows, None);
        let expanded = HashMap::new();
        let (metrics, turn_tops) = layout_for(&snapshot, &expanded);
        let mut view = TimelineView {
            snapshot,
            cadence: StreamCadence::new(),
            scroll_offset: 0.0,
            scrollbar: ScrollbarState::new(),
            scroll_request: Rc::default(),
            viewport_height: 300.0,
            measured_viewport_height: Some(300.0),
            measured_viewport_width: Some(800.0),
            expanded,
            metrics,
            turn_tops,
            hovered_turn: None,
            active_turn: None,
            rail_focus: CardFocusScope::composer_level(0),
            approval_ui: BTreeMap::new(),
            ask_ui: BTreeMap::new(),
            text_fields: BTreeMap::new(),
            card_focuses: BTreeMap::new(),
        };
        view.rail_focus
            .set_target_count(view.snapshot.turns().len());
        view
    }

    fn row(id: RowId, kind: TimelineRowKind, lines: usize) -> TimelineRow {
        TimelineRow::new(id, kind, format!("第 {id} 行"), lines)
    }

    #[test]
    fn viewport_height_subtracts_chrome() {
        assert_eq!(
            fallback_viewport_height(800.0),
            800.0 - 48.0 - 30.0 - 40.0 - 112.0
        );
        // 极小窗口不出负值。
        assert_eq!(fallback_viewport_height(10.0), 0.0);
    }

    #[test]
    fn measured_height_change_preserves_tail_and_clamps_scrolled_view() {
        let rows = (0..40)
            .map(|i| row(i as RowId, TimelineRowKind::ToolCard, 1))
            .collect();
        let mut view = view_with(rows, Vec::new());
        assert!(view.jump_to_bottom());
        let total = view.metrics.total_height();

        assert!(view.sync_viewport_height(140.0));
        assert_eq!(view.viewport_height(), 140.0);
        assert!((view.scroll_offset() - (total - 140.0)).abs() < 1e-3);

        view.scroll_offset = 100.0;
        assert!(view.sync_viewport_height(420.0));
        assert_eq!(view.scroll_offset(), 100.0);
        assert!(!view.sync_viewport_height(420.2));

        assert!(view.sync_viewport_height(60.0));
        view.scroll_offset = total - 200.0;
        assert!(view.sync_viewport_height(420.0));
        assert!((view.scroll_offset() - (total - 420.0)).abs() < 1e-3);
    }

    #[test]
    fn scrolling_clamps_and_reports_change() {
        let rows = (0..40)
            .map(|i| row(i as RowId, TimelineRowKind::ToolCard, 1))
            .collect();
        let mut view = view_with(rows, Vec::new());
        let total = view.metrics.total_height();
        assert!(total > 300.0);

        // 向上滚动无变化（已在顶部）。
        assert!(!view.scroll_by(-50.0));
        assert_eq!(view.scroll_offset(), 0.0);
        // 向下滚动生效。
        assert!(view.scroll_by(120.0));
        assert_eq!(view.scroll_offset(), 120.0);
        // 超大滚动被钳制到 max_offset。
        assert!(view.scroll_by(99_999.0));
        let max_offset = total - view.viewport_height();
        assert!((view.scroll_offset() - max_offset).abs() < 1e-3);
        // 再向下滚动无变化。
        assert!(!view.scroll_by(10.0));
        // 已在底部：再跳底部无变化。
        assert!(!view.jump_to_bottom());
        // 回到顶部后跳底部生效。
        assert!(view.scroll_by(-99_999.0));
        assert!(view.jump_to_bottom());
    }

    #[test]
    fn jump_to_turn_uses_rail_geometry_and_rejects_out_of_range() {
        // 30 行 × 64px + 29 个轮次间距；6 轮分别从第 0/5/10/15/20/29 行开始。
        let rows: Vec<TimelineRow> = (0..30)
            .map(|i| row(i as RowId, TimelineRowKind::UserMessage, 0))
            .collect();
        let first_rows = [0_usize, 5, 10, 15, 20, 29];
        let turns: Vec<TurnSnapshot> = first_rows
            .iter()
            .enumerate()
            .map(|(index, first_row)| {
                TurnSnapshot::new(
                    index as u64 + 1,
                    index,
                    format!("第 {index} 轮"),
                    *first_row,
                )
            })
            .collect();
        let mut view = view_with(rows, turns);

        let total = view.metrics.total_height();
        assert_eq!(total, 30.0 * 64.0 + 29.0 * TURN_GAP_PX);
        let expected = rail::jump_offset(&view.turn_tops, 2, view.viewport_height(), total);
        assert_eq!(expected, Some(10.0 * (64.0 + TURN_GAP_PX)));
        assert!(view.jump_to_turn(2));
        assert_eq!(view.scroll_offset(), 880.0);
        assert_eq!(view.active_turn(), Some(2));

        // 末轮顶部超出 max_offset → 钳制。
        let expected_last = rail::jump_offset(&view.turn_tops, 5, view.viewport_height(), total)
            .expect("末轮应存在");
        assert!(view.jump_to_turn(5));
        assert_eq!(view.scroll_offset(), expected_last);
        assert_eq!(view.active_turn(), Some(5));

        // 越界轮次：保持原位置。
        let before = view.scroll_offset();
        assert!(!view.jump_to_turn(99));
        assert_eq!(view.scroll_offset(), before);
    }

    #[test]
    fn toggle_row_overrides_snapshot_default() {
        let base = row(1, TimelineRowKind::ToolCard, 528);
        let mut view = view_with(vec![base.clone()], Vec::new());
        assert!(!view.is_row_expanded(&base));
        assert!(view.toggle_row(1));
        assert!(view.is_row_expanded(&base));
        // 再切换回折叠。
        assert!(!view.toggle_row(1));
        assert!(!view.is_row_expanded(&base));
        // 未知行按折叠态处理，且可展开。
        let unknown = row(999, TimelineRowKind::ToolCard, 1);
        assert!(!view.is_row_expanded(&unknown));
        assert!(view.toggle_row(999));
    }

    #[test]
    fn expanding_row_recomputes_metrics_and_preserves_anchor_above_viewport() {
        let first = row(1, TimelineRowKind::ToolCard, 12);
        let second = row(2, TimelineRowKind::AssistantMessage, 20);
        let turns = vec![
            TurnSnapshot::new(1, 0, "第一轮", 0),
            TurnSnapshot::new(2, 1, "第二轮", 1),
        ];
        let mut view = view_with(vec![first, second], turns);
        let before_total = view.metrics.total_height();
        let before_second_top = view.turn_tops[1];
        view.scroll_offset = 50.0;

        assert!(view.toggle_row(1));
        assert!(view.metrics.total_height() > before_total);
        let delta = view.metrics.total_height() - before_total;
        assert!((view.scroll_offset - (50.0 + delta)).abs() < 1e-3);
        assert!((view.turn_tops[1] - (before_second_top + delta)).abs() < 1e-3);
    }

    #[test]
    fn hover_preview_is_clamped_inside_canvas() {
        let rail = rail::layout(5, 400.0);
        let first = hover_preview_geometry(0, &rail, 800.0, 400.0).expect("首轮应可预览");
        let last = hover_preview_geometry(4, &rail, 800.0, 400.0).expect("末轮应可预览");
        assert_eq!(first.width, HOVER_PREVIEW_WIDTH_PX);
        assert!(first.left >= HOVER_PREVIEW_MARGIN_PX);
        assert!(first.top >= HOVER_PREVIEW_MARGIN_PX);
        assert!(last.top + HOVER_PREVIEW_HEIGHT_PX <= 400.0 - HOVER_PREVIEW_MARGIN_PX + 1e-3);

        // 窄画布收窄浮窗且仍贴右留白，不越过左侧安全边距。
        let narrow = hover_preview_geometry(2, &rail, 360.0, 400.0).expect("窄画布仍应可预览");
        assert!(narrow.width < HOVER_PREVIEW_WIDTH_PX);
        assert!(narrow.left >= HOVER_PREVIEW_MARGIN_PX);
        // 时间线比浮窗本身还矮时不渲染，避免越过边界盖住输入舱。
        assert!(
            hover_preview_geometry(
                0,
                &rail,
                800.0,
                HOVER_PREVIEW_HEIGHT_PX + HOVER_PREVIEW_MARGIN_PX * 2.0 - 1.0,
            )
            .is_none()
        );
        // 不可见导航轨不产生浮窗。
        assert!(hover_preview_geometry(0, &rail::layout(2, 400.0), 800.0, 400.0).is_none());
    }

    #[test]
    fn stream_deltas_commit_at_most_once_per_window() {
        let mut view = view_with(Vec::new(), Vec::new());
        for at in 0..4_u64 {
            view.observe_delta(at, DeltaKind::Text, 16);
        }
        assert_eq!(view.cadence().pending().deltas, 4);
        assert!(view.commit_due(10));
        // 同一窗口内不重复提交，且没有新增量时为空提交（不重绘）。
        assert!(!view.commit_due(20));
        assert!(!view.commit_due(120));
        // 新窗口有新增量 → 允许提交。
        view.observe_delta(130, DeltaKind::ToolOutput, 32);
        assert!(view.commit_due(130));
    }
}
