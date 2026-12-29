use gpui::FocusHandle;
use soxu_protocol::SessionTelemetryStats;

use super::*;

fn sample_telemetry() -> SessionTelemetryStats {
    SessionTelemetryStats {
        used_context_tokens: 864,
        context_window_limit: 1000,
        recent_speed_tps: 94.4,
        api_cost_usd: 31.49,
        model_duration_sec: 12.0,
        tool_duration_sec: 3.0,
        ttft_sec: 1.0,
        ..SessionTelemetryStats::default()
    }
}

fn open_escape_host(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (
    WindowHandle<ComposerHost>,
    Entity<ComposerView>,
    Rc<Cell<usize>>,
    &'static mut VisualTestContext,
) {
    let (handle, composer, visual) = open_composer_host(cx, width, height);
    let Ok(bubbles) = handle.read_with(visual, |host, _| Rc::clone(&host.escape_bubbles)) else {
        panic!("宿主冒泡计数器必须可读");
    };
    composer.update_in(visual, |view, _, cx| {
        view.update_telemetry("s1", sample_telemetry(), cx);
    });
    settle_frames(visual);
    (handle, composer, bubbles, visual)
}

fn focus_handle_for(
    composer: &Entity<ComposerView>,
    visual: &mut VisualTestContext,
    key: &str,
) -> FocusHandle {
    let Some(handle) =
        composer.update_in(visual, |view, _, _| view.control_focuses.get(key).cloned())
    else {
        panic!("缺少控件 {key} 的稳定焦点句柄");
    };
    handle
}

fn tab_until_focused(visual: &mut VisualTestContext, target: &FocusHandle) -> bool {
    visual.update(|window, cx| {
        for _ in 0..96 {
            if target.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        target.is_focused(window)
    })
}

fn assert_menu_child_escape_cycle(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    menu: ComposerMenu,
    trigger_key: &str,
    child_key: &str,
) {
    let (_handle, composer, bubbles, visual) = open_escape_host(cx, width, height);
    let trigger = focus_handle_for(&composer, visual, trigger_key);
    assert!(
        tab_until_focused(visual, &trigger),
        "{menu:?} {width}×{height} 无法通过 Tab 到达触发器 {trigger_key}"
    );

    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    let surface = overlay_selector(menu);
    assert!(
        visual.debug_bounds(surface).is_some(),
        "{menu:?} {width}×{height} 按 Enter 后未能打开浮层"
    );

    let child = focus_handle_for(&composer, visual, child_key);
    assert!(
        tab_until_focused(visual, &child),
        "{menu:?} {width}×{height} 无法通过 Tab 到达子项 {child_key}"
    );
    assert!(
        visual.update(|window, _| child.is_focused(window)),
        "{menu:?} {width}×{height} 子项 {child_key} 未实际获得焦点"
    );

    bubbles.set(0);
    visual.simulate_keystrokes("escape");
    settle_frames(visual);

    composer.update_in(visual, |view, window, _| {
        assert_eq!(
            view.menu,
            ComposerMenu::None,
            "{menu:?} {width}×{height} 按 Esc 后菜单未关闭"
        );
        assert!(
            trigger.is_focused(window),
            "{menu:?} {width}×{height} 按 Esc 关闭后触发器 {trigger_key} 未恢复焦点"
        );
    });
    assert!(
        visual.debug_bounds(surface).is_none(),
        "{menu:?} {width}×{height} 按 Esc 后浮层表面仍未卸载"
    );
    assert_eq!(
        bubbles.get(),
        0,
        "{menu:?} {width}×{height} 关闭浮层的 Esc 不得冒泡至外层宿主"
    );

    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    composer.update_in(visual, |view, _, _| {
        assert_eq!(
            view.menu, menu,
            "{menu:?} {width}×{height} 还焦后按 Enter 未能重新打开菜单"
        );
    });
    assert!(
        visual.debug_bounds(surface).is_some(),
        "{menu:?} {width}×{height} 重开后浮层表面缺失"
    );
}

#[gpui::test]
fn plus_menu_child_focus_escape_closes_restores_trigger_and_reopens(cx: &mut TestAppContext) {
    for (width, height) in [(1280.0, 720.0), (800.0, 480.0)] {
        assert_menu_child_escape_cycle(
            cx,
            width,
            height,
            ComposerMenu::Plus,
            ComposerMenu::PLUS_TRIGGER,
            "plus-menu:shortcut.plan",
        );
    }
}

#[gpui::test]
fn permission_menu_child_focus_escape_closes_restores_trigger_and_reopens(cx: &mut TestAppContext) {
    for (width, height) in [(1280.0, 720.0), (420.0, 700.0)] {
        assert_menu_child_escape_cycle(
            cx,
            width,
            height,
            ComposerMenu::Permission,
            ComposerMenu::PERMISSION_TRIGGER,
            "permission-option:Ask",
        );
    }
}

#[gpui::test]
fn handoff_menu_child_focus_escape_closes_restores_trigger_and_reopens(cx: &mut TestAppContext) {
    for (width, height) in [(1280.0, 720.0), (420.0, 700.0)] {
        assert_menu_child_escape_cycle(
            cx,
            width,
            height,
            ComposerMenu::Handoff,
            ComposerMenu::HANDOFF_TRIGGER,
            "handoff:codex:gpt-6.2-sol:Some(Low)",
        );
    }
}

#[gpui::test]
fn picker_menu_child_focus_escape_closes_restores_trigger_and_reopens(cx: &mut TestAppContext) {
    for (width, height) in [(1280.0, 720.0), (420.0, 700.0)] {
        assert_menu_child_escape_cycle(
            cx,
            width,
            height,
            ComposerMenu::Picker,
            ComposerMenu::PICKER_TRIGGER,
            "picker-agent:codex",
        );
    }
}

#[gpui::test]
fn stats_menu_child_focus_escape_closes_restores_trigger_and_reopens(cx: &mut TestAppContext) {
    for (width, height) in [(1280.0, 720.0), (420.0, 700.0)] {
        assert_menu_child_escape_cycle(
            cx,
            width,
            height,
            ComposerMenu::Stats,
            ComposerMenu::STATS_TRIGGER,
            "composer-stats-more",
        );
    }
}

#[gpui::test]
fn slash_autocomplete_child_focus_escape_closes_restores_editor_and_keeps_draft(
    cx: &mut TestAppContext,
) {
    for (width, height) in [(1280.0, 720.0), (800.0, 480.0)] {
        let (_handle, composer, bubbles, visual) = open_escape_host(cx, width, height);
        composer.update_in(visual, |view, window, cx| {
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("/", window, cx);
                editor.focus_handle(cx).focus(window, cx);
            });
            view.on_text_changed("/".to_owned(), window, cx);
        });
        settle_frames(visual);
        assert!(
            visual
                .debug_bounds("composer-autocomplete-surface")
                .is_some(),
            "{width}×{height} 斜杠补全浮层必须渲染"
        );

        let option = focus_handle_for(&composer, visual, "composer-autocomplete:0");
        assert!(
            tab_until_focused(visual, &option),
            "{width}×{height} 无法通过 Tab 到达补全候选项"
        );
        assert!(
            visual.update(|window, _| option.is_focused(window)),
            "{width}×{height} 补全候选项未实际获得焦点"
        );

        bubbles.set(0);
        visual.simulate_keystrokes("escape");
        settle_frames(visual);

        composer.update_in(visual, |view, window, cx| {
            assert!(
                view.autocomplete.is_none(),
                "{width}×{height} 候选项持焦按 Esc 后补全浮层未关闭"
            );
            assert_eq!(
                view.draft_text(cx),
                "/",
                "{width}×{height} 草稿原文必须保留"
            );
            assert!(
                view.editor().read(cx).focus_handle(cx).is_focused(window),
                "{width}×{height} 关闭补全浮层后编辑器未恢复焦点"
            );
        });
        assert!(
            visual
                .debug_bounds("composer-autocomplete-surface")
                .is_none(),
            "{width}×{height} 补全浮层表面必须卸载"
        );
        assert_eq!(
            bubbles.get(),
            0,
            "{width}×{height} 关闭补全浮层的 Esc 不得冒泡至外层宿主"
        );
    }

    let (_handle, composer, bubbles, visual) = open_escape_host(cx, 1280.0, 720.0);
    composer.update_in(visual, |view, window, cx| {
        view.menu = ComposerMenu::Plus;
        view.editor_entity()
            .update(cx, |editor, cx| editor.set_value("/", window, cx));
        view.on_text_changed("/".to_owned(), window, cx);
    });
    settle_frames(visual);
    assert!(
        visual
            .debug_bounds("composer-autocomplete-surface")
            .is_some(),
        "双浮层并存时可见浮层应为补全浮层"
    );
    assert!(
        visual.debug_bounds("composer-menu-surface").is_none(),
        "补全浮层打开时底层菜单不应同时渲染"
    );

    let option = focus_handle_for(&composer, visual, "composer-autocomplete:0");
    assert!(
        tab_until_focused(visual, &option),
        "双浮层并存时必须能聚焦补全候选项"
    );
    bubbles.set(0);
    visual.simulate_keystrokes("escape");
    settle_frames(visual);

    composer.update_in(visual, |view, window, cx| {
        assert!(view.autocomplete.is_none(), "单次 Esc 应关闭可见补全浮层");
        assert_eq!(
            view.menu,
            ComposerMenu::Plus,
            "单次 Esc 不得连带关闭被遮蔽的底层菜单"
        );
        assert_eq!(view.draft_text(cx), "/", "双浮层并存关闭补全后草稿必须保留");
        assert!(
            view.editor().read(cx).focus_handle(cx).is_focused(window),
            "双浮层并存关闭补全后编辑器必须恢复焦点"
        );
    });
    assert!(
        visual
            .debug_bounds("composer-autocomplete-surface")
            .is_none(),
        "补全浮层关闭后表面必须卸载"
    );
    assert!(
        visual.debug_bounds("composer-menu-surface").is_some(),
        "补全浮层关闭后底层菜单应恢复可见"
    );
    assert_eq!(bubbles.get(), 0, "关闭可见补全浮层的 Esc 不得冒泡");
}

#[gpui::test]
fn escape_without_overlay_bubbles_to_outer_host(cx: &mut TestAppContext) {
    let (_handle, composer, bubbles, visual) = open_escape_host(cx, 1280.0, 720.0);
    composer.update_in(visual, |view, window, cx| {
        view.editor().read(cx).focus_handle(cx).focus(window, cx);
    });
    settle_frames(visual);

    bubbles.set(0);
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    assert_eq!(bubbles.get(), 1, "无浮层时输入舱不得误吞 Esc");
}

#[gpui::test]
fn editor_focused_autocomplete_escape_preserves_action_and_ime(cx: &mut TestAppContext) {
    let (_handle, composer, bubbles, visual) = open_escape_host(cx, 1280.0, 720.0);
    composer.update_in(visual, |view, window, cx| {
        view.editor_entity().update(cx, |editor, cx| {
            editor.set_value("/", window, cx);
            editor.focus_handle(cx).focus(window, cx);
        });
        begin_composition(view, "pl", window, cx);
        view.autocomplete = Some(crate::composer::Autocomplete {
            kind: crate::composer::AutocompleteKind::Slash,
            query: "pl".to_owned(),
            selected: 0,
            rows: vec![("/plan".to_owned(), String::new())],
            targets: Vec::new(),
        });
        cx.notify();
    });
    settle_frames(visual);

    bubbles.set(0);
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    composer.update_in(visual, |view, window, cx| {
        assert!(
            view.autocomplete.is_some(),
            "IME 组合期 Esc 不得关闭补全浮层"
        );
        assert_eq!(view.draft_text(cx), "/pl", "IME 组合期 Esc 不得改写草稿");
        assert!(
            view.editor().read(cx).marked_text_range(cx).is_some(),
            "IME 组合期标记必须保留"
        );
        assert!(
            view.editor().read(cx).focus_handle(cx).is_focused(window),
            "IME 组合期焦点必须保持在编辑器"
        );
        finish_composition(view, window, cx);
    });
    assert_eq!(bubbles.get(), 0, "IME 组合期 Esc 不得冒泡至外层宿主");
    settle_frames(visual);

    bubbles.set(0);
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    composer.update_in(visual, |view, window, cx| {
        assert!(
            view.autocomplete.is_none(),
            "结束组合后编辑器持焦按 Esc 应经既有 Action 关闭补全浮层"
        );
        assert_eq!(view.draft_text(cx), "/pl", "关闭补全后草稿原文必须保留");
        assert!(
            view.editor().read(cx).focus_handle(cx).is_focused(window),
            "关闭补全后焦点必须保持在编辑器"
        );
    });
    assert_eq!(bubbles.get(), 0, "既有 Action 关闭补全后 Esc 不得冒泡");
}

#[gpui::test]
fn escape_preserves_focus_on_other_valid_control(cx: &mut TestAppContext) {
    let (_handle, composer, bubbles, visual) = open_escape_host(cx, 1280.0, 720.0);
    composer.update_in(visual, |view, window, cx| {
        view.editor_entity().update(cx, |editor, cx| {
            editor.set_value("保留焦点", window, cx);
            editor.focus_handle(cx).focus(window, cx);
        });
        view.menu = ComposerMenu::Plus;
        cx.notify();
    });
    settle_frames(visual);
    assert!(
        visual.debug_bounds("composer-menu-surface").is_some(),
        "加号菜单必须可见"
    );

    bubbles.set(0);
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    composer.update_in(visual, |view, window, cx| {
        assert_eq!(view.menu, ComposerMenu::None, "Esc 必须关闭加号菜单");
        assert!(
            view.editor().read(cx).focus_handle(cx).is_focused(window),
            "关闭菜单时不得无故移走编辑器焦点"
        );
    });
    assert_eq!(bubbles.get(), 0, "关闭菜单的 Esc 不得冒泡");

    let send_focus = focus_handle_for(&composer, visual, "composer-send");
    composer.update_in(visual, |view, window, cx| {
        view.menu = ComposerMenu::Plus;
        send_focus.focus(window, cx);
        cx.notify();
    });
    settle_frames(visual);

    bubbles.set(0);
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    composer.update_in(visual, |view, window, _| {
        assert_eq!(view.menu, ComposerMenu::None, "Esc 必须关闭加号菜单");
        assert!(
            send_focus.is_focused(window),
            "关闭菜单时不得无故移走发送按钮等其他有效控件上的焦点"
        );
    });
    assert_eq!(bubbles.get(), 0, "关闭菜单的 Esc 不得冒泡");
}

#[gpui::test]
fn escape_falls_back_safely_when_trigger_is_disabled_or_unrendered(cx: &mut TestAppContext) {
    let (_handle, composer, bubbles, visual) = open_escape_host(cx, 1280.0, 720.0);
    let perm_trigger = focus_handle_for(&composer, visual, ComposerMenu::PERMISSION_TRIGGER);
    assert!(
        tab_until_focused(visual, &perm_trigger),
        "权限触发器必须可达"
    );
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    let perm_option = focus_handle_for(&composer, visual, "permission-option:Ask");
    assert!(
        tab_until_focused(visual, &perm_option),
        "权限菜单子项必须可达"
    );
    composer.update_in(visual, |view, _, cx| {
        view.switch_pending.insert("s1".to_owned());
        cx.notify();
    });
    settle_frames(visual);
    assert!(
        visual.update(|window, _| perm_option.is_focused(window)),
        "权限切换中关闭前焦点仍在权限子项上"
    );

    bubbles.set(0);
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    composer.update_in(visual, |view, window, cx| {
        assert_eq!(view.menu, ComposerMenu::None, "权限菜单必须关闭");
        assert!(
            !perm_trigger.is_focused(window),
            "权限切换中禁用的触发器不得被强行还焦"
        );
        assert!(
            view.editor().read(cx).focus_handle(cx).is_focused(window),
            "禁用触发器边界必须安全回退至编辑器"
        );
    });
    assert_eq!(bubbles.get(), 0, "禁用触发器边界关闭菜单的 Esc 不得冒泡");

    let (_handle2, composer2, bubbles2, visual2) = open_escape_host(cx, 1280.0, 720.0);
    let plus_trigger = focus_handle_for(&composer2, visual2, ComposerMenu::PLUS_TRIGGER);
    assert!(
        tab_until_focused(visual2, &plus_trigger),
        "加号触发器必须可达"
    );
    visual2.simulate_keystrokes("enter");
    settle_frames(visual2);
    let plan_option = focus_handle_for(&composer2, visual2, "plus-menu:shortcut.plan");
    assert!(
        tab_until_focused(visual2, &plan_option),
        "加号菜单子项必须可达"
    );
    let unrendered = composer2.update_in(visual2, |view, _, cx| {
        let detached = cx.focus_handle();
        view.control_focuses
            .insert(ComposerMenu::PLUS_TRIGGER.to_owned(), detached.clone());
        detached
    });
    assert!(
        visual2.update(|window, _| !unrendered.is_rendered(window)),
        "测试构造的未渲染触发器句柄必须处于未渲染状态"
    );

    bubbles2.set(0);
    visual2.simulate_keystrokes("escape");
    settle_frames(visual2);
    composer2.update_in(visual2, |view, window, cx| {
        assert_eq!(view.menu, ComposerMenu::None, "加号菜单必须关闭");
        assert!(!unrendered.is_focused(window), "未渲染触发器不得接收焦点");
        assert!(
            view.editor().read(cx).focus_handle(cx).is_focused(window),
            "未渲染触发器边界必须安全回退至编辑器"
        );
    });
    assert_eq!(bubbles2.get(), 0, "未渲染触发器边界关闭菜单的 Esc 不得冒泡");
}

#[gpui::test]
fn outside_click_and_slash_shortcut_regression_preserved(cx: &mut TestAppContext) {
    let (_handle, composer, _bubbles, visual) = open_escape_host(cx, 1280.0, 720.0);
    let plus = focus_handle_for(&composer, visual, ComposerMenu::PLUS_TRIGGER);
    assert!(tab_until_focused(visual, &plus), "加号触发器必须可达");
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    assert!(
        visual.debug_bounds("composer-menu-surface").is_some(),
        "加号菜单必须打开"
    );

    visual.simulate_click(point(px(20.0), px(20.0)), Modifiers::none());
    settle_frames(visual);
    composer.update_in(visual, |view, _, _| {
        assert_eq!(view.menu, ComposerMenu::None, "点外点击必须关闭加号菜单");
    });
    assert!(
        visual.debug_bounds("composer-menu-surface").is_none(),
        "点外关闭后浮层表面必须卸载"
    );

    assert!(tab_until_focused(visual, &plus), "加号触发器必须再次可达");
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    let plan = focus_handle_for(&composer, visual, "plus-menu:shortcut.plan");
    assert!(tab_until_focused(visual, &plan), "斜杠快捷项必须可达");
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    composer.update_in(visual, |view, window, cx| {
        assert_eq!(view.menu, ComposerMenu::None, "选中斜杠命令后菜单必须关闭");
        assert_eq!(view.draft_text(cx), "/plan ", "选中快捷项必须插入斜杠命令");
        assert!(
            view.editor().read(cx).focus_handle(cx).is_focused(window),
            "选中斜杠命令后焦点必须回到编辑器"
        );
    });
}
