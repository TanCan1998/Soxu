//! 状态语义映射：状态桶 → `soxu_ui::components::BadgeTone` 与语义色。
//!
//! 锁定的 `soxu-ui` 只有带文字标签的 `StatusDot`；页签与左栏行只需要圆点本身，
//! 因此这里只做**语义映射**，不复制按钮、图标或输入原语。

use gpui::{Div, Hsla, Styled, div, px};
use soxu_ui::components::BadgeTone;
use soxu_ui::theme::tokens;

use crate::theme::gpui_colors::Palette;
use crate::ui::tabs::TabStatus;

/// 状态桶 → 徽章/圆点语义色档。
pub fn tab_tone(status: TabStatus) -> BadgeTone {
    match status {
        TabStatus::Running => BadgeTone::Accent,
        TabStatus::NeedsInput => BadgeTone::Warning,
        TabStatus::Failed => BadgeTone::Danger,
        TabStatus::Attention => BadgeTone::Success,
        TabStatus::Idle => BadgeTone::Neutral,
    }
}

/// 状态桶 → 具体语义色（运行态固定电光蓝 `semantic_running`，其余与 `BadgeTone` 同源）。
pub fn status_color(status: TabStatus, palette: &Palette) -> Hsla {
    match status {
        TabStatus::Running => palette.semantic_running,
        other => tone_color(tab_tone(other), palette),
    }
}

/// 状态圆点（选中 8px / 常态 6px，仅 4/8 刻度）。
pub fn status_dot(color: Hsla, selected: bool) -> Div {
    div()
        .flex_shrink_0()
        .size(px(if selected { 8.0 } else { 6.0 }))
        .rounded(px(tokens::radius::RADIUS_PILL_PX))
        .bg(color)
}

/// `BadgeTone` 对应的语义色（状态栏等只持有色档的位置使用）。
pub fn tone_color(tone: BadgeTone, palette: &Palette) -> Hsla {
    match tone {
        BadgeTone::Neutral => palette.text_tertiary,
        BadgeTone::Accent => palette.semantic_accent,
        BadgeTone::Success => palette.semantic_success,
        BadgeTone::Warning => palette.semantic_warning,
        BadgeTone::Danger => palette.semantic_danger,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bucket_has_a_tone_and_color() {
        let palette = Palette::dark();
        for status in [
            TabStatus::Running,
            TabStatus::NeedsInput,
            TabStatus::Failed,
            TabStatus::Attention,
            TabStatus::Idle,
        ] {
            let _ = status_color(status, &palette);
            let expected = match status {
                TabStatus::Running => palette.semantic_running,
                _ => tone_color(tab_tone(status), &palette),
            };
            assert_eq!(status_color(status, &palette), expected);
        }
    }

    #[test]
    fn running_status_uses_electric_blue_semantic_running() {
        for palette in [Palette::dark(), Palette::light()] {
            assert_eq!(
                status_color(TabStatus::Running, &palette),
                palette.semantic_running,
                "运行态必须映射电光蓝 semantic_running"
            );
            assert_ne!(
                status_color(TabStatus::Running, &palette),
                palette.semantic_accent,
                "运行态不得误用翠绿强调色"
            );
        }
    }
}
