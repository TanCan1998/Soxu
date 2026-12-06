//! 对话流单行：行类别、视觉语义、行结构与高度估算。
//!
//! 纯数据与纯函数，不持有 GPUI 句柄、不做 I/O。

use crate::timeline::geometry::{
    APPROVAL_CARD_EXPANDED_HEIGHT_PX, ASK_OPTION_HEIGHT_PX, ASSISTANT_HEADER_HEIGHT_PX,
    BODY_LINE_HEIGHT_PX, CHECKPOINT_ANCHOR_HEIGHT_PX, DETAIL_LINE_HEIGHT_PX, LIVE_STEPS_HEIGHT_PX,
    TOOL_CARD_FOLDED_HEIGHT_PX, TOOL_DETAIL_MAX_HEIGHT_PX, USER_TURN_HEIGHT_PX,
};

/// 行标识（单调递增；用于展开态缓存与虚拟列表 key）。
pub type RowId = u64;

/// 对话流行类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimelineRowKind {
    /// 用户消息（右对齐胶囊）。
    UserMessage,
    /// Agent 回复（无气泡全宽）。
    AssistantMessage,
    /// 5 类结构化工具卡中的一张。
    ToolCard,
    /// 权限审批卡（`PermissionGateCard`）。
    ApprovalGate,
    /// 结构化提问卡（`PendingUserInput`）。
    AskQuestion,
    /// 轮次检查点锚点横条。
    Checkpoint,
    /// 实时步骤焦点条（`LiveSteps`）。
    LiveSteps,
}

impl TimelineRowKind {
    /// 全部行类别。
    pub const ALL: [Self; 7] = [
        Self::UserMessage,
        Self::AssistantMessage,
        Self::ToolCard,
        Self::ApprovalGate,
        Self::AskQuestion,
        Self::Checkpoint,
        Self::LiveSteps,
    ];

    /// 是否属于「人类必须决策」的行（审批 / 提问）。
    pub fn needs_human(&self) -> bool {
        matches!(self, Self::ApprovalGate | Self::AskQuestion)
    }
}

/// 行高度估算：输入类别、展开态与正文行数，输出 px。
///
/// 这是**估算**（虚拟列表用），不是排版真值；`overscan` 与钳制在
/// [`crate::timeline::window`] 里兜住估算误差。
pub fn estimate_height_px(kind: TimelineRowKind, expanded: bool, body_lines: usize) -> f32 {
    let body = body_lines as f32;
    match kind {
        TimelineRowKind::UserMessage => USER_TURN_HEIGHT_PX + body * BODY_LINE_HEIGHT_PX,
        TimelineRowKind::AssistantMessage => {
            ASSISTANT_HEADER_HEIGHT_PX + body * BODY_LINE_HEIGHT_PX
        }
        TimelineRowKind::ToolCard => {
            if expanded {
                TOOL_CARD_FOLDED_HEIGHT_PX
                    + 56.0
                    + (body * DETAIL_LINE_HEIGHT_PX).min(TOOL_DETAIL_MAX_HEIGHT_PX)
            } else {
                TOOL_CARD_FOLDED_HEIGHT_PX
            }
        }
        TimelineRowKind::ApprovalGate => {
            if expanded {
                APPROVAL_CARD_EXPANDED_HEIGHT_PX
            } else {
                TOOL_CARD_FOLDED_HEIGHT_PX
            }
        }
        TimelineRowKind::AskQuestion => {
            if expanded {
                104.0 + body * (ASK_OPTION_HEIGHT_PX + 4.0)
            } else {
                TOOL_CARD_FOLDED_HEIGHT_PX
            }
        }
        TimelineRowKind::Checkpoint => CHECKPOINT_ANCHOR_HEIGHT_PX,
        TimelineRowKind::LiveSteps => {
            if expanded {
                LIVE_STEPS_HEIGHT_PX + body * DETAIL_LINE_HEIGHT_PX
            } else {
                LIVE_STEPS_HEIGHT_PX
            }
        }
    }
}

/// 行视觉语义（只决定描边/微标颜色，不承载文字；MASTER 铁律：语义色必须配文字标签）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowTone {
    /// 中性灰：普通卡片与消息。
    Neutral,
    /// 电光蓝：正在运行（工具/子代理）。
    Running,
    /// 琥珀：待人工审批。
    NeedsInput,
    /// 绯红：高危红线或失败。
    Danger,
    /// 紫罗兰：检查点与跨代理移交。
    Handoff,
}

impl RowTone {
    /// 深色模式描边令牌。
    pub fn dark_token(self) -> u32 {
        use crate::tokens::color::dark;
        match self {
            Self::Neutral => dark::BORDER_SUBTLE,
            Self::Running => dark::SEMANTIC_RUNNING,
            Self::NeedsInput => dark::SEMANTIC_WARNING,
            Self::Danger => dark::SEMANTIC_DANGER,
            Self::Handoff => dark::SEMANTIC_HANDOFF,
        }
    }

    /// 浅色模式描边令牌。
    pub fn light_token(self) -> u32 {
        use crate::tokens::color::light;
        match self {
            Self::Neutral => light::BORDER_SUBTLE,
            Self::Running => light::SEMANTIC_RUNNING,
            Self::NeedsInput => light::SEMANTIC_WARNING,
            Self::Danger => light::SEMANTIC_DANGER,
            Self::Handoff => light::SEMANTIC_HANDOFF,
        }
    }
}

/// 一行对话流（视图渲染所需的全部只读字段）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineRow {
    /// 行标识。
    pub id: RowId,
    /// 行类别。
    pub kind: TimelineRowKind,
    /// 是否展开。
    pub expanded: bool,
    /// 折叠态标题（已本地化，视图直接渲染）。
    pub title: String,
    /// 可选副标题（如路径前缀、MCP 路由来源）。
    pub subtitle: Option<String>,
    /// 正文/详情行数（用于高度估算与截断提示）。
    pub body_lines: usize,
    /// 视觉语义（描边/微标颜色）。
    pub tone: RowTone,
}

impl TimelineRow {
    /// 构造一行。
    pub fn new(
        id: RowId,
        kind: TimelineRowKind,
        title: impl Into<String>,
        body_lines: usize,
    ) -> Self {
        Self {
            id,
            kind,
            expanded: false,
            title: title.into(),
            subtitle: None,
            body_lines,
            tone: RowTone::Neutral,
        }
    }

    /// 设置副标题。
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 设置展开态。
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    /// 设置视觉语义。
    pub fn with_tone(mut self, tone: RowTone) -> Self {
        self.tone = tone;
        self
    }

    /// 该行估算高度。
    pub fn estimated_height_px(&self) -> f32 {
        estimate_height_px(self.kind, self.expanded, self.body_lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_estimate_is_monotonic_and_expansion_costs_more() {
        for kind in TimelineRowKind::ALL {
            let collapsed = estimate_height_px(kind, false, 3);
            let expanded = estimate_height_px(kind, true, 3);
            assert!(expanded >= collapsed, "{kind:?} 展开态不应比折叠态矮");
            let longer = estimate_height_px(kind, true, 30);
            assert!(longer >= expanded, "{kind:?} 行数增加高度不应下降");
        }
        assert_eq!(
            estimate_height_px(TimelineRowKind::ToolCard, false, 99),
            TOOL_CARD_FOLDED_HEIGHT_PX
        );
        assert_eq!(
            estimate_height_px(TimelineRowKind::Checkpoint, true, 99),
            CHECKPOINT_ANCHOR_HEIGHT_PX
        );
        assert!(TimelineRowKind::ApprovalGate.needs_human());
        assert!(!TimelineRowKind::ToolCard.needs_human());
    }

    #[test]
    fn row_tone_maps_to_semantic_tokens() {
        use crate::tokens::color::{dark, light};
        assert_eq!(RowTone::Neutral.dark_token(), dark::BORDER_SUBTLE);
        assert_eq!(RowTone::Running.dark_token(), dark::SEMANTIC_RUNNING);
        assert_eq!(RowTone::NeedsInput.dark_token(), dark::SEMANTIC_WARNING);
        assert_eq!(RowTone::Danger.dark_token(), dark::SEMANTIC_DANGER);
        assert_eq!(RowTone::Handoff.dark_token(), dark::SEMANTIC_HANDOFF);
        assert_eq!(RowTone::Danger.light_token(), light::SEMANTIC_DANGER);
        // 行默认中性色，构造器可覆盖。
        let plain = TimelineRow::new(7, TimelineRowKind::ToolCard, "修改 a.rs (+1 -0)", 1);
        assert_eq!(plain.tone, RowTone::Neutral);
        assert_eq!(plain.with_tone(RowTone::Danger).tone, RowTone::Danger);
    }
}
