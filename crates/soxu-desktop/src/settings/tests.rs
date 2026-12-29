//! 设置模型与状态机的回归测试。

use super::model::{
    ACCENT_PRESET_COUNT, COMMAND_TIMEOUT_CHOICES_SECS, DIALOG_HEIGHT_PX, DIALOG_WIDTH_PX,
    LOCALE_PRESETS, MOBILE_ROW_HEIGHT_PX, NAV_WIDTH_PX, PROBE_INTERVAL_CHOICES_SECS,
    REMOTE_IDLE_LOCK_CHOICES_MIN, SECTION_COUNT, SettingsGeometry, SettingsLayout, SettingsSection,
    UI_FONT_SIZE_RANGE, code_preset, theme_mode_label,
};
use super::state::{SettingsDialog, SettingsPatch};
use crate::focus::{FocusDecision, FocusLayer};
use crate::font::CodeFontPreset;
use crate::tokens::sizing;

#[test]
fn sections_match_design_table() {
    assert_eq!(SettingsSection::ALL.len(), SECTION_COUNT);
    let expected = [
        ("外观与主题", "palette"),
        ("字体与排版", "type"),
        ("代理与路由器", "cpu"),
        ("工作区与 Git", "git-branch"),
        ("安全与审批红线", "shield-alert"),
        ("移动遥控与配对", "smartphone"),
        ("快捷键与关于", "keyboard"),
    ];
    for (index, (label, icon)) in expected.iter().enumerate() {
        let section = SettingsSection::ALL[index];
        assert_eq!(section.label(), *label);
        assert_eq!(section.icon(), *icon);
        assert_eq!(section.ordinal(), index + 1);
        assert!(!section.fields().is_empty(), "{label} 应有细化配置项");
    }
}

#[test]
fn navigation_cycles_and_activates() {
    let mut dialog = SettingsDialog::new();
    assert_eq!(dialog.active_section(), SettingsSection::Appearance);
    dialog.navigate(1);
    assert_eq!(dialog.active_section(), SettingsSection::Fonts);
    dialog.navigate(-1);
    assert_eq!(dialog.active_section(), SettingsSection::Appearance);
    dialog.navigate(-1);
    assert_eq!(dialog.active_section(), SettingsSection::Shortcuts);
    dialog.activate(SettingsSection::Security);
    assert_eq!(dialog.active_section(), SettingsSection::Security);
}

#[test]
fn search_filters_sections_and_fields() {
    let mut dialog = SettingsDialog::new();
    assert_eq!(dialog.filtered_sections().len(), SECTION_COUNT);
    dialog.set_query("字体");
    assert_eq!(dialog.filtered_sections(), vec![SettingsSection::Fonts]);
    dialog.set_query("探测间隔");
    assert_eq!(dialog.filtered_sections(), vec![SettingsSection::Agents]);
    dialog.set_query("zzz");
    assert!(dialog.filtered_sections().is_empty());
}

#[test]
fn keyboard_navigation_respects_filter() {
    let mut dialog = SettingsDialog::new();
    dialog.navigate(1);
    assert_eq!(dialog.active_section(), SettingsSection::Fonts);

    dialog.set_query("自动");
    let visible = dialog.filtered_sections();
    assert!(visible.len() >= 2, "「自动」应命中多个分区：{visible:?}");
    dialog.activate(visible[0]);
    dialog.navigate(1);
    assert_eq!(dialog.active_section(), visible[1]);

    dialog.set_query("zzz");
    dialog.activate(SettingsSection::Appearance);
    dialog.navigate(1);
    assert_eq!(dialog.active_section(), SettingsSection::Fonts);

    dialog.set_query("探测间隔");
    dialog.activate(SettingsSection::Appearance);
    dialog.navigate(1);
    assert_eq!(dialog.active_section(), SettingsSection::Agents);
}

#[test]
fn geometry_switches_at_640() {
    let desktop = SettingsGeometry::for_window(1280.0);
    assert_eq!(desktop.layout, SettingsLayout::Desktop);
    assert_eq!(desktop.width, DIALOG_WIDTH_PX);
    assert_eq!(desktop.height, DIALOG_HEIGHT_PX);
    assert_eq!(desktop.nav_width, NAV_WIDTH_PX);
    assert_eq!(desktop.row_height(), sizing::SIDEBAR_ROW_HEIGHT_PX);

    let mobile = SettingsGeometry::for_window(639.0);
    assert_eq!(mobile.layout, SettingsLayout::MobileDrawer);
    assert_eq!(mobile.width, 639.0);
    assert!(mobile.row_height() >= 44.0);
    assert_eq!(MOBILE_ROW_HEIGHT_PX, sizing::TOUCH_HIT_MIN_PX);
    assert_eq!(
        SettingsGeometry::for_window(640.0).layout,
        SettingsLayout::Desktop
    );
}

#[test]
fn open_captures_and_escape_restores_focus() {
    let mut dialog = SettingsDialog::new();
    assert!(!dialog.is_open());
    assert_eq!(
        dialog.push_layer(FocusLayer::ComposerInput),
        FocusDecision::Allowed
    );
    assert!(dialog.open_dialog());
    assert!(!dialog.open_dialog(), "重复打开应被拒绝");
    assert_eq!(
        dialog.push_layer(FocusLayer::ReviewDiff),
        FocusDecision::RejectedModalLock
    );
    assert!(dialog.handle_escape());
    assert_eq!(dialog.effective_context(), "ComposerInput");
    assert!(!dialog.handle_escape());
}

#[test]
fn escape_without_previous_layer_falls_back_to_global() {
    let mut dialog = SettingsDialog::new();
    assert!(dialog.open_dialog());
    assert!(dialog.handle_escape());
    assert_eq!(dialog.effective_context(), "WorkbenchGlobal");
}

#[test]
fn font_size_clamping_and_tab_cycle() {
    let mut dialog = SettingsDialog::new();
    assert_eq!(dialog.set_ui_font_size(9), UI_FONT_SIZE_RANGE.0);
    assert_eq!(dialog.set_ui_font_size(99), UI_FONT_SIZE_RANGE.1);
    assert_eq!(dialog.cycle_tab_size(), 4);
    assert_eq!(dialog.cycle_tab_size(), 2);
}

#[test]
fn code_font_follows_ui_toggle() {
    let mut dialog = SettingsDialog::new();
    assert!(dialog.code_font_picker_enabled());
    assert_eq!(
        dialog.effective_code_family(),
        CodeFontPreset::JetBrainsMono.primary_family()
    );
    dialog.preferences_for_test().code_follows_ui = true;
    assert!(!dialog.code_font_picker_enabled());
    assert_eq!(dialog.effective_code_family(), "Inter");
}

#[gpui::test]
fn ligatures_row_has_no_persistence_only_description(cx: &mut gpui::TestAppContext) {
    use crate::i18n::wave_e2_text as e2;
    use gpui::{Context, IntoElement, ParentElement as _, Render, Styled, Window, div, px};
    use soxu_ui::components::Switch;

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(700.0))
                .flex()
                .flex_col()
                .child(super::sections::fonts::ligatures_row(true, |_, _, _| {}))
                .child(super::model::field_row(
                    "reference-ligatures",
                    e2::SETTING_LIGATURES,
                    Some(e2::PERSISTENCE_ONLY),
                    Switch::new(
                        "reference-ligatures-switch",
                        e2::SETTING_LIGATURES.to_string(),
                        true,
                    ),
                ))
        }
    }
    let (_, visual) = cx.add_window_view(|_, _| Host);
    visual.run_until_parked();
    let actual = visual
        .debug_bounds("setting-row-label:连字")
        .expect("连字设置行必须渲染");
    let reference = visual
        .debug_bounds("setting-row-label:reference-ligatures")
        .expect("仅持久化参考行必须渲染");
    assert!(
        actual.size.height < reference.size.height,
        "连字设置不应保留仅持久化说明"
    );
}

#[gpui::test]
fn code_preview_applies_ligatures_to_the_rendered_style(cx: &mut gpui::TestAppContext) {
    use gpui::Styled;
    cx.update(|cx| {
        for enabled in [true, false] {
            let fonts = soxu_ui::TypographyConfig {
                code_ligatures: enabled,
                ..Default::default()
            };
            soxu_ui::theme::typography::set(fonts, cx);
            let mut preview = super::sections::fonts::code_preview(cx);
            let features = preview
                .style()
                .text
                .font_features
                .as_ref()
                .expect("代码样张必须设置连字");
            assert_eq!(
                features.tag_value_list(),
                &[
                    ("calt".into(), u32::from(enabled)),
                    ("liga".into(), u32::from(enabled))
                ]
            );
        }
    });
}

#[test]
fn font_pickers_are_exclusive_and_following_preserves_the_independent_choice() {
    use super::state::FontPicker;
    use soxu_protocol::CodeFontPresetId;

    let mut dialog = SettingsDialog::new();
    dialog.activate(SettingsSection::Fonts);
    assert!(!dialog.set_font_picker(FontPicker::Interface, true));
    assert!(dialog.open_dialog());
    assert!(dialog.set_font_picker(FontPicker::Interface, true));
    assert!(dialog.set_font_picker(FontPicker::Code, true));
    assert!(!dialog.set_font_picker(FontPicker::Interface, false));
    assert_eq!(dialog.font_picker(), Some(FontPicker::Code));
    dialog.apply_patch(SettingsPatch::CodeFontPreset(CodeFontPresetId::FiraCode));
    dialog.toggle_code_follows_ui();
    assert_eq!(dialog.font_picker(), None);
    assert!(!dialog.set_font_picker(FontPicker::Code, true));
    dialog.apply_patch(SettingsPatch::CodeFontPreset(
        CodeFontPresetId::CascadiaCode,
    ));
    dialog.toggle_code_follows_ui();
    assert_eq!(dialog.effective_code_family(), "Fira Code");
    assert!(dialog.set_font_picker(FontPicker::Interface, true));
    dialog.activate(SettingsSection::Appearance);
    assert_eq!(dialog.font_picker(), None);
    dialog.activate(SettingsSection::Fonts);
    assert!(dialog.set_font_picker(FontPicker::Code, true));
    dialog.close_dialog();
    assert_eq!(dialog.font_picker(), None);
}

#[test]
fn patches_change_every_persisted_field() {
    let mut dialog = SettingsDialog::new();
    dialog.apply_patch(SettingsPatch::TabSize(4));
    dialog.apply_patch(SettingsPatch::ProbeInterval(30));
    dialog.apply_patch(SettingsPatch::CommandTimeout(0));
    dialog.apply_patch(SettingsPatch::RemoteIdleLock(15));
    dialog.apply_patch(SettingsPatch::ToggleLineNumbers);
    dialog.apply_patch(SettingsPatch::ToggleWordWrap);
    dialog.apply_patch(SettingsPatch::ToggleLigatures);
    dialog.apply_patch(SettingsPatch::ToggleAutoCheckpoint);
    dialog.apply_patch(SettingsPatch::ToggleSharedCargoTarget);
    dialog.apply_patch(SettingsPatch::ToggleWarnUncommitted);
    dialog.apply_patch(SettingsPatch::ToggleCommitEmojiPrefix);
    dialog.apply_patch(SettingsPatch::ToggleRedactHome);
    dialog.apply_patch(SettingsPatch::ToggleLanRemote);
    dialog.apply_patch(SettingsPatch::CodeFontSize(99));
    dialog.apply_patch(SettingsPatch::DefaultBranch("  ".to_owned()));
    let preferences = dialog.preferences();
    assert_eq!(preferences.tab_size, 4);
    assert_eq!(preferences.probe_interval_sec, 30);
    assert_eq!(preferences.command_timeout_sec, 0);
    assert_eq!(preferences.remote_idle_lock_min, 15);
    assert!(!preferences.show_line_numbers, "默认已开启，切换后应为关");
    assert!(preferences.code_word_wrap);
    assert!(!preferences.code_ligatures);
    assert!(!preferences.auto_checkpoint);
    assert!(!preferences.redact_home_path, "默认开启脱敏，切换后应为关");
    assert_eq!(preferences.code_font_size, 17, "越界字号必须钳制");
    assert_eq!(
        preferences.default_branch,
        SoxuPreferencesDefault::branch(),
        "空分支名不得写入"
    );
    assert!(dialog.validate().is_empty(), "补丁后仍应全部合法");
}

#[test]
fn reset_all_keeps_locale_and_restores_defaults() {
    let mut dialog = SettingsDialog::new();
    dialog.set_locale_preference("en-US");
    dialog.apply_patch(SettingsPatch::TabSize(4));
    dialog.apply_patch(SettingsPatch::ResetAll);
    let preferences = dialog.preferences();
    assert_eq!(preferences.locale, "en-US", "语言保持用户当前选择");
    assert_eq!(preferences.tab_size, 2);
    assert!(dialog.validate().is_empty());
}

#[test]
fn validate_reports_out_of_range_values() {
    let mut dialog = SettingsDialog::new();
    dialog.preferences_for_test().ui_font_size = 30;
    dialog.preferences_for_test().tab_size = 3;
    dialog.preferences_for_test().probe_interval_sec = 45;
    let issues = dialog.validate();
    assert!(issues.contains(&"ui_font_size"));
    assert!(issues.contains(&"tab_size"));
    assert!(issues.contains(&"probe_interval_sec"));
    assert!(!issues.contains(&"code_font_size"));
}

#[test]
fn defaults_match_design_choices() {
    let dialog = SettingsDialog::new();
    assert!(dialog.validate().is_empty());
    let summary = dialog.appearance_summary();
    assert_eq!(summary.len(), 7);
    assert_eq!(summary[0], ("主题模式".to_owned(), "纯黑深色".to_owned()));
    assert_eq!(summary[1], ("界面语言".to_owned(), "zh-CN".to_owned()));
    assert_eq!(summary[2], ("主题强调色".to_owned(), "翡翠".to_owned()));
    assert_eq!(ACCENT_PRESET_COUNT, 6);
    assert_eq!(LOCALE_PRESETS.len(), 3);
    assert_eq!(PROBE_INTERVAL_CHOICES_SECS, [15, 30, 60]);
    assert_eq!(COMMAND_TIMEOUT_CHOICES_SECS, [30, 120, 300, 0]);
    assert_eq!(REMOTE_IDLE_LOCK_CHOICES_MIN, [5, 15, 30]);
    assert_eq!(
        code_preset(soxu_protocol::CodeFontPresetId::FiraCode),
        CodeFontPreset::FiraCode
    );
    assert_eq!(theme_mode_label(soxu_protocol::ThemeMode::Dark), "纯黑深色");

    crate::i18n::set_runtime_locale("en-US");
    let english = dialog.appearance_summary();
    assert_eq!(
        english[0].0,
        crate::i18n::lookup_str("en-US", "legacy.e2.setting_theme").expect("测试文案 key 必须存在")
    );
    assert_eq!(
        english[6].0,
        crate::i18n::lookup_str("en-US", "legacy.e2.appearance_summary_worktree")
            .expect("测试文案 key 必须存在")
    );
    for (label, _) in &english {
        assert!(
            !label
                .chars()
                .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
            "en-US 外观摘要标签不得残留中文：{label}"
        );
    }
    crate::i18n::set_runtime_locale("zh-TW");
    let traditional = dialog.appearance_summary();
    assert_eq!(traditional[0].0, "主題模式");
    assert_eq!(traditional[6].0, "工作樹位置");
    crate::i18n::set_runtime_locale("zh-CN");
}

/// 默认分支的真实默认值（对齐 `SoxuPreferences::default()`）。
struct SoxuPreferencesDefault;

impl SoxuPreferencesDefault {
    fn branch() -> String {
        soxu_protocol::SoxuPreferences::default().default_branch
    }
}

#[test]
fn surface_material_patch_persists_and_reset_restores_mica_alt() {
    let mut dialog = SettingsDialog::new();
    assert_eq!(
        dialog.preferences().surface_material,
        soxu_protocol::SurfaceMaterial::MicaAlt
    );
    dialog.apply_patch(SettingsPatch::SurfaceMaterial(
        soxu_protocol::SurfaceMaterial::Acrylic,
    ));
    assert_eq!(
        dialog.preferences().surface_material,
        soxu_protocol::SurfaceMaterial::Acrylic
    );
    assert_eq!(
        super::model::material_label(soxu_protocol::SurfaceMaterial::Acrylic).text(),
        "亚克力毛玻璃"
    );
    dialog.apply_patch(SettingsPatch::ResetAll);
    assert_eq!(
        dialog.preferences().surface_material,
        soxu_protocol::SurfaceMaterial::MicaAlt
    );
}
