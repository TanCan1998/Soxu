//! 窗口 chrome 回归测试（Issue #316）：不依赖 GUI，只断言纯逻辑与几何。
//!
//! 覆盖：
//! - D6 默认窗口边界（四组显示器可见区 + 多显示器非零原点）；
//! - D5 两态居中矩阵与三区不重叠；
//! - D3 三键可用性 / 图标切换 / 禁用态状态机；
//! - D1/D2 视觉状态机与危险色来源；
//! - D4 拖拽槽只落在非交互空白（几何上不覆盖三簇与三键）。

use gpui::{Bounds, point, px, size};
use soxu_desktop::layout::chrome::{
    self, DOCK_TO_CONTROLS_GAP_PX, WINDOW_CONTROL_CLUSTER_WIDTH_PX,
};
use soxu_desktop::layout::{Breakpoint, TitlebarLayout, compute_default_window_bounds};
use soxu_desktop::ui::window_controls::{
    ButtonVisual, ChromePlatform, PointerState, WindowButton, WindowButtonAvailability,
    WindowChromePlan, WindowGlyph, click_is_stationary, glyph_for, visual_for,
};

const DEFAULT_W: f32 = 1120.0;
const DEFAULT_H: f32 = 720.0;
const MIN_W: f32 = 360.0;
const MIN_H: f32 = 480.0;

fn visible(width: f32, height: f32) -> Bounds<gpui::Pixels> {
    Bounds {
        origin: point(px(0.0), px(0.0)),
        size: size(px(width), px(height)),
    }
}

/// D6：四组显示器可见区下，默认窗口不溢出、居中、尺寸符合 `min(default, max(min, visible × 比例))`。
#[test]
fn default_bounds_fit_and_center_on_四_displays() {
    for (w, h) in [
        (1920.0_f32, 1040.0_f32),
        (1280.0, 672.0),
        (800.0, 600.0),
        (360.0, 640.0),
    ] {
        let bounds =
            compute_default_window_bounds(visible(w, h), DEFAULT_W, DEFAULT_H, MIN_W, MIN_H);
        let bw = bounds.size.width.as_f32();
        let bh = bounds.size.height.as_f32();

        assert_eq!(
            bw,
            (w * 0.90).clamp(MIN_W, DEFAULT_W).min(w),
            "{w}×{h} 宽度不符 D6"
        );
        assert_eq!(
            bh,
            (h * 0.88).clamp(MIN_H, DEFAULT_H).min(h),
            "{w}×{h} 高度不符 D6"
        );
        assert!(bw <= w + 0.01 && bh <= h + 0.01, "{w}×{h} 溢出可见区");

        let cx = bounds.origin.x.as_f32() + bw / 2.0;
        let cy = bounds.origin.y.as_f32() + bh / 2.0;
        assert!((cx - w / 2.0).abs() <= 0.01, "{w}×{h} 未水平居中");
        assert!((cy - h / 2.0).abs() <= 0.01, "{w}×{h} 未垂直居中");
    }
}

/// D6：1280×672 座位（150% 缩放常见可见区）外框纵向不得溢出——本 Issue 的原始缺陷。
#[test]
fn regression_1280x672_no_vertical_overflow() {
    let bounds =
        compute_default_window_bounds(visible(1280.0, 672.0), DEFAULT_W, DEFAULT_H, MIN_W, MIN_H);
    let top = bounds.origin.y.as_f32();
    let bottom = top + bounds.size.height.as_f32();
    assert!(top >= -0.01, "上边界越界: {top}");
    assert!(bottom <= 672.0 + 0.01, "下边界越界: {bottom}");
    assert!(bounds.size.height.as_f32() < 720.0, "高度未被可见区钳制");
}

/// D5：两态居中矩阵（`≥1024` / `900` 真居中；`800`、`640`、`400`、`360` 等距居中）。
#[test]
fn titlebar_two_state_centering_matrix() {
    // 真居中：中心 == W/2 ± 1px，S = 320 / 240。
    for (width, expected_s) in [
        (1920.0_f32, chrome::SEARCH_WIDTH_WIDE_PX),
        (1280.0, chrome::SEARCH_WIDTH_WIDE_PX),
        (1120.0, chrome::SEARCH_WIDTH_WIDE_PX),
        (1024.0, chrome::SEARCH_WIDTH_WIDE_PX),
        (900.0, chrome::SEARCH_WIDTH_REGULAR_PX),
    ] {
        let layout = TitlebarLayout::for_width(width);
        assert!(layout.true_centered, "{width} 应真居中");
        assert_eq!(layout.search_width, expected_s, "{width} 搜索偏好宽度错");
        assert!(
            (layout.search_center() - width / 2.0).abs() <= 1.0,
            "{width} 搜索中心 {} 不在 W/2 ± 1px",
            layout.search_center()
        );
    }

    // 等距居中：两侧间隙相等且 ≥ 8px。
    for width in [800.0_f32, 640.0, 400.0, 360.0] {
        let layout = TitlebarLayout::for_width(width);
        assert!(!layout.true_centered, "{width} 应等距居中");
        assert!(
            (layout.left_gap - layout.right_gap).abs() <= 1.0,
            "{width} 左右间隙不等: {} / {}",
            layout.left_gap,
            layout.right_gap
        );
        assert!(
            layout.left_gap >= chrome::SEARCH_MIN_GAP_PX,
            "{width} 间隙不足 8px: {}",
            layout.left_gap
        );
    }

    // 360：工具坞折三键，间隙恰为 14.5px（D5 表给定值）。
    let ultra = TitlebarLayout::for_width(360.0);
    assert!(ultra.dock_compact);
    assert_eq!(ultra.right_width, 255.0);
    assert_eq!(ultra.left_gap, 14.5);
    assert_eq!(ultra.search_width, chrome::SEARCH_WIDTH_ICON_PX);
}

/// D5：所有档位三区矩形不重叠、控制簇完整、总宽守恒。
#[test]
fn titlebar_regions_disjoint_and_cluster_intact() {
    let mut width = 360.0_f32;
    while width <= 2560.0 {
        let layout = TitlebarLayout::for_width(width);
        assert!(layout.regions_do_not_overlap(), "{width} 搜索与两侧簇重叠");
        assert_eq!(
            layout.window_controls_width,
            WINDOW_CONTROL_CLUSTER_WIDTH_PX
        );
        assert_eq!(layout.window_controls_width, 138.0, "三键簇必须是 3 × 46");
        assert!(
            (layout.right_cluster_left() + layout.right_width - width).abs() <= 0.01,
            "{width} 控制簇未贴右"
        );
        let sum = layout.left_width
            + layout.left_gap
            + layout.search_width
            + layout.right_gap
            + layout.right_width;
        assert!(
            (sum - width).abs() <= 0.01,
            "{width} 三区未铺满标题栏: {sum}"
        );
        width += 7.0;
    }
}

/// D5：显隐策略与预留宽度（品牌 `≥640`、胶囊 `≥1024`、搜索图标 `<640`、工具坞三键 `<400`）。
#[test]
fn titlebar_reserved_widths_match_contract() {
    let wide = TitlebarLayout::for_width(1024.0);
    assert_eq!(wide.breakpoint, Breakpoint::Wide);
    assert_eq!(wide.left_width, 228.0);
    assert_eq!(wide.dock_width, 146.0);
    assert_eq!(
        wide.right_width,
        146.0 + DOCK_TO_CONTROLS_GAP_PX + 1.0 + 138.0
    );
    assert!(wide.show_brand && wide.show_workspace_capsule);
    assert_eq!(
        wide.true_center_width(),
        922.0,
        "W_true 必须为 922（D5 表）"
    );

    let regular = TitlebarLayout::for_width(640.0);
    assert_eq!(regular.left_width, 98.0);
    assert_eq!(regular.true_center_width(), 842.0);
    // 640–646px 品牌加宽后按最小 8px 间隙收敛搜索宽度（240 → 233 起）。
    let tight = TitlebarLayout::for_width(640.0);
    assert_eq!(tight.search_width, 233.0);
    assert_eq!(tight.min_gap(), chrome::SEARCH_MIN_GAP_PX);
    let full = TitlebarLayout::for_width(647.0);
    assert_eq!(full.search_width, chrome::SEARCH_WIDTH_REGULAR_PX);
    assert_eq!(full.min_gap(), chrome::SEARCH_MIN_GAP_PX);

    let compact = TitlebarLayout::for_width(400.0);
    assert_eq!(compact.left_width, 44.0);
    assert_eq!(compact.true_center_width(), 634.0);

    let ultra = TitlebarLayout::for_width(360.0);
    assert_eq!(ultra.true_center_width(), 558.0);
}

/// D3：三键可用性矩阵（平台能力 × 可缩放性）。
#[test]
fn availability_never_renders_unsupported_keys() {
    // 全部支持且可缩放：三键齐全，顺序固定。
    let full = WindowButtonAvailability::resolve(true, true, true);
    assert_eq!(
        full.visible_buttons(),
        vec![
            WindowButton::Minimize,
            WindowButton::Maximize,
            WindowButton::Close
        ]
    );

    // 平台不支持最小化：只剩最大化与关闭。
    let no_min = WindowButtonAvailability::resolve(false, true, true);
    assert_eq!(
        no_min.visible_buttons(),
        vec![WindowButton::Maximize, WindowButton::Close]
    );

    // 窗口不可缩放：最大化键不渲染（Windows 会把 HTMAXBUTTON 退化为 HTCAPTION）。
    let fixed = WindowButtonAvailability::resolve(true, true, false);
    assert!(!fixed.maximize);
    assert!(!fixed.is_enabled(WindowButton::Maximize));

    // 关闭键恒可用。
    assert!(WindowButtonAvailability::resolve(false, false, false).close);
}

/// D3：最大化/还原图标随窗口状态切换；禁用态不响应。
#[test]
fn maximize_glyph_switches_with_window_state() {
    assert_eq!(glyph_for(WindowButton::Minimize, false), WindowGlyph::Minus);
    assert_eq!(glyph_for(WindowButton::Minimize, true), WindowGlyph::Minus);
    assert_eq!(
        glyph_for(WindowButton::Maximize, false),
        WindowGlyph::Square
    );
    assert_eq!(
        glyph_for(WindowButton::Maximize, true),
        WindowGlyph::Restore
    );
    assert_eq!(glyph_for(WindowButton::Close, false), WindowGlyph::Cross);
    assert_eq!(glyph_for(WindowButton::Close, true), WindowGlyph::Cross);

    assert_eq!(WindowButton::Maximize.label(false), "最大化");
    assert_eq!(WindowButton::Maximize.label(true), "还原");
    assert_eq!(WindowButton::Minimize.label(true), "最小化");
    assert_eq!(WindowButton::Close.label(false), "关闭");
}

/// D2：视觉状态机（禁用优先、按下优先于悬停、常态透明）。
#[test]
fn visual_state_machine() {
    assert_eq!(visual_for(false, false, false), ButtonVisual::Disabled);
    assert_eq!(visual_for(false, true, true), ButtonVisual::Disabled);
    assert_eq!(visual_for(true, false, false), ButtonVisual::Normal);
    assert_eq!(visual_for(true, true, false), ButtonVisual::Hover);
    assert_eq!(visual_for(true, true, true), ButtonVisual::Pressed);
    assert_eq!(visual_for(true, false, true), ButtonVisual::Pressed);
}

/// D2 回归（返工阻断项）：按下 → 指针移出 → **键外松开** 后，视觉必须回到 `Normal`。
///
/// gpui-pre 的 `OnMouseUp` 仅在 `hitbox.is_hovered` 为真时回调，键外松开不会命中；
/// 若只依赖 `on_mouse_up`，`pressed` 永久残留，关闭键会长期停在 `#B02A1B` 红底。
/// 本用例锁定「`on_mouse_up_out` 必须清 pressed」这一行为。
#[test]
fn pressed_clears_after_release_outside_button() {
    let button = WindowButton::Close;
    let mut state = PointerState::default();

    // 完整序列：进入 → 按下 → 按住移出（hover=false，pressed 仍保留）→ 键外松开。
    state.hover(button, true);
    state.press(button);
    assert_eq!(state.visual(button, true), ButtonVisual::Pressed);

    state.hover(button, false);
    assert_eq!(
        state.visual(button, true),
        ButtonVisual::Pressed,
        "按住移出时仍应保持按下态（系统 caption 语义），不得提前清除"
    );

    state.release(button, true);
    assert_eq!(state.pressed, None, "键外松开必须清除 pressed");
    assert_eq!(
        state.visual(button, true),
        ButtonVisual::Normal,
        "键外松开后视觉必须回到 Normal，不得粘滞在 Pressed"
    );

    // 键内松开同样清除（保留原路径）。
    let mut inside = PointerState::default();
    inside.hover(button, true);
    inside.press(button);
    inside.release(button, false);
    assert_eq!(inside.visual(button, true), ButtonVisual::Hover);
    inside.hover(button, false);
    assert_eq!(inside.visual(button, true), ButtonVisual::Normal);

    // 重复松开幂等（hover 与 up-out 可能同时到达）。
    state.release(button, true);
    assert_eq!(state.visual(button, true), ButtonVisual::Normal);
}

/// D3/D4：平台门控矩阵（macOS 不绘制自有簇；Linux 仅 CSD 绘制与可 Tab 聚焦）。
#[test]
fn platform_chrome_gating() {
    let windows = WindowChromePlan::resolve(ChromePlatform::Windows, false);
    assert!(windows.draw_own_controls);
    assert!(!windows.keyboard_focusable, "Windows 三键不得进入 Tab 序列");
    assert!(
        windows.native_caption_actions,
        "Windows 由系统 caption 执行动作"
    );
    assert!(windows.platform_drag, "Windows 拖拽走 HTCAPTION");

    let macos = WindowChromePlan::resolve(ChromePlatform::Macos, true);
    assert!(!macos.draw_own_controls, "macOS 用系统红绿灯");

    let linux_csd = WindowChromePlan::resolve(ChromePlatform::Unix, true);
    assert!(linux_csd.draw_own_controls);
    assert!(linux_csd.keyboard_focusable);
    assert!(!linux_csd.native_caption_actions);
    assert!(!linux_csd.platform_drag, "Linux CSD 走 start_window_move");

    let linux_ssd = WindowChromePlan::resolve(ChromePlatform::Unix, false);
    assert!(!linux_ssd.draw_own_controls, "Linux Server 装饰用系统键");
}

/// D4：Linux CSD 双击最大化判定（位移 < 3px）。
#[test]
fn click_slop_threshold() {
    assert!(click_is_stationary(0.0, 0.0));
    assert!(click_is_stationary(2.9, -2.9));
    assert!(!click_is_stationary(3.0, 0.0));
    assert!(!click_is_stationary(0.0, 120.0));
}

/// D4：拖拽槽只在非交互空白——它不覆盖左品牌簇、搜索、工具坞与窗口控制簇。
#[test]
fn drag_slots_never_overlap_interactive_regions() {
    for width in [360.0_f32, 400.0, 640.0, 800.0, 1024.0, 1280.0, 1920.0] {
        let layout = TitlebarLayout::for_width(width);
        let left_slot = [layout.left_width, layout.left_width + layout.left_gap];
        let right_slot = [
            layout.right_cluster_left() - layout.right_gap,
            layout.right_cluster_left(),
        ];
        let search = [
            layout.search_left(),
            layout.search_left() + layout.search_width,
        ];

        // 左槽严格位于左簇右缘与搜索左缘之间。
        assert!(
            left_slot[0] + 1e-3 >= layout.left_width,
            "{width} 左槽压到品牌簇"
        );
        assert!(left_slot[1] - 1e-3 <= search[0], "{width} 左槽压到搜索");
        // 右槽严格位于搜索右缘与右簇左缘之间。
        assert!(right_slot[0] + 1e-3 >= search[1], "{width} 右槽压到搜索");
        assert!(
            right_slot[1] - 1e-3 <= layout.right_cluster_left(),
            "{width} 右槽越界"
        );
        // 工具坞与控制簇之间的 8px 槽不计入任何可交互矩形。
        assert_eq!(DOCK_TO_CONTROLS_GAP_PX, 8.0);
        assert!(
            layout.dock_width + DOCK_TO_CONTROLS_GAP_PX + 1.0 + layout.window_controls_width
                == layout.right_width,
            "{width} 右簇组成不符 R = D + 8 + 1 + 138"
        );
    }
}
