//! M5-C 右栏上下文与审阅检视器（`Context Inspector`）。
//!
//! 规范来源（唯一语义来源 `design-system/soxu/**`）：
//! - `pages/01-desktop-workbench.md` §4：右栏四个固定语义页签（`Diff` / `Files` /
//!   `Scripts` / `Terminal`）、`Diff` 工具栏（基准切换 / 单双栏 / `/` 过滤 / 提交入口）、
//!   行号槽与新变更新增删除统计；§6 组件解剖表（页签头 `44px`、`sp(12)` `500`）；
//! - `pages/07-settings-fonts-and-motion.md` §5：`.soxu-auto-scrollbar` 类滚动条与
//!   `0ms` 拖拽期免缓动纪律由布局层承担，本模块只读令牌；
//! - `MASTER.md` §2 表面海拔、§3.2 圆角、§3.3 图标纪律、§4.1 渲染零阻塞。
//!
//! 阶段边界（Issue #133）：
//! - **纯内存视图模型**：不接 daemon I/O、不读文件系统、不起子进程；
//!   工作区遍历与 Diff 拉取在 M6 由后台线程回填本模型的快照；
//! - 工具栏「提交」只**打开模态**（[`RightPanelState::request_commit`] 返回
//!   [`ModalKind::Commit`]），绝不发起任何写入；
//! - 页签只有 `Diff` / `Files` 有内容视图，`Scripts` / `Terminal` 保留语义页签头与
//!   空态占位（M6 接 `paseo.json` 脚本与 PTY）。
//!
//! 子模块：
//! - [`diff`]：归一化 unified diff 解析、行号槽右对齐与 400 行截断；
//! - [`files`]：文件清单快照与词法路径归一化。
//!
//! 阶段边界（Issue #308）：
//! - **唯一状态持有者**：`RightPanelState` 由 `WorkbenchState` 持有（不再每帧构造空态），
//!   页签、基准、过滤词、选中项彼此独立，切换任一项都不清空无关状态；
//! - **交互真实存在**：页签头、基准切换、单双栏切换、`/` 过滤与文件行全部绑定
//!   [`WorkbenchAction`]，键位在 [`crate::ui::keyboard::right_panel_action`] 单一裁决；
//! - **数据面**：真实 `GetWorkspaceDiff` / `ReadDiffReview` / `ListWorkspaceFiles` 回填在
//!   本模块的快照上（`DiffState` / `FileIndex`），本模块仍然零 I/O、零阻塞。

pub mod diff;
pub mod files;
pub mod scripts;
pub mod terminal;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, Hsla, Render, SharedString, Stateful,
    Window, div, prelude::*, px,
};
use soxu_protocol::GitPathChange;
use soxu_ui::{
    a11y::A11yExt,
    components::{CodeRole, CodeSpan, CodeView},
    measure::PrepaintMeasure,
    scrollbar::{ScrollArea, ScrollbarState},
    text_input::TextField,
};

use crate::focus::FocusLayer;
use crate::modals::ModalKind;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 右栏渲染只依赖动作、还焦和终端尺寸，不依赖工作台全量状态。
pub(crate) trait PanelHost: Render {
    fn dispatch_panel(
        &mut self,
        action: WorkbenchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn measure_terminal(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

fn act<V: PanelHost>(
    cx: &mut Context<V>,
    action: WorkbenchAction,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, window, cx| this.dispatch_panel(action.clone(), window, cx))
}

pub use diff::{
    DiffLine, DiffLineKind, DiffListToken, DiffReviewToken, MAX_DIFF_LINES, ParsedDiff, PatchState,
    parse_unified_diff, skip_reason_copy,
};
pub use files::{
    DirectoryListing, FileIndex, FileRow, FileRowKind, FileTree, ListingState, ListingTotals,
    MAX_LISTED_FILES, ROOT_LISTING_ENTRY_BUDGET, normalize_link_path,
};
pub use scripts::{
    ScriptConfirm, ScriptEntryView, ScriptRunView, ScriptsLoadState, ScriptsState, StartDecision,
    StopDecision,
};
pub use terminal::{PtySessionView, PtyState, TerminalState};

/// 右栏页签数量（`pages/01` §4 四合一检视器）。
pub const TAB_COUNT: usize = 4;

/// 页签头高度（`pages/01` §6：右栏 Context 页签头 `h = 44px`）。
pub const TAB_HEADER_HEIGHT_PX: f32 = sizing::TOUCH_HIT_MIN_PX;

/// 双栏视图最小宽度：低于该宽度强制回落单栏（`pages/01` §4「宽 < 480px 强制 Unified」）。
pub const SPLIT_MIN_WIDTH_PX: f32 = 480.0;

/// 空态卡高度（`pages/06` §5 命令面板空态卡 `160px` 的同一收敛值）。
pub const EMPTY_STATE_HEIGHT_PX: f32 = 160.0;

/// 右栏语义页签（`pages/01` §4 固定顺序）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RightPanelTab {
    /// 实时工作树差异审阅。
    #[default]
    Diff,
    /// 零阻塞工作区文件树。
    Files,
    /// `paseo.json` / 工作区受管脚本面板。
    Scripts,
    /// 受控多窗格 PTY 终端。
    Terminal,
}

impl RightPanelTab {
    /// 全部页签，按设计固定顺序。
    pub const ALL: [Self; TAB_COUNT] = [Self::Diff, Self::Files, Self::Scripts, Self::Terminal];

    /// 页签文案。
    pub const fn label(self) -> &'static str {
        match self {
            Self::Diff => "变更对比",
            Self::Files => "文件树",
            Self::Scripts => "脚本",
            Self::Terminal => "终端",
        }
    }

    /// 页签对应的焦点层：四页签同属审阅上下文（§5.1 `ReviewDiff / ReviewDiffTree`）。
    pub const fn focus_layer(self) -> FocusLayer {
        FocusLayer::ReviewDiff
    }

    /// 页签序号（`0` 起，供 `Ctrl+PageUp/PageDown` 与测试断言）。
    pub const fn index(self) -> usize {
        match self {
            Self::Diff => 0,
            Self::Files => 1,
            Self::Scripts => 2,
            Self::Terminal => 3,
        }
    }

    /// 循环切换（`delta = ±1`，越界回绕）。
    pub fn cycle(self, delta: i32) -> Self {
        let len = i32::try_from(TAB_COUNT).unwrap_or(4);
        let next = (i32::try_from(self.index()).unwrap_or(0) + delta).rem_euclid(len);
        Self::ALL[usize::try_from(next).unwrap_or(0)]
    }
}

/// Diff 基准（`pages/01` §4 顶部工具栏基准切换）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiffBase {
    /// 未提交改动。
    #[default]
    Uncommitted,
    /// 对比某基准引用（默认 `origin/main`）。
    BaseRef(String),
    /// 对比指定检查点（如 `#04`）。
    Checkpoint(String),
}

impl DiffBase {
    /// 默认远程基线（`origin/main`）：设计稿 Diff 工具栏的「对比分支」默认值。
    pub fn default_base_ref() -> Self {
        Self::BaseRef("origin/main".to_string())
    }

    /// 基准标签文案。
    pub fn label(&self) -> String {
        match self {
            Self::Uncommitted => "未提交改动".to_string(),
            Self::BaseRef(reference) => format!("对比 {reference}"),
            Self::Checkpoint(id) => format!("对比检查点 {id}"),
        }
    }
}

/// Diff 视图形态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiffViewMode {
    /// 单栏统一视图。
    #[default]
    Unified,
    /// 双栏并排视图。
    Split,
}

impl DiffViewMode {
    /// 视图文案。
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unified => "单栏",
            Self::Split => "双栏",
        }
    }

    /// 翻转视图形态。
    pub const fn toggled(self) -> Self {
        match self {
            Self::Unified => Self::Split,
            Self::Split => Self::Unified,
        }
    }

    /// 按右栏实时宽度收敛：`< 480px` 强制单栏（设计硬约束）。
    pub fn effective(self, panel_width: f32) -> Self {
        if panel_width < SPLIT_MIN_WIDTH_PX {
            Self::Unified
        } else {
            self
        }
    }
}

/// Diff 数据加载状态（空态 / 错误态的唯一来源）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiffLoadState {
    /// 尚未请求（从未加载过，与“加载后无变更”区分）。
    #[default]
    Idle,
    /// 拉取中。
    Loading,
    /// 已就绪（可能没有变更）。
    Ready,
    /// 拉取失败（携带脱敏摘要与可执行修复建议）。
    Failed {
        /// 脱敏错误摘要。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 能力位未协商（可执行降级态，不是失败）。
    Unavailable {
        /// 降级原因。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
}

impl DiffLoadState {
    /// 失败（含降级）的错误体。
    pub fn error(&self) -> Option<(&str, &str)> {
        match self {
            Self::Failed {
                summary,
                remediation,
            }
            | Self::Unavailable {
                summary,
                remediation,
            } => Some((summary.as_str(), remediation.as_str())),
            Self::Idle | Self::Loading | Self::Ready => None,
        }
    }
}
/// 单个变更文件的视图条目（复用协议 `GitPathChange` 契约 + 行统计）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffFile {
    /// 协议层路径变更描述（新增/删除/重命名/修改）。
    pub change: GitPathChange,
    /// 新增行数；`None` 表示服务端未给出（二进制 / 被预算省略），**不得补 0**。
    pub additions: Option<u32>,
    /// 删除行数；语义同上。
    pub deletions: Option<u32>,
    /// Git 侧判定为二进制（行文本无意义）。
    pub binary: bool,
    /// 区段（hunk）数量。
    pub hunks: u32,
}

impl DiffFile {
    /// 由协议路径变更与真实行统计构造（兼容既有调用点）。
    pub fn new(change: GitPathChange, additions: u32, deletions: u32) -> Self {
        Self {
            change,
            additions: Some(additions),
            deletions: Some(deletions),
            binary: false,
            hunks: 0,
        }
    }

    /// 完整构造：保留「统计不可用」的 `None` 语义。
    pub fn with_stats(
        change: GitPathChange,
        additions: Option<u32>,
        deletions: Option<u32>,
        binary: bool,
        hunks: u32,
    ) -> Self {
        Self {
            change,
            additions,
            deletions,
            binary,
            hunks,
        }
    }

    /// 工作区相对路径。
    pub fn path(&self) -> &str {
        &self.change.path
    }

    /// 行统计徽标文案：`+28 -4`；缺失时给出结构化不可用说明，不补 0。
    pub fn stat_label(&self) -> String {
        match (self.additions, self.deletions) {
            (Some(added), Some(deleted)) => format!("+{added} -{deleted}"),
            _ if self.binary => "二进制".to_owned(),
            _ => "统计不可用".to_owned(),
        }
    }
}

/// 空态/错误态卡片内容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RightPanelEmpty {
    /// 主文案。
    pub title: String,
    /// 说明文案。
    pub description: String,
    /// 是否为错误态（错误态用绯红描边高亮）。
    pub is_error: bool,
    /// 可执行修复建议（空态/失败/降级态必须给出）。
    pub remediation: Option<String>,
}

/// Diff 页签完整状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffState {
    /// 当前基准。
    pub base: DiffBase,
    /// 当前视图形态（未按宽度收敛的原始选择）。
    pub mode: DiffViewMode,
    /// 加载状态。
    pub load: DiffLoadState,
    /// 变更文件清单（升序，由后台线程回填）。
    pub files: Vec<DiffFile>,
    /// 当前选中文件下标。
    pub selected: Option<usize>,
    /// `/` 路径过滤词。
    pub filter: String,
    /// 当前选中文件的解析结果。
    pub parsed: ParsedDiff,
    /// 最近一次列表请求代号（陈旧响应丢弃）。
    pub list_token: Option<DiffListToken>,
    /// 最近一次单文件审阅请求代号（`request_id + 基准 + 路径` 三元组）。
    pub review_token: Option<DiffReviewToken>,
    /// 单文件补丁状态。
    pub patch: PatchState,
    /// 列表级提示（未跟踪未纳入比较 / 预算截断）。
    pub notice: Option<RightPanelEmpty>,
    /// 联动待定位的文件路径：清单到达后自动选中（`Files`/时间线/输入舱触发）。
    pub pending_reveal: Option<String>,
}

impl Default for DiffState {
    fn default() -> Self {
        Self {
            base: DiffBase::default(),
            mode: DiffViewMode::default(),
            load: DiffLoadState::Idle,
            files: Vec::new(),
            selected: None,
            filter: String::new(),
            parsed: ParsedDiff::default(),
            list_token: None,
            review_token: None,
            patch: PatchState::Idle,
            notice: None,
            pending_reveal: None,
        }
    }
}

impl DiffState {
    /// 按当前宽度收敛后的视图形态。
    pub fn effective_mode(&self, panel_width: f32) -> DiffViewMode {
        self.mode.effective(panel_width)
    }

    /// 单文件是否命中当前 `/` 过滤词（大小写不敏感子串）。
    pub fn matches_filter(&self, file: &DiffFile) -> bool {
        let needle = self.filter.trim().to_lowercase();
        needle.is_empty() || file.path().to_lowercase().contains(&needle)
    }

    /// 过滤后的文件清单。
    pub fn filtered_files(&self) -> Vec<&DiffFile> {
        self.files
            .iter()
            .filter(|file| self.matches_filter(file))
            .collect()
    }

    /// 覆写文件清单：保持后端顺序稳定性，选中项回落到首个文件。
    pub fn set_files(&mut self, files: Vec<DiffFile>) {
        self.files = files;
        self.selected = (!self.files.is_empty()).then_some(0);
        if self.selected.is_none() {
            self.parsed = ParsedDiff::default();
        }
    }

    /// 选中某文件（越界忽略），并清空旧解析结果等待回填。
    pub fn select(&mut self, index: usize) {
        if index < self.files.len() {
            self.selected = Some(index);
            self.parsed = ParsedDiff::default();
        }
    }

    /// 基准切换候选：未提交改动 + 默认远程基线。
    ///
    /// 当前基准若不在候选内（例如会话检查点），原样追加在末位，
    /// 保证「切换一遍能回到自己」，不会把用户选的基准弄丢。
    pub fn base_candidates(&self) -> Vec<DiffBase> {
        let mut candidates = vec![DiffBase::Uncommitted, DiffBase::default_base_ref()];
        if !candidates.contains(&self.base) {
            candidates.push(self.base.clone());
        }
        candidates
    }

    /// 按 `delta` 循环切换基准（`delta = ±1`，越界回绕）。
    pub fn cycle_base(&mut self, delta: i32) {
        let candidates = self.base_candidates();
        let len = i32::try_from(candidates.len()).unwrap_or(1).max(1);
        let current = candidates
            .iter()
            .position(|candidate| *candidate == self.base)
            .map_or(0, |index| i32::try_from(index).unwrap_or(0));
        let next = (current + delta).rem_euclid(len);
        if let Some(candidate) = candidates.get(usize::try_from(next).unwrap_or(0)) {
            self.base = candidate.clone();
        }
    }

    /// 写入 `/` 过滤词（纯 UI 状态）。
    pub fn set_filter(&mut self, filter: impl Into<String>) {
        self.filter = filter.into();
    }

    /// 过滤后清单内的相对位置（当前选中不在清单内时为 `None`）。
    pub fn filtered_position(&self) -> Option<usize> {
        let selected = self.selected?;
        self.files
            .iter()
            .enumerate()
            .filter(|(_, file)| self.matches_filter(file))
            .position(|(index, _)| index == selected)
    }

    /// 在过滤后的清单内移动选择：夹紧到两端，不回绕（避免「按到底突然跳回首行」）。
    pub fn select_step(&mut self, delta: i32) {
        let positions: Vec<usize> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, file)| self.matches_filter(file))
            .map(|(index, _)| index)
            .collect();
        if positions.is_empty() {
            self.selected = None;
            self.parsed = ParsedDiff::default();
            return;
        }
        let current = self.filtered_position().unwrap_or(0);
        let last = i32::try_from(positions.len() - 1).unwrap_or(i32::MAX);
        let next = (i32::try_from(current).unwrap_or(0) + delta).clamp(0, last);
        if let Some(index) = positions.get(usize::try_from(next).unwrap_or(0)) {
            self.select(*index);
        }
    }

    /// 跳到过滤后清单的首/末项。
    pub fn select_boundary(&mut self, last: bool) {
        let positions: Vec<usize> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, file)| self.matches_filter(file))
            .map(|(index, _)| index)
            .collect();
        let target = if last {
            positions.last()
        } else {
            positions.first()
        };
        if let Some(index) = target {
            self.select(*index);
        }
    }

    /// 当前选中文件。
    pub fn selected_file(&self) -> Option<&DiffFile> {
        self.selected.and_then(|index| self.files.get(index))
    }

    /// 回填选中文件的补丁文本并解析（400 行截断在此生效）。
    pub fn set_patch(&mut self, patch: &str) {
        self.parsed = parse_unified_diff(patch);
        self.patch = PatchState::Ready;
        self.load = DiffLoadState::Ready;
    }

    /// 置为失败态（错误摘要已脱敏，由调用方保证不含个人路径）。
    pub fn fail(&mut self, message: impl Into<String>) {
        let summary = message.into();
        self.load = DiffLoadState::Failed {
            remediation: "重试一次；若持续失败请查看守护进程日志中的 request_id".to_owned(),
            summary,
        };
        self.parsed = ParsedDiff::default();
        self.patch = PatchState::Idle;
    }

    /// 当前选中文件的路径（陈旧响应回校验用）。
    pub fn selected_path(&self) -> Option<&str> {
        self.selected_file().map(DiffFile::path)
    }

    /// 权威工作区切换时的失效：清空清单/补丁/选中与全部在途令牌。
    ///
    /// 保留基准、视图模式与过滤词：它们属于用户偏好，不属于上一个工作区的数据。
    pub fn reset_for_workspace(&mut self) {
        self.load = DiffLoadState::Idle;
        self.files.clear();
        self.selected = None;
        self.parsed = ParsedDiff::default();
        self.patch = PatchState::Idle;
        self.list_token = None;
        self.review_token = None;
        self.notice = None;
        self.pending_reveal = None;
    }

    /// 登记一次新的列表请求：进入加载态，并作废此前的列表/补丁请求。
    pub fn begin_list(&mut self, token: Option<DiffListToken>) {
        self.load = DiffLoadState::Loading;
        self.list_token = token;
        self.review_token = None;
        self.notice = None;
    }

    /// 应用列表结果；`request_id` 或基准不是当前请求时判为陈旧并丢弃（返回 `false`）。
    pub fn apply_list(
        &mut self,
        token: &DiffListToken,
        files: Vec<DiffFile>,
        notice: Option<RightPanelEmpty>,
    ) -> bool {
        if self.list_token.as_ref() != Some(token) || self.base != token.base {
            return false;
        }
        self.load = DiffLoadState::Ready;
        self.notice = notice;
        self.files = files;
        self.selected = (!self.files.is_empty()).then_some(0);
        // 联动待定位：清单到达后优先选中目标文件（只做一次）。
        if let Some(path) = self.pending_reveal.take()
            && let Some(index) = self.files.iter().position(|file| file.path() == path)
        {
            self.selected = Some(index);
        }
        self.parsed = ParsedDiff::default();
        self.patch = if self.selected.is_some() {
            PatchState::Loading
        } else {
            PatchState::Idle
        };
        self.review_token = None;
        true
    }

    /// 应用列表失败；只在「仍是当前基准且仍处于加载态」时生效，避免旧错误盖掉新结果。
    pub fn fail_list(&mut self, base: &DiffBase, load: DiffLoadState) -> bool {
        if &self.base != base || self.load != DiffLoadState::Loading {
            return false;
        }
        self.load = load;
        self.files.clear();
        self.selected = None;
        self.parsed = ParsedDiff::default();
        self.patch = PatchState::Idle;
        self.list_token = None;
        self.review_token = None;
        self.notice = None;
        true
    }

    /// 登记一次单文件审阅请求。
    pub fn begin_review(&mut self, token: DiffReviewToken) {
        self.review_token = Some(token);
        self.patch = PatchState::Loading;
        self.parsed = ParsedDiff::default();
    }

    /// 应用单文件审阅结果；三元组（`request_id` + 基准 + 路径）任一不匹配即丢弃。
    pub fn apply_review(
        &mut self,
        token: &DiffReviewToken,
        view: crate::daemon::inspector::ReviewView,
    ) -> bool {
        if self.review_token.as_ref() != Some(token) || self.base != token.base {
            return false;
        }
        if self.selected_path() != Some(token.path.as_str()) {
            return false;
        }
        self.patch = view.state;
        self.parsed = view.parsed;
        true
    }

    /// 未登记请求 ID 的失败（发送阶段即失败）：只校验基准与路径。
    ///
    /// 此时请求还没拿到 `request_id`，不能要求三元组相等；但必须确认
    /// 「基准没换 + 仍是同一个选中文件 + 仍处于加载态」，否则旧错误不得盖住新选择。
    pub fn fail_review_unbound(&mut self, base: &DiffBase, path: &str, state: PatchState) -> bool {
        if &self.base != base
            || self.selected_path() != Some(path)
            || self.patch != PatchState::Loading
        {
            return false;
        }
        self.patch = state;
        self.parsed = ParsedDiff::default();
        self.review_token = None;
        true
    }

    /// 单文件审阅失败；同样校验三元组，避免旧错误盖住新选择。
    pub fn fail_review(&mut self, token: &DiffReviewToken, state: PatchState) -> bool {
        if self.review_token.as_ref() != Some(token)
            || self.base != token.base
            || self.selected_path() != Some(token.path.as_str())
        {
            return false;
        }
        self.patch = state;
        self.parsed = ParsedDiff::default();
        true
    }

    /// 该页签是否需要渲染空态；返回 `None` 表示可直接渲染文件与行列表。
    pub fn empty_state(&self) -> Option<RightPanelEmpty> {
        match &self.load {
            DiffLoadState::Idle => Some(RightPanelEmpty {
                title: "尚未读取变更".to_string(),
                description: "进入右栏或点刷新后会向守护进程请求工作树差异".to_string(),
                is_error: false,
                remediation: Some("确认已选中工作区会话后点刷新".to_string()),
            }),
            DiffLoadState::Loading => Some(RightPanelEmpty {
                title: "正在读取变更".to_string(),
                description: "工作树差异在后台线程读取，界面保持可交互".to_string(),
                is_error: false,
                remediation: None,
            }),
            DiffLoadState::Failed {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: "变更不可用".to_string(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            }),
            DiffLoadState::Unavailable {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: "守护进程未开启变更读取".to_string(),
                description: summary.clone(),
                is_error: false,
                remediation: Some(remediation.clone()),
            }),
            DiffLoadState::Ready => {
                if self.files.is_empty() {
                    Some(RightPanelEmpty {
                        title: "暂无变更".to_string(),
                        description: "工作树与所选基准一致".to_string(),
                        is_error: false,
                        remediation: None,
                    })
                } else {
                    None
                }
            }
        }
    }
}

/// `/` 过滤输入的归属页签（决定键盘路由与 Esc 后的还焦目标）。
///
/// 与「当前页签」分开保存：输入态可能因为用户点了别处而结束，
/// 但页签本身不变；因此不能用一个字段同时表达两件事。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterFocus {
    /// Diff 页签的路径过滤。
    Diff,
    /// Files 页签的路径过滤。
    Files,
    /// 脚本名称或标识过滤。
    Scripts,
}

/// `Files` 页签点击一行的结果（由 reducer 转成副作用与可见反馈）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileRowAction {
    /// 目录展开/折叠；`needs_load` 为真时还需按前缀请求一次清单。
    ToggleDirectory {
        /// 目录前缀（带尾 `/`）。
        prefix: String,
        /// 展开后的状态。
        expanded: bool,
        /// 是否需要按前缀补取清单。
        needs_load: bool,
    },
    /// 普通文件：切到 Diff 页签并选中。
    OpenFile {
        /// 仓库相对路径。
        path: String,
    },
    /// 不可打开（符号链接/子模块/已消失的行）。
    Blocked {
        /// 仓库相对路径。
        path: String,
        /// 不可打开的原因。
        reason: String,
    },
}

/// 单个右栏滚动区的逻辑位置与滚动条状态，均随检视器持有。
pub(crate) struct PanelScroll {
    pub(crate) handle: gpui::ScrollHandle,
    bar: std::rc::Rc<ScrollbarState>,
}

impl Default for PanelScroll {
    fn default() -> Self {
        Self {
            handle: gpui::ScrollHandle::new(),
            bar: ScrollbarState::new(),
        }
    }
}

impl PanelScroll {
    fn attach(&self, area: ScrollArea) -> ScrollArea {
        area.track(&self.handle).scrollbar_state(&self.bar)
    }
}

pub(crate) struct ScrollSet<'a> {
    pub diff_list: &'a PanelScroll,
    pub diff_patch: &'a PanelScroll,
    pub files: &'a PanelScroll,
    pub scripts: &'a PanelScroll,
    pub terminal: &'a PanelScroll,
}

/// 右栏整体状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RightPanelState {
    /// 当前页签。
    pub active: RightPanelTab,
    /// 右栏数据当前绑定的权威工作区。
    ///
    /// 与 `active_workspace` 同源但独立保存：只有它变化时旧数据与在途令牌才失效，
    /// 因此「选中工作区」是右栏请求的唯一权威目标，不得用会话推断代替。
    pub bound_workspace: Option<String>,
    /// Diff 页签状态。
    pub diff: DiffState,
    /// 文件树（按目录前缀懒加载 + 纯 UI 展开）。
    pub files: FileTree,
    /// `Files` 页签的 `/` 过滤词（纯 UI 状态）。
    pub file_filter: String,
    /// `Files` 页签当前选中行（`file_rows()` 下标，过滤后口径）。
    pub file_selected: Option<usize>,
    /// `/` 过滤输入态；`None` 表示方向键落在列表而非输入框。
    pub filter_focus: Option<FilterFocus>,
    /// 脚本页签状态（清单 + 运行态 + 风险确认）。
    pub scripts: ScriptsState,
    /// 终端页签状态（按会话隔离的单窗格视图）。
    pub terminal: TerminalState,
    /// 是否有待消费的「打开提交模态」请求。
    commit_pending: bool,
}

impl RightPanelState {
    /// 空态右栏：`Diff` 页签、无变更、空文件快照。
    pub fn placeholder() -> Self {
        Self::default()
    }

    /// 切换页签（同时结束过滤输入态，避免输入框隐藏后仍吞掉方向键）。
    pub fn activate(&mut self, tab: RightPanelTab) {
        self.active = tab;
        self.filter_focus = None;
    }

    /// 绑定/切换右栏的权威工作区；目标变化时让全部页签数据与在途令牌失效。
    ///
    /// 返回 `true` 表示发生了失效，调用方应按当前页签重新取数。
    pub fn rebind_workspace(&mut self, workspace_id: Option<&str>) -> bool {
        let next = workspace_id.map(str::to_owned);
        if self.bound_workspace == next {
            return false;
        }
        self.bound_workspace = next;
        self.diff.reset_for_workspace();
        self.files.reset();
        self.file_filter.clear();
        self.file_selected = None;
        self.scripts.reset_for_workspace();
        self.filter_focus = None;
        true
    }

    /// 跳到首个/末个页签（`Home` / `End`）。
    pub fn activate_boundary(&mut self, last: bool) {
        let all = RightPanelTab::ALL;
        let index = if last { all.len() - 1 } else { 0 };
        self.activate(all[index]);
    }

    /// 按 `delta` 循环切换页签。
    pub fn cycle_tab(&mut self, delta: i32) {
        let next = self.active.cycle(delta);
        self.activate(next);
    }

    /// 当前页签可用的过滤目标（`Scripts` / `Terminal` 没有路径过滤）。
    pub fn filter_target(&self) -> Option<FilterFocus> {
        match self.active {
            RightPanelTab::Diff => Some(FilterFocus::Diff),
            RightPanelTab::Files => Some(FilterFocus::Files),
            RightPanelTab::Scripts => Some(FilterFocus::Scripts),
            RightPanelTab::Terminal => None,
        }
    }

    /// 进入 `/` 过滤输入态：清空该页签此前的过滤词，返回过滤目标。
    ///
    /// 每次进入都从空过滤词开始，避免「看不见的旧过滤词」把清单藏起来。
    pub fn begin_filter(&mut self) -> Option<FilterFocus> {
        let target = self.filter_target()?;
        self.clear_filter(target);
        self.filter_focus = Some(target);
        Some(target)
    }

    /// 退出过滤输入态（`Esc`）：清空过滤词并返回刚结束的目标。
    pub fn end_filter(&mut self) -> Option<FilterFocus> {
        let target = self.filter_focus.take()?;
        self.clear_filter(target);
        Some(target)
    }

    /// 写入当前过滤目标的关键词（无输入态时按当前页签落位）。
    pub fn set_filter(&mut self, text: impl Into<String>) {
        let text = text.into();
        match self.filter_focus.or_else(|| self.filter_target()) {
            Some(FilterFocus::Diff) => self.diff.filter = text,
            Some(FilterFocus::Scripts) => self.scripts.filter = text,
            Some(FilterFocus::Files) => {
                self.file_filter = text;
                // 过滤词变了，旧选中行可能已不在可见集合内。
                self.file_selected = None;
            }
            None => {}
        }
    }

    /// 过滤词（供渲染与测试读取）。
    pub fn filter_text(&self, target: FilterFocus) -> &str {
        match target {
            FilterFocus::Diff => &self.diff.filter,
            FilterFocus::Files => &self.file_filter,
            FilterFocus::Scripts => &self.scripts.filter,
        }
    }

    fn clear_filter(&mut self, target: FilterFocus) {
        match target {
            FilterFocus::Diff => self.diff.filter.clear(),
            FilterFocus::Scripts => self.scripts.filter.clear(),
            FilterFocus::Files => {
                self.file_filter.clear();
                self.file_selected = None;
            }
        }
    }

    /// 当前页签列表内的选择移动（`↑/↓`，夹紧到两端不回绕）。
    pub fn move_selection(&mut self, delta: i32) {
        match self.active {
            RightPanelTab::Diff => self.diff.select_step(delta),
            RightPanelTab::Files => {
                let len = self.file_rows().len();
                if len == 0 {
                    self.file_selected = None;
                    return;
                }
                let last = i32::try_from(len - 1).unwrap_or(i32::MAX);
                let current = self.file_selected.map_or(0, |index| index.min(len - 1));
                let next = (i32::try_from(current).unwrap_or(0) + delta).clamp(0, last);
                self.file_selected = Some(usize::try_from(next).unwrap_or(0));
            }
            RightPanelTab::Scripts => self.scripts.select_step(delta),
            RightPanelTab::Terminal => {}
        }
    }

    /// 当前页签列表的首/末行（`Home` / `End` 在列表语境下的语义）。
    pub fn selection_boundary(&mut self, last: bool) {
        match self.active {
            RightPanelTab::Diff => self.diff.select_boundary(last),
            RightPanelTab::Files => {
                let len = self.file_rows().len();
                self.file_selected = if len == 0 {
                    None
                } else {
                    Some(if last { len - 1 } else { 0 })
                };
            }
            RightPanelTab::Scripts => {
                self.scripts
                    .select_step(if last { i32::MAX } else { i32::MIN })
            }
            RightPanelTab::Terminal => {}
        }
    }

    /// `Files` 页签当前可见行（目录 + 已展开文件 + 过滤命中）。
    ///
    /// 过滤是纯 UI 状态：本函数不读文件系统、不发请求，渲染帧可安全调用。
    pub fn file_rows(&self) -> Vec<FileRow> {
        self.files.rows(&self.file_filter)
    }

    /// 点击 `Files` 页签某一行：目录展开/折叠，文件转交 Diff 页签。
    ///
    /// 不可打开的原因全部归到 [`FileRowAction::Blocked`]，由 reducer 给出可见反馈，
    /// 绝不静默无反应。
    pub fn activate_file_row(&mut self, index: usize) -> FileRowAction {
        let rows = self.file_rows();
        let Some(row) = rows.get(index) else {
            return FileRowAction::Blocked {
                path: String::new(),
                reason: "该行已不在当前清单中（清单刚更新）".to_owned(),
            };
        };
        if row.is_dir() {
            let expanded = self.files.toggle(&row.path);
            let needs_load = expanded && self.files.needs_listing(&row.path);
            return FileRowAction::ToggleDirectory {
                prefix: row.path.clone(),
                expanded,
                needs_load,
            };
        }
        if let Some(reason) = row.blocked_reason() {
            return FileRowAction::Blocked {
                path: row.path.clone(),
                reason: reason.to_owned(),
            };
        }
        FileRowAction::OpenFile {
            path: row.path.clone(),
        }
    }

    /// 按路径选中 Diff 清单中的文件；找不到时返回 `false`（该文件没有变更）。
    pub fn select_diff_path(&mut self, path: &str) -> bool {
        let Some(index) = self.diff.files.iter().position(|file| file.path() == path) else {
            return false;
        };
        self.filter_focus = None;
        self.diff.select(index);
        self.diff.patch = PatchState::Loading;
        self.diff.parsed = ParsedDiff::default();
        self.diff.review_token = None;
        true
    }

    /// `Files` 页签过滤后的文件路径（按可见行顺序，不含目录行）。
    ///
    /// 仅用于测试与诊断：渲染走 [`Self::file_rows`]，它能同时表达目录层级。
    pub fn visible_file_paths(&self) -> Vec<String> {
        self.file_rows()
            .into_iter()
            .filter(|row| !row.is_dir())
            .map(|row| row.path)
            .collect()
    }

    /// 点击工具栏「提交」：只产生打开提交模态的请求，**不做任何写入**。
    ///
    /// 返回 `None` 表示当前已有未消费请求（避免重复弹窗）。
    pub fn request_commit(&mut self) -> Option<ModalKind> {
        if self.commit_pending {
            return None;
        }
        self.commit_pending = true;
        Some(ModalKind::Commit)
    }

    /// 消费挂起请求（模态宿主打开后调用）。
    pub fn consume_commit_request(&mut self) -> bool {
        std::mem::take(&mut self.commit_pending)
    }

    /// 是否有未消费的提交请求。
    pub fn commit_requested(&self) -> bool {
        self.commit_pending
    }
}

/// 携带 alpha 的颜色副本（柔和行底色，不新增令牌）。
fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla { a: alpha, ..color }
}

/// 空态/错误态/降级态卡片：`160px` 定高，标题 + 说明 + 可执行修复建议 + 可选重试。
///
/// 所有「没有数据」的形态都从这里出，保证读起来是同一套语言：
/// 加载骨架不说成空、能力缺失不说成失败、失败必须带修复路径。
fn empty_card<V: PanelHost>(
    empty: &RightPanelEmpty,
    palette: &Palette,
    retry: Option<WorkbenchAction>,
    cx: &mut Context<V>,
) -> Div {
    let mut card = div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(spacing::SPACE_1_5_PX))
        .min_h(px(EMPTY_STATE_HEIGHT_PX))
        .w_full()
        .px(px(spacing::SPACE_4_PX))
        .py(px(spacing::SPACE_4_PX))
        .bg(palette.surface_card)
        .rounded(px(radius::RADIUS_MD_PX));
    if empty.is_error {
        card = card.border_1().border_color(palette.semantic_danger);
    }
    card = card.child(
        div()
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(palette.text_secondary)
            .child(empty.title.clone()),
    );
    card = card.child(
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .child(empty.description.clone()),
    );
    if let Some(remediation) = &empty.remediation {
        card = card.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_ghost)
                .child(remediation.clone()),
        );
    }
    if let Some(action) = retry {
        card = card.child(toolbar_chip(
            "empty-retry",
            "重试",
            true,
            palette,
            action,
            cx,
        ));
    }
    card
}

/// 列表级提示条（未跟踪未纳入比较 / 预算截断）：不抢眼但必须可见。
fn notice_banner(notice: &RightPanelEmpty, palette: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_1_5_PX))
        .bg(palette.surface_card)
        .border_b_1()
        .border_color(palette.border_hairline)
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(if notice.is_error {
                    palette.semantic_danger
                } else {
                    palette.text_secondary
                })
                .child(notice.title.clone()),
        )
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_ghost)
                .child(notice.description.clone()),
        )
}

/// 工具栏药丸按钮（可禁用）：`enabled = false` 时去掉点击并降为弱化文本。
///
/// 禁用态是真实状态（例如终端未运行时清屏/复制没有意义），不是「画了不响应」：
/// 它同时带 `aria_label`，让读屏用户知道这个控件现在不可用。
#[allow(clippy::too_many_arguments)]
fn toolbar_chip_state<V: PanelHost>(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    emphasis: bool,
    enabled: bool,
    palette: &Palette,
    action: Option<WorkbenchAction>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let id: SharedString = id.into();
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let mut chip = div()
        .id(id)
        .px(px(spacing::SPACE_1_5_PX))
        .py(px(spacing::SPACE_HALF_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .a11y_button(label.clone())
        .a11y_disabled(!enabled)
        .tab_index(0)
        .tab_stop(enabled)
        .border_1()
        .border_color(gpui::transparent_black())
        .child(label);
    if enabled {
        chip = chip
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg))
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .cursor_pointer();
        if let Some(action) = action {
            chip = chip.on_click(act(cx, action));
        }
    } else {
        chip = chip.text_color(palette.text_ghost);
    }
    if enabled {
        chip = if emphasis {
            chip.bg(palette.surface_raised)
                .border_1()
                .border_color(palette.border_subtle)
                .text_color(palette.text_secondary)
        } else {
            chip.text_color(palette.text_tertiary)
        };
    }
    chip
}

/// 工具栏药丸按钮：点击触发 `action`，带 hover / pressed 反馈。
fn toolbar_chip<V: PanelHost>(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    emphasis: bool,
    palette: &Palette,
    action: WorkbenchAction,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    toolbar_chip_state(id, label, emphasis, true, palette, Some(action), cx)
}

/// 输入始终可聚焦；占位文案只由输入原语绘制。
fn filter_slot(slot_id: &'static str, field: &Entity<TextField>) -> Stateful<Div> {
    div()
        .id(slot_id)
        .debug_selector(move || slot_id.into())
        .flex_1()
        .min_w_0()
        .child(field.clone())
}

/// 页签头（`44px`，选中项浮起一档表面海拔）。
///
/// 四个页签都有真实点击处理器：点击立即切换，不做「画了不响应」的占位。
fn tab_header<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let mut header = div()
        .id("right-tabs")
        .a11y(gpui::Role::TabList, "检视器页签")
        .tab_group()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(TAB_HEADER_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline);
    for tab in RightPanelTab::ALL {
        let selected = state.active == tab;
        let hover_bg = palette.interaction_hover;
        let pressed_bg = palette.interaction_pressed;
        let mut button = div()
            .id(("right-tab", tab.index()))
            .debug_selector(move || format!("right-tab:{}", tab.index()))
            .a11y(gpui::Role::Tab, tab.label())
            .aria_selected(selected)
            .tab_index(0)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .flex()
            .items_center()
            .h(px(spacing::SPACE_6_PX))
            .px(px(spacing::SPACE_2_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .text_size(px(typography::TEXT_CAPTION_PX))
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg))
            .on_click(act(cx, WorkbenchAction::ActivateRightPanelTab(tab)))
            .child(tab.label());
        button = if selected {
            button
                .bg(palette.surface_raised)
                .text_color(palette.text_primary)
                .border_1()
                .border_color(palette.border_subtle)
        } else {
            button.text_color(palette.text_tertiary)
        };
        header = header.child(button);
    }
    div().flex_none().child(header)
}

/// Diff 工具栏：基准切换、单双栏切换、`/` 过滤、刷新与提交入口（只开模态）。
fn diff_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    panel_width: f32,
    field: &Entity<TextField>,
    cx: &mut Context<V>,
) -> Div {
    // 视图形态显示按宽度**收敛后**的实际形态：窄屏强制单栏，
    // 但点击切的是用户原始选择，所以拉宽窗口后能恢复双栏。
    let effective = state.diff.effective_mode(panel_width).label();

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::TABBAR_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .child(toolbar_chip(
            "diff-base",
            state.diff.base.label(),
            true,
            palette,
            WorkbenchAction::CycleDiffBase(1),
            cx,
        ))
        .child(toolbar_chip(
            "diff-mode",
            effective,
            false,
            palette,
            WorkbenchAction::ToggleDiffViewMode,
            cx,
        ))
        .child(filter_slot("diff-filter", field))
        .child(toolbar_chip(
            "diff-refresh",
            "刷新",
            false,
            palette,
            WorkbenchAction::RetryDiff,
            cx,
        ))
        // 提交入口：只打开模态，绝不在此发起写入。
        .child(
            div()
                .id("diff-commit")
                .flex()
                .items_center()
                .justify_center()
                .h(px(spacing::SPACE_5_PX))
                .px(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .bg(palette.action_inverse)
                .text_color(palette.action_on_inverse)
                .hover(move |style| style.opacity(0.9))
                .on_click(act(cx, WorkbenchAction::OpenModal(ModalKind::Commit)))
                .child("提交"),
        )
}

/// Files 工具栏：条目计数 + `/` 过滤 + 刷新（无右键菜单与写操作）。
fn files_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    field: &Entity<TextField>,
    cx: &mut Context<V>,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::TABBAR_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .child(
            div()
                .flex_none()
                .text_color(palette.text_tertiary)
                .child(format!("{} 项", state.files.total_entries())),
        )
        .child(filter_slot("files-filter", field))
        .child(toolbar_chip(
            "files-refresh",
            "刷新",
            false,
            palette,
            WorkbenchAction::RetryFiles,
            cx,
        ))
}

/// 单行 Diff：右侧行号槽（右对齐） + 增删删标记 + 等宽行文本。
fn diff_row(index: usize, line: &DiffLine, palette: &Palette) -> Div {
    let (row_bg, role, gutter_color) = match line.kind {
        DiffLineKind::Addition => (
            with_alpha(palette.semantic_success, 0.10),
            CodeRole::Plain,
            palette.semantic_success,
        ),
        DiffLineKind::Removal => (
            with_alpha(palette.semantic_danger, 0.10),
            CodeRole::Plain,
            palette.semantic_danger,
        ),
        DiffLineKind::Hunk => (
            palette.surface_card,
            CodeRole::Comment,
            palette.text_tertiary,
        ),
        DiffLineKind::Context => (palette.surface_canvas, CodeRole::Plain, palette.text_ghost),
    };

    div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_w_0()
        .bg(row_bg)
        .child(
            // 行号槽：定宽等宽数字，右对齐保证代码列不跳动。
            div()
                .flex()
                .flex_row()
                .flex_none()
                .w(px(diff::gutter_side_width_px() * 2.0))
                .justify_end()
                .gap(px(spacing::SPACE_1_PX))
                .px(px(spacing::SPACE_1_PX))
                .border_r_1()
                .border_color(palette.border_hairline)
                .text_size(px(typography::TEXT_CODE_PX))
                .text_color(gutter_color)
                .child(line.old_gutter())
                .child(line.new_gutter()),
        )
        .child(
            div()
                .flex_none()
                .w(px(spacing::SPACE_3_PX))
                .text_size(px(typography::TEXT_CODE_PX))
                .text_color(gutter_color)
                .child(line.kind.marker()),
        )
        .child(div().flex_1().min_w_0().child(CodeView::new(
            ("diff-code-line", index),
            vec![vec![CodeSpan::new(line.text.clone(), role)]],
        )))
}

/// 文件清单行：路径 + 行统计（点击选中该文件）。
fn diff_file_row<V: PanelHost>(
    index: usize,
    file: &DiffFile,
    selected: bool,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let mut row = div()
        .id(SharedString::from(format!("diff-file:{index}")))
        .a11y(gpui::Role::ListBoxOption, file.path().to_owned())
        .aria_selected(selected)
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::SIDEBAR_ROW_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .text_size(px(typography::TEXT_CAPTION_PX))
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .on_click(act(cx, WorkbenchAction::SelectDiffFile(index)));
    row = if selected {
        row.bg(palette.interaction_selected)
            .text_color(palette.text_primary)
    } else {
        row.text_color(palette.text_secondary)
    };
    row.child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(file.path().to_string()),
    )
    .child(
        div()
            .flex_none()
            .text_color(palette.text_tertiary)
            .child(file.stat_label()),
    )
}

/// 补丁区的空/错状态。
fn patch_card<V: PanelHost>(patch: &PatchState, palette: &Palette, cx: &mut Context<V>) -> Div {
    let (empty, retry) = match patch {
        PatchState::Idle => (
            RightPanelEmpty {
                title: "选择一个文件查看补丁".to_string(),
                description: "上方清单里的文件行可用鼠标点击或用 ↑/↓ 选择".to_string(),
                is_error: false,
                remediation: None,
            },
            None,
        ),
        PatchState::Loading => (
            RightPanelEmpty {
                title: "正在读取补丁".to_string(),
                description: "单文件统一 patch 在后台读取，界面保持可交互".to_string(),
                is_error: false,
                remediation: None,
            },
            None,
        ),
        PatchState::Skipped(reason) => {
            let (title, description) = skip_reason_copy(*reason);
            (
                RightPanelEmpty {
                    title: title.to_string(),
                    description: description.to_string(),
                    is_error: false,
                    remediation: None,
                },
                None,
            )
        }
        PatchState::Failed {
            summary,
            remediation,
        } => (
            RightPanelEmpty {
                title: "补丁不可用".to_string(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            },
            Some(WorkbenchAction::RetryDiffReview),
        ),
        PatchState::Unavailable {
            summary,
            remediation,
        } => (
            RightPanelEmpty {
                title: "守护进程未开启补丁读取".to_string(),
                description: summary.clone(),
                is_error: false,
                remediation: Some(remediation.clone()),
            },
            Some(WorkbenchAction::RetryDiffReview),
        ),
        PatchState::Ready => {
            debug_assert!(false, "Ready 不应走空态卡片");
            (
                RightPanelEmpty {
                    title: "补丁已就绪".to_string(),
                    description: String::new(),
                    is_error: false,
                    remediation: None,
                },
                None,
            )
        }
    };
    div()
        .p(px(spacing::SPACE_3_PX))
        .child(empty_card(&empty, palette, retry, cx))
}

/// Diff 页签内容区：空态 / 错误态 / 文件清单 + 行列表 + 截断提示。
fn diff_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let mut body = div().flex().flex_col().flex_1().min_h_0().w_full();

    if let Some(empty) = state.diff.empty_state() {
        let retry = match &state.diff.load {
            DiffLoadState::Failed { .. } | DiffLoadState::Unavailable { .. } => {
                Some(WorkbenchAction::RetryDiff)
            }
            DiffLoadState::Loading | DiffLoadState::Ready => None,
            DiffLoadState::Idle => Some(WorkbenchAction::RetryDiff),
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(empty_card(&empty, palette, retry, cx));
    }

    if let Some(notice) = &state.diff.notice {
        body = body.child(notice_banner(notice, palette));
    }

    // 过滤后无命中：过滤无结果态（与「暂无变更」文案区分）。
    if state.diff.filtered_files().is_empty() {
        let empty = RightPanelEmpty {
            title: "没有匹配的文件".to_string(),
            description: "调整 / 过滤词，或清空后查看全部变更".to_string(),
            is_error: false,
            remediation: None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(empty_card(&empty, palette, None, cx));
    }

    let mut list = div()
        .id("diff-file-list")
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .max_h(px(240.0))
        .track_scroll(&scrolls.diff_list.handle);
    let selected_index = state.diff.selected;
    for (index, file) in state.diff.files.iter().enumerate() {
        if !state.diff.matches_filter(file) {
            continue;
        }
        list = list.child(diff_file_row(
            index,
            file,
            selected_index == Some(index),
            palette,
            cx,
        ));
    }
    body = body.child(
        scrolls
            .diff_list
            .attach(ScrollArea::new("diff-files-area", list).max_height(px(240.0))),
    );

    // 选中文件的补丁区。
    if state.diff.patch != PatchState::Ready {
        return body.child(patch_card(&state.diff.patch, palette, cx));
    }
    let mut patch = div()
        .id("diff-patch-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .track_scroll(&scrolls.diff_patch.handle)
        .bg(palette.surface_canvas)
        .font_family(crate::font::FontConfig::default().effective_code_family());
    for (index, line) in state.diff.parsed.lines.iter().enumerate() {
        patch = patch.child(diff_row(index, line, palette));
    }
    if let Some(notice) = state.diff.parsed.truncation_notice() {
        patch = patch.child(
            div()
                .px(px(spacing::SPACE_3_PX))
                .py(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(notice),
        );
    }
    body.child(
        scrolls
            .diff_patch
            .attach(ScrollArea::new("diff-patch-area", patch)),
    )
}

/// `Files` 页签内容区：目录树、加载/失败/降级态、截断提示与过滤无结果态。
fn files_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let mut body = div().flex().flex_col().flex_1().min_h_0().w_full();

    // 根清单状态是唯一的事实来源：没请求过 ≠ 空目录。
    let Some(root) = state.files.root() else {
        let empty = RightPanelEmpty {
            title: "尚未载入文件树".to_string(),
            description: "工作区文件清单由守护进程按 Git 索引枚举，尚未发起请求".to_string(),
            is_error: false,
            remediation: Some("切到「文件树」页签会立即请求一次；也可点刷新".to_string()),
        };
        return body.p(px(spacing::SPACE_3_PX)).child(empty_card(
            &empty,
            palette,
            Some(WorkbenchAction::RetryFiles),
            cx,
        ));
    };

    if let Some((summary, remediation)) = root.state.error() {
        let unavailable = matches!(root.state, ListingState::Unavailable { .. });
        let empty = RightPanelEmpty {
            title: if unavailable {
                "守护进程未开启文件清单".to_string()
            } else {
                "文件清单不可用".to_string()
            },
            description: summary.to_owned(),
            is_error: !unavailable,
            remediation: Some(remediation.to_owned()),
        };
        return body.p(px(spacing::SPACE_3_PX)).child(empty_card(
            &empty,
            palette,
            Some(WorkbenchAction::RetryFiles),
            cx,
        ));
    }

    if root.state == ListingState::Loading && root.entries.is_empty() {
        let empty = RightPanelEmpty {
            title: "正在读取文件树".to_string(),
            description: "按 Git 索引枚举工作区文件，界面保持可交互".to_string(),
            is_error: false,
            remediation: None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(empty_card(&empty, palette, None, cx));
    }

    if let Some(notice) = state.files.notice() {
        body = body.child(notice_banner(&notice, palette));
    }

    let rows = state.file_rows();
    if rows.is_empty() {
        let filtered = !state.file_filter.trim().is_empty();
        let empty = RightPanelEmpty {
            title: if filtered {
                "没有匹配的文件".to_string()
            } else {
                "工作区没有可枚举文件".to_string()
            },
            description: if filtered {
                "调整 / 过滤词后重试".to_string()
            } else {
                "Git 索引与未跟踪清单均为空；被忽略项默认不列出".to_string()
            },
            is_error: false,
            remediation: None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(empty_card(&empty, palette, None, cx));
    }

    let mut list = div()
        .id("files-tree-scroll")
        .flex()
        .flex_col()
        .w_full()
        .flex_1()
        .min_h_0()
        .track_scroll(&scrolls.files.handle);
    let selected = state.file_selected;
    for (index, row) in rows.iter().enumerate() {
        let is_selected = selected == Some(index);
        let hover_bg = palette.interaction_hover;
        let pressed_bg = palette.interaction_pressed;
        let glyph = match row.kind {
            FileRowKind::Directory => {
                if state.files.is_expanded(&row.path) {
                    "▾"
                } else {
                    "▸"
                }
            }
            FileRowKind::File => "·",
            FileRowKind::Symlink => "↗",
            FileRowKind::Submodule => "▣",
        };
        let mut element = div()
            .id(SharedString::from(format!("file-row:{}", row.path)))
            .debug_selector(|| format!("file-row:{}", row.path))
            .a11y(gpui::Role::TreeItem, row.path.clone())
            .aria_selected(is_selected)
            .when(row.is_dir(), |element| {
                element.aria_expanded(state.files.is_expanded(&row.path))
            })
            .tab_index(0)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_5_PX))
            .h(px(sizing::SIDEBAR_ROW_HEIGHT_PX))
            .pl(px(spacing::SPACE_2_PX + row.depth as f32 * 12.0))
            .pr(px(spacing::SPACE_3_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .text_size(px(typography::TEXT_CAPTION_PX))
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg))
            .on_click(act(cx, WorkbenchAction::SelectFileRow(index)))
            .child(
                div()
                    .flex_none()
                    .w(px(12.0))
                    .text_color(palette.text_ghost)
                    .child(glyph),
            )
            .child(div().flex_1().min_w_0().truncate().child(row.label.clone()));
        if row.ignored {
            element = element.child(
                div()
                    .flex_none()
                    .text_color(palette.text_ghost)
                    .child("忽略"),
            );
        }
        element = if is_selected {
            element
                .bg(palette.interaction_selected)
                .text_color(palette.text_primary)
        } else if row.is_dir() {
            element.text_color(palette.text_secondary)
        } else {
            element.text_color(palette.text_tertiary)
        };
        list = list.child(element);
    }
    body.child(
        scrolls
            .files
            .attach(ScrollArea::new("files-tree-area", list)),
    )
}

/// Scripts 工具栏：清单文件名 + 刷新。
fn scripts_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    filter: &Entity<TextField>,
    cx: &mut Context<V>,
) -> Div {
    let manifest = state.scripts.manifest_file.as_str();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::TABBAR_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .child(filter_slot("scripts-filter", filter))
        .when(!manifest.is_empty(), |bar| {
            bar.child(
                div()
                    .flex_none()
                    .text_color(palette.text_tertiary)
                    .child(manifest.to_owned()),
            )
        })
        .child(toolbar_chip(
            "scripts-refresh",
            "刷新",
            false,
            palette,
            WorkbenchAction::RetryScripts,
            cx,
        ))
}

/// 确认栏：高风险启动 / 强制停止必须先看后果再决定。
fn confirm_bar<V: PanelHost>(
    title: String,
    detail: String,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_2_PX))
        .bg(with_alpha(palette.semantic_warning, 0.12))
        .border_b_1()
        .border_color(palette.semantic_warning)
        .child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_primary)
                .child(title),
        )
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child(detail),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .child(toolbar_chip(
                    "confirm-accept",
                    "确认",
                    true,
                    palette,
                    WorkbenchAction::ConfirmScriptPending,
                    cx,
                ))
                .child(toolbar_chip(
                    "confirm-cancel",
                    "取消",
                    false,
                    palette,
                    WorkbenchAction::CancelScriptPending,
                    cx,
                )),
        )
}

/// 脚本详情（只读）：清单字段 + 最近一次运行 + 在途错误。
///
/// 字段缺失一律显示「未知」，不补默认值；`InspectScript` 的结果按 `request_id` 回填，
/// 陈旧响应由 `ScriptsState::apply_inspected` 丢弃。
fn script_detail_panel<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    let detail = state.scripts.detail.as_ref()?;
    let entry = state.scripts.entries.get(detail.index)?;
    let run = state.scripts.detail_run();
    let mut rows: Vec<(String, String)> = vec![
        ("脚本".to_owned(), entry.name().to_owned()),
        ("命令".to_owned(), entry.command_label()),
        ("风险".to_owned(), format!("{} 级", entry.risk_label())),
        ("工作目录".to_owned(), entry.workdir_label()),
        (
            "类型".to_owned(),
            if entry.script.service {
                "常驻服务".to_owned()
            } else {
                "一次性".to_owned()
            },
        ),
        (
            "超时".to_owned(),
            entry.script.timeout_seconds.map_or_else(
                || "无（常驻）".to_owned(),
                |seconds| format!("{seconds} 秒"),
            ),
        ),
    ];
    match &run {
        Some(snapshot) => {
            rows.push(("运行 ID".to_owned(), snapshot.run_id.clone()));
            rows.push(("状态".to_owned(), format!("{:?}", snapshot.state)));
            rows.push((
                "退出码".to_owned(),
                snapshot.exit_code.map_or_else(
                    || "未知（未退出或未上报）".to_owned(),
                    |code| code.to_string(),
                ),
            ));
            let duration = match (snapshot.started_at, snapshot.finished_at) {
                (Some(start), Some(end)) => {
                    crate::right_panel::scripts::format_duration((end - start).num_milliseconds())
                }
                _ => "未知（未结束）".to_owned(),
            };
            rows.push(("耗时".to_owned(), duration));
        }
        None => rows.push(("运行".to_owned(), "尚未运行".to_owned())),
    }
    if let Some((summary, remediation)) = &detail.error {
        rows.push((
            "详情读取失败".to_owned(),
            format!("{summary}；{remediation}"),
        ));
    }

    let mut panel = div()
        .id("script-detail-panel")
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_2_PX))
        .bg(palette.surface_card)
        .border_b_1()
        .border_color(palette.border_hairline);
    panel = panel.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child("脚本详情（只读）"),
            )
            .child(toolbar_chip(
                "script-detail-close",
                "关闭",
                false,
                palette,
                WorkbenchAction::CloseScriptDetail,
                cx,
            )),
    );
    for (label, value) in rows {
        panel = panel.child(
            div()
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .child(
                    div()
                        .flex_none()
                        .w(px(64.0))
                        .text_color(palette.text_ghost)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(palette.text_secondary)
                        .child(value),
                ),
        );
    }
    Some(panel.into_any_element())
}

/// Scripts 页签内容区：空态 / 确认栏 / 脚本行（含运行态与操作）。
fn scripts_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let mut body = div().flex().flex_col().flex_1().min_h_0().w_full();

    if let Some(empty) = state.scripts.empty_state() {
        let retry = match &state.scripts.load {
            ScriptsLoadState::Idle
            | ScriptsLoadState::Failed { .. }
            | ScriptsLoadState::Unavailable { .. }
            | ScriptsLoadState::Denied { .. } => Some(WorkbenchAction::RetryScripts),
            ScriptsLoadState::Loading | ScriptsLoadState::Ready => None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(empty_card(&empty, palette, retry, cx));
    }

    if let Some((title, detail)) = state.scripts.confirm_copy() {
        body = body.child(confirm_bar(title, detail, palette, cx));
    }
    if let Some(panel) = script_detail_panel(state, palette, cx) {
        body = body.child(panel);
    }

    let mut list = div()
        .id("scripts-list-scroll")
        .flex()
        .flex_col()
        .w_full()
        .flex_1()
        .min_h_0()
        .track_scroll(&scrolls.scripts.handle);
    let selected = state.scripts.selected;
    let visible = state.scripts.filtered_indices();
    for &index in &visible {
        let Some(entry) = state.scripts.entries.get(index) else {
            continue;
        };
        let is_selected = selected == Some(index);
        let active = entry.run_active();
        let hover_bg = palette.interaction_hover;
        let mut row = div()
            .id(SharedString::from(format!("script-row:{index}")))
            .debug_selector(move || format!("script-row:{index}"))
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_HALF_PX))
            .w_full()
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_1_5_PX))
            .border_b_1()
            .border_color(palette.border_hairline)
            .hover(move |style| style.bg(hover_bg))
            .child(
                div()
                    .id(SharedString::from(format!(
                        "script-head:{}",
                        entry.script.script_id.as_str()
                    )))
                    .a11y_button(format!("查看脚本{}详情", entry.name()))
                    .tab_index(0)
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus_visible(|style| style.border_color(palette.border_focus_ring))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .on_click(act(cx, WorkbenchAction::InspectScriptRow(index)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(typography::TEXT_CAPTION_PX))
                            .text_color(if is_selected {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .child(entry.name().to_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(if entry.requires_approval() {
                                palette.semantic_warning
                            } else {
                                palette.text_tertiary
                            })
                            .child(format!("风险 {}", entry.risk_label())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.text_tertiary)
                            .child(
                                entry
                                    .run
                                    .as_ref()
                                    .map_or("未运行", |run| run.state_label())
                                    .to_owned(),
                            ),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("script-command:{index}")))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_ghost)
                    .truncate()
                    .on_click(act(cx, WorkbenchAction::InspectScriptRow(index)))
                    .child(format!(
                        "{} · {}",
                        entry.command_label(),
                        entry.workdir_label()
                    )),
            );
        let details = ScriptsState::run_details(entry);
        if !details.is_empty() {
            row = row.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(details.join(" · ")),
            );
        }
        let buttons = if active {
            div()
                .id(SharedString::from(format!("script-actions:{index}")))
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .child(toolbar_chip(
                    SharedString::from(format!("script-detail:{index}")),
                    "详情",
                    false,
                    palette,
                    WorkbenchAction::InspectScriptRow(index),
                    cx,
                ))
                .child(toolbar_chip(
                    SharedString::from(format!("script-stop:{index}")),
                    "温和停止",
                    false,
                    palette,
                    WorkbenchAction::RequestScriptStop {
                        index,
                        force: false,
                    },
                    cx,
                ))
                .child(toolbar_chip(
                    SharedString::from(format!("script-force-stop:{index}")),
                    "强制停止",
                    false,
                    palette,
                    WorkbenchAction::RequestScriptStop { index, force: true },
                    cx,
                ))
        } else {
            div()
                .id(SharedString::from(format!("script-actions:{index}")))
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .child(toolbar_chip(
                    SharedString::from(format!("script-detail:{index}")),
                    "详情",
                    false,
                    palette,
                    WorkbenchAction::InspectScriptRow(index),
                    cx,
                ))
                .child(toolbar_chip(
                    SharedString::from(format!("script-run:{index}")),
                    "启动",
                    true,
                    palette,
                    WorkbenchAction::RequestScriptRun(index),
                    cx,
                ))
        };
        row = row.child(buttons.on_click(act(cx, WorkbenchAction::SelectScriptRow(index))));
        list = list.child(row);
    }
    if visible.is_empty() && !state.scripts.filter.trim().is_empty() {
        let empty = RightPanelEmpty {
            title: "没有匹配的脚本".to_owned(),
            description: "按名称或标识过滤。清空后可查看全部脚本。".to_owned(),
            is_error: false,
            remediation: None,
        };
        return body
            .p(px(spacing::SPACE_3_PX))
            .child(empty_card(&empty, palette, None, cx));
    }
    body.child(
        scrolls
            .scripts
            .attach(ScrollArea::new("scripts-list-area", list)),
    )
}

/// Terminal 工具栏：状态 + 重连/清屏/复制/粘贴/关闭（单窗格，无分屏按钮）。
fn terminal_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let view = state.terminal.active();
    let status = view.map_or("未连接", |view| view.state.label());
    let running = view.is_some_and(PtySessionView::is_running);
    let bar = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::TABBAR_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .child(
            div()
                .flex_none()
                .text_color(if running {
                    palette.semantic_success
                } else {
                    palette.text_tertiary
                })
                .child(status.to_owned()),
        )
        .child(div().flex_1().min_w_0())
        .child(toolbar_chip(
            "term-reconnect",
            "重连",
            false,
            palette,
            WorkbenchAction::RetryTerminal,
            cx,
        ));
    // 四个操作始终渲染：未运行时是**真实的禁用态**，而不是消失的按钮。
    bar.child(toolbar_chip_state(
        "term-clear",
        "清屏",
        false,
        running,
        palette,
        Some(WorkbenchAction::ClearTerminal),
        cx,
    ))
    .child(toolbar_chip_state(
        "term-copy",
        "复制",
        false,
        running,
        palette,
        Some(WorkbenchAction::CopyTerminal),
        cx,
    ))
    .child(toolbar_chip_state(
        "term-paste",
        "粘贴",
        false,
        running,
        palette,
        Some(WorkbenchAction::PasteTerminal),
        cx,
    ))
    .child(toolbar_chip_state(
        "term-close",
        "关闭",
        false,
        running,
        palette,
        Some(WorkbenchAction::CloseTerminal),
        cx,
    ))
}

/// ANSI 基础色 → 色板（等宽黑底终端）。
fn term_color(color: terminal::TermColor) -> Hsla {
    use terminal::TermColor as Color;
    let rgb = match color {
        Color::Default => 0xd8d8dc,
        Color::Black => 0x1c1c1f,
        Color::Red => 0xe06c75,
        Color::Green => 0x98c379,
        Color::Yellow => 0xe5c07b,
        Color::Blue => 0x61afef,
        Color::Magenta => 0xc678dd,
        Color::Cyan => 0x56b6c2,
        Color::White => 0xdcdfe4,
        Color::BrightBlack => 0x7f848e,
        Color::BrightRed => 0xff7b86,
        Color::BrightGreen => 0xb3d68c,
        Color::BrightYellow => 0xf0d197,
        Color::BrightBlue => 0x7cc4ff,
        Color::BrightMagenta => 0xda8ce6,
        Color::BrightCyan => 0x7fd3de,
        Color::BrightWhite => 0xffffff,
    };
    let red = f32::from(u8::try_from((rgb >> 16) & 0xff).unwrap_or(0xdd)) / 255.0;
    let green = f32::from(u8::try_from((rgb >> 8) & 0xff).unwrap_or(0xdd)) / 255.0;
    let blue = f32::from(u8::try_from(rgb & 0xff).unwrap_or(0xdd)) / 255.0;
    gpui::Rgba {
        r: red,
        g: green,
        b: blue,
        a: 1.0,
    }
    .into()
}

#[cfg(test)]
pub(crate) type TerminalTextLayout = (
    String,
    gpui::Bounds<gpui::Pixels>,
    gpui::Bounds<gpui::Pixels>,
);

#[cfg(test)]
thread_local! {
    static TERMINAL_TEXT_LAYOUTS: std::cell::RefCell<Vec<TerminalTextLayout>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn terminal_text_layouts() -> Vec<TerminalTextLayout> {
    TERMINAL_TEXT_LAYOUTS.with_borrow(Clone::clone)
}

/// Terminal 页签内容区：等宽黑底 + 追加输出（单窗格）。
fn terminal_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    scrolls: &ScrollSet<'_>,
    terminal_focus: &gpui::FocusHandle,
    cx: &mut Context<V>,
) -> Div {
    let Some(view) = state.terminal.active() else {
        let empty = RightPanelEmpty {
            title: "尚未选择会话".to_owned(),
            description: "终端按会话隔离：先在中栏打开一个会话，再回到这里".to_owned(),
            is_error: false,
            remediation: Some("选中会话后会自动打开一个终端会话".to_owned()),
        };
        return div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(spacing::SPACE_3_PX))
            .child(empty_card(&empty, palette, None, cx));
    };

    // 终端表面与文字：等宽黑底，不跟随浅色主题（终端可读性优先）。
    let surface = gpui::Rgba {
        r: 11.0 / 255.0,
        g: 11.0 / 255.0,
        b: 13.0 / 255.0,
        a: 1.0,
    };
    let mut body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(surface)
        .px(px(spacing::SPACE_2_PX))
        .py(px(spacing::SPACE_1_5_PX))
        .font_family(crate::font::FontConfig::default().effective_code_family());

    if view.is_running() {
        body = body.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child("Tab 补全 · Esc 返回检视器"),
        );
    }
    if let Some(notice) = &view.notice {
        body = body.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_warning)
                .child(notice.clone()),
        );
    }
    if let Some((summary, remediation)) = view.state.message() {
        body = body.child(
            div()
                .flex()
                .flex_col()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_danger)
                .child(summary.to_owned())
                .child(
                    div()
                        .text_color(palette.text_tertiary)
                        .child(remediation.unwrap_or_default().to_owned()),
                ),
        );
    }
    if view.buffer.truncated {
        body = body.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_ghost)
                .child(format!(
                    "输出超出本地缓冲上限，已丢弃最早的 {} 字节",
                    view.buffer.dropped_bytes
                )),
        );
    }

    let running = view.is_running();
    let focus = terminal_focus.clone().tab_stop(running);
    let mut output = div()
        .id("terminal-output-scroll")
        .debug_selector(|| "terminal-output-scroll".into())
        .a11y(gpui::Role::Log, "受控终端。Tab 补全，Esc 返回检视器")
        .track_focus(&focus)
        .tab_index(0)
        .tab_stop(view.is_running())
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        // 自动跟随最新输出：句柄由壳层持有，输出增长时滚到底。
        .track_scroll(&scrolls.terminal.handle)
        // 可滚动区域会吞掉点击事件，这里显式把焦点交回右栏，保证按键能进 PTY。
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
            if running {
                focus.focus(window, cx);
                cx.stop_propagation();
            }
        });
    #[cfg(test)]
    TERMINAL_TEXT_LAYOUTS.with_borrow_mut(Vec::clear);
    for (index, line) in terminal::render_lines(view.buffer.text())
        .into_iter()
        .enumerate()
    {
        let text: String = line.iter().map(|span| span.text.as_str()).collect();
        let selector = format!("terminal-line:{text}");
        let mut row = div()
            .id(("terminal-output-line", index))
            .debug_selector(move || selector)
            .role(gpui::Role::Label)
            .aria_label(text)
            .flex()
            .flex_row()
            .min_h(px(16.0))
            .w_full();
        for span in line {
            let glyphs = gpui::StyledText::new(span.text);
            #[cfg(test)]
            let layout = glyphs.layout().clone();
            let text = div()
                .text_size(px(typography::TEXT_CODE_PX))
                .text_color(term_color(span.color))
                .when(span.bold, |text| text.font_weight(gpui::FontWeight::BOLD))
                .child(glyphs);
            #[cfg(test)]
            let text = text.child(PrepaintMeasure::new(move |_, window, _| {
                let bounds = layout.bounds();
                TERMINAL_TEXT_LAYOUTS.with_borrow_mut(|spans| {
                    spans.push((layout.text(), bounds, window.content_mask().bounds));
                });
            }));
            row = row.child(text);
        }
        output = output.child(row);
    }
    // 尺寸变化即换算列×行（去抖在状态层）：372px 宽的抽屉不会被当成 80 列。
    let weak = cx.weak_entity();
    let measured = PrepaintMeasure::new(
        move |bounds: gpui::Bounds<gpui::Pixels>, window: &mut gpui::Window, cx: &mut gpui::App| {
            let width = bounds.size.width.as_f32();
            let height = bounds.size.height.as_f32();
            if width <= 0.0 || height <= 0.0 {
                return;
            }
            let _ = weak.update(cx, |this, cx| {
                this.measure_terminal(width, height, window, cx);
            });
        },
    );
    body.child(
        scrolls
            .terminal
            .attach(ScrollArea::new("terminal-area", output).measure(measured)),
    )
}

/// 受控终端尚缺的启动条件。页签本身始终可访问。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TerminalGate {
    #[default]
    Workspace,
    Connection,
    Capability,
    Ready,
}

impl TerminalGate {
    fn empty(self) -> Option<RightPanelEmpty> {
        let (description, remediation) = match self {
            Self::Workspace => (
                "尚未选中工作区，当前没有可输入的终端。",
                "请在左栏选中工作区。",
            ),
            Self::Connection => (
                "守护进程未连接，暂时不能打开受控终端。",
                "请在状态栏重连守护进程。",
            ),
            Self::Capability => (
                "守护进程未协商 controlled_pty 能力。",
                "请在宿主启用受控终端能力并重启守护进程。",
            ),
            Self::Ready => return None,
        };
        Some(RightPanelEmpty {
            title: "暂不能打开终端".to_owned(),
            description: description.to_owned(),
            is_error: false,
            remediation: Some(remediation.to_owned()),
        })
    }
}

/// 渲染右栏（页签头 + 工具栏 + 内容区）。
///
/// `panel_width` 用于「窄屏强制单栏」的实际形态推导；宽度约束由壳层外层承担的
/// 容器提供，本函数不重复写死宽度。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    panel_width: f32,
    filters: [&Entity<TextField>; 3],
    terminal_gate: TerminalGate,
    terminal_focus: &gpui::FocusHandle,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .h_full()
        .min_h_0()
        .bg(palette.surface_sidebar)
        .border_l_1()
        .border_color(palette.border_hairline)
        .child(tab_header(state, palette, cx));

    if state.active == RightPanelTab::Terminal
        && let Some(empty) = terminal_gate.empty()
    {
        return panel.child(
            div()
                .id("terminal-guide")
                .debug_selector(|| "terminal-guide".into())
                .a11y(gpui::Role::Group, empty.title.clone())
                .p(px(spacing::SPACE_3_PX))
                .child(empty_card(&empty, palette, None, cx)),
        );
    }
    let [diff_filter, file_filter, scripts_filter] = filters;
    panel = match state.active {
        RightPanelTab::Diff => {
            panel.child(diff_toolbar(state, palette, panel_width, diff_filter, cx))
        }
        RightPanelTab::Files => panel.child(files_toolbar(state, palette, file_filter, cx)),
        RightPanelTab::Scripts => panel.child(scripts_toolbar(state, palette, scripts_filter, cx)),
        RightPanelTab::Terminal => panel.child(terminal_toolbar(state, palette, cx)),
    };
    let content = match state.active {
        RightPanelTab::Diff => diff_body(state, palette, scrolls, cx),
        RightPanelTab::Files => files_body(state, palette, scrolls, cx),
        RightPanelTab::Scripts => scripts_body(state, palette, scrolls, cx),
        RightPanelTab::Terminal => terminal_body(state, palette, scrolls, terminal_focus, cx),
    };
    panel.child(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::{FocusDecision, FocusStack};
    use crate::modals::ModalHost;
    use soxu_protocol::GitPathChangeKind;

    fn change(kind: GitPathChangeKind, path: &str) -> GitPathChange {
        GitPathChange {
            kind,
            path: path.to_string(),
            previous_path: None,
        }
    }

    /// 四页签固定顺序、文案与审阅焦点层。
    #[test]
    fn tabs_follow_design_order() {
        assert_eq!(RightPanelTab::ALL.len(), TAB_COUNT);
        assert_eq!(RightPanelTab::ALL[0], RightPanelTab::Diff);
        assert_eq!(RightPanelTab::ALL[1], RightPanelTab::Files);
        assert_eq!(RightPanelTab::ALL[2], RightPanelTab::Scripts);
        assert_eq!(RightPanelTab::ALL[3], RightPanelTab::Terminal);
        assert_eq!(RightPanelTab::Diff.label(), "变更对比");
        assert_eq!(RightPanelTab::Files.focus_layer(), FocusLayer::ReviewDiff);
        // 页签头高度取 44px 无障碍热区令牌。
        assert_eq!(
            TAB_HEADER_HEIGHT_PX,
            crate::tokens::layout::TOUCH_TARGET_MIN_PX
        );
    }

    /// 页签循环切换回绕。
    #[test]
    fn tab_cycling_wraps() {
        assert_eq!(RightPanelTab::Diff.cycle(1), RightPanelTab::Files);
        assert_eq!(RightPanelTab::Terminal.cycle(1), RightPanelTab::Diff);
        assert_eq!(RightPanelTab::Diff.cycle(-1), RightPanelTab::Terminal);

        let mut state = RightPanelState::placeholder();
        assert_eq!(state.active, RightPanelTab::Diff);
        state.cycle_tab(1);
        assert_eq!(state.active, RightPanelTab::Files);
        state.activate(RightPanelTab::Terminal);
        assert_eq!(state.active, RightPanelTab::Terminal);
    }

    /// 视图形态：`< 480px` 强制单栏。
    #[test]
    fn split_forces_unified_below_480() {
        assert_eq!(DiffViewMode::Split.effective(479.0), DiffViewMode::Unified);
        assert_eq!(DiffViewMode::Split.effective(480.0), DiffViewMode::Split);
        assert_eq!(
            DiffViewMode::Unified.effective(1200.0),
            DiffViewMode::Unified
        );
        assert_eq!(DiffViewMode::Split.toggled(), DiffViewMode::Unified);
        assert_eq!(SPLIT_MIN_WIDTH_PX, 480.0);

        let diff = DiffState {
            mode: DiffViewMode::Split,
            ..DiffState::default()
        };
        assert_eq!(diff.effective_mode(380.0), DiffViewMode::Unified);
        assert_eq!(diff.effective_mode(620.0), DiffViewMode::Split);
    }

    /// 基准切换文案与默认值。
    #[test]
    fn diff_base_labels() {
        assert_eq!(DiffBase::default(), DiffBase::Uncommitted);
        assert_eq!(DiffBase::Uncommitted.label(), "未提交改动");
        assert_eq!(
            DiffBase::BaseRef("origin/main".to_string()).label(),
            "对比 origin/main"
        );
        assert_eq!(
            DiffBase::Checkpoint("#04".to_string()).label(),
            "对比检查点 #04"
        );
    }

    /// 三种空/错态各自给出独立文案，错误态标记为绯红。
    #[test]
    fn empty_and_error_states_are_distinct() {
        let mut diff = DiffState {
            load: DiffLoadState::Loading,
            ..DiffState::default()
        };
        let loading = diff.empty_state().expect("加载中应有空态");
        assert!(!loading.is_error);

        diff.fail("索引不存在");
        let failed = diff.empty_state().expect("失败应有错误态");
        assert!(failed.is_error);
        assert_eq!(failed.description, "索引不存在");
        assert!(diff.parsed.is_empty());

        diff.load = DiffLoadState::Ready;
        let empty = diff.empty_state().expect("无变更应有空态");
        assert_eq!(empty.title, "暂无变更");
        assert!(!empty.is_error);

        diff.set_files(vec![DiffFile::new(
            change(GitPathChangeKind::Modified, "src/lib.rs"),
            3,
            1,
        )]);
        assert!(diff.empty_state().is_none(), "有文件时不应再渲染空态");
    }

    /// 行号槽与 400 行截断在右栏模型上端到端生效。
    #[test]
    fn patch_is_truncated_at_four_hundred_lines() {
        let mut state = RightPanelState::placeholder();
        state.diff.set_files(vec![DiffFile::new(
            change(GitPathChangeKind::Modified, "crates/soxu-core/src/lib.rs"),
            5,
            2,
        )]);
        let body = (0..MAX_DIFF_LINES + 30)
            .map(|index| format!("+line {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        state.diff.set_patch(&body);

        assert_eq!(state.diff.parsed.lines.len(), MAX_DIFF_LINES);
        assert!(state.diff.parsed.truncated);
        assert_eq!(
            state.diff.parsed.truncation_notice().as_deref(),
            Some("差异过长，仅显示前 400 行")
        );
        // 首行新侧行号从 1 起，右对齐定宽。
        let first = state.diff.parsed.lines.first().expect("应有首行");
        assert_eq!(first.new_line, Some(1));
        assert_eq!(first.new_gutter(), "   1");
        assert_eq!(first.old_gutter(), "    ");
    }

    /// 选中与过滤：越界忽略，过滤大小写不敏感。
    #[test]
    fn selection_and_filtering() {
        let mut diff = DiffState::default();
        diff.set_files(vec![
            DiffFile::new(
                change(GitPathChangeKind::Modified, "crates/soxu-core/src/lib.rs"),
                5,
                2,
            ),
            DiffFile::new(
                change(GitPathChangeKind::Added, "docs/ops/PROGRESS.md"),
                4,
                0,
            ),
        ]);
        assert_eq!(diff.selected, Some(0));
        diff.select(1);
        assert_eq!(
            diff.selected_file().map(DiffFile::path),
            Some("docs/ops/PROGRESS.md")
        );
        diff.select(9);
        assert_eq!(diff.selected, Some(1), "越界选择应被忽略");

        diff.filter = "SOXU-CORE".to_string();
        assert_eq!(diff.filtered_files().len(), 1);
        diff.filter = String::new();
        assert_eq!(diff.filtered_files().len(), 2);

        // 行统计徽标沿用 `+28 -4` 契约。
        assert_eq!(diff.files[0].stat_label(), "+5 -2");
    }

    /// 提交入口只打开模态：产生一次 `ModalKind::Commit` 请求并在模态宿主中锁定焦点。
    #[test]
    fn commit_entry_only_opens_modal() {
        let mut state = RightPanelState::placeholder();
        assert!(!state.commit_requested());

        let kind = state.request_commit().expect("首次点击应打开模态");
        assert_eq!(kind, ModalKind::Commit);
        assert!(state.commit_requested(), "请求保持挂起直到被消费");
        assert!(
            state.request_commit().is_none(),
            "已有挂起请求时不得重复弹窗"
        );

        // 模态宿主：打开后模态锁定生效，下层无法夺焦。
        let mut host = ModalHost::new();
        let mut stack = FocusStack::new();
        stack.push(FocusLayer::ReviewDiff);
        assert_eq!(stack.push(FocusLayer::ModalDialog), FocusDecision::Allowed);
        assert_eq!(
            stack.push(FocusLayer::ComposerInput),
            FocusDecision::RejectedModalLock
        );

        assert!(host.open_modal(kind));
        assert_eq!(host.kind(), Some(ModalKind::Commit));
        assert!(state.consume_commit_request());
        assert!(!state.commit_requested());
    }

    /// 文件树过滤是纯 UI 状态：命中文件的祖先目录保留，未命中项隐藏。
    #[test]
    fn files_tree_filtering_keeps_ancestors() {
        let mut state = RightPanelState::placeholder();
        assert!(state.files.is_empty());
        state.files = FileTree::from_paths(["src/main.rs", "docs/a.md"]);
        state.file_filter = "MAIN".to_string();
        assert_eq!(state.visible_file_paths(), vec!["src/main.rs"]);
        let rows = state.file_rows();
        assert_eq!(rows.len(), 2, "src/ 目录行 + 命中文件行");
        assert_eq!(rows[0].path, "src/");
        assert!(rows[0].is_dir());

        state.file_filter = "zzz".to_string();
        assert!(state.visible_file_paths().is_empty());
        assert!(state.file_rows().is_empty());
        assert!(state.files.notice().is_none(), "完整清单不应报截断");
    }

    /// 目录行点击 → 展开；文件行点击 → 交给 Diff；过滤后行集仍可导航。
    #[test]
    fn file_rows_toggle_directories_and_open_files() {
        let mut state = RightPanelState::placeholder();
        state.files = FileTree::from_paths(["src/a.rs", "docs/b.md", "src/c.rs"]);
        state.activate(RightPanelTab::Files);

        let rows = state.file_rows();
        assert_eq!(rows.len(), 2, "根层只有 docs/ 与 src/ 两个目录行");
        assert!(rows.iter().all(|row| row.is_dir()));

        let src_index = rows
            .iter()
            .position(|row| row.path == "src/")
            .expect("应有 src/ 目录行");
        assert_eq!(
            state.activate_file_row(src_index),
            FileRowAction::ToggleDirectory {
                prefix: "src/".to_owned(),
                expanded: true,
                needs_load: false,
            },
            "完整清单里的目录展开不需要补取"
        );

        let rows = state.file_rows();
        assert_eq!(rows.len(), 4, "docs/ + src/ + src/a.rs + src/c.rs");
        let file_index = rows
            .iter()
            .position(|row| row.path == "src/a.rs")
            .expect("展开后应能看到 src/a.rs");
        assert_eq!(
            state.activate_file_row(file_index),
            FileRowAction::OpenFile {
                path: "src/a.rs".to_owned()
            }
        );

        state.file_filter = "c.rs".to_owned();
        assert_eq!(state.visible_file_paths(), vec!["src/c.rs"]);
        assert_eq!(state.file_rows().len(), 2, "src/ 祖先目录 + 命中文件");
    }

    fn diff_file(path: &str) -> DiffFile {
        DiffFile::new(change(GitPathChangeKind::Modified, path), 2, 1)
    }

    /// 选择夹紧在两端且只落在过滤命中的文件上（不回绕、不跳到被隐藏项）。
    #[test]
    fn selection_clamps_inside_filtered_subset() {
        let mut diff = DiffState::default();
        diff.set_files(vec![
            diff_file("src/a.rs"),
            diff_file("docs/b.md"),
            diff_file("src/c.rs"),
        ]);
        diff.filter = "src/".to_owned();
        assert_eq!(diff.filtered_position(), Some(0));

        diff.select_step(1);
        assert_eq!(diff.selected, Some(2), "必须跳过被过滤掉的文件");
        assert_eq!(diff.filtered_position(), Some(1));
        diff.select_step(1);
        assert_eq!(diff.selected, Some(2), "末项夹紧不回绕");
        diff.select_step(-9);
        assert_eq!(diff.selected, Some(0));
        diff.select_boundary(true);
        assert_eq!(diff.selected, Some(2));

        // 过滤词排除全部文件时，选择与解析结果一起清空。
        diff.filter = "zzz".to_owned();
        diff.select_step(1);
        assert_eq!(diff.selected, None);
        assert!(diff.parsed.is_empty());
    }

    /// 进入 `/` 过滤会清空上一次的过滤词（不可见的旧词不得继续生效）。
    #[test]
    fn begin_filter_resets_previous_word() {
        let mut state = RightPanelState::placeholder();
        state.diff.filter = "old".to_owned();

        assert_eq!(state.begin_filter(), Some(FilterFocus::Diff));
        assert!(state.diff.filter.is_empty());
        assert_eq!(state.filter_focus, Some(FilterFocus::Diff));

        state.set_filter("new");
        assert_eq!(state.diff.filter, "new");

        assert_eq!(state.end_filter(), Some(FilterFocus::Diff));
        assert_eq!(state.filter_focus, None);
        assert!(state.diff.filter.is_empty());
        assert_eq!(state.end_filter(), None, "重复退出不得产生第二个目标");
    }

    /// `Scripts` / `Terminal` 没有路径过滤：`/` 不得凭空进入输入态。
    #[test]
    fn non_list_tabs_have_no_filter_target() {
        let mut state = RightPanelState::placeholder();
        state.activate(RightPanelTab::Scripts);
        assert_eq!(state.begin_filter(), Some(FilterFocus::Scripts));
        state.activate(RightPanelTab::Terminal);
        assert_eq!(state.begin_filter(), None);
        assert_eq!(state.filter_focus, None);
        assert_eq!(state.filter_target(), None);
    }

    /// Files 页签选择随过滤词重建，不会越界。
    #[test]
    fn files_selection_never_escapes_visible_rows() {
        let mut state = RightPanelState::placeholder();
        state.files = FileTree::from_paths(["src/a.rs", "docs/b.md", "src/c.rs"]);
        state.activate(RightPanelTab::Files);
        // 根层两行（docs/ 与 src/ 目录），选择夹紧在两行之间。
        assert_eq!(state.file_rows().len(), 2);
        state.move_selection(1);
        assert_eq!(state.file_selected, Some(1));
        state.move_selection(99);
        assert_eq!(state.file_selected, Some(1), "末项夹紧");

        state.set_filter("src/");
        assert_eq!(state.file_selected, None, "换过滤词后旧下标失效");
        let rows = state.file_rows();
        assert_eq!(
            rows.len(),
            3,
            "过滤态自动展开命中文件的祖先目录：src/ + src/a.rs + src/c.rs"
        );
        state.move_selection(0);
        assert_eq!(state.file_selected, Some(0));
        state.selection_boundary(true);
        assert_eq!(state.file_selected, Some(rows.len() - 1));
    }
}
