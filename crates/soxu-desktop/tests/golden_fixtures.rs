//! Soxu #360 / Wave F2：多场景版本化黄金夹具集回归。
//!
//! 夹具字段集被 `soxu_desktop::preview` 的 `deny_unknown_fields` DTO 锁定，
//! 因此「场景名」由文件名与本文末尾的清单共同表达，不在 JSON 内新增身份字段。
//!
//! 覆盖三类正向场景（空态 / 富内容全要素 / 压测）与八类负向场景，
//! 并用目录遍历守护「新增夹具必须登记不变量」这条契约。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use soxu_desktop::preview::load_fixture;
use soxu_desktop::timeline::model::{
    DEFAULT_RETENTION_MAX_BYTES, DEFAULT_RETENTION_MAX_TURNS, RETENTION_SUMMARY_ROW_ID, RowTone,
    TimelineRowKind, TimelineSnapshot,
};

/// 富内容与压测场景必须覆盖的 5 种视觉语义。
const ALL_TONES: [RowTone; 5] = [
    RowTone::Neutral,
    RowTone::Running,
    RowTone::NeedsInput,
    RowTone::Danger,
    RowTone::Handoff,
];

/// 正向场景清单（文件名 + 夹具内声明的输入轮次数）。
///
/// 这里记的是 JSON 里的 `turns` 条数，不是加载后的保留条数：
/// 溢出场景的裁剪结果由默认预算决定，测试用「保留 + 折叠 == 输入」自洽校验，
/// 避免把 `DEFAULT_RETENTION_MAX_TURNS` 的具体取值写死成黄金值。
/// 目录遍历测试据此判定是否漏登记。
const GOLDEN_SCENARIOS: [(&str, usize); 4] = [
    ("empty.json", 0),
    ("rich.json", 5),
    ("stress-200-turns.json", 200),
    ("retention-overflow-520-turns.json", 520),
];

/// 负向场景清单（文件名 + 期望错误信息片段）。
const INVALID_SCENARIOS: [(&str, &str); 8] = [
    ("version-2.json", "不支持夹具版本 2"),
    ("duplicate-turn-id.json", "轮次 id 7 重复"),
    ("duplicate-row-id.json", "行 id 42 重复"),
    ("first-row-out-of-range.json", "超出 1 行范围"),
    ("turns-not-ascending.json", "严格递增"),
    ("pin-unknown-turn.json", "pins.live_turn"),
    ("unknown-field.json", "不是有效的版本化 JSON"),
    ("malformed.json", "不是有效的版本化 JSON"),
];

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn golden_dir() -> PathBuf {
    fixtures_root().join("golden")
}

fn invalid_dir() -> PathBuf {
    golden_dir().join("invalid")
}

fn load_golden(name: &str) -> TimelineSnapshot {
    let path = golden_dir().join(name);
    load_fixture(&path).unwrap_or_else(|error| panic!("黄金夹具 {name} 应可加载：{error}"))
}

fn json_files(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("夹具目录 {} 应可读取：{error}", dir.display()))
        .map(|entry| entry.expect("目录项应可读取").file_name())
        .filter_map(|name| name.to_str().map(str::to_owned))
        .filter(|name| name.ends_with(".json"))
        .collect()
}

#[test]
fn empty_scenario_reports_clean_empty_state() {
    let snapshot = load_golden("empty.json");

    assert!(snapshot.turns().is_empty(), "空态不应含轮次");
    assert!(snapshot.rows().is_empty(), "空态不应含行");
    assert_eq!(snapshot.live_steps(), None, "空态不应有实时步骤摘要");
    assert_eq!(snapshot.retention().dropped_turns, 0);
    assert_eq!(snapshot.retained_turns(), 0);
    assert!(snapshot.retention_summary().is_none(), "空态不应折叠摘要");
    assert!(snapshot.turn_tops().is_empty(), "空态不应有轮次顶端偏移");
}

#[test]
fn rich_scenario_covers_every_row_kind_tone_and_edge_content() {
    let snapshot = load_golden("rich.json");
    let rows = snapshot.rows();

    assert_eq!(snapshot.turns().len(), 5);
    assert_eq!(rows.len(), 10);

    for kind in TimelineRowKind::ALL {
        assert!(
            rows.iter().any(|row| row.kind == kind),
            "富内容场景缺少行类别 {kind:?}"
        );
    }
    for tone in ALL_TONES {
        assert!(
            rows.iter().any(|row| row.tone == tone),
            "富内容场景缺少视觉语义 {tone:?}"
        );
    }

    assert!(
        rows.iter().any(|row| row.expanded) && rows.iter().any(|row| !row.expanded),
        "富内容场景必须同时含展开态与折叠态行"
    );
    assert!(
        rows.iter().any(|row| {
            row.subtitle
                .as_deref()
                .is_some_and(|subtitle| subtitle.contains('\n'))
        }),
        "富内容场景必须含多行副标题"
    );
    assert!(
        rows.iter().any(|row| row.body_lines >= 20),
        "富内容场景必须含长正文行以覆盖高度估算与截断"
    );

    let longest = rows
        .iter()
        .map(|row| {
            row.title.chars().count() + row.subtitle.as_deref().map_or(0, |s| s.chars().count())
        })
        .max()
        .unwrap_or(0);
    assert!(
        longest >= 120,
        "富内容场景必须含 >=120 字符的长文本（窄视口截断输入），实测 {longest}"
    );

    let text = rows
        .iter()
        .map(|row| {
            format!(
                "{}{}",
                row.title,
                row.subtitle.as_deref().unwrap_or_default()
            )
        })
        .collect::<String>();
    for needle in ["https://", "👩‍💻", "……", "English"] {
        assert!(text.contains(needle), "富内容场景缺少边界内容 {needle}");
    }

    assert_eq!(snapshot.live_steps(), Some("正在核对四栏像素规格 · 3/5"));
    assert!(
        snapshot.turns().iter().any(|turn| turn.needs_input),
        "富内容场景必须含待审批轮次"
    );
    assert!(
        snapshot
            .turns()
            .iter()
            .any(|turn| turn.checkpoint.is_some()),
        "富内容场景必须含检查点轮次"
    );
    assert_eq!(
        snapshot.retention().dropped_turns,
        0,
        "富内容场景不应触发裁剪"
    );
}

#[test]
fn stress_scenario_keeps_all_two_hundred_turns_within_budget() {
    let snapshot = load_golden("stress-200-turns.json");

    assert_eq!(snapshot.turns().len(), 200);
    assert_eq!(snapshot.rows().len(), 400);
    assert_eq!(snapshot.retention().dropped_turns, 0, "200 轮不应触发裁剪");
    assert_eq!(snapshot.retained_turns(), 200);
    assert!(
        snapshot.retained_turns() < DEFAULT_RETENTION_MAX_TURNS,
        "压测场景必须落在默认轮次预算内"
    );
    assert!(
        snapshot.estimated_bytes() <= DEFAULT_RETENTION_MAX_BYTES,
        "压测场景估算 {} 字节超出默认字节预算",
        snapshot.estimated_bytes()
    );

    let tops = snapshot.turn_tops();
    assert_eq!(tops.len(), 200);
    assert!(
        tops.windows(2).all(|pair| pair[0] < pair[1]),
        "轮次顶端偏移必须严格递增"
    );
    assert!(
        snapshot
            .turns()
            .iter()
            .all(|turn| turn.first_row < snapshot.rows().len()),
        "每轮 first_row 必须落在行范围内"
    );

    for kind in [
        TimelineRowKind::UserMessage,
        TimelineRowKind::AssistantMessage,
        TimelineRowKind::ToolCard,
    ] {
        assert!(
            snapshot.rows().iter().any(|row| row.kind == kind),
            "压测场景缺少行类别 {kind:?}"
        );
    }
    assert!(snapshot.turns().iter().any(|turn| turn.needs_input));
    assert!(
        snapshot
            .turns()
            .iter()
            .any(|turn| turn.checkpoint.is_some())
    );
}

#[test]
fn retention_overflow_scenario_folds_excess_turns_into_summary_row() {
    let snapshot = load_golden("retention-overflow-520-turns.json");

    let retained = snapshot.retained_turns();
    let dropped = snapshot.dropped_turns();
    assert!(dropped > 0, "520 轮必须触发默认条数预算裁剪");
    assert_eq!(retained + dropped, 520);
    assert!(
        retained <= DEFAULT_RETENTION_MAX_TURNS + 1,
        "保留轮次 {retained} 超出预算（+1 为永不丢弃的待审批轮）"
    );
    assert!(snapshot.estimated_bytes() <= DEFAULT_RETENTION_MAX_BYTES);

    let summary = snapshot
        .retention_summary()
        .expect("发生裁剪时必须给出折叠摘要");
    assert_eq!(summary.dropped_turns, dropped);

    let first = snapshot.rows().first().expect("折叠后仍应有摘要行");
    assert_eq!(first.id, RETENTION_SUMMARY_ROW_ID, "摘要行必须置顶");
    assert_eq!(first.kind, TimelineRowKind::Checkpoint);
    assert_eq!(first.tone, RowTone::Handoff);

    assert!(
        snapshot.turns().iter().any(|turn| turn.id == 520),
        "最新一轮无条件保留"
    );
    assert!(
        snapshot
            .turns()
            .iter()
            .any(|turn| turn.id == 4 && turn.needs_input),
        "待审批轮次永不丢弃"
    );
    assert!(
        snapshot.turns().iter().all(|turn| turn.id != 1),
        "最旧的非钉住轮次应被折叠"
    );
}

#[test]
fn invalid_scenarios_fail_with_actionable_messages() {
    for (name, expected) in INVALID_SCENARIOS {
        let error = load_fixture(&invalid_dir().join(name))
            .err()
            .unwrap_or_else(|| panic!("负向夹具 {name} 不应加载成功"));
        assert!(
            error.contains(expected),
            "负向夹具 {name} 的错误信息应包含 {expected:?}，实际：{error}"
        );
        assert!(
            error.contains(name),
            "错误信息应指出夹具文件名，实际：{error}"
        );
    }
}

#[test]
fn every_fixture_file_is_registered_in_a_scenario_list() {
    let registered_golden = GOLDEN_SCENARIOS
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect::<BTreeSet<_>>();
    let registered_invalid = INVALID_SCENARIOS
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect::<BTreeSet<_>>();

    assert_eq!(
        json_files(&golden_dir()),
        registered_golden,
        "golden/ 下的夹具文件必须与 GOLDEN_SCENARIOS 一一对应"
    );
    assert_eq!(
        json_files(&invalid_dir()),
        registered_invalid,
        "golden/invalid/ 下的夹具文件必须与 INVALID_SCENARIOS 一一对应"
    );
}

#[test]
fn golden_scenarios_load_identically_twice() {
    for (name, expected_turns) in GOLDEN_SCENARIOS {
        let first = load_golden(name);
        let second = load_golden(name);
        assert_eq!(
            first.retained_turns() + first.dropped_turns(),
            expected_turns,
            "{name} 输入轮次数与清单不符"
        );
        assert_eq!(
            first.turns().len(),
            first.retained_turns(),
            "{name} 可见轮次数必须等于保留统计"
        );
        assert_eq!(
            first.turns().len(),
            second.turns().len(),
            "{name} 双次加载轮次数必须一致"
        );
        assert_eq!(
            first.rows().len(),
            second.rows().len(),
            "{name} 双次加载行数必须一致"
        );
        assert_eq!(
            first.retention(),
            second.retention(),
            "{name} 双次加载保留统计必须一致"
        );
        assert_eq!(
            first.live_steps(),
            second.live_steps(),
            "{name} 双次加载实时步骤摘要必须一致"
        );
    }
}
