//! `DiffState` 的纯内存规则：选择、过滤、令牌校验、检查点与批注。

use crate::i18n::right_panel_text as copy;
use crate::right_panel::diff::model::{
    CheckpointCandidate, CheckpointCompareState, CheckpointListState, DiffBase, DiffFile,
    DiffLoadState, DiffViewMode,
};
use crate::right_panel::diff::parse::{DiffListToken, DiffReviewToken, ParsedDiff, PatchState};
use crate::right_panel::widgets::RightPanelEmpty;

impl crate::right_panel::diff::model::DiffState {
    /// 按当前宽度收敛后的视图形态。
    pub fn effective_mode(&self, panel_width: f32) -> DiffViewMode {
        self.mode.effective(panel_width)
    }

    /// 重置纯呈现交互状态（折叠块、横向滚动偏移、行级菜单）。
    fn reset_view_interaction(&self) {
        self.folded_hunks.clear();
        self.h_scroll.reset();
        self.menu.invalidate();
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
        self.cancel_annotation();
        self.reset_view_interaction();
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
            self.reset_view_interaction();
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
            self.select_base(candidate.clone());
        }
    }

    /// 设置基准并清空下拉展开态（壳层随后重新取数）。
    pub fn select_base(&mut self, base: DiffBase) {
        self.base_menu_open = false;
        self.cancel_annotation();
        self.reset_view_interaction();
        self.base = base;
        self.list_token = None;
        self.review_token = None;
        self.parsed = ParsedDiff::default();
        self.patch = PatchState::Idle;
        self.compare = CheckpointCompareState::default();
        self.compare_request = None;
    }

    /// 检查点清单、固定对比与检查点基准只在原工作区会话内有效。
    pub(crate) fn reset_checkpoints(&mut self) {
        self.checkpoints.clear();
        self.checkpoint_load = CheckpointListState::Idle;
        self.checkpoint_token = None;
        self.checkpoint_scope = None;
        self.compare = CheckpointCompareState::default();
        self.compare_request = None;
        if matches!(self.base, DiffBase::Checkpoint(_)) {
            self.select_base(DiffBase::Uncommitted);
            self.load = DiffLoadState::Idle;
            self.files.clear();
            self.selected = None;
            self.notice = None;
            self.notice_source = None;
            self.pending_reveal = None;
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
            self.cancel_annotation();
            self.selected = None;
            self.parsed = ParsedDiff::default();
            self.menu.invalidate();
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

    /// 回填选中文件的补丁文本并解析（极端 50,000 行上限在此生效）。
    pub fn set_patch(&mut self, patch: &str) {
        self.cancel_annotation();
        self.reset_view_interaction();
        self.parsed = crate::right_panel::diff::parse::parse_unified_diff(patch);
        self.patch = PatchState::Ready;
        self.load = DiffLoadState::Ready;
    }

    /// 置为失败态（错误摘要已脱敏，由调用方保证不含个人路径）。
    pub fn fail(&mut self, message: impl Into<String>) {
        self.cancel_annotation();
        self.reset_view_interaction();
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
    /// 保留普通基准、视图模式与过滤词，检查点基准随工作区失效。
    pub fn reset_for_workspace(&mut self) {
        self.reset_view_interaction();
        self.load = DiffLoadState::Idle;
        self.files.clear();
        self.selected = None;
        self.parsed = ParsedDiff::default();
        self.patch = PatchState::Idle;
        self.list_token = None;
        self.review_token = None;
        self.notice = None;
        self.notice_source = None;
        self.pending_reveal = None;
        self.reset_checkpoints();
        self.annotations.clear();
        self.annotation_target = None;
        self.base_menu_open = false;
    }

    /// 登记一次新的列表请求：进入加载态，并作废此前的列表/补丁请求。
    pub fn begin_list(&mut self, token: Option<DiffListToken>) {
        self.cancel_annotation();
        self.menu.invalidate();
        self.load = DiffLoadState::Loading;
        self.list_token = token;
        self.review_token = None;
        self.notice = None;
        self.notice_source = None;
    }

    /// 应用列表结果；`request_id` 或基准不是当前请求时判为陈旧并丢弃（返回 `false`）。
    pub fn apply_list(
        &mut self,
        token: &DiffListToken,
        files: Vec<DiffFile>,
        notice: Option<RightPanelEmpty>,
    ) -> bool {
        let notice = notice.map(|notice| (notice, None));
        self.apply_list_inner(token, files, notice)
    }

    /// 应用带显式 UI 结构化来源的列表结果与提示。
    pub(crate) fn apply_list_localized(
        &mut self,
        token: &DiffListToken,
        files: Vec<DiffFile>,
        notice: Option<crate::right_panel::widgets::LocalizedNoticeText>,
    ) -> bool {
        let notice = notice.map(|source| {
            let text = source.render_empty();
            (text, Some(source))
        });
        self.apply_list_inner(token, files, notice)
    }

    fn apply_list_inner(
        &mut self,
        token: &DiffListToken,
        files: Vec<DiffFile>,
        notice: Option<(
            RightPanelEmpty,
            Option<crate::right_panel::widgets::LocalizedNoticeText>,
        )>,
    ) -> bool {
        if !self.list_request_is_current(&token.base, Some(&token.request_id)) {
            return false;
        }
        self.list_token = None;
        self.load = DiffLoadState::Ready;
        self.menu.invalidate();
        let (notice, notice_source) =
            notice.map_or((None, None), |(text, source)| (Some(text), source));
        self.notice = notice;
        self.notice_source = notice_source;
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

    /// 成功和失败共用精确令牌；None 仅对应尚未拿到请求 ID 的同步失败。
    pub(crate) fn list_request_is_current(
        &self,
        base: &DiffBase,
        request_id: Option<&str>,
    ) -> bool {
        &self.base == base
            && self.load == DiffLoadState::Loading
            && match (&self.list_token, request_id) {
                (Some(token), Some(id)) => &token.base == base && token.request_id == id,
                (None, None) => true,
                _ => false,
            }
    }

    /// 应用列表失败；只在基准及在途请求标识完全匹配时生效。
    pub fn fail_list(
        &mut self,
        base: &DiffBase,
        request_id: Option<&str>,
        load: DiffLoadState,
    ) -> bool {
        if !self.list_request_is_current(base, request_id) {
            return false;
        }
        self.reset_view_interaction();
        self.load = load;
        self.files.clear();
        self.selected = None;
        self.parsed = ParsedDiff::default();
        self.patch = PatchState::Idle;
        self.list_token = None;
        self.review_token = None;
        self.notice = None;
        self.notice_source = None;
        true
    }

    /// 登记一次单文件审阅请求。
    pub fn begin_review(&mut self, token: DiffReviewToken) {
        self.cancel_annotation();
        self.reset_view_interaction();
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
        self.reset_view_interaction();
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
        self.reset_view_interaction();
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
        self.reset_view_interaction();
        self.patch = state;
        self.parsed = ParsedDiff::default();
        true
    }
}
