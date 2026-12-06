//! 设置分区的静态模型：几何常量、7 大分区表与取值文案映射。

use soxu_protocol::{
    AccentPresetId, CodeFontPresetId, DensityMode, LineHeightMode, TimestampFormatMode,
    UiFontPresetId, WorktreeLocationMode,
};
use soxu_ui::components::SettingRow;

use crate::font::{CodeFontPreset, UiFontPreset};
use crate::tokens::sizing;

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
    pub const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "外观与主题",
            Self::Fonts => "字体与排版",
            Self::Agents => "代理与路由器",
            Self::Workspace => "工作区与 Git",
            Self::Security => "安全与审批红线",
            Self::Remote => "移动遥控与配对",
            Self::Shortcuts => "快捷键与关于",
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
    pub const fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Appearance => &[
                "主题模式",
                "界面语言",
                "主题强调色",
                "界面密度",
                "正文行距",
                "时间戳显示风格",
                "侧栏宽度重置",
                "减弱动效",
            ],
            Self::Fonts => &[
                "界面字体",
                "UI 字号",
                "代码字体跟随界面字体",
                "代码字体",
                "代码字号",
                "制表符宽度",
                "显示代码行号",
                "自动换行",
                "连字",
            ],
            Self::Agents => &[
                "协同与原生直连检测",
                "后台健康探测间隔",
                "上下文压缩建议阈值",
                "原生代理健康清单",
            ],
            Self::Workspace => &[
                "默认基准分支",
                "隔离工作树创建目录规则",
                "跨工作树共享 Rust 编译缓存",
                "关闭前未提交提醒",
                "自动保存检查点",
                "提交表情前缀",
            ],
            Self::Security => &[
                "默认权限档位",
                "命令执行超时限制",
                "界面主目录脱敏折叠",
                "高危破坏性命令只读锁",
            ],
            Self::Remote => &[
                "局域网直连服务",
                "空闲自动锁定超时",
                "二维码与 6 位动态配对码",
                "已授权手机在线列表",
            ],
            Self::Shortcuts => &[
                "分类快捷键对照表",
                "版本与协议信息",
                "重开新手三步引导",
                "7 级色彩令牌自检表",
                "恢复全部默认设置",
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
    id: &'static str,
    title: &'static str,
    description: Option<&str>,
    control: impl gpui::IntoElement,
) -> gpui::AnyElement {
    use gpui::{InteractiveElement, IntoElement, ParentElement, Styled};
    let mut row = SettingRow::new(id, title);
    if let Some(text) = description {
        row = row.description(text);
    }
    let row = row.control(control);
    gpui::div()
        .flex_none()
        .debug_selector(move || format!("settings:{id}"))
        .child(row)
        .into_any_element()
}

/// 主题模式可读文案（偏好 Schema 的 `themeMode`，语义与 `settings.theme.*` 一致）。
pub fn theme_mode_label(mode: soxu_protocol::ThemeMode) -> &'static str {
    match mode {
        soxu_protocol::ThemeMode::Dark => "纯黑深色",
        soxu_protocol::ThemeMode::Light => "纯净浅色",
        soxu_protocol::ThemeMode::System => "跟随系统",
    }
}

/// 强调色预设文案（`accentPreset`）。
pub fn accent_label(preset: AccentPresetId) -> &'static str {
    match preset {
        AccentPresetId::Emerald => "翡翠",
        AccentPresetId::Ocean => "海洋",
        AccentPresetId::Violet => "紫罗兰",
        AccentPresetId::Amber => "琥珀",
        AccentPresetId::Rose => "玫瑰",
        AccentPresetId::Cyan => "青蓝",
        AccentPresetId::Custom => "自定义",
    }
}

/// 密度文案（`density`）。
pub fn density_label(density: DensityMode) -> &'static str {
    match density {
        DensityMode::Compact => "紧凑",
        DensityMode::Comfortable => "舒适",
    }
}

/// 行距文案（`uiLineHeight`）。
pub fn line_height_label(mode: LineHeightMode) -> &'static str {
    match mode {
        LineHeightMode::Compact => "紧凑",
        LineHeightMode::Normal => "标准",
        LineHeightMode::Relaxed => "宽松",
    }
}

/// 时间戳文案（`timestampFormat`）。
pub fn timestamp_label(mode: TimestampFormatMode) -> &'static str {
    match mode {
        TimestampFormatMode::Relative => "相对时间",
        TimestampFormatMode::Absolute => "绝对时间",
    }
}

/// 工作树位置文案（`worktreeLocation`）。
pub fn worktree_label(mode: WorktreeLocationMode) -> &'static str {
    match mode {
        WorktreeLocationMode::Sibling => "同级目录",
        WorktreeLocationMode::Central => "集中管理",
    }
}

/// 权限档位文案（`defaultPermission`）。
pub fn permission_label(level: soxu_protocol::PermissionLevel) -> &'static str {
    match level {
        soxu_protocol::PermissionLevel::Plan => "计划",
        soxu_protocol::PermissionLevel::ReadOnly => "只读",
        soxu_protocol::PermissionLevel::Ask => "询问",
        soxu_protocol::PermissionLevel::AutoEdit => "自动编辑",
        soxu_protocol::PermissionLevel::FullAccess => "完全访问",
        soxu_protocol::PermissionLevel::Turbo => "Turbo",
    }
}
