//! 轮次摘要：导航轨、检查点与保留策略共用的只读轮次模型。

/// 轮次标识（单调递增；同一会话内唯一）。
pub type TurnId = u64;

/// 单个轮次（用户提问 + Agent 回复 + 工具活动）的导航摘要。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnSnapshot {
    /// 轮次标识。
    pub id: TurnId,
    /// 轮次序号（0 基）。
    pub index: usize,
    /// 用户提问摘要（导航轨悬停气泡，前 48 字）。
    pub prompt_preview: String,
    /// 该轮在 `rows` 中的首个行下标。
    pub first_row: usize,
    /// 该轮是否含待人工审批（琥珀刻度）。
    pub needs_input: bool,
    /// 该轮是否含检查点（紫罗兰点缀），值为检查点序号。
    pub checkpoint: Option<u32>,
}

impl TurnSnapshot {
    /// 构造轮次摘要。
    pub fn new(
        id: TurnId,
        index: usize,
        prompt_preview: impl Into<String>,
        first_row: usize,
    ) -> Self {
        Self {
            id,
            index,
            prompt_preview: prompt_preview.into(),
            first_row,
            needs_input: false,
            checkpoint: None,
        }
    }

    /// 标记该轮含待审批。
    pub fn with_needs_input(mut self, needs_input: bool) -> Self {
        self.needs_input = needs_input;
        self
    }

    /// 标记该轮含检查点。
    pub fn with_checkpoint(mut self, ordinal: Option<u32>) -> Self {
        self.checkpoint = ordinal;
        self
    }
}
