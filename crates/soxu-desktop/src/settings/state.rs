//! 设置弹窗状态机：分区导航、过滤、焦点还原与偏好补丁。

use soxu_protocol::{
    AccentPresetId, CodeFontPresetId, DensityMode, LineHeightMode, PermissionLevel,
    SoxuPreferences, TimestampFormatMode, UiFontPresetId, WorktreeLocationMode,
};

use super::model::{
    CODE_FONT_SIZE_RANGE, COMMAND_TIMEOUT_CHOICES_SECS, LOCALE_PRESETS,
    PROBE_INTERVAL_CHOICES_SECS, REMOTE_IDLE_LOCK_CHOICES_MIN, SettingsSection, TAB_SIZE_CHOICES,
    UI_FONT_SIZE_RANGE, accent_label, clamp_to_range, code_preset, density_label, in_range,
    line_height_label, theme_mode_label, timestamp_label, ui_preset, worktree_label,
};
use crate::focus::{FocusDecision, FocusLayer, FocusStack};
use crate::font::FontConfig;

/// 单个偏好字段的修改意图（由设置面板产生，壳层负责下发与落盘）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsPatch {
    /// 自定义强调色（形如 `#RRGGBB`）。
    CustomAccent(String),
    /// 正文行距。
    LineHeight(LineHeightMode),
    /// 时间戳显示风格。
    TimestampFormat(TimestampFormatMode),
    /// 界面字体预设。
    UiFontPreset(UiFontPresetId),
    /// 代码字体预设。
    CodeFontPreset(CodeFontPresetId),
    /// 代码字号。
    CodeFontSize(u8),
    /// 制表符宽度。
    TabSize(u8),
    /// 显示代码行号。
    ToggleLineNumbers,
    /// 自动换行。
    ToggleWordWrap,
    /// 连字。
    ToggleLigatures,
    /// 后台健康探测间隔（秒）。
    ProbeInterval(u16),
    /// 自动保存检查点。
    ToggleAutoCheckpoint,
    /// 跨工作树共享 Rust 编译缓存。
    ToggleSharedCargoTarget,
    /// 关闭前未提交提醒。
    ToggleWarnUncommitted,
    /// 提交表情前缀。
    ToggleCommitEmojiPrefix,
    /// 隔离工作树创建目录规则。
    WorktreeLocation(WorktreeLocationMode),
    /// 默认基准分支。
    DefaultBranch(String),
    /// 默认权限档位。
    PermissionLevel(PermissionLevel),
    /// 命令执行超时（秒；`0` 表示无限制）。
    CommandTimeout(u32),
    /// 界面主目录脱敏折叠。
    ToggleRedactHome,
    /// 局域网直连服务。
    ToggleLanRemote,
    /// 移动端空闲自动锁定（分钟）。
    RemoteIdleLock(u16),
    /// 恢复全部默认设置。
    ResetAll,
}

/// 设置弹窗内互斥的字体浮层；不属于持久化偏好。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FontPicker {
    Interface,
    Code,
}

/// 设置弹窗状态（纯内存）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsDialog {
    open: bool,
    active: SettingsSection,
    font_picker: Option<FontPicker>,
    query: String,
    preferences: SoxuPreferences,
    stack: FocusStack,
    captured: Option<FocusLayer>,
}

impl Default for SettingsDialog {
    fn default() -> Self {
        Self {
            open: false,
            active: SettingsSection::default(),
            font_picker: None,
            query: String::new(),
            preferences: SoxuPreferences::default(),
            stack: FocusStack::new(),
            captured: None,
        }
    }
}

impl SettingsDialog {
    /// 关闭态、默认偏好（`SoxuPreferences::default()`，双端同构）的设置弹窗。
    pub fn new() -> Self {
        Self::default()
    }

    /// 是否已打开。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 当前分区。
    pub fn active_section(&self) -> SettingsSection {
        self.active
    }

    pub(crate) fn font_picker(&self) -> Option<FontPicker> {
        self.font_picker
    }

    /// 关闭事件只影响原浮层，不会把另一个已经打开的浮层关掉。
    pub(crate) fn set_font_picker(&mut self, picker: FontPicker, open: bool) -> bool {
        let previous = self.font_picker;
        if open {
            if self.open
                && self.active == SettingsSection::Fonts
                && (picker != FontPicker::Code || self.code_font_picker_enabled())
            {
                self.font_picker = Some(picker);
            }
        } else if previous == Some(picker) {
            self.font_picker = None;
        }
        self.font_picker != previous
    }

    /// 只读偏好快照。
    pub fn preferences(&self) -> &SoxuPreferences {
        &self.preferences
    }

    /// `/` 搜索词。
    pub fn query(&self) -> &str {
        &self.query
    }

    /// 覆写搜索词。
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
    }

    /// 焦点栈只读视图（测试与键位分发）。
    pub fn stack(&self) -> &FocusStack {
        &self.stack
    }

    /// 显式入栈低层焦点上下文（打开设置前的当前层）。
    pub fn push_layer(&mut self, layer: FocusLayer) -> FocusDecision {
        self.stack.push(layer)
    }

    /// 打开设置：捕获当前焦点层并压入 `ModalDialog`。
    pub fn open_dialog(&mut self) -> bool {
        if self.open {
            return false;
        }
        let captured = self.stack.active();
        if self.stack.push(FocusLayer::ModalDialog) != FocusDecision::Allowed {
            return false;
        }
        self.captured = captured;
        self.open = true;
        true
    }

    /// 关闭设置并还原焦点到打开前所在层。
    pub fn close_dialog(&mut self) -> Option<FocusLayer> {
        if !self.open {
            return None;
        }
        let closed = self.stack.close_active();
        if self.stack.active() != self.captured
            && let Some(layer) = self.captured
            && self.stack.active().is_none()
        {
            self.stack.push(layer);
        }
        self.captured = None;
        self.font_picker = None;
        self.open = false;
        closed
    }

    /// `Esc` 裁决：打开时关闭并还原焦点。
    pub fn handle_escape(&mut self) -> bool {
        self.close_dialog().is_some()
    }

    /// 当前生效 key context。
    pub fn effective_context(&self) -> &'static str {
        self.stack.effective_context()
    }

    /// 激活某分区。
    pub fn activate(&mut self, section: SettingsSection) {
        if self.active != section {
            self.font_picker = None;
            self.active = section;
        }
    }

    /// 按 `delta` 切换分区（有搜索词时只在可见分区内移动）。
    pub fn navigate(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        let visible = self.filtered_sections();
        let scope: &[SettingsSection] = if visible.is_empty() {
            &SettingsSection::ALL
        } else {
            visible.as_slice()
        };
        let Some(index) = scope.iter().position(|section| *section == self.active) else {
            if let Some(first) = scope.first() {
                self.activate(*first);
            }
            return;
        };
        let len = i32::try_from(scope.len()).unwrap_or(1).max(1);
        let next = (i32::try_from(index).unwrap_or(0) + delta).rem_euclid(len);
        if let Some(section) = scope.get(usize::try_from(next).unwrap_or(0)) {
            self.activate(*section);
        }
    }

    /// 搜索过滤：命中分区名或任一配置项名（大小写不敏感）。
    pub fn filtered_sections(&self) -> Vec<SettingsSection> {
        let needle = self.query.trim().to_lowercase();
        SettingsSection::ALL
            .iter()
            .copied()
            .filter(|section| {
                needle.is_empty()
                    || section.label().to_lowercase().contains(&needle)
                    || section
                        .fields()
                        .iter()
                        .any(|field| field.to_lowercase().contains(&needle))
            })
            .collect()
    }

    /// 记录主题偏好（与壳层主题状态保持同一份真值）。
    pub fn set_theme_mode(&mut self, mode: soxu_protocol::ThemeMode) {
        self.preferences.theme_mode = mode;
    }

    /// 记录界面语言。
    pub fn set_locale_preference(&mut self, locale: &str) {
        self.preferences.locale = locale.to_owned();
    }

    /// 记录界面密度。
    pub fn set_density(&mut self, density: DensityMode) {
        self.preferences.density = density;
    }

    /// 记录左右栏宽度（拖动与双击重置时由壳层写回）。
    pub fn set_panel_widths(&mut self, sidebar: u16, inspector: u16) {
        self.preferences.left_sidebar_width = sidebar;
        self.preferences.right_inspector_width = inspector;
    }

    /// 把减弱动效写回偏好。
    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        self.preferences.reduce_motion = reduce_motion;
    }

    /// 设置强调色预设。
    pub fn set_accent_preset(&mut self, preset: AccentPresetId) {
        self.preferences.accent_preset = preset;
    }

    /// UI 字号（`12~17px` 区间钳制）。
    pub fn set_ui_font_size(&mut self, size: u8) -> u8 {
        self.preferences.ui_font_size = clamp_to_range(size, UI_FONT_SIZE_RANGE);
        self.preferences.ui_font_size
    }

    /// 代码字号（`11~17px` 区间钳制）。
    pub fn set_code_font_size(&mut self, size: u8) -> u8 {
        self.preferences.code_font_size = clamp_to_range(size, CODE_FONT_SIZE_RANGE);
        self.preferences.code_font_size
    }

    /// 切换制表符宽度（`2 ↔ 4`）。
    pub fn cycle_tab_size(&mut self) -> u8 {
        self.preferences.tab_size = match self.preferences.tab_size {
            2 => 4,
            _ => 2,
        };
        self.preferences.tab_size
    }

    /// 代码字体下拉框是否可用：`codeFollowsUi = true` 时置淡禁用（§3.3）。
    pub fn code_font_picker_enabled(&self) -> bool {
        !self.preferences.code_follows_ui
    }

    /// 切换代码字体跟随界面字体的内存偏好。
    pub fn toggle_code_follows_ui(&mut self) {
        self.preferences.code_follows_ui = !self.preferences.code_follows_ui;
        if self.preferences.code_follows_ui {
            self.set_font_picker(FontPicker::Code, false);
        }
    }

    /// 实际生效的代码字体族。
    pub fn effective_code_family(&self) -> &'static str {
        self.font_config().effective_code_family()
    }

    /// 由偏好 Schema 派生字体配置（协议枚举 → 视图枚举的唯一映射点）。
    pub fn font_config(&self) -> FontConfig {
        FontConfig {
            ui_preset: ui_preset(self.preferences.ui_font_preset),
            code_preset: code_preset(self.preferences.code_font_preset),
            code_follows_ui: self.preferences.code_follows_ui,
        }
    }

    /// 应用一条偏好补丁（壳层随后统一走 `PersistPreferences` 下发/落盘）。
    pub fn apply_patch(&mut self, patch: SettingsPatch) {
        let preferences = &mut self.preferences;
        match patch {
            SettingsPatch::CustomAccent(hex) => {
                if let Some(hex) = super::model::validated_accent_hex(&hex) {
                    preferences.custom_accent_hex = hex.to_owned();
                    preferences.accent_preset = AccentPresetId::Custom;
                }
            }
            SettingsPatch::LineHeight(mode) => preferences.ui_line_height = mode,
            SettingsPatch::TimestampFormat(mode) => preferences.timestamp_format = mode,
            SettingsPatch::UiFontPreset(preset) => preferences.ui_font_preset = preset,
            SettingsPatch::CodeFontPreset(preset) => {
                if !preferences.code_follows_ui {
                    preferences.code_font_preset = preset;
                }
            }
            SettingsPatch::CodeFontSize(size) => {
                preferences.code_font_size = clamp_to_range(size, CODE_FONT_SIZE_RANGE);
            }
            SettingsPatch::TabSize(size) => {
                preferences.tab_size = if TAB_SIZE_CHOICES.contains(&size) {
                    size
                } else {
                    TAB_SIZE_CHOICES[0]
                };
            }
            SettingsPatch::ToggleLineNumbers => {
                preferences.show_line_numbers = !preferences.show_line_numbers;
            }
            SettingsPatch::ToggleWordWrap => {
                preferences.code_word_wrap = !preferences.code_word_wrap;
            }
            SettingsPatch::ToggleLigatures => {
                preferences.code_ligatures = !preferences.code_ligatures;
            }
            SettingsPatch::ProbeInterval(seconds) => {
                preferences.probe_interval_sec = if PROBE_INTERVAL_CHOICES_SECS.contains(&seconds) {
                    seconds
                } else {
                    PROBE_INTERVAL_CHOICES_SECS[0]
                };
            }
            SettingsPatch::ToggleAutoCheckpoint => {
                preferences.auto_checkpoint = !preferences.auto_checkpoint;
            }
            SettingsPatch::ToggleSharedCargoTarget => {
                preferences.shared_cargo_target = !preferences.shared_cargo_target;
            }
            SettingsPatch::ToggleWarnUncommitted => {
                preferences.warn_uncommitted_on_close = !preferences.warn_uncommitted_on_close;
            }
            SettingsPatch::ToggleCommitEmojiPrefix => {
                preferences.commit_emoji_prefix = !preferences.commit_emoji_prefix;
            }
            SettingsPatch::WorktreeLocation(mode) => preferences.worktree_location = mode,
            SettingsPatch::DefaultBranch(branch) => {
                let trimmed = branch.trim();
                if !trimmed.is_empty() {
                    preferences.default_branch = trimmed.to_owned();
                }
            }
            SettingsPatch::PermissionLevel(level) => preferences.default_perm_mode = level,
            SettingsPatch::CommandTimeout(seconds) => {
                preferences.command_timeout_sec = seconds;
            }
            SettingsPatch::ToggleRedactHome => {
                preferences.redact_home_path = !preferences.redact_home_path;
            }
            SettingsPatch::ToggleLanRemote => {
                preferences.lan_remote_enabled = !preferences.lan_remote_enabled;
            }
            SettingsPatch::RemoteIdleLock(minutes) => {
                preferences.remote_idle_lock_min =
                    if REMOTE_IDLE_LOCK_CHOICES_MIN.contains(&minutes) {
                        minutes
                    } else {
                        REMOTE_IDLE_LOCK_CHOICES_MIN[0]
                    };
            }
            SettingsPatch::ResetAll => {
                let locale = preferences.locale.clone();
                *preferences = SoxuPreferences {
                    locale,
                    ..SoxuPreferences::default()
                };
            }
        }
    }

    /// 用守护进程回填对齐全部持久化字段。
    pub fn adopt_persisted(&mut self, preferences: &SoxuPreferences) {
        self.preferences.clone_from(preferences);
        if preferences.code_follows_ui {
            self.set_font_picker(FontPicker::Code, false);
        }
    }

    /// 测试专用：直接访问草稿偏好（驱动边界值用例）。
    #[cfg(test)]
    pub fn preferences_for_test(&mut self) -> &mut SoxuPreferences {
        &mut self.preferences
    }

    /// 偏好自检：枚举取值必须落在设计允许集合内。
    pub fn validate(&self) -> Vec<&'static str> {
        let mut issues = Vec::new();
        if !in_range(self.preferences.ui_font_size, UI_FONT_SIZE_RANGE) {
            issues.push("ui_font_size");
        }
        if !in_range(self.preferences.code_font_size, CODE_FONT_SIZE_RANGE) {
            issues.push("code_font_size");
        }
        if !TAB_SIZE_CHOICES.contains(&self.preferences.tab_size) {
            issues.push("tab_size");
        }
        if !PROBE_INTERVAL_CHOICES_SECS.contains(&self.preferences.probe_interval_sec) {
            issues.push("probe_interval_sec");
        }
        if !COMMAND_TIMEOUT_CHOICES_SECS.contains(&self.preferences.command_timeout_sec) {
            issues.push("command_timeout_sec");
        }
        if !REMOTE_IDLE_LOCK_CHOICES_MIN.contains(&self.preferences.remote_idle_lock_min) {
            issues.push("remote_idle_lock_min");
        }
        if self.preferences.locale.is_empty() {
            issues.push("locale");
        }
        issues
    }

    /// 外观摘要行（TOKEN 与回归证据共用；标签按当前界面语言渲染）。
    pub fn appearance_summary(&self) -> Vec<(String, String)> {
        let label = |key: &'static str| crate::i18n::LocalizedStr::new(key).to_owned();
        vec![
            (
                label("legacy.e2.setting_theme"),
                theme_mode_label(self.preferences.theme_mode).to_string(),
            ),
            (label("settings.language"), self.preferences.locale.clone()),
            (
                label("appearance.accentHeading"),
                accent_label(self.preferences.accent_preset).to_string(),
            ),
            (
                label("legacy.e2.setting_density"),
                density_label(self.preferences.density).to_string(),
            ),
            (
                label("legacy.e2.setting_line_height"),
                line_height_label(self.preferences.ui_line_height).to_string(),
            ),
            (
                label("legacy.e2.setting_timestamps"),
                timestamp_label(self.preferences.timestamp_format).to_string(),
            ),
            (
                label("legacy.e2.appearance_summary_worktree"),
                worktree_label(self.preferences.worktree_location).to_string(),
            ),
        ]
    }
}

/// 语言预设下标（`GetLocale` 缺失时回落到 0）。
pub fn locale_index(locale: &str) -> usize {
    LOCALE_PRESETS
        .iter()
        .position(|preset| *preset == locale)
        .unwrap_or_default()
}
