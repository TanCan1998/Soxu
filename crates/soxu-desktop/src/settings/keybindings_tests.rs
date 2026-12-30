//! 快捷键持久化契约、冲突校验与偏好补丁回归。

use std::collections::BTreeMap;

use gpui::{Keystroke, OperatingSystem, PlatformInfo, PlatformTarget, TestAppContext};

use super::keybindings::{
    SEARCH_OPEN_ACTION, ShortcutRejection, install, is_recorded_search_chord, parse_stored_chord,
    search_chord, search_shortcut_label, serialize_chord, validate_search_chord,
};
use super::state::{SettingsDialog, SettingsPatch};

fn windows_info() -> PlatformInfo {
    PlatformInfo {
        os: OperatingSystem::Windows,
        target: PlatformTarget::Native,
    }
}

#[test]
fn settings_patch_preserves_none_and_explicitly_sets_or_clears_map() {
    let mut dialog = SettingsDialog::new();
    assert_eq!(dialog.preferences().keybindings, None);
    dialog.apply_patch(SettingsPatch::ToggleWarnUncommitted);
    assert_eq!(
        dialog.preferences().keybindings,
        None,
        "未修改快捷键时不得生成显式映射覆盖既有字段"
    );
    dialog.apply_patch(SettingsPatch::SearchShortcut(Some("ctrl+shift+p".into())));
    let map = dialog
        .preferences()
        .keybindings
        .as_ref()
        .expect("修改后必须显式下发映射");
    assert_eq!(
        map.get(SEARCH_OPEN_ACTION).map(String::as_str),
        Some("ctrl+shift+p")
    );
    assert_eq!(map.len(), 1);
    dialog.apply_patch(SettingsPatch::SearchShortcut(None));
    assert_eq!(
        dialog.preferences().keybindings,
        Some(BTreeMap::new()),
        "恢复默认必须显式下发空映射清空"
    );
    dialog.apply_patch(SettingsPatch::SearchShortcut(Some("ctrl+shift+p".into())));
    dialog.apply_patch(SettingsPatch::ResetAll);
    assert_eq!(dialog.preferences().keybindings, Some(BTreeMap::new()));
}

#[gpui::test]
fn chord_serialization_roundtrip_and_validation_conflicts(cx: &mut TestAppContext) {
    cx.set_platform_info(windows_info());
    cx.update(|app| {
        install(None, app);
    });
    let chord = Keystroke::parse("ctrl-shift-p").expect("合法组合");
    assert_eq!(serialize_chord(&chord), "ctrl+shift+p");
    assert_eq!(
        parse_stored_chord("ctrl+shift+p", OperatingSystem::Windows),
        Some(chord.clone())
    );
    cx.update(|app| {
        assert_eq!(validate_search_chord(&chord, app), Ok(()));
        let reserved = Keystroke::parse("ctrl-shift-a").expect("合法组合");
        assert_eq!(
            validate_search_chord(&reserved, app),
            Err(ShortcutRejection::Conflict),
            "必须拦截与选择器快捷键的冲突"
        );
        let missing_shift = Keystroke::parse("ctrl-p").expect("合法组合");
        assert_eq!(
            validate_search_chord(&missing_shift, app),
            Err(ShortcutRejection::Invalid)
        );
        let mut other = BTreeMap::new();
        other.insert("other.open".to_owned(), "ctrl+shift+p".to_owned());
        install(Some(&other), app);
        assert_eq!(
            validate_search_chord(&chord, app),
            Err(ShortcutRejection::Conflict),
            "必须拦截与已有用户快捷键的冲突"
        );
        let mut bindings = BTreeMap::new();
        bindings.insert(SEARCH_OPEN_ACTION.to_owned(), "ctrl+shift+p".to_owned());
        install(Some(&bindings), app);
        assert!(is_recorded_search_chord(&chord, app));
        assert_eq!(search_chord(app), Some(chord.clone()));
        assert_eq!(
            search_shortcut_label(app),
            chord.unparse(OperatingSystem::Windows)
        );
    });
}
