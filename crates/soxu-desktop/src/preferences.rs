//! 唯一偏好存储：在线走守护进程、离线写本机应用数据目录。
//!
//! 全局状态（主题、排版、语言、减弱动效）只在本模块里按「新旧值是否真的变化」
//! 写入，避免无关偏好或幂等回填把整窗 `.cached()` 视图一起击穿。

use std::path::PathBuf;

use gpui::{App, BorrowAppContext as _, Window};
use soxu_protocol::{AccentPresetId, SoxuPreferences, UiFontPresetId};
use soxu_ui::theme::palette::{AccentPreset, solid_hsla};
use soxu_ui::{ThemeMode, TypographyConfig, px};

use crate::font::{CodeFontPreset, UiFontPreset};
use crate::i18n::I18n;

/// 偏好文件的相对路径（离线兜底，测试可用独立目录覆盖）。
const PREFERENCES_FILE: &str = "preferences.json";
/// 已应用到宿主的状态快照（只有差异才驱动全局写入）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppliedState {
    /// 最近一次发布到 `ThemeState` 的模式与强调色。
    pub theme: Option<(ThemeMode, bool, gpui::Hsla)>,
    /// 最近一次发布的界面上限字号（rem 基准）。
    pub ui_font_size: Option<u8>,
    /// 最近一次发布的减弱动效开关。
    pub reduce_motion: Option<bool>,
    /// 最近一次发布的界面语言。
    pub locale: Option<String>,
}

/// 唯一偏好存储。
#[derive(Debug)]
pub struct PreferencesStore {
    current: SoxuPreferences,
    applied: AppliedState,
    path: Option<PathBuf>,
    font_families: Option<Vec<String>>,
}

impl PreferencesStore {
    /// 用给定数据目录创建（`None` 表示不落盘，供测试与预览使用）。
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            current: SoxuPreferences::default(),
            applied: AppliedState::default(),
            path: data_dir.map(|dir| dir.join(PREFERENCES_FILE)),
            font_families: None,
        }
    }

    /// 当前偏好。
    pub fn current(&self) -> &SoxuPreferences {
        &self.current
    }

    /// 已应用状态（测试与诊断用）。
    pub fn applied(&self) -> &AppliedState {
        &self.applied
    }

    /// 应用语言并返回是否真的变化。
    pub fn apply_locale(&mut self, i18n: &mut I18n) -> bool {
        let locale = self.current.locale.clone();
        if self.applied.locale.as_deref() == Some(locale.as_str()) {
            return false;
        }
        i18n.set_locale(&locale);
        self.applied.locale = Some(locale);
        true
    }

    /// 应用主题与强调色；仅在模式或强调色变化时刷新窗口。
    pub fn apply_theme(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let mode = theme_mode(self.current.theme_mode);
        let dark = mode.resolves_to_dark(window.appearance());
        let accent = resolve_accent(&self.current, dark);
        let key = (mode, dark, accent);
        if self.applied.theme.as_ref() == Some(&key) {
            return false;
        }
        cx.update_global::<soxu_ui::ThemeState, _>(|state, _| {
            state.preference = mode;
            state.set_system_appearance(window.appearance());
            state.set_display_palette(Some(state_palette(dark, accent)));
        });
        self.applied.theme = Some(key);
        window.refresh();
        true
    }

    /// 应用减弱动效；仅在取值变化时写入全局开关。
    pub fn apply_reduce_motion(&mut self, cx: &mut App) -> bool {
        let reduce_motion = self.current.reduce_motion;
        if self.applied.reduce_motion == Some(reduce_motion) {
            return false;
        }
        if cx.reduce_motion() != reduce_motion {
            cx.set_reduce_motion(reduce_motion);
        }
        self.applied.reduce_motion = Some(reduce_motion);
        true
    }

    /// 应用界面字号（rem 基准）；仅在取值变化时写入窗口。
    pub fn apply_typography(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let size = self.current.ui_font_size;
        // 首次应用时读取平台字体集合；后续仅查内存，不在绘制时枚举字体。
        let families = self
            .font_families
            .get_or_insert_with(|| cx.text_system().all_font_names());
        let config = resolved_typography(&self.current, families);
        // 只有配置真的不同才写全局：无差别的 update_global 会通知全部观察者，
        // 从而把同一帧里的兄弟 `.cached()` 视图一起拖进重绘。
        if cx.global::<TypographyConfig>() != &config {
            cx.update_global::<TypographyConfig, _>(|current, _| {
                *current = config.clone();
            });
        }
        if self.applied.ui_font_size == Some(size) {
            return false;
        }
        let rem = px(f32::from(size));
        if window.rem_size() != rem {
            window.set_rem_size(rem);
            window.refresh();
        }
        self.applied.ui_font_size = Some(size);
        true
    }

    /// 用权威偏好整体替换并逐项应用，返回偏好本身是否变化。
    pub fn sync(
        &mut self,
        preferences: SoxuPreferences,
        window: &mut Window,
        cx: &mut App,
        i18n: &mut I18n,
    ) -> bool {
        let changed = preferences != self.current;
        self.current = preferences;
        if self.apply_locale(i18n) {
            let labels = crate::i18n::ui_labels(i18n);
            if soxu_ui::labels::current(cx) != labels {
                labels.install(cx);
            }
        }
        self.apply_reduce_motion(cx);
        self.apply_typography(window, cx);
        self.apply_theme(window, cx);
        changed
    }

    /// 离线写入应用数据目录；未配置目录时明确返回 `false`。
    pub fn persist(&self) -> bool {
        self.try_persist().is_ok()
    }

    /// 只返回文件系统错误类别，不把可能含个人目录的路径带入提示或日志。
    pub(crate) fn try_persist(&self) -> Result<(), std::io::ErrorKind> {
        let path = self.path.as_ref().ok_or(std::io::ErrorKind::NotConnected)?;
        self.persist_to(path).map_err(|error| error.kind())
    }

    fn persist_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};

        static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);
        let parent = path
            .parent()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        std::fs::create_dir_all(parent)?;
        let bytes = serde_json::to_vec_pretty(&self.current)?;
        let staged = path.with_extension(format!(
            "{}.{}.tmp",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)?;
        let written = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = written.and_then(|()| std::fs::rename(&staged, path)) {
            let _ = std::fs::remove_file(&staged);
            return Err(error);
        }
        Ok(())
    }

    /// 从应用数据目录读取离线偏好；缺失或损坏时回落到默认值。
    pub fn load(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Ok(json) = std::fs::read_to_string(path)
            && let Ok(preferences) = serde_json::from_str::<SoxuPreferences>(&json)
        {
            self.current = preferences;
        }
    }
}

/// 协议主题模式 → 组件库主题模式。
pub fn theme_mode(mode: soxu_protocol::ThemeMode) -> ThemeMode {
    match mode {
        soxu_protocol::ThemeMode::Dark => ThemeMode::Dark,
        soxu_protocol::ThemeMode::Light => ThemeMode::Light,
        soxu_protocol::ThemeMode::System => ThemeMode::System,
    }
}

/// 解析强调色；自定义值非法时回落到默认翠玉绿。
fn resolve_accent(preferences: &SoxuPreferences, dark: bool) -> gpui::Hsla {
    match preferences.accent_preset {
        AccentPresetId::Custom => parse_hex(&preferences.custom_accent_hex)
            .unwrap_or_else(|| preset_accent(AccentPreset::Emerald, dark)),
        other => preset_accent(preset(other), dark),
    }
}

fn preset(id: AccentPresetId) -> AccentPreset {
    match id {
        AccentPresetId::Ocean => AccentPreset::Ocean,
        AccentPresetId::Violet => AccentPreset::Violet,
        AccentPresetId::Amber => AccentPreset::Amber,
        AccentPresetId::Rose => AccentPreset::Rose,
        AccentPresetId::Cyan => AccentPreset::Cyan,
        AccentPresetId::Emerald | AccentPresetId::Custom => AccentPreset::Emerald,
    }
}

fn preset_accent(preset: AccentPreset, dark: bool) -> gpui::Hsla {
    if dark { preset.dark() } else { preset.light() }
}

/// `#RRGGBB` / `#RGB` → `Hsla`。
fn parse_hex(raw: &str) -> Option<gpui::Hsla> {
    let hex = raw.trim().trim_start_matches('#');
    let expanded = match hex.len() {
        3 => {
            let mut value = String::with_capacity(6);
            for character in hex.chars() {
                value.push(character);
                value.push(character);
            }
            value
        }
        6 => hex.to_owned(),
        _ => return None,
    };
    let red = u8::from_str_radix(expanded.get(0..2)?, 16).ok()?;
    let green = u8::from_str_radix(expanded.get(2..4)?, 16).ok()?;
    let blue = u8::from_str_radix(expanded.get(4..6)?, 16).ok()?;
    Some(solid_hsla(
        u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue),
    ))
}

/// 由明暗与强调色装配当帧色板。
fn state_palette(dark: bool, accent: gpui::Hsla) -> soxu_ui::Palette {
    let base = if dark {
        soxu_ui::Palette::dark()
    } else {
        soxu_ui::Palette::light()
    };
    if base.semantic_accent == accent {
        base
    } else {
        base.with_accent(accent)
    }
}

/// 偏好 → 排版配置（字体族、字号、行高与代码表面选项）。
pub fn typography(preferences: &SoxuPreferences) -> TypographyConfig {
    let ui = ui_preset(preferences.ui_font_preset);
    let code = code_preset(preferences.code_font_preset);
    let line_height = match preferences.ui_line_height {
        soxu_protocol::LineHeightMode::Compact => 1.35,
        soxu_protocol::LineHeightMode::Relaxed => 1.6,
        soxu_protocol::LineHeightMode::Normal => 1.45,
    };
    TypographyConfig {
        ui_family: ui.primary_family().into(),
        ui_size_px: f32::from(preferences.ui_font_size),
        ui_line_height: line_height,
        code_family: code.primary_family().into(),
        code_follows_ui: preferences.code_follows_ui,
        code_size_px: f32::from(preferences.code_font_size),
        code_word_wrap: preferences.code_word_wrap,
        show_line_numbers: preferences.show_line_numbers,
        code_ligatures: preferences.code_ligatures,
        tab_size: preferences.tab_size,
    }
}

fn resolved_typography(preferences: &SoxuPreferences, families: &[String]) -> TypographyConfig {
    let mut config = typography(preferences);
    let system = UiFontPreset::SystemSans.primary_family();
    config.ui_family = installed_ui_family(preferences.ui_font_preset, families).into();
    // 极端精简系统可能没有已知等宽族：用平台 UI 字体保证可读，不承诺等宽。
    config.code_family = code_preset(preferences.code_font_preset)
        .installed_family(families)
        .unwrap_or(system)
        .into();
    config
}

/// 预设 ID 保持不变，只选择当前平台实际可用的字体族。
fn installed_ui_family(id: UiFontPresetId, families: &[String]) -> &'static str {
    let primary = ui_preset(id).primary_family();
    let candidates: &[&str] = match id {
        UiFontPresetId::SystemSans => return primary,
        UiFontPresetId::LxgwWenkai => &["LXGW WenKai Screen", primary, "Noto Sans SC"],
        _ => &[primary, "Noto Sans SC", "HarmonyOS Sans SC"],
    };
    candidates
        .iter()
        .copied()
        .find(|candidate| {
            families
                .iter()
                .any(|family| family.eq_ignore_ascii_case(candidate))
        })
        .unwrap_or(ui_preset(UiFontPresetId::SystemSans).primary_family())
}

fn ui_preset(id: UiFontPresetId) -> UiFontPreset {
    match id {
        UiFontPresetId::IbmPlexNoto => UiFontPreset::IbmPlexNoto,
        UiFontPresetId::JakartaNoto => UiFontPreset::JakartaNoto,
        UiFontPresetId::LxgwWenkai => UiFontPreset::LxgwWenkai,
        UiFontPresetId::SystemSans => UiFontPreset::SystemSans,
        UiFontPresetId::InterNoto => UiFontPreset::InterNoto,
    }
}

fn code_preset(id: soxu_protocol::CodeFontPresetId) -> CodeFontPreset {
    match id {
        soxu_protocol::CodeFontPresetId::FiraCode => CodeFontPreset::FiraCode,
        soxu_protocol::CodeFontPresetId::MapleMono => CodeFontPreset::MapleMono,
        soxu_protocol::CodeFontPresetId::IbmPlexMono => CodeFontPreset::IbmPlexMono,
        soxu_protocol::CodeFontPresetId::CascadiaCode => CodeFontPreset::CascadiaCode,
        soxu_protocol::CodeFontPresetId::JetbrainsMono => CodeFontPreset::JetBrainsMono,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
