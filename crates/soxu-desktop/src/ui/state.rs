//! 工作台壳层状态与 reducer（Soxu #306）。
//!
//! 分层与不变量：
//! - [`WorkbenchState`] 只保存内存快照：面板显隐/宽度、树展开集合、页签、主题、密度、
//!   减弱动效、当前覆盖层、Toast 队列。**不保存** `StateSnapshot` 本体，避免每帧深拷贝；
//! - [`WorkbenchAction`] 是壳层全部动作的封闭枚举，鼠标与键盘最终都归一到这里；
//! - [`ActionBus::dispatch`] 是唯一的迁移入口：`action + 上下文 → 状态迁移 + 副作用`，
//!   纯逻辑、无 I/O、无时钟读取（`now_ms` 由调用方注入），因此可完整单测；
//! - 副作用 [`Effect`] 显式返回给壳层执行（发请求、还焦、同步全局主题），reducer 自己
//!   绝不直接触碰 `DaemonConnection` 或 `Window`。
//!
//! 「不得静默无反应」的实现方式：任何尚未开放的入口都必须产出
//! [`ToastLevel::Warning`] / [`ToastLevel::Danger`] 且带 `remediation` 文案的 Toast。

use std::collections::{BTreeSet, VecDeque};

use soxu_protocol::{DensityMode, RpcCommand, StateSnapshot};

use crate::modals::ModalKind;
use crate::right_panel::{
    DiffLoadState, FilterFocus, ParsedDiff, PatchState, PtyState, RightPanelState, RightPanelTab,
    ScriptsLoadState, StartDecision,
};
use crate::search::{SearchAction, SearchCatalog, SearchSection};
use crate::settings::{SettingsDialog, SettingsSection};
use crate::theme::theme_state::ThemeMode;
use crate::tokens::{layout, sizing};

use crate::ui::overlay::{EscOutcome, FocusReturn, OverlayHost, OverlayKind, OverlayOpen};
use crate::ui::requests::{PendingRequestKind, RequestContext};
use crate::ui::tabs::{SessionTab, SessionTabs};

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
    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact => "紧凑",
            Self::Comfortable => "舒适",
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

/// Toast 语义级别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToastLevel {
    /// 成功。
    Success,
    /// 警告（动作已完成但需注意）。
    Warning,
    /// 危险（动作失败或未开放）。
    Danger,
    /// 信息。
    Info,
}

impl ToastLevel {
    /// 中文标签（无障碍朗读与图标语义）。
    pub const fn label(self) -> &'static str {
        match self {
            Self::Success => "成功",
            Self::Warning => "警告",
            Self::Danger => "错误",
            Self::Info => "提示",
        }
    }

    /// 自动消退时长（毫秒）。
    pub const fn dwell_ms(self) -> u64 {
        match self {
            Self::Success | Self::Info => 3_200,
            Self::Warning => 4_500,
            Self::Danger => 6_000,
        }
    }
}

/// 一条 Toast。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    /// 稳定标识（手动关闭与自动消退共用）。
    pub id: u64,
    /// 级别。
    pub level: ToastLevel,
    /// 主文案。
    pub title: String,
    /// 详细文案（失败时放 `summary_zh` 与 `remediation_zh`）。
    pub detail: Option<String>,
    /// 到期时刻（毫秒）。
    pub expires_at_ms: u64,
}

/// Toast 队列：可堆叠、可自动消退、不会被输入舱遮挡（可见数量有上限）。
#[derive(Debug, Default)]
pub struct ToastQueue {
    items: VecDeque<Toast>,
    next_id: u64,
    /// 因超过可见上限而被折叠掉的数量（诊断：说明确实发生过堆叠）。
    folded: u64,
}

impl ToastQueue {
    /// 同时可见的最大条数（超过后旧的先消退，保证不遮住输入舱）。
    pub const MAX_VISIBLE: usize = 3;

    /// 空队列。
    pub fn new() -> Self {
        Self::default()
    }

    /// 压入一条 Toast，返回其 ID；超过可见上限时先淘汰最旧的一条。
    pub fn push(
        &mut self,
        level: ToastLevel,
        title: impl Into<String>,
        detail: Option<String>,
        now_ms: u64,
    ) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        if self.items.len() >= Self::MAX_VISIBLE {
            self.items.pop_front();
            self.folded = self.folded.saturating_add(1);
        }
        self.items.push_back(Toast {
            id,
            level,
            title: title.into(),
            detail,
            expires_at_ms: now_ms.saturating_add(level.dwell_ms()),
        });
        id
    }

    /// 手动关闭一条。
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|toast| toast.id != id);
        self.items.len() != before
    }

    /// 推进时钟：移除已到期的 Toast，返回移除条数。
    pub fn tick(&mut self, now_ms: u64) -> usize {
        let before = self.items.len();
        self.items.retain(|toast| toast.expires_at_ms > now_ms);
        before - self.items.len()
    }

    /// 全部 Toast（渲染顺序：旧 → 新）。
    pub fn iter(&self) -> impl Iterator<Item = &Toast> {
        self.items.iter()
    }

    /// 条数。
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 被折叠掉的历史条数。
    pub fn folded(&self) -> u64 {
        self.folded
    }

    /// 最近一条（测试与状态栏诊断用）。
    pub fn latest(&self) -> Option<&Toast> {
        self.items.back()
    }
}

/// reducer 执行所需的只读上下文。
#[derive(Clone, Copy, Debug)]
pub struct ActionContext<'a> {
    /// 当前时刻（毫秒）。
    pub now_ms: u64,
    /// 命令面板的纯内存目录。
    pub catalog: &'a SearchCatalog,
    /// 守护进程是否已连接（`Online`）。
    pub connected: bool,
    /// 最近一次快照（仅用于构造空态判断，不复制）。
    pub snapshot: Option<&'a StateSnapshot>,
    /// 当前视口是否窄到右栏必须以抽屉形态出现（`PanelVisibility::Drawer`）。
    pub narrow: bool,
    /// 当前视口是否需要用抽屉展示左栏。
    pub sidebar_narrow: bool,
    /// 本连接握手中守护进程声明的能力位（`None` = 未知/旧版，按不可用处理）。
    ///
    /// reducer 只用它做**准入判定**（菜单可见性、是否发请求），不缓存也不推导：
    /// 权威来源始终是 `DaemonStatus::capabilities`。
    pub capabilities: Option<&'a soxu_protocol::DaemonFeatureSet>,
}

/// 打开面板或操作面板内部控件时的焦点目标。
///
/// [`FocusReturn`] 表示关闭覆盖层后返回的触发控件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusTarget {
    /// 左抽屉的键盘入口。
    LeftDrawer,
    /// 右栏根（列表/工具栏的键盘上下文）。
    RightPanelRoot,
    /// Diff `/` 过滤输入框。
    DiffFilter,
    /// Files `/` 过滤输入框。
    FileFilter,
    /// 脚本过滤输入框。
    ScriptFilter,
}

/// reducer 产出的副作用（由壳层执行，reducer 自身不做 I/O）。
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// 向守护进程发出一条请求。
    Daemon {
        /// 请求语义（决定结局回到哪个控件）。
        kind: PendingRequestKind,
        /// 协议命令。
        command: RpcCommand,
    },
    /// 经只读副握手同步快照与主连接游标。
    ResyncSnapshot,
    /// 把真实焦点还给某个控件。
    RestoreFocus(FocusReturn),
    /// 左抽屉遮罩卸载后再将焦点还给标题栏开关。
    RestoreLeftDrawerFocus,
    /// 把焦点送入面板（无窗口路径先登记，下一帧执行）。
    Focus(FocusTarget),
    /// 把当前偏好交给偏好存储（在线下发守护进程、离线落盘）。
    ApplyPreferences,
    /// 应用偏好并同步新的界面字号到窗口 rem 基准。
    ApplyPreferencesWithFontSize(u8),
    /// 带回滚上下文的守护进程请求。
    DaemonWithContext {
        /// 请求语义。
        kind: PendingRequestKind,
        /// 协议命令。
        command: RpcCommand,
        /// 失败/成功分派所需的上下文。
        context: RequestContext,
    },
    /// 重新拉取工作区 Diff 清单（壳层负责解析工作区/会话 ID 与基准）。
    LoadDiff,
    /// 读取当前选中文件的补丁。
    LoadDiffReview,
    /// 按目录前缀加载文件清单（`""` 为根）。
    LoadDirectory(String),
    /// 加载受管脚本清单。
    LoadScripts,
    /// 启动受管脚本（高风险脚本须先经确认态）。
    RunScript {
        /// 脚本标识。
        script_id: String,
    },
    /// 停止受管脚本。
    StopScript {
        /// 运行 ID。
        run_id: String,
        /// 是否强制终止进程树。
        force: bool,
    },
    /// 打开终端会话（壳层解析工作区与尺寸）。
    OpenPty,
    /// 关闭终端会话。
    ClosePty,
    /// 写入终端输入。
    WritePty {
        /// 待写入的按键序列/文本。
        data: String,
    },
    /// 复制终端本地缓冲到系统剪贴板。
    CopyTerminalBuffer,
    /// 读取系统剪贴板并写入终端。
    PasteIntoTerminal,
    /// 终端尺寸变化（列 × 行，已去抖）。
    ResizePty {
        /// 列数。
        columns: u16,
        /// 行数。
        rows: u16,
    },
    /// 读取脚本运行详情（只读）。
    InspectScript {
        /// 运行 ID。
        run_id: String,
    },
    /// 请求重连守护进程。
    ReconnectDaemon,
    /// 同步全局主题偏好。
    SyncTheme(ThemeMode),
    /// 同步全局语言。
    SyncLocale(String),
    /// 执行命令面板动作。
    SearchAction(SearchAction),
    /// 弹出工作区目录选择器（需要 `Window`，由壳层执行）。
    ///
    /// 选择器与输入舱 `+` 菜单的「选择目录」同源（`cx.prompt_for_paths`），
    /// 本效果只负责把「用户点了打开工作区」传递到壳层，不携带任何文件系统访问。
    PickWorkspaceDirectory,
}

/// 工作台壳层的全部动作。
#[derive(Clone, Debug, PartialEq)]
pub enum WorkbenchAction {
    /// 切换左栏显隐。
    ToggleSidebar,
    /// 切换右栏显隐。
    ToggleInspector,
    /// 拖动分隔条设置面板宽度。
    SetPanelWidth {
        /// 目标面板。
        panel: PanelId,
        /// 新宽度（px，未钳制）。
        width: f32,
    },
    /// 双击分隔条恢复默认宽度。
    ResetPanelWidth(PanelId),
    /// 展开/折叠某个分组或项目。
    ToggleTreeNode(String),
    /// 选中一个工作区行。
    ActivateWorkspace(String),
    /// 选中一个会话（同时切换页签）。
    ActivateSession(String),
    /// 打开/聚焦一个页签。
    OpenTab(SessionTab),
    /// 关闭一个页签。
    CloseTab(String),
    /// 关闭当前页签。
    CloseActiveTab,
    /// 打开工作区（#322）：弹出目录选择器，选中后用 `open_workspace` 登记。
    ///
    /// reducer 不做 I/O，实际选择器由壳层按 [`Effect::PickWorkspaceDirectory`] 弹出。
    OpenWorkspace,
    /// 打开工作区成功后的「揭示」动作（#322）：展开所属项目并选中该工作区。
    ///
    /// 项目默认收起，只设 `active_workspace` 会让选中落在看不见的行上；
    /// 本动作把它抬到 reducer 里，纯内存可测，壳层不再自己拼状态。
    RevealWorkspace {
        /// 所属项目标识。
        project_id: String,
        /// 要选中的工作区标识。
        workspace_id: String,
    },
    /// 在页签间循环切换。
    CycleTab(i32),
    /// 打开命令面板。
    OpenSearch,
    /// 关闭命令面板（不经过 Esc 的两段语义）。
    CloseSearch,
    /// 命令面板输入变化。
    SetSearchQuery(String),
    /// 推进命令面板防抖窗口。
    PollSearch,
    /// 命令面板选中移动。
    SearchMove(i32),
    /// 命令面板分区跳转。
    SearchSectionJump(i32),
    /// 命令面板执行选中项。
    SearchConfirm,
    /// 打开设置。
    OpenSettings,
    /// 关闭设置。
    CloseSettings,
    /// 切换设置分区。
    SelectSettingsSection(SettingsSection),
    /// 设置分区键盘导航。
    SettingsNavigate(i32),
    /// 设置搜索框输入。
    SetSettingsQuery(String),
    /// 打开业务模态。
    OpenModal(ModalKind),
    /// 关闭当前模态。
    CloseModal,
    /// 切换左右抽屉。
    ToggleDrawer(OverlayKind),
    /// 循环切换主题偏好（深色 → 浅色 → 跟随系统）。
    CycleTheme,
    /// 直接设置主题偏好。
    SetTheme(ThemeMode),
    /// 切换界面语言。
    SetLocale(String),
    /// 切换界面密度。
    CycleDensity,
    /// 切换减弱动效。
    ToggleReduceMotion,
    /// 切换设置中的代码字体跟随选项。
    ToggleCodeFollowsUi,
    /// 设置界面字号。
    SetUiFontSize(u8),
    /// 设置强调色预设。
    SetAccentPreset(soxu_protocol::AccentPresetId),
    /// 把当前偏好交给存储（在线下发、离线落盘）。
    PersistPreferences,
    /// 归档或恢复一个目标。
    SetArchived {
        /// 目标（快速对话或工作区）。
        target: soxu_protocol::SessionTarget,
        /// 是否归档。
        archived: bool,
    },
    /// 归档或恢复一个工作区。
    SetWorkspaceArchived {
        /// 工作区标识。
        workspace_id: String,
        /// 是否归档。
        archived: bool,
    },
    /// 归档或恢复一个会话（目标由快照解析）。
    SetSessionArchived {
        /// 会话标识。
        session_id: String,
        /// 是否归档。
        archived: bool,
    },
    /// 取消注册一个工作区。
    ForgetWorkspace(String),
    /// 把子代理独立成页签。
    DetachSubagent(String),
    /// 展开/收起左栏底部的本地历史导入空列表。
    ToggleImportHistory,
    /// 左栏 `+` 新建快速对话。
    CreateQuickChat,
    /// 切换右栏页签（鼠标点击或 `←/→`）。
    ActivateRightPanelTab(RightPanelTab),
    /// 循环切换右栏页签（`delta = ±1`）。
    CycleRightPanelTab(i32),
    /// 跳到首个/末个右栏页签（`Home` / `End`）。
    RightPanelTabBoundary {
        /// `true` 为末个页签。
        last: bool,
    },
    /// 循环切换 Diff 基准。
    CycleDiffBase(i32),
    /// 切换单栏/双栏（原始选择；窄屏仍强制单栏）。
    ToggleDiffViewMode,
    /// `/` 聚焦 Diff 过滤（清空旧过滤词）。
    FocusDiffFilter,
    /// Diff 过滤词变化。
    SetDiffFilter(String),
    /// `Esc` 退出 Diff 过滤并还原焦点。
    EscapeDiffFilter,
    /// Diff 文件选择移动（`↑/↓`）。
    MoveDiffSelection(i32),
    /// Diff 文件选择首/末项。
    DiffSelectionBoundary {
        /// `true` 为末项。
        last: bool,
    },
    /// 点击选中某个 Diff 文件（原始清单下标）。
    SelectDiffFile(usize),
    /// `/` 聚焦 Files 过滤。
    FocusFileFilter,
    /// Files 过滤词变化。
    SetFileFilter(String),
    /// `Esc` 退出 Files 过滤并还原焦点。
    EscapeFileFilter,
    /// Files 选择移动（`↑/↓`）。
    MoveFileSelection(i32),
    /// Files 选择首/末项。
    FileSelectionBoundary {
        /// `true` 为末项。
        last: bool,
    },
    /// 点击选中 Files 页签的某一行（过滤后下标）。
    SelectFileRow(usize),
    /// 手动重试 Diff 清单。
    RetryDiff,
    /// 手动重试单文件补丁。
    RetryDiffReview,
    /// 手动重试文件树（根清单）。
    RetryFiles,
    /// 手动重试脚本清单。
    RetryScripts,
    /// 选中脚本行。
    SelectScriptRow(usize),
    /// 打开脚本详情（有运行 ID 时由壳层发起 `InspectScript`）。
    InspectScriptRow(usize),
    /// 关闭脚本详情。
    CloseScriptDetail,
    /// 终端渲染区尺寸变化（`on_prepaint` 测量后由壳层派发）。
    TerminalResize {
        /// 列数。
        columns: u16,
        /// 行数。
        rows: u16,
    },
    /// 脚本列表内选择移动（`↑/↓`）。
    MoveScriptSelection(i32),
    /// 进入脚本过滤框。
    FocusScriptFilter,
    /// 更新脚本筛选词。
    SetScriptFilter(String),
    /// 请求启动脚本（高风险先进入确认态）。
    RequestScriptRun(usize),
    /// 请求停止脚本；`force = true` 时先进入强制停止确认。
    RequestScriptStop {
        /// 条目下标。
        index: usize,
        /// 是否强制终止进程树。
        force: bool,
    },
    /// 确认待定的脚本动作。
    ConfirmScriptPending,
    /// 取消待定的脚本动作。
    CancelScriptPending,
    /// 请求重连守护进程。
    ReconnectDaemon,
    /// 打开或重连当前会话的终端。
    RetryTerminal,
    /// 关闭当前会话的终端。
    CloseTerminal,
    /// 清空终端显示缓冲（本地清屏）。
    ClearTerminal,
    /// 复制终端缓冲。
    CopyTerminal,
    /// 粘贴剪贴板到终端。
    PasteTerminal,
    /// 终端按键（文本/组合键路由后的结果）。
    TerminalKey(crate::ui::keyboard::TerminalAction),
    /// 会话切换时同步终端视图（保留各自缓冲）。
    SyncTerminalSession(String),
    /// 联动：打开右栏 Diff 页签并定位到一个文件（`None` 表示保留当前选择）。
    RevealDiff {
        /// 仓库相对路径。
        path: Option<String>,
    },
    /// 联动：切到检查点基准并重新拉取 Diff。
    RevealCheckpointDiff {
        /// 检查点 ID。
        checkpoint_id: String,
    },
    /// 请求重取首屏快照。
    RefreshSnapshot,
    /// 一次性覆盖层 Esc。
    Escape,
    /// 压入一条 Toast（成功/提示）。
    Notify {
        /// 级别。
        level: ToastLevel,
        /// 主文案。
        title: String,
        /// 详细文案。
        detail: Option<String>,
    },
    /// 手动关闭一条 Toast。
    DismissToast(u64),
    /// 推进 Toast 时钟。
    TickToasts,
    /// 执行一条检索动作（命令面板确认后）。
    RunSearchAction(SearchAction),
    /// 配对输入变化。
    SetPairingInput(String),
    /// 配对传输模式切换。
    SetPairingMode(soxu_protocol::PairingTransportMode),
    /// 提交配对请求（校验失败必须给出可执行错误）。
    PairingSubmit,
}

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
    /// 右栏（#308）：页签/基准/过滤/选中的**唯一**状态持有者。
    pub right_panel: RightPanelState,
    /// 手机配对表单（输入/模式/错误状态）。
    pub pairing: crate::modals::PairingModal,
    /// 左栏底部「导入本地历史」空列表是否展开。
    pub import_history_open: bool,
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
        }
    }
}

impl Density {
    /// 默认密度（舒适）。
    const fn comfortable() -> Self {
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

    /// 应用一条动作，返回需要壳层执行的副作用。
    pub fn dispatch(&mut self, action: WorkbenchAction, ctx: &ActionContext<'_>) -> Vec<Effect> {
        if !ctx.connected
            && matches!(
                action,
                WorkbenchAction::RefreshSnapshot
                    | WorkbenchAction::RetryDiff
                    | WorkbenchAction::RetryDiffReview
                    | WorkbenchAction::RetryFiles
                    | WorkbenchAction::RetryScripts
                    | WorkbenchAction::RetryTerminal
            )
        {
            self.toasts.push(
                ToastLevel::Warning,
                "守护进程未连接",
                Some("请先启动守护进程或点击状态栏重连".to_owned()),
                ctx.now_ms,
            );
            return Vec::new();
        }

        match action {
            WorkbenchAction::ToggleSidebar => {
                if ctx.sidebar_narrow {
                    return self.toggle_sidebar_drawer(ctx.now_ms);
                }
                self.sidebar.visible = !self.sidebar.visible;
                Vec::new()
            }
            WorkbenchAction::ToggleInspector => {
                // 窄屏：右栏是**抽屉覆盖层**，不参与并排布局，也不改并排可见性。
                if ctx.narrow {
                    match self
                        .overlay
                        .toggle_right_drawer(FocusReturn::InspectorToggle)
                    {
                        OverlayOpen::Opened => {
                            let mut effects = vec![Effect::Focus(FocusTarget::RightPanelRoot)];
                            effects.extend(self.ensure_active_tab_loaded());
                            return effects;
                        }
                        OverlayOpen::AlreadyOpen => return Vec::new(),
                        OverlayOpen::RejectedModalLock => {
                            self.warn_locked("右栏抽屉", ctx.now_ms);
                            return Vec::new();
                        }
                    }
                }
                self.inspector.visible = !self.inspector.visible;
                if self.inspector.visible {
                    // 唤出右栏同时把键盘焦点送进去（`Ctrl/Cmd+J` 的完整语义），
                    // 并确保当前页签的数据已发起过请求。
                    let mut effects = vec![Effect::Focus(FocusTarget::RightPanelRoot)];
                    effects.extend(self.ensure_active_tab_loaded());
                    effects
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::SetPanelWidth { panel, width } => {
                self.panel_mut(panel).set_width(panel, width);
                Vec::new()
            }
            WorkbenchAction::ResetPanelWidth(panel) => {
                self.panel_mut(panel).reset_width(panel);
                Vec::new()
            }
            WorkbenchAction::ToggleTreeNode(key) => {
                if !self.expanded.remove(&key) {
                    self.expanded.insert(key);
                }
                Vec::new()
            }
            WorkbenchAction::ActivateWorkspace(workspace_id) => self.select_workspace(workspace_id),
            WorkbenchAction::ActivateSession(session_id) => self.activate_session(&session_id, ctx),
            WorkbenchAction::OpenTab(tab) => {
                self.tabs.open(tab);
                Vec::new()
            }
            WorkbenchAction::CloseTab(session_id) => {
                self.tabs.close(&session_id);
                Vec::new()
            }
            WorkbenchAction::CloseActiveTab => {
                self.tabs.close_active();
                Vec::new()
            }
            WorkbenchAction::CycleTab(delta) => {
                self.tabs.cycle_active(delta);
                Vec::new()
            }
            WorkbenchAction::OpenSearch => {
                match self
                    .overlay
                    .open_palette(ctx.catalog, FocusReturn::SearchTrigger)
                {
                    OverlayOpen::Opened => Vec::new(),
                    OverlayOpen::AlreadyOpen => Vec::new(),
                    OverlayOpen::RejectedModalLock => {
                        self.warn_locked("搜索面板", ctx.now_ms);
                        Vec::new()
                    }
                }
            }
            WorkbenchAction::CloseSearch => {
                if self.overlay.palette().is_open() {
                    let outcome = self.overlay.escape(ctx.catalog);
                    return focus_effect(outcome);
                }
                Vec::new()
            }
            WorkbenchAction::SetSearchQuery(query) => {
                self.overlay.palette_mut().set_query(query, ctx.now_ms);
                Vec::new()
            }
            WorkbenchAction::PollSearch => {
                self.overlay.palette_mut().poll(ctx.now_ms, ctx.catalog);
                Vec::new()
            }
            WorkbenchAction::SearchMove(delta) => {
                self.overlay.palette_mut().move_selection(delta);
                Vec::new()
            }
            WorkbenchAction::SearchSectionJump(delta) => {
                self.overlay.palette_mut().jump_section(delta);
                Vec::new()
            }
            WorkbenchAction::SearchConfirm => match self.overlay.confirm_palette() {
                Some(action) => {
                    let focus = self
                        .overlay
                        .take_focus_return()
                        .map_or_else(Vec::new, |target| vec![Effect::RestoreFocus(target)]);
                    let mut effects = focus;
                    effects.extend(self.run_search_action(action, ctx));
                    effects
                }
                None => {
                    self.toasts.push(
                        ToastLevel::Warning,
                        "没有可执行的结果",
                        Some("改用 ↑↓ 选择一行，或先输入关键词缩小范围".to_owned()),
                        ctx.now_ms,
                    );
                    Vec::new()
                }
            },
            WorkbenchAction::OpenSettings => {
                match self.overlay.open_settings(FocusReturn::SettingsButton) {
                    OverlayOpen::Opened => Vec::new(),
                    OverlayOpen::AlreadyOpen => Vec::new(),
                    OverlayOpen::RejectedModalLock => {
                        self.warn_locked("设置", ctx.now_ms);
                        Vec::new()
                    }
                }
            }
            WorkbenchAction::CloseSettings => {
                if self.overlay.settings().is_open() {
                    let outcome = self.overlay.escape(ctx.catalog);
                    return focus_effect(outcome);
                }
                Vec::new()
            }
            WorkbenchAction::SelectSettingsSection(section) => {
                self.overlay.activate_settings_section(section);
                Vec::new()
            }
            WorkbenchAction::SettingsNavigate(delta) => {
                self.overlay.settings_mut().navigate(delta);
                Vec::new()
            }
            WorkbenchAction::SetSettingsQuery(query) => {
                self.overlay.settings_mut().set_query(query);
                Vec::new()
            }
            WorkbenchAction::OpenModal(kind) => self.open_modal(kind, ctx),
            WorkbenchAction::CloseModal => {
                if self.overlay.modals().is_open() {
                    let outcome = self.overlay.escape(ctx.catalog);
                    return focus_effect(outcome);
                }
                Vec::new()
            }
            WorkbenchAction::ToggleDrawer(OverlayKind::LeftDrawer) if ctx.sidebar_narrow => {
                self.toggle_sidebar_drawer(ctx.now_ms)
            }
            WorkbenchAction::ToggleDrawer(kind) => {
                if kind == OverlayKind::RightDrawer {
                    self.overlay
                        .toggle_right_drawer(FocusReturn::InspectorToggle);
                }
                Vec::new()
            }
            WorkbenchAction::CycleTheme => {
                let next = match self.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::System,
                    ThemeMode::System => ThemeMode::Dark,
                };
                self.theme = next;
                self.overlay
                    .settings_mut()
                    .set_theme_mode(theme_mode_to_protocol(next));
                // 必须给出可辨识反馈：同域主题（System→Dark）画面可能几乎不变，
                // 只靠色板无法向用户/验收证明按钮已生效。
                self.toasts.push(
                    ToastLevel::Info,
                    format!("主题已切换为「{}」", theme_label(next)),
                    Some("按钮保持选中态表示已显式指定主题；再点一次继续循环".to_owned()),
                    ctx.now_ms,
                );
                vec![Effect::SyncTheme(next)]
            }
            WorkbenchAction::SetTheme(mode) => {
                self.theme = mode;
                self.overlay
                    .settings_mut()
                    .set_theme_mode(theme_mode_to_protocol(mode));
                vec![Effect::SyncTheme(mode)]
            }
            WorkbenchAction::SetLocale(locale) => {
                self.locale = locale.clone();
                self.overlay.settings_mut().set_locale_preference(&locale);
                vec![Effect::SyncLocale(locale)]
            }
            WorkbenchAction::CycleDensity => {
                self.density = self.density.cycled();
                let density = if self.density == crate::ui::state::Density::Compact {
                    DensityMode::Compact
                } else {
                    DensityMode::Comfortable
                };
                self.overlay.settings_mut().set_density(density);
                Vec::new()
            }
            WorkbenchAction::ToggleCodeFollowsUi => {
                self.overlay.settings_mut().toggle_code_follows_ui();
                Vec::new()
            }
            WorkbenchAction::ToggleReduceMotion => {
                self.reduce_motion = !self.reduce_motion;
                self.overlay
                    .settings_mut()
                    .set_reduce_motion(self.reduce_motion);
                vec![Effect::ApplyPreferences]
            }
            WorkbenchAction::SetUiFontSize(size) => {
                let size = self.overlay.settings_mut().set_ui_font_size(size);
                vec![Effect::ApplyPreferencesWithFontSize(size)]
            }
            WorkbenchAction::SetAccentPreset(preset) => {
                self.overlay.settings_mut().set_accent_preset(preset);
                vec![Effect::ApplyPreferences]
            }
            WorkbenchAction::PersistPreferences => vec![Effect::ApplyPreferences],
            WorkbenchAction::ToggleImportHistory => {
                self.import_history_open = !self.import_history_open;
                Vec::new()
            }
            WorkbenchAction::SetWorkspaceArchived {
                workspace_id,
                archived,
            } => self.set_archived(
                soxu_protocol::SessionTarget::Workspace {
                    workspace_id: workspace_id.clone(),
                },
                archived,
                ctx,
            ),
            WorkbenchAction::SetSessionArchived {
                session_id,
                archived,
            } => {
                let target = ctx.snapshot.and_then(|snapshot| {
                    snapshot
                        .sessions
                        .iter()
                        .find(|session| session.session_id == *session_id)
                        .map(|session| session.target.clone())
                });
                match target {
                    Some(target) => self.set_archived(target, archived, ctx),
                    None => {
                        self.toasts.push(
                            ToastLevel::Warning,
                            crate::i18n::text::SESSION_MISSING,
                            Some(crate::i18n::text::SESSION_MISSING_HINT.to_owned()),
                            ctx.now_ms,
                        );
                        Vec::new()
                    }
                }
            }
            WorkbenchAction::SetArchived { target, archived } => {
                self.set_archived(target, archived, ctx)
            }
            WorkbenchAction::ForgetWorkspace(workspace_id) => {
                if !ctx.connected {
                    self.toasts.push(
                        ToastLevel::Danger,
                        crate::i18n::text::FORGET_OFFLINE,
                        Some(crate::i18n::text::OFFLINE_HINT.to_owned()),
                        ctx.now_ms,
                    );
                    return Vec::new();
                }
                vec![Effect::DaemonWithContext {
                    kind: PendingRequestKind::ForgetWorkspace,
                    command: RpcCommand::ForgetWorkspace {
                        workspace_id: workspace_id.clone(),
                    },
                    context: RequestContext::ForgetWorkspace {
                        workspace_id: workspace_id.clone(),
                    },
                }]
            }
            WorkbenchAction::DetachSubagent(subagent_id) => {
                if !ctx.connected {
                    self.toasts.push(
                        ToastLevel::Danger,
                        crate::i18n::text::DETACH_OFFLINE,
                        Some(crate::i18n::text::OFFLINE_HINT.to_owned()),
                        ctx.now_ms,
                    );
                    return Vec::new();
                }
                vec![Effect::DaemonWithContext {
                    kind: PendingRequestKind::DetachSubagent,
                    command: RpcCommand::DetachSubagent {
                        subagent_id: subagent_id.clone(),
                    },
                    context: RequestContext::DetachSubagent {
                        subagent_id: subagent_id.clone(),
                    },
                }]
            }
            WorkbenchAction::CreateQuickChat => self.create_quick_chat(ctx),
            WorkbenchAction::OpenWorkspace => self.open_workspace(ctx),
            WorkbenchAction::RevealWorkspace {
                project_id,
                workspace_id,
            } => {
                self.expanded.insert(format!("project:{project_id}"));
                // 选中即权威目标：右栏旧数据与在途请求必须同时失效（阻断 5）。
                self.select_workspace(workspace_id)
            }
            WorkbenchAction::ActivateRightPanelTab(tab) => {
                let changed = self.right_panel.active != tab;
                self.right_panel.activate(tab);
                if changed {
                    self.ensure_active_tab_loaded()
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::CycleRightPanelTab(delta) => {
                self.right_panel.cycle_tab(delta);
                Vec::new()
            }
            WorkbenchAction::RightPanelTabBoundary { last } => {
                self.right_panel.activate_boundary(last);
                Vec::new()
            }
            WorkbenchAction::CycleDiffBase(delta) => {
                self.right_panel.diff.cycle_base(delta);
                // 换基准必须重取：旧清单属于旧基准，不得继续展示。
                self.reload_diff()
            }
            WorkbenchAction::ToggleDiffViewMode => {
                self.right_panel.diff.mode = self.right_panel.diff.mode.toggled();
                Vec::new()
            }
            WorkbenchAction::FocusDiffFilter => self.focus_filter(FilterFocus::Diff),
            WorkbenchAction::SetDiffFilter(text) => {
                self.right_panel.diff.set_filter(text);
                Vec::new()
            }
            WorkbenchAction::EscapeDiffFilter => self.escape_filter(FilterFocus::Diff),
            WorkbenchAction::MoveDiffSelection(delta) => {
                let before = self.right_panel.diff.selected;
                self.right_panel.diff.select_step(delta);
                if self.right_panel.diff.selected != before {
                    self.begin_review()
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::DiffSelectionBoundary { last } => {
                let before = self.right_panel.diff.selected;
                self.right_panel.diff.select_boundary(last);
                if self.right_panel.diff.selected != before {
                    self.begin_review()
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::SelectDiffFile(index) => {
                let before = self.right_panel.diff.selected;
                self.right_panel.diff.select(index);
                if self.right_panel.diff.selected != before {
                    self.begin_review()
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::FocusFileFilter => self.focus_filter(FilterFocus::Files),
            WorkbenchAction::SetFileFilter(text) => {
                self.right_panel.set_filter(text);
                Vec::new()
            }
            WorkbenchAction::EscapeFileFilter => self.escape_filter(FilterFocus::Files),
            WorkbenchAction::MoveFileSelection(delta) => {
                self.right_panel.move_selection(delta);
                Vec::new()
            }
            WorkbenchAction::FileSelectionBoundary { last } => {
                self.right_panel.selection_boundary(last);
                Vec::new()
            }
            WorkbenchAction::SelectFileRow(index) => self.activate_file_row(index, ctx),
            WorkbenchAction::RetryDiff => self.reload_diff(),
            WorkbenchAction::RetryDiffReview => self.begin_review(),
            WorkbenchAction::RetryFiles => self.reload_files(),
            WorkbenchAction::RetryScripts => self.reload_scripts(),
            WorkbenchAction::InspectScriptRow(index) => {
                match self.right_panel.scripts.open_detail(index) {
                    Some(run_id) => vec![Effect::InspectScript { run_id }],
                    None => Vec::new(),
                }
            }
            WorkbenchAction::CloseScriptDetail => {
                self.right_panel.scripts.close_detail();
                Vec::new()
            }
            WorkbenchAction::FocusScriptFilter => self.focus_filter(FilterFocus::Scripts),
            WorkbenchAction::SetScriptFilter(text) => {
                self.right_panel.scripts.filter = text;
                self.right_panel.scripts.selected = None;
                Vec::new()
            }
            WorkbenchAction::MoveScriptSelection(delta) => {
                self.right_panel.scripts.select_step(delta);
                Vec::new()
            }
            WorkbenchAction::TerminalResize { columns, rows } => {
                let Some(session_id) = self.right_panel.terminal.active_key().map(str::to_owned)
                else {
                    return Vec::new();
                };
                match self
                    .right_panel
                    .terminal
                    .begin_resize(&session_id, columns, rows)
                {
                    Some((columns, rows)) => vec![Effect::ResizePty { columns, rows }],
                    // 同一尺寸不重复下发（去抖）。
                    None => Vec::new(),
                }
            }
            WorkbenchAction::SelectScriptRow(index) => {
                if index < self.right_panel.scripts.entries.len() {
                    self.right_panel.scripts.selected = Some(index);
                    self.right_panel.scripts.confirm = None;
                }
                Vec::new()
            }
            WorkbenchAction::RequestScriptRun(index) => {
                match self.right_panel.scripts.request_start(index, now_dt(ctx)) {
                    StartDecision::Start { script_id } => vec![Effect::RunScript { script_id }],
                    StartDecision::NeedsConfirm => Vec::new(),
                    StartDecision::AlreadyRunning => {
                        self.toasts.push(
                            ToastLevel::Info,
                            "该脚本已在运行".to_owned(),
                            Some("先停止当前运行，再重新启动".to_owned()),
                            ctx.now_ms,
                        );
                        Vec::new()
                    }
                    StartDecision::Missing => {
                        self.toasts.push(
                            ToastLevel::Warning,
                            "脚本条目已不存在".to_owned(),
                            Some("清单可能已更新，先点刷新".to_owned()),
                            ctx.now_ms,
                        );
                        Vec::new()
                    }
                }
            }
            WorkbenchAction::RequestScriptStop { index, force } => {
                if force {
                    match self.right_panel.scripts.request_force_stop(index) {
                        crate::right_panel::StopDecision::NeedsConfirm => Vec::new(),
                        _ => {
                            self.toasts.push(
                                ToastLevel::Warning,
                                "没有可强制停止的运行".to_owned(),
                                Some("该脚本当前不在运行状态".to_owned()),
                                ctx.now_ms,
                            );
                            Vec::new()
                        }
                    }
                } else {
                    match self.right_panel.scripts.request_stop(index) {
                        crate::right_panel::StopDecision::Stop { run_id } => {
                            vec![Effect::StopScript {
                                run_id,
                                force: false,
                            }]
                        }
                        _ => {
                            self.toasts.push(
                                ToastLevel::Warning,
                                "没有可停止的运行".to_owned(),
                                Some("等待服务端确认启动后再停止".to_owned()),
                                ctx.now_ms,
                            );
                            Vec::new()
                        }
                    }
                }
            }
            WorkbenchAction::ConfirmScriptPending => {
                if let Some(script_id) = self.right_panel.scripts.confirm_start(now_dt(ctx)) {
                    vec![Effect::RunScript { script_id }]
                } else if let Some(run_id) = self.right_panel.scripts.confirm_force_stop() {
                    vec![Effect::StopScript {
                        run_id,
                        force: true,
                    }]
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::CancelScriptPending => {
                self.right_panel.scripts.cancel_confirm();
                Vec::new()
            }
            WorkbenchAction::ReconnectDaemon => vec![Effect::ReconnectDaemon],
            WorkbenchAction::RetryTerminal => {
                if let Some(session_id) = self.right_panel.terminal.active_key().map(str::to_owned)
                {
                    self.right_panel.terminal.begin_reconnect(&session_id);
                    vec![Effect::OpenPty]
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::CloseTerminal => vec![Effect::ClosePty],
            WorkbenchAction::ClearTerminal => {
                if let Some(session_id) = self.right_panel.terminal.active_key().map(str::to_owned)
                {
                    self.right_panel.terminal.clear(&session_id);
                }
                Vec::new()
            }
            WorkbenchAction::CopyTerminal => vec![Effect::CopyTerminalBuffer],
            WorkbenchAction::PasteTerminal => vec![Effect::PasteIntoTerminal],
            WorkbenchAction::TerminalKey(action) => self.terminal_key(action, ctx),
            WorkbenchAction::SyncTerminalSession(session_id) => {
                self.sync_terminal_session(session_id)
            }
            WorkbenchAction::RevealDiff { path } => self.reveal_diff(path, ctx),
            WorkbenchAction::RevealCheckpointDiff { checkpoint_id } => {
                self.reveal_checkpoint_diff(checkpoint_id, ctx)
            }
            WorkbenchAction::RefreshSnapshot => vec![Effect::ResyncSnapshot],
            WorkbenchAction::Escape => {
                let outcome = self.overlay.escape(ctx.catalog);
                focus_effect(outcome)
            }
            WorkbenchAction::Notify {
                level,
                title,
                detail,
            } => {
                self.toasts.push(level, title, detail, ctx.now_ms);
                Vec::new()
            }
            WorkbenchAction::DismissToast(id) => {
                self.toasts.dismiss(id);
                Vec::new()
            }
            WorkbenchAction::TickToasts => {
                self.toasts.tick(ctx.now_ms);
                Vec::new()
            }
            WorkbenchAction::RunSearchAction(action) => self.run_search_action(action, ctx),
            WorkbenchAction::SetPairingInput(text) => {
                self.pairing.input = text;
                self.pairing.error = None;
                Vec::new()
            }
            WorkbenchAction::SetPairingMode(mode) => {
                self.pairing.set_mode(mode);
                Vec::new()
            }
            WorkbenchAction::PairingSubmit => self.pairing_submit(ctx),
        }
    }

    /// 提交配对：校验失败必须给出可执行错误（不得静默）。
    fn pairing_submit(&mut self, ctx: &ActionContext<'_>) -> Vec<Effect> {
        match self.pairing.submit() {
            Ok(request) => {
                if !ctx.connected {
                    self.toasts.push(
                        ToastLevel::Danger,
                        "配对请求未发出",
                        Some(
                            "守护进程未连接：等待状态栏回到「守护进程已连接」后再提交，输入内容已保留"
                                .to_owned(),
                        ),
                        ctx.now_ms,
                    );
                    return Vec::new();
                }
                let transport = self.pairing.mode;
                self.toasts.push(
                    ToastLevel::Info,
                    "配对请求已提交",
                    Some(format!("传输模式：{transport:?}，等待守护进程返回配对结果")),
                    ctx.now_ms,
                );
                let _ = request;
                vec![Effect::Daemon {
                    kind: PendingRequestKind::Other,
                    command: RpcCommand::CreatePairingOffer { transport },
                }]
            }
            Err(error) => {
                let message = error.message().to_string();
                self.pairing.error = Some(error);
                self.toasts.push(
                    ToastLevel::Danger,
                    "配对输入无效",
                    Some(message),
                    ctx.now_ms,
                );
                Vec::new()
            }
        }
    }

    fn toggle_sidebar_drawer(&mut self, now_ms: u64) -> Vec<Effect> {
        match self.overlay.toggle_left_drawer(FocusReturn::SidebarToggle) {
            OverlayOpen::Opened if self.overlay.left_drawer_open() => {
                vec![Effect::Focus(FocusTarget::LeftDrawer)]
            }
            OverlayOpen::Opened => vec![Effect::RestoreLeftDrawerFocus],
            OverlayOpen::AlreadyOpen => Vec::new(),
            OverlayOpen::RejectedModalLock => {
                self.warn_locked("左栏抽屉", now_ms);
                Vec::new()
            }
        }
    }

    /// 确保当前右栏页签的数据已加载（首次切入或显式重试）。
    fn ensure_active_tab_loaded(&mut self) -> Vec<Effect> {
        match self.right_panel.active {
            RightPanelTab::Diff => self.ensure_diff_loaded(),
            RightPanelTab::Files => self.ensure_files_loaded(),
            RightPanelTab::Scripts => self.ensure_scripts_loaded(),
            // 终端由会话同步驱动（`SyncTerminalSession`），切页签本身不重复开窗。
            RightPanelTab::Terminal => Vec::new(),
        }
    }

    /// 首次加载脚本清单。
    fn ensure_scripts_loaded(&mut self) -> Vec<Effect> {
        if self.right_panel.scripts.load != ScriptsLoadState::Idle {
            return Vec::new();
        }
        self.reload_scripts()
    }

    /// 强制重取脚本清单。
    fn reload_scripts(&mut self) -> Vec<Effect> {
        self.right_panel.scripts.begin_list(None);
        vec![Effect::LoadScripts]
    }

    /// 终端会话同步：新会话开一个窗，旧会话保留自己的缓冲。
    fn sync_terminal_session(&mut self, session_id: String) -> Vec<Effect> {
        let created = self.right_panel.terminal.activate(&session_id);
        let idle = self
            .right_panel
            .terminal
            .view(&session_id)
            .is_some_and(|view| view.state == PtyState::Idle);
        if created || idle {
            self.right_panel.terminal.begin_open(&session_id);
            vec![Effect::OpenPty]
        } else {
            Vec::new()
        }
    }

    /// 首次加载 Diff 清单：只有 `Idle` 才请求，已就绪/加载中不重复打。
    fn ensure_diff_loaded(&mut self) -> Vec<Effect> {
        if self.right_panel.diff.load != DiffLoadState::Idle {
            return Vec::new();
        }
        self.reload_diff()
    }

    /// 强制重取 Diff 清单（换基准 / 显式刷新）。
    fn reload_diff(&mut self) -> Vec<Effect> {
        self.right_panel.diff.begin_list(None);
        vec![Effect::LoadDiff]
    }

    /// 重取当前选中文件的补丁（选择变化 / 显式重试）。
    fn begin_review(&mut self) -> Vec<Effect> {
        if self.right_panel.diff.selected_path().is_none() {
            return Vec::new();
        }
        self.right_panel.diff.patch = PatchState::Loading;
        self.right_panel.diff.review_token = None;
        self.right_panel.diff.parsed = ParsedDiff::default();
        vec![Effect::LoadDiffReview]
    }

    /// 首次加载文件树根清单。
    fn ensure_files_loaded(&mut self) -> Vec<Effect> {
        if self.right_panel.files.root().is_some() {
            return Vec::new();
        }
        self.reload_files()
    }

    /// 强制重取文件树根清单。
    fn reload_files(&mut self) -> Vec<Effect> {
        self.right_panel.files.begin("", String::new());
        self.right_panel.file_selected = None;
        vec![Effect::LoadDirectory(String::new())]
    }

    /// 联动：打开右栏并定位到 Diff 文件。
    ///
    /// 三条硬约束：
    /// 1. **不重建整栏**：只切页签、选文件、给焦点；过滤词、滚动位置、其他页签状态原样保留；
    /// 2. **不重复请求**：同一文件已经选中且补丁不再是 `Idle` 时不再发 `ReadDiffReview`；
    /// 3. **清单未到达也能定位**：把路径记为 `pending_reveal`，列表回填后自动选中。
    fn reveal_diff(&mut self, path: Option<String>, ctx: &ActionContext<'_>) -> Vec<Effect> {
        self.inspector.visible = true;
        if ctx.narrow && !self.overlay.right_drawer_open() {
            self.overlay
                .toggle_right_drawer(FocusReturn::InspectorToggle);
        }
        self.right_panel.activate(RightPanelTab::Diff);
        let mut effects = Vec::new();
        if self.right_panel.diff.load == DiffLoadState::Idle {
            effects.extend(self.reload_diff());
        }
        let Some(path) = path else {
            // 无具体文件：保留当前选择；没有选择时选第一个（由 apply_list 保证）。
            effects.push(Effect::Focus(FocusTarget::RightPanelRoot));
            return effects;
        };
        let target = self
            .right_panel
            .diff
            .files
            .iter()
            .position(|file| file.path() == path);
        let Some(index) = target else {
            self.right_panel.diff.pending_reveal = Some(path);
            if self.right_panel.diff.load == DiffLoadState::Ready
                && !self.right_panel.diff.files.is_empty()
            {
                self.toasts.push(
                    ToastLevel::Info,
                    "该文件不在当前变更清单中".to_owned(),
                    Some("它可能没有差异，或已被过滤词隐藏；换基准或清空过滤后重试".to_owned()),
                    ctx.now_ms,
                );
            }
            effects.push(Effect::Focus(FocusTarget::RightPanelRoot));
            return effects;
        };
        // 目标被过滤词隐藏时清空过滤（与本次定位直接相关，不属于“无关状态被重置”）。
        if !self
            .right_panel
            .diff
            .matches_filter(&self.right_panel.diff.files[index])
        {
            self.right_panel.diff.filter.clear();
            self.toasts.push(
                ToastLevel::Info,
                "已清空过滤词以定位目标文件".to_owned(),
                None,
                ctx.now_ms,
            );
        }
        let same_selection = self.right_panel.diff.selected == Some(index);
        let patch_settled = self.right_panel.diff.patch != PatchState::Idle;
        if !(same_selection && patch_settled) {
            self.right_panel.diff.select(index);
            effects.extend(self.begin_review());
        }
        effects.push(Effect::Focus(FocusTarget::RightPanelRoot));
        effects
    }

    /// 联动：切到检查点基准。
    ///
    /// 现状说明（#308）：检查点候选尚未接入会话检查点列表，
    /// 因此这里只用链接给出的 ID，并显式提示该现状，不假装有完整候选列表。
    fn reveal_checkpoint_diff(
        &mut self,
        checkpoint_id: String,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        self.inspector.visible = true;
        if ctx.narrow && !self.overlay.right_drawer_open() {
            self.overlay
                .toggle_right_drawer(FocusReturn::InspectorToggle);
        }
        self.right_panel.activate(RightPanelTab::Diff);
        self.right_panel.diff.base = crate::right_panel::DiffBase::Checkpoint(checkpoint_id);
        let mut effects = self.reload_diff();
        self.toasts.push(
            ToastLevel::Info,
            "已切到检查点基准".to_owned(),
            Some("检查点候选尚未接入会话检查点列表：当前只使用本次链接的检查点 ID".to_owned()),
            ctx.now_ms,
        );
        effects.push(Effect::Focus(FocusTarget::RightPanelRoot));
        effects
    }

    /// 终端按键：运行中才写 PTY；复制/清屏/粘贴走各自通道。
    fn terminal_key(
        &mut self,
        action: crate::ui::keyboard::TerminalAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        use crate::ui::keyboard::TerminalAction;
        match action {
            TerminalAction::Write(data) => {
                if self.right_panel.terminal.accepts_input() {
                    vec![Effect::WritePty { data }]
                } else {
                    self.toasts.push(
                        ToastLevel::Info,
                        "终端当前不接受输入".to_owned(),
                        Some("会话未运行：点「重连」重新打开终端".to_owned()),
                        ctx.now_ms,
                    );
                    Vec::new()
                }
            }
            TerminalAction::Copy => vec![Effect::CopyTerminalBuffer],
            TerminalAction::Clear => {
                if let Some(session_id) = self.right_panel.terminal.active_key().map(str::to_owned)
                {
                    self.right_panel.terminal.clear(&session_id);
                }
                Vec::new()
            }
            TerminalAction::Paste => vec![Effect::PasteIntoTerminal],
        }
    }

    /// 点击文件树行：目录展开（必要时按前缀补取）、文件转交 Diff、不可打开给原因。
    fn activate_file_row(&mut self, index: usize, ctx: &ActionContext<'_>) -> Vec<Effect> {
        use crate::right_panel::FileRowAction;
        match self.right_panel.activate_file_row(index) {
            FileRowAction::ToggleDirectory {
                prefix, needs_load, ..
            } => {
                self.right_panel.file_selected = Some(index);
                if needs_load {
                    self.right_panel.files.begin(&prefix, String::new());
                    vec![Effect::LoadDirectory(prefix)]
                } else {
                    Vec::new()
                }
            }
            FileRowAction::OpenFile { path } => {
                self.right_panel.file_selected = Some(index);
                if self.right_panel.select_diff_path(&path) {
                    self.right_panel.activate(RightPanelTab::Diff);
                    self.begin_review()
                } else {
                    self.toasts.push(
                        ToastLevel::Info,
                        format!("该文件没有变更：{path}"),
                        Some(
                            "当前基准下该路径与工作树一致，无法在变更对比中打开；可在编辑器查看"
                                .to_owned(),
                        ),
                        ctx.now_ms,
                    );
                    Vec::new()
                }
            }
            FileRowAction::Blocked { path, reason } => {
                self.toasts.push(
                    ToastLevel::Warning,
                    format!("无法打开 {path}"),
                    Some(reason),
                    ctx.now_ms,
                );
                Vec::new()
            }
        }
    }

    /// 进入 `/` 过滤输入态：只有当前页签支持过滤时才把焦点送进输入框。
    fn focus_filter(&mut self, target: FilterFocus) -> Vec<Effect> {
        // 目标页签与当前页签不一致时先切页签（`/` 永远作用于当前可见页签）。
        let expected = match target {
            FilterFocus::Diff => RightPanelTab::Diff,
            FilterFocus::Files => RightPanelTab::Files,
            FilterFocus::Scripts => RightPanelTab::Scripts,
        };
        if self.right_panel.active != expected {
            self.right_panel.activate(expected);
        }
        if self.right_panel.begin_filter().is_none() {
            return Vec::new();
        }
        vec![Effect::Focus(match target {
            FilterFocus::Diff => FocusTarget::DiffFilter,
            FilterFocus::Files => FocusTarget::FileFilter,
            FilterFocus::Scripts => FocusTarget::ScriptFilter,
        })]
    }

    /// 退出 `/` 过滤输入态：清空过滤词并把焦点还原到右栏根。
    fn escape_filter(&mut self, target: FilterFocus) -> Vec<Effect> {
        if self.right_panel.filter_focus != Some(target) {
            return Vec::new();
        }
        self.right_panel.end_filter();
        vec![Effect::Focus(FocusTarget::RightPanelRoot)]
    }

    fn panel_mut(&mut self, panel: PanelId) -> &mut PanelState {
        match panel {
            PanelId::Sidebar => &mut self.sidebar,
            PanelId::Inspector => &mut self.inspector,
        }
    }

    /// 激活会话；若它属于另一个工作区，选中与右栏绑定**同步切过去**。
    ///
    /// 阻断 4：旧实现只切页签、不动 `active_workspace`，于是跨工作区切会话后右栏仍按
    /// 旧选中取数（Files/Scripts 读旧数据，Diff 落到「没有可用会话」空态）。
    /// 现在会话激活与「选中 → rebind」走同一个权威写入口 [`Self::select_workspace`]。
    fn activate_session(&mut self, session_id: &str, ctx: &ActionContext<'_>) -> Vec<Effect> {
        let session = ctx.snapshot.and_then(|snapshot| {
            snapshot
                .sessions
                .iter()
                .find(|session| session.session_id == session_id && !session.archived)
        });
        let workspace_id = session.and_then(|session| match &session.target {
            soxu_protocol::SessionTarget::Workspace { workspace_id } => Some(workspace_id.clone()),
            soxu_protocol::SessionTarget::QuickChat { .. } => None,
        });
        let mut effects = Vec::new();
        if let Some(workspace_id) = workspace_id
            && self.active_workspace.as_deref() != Some(workspace_id.as_str())
        {
            effects.extend(self.select_workspace(workspace_id));
        }
        if self.tabs.activate(session_id) {
            return effects;
        }
        if let Some(session) = session {
            self.tabs
                .open(crate::ui::tabs::SessionTab::from_summary(session));
            return effects;
        }
        // 会话还不在快照里（例如左栏尚未同步快照）：给出可执行反馈。
        self.toasts.push(
            ToastLevel::Warning,
            format!("会话 {session_id} 尚未打开"),
            Some("先连接守护进程刷新工作台状态，再从命令面板重新打开".to_owned()),
            0,
        );
        effects
    }

    /// 归档/恢复的准入与请求构造（工作区与会话共用）。
    fn set_archived(
        &mut self,
        target: soxu_protocol::SessionTarget,
        archived: bool,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        if !ctx.connected {
            self.toasts.push(
                ToastLevel::Danger,
                crate::i18n::text::ARCHIVE_OFFLINE,
                Some(crate::i18n::text::OFFLINE_HINT.to_owned()),
                ctx.now_ms,
            );
            return Vec::new();
        }
        vec![Effect::DaemonWithContext {
            kind: PendingRequestKind::Archive,
            command: RpcCommand::ArchiveTarget {
                target: target.clone(),
                archived,
            },
            context: RequestContext::Archive { target, archived },
        }]
    }

    fn warn_locked(&mut self, what: &str, now_ms: u64) {
        self.toasts.push(
            ToastLevel::Warning,
            format!("{what}暂不可打开"),
            Some("先关闭当前弹窗（Esc）再打开；同一时刻只允许一个模态".to_owned()),
            now_ms,
        );
    }

    fn open_modal(&mut self, kind: ModalKind, ctx: &ActionContext<'_>) -> Vec<Effect> {
        match self.overlay.open_modal(kind, FocusReturn::WorkspaceRow) {
            OverlayOpen::Opened => {
                if matches!(kind, ModalKind::Commit | ModalKind::Rewind) {
                    // 写操作尚未开放：打开预览的同时必须给出可执行错误，不得静默。
                    self.toasts.push(
                        ToastLevel::Warning,
                        format!("{}尚未开放写操作", kind.label()),
                        Some(
                            "本次只显示预览与门禁状态；执行能力随 #307/#308 接线后再开放，未产生任何 Git 变更"
                                .to_owned(),
                        ),
                        ctx.now_ms,
                    );
                }
                Vec::new()
            }
            OverlayOpen::AlreadyOpen => Vec::new(),
            OverlayOpen::RejectedModalLock => {
                self.warn_locked(kind.label(), ctx.now_ms);
                Vec::new()
            }
        }
    }

    fn create_quick_chat(&mut self, ctx: &ActionContext<'_>) -> Vec<Effect> {
        if !ctx.connected {
            self.toasts.push(
                ToastLevel::Danger,
                "无法新建快速对话",
                Some(
                    "守护进程未连接：等待状态栏回到「守护进程已连接」后重试，或点击重连".to_owned(),
                ),
                ctx.now_ms,
            );
            return Vec::new();
        }
        vec![Effect::Daemon {
            kind: PendingRequestKind::CreateQuickChat,
            command: crate::ui::commands::create_quick_chat(),
        }]
    }

    /// 打开工作区入口：连接态 + 能力位前置校验后请求壳层弹出目录选择器。
    ///
    /// 能力门控在**菜单入口**就生效：旧版守护进程不发 `capabilities`（`None`）时
    /// 不得弹出选择器，也不得发出 `OpenWorkspace` 请求——否则用户选完目录只会拿到
    /// `Unsupported` 错误，属于「静默失败」。
    fn open_workspace(&mut self, ctx: &ActionContext<'_>) -> Vec<Effect> {
        if !ctx.connected {
            self.toasts.push(
                ToastLevel::Danger,
                "无法打开工作区",
                Some(
                    "守护进程未连接：等待状态栏回到「守护进程已连接」后重试，或点击重连".to_owned(),
                ),
                ctx.now_ms,
            );
            return Vec::new();
        }
        if !workspace_registry_available(ctx) {
            self.toasts.push(
                ToastLevel::Danger,
                "守护进程未开启工作区注册",
                Some(
                    "本次没有打开目录选择器，也没有发出请求：请在宿主配置中声明 workspace_registry 能力位并重启守护进程（旧版守护进程不支持该能力）"
                        .to_owned(),
                ),
                ctx.now_ms,
            );
            return Vec::new();
        }
        vec![Effect::PickWorkspaceDirectory]
    }

    /// 对账：选中的工作区已不在快照里时，清选中并让右栏失效。
    ///
    /// `ForgetWorkspace` 只删注册行、不级联会话，因此工作区行消失后仍可能有旧会话；
    /// 若不在此对账，选中会悬空指向一个不存在的行，Files/Scripts 读旧数据、
    /// Diff 卡在「没有可用会话」空态。返回 `true` 表示发生了对账。
    pub fn reconcile_workspaces(&mut self, known: &[String]) -> bool {
        let Some(selected) = self.active_workspace.clone() else {
            return false;
        };
        if known.iter().any(|workspace_id| workspace_id == &selected) {
            return false;
        }
        self.active_workspace = None;
        self.right_panel.rebind_workspace(None);
        true
    }

    /// 选中工作区：**工作区级请求的权威目标**。
    ///
    /// 切换选中时只做两件事：改写权威目标 + 让右栏旧数据与在途令牌失效，
    /// 然后按当前页签重新取数。旧数据不得跟随新选中显示，迟到响应也会因令牌失效被丢弃。
    fn select_workspace(&mut self, workspace_id: String) -> Vec<Effect> {
        self.active_workspace = Some(workspace_id.clone());
        if self.right_panel.rebind_workspace(Some(&workspace_id)) {
            return self.ensure_active_tab_loaded();
        }
        Vec::new()
    }

    /// 执行命令面板返回的语义动作。
    fn run_search_action(&mut self, action: SearchAction, ctx: &ActionContext<'_>) -> Vec<Effect> {
        match action {
            SearchAction::OpenSession { session_id } => self.activate_session(&session_id, ctx),
            SearchAction::OpenFile { path } => {
                self.inspector.visible = true;
                self.toasts.push(
                    ToastLevel::Info,
                    format!("已在右栏定位 {path}"),
                    Some("右栏 Diff/Files 的真实数据随 #308 接入".to_owned()),
                    ctx.now_ms,
                );
                Vec::new()
            }
            SearchAction::InsertSymbol { name, path } => {
                self.toasts.push(
                    ToastLevel::Warning,
                    format!("符号 {name} 尚未可插入"),
                    Some(format!("输入舱接线由 #307 完成；文件位置：{path}")),
                    ctx.now_ms,
                );
                Vec::new()
            }
            SearchAction::RunCommand { command } => match command.as_str() {
                "cmd.settings" => {
                    self.overlay.open_settings(FocusReturn::SearchTrigger);
                    Vec::new()
                }
                "cmd.toggle-theme" => {
                    let next = match self.theme {
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::System,
                        ThemeMode::System => ThemeMode::Dark,
                    };
                    self.theme = next;
                    self.toasts.push(
                        ToastLevel::Info,
                        format!("主题已切换为「{}」", theme_label(next)),
                        None,
                        ctx.now_ms,
                    );
                    vec![Effect::SyncTheme(next)]
                }
                other => {
                    self.toasts.push(
                        ToastLevel::Warning,
                        format!("命令「{other}」尚未实现"),
                        Some("该入口将随 #307/#308 接线；本次没有产生任何后端变更".to_owned()),
                        ctx.now_ms,
                    );
                    Vec::new()
                }
            },
        }
    }

    /// 打开搜索面板时构建目录（命令与推荐动作来自 `SearchCatalog::seeded`，
    /// 会话项由壳层按快照追加）。
    pub fn open_search_with(&mut self, ctx: &ActionContext<'_>) -> Vec<Effect> {
        self.dispatch(WorkbenchAction::OpenSearch, ctx)
    }

    /// 命令面板分区顺序（渲染用，来自搜索模型）。
    pub fn palette_sections(&self) -> [SearchSection; crate::search::SECTION_COUNT] {
        SearchSection::ALL
    }
}

/// 壳层主题模式 → 协议偏好枚举（唯一映射点）。
const fn theme_mode_to_protocol(mode: ThemeMode) -> soxu_protocol::ThemeMode {
    match mode {
        ThemeMode::Dark => soxu_protocol::ThemeMode::Dark,
        ThemeMode::Light => soxu_protocol::ThemeMode::Light,
        ThemeMode::System => soxu_protocol::ThemeMode::System,
    }
}

/// 由注入的毫秒时钟得到 `DateTime`（reducer 不读系统时钟，测试可确定断言）。
fn now_dt(ctx: &ActionContext<'_>) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp_millis(i64::try_from(ctx.now_ms).unwrap_or(0))
        .unwrap_or_else(chrono::Utc::now)
}

/// 主题模式中文标签（与 i18n `settings.theme.*` 同义）。
pub fn theme_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Dark => "纯黑深色",
        ThemeMode::Light => "纯净浅色",
        ThemeMode::System => "跟随系统",
    }
}

fn focus_effect(outcome: EscOutcome) -> Vec<Effect> {
    match outcome {
        EscOutcome::ClosedDrawer {
            kind: OverlayKind::LeftDrawer,
            ..
        } => {
            vec![Effect::RestoreLeftDrawerFocus]
        }
        EscOutcome::ClosedModal { focus }
        | EscOutcome::ClosedSearch { focus }
        | EscOutcome::ClosedDrawer { focus, .. } => vec![Effect::RestoreFocus(focus)],
        _ => Vec::new(),
    }
}

/// 动作总线：记录派发历史并转发给 reducer。
///
/// `history` 只保留最近 [`ActionBus::CAPACITY`] 条，供界面证据与回归断言使用
/// （不是日志系统，不落盘）。
#[derive(Debug, Default)]
pub struct ActionBus {
    history: VecDeque<WorkbenchAction>,
}

impl ActionBus {
    /// 历史保留条数。
    pub const CAPACITY: usize = 64;

    /// 空总线。
    pub fn new() -> Self {
        Self::default()
    }

    /// 派发一条动作：执行 reducer 并记录历史。
    pub fn dispatch(
        &mut self,
        state: &mut WorkbenchState,
        action: WorkbenchAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        if self.history.len() >= Self::CAPACITY {
            self.history.pop_front();
        }
        self.history.push_back(action.clone());
        state.dispatch(action, ctx)
    }

    /// 历史（旧 → 新）。
    pub fn history(&self) -> impl Iterator<Item = &WorkbenchAction> {
        self.history.iter()
    }

    /// 历史条数。
    pub fn len(&self) -> usize {
        self.history.len()
    }

    /// 是否没有历史。
    pub fn is_empty(&self) -> bool {
        self.history.is_empty()
    }
}

/// 工作区注册能力是否已由本次握手声明。
///
/// 缺省关闭：`None`（旧版守护进程/未连接）与未声明同义，均视为不可用。
#[must_use]
fn workspace_registry_available(ctx: &ActionContext<'_>) -> bool {
    ctx.capabilities.is_some_and(|declared| {
        declared.is_enabled(soxu_protocol::DaemonFeature::WorkspaceRegistry)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tabs::{SessionTab, TabStatus};
    use soxu_protocol::{DaemonFeature, DaemonFeatureSet};

    fn catalog() -> SearchCatalog {
        SearchCatalog::seeded()
    }

    fn ctx<'a>(now_ms: u64, catalog: &'a SearchCatalog) -> ActionContext<'a> {
        ActionContext {
            now_ms,
            catalog,
            connected: true,
            snapshot: None,
            narrow: false,
            sidebar_narrow: false,
            capabilities: None,
        }
    }

    #[test]
    fn refresh_reports_offline_and_dispatches_snapshot_when_online() {
        let catalog = catalog();
        let mut bus = ActionBus::new();
        let mut state = WorkbenchState::new();
        let online = ctx(100, &catalog);
        let offline = ActionContext {
            connected: false,
            ..online
        };

        assert!(
            bus.dispatch(&mut state, WorkbenchAction::RefreshSnapshot, &offline)
                .is_empty()
        );
        let toast = state.toasts.latest().expect("离线刷新应立即产生 Toast");
        assert_eq!(toast.title, "守护进程未连接");
        assert_eq!(
            toast.detail.as_deref(),
            Some("请先启动守护进程或点击状态栏重连")
        );
        let expires_at_ms = toast.expires_at_ms;
        bus.dispatch(
            &mut state,
            WorkbenchAction::TickToasts,
            &ctx(expires_at_ms, &catalog),
        );
        assert!(state.toasts.is_empty());

        assert_eq!(
            bus.dispatch(&mut state, WorkbenchAction::RefreshSnapshot, &online),
            vec![Effect::ResyncSnapshot],
        );
        assert!(state.toasts.is_empty());
    }

    #[test]
    fn panel_width_is_clamped_and_resettable() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();

        state.dispatch(
            WorkbenchAction::SetPanelWidth {
                panel: PanelId::Sidebar,
                width: 10.0,
            },
            &context,
        );
        assert_eq!(state.sidebar.width, PanelId::Sidebar.min_width());

        state.dispatch(
            WorkbenchAction::SetPanelWidth {
                panel: PanelId::Sidebar,
                width: 9_999.0,
            },
            &context,
        );
        assert_eq!(state.sidebar.width, PanelId::Sidebar.max_width());

        state.dispatch(WorkbenchAction::ResetPanelWidth(PanelId::Sidebar), &context);
        assert_eq!(state.sidebar.width, layout::SIDEBAR_DEFAULT_PX);
    }

    #[test]
    fn toggles_flip_visibility_without_touching_width() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        assert!(state.sidebar.visible && state.inspector.visible);

        state.dispatch(WorkbenchAction::ToggleSidebar, &context);
        state.dispatch(WorkbenchAction::ToggleInspector, &context);
        assert!(!state.sidebar.visible && !state.inspector.visible);
        assert_eq!(state.sidebar.width, layout::SIDEBAR_DEFAULT_PX);

        state.dispatch(WorkbenchAction::ToggleSidebar, &context);
        assert!(state.sidebar.visible);
    }

    #[test]
    fn tree_expansion_toggles_key_once() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state.dispatch(
            WorkbenchAction::ToggleTreeNode("project:p1".to_owned()),
            &context,
        );
        assert!(state.expanded.contains("project:p1"));
        state.dispatch(
            WorkbenchAction::ToggleTreeNode("project:p1".to_owned()),
            &context,
        );
        assert!(!state.expanded.contains("project:p1"));
    }

    #[test]
    fn closing_last_tab_keeps_state_consistent() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state.dispatch(
            WorkbenchAction::OpenTab(SessionTab::new("s1", "一", "codex", TabStatus::Idle)),
            &context,
        );
        assert_eq!(state.tabs.len(), 1);
        state.dispatch(WorkbenchAction::CloseActiveTab, &context);
        assert!(state.tabs.is_empty());
        assert_eq!(state.tabs.active_id(), None);
    }

    #[test]
    fn search_palette_opens_and_esc_clears_then_closes() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();

        state.dispatch(WorkbenchAction::OpenSearch, &context);
        assert!(state.overlay.palette().is_open());

        state.dispatch(WorkbenchAction::SetSearchQuery("设置".to_owned()), &context);
        state.dispatch(WorkbenchAction::PollSearch, &context);
        assert!(state.overlay.palette().has_query());

        let effects = state.dispatch(WorkbenchAction::Escape, &context);
        assert!(effects.is_empty(), "第一段 Esc 只清空，不还焦");
        assert!(!state.overlay.palette().has_query());

        let effects = state.dispatch(WorkbenchAction::Escape, &context);
        assert_eq!(
            effects,
            vec![Effect::RestoreFocus(FocusReturn::SearchTrigger)],
            "第二段 Esc 关闭并还焦到触发条"
        );
        assert!(!state.overlay.palette().is_open());
    }

    #[test]
    fn search_confirm_maps_known_commands_and_reports_unknown() {
        let catalog = catalog();
        let context = ctx(100, &catalog);
        let mut state = WorkbenchState::new();

        state.dispatch(WorkbenchAction::OpenSearch, &context);
        assert!(state.overlay.palette_mut().select("cmd.settings"));
        let effects = state.dispatch(WorkbenchAction::SearchConfirm, &context);
        assert!(effects.contains(&Effect::RestoreFocus(FocusReturn::SearchTrigger)));
        assert!(state.overlay.settings().is_open(), "命令必须真的打开设置");

        // 未知命令：必须给出「尚未实现」的可操作反馈，不得静默。
        state.dispatch(WorkbenchAction::CloseSettings, &context);
        let effects = state.dispatch(
            WorkbenchAction::RunSearchAction(SearchAction::RunCommand {
                command: "cmd.not-implemented".to_owned(),
            }),
            &context,
        );
        assert!(effects.is_empty());
        let toast = state.toasts.latest().expect("必须产出 Toast");
        assert_eq!(toast.level, ToastLevel::Warning);
        assert!(toast.title.contains("尚未实现"));
        assert!(toast.detail.as_deref().is_some_and(|d| !d.is_empty()));
    }

    #[test]
    fn command_palette_toggle_theme_syncs_global_preference() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        let before = state.theme;
        let effects = state.dispatch(
            WorkbenchAction::RunSearchAction(SearchAction::RunCommand {
                command: "cmd.toggle-theme".to_owned(),
            }),
            &context,
        );
        assert_ne!(state.theme, before);
        assert_eq!(effects, vec![Effect::SyncTheme(state.theme)]);
        assert!(state.toasts.latest().is_some());
    }

    #[test]
    fn commit_and_rewind_modal_report_unavailable_write_ops() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        for kind in [ModalKind::Commit, ModalKind::Rewind] {
            let mut state = WorkbenchState::new();
            state.dispatch(WorkbenchAction::OpenModal(kind), &context);
            assert_eq!(state.overlay.modals().kind(), Some(kind));
            let toast = state.toasts.latest().expect("必须给出可执行错误");
            assert_eq!(toast.level, ToastLevel::Warning);
            assert!(toast.title.contains("尚未开放写操作"));
            assert!(toast.detail.as_deref().is_some_and(|d| d.contains("#307")));
        }
    }

    #[test]
    fn single_modal_at_a_time_reports_lock() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state.dispatch(WorkbenchAction::OpenModal(ModalKind::Inspector), &context);
        state.dispatch(WorkbenchAction::OpenModal(ModalKind::Pairing), &context);
        assert_eq!(state.overlay.modals().kind(), Some(ModalKind::Inspector));

        state.dispatch(WorkbenchAction::OpenSearch, &context);
        assert!(!state.overlay.palette().is_open(), "模态锁定必须拒绝面板");
        assert!(state.toasts.latest().is_some(), "拒绝必须有可执行反馈");
    }

    /// #322：打开成功后必须同时展开所属项目并选中工作区（否则选中落在看不见的行上）。
    #[test]
    fn reveal_workspace_expands_project_and_selects_the_row() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        assert!(state.expanded.is_empty(), "项目默认收起");
        state.dispatch(
            WorkbenchAction::RevealWorkspace {
                project_id: "project:abc".to_owned(),
                workspace_id: "workspace:def".to_owned(),
            },
            &context,
        );
        assert!(
            state.expanded.contains("project:project:abc"),
            "所属项目必须被展开：{:?}",
            state.expanded
        );
        assert_eq!(state.active_workspace.as_deref(), Some("workspace:def"));
    }

    /// 阻断 4：能力位未声明（含旧版守护进程缺字段）时不得弹选择器、不得发请求。
    #[test]
    fn open_workspace_is_gated_by_the_registry_capability() {
        let catalog = catalog();
        let mut state = WorkbenchState::new();

        // 旧版守护进程：`capabilities = None`（缺字段）。
        let legacy = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: true,
            snapshot: None,
            narrow: false,
            sidebar_narrow: false,
            capabilities: None,
        };
        let effects = state.dispatch(WorkbenchAction::OpenWorkspace, &legacy);
        assert!(
            effects.is_empty(),
            "未声明能力时不得弹选择器，也不得发请求：{effects:?}"
        );
        assert!(
            state
                .toasts
                .latest()
                .is_some_and(|toast| toast.title.contains("工作区注册")),
            "必须给出可执行提示，而不是静默失败"
        );

        // 已声明但缺 workspace_registry：同样拒绝。
        let partial = DaemonFeatureSet::from_features([DaemonFeature::WorkspaceDiff]);
        let partial_ctx = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: true,
            snapshot: None,
            narrow: false,
            sidebar_narrow: false,
            capabilities: Some(&partial),
        };
        assert!(
            state
                .dispatch(WorkbenchAction::OpenWorkspace, &partial_ctx)
                .is_empty()
        );

        // 明确声明后才放行。
        let declared = DaemonFeatureSet::from_features([DaemonFeature::WorkspaceRegistry]);
        let ready = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: true,
            snapshot: None,
            narrow: false,
            sidebar_narrow: false,
            capabilities: Some(&declared),
        };
        assert_eq!(
            state.dispatch(WorkbenchAction::OpenWorkspace, &ready),
            vec![Effect::PickWorkspaceDirectory]
        );
    }

    /// 阻断 4：切到属于另一工作区的会话时，选中与会话绑定必须同步切过去。
    #[test]
    fn activating_a_session_from_another_workspace_rebinds_the_panel() {
        let catalog = catalog();
        let snapshot = StateSnapshot {
            sessions: vec![soxu_protocol::SessionSummary {
                session_id: "session:b".to_owned(),
                target: soxu_protocol::SessionTarget::Workspace {
                    workspace_id: "workspace:b".to_owned(),
                },
                title: "B 工作区会话".to_owned(),
                agent_id: "codex".to_owned(),
                model_id: "codex-default".to_owned(),
                thinking: None,
                permission: soxu_protocol::PermissionLevel::Ask,
                lifecycle: soxu_protocol::TurnLifecycleState::Idle,
                bucket: soxu_protocol::WorkspaceBucket::Done,
                archived: false,
                native_session_id: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            }],
            ..StateSnapshot::default()
        };
        let context = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: true,
            snapshot: Some(&snapshot),
            narrow: false,
            sidebar_narrow: false,
            capabilities: None,
        };
        let mut state = WorkbenchState::new();
        state.dispatch(
            WorkbenchAction::RevealWorkspace {
                project_id: "project:a".to_owned(),
                workspace_id: "workspace:a".to_owned(),
            },
            &context,
        );
        // 夹具：右栏已经加载了 A 工作区的数据并持有在途令牌。
        let token = crate::right_panel::DiffListToken {
            request_id: "desktop-rpc-a".to_owned(),
            base: crate::right_panel::DiffBase::Uncommitted,
        };
        state.right_panel.diff.begin_list(Some(token.clone()));
        assert!(
            state
                .right_panel
                .diff
                .apply_list(&token, vec![diff_file("src/a.rs")], None)
        );

        // 会话属于 B 工作区：激活它必须把选中改到 B。
        state.tabs.open(SessionTab::new(
            "session:b",
            "B 工作区会话",
            "codex",
            TabStatus::Idle,
        ));
        state.dispatch(
            WorkbenchAction::ActivateSession("session:b".to_owned()),
            &context,
        );
        assert_eq!(
            state.active_workspace.as_deref(),
            Some("workspace:b"),
            "会话所属工作区必须是新的选中"
        );
        assert_eq!(
            state.right_panel.bound_workspace.as_deref(),
            Some("workspace:b"),
            "右栏必须重新绑定到新工作区"
        );
        assert!(
            state.right_panel.diff.files.is_empty() && state.right_panel.diff.list_token.is_none(),
            "旧工作区的清单与令牌必须全部失效"
        );
    }

    /// 阻断 5：选中的工作区被移除后，选中与右栏必须当场对账（不留悬空选中）。
    #[test]
    fn removed_active_workspace_clears_selection_and_panel() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state.dispatch(
            WorkbenchAction::RevealWorkspace {
                project_id: "project:a".to_owned(),
                workspace_id: "workspace:a".to_owned(),
            },
            &context,
        );
        let token = crate::right_panel::DiffListToken {
            request_id: "desktop-rpc-1".to_owned(),
            base: crate::right_panel::DiffBase::Uncommitted,
        };
        state.right_panel.diff.begin_list(Some(token.clone()));
        assert!(
            state
                .right_panel
                .diff
                .apply_list(&token, vec![diff_file("src/a.rs")], None)
        );

        // 快照里已经没这个工作区了。
        assert!(state.reconcile_workspaces(&["workspace:b".to_owned()]));
        assert_eq!(state.active_workspace, None, "悬空选中必须清掉");
        assert_eq!(state.right_panel.bound_workspace, None);
        assert!(
            state.right_panel.diff.files.is_empty() && state.right_panel.diff.list_token.is_none(),
            "右栏必须因对账而失效"
        );

        // 仍在快照里的工作区不得被误清。
        state.dispatch(
            WorkbenchAction::RevealWorkspace {
                project_id: "project:b".to_owned(),
                workspace_id: "workspace:b".to_owned(),
            },
            &context,
        );
        assert!(!state.reconcile_workspaces(&["workspace:b".to_owned()]));
        assert_eq!(state.active_workspace.as_deref(), Some("workspace:b"));
    }

    /// 阻断 5：切换选中工作区必须失效已加载面板与在途令牌，并按当前页签重新取数。
    #[test]
    fn switching_workspace_invalidates_panels_and_inflight_tokens() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();

        state.dispatch(
            WorkbenchAction::RevealWorkspace {
                project_id: "project:a".to_owned(),
                workspace_id: "workspace:a".to_owned(),
            },
            &context,
        );
        // 夹具：让右栏已经加载过数据并持有在途令牌。
        let token = crate::right_panel::DiffListToken {
            request_id: "desktop-rpc-1".to_owned(),
            base: crate::right_panel::DiffBase::Uncommitted,
        };
        state.right_panel.diff.begin_list(Some(token.clone()));
        assert!(
            state
                .right_panel
                .diff
                .apply_list(&token, vec![diff_file("src/a.rs")], None)
        );
        assert_eq!(state.right_panel.diff.files.len(), 1);

        let effects = state.dispatch(
            WorkbenchAction::RevealWorkspace {
                project_id: "project:b".to_owned(),
                workspace_id: "workspace:b".to_owned(),
            },
            &context,
        );
        assert_eq!(state.active_workspace.as_deref(), Some("workspace:b"));
        assert_eq!(
            state.right_panel.bound_workspace.as_deref(),
            Some("workspace:b")
        );
        assert!(
            state.right_panel.diff.files.is_empty()
                && state.right_panel.diff.list_token.is_none()
                && state.right_panel.diff.patch == crate::right_panel::PatchState::Idle,
            "旧工作区的清单/补丁/令牌必须全部失效"
        );
        assert_eq!(
            effects,
            vec![Effect::LoadDiff],
            "失效后必须按当前页签重新取数"
        );

        // 迟到响应（旧令牌）不得覆盖新选中。
        assert!(
            !state
                .right_panel
                .diff
                .apply_list(&token, vec![diff_file("src/old.rs")], None),
            "旧令牌响应必须被丢弃"
        );
        assert!(state.right_panel.diff.files.is_empty());
    }

    /// 阻断 5：重复选中同一工作区不得清空已加载数据（避免每次点击都闪白）。
    #[test]
    fn reselecting_the_same_workspace_keeps_loaded_panels() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state.dispatch(
            WorkbenchAction::RevealWorkspace {
                project_id: "project:a".to_owned(),
                workspace_id: "workspace:a".to_owned(),
            },
            &context,
        );
        let token = crate::right_panel::DiffListToken {
            request_id: "desktop-rpc-1".to_owned(),
            base: crate::right_panel::DiffBase::Uncommitted,
        };
        state.right_panel.diff.begin_list(Some(token.clone()));
        assert!(
            state
                .right_panel
                .diff
                .apply_list(&token, vec![diff_file("src/a.rs")], None)
        );

        let effects = state.dispatch(
            WorkbenchAction::RevealWorkspace {
                project_id: "project:a".to_owned(),
                workspace_id: "workspace:a".to_owned(),
            },
            &context,
        );
        assert!(effects.is_empty(), "同选中不得重复取数：{effects:?}");
        assert_eq!(state.right_panel.diff.files.len(), 1, "已加载数据必须保留");
    }

    /// #322：打开工作区在离线时给可执行错误，在线时只请求弹选择器（reducer 不做 I/O）。
    #[test]
    fn open_workspace_requires_connection_then_requests_the_directory_picker() {
        let catalog = catalog();
        let offline = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: false,
            snapshot: None,
            narrow: false,
            sidebar_narrow: false,
            capabilities: None,
        };
        let mut state = WorkbenchState::new();
        assert!(
            state
                .dispatch(WorkbenchAction::OpenWorkspace, &offline)
                .is_empty()
        );
        let toast = state.toasts.latest().expect("离线必须给错误");
        assert_eq!(toast.level, ToastLevel::Danger);
        assert!(toast.title.contains("无法打开工作区"));
        assert!(toast.detail.as_deref().is_some_and(|d| d.contains("重连")));

        // 在线且已声明 `workspace_registry`：只请求弹选择器（reducer 不做 I/O）。
        let declared = DaemonFeatureSet::from_features([DaemonFeature::WorkspaceRegistry]);
        let online = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: true,
            snapshot: None,
            narrow: false,
            sidebar_narrow: false,
            capabilities: Some(&declared),
        };
        let effects = state.dispatch(WorkbenchAction::OpenWorkspace, &online);
        assert_eq!(effects, vec![Effect::PickWorkspaceDirectory]);
        assert_eq!(state.active_workspace, None, "弹选择器阶段不得预先选中");
    }

    #[test]
    fn create_quick_chat_requires_connection_and_reports_offline() {
        let catalog = catalog();
        let offline = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: false,
            snapshot: None,
            narrow: false,
            sidebar_narrow: false,
            capabilities: None,
        };
        let mut state = WorkbenchState::new();
        assert!(
            state
                .dispatch(WorkbenchAction::CreateQuickChat, &offline)
                .is_empty()
        );
        let toast = state.toasts.latest().expect("离线必须给错误");
        assert_eq!(toast.level, ToastLevel::Danger);
        assert!(toast.detail.as_deref().is_some_and(|d| d.contains("重连")));

        let online = ctx(0, &catalog);
        let effects = state.dispatch(WorkbenchAction::CreateQuickChat, &online);
        assert_eq!(effects.len(), 1);
        match &effects[0] {
            Effect::Daemon { kind, command } => {
                assert_eq!(*kind, PendingRequestKind::CreateQuickChat);
                assert!(matches!(command, RpcCommand::CreateQuickChat { .. }));
            }
            other => panic!("期望守护进程请求，实际 {other:?}"),
        }
    }

    #[test]
    fn toast_queue_stacks_caps_and_expires() {
        let mut toasts = ToastQueue::new();
        let first = toasts.push(ToastLevel::Success, "一", None, 0);
        let _second = toasts.push(ToastLevel::Info, "二", None, 0);
        let _third = toasts.push(ToastLevel::Warning, "三", None, 0);
        assert_eq!(toasts.len(), ToastQueue::MAX_VISIBLE);

        // 第四条挤掉最旧的一条（不遮住输入舱）。
        toasts.push(ToastLevel::Danger, "四", None, 0);
        assert_eq!(toasts.len(), ToastQueue::MAX_VISIBLE);
        assert_eq!(toasts.folded(), 1);
        assert!(!toasts.dismiss(first), "已折叠的条目不可再关闭");

        // 自动消退按级别时长。
        let danger_id = toasts.latest().map(|t| t.id).expect("最新条目");
        assert_eq!(toasts.tick(3_199), 0, "危险级 6s 未到期");
        assert!(toasts.dismiss(danger_id));
        // 剩余 [info(3200), warning(4500)]：3200ms 时只有 info 到期。
        assert_eq!(toasts.tick(3_200), 1, "提示级 3.2s 到期");
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts.tick(4_500), 1, "警告级 4.5s 到期");
        assert_eq!(toasts.len(), 0);
        assert!(toasts.is_empty());
    }

    #[test]
    fn density_and_motion_toggles_are_deterministic() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        assert_eq!(state.density, Density::Comfortable);
        state.dispatch(WorkbenchAction::CycleDensity, &context);
        assert_eq!(state.density, Density::Compact);
        assert!(state.density.row_height() < Density::Comfortable.row_height());

        assert!(!state.reduce_motion);
        state.dispatch(WorkbenchAction::ToggleReduceMotion, &context);
        assert!(state.reduce_motion);
    }

    #[test]
    fn action_bus_records_bounded_history() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        let mut bus = ActionBus::new();
        for _ in 0..(ActionBus::CAPACITY + 5) {
            bus.dispatch(&mut state, WorkbenchAction::ToggleSidebar, &context);
        }
        assert_eq!(bus.len(), ActionBus::CAPACITY);
        assert!(!bus.is_empty());
    }

    #[test]
    fn theme_labels_cover_all_modes() {
        for mode in ThemeMode::ALL {
            assert!(!theme_label(mode).is_empty());
        }
    }

    fn diff_file(path: &str) -> crate::right_panel::DiffFile {
        crate::right_panel::DiffFile::new(
            soxu_protocol::GitPathChange {
                kind: soxu_protocol::GitPathChangeKind::Modified,
                path: path.to_owned(),
                previous_path: None,
            },
            3,
            1,
        )
    }

    /// 状态归位（#308）：右栏由 `WorkbenchState` 唯一持有，切换页签不清空无关状态。
    #[test]
    fn right_panel_state_survives_tab_and_base_switches() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state
            .right_panel
            .diff
            .set_files(vec![diff_file("src/lib.rs")]);
        state.right_panel.diff.filter = "lib".to_owned();
        let base = state.right_panel.diff.base.clone();

        state.dispatch(
            WorkbenchAction::ActivateRightPanelTab(RightPanelTab::Terminal),
            &context,
        );
        assert_eq!(state.right_panel.active, RightPanelTab::Terminal);
        assert_eq!(state.right_panel.diff.filter, "lib", "切页签不得清空过滤词");
        assert_eq!(state.right_panel.diff.base, base, "切页签不得重置基准");
        assert_eq!(state.right_panel.diff.selected, Some(0));
        assert_eq!(
            state.right_panel.diff.files.len(),
            1,
            "页签切换不得丢文件清单"
        );

        state.dispatch(WorkbenchAction::CycleDiffBase(1), &context);
        assert_eq!(state.right_panel.active, RightPanelTab::Terminal);
        assert_eq!(
            state.right_panel.diff.files.len(),
            1,
            "换基准只改变基准，不清空页签/选择"
        );
    }

    /// `Home` / `End` 跳首/末页签，`←/→` 循环。
    #[test]
    fn right_panel_tab_boundaries_and_cycle() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();

        state.dispatch(
            WorkbenchAction::RightPanelTabBoundary { last: true },
            &context,
        );
        assert_eq!(state.right_panel.active, RightPanelTab::Terminal);
        state.dispatch(
            WorkbenchAction::RightPanelTabBoundary { last: false },
            &context,
        );
        assert_eq!(state.right_panel.active, RightPanelTab::Diff);
        state.dispatch(WorkbenchAction::CycleRightPanelTab(-1), &context);
        assert_eq!(
            state.right_panel.active,
            RightPanelTab::Terminal,
            "反向循环回绕"
        );
    }

    /// Diff 基准在候选间循环（未提交 → `origin/main` → 未提交）。
    #[test]
    fn diff_base_cycles_and_wraps() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        assert_eq!(
            state.right_panel.diff.base,
            crate::right_panel::DiffBase::Uncommitted
        );

        state.dispatch(WorkbenchAction::CycleDiffBase(1), &context);
        assert_eq!(
            state.right_panel.diff.base,
            crate::right_panel::DiffBase::BaseRef("origin/main".to_owned())
        );
        state.dispatch(WorkbenchAction::CycleDiffBase(1), &context);
        assert_eq!(
            state.right_panel.diff.base,
            crate::right_panel::DiffBase::Uncommitted,
            "候选循环必须回绕"
        );
        state.dispatch(WorkbenchAction::CycleDiffBase(-1), &context);
        assert_eq!(
            state.right_panel.diff.base,
            crate::right_panel::DiffBase::BaseRef("origin/main".to_owned())
        );
    }

    /// `/` 聚焦过滤（清空旧词），`Esc` 清空并还焦右栏根。
    #[test]
    fn slash_filter_focuses_then_escape_restores_panel_focus() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state.right_panel.diff.filter = "旧词".to_owned();

        let effects = state.dispatch(WorkbenchAction::FocusDiffFilter, &context);
        assert_eq!(effects, vec![Effect::Focus(FocusTarget::DiffFilter)]);
        assert_eq!(state.right_panel.filter_focus, Some(FilterFocus::Diff));
        assert!(
            state.right_panel.diff.filter.is_empty(),
            "进入过滤必须清空不可见的旧词"
        );

        state.dispatch(WorkbenchAction::SetDiffFilter("lib".to_owned()), &context);
        assert_eq!(state.right_panel.diff.filter, "lib");

        let effects = state.dispatch(WorkbenchAction::EscapeDiffFilter, &context);
        assert_eq!(effects, vec![Effect::Focus(FocusTarget::RightPanelRoot)]);
        assert_eq!(state.right_panel.filter_focus, None);
        assert!(state.right_panel.diff.filter.is_empty());

        // 已经退出输入态再次 Esc：不重复产出还焦副作用。
        assert!(
            state
                .dispatch(WorkbenchAction::EscapeDiffFilter, &context)
                .is_empty()
        );
    }

    /// 选择只在过滤命中集合内移动，夹紧到两端不回绕。
    #[test]
    fn diff_selection_moves_inside_filtered_subset() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state.right_panel.diff.set_files(vec![
            diff_file("src/a.rs"),
            diff_file("docs/b.md"),
            diff_file("src/c.rs"),
        ]);
        assert_eq!(state.right_panel.diff.selected, Some(0));

        state.dispatch(WorkbenchAction::SetDiffFilter("src/".to_owned()), &context);
        state.dispatch(WorkbenchAction::MoveDiffSelection(1), &context);
        assert_eq!(
            state.right_panel.diff.selected,
            Some(2),
            "必须跳过被过滤掉的 docs/b.md"
        );
        state.dispatch(WorkbenchAction::MoveDiffSelection(1), &context);
        assert_eq!(state.right_panel.diff.selected, Some(2), "末项夹紧不回绕");
        state.dispatch(WorkbenchAction::MoveDiffSelection(-9), &context);
        assert_eq!(state.right_panel.diff.selected, Some(0));

        state.dispatch(
            WorkbenchAction::DiffSelectionBoundary { last: true },
            &context,
        );
        assert_eq!(state.right_panel.diff.selected, Some(2));
    }

    /// 联动（#308 第 7 步）：定位只切页签/选中/给焦点，不重建整栏、不清无关状态。
    #[test]
    fn reveal_diff_preserves_unrelated_panel_state() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state
            .right_panel
            .diff
            .set_files(vec![diff_file("docs/b.md"), diff_file("src/a.rs")]);
        state.right_panel.diff.filter = "src/".to_owned();
        state.right_panel.file_filter = "src/".to_owned();
        state.right_panel.files = crate::right_panel::FileTree::from_paths(["src/a.rs"]);
        state.right_panel.scripts.selected = Some(1);
        state.right_panel.terminal.activate("session-1");
        state.right_panel.terminal.clear("session-1");

        let effects = state.dispatch(
            WorkbenchAction::RevealDiff {
                path: Some("docs/b.md".to_owned()),
            },
            &context,
        );

        assert_eq!(state.right_panel.active, RightPanelTab::Diff);
        assert_eq!(
            state.right_panel.diff.selected_path(),
            Some("docs/b.md"),
            "必须按路径选中目标文件"
        );
        assert!(effects.contains(&Effect::Focus(FocusTarget::RightPanelRoot)));
        // 目标被 Diff 过滤词隐藏 → 只清这一个直接相关的过滤词，并给出提示。
        assert!(state.right_panel.diff.filter.is_empty());
        assert!(
            state
                .toasts
                .latest()
                .is_some_and(|toast| toast.title.contains("已清空过滤词")),
            "清过滤必须可见"
        );
        // 无关状态一个都不能丢。
        assert_eq!(
            state.right_panel.file_filter, "src/",
            "Files 过滤词必须保留"
        );
        assert_eq!(state.right_panel.files.total_entries(), 1);
        assert_eq!(state.right_panel.scripts.selected, Some(1));
        assert_eq!(state.right_panel.terminal.active_key(), Some("session-1"));
    }

    /// 同一文件已选中且补丁就绪时，联动不得重复发补丁请求。
    #[test]
    fn reveal_diff_does_not_repeat_settled_review() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state
            .right_panel
            .diff
            .set_files(vec![diff_file("src/a.rs")]);
        state.right_panel.diff.selected = Some(0);
        state.right_panel.diff.patch = PatchState::Ready;

        let effects = state.dispatch(
            WorkbenchAction::RevealDiff {
                path: Some("src/a.rs".to_owned()),
            },
            &context,
        );
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::LoadDiffReview)),
            "补丁已就绪时不得重复请求：{effects:?}"
        );

        // 换了文件则必须重新请求。
        state
            .right_panel
            .diff
            .set_files(vec![diff_file("src/a.rs"), diff_file("src/b.rs")]);
        state.right_panel.diff.selected = Some(0);
        state.right_panel.diff.patch = PatchState::Ready;
        let effects = state.dispatch(
            WorkbenchAction::RevealDiff {
                path: Some("src/b.rs".to_owned()),
            },
            &context,
        );
        assert!(effects.contains(&Effect::LoadDiffReview));
    }

    /// 清单未到达时先记待定位路径，回填后自动选中。
    #[test]
    fn reveal_before_list_selects_after_apply() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        assert_eq!(
            state.right_panel.diff.load,
            crate::right_panel::DiffLoadState::Idle
        );

        let effects = state.dispatch(
            WorkbenchAction::RevealDiff {
                path: Some("src/b.rs".to_owned()),
            },
            &context,
        );
        assert!(
            effects.contains(&Effect::LoadDiff),
            "Idle 时必须发起首屏请求"
        );
        assert_eq!(
            state.right_panel.diff.pending_reveal.as_deref(),
            Some("src/b.rs")
        );

        let token = crate::right_panel::DiffListToken {
            request_id: "desktop-rpc-9".to_owned(),
            base: crate::right_panel::DiffBase::Uncommitted,
        };
        state.right_panel.diff.begin_list(Some(token.clone()));
        assert!(state.right_panel.diff.apply_list(
            &token,
            vec![diff_file("src/a.rs"), diff_file("src/b.rs")],
            None
        ));
        assert_eq!(state.right_panel.diff.selected_path(), Some("src/b.rs"));
        assert!(
            state.right_panel.diff.pending_reveal.is_none(),
            "只消费一次"
        );
    }

    /// 检查点链接：切到对应基准并如实提示候选列表尚未接入。
    #[test]
    fn checkpoint_link_switches_base_and_notes_gap() {
        let catalog = catalog();
        let context = ctx(1_000, &catalog);
        let mut state = WorkbenchState::new();

        let effects = state.dispatch(
            WorkbenchAction::RevealCheckpointDiff {
                checkpoint_id: "#04".to_owned(),
            },
            &context,
        );
        assert_eq!(
            state.right_panel.diff.base,
            crate::right_panel::DiffBase::Checkpoint("#04".to_owned())
        );
        assert!(effects.contains(&Effect::LoadDiff));
        assert!(effects.contains(&Effect::Focus(FocusTarget::RightPanelRoot)));
        let toast = state.toasts.latest().expect("必须说明现状");
        assert!(toast.title.contains("检查点基准"));
        assert!(
            toast
                .detail
                .as_deref()
                .is_some_and(|text| text.contains("检查点候选尚未接入")),
            "必须如实说明候选列表缺口"
        );
    }

    /// 终端尺寸：同尺寸去抖，只在变化时产出一次 `ResizePty`。
    #[test]
    fn terminal_resize_debounces_to_single_effect() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();
        state.right_panel.terminal.activate("s1");

        let effects = state.dispatch(
            WorkbenchAction::TerminalResize {
                columns: 49,
                rows: 30,
            },
            &context,
        );
        assert_eq!(
            effects,
            vec![Effect::ResizePty {
                columns: 49,
                rows: 30
            }]
        );
        let effects = state.dispatch(
            WorkbenchAction::TerminalResize {
                columns: 49,
                rows: 30,
            },
            &context,
        );
        assert!(effects.is_empty(), "同一尺寸不得重复下发：{effects:?}");

        let effects = state.dispatch(
            WorkbenchAction::TerminalResize {
                columns: 62,
                rows: 30,
            },
            &context,
        );
        assert!(matches!(
            effects.as_slice(),
            [Effect::ResizePty { columns: 62, .. }]
        ));
    }

    #[test]
    fn left_drawer_preserves_docked_preference_and_returns_focus() {
        let catalog = catalog();
        let wide = ctx(0, &catalog);
        let narrow = ActionContext {
            narrow: true,
            sidebar_narrow: true,
            ..wide
        };
        let mut state = WorkbenchState::new();
        state.dispatch(WorkbenchAction::ToggleSidebar, &wide);
        assert!(!state.sidebar.visible);

        for close in [
            WorkbenchAction::Escape,
            WorkbenchAction::ToggleDrawer(OverlayKind::LeftDrawer),
            WorkbenchAction::ToggleSidebar,
        ] {
            assert_eq!(
                state.dispatch(WorkbenchAction::ToggleSidebar, &narrow),
                vec![Effect::Focus(FocusTarget::LeftDrawer)],
            );
            assert!(state.overlay.left_drawer_open());
            assert!(!state.sidebar.visible);
            assert_eq!(
                state.dispatch(close, &narrow),
                vec![Effect::RestoreLeftDrawerFocus],
            );
            assert!(!state.overlay.left_drawer_open());
            assert!(!state.sidebar.visible);
        }
        state.dispatch(WorkbenchAction::OpenSettings, &narrow);
        assert!(
            state
                .dispatch(WorkbenchAction::ToggleSidebar, &narrow)
                .is_empty()
        );
        assert!(!state.overlay.left_drawer_open());
        assert!(!state.sidebar.visible);
    }

    /// 窄屏（`narrow`）：右栏走抽屉覆盖层，不并排；Esc 关闭并还原焦点。
    #[test]
    fn narrow_viewport_routes_inspector_toggle_to_drawer() {
        let catalog = catalog();
        let narrow = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: true,
            snapshot: None,
            narrow: true,
            sidebar_narrow: false,
            capabilities: None,
        };
        let mut state = WorkbenchState::new();
        let docked_visible = state.inspector.visible;

        let effects = state.dispatch(WorkbenchAction::ToggleInspector, &narrow);
        assert!(state.overlay.right_drawer_open(), "窄屏必须打开抽屉覆盖层");
        assert_eq!(
            state.inspector.visible, docked_visible,
            "抽屉不得改变并排可见性"
        );
        assert!(effects.contains(&Effect::Focus(FocusTarget::RightPanelRoot)));

        // 抽屉打开时 Esc 只关这一层，并把焦点还给标题栏开关。
        let effects = state.dispatch(WorkbenchAction::Escape, &narrow);
        assert!(!state.overlay.right_drawer_open());
        assert!(
            effects.contains(&Effect::RestoreFocus(FocusReturn::InspectorToggle)),
            "Esc 必须还原焦点：{effects:?}"
        );

        // 再次切换仍然走抽屉（不会落回并排分支）。
        state.dispatch(WorkbenchAction::ToggleInspector, &narrow);
        assert!(state.overlay.right_drawer_open());
        assert_eq!(state.inspector.visible, docked_visible);
    }

    /// 唤出右栏时把焦点送进去；再次切换收起时不抢焦点。
    #[test]
    fn inspector_toggle_focuses_panel_only_when_shown() {
        let catalog = catalog();
        let context = ctx(0, &catalog);
        let mut state = WorkbenchState::new();

        let effects = state.dispatch(WorkbenchAction::ToggleInspector, &context);
        assert!(!state.inspector.visible);
        assert!(effects.is_empty(), "收起右栏不应抢焦点");

        let effects = state.dispatch(WorkbenchAction::ToggleInspector, &context);
        assert!(state.inspector.visible);
        assert!(
            effects.contains(&Effect::Focus(FocusTarget::RightPanelRoot)),
            "唤出右栏必须把焦点送进去：{effects:?}"
        );
        assert!(
            effects.contains(&Effect::LoadDiff),
            "首次唤出 Diff 页签必须发起真实请求：{effects:?}"
        );
    }
}
