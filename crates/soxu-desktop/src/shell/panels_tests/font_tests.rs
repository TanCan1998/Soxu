//! G2-B 字体消费者回归：右栏观察者只对有效字体族签名变化触发重绘。

use super::*;
use soxu_ui::theme::typography::{self as typography_config};

#[gpui::test]
fn right_panel_redraws_only_when_effective_font_signature_changes(cx: &mut TestAppContext) {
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
    config.ui_line_height = 1.8;
    config.code_size_px = 16.0;
    config.tab_size = 2;
    config.show_line_numbers = true;
    config.code_ligatures = false;
    config.code_word_wrap = false;
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    assert_eq!(
        soxu_ui::redraw::renders(right),
        baseline,
        "无关排版字段变化不得触发右栏重绘"
    );
    assert_eq!(
        siblings.map(soxu_ui::redraw::renders),
        sibling_baseline,
        "无关排版字段变化不得击穿兄弟 .cached() 视图"
    );

    config.code_family = "Maple Mono".into();
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    let after_code_family = soxu_ui::redraw::renders(right);
    assert!(
        after_code_family > baseline,
        "切换 code_family 必须触发右栏重绘"
    );

    config.code_follows_ui = true;
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    let after_follow = soxu_ui::redraw::renders(right);
    assert!(
        after_follow > after_code_family,
        "切换 code_follows_ui 必须触发右栏重绘"
    );

    config.code_family = "Fira Code".into();
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    assert_eq!(
        soxu_ui::redraw::renders(right),
        after_follow,
        "跟随界面时未使用的代码族变化不得触发右栏重绘"
    );

    config.ui_family = "IBM Plex Sans".into();
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    let after_ui_only = soxu_ui::redraw::renders(right);
    assert!(
        after_ui_only > after_follow,
        "仅切换界面字体也必须触发右栏重绘"
    );

    config.code_follows_ui = false;
    cx.update(|app| typography_config::set(config.clone(), app));
    visual.run_until_parked();
    let after_independent = soxu_ui::redraw::renders(right);
    assert!(
        after_independent > after_ui_only,
        "切换回独立代码字体必须触发右栏重绘"
    );

    config.ui_family = "Noto Sans SC".into();
    cx.update(|app| typography_config::set(config, app));
    visual.run_until_parked();
    assert!(
        soxu_ui::redraw::renders(right) > after_independent,
        "code_follows_ui = false 时仅修改 ui_family 也必须触发右栏重绘"
    );
}
