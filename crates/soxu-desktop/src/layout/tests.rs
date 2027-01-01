//! 断点矩阵、整窗几何、标题栏三区与默认窗口边界回归。

use super::*;

use gpui::{Bounds, point, px, size};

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
    assert_eq!(min.body_height, 408.0);
    assert_eq!(min.canvas_available_height(112.0), 296.0);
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

/// 系统装饰不应占用自绘控制簇宽度；覆盖 macOS 78px 红绿灯与 Linux Server 装饰。
#[test]
fn titlebar_system_decorations_keep_real_dock_slot_aligned() {
    for inset in [0.0, crate::tokens::layout::MACOS_TRAFFIC_LIGHTS_INSET_PX] {
        for window_width in 360..=1280 {
            let width = window_width as f32 - inset;
            let layout = TitlebarLayout::for_width_with_controls(width, 0.0);
            assert_eq!(layout.window_controls_width, 0.0);
            assert_eq!(
                layout.right_width,
                layout.dock_width + chrome::DOCK_TO_CONTROLS_GAP_PX
            );
            assert!(
                layout.regions_do_not_overlap(),
                "width={window_width} inset={inset}"
            );
            let actual_dock_left =
                layout.left_width + layout.left_gap + layout.search_width + layout.right_gap;
            assert!(
                (actual_dock_left - layout.right_cluster_left()).abs() < 0.01,
                "width={window_width} inset={inset} 实际工具坞与浮层锚点错位"
            );
        }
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
