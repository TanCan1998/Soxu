//! Diff 页签的纯数据模型：基准、视图形态、加载态、文件条目与检查点候选。

use soxu_protocol::{CheckpointState, GitPathChange};

use crate::i18n::LocalizedStr;
use crate::i18n::right_panel_text as copy;
use crate::right_panel::diff::annotations::{Annotation, AnnotationTarget};
use crate::right_panel::diff::horizontal::SharedHScroll;
use crate::right_panel::diff::menu::DiffMenuHost;
use crate::right_panel::diff::patch_cache::PatchLayoutCache;
use crate::right_panel::diff::virtualize::FoldedHunks;
use crate::right_panel::diff::{DiffListToken, DiffReviewToken, ParsedDiff, PatchState};
use crate::right_panel::widgets::RightPanelEmpty;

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
            Self::Uncommitted => copy::DIFF_BASE_UNCOMMITTED.to_owned(),
            Self::BaseRef(reference) => copy::diff_base_ref(reference),
            Self::Checkpoint(id) => copy::diff_base_checkpoint(id),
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
    pub const fn label(self) -> LocalizedStr {
        match self {
            Self::Unified => copy::DIFF_MODE_UNIFIED,
            Self::Split => copy::DIFF_MODE_SPLIT,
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
        if panel_width < crate::right_panel::SPLIT_MIN_WIDTH_PX {
            Self::Unified
        } else {
            self
        }
    }
}

/// Diff 数据加载状态（空态 / 错误态的唯一来源）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiffLoadState {
    /// 尚未请求（从未加载过，与「加载后无变更」区分）。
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
    /// UI 生成的结构化错误/降级态。
    Localized(crate::i18n::LocalizedErrorText),
}

impl DiffLoadState {
    /// 是否为缺工作区/会话门控态（依赖就绪后允许自动补取一次）。
    pub fn retries_when_ready(&self) -> bool {
        matches!(self, Self::Localized(text) if crate::right_panel::is_auto_retry_gate_text(text))
    }

    /// 语言切换后重渲染带显式来源的 UI 文案；外部文本逐字保留。
    pub fn relocalize(&mut self) {
        if let Self::Localized(text) = self {
            text.relocalize();
        }
    }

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
            Self::Localized(text) => Some((text.summary.as_str(), text.remediation.as_str())),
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
            _ if self.binary => copy::DIFF_STAT_BINARY.to_owned(),
            _ => copy::DIFF_STAT_UNAVAILABLE.to_owned(),
        }
    }
}

/// 一个检查点候选（来自 `RpcCommand::ListCheckpoints` 的只读结果）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckpointCandidate {
    /// 检查点 ID（协议身份，直接回传给服务端）。
    pub id: String,
    /// 轮次序号（渲染 `#4`）。
    pub turn_index: u32,
    /// 该检查点捕获的变更文件数。
    pub changed_files: u32,
    /// 服务端给出的检查点状态（完整 / 不完整 / 不可用）。
    pub state: CheckpointState,
}

impl CheckpointCandidate {
    /// 下拉候选文案。
    pub fn label(&self) -> String {
        copy::ckpt_item(self.turn_index, self.changed_files)
    }
}

/// 检查点清单的加载态（独立于 Diff 清单，互不覆盖）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CheckpointListState {
    /// 尚未请求。
    #[default]
    Idle,
    /// 拉取中。
    Loading,
    /// 已就绪（可能为空）。
    Ready,
    /// 拉取失败。
    Failed {
        /// 脱敏摘要。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 能力未协商。
    Unavailable {
        /// 降级原因。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// UI 生成的结构化错误/降级态。
    Localized(crate::i18n::LocalizedErrorText),
}

impl CheckpointListState {
    /// 语言切换后就地重渲染带显式来源的 UI 文案。
    pub fn relocalize(&mut self) {
        if let Self::Localized(text) = self {
            text.relocalize();
        }
    }
}

/// 检查点对比概览（`RpcCommand::CompareCheckpoints` 的展示投影）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckpointCompareState {
    /// 最近一次对比请求 ID。
    pub token: Option<String>,
    /// 是否正在读取。
    pub loading: bool,
    /// 文件名数量（已覆盖范围）。
    pub files: usize,
    /// 新增行总数。
    pub added: u32,
    /// 删除行总数。
    pub deleted: u32,
    /// 服务端报告覆盖不完整。
    pub incomplete: bool,
    /// 实际对比端点：`(from, to)`。
    pub endpoints: Option<(String, String)>,
    /// 失败摘要（`None` 表示未失败）。
    pub error: Option<String>,
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub error_source: Option<crate::i18n::LocalizedSource>,
}

impl CheckpointCompareState {
    /// 是否已有可展示的概览。
    pub fn has_summary(&self) -> bool {
        !self.loading && self.error.is_none() && self.files > 0
    }
}

/// Diff 页签完整状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffState {
    /// 当前基准。
    pub base: DiffBase,
    /// 基准下拉是否展开（纯呈现状态）。
    pub base_menu_open: bool,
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
    /// 列表级提示的显式 UI 结构化来源（切换语言就地重渲染）。
    pub(crate) notice_source: Option<crate::right_panel::widgets::LocalizedNoticeText>,
    /// 联动待定位的文件路径：清单到达后自动选中（`Files`/时间线/输入舱触发）。
    pub pending_reveal: Option<String>,
    /// 检查点候选清单（`ListCheckpoints` 回填）。
    pub checkpoints: Vec<CheckpointCandidate>,
    /// 检查点清单加载态。
    pub checkpoint_load: CheckpointListState,
    /// 检查点清单在途请求 ID。
    pub checkpoint_token: Option<String>,
    /// 检查点对比概览。
    pub compare: CheckpointCompareState,
    /// 当前检查点作用域：`(workspace_id, session_id)`。
    pub checkpoint_scope: Option<(String, String)>,
    /// 当前所选对比端点对（工具栏展示）。
    pub compare_request: Option<(String, String)>,
    /// 已附着的行级内联批注。
    pub annotations: Vec<Annotation>,
    /// 内联批注输入条的目标行（`None` 表示输入条收起）。
    pub annotation_target: Option<AnnotationTarget>,
    /// 折叠的区段（hunk）头行下标集合（纯 UI 状态，跨视图克隆共享）。
    pub(crate) folded_hunks: FoldedHunks,
    /// 补丁区共享横向滚动状态（底部唯一横向滚动条 + 行内代码平移）。
    pub(crate) h_scroll: SharedHScroll,
    /// 补丁布局缓存（仅文本/折叠/模式/字号变化时重算可见行与内容宽度）。
    pub(crate) layout: PatchLayoutCache,
    /// 补丁行右键上下文菜单宿主状态。
    pub(crate) menu: DiffMenuHost,
}

impl DiffState {
    /// 语言切换后就地重渲染列表/补丁/检查点/提示中已存储的文案。
    pub fn relocalize(&mut self) {
        self.load.relocalize();
        self.patch.relocalize();
        self.checkpoint_load.relocalize();
        if let (Some(source), Some(notice)) = (&self.notice_source, &mut self.notice) {
            source.relocalize_into(notice);
        }
        if let (Some(source), Some(error)) = (&self.compare.error_source, &mut self.compare.error) {
            *error = source.render();
        }
    }
}

impl Default for DiffState {
    fn default() -> Self {
        Self {
            base: DiffBase::default(),
            base_menu_open: false,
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
            notice_source: None,
            pending_reveal: None,
            checkpoints: Vec::new(),
            checkpoint_load: CheckpointListState::Idle,
            checkpoint_token: None,
            compare: CheckpointCompareState::default(),
            checkpoint_scope: None,
            compare_request: None,
            annotations: Vec::new(),
            annotation_target: None,
            folded_hunks: FoldedHunks::new(),
            h_scroll: SharedHScroll::default(),
            layout: PatchLayoutCache::default(),
            menu: DiffMenuHost::default(),
        }
    }
}
