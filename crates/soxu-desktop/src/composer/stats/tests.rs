//! 遥测呈现层单测：三色分档、圆弧几何、11 行结构与格式化的唯一真值。

use super::*;
use crate::i18n::composer_text as copy;

fn sample_stats() -> SessionTelemetryStats {
    SessionTelemetryStats {
        turns: 7,
        steps: 23,
        used_context_tokens: 172_800,
        context_window_limit: 200_000,
        total_tokens: 1_234_567,
        api_cost_usd: 31.49,
        avg_speed_tps: 88.2,
        peak_speed_tps: 121.7,
        recent_speed_tps: 94.4,
        cache_hit_pct: 91.2,
        cache_note: "命中稳定".to_string(),
        model_duration_sec: 94.4,
        tool_duration_sec: 12.0,
        ttft_sec: 1.8,
    }
}

/// 三色分档边界：65% 与 88% 是档位切换点（`>=` 归入高档）。
#[test]
fn usage_band_boundaries() {
    let mut stats = SessionTelemetryStats {
        used_context_tokens: 0,
        context_window_limit: 1000,
        ..SessionTelemetryStats::default()
    };

    for (used, expected) in [
        (0_u64, ContextUsageBand::SafeGreen),
        (649, ContextUsageBand::SafeGreen),
        (650, ContextUsageBand::WarningAmber),
        (879, ContextUsageBand::WarningAmber),
        (880, ContextUsageBand::DangerRed),
        (1000, ContextUsageBand::DangerRed),
    ] {
        stats.used_context_tokens = used;
        assert_eq!(
            UsageRing::from_stats(&stats).band,
            expected,
            "used={used}/1000 档位不符"
        );
    }
}

/// 比例格式化保留一位小数，满量程显示 100%。
#[test]
fn usage_percent_formatting() {
    assert_eq!(format_usage_percent(86.4), "86.4%");
    assert_eq!(format_usage_percent(0.0), "0.0%");
    assert_eq!(format_usage_percent(99.96), "100%");
    assert_eq!(format_usage_percent(150.0), "100%");
    assert_eq!(format_usage_percent(-3.0), "0.0%");
}

/// 限量为 0 时不除零，圆环为空态。
#[test]
fn zero_limit_is_not_a_division_by_zero() {
    let stats = SessionTelemetryStats::default();
    let ring = UsageRing::from_stats(&stats);
    assert_eq!(ring.percent, 0.0);
    assert_eq!(ring.band, ContextUsageBand::SafeGreen);
    assert!(ring.is_empty());
    assert!(!ring.is_full);
}

/// 12 点钟起点顺时针圆弧几何：25% / 50% / 75% 三个锚点。
#[test]
fn ring_arc_anchors_are_clockwise_from_twelve() {
    let r = 10.0_f32;

    let quarter = ring_arc(25.0, r);
    assert!((quarter.start.0).abs() < 0.001);
    assert!((quarter.start.1 + r).abs() < 0.001);
    assert!((quarter.end.0 - r).abs() < 0.001);
    assert!(quarter.end.1.abs() < 0.001);
    assert!(!quarter.large_arc);

    let half = ring_arc(50.0, r);
    assert!(half.end.0.abs() < 0.001);
    assert!((half.end.1 - r).abs() < 0.001);
    assert!(!half.large_arc);

    let three_quarters = ring_arc(75.0, r);
    assert!((three_quarters.end.0 + r).abs() < 0.001);
    assert!(three_quarters.end.1.abs() < 0.001);
    assert!(three_quarters.large_arc);
}

/// 极小/接近满量程时端点被钳制，弧线始终可见。
#[test]
fn ring_arc_clamps_extremes() {
    let tiny = ring_arc(0.0, 10.0);
    assert!(!tiny.large_arc);
    assert!((tiny.end.0 - tiny.start.0).abs() > 0.5);

    let almost_full = ring_arc(100.0, 10.0);
    assert!(almost_full.large_arc);
    let gap = ((almost_full.end.0 - almost_full.start.0).powi(2)
        + (almost_full.end.1 - almost_full.start.1).powi(2))
    .sqrt();
    assert!(gap > 0.1);
}

/// 11 项统计：8 行主表 + 3 行「更多统计」，标签与顺序符合 §3.7。
#[test]
fn telemetry_view_has_eleven_rows() {
    let view = telemetry_view(&sample_stats());
    let rows = match &view {
        TelemetryView::Rows(rows) => rows.clone(),
        TelemetryView::Empty => panic!("样本统计不应为空态"),
    };
    assert_eq!(rows.len(), 11);
    assert_eq!(view.len(), 11);

    let labels: Vec<&str> = rows.iter().map(|row| row.label.text()).collect();
    assert_eq!(
        labels,
        vec![
            copy::ROW_TURNS_STEPS,
            copy::ROW_TOTAL_TOKENS,
            copy::ROW_API_COST,
            copy::ROW_AVG_SPEED,
            copy::ROW_PEAK_SPEED,
            copy::ROW_RECENT_SPEED,
            copy::ROW_CACHE_HIT,
            copy::ROW_CACHE_NOTE,
            copy::ROW_MODEL_TIME,
            copy::ROW_TOOL_TIME,
            copy::ROW_TTFT,
        ]
    );

    let (primary, more) = view.split();
    assert_eq!((primary.len(), more.len()), (8, 3));
    assert!(
        labels.iter().all(|label| !label.contains('·')),
        "遥测文本禁止中圆点分隔符"
    );
}

/// 数值格式化：Token 缩写、费用两位小数、速率一位小数、时长分秒。
#[test]
fn value_formatting() {
    assert_eq!(format_tokens(940), "940");
    assert_eq!(format_tokens(31_500), "31.5k");
    assert_eq!(format_tokens(1_234_567), "1.2M");
    assert_eq!(format_cost(31.49), "$31.49");
    assert_eq!(format_speed(94.4), "94.4 tok/s");
    assert_eq!(format_percent(91.2), "91.2%");
    assert_eq!(format_duration(94.4), "1分34秒");
    assert_eq!(format_duration(34.0), "34秒");
    assert_eq!(format_duration(0.0), "0秒");
    assert_eq!(format_duration(-5.0), "0秒");
}

/// 空态：整份为零值时不出假数据，给出明确空态判定。
#[test]
fn empty_stats_render_empty_state() {
    let stats = SessionTelemetryStats::default();
    assert!(is_empty_stats(&stats));
    assert_eq!(telemetry_view(&stats), TelemetryView::Empty);
    assert!(telemetry_view(&stats).is_empty());
    assert_eq!(telemetry_view(&stats).len(), 0);
    assert_eq!(EMPTY_TELEMETRY_LABEL, copy::STATS_EMPTY);
}

/// 页脚读数：窄屏省略费用，宽屏输出「费用 空格 速率」，绝不使用中圆点。
#[test]
fn footer_readout_joins_with_spaces_only() {
    let stats = sample_stats();
    let wide = FooterReadout::from_stats(&stats, false);
    assert_eq!(wide.text(), "$31.49 94.4 tok/s");
    let narrow = FooterReadout::from_stats(&stats, true);
    assert_eq!(narrow.text(), "94.4 tok/s");
    assert!(narrow.cost.is_none());
    assert!(!wide.text().contains('·'));
}

#[test]
fn stats_rows_and_empty_copy_expose_localized_read_only_nodes() {
    use gpui::{AccessibleAction, Element, Role, accesskit::Node};

    use crate::theme::gpui_colors::Palette;
    use crate::tokens::typography;

    let palette = Palette::dark();
    let previous = crate::i18n::runtime_locale();
    for locale in ["zh-CN", "zh-TW", "en-US"] {
        crate::i18n::set_runtime_locale(locale);
        let check_label = |element: &gpui::Stateful<gpui::Div>, id: &'static str, value: &str| {
            assert_eq!(element.id(), Some(gpui::ElementId::from(id)));
            assert_eq!(element.a11y_role(), Some(Role::Label));
            let mut node = Node::new(Role::Label);
            element.write_a11y_info(&mut node);
            assert_eq!(node.value(), Some(value));
            assert!(!node.supports_action(AccessibleAction::Click));
            assert!(!node.supports_action(AccessibleAction::Focus));
        };

        let view = telemetry_view(&sample_stats());
        let (primary, more) = view.split();
        assert_eq!(primary.len(), 8);
        assert_eq!(more.len(), 3);
        for row in primary.into_iter().chain(more) {
            let element = popover::telemetry_line(row, &palette);
            let value = format!("{} {}", row.label.text(), row.value);
            check_label(&element, row.label.key(), &value);
        }

        for (text, size, color) in [
            (
                copy::STATS_EMPTY,
                typography::TEXT_CAPTION_PX,
                palette.text_secondary,
            ),
            (
                copy::STATS_EMPTY_HINT,
                typography::TEXT_MICRO_PX,
                palette.text_tertiary,
            ),
        ] {
            let element = popover::empty_line(text, size, color);
            check_label(&element, text.key(), text.text());
        }
    }
    crate::i18n::set_runtime_locale(&previous);
}
