//! 工作台状态与只读访问器。

use super::*;

/// 工作台壳层状态。
#[derive(Debug)]
pub struct WorkbenchState {
    /// 左栏。
    pub sidebar: PanelState,
    /// 右栏。
    pub inspector: PanelState,
    /// 树展开集合（键与 `SidebarRow::expand_key` 同源）。
    pub expanded: BTreeSet<String>,
    /// 会话页签。
    pub tabs: SessionTabs,
    /// 覆盖层宿主（Esc 单一裁决者）。
    pub overlay: OverlayHost,
    /// Toast 队列。
    pub toasts: ToastQueue,
    /// 主题偏好（由 [`Effect::SyncTheme`] 同步到全局）。
    pub theme: ThemeMode,
    /// 界面密度。
    pub density: Density,
    /// 减弱动效。
    pub reduce_motion: bool,
    /// 当前界面语言。
    pub locale: String,
    /// 当前选中的工作区。
    pub active_workspace: Option<String>,
    /// 右栏的页签、基准、过滤与选中状态。
    pub right_panel: RightPanelState,
    /// 手机配对表单（输入/模式/错误状态）。
    pub pairing: crate::modals::PairingModal,
    /// 左栏底部「导入本地历史」空列表是否展开。
    pub import_history_open: bool,
    /// 是否显示待处理收件箱。
    pub inbox_open: bool,
    pub(super) pending_close: Option<super::close_warning::PendingClose>,
}

impl Default for WorkbenchState {
    fn default() -> Self {
        Self {
            // 宽断点默认四栏并排；窄断点由壳层按抽屉策略忽略 visible。
            sidebar: PanelState::new(PanelId::Sidebar, true),
            inspector: PanelState::new(PanelId::Inspector, true),
            expanded: BTreeSet::new(),
            tabs: SessionTabs::new(),
            overlay: OverlayHost::new(),
            toasts: ToastQueue::new(),
            theme: ThemeMode::System,
            density: Density::comfortable(),
            reduce_motion: false,
            locale: crate::i18n::LOCALE_DEFAULT.to_owned(),
            active_workspace: None,
            right_panel: RightPanelState::placeholder(),
            pairing: crate::modals::PairingModal::default(),
            import_history_open: false,
            inbox_open: false,
            pending_close: None,
        }
    }
}

impl Density {
    /// 默认密度（舒适）。
    pub(super) const fn comfortable() -> Self {
        Self::Comfortable
    }
}

impl WorkbenchState {
    /// 初始状态（四栏并排、跟随系统主题、无页签）。
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置弹窗只读视图。
    pub fn settings(&self) -> &SettingsDialog {
        self.overlay.settings()
    }

    /// 是否存在模态级覆盖层。
    pub fn modal_open(&self) -> bool {
        self.overlay.modal_open()
    }

    /// 是否有任何覆盖层处于打开态（决定壳层是否绘制遮罩）。
    pub fn any_overlay_open(&self) -> bool {
        self.overlay.modal_open()
            || self.overlay.palette().is_open()
            || self.overlay.left_drawer_open()
            || self.overlay.right_drawer_open()
    }

    /// 当前选中的工作区（页签选中会话时同步回到其工作区行）。
    pub fn active_workspace(&self) -> Option<&str> {
        self.active_workspace.as_deref()
    }
}
