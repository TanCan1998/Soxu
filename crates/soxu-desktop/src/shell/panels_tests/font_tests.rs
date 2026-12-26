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
    assert_eq!(
        soxu_ui::redraw::renders(right),
        baseline,
        "无关排版字段 ui_size_px 变化不得触发右栏重绘"
    );
    assert_eq!(
        siblings.map(soxu_ui::redraw::renders),
        sibling_baseline,
        "无关排版字段变化不得击穿兄弟 .cached() 视图"
    );

    let mut rendered = baseline;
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
