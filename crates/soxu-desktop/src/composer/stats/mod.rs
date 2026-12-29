//! 三色上下文圆环与 11 项会话遥测统计的呈现模型（纯逻辑 + 圆弧几何）。
//!
//! 规范来源：`pages/02-composer-and-handoff.md` §2.1 与 §3.7——
//! - **三色圆环**：按已用比例取主题三档语义色（绿 `< 65%`、琥珀 `65% – 88%`、
//!   绯红 `>= 88%`），精度保留一位小数；12 点钟起点顺时针圆弧；
//! - **11 项遥测统计**：轮次/步数、累计 Token、API 参考费用、平均/峰值/最近速度、
//!   缓存命中、缓存观察（8 行主表）+ 模型用时、工具用时、首 Token 延迟（3 行「更多统计」）；
//! - **空态**：无任何遥测时不渲染假数据，给出明确空态文案；
//! - **遥测文本严格禁止使用中圆点分隔符**（`·`），本模块所有格式化输出均受单测约束。
//!
//! 数据契约直接复用 [`soxu_protocol::SessionTelemetryStats`] 与
//! [`soxu_protocol::ContextUsageBand`]，本模块只做格式化、聚合与圆弧几何。

pub mod popover;
pub mod ring;
pub mod segments;

pub use popover::{stats_panel, stats_toggle_row};
pub use ring::progress_ring;
pub use segments::{
    CONTEXT_BAR_HEIGHT_PX, CONTEXT_BAR_WIDTH_PX, ContextBreakdown, ContextComposition,
    context_composition_bar,
};

use soxu_protocol::{ContextUsageBand, SessionTelemetryStats};

use crate::i18n::LocalizedStr;
use crate::i18n::composer_text as copy;

/// 圆环基准半径（px，`16×16` 视框内的描边半径）。
pub const RING_RADIUS_PX: f32 = 6.5;

/// 圆环描边宽度（px）。
pub const RING_STROKE_PX: f32 = 2.2;

/// 圆环百分比的一位小数呈现（`86.4%`；满量程显示 `100%`）。
pub fn format_usage_percent(pct: f64) -> String {
    let clamped = pct.clamp(0.0, 100.0);
    if clamped >= 99.95 {
        "100%".to_string()
    } else {
        format!("{clamped:.1}%")
    }
}

/// 上下文占用圆环的呈现快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UsageRing {
    /// 已用比例（`0.0..=100.0`）。
    pub percent: f64,
    /// 三段语义色档位（绿 / 琥珀 / 绯红）。
    pub band: ContextUsageBand,
    /// 是否满量程（渲染为整圈而非圆弧）。
    pub is_full: bool,
}

impl UsageRing {
    /// 由遥测快照推导圆环（限量为 0 时占比按 0 处理，避免除零）。
    pub fn from_stats(stats: &SessionTelemetryStats) -> Self {
        let percent = stats.context_usage_pct();
        Self {
            percent,
            band: ContextUsageBand::from_percentage(percent),
            is_full: percent >= 99.5,
        }
    }

    /// 一位小数的百分比文案。
    pub fn label(&self) -> String {
        format_usage_percent(self.percent)
    }

    /// 圆环是否处于空态（无任何上下文占用）。
    pub fn is_empty(&self) -> bool {
        self.percent <= 0.0
    }
}

/// 圆弧两个端点相对圆心的偏移（px，x 向右、y 向下），12 点钟为起点顺时针。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingArc {
    /// 起点偏移（`pct = 0` 时恒为 `(0, -r)`）。
    pub start: (f32, f32),
    /// 终点偏移。
    pub end: (f32, f32),
    /// 是否走大弧（`pct > 50`）。
    pub large_arc: bool,
}

/// 计算 12 点钟起点顺时针圆弧的端点几何。
///
/// 起点钳制在 `2%`、终点钳制在 `99.5%`：极小比例仍可见起笔、接近满量程时不吞掉缺口
/// （与移动端 `describeProgressArc` 同口径，但本实现保证可单测）。
pub fn ring_arc(percent: f64, radius: f32) -> RingArc {
    let clamped = percent.clamp(2.0, 99.5);
    let start_angle = -std::f64::consts::FRAC_PI_2;
    let end_angle = start_angle + (clamped / 100.0) * std::f64::consts::TAU;

    let offset = |angle: f64| {
        (
            (radius as f64 * angle.cos()) as f32,
            (radius as f64 * angle.sin()) as f32,
        )
    };

    RingArc {
        start: offset(start_angle),
        end: offset(end_angle),
        large_arc: clamped > 50.0,
    }
}

/// 遥测行的分组（主表 8 行 / 可折叠「更多统计」3 行）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TelemetryGroup {
    /// 主表（默认展开）。
    Primary,
    /// 「更多统计」折叠区。
    More,
}

/// 一行遥测统计。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TelemetryRow {
    /// 中文标签。
    pub label: LocalizedStr,
    /// 已格式化的数值。
    pub value: String,
    /// 分组。
    pub group: TelemetryGroup,
}

/// 遥测面板的呈现状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TelemetryView {
    /// 空态：没有任何可展示的遥测。
    Empty,
    /// 正常态：11 行（8 主表 + 3 更多）。
    Rows(Vec<TelemetryRow>),
}

impl TelemetryView {
    /// 行数（空态为 0）。
    pub fn len(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Rows(rows) => rows.len(),
        }
    }

    /// 是否为空态。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 按分组切分：`(主表行, 更多统计行)`。
    pub fn split(&self) -> (Vec<&TelemetryRow>, Vec<&TelemetryRow>) {
        let Self::Rows(rows) = self else {
            return (Vec::new(), Vec::new());
        };
        let primary = rows
            .iter()
            .filter(|row| row.group == TelemetryGroup::Primary)
            .collect();
        let more = rows
            .iter()
            .filter(|row| row.group == TelemetryGroup::More)
            .collect();
        (primary, more)
    }
}

/// 空态文案（无遥测时不渲染假数据）。
pub const EMPTY_TELEMETRY_LABEL: LocalizedStr = copy::STATS_EMPTY;

/// 是否整份遥测均为零值（空态判定）。
pub fn is_empty_stats(stats: &SessionTelemetryStats) -> bool {
    stats.turns == 0
        && stats.steps == 0
        && stats.used_context_tokens == 0
        && stats.total_tokens == 0
        && stats.api_cost_usd == 0.0
        && stats.avg_speed_tps == 0.0
        && stats.peak_speed_tps == 0.0
        && stats.recent_speed_tps == 0.0
        && stats.cache_hit_pct == 0.0
        && stats.cache_note.is_empty()
        && stats.model_duration_sec == 0.0
        && stats.tool_duration_sec == 0.0
        && stats.ttft_sec == 0.0
}

/// Token 数人类可读格式：`1.2M` / `31.5k` / `940`。
pub fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        format!("{tokens}")
    }
}

/// 参考费用格式：`$31.49`。
pub fn format_cost(usd: f64) -> String {
    format!("${usd:.2}")
}

/// 速率格式：`94.4 tok/s`。
pub fn format_speed(tps: f64) -> String {
    format!("{tps:.1} tok/s")
}

/// 百分比格式：`91.2%`。
pub fn format_percent(pct: f64) -> String {
    format!("{pct:.1}%")
}

/// 时长格式：`1分34秒` / `34秒` / `0秒`。
pub fn format_duration(sec: f64) -> String {
    let total = sec.max(0.0).round() as u64;
    let minutes = total / 60;
    let seconds = total % 60;
    if minutes > 0 {
        copy::duration_minutes_seconds(minutes, seconds)
    } else {
        copy::duration_seconds(seconds)
    }
}

/// 聚合 11 行遥测统计；整份为零值时返回 [`TelemetryView::Empty`]。
pub fn telemetry_view(stats: &SessionTelemetryStats) -> TelemetryView {
    if is_empty_stats(stats) {
        return TelemetryView::Empty;
    }

    let row = |label, value: String, group| TelemetryRow {
        label,
        value,
        group,
    };
    TelemetryView::Rows(vec![
        row(
            copy::ROW_TURNS_STEPS,
            format!("{} / {}", stats.turns, stats.steps),
            TelemetryGroup::Primary,
        ),
        row(
            copy::ROW_TOTAL_TOKENS,
            format_tokens(stats.total_tokens),
            TelemetryGroup::Primary,
        ),
        row(
            copy::ROW_API_COST,
            format_cost(stats.api_cost_usd),
            TelemetryGroup::Primary,
        ),
        row(
            copy::ROW_AVG_SPEED,
            format_speed(stats.avg_speed_tps),
            TelemetryGroup::Primary,
        ),
        row(
            copy::ROW_PEAK_SPEED,
            format_speed(stats.peak_speed_tps),
            TelemetryGroup::Primary,
        ),
        row(
            copy::ROW_RECENT_SPEED,
            format_speed(stats.recent_speed_tps),
            TelemetryGroup::Primary,
        ),
        row(
            copy::ROW_CACHE_HIT,
            format_percent(stats.cache_hit_pct),
            TelemetryGroup::Primary,
        ),
        row(
            copy::ROW_CACHE_NOTE,
            stats.cache_note.clone(),
            TelemetryGroup::Primary,
        ),
        row(
            copy::ROW_MODEL_TIME,
            format_duration(stats.model_duration_sec),
            TelemetryGroup::More,
        ),
        row(
            copy::ROW_TOOL_TIME,
            format_duration(stats.tool_duration_sec),
            TelemetryGroup::More,
        ),
        row(
            copy::ROW_TTFT,
            format_duration(stats.ttft_sec),
            TelemetryGroup::More,
        ),
    ])
}

/// 页脚主读数：`$31.49` 与 `94.4 tok/s`（无外框、无中圆点分隔符）。
pub struct FooterReadout {
    /// 参考费用（`None` 表示极窄屏省略该项）。
    pub cost: Option<String>,
    /// 最近速率读数。
    pub speed: String,
}

impl FooterReadout {
    /// 由遥测快照推导页脚读数；窄屏（`compact = true`）省略费用。
    pub fn from_stats(stats: &SessionTelemetryStats, compact: bool) -> Self {
        Self {
            cost: (!compact).then(|| format_cost(stats.api_cost_usd)),
            speed: format_speed(stats.recent_speed_tps),
        }
    }

    /// 拼接为单行文本（以空格分隔，禁止中圆点）。
    pub fn text(&self) -> String {
        match &self.cost {
            Some(cost) => format!("{cost} {}", self.speed),
            None => self.speed.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
