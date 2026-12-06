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

/// 状态桶 → 具体语义色（与 `BadgeTone` 同一来源，避免两套色值）。
pub fn status_color(status: TabStatus, palette: &Palette) -> Hsla {
    match tab_tone(status) {
        BadgeTone::Neutral => palette.text_tertiary,
        BadgeTone::Accent => palette.semantic_accent,
        BadgeTone::Success => palette.semantic_success,
        BadgeTone::Warning => palette.semantic_warning,
        BadgeTone::Danger => palette.semantic_danger,
    }
}

/// 状态圆点（选中 8px / 常态 7px，`pages/01` §三）。
pub fn status_dot(color: Hsla, selected: bool) -> Div {
    div()
        .flex_shrink_0()
        .size(px(if selected { 8.0 } else { 7.0 }))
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
            assert_eq!(
                tone_color(tab_tone(status), &palette),
                status_color(status, &palette)
            );
        }
    }
}
