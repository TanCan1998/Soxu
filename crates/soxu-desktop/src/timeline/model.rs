//! 时间线视图模型快照（内存视图输入，不做任何 I/O）。
//!
//! 数据来源是 Issue #129 约定的「内存视图模型/快照」：本模块只描述一条已经渲染
//! 就绪的对话流快照，不含 daemon、SQLite、Git 或子进程调用（渲染线程零阻塞铁律）。
//!
//! **逐帧性能不变量**（`pages/01-desktop-workbench.md` §7.1）：导航轨快照只允许
//! `Rc::ptr_eq` 做 `O(1)` 指针相等性比较，禁止每帧深度遍历消息切片。因此
//! [`TimelineSnapshot`] 的 `PartialEq` 对 `turns` / `rows` 走指针比较，
//! 行高度量与轮次顶部偏移在快照构建时**一次性**算好，渲染循环不再重算。
//!
//! **保留上限**（`docs/dev/resource-lifecycle-and-retention.md` §3 P1-2、§5 阶段 4）：
//! 快照构建时执行 [`RetentionPolicy`]——默认「最近 [`DEFAULT_RETENTION_MAX_TURNS`] 轮」
//! **且**「估算 [`DEFAULT_RETENTION_MAX_BYTES`] 字节」，两者取更严格者；被丢弃的
//! 旧轮次折叠成一条 [`RetentionSummary`] 摘要行放在列表头部（丢弃发生在头部，
//! 摘要必须出现在第一条保留轮次之前才能正确表达时序）。进行中轮次、待审批轮次与
//! 当前选中轮次经 [`TurnPins`] 声明后**永不裁剪**。

use std::collections::BTreeMap;
use std::rc::Rc;

use soxu_protocol::ToolCallStatus;

use crate::timeline::window::RowMetrics;

/// 轮次标识（单调递增；同一会话内唯一）。
pub type TurnId = u64;

/// 行标识（单调递增；用于展开态缓存与虚拟列表 key）。
pub type RowId = u64;

/// 默认保留的最大轮次数（「最近 500 轮」）。
pub const DEFAULT_RETENTION_MAX_TURNS: usize = 500;
/// 默认保留的估算字节预算（8 MiB）。
pub const DEFAULT_RETENTION_MAX_BYTES: usize = 8 * 1024 * 1024;
/// 折叠摘要行占用的保留行标识（`u64::MAX`，与递增正数行 id 永不冲突）。
pub const RETENTION_SUMMARY_ROW_ID: RowId = RowId::MAX;

/// 单行结构自身开销估算（`TimelineRow` 字段与堆分配记账）。
const ROW_STRUCT_BYTES: usize = 96;
/// 单轮结构自身开销估算（`TurnSnapshot` 字段与堆分配记账）。
const TURN_STRUCT_BYTES: usize = 128;
/// 每行正文的平均字节估算（行正文不进快照，只记 `body_lines`）。
const BODY_LINE_BYTES: usize = 64;
/// 折叠摘要行的字节预留：裁剪时先扣掉它，保证「保留模型 + 摘要行」仍落在预算内。
const RETENTION_SUMMARY_RESERVE_BYTES: usize = 256;

/// 单行最小高度：用户消息胶囊（`padding 12px 16px` + 正文）。
pub const USER_TURN_HEIGHT_PX: f32 = 64.0;
/// Agent 回复的身份头高度（03 §1 第 2 条：紧凑身份头 22px）。
pub const ASSISTANT_HEADER_HEIGHT_PX: f32 = 22.0;
/// 工具卡折叠态单行高度（03 §2：折叠态单行展示 34px）。
pub const TOOL_CARD_FOLDED_HEIGHT_PX: f32 = 34.0;
/// 工具卡详情区最大高度（与输出滚动区一致）。
pub const TOOL_DETAIL_MAX_HEIGHT_PX: f32 = 240.0;
/// `LiveSteps` 默认折叠的单行焦点微条高度（03 §7.2：30px 紧凑脉冲条）。
pub const LIVE_STEPS_HEIGHT_PX: f32 = 30.0;
/// 检查点锚点横条高度（03 §4：高 26px 的 `#121212` 胶囊）。
pub const CHECKPOINT_ANCHOR_HEIGHT_PX: f32 = 26.0;
/// 轮次间垂直间距（03 §1：`--soxu-space-6` = 24px）。
pub const TURN_GAP_PX: f32 = 24.0;
/// 正文行高估算（估算值，仅用于虚拟窗口，不参与排版真值）。
pub const BODY_LINE_HEIGHT_PX: f32 = 20.0;
/// 展开态详情行高估算。
pub const DETAIL_LINE_HEIGHT_PX: f32 = 18.0;
/// 审批卡折叠态高度估算（头部 + 96px 详情区 + 按钮行）。
pub const APPROVAL_CARD_HEIGHT_PX: f32 = 132.0;
/// 审批卡展开态高度估算（风险横幅、命令、元信息、按钮和拒绝指引余量）。
pub const APPROVAL_CARD_EXPANDED_HEIGHT_PX: f32 = 304.0;
/// 提问卡单选项行高（03 §5：桌面 `min-height: 36px`）。
pub const ASK_OPTION_HEIGHT_PX: f32 = 36.0;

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

/// 审批卡展示与决议所需的只读数据（不保存回调或 GPUI 句柄）。
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskTargetOption {
    pub option_id: String,
    pub label: String,
    pub recommended: bool,
}

/// 结构化提问单题。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskTargetQuestion {
    pub question_id: String,
    pub prompt: String,
    pub multi_select: bool,
    pub options: Vec<AskTargetOption>,
}

/// 结构化提问卡的只读数据与提交审计。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskTarget {
    pub request_id: String,
    pub title: String,
    pub questions: Vec<AskTargetQuestion>,
    pub created_at: String,
    /// 已提交时间（`None` 表示仍待答）。
    pub submitted_at: Option<String>,
}

/// 工具卡展示所需的只读数据。
///
/// 协议 v1 只提供摘要与预览行，不提供完整命令字段；渲染层不得根据标题猜测命令。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolTarget {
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

/// 保留策略：条数上限与字节预算，两者取更严格者。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetentionPolicy {
    /// 最多保留的轮次数。
    pub max_turns: usize,
    /// 保留模型的估算字节预算。
    pub max_bytes: usize,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            max_turns: DEFAULT_RETENTION_MAX_TURNS,
            max_bytes: DEFAULT_RETENTION_MAX_BYTES,
        }
    }
}

impl RetentionPolicy {
    /// 构造自定义策略；`max_turns` 至少为 1（最新一轮永远保留，否则时间线变空）。
    pub fn new(max_turns: usize, max_bytes: usize) -> Self {
        Self {
            max_turns: max_turns.max(1),
            max_bytes,
        }
    }

    /// 关闭裁剪（仅供需要全量模型的测试与调试面板使用）。
    pub fn unlimited() -> Self {
        Self {
            max_turns: usize::MAX,
            max_bytes: usize::MAX,
        }
    }
}

/// 「永不裁剪」提示：进行中轮次与当前选中轮次的标识。
///
/// 参考 Padu `apps/desktop/src/app/runtime.rs` 的 `session_is_reapable`：释放/裁剪
/// 前必须同时满足多个守卫（无活跃 turn、无实时后台工作），单一维度不构成裁剪理由。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TurnPins {
    /// 进行中轮次（`LiveSteps` 对应的那一轮）。
    pub live_turn: Option<TurnId>,
    /// 当前选中（键盘焦点/导航高亮）的轮次。
    pub selected_turn: Option<TurnId>,
}

impl TurnPins {
    /// 构造钉住提示。
    pub fn new(live_turn: Option<TurnId>, selected_turn: Option<TurnId>) -> Self {
        Self {
            live_turn,
            selected_turn,
        }
    }

    /// 该轮是否被钉住（永不裁剪）。
    pub fn pins(&self, turn: &TurnSnapshot) -> bool {
        self.live_turn == Some(turn.id) || self.selected_turn == Some(turn.id)
    }
}

/// 保留策略的诊断结果（仅调试面板与测试使用，**不进协议**）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetentionStats {
    /// 实际保留的轮次数。
    pub retained_turns: usize,
    /// 被折叠的轮次数。
    pub dropped_turns: usize,
    /// 保留模型的估算字节数（含折叠摘要行）。
    pub estimated_bytes: usize,
}

/// 被丢弃轮次的折叠摘要（同时是导航锚点与调试信息）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetentionSummary {
    /// 折叠的轮次数。
    pub dropped_turns: usize,
    /// 被丢弃范围的首个轮次序号（原始 `TurnSnapshot::index`）。
    pub first_dropped_index: usize,
    /// 被丢弃范围的末个轮次序号（含）。
    pub last_dropped_index: usize,
}

impl RetentionSummary {
    /// 摘要行文案（导航、调试面板与测试共用同一定义）。
    pub fn label(&self) -> String {
        format!(
            "已折叠 {} 轮（#{}–#{}）",
            self.dropped_turns, self.first_dropped_index, self.last_dropped_index
        )
    }

    /// 折叠摘要行。
    ///
    /// 复用检查点胶囊栅格承载：`TimelineRowKind` 是 view 层穷举匹配的冻结枚举，
    /// 在未开放 view 层变更前不新增变体，避免跨模块契约漂移。
    pub fn to_row(&self) -> TimelineRow {
        TimelineRow::new(
            RETENTION_SUMMARY_ROW_ID,
            TimelineRowKind::Checkpoint,
            self.label(),
            0,
        )
        .with_tone(RowTone::Handoff)
    }
}

/// 单行估算字节（结构开销 + 字符串 + 正文行估算）。
pub fn estimate_row_bytes(row: &TimelineRow) -> usize {
    ROW_STRUCT_BYTES
        + row.title.len()
        + row.subtitle.as_ref().map_or(0, String::len)
        + row.body_lines * BODY_LINE_BYTES
}

/// 单轮估算字节（结构开销 + 提问摘要）。
pub fn estimate_turn_bytes(turn: &TurnSnapshot) -> usize {
    TURN_STRUCT_BYTES + turn.prompt_preview.len()
}

/// 每轮占据的行区间 `[start, end)`（按 `first_row` 切分，越界钳制）。
fn turn_row_bounds(turns: &[TurnSnapshot], rows_len: usize) -> Vec<(usize, usize)> {
    turns
        .iter()
        .enumerate()
        .map(|(i, turn)| {
            let start = turn.first_row.min(rows_len);
            let end = turns
                .get(i + 1)
                .map_or(rows_len, |next| next.first_row.min(rows_len))
                .max(start);
            (start, end)
        })
        .collect()
}

/// 一次渲染就绪的对话流快照。
///
/// 构建时一次性算好行高度量 [`RowMetrics`] 与轮次顶部偏移，渲染循环只做只读访问；
/// 同一时机按 [`RetentionPolicy`] 裁剪旧轮次并折叠为一条摘要行。
#[derive(Clone, Debug)]
pub struct TimelineSnapshot {
    turns: Rc<Vec<TurnSnapshot>>,
    rows: Rc<Vec<TimelineRow>>,
    targets: Rc<BTreeMap<RowId, TimelineRowTarget>>,
    metrics: Rc<RowMetrics>,
    turn_tops: Rc<Vec<f32>>,
    live_steps: Option<String>,
    reset_generation: u64,
    retention: RetentionStats,
    retention_summary: Option<RetentionSummary>,
}

impl PartialEq for TimelineSnapshot {
    /// 逐帧热路径：只比较指针与重置代次（`pages/01-desktop-workbench.md` §7.1）。
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.turns, &other.turns)
            && Rc::ptr_eq(&self.rows, &other.rows)
            && Rc::ptr_eq(&self.targets, &other.targets)
            && self.reset_generation == other.reset_generation
            && self.live_steps == other.live_steps
    }
}

impl Eq for TimelineSnapshot {}

impl Default for TimelineSnapshot {
    fn default() -> Self {
        Self::new(Vec::new(), Vec::new(), None)
    }
}

impl TimelineSnapshot {
    /// 由轮次、行与可选的 `LiveSteps` 单行文案构建快照（应用默认保留策略）。
    pub fn new(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
    ) -> Self {
        Self::new_with_targets(turns, rows, live_steps, BTreeMap::new())
    }

    /// 构建带行交互目标的时间线快照。
    pub fn new_with_targets(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
        targets: BTreeMap<RowId, TimelineRowTarget>,
    ) -> Self {
        Self::new_with_retention(
            turns,
            rows,
            live_steps,
            targets,
            RetentionPolicy::default(),
            TurnPins::default(),
        )
    }

    /// 带显式保留策略与「永不裁剪」提示构建快照。
    pub fn new_with_retention(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
        targets: BTreeMap<RowId, TimelineRowTarget>,
        policy: RetentionPolicy,
        pins: TurnPins,
    ) -> Self {
        let (turns, rows, retention, retention_summary) =
            apply_retention(turns, rows, policy, pins);
        Self::from_parts(
            turns,
            rows,
            live_steps,
            targets,
            retention,
            retention_summary,
        )
    }

    fn from_parts(
        turns: Vec<TurnSnapshot>,
        rows: Vec<TimelineRow>,
        live_steps: Option<String>,
        targets: BTreeMap<RowId, TimelineRowTarget>,
        retention: RetentionStats,
        retention_summary: Option<RetentionSummary>,
    ) -> Self {
        let metrics =
            RowMetrics::from_heights(rows.iter().map(TimelineRow::estimated_height_px).collect());
        let turn_tops = turns
            .iter()
            .map(|turn| metrics.top_of(turn.first_row))
            .collect();
        Self {
            turns: Rc::new(turns),
            rows: Rc::new(rows),
            targets: Rc::new(targets),
            metrics: Rc::new(metrics),
            turn_tops: Rc::new(turn_tops),
            live_steps,
            reset_generation: 0,
            retention,
            retention_summary,
        }
    }

    /// 重置代次（会话切换时递增，导航轨据此清空悬停/焦点缓存）。
    pub fn with_reset_generation(mut self, generation: u64) -> Self {
        self.reset_generation = generation;
        self
    }

    /// 重置代次。
    pub fn reset_generation(&self) -> u64 {
        self.reset_generation
    }

    /// 轮次列表。
    pub fn turns(&self) -> &[TurnSnapshot] {
        &self.turns
    }

    /// 行列表。
    pub fn rows(&self) -> &[TimelineRow] {
        &self.rows
    }

    /// 指定行的交互目标。
    pub fn target(&self, row_id: RowId) -> Option<&TimelineRowTarget> {
        self.targets.get(&row_id)
    }

    /// 行高度量（构建时算好）。
    pub fn metrics(&self) -> &RowMetrics {
        &self.metrics
    }

    /// 各轮次顶部偏移（px）。
    pub fn turn_tops(&self) -> &[f32] {
        &self.turn_tops
    }

    /// `LiveSteps` 折叠态单行文案（`None` 表示本次没有实时步骤）。
    pub fn live_steps(&self) -> Option<&str> {
        self.live_steps.as_deref()
    }

    /// 与另一份快照共享同一 `turns` / `rows` 指针（导航轨 `O(1)` 复用判定）。
    pub fn shares_storage_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.turns, &other.turns) && Rc::ptr_eq(&self.rows, &other.rows)
    }

    /// 保留策略诊断（仅调试面板与测试使用，不进协议）。
    pub fn retention(&self) -> RetentionStats {
        self.retention
    }

    /// 实际保留的轮次数。
    pub fn retained_turns(&self) -> usize {
        self.retention.retained_turns
    }

    /// 被折叠的轮次数（未裁剪时为 0）。
    pub fn dropped_turns(&self) -> usize {
        self.retention.dropped_turns
    }

    /// 保留模型的估算字节数。
    pub fn estimated_bytes(&self) -> usize {
        self.retention.estimated_bytes
    }

    /// 折叠摘要（未裁剪时为 `None`）。
    pub fn retention_summary(&self) -> Option<&RetentionSummary> {
        self.retention_summary.as_ref()
    }
}

/// 按保留策略裁剪旧轮次，并把它折叠成一条摘要行放在列表头部。
///
/// 裁剪顺序：从最旧的轮次开始丢弃，直到同时满足条数与字节预算；
/// 待审批轮次（[`TurnSnapshot::needs_input`]）与 [`TurnPins`] 钉住的轮次永不丢弃，
/// 最后（最新）一轮无条件保留。未发生裁剪时原样返回入参（保留 `Rc` 复用语义）。
fn apply_retention(
    turns: Vec<TurnSnapshot>,
    rows: Vec<TimelineRow>,
    policy: RetentionPolicy,
    pins: TurnPins,
) -> (
    Vec<TurnSnapshot>,
    Vec<TimelineRow>,
    RetentionStats,
    Option<RetentionSummary>,
) {
    let row_bytes: usize = rows.iter().map(estimate_row_bytes).sum();
    let turn_bytes_total: usize = turns.iter().map(estimate_turn_bytes).sum();
    let total_bytes = row_bytes + turn_bytes_total;
    let turn_count = turns.len();

    if turn_count <= policy.max_turns && total_bytes <= policy.max_bytes {
        return (
            turns,
            rows,
            RetentionStats {
                retained_turns: turn_count,
                dropped_turns: 0,
                estimated_bytes: total_bytes,
            },
            None,
        );
    }

    let bounds = turn_row_bounds(&turns, rows.len());
    let costs: Vec<usize> = turns
        .iter()
        .zip(&bounds)
        .map(|(turn, (start, end))| {
            estimate_turn_bytes(turn)
                + rows[*start..*end]
                    .iter()
                    .map(estimate_row_bytes)
                    .sum::<usize>()
        })
        .collect();

    // 摘要行本身也占预算：先扣掉预留额度再裁决。
    let byte_target = policy
        .max_bytes
        .saturating_sub(RETENTION_SUMMARY_RESERVE_BYTES);
    let mut keep = vec![true; turns.len()];
    let mut retained = turns.len();
    let mut retained_bytes = total_bytes;
    let last_index = turns.len().saturating_sub(1);
    for (index, turn) in turns.iter().enumerate().take(last_index) {
        if retained <= policy.max_turns && retained_bytes <= byte_target {
            break;
        }
        if turn.needs_input || pins.pins(turn) {
            continue;
        }
        keep[index] = false;
        retained -= 1;
        retained_bytes -= costs[index];
    }

    let dropped: Vec<usize> = (0..turns.len()).filter(|i| !keep[*i]).collect();
    if dropped.is_empty() {
        return (
            turns,
            rows,
            RetentionStats {
                retained_turns: turn_count,
                dropped_turns: 0,
                estimated_bytes: total_bytes,
            },
            None,
        );
    }

    let summary = RetentionSummary {
        dropped_turns: dropped.len(),
        first_dropped_index: turns[dropped[0]].index,
        last_dropped_index: turns[*dropped.last().expect("dropped 非空")].index,
    };

    let mut new_rows: Vec<TimelineRow> = Vec::with_capacity(rows.len());
    new_rows.push(summary.to_row());
    // 首轮起行之前的无主行（防御 `first_row` 不从 0 开始的调用方）原样保留。
    let leading_end = bounds
        .first()
        .map_or(0, |(start, _)| *start)
        .min(rows.len());
    new_rows.extend(rows[..leading_end].iter().cloned());

    let mut new_turns: Vec<TurnSnapshot> = Vec::with_capacity(retained);
    let mut cursor = new_rows.len();
    for (index, turn) in turns.iter().enumerate() {
        let (start, end) = bounds[index];
        if !keep[index] {
            continue;
        }
        let mut kept = turn.clone();
        kept.first_row = cursor;
        cursor += end - start;
        new_rows.extend(rows[start..end].iter().cloned());
        new_turns.push(kept);
    }

    let estimated_bytes = new_rows.iter().map(estimate_row_bytes).sum::<usize>()
        + new_turns.iter().map(estimate_turn_bytes).sum::<usize>();
    let stats = RetentionStats {
        retained_turns: new_turns.len(),
        dropped_turns: summary.dropped_turns,
        estimated_bytes,
    };
    (new_turns, new_rows, stats, Some(summary))
}

#[cfg(test)]
mod tests {
    use super::*;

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
            USER_TURN_HEIGHT_PX + BODY_LINE_HEIGHT_PX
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
}
