use super::super::build::{accumulate_target_bytes, accumulate_tool_lines, build_snapshot};
use super::super::schema::*;
use super::super::{FIXTURE_VERSION, MAX_PREVIEW_TARGET_TEXT_BYTES, MAX_PREVIEW_TOOL_LINES};
use crate::timeline::model::{RETENTION_SUMMARY_ROW_ID, RowId, TimelineRowTarget};
use std::collections::HashSet;

fn turn_fx(id: u64, index: usize, first_row: usize, needs_input: bool) -> TurnFixture {
    TurnFixture {
        id,
        index,
        prompt_preview: format!("turn-{index}"),
        first_row,
        needs_input,
        checkpoint: None,
    }
}

fn row_fx(
    id: u64,
    kind: RowKindFixture,
    tool: Option<ToolPreviewFixture>,
    approval: Option<ApprovalPreviewFixture>,
) -> RowFixture {
    RowFixture {
        id,
        kind,
        expanded: tool.is_some() || approval.is_some(),
        title: format!("r-{id}"),
        subtitle: None,
        body_lines: 1,
        tone: ToneFixture::Neutral,
        tool,
        approval,
    }
}

fn tool_fx(pseudo: Vec<String>, preview: Vec<String>) -> ToolPreviewFixture {
    ToolPreviewFixture {
        kind: ToolKindFixture::Terminal,
        intent: String::new(),
        pseudo_lines: pseudo,
        summary: String::new(),
        preview_lines: preview,
    }
}

fn approval_fx(approval_id: &str, command: String) -> ApprovalPreviewFixture {
    ApprovalPreviewFixture {
        approval_id: approval_id.to_owned(),
        command,
        tool_label: String::new(),
        branch: String::new(),
        warning: String::new(),
        source: String::new(),
        created_at: String::new(),
    }
}

#[test]
fn retention_prunes_targets_for_dropped_rows_and_keeps_retained_targets() {
    let mut turns = Vec::with_capacity(520);
    let mut rows = Vec::with_capacity(523);
    let t_row = |id, tag| {
        row_fx(
            id,
            RowKindFixture::ToolCard,
            Some(tool_fx(
                vec![format!("demo-{tag}")],
                vec![format!("out-{tag}")],
            )),
            None,
        )
    };
    let a_row = |id, tag| {
        row_fx(
            id,
            RowKindFixture::ApprovalGate,
            None,
            Some(approval_fx(&format!("pa-{tag}"), format!("noop-{tag}"))),
        )
    };

    // 第 1 轮（未钉住，将被裁剪）带工具与审批目标；第 2 轮 needs_input 保留；第 3 轮 pin 保留。
    turns.push(turn_fx(1, 0, 0, false));
    rows.extend([t_row(1, "drop-t"), a_row(2, "drop-a")]);
    turns.push(turn_fx(2, 1, rows.len(), true));
    rows.push(a_row(3, "keep-input"));
    turns.push(turn_fx(3, 2, rows.len(), false));
    rows.push(t_row(4, "keep-pin"));
    let mut next_id = 5u64;
    for index in 3..519usize {
        turns.push(turn_fx(index as u64 + 1, index, rows.len(), false));
        rows.push(row_fx(next_id, RowKindFixture::UserMessage, None, None));
        next_id += 1;
    }
    turns.push(turn_fx(520, 519, rows.len(), false));
    let (last_tool, last_approval) = (next_id, next_id + 1);
    rows.extend([t_row(last_tool, "last-t"), a_row(last_approval, "last-a")]);

    let snapshot = build_snapshot(FixtureFile {
        version: FIXTURE_VERSION,
        turns,
        rows,
        live_steps: None,
        pins: PinsFixture {
            live_turn: None,
            selected_turn: Some(3),
        },
    })
    .expect("超轮次上限的带类型化目标夹具应构建成功");

    assert!(snapshot.dropped_turns() > 0 && snapshot.retained_turns() <= 500);
    assert_eq!(snapshot.dropped_turns() + snapshot.retained_turns(), 520);
    let retained_ids: HashSet<RowId> = snapshot.rows().iter().map(|r| r.id).collect();
    for dropped in [1u64, 2u64] {
        assert!(!retained_ids.contains(&dropped));
        assert!(
            snapshot.target(dropped).is_none(),
            "已裁剪行 {dropped} 不得残留 target"
        );
    }
    assert!(matches!(
        snapshot.target(3),
        Some(TimelineRowTarget::Approval(_))
    ));
    assert!(matches!(
        snapshot.target(4),
        Some(TimelineRowTarget::Tool(_))
    ));
    assert!(matches!(
        snapshot.target(last_tool),
        Some(TimelineRowTarget::Tool(_))
    ));
    assert!(matches!(
        snapshot.target(last_approval),
        Some(TimelineRowTarget::Approval(_))
    ));
}

#[test]
fn rejects_preview_targets_exceeding_explicit_budget_without_overflow() {
    let over = "x".repeat(MAX_PREVIEW_TARGET_TEXT_BYTES + 1);
    let half = MAX_PREVIEW_TARGET_TEXT_BYTES / 2;
    let t = |id, p, q| row_fx(id, RowKindFixture::ToolCard, Some(tool_fx(p, q)), None);
    let a = |id, aid, c| {
        row_fx(
            id,
            RowKindFixture::ApprovalGate,
            None,
            Some(approval_fx(aid, c)),
        )
    };
    for rows in [
        vec![t(1, vec![over.clone()], vec![])],
        vec![t(1, vec![], vec![over.clone()])],
        vec![a(1, "budget-a1", over)],
        vec![
            t(1, vec!["p".repeat(half + 1)], vec![]),
            a(2, "budget-a2", "c".repeat(half + 1)),
        ],
    ] {
        let err = build_snapshot(FixtureFile {
            version: FIXTURE_VERSION,
            turns: vec![turn_fx(1, 0, 0, false)],
            rows,
            live_steps: None,
            pins: PinsFixture::default(),
        })
        .expect_err("超预算类型化展示文本必须返回夹具错误");
        assert!(
            err.contains("preview target text exceeds budget"),
            "意外错误：{err}"
        );
    }

    // 恰好触及上限的合成展示文本应通过，且不会触发普通行/结构校验错误。
    let aid = "budget-exact";
    build_snapshot(FixtureFile {
        version: FIXTURE_VERSION,
        turns: vec![turn_fx(1, 0, 0, false)],
        rows: vec![
            t(1, vec!["p".repeat(half)], vec![]),
            a(
                2,
                aid,
                "c".repeat(MAX_PREVIEW_TARGET_TEXT_BYTES - half - aid.len()),
            ),
        ],
        live_steps: None,
        pins: PinsFixture::default(),
    })
    .expect("恰好等于类型化目标预算上限时应允许通过");

    let mut total = usize::MAX;
    let overflow = accumulate_target_bytes(&mut total, 1, MAX_PREVIEW_TARGET_TEXT_BYTES, 9)
        .expect_err("usize::MAX + 1 必须安全报溢出错误");
    assert!(overflow.contains("overflow"), "意外溢出错误：{overflow}");
}

#[test]
fn rejects_reserved_retention_summary_row_id() {
    let plain = FixtureFile {
        version: FIXTURE_VERSION,
        turns: vec![turn_fx(1, 0, 0, false)],
        rows: vec![row_fx(
            RETENTION_SUMMARY_ROW_ID,
            RowKindFixture::UserMessage,
            None,
            None,
        )],
        live_steps: None,
        pins: PinsFixture::default(),
    };
    let err = build_snapshot(plain).expect_err("输入行不得使用保留摘要行 ID");
    assert!(
        err.contains("reserved retention summary row id"),
        "意外错误：{err}"
    );

    // 即便放在超轮次夹具中且携带类型化工具目标，也必须在解析阶段拒绝，防止摘要行继承目标。
    let mut turns = Vec::with_capacity(505);
    let mut rows = Vec::with_capacity(505);
    turns.push(turn_fx(1, 0, 0, false));
    rows.push(row_fx(
        RETENTION_SUMMARY_ROW_ID,
        RowKindFixture::ToolCard,
        Some(tool_fx(vec!["demo-collision".to_owned()], vec![])),
        None,
    ));
    for index in 1..505usize {
        turns.push(turn_fx(index as u64 + 1, index, index, false));
        rows.push(row_fx(
            index as u64,
            RowKindFixture::UserMessage,
            None,
            None,
        ));
    }
    let err = build_snapshot(FixtureFile {
        version: FIXTURE_VERSION,
        turns,
        rows,
        live_steps: None,
        pins: PinsFixture::default(),
    })
    .expect_err("带目标的保留摘要行 ID 碰撞必须被拒绝");
    assert!(
        err.contains("reserved retention summary row id"),
        "意外错误：{err}"
    );
}

#[test]
fn rejects_excessive_tool_line_elements_including_empty_strings() {
    let t = |id, pseudo, preview| {
        row_fx(
            id,
            RowKindFixture::ToolCard,
            Some(tool_fx(pseudo, preview)),
            None,
        )
    };
    let empty_lines = |count: usize, marker: &str| {
        let mut lines = Vec::with_capacity(count);
        lines.push(marker.to_owned());
        lines.resize(count, String::new());
        lines
    };

    // 1. 单行伪命令行或输出预览塞满空字符串超过元素上限（总 UTF-8 字节仅 4 B，远小于 1 MiB）。
    for rows in [
        vec![t(
            1,
            empty_lines(MAX_PREVIEW_TOOL_LINES + 1, "demo"),
            vec![],
        )],
        vec![t(
            1,
            vec![],
            empty_lines(MAX_PREVIEW_TOOL_LINES + 1, "demo"),
        )],
        // 2. 跨行全夹具累计超过上限（每行各占一半 + 1）。
        vec![
            t(1, empty_lines(MAX_PREVIEW_TOOL_LINES / 2 + 1, "p1"), vec![]),
            t(2, vec![], empty_lines(MAX_PREVIEW_TOOL_LINES / 2 + 1, "p2")),
        ],
    ] {
        let err = build_snapshot(FixtureFile {
            version: FIXTURE_VERSION,
            turns: vec![turn_fx(1, 0, 0, false)],
            rows,
            live_steps: None,
            pins: PinsFixture::default(),
        })
        .expect_err("超限工具行元素数（含空串）必须被拒绝");
        assert!(
            err.contains("preview tool line count exceeds limit"),
            "意外错误：{err}"
        );
    }

    // 3. 恰好等于上限（含空字符串）应允许通过。
    let half = MAX_PREVIEW_TOOL_LINES / 2;
    build_snapshot(FixtureFile {
        version: FIXTURE_VERSION,
        turns: vec![turn_fx(1, 0, 0, false)],
        rows: vec![
            t(1, empty_lines(half, "ok-1"), vec![]),
            t(
                2,
                vec![],
                empty_lines(MAX_PREVIEW_TOOL_LINES - half, "ok-2"),
            ),
        ],
        live_steps: None,
        pins: PinsFixture::default(),
    })
    .expect("恰好等于工具行元素总数上限时应允许通过");

    // 4. 算术溢出保护。
    let mut total = usize::MAX;
    let overflow = accumulate_tool_lines(&mut total, 1, MAX_PREVIEW_TOOL_LINES, 7)
        .expect_err("usize::MAX + 1 必须安全报溢出错误");
    assert!(overflow.contains("overflow"), "意外溢出错误：{overflow}");
}
