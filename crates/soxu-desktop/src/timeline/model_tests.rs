//! 快照与保留策略测试（独立文件：避免把大段测试混进渲染体量统计）。

use std::collections::BTreeMap;

use super::*;
use crate::timeline::retention::{
    DEFAULT_RETENTION_MAX_BYTES, DEFAULT_RETENTION_MAX_TURNS, RETENTION_SUMMARY_ROW_ID,
    RetentionPolicy, TurnPins,
};
use crate::timeline::row::{RowTone, TimelineRowKind, estimate_height_px};
use crate::timeline::turn::{TurnId, TurnSnapshot};

fn row(id: RowId, kind: TimelineRowKind) -> TimelineRow {
    TimelineRow::new(id, kind, "行", 1)
}

fn snapshot() -> TimelineSnapshot {
    let rows = vec![
        row(0, TimelineRowKind::UserMessage),
        row(1, TimelineRowKind::AssistantMessage),
        row(2, TimelineRowKind::ToolCard),
        row(3, TimelineRowKind::Checkpoint),
        row(4, TimelineRowKind::UserMessage),
        row(5, TimelineRowKind::AssistantMessage),
    ];
    let turns = vec![
        TurnSnapshot::new(1, 0, "第一轮", 0),
        TurnSnapshot::new(2, 1, "第二轮", 4),
    ];
    TimelineSnapshot::new(turns, rows, None)
}

#[test]
fn snapshot_computes_metrics_once() {
    let snapshot = snapshot();
    assert_eq!(snapshot.rows().len(), 6);
    assert_eq!(snapshot.metrics().len(), 6);
    // 总高度 == 各行估算高度之和。
    let sum: f32 = snapshot
        .rows()
        .iter()
        .map(|r| r.estimated_height_px())
        .sum();
    assert_eq!(snapshot.metrics().total_height(), sum);
    assert_eq!(
        snapshot.metrics().height(0),
        crate::timeline::geometry::USER_TURN_HEIGHT_PX
            + crate::timeline::geometry::BODY_LINE_HEIGHT_PX
    );
}

#[test]
fn turn_tops_follow_first_row_offsets() {
    let snapshot = snapshot();
    let tops = snapshot.turn_tops();
    assert_eq!(tops.len(), 2);
    assert_eq!(tops[0], 0.0);
    // 第二轮从第 4 行开始 → 等于前 4 行高度之和。
    assert_eq!(tops[1], snapshot.metrics().top_of(4));
    assert!(tops[1] > tops[0]);
}

#[test]
fn pointer_equality_is_used_for_perf_invariant() {
    let a = snapshot();
    // 克隆快照共享同一份 Rc 存储 → 相等（O(1) 指针比较）。
    let b = a.clone();
    assert_eq!(a, b);
    assert!(a.shares_storage_with(&b));

    // 内容完全相同但重新构建 → 不相等（指针不同），这正是导航轨避免逐帧深比较的语义。
    let c = snapshot();
    assert_ne!(a, c);
    assert!(!a.shares_storage_with(&c));

    // 重置代次变更必须立即被观测到。
    let d = a.clone().with_reset_generation(7);
    assert_ne!(a, d);
    assert_eq!(d.reset_generation(), 7);
}

#[test]
fn live_steps_participates_in_equality() {
    let base = TimelineSnapshot::default();
    let with_steps = TimelineSnapshot::new(
        Vec::new(),
        Vec::new(),
        Some("实时步骤焦点 · 0/0 · 暂无步骤".to_string()),
    );
    assert_ne!(base, with_steps);
    assert_eq!(
        with_steps.live_steps(),
        Some("实时步骤焦点 · 0/0 · 暂无步骤")
    );
    assert_eq!(base.live_steps(), None);
}

#[test]
fn height_estimate_matches_row_module() {
    assert_eq!(
        estimate_height_px(TimelineRowKind::ToolCard, false, 99),
        crate::timeline::geometry::TOOL_CARD_FOLDED_HEIGHT_PX
    );
    assert_eq!(
        estimate_height_px(TimelineRowKind::Checkpoint, true, 99),
        crate::timeline::geometry::CHECKPOINT_ANCHOR_HEIGHT_PX
    );
}

#[test]
fn empty_snapshot_is_safe() {
    let empty = TimelineSnapshot::default();
    assert!(empty.metrics().is_empty());
    assert_eq!(empty.metrics().total_height(), 0.0);
    assert!(empty.turn_tops().is_empty());
    assert_eq!(empty.reset_generation(), 0);
    // 越界 first_row 不 panic，钳到总高度。
    let snapshot = TimelineSnapshot::new(
        vec![TurnSnapshot::new(1, 0, "越界", 999)],
        vec![row(0, TimelineRowKind::UserMessage)],
        None,
    );
    let tops = snapshot.turn_tops();
    assert_eq!(tops.len(), 1);
    assert_eq!(tops[0], snapshot.metrics().total_height());
}

// ---------- 保留上限（Issue #169） ----------

/// 构造夹具：`turn_count` 轮，每轮恰好一行用户消息，行标题长度 `title_len` 字节。
fn fixture(turn_count: usize, title_len: usize) -> (Vec<TurnSnapshot>, Vec<TimelineRow>) {
    let title = "回".repeat(title_len);
    let mut rows: Vec<TimelineRow> = Vec::with_capacity(turn_count);
    let mut turns: Vec<TurnSnapshot> = Vec::with_capacity(turn_count);
    for index in 0..turn_count {
        let mut source_row = row(index as RowId, TimelineRowKind::UserMessage);
        source_row.title = title.clone();
        rows.push(source_row);
        turns.push(TurnSnapshot::new(
            index as TurnId + 1,
            index,
            format!("第 {index} 轮"),
            index,
        ));
    }
    (turns, rows)
}

#[test]
fn retention_caps_ten_thousand_turns_by_default_policy() {
    let (turns, rows) = fixture(10_000, 8);
    let snapshot = TimelineSnapshot::new(turns, rows, None);

    assert_eq!(snapshot.retained_turns(), DEFAULT_RETENTION_MAX_TURNS);
    assert_eq!(
        snapshot.dropped_turns(),
        10_000 - DEFAULT_RETENTION_MAX_TURNS
    );
    assert!(
        snapshot.estimated_bytes() <= DEFAULT_RETENTION_MAX_BYTES,
        "估算字节 {} 超出 8 MiB 预算",
        snapshot.estimated_bytes()
    );

    // 摘要行只一条、位于列表头部，且记录的丢弃轮数与诊断一致。
    let summary_rows: Vec<&TimelineRow> = snapshot
        .rows()
        .iter()
        .filter(|row| row.id == RETENTION_SUMMARY_ROW_ID)
        .collect();
    assert_eq!(summary_rows.len(), 1, "摘要行数量必须为 1");
    assert_eq!(snapshot.rows()[0].id, RETENTION_SUMMARY_ROW_ID);
    assert_eq!(summary_rows[0].kind, TimelineRowKind::Checkpoint);
    assert_eq!(summary_rows[0].tone, RowTone::Handoff);

    let summary = snapshot.retention_summary().expect("应产生折叠摘要");
    assert_eq!(summary.dropped_turns, snapshot.dropped_turns());
    assert_eq!(summary.first_dropped_index, 0);
    assert_eq!(summary.last_dropped_index, 9_499);
    assert_eq!(summary_rows[0].title, summary.label());
    assert!(summary_rows[0].title.contains("9500"));

    // 保留的是最近 500 轮，首行紧跟摘要行，行与轮次映射仍连续。
    assert_eq!(snapshot.rows().len(), DEFAULT_RETENTION_MAX_TURNS + 1);
    assert_eq!(snapshot.turns()[0].index, 9_500);
    assert_eq!(snapshot.turns()[0].first_row, 1);
    assert_eq!(snapshot.turns().last().expect("非空").index, 9_999);
    for (offset, turn) in snapshot.turns().iter().enumerate() {
        assert_eq!(turn.first_row, offset + 1);
    }

    // 高度量与导航轨输入依旧自洽。
    assert_eq!(snapshot.metrics().len(), snapshot.rows().len());
    assert_eq!(snapshot.turn_tops().len(), snapshot.retained_turns());
    assert!(
        snapshot
            .turn_tops()
            .windows(2)
            .all(|pair| pair[1] >= pair[0])
    );
}

#[test]
fn retention_budget_binds_by_bytes_before_count() {
    // 每行 8 KiB 标题 → 字节预算先于 500 轮触底。
    let (turns, rows) = fixture(10_000, 8 * 1024);
    let snapshot = TimelineSnapshot::new(turns, rows, None);

    assert!(snapshot.retained_turns() > 0);
    assert!(
        snapshot.retained_turns() < DEFAULT_RETENTION_MAX_TURNS,
        "字节预算应先于条数上限生效，实际保留 {}",
        snapshot.retained_turns()
    );
    assert!(snapshot.estimated_bytes() <= DEFAULT_RETENTION_MAX_BYTES);
    assert_eq!(snapshot.dropped_turns(), 10_000 - snapshot.retained_turns());
    assert_eq!(
        snapshot
            .retention_summary()
            .expect("应产生折叠摘要")
            .dropped_turns,
        snapshot.dropped_turns()
    );
}

#[test]
fn retention_never_drops_live_pending_or_selected_turns() {
    let (mut turns, rows) = fixture(10_000, 8);
    // 最旧三轮都在裁剪区间内：进行中（pins.live）、待审批、当前选中（pins.selected）。
    turns[1] = turns[1].clone().with_needs_input(true);
    let pins = TurnPins::new(Some(1), Some(3));
    let snapshot = TimelineSnapshot::new_with_retention(
        turns,
        rows,
        None,
        BTreeMap::new(),
        RetentionPolicy::default(),
        pins,
    );

    let kept_ids: Vec<TurnId> = snapshot.turns().iter().map(|turn| turn.id).collect();
    assert!(kept_ids.contains(&1), "进行中轮次不得裁剪");
    assert!(kept_ids.contains(&2), "待审批轮次不得裁剪");
    assert!(kept_ids.contains(&3), "选中轮次不得裁剪");
    // 条数上限是「总保留量」：钉住的三轮也占配额，剩下 497 条来自尾部。
    assert_eq!(snapshot.retained_turns(), DEFAULT_RETENTION_MAX_TURNS);
    assert_eq!(snapshot.dropped_turns(), 9_500);
    let summary = snapshot.retention_summary().expect("应产生折叠摘要");
    assert_eq!(summary.first_dropped_index, 3);
    assert_eq!(summary.last_dropped_index, 9_502);
    assert_eq!(summary.dropped_turns, snapshot.dropped_turns());
    // 尾部保留从第 9503 轮开始，钉住轮次原地保留且行序单调。
    let tail_start = snapshot
        .turns()
        .iter()
        .position(|turn| turn.index == 9_503)
        .expect("尾部区间应从第 9503 轮开始");
    assert_eq!(tail_start, 3);
    assert_eq!(snapshot.rows().len(), DEFAULT_RETENTION_MAX_TURNS + 1);
    let rows_len = snapshot.rows().len();
    assert!(
        snapshot
            .turns()
            .windows(2)
            .all(|pair| pair[0].first_row < pair[1].first_row)
    );
    assert!(snapshot.turns().last().expect("非空").first_row < rows_len);
}

#[test]
fn retention_always_keeps_the_newest_turn() {
    let (turns, rows) = fixture(600, 8);
    // 故意把条数预算压到 0：最新一轮仍必须保留，否则时间线会变空。
    let snapshot = TimelineSnapshot::new_with_retention(
        turns,
        rows,
        None,
        BTreeMap::new(),
        RetentionPolicy {
            max_turns: 0,
            max_bytes: usize::MAX,
        },
        TurnPins::default(),
    );
    assert_eq!(snapshot.retained_turns(), 1);
    assert_eq!(snapshot.dropped_turns(), 599);
    assert_eq!(snapshot.turns()[0].index, 599);
    assert_eq!(snapshot.rows().len(), 2);
}

#[test]
fn unlimited_policy_keeps_input_storage_and_first_rows() {
    let (turns, rows) = fixture(600, 8);
    let snapshot = TimelineSnapshot::new_with_retention(
        turns,
        rows,
        None,
        BTreeMap::new(),
        RetentionPolicy::unlimited(),
        TurnPins::default(),
    );
    assert_eq!(snapshot.retained_turns(), 600);
    assert_eq!(snapshot.dropped_turns(), 0);
    assert!(snapshot.retention_summary().is_none());
    assert_eq!(snapshot.rows().len(), 600);
    assert!(
        snapshot
            .rows()
            .iter()
            .all(|row| row.id != RETENTION_SUMMARY_ROW_ID),
        "未裁剪时不得插入摘要行"
    );
    // `first_row` 保持原值（无摘要行偏移）。
    for (index, turn) in snapshot.turns().iter().enumerate() {
        assert_eq!(turn.first_row, index);
    }
}

#[test]
fn retention_projects_prior_summary_without_dropping_another_turn() {
    let source = snapshot();
    let mut turns = source.turns().to_vec();
    turns[0].index = 9;
    turns[1].index = 10;
    let prior = RetentionSummary {
        dropped_turns: 4,
        first_dropped_index: 0,
        last_dropped_index: 8,
    };
    let snapshot = TimelineSnapshot::new_with_retention_and_prior(
        turns,
        source.rows().to_vec(),
        None,
        BTreeMap::new(),
        RetentionPolicy::unlimited(),
        TurnPins::default(),
        Some(prior.clone()),
    );

    assert_eq!(snapshot.retained_turns(), 2);
    assert_eq!(snapshot.dropped_turns(), 4);
    assert_eq!(snapshot.retention_summary(), Some(&prior));
    assert_eq!(snapshot.rows()[0].id, RETENTION_SUMMARY_ROW_ID);
    assert_eq!(snapshot.rows()[0].title, prior.label());
    assert_eq!(&snapshot.rows()[1..], source.rows());
    assert_eq!(snapshot.turns()[0].first_row, 1);
    assert_eq!(snapshot.turns()[1].first_row, 5);
    assert_eq!(snapshot.turn_tops()[1], snapshot.metrics().top_of(5));
    assert_eq!(
        snapshot.estimated_bytes(),
        source.estimated_bytes()
            + crate::timeline::retention::estimate_row_bytes(&snapshot.rows()[0])
    );
}

#[test]
fn retention_merges_prior_and_new_drops_into_one_row() {
    let (mut turns, mut rows) = fixture(4, 8);
    turns[0].index = 3;
    turns[1].index = 5;
    turns[2].index = 11;
    turns[3].index = 12;
    rows.insert(3, row(42, TimelineRowKind::AssistantMessage));
    turns[3].first_row += 1;
    let snapshot = TimelineSnapshot::new_with_retention_and_prior(
        turns,
        rows,
        None,
        BTreeMap::new(),
        RetentionPolicy::new(2, usize::MAX),
        TurnPins::default(),
        Some(RetentionSummary {
            dropped_turns: 4,
            first_dropped_index: 4,
            last_dropped_index: 10,
        }),
    );

    assert_eq!(snapshot.dropped_turns(), 6);
    assert_eq!(
        snapshot.retention_summary(),
        Some(&RetentionSummary {
            dropped_turns: 6,
            first_dropped_index: 3,
            last_dropped_index: 10,
        })
    );
    assert_eq!(
        snapshot.rows().iter().map(|row| row.id).collect::<Vec<_>>(),
        [RETENTION_SUMMARY_ROW_ID, 2, 42, 3]
    );
    assert_eq!(snapshot.turns()[0].first_row, 1);
    assert_eq!(snapshot.turns()[1].first_row, 3);
    assert_eq!(snapshot.turn_tops()[1], snapshot.metrics().top_of(3));
}

#[test]
fn retention_discards_interaction_targets_for_folded_rows() {
    let (turns, rows) = fixture(3, 8);
    let targets = (0..3)
        .map(|id| {
            (
                id,
                TimelineRowTarget::Checkpoint {
                    checkpoint_id: id.to_string(),
                },
            )
        })
        .collect();
    let snapshot = TimelineSnapshot::new_with_retention(
        turns,
        rows,
        None,
        targets,
        RetentionPolicy::new(1, usize::MAX),
        TurnPins::default(),
    );
    assert!(snapshot.target(0).is_none());
    assert!(snapshot.target(1).is_none());
    assert!(snapshot.target(2).is_some());
}
