//! 设置与提交在真实 GPUI 窗口中的交互回归。

use super::*;
use crate::daemon::{ConnectionState, DaemonConnection, WorkerRequest};
use crate::modals::CommitFile;
use crate::preview::PreviewTimeline;
use crate::timeline::model::TimelineSnapshot;
use crate::ui::views::WorkbenchHost;
use gpui::{EntityInputHandler, Focusable, TestAppContext};
use soxu_protocol::{CommitPreviewRequest, PermissionLevel, RpcCommand};

/// 同时派发真实 KeyDown / KeyUp，覆盖 GPUI 在释放时合成点击的路径。
fn press_key_with_release(visual: &mut gpui::VisualTestContext, key: &'static str) {
    let keystroke = gpui::Keystroke::parse(key).expect("解析按键");
    visual.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    visual.simulate_event(gpui::KeyUpEvent { keystroke });
}

#[gpui::test]
fn first_run_blocks_workbench_until_dismissed_and_replaces_settings(cx: &mut TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    // 守卫必须在开窗前一直存活：壳层可能在首帧才构造，提前释放会让首启失效。
    let _first_run = FirstRunFixture::enable();
    let viewport = gpui::size(px(1280.), px(720.));
    let handle = cx.open_window(viewport, super::super::WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    draw_modal(visual);
    let scrim = visual.debug_bounds("onboarding-scrim").expect("首启遮罩");
    assert!((scrim.size.width.as_f32() - viewport.width.as_f32()).abs() < 1.0);
    assert!((scrim.size.height.as_f32() - viewport.height.as_f32()).abs() < 1.0);
    assert!(visual.debug_bounds("soxu-dialog-panel").is_none());

    let sidebar_before = handle
        .update(cx, |shell, window, cx| {
            let host = shell.overlay_host.read(cx);
            assert!(matches!(host.layers.as_slice(), [Layer::Onboarding]));
            assert!(host.onboarding_focus().contains_focused(window, cx));
            let sidebar = shell.state.sidebar.visible;
            for action in [
                WorkbenchAction::OpenSettings,
                WorkbenchAction::OpenSearch,
                WorkbenchAction::OpenModal(ModalKind::Pairing),
                WorkbenchAction::ToggleInbox,
                WorkbenchAction::ToggleSidebar,
                WorkbenchAction::ToggleInspector,
            ] {
                shell.dispatch_workbench(action, window, cx);
            }
            sidebar
        })
        .expect("首启锁住壳层动作");
    let sidebar_button = visual
        .debug_bounds("titlebar-sidebar-toggle")
        .expect("底层侧栏按钮");
    visual.simulate_click(sidebar_button.center(), gpui::Modifiers::none());
    visual.simulate_keystrokes("ctrl-, ctrl-k ctrl-b");
    for key in ["tab", "tab", "shift-tab"] {
        visual.simulate_keystrokes(key);
        visual.run_until_parked();
        handle
            .update(cx, |shell, window, cx| {
                let host = shell.overlay_host.read(cx);
                assert!(host.onboarding_focus().contains_focused(window, cx));
            })
            .expect("Tab 焦点留在引导内");
    }
    handle
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.state.sidebar.visible, sidebar_before);
            assert!(!shell.state.settings().is_open());
            assert!(!shell.state.overlay.palette().is_open());
            assert!(!shell.state.overlay.modals().is_open());
            assert!(!shell.state.inbox_open);
            assert!(matches!(
                shell.overlay_host.read(cx).layers.as_slice(),
                [Layer::Onboarding]
            ));
        })
        .expect("指针和快捷键未打开第二层");

    visual.simulate_keystrokes("escape");
    draw_modal(visual);
    assert!(visual.debug_bounds("onboarding-scrim").is_none());
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSearch, window, cx);
            shell.dispatch_workbench(WorkbenchAction::SetSearchQuery("设置".into()), window, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(WorkbenchAction::ToggleInbox, window, cx);
            assert!(shell.state.settings().is_open());
            assert!(shell.state.overlay.palette().has_query());
            assert!(shell.state.inbox_open);
            shell.reopen_onboarding(window, cx);
            assert!(!shell.state.settings().is_open());
            assert!(!shell.state.overlay.palette().is_open());
            assert!(!shell.state.inbox_open);
            assert!(matches!(
                shell.overlay_host.read(cx).layers.as_slice(),
                [Layer::Onboarding]
            ));
        })
        .expect("重开引导替换已打开的覆盖层");
    draw_modal(visual);
    assert!(visual.debug_bounds("onboarding-scrim").is_some());
    assert!(visual.debug_bounds("soxu-dialog-panel").is_none());
    for _ in 0..3 {
        visual.simulate_keystrokes("enter");
        draw_modal(visual);
    }
    assert!(visual.debug_bounds("onboarding-scrim").is_none());
    handle
        .update(cx, |shell, window, _| {
            assert!(shell.focus_handles.settings.is_focused(window));
        })
        .expect("完成引导后还焦到设置入口");
}

#[gpui::test]
fn onboarding_shows_one_step_counter_and_platform_shortcut_labels(cx: &mut TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let _first_run = FirstRunFixture::enable();
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    draw_modal(visual);
    assert!(
        visual
            .debug_bounds("onboarding-step-counter:1 / 3")
            .is_some(),
        "首步只显示一组本地化步骤计数"
    );
    for _ in 0..2 {
        visual.simulate_keystrokes("enter");
        draw_modal(visual);
    }
    assert!(
        visual
            .debug_bounds("onboarding-step-counter:3 / 3")
            .is_some(),
        "末步计数应随步骤推进"
    );
    #[cfg(target_os = "macos")]
    let expected: [&'static str; 5] = [
        "onboarding-chord:⌘K",
        "onboarding-chord:⌘B",
        "onboarding-chord:⌘J",
        "onboarding-chord:⌘⏎",
        "onboarding-chord:Esc",
    ];
    #[cfg(not(target_os = "macos"))]
    let expected: [&'static str; 5] = [
        "onboarding-chord:Ctrl+K",
        "onboarding-chord:Ctrl+B",
        "onboarding-chord:Ctrl+J",
        "onboarding-chord:Ctrl+Enter",
        "onboarding-chord:Esc",
    ];
    for selector in expected {
        assert!(
            visual.debug_bounds(selector).is_some(),
            "快捷键符号应服从平台: {selector}"
        );
    }
    #[cfg(not(target_os = "macos"))]
    assert!(
        visual.debug_bounds("onboarding-chord:⌘K").is_none(),
        "非 macOS 不得显示 ⌘ 符号"
    );
}

#[gpui::test]
fn permission_chips_wrap_fit_and_preserve_selection(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(800.), px(480.)),
        super::super::WorkbenchShell::new,
    );
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(crate::settings::SettingsSection::Security),
                window,
                cx,
            );
        })
        .expect("在窄窗口打开安全设置");
    draw_modal(visual);
    let section = visual.debug_bounds("settings-section").expect("设置正文");
    let chips = [
        "settings-chip:默认权限档位:0:false",
        "settings-chip:默认权限档位:1:false",
        "settings-chip:默认权限档位:2:true",
        "settings-chip:默认权限档位:3:false",
        "settings-chip:默认权限档位:4:false",
        "settings-chip:默认权限档位:5:false",
    ]
    .map(|selector| visual.debug_bounds(selector).expect(selector));
    assert!(chips[5].origin.y > chips[0].origin.y, "权限胶囊应自动换行");
    for (index, chip) in chips.iter().enumerate() {
        assert!(chip.origin.x >= section.origin.x && chip.right() <= section.right());
        assert!(chip.origin.y >= section.origin.y && chip.bottom() <= section.bottom());
        assert!(chips[..index].iter().all(|other| !chip.intersects(other)));
    }
    visual.simulate_click(chips[1].center(), gpui::Modifiers::none());
    draw_modal(visual);
    assert!(
        visual
            .debug_bounds("settings-chip:默认权限档位:1:true")
            .is_some()
    );
    assert!(
        visual
            .debug_bounds("settings-chip:默认权限档位:2:false")
            .is_some()
    );
    let WorkerRequest::Rpc(command) = next().expect("切换权限应下发偏好").operation else {
        panic!("应为 RPC");
    };
    let RpcCommand::UpdatePreferences(preferences) = *command else {
        panic!("应为偏好更新");
    };
    assert_eq!(preferences.default_perm_mode, PermissionLevel::ReadOnly);
}

#[gpui::test]
fn settings_pairing_button_replaces_modal_and_returns_focus(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(crate::settings::SettingsSection::Remote),
                window,
                cx,
            );
        })
        .expect("打开移动遥控设置");
    draw_modal(visual);
    let button = visual
        .debug_bounds("settings-remote-pairing-open")
        .expect("设置中的配对按钮");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    draw_modal(visual);
    handle
        .update(cx, |shell, window, cx| {
            assert!(!shell.state.settings().is_open());
            assert_eq!(
                shell.state.overlay.modals().kind(),
                Some(ModalKind::Pairing)
            );
            assert_eq!(
                shell.overlay_host.read(cx).open_modal(),
                Some(ModalKind::Pairing)
            );
            assert!(
                shell
                    .pairing_field
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
        })
        .expect("配对取焦");
    visual.simulate_keystrokes("escape");
    draw_modal(visual);
    handle
        .update(cx, |shell, window, _| {
            assert!(!shell.state.overlay.modal_open());
            assert!(shell.focus_handles.settings.is_focused(window));
        })
        .expect("关闭配对后还焦设置齿轮");
}

#[gpui::test]
fn pairing_focused_placeholder_clears_caret(cx: &mut TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Pairing), window, cx);
        })
        .expect("打开配对弹窗");
    draw_modal(visual);
    handle
        .update(cx, |shell, window, cx| {
            assert!(
                shell
                    .pairing_field
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window),
                "配对输入框初始聚焦"
            );
        })
        .expect("确认焦点");
    let field = visual
        .debug_bounds("input-field:legacy.shell.pairing_placeholder")
        .expect("配对输入框容器");
    let placeholder = visual
        .debug_bounds("input-placeholder:legacy.shell.pairing_placeholder")
        .expect("配对占位层");
    let offset = placeholder.left().as_f32() - field.left().as_f32();
    let expected = soxu_ui::text_input::FOCUSED_PLACEHOLDER_INSET_PX;
    assert!(
        (offset - expected).abs() <= 0.51,
        "聚焦空态占位层必须让出插入符宽度与净距 {expected}px，实际偏移 {offset}px"
    );
    assert!(
        offset >= 3.5,
        "占位首字必须离开 1.5px 插入符与 2px 净距，实际 {offset}px"
    );
    assert!(placeholder.right() <= field.right(), "占位层不得溢出输入框");
}

fn draw_modal(visual: &mut gpui::VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

/// 设置分区可纵向滚动；行距改版后低处控件先滚动到完整可见再交互。
fn reveal_in_settings(visual: &mut gpui::VisualTestContext, selector: &'static str) {
    let pointer = visual
        .debug_bounds("settings-section")
        .expect("设置分区")
        .center();
    visual.simulate_mouse_move(pointer, None, gpui::Modifiers::none());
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
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        draw_modal(visual);
    }
    panic!("无法滚动至目标控件可见：{selector}");
}

#[gpui::test]
fn accent_editor_rejects_invalid_hex_and_applies_valid_hex(cx: &mut TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开外观设置");
    draw_modal(visual);
    reveal_in_settings(visual, "settings-accent-hex");
    let field = visual
        .debug_bounds("settings-accent-hex")
        .expect("Hex 输入框");
    visual.simulate_click(field.center(), gpui::Modifiers::none());
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#0ag");
    draw_modal(visual);
    assert!(visual.debug_bounds("settings-accent-error").is_some());
    let apply = visual
        .debug_bounds("settings-accent-apply")
        .expect("应用按钮");
    visual.simulate_click(apply.center(), gpui::Modifiers::none());
    assert!(next().is_none(), "非法输入不得发送偏好更新");
    visual.simulate_click(field.center(), gpui::Modifiers::none());
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#0aBcD9");
    draw_modal(visual);
    assert!(visual.debug_bounds("settings-accent-error").is_none());
    visual.simulate_keystrokes("enter");
    let recorded = next().expect("合法颜色已下发");
    let WorkerRequest::Rpc(command) = recorded.operation else {
        panic!("应为 RPC")
    };
    let RpcCommand::UpdatePreferences(preferences) = *command else {
        panic!("应为偏好更新")
    };
    assert_eq!(
        preferences.accent_preset,
        soxu_protocol::AccentPresetId::Custom
    );
    assert_eq!(preferences.custom_accent_hex, "#0aBcD9");
    draw_modal(visual);
    visual.simulate_keystrokes("ctrl-a");
    visual.simulate_input("#0ag");
    draw_modal(visual);
    assert!(
        visual.debug_bounds("settings-accent-error").is_some(),
        "应用后仍可从原输入焦点继续编辑"
    );
}

#[gpui::test]
fn font_dropdowns_are_operable_in_all_locales_at_800x480(cx: &mut TestAppContext) {
    use crate::settings::SettingsSection;
    use gpui::{Modifiers, MouseButton, point};
    use soxu_protocol::{CodeFontPresetId, UiFontPresetId};

    const UI_TRIGGER: &str = "dropdown-trigger:settings-ui-font";
    const UI_MENU: &str = "dropdown-options:settings-ui-font";
    const UI_LAST: &str = "dropdown-option:settings-ui-font:4";
    const CODE_TRIGGER: &str = "dropdown-trigger:settings-code-font";
    const CODE_MENU: &str = "dropdown-options:settings-code-font";
    const CODE_LAST: &str = "dropdown-option:settings-code-font:4";
    let viewport = gpui::size(px(800.), px(480.));
    let mods = Modifiers::none();
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    for locale in ["zh-CN", "zh-TW", "en-US"] {
        let handle = cx.open_window(viewport, super::super::WorkbenchShell::new);
        let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
        let (connection, mut next) = DaemonConnection::recording();
        handle
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                shell.daemon.status.state = ConnectionState::Online;
                shell.sync_preferences(
                    soxu_protocol::SoxuPreferences {
                        locale: locale.into(),
                        reduce_motion: true,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
                shell.dispatch_workbench(
                    WorkbenchAction::SelectSettingsSection(SettingsSection::Fonts),
                    window,
                    cx,
                );
            })
            .expect("打开字体分区");
        draw_modal(visual);
        let ui = visual.debug_bounds(UI_TRIGGER).expect("界面字体触发器");
        let elsewhere = point(ui.left() - px(8.), ui.center().y);
        visual.simulate_mouse_move(ui.center(), None, mods);
        visual.simulate_mouse_down(ui.center(), MouseButton::Right, mods);
        visual.simulate_mouse_up(ui.center(), MouseButton::Right, mods);
        visual.simulate_mouse_down(ui.center(), MouseButton::Left, mods);
        draw_modal(visual);
        assert!(
            visual.debug_bounds(UI_MENU).is_none(),
            "按下未释放不得打开：{locale}"
        );
        visual.simulate_mouse_move(elsewhere, MouseButton::Left, mods);
        visual.simulate_mouse_up(elsewhere, MouseButton::Left, mods);
        draw_modal(visual);
        assert!(
            visual.debug_bounds(UI_MENU).is_none(),
            "拖出不得打开：{locale}"
        );
        assert!(next().is_none(), "未选择不得提交偏好");

        press_key_with_release(visual, "space");
        draw_modal(visual);
        for bounds in [
            ui,
            visual.debug_bounds(UI_MENU).expect("键盘打开界面字体"),
            visual.debug_bounds(UI_LAST).expect("末项存在"),
        ] {
            assert!(bounds.left() >= px(0.) && bounds.right() <= viewport.width);
            assert!(bounds.top() >= px(0.) && bounds.bottom() <= viewport.height);
        }
        visual.simulate_keystrokes("end");
        draw_modal(visual);
        press_key_with_release(visual, "enter");
        draw_modal(visual);
        assert!(visual.debug_bounds(UI_MENU).is_none());
        assert!(visual.debug_bounds("focused-control").is_some());
        let (baseline, baseline_fonts) = handle
            .update(cx, |shell, _, cx| {
                let fonts = soxu_ui::theme::typography::current(cx);
                let preferences = shell.preferences.current();
                assert_eq!(preferences.ui_font_preset, UiFontPresetId::SystemSans);
                assert_eq!(fonts.ui_family.as_ref(), ".SystemUIFont");
                (preferences.clone(), fonts)
            })
            .expect("确认界面字体");
        assert_eq!(
            next().expect("界面选择应提交一次").operation,
            WorkerRequest::Rpc(Box::new(RpcCommand::UpdatePreferences(baseline.clone())))
        );

        reveal_in_settings(visual, CODE_TRIGGER);
        let ui = visual.debug_bounds(UI_TRIGGER).expect("界面字体触发器");
        let code = visual.debug_bounds(CODE_TRIGGER).expect("代码字体触发器");
        visual.simulate_click(ui.center(), mods);
        draw_modal(visual);
        visual.simulate_click(code.center(), mods);
        draw_modal(visual);
        assert!(visual.debug_bounds(UI_MENU).is_none());
        let menu = visual.debug_bounds(CODE_MENU).expect("只打开代码字体");
        let last = visual.debug_bounds(CODE_LAST).expect("代码字体末项存在");
        let above = menu.bottom() <= code.top() - px(3.);
        let below = menu.top() >= code.bottom() + px(3.);
        assert!(
            above || below,
            "下拉不盖住触发器：{locale}, {menu:?}, {code:?}"
        );
        if viewport.height - code.bottom() - px(12.) < menu.size.height {
            assert!(
                above,
                "下方放不下时必须向上翻转：{locale}, {menu:?}, {code:?}"
            );
        }
        for bounds in [menu, last] {
            assert!(bounds.left() >= px(8.) && bounds.right() <= viewport.width - px(8.));
            assert!(
                bounds.top() >= px(8.) && bounds.bottom() <= viewport.height - px(8.),
                "窗口安全边距：{locale}, {bounds:?}"
            );
        }
        visual.simulate_click(code.center(), mods);
        draw_modal(visual);
        assert!(
            visual.debug_bounds(CODE_MENU).is_none(),
            "二次点击只关闭：{locale}"
        );
        visual.simulate_click(code.center(), mods);
        draw_modal(visual);
        let outside = point(menu.left() - px(24.), code.center().y);
        visual.simulate_mouse_down(code.center(), MouseButton::Right, mods);
        visual.simulate_mouse_up(code.center(), MouseButton::Right, mods);
        visual.simulate_mouse_down(code.center(), MouseButton::Left, mods);
        visual.simulate_mouse_move(outside, MouseButton::Left, mods);
        visual.simulate_mouse_up(outside, MouseButton::Left, mods);
        draw_modal(visual);
        assert!(
            visual.debug_bounds(CODE_MENU).is_some(),
            "右键与拖出不得关闭或选择：{locale}"
        );
        visual.simulate_click(outside, mods);
        draw_modal(visual);
        assert!(
            visual.debug_bounds(CODE_MENU).is_none(),
            "点外关闭：{locale}"
        );
        for key in ["tab", "shift-tab"] {
            visual.simulate_click(code.center(), mods);
            draw_modal(visual);
            assert!(visual.debug_bounds(CODE_MENU).is_some());
            visual.simulate_keystrokes(key);
            draw_modal(visual);
            assert!(
                visual.debug_bounds(CODE_MENU).is_none(),
                "{key} 关闭下拉：{locale}"
            );
        }
        assert!(next().is_none(), "关闭、右键、拖出、移焦都不能发送偏好请求");
        visual.simulate_click(code.center(), mods);
        draw_modal(visual);
        visual.simulate_keystrokes("escape");
        draw_modal(visual);
        assert!(visual.debug_bounds(CODE_MENU).is_none());
        handle
            .update(cx, |shell, _, _| {
                assert!(shell.state.settings().is_open());
                assert_eq!(shell.state.settings().font_picker(), None);
            })
            .expect("首个 Esc 只关闭下拉");
        press_key_with_release(visual, "enter");
        draw_modal(visual);
        assert!(
            visual.debug_bounds(CODE_MENU).is_some(),
            "Esc 后焦点仍在代码字体触发器"
        );
        visual.simulate_click(last.center(), mods);
        draw_modal(visual);
        let expected = soxu_protocol::SoxuPreferences {
            code_font_preset: CodeFontPresetId::CascadiaCode,
            ..baseline.clone()
        };
        handle
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.preferences.current(), &expected);
                assert_eq!(
                    soxu_ui::theme::typography::current(cx).ui_family,
                    baseline_fonts.ui_family
                );
            })
            .expect("代码选择即时生效，不改变界面字体");
        let request = next().expect("代码选择应提交一次");
        assert_eq!(
            request.operation,
            WorkerRequest::Rpc(Box::new(RpcCommand::UpdatePreferences(expected)))
        );
        handle
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(
                    crate::daemon::DaemonUpdate::Response {
                        request_id: request.request_id,
                        outcome: crate::daemon::RequestOutcome::Failed(Box::new(
                            crate::daemon::transport_error("rejected", "retry"),
                        )),
                    },
                    window,
                    cx,
                );
                shell.flush_runtime_bindings(window, cx);
                assert_eq!(shell.preferences.current(), &baseline);
                assert_eq!(shell.state.settings().preferences(), &baseline);
                assert_eq!(soxu_ui::theme::typography::current(cx), baseline_fonts);
            })
            .expect("请求失败还原偏好、设置草稿和有效字体");
        assert!(next().is_none(), "回滚不得再次发送请求");
        visual.simulate_keystrokes("escape");
        draw_modal(visual);
        handle
            .update(cx, |shell, window, _| {
                assert!(!shell.state.settings().is_open());
                window.remove_window();
            })
            .expect("下拉已关闭时 Esc 关闭设置");
    }
}

#[gpui::test]
fn reset_all_restores_layout_motion_and_sends_defaults(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let (connection, mut next) = DaemonConnection::recording();
    let defaults = soxu_protocol::SoxuPreferences::default();
    let before = soxu_protocol::SoxuPreferences {
        locale: "en-US".into(),
        reduce_motion: !defaults.reduce_motion,
        left_sidebar_width: defaults.left_sidebar_width + 32,
        right_inspector_width: defaults.right_inspector_width + 32,
        ..defaults.clone()
    };
    let expected = soxu_protocol::SoxuPreferences {
        locale: before.locale.clone(),
        ..defaults
    };
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.sync_preferences(before, window, cx);
            shell.apply_settings_patch(crate::settings::SettingsPatch::ResetAll, window, cx);
            assert_eq!(shell.preferences.current(), &expected);
            assert_eq!(shell.state.settings().preferences(), &expected);
            assert_eq!(shell.state.reduce_motion, expected.reduce_motion);
            assert_eq!(
                shell.state.sidebar.width,
                f32::from(expected.left_sidebar_width)
            );
            assert_eq!(
                shell.state.inspector.width,
                f32::from(expected.right_inspector_width)
            );
        })
        .expect("从壳层应用设置复位");
    assert_eq!(
        next().expect("复位下发偏好").operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::UpdatePreferences(expected)))
    );
}

#[gpui::test]
fn typing_commit_summary_sends_preview_and_edit_discards_old_response(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.overlay_host.update(cx, |host, cx| {
                host.context.connected = true;
                host.layers.push(Layer::Modal(ModalKind::Commit, None));
                host.commit
                    .prepare("workbench", vec![CommitFile::new("src/lib.rs", 2, 1)]);
                assert!(!host.commit.can_preview());
                host.fields.commit_summary.update(cx, |field, cx| {
                    field.replace_text_in_range(None, "完善提交预演", window, cx);
                });
            });
        })
        .expect("输入真实提交简述");
    handle
        .update(cx, |shell, window, cx| {
            assert!(shell.overlay_host.read(cx).commit.can_preview());
            shell.preview_commit(window, cx);
        })
        .expect("生成预演");
    let outgoing = next().expect("预演已发出");
    assert_eq!(
        outgoing.operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::PreviewStructuredCommit(
            CommitPreviewRequest {
                workspace_id: "workbench".into(),
                selected_paths: vec!["src/lib.rs".into()],
                message: "✨ feat: 完善提交预演".into(),
            },
        )))
    );
    handle
        .update(cx, |shell, window, cx| {
            let field = shell.overlay_host.read(cx).fields.commit_summary.clone();
            field.update(cx, |field, cx| {
                field.replace_text_in_range(None, "补充", window, cx)
            });
        })
        .expect("预演在途时继续编辑");
    handle
        .update(cx, |shell, _, cx| {
            let request = shell.requests.context_of(&outgoing.request_id).cloned();
            shell.overlay_host.update(cx, |host, cx| {
                assert!(host.commit.preview.is_idle());
                assert!(!host.apply_failure(
                    crate::ui::requests::PendingRequestKind::CommitPreview,
                    request.as_ref(),
                    "旧预演失败",
                    cx
                ));
                assert!(host.commit.preview.is_idle());
                assert!(host.commit_execute_request().is_none());
            });
        })
        .expect("旧请求失败不能覆盖已编辑的草稿");
}

/// 提交正文占位文本字体族必须跟随全局 `TypographyConfig.ui_family`。
#[gpui::test]
fn commit_placeholder_font_family_follows_global_ui_family(cx: &mut TestAppContext) {
    use crate::theme::tokens::typography::FONT_SANS;
    use soxu_ui::theme::typography::{self as typography_config, TypographyConfig};

    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
    assert!(
        handle
            .update(cx, |shell, _, cx| {
                shell.overlay_host.update(cx, |host, cx| {
                    host.layers.push(Layer::Modal(ModalKind::Commit, None));
                    host.commit
                        .prepare("workbench", vec![CommitFile::new("src/lib.rs", 2, 1)]);
                    cx.notify();
                });
            })
            .is_ok(),
        "提交弹窗必须可挂载"
    );
    draw_modal(visual);
    assert_eq!(
        super::commit::last_rendered_commit_placeholder_family().as_deref(),
        Some(FONT_SANS),
        "默认态提交正文占位文本必须保持 FONT_SANS"
    );
    assert_eq!(
        crate::ui::input_refresh::last_rendered_placeholder_family().as_deref(),
        Some(FONT_SANS),
        "默认态 input_refresh 占位层必须保持 FONT_SANS"
    );

    cx.update(|app| {
        typography_config::set(
            TypographyConfig {
                ui_family: "IBM Plex Sans".into(),
                ..Default::default()
            },
            app,
        );
    });
    assert!(
        handle
            .update(cx, |shell, _, cx| {
                shell.overlay_host.update(cx, |_, cx| cx.notify());
                cx.notify();
            })
            .is_ok(),
        "提交弹窗必须可刷新"
    );
    draw_modal(visual);
    assert_eq!(
        super::commit::last_rendered_commit_placeholder_family().as_deref(),
        Some("IBM Plex Sans"),
        "切换全局界面字体后提交正文占位文本必须采用新的 ui_family"
    );
    assert_eq!(
        crate::ui::input_refresh::last_rendered_placeholder_family().as_deref(),
        Some("IBM Plex Sans"),
        "切换全局界面字体后 input_refresh 占位层必须采用新的 ui_family"
    );
}

#[test]
fn onboarding_reopen_and_completion_failures_carry_and_refresh_structured_sources() {
    use super::onboarding::OnboardingPanel;
    use crate::i18n::wave_e2_text as e2;
    use crate::i18n::{lookup_str, set_runtime_locale};
    use crate::settings::onboarding_store::OnboardingStore;

    set_runtime_locale("zh-CN");
    let mut panel = OnboardingPanel::with_store(OnboardingStore::new(None));
    let error = panel.reopen().expect("无目录时重开必须报错");
    assert_eq!(error, e2::ONBOARDING_RESET_FAILED.text());
    assert_eq!(
        panel.persist_error_source(),
        Some(crate::i18n::LocalizedSource::from_localized(
            e2::ONBOARDING_RESET_FAILED
        ))
    );
    let mut persisted = OnboardingPanel::with_store(OnboardingStore::in_memory());
    assert_eq!(persisted.reopen(), None);
    assert!(persisted.persist_error_text().is_none());
    assert!(persisted.persist_error_source().is_none());

    set_runtime_locale("en-US");
    panel.relocalize();
    assert_eq!(
        panel.persist_error_text(),
        Some(lookup_str("en-US", "legacy.e2.onboarding_reset_failed").expect("英文重置失败"))
    );
    assert!(
        !panel
            .persist_error_text()
            .unwrap_or_default()
            .chars()
            .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}'))
    );
    set_runtime_locale("zh-TW");
    panel.relocalize();
    assert_eq!(
        panel.persist_error_text(),
        Some(lookup_str("zh-TW", "legacy.e2.onboarding_reset_failed").expect("繁体重置失败"))
    );
    assert!(
        !panel
            .persist_error_text()
            .unwrap_or_default()
            .contains("引导"),
        "zh-TW 不得残留简体文案"
    );

    let mut completion = OnboardingPanel::with_store(OnboardingStore::new(None));
    let error = completion.skip().expect("无法落盘完成标记时必须报错");
    assert_eq!(error, e2::ONBOARDING_PERSIST_FAILED.text());
    assert_eq!(
        completion.persist_error_source(),
        Some(crate::i18n::LocalizedSource::from_localized(
            e2::ONBOARDING_PERSIST_FAILED
        ))
    );
    set_runtime_locale("en-US");
    completion.relocalize();
    assert_eq!(
        completion.persist_error_text(),
        Some(lookup_str("en-US", "legacy.e2.onboarding_persist_failed").expect("英文落盘失败"))
    );
    set_runtime_locale("zh-CN");
}
