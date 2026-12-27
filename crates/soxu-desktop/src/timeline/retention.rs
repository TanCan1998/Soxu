//! 保留策略：按条数与字节双预算裁剪旧轮次，并折叠成一条头部摘要行。
//!
//! 设计依据：`docs/dev/resource-lifecycle-and-retention.md` §3 P1-2、§5 阶段 4。
//! 进行中轮次、待审批轮次与当前选中轮次经 [`TurnPins`] 声明后**永不裁剪**。

use crate::timeline::row::{RowId, RowTone, TimelineRow, TimelineRowKind};
use crate::timeline::text;
use crate::timeline::turn::TurnSnapshot;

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
    pub live_turn: Option<crate::timeline::turn::TurnId>,
    /// 当前选中（键盘焦点/导航高亮）的轮次。
    pub selected_turn: Option<crate::timeline::turn::TurnId>,
}

impl TurnPins {
    /// 构造钉住提示。
    pub fn new(
        live_turn: Option<crate::timeline::turn::TurnId>,
        selected_turn: Option<crate::timeline::turn::TurnId>,
    ) -> Self {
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
    pub(crate) fn merge(&mut self, other: Self) {
        self.dropped_turns = self.dropped_turns.saturating_add(other.dropped_turns);
        self.first_dropped_index = self.first_dropped_index.min(other.first_dropped_index);
        self.last_dropped_index = self.last_dropped_index.max(other.last_dropped_index);
    }

    /// 摘要行文案（导航、调试面板与测试共用同一定义）。
    pub fn label(&self) -> String {
        text::retention_summary_label(
            self.dropped_turns,
            self.first_dropped_index,
            self.last_dropped_index,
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

/// 按保留策略裁剪旧轮次，并把它折叠成一条摘要行放在列表头部。
///
/// 裁剪顺序：从最旧的轮次开始丢弃，直到同时满足条数与字节预算；
/// 待审批轮次（[`TurnSnapshot::needs_input`]）与 [`TurnPins`] 钉住的轮次永不丢弃，
/// 最后（最新）一轮无条件保留。未发生裁剪时原样返回入参（保留 `Rc` 复用语义）。
pub(crate) fn apply_retention(
    turns: Vec<TurnSnapshot>,
    rows: Vec<TimelineRow>,
    policy: RetentionPolicy,
    pins: TurnPins,
    prior_summary: Option<RetentionSummary>,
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
    let prior_row = prior_summary.as_ref().map(RetentionSummary::to_row);
    let prior_bytes = prior_row.as_ref().map_or(0, estimate_row_bytes);
    let keep_all = |mut turns: Vec<TurnSnapshot>, mut rows: Vec<TimelineRow>| {
        if let Some(row) = prior_row {
            let original_rows = rows.len();
            rows.insert(0, row);
            for turn in &mut turns {
                turn.first_row = turn.first_row.min(original_rows) + 1;
            }
        }
        (
            turns,
            rows,
            RetentionStats {
                retained_turns: turn_count,
                dropped_turns: prior_summary
                    .as_ref()
                    .map_or(0, |summary| summary.dropped_turns),
                estimated_bytes: total_bytes + prior_bytes,
            },
            prior_summary.clone(),
        )
    };

    if turn_count <= policy.max_turns && total_bytes + prior_bytes <= policy.max_bytes {
        return keep_all(turns, rows);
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
        return keep_all(turns, rows);
    }

    let mut summary = RetentionSummary {
        dropped_turns: dropped.len(),
        first_dropped_index: turns[dropped[0]].index,
        last_dropped_index: turns[*dropped.last().expect("dropped is non-empty")].index,
    };
    if let Some(prior) = prior_summary {
        summary.merge(prior);
    }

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
