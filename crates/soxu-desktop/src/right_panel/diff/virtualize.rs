//! 万行级 Diff 的分级虚拟化与分块折叠纯函数。
//!
//! 视图只把可视窗口切片交给 `uniform_list` 渲染；折叠块（hunk）状态以头行下标集合表达，
//! 隐藏行在展开列表与 Split 配对前统一过滤，保证万行补丁滚动帧只构建可见切片。

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
#[cfg(test)]
use std::ops::Range;
use std::rc::Rc;

use super::parse::{DiffLine, DiffLineKind};

/// 视口切片上下额外保留的缓冲行（滚轮快速滚动时避免露出空白）。
#[cfg(test)]
pub const VIRTUAL_SLICE_BUFFER_ROWS: usize = 4;

/// 纯函数：按滚动偏移与视口高度计算应当渲染的行区间（含前后缓冲）。
///
/// 生产路径由 `uniform_list` 原生按视口裁剪，仅保留为虚拟化切片口径的回归参照。
#[cfg(test)]
pub fn viewport_row_slice(
    total_rows: usize,
    scroll_top_px: f32,
    viewport_height_px: f32,
    row_height_px: f32,
) -> Range<usize> {
    if total_rows == 0 || viewport_height_px <= 0.0 || row_height_px <= 0.0 {
        return 0..0;
    }
    let buffer_px = VIRTUAL_SLICE_BUFFER_ROWS as f32 * row_height_px;
    let first_row = ((scroll_top_px - buffer_px).max(0.0) / row_height_px).floor();
    let visible_rows = (viewport_height_px / row_height_px).ceil() + 1.0;
    let start = (first_row.max(0.0) as usize).min(total_rows);
    let span = visible_rows as usize + VIRTUAL_SLICE_BUFFER_ROWS * 2;
    let end = start.saturating_add(span).min(total_rows);
    start..end
}

/// 区段头与区段结束下标（`[start, end)`）；`start` 为 `@@` 行下标。
pub fn hunk_ranges(lines: &[DiffLine]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if lines[index].kind == DiffLineKind::Hunk {
            let start = index;
            index += 1;
            while index < lines.len() && lines[index].kind != DiffLineKind::Hunk {
                index += 1;
            }
            ranges.push((start, index));
        } else {
            index += 1;
        }
    }
    ranges
}

/// 指定行所属的区段范围（未落在任何区段内返回 `None`）。
pub fn hunk_for_line(ranges: &[(usize, usize)], line_index: usize) -> Option<(usize, usize)> {
    let position = ranges.partition_point(|&(start, _)| start <= line_index);
    let range = ranges.get(position.checked_sub(1)?).copied()?;
    (line_index < range.1).then_some(range)
}

/// 计算每行是否因所属区段被折叠而隐藏；区段头始终可见。
pub fn hidden_line_flags(
    lines: &[DiffLine],
    ranges: &[(usize, usize)],
    folded: &BTreeSet<usize>,
) -> Vec<bool> {
    let mut hidden = vec![false; lines.len()];
    for &(start, end) in ranges {
        if !folded.contains(&start) {
            continue;
        }
        for flag in hidden.iter_mut().take(end).skip(start + 1) {
            *flag = true;
        }
    }
    hidden
}

/// 折叠区段集合：以区段头行下标为键，支持跨视图共享（Rc）与 O(log n) 查询。
///
/// `version` 在每次折叠/展开/清空时递增，供补丁布局缓存做 O(1) 脏比对，
/// 避免滚动帧反复克隆折叠集重算全部可见行。
#[derive(Clone, Default, Debug)]
pub struct FoldedHunks {
    folded: Rc<RefCell<BTreeSet<usize>>>,
    version: Rc<Cell<u64>>,
}

impl PartialEq for FoldedHunks {
    fn eq(&self, other: &Self) -> bool {
        *self.folded.borrow() == *other.folded.borrow()
    }
}

impl Eq for FoldedHunks {}

impl FoldedHunks {
    /// 空折叠集合。
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前是否折叠了给定区段头。
    pub fn contains(&self, header_line_index: usize) -> bool {
        self.folded.borrow().contains(&header_line_index)
    }

    /// 折叠状态版本号；任何变更都会递增。
    pub fn version(&self) -> u64 {
        self.version.get()
    }

    /// 切换折叠状态，返回切换后的状态（`true` = 已折叠）。
    pub fn toggle(&self, header_line_index: usize) -> bool {
        let mut folded = self.folded.borrow_mut();
        let now_folded = if folded.contains(&header_line_index) {
            folded.remove(&header_line_index);
            false
        } else {
            folded.insert(header_line_index);
            true
        };
        drop(folded);
        self.version.set(self.version.get().wrapping_add(1));
        now_folded
    }

    /// 清空全部折叠（切换文件/基准/工作区时调用）。
    pub fn clear(&self) {
        let mut folded = self.folded.borrow_mut();
        if !folded.is_empty() {
            folded.clear();
            drop(folded);
            self.version.set(self.version.get().wrapping_add(1));
        }
    }

    /// 当前折叠集合的快照（仅在布局缓存失效重算时调用，避免每帧克隆）。
    pub fn snapshot(&self) -> BTreeSet<usize> {
        self.folded.borrow().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::right_panel::diff::parse::parse_unified_diff;

    #[test]
    fn viewport_slice_stays_small_for_ten_thousand_rows() {
        let slice = viewport_row_slice(10_000, 18.0 * 5_000.0, 720.0, 18.0);
        assert!(slice.start <= 5_000 && slice.end > 5_000);
        assert!(
            slice.len() <= 80,
            "万行补丁滚到中段时只应渲染可视窗口与缓冲行：{slice:?}"
        );
        assert_eq!(viewport_row_slice(0, 0.0, 720.0, 18.0), 0..0);
        assert_eq!(viewport_row_slice(10, 0.0, 0.0, 18.0), 0..0);
        assert_eq!(viewport_row_slice(10, 0.0, 100.0, 0.0), 0..0);
    }

    #[test]
    fn hunk_ranges_and_fold_hide_lines_below_header() {
        let patch = "@@ -1,2 +1,2 @@\n a\n b\n@@ -10,1 +10,1 @@\n-old\n+new";
        let lines = parse_unified_diff(patch).lines;
        let ranges = hunk_ranges(&lines);
        assert_eq!(ranges, vec![(0, 3), (3, 6)]);
        assert_eq!(hunk_for_line(&ranges, 0), Some((0, 3)));
        assert_eq!(hunk_for_line(&ranges, 3), Some((3, 6)));
        assert_eq!(hunk_for_line(&ranges, 6), None);

        let folded = FoldedHunks::new();
        assert!(folded.toggle(0));
        assert!(folded.contains(0));
        let hidden = hidden_line_flags(&lines, &ranges, &folded.snapshot());
        assert_eq!(
            hidden,
            vec![false, true, true, false, false, false],
            "折叠只隐藏区段体内行，区段头与其它区段保持可见"
        );
        assert!(!folded.toggle(0), "再次切换展开");
        assert!(!folded.contains(0));
    }
}
