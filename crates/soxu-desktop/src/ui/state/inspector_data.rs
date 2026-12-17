//! 检视器的加载、会话与焦点状态。

use super::*;
use crate::i18n::text::state as copy;

impl WorkbenchState {
    /// 确保当前右栏页签的数据已加载（首次切入或显式重试）。
    pub(super) fn ensure_active_tab_loaded(&mut self) -> Vec<Effect> {
        match self.right_panel.active {
            RightPanelTab::Diff => self.ensure_diff_loaded(),
            RightPanelTab::Files => self.ensure_files_loaded(),
            RightPanelTab::Artifact => Vec::new(),
            RightPanelTab::Scripts => self.ensure_scripts_loaded(),
            // 终端由会话同步驱动（`SyncTerminalSession`），切页签本身不重复开窗。
            RightPanelTab::Terminal => Vec::new(),
        }
    }

    /// 首次加载脚本清单。
    pub(super) fn ensure_scripts_loaded(&mut self) -> Vec<Effect> {
        if self.right_panel.scripts.load != ScriptsLoadState::Idle {
            return Vec::new();
        }
        self.reload_scripts()
    }

    /// 强制重取脚本清单。
    pub(super) fn reload_scripts(&mut self) -> Vec<Effect> {
        self.right_panel.scripts.begin_list(None);
        vec![Effect::LoadScripts]
    }

    /// 终端会话同步：新会话开一个窗，旧会话保留自己的缓冲。
    pub(super) fn sync_terminal_session(&mut self, session_id: String) -> Vec<Effect> {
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
    pub(super) fn ensure_diff_loaded(&mut self) -> Vec<Effect> {
        if self.right_panel.diff.load != DiffLoadState::Idle {
            return Vec::new();
        }
        self.reload_diff()
    }

    /// 强制重取 Diff 清单（换基准 / 显式刷新）。
    pub(super) fn reload_diff(&mut self) -> Vec<Effect> {
        self.right_panel.diff.begin_list(None);
        vec![Effect::LoadDiff]
    }

    /// 重取当前选中文件的补丁（选择变化 / 显式重试）。
    pub(super) fn begin_review(&mut self) -> Vec<Effect> {
        if self.right_panel.diff.selected_path().is_none() {
            return Vec::new();
        }
        self.right_panel.diff.patch = PatchState::Loading;
        self.right_panel.diff.review_token = None;
        self.right_panel.diff.parsed = ParsedDiff::default();
        vec![Effect::LoadDiffReview]
    }

    /// 首次加载文件树根清单。
    pub(super) fn ensure_files_loaded(&mut self) -> Vec<Effect> {
        if self.right_panel.files.root().is_some() {
            return Vec::new();
        }
        self.reload_files()
    }

    /// 强制重取文件树根清单。
    pub(super) fn reload_files(&mut self) -> Vec<Effect> {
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
    pub(super) fn reveal_diff(
        &mut self,
        path: Option<String>,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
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
                self.toasts.push_ui(
                    ToastLevel::Info,
                    crate::i18n::LocalizedSource::from_localized(copy::FILE_NOT_IN_DIFF),
                    Some(crate::i18n::LocalizedSource::from_localized(
                        copy::FILE_NOT_IN_DIFF_HINT,
                    )),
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
            self.toasts.push_ui(
                ToastLevel::Info,
                crate::i18n::LocalizedSource::from_localized(copy::DIFF_FILTER_CLEARED),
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
    /// 此入口接受链接绑定的检查点，
    /// 因此这里只用链接给出的 ID，并显式提示该现状，不假装有完整候选列表。
    pub(super) fn reveal_checkpoint_diff(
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
        self.right_panel
            .diff
            .select_base(crate::right_panel::DiffBase::Checkpoint(checkpoint_id));
        let mut effects = self.reload_diff();
        self.toasts.push_ui(
            ToastLevel::Info,
            crate::i18n::LocalizedSource::from_localized(copy::CHECKPOINT_BASE_SELECTED),
            Some(crate::i18n::LocalizedSource::from_localized(
                copy::CHECKPOINT_BASE_HINT,
            )),
            ctx.now_ms,
        );
        effects.push(Effect::Focus(FocusTarget::RightPanelRoot));
        effects
    }

    /// 终端按键：运行中才写 PTY；复制/清屏/粘贴走各自通道。
    pub(super) fn terminal_key(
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
                    self.toasts.push_ui(
                        ToastLevel::Info,
                        crate::i18n::LocalizedSource::from_localized(copy::PTY_INPUT_UNAVAILABLE),
                        Some(crate::i18n::LocalizedSource::from_localized(
                            copy::PTY_INPUT_UNAVAILABLE_HINT,
                        )),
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
    pub(super) fn activate_file_row(
        &mut self,
        index: usize,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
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
                    self.toasts.push_ui(
                        ToastLevel::Info,
                        copy::file_has_no_changes_source(path),
                        Some(crate::i18n::LocalizedSource::from_localized(
                            copy::FILE_HAS_NO_CHANGES_HINT,
                        )),
                        ctx.now_ms,
                    );
                    Vec::new()
                }
            }
            FileRowAction::Blocked { path, reason } => {
                self.toasts.push_ui_raw_detail(
                    ToastLevel::Warning,
                    copy::file_open_failed_source(path),
                    Some(reason),
                    ctx.now_ms,
                );
                Vec::new()
            }
        }
    }

    /// 进入 `/` 过滤输入态：只有当前页签支持过滤时才把焦点送进输入框。
    pub(super) fn focus_filter(&mut self, target: FilterFocus) -> Vec<Effect> {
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
    pub(super) fn escape_filter(&mut self, target: FilterFocus) -> Vec<Effect> {
        if self.right_panel.filter_focus != Some(target) {
            return Vec::new();
        }
        self.right_panel.end_filter();
        vec![Effect::Focus(FocusTarget::RightPanelRoot)]
    }
}
