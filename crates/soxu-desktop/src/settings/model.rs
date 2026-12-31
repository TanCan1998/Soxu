//! 设置分区的静态模型：几何常量、7 大分区表与取值文案映射。

use crate::i18n::wave_e2_text as e2;
use crate::i18n::{LocalizedStr, UiTextId};
use soxu_protocol::{
    AccentPresetId, CodeFontPresetId, DensityMode, LineHeightMode, TimestampFormatMode,
    UiFontPresetId, WorktreeLocationMode,
};
use soxu_ui::components::SettingRow;

use crate::font::{CodeFontPreset, UiFontPreset};
use crate::tokens::{sizing, spacing};
use soxu_ui::rhythm;

/// 7 大设置分区数量。
pub const SECTION_COUNT: usize = 7;

/// 对话框桌面端宽度（§2.1 `820px × 580px`）。
pub const DIALOG_WIDTH_PX: f32 = 820.0;

/// 对话框桌面端高度。
pub const DIALOG_HEIGHT_PX: f32 = 580.0;

/// 左侧分区导航轨宽度（§2.1 `200px`）。
pub const NAV_WIDTH_PX: f32 = 200.0;

/// 移动端降级断点：`< 640px` 转为全屏抽屉（§2.1）。
pub const MOBILE_DRAWER_BREAKPOINT_PX: f32 = 640.0;

/// 移动端行高下限（无障碍 `≥ 44px` 热区）。
pub const MOBILE_ROW_HEIGHT_PX: f32 = sizing::TOUCH_HIT_MIN_PX;

/// UI 字号可选区间（§2.2 分区 2：`12~17px`）。
pub const UI_FONT_SIZE_RANGE: (u8, u8) = (12, 17);

/// 代码字号可选区间（§2.2 分区 2：`11~17px`）。
pub const CODE_FONT_SIZE_RANGE: (u8, u8) = (11, 17);

/// 制表符宽度可选值。
pub const TAB_SIZE_CHOICES: [u8; 2] = [2, 4];

/// 后台健康探测间隔可选值（§2.2 分区 3：`15s / 30s / 60s`）。
pub const PROBE_INTERVAL_CHOICES_SECS: [u16; 3] = [15, 30, 60];

/// 命令执行超时可选值（§2.2 分区 5：`30s / 120s / 300s / 无限制`，`0` 表示无限制）。
pub const COMMAND_TIMEOUT_CHOICES_SECS: [u32; 4] = [30, 120, 300, 0];

/// 移动端空闲自动锁定可选值（§2.2 分区 6：`5m / 15m / 30m`）。
pub const REMOTE_IDLE_LOCK_CHOICES_MIN: [u16; 3] = [5, 15, 30];

/// 可扩展语言注册表预设（§2.2 分区 1：`zh-CN / zh-TW / en-US`）。
pub const LOCALE_PRESETS: [&str; 3] = ["zh-CN", "zh-TW", "en-US"];

/// 主题强调色预设数量（§2.2 分区 1：6 款预设 + 自定义拾色器）。
#[allow(dead_code)] // 由回归测试断言，lib 侧无直接读取点
pub const ACCENT_PRESET_COUNT: usize = 6;

/// 默认基准分支预设（分区 4）。
pub const BASE_BRANCH_PRESETS: [&str; 4] = ["main", "master", "develop", "trunk"];

/// 7 大设置分区。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    /// 外观与主题。
    #[default]
    Appearance,
    /// 字体与排版。
    Fonts,
    /// 代理与路由器。
    Agents,
    /// 工作区与 Git。
    Workspace,
    /// 安全与审批红线。
    Security,
    /// 移动遥控与配对。
    Remote,
    /// 快捷键与关于。
    Shortcuts,
}

impl SettingsSection {
    /// 全部分区，按设计表序号顺序。
    pub const ALL: [Self; SECTION_COUNT] = [
        Self::Appearance,
        Self::Fonts,
        Self::Agents,
        Self::Workspace,
        Self::Security,
        Self::Remote,
        Self::Shortcuts,
    ];

    /// 分区名（§2.2 表格「分区名称」列）。
    pub fn label(self) -> LocalizedStr {
        match self {
            Self::Appearance => e2::SECTION_APPEARANCE,
            Self::Fonts => e2::SECTION_FONTS,
            Self::Agents => e2::SECTION_AGENTS,
            Self::Workspace => e2::SECTION_WORKSPACE,
            Self::Security => e2::SECTION_SECURITY,
            Self::Remote => e2::SECTION_REMOTE,
            Self::Shortcuts => e2::SECTION_SHORTCUTS,
        }
    }

    /// Lucide 图标名（kebab-case，与 Web 端 100% 同名同义，§六）。
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Appearance => "palette",
            Self::Fonts => "type",
            Self::Agents => "cpu",
            Self::Workspace => "git-branch",
            Self::Security => "shield-alert",
            Self::Remote => "smartphone",
            Self::Shortcuts => "keyboard",
        }
    }

    /// 分区细化配置项清单（§2.2 表格「细化配置项清单」列）。
    pub fn fields(self) -> Vec<LocalizedStr> {
        match self {
            Self::Appearance => vec![
                e2::SETTING_THEME,
                e2::SETTING_MATERIAL,
                e2::SETTING_LOCALE,
                e2::SETTING_ACCENT,
                e2::ACCENT_CUSTOM,
                e2::SETTING_DENSITY,
                e2::SETTING_LINE_HEIGHT,
                e2::SETTING_TIMESTAMPS,
                e2::SETTING_PANEL_WIDTH,
                e2::SETTING_REDUCE_MOTION,
            ],
            Self::Fonts => vec![
                e2::SETTING_UI_FONT,
                e2::SETTING_UI_FONT_SIZE,
                e2::SETTING_CODE_FOLLOW,
                e2::SETTING_CODE_FONT,
                e2::SETTING_CODE_FONT_SIZE,
                e2::SETTING_TAB_SIZE,
                e2::SETTING_LINE_NUMBERS,
                e2::SETTING_WRAP,
                e2::SETTING_LIGATURES,
            ],
            Self::Agents => vec![
                e2::SETTING_ENVIRONMENT,
                e2::SETTING_PROBE_INTERVAL,
                e2::SETTING_COMPRESSION,
                e2::SETTING_CLI_HEALTH,
            ],
            Self::Workspace => vec![
                e2::SETTING_DEFAULT_BRANCH,
                e2::SETTING_WORKTREE_LOCATION,
                e2::SETTING_SHARED_CARGO,
                e2::SETTING_CLOSE_WARNING,
                e2::SETTING_AUTO_CHECKPOINT,
                e2::SETTING_COMMIT_EMOJI,
            ],
            Self::Security => vec![
                e2::SETTING_PERMISSION,
                e2::SETTING_COMMAND_TIMEOUT,
                e2::SETTING_REDACT_HOME,
                e2::SETTING_REDLINE,
            ],
            Self::Remote => vec![
                e2::SETTING_LAN,
                e2::SETTING_IDLE_LOCK,
                e2::SETTING_PAIRING,
                e2::SETTING_DEVICES,
            ],
            Self::Shortcuts => vec![
                e2::SETTING_SHORTCUTS,
                e2::SETTING_VERSIONS,
                e2::SETTING_ONBOARDING,
                e2::SETTING_PALETTE,
                e2::SETTING_RESET_ALL,
            ],
        }
    }

    /// 分区序号（`1..=7`，与设计表「分区序号」列一致）。
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Appearance => 1,
            Self::Fonts => 2,
            Self::Agents => 3,
            Self::Workspace => 4,
            Self::Security => 5,
            Self::Remote => 6,
            Self::Shortcuts => 7,
        }
    }

    /// 按 `delta` 循环切换分区（越界回绕）。
    pub fn cycled(self, delta: i32) -> Self {
        let len = i32::try_from(SECTION_COUNT).unwrap_or(7);
        let index = i32::try_from(self.ordinal() - 1).unwrap_or(0);
        let next = (index + delta).rem_euclid(len);
        Self::ALL[usize::try_from(next).unwrap_or(0)]
    }
}

/// 对话框呈现形态（§2.1 桌面 / 移动降级）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsLayout {
    /// 桌面端居中对话框。
    #[default]
    Desktop,
    /// 移动端全屏双段滚动抽屉。
    MobileDrawer,
}

/// 按窗口宽度推导的对话框几何。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsGeometry {
    /// 卡片宽度。
    pub width: f32,
    /// 卡片高度（移动端撑满视口高度由上层换算）。
    pub height: f32,
    /// 左侧导航轨宽度（移动端为分组胶囊条高度语义沿用宽度字段）。
    pub nav_width: f32,
    /// 呈现形态。
    pub layout: SettingsLayout,
}

impl SettingsGeometry {
    /// 按实时窗口宽度推导（`< 640px` 降级为抽屉）。
    pub fn for_window(window_width: f32) -> Self {
        if window_width < MOBILE_DRAWER_BREAKPOINT_PX {
            Self {
                width: window_width.max(0.0),
                height: window_width.max(0.0),
                nav_width: 0.0,
                layout: SettingsLayout::MobileDrawer,
            }
        } else {
            Self {
                width: DIALOG_WIDTH_PX,
                height: DIALOG_HEIGHT_PX,
                nav_width: NAV_WIDTH_PX,
                layout: SettingsLayout::Desktop,
            }
        }
    }

    /// 单个设置行的高度：移动端强制 `≥ 44px` 热区。
    pub const fn row_height(&self) -> f32 {
        match self.layout {
            SettingsLayout::Desktop => sizing::SIDEBAR_ROW_HEIGHT_PX,
            SettingsLayout::MobileDrawer => MOBILE_ROW_HEIGHT_PX,
        }
    }
}

/// 表面材质卡片内「说明文案」的可用行宽（px）。
///
/// 沿设置弹窗的真实盒模型逐层扣减：弹窗宽度与 40px 视口安全边距 → 除导航轨外
/// 的分区面板 → 面板内边距与分区卡片 1px 描边 → `SettingRow` Stacked 的 16px
/// 水平内边距 → 2 列网格间距 → 材质卡自身 12px 内边距与 1px 描边。说明文案按此
/// 宽度做受控均衡折行，因此必须与渲染结构保持同源，结构改动时一并更新。
pub fn material_description_width_px(viewport_width_px: f32) -> f32 {
    let narrow = viewport_width_px < MOBILE_DRAWER_BREAKPOINT_PX;
    let geometry = SettingsGeometry::for_window(viewport_width_px);
    let available = (viewport_width_px - (spacing::SPACE_8_PX + spacing::SPACE_2_PX)).max(0.0);
    let dialog = geometry.width.min(available);
    let panel = if narrow {
        dialog
    } else {
        (dialog - geometry.nav_width).max(0.0)
    };
    let panel_pad = if narrow {
        spacing::SPACE_2_PX
    } else {
        spacing::SPACE_4_PX
    };
    let card_inner = (panel - 2.0 * panel_pad - 2.0).max(0.0);
    let row_inner = (card_inner - 2.0 * rhythm::CARD_PAD_PX).max(0.0);
    let column = (row_inner - rhythm::GAP_CARD_PX).max(0.0) / 2.0;
    (column - 2.0 * rhythm::GAP_CARD_PX - 2.0).max(0.0)
}

/// 闭区间钳制。
pub fn clamp_to_range(value: u8, range: (u8, u8)) -> u8 {
    value.clamp(range.0, range.1)
}

/// 是否落在闭区间内。
pub fn in_range(value: u8, range: (u8, u8)) -> bool {
    (range.0..=range.1).contains(&value)
}

/// 协议 UI 字体预设 → 视图预设。
pub fn ui_preset(id: UiFontPresetId) -> UiFontPreset {
    match id {
        UiFontPresetId::InterNoto => UiFontPreset::InterNoto,
        UiFontPresetId::IbmPlexNoto => UiFontPreset::IbmPlexNoto,
        UiFontPresetId::JakartaNoto => UiFontPreset::JakartaNoto,
        UiFontPresetId::LxgwWenkai => UiFontPreset::LxgwWenkai,
        UiFontPresetId::SystemSans => UiFontPreset::SystemSans,
    }
}

/// 协议代码字体预设 → 视图预设。
pub fn code_preset(id: CodeFontPresetId) -> CodeFontPreset {
    match id {
        CodeFontPresetId::JetbrainsMono => CodeFontPreset::JetBrainsMono,
        CodeFontPresetId::FiraCode => CodeFontPreset::FiraCode,
        CodeFontPresetId::MapleMono => CodeFontPreset::MapleMono,
        CodeFontPresetId::IbmPlexMono => CodeFontPreset::IbmPlexMono,
        CodeFontPresetId::CascadiaCode => CodeFontPreset::CascadiaCode,
    }
}

/// 分区内的单行包装（统一 `debug_selector` 与行容器）。
pub fn field_row(
    id: impl UiTextId,
    title: LocalizedStr,
    description: Option<LocalizedStr>,
    control: impl gpui::IntoElement,
) -> gpui::AnyElement {
    use gpui::{InteractiveElement, IntoElement, ParentElement, Styled};
    let id = id.ui_id();
    let mut row = SettingRow::new(id, title.to_string());
    if let Some(text) = description {
        row = row.description(text.to_string());
    }
    let row = row.control(control);
    gpui::div()
        .flex_none()
        .debug_selector(move || format!("settings:{id}"))
        .child(row)
        .into_any_element()
}

/// 表面材质可读文案（偏好 Schema 的 `surfaceMaterial`）。
pub fn material_label(material: soxu_protocol::SurfaceMaterial) -> LocalizedStr {
    let key = match material {
        soxu_protocol::SurfaceMaterial::Solid => "settings.material.solid",
        soxu_protocol::SurfaceMaterial::Mica => "settings.material.mica",
        soxu_protocol::SurfaceMaterial::MicaAlt => "settings.material.mica_alt",
        soxu_protocol::SurfaceMaterial::Acrylic => "settings.material.acrylic",
    };
    LocalizedStr::new(key)
}

/// 表面材质说明文案（`settings.material.*_desc`，由组件库材质档位统一给出键）。
pub fn material_description(material: soxu_protocol::SurfaceMaterial) -> LocalizedStr {
    LocalizedStr::new(crate::preferences::ui_material(material).description_key())
}

/// 主题模式可读文案（偏好 Schema 的 `themeMode`，语义与 `settings.theme.*` 一致）。
pub fn theme_mode_label(mode: soxu_protocol::ThemeMode) -> LocalizedStr {
    match mode {
        soxu_protocol::ThemeMode::Dark => e2::THEME_DARK,
        soxu_protocol::ThemeMode::Light => e2::THEME_LIGHT,
        soxu_protocol::ThemeMode::System => e2::THEME_SYSTEM,
    }
}

/// 编辑器接受前后空白与大小写十六进制数字，保留标准的 `#RRGGBB` 形式。
pub(super) fn validated_accent_hex(input: &str) -> Option<&str> {
    let value = input.trim();
    let hex = value.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(value)
}

/// 强调色预设文案（`accentPreset`）。
pub fn accent_label(preset: AccentPresetId) -> LocalizedStr {
    match preset {
        AccentPresetId::Emerald => e2::ACCENT_JADE,
        AccentPresetId::Ocean => e2::ACCENT_OCEAN,
        AccentPresetId::Violet => e2::ACCENT_VIOLET,
        AccentPresetId::Amber => e2::ACCENT_AMBER,
        AccentPresetId::Rose => e2::ACCENT_ROSE,
        AccentPresetId::Cyan => e2::ACCENT_CYAN,
        AccentPresetId::Custom => e2::ACCENT_CUSTOM,
    }
}

/// 密度文案（`density`）。
pub fn density_label(density: DensityMode) -> LocalizedStr {
    match density {
        DensityMode::Compact => e2::DENSITY_COMPACT,
        DensityMode::Comfortable => e2::DENSITY_COMFORTABLE,
    }
}

/// 行距文案（`uiLineHeight`）。
pub fn line_height_label(mode: LineHeightMode) -> LocalizedStr {
    match mode {
        LineHeightMode::Compact => e2::DENSITY_COMPACT,
        LineHeightMode::Normal => e2::DENSITY_STANDARD,
        LineHeightMode::Relaxed => e2::DENSITY_RELAXED,
    }
}

/// 时间戳文案（`timestampFormat`）。
pub fn timestamp_label(mode: TimestampFormatMode) -> LocalizedStr {
    match mode {
        TimestampFormatMode::Relative => e2::TIME_RELATIVE,
        TimestampFormatMode::Absolute => e2::TIME_ABSOLUTE,
    }
}

/// 工作树位置文案（`worktreeLocation`）。
pub fn worktree_label(mode: WorktreeLocationMode) -> LocalizedStr {
    match mode {
        WorktreeLocationMode::Sibling => e2::WORKTREE_SIBLING,
        WorktreeLocationMode::Central => e2::WORKTREE_CENTRAL,
    }
}

/// 权限档位文案（`defaultPermission`）。
pub const fn permission_label(level: soxu_protocol::PermissionLevel) -> LocalizedStr {
    match level {
        soxu_protocol::PermissionLevel::Plan => e2::PERMISSION_PLAN,
        soxu_protocol::PermissionLevel::ReadOnly => e2::PERMISSION_READ,
        soxu_protocol::PermissionLevel::Ask => e2::PERMISSION_ASK,
        soxu_protocol::PermissionLevel::AutoEdit => e2::PERMISSION_EDIT,
        soxu_protocol::PermissionLevel::FullAccess => e2::PERMISSION_FULL,
        soxu_protocol::PermissionLevel::Turbo => LocalizedStr::new("Turbo"),
    }
}
