//! 只读探索聚合卡（`Read` / `Search` / `Glob`）。

use crate::timeline::cards::ACTIVITY_PREVIEW_LIMIT;
use crate::timeline::model::{RowId, TimelineRow, TimelineRowKind, ToolKind};
use crate::timeline::text;

/// 只读探索聚合卡。
#[derive(Clone, Debug, Default)]
pub struct ReadGroupCard {
    /// 命中的相对路径（已剥离工作区前缀）。
    pub paths: Vec<String>,
    /// 命中行数合计。
    pub hits: usize,
    /// 耗时（毫秒）。
    pub duration_ms: u64,
    /// 是否展开全部动作。
    pub expanded: bool,
}

impl ReadGroupCard {
    /// 构造只读聚合卡。
    pub fn new(paths: Vec<String>, hits: usize, duration_ms: u64) -> Self {
        Self {
            paths,
            hits,
            duration_ms,
            expanded: false,
        }
    }

    /// 折叠态摘要。
    pub fn summary(&self) -> String {
        let preview = self.preview_paths();
        text::read_group_summary(self.paths.len(), preview, self.duration_ms)
    }

    /// 折叠态预览路径（最多 [`ACTIVITY_PREVIEW_LIMIT`] 条）。
    pub fn preview_paths(&self) -> &[String] {
        let end = self.paths.len().min(ACTIVITY_PREVIEW_LIMIT);
        self.paths.get(..end).unwrap_or(&[])
    }

    /// 折叠态被隐藏的动作条数。
    pub fn hidden_count(&self) -> usize {
        self.paths.len().saturating_sub(ACTIVITY_PREVIEW_LIMIT)
    }

    /// 当前可见行数（折叠 4 条 / 展开全部）。
    pub fn visible_rows(&self) -> usize {
        if self.expanded {
            self.paths.len()
        } else {
            self.paths.len().min(ACTIVITY_PREVIEW_LIMIT)
        }
    }

    /// 超限提示文案（`None` 表示无需提示）。
    pub fn more_label(&self) -> Option<String> {
        (!self.expanded && self.hidden_count() > 0)
            .then(|| text::activity_more_label(self.hidden_count()))
    }

    /// 切换展开/收起。
    pub fn toggle(&mut self) {
        self.expanded = !self.expanded;
    }

    /// 转为对话流行（正文行数 = 当前可见动作条数）。
    pub fn row(&self, id: RowId) -> TimelineRow {
        TimelineRow::new(
            id,
            TimelineRowKind::ToolCard,
            self.summary(),
            self.visible_rows(),
        )
        .expanded(self.expanded)
    }

    /// Oryn 工具卡类别。
    pub fn kind() -> ToolKind {
        ToolKind::ReadGroup
    }
}
