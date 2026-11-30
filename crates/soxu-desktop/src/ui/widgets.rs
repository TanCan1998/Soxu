//! 交互小件：图标按钮、动效常量与真实 hover/pressed/focus-visible 反馈。
//!
//! 反馈全部由 GPUI 的声明式交互样式提供（`hover` / `active` / `focus_visible`），
//! 不使用任何「假反馈」（例如恒亮高亮或空回调）：
//!
//! | 状态 | 来源 | 触发 |
//! |---|---|---|
//! | hover | `Div::hover` | 指针进入 |
//! | pressed | `Div::active` | 鼠标按下 |
//! | focus-visible | `Div::focus_visible` | 键盘 Tab / 快捷键聚焦 |
//! | selected | 壳层状态（`selected` 参数） | 当前页签 / 当前分区 |
//! | disabled | 壳层状态（`disabled` 参数） | 无守护进程或前置条件不满足 |
//!
//! 图标一律使用**线性几何字形**（`◧ ◨ ◐ ＋ ✕ ▸ ▾ ▣ ↻`）。仓库当前没有 SVG 资源管线
//! （`AssetSource` + `icons/*.svg`），新增资源目录不在 #306 Owned Paths；改用与
//! Lucide `1.75px` 线性风格一致的几何字形，**不使用任何 Emoji 结构图标**，并在
//! `docs/dev/desktop-ui-shell-2026-12-01.md` 登记为待 #309 统一替换的偏差。

use gpui::{Div, Styled, div, hsla, prelude::*, px};

use crate::theme::gpui_colors::Palette;
use crate::tokens::{motion, radius, sizing, spacing, typography};

/// 悬停过渡时长（令牌 `motion.hoverDuration`）。
pub const HOVER_MS: u64 = motion::HOVER_DURATION_MS;
/// 按下过渡时长（令牌 `motion.pressDuration`）。
pub const PRESS_MS: u64 = motion::PRESS_DURATION_MS;
/// 面板/抽屉开合时长（令牌 `motion.panelDuration`）。
pub const PANEL_MS: u64 = motion::PANEL_DURATION_MS;
/// 主题整体过渡时长（令牌 `motion.themeTransitionDuration`）。
pub const THEME_MS: u64 = motion::THEME_TRANSITION_DURATION_MS;

/// `ease_out_expo`：对应 `cubic-bezier(0.16, 1.0, 0.3, 1.0)`（`pages/07` §7.1）。
pub fn ease_out_expo(t: f32) -> f32 {
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0f32.powf(-10.0 * t)
    }
}

/// `ease_fast_out`：对应 `cubic-bezier(0.2, 0.0, 0.0, 1.0)`（`pages/07` §7.1）。
pub fn ease_fast_out(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// 减弱动效时的插值：直接落到终点（跳过中间帧）。
pub fn tween(reduce_motion: bool, t: f32) -> f32 {
    if reduce_motion { 1.0 } else { ease_out_expo(t) }
}

/// 线性几何图标。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconGlyph {
    /// 左栏开关。
    PanelLeft,
    /// 右栏开关。
    PanelRight,
    /// 搜索。
    Search,
    /// 设置。
    Settings,
    /// 浅色（太阳）。
    Sun,
    /// 深色（月亮）。
    Moon,
    /// 跟随系统（半明半暗）。
    SystemTheme,
    /// 新建。
    Plus,
    /// 关闭。
    Close,
    /// 展开（收起态箭头）。
    ChevronRight,
    /// 折叠（展开态箭头）。
    ChevronDown,
    /// 归档。
    Archive,
    /// 调度。
    Scheduler,
    /// 刷新/重连。
    Refresh,
}

impl IconGlyph {
    /// 渲染用字形。
    pub const fn glyph(self) -> &'static str {
        match self {
            Self::PanelLeft => "◧",
            Self::PanelRight => "◨",
            Self::Search => "⌕",
            Self::Settings => "⚙",
            Self::Sun => "☀",
            Self::Moon => "◐",
            Self::SystemTheme => "◑",
            Self::Plus => "＋",
            Self::Close => "✕",
            Self::ChevronRight => "▸",
            Self::ChevronDown => "▾",
            Self::Archive => "▣",
            Self::Scheduler => "◷",
            Self::Refresh => "↻",
        }
    }

    /// 无障碍标签（`role="button"` 的可读名称）。
    pub const fn label(self) -> &'static str {
        match self {
            Self::PanelLeft => "折叠或展开左侧项目栏",
            Self::PanelRight => "折叠或展开右侧审阅栏",
            Self::Search => "搜索会话、文件与命令",
            Self::Settings => "设置",
            Self::Sun | Self::Moon | Self::SystemTheme => "切换明暗主题",
            Self::Plus => "新建",
            Self::Close => "关闭",
            Self::ChevronRight => "展开",
            Self::ChevronDown => "折叠",
            Self::Archive => "归档",
            Self::Scheduler => "自动化调度",
            Self::Refresh => "重新连接守护进程",
        }
    }
}

/// 按钮视觉状态的输入（由壳层状态决定，不由样式猜测）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonLook {
    /// 当前选中（如当前页签、当前主题档位）。
    pub selected: bool,
    /// 禁用（点击仍会给出可执行错误，不静默）。
    pub disabled: bool,
}

impl ButtonLook {
    /// 普通按钮。
    pub const fn normal() -> Self {
        Self {
            selected: false,
            disabled: false,
        }
    }

    /// 选中按钮。
    pub const fn selected() -> Self {
        Self {
            selected: true,
            disabled: false,
        }
    }

    /// 禁用按钮。
    pub const fn disabled() -> Self {
        Self {
            selected: false,
            disabled: true,
        }
    }
}

/// `32×32` 图标按钮（Titlebar 规范：按钮统一 `32×32` + `gap 6`）。
///
/// 返回 `Stateful`（自带元素 ID），因此 `hover` / `active` / `focus_visible`
/// 三种反馈都真实生效；`active` 需要元素状态，所以 ID 必须在这里给定。
pub fn icon_button(
    id: impl Into<gpui::ElementId>,
    glyph: IconGlyph,
    look: ButtonLook,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let base_bg = if look.selected {
        palette.interaction_selected
    } else {
        hsla(0.0, 0.0, 0.0, 0.0)
    };
    let fg = if look.disabled {
        palette.text_ghost
    } else if look.selected {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let focus_ring = palette.border_focus_ring;

    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(32.0))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(base_bg)
        .text_size(px(sizing::ICON_MD_PX))
        .text_color(fg)
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .focus_visible(move |style| style.border_1().border_color(focus_ring))
        .child(glyph.glyph())
}

/// 胶囊文字按钮（次级动作，如「打开设置」「刷新」）。
pub fn pill_button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    look: ButtonLook,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let bg = if look.selected {
        palette.interaction_selected
    } else {
        palette.surface_raised
    };
    let fg = if look.disabled {
        palette.text_ghost
    } else {
        palette.text_secondary
    };
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let border = palette.border_subtle;
    let focus_ring = palette.border_focus_ring;

    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(26.0))
        .px(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_PILL_PX))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(fg)
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .focus_visible(move |style| style.border_color(focus_ring))
        .child(label.to_string())
}

/// 状态圆点（`8×8px`，`pages/01` §三）。
pub fn status_dot(color: gpui::Hsla, selected: bool) -> Div {
    div()
        .flex_shrink_0()
        .size(px(if selected { 8.0 } else { 7.0 }))
        .rounded(px(radius::RADIUS_PILL_PX))
        .bg(color)
}

/// 状态圆点的语义色（三色加中性灰，与令牌一致）。
pub fn status_color(status: crate::ui::TabStatus, palette: &Palette) -> gpui::Hsla {
    match status {
        crate::ui::TabStatus::Running => palette.semantic_running,
        crate::ui::TabStatus::NeedsInput => palette.semantic_warning,
        crate::ui::TabStatus::Failed => palette.semantic_danger,
        crate::ui::TabStatus::Attention => palette.semantic_success,
        crate::ui::TabStatus::Idle => palette.text_tertiary,
    }
}

/// 计数徽章（待审批 / 失败 / 归档数量）。
pub fn badge(count: u32, palette: &Palette) -> Div {
    div()
        .flex_shrink_0()
        .h(px(16.0))
        .px(px(spacing::SPACE_1_PX))
        .rounded(px(radius::RADIUS_PILL_PX))
        .bg(palette.surface_control)
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_tertiary)
        .child(count.to_string())
}

/// 半透明遮罩层（`surface.scrim`，点击关闭由调用方接线）。
pub fn scrim(palette: &Palette) -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .bg(palette.surface_scrim)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{motion as motion_tokens, sizing as sizing_tokens};

    #[test]
    fn motion_constants_match_tokens() {
        assert_eq!(HOVER_MS, 150);
        assert_eq!(PRESS_MS, 100);
        assert_eq!(PANEL_MS, 220);
        assert_eq!(THEME_MS, 340);
        assert_eq!(HOVER_MS, motion_tokens::HOVER_DURATION_MS);
    }

    #[test]
    fn easing_endpoints_are_exact() {
        assert!((ease_out_expo(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_expo(1.0) - 1.0).abs() < 1e-6);
        assert!((ease_fast_out(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_fast_out(1.0) - 1.0).abs() < 1e-6);
        // 单调递增（避免动画回弹造成的视觉抖动）。
        let mut previous = 0.0;
        for step in 0..=20 {
            let value = ease_out_expo(step as f32 / 20.0);
            assert!(value >= previous - 1e-6, "ease_out_expo 必须单调");
            previous = value;
        }
    }

    #[test]
    fn reduce_motion_jumps_to_endpoint() {
        assert_eq!(tween(true, 0.0), 1.0);
        assert_eq!(tween(true, 0.37), 1.0);
        assert!(tween(false, 0.5) < 1.0);
    }

    #[test]
    fn every_icon_has_glyph_and_label() {
        for glyph in [
            IconGlyph::PanelLeft,
            IconGlyph::PanelRight,
            IconGlyph::Search,
            IconGlyph::Settings,
            IconGlyph::Sun,
            IconGlyph::Moon,
            IconGlyph::SystemTheme,
            IconGlyph::Plus,
            IconGlyph::Close,
            IconGlyph::ChevronRight,
            IconGlyph::ChevronDown,
            IconGlyph::Archive,
            IconGlyph::Scheduler,
            IconGlyph::Refresh,
        ] {
            assert!(!glyph.glyph().is_empty());
            assert!(!glyph.label().is_empty());
            assert!(
                !glyph.glyph().chars().any(|c| c as u32 > 0x1F000),
                "图标不得使用 Emoji 结构字符：{:?}",
                glyph
            );
        }
        assert_eq!(sizing_tokens::ICON_MD_PX, 16.0);
    }
}
