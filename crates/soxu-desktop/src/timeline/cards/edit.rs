//! 文件编辑与新建卡（`Edit` / `Write` / `Patch`）。

use std::rc::Rc;

use crate::timeline::cards::diff::DiffPreview;
use crate::timeline::model::{RowId, TimelineRow, TimelineRowKind, ToolKind};
use crate::timeline::text;

/// 文件编辑卡。
#[derive(Clone, Debug)]
pub struct EditCard {
    /// 目标路径（已剥离工作区前缀）。
    pub path: String,
    /// 新增行数。
    pub additions: u32,
    /// 删除行数。
    pub deletions: u32,
    /// 展开态 Diff 快照缓存：只在首次展开/构建时解析一次。
    preview: Option<Rc<DiffPreview>>,
}

impl EditCard {
    /// 构造编辑卡（尚未构建 Diff 快照）。
    pub fn new(path: impl Into<String>, additions: u32, deletions: u32) -> Self {
        Self {
            path: path.into(),
            additions,
            deletions,
            preview: None,
        }
    }

    /// 折叠态摘要：`修改 crates/soxu-magpie/src/lib.rs (+24 -5)`。
    pub fn summary(&self) -> String {
        text::file_edit_summary(&self.path, self.additions, self.deletions)
    }

    /// 取（必要时构建）Diff 快照；重复调用返回同一 `Rc`，**不重复解析**。
    pub fn diff_preview(&mut self, total_lines: usize) -> Rc<DiffPreview> {
        let total = total_lines.max(self.additions as usize + self.deletions as usize);
        self.preview
            .get_or_insert_with(|| Rc::new(DiffPreview::new(total)))
            .clone()
    }

    /// 是否已构建过快照（供渲染层断言「未在逐帧路径重建」）。
    pub fn is_prepared(&self) -> bool {
        self.preview.is_some()
    }

    /// 转为对话流行（行标题即折叠态摘要，正文行数 = +/- 合计）。
    pub fn row(&self, id: RowId) -> TimelineRow {
        TimelineRow::new(
            id,
            TimelineRowKind::ToolCard,
            self.summary(),
            (self.additions + self.deletions) as usize,
        )
    }

    /// Oryn 工具卡类别。
    pub fn kind() -> ToolKind {
        ToolKind::FileEdit
    }
}
