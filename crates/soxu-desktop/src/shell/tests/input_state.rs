//! P1-B 输入态保持回归：语言热切换不得重建单行输入实体或丢失编辑态。

use super::*;
use crate::i18n::lookup_str;
use crate::modals::ModalKind;
use crate::ui::views::WorkbenchHost;
use gpui::{
    EntityInputHandler, Focusable, KeyDownEvent, Keystroke, Modifiers, TestAppContext,
    VisualTestContext,
};
use soxu_protocol::AccentPresetId;

fn switch_locale(
    shell: &mut WorkbenchShell,
    window: &mut Window,
    cx: &mut Context<WorkbenchShell>,
    locale: &str,
) {
    shell.dispatch_workbench(WorkbenchAction::SetLocale(locale.to_owned()), window, cx);
    assert_eq!(shell.i18n.active_locale(), locale);
}

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

/// 设置分区可纵向滚动；行距改版后低处控件先滚动到完整可见再交互。
fn reveal_in_settings(visual: &mut VisualTestContext, selector: &'static str) {
    let pointer = visual
        .debug_bounds("settings-section")
        .expect("设置分区")
        .center();
    visual.simulate_mouse_move(pointer, None, Modifiers::none());
    for _ in 0..16 {
        let section = visual.debug_bounds("settings-section").expect("设置分区");
        let target = visual.debug_bounds(selector).expect("目标控件");
        if target.top() >= section.top() && target.bottom() <= section.bottom() {
            return;
        }
        let delta = if target.bottom() > section.bottom() {
            -(target.bottom() - section.bottom() + px(12.0))
        } else {
            target.top() - section.top() + px(12.0)
        };
        visual.simulate_event(gpui::ScrollEvent {
            position: pointer,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), delta)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        draw(visual);
    }
    panic!("无法滚动至目标控件可见：{selector}");
}

#[gpui::test]
fn locale_switch_preserves_single_line_selection_ime_undo_and_focus(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let (connection, _requests) = DaemonConnection::recording();
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            let recorded = |field: &Entity<soxu_ui::text_input::TextField>, cx: &App| {
                (
                    field.entity_id(),
                    field.read(cx).text().to_owned(),
                    field.read(cx).model().selection(),
                    field.read(cx).model().marked_range(),
                    field.read(cx).is_composing(),
                )
            };

            // ---- 设置搜索框：selection + IME marked/composing + 撤销栈 + 焦点 ----
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            let settings = shell.settings_field.clone();
            settings.update(cx, |field, cx| {
                field.replace_text_in_range(None, "初稿", window, cx);
                field.replace_and_mark_text_in_range(
                    Some(0..2),
                    "系统只读",
                    Some(1..3),
                    window,
                    cx,
                );
            });
            settings.read(cx).focus_handle(cx).focus(window, cx);
            let expected = recorded(&settings, cx);
            assert_eq!(expected.1, "系统只读");
            assert_eq!(expected.2, 1..3, "选区必须存在");
            assert_eq!(expected.3, Some(0..4), "IME marked range 必须存在");
            assert!(expected.4, "设置搜索框应处于组合态");
            switch_locale(shell, window, cx, "en-US");
            assert_eq!(
                recorded(&settings, cx),
                expected,
                "设置搜索框编辑态必须原样保留"
            );
            assert!(
                settings.read(cx).focus_handle(cx).is_focused(window),
                "设置搜索框焦点必须保持"
            );
            let undo = if cfg!(target_os = "macos") {
                "cmd-z"
            } else {
                "ctrl-z"
            };
            settings.update(cx, |field, cx| {
                let event = KeyDownEvent {
                    keystroke: Keystroke::parse(undo).expect("撤销快捷键可解析"),
                    is_held: false,
                    prefer_character_input: false,
                };
                assert!(field.handle_key(&event, cx), "撤销键必须被输入框处理");
            });
            assert_eq!(
                settings.read(cx).text(),
                "初稿",
                "撤销历史必须在语言切换后保留"
            );
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);

            // ---- 配对码输入：marked/composing + 选区 + 焦点 ----
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
            let pairing = shell.pairing_field.clone();
            pairing.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "配对预", Some(0..2), window, cx);
            });
            pairing.read(cx).focus_handle(cx).focus(window, cx);
            let expected = recorded(&pairing, cx);
            assert_eq!(expected.1, "配对预");
            assert_eq!(expected.2, 0..2);
            assert_eq!(expected.3, Some(0..3), "配对输入必须有 marked range");
            assert!(expected.4);
            switch_locale(shell, window, cx, "zh-TW");
            assert_eq!(
                recorded(&pairing, cx),
                expected,
                "配对输入编辑态必须原样保留"
            );
            assert!(pairing.read(cx).focus_handle(cx).is_focused(window));
            shell.dispatch_workbench(WorkbenchAction::CloseModal, window, cx);

            // ---- 时间线卡片输入：选区 + 焦点 ----
            let timeline_field = shell.timeline.update(cx, |timeline, cx| {
                timeline.text_field_for_test(
                    "approval-guidance:edit-state",
                    crate::timeline::text::APPROVAL_GUIDANCE_PLACEHOLDER,
                    cx,
                )
            });
            timeline_field.update(cx, |field, cx| {
                field.replace_text_in_range(None, "系统", window, cx);
                field.replace_and_mark_text_in_range(
                    Some(0..2),
                    "系统规划",
                    Some(2..4),
                    window,
                    cx,
                );
                field.unmark_text(window, cx);
            });
            timeline_field.read(cx).focus_handle(cx).focus(window, cx);
            let expected = recorded(&timeline_field, cx);
            assert_eq!(expected.1, "系统规划");
            assert_eq!(expected.2, 2..4);
            assert_eq!(expected.3, None);
            assert!(!expected.4);
            switch_locale(shell, window, cx, "zh-CN");
            assert_eq!(
                recorded(&timeline_field, cx),
                expected,
                "时间线卡片输入编辑态必须原样保留"
            );
            assert!(timeline_field.read(cx).focus_handle(cx).is_focused(window));

            // ---- 右栏过滤输入：选区 + 焦点 ----
            shell.dispatch_workbench(
                WorkbenchAction::ActivateRightPanelTab(crate::right_panel::RightPanelTab::Diff),
                window,
                cx,
            );
            let filter = shell.diff_filter_field.clone();
            shell.state.right_panel.diff.filter = "只读规划".to_owned();
            filter.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "只读规划", Some(1..4), window, cx);
                field.unmark_text(window, cx);
            });
            filter.read(cx).focus_handle(cx).focus(window, cx);
            let expected = recorded(&filter, cx);
            assert_eq!(expected.1, "只读规划");
            assert_eq!(expected.2, 1..4);
            assert_eq!(expected.3, None);
            switch_locale(shell, window, cx, "en-US");
            assert_eq!(
                recorded(&filter, cx),
                expected,
                "右栏过滤输入编辑态必须原样保留"
            );
            assert!(filter.read(cx).focus_handle(cx).is_focused(window));
        })
        .expect("切换语言并校验编辑态");
}

#[gpui::test]
fn locale_switch_keeps_accent_draft_focus_and_entity(cx: &mut TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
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
    draw(visual);
    reveal_in_settings(visual, "settings-accent-hex");
    let bounds = visual
        .debug_bounds("settings-accent-hex")
        .expect("增强色输入框可见");
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#FFFFFF");
    draw(visual);
    assert!(
        visual
            .debug_bounds("input-placeholder:legacy.e2.accent_hex_format")
            .is_none(),
        "非空草稿不得叠加占位文案"
    );
    let before = crate::settings::last_accent_field_for_test().expect("捕获增强色输入实体");
    handle
        .update(cx, |shell, window, cx| {
            assert_eq!(before.read(cx).text(), "#FFFFFF", "未应用草稿已写入");
            assert!(before.read(cx).focus_handle(cx).is_focused(window));
            let _ = shell;
        })
        .expect("校验切换前增强色编辑态");

    handle
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "en-US");
        })
        .expect("切换英文");
    draw(visual);
    while next().is_some() {}
    let after = crate::settings::last_accent_field_for_test().expect("重绘后捕获增强色输入实体");
    assert_eq!(
        after.entity_id(),
        before.entity_id(),
        "语言切换不得重建增强色输入实体"
    );
    handle
        .update(cx, |_, window, cx| {
            assert_eq!(after.read(cx).text(), "#FFFFFF", "未提交草稿必须逐字保留");
            assert!(
                after.read(cx).focus_handle(cx).is_focused(window),
                "切换语言后焦点必须仍在同一增强色输入实体"
            );
        })
        .expect("校验英文切换后的增强色输入态");
    assert!(
        visual
            .debug_bounds("input-placeholder:legacy.e2.accent_hex_format")
            .is_none(),
        "草稿仍在时不得出现占位重复层"
    );

    visual.simulate_keystrokes("enter");
    let recorded = next().expect("切换语言后仍可继续编辑并提交");
    let crate::daemon::WorkerRequest::Rpc(command) = recorded.operation else {
        panic!("应为偏好更新 RPC");
    };
    let soxu_protocol::RpcCommand::UpdatePreferences(preferences) = *command else {
        panic!("应为偏好更新");
    };
    assert_eq!(preferences.accent_preset, AccentPresetId::Custom);
    assert_eq!(preferences.custom_accent_hex, "#FFFFFF");

    // 非法草稿 + 焦点/实体保持：切换语言后仍显示错误、仍可继续编辑，Enter 不提交。
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#0ag");
    draw(visual);
    assert!(visual.debug_bounds("settings-accent-error").is_some());
    handle
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "zh-TW");
        })
        .expect("切换繁体");
    draw(visual);
    while next().is_some() {}
    let invalid = crate::settings::last_accent_field_for_test().expect("非法草稿后输入实体存在");
    assert_eq!(invalid.entity_id(), before.entity_id());
    handle
        .update(cx, |_, window, cx| {
            assert_eq!(invalid.read(cx).text(), "#0ag", "非法草稿必须原样保留");
            assert!(invalid.read(cx).focus_handle(cx).is_focused(window));
        })
        .expect("校验非法草稿保持");
    assert!(visual.debug_bounds("settings-accent-error").is_some());
    visual.simulate_keystrokes("enter");
    assert!(next().is_none(), "非法草稿提交不得发出偏好更新");
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#0aBcD9");
    draw(visual);
    visual.simulate_keystrokes("enter");
    let recorded = next().expect("修正后可提交合法颜色");
    let crate::daemon::WorkerRequest::Rpc(command) = recorded.operation else {
        panic!("应为偏好更新 RPC");
    };
    let soxu_protocol::RpcCommand::UpdatePreferences(preferences) = *command else {
        panic!("应为偏好更新");
    };
    assert_eq!(preferences.custom_accent_hex, "#0aBcD9");

    // 清空草稿后由渲染层显示当前语言占位；切换语言仍保留空态与焦点，无残留旧占位。
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_keystrokes("backspace");
    draw(visual);
    let empty = crate::settings::last_accent_field_for_test().expect("清空后输入实体存在");
    handle
        .update(cx, |_, _, cx| {
            assert!(empty.read(cx).text().is_empty());
        })
        .expect("确认草稿清空");
    assert!(
        visual
            .debug_bounds("input-placeholder:legacy.e2.accent_hex_format")
            .is_some(),
        "空值时显示动态占位层"
    );
    handle
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "en-US");
        })
        .expect("空态切换英文");
    draw(visual);
    let expected_placeholder =
        lookup_str("en-US", "legacy.e2.accent_hex_format").expect("英文占位词条存在");
    assert!(!expected_placeholder.is_empty());
    assert_eq!(
        crate::settings::last_accent_field_for_test()
            .expect("空态切换后实体存在")
            .entity_id(),
        before.entity_id(),
        "清空后切换语言仍复用同一实体"
    );
    assert!(
        visual
            .debug_bounds("input-placeholder:legacy.e2.accent_hex_format")
            .is_some(),
        "切换后占位层仍存在且仅由当前语言渲染"
    );
}

#[gpui::test]
fn empty_inputs_render_localized_placeholder_layer(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开设置");
    draw(visual);
    assert!(
        visual
            .debug_bounds("input-placeholder:legacy.shell.settings_search_placeholder")
            .is_some(),
        "空搜索框应显示动态占位层"
    );
    handle
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "en-US");
        })
        .expect("切换英文");
    draw(visual);
    assert!(
        visual
            .debug_bounds("input-placeholder:legacy.shell.settings_search_placeholder")
            .is_some(),
        "切换语言后占位层仍存在"
    );
    visual.simulate_keystrokes("x");
    draw(visual);
    assert!(
        visual
            .debug_bounds("input-placeholder:legacy.shell.settings_search_placeholder")
            .is_none(),
        "输入非空后不得叠加占位层"
    );
}
