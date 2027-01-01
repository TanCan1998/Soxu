//! Wave U2 毛玻璃材质与 Framed Paper 纸面浮岛验收：
//! Solid 零间隙不变、Mica Alt 纸面间隙、热切换平滑过渡与设置卡片持久化。

use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use soxu_ui::SurfaceMaterial;

fn init_with_material(cx: &mut TestAppContext, material: SurfaceMaterial) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.update_global::<soxu_ui::ThemeState, _>(|state, _| state.set_material(material));
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
}

#[gpui::test]
fn solid_material_keeps_full_bleed_layout_without_paper_islands(cx: &mut TestAppContext) {
    init_with_material(cx, SurfaceMaterial::Solid);
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();

    assert!(
        visual.debug_bounds("paper-canvas").is_none(),
        "Solid 不得出现纸面浮岛"
    );
    assert!(
        visual.debug_bounds("paper-inspector").is_none(),
        "Solid 右栏不得装入纸面容器"
    );
    let sidebar = visual.debug_bounds("sidebar-view").expect("左栏");
    let canvas = visual.debug_bounds("workbench-canvas").expect("中栏画布");
    assert_eq!(canvas.origin.x, sidebar.right(), "Solid 中栏紧贴左栏右侧");
    assert_eq!(
        canvas.origin.y,
        px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX),
        "Solid 中栏紧贴标题栏下方"
    );
    assert_eq!(
        canvas.bottom(),
        px(720.0 - crate::tokens::sizing::STATUSBAR_HEIGHT_PX),
        "Solid 中栏下沿抵达状态栏"
    );
}

#[gpui::test]
fn mica_alt_wraps_canvas_and_inspector_in_paper_islands_with_gaps(cx: &mut TestAppContext) {
    init_with_material(cx, SurfaceMaterial::MicaAlt);
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();

    let gap = px(crate::tokens::material::PAPER_GAP_PX);
    let border = px(1.0);
    let sidebar = visual.debug_bounds("sidebar-view").expect("左栏玻璃外框");
    let canvas = visual.debug_bounds("workbench-canvas").expect("中栏纸面");
    let inspector = visual
        .debug_bounds("paper-inspector")
        .expect("并排右栏纸面容器");
    assert!(
        visual.debug_bounds("paper-canvas").is_some(),
        "Mica Alt 中栏必须装入纸面浮岛"
    );
    assert_eq!(
        canvas.origin.x,
        sidebar.right() + gap + border,
        "中栏纸面与左栏外框保留 6px 呼吸间隙（外加 1px 高光描边）"
    );
    assert_eq!(
        canvas.origin.y,
        px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX) + gap + border,
        "中栏纸面上沿与标题栏保留 6px 间隙"
    );
    let statusbar_top = px(720.0 - crate::tokens::sizing::STATUSBAR_HEIGHT_PX);
    assert_eq!(canvas.bottom(), statusbar_top - gap - border);
    assert_eq!(
        canvas.right() + gap + border,
        inspector.origin.x,
        "中栏与右栏纸面之间保留 6px 间隙"
    );
    assert_eq!(
        inspector.origin.y,
        px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX) + gap
    );
    assert_eq!(inspector.bottom(), statusbar_top - gap);
    assert_eq!(
        inspector.right(),
        px(1280.0 - crate::tokens::material::PAPER_GAP_PX),
        "右栏纸面距窗口右缘保留 6px 间隙"
    );
    assert_eq!(
        inspector.size.width,
        px(crate::tokens::layout::INSPECTOR_DEFAULT_PX - crate::tokens::material::PAPER_GAP_PX)
    );

    // P1-1 几何回归：右栏右缘操作控件必须严格落在纸面浮岛内边缘之内，不得被裁切。
    let right_panel = visual.debug_bounds("right-panel").expect("右栏内容根");
    assert_eq!(
        right_panel.size.width,
        inspector.size.width - border * 2.0,
        "右栏同步宽度必须扣除纸面左右双边 1px 描边：panel={right_panel:?} inspector={inspector:?}"
    );
    let full_width = visual
        .debug_bounds("review-full-width")
        .expect("右栏右缘全宽切换键");
    assert!(
        right_panel.right() <= inspector.right() - border,
        "右栏根右边界 {} 不得越过纸面内边缘 {}",
        right_panel.right(),
        inspector.right() - border
    );
    assert!(
        full_width.right() <= inspector.right() - border,
        "全宽切换键右边界 {} 必须严格落在纸面内边缘 {} 之内",
        full_width.right(),
        inspector.right() - border
    );

    // 窄视口 < 640px：呼吸间隙收敛到 2px 防挤压。
    visual.simulate_resize(size(px(600.0), px(600.0)));
    visual.run_until_parked();
    let narrow_gap = px(crate::tokens::material::PAPER_GAP_NARROW_PX);
    let canvas = visual
        .debug_bounds("workbench-canvas")
        .expect("窄视口中栏纸面");
    assert_eq!(
        canvas.origin.x,
        px(crate::tokens::material::PAPER_GAP_NARROW_PX) + border,
        "窄视口间隙收敛到 2px"
    );
    assert_eq!(
        canvas.origin.y,
        px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX) + narrow_gap + border
    );
    assert_eq!(
        canvas.right(),
        px(600.0 - crate::tokens::material::PAPER_GAP_NARROW_PX) - border
    );
}

#[gpui::test]
fn material_hot_switch_lerps_palette_and_keeps_custom_accent(cx: &mut TestAppContext) {
    use soxu_protocol::{AccentPresetId, SoxuPreferences};
    use soxu_ui::theme::palette::AccentPreset;

    init_with_material(cx, SurfaceMaterial::Solid);
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let initial = SoxuPreferences {
        surface_material: soxu_protocol::SurfaceMaterial::Solid,
        accent_preset: AccentPresetId::Ocean,
        ..SoxuPreferences::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.sync_preferences(initial, window, cx);
            assert_eq!(theme_state::current(cx).material, SurfaceMaterial::Solid);
            let before = theme_state::current(cx).palette();
            let ocean_dark = AccentPreset::Ocean.dark();

            shell.dispatch_workbench(
                WorkbenchAction::SetSurfaceMaterial(SurfaceMaterial::MicaAlt),
                window,
                cx,
            );
            assert_eq!(theme_state::current(cx).material, SurfaceMaterial::MicaAlt);
            let transition = shell
                .theme_transition
                .as_ref()
                .expect("材质切换应启动平滑过渡");
            assert_eq!(transition.from, before);
            let target = transition.to;
            assert_eq!(
                target.semantic_accent, ocean_dark,
                "过渡目标不得丢失自定义强调色"
            );
            assert!(target.surface_canvas.a < 1.0, "目标色板应为毛玻璃半透明");
            assert_eq!(
                theme_state::current(cx).palette(),
                before,
                "第一帧仍显示旧色板，不得首帧瞬断"
            );

            let end = transition.started
                + std::time::Duration::from_millis(crate::ui::easing::THEME_MS + 1);
            shell.advance_theme_frame(end, cx);
            assert!(shell.theme_transition.is_none(), "到点后过渡收敛");
            assert_eq!(theme_state::current(cx).palette(), target);
            assert_eq!(theme_state::current(cx).material, SurfaceMaterial::MicaAlt);
            assert_eq!(
                shell.preferences.current().surface_material,
                soxu_protocol::SurfaceMaterial::MicaAlt
            );

            // 同值重复切换：不重启过渡、不改色板。
            shell.dispatch_workbench(
                WorkbenchAction::SetSurfaceMaterial(SurfaceMaterial::MicaAlt),
                window,
                cx,
            );
            assert!(shell.theme_transition.is_none());
            assert_eq!(theme_state::current(cx).palette(), target);
        })
        .expect("热切换材质");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("paper-canvas").is_some(),
        "切到 Mica Alt 后中栏立即出现纸面浮岛"
    );
}

#[gpui::test]
fn settings_material_cards_select_and_persist_surface_material(cx: &mut TestAppContext) {
    init_with_material(cx, SurfaceMaterial::Solid);
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let defaults = soxu_protocol::SoxuPreferences::default();
    window
        .update(cx, |shell, window, cx| {
            shell.sync_preferences(defaults, window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(
                    crate::settings::SettingsSection::Appearance,
                ),
                window,
                cx,
            );
        })
        .expect("打开设置外观分区");
    visual.run_until_parked();

    assert!(
        visual.debug_bounds("settings-material-cards").is_some(),
        "外观分区展示表面材质卡片行"
    );
    assert!(
        visual
            .debug_bounds("settings-material-card:2:true")
            .is_some(),
        "默认选中云母透叠 (Mica Alt)"
    );
    assert!(
        visual
            .debug_bounds("settings-material-card:3:false")
            .is_some()
    );
    for selector in [
        "settings-material-dot:0",
        "settings-material-dot:1",
        "settings-material-dot:2",
        "settings-material-dot:3",
        "settings-material-desc:0",
        "settings-material-desc:1",
        "settings-material-desc:2",
        "settings-material-desc:3",
    ] {
        assert!(
            visual.debug_bounds(selector).is_some(),
            "{selector} 卡片含双层迷你预览、强调点与材质说明"
        );
    }
    // 说明文案单行回归：默认 12px × 1.5 行高为 18px，不得出现末字孤字折行（高度约 36px）。
    for (index, selector) in [
        "settings-material-desc:0",
        "settings-material-desc:1",
        "settings-material-desc:2",
        "settings-material-desc:3",
    ]
    .into_iter()
    .enumerate()
    {
        let desc = visual.debug_bounds(selector).expect("材质说明存在");
        assert!(
            desc.size.height.as_f32() <= 20.0,
            "材质说明 {index} 必须单行完整显示，当前高度 {}",
            desc.size.height.as_f32()
        );
    }
    // P2-2 布局回归：2×2 等宽网格，同行卡片等高同宽，第二行位于第一行下方。
    let card0 = visual
        .debug_bounds("settings-material-card:0:false")
        .expect("纯色卡片");
    let card1 = visual
        .debug_bounds("settings-material-card:1:false")
        .expect("云母卡片");
    let card2 = visual
        .debug_bounds("settings-material-card:2:true")
        .expect("云母透叠卡片");
    let card3 = visual
        .debug_bounds("settings-material-card:3:false")
        .expect("亚克力卡片");
    assert_eq!(card0.origin.y, card1.origin.y, "第一行两卡同高对齐");
    assert_eq!(card2.origin.y, card3.origin.y, "第二行两卡同高对齐");
    assert!(card2.origin.y > card0.origin.y, "四档卡片按 2×2 换行");
    for (name, bounds) in [
        ("card0", card0),
        ("card1", card1),
        ("card2", card2),
        ("card3", card3),
    ] {
        assert!(
            (bounds.size.width - card0.size.width).abs() < px(1.0),
            "{name} 卡宽必须与首卡等宽：{} vs {}",
            bounds.size.width,
            card0.size.width
        );
        assert!(
            bounds.size.width >= px(150.0),
            "{name} 卡宽不得挤压到标题折行：{}",
            bounds.size.width
        );
    }

    let card = visual
        .debug_bounds("settings-material-card:3:false")
        .expect("亚克力卡片");
    visual.simulate_click(card.center(), Modifiers::none());
    visual.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(
                shell.state.settings().preferences().surface_material,
                soxu_protocol::SurfaceMaterial::Acrylic
            );
            assert_eq!(theme_state::current(cx).material, SurfaceMaterial::Acrylic);
        })
        .expect("点击亚克力卡片实时生效并写入草稿");
    assert!(
        visual
            .debug_bounds("settings-material-card:3:true")
            .is_some(),
        "选中态高亮迁移到亚克力卡片"
    );
    assert!(
        visual
            .debug_bounds("settings-material-card:2:false")
            .is_some()
    );

    // 键盘可达：点击第 0 张卡片取得焦点并切到纯色；Tab 落到第 1 张后 Enter 切回云母。
    let solid_card = visual
        .debug_bounds("settings-material-card:0:false")
        .expect("纯色卡片在亚克力选中时为未选态");
    visual.simulate_click(solid_card.center(), Modifiers::none());
    visual.run_until_parked();
    assert!(
        visual
            .debug_bounds("settings-material-card:0:true")
            .is_some(),
        "点击纯色卡片立即选中"
    );
    visual.simulate_keystrokes("tab");
    visual.run_until_parked();
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(
                shell.state.settings().preferences().surface_material,
                soxu_protocol::SurfaceMaterial::Mica,
                "Tab 后 Enter 必须激活下一档材质"
            );
            assert_eq!(theme_state::current(cx).material, SurfaceMaterial::Mica);
        })
        .expect("键盘切换材质");
    assert!(
        visual
            .debug_bounds("settings-material-card:1:true")
            .is_some(),
        "键盘激活后选中态迁移到云母卡片"
    );
}

/// 抽屉形态（窄窗口浮层）在全部材质与明暗下使用完全不透明的同源表面，
/// 宽屏并排的左栏与右栏纸面浮岛保持既有材质语义不变。
#[test]
fn drawer_panels_use_opaque_surface_across_materials_and_themes() {
    for material in SurfaceMaterial::ALL {
        for dark in [true, false] {
            let base = if dark {
                Palette::dark()
            } else {
                Palette::light()
            };
            let palette = base.with_material(material);
            let left_drawer = crate::shell::chrome::sidebar_surface(palette, true);
            let right_drawer = crate::right_panel::panel_surface(&palette, true);
            assert!(
                (left_drawer.a - 1.0).abs() <= 1.0 / 512.0,
                "{material:?} dark={dark} 左抽屉表面必须完全不透明，实际 alpha={}",
                left_drawer.a
            );
            assert!(
                (right_drawer.a - 1.0).abs() <= 1.0 / 512.0,
                "{material:?} dark={dark} 右抽屉表面必须完全不透明，实际 alpha={}",
                right_drawer.a
            );
            assert_eq!(
                left_drawer, right_drawer,
                "{material:?} dark={dark} 左右抽屉必须使用同源表面，保持一致的明度关系"
            );

            let docked_left = crate::shell::chrome::sidebar_surface(palette, false);
            assert_eq!(
                docked_left, palette.surface_sidebar,
                "{material:?} dark={dark} 并排左栏必须保持原表面"
            );
            let docked_right = crate::right_panel::panel_surface(&palette, false);
            let expected = if material == SurfaceMaterial::Solid {
                palette.surface_sidebar
            } else {
                palette.surface_card
            };
            assert_eq!(
                docked_right, expected,
                "{material:?} dark={dark} 并排右栏必须保持既有表面语义"
            );
        }
    }
}

#[gpui::test]
fn theme_transition_with_custom_hex_accent_lerps_and_interrupts_to_new_target(
    cx: &mut TestAppContext,
) {
    use crate::theme::theme_state::ThemeMode;
    use soxu_protocol::{AccentPresetId, SoxuPreferences};

    init_with_material(cx, SurfaceMaterial::Solid);
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    window
        .update(cx, |shell, window, cx| {
            let custom = SoxuPreferences {
                theme_mode: soxu_protocol::ThemeMode::Dark,
                accent_preset: AccentPresetId::Custom,
                custom_accent_hex: "#123456".to_owned(),
                surface_material: soxu_protocol::SurfaceMaterial::Solid,
                ..SoxuPreferences::default()
            };
            shell.sync_preferences(custom, window, cx);
            let dark_custom = theme_state::current(cx).palette();
            assert_ne!(
                dark_custom.semantic_accent,
                Palette::dark().semantic_accent,
                "夹具必须真实启用自定义 hex 强调色"
            );
            shell.dispatch_workbench(WorkbenchAction::SetTheme(ThemeMode::Light), window, cx);
            let transition = shell
                .theme_transition
                .as_ref()
                .expect("自定义强调色下切换主题也必须启动过渡");
            let from = transition.from;
            let real_target = transition.to;
            let started = transition.started;
            assert_eq!(from, dark_custom);
            assert_eq!(
                real_target.semantic_accent, dark_custom.semantic_accent,
                "自定义强调色不得在明暗切换时被预设色覆盖"
            );
            assert_eq!(
                theme_state::current(cx).palette(),
                from,
                "过渡首帧不得瞬断到目标色板"
            );
            shell.advance_theme_frame(
                started + std::time::Duration::from_millis(crate::ui::easing::THEME_MS / 2),
                cx,
            );
            assert!(
                shell.theme_transition.is_some(),
                "自定义强调色过渡中段必须持续插值"
            );
            assert_eq!(
                theme_state::current(cx).palette(),
                Palette::lerp(&from, &real_target, ease_out_expo(0.5))
            );
            // 过渡中途目标过期（如偏好被外部改写）：中断分支必须落到新 target，
            // 而不是退回旧的 `transition.to`。
            shell.theme_transition.as_mut().expect("仍在过渡中").to = Palette::dark();
            shell.advance_theme_frame(
                started + std::time::Duration::from_millis(crate::ui::easing::THEME_MS / 2 + 10),
                cx,
            );
            assert!(shell.theme_transition.is_none(), "中断分支应收敛并清空状态");
            assert_eq!(
                theme_state::current(cx).palette(),
                real_target,
                "target != transition.to 中断分支必须显示最新 target 色板"
            );
        })
        .expect("自定义强调色主题过渡");
}
