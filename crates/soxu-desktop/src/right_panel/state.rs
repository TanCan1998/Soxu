//! 右栏整体状态与页签/过滤/选择的纯内存规则（`pages/01` §4 + §8.3）。

use crate::modals::ModalKind;
use crate::right_panel::artifact::ArtifactState;
use crate::right_panel::diff::DiffState;
use crate::right_panel::files::FileTree;
use crate::right_panel::scripts::ScriptsState;
use crate::right_panel::terminal::TerminalState;
use crate::right_panel::{FileRowAction, RightPanelTab};

/// `/` 过滤输入的归属页签（决定键盘路由与 Esc 后的还焦目标）。
///
/// 与「当前页签」分开保存：输入态可能因为用户点了别处而结束，但页签本身不变；
/// 因此不能用一个字段同时表达两件事。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterFocus {
    /// Diff 页签的路径过滤。
    Diff,
    /// Files 页签的路径过滤。
    Files,
    /// 脚本名称或标识过滤。
    Scripts,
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
    /// 产物页签状态（时间线产物的只读预览）。
    pub artifact: ArtifactState,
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
    /// 全宽审阅模式（`pages/01` §8.3：右栏头部右侧按钮，`Esc` 还原）。
    ///
    /// 只影响壳层的右栏宽度分配，不改变任何页签数据与在途请求。
    pub review_full_width: bool,
    /// 是否有待消费的「打开提交模态」请求。
    commit_pending: bool,
}

impl RightPanelState {
    /// 语言切换后就地重渲染各页签已存储的提示与错误（不丢失任何状态/令牌）。
    pub fn relocalize(&mut self) {
        self.diff.relocalize();
        self.files.relocalize();
        self.scripts.relocalize();
        self.terminal.relocalize();
    }

    /// 空态右栏：`Diff` 页签、无变更、空文件快照。
    pub fn placeholder() -> Self {
        Self::default()
    }

    /// 切换页签（同时结束过滤输入态，避免输入框隐藏后仍吞掉方向键）。
    pub fn activate(&mut self, tab: RightPanelTab) {
        self.active = tab;
        self.filter_focus = None;
        self.diff.base_menu_open = false;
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
        self.artifact.reset_for_workspace();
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

    /// 当前页签可用的过滤目标（`Artifact` / `Terminal` 没有路径过滤）。
    pub fn filter_target(&self) -> Option<FilterFocus> {
        match self.active {
            RightPanelTab::Diff => Some(FilterFocus::Diff),
            RightPanelTab::Files => Some(FilterFocus::Files),
            RightPanelTab::Scripts => Some(FilterFocus::Scripts),
            RightPanelTab::Artifact | RightPanelTab::Terminal => None,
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
            RightPanelTab::Artifact => self.artifact.select_step(delta),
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
            RightPanelTab::Artifact => self.artifact.select_boundary(last),
            RightPanelTab::Terminal => {}
        }
    }

    /// `Files` 页签当前可见行（目录 + 已展开文件 + 过滤命中）。
    ///
    /// 过滤是纯 UI 状态：本函数不读文件系统、不发请求，渲染帧可安全调用。
    pub fn file_rows(&self) -> Vec<crate::right_panel::files::FileRow> {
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
                reason: crate::i18n::right_panel_text::ROW_STALE.to_owned(),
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
        self.diff.patch = crate::right_panel::diff::PatchState::Loading;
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

    /// 切换到全宽审阅模式（纯呈现状态）。
    pub fn set_review_full_width(&mut self, full: bool) {
        self.review_full_width = full;
    }

    /// 翻转全宽审阅模式，返回新状态。
    pub fn toggle_review_full_width(&mut self) -> bool {
        self.review_full_width = !self.review_full_width;
        self.review_full_width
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
