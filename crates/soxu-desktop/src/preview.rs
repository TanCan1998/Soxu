//! 只读 GPUI 会话夹具读取与命令行参数解析。
//!
//! 文件系统访问只发生在启动前；渲染视图只接收已验证、已应用保留策略的快照。

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use gpui::Global;
use serde::Deserialize;

use crate::timeline::model::{
    RetentionPolicy, RowTone, TimelineRow, TimelineRowKind, TimelineSnapshot, TurnPins,
    TurnSnapshot,
};

const FIXTURE_VERSION: u32 = 1;
const USAGE: &str = "用法：soxu-desktop [--preview-fixture <path>]";

/// 通过 GPUI 全局状态把启动时构建的快照交给现有壳层构造器。
#[derive(Clone)]
pub struct PreviewTimeline(pub TimelineSnapshot);

impl Global for PreviewTimeline {}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureFile {
    version: u32,
    turns: Vec<TurnFixture>,
    rows: Vec<RowFixture>,
    #[serde(default)]
    live_steps: Option<String>,
    #[serde(default)]
    pins: PinsFixture,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TurnFixture {
    id: u64,
    index: usize,
    prompt_preview: String,
    first_row: usize,
    #[serde(default)]
    needs_input: bool,
    #[serde(default)]
    checkpoint: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RowFixture {
    id: u64,
    kind: RowKindFixture,
    #[serde(default)]
    expanded: bool,
    title: String,
    #[serde(default)]
    subtitle: Option<String>,
    #[serde(default)]
    body_lines: usize,
    #[serde(default)]
    tone: ToneFixture,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinsFixture {
    #[serde(default)]
    live_turn: Option<u64>,
    #[serde(default)]
    selected_turn: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RowKindFixture {
    UserMessage,
    AssistantMessage,
    ToolCard,
    ApprovalGate,
    AskQuestion,
    Checkpoint,
    LiveSteps,
}

impl From<RowKindFixture> for TimelineRowKind {
    fn from(kind: RowKindFixture) -> Self {
        match kind {
            RowKindFixture::UserMessage => Self::UserMessage,
            RowKindFixture::AssistantMessage => Self::AssistantMessage,
            RowKindFixture::ToolCard => Self::ToolCard,
            RowKindFixture::ApprovalGate => Self::ApprovalGate,
            RowKindFixture::AskQuestion => Self::AskQuestion,
            RowKindFixture::Checkpoint => Self::Checkpoint,
            RowKindFixture::LiveSteps => Self::LiveSteps,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ToneFixture {
    #[default]
    Neutral,
    Running,
    NeedsInput,
    Danger,
    Handoff,
}

impl From<ToneFixture> for RowTone {
    fn from(tone: ToneFixture) -> Self {
        match tone {
            ToneFixture::Neutral => Self::Neutral,
            ToneFixture::Running => Self::Running,
            ToneFixture::NeedsInput => Self::NeedsInput,
            ToneFixture::Danger => Self::Danger,
            ToneFixture::Handoff => Self::Handoff,
        }
    }
}

/// 解析 `--preview-fixture <path>`。空参数列表代表维持既有空态启动。
pub fn parse_preview_fixture_args<I, S>(args: I) -> Result<Option<PathBuf>, String>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut args = args.into_iter().map(Into::into);
    let mut fixture = None;
    while let Some(argument) = args.next() {
        if argument == "--preview-fixture" {
            if fixture.is_some() {
                return Err(format!("--preview-fixture 只能指定一次。{USAGE}"));
            }
            let Some(path) = args.next() else {
                return Err(format!("--preview-fixture 缺少路径。{USAGE}"));
            };
            if path.is_empty() {
                return Err(format!("--preview-fixture 路径不能为空。{USAGE}"));
            }
            fixture = Some(PathBuf::from(path));
        } else {
            return Err(format!("不支持的参数 {:?}。{USAGE}", argument));
        }
    }
    Ok(fixture)
}

/// 从文件读取、反序列化、验证并按默认保留策略构造时间线快照。
pub fn load_fixture(path: &Path) -> Result<TimelineSnapshot, String> {
    let bytes = fs::read(path).map_err(|error| {
        format!(
            "无法读取夹具文件 '{}': {error}。请确认路径存在且当前用户有读取权限。",
            path.display()
        )
    })?;
    let fixture: FixtureFile = serde_json::from_slice(&bytes).map_err(|error| {
        format!(
            "夹具文件 '{}' 不是有效的版本化 JSON：{error}。请检查字段名称、类型和 JSON 语法。",
            path.display()
        )
    })?;
    build_snapshot(fixture).map_err(|error| format!("夹具文件 '{}': {error}", path.display()))
}

fn build_snapshot(fixture: FixtureFile) -> Result<TimelineSnapshot, String> {
    if fixture.version != FIXTURE_VERSION {
        return Err(format!(
            "不支持夹具版本 {}；当前支持版本 1。",
            fixture.version
        ));
    }

    let mut turn_ids = HashSet::with_capacity(fixture.turns.len());
    let mut previous_first_row = None;
    let mut turns = Vec::with_capacity(fixture.turns.len());
    for turn in fixture.turns {
        if !turn_ids.insert(turn.id) {
            return Err(format!("轮次 id {} 重复。", turn.id));
        }
        if turn.first_row >= fixture.rows.len() {
            return Err(format!(
                "轮次 {} 的 first_row={} 超出 {} 行范围。",
                turn.id,
                turn.first_row,
                fixture.rows.len()
            ));
        }
        if previous_first_row.is_some_and(|previous| turn.first_row <= previous) {
            return Err("turns 必须按 first_row 严格递增排列。".to_owned());
        }
        previous_first_row = Some(turn.first_row);
        turns.push(
            TurnSnapshot::new(turn.id, turn.index, turn.prompt_preview, turn.first_row)
                .with_needs_input(turn.needs_input)
                .with_checkpoint(turn.checkpoint),
        );
    }

    for (label, pin) in [
        ("live_turn", fixture.pins.live_turn),
        ("selected_turn", fixture.pins.selected_turn),
    ] {
        if pin.is_some_and(|id| !turn_ids.contains(&id)) {
            return Err(format!("pins.{label} 指向不存在的轮次。"));
        }
    }

    let mut row_ids = HashSet::with_capacity(fixture.rows.len());
    let rows = fixture
        .rows
        .into_iter()
        .map(|row| {
            if !row_ids.insert(row.id) {
                return Err(format!("行 id {} 重复。", row.id));
            }
            let mut timeline_row =
                TimelineRow::new(row.id, row.kind.into(), row.title, row.body_lines)
                    .expanded(row.expanded)
                    .with_tone(row.tone.into());
            if let Some(subtitle) = row.subtitle {
                timeline_row = timeline_row.with_subtitle(subtitle);
            }
            Ok(timeline_row)
        })
        .collect::<Result<Vec<_>, String>>()?;

    Ok(TimelineSnapshot::new_with_retention(
        turns,
        rows,
        fixture.live_steps,
        std::collections::BTreeMap::new(),
        RetentionPolicy::default(),
        TurnPins::new(fixture.pins.live_turn, fixture.pins.selected_turn),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fixture_argument_and_keeps_empty_default() {
        assert_eq!(
            parse_preview_fixture_args(Vec::<OsString>::new()).expect("空参数应保留默认启动"),
            None
        );
        assert_eq!(
            parse_preview_fixture_args(["--preview-fixture", "sample.json"])
                .expect("夹具参数应解析成功"),
            Some(PathBuf::from("sample.json"))
        );
        assert!(parse_preview_fixture_args(["--preview-fixture"]).is_err());
        assert!(parse_preview_fixture_args(["--other"]).is_err());
        assert!(
            parse_preview_fixture_args([
                "--preview-fixture",
                "a.json",
                "--preview-fixture",
                "b.json"
            ])
            .is_err()
        );
    }

    #[test]
    fn validates_fixture_rows_turns_and_pins() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/session-preview.json");
        let snapshot = load_fixture(&path).expect("仓库夹具应能加载");
        assert_eq!(snapshot.turns().len(), 8);
        assert_eq!(snapshot.retained_turns(), 8);
        assert!(
            snapshot
                .rows()
                .iter()
                .any(|row| row.kind == TimelineRowKind::ApprovalGate)
        );
        assert!(snapshot.turns().iter().any(|turn| turn.needs_input));
        assert_eq!(snapshot.live_steps(), Some("正在检查渲染状态 · 2/3"));
    }

    #[test]
    fn reports_missing_and_malformed_fixture_files() {
        let missing = Path::new("missing-session-preview-fixture.json");
        assert!(
            load_fixture(missing)
                .expect_err("缺失文件应返回读取错误")
                .contains("无法读取")
        );

        let temp = std::env::temp_dir().join(format!(
            "soxu-preview-malformed-{}.json",
            std::process::id()
        ));
        fs::write(&temp, b"{not json").expect("临时畸形夹具应能写入");
        let error = load_fixture(&temp).expect_err("畸形 JSON 应返回解析错误");
        let _ = fs::remove_file(&temp);
        assert!(error.contains("不是有效的版本化 JSON"));
    }

    #[test]
    fn six_hundred_turn_fixture_obeys_default_retention_and_pins() {
        let turns = (0..600)
            .map(|index| {
                format!(
                    r#"{{"id":{id},"index":{index},"prompt_preview":"第 {index} 轮","first_row":{index},"needs_input":{approval}}}"#,
                    id = index + 1,
                    approval = index == 1
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let rows = (0..600)
            .map(|index| {
                format!(
                    r#"{{"id":{index},"kind":"user_message","title":"第 {index} 轮","body_lines":1}}"#
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let json = format!(
            r#"{{"version":1,"turns":[{turns}],"rows":[{rows}],"pins":{{"live_turn":1,"selected_turn":3}}}}"#
        );
        let fixture: FixtureFile =
            serde_json::from_str(&json).expect("生成的 600 轮夹具应符合 DTO");
        let snapshot = build_snapshot(fixture).expect("600 轮夹具应通过校验");

        assert!(snapshot.retained_turns() <= 500);
        assert!(snapshot.estimated_bytes() <= 8 * 1024 * 1024);
        assert!(snapshot.turns().iter().any(|turn| turn.id == 1));
        assert!(snapshot.turns().iter().any(|turn| turn.id == 2));
        assert!(snapshot.turns().iter().any(|turn| turn.id == 3));
        assert_eq!(
            snapshot.retention().dropped_turns + snapshot.retained_turns(),
            600
        );
    }
}
