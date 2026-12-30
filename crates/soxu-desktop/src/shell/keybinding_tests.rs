//! Phase 2-B：设置页快捷键持久化与壳层热键分发回归。

use super::*;
use crate::daemon::{
    ConnectionState, DaemonConnection, DaemonStatus, RecordedRequest, WorkerRequest,
};
use crate::preview::PreviewTimeline;
use crate::settings::SettingsPatch;
use crate::timeline::model::TimelineSnapshot;
use crate::ui::views::WorkbenchHost;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use soxu_protocol::{DaemonFeatureSet, RpcCommand, SoxuPreferences};

fn mount(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<WorkbenchShell>,
    impl FnMut() -> Option<RecordedRequest> + use<>,
) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let (connection, next) = DaemonConnection::recording();
    window
        .update(cx, |shell, _, _| shell.connection = Some(connection))
        .expect("安装录制连接");
    (window, next)
}

fn take_preferences(next: &mut impl FnMut() -> Option<RecordedRequest>) -> SoxuPreferences {
    let request = next().expect("应下发 UpdatePreferences");
    match request.operation {
        WorkerRequest::Rpc(command) => match *command {
            RpcCommand::UpdatePreferences(preferences) => preferences,
            other => panic!("应为偏好更新，实际 {other:?}"),
        },
        other => panic!("应为 RPC，实际 {other:?}"),
    }
}

#[gpui::test]
fn shortcut_record_persists_explicit_map_and_dispatches_without_affecting_other_patches(
    cx: &mut TestAppContext,
) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = DaemonStatus {
                state: ConnectionState::Online,
                capabilities: Some(DaemonFeatureSet::disabled()),
                ..Default::default()
            };
            shell.apply_settings_patch(SettingsPatch::ToggleWarnUncommitted, window, cx);
        })
        .expect("修改无关偏好");
    let unrelated = take_preferences(&mut next);
    assert_eq!(
        unrelated.keybindings, None,
        "未改快捷键时必须保持既有 Option 字段为 None，不覆写远端绑定"
    );

    handle
        .update(cx, |shell, window, cx| {
            shell.apply_search_shortcut(Some("ctrl+shift+p".into()), window, cx);
            assert_eq!(
                shell
                    .preferences
                    .current()
                    .keybindings
                    .as_ref()
                    .and_then(|map| map.get("search.open"))
                    .map(String::as_str),
                Some("ctrl+shift+p"),
                "修改后即时生效到本地偏好"
            );
        })
        .expect("录入自定义快捷键");
    let saved = take_preferences(&mut next);
    assert_eq!(
        saved
            .keybindings
            .as_ref()
            .and_then(|map| map.get("search.open"))
            .map(String::as_str),
        Some("ctrl+shift+p"),
        "保存必须显式下发 Some(map)"
    );
    let chord = gpui::Keystroke::parse("ctrl-shift-p").expect("合法组合");
    let action = cx.update(|app| crate::shell::keys::workbench_shortcut(&chord, app));
    assert_eq!(action, Some(WorkbenchAction::OpenSearch));

    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-shift-p");
    visual.run_until_parked();
    handle
        .read_with(visual, |shell, _| {
            assert!(
                shell.state.overlay.palette().is_open(),
                "自定义快捷键必须立即打开命令面板"
            );
        })
        .expect("壳层触发自定义快捷键");
    handle
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseSearch, window, cx);
        })
        .expect("关闭命令面板");

    handle
        .update(cx, |shell, window, cx| {
            shell.apply_search_shortcut(None, window, cx);
            assert_eq!(
                shell.preferences.current().keybindings,
                Some(std::collections::BTreeMap::new()),
                "恢复默认必须显式清空映射"
            );
        })
        .expect("恢复默认快捷键");
    let reset = take_preferences(&mut next);
    assert_eq!(
        reset.keybindings,
        Some(std::collections::BTreeMap::new()),
        "重置必须下发 Some({{}}) 而非 None"
    );
    let action = cx.update(|app| crate::shell::keys::workbench_shortcut(&chord, app));
    assert_eq!(action, None, "重置后自定义组合必须失效");
    visual.simulate_keystrokes("ctrl-shift-p");
    visual.run_until_parked();
    handle
        .read_with(visual, |shell, _| {
            assert!(!shell.state.overlay.palette().is_open());
        })
        .expect("重置后不再触发自定义快捷键");
    let default_chord = gpui::Keystroke::parse("ctrl-k").expect("默认搜索键");
    assert_eq!(
        cx.update(|app| crate::shell::keys::workbench_shortcut(&default_chord, app)),
        Some(WorkbenchAction::OpenSearch),
        "恢复默认后内建 Ctrl+K 必须继续可用"
    );
}

#[gpui::test]
fn settings_shortcut_recorder_writes_through_to_preferences_map(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = DaemonStatus {
                state: ConnectionState::Online,
                capabilities: Some(DaemonFeatureSet::disabled()),
                ..Default::default()
            };
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(crate::settings::SettingsSection::Shortcuts),
                window,
                cx,
            );
        })
        .expect("打开快捷键设置");
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
    let recorder = visual
        .debug_bounds("settings-search-recorder")
        .expect("快捷键录制控件");
    visual.simulate_click(recorder.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-shift-p");
    visual.run_until_parked();
    let saved = take_preferences(&mut next);
    assert_eq!(
        saved
            .keybindings
            .as_ref()
            .and_then(|map| map.get("search.open"))
            .map(String::as_str),
        Some("ctrl+shift+p")
    );
    handle
        .read_with(visual, |shell, cx| {
            assert!(crate::settings::is_recorded_search_chord(
                &gpui::Keystroke::parse("ctrl-shift-p").expect("合法组合"),
                cx
            ));
            assert!(shell.state.settings().is_open());
        })
        .expect("录制后快捷键立即生效");
    let reset = visual
        .debug_bounds("settings-search-reset")
        .expect("恢复默认按钮");
    visual.simulate_click(reset.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    let cleared = take_preferences(&mut next);
    assert_eq!(cleared.keybindings, Some(std::collections::BTreeMap::new()));
}

#[gpui::test]
fn focused_input_receives_plain_letters_even_with_reserved_legacy_bindings(
    cx: &mut TestAppContext,
) {
    let (handle, _next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = DaemonStatus {
                state: ConnectionState::Online,
                capabilities: Some(DaemonFeatureSet::disabled()),
                ..Default::default()
            };
            let mut legacy = std::collections::BTreeMap::new();
            legacy.insert("search.open".into(), "ctrl-shift-a".into());
            legacy.insert("other.open".into(), "ctrl-shift-p".into());
            crate::settings::install_keybindings(Some(&legacy), cx);
            shell.sync_chrome(cx);
            // 安装层已拒绝保留组合；再绕过安装入口写入脏全局，验证分发守卫。
            let mut dirty = std::collections::BTreeMap::new();
            dirty.insert(
                "search.open".into(),
                gpui::Keystroke::parse("p").expect("裸字母"),
            );
            dirty.insert(
                "other.open".into(),
                gpui::Keystroke::parse("ctrl-shift-p").expect("冲突组合"),
            );
            cx.set_global(crate::settings::WorkspaceShortcuts::unvalidated(dirty));
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
            shell.dispatch_workbench(
                WorkbenchAction::SelectSettingsSection(crate::settings::SettingsSection::Shortcuts),
                window,
                cx,
            );
        })
        .expect("拒绝旧偏好与脏全局");
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
    let bounds = visual
        .debug_bounds("settings-search-recorder")
        .expect("设置中的输入控件");
    visual.simulate_click(bounds.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    for ch in ['p', 'a', 'n'] {
        let raw: &'static str = match ch {
            'p' => "p",
            'a' => "a",
            _ => "n",
        };
        let mut key = gpui::Keystroke::parse(raw).expect("普通字符");
        key.key_char = Some(ch.to_string());
        visual.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: key,
                    is_held: false,
                    prefer_character_input: true,
                }),
                cx,
            )
        });
    }
    visual.run_until_parked();
    handle
        .read_with(visual, |shell, _| {
            assert!(
                !shell.state.overlay.palette().is_open(),
                "聚焦输入框时裸字母不得触发搜索"
            );
        })
        .expect("普通字符不被劫持");
    let mut conflict = gpui::Keystroke::parse("ctrl-shift-p").expect("冲突组合");
    conflict.key_char = Some("p".into());
    visual.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: conflict,
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        )
    });
    handle
        .read_with(visual, |shell, _| {
            assert!(
                !shell.state.overlay.palette().is_open(),
                "脏全局冲突映射不得打开面板"
            );
        })
        .expect("保留组合不被劫持");
    cx.update(|app| crate::settings::install_keybindings(None, app));
}
