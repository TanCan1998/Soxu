//! 状态徽标与状态圆点。

use super::common::*;
use crate::theme::rhythm;

/// 徽标尺寸档位（方向一 · 静谧纸面）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeSize {
    /// `24px` 高、`8px` 水平内边距：双列健康矩阵能力徽标。
    Micro,
    /// `26px` 高、`10px` 水平内边距：常规紧凑状态徽标（默认）。
    #[default]
    Compact,
    /// `30px` 高、`12px` 水平内边距：常规胶囊标签。
    Regular,
}

impl BadgeSize {
    /// 徽标高度（px）。
    pub const fn height_px(self) -> f32 {
        match self {
            Self::Micro => rhythm::MATRIX_BADGE_HEIGHT_PX,
            Self::Compact => rhythm::COMPACT_PILL_HEIGHT_PX,
            Self::Regular => rhythm::PILL_HEIGHT_PX,
        }
    }

    /// 徽标水平内边距（px）。
    pub const fn horizontal_padding_px(self) -> f32 {
        match self {
            Self::Micro => rhythm::MATRIX_BADGE_PAD_X_PX,
            Self::Compact => rhythm::COMPACT_PILL_PAD_X_PX,
            Self::Regular => rhythm::PILL_PAD_X_PX,
        }
    }
}

/// 徽标和状态点使用的语义色调。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeTone {
    /// 常规中性状态。
    Neutral,
    /// 当前主题强调色。
    Accent,
    /// 成功或已完成。
    Success,
    /// 需要注意或确认。
    Warning,
    /// 失败或危险状态。
    Danger,
}

/// 徽标配色：柔底 + 柔和描边 + 语义前景，避免干瘪透明线框。
fn badge_colors(tone: BadgeTone, palette: &Palette) -> (Hsla, Hsla, Hsla) {
    match tone {
        BadgeTone::Neutral => (
            palette.surface_card_muted,
            palette.border_subtle,
            palette.text_secondary,
        ),
        BadgeTone::Accent => (
            palette.semantic_accent_soft,
            palette.semantic_accent_border,
            palette.semantic_accent,
        ),
        BadgeTone::Success => (
            palette.semantic_success_soft,
            Hsla {
                a: 0.38,
                ..palette.semantic_success
            },
            palette.semantic_success,
        ),
        BadgeTone::Warning => (
            palette.semantic_warning_soft,
            palette.semantic_warning_border,
            palette.semantic_warning,
        ),
        BadgeTone::Danger => (
            palette.semantic_danger_soft,
            palette.semantic_danger_border,
            palette.semantic_danger,
        ),
    }
}

/// 带文字和语义色调的状态徽标。
#[derive(gpui::IntoElement)]
pub struct Badge {
    label: SharedString,
    tone: BadgeTone,
    size: BadgeSize,
}

impl Badge {
    /// 以文本和语义色调创建徽标（默认 [`BadgeSize::Compact`]）。
    pub fn new(label: impl Into<SharedString>, tone: BadgeTone) -> Self {
        Self {
            label: label.into(),
            tone,
            size: BadgeSize::default(),
        }
    }

    /// 设置徽标尺寸档位。
    pub fn size(mut self, size: BadgeSize) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let (bg, border, color) = badge_colors(self.tone, &palette);
        div()
            .id(SharedString::from(format!("badge-{}", self.label)))
            .flex()
            .items_center()
            .justify_center()
            .h(px(self.size.height_px()))
            .px(px(self.size.horizontal_padding_px()))
            .rounded_full()
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
            .text_color(color)
            .whitespace_nowrap()
            .child(self.label)
    }
}

/// 状态圆点：色 + 图标/文字双通道，不单靠颜色区分。
#[derive(gpui::IntoElement)]
pub struct StatusDot {
    tone: BadgeTone,
    label: SharedString,
}

impl StatusDot {
    /// 创建带可见标签的状态点。
    pub fn new(tone: BadgeTone, label: impl Into<SharedString>) -> Self {
        Self {
            tone,
            label: label.into(),
        }
    }
}

impl RenderOnce for StatusDot {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let color = match self.tone {
            BadgeTone::Neutral => palette.text_tertiary,
            BadgeTone::Accent => palette.semantic_accent,
            BadgeTone::Success => palette.semantic_success,
            BadgeTone::Warning => palette.semantic_warning,
            BadgeTone::Danger => palette.semantic_danger,
        };
        div()
            .id(SharedString::from(format!("status-dot-{}", self.label)))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(div().size(px(6.0)).rounded_full().bg(color))
            .child(
                div()
                    .text_size(px(tokens::typography::TEXT_MICRO_PX))
                    .text_color(palette.text_secondary)
                    .child(self.label),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_badges_use_soft_fill_and_soft_border_tokens() {
        for palette in [Palette::dark(), Palette::light()] {
            let (bg, border, fg) = badge_colors(BadgeTone::Accent, &palette);
            assert_eq!(bg, palette.semantic_accent_soft);
            assert_eq!(border, palette.semantic_accent_border);
            assert_eq!(fg, palette.semantic_accent);

            for (tone, soft, border_token) in [
                (
                    BadgeTone::Warning,
                    palette.semantic_warning_soft,
                    palette.semantic_warning_border,
                ),
                (
                    BadgeTone::Danger,
                    palette.semantic_danger_soft,
                    palette.semantic_danger_border,
                ),
            ] {
                let (bg, border, _) = badge_colors(tone, &palette);
                assert_eq!(bg, soft);
                assert_eq!(border, border_token);
                assert!(bg.a < 1.0 && border.a < 1.0, "柔底与柔边必须保留透明度");
            }

            let (success_bg, success_border, _) = badge_colors(BadgeTone::Success, &palette);
            assert_eq!(success_bg, palette.semantic_success_soft);
            assert!(success_border.a > 0.0 && success_border.a < 1.0);

            let (neutral_bg, neutral_border, neutral_fg) =
                badge_colors(BadgeTone::Neutral, &palette);
            assert_eq!(neutral_bg, palette.surface_card_muted);
            assert_eq!(neutral_border, palette.border_subtle);
            assert_eq!(neutral_fg, palette.text_secondary);
        }
    }

    #[test]
    fn badge_sizes_match_rhythm_tokens_with_compact_default() {
        assert_eq!(BadgeSize::default(), BadgeSize::Compact);
        assert_eq!(BadgeSize::Micro.height_px(), 24.0);
        assert_eq!(BadgeSize::Micro.horizontal_padding_px(), 8.0);
        assert_eq!(BadgeSize::Compact.height_px(), 26.0);
        assert_eq!(BadgeSize::Compact.horizontal_padding_px(), 10.0);
        assert_eq!(BadgeSize::Regular.height_px(), 30.0);
        assert_eq!(BadgeSize::Regular.horizontal_padding_px(), 12.0);
    }
}
