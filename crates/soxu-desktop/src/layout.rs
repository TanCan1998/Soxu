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

use crate::tokens::layout;
use crate::tokens::sizing;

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

    /// 由实时宽度直接推导（`from_width` + `for_breakpoint` 组合糖）。
    pub fn for_width(width: f32) -> Self {
        Self::for_breakpoint(Breakpoint::from_width(width))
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

/// 四栏工作台的整窗几何（纯逻辑，无 gpui 依赖，供壳层与单测共用）。
///
/// 传入值必须已经是窗口逻辑像素。gpui-pre-windows 在 `handle_size_change` 中将
/// `DevicePixels` 除以 `scale_factor`，所以视图不得再次自行按 DPI 换算。
///
/// 纵向恒等式：`titlebar + body + statusbar == logical_height`；横向恒等式：并排
/// 侧栏 + 中栏 == `logical_width`，右栏只在断点行为为 `Docked` 时占位。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkbenchGeometry {
    /// 布局用逻辑宽度（px）。
    pub logical_width: f32,
    /// 布局用逻辑高度（px）。
    pub logical_height: f32,
    /// 该宽度下的四栏策略。
    pub plan: LayoutPlan,
    /// Titlebar 高度（px）。
    pub titlebar_height: f32,
    /// Statusbar 高度（px）。
    pub statusbar_height: f32,
    /// 主体（四栏区）可用高度（px），已扣除 Titlebar 与 Statusbar。
    pub body_height: f32,
    /// 左栏占位宽度（px），未并排时为 0。
    pub sidebar_width: f32,
    /// 右栏占位宽度（px），未并排时为 0。
    pub inspector_width: f32,
    /// 中栏宽度（px），任何断点都保留。
    pub canvas_width: f32,
}

impl WorkbenchGeometry {
    /// 由逻辑尺寸推导整窗几何。
    pub fn for_logical_size(logical_width: f32, logical_height: f32) -> Self {
        let plan = LayoutPlan::for_width(logical_width);
        let titlebar_height = sizing::TITLEBAR_HEIGHT_PX;
        let statusbar_height = sizing::STATUSBAR_HEIGHT_PX;
        let body_height = (logical_height - titlebar_height - statusbar_height).max(0.0);
        let sidebar_width = docked_px(plan.sidebar, layout::SIDEBAR_DEFAULT_PX);
        let inspector_width = docked_px(plan.inspector, layout::INSPECTOR_DEFAULT_PX);
        let canvas_width = (logical_width - sidebar_width - inspector_width).max(0.0);
        Self {
            logical_width,
            logical_height,
            plan,
            titlebar_height,
            statusbar_height,
            body_height,
            sidebar_width,
            inspector_width,
            canvas_width,
        }
    }

    /// 纵向堆叠是否与视口等高：Titlebar + 主体 + Statusbar == 逻辑高度。
    pub fn vertical_stack_matches_viewport(&self) -> bool {
        let sum = self.titlebar_height + self.body_height + self.statusbar_height;
        (sum - self.logical_height).abs() <= 0.01
    }

    /// 给定输入舱高度时，中栏画布剩余可用高度（px，永不为负）。
    pub fn canvas_available_height(&self, composer_height: f32) -> f32 {
        (self.body_height - composer_height.max(0.0)).max(0.0)
    }

    /// 中栏阅读列宽度（px）：阅读上限、实际中栏宽度扣除额外保留宽度（如轮次导航轨）后取小，永不为负。
    ///
    /// 宽屏（`Wide`）时 [`LayoutPlan::canvas_max_width`] 固定返回 760px，
    /// 但并排左/右栏后真实中栏可能窄于 760；若仍按整窗宽度取 760，
    /// 固定宽度内容列会在 `items_center` 容器里两侧溢出并被裁切。
    /// `reserved_width` 扣除同排的其他占宽元素（导航轨），避免阅读列再次溢出。
    pub fn canvas_content_width(&self, reserved_width: f32) -> f32 {
        self.plan
            .canvas_max_width(self.logical_width)
            .min((self.canvas_width - reserved_width.max(0.0)).max(0.0))
    }
}

/// 面板在给定可见性下实际占用的像素宽度。
fn docked_px(visibility: PanelVisibility, panel_width: f32) -> f32 {
    match visibility {
        PanelVisibility::Docked => panel_width.max(0.0),
        PanelVisibility::Drawer | PanelVisibility::Hidden => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Preview 与最小窗口尺寸：逻辑堆叠不溢出，侧栏占宽守恒，右栏断点遵循 1024 令牌。
    #[test]
    fn preview_viewports_preserve_chrome_and_panel_width_invariants() {
        for (width, height, inspector) in [
            (1280.0, 720.0, PanelVisibility::Docked),
            (1023.0, 720.0, PanelVisibility::Drawer),
            (800.0, 600.0, PanelVisibility::Drawer),
            (800.0, 480.0, PanelVisibility::Drawer),
        ] {
            let geometry = WorkbenchGeometry::for_logical_size(width, height);
            assert!(
                geometry.vertical_stack_matches_viewport(),
                "Titlebar/body/Statusbar 溢出逻辑视口: {width}x{height}"
            );
            assert_eq!(geometry.plan.inspector, inspector);
            assert_eq!(
                geometry.sidebar_width + geometry.canvas_width + geometry.inspector_width,
                width,
                "并排栏宽未填满逻辑视口: {width}x{height}"
            );
            assert!(
                geometry.canvas_available_height(112.0) > 0.0,
                "输入舱占位后没有可用画布: {width}x{height}"
            );
        }

        let min = WorkbenchGeometry::for_logical_size(360.0, 480.0);
        assert!(min.vertical_stack_matches_viewport());
        assert_eq!(min.body_height, 402.0);
        assert_eq!(min.canvas_available_height(112.0), 290.0);
    }

    /// 断点边界矩阵：400/640/1024 三个阈值两侧各取一点 + 极端值。
    #[test]
    fn breakpoint_boundaries() {
        assert_eq!(Breakpoint::from_width(0.0), Breakpoint::UltraCompact);
        assert_eq!(Breakpoint::from_width(399.9), Breakpoint::UltraCompact);
        assert_eq!(Breakpoint::from_width(400.0), Breakpoint::Compact);
        assert_eq!(Breakpoint::from_width(639.9), Breakpoint::Compact);
        assert_eq!(Breakpoint::from_width(640.0), Breakpoint::Regular);
        assert_eq!(Breakpoint::from_width(1023.9), Breakpoint::Regular);
        assert_eq!(Breakpoint::from_width(1024.0), Breakpoint::Wide);
        assert_eq!(Breakpoint::from_width(2560.0), Breakpoint::Wide);
    }

    /// 断点常量与令牌零漂移（防止手改本模块阈值）。
    #[test]
    fn thresholds_match_tokens() {
        assert_eq!(layout::BREAKPOINT_ULTRA_COMPACT_PX, 400.0);
        assert_eq!(layout::BREAKPOINT_REGULAR_PX, 640.0);
        assert_eq!(layout::BREAKPOINT_WIDE_PX, 1024.0);
    }

    /// 跨断点扫描：中栏永远保留；超窄全隐侧栏；宽屏四栏全并排。
    #[test]
    fn panel_visibility_across_breakpoints() {
        let ultra = LayoutPlan::for_width(320.0);
        assert_eq!(ultra.sidebar, PanelVisibility::Hidden);
        assert_eq!(ultra.inspector, PanelVisibility::Hidden);
        assert_eq!(ultra.canvas, PanelVisibility::Docked);

        let compact = LayoutPlan::for_width(500.0);
        assert_eq!(compact.sidebar, PanelVisibility::Drawer);
        assert_eq!(compact.inspector, PanelVisibility::Drawer);

        let regular = LayoutPlan::for_width(820.0);
        assert_eq!(regular.sidebar, PanelVisibility::Drawer);
        assert_eq!(regular.canvas, PanelVisibility::Docked);

        let wide = LayoutPlan::for_width(1280.0);
        assert_eq!(wide.sidebar, PanelVisibility::Docked);
        assert_eq!(wide.inspector, PanelVisibility::Docked);
        assert_eq!(wide.canvas, PanelVisibility::Docked);
    }

    /// 阅读行宽上限：宽屏钳制在 760px；窄区间随窗口收缩且不为负。
    #[test]
    fn canvas_max_width_clamps_to_reading_measure() {
        let wide = LayoutPlan::for_width(1280.0);
        assert_eq!(wide.canvas_max_width(1280.0), 760.0);

        let regular = LayoutPlan::for_width(640.0);
        assert_eq!(regular.canvas_max_width(640.0), 608.0); // 640 - 32

        let ultra = LayoutPlan::for_width(320.0);
        assert_eq!(ultra.canvas_max_width(320.0), 288.0); // 320 - 32

        // 极小窗口不出负值。
        assert_eq!(LayoutPlan::for_width(10.0).canvas_max_width(10.0), 0.0);
    }

    /// 阅读列宽度必须同时受「阅读上限」「实际中栏宽度」与「导航轨保留宽度」约束。
    #[test]
    fn canvas_content_width_never_exceeds_actual_canvas() {
        const RAIL: f32 = 20.0;

        // 1280×720：右栏并排，中栏 640px（1280 − 260 − 380），阅读列不得超过中栏。
        let wide = WorkbenchGeometry::for_logical_size(1280.0, 720.0);
        assert_eq!(wide.plan.inspector, PanelVisibility::Docked);
        assert_eq!(wide.canvas_width, 640.0);
        assert_eq!(wide.canvas_content_width(0.0), 640.0);
        assert_eq!(wide.canvas_content_width(RAIL), 620.0);
        assert!(wide.canvas_content_width(RAIL) <= wide.canvas_width - RAIL);

        // 1138×640：右栏仍并排，中栏 498px；修复前这里会错误地返回 760px。
        let docked = WorkbenchGeometry::for_logical_size(1138.0, 640.0);
        assert_eq!(docked.plan.inspector, PanelVisibility::Docked);
        assert_eq!(docked.canvas_width, 498.0);
        assert_eq!(docked.canvas_content_width(0.0), docked.canvas_width);
        assert_eq!(docked.canvas_content_width(RAIL), 478.0);
        assert!(docked.canvas_content_width(RAIL) <= 760.0);

        // 1023×720 / 800×600：右栏收起，中栏足够宽时仍保留 760px 阅读上限。
        for (width, height) in [(1023.0, 720.0), (800.0, 600.0)] {
            let geometry = WorkbenchGeometry::for_logical_size(width, height);
            assert_eq!(geometry.plan.inspector, PanelVisibility::Drawer);
            assert!(geometry.canvas_width > 760.0);
            assert_eq!(geometry.canvas_content_width(RAIL), 760.0);
        }

        // 360×480：极小窗口保留 16px 双侧页边距且不为负。
        let tiny = WorkbenchGeometry::for_logical_size(360.0, 480.0);
        assert_eq!(tiny.canvas_content_width(0.0), 328.0);
        assert_eq!(tiny.canvas_content_width(RAIL), 328.0);
        assert!(tiny.canvas_content_width(RAIL) <= tiny.canvas_width);
        assert!(tiny.canvas_content_width(RAIL) > 0.0);

        // 零宽与超大保留宽度都收敛到 0，不出负数。
        let zero = WorkbenchGeometry::for_logical_size(0.0, 480.0);
        assert_eq!(zero.canvas_content_width(0.0), 0.0);
        assert_eq!(zero.canvas_content_width(RAIL), 0.0);
        assert_eq!(tiny.canvas_content_width(tiny.canvas_width + 100.0), 0.0);
    }
}
