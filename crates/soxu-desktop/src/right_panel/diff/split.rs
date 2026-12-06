//! 真 Split 双栏配对：把归一化 Diff 行折成左右可对齐的行对。
//!
//! 规则（`pages/01` §8.3「Split 双栏」）：
//! - 区段头占满整行（`Span`）；
//! - 上下文行左右同源（两侧行号都指向同一行）；
//! - 连续的删除块与紧随其后的新增块按顺序**成对**对齐（第 k 条删除对齐第 k 条新增），
//!   行数不等时多出来的一侧补空位，保证行号列不跳动；
//! - 单独的删除块或新增块同样补空位，不做「挤到对侧」的伪造对齐。
//!
//! 本模块是纯函数：输入不可变行列表，输出下标对，渲染帧可安全调用。

use crate::right_panel::diff::parse::{DiffLine, DiffLineKind};

/// Split 视图的一行：占满整行的区段头，或左右成对的一行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitRow {
    /// 整行占满（区段头）。
    Span(usize),
    /// 左右成对：`None` 表示该侧为空位。
    Pair {
        /// 左侧（旧文件）行下标。
        left: Option<usize>,
        /// 右侧（新文件）行下标。
        right: Option<usize>,
    },
}

impl SplitRow {
    /// 该行两侧引用的行下标（渲染统一取值用）。
    pub fn indices(self) -> (Option<usize>, Option<usize>) {
        match self {
            Self::Span(index) => (None, Some(index)),
            Self::Pair { left, right } => (left, right),
        }
    }

    /// 是否整行占满。
    pub fn is_span(self) -> bool {
        matches!(self, Self::Span(_))
    }
}

/// 把行列表折成 Split 行对。
pub fn split_rows(lines: &[DiffLine]) -> Vec<SplitRow> {
    let mut rows = Vec::with_capacity(lines.len());
    let mut index = 0;
    while index < lines.len() {
        let line = &lines[index];
        match line.kind {
            DiffLineKind::Hunk => {
                rows.push(SplitRow::Span(index));
                index += 1;
            }
            DiffLineKind::Context => {
                rows.push(SplitRow::Pair {
                    left: Some(index),
                    right: Some(index),
                });
                index += 1;
            }
            DiffLineKind::Removal => {
                let removal_start = index;
                while index < lines.len() && lines[index].kind == DiffLineKind::Removal {
                    index += 1;
                }
                let removal_end = index;
                let addition_start = index;
                while index < lines.len() && lines[index].kind == DiffLineKind::Addition {
                    index += 1;
                }
                let addition_end = index;
                push_paired(
                    &mut rows,
                    removal_start,
                    removal_end,
                    addition_start,
                    addition_end,
                );
            }
            DiffLineKind::Addition => {
                let addition_start = index;
                while index < lines.len() && lines[index].kind == DiffLineKind::Addition {
                    index += 1;
                }
                push_paired(&mut rows, index, index, addition_start, index);
            }
        }
    }
    rows
}

/// 把一段删除与一段新增按顺序配对（不足的一侧补 `None`）。
fn push_paired(
    rows: &mut Vec<SplitRow>,
    removal_start: usize,
    removal_end: usize,
    addition_start: usize,
    addition_end: usize,
) {
    let removals = removal_end.saturating_sub(removal_start);
    let additions = addition_end.saturating_sub(addition_start);
    let len = removals.max(additions);
    for offset in 0..len {
        let left = (offset < removals).then_some(removal_start + offset);
        let right = (offset < additions).then_some(addition_start + offset);
        rows.push(SplitRow::Pair { left, right });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::right_panel::diff::parse::parse_unified_diff;

    fn rows_of(patch: &str) -> Vec<SplitRow> {
        let parsed = parse_unified_diff(patch);
        split_rows(&parsed.lines)
    }

    /// 上下文行左右同源、区段头整行占满。
    #[test]
    fn context_and_hunk_layout() {
        let rows = rows_of("@@ -1,2 +1,2 @@\n a\n b");
        assert_eq!(rows.len(), 3);
        assert!(rows[0].is_span());
        assert_eq!(
            rows[1],
            SplitRow::Pair {
                left: Some(1),
                right: Some(1)
            }
        );
    }

    /// 删除块与新增块按顺序成对：行数相等时一一对齐。
    #[test]
    fn equal_blocks_align_in_order() {
        let rows = rows_of("-a\n-b\n+x\n+y");
        assert_eq!(
            rows,
            vec![
                SplitRow::Pair {
                    left: Some(0),
                    right: Some(2)
                },
                SplitRow::Pair {
                    left: Some(1),
                    right: Some(3)
                },
            ]
        );
    }

    /// 行数不等时多出的一侧补空位，不挤占对侧行。
    #[test]
    fn uneven_blocks_pad_with_gaps() {
        let rows = rows_of("-a\n-b\n-c\n+x");
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0],
            SplitRow::Pair {
                left: Some(0),
                right: Some(3)
            }
        );
        assert_eq!(
            rows[2],
            SplitRow::Pair {
                left: Some(2),
                right: None
            }
        );

        let rows = rows_of("+x\n+a\n+b");
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0],
            SplitRow::Pair {
                left: None,
                right: Some(0)
            }
        );
    }

    /// 只有删除（文件整体删除）时右列全为空位。
    #[test]
    fn deletion_only_patch_has_empty_right_column() {
        let rows = rows_of("-a\n-b");
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| matches!(
            row,
            SplitRow::Pair {
                left: Some(_),
                right: None
            }
        )));
    }
}
