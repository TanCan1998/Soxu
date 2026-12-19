//! 只读 GPUI 会话夹具读取与命令行参数解析。
//!
//! 文件系统访问只发生在启动前；渲染视图只接收已验证、已应用保留策略的快照。

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use gpui::Global;
use serde::Deserialize;

use crate::i18n::wave_f1_text as copy;
use crate::timeline::model::{
    ApprovalTarget, DEFAULT_RETENTION_MAX_BYTES, RETENTION_SUMMARY_ROW_ID, RetentionPolicy, RowId,
    RowTone, TimelineRow, TimelineRowKind, TimelineRowTarget, TimelineSnapshot, ToolKind,
    ToolTarget, TurnPins, TurnSnapshot,
};

const FIXTURE_VERSION: u32 = 1;

/// 离线预览类型化展示目标的显式总字节上限（与共享保留预算 8 MiB 协调，取 1/8 = 1 MiB）。
///
/// 共享 [`TimelineSnapshot::estimated_bytes`] 不统计 `targets` 载荷；此处在预览解析层
/// 独立限制所有类型化工具卡与审批卡展示文本的总 UTF-8 字节数，防止超大预览目标绕过预算。
const MAX_PREVIEW_TARGET_TEXT_BYTES: usize = DEFAULT_RETENTION_MAX_BYTES / 8;

/// 离线预览类型化工具卡伪命令行与输出预览的全夹具总元素数量上限（含空字符串元素）。
///
/// 与 1 MiB UTF-8 文本字节预算独立计量，防止海量空字符串元素绕过字节预算。
const MAX_PREVIEW_TOOL_LINES: usize = 4_096;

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
    #[serde(default)]
    tool: Option<ToolPreviewFixture>,
    #[serde(default)]
    approval: Option<ApprovalPreviewFixture>,
}

/// 仅限离线预览解析层的工具卡展示数据（只覆盖伪命令行与输出预览，不承载通用事件或 RPC）。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolPreviewFixture {
    #[serde(default)]
    kind: ToolKindFixture,
    #[serde(default)]
    intent: String,
    #[serde(default)]
    pseudo_lines: Vec<String>,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    preview_lines: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ToolKindFixture {
    #[default]
    ReadGroup,
    FileEdit,
    Terminal,
    Mcp,
    Subagent,
}

impl From<ToolKindFixture> for ToolKind {
    fn from(kind: ToolKindFixture) -> Self {
        match kind {
            ToolKindFixture::ReadGroup => Self::ReadGroup,
            ToolKindFixture::FileEdit => Self::FileEdit,
            ToolKindFixture::Terminal => Self::Terminal,
            ToolKindFixture::Mcp => Self::Mcp,
            ToolKindFixture::Subagent => Self::Subagent,
        }
    }
}

/// 仅限离线预览解析层的合成审批展示数据。
///
/// 预览模式下 `WorkbenchShell` 不启动 Daemon（`connection = None`）且 `runtime` 无真实待决审批，
/// 此处进一步固定 `high_risk = false`、`allow_session_permitted = false` 与 `audit = None`，
/// 保证审批命令文本进入真实 `approval_card` 渲染路径的同时不提供任何授权能力。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalPreviewFixture {
    approval_id: String,
    command: String,
    #[serde(default)]
    tool_label: String,
    #[serde(default)]
    branch: String,
    #[serde(default)]
    warning: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    created_at: String,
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
                return Err(copy::preview::duplicate_flag());
            }
            let Some(path) = args.next() else {
                return Err(copy::preview::missing_path());
            };
            if path.is_empty() {
                return Err(copy::preview::empty_path());
            }
            fixture = Some(PathBuf::from(path));
        } else {
            return Err(copy::preview::unknown_argument(argument));
        }
    }
    Ok(fixture)
}

/// 从文件读取、反序列化、验证并按默认保留策略构造时间线快照。
pub fn load_fixture(path: &Path) -> Result<TimelineSnapshot, String> {
    let bytes =
        fs::read(path).map_err(|error| copy::preview::read_failed(path.display(), error))?;
    let fixture: FixtureFile = serde_json::from_slice(&bytes)
        .map_err(|error| copy::preview::invalid_json(path.display(), error))?;
    build_snapshot(fixture).map_err(|error| copy::preview::build_failed(path.display(), error))
}

fn build_snapshot(fixture: FixtureFile) -> Result<TimelineSnapshot, String> {
    if fixture.version != FIXTURE_VERSION {
        return Err(copy::preview::unsupported_version(fixture.version));
    }

    let mut turn_ids = HashSet::with_capacity(fixture.turns.len());
    let mut previous_first_row = None;
    let mut turns = Vec::with_capacity(fixture.turns.len());
    for turn in fixture.turns {
        if !turn_ids.insert(turn.id) {
            return Err(copy::preview::duplicate_turn(turn.id));
        }
        if turn.first_row >= fixture.rows.len() {
            return Err(copy::preview::turn_out_of_range(
                turn.id,
                turn.first_row,
                fixture.rows.len(),
            ));
        }
        if previous_first_row.is_some_and(|previous| turn.first_row <= previous) {
            return Err(copy::preview::TURNS_NOT_ASCENDING.to_owned());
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
            return Err(copy::preview::pin_target_missing(label));
        }
    }

    let mut row_ids = HashSet::with_capacity(fixture.rows.len());
    let mut target_state = TargetValidationState::default();
    let mut targets: BTreeMap<RowId, TimelineRowTarget> = BTreeMap::new();
    let rows = fixture
        .rows
        .into_iter()
        .map(|row| {
            if row.id == RETENTION_SUMMARY_ROW_ID {
                return Err(format!(
                    "row {}: reserved retention summary row id is not allowed",
                    row.id
                ));
            }
            if !row_ids.insert(row.id) {
                return Err(copy::preview::duplicate_row(row.id));
            }
            if let Some(target) =
                build_row_target(row.id, row.kind, row.tool, row.approval, &mut target_state)?
            {
                targets.insert(row.id, target);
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

    let policy = RetentionPolicy::default();
    let pins = TurnPins::new(fixture.pins.live_turn, fixture.pins.selected_turn);
    // 共享保留策略裁剪旧轮次/行时不会同步裁剪 `targets`；仅在存在类型化目标时做一次
    // 确定性只读预演，确保已被裁掉的行不再把 target 残留在最终快照中。
    if !targets.is_empty() {
        let preview_retained = TimelineSnapshot::new_with_retention(
            turns.clone(),
            rows.clone(),
            None,
            BTreeMap::new(),
            policy,
            pins,
        );
        let retained_row_ids: HashSet<RowId> =
            preview_retained.rows().iter().map(|row| row.id).collect();
        targets.retain(|row_id, _| retained_row_ids.contains(row_id));
    }

    Ok(TimelineSnapshot::new_with_retention(
        turns,
        rows,
        fixture.live_steps,
        targets,
        policy,
        pins,
    ))
}

#[derive(Default)]
struct TargetValidationState {
    approval_ids: HashSet<String>,
    target_text_bytes: usize,
    tool_line_count: usize,
}

fn build_row_target(
    row_id: RowId,
    kind: RowKindFixture,
    tool: Option<ToolPreviewFixture>,
    approval: Option<ApprovalPreviewFixture>,
    state: &mut TargetValidationState,
) -> Result<Option<TimelineRowTarget>, String> {
    match (tool, approval) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err(format!(
            "row {row_id}: cannot specify both tool and approval"
        )),
        (Some(tool), None) => {
            if !matches!(kind, RowKindFixture::ToolCard) {
                return Err(format!("row {row_id}: tool target requires kind tool_card"));
            }
            let has_code_surface = tool.pseudo_lines.iter().any(|line| !line.trim().is_empty())
                || tool
                    .preview_lines
                    .iter()
                    .any(|line| !line.trim().is_empty());
            if !has_code_surface {
                return Err(format!(
                    "row {row_id}: tool target requires non-empty pseudo_lines or preview_lines"
                ));
            }
            accumulate_tool_lines(
                &mut state.tool_line_count,
                tool.pseudo_lines.len(),
                MAX_PREVIEW_TOOL_LINES,
                row_id,
            )?;
            accumulate_tool_lines(
                &mut state.tool_line_count,
                tool.preview_lines.len(),
                MAX_PREVIEW_TOOL_LINES,
                row_id,
            )?;
            let bytes = checked_strings_bytes(
                [tool.intent.as_str(), tool.summary.as_str()]
                    .into_iter()
                    .chain(tool.pseudo_lines.iter().map(String::as_str))
                    .chain(tool.preview_lines.iter().map(String::as_str)),
                row_id,
                MAX_PREVIEW_TARGET_TEXT_BYTES,
            )?;
            accumulate_target_bytes(
                &mut state.target_text_bytes,
                bytes,
                MAX_PREVIEW_TARGET_TEXT_BYTES,
                row_id,
            )?;
            Ok(Some(TimelineRowTarget::Tool(ToolTarget {
                kind: tool.kind.into(),
                intent: tool.intent,
                pseudo_lines: tool.pseudo_lines,
                summary: tool.summary,
                preview_lines: tool.preview_lines,
                ..ToolTarget::default()
            })))
        }
        (None, Some(approval)) => {
            if !matches!(kind, RowKindFixture::ApprovalGate) {
                return Err(format!(
                    "row {row_id}: approval target requires kind approval_gate"
                ));
            }
            if !is_valid_preview_id(&approval.approval_id) {
                return Err(format!("row {row_id}: invalid approval_id"));
            }
            if !state.approval_ids.insert(approval.approval_id.clone()) {
                return Err(format!(
                    "row {row_id}: duplicate approval_id {}",
                    approval.approval_id
                ));
            }
            if approval.command.trim().is_empty() {
                return Err(format!("row {row_id}: approval command must not be empty"));
            }
            let bytes = checked_strings_bytes(
                [
                    approval.approval_id.as_str(),
                    approval.tool_label.as_str(),
                    approval.branch.as_str(),
                    approval.command.as_str(),
                    approval.warning.as_str(),
                    approval.source.as_str(),
                    approval.created_at.as_str(),
                ],
                row_id,
                MAX_PREVIEW_TARGET_TEXT_BYTES,
            )?;
            accumulate_target_bytes(
                &mut state.target_text_bytes,
                bytes,
                MAX_PREVIEW_TARGET_TEXT_BYTES,
                row_id,
            )?;
            Ok(Some(TimelineRowTarget::Approval(ApprovalTarget {
                approval_id: approval.approval_id,
                tool_label: approval.tool_label,
                branch: approval.branch,
                command: approval.command,
                warning: approval.warning,
                source: approval.source,
                created_at: approval.created_at,
                high_risk: false,
                allow_session_permitted: false,
                audit: None,
            })))
        }
    }
}

fn accumulate_tool_lines(
    total: &mut usize,
    additional: usize,
    limit: usize,
    row_id: RowId,
) -> Result<(), String> {
    let next = total
        .checked_add(additional)
        .ok_or_else(|| format!("row {row_id}: preview tool line count overflow (limit {limit})"))?;
    if next > limit {
        return Err(format!(
            "row {row_id}: preview tool line count exceeds limit ({next} > {limit})"
        ));
    }
    *total = next;
    Ok(())
}

fn accumulate_target_bytes(
    total: &mut usize,
    additional: usize,
    limit: usize,
    row_id: RowId,
) -> Result<(), String> {
    let next = total.checked_add(additional).ok_or_else(|| {
        format!("row {row_id}: preview target text budget overflow (limit {limit} bytes)")
    })?;
    if next > limit {
        return Err(format!(
            "row {row_id}: preview target text exceeds budget ({next} > {limit} bytes)"
        ));
    }
    *total = next;
    Ok(())
}

fn checked_strings_bytes<'a, I>(strings: I, row_id: RowId, limit: usize) -> Result<usize, String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut sum = 0usize;
    for text in strings {
        accumulate_target_bytes(&mut sum, text.len(), limit, row_id)?;
    }
    Ok(sum)
}

fn is_valid_preview_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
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
        assert!(
            snapshot
                .rows()
                .iter()
                .all(|row| snapshot.target(row.id).is_none()),
            "既有旧夹具未提供类型化展示目标，应保持原有 generic_card 兜底行为"
        );
        assert!(snapshot.turns().iter().any(|turn| turn.needs_input));
        assert_eq!(snapshot.live_steps(), Some("正在检查渲染状态 · 2/3"));
    }

    #[test]
    fn loads_typed_fonts_preview_fixture_with_tool_and_approval_targets() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/timeline-fonts-preview.json");
        let snapshot = load_fixture(&path).expect("类型化字体预览夹具应能加载");

        let tool_row = snapshot
            .rows()
            .iter()
            .find(|row| row.kind == TimelineRowKind::ToolCard)
            .expect("夹具应包含工具卡行");
        assert!(tool_row.expanded, "工具卡应默认展开以直接展示代码表面");
        let Some(TimelineRowTarget::Tool(tool)) = snapshot.target(tool_row.id) else {
            panic!("工具卡行必须构造真正的 ToolTarget");
        };
        assert_eq!(tool.kind, ToolKind::Terminal);
        assert!(
            tool.pseudo_lines
                .iter()
                .any(|line| line.contains("preview-demo")),
            "工具卡应携带脱敏伪命令行"
        );
        assert!(
            tool.preview_lines
                .iter()
                .any(|line| line.contains("surface=tool-preview")),
            "工具卡应携带脱敏输出预览"
        );

        let approval_row = snapshot
            .rows()
            .iter()
            .find(|row| row.kind == TimelineRowKind::ApprovalGate)
            .expect("夹具应包含审批卡行");
        assert!(approval_row.expanded, "审批卡应默认展开以直接展示命令块");
        let Some(TimelineRowTarget::Approval(approval)) = snapshot.target(approval_row.id) else {
            panic!("审批卡行必须构造真正的 ApprovalTarget");
        };
        assert_eq!(approval.approval_id, "preview-approval-01");
        assert!(approval.command.contains("preview-noop"));
        assert!(approval.audit.is_none(), "命令文本仅在未消解态渲染");
        assert!(!approval.high_risk, "离线预览审批固定为非高危");
        assert!(
            !approval.allow_session_permitted,
            "离线预览审批不得开启会话级放行"
        );
    }

    #[test]
    fn rejects_mismatched_invalid_duplicate_and_unknown_preview_targets() {
        let build_err = |json: &str| {
            let fixture: FixtureFile = serde_json::from_str(json).expect("结构应能反序列化");
            build_snapshot(fixture).expect_err("非法目标配置必须被拒绝")
        };

        // 1. 行类型错配：tool 挂在 approval_gate；approval 挂在 tool_card。
        assert!(
            build_err(
                r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"approval_gate","title":"t","tool":{"pseudo_lines":["demo"]}}]}"#
            )
            .contains("tool_card")
        );
        assert!(
            build_err(
                r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"tool_card","title":"t","approval":{"approval_id":"a-1","command":"demo"}}]}"#
            )
            .contains("approval_gate")
        );
        // 2. 同一行同时指定 tool 与 approval。
        assert!(
            build_err(
                r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"tool_card","title":"t","tool":{"pseudo_lines":["demo"]},"approval":{"approval_id":"a-1","command":"demo"}}]}"#
            )
            .contains("both tool and approval")
        );
        // 3. 无效 approval_id / 重复 approval_id / 空命令 / 空工具代码文本。
        for bad_id in ["", "   ", "bad id", "a/b", "a:1"] {
            let json = format!(
                r#"{{"version":1,"turns":[{{"id":1,"index":0,"prompt_preview":"p","first_row":0}}],"rows":[{{"id":1,"kind":"approval_gate","title":"t","approval":{{"approval_id":"{bad_id}","command":"demo"}}}}]}}"#
            );
            assert!(build_err(&json).contains("invalid approval_id"));
        }
        assert!(
            build_err(
                r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"approval_gate","title":"t1","approval":{"approval_id":"dup-1","command":"demo-1"}},{"id":2,"kind":"approval_gate","title":"t2","approval":{"approval_id":"dup-1","command":"demo-2"}}]}"#
            )
            .contains("duplicate approval_id")
        );
        assert!(
            build_err(
                r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"approval_gate","title":"t","approval":{"approval_id":"ok-1","command":"   "}}]}"#
            )
            .contains("command must not be empty")
        );
        assert!(
            build_err(
                r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"tool_card","title":"t","tool":{"intent":"空"}}]}"#
            )
            .contains("non-empty pseudo_lines or preview_lines")
        );
        // 4. 未知字段与禁止注入字段（high_risk / allow_session_permitted / audit）。
        for json in [
            r#"{"version":1,"turns":[],"rows":[{"id":1,"kind":"tool_card","title":"t","tool":{"pseudo_lines":["demo"],"extra":true}}]}"#,
            r#"{"version":1,"turns":[],"rows":[{"id":1,"kind":"approval_gate","title":"t","approval":{"approval_id":"a-1","command":"demo","allow_session_permitted":true}}]}"#,
            r#"{"version":1,"turns":[],"rows":[{"id":1,"kind":"approval_gate","title":"t","approval":{"approval_id":"a-1","command":"demo","high_risk":true}}]}"#,
            r#"{"version":1,"turns":[],"rows":[{"id":1,"kind":"approval_gate","title":"t","approval":{"approval_id":"a-1","command":"demo","audit":"done"}}]}"#,
        ] {
            assert!(
                serde_json::from_str::<FixtureFile>(json).is_err(),
                "未知或禁注字段必须被 serde deny_unknown_fields 拒绝"
            );
        }
    }

    #[gpui::test]
    fn typed_preview_fixture_renders_all_three_card_code_font_surfaces(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::timeline::view::{
            TimelineView, clear_card_code_families, rendered_card_code_family,
        };
        use gpui::{VisualTestContext, px, size};
        use soxu_ui::theme::typography::{self, TypographyConfig};

        let settle = |visual: &mut VisualTestContext| {
            for _ in 0..4 {
                visual.run_until_parked();
                visual.update(|window, cx| window.simulate_next_frame(cx));
            }
            visual.run_until_parked();
        };

        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/timeline-fonts-preview.json");
        let snapshot = load_fixture(&path).expect("类型化字体预览夹具应能加载");
        let tool_id = snapshot
            .rows()
            .iter()
            .find(|r| r.kind == TimelineRowKind::ToolCard)
            .expect("夹具含工具卡")
            .id;
        let approval_id = snapshot
            .rows()
            .iter()
            .find(|r| r.kind == TimelineRowKind::ApprovalGate)
            .expect("夹具含审批卡")
            .id;
        let surfaces = [
            (tool_id, "tool-pseudo"),
            (tool_id, "tool-preview"),
            (approval_id, "approval-command"),
        ];

        clear_card_code_families();
        cx.update(|app| {
            soxu_ui::init(app);
            app.set_reduce_motion(true);
            typography::set(
                TypographyConfig {
                    ui_family: "IBM Plex Sans".into(),
                    code_family: "Maple Mono".into(),
                    code_follows_ui: false,
                    ..Default::default()
                },
                app,
            );
            app.set_global(PreviewTimeline(snapshot));
        });
        let window = cx.open_window(size(px(1000.0), px(900.0)), |_, cx| TimelineView::new(cx));
        let entity = window.update(cx, |_, _, cx| cx.entity_id()).expect("窗口");
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = std::rc::Rc::clone(&events);
        window
            .update(cx, |_, _, cx| {
                cx.subscribe_self(move |_, event: &crate::timeline::view::TimelineEvent, _| {
                    sink.borrow_mut().push(event.clone());
                })
                .detach();
            })
            .expect("订阅");
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        settle(visual);

        // 离线预览审批卡的「本会话允许」处于禁用态：点击不得发出任何审批事件。
        let bounds = visual
            .debug_bounds("approval-session:preview-approval-01")
            .expect("审批卡应渲染「本会话允许」按钮");
        visual.simulate_click(bounds.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        assert!(events.borrow().is_empty(), "「本会话允许」禁用不得发事件");

        for (row_id, surface) in surfaces {
            assert_eq!(
                rendered_card_code_family(entity, row_id, surface).as_deref(),
                Some("Maple Mono"),
                "夹具渲染必须经真实卡片路径命中 {surface}"
            );
        }

        // 切换「代码跟随界面」后，三处表面同步切换为界面字体族。
        clear_card_code_families();
        cx.update(|app| {
            typography::set(
                TypographyConfig {
                    ui_family: "IBM Plex Sans".into(),
                    code_family: "Maple Mono".into(),
                    code_follows_ui: true,
                    ..Default::default()
                },
                app,
            );
        });
        settle(visual);
        for (row_id, surface) in surfaces {
            assert_eq!(
                rendered_card_code_family(entity, row_id, surface).as_deref(),
                Some("IBM Plex Sans"),
                "切换跟随模式后 {surface} 应实时跟随界面字体族"
            );
        }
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
            .map(|i| {
                format!(
                    r#"{{"id":{id},"index":{i},"prompt_preview":"第 {i} 轮","first_row":{i},"needs_input":{a}}}"#,
                    id = i + 1,
                    a = i == 1
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let rows = (0..600)
            .map(|i| {
                format!(r#"{{"id":{i},"kind":"user_message","title":"第 {i} 轮","body_lines":1}}"#)
            })
            .collect::<Vec<_>>()
            .join(",");
        let json = format!(
            r#"{{"version":1,"turns":[{turns}],"rows":[{rows}],"pins":{{"live_turn":1,"selected_turn":3}}}}"#
        );
        let fixture: FixtureFile = serde_json::from_str(&json).expect("600 轮夹具应符合 DTO");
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
}
