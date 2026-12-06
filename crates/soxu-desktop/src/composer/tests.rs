//! 输入舱视图模型（`ComposerState`）与模块级约定的单测。

use super::*;
use soxu_protocol::{HandoffSelection, PermissionLevel, TurnLifecycleState};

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
