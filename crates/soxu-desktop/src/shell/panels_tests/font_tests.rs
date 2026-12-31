//! G2-B 排版消费者回归：右栏观察者只对真实消费字段的签名变化触发重绘。

use super::*;
use soxu_ui::theme::typography::{self as typography_config};

#[gpui::test]
fn right_panel_redraws_only_when_consumed_typography_signature_changes(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let Ok((right, siblings)) = window.update(cx, |shell, _, _| {
        (
            shell.right_panel.entity_id(),
            [
                shell.titlebar.entity_id(),
                shell.sidebar.entity_id(),
                shell.statusbar.entity_id(),
                shell.timeline.entity_id(),
                shell.composer.entity_id(),
            ],
        )
    }) else {
        panic!("工作台已挂载");
    };
    let sibling_baseline = siblings.map(soxu_ui::redraw::renders);
    let baseline = soxu_ui::redraw::renders(right);
    assert!(baseline > 0, "右栏首帧必须真实渲染");

    let mut config = cx.update(|app| typography_config::current(app));
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    assert_eq!(
        soxu_ui::redraw::renders(right),
        baseline,
        "同值全局配置回填不得触发右栏重绘"
    );
    assert_eq!(
        siblings.map(soxu_ui::redraw::renders),
        sibling_baseline,
        "同值回填不得击穿兄弟 .cached() 视图"
    );

    config.ui_size_px = 17.0;
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    let resized = soxu_ui::redraw::renders(right);
    assert!(
        resized > baseline,
        "界面字号 ui_size_px 变化必须触发右栏重绘"
    );
    let sibling_after_resize = siblings.map(soxu_ui::redraw::renders);
    let [titlebar, sidebar, statusbar, timeline, composer] = [0, 1, 2, 3, 4];
    if sibling_baseline[timeline] > 0 {
        assert!(
            sibling_after_resize[timeline] > sibling_baseline[timeline],
            "界面字号 ui_size_px 变化必须触发已挂载时间线重绘"
        );
    }
    for (index, label) in [
        (titlebar, "标题栏"),
        (sidebar, "侧栏"),
        (statusbar, "状态栏"),
    ] {
        assert_eq!(
            sibling_after_resize[index], sibling_baseline[index],
            "界面字号变化不得击穿未消费该字段的兄弟缓存视图（{label}）"
        );
    }
    assert!(
        sibling_after_resize[composer] > sibling_baseline[composer],
        "界面字号 ui_size_px 变化必须触发消费界面字体的输入舱重绘"
    );

    let mut rendered = resized;
    macro_rules! expect_redraw {
        ($label:expr, $config:expr) => {{
            let next_config = $config.clone();
            cx.update(|app| typography_config::set(next_config, app));
            visual.run_until_parked();
            let next = soxu_ui::redraw::renders(right);
            assert!(next > rendered, "{} 变化必须触发右栏重绘", $label);
            rendered = next;
        }};
    }

    config.code_family = "Maple Mono".into();
    expect_redraw!("code_family", config);
    config.code_ligatures = !config.code_ligatures;
    expect_redraw!("code_ligatures", config);
    config.code_ligatures = !config.code_ligatures;
    expect_redraw!("code_ligatures", config);
    config.code_follows_ui = true;
    expect_redraw!("code_follows_ui", config);
    config.ui_family = "IBM Plex Sans".into();
    expect_redraw!("ui_family", config);

    config.ui_line_height = 1.8;
    expect_redraw!("ui_line_height", config);
    config.code_size_px = 16.0;
    expect_redraw!("code_size_px", config);
    config.tab_size = 2;
    expect_redraw!("tab_size", config);
    config.show_line_numbers = true;
    expect_redraw!("show_line_numbers", config);
    config.code_word_wrap = false;
    expect_redraw!("code_word_wrap", config);

    config.code_family = "Fira Code".into();
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    assert_eq!(
        soxu_ui::redraw::renders(right),
        rendered,
        "跟随界面时未使用的代码族变化不得触发右栏重绘"
    );

    let same = config.clone();
    cx.update(|app| typography_config::set(same, app));
    visual.run_until_parked();
    assert_eq!(
        soxu_ui::redraw::renders(right),
        rendered,
        "同值排版配置再次回填不得触发右栏重绘"
    );

    config.code_follows_ui = false;
    expect_redraw!("code_follows_ui=false", config);
    let _ = rendered;
}

#[gpui::test]
fn ui_font_size_scales_chrome_popup_and_settings_text(cx: &mut TestAppContext) {
    use crate::modals::ModalKind;
    use crate::preview::PreviewTimeline;
    use crate::settings::SettingsSection;
    use crate::timeline::model::{TimelineRow, TimelineRowKind, TurnSnapshot};
    use crate::ui::state::WorkbenchAction;
    use soxu_ui::theme::typography::{self, TypographyConfig};

    let timeline = TimelineSnapshot::new(
        vec![TurnSnapshot::new(1, 0, "Prompt", 0)],
        vec![TimelineRow::new(
            1,
            TimelineRowKind::UserMessage,
            "Prompt",
            1,
        )],
        None,
    );
    init(cx, TimelineSnapshot::default());
    cx.update(|app| {
        typography::set(TypographyConfig::default(), app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(timeline));
    });
    let window = cx.open_window(size(px(1280.0), px(720.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let settle = |visual: &mut VisualTestContext| {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    };
    let settle = &settle;
    let chrome_sizes = |visual: &mut VisualTestContext, label: &str| {
        (
            visual
                .debug_bounds("right-panel-empty-title")
                .unwrap_or_else(|| panic!("{label}: 右栏空态标题缺失"))
                .size
                .height,
            visual
                .debug_bounds("timeline-user-bubble:1")
                .unwrap_or_else(|| panic!("{label}: 时间线用户气泡缺失"))
                .size
                .height,
            visual
                .debug_bounds("sidebar-header-title")
                .unwrap_or_else(|| panic!("{label}: 侧栏眉标缺失"))
                .size
                .height,
        )
    };

    settle(visual);
    let (right_14, bubble_14, sidebar_14) = chrome_sizes(visual, "14px");
    assert!(
        right_14 > px(0.0) && bubble_14 > px(0.0) && sidebar_14 > px(0.0),
        "14px 基线文字必须有真实高度"
    );
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(SettingsSection::Appearance),
                window,
                cx,
            );
        })
        .expect("打开设置外观分区");
    settle(visual);
    let section_title_14 = visual
        .debug_bounds("settings-section-title")
        .expect("设置分区标题");
    let material_row_14 = visual
        .debug_bounds("setting-row-title:表面材质")
        .expect("材质设置行标题");
    assert!(
        section_title_14.size.height > material_row_14.size.height,
        "14px 下分区标题（设计 17px）必须高于 SettingRow 行标题（设计 14px）：\
         section={section_title_14:?} row={material_row_14:?}"
    );
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
        })
        .expect("切换到配对弹窗");
    settle(visual);
    let pairing_hint_14 = visual
        .debug_bounds("pairing-input-hint")
        .expect("配对弹窗说明文字");
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseModal, window, cx);
        })
        .expect("关闭配对弹窗");
    settle(visual);

    cx.update(|app| {
        let mut config = typography::current(app);
        config.ui_size_px = 17.0;
        typography::set(config, app);
    });
    let _ = window.update(cx, |_, window, _| window.refresh());
    settle(visual);
    let (right_17, bubble_17, sidebar_17) = chrome_sizes(visual, "17px");
    for (label, before, after) in [
        ("右栏标题", right_14, right_17),
        ("时间线气泡", bubble_14, bubble_17),
        ("侧栏眉标", sidebar_14, sidebar_17),
    ] {
        assert!(
            after > before + px(0.5),
            "14→17px 后{label}实际字号必须跟随放大：before={before:?} after={after:?}"
        );
    }
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(SettingsSection::Appearance),
                window,
                cx,
            );
        })
        .expect("17px 下重开设置外观分区");
    settle(visual);
    let section_title_17 = visual
        .debug_bounds("settings-section-title")
        .expect("17px 设置分区标题");
    let material_row_17 = visual
        .debug_bounds("setting-row-title:表面材质")
        .expect("17px 材质设置行标题");
    assert!(
        section_title_17.size.height > section_title_14.size.height + px(0.5),
        "设置分区标题必须随界面字号放大：before={section_title_14:?} after={section_title_17:?}"
    );
    assert!(
        material_row_17.size.height > material_row_14.size.height + px(0.5),
        "SettingRow 行标题必须随界面字号放大：before={material_row_14:?} after={material_row_17:?}"
    );
    assert!(
        section_title_17.size.height > material_row_17.size.height,
        "17px 下分区标题与行标题必须保持层级差：section={section_title_17:?} row={material_row_17:?}"
    );
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
        })
        .expect("17px 下打开配对弹窗");
    settle(visual);
    let pairing_hint_17 = visual
        .debug_bounds("pairing-input-hint")
        .expect("17px 配对弹窗说明文字");
    assert!(
        pairing_hint_17.size.height > pairing_hint_14.size.height + px(0.5),
        "配对弹窗说明文字必须随界面字号放大：before={pairing_hint_14:?} after={pairing_hint_17:?}"
    );
}

#[gpui::test]
fn material_card_descriptions_wrap_balanced_without_orphan_across_ui_sizes(
    cx: &mut TestAppContext,
) {
    use crate::settings::SettingsSection;
    use crate::ui::state::WorkbenchAction;
    use soxu_ui::theme::typography::{self, TypographyConfig};

    init(cx, TimelineSnapshot::default());
    cx.update(|app| {
        typography::set(TypographyConfig::default(), app);
        app.set_reduce_motion(true);
    });
    let window = cx.open_window(size(px(1280.0), px(720.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    let settle = |visual: &mut VisualTestContext| {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    };
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(SettingsSection::Appearance),
                window,
                cx,
            );
        })
        .expect("打开设置外观分区");
    settle(visual);

    for ui_size in [12.0_f32, 14.0, 15.0, 16.0, 17.0] {
        cx.update(|app| {
            let mut config = typography::current(app);
            config.ui_size_px = ui_size;
            typography::set(config, app);
        });
        let _ = window.update(cx, |_, window, _| window.refresh());
        settle(visual);
        let caption_px = soxu_ui::theme::tokens::typography::TEXT_CAPTION_PX * ui_size / 14.0;
        // 单行文本盒高度 ≈ 字号 × 1.5；超出即说明行内又触发了自动换行。
        let single_line_max_px = caption_px * 1.5 + 2.0;
        let desc_selectors = [
            "settings-material-desc:0",
            "settings-material-desc:1",
            "settings-material-desc:2",
            "settings-material-desc:3",
        ];
        let line_selectors = [
            [
                "settings-material-desc-line:0:0",
                "settings-material-desc-line:0:1",
                "settings-material-desc-line:0:2",
                "settings-material-desc-line:0:3",
            ],
            [
                "settings-material-desc-line:1:0",
                "settings-material-desc-line:1:1",
                "settings-material-desc-line:1:2",
                "settings-material-desc-line:1:3",
            ],
            [
                "settings-material-desc-line:2:0",
                "settings-material-desc-line:2:1",
                "settings-material-desc-line:2:2",
                "settings-material-desc-line:2:3",
            ],
            [
                "settings-material-desc-line:3:0",
                "settings-material-desc-line:3:1",
                "settings-material-desc-line:3:2",
                "settings-material-desc-line:3:3",
            ],
        ];
        for (index, desc_selector) in desc_selectors.into_iter().enumerate() {
            let desc = visual
                .debug_bounds(desc_selector)
                .unwrap_or_else(|| panic!("{ui_size}px: 材质说明 {index} 缺失"));
            let mut lines = Vec::new();
            for selector in line_selectors
                .get(index)
                .copied()
                .unwrap_or(["settings-material-desc-line:missing"; 4])
            {
                let Some(bounds) = visual.debug_bounds(selector) else {
                    break;
                };
                lines.push(bounds);
            }
            assert!(
                !lines.is_empty(),
                "{ui_size}px: 材质说明 {index} 必须至少渲染一行"
            );
            for (line_no, line) in lines.iter().enumerate() {
                assert!(
                    line.size.width <= desc.size.width + px(0.5),
                    "{ui_size}px: 材质说明 {index} 第 {line_no} 行超出卡片可用宽度：\
                     line={line:?} desc={desc:?}"
                );
                assert!(
                    line.size.height.as_f32() <= single_line_max_px,
                    "{ui_size}px: 材质说明 {index} 第 {line_no} 行发生二次自动换行：\
                     line={line:?} limit={single_line_max_px}"
                );
            }
            let stacked_height: f32 = lines.iter().map(|line| line.size.height.as_f32()).sum();
            assert!(
                (desc.size.height.as_f32() - stacked_height).abs() <= 1.0,
                "{ui_size}px: 材质说明 {index} 容器高度必须等于各行之和：desc={desc:?} lines={lines:?}"
            );
            if lines.len() > 1 {
                let last = lines.last().copied().unwrap_or(desc);
                let orphan_floor = (desc.size.width.as_f32() * 0.3).max(caption_px * 2.0);
                assert!(
                    last.size.width.as_f32() >= orphan_floor,
                    "{ui_size}px: 材质说明 {index} 末行不得只剩孤字/残行：\
                     last={last:?} desc={desc:?} floor={orphan_floor}"
                );
            }
            if ui_size <= 14.0 {
                assert_eq!(
                    lines.len(),
                    1,
                    "{ui_size}px: 材质说明 {index} 在默认档位必须保持单行"
                );
            }
            if ui_size == 17.0 && index == 2 {
                // 云母透叠说明为混排长文案：17px 下必须由受控折行分成标点后的均衡两行，
                // 而非交给自动换行把「默认推荐」甩成残行。
                assert_eq!(
                    lines.len(),
                    2,
                    "17px: 云母透叠说明应受控折成均衡两行：lines={lines:?}"
                );
                let widest = lines
                    .iter()
                    .map(|line| line.size.width.as_f32())
                    .fold(0.0_f32, f32::max);
                let narrowest = lines
                    .iter()
                    .map(|line| line.size.width.as_f32())
                    .fold(f32::INFINITY, f32::min);
                assert!(
                    narrowest >= widest * 0.65,
                    "17px: 云母透叠说明两行宽度应尽量均衡：lines={lines:?}"
                );
            }
        }
    }
}
