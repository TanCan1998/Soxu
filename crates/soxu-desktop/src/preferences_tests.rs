use super::*;
use soxu_ui::Palette;

#[test]
fn only_real_changes_are_reported() {
    let mut store = PreferencesStore::new(None);
    let mut i18n = I18n::new();
    let first = store.apply_locale(&mut i18n);
    let again = store.apply_locale(&mut i18n);
    assert!(first ^ again, "同一语言第二次应用必须短路");
    assert_eq!(i18n.active_locale(), "zh-CN");
}

#[test]
fn malformed_custom_accent_falls_back_to_default() {
    let preferences = SoxuPreferences {
        accent_preset: AccentPresetId::Custom,
        custom_accent_hex: "not-a-color".to_owned(),
        ..SoxuPreferences::default()
    };
    assert_eq!(
        resolve_accent(&preferences, true),
        AccentPreset::Emerald.dark()
    );
    assert_eq!(
        resolve_accent(
            &SoxuPreferences {
                custom_accent_hex: "#0af".to_owned(),
                ..preferences
            },
            false
        ),
        parse_hex("#00aaff").expect("合法十六进制")
    );
}

#[test]
fn typography_maps_every_preference_field() {
    let preferences = SoxuPreferences {
        ui_font_preset: UiFontPresetId::LxgwWenkai,
        ui_font_size: 16,
        code_font_size: 13,
        code_follows_ui: false,
        ui_line_height: soxu_protocol::LineHeightMode::Relaxed,
        ..SoxuPreferences::default()
    };
    let config = typography(&preferences);
    assert_eq!(config.ui_family.as_ref(), "LXGW WenKai");
    assert_eq!(config.ui_size_px, 16.0);
    assert_eq!(config.code_size_px, 13.0);
    assert_eq!(config.ui_line_height, 1.6);
    assert_eq!(config.effective_code_family().as_ref(), "JetBrains Mono");
}

#[test]
fn ui_font_selects_first_installed_family_without_changing_preset() {
    let families =
        ["Noto Sans SC", "inter", "LXGW WenKai", "LXGW WenKai Screen"].map(str::to_owned);
    let default = UiFontPresetId::InterNoto;
    assert_eq!(installed_ui_family(default, &families), "Inter");
    assert_eq!(installed_ui_family(default, &families[..1]), "Noto Sans SC");
    assert_eq!(installed_ui_family(default, &[]), ".SystemUIFont");
    assert_eq!(
        installed_ui_family(UiFontPresetId::LxgwWenkai, &families),
        "LXGW WenKai Screen"
    );
    assert_eq!(
        installed_ui_family(UiFontPresetId::SystemSans, &families),
        ".SystemUIFont"
    );
}

#[test]
fn offline_roundtrip_uses_isolated_directory() {
    let dir = std::env::temp_dir().join(format!(
        "soxu-preferences-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let path = dir.join("preferences.json");
    let mut store = PreferencesStore::new(Some(dir.clone()));
    store.current.ui_font_size = 15;
    store.current.ui_font_preset = UiFontPresetId::IbmPlexNoto;
    store.current.code_follows_ui = true;
    store.current.code_font_preset = soxu_protocol::CodeFontPresetId::MapleMono;
    let families = ["IBM Plex Sans", "Maple Mono"].map(str::to_owned);
    let original = resolved_typography(store.current(), &families);
    assert!(store.persist());
    let mut reloaded = PreferencesStore::new(Some(dir.clone()));
    reloaded.load();
    assert_eq!(
        reloaded.current(),
        store.current(),
        "落盘保存预设身份而不是解析族"
    );
    let config = resolved_typography(reloaded.current(), &families);
    assert_eq!(config, original);
    assert_eq!(config.effective_code_family().as_ref(), "IBM Plex Sans");
    assert_eq!(config.code_family.as_ref(), "Maple Mono");
    let no_mono = resolved_typography(reloaded.current(), &families[..1]);
    assert_eq!(no_mono.code_family.as_ref(), ".SystemUIFont");
    let mut independent = reloaded.current().clone();
    independent.code_follows_ui = false;
    let config = resolved_typography(&independent, &families);
    assert_eq!(config.effective_code_family().as_ref(), "Maple Mono");
    let first = std::fs::read(&path).expect("首次写入存在");
    assert!(reloaded.persist(), "二次写入必须成功");
    let second = std::fs::read(&path).expect("二次写入存在");
    assert_eq!(first, second, "同值重复写入必须字节稳定");
    assert!(dir.join("preferences.json").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn unwritable_directory_reports_failure() {
    let dir = std::env::temp_dir().join(format!(
        "soxu-preferences-missing-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut store = PreferencesStore::new(Some(dir.join("nested")));
    store.current.locale = "en-US".to_owned();
    // 父路径被普通文件占位：目录无法建立，必须返回 false 而非静默成功。
    std::fs::create_dir_all(&dir).expect("夹具目录");
    std::fs::write(dir.join("nested"), b"occupied").expect("占位文件");
    assert!(!store.persist(), "不可写目录必须如实报错");
    assert!(
        !PreferencesStore::new(None).persist(),
        "无目录时不得声称已保存"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn material_changes_reapply_theme_state_and_short_circuit_idempotent(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{px, size};
    use soxu_ui::SurfaceMaterial as UiMaterial;
    use soxu_ui::theme::palette::AccentPreset;

    struct Probe;
    impl gpui::Render for Probe {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }
    cx.update(|cx| {
        soxu_ui::init(cx);
    });
    let window = cx.open_window(size(px(400.0), px(300.0)), |_, _| Probe);
    window
        .update(cx, |_, window, cx| {
            let mut store = PreferencesStore::new(None);
            store.current.surface_material = soxu_protocol::SurfaceMaterial::MicaAlt;
            store.current.accent_preset = AccentPresetId::Ocean;
            assert!(store.apply_theme(window, cx), "首次材质应用必须生效");
            let ocean_dark = AccentPreset::Ocean.dark();
            let state = soxu_ui::theme::state::current(cx);
            assert_eq!(state.material, UiMaterial::MicaAlt);
            assert_eq!(
                state.palette(),
                Palette::dark()
                    .with_material(UiMaterial::MicaAlt)
                    .with_accent(ocean_dark)
            );
            assert_eq!(
                store.applied().theme.as_ref().map(|(_, _, _, m)| *m),
                Some(UiMaterial::MicaAlt)
            );
            assert!(
                !store.apply_theme(window, cx),
                "同一材质与主题重复应用必须短路，不触发额外刷新"
            );

            store.current.surface_material = soxu_protocol::SurfaceMaterial::Acrylic;
            assert!(store.apply_theme(window, cx), "切换到亚克力必须生效");
            let state = soxu_ui::theme::state::current(cx);
            assert_eq!(state.material, UiMaterial::Acrylic);
            assert_eq!(
                state.palette(),
                Palette::dark()
                    .with_material(UiMaterial::Acrylic)
                    .with_accent(ocean_dark),
                "材质切换不得丢失自定义强调色"
            );

            store.current.surface_material = soxu_protocol::SurfaceMaterial::Solid;
            assert!(store.apply_theme(window, cx), "切回纯净纯黑必须生效");
            let state = soxu_ui::theme::state::current(cx);
            assert_eq!(state.material, UiMaterial::Solid);
            assert_eq!(
                state.palette(),
                Palette::dark().with_accent(ocean_dark),
                "Solid 恢复不透明纯色色板"
            );
        })
        .expect("测试窗口可用");
}

#[gpui::test]
fn startup_theme_snapshot_marks_applied_and_skips_first_duplicate_refresh(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{px, size};
    use soxu_ui::SurfaceMaterial as UiMaterial;

    struct Probe;
    impl gpui::Render for Probe {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }
    cx.update(soxu_ui::init);
    let window = cx.open_window(size(px(400.0), px(300.0)), |_, _| Probe);
    window
        .update(cx, |_, window, cx| {
            let mut store = PreferencesStore::new(None);
            store.current.surface_material = soxu_protocol::SurfaceMaterial::MicaAlt;
            store.current.accent_preset = AccentPresetId::Ocean;
            store.mark_startup_theme_applied(window);
            assert_eq!(
                store.applied().theme.as_ref().map(|(_, _, _, m)| *m),
                Some(UiMaterial::MicaAlt),
                "启动快照必须记录已应用的初始材质"
            );
            assert!(
                !store.apply_theme(window, cx),
                "启动已装配的主题不得在首帧重复 set_background_appearance + refresh"
            );
            store.current.surface_material = soxu_protocol::SurfaceMaterial::Acrylic;
            assert!(
                store.apply_theme(window, cx),
                "启动后真实切换材质仍必须生效"
            );
        })
        .expect("测试窗口可用");
}

#[test]
fn startup_preferences_default_to_mica_alt_and_assemble_theme_state() {
    use gpui::WindowAppearance;
    use soxu_ui::SurfaceMaterial as UiMaterial;

    let defaults = load_startup_preferences(None);
    assert_eq!(
        defaults.surface_material,
        soxu_protocol::SurfaceMaterial::MicaAlt
    );
    assert_eq!(defaults.theme_mode, soxu_protocol::ThemeMode::Dark);

    let state = startup_theme(&defaults, WindowAppearance::Dark);
    assert_eq!(state.preference, ThemeMode::Dark);
    assert_eq!(state.material, UiMaterial::MicaAlt);
    assert_eq!(
        state.palette(),
        Palette::dark().with_material(UiMaterial::MicaAlt)
    );

    let mut light = defaults.clone();
    light.theme_mode = soxu_protocol::ThemeMode::Light;
    light.surface_material = soxu_protocol::SurfaceMaterial::Acrylic;
    light.accent_preset = AccentPresetId::Ocean;
    let state = startup_theme(&light, WindowAppearance::Dark);
    assert_eq!(state.preference, ThemeMode::Light);
    assert_eq!(state.material, UiMaterial::Acrylic);
    assert_eq!(
        state.palette(),
        Palette::light()
            .with_material(UiMaterial::Acrylic)
            .with_accent(soxu_ui::theme::palette::AccentPreset::Ocean.light())
    );

    for (protocol, ui) in [
        (soxu_protocol::SurfaceMaterial::Solid, UiMaterial::Solid),
        (soxu_protocol::SurfaceMaterial::Mica, UiMaterial::Mica),
        (soxu_protocol::SurfaceMaterial::MicaAlt, UiMaterial::MicaAlt),
        (soxu_protocol::SurfaceMaterial::Acrylic, UiMaterial::Acrylic),
    ] {
        assert_eq!(ui_material(protocol), ui);
        assert_eq!(protocol_material(ui), protocol);
    }
}

#[test]
fn keybindings_roundtrip_preserves_explicit_mapping_and_empty_clear() {
    use std::collections::BTreeMap;
    let dir = tempfile::tempdir().expect("隔离偏好目录");
    let path = dir.path().to_path_buf();
    let mut store = PreferencesStore::new(Some(path.clone()));
    let mut bindings = BTreeMap::new();
    bindings.insert("search.open".to_owned(), "ctrl+shift+p".to_owned());
    store.current.keybindings = Some(bindings.clone());
    assert!(store.persist());
    let mut reloaded = PreferencesStore::new(Some(path.clone()));
    reloaded.load();
    assert_eq!(reloaded.current().keybindings, Some(bindings));
    store.current.keybindings = Some(BTreeMap::new());
    assert!(store.persist());
    let mut cleared = PreferencesStore::new(Some(path));
    cleared.load();
    assert_eq!(
        cleared.current().keybindings,
        Some(BTreeMap::new()),
        "显式空映射必须落盘为 Some({{}})，不能被回落成 None"
    );
}
