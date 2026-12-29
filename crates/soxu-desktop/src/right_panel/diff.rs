//! `Diff` 页签：解析、配对、模型状态与渲染（`pages/01` §4 + §8.3）。

mod annotation_bar;
pub mod annotations;
pub(crate) mod horizontal;
pub(crate) mod menu;
pub mod model;
pub mod parse;
mod patch_cache;
mod patch_view;
pub mod rows;
pub mod split;
pub mod state;
mod state_extra;
mod status_line;
pub mod view;
pub mod virtualize;

pub use annotations::{Annotation, AnnotationKey, AnnotationTarget};
pub use model::{
    CheckpointCandidate, CheckpointCompareState, CheckpointListState, DiffBase, DiffFile,
    DiffLoadState, DiffState, DiffViewMode,
};
pub use parse::{
    DiffLine, DiffLineKind, DiffListToken, DiffReviewToken, DiffSide, GUTTER_DIGITS,
    MAX_DIFF_LINES, ParsedDiff, PatchState, format_gutter, gutter_side_width_px, parse_hunk_header,
    parse_unified_diff, skip_reason_copy,
};
pub use split::{SplitRow, split_rows};

/// Diff 单行渲染高度（`13px` 代码字号 + 上下留白，保证虚拟列表等高）。
pub const DIFF_ROW_HEIGHT_PX: f32 = 18.0;

/// 变更文件清单区最大高度（超出由内部滚动承担）。
pub const DIFF_LIST_MAX_HEIGHT_PX: f32 = 240.0;
