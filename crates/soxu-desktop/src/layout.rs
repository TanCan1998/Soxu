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

use gpui::{Bounds, Pixels, point, px, size};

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

/// 窗口 chrome（Titlebar 三区 + 窗口控制簇 + 窗口边界）的平台度量常量。
///
/// 数值唯一真相源是 Issue #316 的 D1–D6 规范与 `design-system/soxu/MASTER.md` §6.1；
/// 其中 `sizing.windowControl*` 已由合同 PR 生成到 [`crate::tokens::sizing`]，
/// 其余是本模块自有的组合度量（左簇预留、工具坞宽、分隔线），不重复色值与字体令牌。
pub mod chrome {
    /// Titlebar 图标按钮边长（MASTER §6.1「按钮统一 32×32」）。
    ///
    /// views / 工具坞 / 左簇预留宽度的**唯一来源**，避免各处硬编码 `32.0` 后
    /// 令牌变更会静默破坏 `R = D + 8 + 1 + 138` 恒等式。
    pub const TITLEBAR_BUTTON_PX: f32 = 32.0;
    /// Titlebar 图标按钮间距（MASTER §6.1「gap 6」）。
    pub const TITLEBAR_BUTTON_GAP_PX: f32 = 6.0;
    /// 左簇：品牌名区宽度（`≥1024` 档预留 36px）。
    pub const BRAND_WIDTH_PX: f32 = 36.0;
    /// 左簇：工作区胶囊上限宽度（`≥1024` 档预留 120px）。
    pub const CAPSULE_MAX_WIDTH_PX: f32 = 120.0;
    /// 左簇：左内边距（`≥1024` / `640–1023` 档）。
    pub const LEFT_INSET_PX: f32 = 12.0;
    /// 左簇：开关按钮与品牌名之间的间隙。
    pub const CLUSTER_GAP_PX: f32 = TITLEBAR_BUTTON_GAP_PX;
    /// 左簇：仅保留开关按钮 + 内边距时的固定预留（`<640` 档：12 + 32）。
    pub const LEFT_WIDTH_TOGGLE_ONLY_PX: f32 = LEFT_INSET_PX + TITLEBAR_BUTTON_PX;
    /// 左簇：`640–1023` 档固定预留（12 + 32 + 6 + 36）。
    pub const LEFT_WIDTH_BRAND_ONLY_PX: f32 =
        LEFT_WIDTH_TOGGLE_ONLY_PX + CLUSTER_GAP_PX + BRAND_WIDTH_PX;
    /// 左簇：`≥1024` 档固定预留（12 + 32 + 6 + 36 + 6 + 120）。
    pub const LEFT_WIDTH_FULL_PX: f32 =
        LEFT_WIDTH_BRAND_ONLY_PX + CLUSTER_GAP_PX + CAPSULE_MAX_WIDTH_PX;
    /// 右坞：四键工具坞宽度（4 × 32 + 3 × 6）。
    pub const TOOL_DOCK_WIDTH_PX: f32 = TITLEBAR_BUTTON_PX * 4.0 + TITLEBAR_BUTTON_GAP_PX * 3.0;
    /// 右坞：`<400` 档折叠为「设置 + 右栏 + 更多」三键（3 × 32 + 2 × 6）。
    pub const TOOL_DOCK_COMPACT_WIDTH_PX: f32 =
        TITLEBAR_BUTTON_PX * 3.0 + TITLEBAR_BUTTON_GAP_PX * 2.0;
    /// 右坞与窗口控制簇之间的拖拽槽（D4「簇前 8px 槽」）。
    pub const DOCK_TO_CONTROLS_GAP_PX: f32 = 8.0;
    /// 窗口控制簇左侧分隔线（`sizing.windowControlSeparator`，合同 PR 未单列常量时取 1px）。
    pub const WINDOW_CONTROL_SEPARATOR_PX: f32 = 1.0;
    /// 窗口控制簇宽度：三键相连、无间隙（3 × 46）。
    pub const WINDOW_CONTROL_CLUSTER_WIDTH_PX: f32 = crate::tokens::sizing::WINDOW_CONTROL_WIDTH_PX
        * 3.0
        + crate::tokens::sizing::WINDOW_CONTROL_GAP_PX * 2.0;
    /// 搜索与两侧簇之间的最小可见间隙（D5「不得重叠且 ≥ 8px」）。
    pub const SEARCH_MIN_GAP_PX: f32 = 8.0;
    /// 搜索触发条偏好宽度：`≥1024` 档。
    pub const SEARCH_WIDTH_WIDE_PX: f32 = 320.0;
    /// 搜索触发条偏好宽度：`640–1023` 档。
    pub const SEARCH_WIDTH_REGULAR_PX: f32 = 240.0;
    /// 搜索触发条：`<640` 档折为 32px 图标键。
    pub const SEARCH_WIDTH_ICON_PX: f32 = 32.0;
    /// Linux CSD 双击最大化判定阈值：指针位移必须小于该值（D4）。
    pub const DRAG_CLICK_SLOP_PX: f32 = 3.0;
}

/// 标题栏三区布局（Issue #316 R3 修订 D5）。
///
/// 三区恒等式：`L + left_gap + S + right_gap + R == W`，其中
/// `R = D + 8 + 1 + 138`（工具坞 + 拖拽槽 + 分隔线 + 窗口控制簇）。
///
/// 搜索只有两态，且这是几何必然而非实现可选：
/// - `W ≥ W_true`：真居中，搜索中心 = `W / 2`；
/// - `W < W_true`：在可用区间 `[L, W - R]` 内左右等距居中。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitlebarLayout {
    /// 实时窗口宽度（px）。
    pub width: f32,
    /// 该宽度所属断点。
    pub breakpoint: Breakpoint,
    /// 左品牌簇固定预留宽度 `L`。
    pub left_width: f32,
    /// 搜索偏好宽度 `S`（`<640` 档为图标键宽度）。
    pub search_width: f32,
    /// 右工具坞宽度 `D`。
    pub dock_width: f32,
    /// 窗口控制簇宽度（`3 × 46`）。
    pub window_controls_width: f32,
    /// 右簇总宽 `R = D + 8 + 1 + 138`。
    pub right_width: f32,
    /// 是否真居中（`W ≥ W_true`）。
    pub true_centered: bool,
    /// 左簇与搜索之间的间隙（拖拽槽）。
    pub left_gap: f32,
    /// 搜索与右簇之间的间隙（拖拽槽）。
    pub right_gap: f32,
    /// 是否显示品牌名（`≥640`）。
    pub show_brand: bool,
    /// 是否显示工作区胶囊（`≥1024`）。
    pub show_workspace_capsule: bool,
    /// 搜索是否折叠为图标键（`<640`）。
    pub search_icon_only: bool,
    /// 工具坞是否折叠为三键（`<400`）。
    pub dock_compact: bool,
}

impl TitlebarLayout {
    /// 由实时窗口宽度推导三区布局。
    ///
    /// 传入宽度必须已经是逻辑像素（gpui-pre 已按 `scale_factor` 归一）。
    pub fn for_width(width: f32) -> Self {
        let width = width.max(0.0);
        let breakpoint = Breakpoint::from_width(width);
        let (
            left_width,
            search_width,
            dock_width,
            show_brand,
            show_workspace_capsule,
            search_icon_only,
            dock_compact,
        ) = match breakpoint {
            Breakpoint::Wide => (
                chrome::LEFT_WIDTH_FULL_PX,
                chrome::SEARCH_WIDTH_WIDE_PX,
                chrome::TOOL_DOCK_WIDTH_PX,
                true,
                true,
                false,
                false,
            ),
            Breakpoint::Regular => (
                chrome::LEFT_WIDTH_BRAND_ONLY_PX,
                chrome::SEARCH_WIDTH_REGULAR_PX,
                chrome::TOOL_DOCK_WIDTH_PX,
                true,
                false,
                false,
                false,
            ),
            Breakpoint::Compact => (
                chrome::LEFT_WIDTH_TOGGLE_ONLY_PX,
                chrome::SEARCH_WIDTH_ICON_PX,
                chrome::TOOL_DOCK_WIDTH_PX,
                false,
                false,
                true,
                false,
            ),
            Breakpoint::UltraCompact => (
                chrome::LEFT_WIDTH_TOGGLE_ONLY_PX,
                chrome::SEARCH_WIDTH_ICON_PX,
                chrome::TOOL_DOCK_COMPACT_WIDTH_PX,
                false,
                false,
                true,
                true,
            ),
        };
        let window_controls_width = chrome::WINDOW_CONTROL_CLUSTER_WIDTH_PX;
        let right_width = dock_width
            + chrome::DOCK_TO_CONTROLS_GAP_PX
            + chrome::WINDOW_CONTROL_SEPARATOR_PX
            + window_controls_width;

        // 真居中可行宽度：左、右两侧各留 `SEARCH_MIN_GAP_PX` 时的最小宽度。
        let true_width = (2.0 * left_width + search_width + chrome::SEARCH_MIN_GAP_PX * 2.0)
            .max(search_width + 2.0 * right_width + chrome::SEARCH_MIN_GAP_PX * 2.0);
        let true_centered = width >= true_width;

        let (left_gap, right_gap) = if true_centered {
            let centered_left = (width - search_width) / 2.0;
            (
                (centered_left - left_width).max(0.0),
                (width - right_width - centered_left - search_width).max(0.0),
            )
        } else {
            // 等距居中：两侧间隙相等；`W < L + S + R` 时收敛到 0，绝不出现负边距。
            let gap = ((width - left_width - search_width - right_width) / 2.0).max(0.0);
            (gap, gap)
        };

        Self {
            width,
            breakpoint,
            left_width,
            search_width,
            dock_width,
            window_controls_width,
            right_width,
            true_centered,
            left_gap,
            right_gap,
            show_brand,
            show_workspace_capsule,
            search_icon_only,
            dock_compact,
        }
    }

    /// 真居中可行宽度 `W_true`（`W ≥ W_true` 时搜索中心恒为 `W / 2`）。
    pub fn true_center_width(&self) -> f32 {
        (2.0 * self.left_width + self.search_width + chrome::SEARCH_MIN_GAP_PX * 2.0)
            .max(self.search_width + 2.0 * self.right_width + chrome::SEARCH_MIN_GAP_PX * 2.0)
    }

    /// 搜索矩形左边界（相对标题栏原点）。
    pub fn search_left(&self) -> f32 {
        self.left_width + self.left_gap
    }

    /// 搜索矩形中心 X（验收断言用：真居中时 == `W / 2 ± 1`）。
    pub fn search_center(&self) -> f32 {
        self.search_left() + self.search_width / 2.0
    }

    /// 右簇（工具坞 + 分隔线 + 窗口控制簇）左边界。
    pub fn right_cluster_left(&self) -> f32 {
        self.width - self.right_width
    }

    /// 三区矩形不重叠（搜索不侵入左簇/右簇）。
    pub fn regions_do_not_overlap(&self) -> bool {
        self.search_left() + 1e-3 >= self.left_width
            && self.search_left() + self.search_width <= self.right_cluster_left() + 1e-3
    }

    /// 两侧可见间隙的最小值（验收断言 `≥ 8px`）。
    pub fn min_gap(&self) -> f32 {
        self.left_gap.min(self.right_gap)
    }
}

/// 默认主窗口边界（Issue #316 D6）：按显示器可见区 90% / 88% 钳制并居中。
///
/// - 宽 = `min(default_w, max(min_w, visible_w × 0.90))`；
/// - 高 = `min(default_h, max(min_h, visible_h × 0.88))`；
/// - 以 `visible.center()` 居中，并保证结果完整落在可见区内（含多显示器非零原点）。
pub fn compute_default_window_bounds(
    visible: Bounds<Pixels>,
    default_w: f32,
    default_h: f32,
    min_w: f32,
    min_h: f32,
) -> Bounds<Pixels> {
    let visible_w = visible.size.width.as_f32().max(0.0);
    let visible_h = visible.size.height.as_f32().max(0.0);
    // 先按 90%/88% 与最小尺寸夹取，再被可见区本身上限夹一次，确保永不溢出。
    let width = (visible_w * 0.90)
        .max(min_w)
        .min(default_w)
        .min(visible_w)
        .max(0.0);
    let height = (visible_h * 0.88)
        .max(min_h)
        .min(default_h)
        .min(visible_h)
        .max(0.0);

    let center = visible.center();
    let origin_x = visible.origin.x.as_f32();
    let origin_y = visible.origin.y.as_f32();
    let left =
        (center.x.as_f32() - width / 2.0).clamp(origin_x, origin_x + (visible_w - width).max(0.0));
    let top = (center.y.as_f32() - height / 2.0)
        .clamp(origin_y, origin_y + (visible_h - height).max(0.0));

    Bounds {
        origin: point(px(left), px(top)),
        size: size(px(width), px(height)),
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

    /// Preview 与最小窗口尺寸：逻辑堆叠不溢出，左右栏按独立阈值并排，占宽守恒。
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

        let before_sidebar = LayoutPlan::for_width(899.0);
        assert_eq!(before_sidebar.sidebar, PanelVisibility::Drawer);
        for width in [900.0, 1000.0, 1119.0] {
            let intermediate = LayoutPlan::for_width(width);
            assert_eq!(intermediate.sidebar, PanelVisibility::Docked);
            assert_eq!(intermediate.inspector, PanelVisibility::Drawer);
        }

        let wide = LayoutPlan::for_width(1120.0);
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

        // 右栏进入抽屉后，1023px 仍需扣除并排左栏的宽度，800px 则可用整窗。
        let intermediate = WorkbenchGeometry::for_logical_size(1023.0, 720.0);
        assert_eq!(intermediate.plan.inspector, PanelVisibility::Drawer);
        assert_eq!(intermediate.canvas_width, 763.0);
        assert_eq!(intermediate.canvas_content_width(RAIL), 743.0);
        let narrow = WorkbenchGeometry::for_logical_size(800.0, 600.0);
        assert_eq!(narrow.plan.inspector, PanelVisibility::Drawer);
        assert_eq!(narrow.canvas_content_width(RAIL), 760.0);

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

    // ---- 窗口 chrome（Issue #316）----------------------------------------

    /// 显示器可见区矩阵：默认窗口不溢出、居中、尺寸符合 D6。
    #[test]
    fn default_window_bounds_never_overflow_visible_area() {
        const DEFAULT_W: f32 = 1120.0;
        const DEFAULT_H: f32 = 720.0;
        const MIN_W: f32 = 360.0;
        const MIN_H: f32 = 480.0;

        for (visible_w, visible_h) in [
            (1920.0, 1040.0),
            (1280.0, 672.0),
            (800.0, 600.0),
            (360.0, 640.0),
        ] {
            let visible = Bounds {
                origin: point(px(0.0), px(0.0)),
                size: size(px(visible_w), px(visible_h)),
            };
            let bounds = compute_default_window_bounds(visible, DEFAULT_W, DEFAULT_H, MIN_W, MIN_H);
            let w = bounds.size.width.as_f32();
            let h = bounds.size.height.as_f32();
            let x = bounds.origin.x.as_f32();
            let y = bounds.origin.y.as_f32();

            assert!(w <= visible_w + 0.01, "{visible_w}×{visible_h}: 宽溢出");
            assert!(h <= visible_h + 0.01, "{visible_w}×{visible_h}: 高溢出");
            assert!(
                x >= -0.01 && x + w <= visible_w + 0.01,
                "{visible_w}×{visible_h}: 横向越界"
            );
            assert!(
                y >= -0.01 && y + h <= visible_h + 0.01,
                "{visible_w}×{visible_h}: 纵向越界"
            );

            // 水平/垂直双轴居中（容差 0.01px）。
            assert!((x + w / 2.0 - visible_w / 2.0).abs() <= 0.01);
            assert!((y + h / 2.0 - visible_h / 2.0).abs() <= 0.01);

            // 尺寸符合 D6：`min(default, max(min, visible × 比例))`，且不超过可见区。
            assert_eq!(w, (visible_w * 0.90).clamp(MIN_W, DEFAULT_W).min(visible_w));
            assert_eq!(h, (visible_h * 0.88).clamp(MIN_H, DEFAULT_H).min(visible_h));
        }

        // 最小尺寸下不得低于 360×480（360×640 可见区已在上方矩阵内）。
        let tiny = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(300.0), px(300.0)),
        };
        let clamped = compute_default_window_bounds(tiny, DEFAULT_W, DEFAULT_H, MIN_W, MIN_H);
        assert_eq!(
            clamped.size.width.as_f32(),
            300.0,
            "可见区窄于最小宽以可见区为准"
        );
        assert_eq!(clamped.size.height.as_f32(), 300.0);

        // 多显示器非零原点：保持居中且不越界。
        let secondary = Bounds {
            origin: point(px(1920.0), px(0.0)),
            size: size(px(1280.0), px(672.0)),
        };
        let secondary_bounds =
            compute_default_window_bounds(secondary, DEFAULT_W, DEFAULT_H, MIN_W, MIN_H);
        let sx = secondary_bounds.origin.x.as_f32();
        assert!(sx >= 1920.0);
        assert!(sx + secondary_bounds.size.width.as_f32() <= 1920.0 + 1280.0 + 0.01);
    }

    /// 两态居中矩阵（R3）：所有档位实测参数与预期。
    #[test]
    fn titlebar_two_state_centering_matrix() {
        // `≥1024`：S=320，真居中。
        for width in [1920.0_f32, 1280.0, 1120.0, 1024.0] {
            let layout = TitlebarLayout::for_width(width);
            assert_eq!(layout.breakpoint, Breakpoint::Wide, "宽度 {width}");
            assert_eq!(layout.search_width, chrome::SEARCH_WIDTH_WIDE_PX);
            assert!(layout.true_centered, "宽度 {width} 应真居中");
            assert!((layout.search_center() - width / 2.0).abs() <= 1.0);
            assert!(layout.left_gap >= chrome::SEARCH_MIN_GAP_PX);
            assert!(layout.right_gap >= chrome::SEARCH_MIN_GAP_PX);
        }

        // `640–1023`：900 真居中（S=240）；800/640 等距居中。
        let wide_regular = TitlebarLayout::for_width(900.0);
        assert_eq!(wide_regular.search_width, chrome::SEARCH_WIDTH_REGULAR_PX);
        assert!(wide_regular.true_centered);
        assert!((wide_regular.search_center() - 450.0).abs() <= 1.0);

        for width in [800.0_f32, 640.0] {
            let layout = TitlebarLayout::for_width(width);
            assert!(!layout.true_centered, "宽度 {width} 应为等距居中");
            assert!((layout.left_gap - layout.right_gap).abs() <= 1.0);
            assert!(layout.left_gap >= chrome::SEARCH_MIN_GAP_PX, "宽度 {width}");
        }

        // `400–639` / `<400`：S=32 图标键，等距居中；360 时工具坞折三键且 g = 14.5。
        for width in [400.0_f32, 360.0] {
            let layout = TitlebarLayout::for_width(width);
            assert!(layout.search_icon_only, "宽度 {width}");
            assert_eq!(layout.search_width, chrome::SEARCH_WIDTH_ICON_PX);
            assert!(!layout.true_centered);
            assert!((layout.left_gap - layout.right_gap).abs() <= 1.0);
            assert!(layout.left_gap >= chrome::SEARCH_MIN_GAP_PX);
        }
        let ultra = TitlebarLayout::for_width(360.0);
        assert!(ultra.dock_compact);
        assert_eq!(ultra.dock_width, chrome::TOOL_DOCK_COMPACT_WIDTH_PX);
        assert_eq!(ultra.right_width, 255.0);
        assert_eq!(ultra.left_gap, 14.5);
    }

    /// 任意宽度 ≥ 360：三区不重叠、控制簇完整、间隙 ≥ 8px。
    #[test]
    fn titlebar_regions_stay_disjoint_from_360_to_2560() {
        let mut width = 360.0_f32;
        while width <= 2560.0 {
            let layout = TitlebarLayout::for_width(width);
            assert!(
                layout.regions_do_not_overlap(),
                "宽度 {width} 搜索与两侧簇重叠"
            );
            assert!(
                layout.min_gap() + 1e-3 >= chrome::SEARCH_MIN_GAP_PX,
                "宽度 {width} 可见间隙不足 8px: {}",
                layout.min_gap()
            );
            // 三区 + 双间隙必须严格铺满标题栏（无剩余、无溢出）。
            let sum = layout.left_width
                + layout.left_gap
                + layout.search_width
                + layout.right_gap
                + layout.right_width;
            assert!(
                (sum - width).abs() <= 0.01,
                "宽度 {width} 三区未铺满: {sum}"
            );
            // 控制簇恒完整贴右。
            assert_eq!(layout.window_controls_width, 138.0);
            assert!(
                (layout.right_cluster_left() + layout.right_width - width).abs() <= 0.01,
                "宽度 {width} 右簇未贴右"
            );
            width += 1.0;
        }
    }

    /// 显隐策略：品牌 `≥640`、胶囊 `≥1024`、搜索图标键 `<640`、工具坞三键 `<400`。
    #[test]
    fn titlebar_visibility_follows_breakpoints() {
        let wide = TitlebarLayout::for_width(1280.0);
        assert!(wide.show_brand && wide.show_workspace_capsule);
        assert!(!wide.search_icon_only && !wide.dock_compact);
        assert_eq!(wide.left_width, chrome::LEFT_WIDTH_FULL_PX);

        let regular = TitlebarLayout::for_width(800.0);
        assert!(regular.show_brand && !regular.show_workspace_capsule);
        assert_eq!(regular.left_width, chrome::LEFT_WIDTH_BRAND_ONLY_PX);

        let compact = TitlebarLayout::for_width(520.0);
        assert!(!compact.show_brand && !compact.show_workspace_capsule);
        assert!(compact.search_icon_only && !compact.dock_compact);
        assert_eq!(compact.left_width, chrome::LEFT_WIDTH_TOGGLE_ONLY_PX);

        let ultra = TitlebarLayout::for_width(380.0);
        assert!(ultra.search_icon_only && ultra.dock_compact);
        assert_eq!(ultra.dock_width, chrome::TOOL_DOCK_COMPACT_WIDTH_PX);
    }
}
