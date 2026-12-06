//! 输入舱视图模型（`ComposerState`）与模块级约定的单测。

use super::*;
use crate::layout::LayoutPlan;
use soxu_protocol::{ContextUsageBand, HandoffSelection, PermissionLevel, TurnLifecycleState};

/// 空态：无变更时药丸不可点，权限为默认档位，遥测为空态。
#[test]
fn placeholder_state_is_empty() {
    let state = ComposerState::placeholder();
    assert_eq!(state.phase, TurnLifecycleState::Idle);
    assert_eq!(state.permission.current(), PermissionLevel::default());
    assert!(state.changes.is_empty());
    assert!(state.chips.is_empty());
    assert!(!state.handoff.is_active());
    assert!(state.telemetry().is_empty());
    assert!(state.is_draft_empty());
    assert!(state.activate_change_pill().is_none());
}

/// 有变更时点击药丸记录聚焦 Diff 动作，并映射到 `ReviewDiff` 焦点层。
#[test]
fn change_pill_records_focus_diff_action() {
    let _guard = crate::composer::changes::sink_test_lock();
    ActionSink::clear();
    let mut state = ComposerState::placeholder();
    state.changes = ChangeSummary::new(3, 47, 4);
    state.handoff.set_diff_file_count(3);

    let action = state.activate_change_pill().expect("有变更时药丸应可点");
    assert_eq!(action, ComposerAction::FocusDiff);
    assert_eq!(
        action.focus_target(),
        Some(crate::focus::FocusLayer::ReviewDiff)
    );
    assert_eq!(ActionSink::snapshot(), vec![ComposerAction::FocusDiff]);
    ActionSink::clear();
}

/// 权限按钮循环：6 档按顺序推进并逐次记录动作。
#[test]
fn permission_button_cycles_and_records() {
    let _guard = crate::composer::changes::sink_test_lock();
    ActionSink::clear();
    let mut state = ComposerState::placeholder();
    assert_eq!(
        state.cycle_permission(CycleDirection::Forward),
        PermissionLevel::AutoEdit
    );
    assert_eq!(
        state.cycle_permission(CycleDirection::Backward),
        PermissionLevel::Ask
    );
    assert_eq!(
        ActionSink::snapshot(),
        vec![
            ComposerAction::CyclePermission,
            ComposerAction::CyclePermission
        ]
    );
    ActionSink::clear();
}

/// 草稿非空但只有空白字符时仍视为空。
#[test]
fn whitespace_draft_is_empty() {
    let mut state = ComposerState::placeholder();
    state.set_draft("   \n\t ");
    assert!(state.is_draft_empty());
    state.set_draft("跑完单测后更新认知索引");
    assert!(!state.is_draft_empty());
    assert_eq!(
        state.handle_key(&KeyStroke::enter()),
        KeyOutcome::Submit(SubmitIntent::NewTurn)
    );
}

/// IME 组合期的 Enter 在状态层同样不提交。
#[test]
fn ime_enter_does_not_submit_from_state() {
    let mut state = ComposerState::placeholder();
    state.set_draft("中文");
    assert_eq!(
        state.handle_key(&KeyStroke::ime_enter()),
        KeyOutcome::ConsumedByIme
    );
    assert_eq!(
        state.handle_key(&KeyStroke::shift_enter()),
        KeyOutcome::InsertNewline
    );
}

/// 芯片移除记录动作；不存在时返回 false 且不记录。
#[test]
fn removing_chip_records_action() {
    let _guard = crate::composer::changes::sink_test_lock();
    ActionSink::clear();
    let mut state = ComposerState::placeholder();
    state
        .chips
        .push(code_chip("chip-1", "crates/soxu-core/src/lib.rs", 1, 9));

    assert!(state.remove_chip("chip-1"));
    assert!(!state.remove_chip("chip-1"));
    assert_eq!(
        ActionSink::snapshot(),
        vec![ComposerAction::RemoveChip("chip-1".to_string())]
    );
    ActionSink::clear();
}

/// 移交范围微开关翻转记录动作并改变范围契约。
#[test]
fn handoff_scope_toggle_records_action() {
    let _guard = crate::composer::changes::sink_test_lock();
    ActionSink::clear();
    let mut state = ComposerState::placeholder();
    state.handoff.select(HandoffSelection {
        target_agent: "codex".to_string(),
        target_model: "gpt-6.2-sol".to_string(),
        target_thinking: None,
    });

    assert_eq!(
        state.toggle_handoff_scope(HandoffScopeToggle::SpawnWorktree),
        "spawn_worktree"
    );
    assert!(state.handoff.scope().spawn_worktree);
    assert_eq!(
        ActionSink::snapshot(),
        vec![ComposerAction::ToggleHandoffScope("spawn_worktree")]
    );
    ActionSink::clear();
}

/// 几何常量登记：非令牌尺寸集中在 `spec`，令牌尺寸来自 tokens。
#[test]
fn spec_geometry_stays_within_design_contract() {
    assert_eq!(spec::EDITOR_MIN_HEIGHT_PX, 44.0);
    assert_eq!(spec::EDITOR_MAX_HEIGHT_PX, 220.0);
    assert_eq!(spec::POPOVER_GAP_PX, 8.0);
    assert_eq!(QUEUE_INSET_PX, 12.0);
    assert!(!crate::composer::text::placeholder().is_empty());
}

/// 几何联动：同一窗口宽度下输入舱与对话流取值完全一致，且钳制 760px。
#[test]
fn geometry_is_synchronized_with_transcript() {
    let wide = LayoutPlan::for_width(1600.0);
    let geometry = ComposerState::placeholder().geometry(1600.0, &wide);
    assert_eq!(geometry.content_width, SYNC_CONTENT_MAX_WIDTH_PX);
    assert_eq!(
        geometry.content_width,
        crate::composer::metrics::synchronized_content_width(
            1600.0,
            &wide,
            crate::tokens::layout::SIDEBAR_DEFAULT_PX,
            crate::tokens::layout::INSPECTOR_DEFAULT_PX,
        )
    );

    let narrow = LayoutPlan::for_width(820.0);
    let narrow_geometry = ComposerState::placeholder().geometry(820.0, &narrow);
    assert_eq!(narrow_geometry.content_width, 788.0_f32.min(760.0));
}

/// 遥测为空时圆环为绿档空态，不为空时按分档着色。
#[test]
fn ring_follows_telemetry() {
    let mut state = ComposerState::placeholder();
    assert_eq!(state.usage_ring().band, ContextUsageBand::SafeGreen);
    assert!(state.usage_ring().is_empty());

    state.stats.context_window_limit = 100_000;
    state.stats.used_context_tokens = 88_000;
    state.stats.turns = 1;
    assert_eq!(state.usage_ring().band, ContextUsageBand::DangerRed);
    assert_eq!(state.usage_ring().label(), "88.0%");
    assert_eq!(state.telemetry().len(), 11);
}

/// 斜杠命令过滤在状态层可用（纯内存，不触发 I/O 动作）。
#[test]
fn slash_command_filter_available_without_actions() {
    let _guard = crate::composer::changes::sink_test_lock();
    ActionSink::clear();
    let hits = filter_slash_commands("/pl");
    assert_eq!(hits.first().map(|c| c.name), Some("/plan"));
    assert!(ActionSink::snapshot().is_empty());
}
