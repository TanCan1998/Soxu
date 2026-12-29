//! 归一化 Diff 解析回归：文件头剔除、行号推进、极端上限截断、万行解析与区段头容错。

use crate::right_panel::diff::parse::{
    DiffLine, DiffLineKind, GUTTER_DIGITS, MAX_DIFF_LINES, format_gutter, gutter_side_width_px,
    parse_hunk_header, parse_unified_diff,
};
use crate::tokens::sizing;

/// 归一化 Diff 样例：两处文件头 + 一个区段。
const SAMPLE: &str = "diff --git a/a.rs b/a.rs\n\
index 111..222 100644\n\
--- a/a.rs\n\
+++ b/a.rs\n\
@@ -10,3 +10,4 @@ fn main() {\n\
 let a = 1;\n\
-let b = 2;\n\
+let b = 3;\n\
+let c = 4;\n\
 }";

/// 文件头被剔除，`+`/`-`/上下文行分别归类，行文本去掉前缀标记。
#[test]
fn parses_normalized_diff_and_drops_file_headers() {
    let parsed = parse_unified_diff(SAMPLE);
    assert!(!parsed.truncated);
    assert_eq!(
        parsed.lines.len(),
        6,
        "区段头 + 1 上下文 + 1 删 + 2 增 + 1 上下文"
    );

    assert_eq!(parsed.lines[0].kind, DiffLineKind::Hunk);
    assert_eq!(parsed.lines[0].text, "@@ -10,3 +10,4 @@ fn main() {");

    assert_eq!(parsed.lines[1].kind, DiffLineKind::Context);
    assert_eq!(parsed.lines[1].text, "let a = 1;");
    assert_eq!(parsed.lines[2].kind, DiffLineKind::Removal);
    assert_eq!(parsed.lines[2].text, "let b = 2;");
    assert_eq!(parsed.lines[3].kind, DiffLineKind::Addition);
    assert_eq!(parsed.lines[3].text, "let b = 3;");
    assert_eq!(parsed.lines[5].text, "}");

    assert_eq!(parsed.additions(), 2);
    assert_eq!(parsed.deletions(), 1);
    assert_eq!(parsed.stat_label(), "+2 -1");
}

/// 双侧行号按区段头起点单调推进：删除行只占旧侧，新增行只占新侧。
#[test]
fn line_numbers_follow_hunk_cursors() {
    let parsed = parse_unified_diff(SAMPLE);
    // 上下文行同时消耗两侧行号。
    assert_eq!(parsed.lines[1].old_line, Some(10));
    assert_eq!(parsed.lines[1].new_line, Some(10));
    // 删除行占旧侧 11，不占新侧。
    assert_eq!(parsed.lines[2].old_line, Some(11));
    assert_eq!(parsed.lines[2].new_line, None);
    // 两条新增行占新侧 11、12。
    assert_eq!(parsed.lines[3].old_line, None);
    assert_eq!(parsed.lines[3].new_line, Some(11));
    assert_eq!(parsed.lines[4].new_line, Some(12));
    // 尾部上下文行回到两侧一致：旧 12 / 新 13。
    assert_eq!(parsed.lines[5].old_line, Some(12));
    assert_eq!(parsed.lines[5].new_line, Some(13));
}

/// 行号槽右对齐：定宽数字，空号位等宽空格。
#[test]
fn gutter_is_right_aligned_and_fixed_width() {
    assert_eq!(format_gutter(Some(7)), "   7");
    assert_eq!(format_gutter(Some(42)), "  42");
    assert_eq!(format_gutter(Some(1234)), "1234");
    assert_eq!(format_gutter(None), "    ");
    assert_eq!(format_gutter(Some(7)).chars().count(), GUTTER_DIGITS);
    assert_eq!(format_gutter(None).chars().count(), GUTTER_DIGITS);

    // DiffLine 便捷方法复用同一右对齐契约。
    let line = DiffLine {
        kind: DiffLineKind::Addition,
        old_line: None,
        new_line: Some(9),
        text: "x".to_string(),
    };
    assert_eq!(line.old_gutter(), "    ");
    assert_eq!(line.new_gutter(), "   9");
}

/// 万行级 Diff 不再被 400 行硬截断：10,000 行完整解析且逐行号推进。
#[test]
fn parses_ten_thousand_lines_without_truncation() {
    let body = (0..10_000)
        .map(|index| format!("+line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let parsed = parse_unified_diff(&body);
    assert_eq!(parsed.lines.len(), 10_000);
    assert!(!parsed.truncated);
    assert_eq!(parsed.additions(), 10_000);
    assert_eq!(
        parsed.lines.last().and_then(|line| line.new_line),
        Some(10_000)
    );
    assert!(parsed.truncation_notice().is_none());
}

/// 极端 50,000 行上限：超限只保留前上限行并置截断标记与提示。
#[test]
fn truncates_at_extreme_line_cap() {
    assert_eq!(MAX_DIFF_LINES, 50_000);
    let body = (0..MAX_DIFF_LINES + 120)
        .map(|index| format!("+line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let parsed = parse_unified_diff(&body);

    assert_eq!(parsed.lines.len(), MAX_DIFF_LINES);
    assert!(parsed.truncated);
    assert_eq!(parsed.additions(), 50_000);
    assert_eq!(
        parsed.truncation_notice().as_deref(),
        Some("差异过长，仅显示前 50000 行")
    );

    // 恰好上限行不触发截断。
    let exact = (0..MAX_DIFF_LINES)
        .map(|index| format!("+line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let parsed_exact = parse_unified_diff(&exact);
    assert_eq!(parsed_exact.lines.len(), MAX_DIFF_LINES);
    assert!(!parsed_exact.truncated);
    assert!(parsed_exact.truncation_notice().is_none());
}

/// 空文本 → 空态；只有文件头也视为空态。
#[test]
fn empty_and_header_only_diffs_are_empty() {
    assert!(parse_unified_diff("").is_empty());
    assert!(
        parse_unified_diff("diff --git a/x b/x\n--- a/x\n+++ b/x\n").is_empty(),
        "仅文件头不应产生可渲染行"
    );
}

/// 尾部空上下文行回收（统一 Diff 末尾常带一条空行）。
#[test]
fn trims_trailing_blank_context_lines() {
    let parsed = parse_unified_diff("@@ -1,1 +1,1 @@\n-old\n+new\n\n\n");
    assert_eq!(parsed.lines.len(), 3);
    assert_eq!(
        parsed.lines.last().map(|line| line.text.as_str()),
        Some("new")
    );
}

/// 区段头解析容错：缺逗号、非法数字。
#[test]
fn hunk_header_parsing() {
    assert_eq!(parse_hunk_header("@@ -10,3 +12,4 @@"), Some((10, 12)));
    assert_eq!(parse_hunk_header("@@ -1 +1 @@"), Some((1, 1)));
    assert_eq!(parse_hunk_header("@@"), None);
    assert_eq!(parse_hunk_header("not a hunk"), None);
}

/// 行号槽像素宽度来自设计令牌（单侧半宽，不硬编码）。
#[test]
fn gutter_width_comes_from_tokens() {
    assert_eq!(gutter_side_width_px(), sizing::DIFF_GUTTER_WIDTH_PX / 2.0);
    assert_eq!(gutter_side_width_px(), 26.0);
}

/// 行类别标记为纯字符且变更判定覆盖新增/删除。
#[test]
fn line_kind_markers() {
    assert_eq!(DiffLineKind::Addition.marker(), "+");
    assert_eq!(DiffLineKind::Removal.marker(), "-");
    assert!(DiffLineKind::Addition.is_change());
    assert!(DiffLineKind::Removal.is_change());
    assert!(!DiffLineKind::Context.is_change());
    assert!(!DiffLineKind::Hunk.is_change());
}
