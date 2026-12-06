//! `DiffState` 的纯内存规则：选择、过滤、令牌校验、检查点与批注。

use crate::i18n::right_panel_text as copy;
use crate::right_panel::diff::model::{
    Annotation, AnnotationTarget, CheckpointCandidate, CheckpointCompareState, CheckpointListState,
    DiffBase, DiffFile, DiffLoadState, DiffViewMode,
};
use crate::right_panel::diff::parse::{
    DiffLineKind, DiffListToken, DiffReviewToken, ParsedDiff, PatchState,
};
use crate::right_panel::widgets::RightPanelEmpty;

impl crate::right_panel::diff::model::DiffState {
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
            self.annotation_target = None;
        }
    }

    /// 基准切换候选：未提交改动 + 默认远程基线 + 全部检查点。
    ///
    /// 当前基准若不在候选内（例如会话检查点已过期），原样追加在末位，
    /// 保证「切换一遍能回到自己」，不会把用户选的基准弄丢。
    pub fn base_candidates(&self) -> Vec<DiffBase> {
        let mut candidates = vec![DiffBase::Uncommitted, DiffBase::default_base_ref()];
        for checkpoint in &self.checkpoints {
            let candidate = DiffBase::Checkpoint(checkpoint.id.clone());
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
        if !candidates.contains(&self.base) {
            candidates.push(self.base.clone());
        }
        candidates
    }

    /// 候选在下拉里的展示文案（与 [`Self::base_candidates`] 一一对应）。
    pub fn base_candidate_labels(&self) -> Vec<String> {
        self.base_candidates()
            .iter()
            .map(|candidate| match candidate {
                DiffBase::Checkpoint(id) => self
                    .checkpoints
                    .iter()
                    .find(|checkpoint| &checkpoint.id == id)
                    .map_or_else(|| candidate.label(), CheckpointCandidate::label),
                other => other.label(),
            })
            .collect()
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

    /// 设置基准并清空下拉展开态（壳层随后重新取数）。
    pub fn select_base(&mut self, base: DiffBase) {
        self.base_menu_open = false;
        if self.base == base {
            return;
        }
        self.base = base;
        self.list_token = None;
        self.review_token = None;
        self.parsed = ParsedDiff::default();
        self.patch = PatchState::Idle;
        self.compare = CheckpointCompareState::default();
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
        self.parsed = crate::right_panel::diff::parse::parse_unified_diff(patch);
        self.patch = PatchState::Ready;
        self.load = DiffLoadState::Ready;
    }

    /// 置为失败态（错误摘要已脱敏，由调用方保证不含个人路径）。
    pub fn fail(&mut self, message: impl Into<String>) {
        self.load = DiffLoadState::Failed {
            remediation: copy::DIFF_FAIL_HINT.to_owned(),
            summary: message.into(),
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
        self.checkpoints.clear();
        self.checkpoint_load = CheckpointListState::Idle;
        self.checkpoint_token = None;
        self.compare = CheckpointCompareState::default();
        self.annotations.clear();
        self.annotation_target = None;
        self.base_menu_open = false;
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

    /// 登记一次检查点清单请求；返回的令牌由壳层回填。
    pub fn begin_checkpoints(&mut self, token: Option<String>) {
        self.checkpoint_load = CheckpointListState::Loading;
        self.checkpoint_token = token;
    }

    /// 应用检查点清单结果；`request_id` 不匹配即判为陈旧并丢弃。
    pub fn apply_checkpoints(&mut self, request_id: &str, items: Vec<CheckpointCandidate>) -> bool {
        if self.checkpoint_token.as_deref() != Some(request_id) {
            return false;
        }
        self.checkpoints = items;
        self.checkpoint_load = CheckpointListState::Ready;
        true
    }

    /// 检查点清单失败/降级；同样校验在途令牌。
    pub fn fail_checkpoints(
        &mut self,
        request_id: Option<&str>,
        state: CheckpointListState,
    ) -> bool {
        match (request_id, self.checkpoint_token.as_deref()) {
            (Some(id), Some(token)) if id != token => return false,
            (Some(_), None) => return false,
            _ => {}
        }
        self.checkpoint_load = state;
        self.checkpoints.clear();
        true
    }

    /// 写入检查点对比概览（覆盖不完整也如实展示）。
    pub fn apply_compare(&mut self, files: usize, added: u32, deleted: u32, incomplete: bool) {
        self.compare = CheckpointCompareState {
            loading: false,
            files,
            added,
            deleted,
            incomplete,
            error: None,
        };
    }

    /// 检查点对比失败（只落一条摘要，不覆盖 Diff 清单）。
    pub fn fail_compare(&mut self, summary: impl Into<String>) {
        self.compare = CheckpointCompareState {
            loading: false,
            error: Some(summary.into()),
            ..CheckpointCompareState::default()
        };
    }

    /// 是否已附着该行批注。
    pub fn annotation_for(&self, line: u32) -> Option<&Annotation> {
        self.annotations
            .iter()
            .find(|annotation| annotation.line == line)
    }

    /// 打开/收起内联批注输入条；重复点击同一行即收起。
    pub fn toggle_annotation_target(&mut self, line_index: usize) {
        if self
            .annotation_target
            .as_ref()
            .is_some_and(|target| target.line_index == line_index)
        {
            self.annotation_target = None;
            return;
        }
        let Some(line) = self.parsed.lines.get(line_index) else {
            self.annotation_target = None;
            return;
        };
        // 区段头不是可评审的行：点击它只收起输入条，不凭空产生批注目标。
        if line.kind == DiffLineKind::Hunk {
            self.annotation_target = None;
            return;
        }
        let Some(path) = self.selected_path().map(str::to_owned) else {
            self.annotation_target = None;
            return;
        };
        self.annotation_target = Some(AnnotationTarget {
            line_index,
            line: line.line_number(),
            path,
        });
    }

    /// 关闭输入条（取消）。
    pub fn cancel_annotation(&mut self) {
        self.annotation_target = None;
    }

    /// 提交输入条：正文为空时只关闭输入条，绝不产生空批注。
    pub fn commit_annotation(&mut self, text: &str) -> Option<Annotation> {
        let target = self.annotation_target.take()?;
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let annotation = Annotation {
            path: target.path,
            line: target.line,
            text: text.to_owned(),
        };
        self.annotations
            .retain(|existing| existing.line != annotation.line);
        self.annotations.push(annotation.clone());
        self.annotations.sort_by_key(|annotation| annotation.line);
        Some(annotation)
    }

    /// 删除一条已附着的批注。
    pub fn remove_annotation(&mut self, line: u32) -> bool {
        let before = self.annotations.len();
        self.annotations
            .retain(|annotation| annotation.line != line);
        self.annotations.len() != before
    }

    /// 该页签是否需要渲染空态；返回 `None` 表示可直接渲染文件与行列表。
    pub fn empty_state(&self) -> Option<RightPanelEmpty> {
        match &self.load {
            DiffLoadState::Idle => Some(RightPanelEmpty {
                title: copy::DIFF_IDLE_TITLE.to_owned(),
                description: copy::DIFF_IDLE_DESC.to_owned(),
                is_error: false,
                remediation: Some(copy::DIFF_IDLE_HINT.to_owned()),
            }),
            DiffLoadState::Loading => Some(RightPanelEmpty {
                title: copy::DIFF_LOADING_TITLE.to_owned(),
                description: copy::DIFF_LOADING_DESC.to_owned(),
                is_error: false,
                remediation: None,
            }),
            DiffLoadState::Failed {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: copy::DIFF_FAILED_TITLE.to_owned(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            }),
            DiffLoadState::Unavailable {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: copy::DIFF_UNAVAILABLE_TITLE.to_owned(),
                description: summary.clone(),
                is_error: false,
                remediation: Some(remediation.clone()),
            }),
            DiffLoadState::Ready => {
                if self.files.is_empty() {
                    Some(RightPanelEmpty {
                        title: copy::DIFF_EMPTY_TITLE.to_owned(),
                        description: copy::DIFF_EMPTY_DESC.to_owned(),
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
