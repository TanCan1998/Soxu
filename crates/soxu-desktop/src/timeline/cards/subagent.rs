//! 子代理委派卡（`Subagent` / `Handoff`）。

use crate::theme::tokens::color::{dark, light};
use crate::timeline::cards::SUBAGENT_RECENT_ACTIVITY_LIMIT;
use crate::timeline::model::{RowId, RowTone, TimelineRow, TimelineRowKind, ToolKind};
use crate::timeline::text;

/// 子代理委派卡。
#[derive(Clone, Debug)]
pub struct SubagentCard {
    /// 子代理名（`pi` / `codex` / `claude` …）。
    pub agent: String,
    /// 模型标识。
    pub model: String,
    /// 一句话意图。
    pub intent: String,
    /// 是否仍在运行。
    pub running: bool,
    /// 是否有待审批请求（卡片边框升级为琥珀呼吸态）。
    pub pending_approval: bool,
    /// 最近 3 条工具活动摘要。
    pub recent_activity: Vec<String>,
}

impl SubagentCard {
    /// 构造子代理卡。
    pub fn new(
        agent: impl Into<String>,
        model: impl Into<String>,
        intent: impl Into<String>,
    ) -> Self {
        Self {
            agent: agent.into(),
            model: model.into(),
            intent: intent.into(),
            running: true,
            pending_approval: false,
            recent_activity: Vec::new(),
        }
    }

    /// 折叠态摘要。
    pub fn summary(&self) -> String {
        text::subagent_summary(&self.agent, &self.model, &self.intent, self.running)
    }

    /// 卡片描边令牌：待审批时升级为琥珀描边，否则常态 `border.subtle`。
    pub fn dark_border_token(&self) -> u32 {
        if self.pending_approval {
            dark::SEMANTIC_WARNING
        } else {
            dark::BORDER_SUBTLE
        }
    }

    /// 浅色模式对应的描边令牌。
    pub fn light_border_token(&self) -> u32 {
        if self.pending_approval {
            light::SEMANTIC_WARNING
        } else {
            light::BORDER_SUBTLE
        }
    }

    /// 最近 3 条活动（按时间正序）。
    pub fn recent_activity(&self) -> &[String] {
        let start = self
            .recent_activity
            .len()
            .saturating_sub(SUBAGENT_RECENT_ACTIVITY_LIMIT);
        self.recent_activity.get(start..).unwrap_or(&[])
    }

    /// 转为对话流行：待审批 → 琥珀，运行中 → 电光蓝，其余中性。
    pub fn row(&self, id: RowId) -> TimelineRow {
        let tone = if self.pending_approval {
            RowTone::NeedsInput
        } else if self.running {
            RowTone::Running
        } else {
            RowTone::Neutral
        };
        TimelineRow::new(
            id,
            TimelineRowKind::ToolCard,
            self.summary(),
            self.recent_activity.len(),
        )
        .expanded(true)
        .with_tone(tone)
    }

    /// Oryn 工具卡类别。
    pub fn kind() -> ToolKind {
        ToolKind::Subagent
    }
}
