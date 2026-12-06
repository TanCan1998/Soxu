//! 内联 Diff 预览的截断状态（400 行上限）。

use crate::timeline::cards::DIFF_PREVIEW_MAX_LINES;
use crate::timeline::text;

/// 内联 Diff 预览的截断状态。
///
/// 构建一次后只做 `toggle`，不重新解析差异（03 §2 第 2 行末句）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffPreview {
    /// 差异总行数。
    pub total_lines: usize,
    /// 是否已展开到全部行。
    pub expanded: bool,
}

impl DiffPreview {
    /// 由差异总行数构建（默认折叠到 400 行上限）。
    pub fn new(total_lines: usize) -> Self {
        Self {
            total_lines,
            expanded: false,
        }
    }

    /// 当前实际渲染的行数。
    pub fn visible_lines(&self) -> usize {
        if self.expanded || self.total_lines <= DIFF_PREVIEW_MAX_LINES {
            self.total_lines
        } else {
            DIFF_PREVIEW_MAX_LINES
        }
    }

    /// 被折叠隐藏的行数（折叠态下实际不渲染的行）。
    pub fn hidden_lines(&self) -> usize {
        self.total_lines - self.visible_lines()
    }

    /// 收起后将隐藏的行数（展开态下用于「隐藏剩余 N 行」提示）。
    pub fn collapsible_lines(&self) -> usize {
        self.total_lines.saturating_sub(DIFF_PREVIEW_MAX_LINES)
    }

    /// 是否存在可展开的隐藏行。
    pub fn can_expand(&self) -> bool {
        self.hidden_lines() > 0 && !self.expanded
    }

    /// 是否存在可收起的隐藏行。
    pub fn can_collapse(&self) -> bool {
        self.expanded && self.total_lines > DIFF_PREVIEW_MAX_LINES
    }

    /// 切换展开/收起；无隐藏行时状态不变。
    pub fn toggle(&mut self) {
        if self.can_expand() {
            self.expanded = true;
        } else if self.can_collapse() {
            self.expanded = false;
        }
    }

    /// 折叠态/展开态提示文案（`None` 表示无需提示）。
    ///
    /// 折叠态提示「还能展开多少行」，展开态提示「收起后会隐藏多少行」——
    /// 后者必须用 [`DiffPreview::collapsible_lines`]，因为展开后 `hidden_lines()` 为 0。
    pub fn toggle_label(&self) -> Option<String> {
        if self.can_expand() {
            Some(text::diff_expand_label(self.hidden_lines()))
        } else if self.can_collapse() {
            Some(text::diff_collapse_label(self.collapsible_lines()))
        } else {
            None
        }
    }

    /// 渲染容器所需高度上限（03 §6：最大高度 400px，行号槽 52px）。
    pub fn max_height_px(&self) -> f32 {
        crate::tokens::sizing::ACTIVITY_DIFF_MAX_HEIGHT_PX
    }
}
