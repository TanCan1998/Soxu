//! Wave U5 最终矩阵验收：四视口 × 四材质 × 双主题 × 双动效的几何落位、
//! 空闲零重绘、`Entity::cached` 局部隔离与基础键盘/焦点守卫回归。

use std::time::Duration;

use super::*;
use crate::layout::WorkbenchGeometry;
use gpui::{Bounds, Pixels, TestAppContext, VisualTestContext, point, px, size};
use soxu_protocol::{
    SoxuPreferences, SurfaceMaterial as ProtocolSurfaceMaterial, ThemeMode as ProtocolThemeMode,
};
use soxu_ui::SurfaceMaterial;

const VIEWPORTS: [(f32, f32); 4] = [
    (1280.0, 720.0),
    (1120.0, 720.0),
    (800.0, 600.0),
    (800.0, 480.0),
];
const MATERIALS: [ProtocolSurfaceMaterial; 4] = [
    ProtocolSurfaceMaterial::Solid,
    ProtocolSurfaceMaterial::Mica,
    ProtocolSurfaceMaterial::MicaAlt,
    ProtocolSurfaceMaterial::Acrylic,
];
const THEMES: [ProtocolThemeMode; 2] = [ProtocolThemeMode::Dark, ProtocolThemeMode::Light];
const MOTIONS: [bool; 2] = [false, true];

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
}

fn matrix_preferences(
    theme: ProtocolThemeMode,
    material: ProtocolSurfaceMaterial,
    reduce_motion: bool,
) -> SoxuPreferences {
    SoxuPreferences {
        theme_mode: theme,
        surface_material: material,
        reduce_motion,
        left_sidebar_width: 260,
        right_inspector_width: 380,
        ..SoxuPreferences::default()
    }
}

fn apply_preferences(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
    preferences: SoxuPreferences,
) {
    window
        .update(cx, |shell, window, cx| {
            shell.sync_preferences(preferences, window, cx);
        })
        .expect("测试工作台窗口应保持可更新");
}

/// 排空首帧/布局回填/主题图标旋变等有限收尾回调；超过预算视为仍有未收敛的持续帧请求。
fn settle(visual: &mut VisualTestContext, cx: &mut TestAppContext) -> usize {
    visual.run_until_parked();
    // 主题/材质切换可能触发一次 280ms 图标旋变等时钟驱动动效，推进虚拟时钟后应收敛。
    cx.executor().advance_clock(Duration::from_millis(600));
    for attempt in 0..16 {
        visual.run_until_parked();
        if visual.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            visual.run_until_parked();
            return attempt;
        }
    }
    panic!("有限收尾帧未在 16 帧内收敛");
}

fn advance_clock(visual: &mut VisualTestContext, cx: &mut TestAppContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    visual.run_until_parked();
}

fn viewport_bounds(width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(0.0), px(0.0)), size(px(width), px(height)))
}

fn assert_within(outer: Bounds<Pixels>, inner: Bounds<Pixels>, label: &str) {
    let eps = 0.5;
    assert!(
        inner.size.width.as_f32() > 0.0 && inner.size.height.as_f32() > 0.0,
        "{label} 尺寸必须为正：{inner:?}"
    );
    assert!(
        inner.left().as_f32() >= outer.left().as_f32() - eps
            && inner.top().as_f32() >= outer.top().as_f32() - eps
            && inner.right().as_f32() <= outer.right().as_f32() + eps
            && inner.bottom().as_f32() <= outer.bottom().as_f32() + eps,
        "{label} 越出窗口边界：inner={inner:?} outer={outer:?}"
    );
}

fn overlaps(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let eps = 0.5;
    a.left().as_f32() < b.right().as_f32() - eps
        && b.left().as_f32() < a.right().as_f32() - eps
        && a.top().as_f32() < b.bottom().as_f32() - eps
        && b.top().as_f32() < a.bottom().as_f32() - eps
}

fn assert_close(actual: Pixels, expected: f32, label: &str) {
    assert!(
        (actual.as_f32() - expected).abs() <= 0.5,
        "{label}：actual={} expected={expected}",
        actual.as_f32()
    );
}

fn assert_geometry(
    visual: &mut VisualTestContext,
    width: f32,
    height: f32,
    material: ProtocolSurfaceMaterial,
) {
    let geometry = WorkbenchGeometry::for_logical_size(width, height);
    assert!(
        geometry.vertical_stack_matches_viewport(),
        "{width}x{height} 三段高度必须等于逻辑视口"
    );
    let viewport = viewport_bounds(width, height);
    let titlebar = crate::tokens::sizing::TITLEBAR_HEIGHT_PX;
    let statusbar = crate::tokens::sizing::STATUSBAR_HEIGHT_PX;
    let body_bottom = height - statusbar;
    let ui_material = crate::preferences::ui_material(material);
    let framed = ui_material != SurfaceMaterial::Solid;
    let gap = if framed {
        if width < crate::tokens::layout::BREAKPOINT_REGULAR_PX {
            crate::tokens::material::PAPER_GAP_NARROW_PX
        } else {
            crate::tokens::material::PAPER_GAP_PX
        }
    } else {
        0.0
    };
    let border = if framed { 1.0 } else { 0.0 };
    let label = format!("{width}x{height} {material:?}");

    // Titlebar：核心控件完整落在 48px 顶梁内且不越界。
    let sidebar_toggle = visual
        .debug_bounds("titlebar-sidebar-toggle")
        .unwrap_or_else(|| panic!("{label}: 标题栏左开关缺失"));
    let search_slot = visual
        .debug_bounds("titlebar-search-slot")
        .unwrap_or_else(|| panic!("{label}: 标题栏搜索槽缺失"));
    let tools = visual
        .debug_bounds("titlebar-tools")
        .unwrap_or_else(|| panic!("{label}: 标题栏工具坞缺失"));
    for (name, bounds) in [
        ("titlebar-sidebar-toggle", sidebar_toggle),
        ("titlebar-search-slot", search_slot),
        ("titlebar-tools", tools),
    ] {
        assert_within(viewport, bounds, &format!("{label} {name}"));
        assert!(
            bounds.top().as_f32() >= -0.5 && bounds.bottom().as_f32() <= titlebar + 0.5,
            "{label} {name} 必须完整落在 Titlebar 内：{bounds:?}"
        );
    }
    assert!(
        !overlaps(sidebar_toggle, search_slot) && !overlaps(search_slot, tools),
        "{label} Titlebar 三区不得重叠：toggle={sidebar_toggle:?} search={search_slot:?} tools={tools:?}"
    );
    // 品牌名「Soxu」在 ≥640px 档必须单行显示（17px × 1.4 行高约 23.8px），
    // 不得因预留宽度不足折成两行（折行高度约 47.6px）。
    if let Some(brand) = visual.debug_bounds("titlebar-brand") {
        assert!(
            brand.size.height.as_f32() <= 26.0,
            "{label} 品牌名必须单行显示，当前高度 {}",
            brand.size.height.as_f32()
        );
        assert!(
            brand.right().as_f32() <= search_slot.left().as_f32() + 0.5,
            "{label} 品牌名不得侵入搜索槽：brand={brand:?} search={search_slot:?}"
        );
    }

    // Statusbar：刷新、设备与路由入口完整落在 30px 底梁内且互不重叠。
    let refresh = visual
        .debug_bounds("statusbar-refresh")
        .unwrap_or_else(|| panic!("{label}: 状态栏刷新入口缺失"));
    let devices = visual
        .debug_bounds("statusbar-devices")
        .unwrap_or_else(|| panic!("{label}: 状态栏设备入口缺失"));
    let route = visual
        .debug_bounds("statusbar-route")
        .unwrap_or_else(|| panic!("{label}: 状态栏路由入口缺失"));
    for (name, bounds) in [
        ("statusbar-refresh", refresh),
        ("statusbar-devices", devices),
        ("statusbar-route", route),
    ] {
        assert_within(viewport, bounds, &format!("{label} {name}"));
        assert!(
            bounds.top().as_f32() >= body_bottom - 0.5 && bounds.bottom().as_f32() <= height + 0.5,
            "{label} {name} 必须完整落在 Statusbar 内：{bounds:?} top={body_bottom}"
        );
    }
    assert!(
        !overlaps(refresh, devices) && !overlaps(devices, route) && !overlaps(refresh, route),
        "{label} Statusbar 入口不得重叠"
    );

    // 中栏画布与纸面浮岛几何。
    let canvas = visual
        .debug_bounds("workbench-canvas")
        .unwrap_or_else(|| panic!("{label}: 中栏画布缺失"));
    assert_within(viewport, canvas, &format!("{label} workbench-canvas"));
    assert!(
        canvas.top().as_f32() >= titlebar - 0.5 && canvas.bottom().as_f32() <= body_bottom + 0.5,
        "{label} 中栏不得侵入 Titlebar/Statusbar：{canvas:?}"
    );

    let sidebar_docked = geometry.sidebar_width > 0.0;
    let inspector_docked = geometry.inspector_width > 0.0;
    if sidebar_docked {
        let sidebar = visual
            .debug_bounds("sidebar-view")
            .unwrap_or_else(|| panic!("{label}: 并排左栏缺失"));
        assert_within(viewport, sidebar, &format!("{label} sidebar-view"));
        assert_close(sidebar.left(), 0.0, &format!("{label} 左栏左缘"));
        assert_close(sidebar.top(), titlebar, &format!("{label} 左栏上缘"));
        assert_close(sidebar.bottom(), body_bottom, &format!("{label} 左栏下缘"));
        assert_close(
            sidebar.size.width,
            geometry.sidebar_width,
            &format!("{label} 左栏宽度"),
        );
        assert!(
            !overlaps(sidebar, canvas),
            "{label} 并排左栏不得与中栏重叠：sidebar={sidebar:?} canvas={canvas:?}"
        );
    } else {
        assert!(
            visual.debug_bounds("sidebar-view").is_none(),
            "{label}: 未并排时不得残留固定左栏"
        );
    }

    let expected_canvas_left = if sidebar_docked {
        geometry.sidebar_width + gap + border
    } else {
        gap + border
    };
    let expected_canvas_top = titlebar + gap + border;
    let expected_canvas_bottom = body_bottom - gap - border;
    assert_close(
        canvas.left(),
        expected_canvas_left,
        &format!("{label} 中栏左缘（gap={gap}）"),
    );
    assert_close(
        canvas.top(),
        expected_canvas_top,
        &format!("{label} 中栏上缘（gap={gap}）"),
    );
    assert_close(
        canvas.bottom(),
        expected_canvas_bottom,
        &format!("{label} 中栏下缘（gap={gap}）"),
    );
    if framed {
        let paper = visual
            .debug_bounds("paper-canvas")
            .unwrap_or_else(|| panic!("{label}: 毛玻璃中栏必须存在纸面浮岛"));
        assert_within(viewport, paper, &format!("{label} paper-canvas"));
        assert_close(paper.top(), titlebar, &format!("{label} paper-canvas 上缘"));
        assert_close(
            paper.bottom(),
            body_bottom,
            &format!("{label} paper-canvas 下缘"),
        );
    } else {
        assert!(
            visual.debug_bounds("paper-canvas").is_none(),
            "{label}: Solid 不得出现纸面浮岛"
        );
    }

    if inspector_docked {
        let right_panel = visual
            .debug_bounds("right-panel")
            .unwrap_or_else(|| panic!("{label}: 并排右栏缺失"));
        assert_within(viewport, right_panel, &format!("{label} right-panel"));
        assert_close(
            right_panel.right(),
            width - gap - border,
            &format!("{label} 右栏右缘"),
        );
        assert_close(
            right_panel.top(),
            titlebar + gap + border,
            &format!("{label} 右栏上缘"),
        );
        assert_close(
            right_panel.bottom(),
            body_bottom - gap - border,
            &format!("{label} 右栏下缘"),
        );
        assert!(
            !overlaps(canvas, right_panel),
            "{label} 并排右栏不得与中栏重叠：canvas={canvas:?} right={right_panel:?}"
        );
        if framed {
            let paper = visual
                .debug_bounds("paper-inspector")
                .unwrap_or_else(|| panic!("{label}: 毛玻璃右栏必须装入纸面浮岛"));
            assert_within(viewport, paper, &format!("{label} paper-inspector"));
            assert_close(
                paper.right(),
                width - gap,
                &format!("{label} 右栏纸面右缘保留 {gap}px 间隙"),
            );
            assert_close(
                paper.top(),
                titlebar + gap,
                &format!("{label} 右栏纸面上缘"),
            );
            assert_close(
                paper.bottom(),
                body_bottom - gap,
                &format!("{label} 右栏纸面下缘"),
            );
            assert!(
                canvas.right().as_f32() + gap + border <= paper.left().as_f32() + 0.5,
                "{label} 中栏与右栏纸面之间必须保留 {gap}px 间隙：canvas={canvas:?} paper={paper:?}"
            );
        } else {
            assert!(
                visual.debug_bounds("paper-inspector").is_none(),
                "{label}: Solid 右栏不得装入纸面容器"
            );
            assert_close(
                canvas.right(),
                right_panel.left().as_f32(),
                &format!("{label} Solid 中栏紧贴右栏"),
            );
        }
    } else {
        assert!(
            visual.debug_bounds("right-panel").is_none(),
            "{label}: 未并排时不得残留固定右栏"
        );
        assert!(
            visual.debug_bounds("paper-inspector").is_none(),
            "{label}: 未并排时不得残留右栏纸面"
        );
    }

    // 主壳层无重叠保证：中栏不得覆盖 Titlebar/Statusbar 区域元素。
    assert!(
        !overlaps(canvas, sidebar_toggle)
            && !overlaps(canvas, search_slot)
            && !overlaps(canvas, tools),
        "{label} 中栏不得覆盖 Titlebar"
    );
    assert!(
        !overlaps(canvas, refresh) && !overlaps(canvas, devices),
        "{label} 中栏不得覆盖 Statusbar"
    );
}

fn open_and_verify_drawers(
    visual: &mut VisualTestContext,
    cx: &mut TestAppContext,
    window: &gpui::WindowHandle<WorkbenchShell>,
    width: f32,
    height: f32,
    label: &str,
) {
    let viewport = viewport_bounds(width, height);
    // 左抽屉：标题栏/快捷键入口切换，完整覆盖视口且面板落在裁切区内。
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ToggleSidebar, window, cx);
        })
        .expect("打开左抽屉");
    advance_clock(visual, cx, 300);
    settle(visual, cx);
    let drawer = visual
        .debug_bounds("left-drawer")
        .unwrap_or_else(|| panic!("{label}: 窄视口左抽屉未落位"));
    assert_within(viewport, drawer, &format!("{label} left-drawer"));
    assert_close(drawer.size.width, width, &format!("{label} 左抽屉宽"));
    assert_close(
        drawer.size.height,
        height - crate::tokens::sizing::STATUSBAR_HEIGHT_PX,
        &format!("{label} 左抽屉高（扣除状态栏）"),
    );
    let clip = visual
        .debug_bounds("left-drawer-clip")
        .unwrap_or_else(|| panic!("{label}: 左抽屉裁切区缺失"));
    assert_within(viewport, clip, &format!("{label} left-drawer-clip"));
    let sidebar = visual
        .debug_bounds("sidebar-view")
        .unwrap_or_else(|| panic!("{label}: 左抽屉内缺侧栏主体"));
    assert_within(clip, sidebar, &format!("{label} drawer sidebar-view"));
    assert!(clip.size.width.as_f32() > 0.0, "{label}: 左抽屉宽度为正");
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ToggleSidebar, window, cx);
        })
        .expect("关闭左抽屉");
    advance_clock(visual, cx, 300);
    settle(visual, cx);
    assert!(
        visual.debug_bounds("left-drawer").is_none(),
        "{label}: 左抽屉关闭后不得残留遮罩"
    );

    // 右抽屉：并排阈值以下由 ToggleInspector 打开，面板严格落在右侧裁切区内。
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ToggleInspector, window, cx);
        })
        .expect("打开右抽屉");
    advance_clock(visual, cx, 300);
    settle(visual, cx);
    let drawer = visual
        .debug_bounds("right-drawer")
        .unwrap_or_else(|| panic!("{label}: 窄视口右抽屉未落位"));
    assert_within(viewport, drawer, &format!("{label} right-drawer"));
    assert_close(drawer.size.width, width, &format!("{label} 右抽屉宽"));
    assert_close(
        drawer.size.height,
        height - crate::tokens::sizing::STATUSBAR_HEIGHT_PX,
        &format!("{label} 右抽屉高（扣除状态栏）"),
    );
    let clip = visual
        .debug_bounds("right-drawer-clip")
        .unwrap_or_else(|| panic!("{label}: 右抽屉裁切区缺失"));
    assert_within(viewport, clip, &format!("{label} right-drawer-clip"));
    assert_close(clip.right(), width, &format!("{label} 右抽屉贴右缘"));
    let right_panel = visual
        .debug_bounds("right-panel")
        .unwrap_or_else(|| panic!("{label}: 右抽屉内缺检视器主体"));
    assert_within(clip, right_panel, &format!("{label} drawer right-panel"));
    assert_close(
        right_panel.top(),
        0.0,
        &format!("{label} 抽屉内右栏顶到视口"),
    );
    assert_close(
        right_panel.bottom(),
        height - crate::tokens::sizing::STATUSBAR_HEIGHT_PX,
        &format!("{label} 抽屉内右栏底到状态栏上沿"),
    );
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer),
                window,
                cx,
            );
        })
        .expect("关闭右抽屉");
    advance_clock(visual, cx, 300);
    settle(visual, cx);
    assert!(
        visual.debug_bounds("right-drawer").is_none(),
        "{label}: 右抽屉关闭后不得残留遮罩"
    );
}

fn assert_idle_zero_redraw(visual: &mut VisualTestContext, label: &str) {
    // 连续多帧零补帧请求：稳态下既无动画回调，也不得有时间驱动重绘。
    for round in 0..4 {
        visual.run_until_parked();
        let pending = visual.update(|window, cx| window.simulate_next_frame(cx));
        assert_eq!(
            pending, 0,
            "{label}: 稳态第 {round} 轮 simulate_next_frame 必须为 0"
        );
        visual.run_until_parked();
    }
}

#[gpui::test]
fn matrix_geometry_all_viewports_materials_themes_and_motion(cx: &mut TestAppContext) {
    init(cx);
    for (width, height) in VIEWPORTS {
        let window = cx.open_window(size(px(width), px(height)), WorkbenchShell::new);
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        let mut drawer_checked = false;
        for material in MATERIALS {
            for theme in THEMES {
                for reduce_motion in MOTIONS {
                    let label = format!(
                        "{width}x{height} {material:?} {theme:?} reduce_motion={reduce_motion}"
                    );
                    apply_preferences(
                        &window,
                        cx,
                        matrix_preferences(theme, material, reduce_motion),
                    );
                    settle(visual, cx);
                    let (active_material, active_dark) = window
                        .update(cx, |_, _, cx| {
                            let state = crate::theme::theme_state::current(cx);
                            (state.material, state.is_dark())
                        })
                        .expect("读取当前主题状态");
                    assert_eq!(
                        active_material,
                        crate::preferences::ui_material(material),
                        "{label}: 材质热切换未生效"
                    );
                    assert_eq!(
                        active_dark,
                        theme == ProtocolThemeMode::Dark,
                        "{label}: 主题模式未生效"
                    );
                    assert_geometry(visual, width, height, material);
                    let geometry = WorkbenchGeometry::for_logical_size(width, height);
                    if geometry.sidebar_width == 0.0 && geometry.inspector_width == 0.0 {
                        // 800 宽视口：每种材质/主题/动效组合都完整验证抽屉落位。
                        open_and_verify_drawers(visual, cx, &window, width, height, &label);
                        drawer_checked = true;
                    }
                }
            }
        }
        let geometry = WorkbenchGeometry::for_logical_size(width, height);
        if geometry.sidebar_width > 0.0 || geometry.inspector_width > 0.0 {
            assert!(
                visual.debug_bounds("left-drawer").is_none()
                    && visual.debug_bounds("right-drawer").is_none(),
                "{width}x{height}: 并排视口不得挂载抽屉遮罩"
            );
        } else {
            assert!(drawer_checked);
        }
    }
}

#[gpui::test]
fn matrix_idle_zero_redraw_all_viewports_materials_themes_and_motion(cx: &mut TestAppContext) {
    init(cx);
    for (width, height) in VIEWPORTS {
        let window = cx.open_window(size(px(width), px(height)), WorkbenchShell::new);
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        window
            .update(cx, |_, window, _| window.activate_window())
            .expect("测试窗口可激活");
        for material in MATERIALS {
            for theme in THEMES {
                for reduce_motion in MOTIONS {
                    let label = format!(
                        "{width}x{height} {material:?} {theme:?} reduce_motion={reduce_motion}"
                    );
                    apply_preferences(
                        &window,
                        cx,
                        matrix_preferences(theme, material, reduce_motion),
                    );
                    settle(visual, cx);
                    let entities = window
                        .update(cx, |shell, _, cx| {
                            [
                                cx.entity_id(),
                                shell.titlebar.entity_id(),
                                shell.sidebar.entity_id(),
                                shell.statusbar.entity_id(),
                                shell.timeline.entity_id(),
                                shell.composer.entity_id(),
                                shell.right_panel.entity_id(),
                            ]
                        })
                        .expect("工作台实体");
                    let baseline = entities.map(soxu_ui::redraw::renders);
                    assert!(
                        baseline[0] > 0 && baseline[1] > 0 && baseline[3] > 0,
                        "{label}: 首帧核心视图必须真实渲染"
                    );
                    assert_idle_zero_redraw(visual, &label);
                    assert_eq!(
                        entities.map(soxu_ui::redraw::renders),
                        baseline,
                        "{label}: 空闲多帧内不得触发任何视图重绘"
                    );
                }
            }
        }
    }
}

#[gpui::test]
fn matrix_cached_isolation_all_viewports_materials_themes_and_motion(cx: &mut TestAppContext) {
    init(cx);
    for (width, height) in VIEWPORTS {
        let window = cx.open_window(size(px(width), px(height)), WorkbenchShell::new);
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        for material in MATERIALS {
            for theme in THEMES {
                for reduce_motion in MOTIONS {
                    let label = format!(
                        "{width}x{height} {material:?} {theme:?} reduce_motion={reduce_motion}"
                    );
                    apply_preferences(
                        &window,
                        cx,
                        matrix_preferences(theme, material, reduce_motion),
                    );
                    settle(visual, cx);
                    let (siblings, composer) = window
                        .update(cx, |shell, window, cx| {
                            shell
                                .composer
                                .update(cx, |composer, cx| composer.focus_editor(window, cx));
                            (
                                [
                                    shell.titlebar.entity_id(),
                                    shell.sidebar.entity_id(),
                                    shell.statusbar.entity_id(),
                                    shell.timeline.entity_id(),
                                    shell.right_panel.entity_id(),
                                ],
                                shell.composer.entity_id(),
                            )
                        })
                        .expect("完整工作台已挂载");
                    // GPUI 切入键盘输入模式时全窗刷新一次以更新焦点环，先稳定该帧。
                    visual.simulate_keystrokes("end");
                    settle(visual, cx);
                    let baseline = siblings.map(soxu_ui::redraw::renders);
                    let composer_before = soxu_ui::redraw::renders(composer);
                    assert!(
                        baseline[0] > 0 && baseline[2] > 0,
                        "{label}: 标题栏与状态栏必须真实渲染"
                    );
                    assert_eq!(
                        baseline[1] > 0,
                        width >= 900.0,
                        "{label}: 左栏仅在并排宽度挂载渲染"
                    );
                    assert_eq!(
                        baseline[4] > 0,
                        width >= 1120.0,
                        "{label}: 右栏仅在并排宽度挂载渲染"
                    );
                    assert!(composer_before > 0);

                    visual.simulate_input("轮");
                    visual.run_until_parked();
                    assert_eq!(
                        siblings.map(soxu_ui::redraw::renders),
                        baseline,
                        "{label}: 输入舱局部编辑不得连带静态兄弟视图重绘"
                    );
                    assert!(
                        soxu_ui::redraw::renders(composer) > composer_before,
                        "{label}: 输入舱自身必须真实重绘"
                    );
                    window
                        .update(visual, |shell, _, cx| {
                            assert!(
                                shell.composer.read(cx).draft_text(cx).contains('轮'),
                                "{label}: 输入内容应进入真实草稿"
                            );
                        })
                        .expect("输入舱可读");
                    // 清理草稿，避免下一组合累积文本影响断言。
                    window
                        .update(cx, |shell, window, cx| {
                            let editor = shell.composer.read(cx).editor_entity();
                            editor.update(cx, |editor, cx| editor.clear(window, cx));
                        })
                        .expect("清理草稿");
                    settle(visual, cx);
                }
            }
        }
    }
}

#[gpui::test]
fn matrix_keyboard_tab_wrap_and_focus_guard_all_combinations(cx: &mut TestAppContext) {
    init(cx);
    for (width, height) in VIEWPORTS {
        let window = cx.open_window(size(px(width), px(height)), WorkbenchShell::new);
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        let is_mac = cx.update(|cx| cx.platform_info().is_mac());
        let quick_search = if is_mac { "cmd-k" } else { "ctrl-k" };
        for material in MATERIALS {
            for theme in THEMES {
                for reduce_motion in MOTIONS {
                    let label = format!(
                        "{width}x{height} {material:?} {theme:?} reduce_motion={reduce_motion}"
                    );
                    apply_preferences(
                        &window,
                        cx,
                        matrix_preferences(theme, material, reduce_motion),
                    );
                    settle(visual, cx);

                    // 基础 Tab 环绕：至少经过多个可交互控件并回到首个停靠点。
                    visual.simulate_keystrokes("tab");
                    visual.run_until_parked();
                    let first = visual.update(|window, cx| window.focused(cx));
                    assert!(first.is_some(), "{label}: Tab 后必须存在焦点");
                    let mut steps = 0;
                    loop {
                        visual.simulate_keystrokes("tab");
                        visual.run_until_parked();
                        steps += 1;
                        let current = visual.update(|window, cx| window.focused(cx));
                        if current == first {
                            break;
                        }
                        assert!(steps < 120, "{label}: Tab 焦点环必须在 120 步内闭环");
                    }
                    assert!(steps >= 2, "{label}: Tab 必须经过至少两个控件");

                    // 全局快捷键：Ctrl/Cmd+K 打开搜索，Esc 关闭并归还焦点。
                    let before = visual.update(|window, cx| window.focused(cx));
                    visual.simulate_keystrokes(quick_search);
                    visual.run_until_parked();
                    for _ in 0..3 {
                        visual.update(|window, cx| {
                            window.simulate_next_frame(cx);
                        });
                        visual.run_until_parked();
                    }
                    window
                        .update(visual, |shell, window, cx| {
                            assert!(
                                shell.state.overlay.palette().is_open(),
                                "{label}: {quick_search} 必须打开命令面板"
                            );
                            assert!(
                                shell
                                    .search_field
                                    .read(cx)
                                    .focus_handle(cx)
                                    .is_focused(window),
                                "{label}: 命令面板打开后搜索框必须持焦"
                            );
                        })
                        .expect("读取命令面板状态");
                    visual.simulate_keystrokes("escape");
                    visual.run_until_parked();
                    for _ in 0..3 {
                        visual.update(|window, cx| {
                            window.simulate_next_frame(cx);
                        });
                        visual.run_until_parked();
                    }
                    window
                        .update(visual, |shell, window, _| {
                            assert!(
                                !shell.state.overlay.palette().is_open(),
                                "{label}: Esc 必须关闭命令面板"
                            );
                            assert!(
                                !shell.state.overlay.modal_open()
                                    || !shell.state.overlay.settings().is_open(),
                                "{label}: Esc 不得误开设置模态"
                            );
                            if let Some(previous) = &before {
                                assert!(
                                    previous.is_focused(window),
                                    "{label}: 命令面板关闭后焦点必须归还触发源"
                                );
                            }
                        })
                        .expect("读取关闭后焦点");

                    // 焦点守卫：设置模态内 Tab 不逃逸，Esc 关闭并还焦标题栏设置入口。
                    window
                        .update(cx, |shell, window, cx| {
                            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
                        })
                        .expect("打开设置模态");
                    settle(visual, cx);
                    for _ in 0..4 {
                        visual.simulate_keystrokes("tab");
                        visual.run_until_parked();
                        assert!(
                            visual.debug_bounds("focused-dialog").is_some(),
                            "{label}: 设置模态内 Tab 不得逃逸"
                        );
                    }
                    visual.simulate_keystrokes("escape");
                    visual.run_until_parked();
                    settle(visual, cx);
                    window
                        .update(visual, |shell, window, _| {
                            assert!(
                                !shell.state.overlay.settings().is_open(),
                                "{label}: Esc 必须关闭设置模态"
                            );
                            assert!(
                                shell.focus_handles.settings.is_focused(window),
                                "{label}: 设置关闭后焦点必须归还标题栏设置入口"
                            );
                        })
                        .expect("设置关闭后焦点");
                    if width < 900.0 {
                        // 窄视口左抽屉：焦点锁在抽屉内，Esc 关闭还焦左栏开关。
                        window
                            .update(cx, |shell, window, cx| {
                                shell.dispatch_workbench(
                                    WorkbenchAction::ToggleDrawer(OverlayKind::LeftDrawer),
                                    window,
                                    cx,
                                );
                            })
                            .expect("打开左抽屉");
                        advance_clock(visual, cx, 300);
                        settle(visual, cx);
                        for _ in 0..4 {
                            visual.simulate_keystrokes("tab");
                            visual.run_until_parked();
                            window
                                .update(visual, |shell, window, cx| {
                                    assert!(
                                        shell.left_drawer_focus.contains_focused(window, cx),
                                        "{label}: 左抽屉打开后 Tab 焦点必须锁在抽屉内"
                                    );
                                })
                                .expect("核查左抽屉焦点守卫");
                            let focused = visual
                                .debug_bounds("focused-control")
                                .or_else(|| visual.debug_bounds("left-drawer-clip"));
                            let drawer = visual
                                .debug_bounds("left-drawer-clip")
                                .unwrap_or_else(|| panic!("{label}: 左抽屉缺失"));
                            if let Some(bounds) = focused {
                                assert_within(drawer, bounds, &format!("{label} 左抽屉焦点"));
                            }
                        }
                        visual.simulate_keystrokes("escape");
                        visual.run_until_parked();
                        advance_clock(visual, cx, 300);
                        settle(visual, cx);
                        assert!(
                            visual.debug_bounds("left-drawer").is_none(),
                            "{label}: Esc 必须关闭左抽屉"
                        );
                        window
                            .update(visual, |shell, window, _| {
                                assert!(
                                    shell.focus_handles.sidebar.is_focused(window),
                                    "{label}: 左抽屉关闭后焦点必须归还左栏开关"
                                );
                            })
                            .expect("左抽屉关闭还焦");
                    }
                }
            }
        }
    }
}

#[gpui::test]
fn framed_paper_gap_narrows_to_2px_below_640_across_materials_and_themes(cx: &mut TestAppContext) {
    init(cx);
    let width = 600.0;
    let height = 600.0;
    let window = cx.open_window(size(px(width), px(height)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let narrow_gap = crate::tokens::material::PAPER_GAP_NARROW_PX;
    let border = 1.0;
    let titlebar = crate::tokens::sizing::TITLEBAR_HEIGHT_PX;
    let body_bottom = height - crate::tokens::sizing::STATUSBAR_HEIGHT_PX;
    for material in MATERIALS {
        if material == ProtocolSurfaceMaterial::Solid {
            continue;
        }
        for theme in THEMES {
            let label = format!("600x600 {material:?} {theme:?}");
            apply_preferences(&window, cx, matrix_preferences(theme, material, true));
            settle(visual, cx);
            let canvas = visual
                .debug_bounds("workbench-canvas")
                .unwrap_or_else(|| panic!("{label}: 窄视口中栏缺失"));
            assert_close(
                canvas.left(),
                narrow_gap + border,
                &format!("{label} 窄视口左间隙收敛 2px"),
            );
            assert_close(
                canvas.top(),
                titlebar + narrow_gap + border,
                &format!("{label} 窄视口上间隙收敛 2px"),
            );
            assert_close(
                canvas.bottom(),
                body_bottom - narrow_gap - border,
                &format!("{label} 窄视口下间隙收敛 2px"),
            );
            let paper = visual
                .debug_bounds("paper-canvas")
                .unwrap_or_else(|| panic!("{label}: 窄视口纸面浮岛缺失"));
            assert_close(
                paper.size.width,
                width,
                &format!("{label} 纸面浮岛铺满窗口"),
            );
        }
    }
}
#[gpui::test]
fn running_sidebar_state_does_not_repaint_static_siblings_or_request_frames(
    cx: &mut TestAppContext,
) {
    use crate::ui::tabs::TabStatus;
    use crate::ui::tree::{SidebarRow, SidebarRowKind};

    init(cx);
    for (width, height) in [(1280.0, 720.0), (1120.0, 720.0)] {
        let window = cx.open_window(size(px(width), px(height)), WorkbenchShell::new);
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        window
            .update(cx, |_, window, _| window.activate_window())
            .expect("测试窗口可激活");
        for material in MATERIALS {
            for theme in THEMES {
                for reduce_motion in MOTIONS {
                    let label = format!(
                        "{width}x{height} {material:?} {theme:?} reduce_motion={reduce_motion}"
                    );
                    apply_preferences(
                        &window,
                        cx,
                        matrix_preferences(theme, material, reduce_motion),
                    );
                    settle(visual, cx);
                    let (siblings, sidebar) = window
                        .update(cx, |shell, _, _| {
                            (
                                [
                                    shell.titlebar.entity_id(),
                                    shell.statusbar.entity_id(),
                                    shell.timeline.entity_id(),
                                    shell.right_panel.entity_id(),
                                    shell.composer.entity_id(),
                                ],
                                shell.sidebar.entity_id(),
                            )
                        })
                        .expect("工作台实体");
                    let before = siblings.map(soxu_ui::redraw::renders);
                    let sidebar_before = soxu_ui::redraw::renders(sidebar);
                    let running = SidebarRow {
                        kind: SidebarRowKind::QuickChat {
                            chat_id: format!(
                                "u5-running-{width}-{material:?}-{theme:?}-{reduce_motion}"
                            ),
                        },
                        label: "运行中".into(),
                        subtitle: None,
                        intent: None,
                        status: TabStatus::Running,
                        depth: 1,
                        expandable: false,
                        expanded: false,
                        badge: None,
                        active: true,
                        archived: false,
                        needs_recovery: false,
                        recovery_reason: None,
                    };
                    window
                        .update(cx, |shell, _, cx| {
                            shell.sidebar_rows = vec![running];
                            shell.sync_chrome(cx);
                        })
                        .expect("注入运行态侧栏行");
                    settle(visual, cx);
                    assert!(
                        soxu_ui::redraw::renders(sidebar) > sidebar_before,
                        "{label}: 运行态侧栏自身必须重绘"
                    );
                    assert_eq!(
                        siblings.map(soxu_ui::redraw::renders),
                        before,
                        "{label}: 运行态局部更新不得击穿静态兄弟缓存"
                    );
                    assert!(
                        visual.debug_bounds("pulse-animated").is_none(),
                        "{label}: 运行态不得挂载持续脉冲动画"
                    );
                    assert_idle_zero_redraw(visual, &label);
                }
            }
        }
    }
}
