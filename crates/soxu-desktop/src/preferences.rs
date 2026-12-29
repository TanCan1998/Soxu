//! 唯一偏好存储：在线走守护进程、离线写本机应用数据目录。
//!
//! 全局状态（主题、排版、语言、减弱动效）只在本模块里按「新旧值是否真的变化」
//! 写入，避免无关偏好或幂等回填把整窗 `.cached()` 视图一起击穿。

use std::path::PathBuf;

use gpui::{App, BorrowAppContext as _, Window};
use soxu_protocol::{AccentPresetId, SoxuPreferences, UiFontPresetId};
use soxu_ui::theme::palette::{AccentPreset, solid_hsla};
use soxu_ui::{SurfaceMaterial, ThemeMode, TypographyConfig, px, window_background_appearance};

use crate::font::{CodeFontPreset, UiFontPreset};
use crate::i18n::I18n;

/// 偏好文件的相对路径（离线兜底，测试可用独立目录覆盖）。
const PREFERENCES_FILE: &str = "preferences.json";
/// 已应用到宿主的状态快照（只有差异才驱动全局写入）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppliedState {
    /// 最近一次发布到 `ThemeState` 的模式、明暗、强调色与表面材质。
    pub theme: Option<(ThemeMode, bool, gpui::Hsla, SurfaceMaterial)>,
    /// 最近一次发布的界面上限字号（rem 基准）。
    pub ui_font_size: Option<u8>,
    /// 最近一次发布的减弱动效开关。
    pub reduce_motion: Option<bool>,
    /// 最近一次发布的界面语言。
    pub locale: Option<String>,
}

/// 离线偏好目录：`%LOCALAPPDATA%\\Soxu` 一类系统应用数据目录，绝不写用户配置文件目录。
pub fn offline_data_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
    };
    base.map(|base| base.join("Soxu"))
}

/// 静态夹具不继承普通应用数据目录；旧预览包没有显式变量，只有约定的精确临时根。
fn preview_preferences_dir(
    explicit: Option<PathBuf>,
    local: Option<PathBuf>,
    temp: &std::path::Path,
) -> Option<PathBuf> {
    let root = match explicit {
        Some(path) => path,
        None => {
            local.filter(|dir| cfg!(windows) && *dir == temp.join("soxu-preview-r5/appdata"))?
        }
    };
    (root.is_absolute()
        && !root
            .components()
            .any(|c| c == std::path::Component::ParentDir))
    .then(|| root.join("Soxu"))
}

/// 解析启动期偏好数据目录（与壳层共用同一隔离规则）。
pub fn startup_data_dir(isolated: bool) -> Option<PathBuf> {
    let explicit = std::env::var_os("SOXU_PREVIEW_APPDATA").map(PathBuf::from);
    if isolated || explicit.is_some() {
        preview_preferences_dir(
            explicit,
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            &std::env::temp_dir(),
        )
    } else {
        offline_data_dir()
    }
}

/// 启动前加载离线偏好；文件缺失或损坏时回落到默认（默认材质为 Mica Alt）。
pub fn load_startup_preferences(data_dir: Option<PathBuf>) -> SoxuPreferences {
    let mut store = PreferencesStore::new(data_dir);
    store.load();
    store.current().clone()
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

    /// 无持久化目录（单元测试 / 内存预览）时以当前全局主题材质作为基线，
    /// 避免默认偏好（Mica Alt）在首次面板动作时把既有的 Solid 契约意外切到毛玻璃。
    pub fn align_surface_material(&mut self, material: soxu_protocol::SurfaceMaterial) {
        self.current.surface_material = material;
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

    /// 以当前窗口外观回填启动期已经应用的主题快照。
    ///
    /// `main.rs` 在创建窗口前已把持久化偏好装配进 `ThemeState` 与
    /// `WindowBackgroundAppearance`；壳层构造后的首次同步据此短路，避免重复
    /// `set_background_appearance` 与 `window.refresh()`。
    pub fn mark_startup_theme_applied(&mut self, window: &Window) {
        self.applied.theme = Some(self.theme_key(window));
    }

    fn theme_key(&self, window: &Window) -> (ThemeMode, bool, gpui::Hsla, SurfaceMaterial) {
        let mode = theme_mode(self.current.theme_mode);
        let dark = mode.resolves_to_dark(window.appearance());
        let accent = resolve_accent(&self.current, dark);
        let material = ui_material(self.current.surface_material);
        (mode, dark, accent, material)
    }

    /// 应用主题、强调色与表面材质；仅在模式、强调色或材质变化时刷新窗口。
    pub fn apply_theme(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let key = self.theme_key(window);
        if self.applied.theme.as_ref() == Some(&key) {
            return false;
        }
        let (mode, dark, accent, material) = key;
        let material_changed = self
            .applied
            .theme
            .as_ref()
            .is_none_or(|(_, _, _, previous)| *previous != material);
        cx.update_global::<soxu_ui::ThemeState, _>(|state, _| {
            state.preference = mode;
            state.set_system_appearance(window.appearance());
            state.set_material(material);
            state.set_display_palette(Some(state_palette(dark, accent, material)));
        });
        if material_changed {
            window.set_background_appearance(window_background_appearance(material));
        }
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

/// 协议表面材质 → 组件库表面材质。
pub fn ui_material(material: soxu_protocol::SurfaceMaterial) -> SurfaceMaterial {
    match material {
        soxu_protocol::SurfaceMaterial::Solid => SurfaceMaterial::Solid,
        soxu_protocol::SurfaceMaterial::Mica => SurfaceMaterial::Mica,
        soxu_protocol::SurfaceMaterial::MicaAlt => SurfaceMaterial::MicaAlt,
        soxu_protocol::SurfaceMaterial::Acrylic => SurfaceMaterial::Acrylic,
    }
}

/// 组件库表面材质 → 协议表面材质。
pub fn protocol_material(material: SurfaceMaterial) -> soxu_protocol::SurfaceMaterial {
    match material {
        SurfaceMaterial::Solid => soxu_protocol::SurfaceMaterial::Solid,
        SurfaceMaterial::Mica => soxu_protocol::SurfaceMaterial::Mica,
        SurfaceMaterial::MicaAlt => soxu_protocol::SurfaceMaterial::MicaAlt,
        SurfaceMaterial::Acrylic => soxu_protocol::SurfaceMaterial::Acrylic,
    }
}

/// 由持久化偏好与系统外观装配启动期全局主题状态（含强调色与材质）。
pub fn startup_theme(
    preferences: &SoxuPreferences,
    system_appearance: gpui::WindowAppearance,
) -> soxu_ui::ThemeState {
    let mode = theme_mode(preferences.theme_mode);
    let dark = mode.resolves_to_dark(system_appearance);
    let accent = resolve_accent(preferences, dark);
    let material = ui_material(preferences.surface_material);
    let mut state =
        soxu_ui::ThemeState::with_preference(mode, system_appearance).with_material(material);
    state.set_display_palette(Some(state_palette(dark, accent, material)));
    state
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

/// 由明暗、强调色与材质装配当帧色板。
fn state_palette(dark: bool, accent: gpui::Hsla, material: SurfaceMaterial) -> soxu_ui::Palette {
    let base = (if dark {
        soxu_ui::Palette::dark()
    } else {
        soxu_ui::Palette::light()
    })
    .with_material(material);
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
#[path = "preferences_tests.rs"]
mod tests;
