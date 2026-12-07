//! 窗口宽度断点与四栏工作台布局策略（纯逻辑，供视图与单测复用）。
//!
//! 断点唯一真相源为 `tokens.json -> layout.breakpoint*`（经 [`crate::tokens`] 直通）：
//!
//! - `ultra_compact (< 400px)`：超窄视口，全部侧栏收起，仅保留中栏；
//! - `compact ([400, 640))`：单栏流式，侧栏转为抽屉；
//! - `regular ([640, 1024))`：单栏居中限宽（消息 ≤760px / 输入舱 ≤720px）；
//! - `wide (≥ 1024px)`：四栏并排（Titlebar + 左栏 + 中栏 + 右栏 + Statusbar）。
//!
//! 准则（MASTER 第四节）：**只对当前窗口实时宽度分支**，绝不按设备型号或方向分支。
//! 本模块不绘制任何界面；几何落图在 [`crate::shell`]。
//!
//! 模块边界：`chrome` 承载标题栏平台度量常量，`geometry` 推导整窗四栏几何，
//! `titlebar` 负责标题栏三区布局与默认窗口边界，`tests` 覆盖全部不变量。

use crate::tokens::layout;

pub mod chrome;
mod geometry;
#[cfg(test)]
mod tests;
mod titlebar;

pub use geometry::WorkbenchGeometry;
pub use titlebar::{TitlebarLayout, compute_default_window_bounds};

/// 窗口宽度断点区间。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    /// `< 400px`：超窄（iPad 1/3 分屏、小折叠外屏）。
    UltraCompact,
    /// `[400, 640)`：紧凑单栏。
    Compact,
    /// `[640, 1024)`：常规（手机横屏、iPad 竖屏）。
    Regular,
    /// `≥ 1024px`：宽屏四栏。
    Wide,
}

impl Breakpoint {
    /// 全部断点，按从窄到宽排列（供测试与设置页枚举）。
    pub const ALL: [Self; 4] = [Self::UltraCompact, Self::Compact, Self::Regular, Self::Wide];

    /// 由实时窗口宽度解析断点（px，逻辑像素）。
    pub fn from_width(width: f32) -> Self {
        if width < layout::BREAKPOINT_ULTRA_COMPACT_PX {
            Self::UltraCompact
        } else if width < layout::BREAKPOINT_REGULAR_PX {
            Self::Compact
        } else if width < layout::BREAKPOINT_WIDE_PX {
            Self::Regular
        } else {
            Self::Wide
        }
    }
}

/// 单个面板在某断点下的呈现形态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelVisibility {
    /// 并排固定栏（四栏形态）。
    Docked,
    /// 收起为滑出抽屉（占位阶段表现为隐藏）。
    Drawer,
    /// 完全隐藏（超窄视口）。
    Hidden,
}

/// 某断点下的四栏布局策略快照。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutPlan {
    /// 断点本身。
    pub breakpoint: Breakpoint,
    /// 左栏（项目/Worktree 树）形态。
    pub sidebar: PanelVisibility,
    /// 中栏（主会话画布）形态——任何断点下都保留。
    pub canvas: PanelVisibility,
    /// 右栏（上下文审阅）形态。
    pub inspector: PanelVisibility,
    /// 底部状态横梁形态。
    pub statusbar: PanelVisibility,
}

impl LayoutPlan {
    /// 按断点推导四栏策略（`pages/01-desktop-workbench.md` §1 渐进收缩）。
    pub fn for_breakpoint(breakpoint: Breakpoint) -> Self {
        match breakpoint {
            Breakpoint::UltraCompact => Self {
                breakpoint,
                sidebar: PanelVisibility::Hidden,
                canvas: PanelVisibility::Docked,
                inspector: PanelVisibility::Hidden,
                statusbar: PanelVisibility::Docked,
            },
            Breakpoint::Compact => Self {
                breakpoint,
                sidebar: PanelVisibility::Drawer,
                canvas: PanelVisibility::Docked,
                inspector: PanelVisibility::Drawer,
                statusbar: PanelVisibility::Docked,
            },
            Breakpoint::Regular => Self {
                breakpoint,
                sidebar: PanelVisibility::Drawer,
                canvas: PanelVisibility::Docked,
                inspector: PanelVisibility::Drawer,
                statusbar: PanelVisibility::Docked,
            },
            Breakpoint::Wide => Self {
                breakpoint,
                sidebar: PanelVisibility::Docked,
                canvas: PanelVisibility::Docked,
                inspector: PanelVisibility::Docked,
                statusbar: PanelVisibility::Docked,
            },
        }
    }

    /// 按实时宽度应用工作台独立的侧栏与检视器并排阈值（页面规范 §1.1）。
    pub fn for_width(width: f32) -> Self {
        let mut plan = Self::for_breakpoint(Breakpoint::from_width(width));
        if width >= 900.0 {
            plan.sidebar = PanelVisibility::Docked;
        }
        if (layout::BREAKPOINT_WIDE_PX..1120.0).contains(&width) {
            plan.inspector = PanelVisibility::Drawer;
        }
        plan
    }

    /// 中栏内容最大宽度（阅读行宽上限，px）：
    /// 宽屏常规 = 760（transcript 上限）；更窄区间跟随窗口收缩。
    pub fn canvas_max_width(&self, window_width: f32) -> f32 {
        let ceiling = layout::TRANSCRIPT_MAX_WIDTH_PX;
        match self.breakpoint {
            Breakpoint::Wide => ceiling,
            // 窄区间：内容随窗口收缩，但保留 16px 双侧页边距（compact 页边距纪律）。
            _ => (window_width - 32.0).max(0.0).min(ceiling),
        }
    }
}
