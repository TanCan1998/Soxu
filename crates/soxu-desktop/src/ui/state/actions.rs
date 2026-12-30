//! 工作台动作与副作用契约。

use super::*;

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
    /// 在当前工作台窗口打开只读调度清单，不创建或触发任务。
    OpenSchedules,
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
    /// 原子关闭一组页签（确认目标不随循环覆盖）。
    CloseTabs(Vec<String>),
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
    /// 设置窗口表面材质（Solid / Mica / Mica Alt / Acrylic）。
    SetSurfaceMaterial(crate::theme::SurfaceMaterial),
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
    /// 显示或隐藏待处理收件箱。
    ToggleInbox,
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
        /// 主文案（UI 词典键，展示时按当前语言渲染）。
        title: crate::i18n::LocalizedStr,
        /// 详细文案（UI 词典键）。
        detail: Option<crate::i18n::LocalizedStr>,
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
