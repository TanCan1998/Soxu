//! `SessionStatsPopover` 详单面板与「更多统计」折叠行（纯渲染，无业务状态）。
//!
//! 规范来源：`pages/02-composer-and-handoff.md` §3.7——详单包含轮次/步数、累计 Token、
//! API 参考费用、平均/峰值/最近速度、缓存命中与缓存观察，以及可折叠展开的
//! 「更多统计」（模型用时、工具用时、首 Token 延迟）；**遥测文本严格禁止中圆点分隔符**。

use gpui::{Div, Hsla, ParentElement, Role, SharedString, Stateful, Styled, div, prelude::*, px};

use crate::composer::stats::{TelemetryRow, TelemetryView};
use crate::i18n::{LocalizedStr, composer_text as copy};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{spacing, typography};

/// 遥测面板行高（`24px`）。
const ROW_HEIGHT_PX: f32 = 24.0;

/// 渲染统计浮层主体：标题 + 主表 + 可折叠「更多统计」。
pub fn stats_panel(view: &TelemetryView, more_open: bool, palette: &Palette) -> Div {
    let mut panel = div().flex().flex_col().gap(px(spacing::SPACE_1_PX)).child(
        div()
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(palette.text_primary)
            .child(copy::STATS_TITLE),
    );

    let (primary, more) = view.split();
    if primary.is_empty() && more.is_empty() {
        return panel
            .child(empty_line(
                copy::STATS_EMPTY,
                typography::TEXT_CAPTION_PX,
                palette.text_secondary,
            ))
            .child(empty_line(
                copy::STATS_EMPTY_HINT,
                typography::TEXT_MICRO_PX,
                palette.text_tertiary,
            ));
    }

    for row in &primary {
        panel = panel.child(telemetry_line(row, palette));
    }
    if more_open {
        for row in &more {
            panel = panel.child(telemetry_line(row, palette));
        }
    }
    panel
}

/// 「更多统计」折叠/展开行（`chevron` 语义图标由调用方注入）。
pub fn stats_toggle_row(more_open: bool, palette: &Palette) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_1_PX))
        .h(px(ROW_HEIGHT_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_secondary)
        .child(if more_open {
            copy::STATS_LESS
        } else {
            copy::STATS_MORE
        })
}

pub(super) fn empty_line(text: LocalizedStr, size: f32, color: Hsla) -> Stateful<Div> {
    div()
        .id(text.key())
        .role(Role::Label)
        .aria_value(text)
        .text_size(px(size))
        .text_color(color)
        .child(text)
}

/// 单行遥测：左标签右数值（等宽数字由字体族保证）。
pub(super) fn telemetry_line(row: &TelemetryRow, palette: &Palette) -> Stateful<Div> {
    div()
        .id(row.label.key())
        .role(Role::Label)
        .aria_value(format!("{} {}", row.label.text(), row.value))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(spacing::SPACE_3_PX))
        .h(px(ROW_HEIGHT_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_secondary)
        .child(SharedString::from(row.label))
        .child(
            div()
                .text_color(palette.text_primary)
                .child(row.value.clone()),
        )
}
