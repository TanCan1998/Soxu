//! 时间线视图模型快照（内存视图输入，不做任何 I/O）。
//!
//! 数据来源是 Issue #129 约定的「内存视图模型/快照」：本模块只描述一条已经渲染
//! 就绪的对话流快照，不含 daemon、SQLite、Git 或子进程调用（渲染线程零阻塞铁律）。
//!
//! **逐帧性能不变量**（`pages/01-desktop-workbench.md` §7.1）：导航轨快照只允许
//! `Rc::ptr_eq` 做 `O(1)` 指针相等性比较，禁止每帧深度遍历消息切片。因此
//! [`TimelineSnapshot`] 的 `PartialEq` 对 `turns` / `rows` 走指针比较，
//! 行高度量与轮次顶部偏移在快照构建时**一次性**算好，渲染循环不再重算。
//!
//! 分层（Wave C 拆解后）：
//!
//! | 子模块 | 职责 |
//! | :--- | :--- |
//! | [`crate::timeline::geometry`] | 行高/间距/卡片几何常量 |
//! | [`crate::timeline::row`] | 行类别、视觉语义、行结构与高度估算 |
//! | [`crate::timeline::row_target`] | 工具卡/审批卡/提问卡/检查点只读目标 |
//! | [`crate::timeline::turn`] | 轮次导航摘要 |
//! | [`crate::timeline::retention`] | 条数 + 字节双预算裁剪与折叠摘要 |
//!
//! 本模块保留快照本身，并把上述类型原样再导出，保证既有 `model::*` 路径不漂移。

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::timeline::retention::apply_retention;
use crate::timeline::window::RowMetrics;

pub use crate::timeline::geometry::{
    APPROVAL_CARD_EXPANDED_HEIGHT_PX, APPROVAL_CARD_HEIGHT_PX, ASK_OPTION_HEIGHT_PX,
    ASSISTANT_HEADER_HEIGHT_PX, BODY_LINE_HEIGHT_PX, CHECKPOINT_ANCHOR_HEIGHT_PX,
    DETAIL_LINE_HEIGHT_PX, LIVE_STEPS_HEIGHT_PX, RAIL_HOVER_PREVIEW_GAP_PX,
    RAIL_HOVER_PREVIEW_HEIGHT_PX, RAIL_HOVER_PREVIEW_MARGIN_PX, RAIL_HOVER_PREVIEW_WIDTH_PX,
    REASONING_PULSE_HEIGHT_PX, RESOLVE_COLLAPSE_MS, TOOL_CARD_FOLDED_HEIGHT_PX,
    TOOL_DETAIL_MAX_HEIGHT_PX, TOOL_ICON_TILE_PX, TURN_GAP_PX, USER_TURN_HEIGHT_PX,
};
pub use crate::timeline::retention::{
    DEFAULT_RETENTION_MAX_BYTES, DEFAULT_RETENTION_MAX_TURNS, RETENTION_SUMMARY_ROW_ID,
    RetentionPolicy, RetentionStats, RetentionSummary, TurnPins,
};
pub use crate::timeline::row::{RowId, RowTone, TimelineRow, TimelineRowKind, estimate_height_px};
pub use crate::timeline::row_target::{
    ApprovalTarget, AskTarget, AskTargetOption, AskTargetQuestion, TimelineRowTarget, ToolKind,
    ToolTarget,
};
pub use crate::timeline::turn::{TurnId, TurnSnapshot};

/// 一次渲染就绪的对话流快照。
///
/// 构建时一次性算好行高度量 [`RowMetrics`] 与轮次顶部偏移，渲染循环只做只读访问；
/// 同一时机按 [`RetentionPolicy`] 裁剪旧轮次并折叠为一条摘要行。
#[derive(Clone, Debug)]
pub struct TimelineSnapshot {
    turns: Rc<Vec<TurnSnapshot>>,
    rows: Rc<Vec<TimelineRow>>,
    targets: Rc<BTreeMap<RowId, TimelineRowTarget>>,
    metrics: Rc<RowMetrics>,
    turn_tops: Rc<Vec<f32>>,
    live_steps: Option<String>,
    reset_generation: u64,
    retention: RetentionStats,
    retention_summary: Option<RetentionSummary>,
}

impl PartialEq for TimelineSnapshot {
    /// 逐帧热路径：只比较指针与重置代次（`pages/01-desktop-workbench.md` §7.1）。
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.turns, &other.turns)
            && Rc::ptr_eq(&self.rows, &other.rows)
            && Rc::ptr_eq(&self.targets, &other.targets)
            && self.reset_generation == other.reset_generation
            && self.live_steps == other.live_steps
    }
}

impl Eq for TimelineSnapshot {}

impl Default for TimelineSnapshot {
    fn default() -> Self {
        Self::new(Vec::new(), Vec::new(), None)
    }
}

impl TimelineSnapshot {
    /// 由轮次、行与可选的 `LiveSteps` 单行文案构建快照（应用默认保留策略）。
    pub fn new(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
    ) -> Self {
        Self::new_with_targets(turns, rows, live_steps, BTreeMap::new())
    }

    /// 构建带行交互目标的时间线快照。
    pub fn new_with_targets(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
        targets: BTreeMap<RowId, TimelineRowTarget>,
    ) -> Self {
        Self::new_with_retention(
            turns,
            rows,
            live_steps,
            targets,
            RetentionPolicy::default(),
            TurnPins::default(),
        )
    }

    /// 带显式保留策略与「永不裁剪」提示构建快照。
    pub fn new_with_retention(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
        targets: BTreeMap<RowId, TimelineRowTarget>,
        policy: RetentionPolicy,
        pins: TurnPins,
    ) -> Self {
        Self::new_with_retention_and_prior(turns, rows, live_steps, targets, policy, pins, None)
    }

    /// 在当前轮次之前透传上游已折叠的历史，合并为唯一一条摘要行。
    pub fn new_with_retention_and_prior(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
        targets: BTreeMap<RowId, TimelineRowTarget>,
        policy: RetentionPolicy,
        pins: TurnPins,
        prior_summary: Option<RetentionSummary>,
    ) -> Self {
        let (turns, rows, retention, retention_summary) =
            apply_retention(turns, rows, policy, pins, prior_summary);
        Self::from_parts(
            turns,
            rows,
            live_steps,
            targets,
            retention,
            retention_summary,
        )
    }

    fn from_parts(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
        mut targets: BTreeMap<RowId, TimelineRowTarget>,
        retention: RetentionStats,
        retention_summary: Option<RetentionSummary>,
    ) -> Self {
        if !targets.is_empty() {
            let retained_ids: BTreeSet<_> = rows.iter().map(|row| row.id).collect();
            targets.retain(|id, _| retained_ids.contains(id));
        }
        let metrics =
            RowMetrics::from_heights(rows.iter().map(TimelineRow::estimated_height_px).collect());
        let turn_tops = turns
            .iter()
            .map(|turn| metrics.top_of(turn.first_row))
            .collect();
        Self {
            turns: Rc::new(turns),
            rows: Rc::new(rows),
            targets: Rc::new(targets),
            metrics: Rc::new(metrics),
            turn_tops: Rc::new(turn_tops),
            live_steps,
            reset_generation: 0,
            retention,
            retention_summary,
        }
    }

    /// 重置代次（会话切换时递增，导航轨据此清空悬停/焦点缓存）。
    pub fn with_reset_generation(mut self, generation: u64) -> Self {
        self.reset_generation = generation;
        self
    }

    /// 重置代次。
    pub fn reset_generation(&self) -> u64 {
        self.reset_generation
    }

    /// 轮次列表。
    pub fn turns(&self) -> &[TurnSnapshot] {
        &self.turns
    }

    /// 行列表。
    pub fn rows(&self) -> &[TimelineRow] {
        &self.rows
    }

    /// 行列表的共享指针（`gpui::list` 逐项渲染闭包零拷贝持有）。
    pub fn rows_rc(&self) -> Rc<Vec<TimelineRow>> {
        self.rows.clone()
    }

    /// 指定行的交互目标。
    pub fn target(&self, row_id: RowId) -> Option<&TimelineRowTarget> {
        self.targets.get(&row_id)
    }

    /// 行高度量（构建时算好）。
    pub fn metrics(&self) -> &RowMetrics {
        &self.metrics
    }

    /// 各轮次顶部偏移（px）。
    pub fn turn_tops(&self) -> &[f32] {
        &self.turn_tops
    }

    /// `LiveSteps` 折叠态单行文案（`None` 表示本次没有实时步骤）。
    pub fn live_steps(&self) -> Option<&str> {
        self.live_steps.as_deref()
    }

    /// 与另一份快照共享同一 `turns` / `rows` 指针（导航轨 `O(1)` 复用判定）。
    pub fn shares_storage_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.turns, &other.turns) && Rc::ptr_eq(&self.rows, &other.rows)
    }

    /// 保留策略诊断（仅调试面板与测试使用，不进协议）。
    pub fn retention(&self) -> RetentionStats {
        self.retention
    }

    /// 实际保留的轮次数。
    pub fn retained_turns(&self) -> usize {
        self.retention.retained_turns
    }

    /// 被折叠的轮次数（未裁剪时为 0）。
    pub fn dropped_turns(&self) -> usize {
        self.retention.dropped_turns
    }

    /// 保留模型的估算字节数。
    pub fn estimated_bytes(&self) -> usize {
        self.retention.estimated_bytes
    }

    /// 折叠摘要（未裁剪时为 `None`）。
    pub fn retention_summary(&self) -> Option<&RetentionSummary> {
        self.retention_summary.as_ref()
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
