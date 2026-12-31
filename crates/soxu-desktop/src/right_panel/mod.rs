//! M5-C 右栏上下文与审阅检视器（`Context Inspector`）。
//!
//! 规范来源（唯一语义来源 `design-system/soxu/**`）：
//! - `pages/01` §4（右栏语义页签与工具栏）、§6（页签头 `32px`、页签 `28px`）与 §8.3
//!   （**产物 `Artifact` 页签**、全宽审阅模式、真 Split 双栏 Diff 与行级内联批注）；
//! - `pages/07` §5：`.soxu-auto-scrollbar` 类滚动条由布局层承担，本模块只读令牌。
//!
//! 阶段边界（#308 / #359）：
//! - **唯一状态持有者**：`RightPanelState` 由 `WorkbenchState` 持有；页签、基准、
//!   过滤词、选中项彼此独立，切换任一项都不清空无关状态；
//! - **纯内存视图模型 + 快照回填**：渲染帧零 I/O、零阻塞；数据来自守护进程只读快照；
//! - **工具栏「提交」只打开模态**，绝不发起任何写入。
//!
//! Wave E1（#359）模块拆分：本文件只保留模块装配、壳层契约、页签模型与渲染分发；
//! 状态、视图与数据模型分别落到 `state.rs` / `*_view.rs` / `diff/**` 等单责文件，
//! 全部生产文件 ≤ 500 行（`scripts/verify-gui-hygiene.ps1` 零告警）。
//!
//! 子模块：
//! - [`diff`]：统一 Diff 解析、双栏配对、基准候选与补丁渲染；
//! - [`files`]：文件清单快照、词法路径归一化与虚拟化文件树；
//! - [`scripts`]：受管脚本清单、运行态与风险确认；
//! - [`terminal`]：受控单窗格 PTY 的 ANSI 解析、缓冲与会话状态；
//! - [`artifact`]：时间线产物的只读预览页签；
//! - [`widgets`]：空态卡、提示条与工具栏药丸按钮等共享原子。

use crate::i18n::LocalizedStr;
pub mod artifact;
pub mod diff;
pub mod files;
pub mod scripts;
pub mod state;
pub mod tabs;
pub mod terminal;
pub mod widgets;

#[cfg(test)]
mod tests;

use gpui::{App, ClickEvent, Context, Div, Entity, Render, Window, div, prelude::*, px};
use soxu_ui::{
    a11y::A11yExt,
    scrollbar::{ScrollArea, ScrollbarState},
    text_input::TextField,
};

use crate::focus::FocusLayer;
use crate::theme::gpui_colors::Palette;
use crate::tokens::spacing;
use crate::ui::state::WorkbenchAction;

pub use artifact::{ArtifactEntry, ArtifactReviewState, ArtifactState};
pub use diff::{
    Annotation, AnnotationKey, AnnotationTarget, CheckpointCandidate, CheckpointListState,
    DiffBase, DiffFile, DiffLine, DiffLineKind, DiffListToken, DiffLoadState, DiffReviewToken,
    DiffState, DiffViewMode, MAX_DIFF_LINES, ParsedDiff, PatchState, parse_unified_diff,
    skip_reason_copy,
};
pub use files::{
    DirectoryListing, FileIndex, FileRow, FileRowKind, FileTree, ListingState, ListingTotals,
    MAX_LISTED_FILES, ROOT_LISTING_ENTRY_BUDGET, normalize_link_path,
};
pub use scripts::{
    ScriptConfirm, ScriptEntryView, ScriptRunView, ScriptsLoadState, ScriptsState, StartDecision,
    StopDecision,
};
pub use state::{FilterFocus, RightPanelState};
pub(crate) use terminal::TerminalGate;
#[cfg(test)]
pub(crate) use terminal::view::terminal_text_layouts;
pub use terminal::{PtySessionView, PtyState, TerminalState};
pub use widgets::RightPanelEmpty;

/// 判断结构化 UI 错误是否属于「缺工作区/会话」门控态。
///
/// 只有这类状态允许在依赖就绪后由壳层自动补取一次；传输/超时/协议拒绝/本地发送
/// 失败虽然同样保留 `Localized` 以支持换语，但属于失败终态，不得自动重试。
pub(crate) fn is_auto_retry_gate_text(text: &crate::i18n::LocalizedErrorText) -> bool {
    use crate::i18n::text::shell as copy;
    let key = text.summary_source.key;
    key == copy::NO_WORKSPACE.key() || key == copy::CHECKPOINT_SESSION_REQUIRED.key()
}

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
    /// 右栏自有的呈现命令（全宽审阅 / 基准下拉 / 批注草稿 / 产物选中）。
    fn send_panel_command(
        &mut self,
        command: RightPanelCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

/// 右栏视图 → 壳层的呈现命令。
///
/// Wave E1（`WAVE-E1-DECISION-1`）批准的零入侵通道：全宽审阅与 Diff 基准选择属于
/// 「右栏自有的呈现状态」，由壳层在 `shell/panels.rs` 内统一落位，因此**不需要**
/// 新增 `WorkbenchAction` 变体，也不触碰 `ui/state/**`。
#[derive(Clone, Debug, PartialEq)]
pub enum RightPanelCommand {
    /// 切换全宽审阅模式（`Esc` 还原）。
    ToggleReviewFullWidth,
    /// 展开/收起 Diff 基准下拉。
    SetDiffBaseMenu(bool),
    /// 选择 Diff 基准（未提交 / 基准引用 / 检查点）。
    SelectDiffBase(DiffBase),
    /// 切换实际补丁行与侧别对应的批注草稿。
    ToggleAnnotationDraft(AnnotationTarget),
    /// 提交当前内联批注草稿。
    CommitAnnotationDraft,
    /// 关闭当前内联批注草稿。
    CancelAnnotationDraft,
    /// 删除一条已附着的行级批注。
    RemoveAnnotation(AnnotationKey),
    /// 选中产物条目。
    SelectArtifact(usize),
    /// 重新拉取检查点清单（失败后重试）。
    RetryCheckpoints,
    /// 重发当前检查点对比端点对。
    RetryCheckpointCompare,
    /// 复制产物正文（壳层负责写系统剪贴板并给出可见反馈）。
    CopyArtifact,
}

pub(crate) fn act<V: PanelHost>(
    cx: &mut Context<V>,
    action: WorkbenchAction,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, window, cx| this.dispatch_panel(action.clone(), window, cx))
}

pub(crate) fn cmd<V: PanelHost>(
    cx: &mut Context<V>,
    command: RightPanelCommand,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, window, cx| {
        this.send_panel_command(command.clone(), window, cx);
    })
}

/// 行内点击处理器（供 `uniform_list` 闭包内使用：那里只有 `&mut App`）。
pub(crate) type RowClick = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 由弱实体构造行内动作处理器。
pub(crate) fn weak_act<V: PanelHost>(
    weak: &gpui::WeakEntity<V>,
    action: WorkbenchAction,
) -> RowClick {
    let weak = weak.clone();
    std::rc::Rc::new(move |_, window, app| {
        let _ = weak.update(app, |this, cx| {
            this.dispatch_panel(action.clone(), window, cx);
        });
    })
}

/// 由弱实体构造行内呈现命令处理器。
pub(crate) fn weak_cmd<V: PanelHost>(
    weak: &gpui::WeakEntity<V>,
    command: RightPanelCommand,
) -> RowClick {
    let weak = weak.clone();
    std::rc::Rc::new(move |_, window, app| {
        let _ = weak.update(app, |this, cx| {
            this.send_panel_command(command.clone(), window, cx);
        });
    })
}

/// 把一个 [`RowClick`] 包成 `on_click` 需要的 `'static` 闭包。
pub(crate) fn on_row_click(
    click: &RowClick,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let click = click.clone();
    move |event, window, app| click(event, window, app)
}

/// 右栏页签数量（`pages/01` §4 + §8.3 五合一看板）。
pub const TAB_COUNT: usize = 5;

/// 页签头高度，与主工作台栏高同源。
pub const TAB_HEADER_HEIGHT_PX: f32 = soxu_ui::rhythm::BAR_HEIGHT_PX;

/// 双栏视图最小宽度：低于该宽度强制回落单栏（`pages/01` §8.3「宽 < 480px 强制 Unified」）。
pub const SPLIT_MIN_WIDTH_PX: f32 = 480.0;

/// 空态卡高度（`pages/06` §5 命令面板空态卡 `160px` 的同一收敛值）。
pub const EMPTY_STATE_HEIGHT_PX: f32 = 160.0;

/// 右栏语义页签（`pages/01` §4 + §8.3 固定顺序）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RightPanelTab {
    /// 实时工作树差异审阅。
    #[default]
    Diff,
    /// 计划 / 审阅 / 摘要类产物（只读预览）。
    Artifact,
    /// 零阻塞工作区文件树。
    Files,
    /// `paseo.json` / 工作区受管脚本面板。
    Scripts,
    /// 受控多窗格 PTY 终端。
    Terminal,
}

impl RightPanelTab {
    /// 全部页签，按设计固定顺序。
    pub const ALL: [Self; TAB_COUNT] = [
        Self::Diff,
        Self::Artifact,
        Self::Files,
        Self::Scripts,
        Self::Terminal,
    ];

    /// 页签文案。
    pub const fn label(self) -> LocalizedStr {
        use crate::i18n::right_panel_text as copy;
        match self {
            Self::Diff => copy::TAB_DIFF,
            Self::Artifact => copy::TAB_ARTIFACT,
            Self::Files => copy::TAB_FILES,
            Self::Scripts => copy::TAB_SCRIPTS,
            Self::Terminal => copy::TAB_TERMINAL,
        }
    }

    /// 页签使用的线性矢量图标（禁止 Unicode 字符占位）。
    pub const fn icon(self) -> soxu_ui::Icon {
        use soxu_ui::Icon;
        match self {
            Self::Diff => Icon::FileDiff,
            Self::Artifact => Icon::Sparkles,
            Self::Files => Icon::Folder,
            Self::Scripts => Icon::Zap,
            Self::Terminal => Icon::Terminal,
        }
    }

    /// 页签对应的焦点层：五页签同属审阅上下文（§5.1 `ReviewDiff`）。
    pub const fn focus_layer(self) -> FocusLayer {
        FocusLayer::ReviewDiff
    }

    /// 页签序号（`0` 起，供 `Ctrl+PageUp/PageDown` 与测试断言）。
    pub const fn index(self) -> usize {
        match self {
            Self::Diff => 0,
            Self::Artifact => 1,
            Self::Files => 2,
            Self::Scripts => 3,
            Self::Terminal => 4,
        }
    }

    /// 循环切换（`delta = ±1`，越界回绕）。
    pub fn cycle(self, delta: i32) -> Self {
        let len = i32::try_from(TAB_COUNT).unwrap_or(5);
        let next = (i32::try_from(self.index()).unwrap_or(0) + delta).rem_euclid(len);
        Self::ALL[usize::try_from(next).unwrap_or(0)]
    }

    /// `debug_selector` 令牌（测试用）。
    pub fn selector(self) -> String {
        format!("right-tab:{}", self.index())
    }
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

/// 窗口资源：面板滚动区。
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

/// 虚拟化列表的滚动句柄 + 叠加滚动条。
///
/// `uniform_list` 用 [`gpui::UniformListScrollHandle`] 保位；它内部的 `ScrollHandle`
/// 正是滚动条需要的可滚动表面，两者共用同一份偏移，因此滚轮拖动条后列表同步跟随。
pub(crate) struct ListScroll {
    pub(crate) handle: gpui::UniformListScrollHandle,
    /// 与列表共用偏移的裸句柄（叠加滚动条驱动用）。
    base: gpui::ScrollHandle,
    bar: std::rc::Rc<ScrollbarState>,
}

impl Default for ListScroll {
    fn default() -> Self {
        let handle = gpui::UniformListScrollHandle::new();
        let base = handle.0.borrow().base_handle.clone();
        Self {
            handle,
            base,
            bar: ScrollbarState::new(),
        }
    }
}

impl ListScroll {
    /// 与列表共用偏移的裸句柄（测试断言与叠加滚动条共用同一份偏移）。
    #[cfg(test)]
    pub(crate) fn base_handle(&self) -> gpui::ScrollHandle {
        self.base.clone()
    }

    /// 叠加滚动条画布：必须在 `relative()` 容器内挂载。
    pub(crate) fn overlay_element(&self) -> impl IntoElement {
        soxu_ui::scrollbar::vertical(&self.base, &self.bar)
    }
}

pub(crate) struct ScrollSet<'a> {
    pub diff_list: &'a ListScroll,
    pub diff_patch: &'a ListScroll,
    pub files: &'a ListScroll,
    pub scripts: &'a PanelScroll,
    pub terminal: &'a PanelScroll,
}

/// 右栏面板底色：
/// - 抽屉形态始终使用与左抽屉同源的不透明等效实色，避免毛玻璃材质下透出主界面；
/// - 并排停靠：Solid 保持原侧栏底色零变化，毛玻璃作为纸面浮岛使用纸面底色。
pub(crate) fn panel_surface(palette: &Palette, drawer: bool) -> gpui::Hsla {
    if drawer {
        return palette.drawer_surface();
    }
    if palette.material == soxu_ui::SurfaceMaterial::Solid {
        palette.surface_sidebar
    } else {
        palette.surface_card
    }
}

/// 渲染右栏（页签头 + 工具栏 + 内容区）。
///
/// `panel_width` 用于「窄屏强制单栏」与 Split 双栏的实际形态推导；宽度约束由壳层
/// 外层容器提供，本函数不重复写死宽度。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    panel_width: f32,
    drawer: bool,
    filters: [&Entity<TextField>; 3],
    annotation_field: &Entity<TextField>,
    terminal_gate: TerminalGate,
    terminal_focus: &gpui::FocusHandle,
    scrolls: &ScrollSet<'_>,
    cx: &mut Context<V>,
) -> Div {
    let solid = palette.material == soxu_ui::SurfaceMaterial::Solid;
    let surface = panel_surface(palette, drawer);
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .h_full()
        .min_h_0()
        .min_w_0()
        .bg(surface)
        .child(tabs::tab_header(state, palette, drawer, cx));
    // 并排纸面浮岛由 paper_surface 统一绘制四边 1px 高光描边，避免左缘双重描边。
    if solid || drawer {
        panel = panel.border_l_1().border_color(palette.border_hairline);
    }

    if drawer {
        panel = panel.child(tabs::full_width_drawer_hint(palette));
    }

    if state.active == RightPanelTab::Terminal
        && let Some(empty) = terminal_gate.empty()
    {
        return panel.child(
            div()
                .id("terminal-guide")
                .debug_selector(|| "terminal-guide".into())
                .a11y(gpui::Role::Group, empty.title.clone())
                .p(px(spacing::SPACE_3_PX))
                .child(widgets::empty_card(&empty, palette, None, cx)),
        );
    }
    let [diff_filter, file_filter, scripts_filter] = filters;
    panel = match state.active {
        RightPanelTab::Diff => panel.child(diff::view::diff_toolbar(
            state,
            palette,
            panel_width,
            diff_filter,
            cx,
        )),
        RightPanelTab::Artifact => panel.child(artifact::artifact_toolbar(state, palette, cx)),
        RightPanelTab::Files => {
            panel.child(files::view::files_toolbar(state, palette, file_filter, cx))
        }
        RightPanelTab::Scripts => panel.child(scripts::view::scripts_toolbar(
            state,
            palette,
            scripts_filter,
            cx,
        )),
        RightPanelTab::Terminal => {
            panel.child(terminal::view::terminal_toolbar(state, palette, cx))
        }
    };
    let content = match state.active {
        RightPanelTab::Diff => {
            diff::view::diff_body(state, palette, panel_width, annotation_field, scrolls, cx)
                .into_any_element()
        }
        RightPanelTab::Artifact => artifact::artifact_body(state, palette, cx),
        RightPanelTab::Files => {
            files::view::files_body(state, palette, scrolls, cx).into_any_element()
        }
        RightPanelTab::Scripts => {
            scripts::view::scripts_body(state, palette, scrolls, cx).into_any_element()
        }
        RightPanelTab::Terminal => {
            terminal::view::terminal_body(state, palette, scrolls, terminal_focus, cx)
                .into_any_element()
        }
    };
    panel.child(content)
}
