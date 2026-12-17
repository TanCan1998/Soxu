//! 输入舱纯视图模型：权限、移交、芯片、遥测、变更摘要与回合生命周期。
//!
//! 该状态**不持有任何 I/O 句柄**，全部字段来自协议快照或用户交互；渲染层只读它，
//! 写命令一律经 [`crate::composer::ComposerEvent`] 交给壳层。

use soxu_protocol::{
    ActiveTurnBehavior, PermissionLevel, SessionTelemetryStats, TurnLifecycleState,
};

use crate::composer::changes::{ActionSink, ChangeSummary, ComposerAction};
use crate::composer::chips::ChipSet;
use crate::composer::handoff::{HandoffScopeToggle, HandoffState};
use crate::composer::keys::{KeyOutcome, KeyStroke, resolve_with_behavior};
use crate::composer::metrics::ComposerGeometry;
use crate::composer::permission::{CycleDirection, PermissionState};
use crate::composer::stats::{TelemetryView, UsageRing, telemetry_view};
use crate::layout::LayoutPlan;

/// 输入舱视图模型：组合权限、移交、芯片、遥测与草稿的纯内存状态。
#[derive(Clone, Debug, PartialEq)]
pub struct ComposerState {
    /// 6 档执行权限。
    pub permission: PermissionState,
    /// `@agent` 移交状态。
    pub handoff: HandoffState,
    /// 已挂载的上下文芯片。
    pub chips: ChipSet,
    /// 会话遥测快照。
    pub stats: SessionTelemetryStats,
    /// 工作树变更摘要。
    pub changes: ChangeSummary,
    /// 当前回合生命周期。
    pub phase: TurnLifecycleState,
    /// 当前选中的活跃回合投递模式（裸 `Enter` 运行中遵从该模式）。
    pub behavior: ActiveTurnBehavior,
    draft: String,
}

impl ComposerState {
    /// 空态输入舱：默认权限档位、未选移交、无芯片、零遥测、空闲回合。
    pub fn placeholder() -> Self {
        Self {
            permission: PermissionState::new(),
            handoff: HandoffState::new(),
            chips: ChipSet::new(),
            stats: SessionTelemetryStats::default(),
            changes: ChangeSummary::default(),
            phase: TurnLifecycleState::Idle,
            behavior: ActiveTurnBehavior::Queue,
            draft: String::new(),
        }
    }

    /// 当前草稿文本。
    pub fn draft(&self) -> &str {
        &self.draft
    }

    /// 覆写草稿文本。
    pub fn set_draft(&mut self, draft: impl Into<String>) {
        self.draft = draft.into();
    }

    /// 草稿是否为空（仅空白字符也视为空）。
    pub fn is_draft_empty(&self) -> bool {
        self.draft.trim().is_empty()
    }

    /// 裁决一次按键（委托 [`crate::composer::keys::resolve_with_behavior`]，纯逻辑可测）。
    pub fn handle_key(&self, stroke: &KeyStroke) -> KeyOutcome {
        resolve_with_behavior(stroke, self.phase, self.is_draft_empty(), self.behavior)
    }

    /// 点击变更摘要浮药丸：非空变更时记录聚焦 Diff 动作。
    ///
    /// 返回 `None` 表示没有变更、药丸不可点。
    pub fn activate_change_pill(&self) -> Option<ComposerAction> {
        if self.changes.is_empty() {
            return None;
        }
        let action = ComposerAction::FocusDiff;
        ActionSink::push(action.clone());
        Some(action)
    }

    /// 点击权限按钮 / `Alt+P`：循环到下一档并记录动作。
    pub fn cycle_permission(&mut self, direction: CycleDirection) -> PermissionLevel {
        let next = self.permission.cycle(direction);
        ActionSink::push(ComposerAction::CyclePermission);
        next
    }

    /// 翻转移交范围微开关并记录动作。
    pub fn toggle_handoff_scope(&mut self, toggle: HandoffScopeToggle) -> &'static str {
        self.handoff.toggle(toggle);
        let key = match toggle {
            HandoffScopeToggle::SummaryTurns => "summary_turns",
            HandoffScopeToggle::UncommittedDiffPaths => "uncommitted_diff_paths",
            HandoffScopeToggle::SpawnWorktree => "spawn_worktree",
        };
        ActionSink::push(ComposerAction::ToggleHandoffScope(key));
        key
    }

    /// 移除一枚上下文芯片并记录动作。
    pub fn remove_chip(&mut self, id: &str) -> bool {
        let removed = self.chips.remove(id);
        if removed {
            ActionSink::push(ComposerAction::RemoveChip(id.to_string()));
        }
        removed
    }

    /// 执行一条斜杠命令（本阶段仅记录内存动作，不触发任何 I/O）。
    pub fn run_slash_command(&mut self, name: &'static str) {
        ActionSink::push(ComposerAction::RunSlashCommand(name));
    }

    /// 上下文占用圆环快照。
    pub fn usage_ring(&self) -> UsageRing {
        UsageRing::from_stats(&self.stats)
    }

    /// 11 项遥测呈现状态（零值 → 空态）。
    pub fn telemetry(&self) -> TelemetryView {
        telemetry_view(&self.stats)
    }

    /// 按窗口宽度与布局计划推导几何。
    pub fn geometry(&self, window_width: f32, plan: &LayoutPlan) -> ComposerGeometry {
        ComposerGeometry::for_default_panels(window_width, plan)
    }
}

impl Default for ComposerState {
    fn default() -> Self {
        Self::placeholder()
    }
}
