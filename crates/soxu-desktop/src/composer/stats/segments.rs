//! 上下文构成条：系统提示 / 对话历史 / 工具输出 / 剩余可用 4 段。
//!
//! 诚实红线：协议遥测只提供 `used_context_tokens` 与 `context_window_limit`，
//! 不提供三段细分；缺失的细分一律以 `None` 占位，绝不伪造数字。

use gpui::{Div, Hsla, ParentElement, Styled, div, prelude::*, px};
use soxu_protocol::SessionTelemetryStats;

use super::format_tokens;
use crate::i18n::LocalizedStr;
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

/// 构成条固定宽度（px，浮层内信息条）。
pub const CONTEXT_BAR_WIDTH_PX: f32 = 240.0;
/// 构成条高度（px，细进度条）。
pub const CONTEXT_BAR_HEIGHT_PX: f32 = 6.0;

/// 协议未覆盖的三段细分构成（由调用方按真实遥测注入，缺省为 `None`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextBreakdown {
    pub system_tokens: Option<u64>,
    pub history_tokens: Option<u64>,
    pub tools_tokens: Option<u64>,
}

/// 4 段上下文构成投影。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextComposition {
    pub limit: Option<u64>,
    pub used: Option<u64>,
    pub remaining: Option<u64>,
    pub system: Option<u64>,
    pub history: Option<u64>,
    pub tools: Option<u64>,
    pub has_breakdown: bool,
    pub is_empty: bool,
}

impl ContextComposition {
    /// 由遥测快照投影；无细分遥测时前三段为 `None` 占位。
    pub fn from_stats(stats: &SessionTelemetryStats) -> Self {
        Self::from_stats_with_breakdown(stats, None)
    }

    /// 由遥测快照与可选真实细分构成投影。
    pub fn from_stats_with_breakdown(
        stats: &SessionTelemetryStats,
        breakdown: Option<&ContextBreakdown>,
    ) -> Self {
        let limit = (stats.context_window_limit > 0).then_some(stats.context_window_limit);
        let used = limit.map(|_| stats.used_context_tokens.min(stats.context_window_limit));
        let remaining = limit.map(|limit| limit.saturating_sub(stats.used_context_tokens));
        let (system, history, tools) = match (limit, breakdown) {
            (Some(limit), Some(parts)) => (
                parts.system_tokens.map(|value| value.min(limit)),
                parts.history_tokens.map(|value| value.min(limit)),
                parts.tools_tokens.map(|value| value.min(limit)),
            ),
            _ => (None, None, None),
        };
        let has_breakdown = system.is_some() || history.is_some() || tools.is_some();
        Self {
            limit,
            used,
            remaining,
            system,
            history,
            tools,
            has_breakdown,
            is_empty: limit.is_none(),
        }
    }

    /// 各段占限额的百分比（`0..=100`）；未知段返回 `None`。
    pub fn ratio(&self, tokens: Option<u64>) -> Option<f64> {
        let limit = self.limit?;
        let tokens = tokens?;
        Some((tokens as f64 / limit as f64 * 100.0).clamp(0.0, 100.0))
    }
}

/// 一段图例/条形数据。
pub struct SegmentSpec {
    pub label: LocalizedStr,
    pub tokens: Option<u64>,
    pub ratio: Option<f64>,
    pub color: Hsla,
}

impl ContextComposition {
    /// 4 段展示规格（系统提示 / 对话历史 / 工具输出 / 剩余可用）。
    pub fn segments(&self, palette: &Palette) -> [SegmentSpec; 4] {
        [
            SegmentSpec {
                label: LocalizedStr::new("stats.segmentSystem"),
                tokens: self.system,
                ratio: self.ratio(self.system),
                color: palette.semantic_accent,
            },
            SegmentSpec {
                label: LocalizedStr::new("stats.segmentHistory"),
                tokens: self.history,
                ratio: self.ratio(self.history),
                color: palette.semantic_running,
            },
            SegmentSpec {
                label: LocalizedStr::new("stats.segmentTools"),
                tokens: self.tools,
                ratio: self.ratio(self.tools),
                color: palette.semantic_handoff,
            },
            SegmentSpec {
                label: LocalizedStr::new("stats.segmentRemaining"),
                tokens: self.remaining,
                ratio: self.ratio(self.remaining),
                color: palette.text_tertiary,
            },
        ]
    }
}

/// 进度条从左到右的有色段（`ratio` 为占限额百分比，`0..=100`）。
///
/// - 有细分时按 4 段顺序排列（系统提示 / 历史 / 工具 / 剩余）；
/// - 无细分但有遥测时只绘制左侧单一「已用」段，右侧空白轨道即剩余，
///   绝不把 `remaining` 反向画到最左端。
fn bar_parts(composition: &ContextComposition, palette: &Palette) -> Vec<(f64, Hsla)> {
    if composition.is_empty {
        return Vec::new();
    }
    if !composition.has_breakdown {
        return composition
            .ratio(composition.used)
            .filter(|ratio| *ratio > 0.0)
            .map(|ratio| vec![(ratio, palette.semantic_running)])
            .unwrap_or_default();
    }
    composition
        .segments(palette)
        .into_iter()
        .filter_map(|segment| {
            segment
                .ratio
                .filter(|ratio| *ratio > 0.0)
                .map(|ratio| (ratio, segment.color))
        })
        .collect()
}

/// 渲染 4 段上下文构成条与图例（无遥测时显示优雅占位）。
pub fn context_composition_bar(composition: &ContextComposition, palette: &Palette) -> Div {
    let segments = composition.segments(palette);
    let track = palette.surface_control;
    let border = palette.border_subtle;
    let mut bar = div()
        .debug_selector(|| "composer-context-segments".into())
        .flex()
        .flex_row()
        .items_center()
        .w(px(CONTEXT_BAR_WIDTH_PX))
        .h(px(CONTEXT_BAR_HEIGHT_PX))
        .rounded(px(radius::RADIUS_PILL_PX))
        .bg(track)
        .border_1()
        .border_color(border)
        .overflow_hidden();
    for (ratio, color) in bar_parts(composition, palette) {
        let width = (ratio / 100.0) as f32 * CONTEXT_BAR_WIDTH_PX;
        bar = bar.child(div().flex_none().h_full().w(px(width)).bg(color));
    }
    let mut legend = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(spacing::SPACE_2_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_secondary);
    let unavailable = LocalizedStr::new("stats.segmentUnavailableValue");
    for segment in &segments {
        let value = segment
            .tokens
            .map(format_tokens)
            .unwrap_or_else(|| unavailable.to_owned());
        legend = legend.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_1_PX))
                .child(
                    div()
                        .flex_none()
                        .size(px(spacing::SPACE_2_PX))
                        .rounded(px(radius::RADIUS_PILL_PX))
                        .bg(segment.color),
                )
                .child(segment.label)
                .child(div().text_color(palette.text_primary).child(value)),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_5_PX))
        .w_full()
        .min_w_0()
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(copy::STATS_TITLE)
                .child(" ")
                .child(LocalizedStr::new("stats.contextComposition")),
        )
        .child(bar)
        .child(legend)
        .when(
            !composition.has_breakdown && !composition.is_empty,
            |panel| {
                panel.child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(LocalizedStr::new("stats.segmentBreakdownUnavailable")),
                )
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_telemetry_stays_honest_placeholder() {
        let stats = SessionTelemetryStats::default();
        let composition = ContextComposition::from_stats(&stats);
        assert!(composition.is_empty);
        assert_eq!(composition.used, None);
        assert_eq!(composition.remaining, None);
        assert_eq!(composition.system, None);
        assert_eq!(composition.history, None);
        assert_eq!(composition.tools, None);
        assert!(!composition.has_breakdown);
    }

    #[test]
    fn used_and_remaining_are_real_without_breakdown() {
        let stats = SessionTelemetryStats {
            used_context_tokens: 172_800,
            context_window_limit: 200_000,
            ..SessionTelemetryStats::default()
        };
        let composition = ContextComposition::from_stats(&stats);
        assert_eq!(composition.used, Some(172_800));
        assert_eq!(composition.remaining, Some(27_200));
        assert_eq!(composition.system, None);
        assert_eq!(composition.history, None);
        assert_eq!(composition.tools, None);
        assert!(!composition.has_breakdown);
        assert!((composition.ratio(composition.remaining).unwrap_or(0.0) - 13.6).abs() < 0.01);
        let palette = Palette::dark();
        let parts = bar_parts(&composition, &palette);
        assert_eq!(parts.len(), 1, "无细分时只绘制左侧单一已用段");
        assert!(
            (parts[0].0 - 86.4).abs() < 0.01,
            "左侧段必须按 used/limit 比例绘制，而不是反向绘制 remaining"
        );
        assert_eq!(parts[0].1, palette.semantic_running);
    }

    #[test]
    fn supplied_breakdown_projects_real_segments() {
        let stats = SessionTelemetryStats {
            used_context_tokens: 60_000,
            context_window_limit: 100_000,
            ..SessionTelemetryStats::default()
        };
        let breakdown = ContextBreakdown {
            system_tokens: Some(10_000),
            history_tokens: Some(35_000),
            tools_tokens: Some(15_000),
        };
        let composition = ContextComposition::from_stats_with_breakdown(&stats, Some(&breakdown));
        assert_eq!(composition.system, Some(10_000));
        assert_eq!(composition.history, Some(35_000));
        assert_eq!(composition.tools, Some(15_000));
        assert_eq!(composition.remaining, Some(40_000));
        assert!(composition.has_breakdown);
        assert!((composition.ratio(composition.system).unwrap_or(0.0) - 10.0).abs() < 0.01);
    }
}
