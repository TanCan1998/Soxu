//! 行交互目标：工具卡、审批卡、提问卡与检查点的只读数据载体。
//!
//! 只保存协议标识与必要只读数据，**不保存回调或 GPUI 句柄**；渲染层只读这些快照。

use soxu_protocol::{McpRouteBadge, ToolCallCategory, ToolCallStatus};

use crate::theme::tokens::color::{dark, light};

/// 5 类结构化工具卡类别（Oryn 规范，03 §2 / §7 第 1 条）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToolKind {
    /// 只读探索聚合组（`Read` / `Search` / `Glob`）。
    #[default]
    ReadGroup,
    /// 文件编辑与新建（`Edit` / `Write` / `Patch`）。
    FileEdit,
    /// 终端命令执行（`Bash` / `PowerShell`）。
    Terminal,
    /// MCP 工具调用（`aoci_*` / `codegraph_*`）。
    Mcp,
    /// 子代理委派（`Subagent` / `Handoff`）。
    Subagent,
}

impl ToolKind {
    /// 全部类别（顺序即设计表格顺序）。
    pub const ALL: [Self; 5] = [
        Self::ReadGroup,
        Self::FileEdit,
        Self::Terminal,
        Self::Mcp,
        Self::Subagent,
    ];

    /// 是否属于「连续可自动合并」的轻量只读类别。
    pub const fn is_read_only(self) -> bool {
        matches!(self, Self::ReadGroup)
    }

    /// 图标方块底色令牌（read 灰 / edit 琥珀 / bash 主题强调 / mcp 紫罗兰）。
    pub const fn dark_accent_token(self) -> u32 {
        match self {
            Self::ReadGroup => dark::SURFACE_CONTROL,
            Self::FileEdit => dark::SEMANTIC_WARNING,
            Self::Terminal => dark::SEMANTIC_ACCENT,
            Self::Mcp => dark::SEMANTIC_HANDOFF,
            Self::Subagent => dark::SEMANTIC_RUNNING,
        }
    }

    /// 浅色模式对应的图标方块底色令牌。
    pub const fn light_accent_token(self) -> u32 {
        match self {
            Self::ReadGroup => light::SURFACE_CONTROL,
            Self::FileEdit => light::SEMANTIC_WARNING,
            Self::Terminal => light::SEMANTIC_ACCENT,
            Self::Mcp => light::SEMANTIC_HANDOFF,
            Self::Subagent => light::SEMANTIC_RUNNING,
        }
    }

    /// 差异着色数字是否适用（仅文件编辑类展示 `+/-`）。
    pub const fn shows_diff_tally(self) -> bool {
        matches!(self, Self::FileEdit)
    }

    /// 协议类别 → 视图类别（一一对应，不丢信息）。
    pub const fn from_category(category: ToolCallCategory) -> Self {
        match category {
            ToolCallCategory::ReadGroup => Self::ReadGroup,
            ToolCallCategory::FileEdit => Self::FileEdit,
            ToolCallCategory::TerminalExec => Self::Terminal,
            ToolCallCategory::McpCall => Self::Mcp,
            ToolCallCategory::SubagentDelegate => Self::Subagent,
        }
    }
}

/// 工具卡展示所需的只读数据。
///
/// 协议 v1 只提供摘要与预览行，不提供完整命令字段；渲染层不得根据标题猜测命令。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolTarget {
    /// 工具类别（决定 `22×22` 图标方块配色与展开内容骨架）。
    pub kind: ToolKind,
    /// 一句话意图说明（03 §7：严禁渲染「输入 / 输出」冗余文本标题）。
    pub intent: String,
    /// 结构化伪命令行（终端与命令类工具优先展示，`pseudoLines`）。
    pub pseudo_lines: Vec<String>,
    /// 工具结果摘要（可能为空）。
    pub summary: String,
    /// 协议下发的可展示输出预览。
    pub preview_lines: Vec<String>,
    /// 因预览限制未下发的行数。
    pub hidden_lines_count: u32,
    /// 工具调用状态。
    pub status: ToolCallStatus,
    /// 终端类工具的退出码（如有）。
    pub exit_code: Option<i32>,
    /// 工具调用耗时（毫秒；`None` 表示仍在运行或协议未提供）。
    pub duration_ms: Option<u64>,
    /// MCP 路由来源徽章（仅 MCP 类工具）。
    pub mcp_route: Option<McpRouteBadge>,
    /// 关联子代理标识（子代理委派类工具）。
    pub linked_subagent_id: Option<String>,
    /// 文件编辑类新增行数（差异着色数字）。
    pub additions: u32,
    /// 文件编辑类删除行数。
    pub deletions: u32,
    /// 本次调用产出的 artifact 标识（有则渲染产出卡）。
    pub artifact_id: Option<String>,
    /// artifact 标题（右栏预览入口的可见文案）。
    pub artifact_title: Option<String>,
}

impl Default for ToolTarget {
    /// 协议未提供任何字段时的空目标：状态回落为「成功」，但摘要/预览均为空，渲染层据此展示空态。
    fn default() -> Self {
        Self {
            kind: ToolKind::default(),
            intent: String::new(),
            pseudo_lines: Vec::new(),
            summary: String::new(),
            preview_lines: Vec::new(),
            hidden_lines_count: 0,
            status: ToolCallStatus::Succeeded,
            exit_code: None,
            duration_ms: None,
            mcp_route: None,
            linked_subagent_id: None,
            additions: 0,
            deletions: 0,
            artifact_id: None,
            artifact_title: None,
        }
    }
}

impl ToolTarget {
    /// 复制摘要；摘要为空时返回 `None`，不制造占位内容。
    pub fn copy_summary(&self) -> Option<String> {
        (!self.summary.trim().is_empty()).then(|| self.summary.clone())
    }

    /// 复制协议实际下发的输出预览。
    pub fn copy_output(&self) -> Option<String> {
        (!self.preview_lines.is_empty()).then(|| self.preview_lines.join("\n"))
    }

    /// 折叠态右侧的精简指标读数（`6 个文件 · 0.4s` 或 `+24 -5`）。
    pub fn metric_label(&self) -> Option<String> {
        if self.shows_diff_tally() && (self.additions > 0 || self.deletions > 0) {
            return Some(format!("+{} -{}", self.additions, self.deletions));
        }
        let lines = self.preview_lines.len();
        (lines > 0).then(|| crate::timeline::text::preview_line_count(lines))
    }

    /// 是否为差异着色条目。
    pub fn shows_diff_tally(&self) -> bool {
        self.kind.shows_diff_tally()
    }

    /// 是否已有 artifact 产出卡。
    pub fn artifact(&self) -> Option<(&str, &str)> {
        match (&self.artifact_id, &self.artifact_title) {
            (Some(id), Some(title)) => Some((id.as_str(), title.as_str())),
            _ => None,
        }
    }
}

/// 审批卡展示与决议所需的只读数据（不保存回调或 GPUI 句柄）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApprovalTarget {
    /// 审批标识。
    pub approval_id: String,
    /// 工具类别标签。
    pub tool_label: String,
    /// 工作区/分支标签。
    pub branch: String,
    /// 待执行命令或操作原文。
    pub command: String,
    /// 风险说明。
    pub warning: String,
    /// 发起代理。
    pub source: String,
    /// 创建时间（界面只读展示）。
    pub created_at: String,
    /// 是否命中高危红线。
    pub high_risk: bool,
    /// 协议是否允许会话级放行。
    pub allow_session_permitted: bool,
    /// 已决议审计摘要（`None` 表示仍待决）。
    pub audit: Option<String>,
}

/// 结构化提问选项（保留协议 ID，提交时原样回传）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskTargetOption {
    pub option_id: String,
    pub label: String,
    pub recommended: bool,
}

/// 结构化提问单题。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskTargetQuestion {
    pub question_id: String,
    pub prompt: String,
    pub multi_select: bool,
    pub options: Vec<AskTargetOption>,
}

/// 结构化提问卡的只读数据与提交审计。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskTarget {
    pub request_id: String,
    pub title: String,
    pub questions: Vec<AskTargetQuestion>,
    pub created_at: String,
    /// 已提交时间（`None` 表示仍待答）。
    pub submitted_at: Option<String>,
}

/// 行交互目标（只保存协议标识与必要只读数据，不保存回调或 GPUI 句柄）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineRowTarget {
    /// 权限审批：高危审批禁止会话级放行。
    Approval(ApprovalTarget),
    /// 结构化提问。
    Ask(AskTarget),
    /// Git 检查点预览。
    Checkpoint { checkpoint_id: String },
    /// 工具卡摘要、输出预览和状态。
    Tool(ToolTarget),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_kinds_are_registered_in_design_order() {
        assert_eq!(ToolKind::ALL.len(), 5);
        assert_eq!(ToolKind::default(), ToolKind::ReadGroup);
        assert!(ToolKind::ReadGroup.is_read_only());
        assert!(!ToolKind::FileEdit.is_read_only());
        assert!(!ToolKind::Terminal.is_read_only());
        assert!(!ToolKind::Mcp.is_read_only());
        assert!(!ToolKind::Subagent.is_read_only());
        // 只有文件编辑类展示差异着色数字。
        assert!(ToolKind::FileEdit.shows_diff_tally());
        assert!(!ToolKind::Terminal.shows_diff_tally());
        // 图标方块底色令牌按类别区分。
        assert_eq!(
            ToolKind::FileEdit.dark_accent_token(),
            dark::SEMANTIC_WARNING
        );
        assert_eq!(ToolKind::Mcp.light_accent_token(), light::SEMANTIC_HANDOFF);
    }

    #[test]
    fn tool_target_empty_fields_do_not_fabricate_copy() {
        let target = ToolTarget::default();
        assert_eq!(target.copy_summary(), None);
        assert_eq!(target.copy_output(), None);
        assert_eq!(target.metric_label(), None);
        assert_eq!(target.artifact(), None);
    }

    #[test]
    fn tool_target_metrics_prefer_diff_tally_for_edits() {
        let mut edit = ToolTarget {
            kind: ToolKind::FileEdit,
            additions: 24,
            deletions: 5,
            preview_lines: vec!["+1".to_string()],
            ..ToolTarget::default()
        };
        assert_eq!(edit.metric_label().as_deref(), Some("+24 -5"));
        // 无差异数字时回落到行数读数。
        edit.additions = 0;
        edit.deletions = 0;
        assert_eq!(edit.metric_label().as_deref(), Some("1 行"));

        let artifact = ToolTarget {
            artifact_id: Some("plan".to_string()),
            artifact_title: Some("实施计划".to_string()),
            ..ToolTarget::default()
        };
        assert_eq!(artifact.artifact(), Some(("plan", "实施计划")));
    }
}
