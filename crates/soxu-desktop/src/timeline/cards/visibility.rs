//! 「本轮变更文件列表」的可见性收敛（折叠 3 个 / 展开上限 12 个）。

use crate::timeline::cards::{CHANGED_FILES_EXPANDED_LIMIT, CHANGED_FILES_PREVIEW_LIMIT};
use crate::timeline::text;

/// 「本轮变更文件列表」的可见性收敛（折叠 3 个 / 展开上限 12 个）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangedFilesVisibility {
    /// 文件总数。
    pub total: usize,
    /// 是否展开。
    pub expanded: bool,
}

impl ChangedFilesVisibility {
    /// 由文件总数构建。
    pub fn new(total: usize) -> Self {
        Self {
            total,
            expanded: false,
        }
    }

    /// 当前可见条数。
    pub fn visible(&self) -> usize {
        if self.expanded {
            self.total.min(CHANGED_FILES_EXPANDED_LIMIT)
        } else {
            self.total.min(CHANGED_FILES_PREVIEW_LIMIT)
        }
    }

    /// 展开后仍被隐藏的条数（超过 12 个时的剩余）。
    pub fn hidden_after_expand(&self) -> usize {
        self.total.saturating_sub(CHANGED_FILES_EXPANDED_LIMIT)
    }

    /// 是否需要「在右侧 Diff 栏查看全部 N 个文件」降级入口。
    pub fn needs_footer(&self) -> bool {
        self.total
            > if self.expanded {
                CHANGED_FILES_EXPANDED_LIMIT
            } else {
                CHANGED_FILES_PREVIEW_LIMIT
            }
    }

    /// 降级入口文案。
    pub fn footer_label(&self) -> Option<String> {
        self.needs_footer()
            .then(|| text::changed_files_more_label(self.total))
    }

    /// 切换展开/收起。
    pub fn toggle(&mut self) {
        self.expanded = !self.expanded;
    }
}
