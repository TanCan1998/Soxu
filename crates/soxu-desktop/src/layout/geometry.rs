//! 四栏工作台的整窗几何：纵向横梁扣除、并排栏宽与阅读列上限（纯逻辑）。

use super::{LayoutPlan, PanelVisibility};
use crate::tokens::layout;
use crate::tokens::sizing;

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
