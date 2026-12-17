//! 面板尺寸与密度。

use super::*;

use crate::i18n::LocalizedStr;
use crate::i18n::text::state as copy;

/// 面板标识。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelId {
    /// 左栏（快速对话与项目树）。
    Sidebar,
    /// 右栏（上下文与审阅）。
    Inspector,
}

impl PanelId {
    /// 默认宽度（令牌 `layout.sidebarDefault` / `layout.inspectorDefault`）。
    pub fn default_width(self) -> f32 {
        match self {
            Self::Sidebar => layout::SIDEBAR_DEFAULT_PX,
            Self::Inspector => layout::INSPECTOR_DEFAULT_PX,
        }
    }

    /// 最小宽度（令牌 `layout.sidebarMin` / `layout.inspectorMin`）。
    pub fn min_width(self) -> f32 {
        match self {
            Self::Sidebar => layout::SIDEBAR_MIN_PX,
            Self::Inspector => layout::INSPECTOR_MIN_PX,
        }
    }

    /// 最大宽度（令牌 `layout.sidebarMax` / `layout.inspectorMax`）。
    pub fn max_width(self) -> f32 {
        match self {
            Self::Sidebar => layout::SIDEBAR_MAX_PX,
            Self::Inspector => layout::INSPECTOR_MAX_PX,
        }
    }

    /// 对应标题栏开关按钮。
    pub fn toggle_focus(self) -> FocusReturn {
        match self {
            Self::Sidebar => FocusReturn::SidebarToggle,
            Self::Inspector => FocusReturn::InspectorToggle,
        }
    }
}

/// 单个面板的显隐与宽度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelState {
    /// 是否显示。
    pub visible: bool,
    /// 宽度（px，恒定落在 `[min, max]`）。
    pub width: f32,
}

impl PanelState {
    /// 按面板契约创建。
    pub fn new(panel: PanelId, visible: bool) -> Self {
        Self {
            visible,
            width: panel.default_width(),
        }
    }

    /// 设置宽度并钳制到极值。
    pub fn set_width(&mut self, panel: PanelId, width: f32) {
        self.width = width.clamp(panel.min_width(), panel.max_width());
    }

    /// 恢复默认宽度（双击分隔条语义）。
    pub fn reset_width(&mut self, panel: PanelId) {
        self.width = panel.default_width();
    }
}

/// 界面密度（`pages/07` §7.2：`compact 32px` / `comfortable 38px` 行高）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Density {
    /// 紧凑。
    Compact,
    /// 舒适（默认）。
    #[default]
    Comfortable,
}

impl Density {
    /// 全部取值。
    pub const ALL: [Self; 2] = [Self::Compact, Self::Comfortable];

    /// 左栏行高（px）。
    pub fn row_height(self) -> f32 {
        match self {
            // 令牌只提供 `sizing.sidebarRowHeight = 36`；紧凑态取 32（`pages/07` 字面值）
            // 与默认行的差值，留待 #309 统一裁决令牌（证据见 docs/dev）。
            Self::Compact => 32.0,
            Self::Comfortable => sizing::SIDEBAR_ROW_HEIGHT_PX,
        }
    }

    /// 中文标签。
    pub const fn label(self) -> LocalizedStr {
        match self {
            Self::Compact => copy::DENSITY_COMPACT,
            Self::Comfortable => copy::DENSITY_COMFORTABLE,
        }
    }

    /// 切换下一档。
    pub fn cycled(self) -> Self {
        match self {
            Self::Compact => Self::Comfortable,
            Self::Comfortable => Self::Compact,
        }
    }
}
