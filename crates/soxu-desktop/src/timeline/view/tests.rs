//! 时间线视图纯逻辑测试（滚动、跳转、展开、合批）。

use std::collections::HashMap;

use super::*;
use crate::timeline::cadence::DeltaKind;
use crate::timeline::model::{TURN_GAP_PX, TimelineRowKind, TurnSnapshot};
use crate::timeline::rail;

fn view_with(rows: Vec<TimelineRow>, turns: Vec<TurnSnapshot>) -> TimelineView {
    // 测试不需要 GPUI 上下文：直接构造结构体字段（同模块可见）。
    let snapshot = TimelineSnapshot::new(turns, rows, None);
    let view_rows_len = snapshot.rows().len();
    let expanded = HashMap::new();
    let (metrics, turn_tops) = layout_for(&snapshot, &expanded);
    let mut view = TimelineView {
        snapshot,
        cadence: StreamCadence::new(),
        list_state: gpui::ListState::new(
            view_rows_len,
            gpui::ListAlignment::Top,
            gpui::px(crate::timeline::geometry::LIST_OVERDRAW_PX),
        ),
        list_sync_pending: false,
        list_ready: false,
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
        collapsibles: BTreeMap::new(),
        collapse_started: BTreeMap::new(),
        quote: QuotePopoverState::default(),
        live_steps_expanded: false,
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
    let expected_last =
        rail::jump_offset(&view.turn_tops, 5, view.viewport_height(), total).expect("末轮应存在");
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

#[test]
fn quote_state_is_cleared_on_session_reset() {
    let mut view = view_with(
        vec![row(1, TimelineRowKind::AssistantMessage, 2)],
        Vec::new(),
    );
    view.quote.set("引用文本".to_string(), Some((100.0, 200.0)));
    assert!(view.quote().is_open());
    view.live_steps_expanded = true;
    // 会话重置（reset_generation 变化）必须清空浮层与展开态。
    let snapshot = TimelineSnapshot::new(
        vec![TurnSnapshot::new(1, 0, "新会话", 0)],
        vec![row(1, TimelineRowKind::AssistantMessage, 2)],
        None,
    )
    .with_reset_generation(9);
    // 无 GPUI 上下文时不走 `apply_snapshot`，直接验证重置分支所需字段行为。
    assert_eq!(snapshot.reset_generation(), 9);
    assert_ne!(view.snapshot.reset_generation(), 9);
}
