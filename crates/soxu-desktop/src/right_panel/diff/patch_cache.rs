//! 补丁布局缓存：仅在补丁文本、折叠版本、视图模式或排版字号变化时重算可见行与内容宽度。
//!
//! 滚动、拖动横向滚动条与折叠状态未变化的帧只做 O(1) 视口切片（复用 `Rc` 可见行表），
//! 不再每帧扫描 50,000 行补丁；`FoldedHunks::version` 让折叠脏比对保持 O(1)。

use std::cell::RefCell;
use std::rc::Rc;

use super::horizontal::max_line_width_px;
use super::parse::{DiffLine, GUTTER_DIGITS, gutter_digits_for_lines};
use super::split::{SplitRow, split_rows};
use super::virtualize::{FoldedHunks, hidden_line_flags, hunk_ranges};

/// 可见补丁行：统一行下标，或 Split 配对后的整行/双栏行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PatchRow {
    /// 统一列表中的原始行下标。
    Unified(usize),
    /// Split 配对行或跨栏区段头。
    Split(SplitRow),
}

/// 渲染一帧所需的布局产物（`Rc` 共享，克隆仅复制指针）。
#[derive(Clone)]
pub(super) struct PatchFrame {
    /// 区段范围表（`@@` 行下标与结束下标）。
    pub(super) hunk_ranges: Rc<Vec<(usize, usize)>>,
    /// 当前折叠与视图模式下的可见行。
    pub(super) visible_rows: Rc<Vec<PatchRow>>,
    /// 可见行最大代码宽度（px）。
    pub(super) content_width: f32,
    /// 行号槽最大位数。
    pub(super) gutter_digits: usize,
}

impl PatchFrame {
    fn empty() -> Self {
        Self {
            hunk_ranges: Rc::new(Vec::new()),
            visible_rows: Rc::new(Vec::new()),
            content_width: 0.0,
            gutter_digits: GUTTER_DIGITS,
        }
    }
}

struct CachedLines {
    lines: Rc<Vec<DiffLine>>,
    hunk_ranges: Rc<Vec<(usize, usize)>>,
    gutter_digits: usize,
    split_rows: Option<Rc<Vec<SplitRow>>>,
}

#[derive(Clone, Copy, PartialEq)]
struct LayoutKey {
    split: bool,
    folded_version: u64,
    code_size_bits: u32,
    tab_width: usize,
}

struct CachedLayout {
    key: LayoutKey,
    visible_rows: Rc<Vec<PatchRow>>,
    content_width: f32,
}

#[derive(Default)]
struct CacheInner {
    lines: Option<CachedLines>,
    layout: Option<CachedLayout>,
}

/// 补丁布局缓存；持久化在 `DiffState` 中，克隆时重置（缓存不跨克隆共享）。
#[derive(Default)]
pub(crate) struct PatchLayoutCache {
    inner: RefCell<CacheInner>,
}

impl std::fmt::Debug for PatchLayoutCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PatchLayoutCache")
    }
}

impl Clone for PatchLayoutCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for PatchLayoutCache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for PatchLayoutCache {}

impl PatchLayoutCache {
    /// 取得当前帧布局产物；仅当补丁文本、折叠版本、模式或字号变化时重算。
    pub(super) fn frame(
        &self,
        lines: &Rc<Vec<DiffLine>>,
        split: bool,
        folded: &FoldedHunks,
        code_size_px: f32,
        tab_width: usize,
    ) -> PatchFrame {
        let tab_width = tab_width.max(1);
        let key = LayoutKey {
            split,
            folded_version: folded.version(),
            code_size_bits: code_size_px.to_bits(),
            tab_width,
        };
        let mut inner = self.inner.borrow_mut();
        let lines_changed = inner
            .lines
            .as_ref()
            .is_none_or(|cached| !Rc::ptr_eq(&cached.lines, lines));
        if lines_changed {
            inner.lines = Some(CachedLines {
                lines: lines.clone(),
                hunk_ranges: Rc::new(hunk_ranges(lines)),
                gutter_digits: gutter_digits_for_lines(lines),
                split_rows: None,
            });
            inner.layout = None;
        }
        if split
            && inner
                .lines
                .as_ref()
                .is_some_and(|cached| cached.split_rows.is_none())
        {
            let rows = Rc::new(split_rows(lines));
            if let Some(cached) = inner.lines.as_mut() {
                cached.split_rows = Some(rows);
            }
        }
        let needs_layout = inner.layout.as_ref().is_none_or(|layout| layout.key != key);
        if needs_layout && let Some(cached_lines) = inner.lines.as_ref() {
            let snapshot = folded.snapshot();
            let hidden = hidden_line_flags(lines, &cached_lines.hunk_ranges, &snapshot);
            let visible_rows = Rc::new(build_visible_rows(
                lines,
                &hidden,
                split,
                cached_lines.split_rows.as_deref().map(Vec::as_slice),
            ));
            let visible_flags: Vec<bool> = hidden.iter().map(|flag| !flag).collect();
            let content_width = max_line_width_px(lines, &visible_flags, code_size_px, tab_width);
            inner.layout = Some(CachedLayout {
                key,
                visible_rows,
                content_width,
            });
        }
        match (inner.lines.as_ref(), inner.layout.as_ref()) {
            (Some(cached_lines), Some(layout)) => PatchFrame {
                hunk_ranges: cached_lines.hunk_ranges.clone(),
                visible_rows: layout.visible_rows.clone(),
                content_width: layout.content_width,
                gutter_digits: cached_lines.gutter_digits,
            },
            _ => PatchFrame::empty(),
        }
    }
}

fn build_visible_rows(
    lines: &[DiffLine],
    hidden: &[bool],
    split: bool,
    cached_split: Option<&[SplitRow]>,
) -> Vec<PatchRow> {
    if split {
        return cached_split
            .unwrap_or(&[])
            .iter()
            .filter_map(|row| match *row {
                SplitRow::Span(index) => Some(PatchRow::Split(SplitRow::Span(index))),
                SplitRow::Pair { left, right } => {
                    let visible = left.is_some_and(|index| !hidden[index])
                        || right.is_some_and(|index| !hidden[index]);
                    visible.then_some(PatchRow::Split(SplitRow::Pair { left, right }))
                }
            })
            .collect();
    }
    (0..lines.len())
        .filter(|index| !hidden[*index])
        .map(PatchRow::Unified)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::right_panel::diff::parse::parse_unified_diff;

    #[test]
    fn cache_reuses_visible_rows_until_fold_or_mode_or_font_changes() {
        let cache = PatchLayoutCache::default();
        let parsed = parse_unified_diff("@@ -1,2 +1,2 @@\n a\n b\n@@ -10,1 +10,1 @@\n-old\n+new");
        let lines = Rc::new(parsed.lines.to_vec());
        let folded = FoldedHunks::new();
        let first = cache.frame(&lines, false, &folded, 13.0, 4);
        let same = cache.frame(&lines, false, &folded, 13.0, 4);
        assert!(Rc::ptr_eq(&first.visible_rows, &same.visible_rows));
        assert!(Rc::ptr_eq(&first.hunk_ranges, &same.hunk_ranges));
        assert_eq!(first.visible_rows.len(), 6);
        assert_eq!(same.gutter_digits, GUTTER_DIGITS);

        folded.toggle(0);
        let folded_frame = cache.frame(&lines, false, &folded, 13.0, 4);
        assert!(!Rc::ptr_eq(&first.visible_rows, &folded_frame.visible_rows));
        assert_eq!(folded_frame.visible_rows.len(), 4);

        let split_frame = cache.frame(&lines, true, &folded, 13.0, 4);
        assert_eq!(split_frame.visible_rows.len(), 3);
        let second_split = cache.frame(&lines, true, &folded, 13.0, 4);
        assert!(Rc::ptr_eq(
            &split_frame.visible_rows,
            &second_split.visible_rows
        ));

        let bigger = cache.frame(&lines, false, &folded, 17.0, 4);
        assert!(bigger.content_width >= folded_frame.content_width);
    }
}
