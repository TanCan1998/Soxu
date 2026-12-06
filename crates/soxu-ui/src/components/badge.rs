//! 状态徽标与状态圆点。

use super::common::*;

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

/// 带文字和语义色调的状态徽标。
#[derive(gpui::IntoElement)]
pub struct Badge {
    label: SharedString,
    tone: BadgeTone,
}

impl Badge {
    /// 以文本和语义色调创建徽标。
    pub fn new(label: impl Into<SharedString>, tone: BadgeTone) -> Self {
        Self {
            label: label.into(),
            tone,
        }
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let color = match self.tone {
            BadgeTone::Neutral => palette.text_secondary,
            BadgeTone::Accent => palette.semantic_accent,
            BadgeTone::Success => palette.semantic_success,
            BadgeTone::Warning => palette.semantic_warning,
            BadgeTone::Danger => palette.semantic_danger,
        };
        div()
            .id(SharedString::from(format!("badge-{}", self.label)))
            .px(px(6.0))
            .rounded_full()
            .border_1()
            .border_color(color)
            .text_size(px(tokens::typography::TEXT_MICRO_PX))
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
