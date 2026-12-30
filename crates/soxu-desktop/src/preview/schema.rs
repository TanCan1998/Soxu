use serde::Deserialize;

use crate::timeline::model::{RowTone, TimelineRowKind, ToolKind};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FixtureFile {
    pub(super) version: u32,
    pub(super) turns: Vec<TurnFixture>,
    pub(super) rows: Vec<RowFixture>,
    #[serde(default)]
    pub(super) live_steps: Option<String>,
    #[serde(default)]
    pub(super) pins: PinsFixture,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TurnFixture {
    pub(super) id: u64,
    pub(super) index: usize,
    pub(super) prompt_preview: String,
    pub(super) first_row: usize,
    #[serde(default)]
    pub(super) needs_input: bool,
    #[serde(default)]
    pub(super) checkpoint: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RowFixture {
    pub(super) id: u64,
    pub(super) kind: RowKindFixture,
    #[serde(default)]
    pub(super) expanded: bool,
    pub(super) title: String,
    #[serde(default)]
    pub(super) subtitle: Option<String>,
    #[serde(default)]
    pub(super) body_lines: usize,
    #[serde(default)]
    pub(super) tone: ToneFixture,
    #[serde(default)]
    pub(super) tool: Option<ToolPreviewFixture>,
    #[serde(default)]
    pub(super) approval: Option<ApprovalPreviewFixture>,
}

/// 仅限离线预览解析层的工具卡展示数据（只覆盖伪命令行与输出预览，不承载通用事件或 RPC）。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ToolPreviewFixture {
    #[serde(default)]
    pub(super) kind: ToolKindFixture,
    #[serde(default)]
    pub(super) intent: String,
    #[serde(default)]
    pub(super) pseudo_lines: Vec<String>,
    #[serde(default)]
    pub(super) summary: String,
    #[serde(default)]
    pub(super) preview_lines: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ToolKindFixture {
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
pub(super) struct ApprovalPreviewFixture {
    pub(super) approval_id: String,
    pub(super) command: String,
    #[serde(default)]
    pub(super) tool_label: String,
    #[serde(default)]
    pub(super) branch: String,
    #[serde(default)]
    pub(super) warning: String,
    #[serde(default)]
    pub(super) source: String,
    #[serde(default)]
    pub(super) created_at: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PinsFixture {
    #[serde(default)]
    pub(super) live_turn: Option<u64>,
    #[serde(default)]
    pub(super) selected_turn: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RowKindFixture {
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
pub(super) enum ToneFixture {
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
