//! 标题栏三区布局与默认窗口边界（Issue #316 R3 / D5 / D6）。

use gpui::{Bounds, Pixels, point, px, size};

use super::Breakpoint;
use super::chrome;

/// 标题栏三区布局（Issue #316 R3 修订 D5）。
///
/// 三区恒等式：`L + left_gap + S + right_gap + R == W`，其中
/// 自绘窗口控制簇时 `R = D + 8 + 1 + 138`；系统装饰时仅保留工具坞和拖拽槽。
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
    /// 实际自绘窗口控制簇宽度（系统装饰时为 0）。
    pub window_controls_width: f32,
    /// 右簇总宽，含工具坞、拖拽槽和实际自绘控制簇及其分隔线。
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
        Self::for_width_with_controls(width, chrome::WINDOW_CONTROL_CLUSTER_WIDTH_PX)
    }

    /// 按实际自绘控制簇宽度计算；系统装饰传 0，不再预留不存在的右侧三键。
    pub fn for_width_with_controls(width: f32, window_controls_width: f32) -> Self {
        let width = width.max(0.0);
        let window_controls_width = window_controls_width.max(0.0);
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
        let right_width = dock_width
            + chrome::DOCK_TO_CONTROLS_GAP_PX
            + if window_controls_width > 0.0 {
                chrome::WINDOW_CONTROL_SEPARATOR_PX + window_controls_width
            } else {
                0.0
            };

        // 真居中可行宽度：左、右两侧各留 `SEARCH_MIN_GAP_PX` 时的最小宽度。
        let true_width = (2.0 * left_width + search_width + chrome::SEARCH_MIN_GAP_PX * 2.0)
            .max(search_width + 2.0 * right_width + chrome::SEARCH_MIN_GAP_PX * 2.0);
        let true_centered = width >= true_width;
        // Regular 档品牌加宽到 48px 后，640–646px 区间按最小 8px 间隙收敛搜索宽度
        // （偏好 240px → 最低 233px），避免挤压两侧拖拽槽或产生重叠。
        let search_width = if breakpoint == Breakpoint::Regular && !true_centered {
            let available = width - left_width - right_width - chrome::SEARCH_MIN_GAP_PX * 2.0;
            search_width.min(available.max(0.0))
        } else {
            search_width
        };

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
    ///
    /// 使用该断点的搜索偏好宽度计算，而非窄区间为保住 8px 间隙收敛后的实时宽度。
    pub fn true_center_width(&self) -> f32 {
        let preferred = match self.breakpoint {
            Breakpoint::Wide => chrome::SEARCH_WIDTH_WIDE_PX,
            Breakpoint::Regular => chrome::SEARCH_WIDTH_REGULAR_PX,
            Breakpoint::Compact | Breakpoint::UltraCompact => chrome::SEARCH_WIDTH_ICON_PX,
        };
        (2.0 * self.left_width + preferred + chrome::SEARCH_MIN_GAP_PX * 2.0)
            .max(preferred + 2.0 * self.right_width + chrome::SEARCH_MIN_GAP_PX * 2.0)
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
