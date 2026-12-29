//! 万行级 Diff 虚拟化切片、折叠块可见行与共享横向滚动回归。

use crate::right_panel::RightPanelState;
use crate::right_panel::diff::parse::parse_unified_diff;
use crate::right_panel::diff::virtualize::{
    FoldedHunks, hidden_line_flags, hunk_for_line, hunk_ranges, viewport_row_slice,
};
use crate::right_panel::diff::{DiffState, DiffViewMode};
use soxu_protocol::GitPathChange;
use soxu_ui::scrollbar::HorizontalScrollable;

fn patch_with_hunks(count: usize) -> String {
    let mut body = String::from("@@ -1,2 +1,2 @@\n a\n b\n");
    for index in 0..count {
        body.push_str(&format!(
            "@@ -{} +{} @@\n-old{index}\n+new{index}\n",
            index + 10,
            index + 10
        ));
    }
    body
}

#[test]
fn viewport_slice_renders_only_visible_window_of_ten_thousand_lines() {
    let slice = viewport_row_slice(10_000, 18.0 * 8_000.0, 720.0, 18.0);
    assert!(slice.start <= 8_000 && slice.end > 8_000);
    assert!(
        slice.len() <= 80,
        "视口切片必须限制在可视窗口 + 缓冲行：{slice:?}"
    );
    assert_eq!(slice.end - slice.start, slice.len());
}

#[test]
fn folded_hunk_hides_body_lines_and_maps_hunks() {
    let lines = parse_unified_diff(&patch_with_hunks(3)).lines;
    let ranges = hunk_ranges(&lines);
    assert_eq!(ranges.len(), 4);
    assert_eq!(hunk_for_line(&ranges, 0), Some((0, 3)));
    let second = ranges[1];
    assert_eq!(hunk_for_line(&ranges, second.0), Some(second));

    let folded = FoldedHunks::new();
    folded.toggle(second.0);
    let hidden = hidden_line_flags(&lines, &ranges, &folded.snapshot());
    assert!(!hidden[0], "区段头保持可见");
    assert!(hidden[second.0 + 1] && hidden[second.0 + 2], "区段体被折叠");
    assert!(!hidden[ranges[2].0]);
}

#[test]
fn diff_state_resets_fold_and_scroll_when_switching_file_or_patch() {
    let mut state = RightPanelState::placeholder();
    state.diff.set_files(vec![crate::right_panel::DiffFile::new(
        GitPathChange {
            kind: soxu_protocol::GitPathChangeKind::Modified,
            path: "src/lib.rs".to_owned(),
            previous_path: None,
        },
        3,
        1,
    )]);
    state.diff.set_patch(&patch_with_hunks(2));
    let lines = state.diff.parsed.lines.clone();
    let header = hunk_ranges(&lines)[1].0;
    assert!(state.diff.folded_hunks.toggle(header));
    state.diff.h_scroll.set_metrics(160.0, 400.0);
    state.diff.h_scroll.scroll_to_x(gpui::px(90.0));
    assert_eq!(state.diff.h_scroll.offset_px(), 90.0);

    state.diff.set_patch("@@ -1,1 +1,1 @@\n-a\n+b");
    assert!(!state.diff.folded_hunks.contains(header));
    assert_eq!(state.diff.h_scroll.offset_px(), 0.0);

    let mut mode = DiffState {
        mode: DiffViewMode::Split,
        ..DiffState::default()
    };
    mode.set_patch(&patch_with_hunks(1));
    assert_eq!(mode.effective_mode(720.0), DiffViewMode::Split);
}
