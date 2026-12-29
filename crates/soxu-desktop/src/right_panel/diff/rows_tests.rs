//! Diff 行渲染回归：固定单行高度、字号联动、行号槽宽度、Tab 展开与右键菜单。
#![allow(dead_code)]

use super::*;
use crate::right_panel::diff::parse::{GUTTER_DIGITS, gutter_digits_for_lines};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RenderedDiffGutter {
    pub(super) show_line_numbers: bool,
    pub(super) numbers: Vec<String>,
    pub(super) gutter_size_px: f32,
    pub(super) code_size_px: f32,
    pub(super) gutter_width_px: f32,
    pub(super) gutter_bg: Option<Hsla>,
}
thread_local! {
    static RENDERED_DIFF_GUTTERS: std::cell::RefCell<Vec<RenderedDiffGutter>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static RENDERED_DIFF_CODE_TEXTS: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}
pub(super) fn record_gutter(gutter: RenderedDiffGutter) {
    RENDERED_DIFF_GUTTERS.with_borrow_mut(|gutters| gutters.push(gutter));
}
pub(super) fn record_code_text(text: String) {
    RENDERED_DIFF_CODE_TEXTS.with_borrow_mut(|texts| texts.push(text));
}
fn clear_rendered_diff_gutters() {
    RENDERED_DIFF_GUTTERS.with_borrow_mut(Vec::clear);
    RENDERED_DIFF_CODE_TEXTS.with_borrow_mut(Vec::clear);
}
fn rendered_diff_gutters() -> Vec<RenderedDiffGutter> {
    RENDERED_DIFF_GUTTERS.with_borrow(Clone::clone)
}
fn rendered_diff_code_texts() -> Vec<String> {
    RENDERED_DIFF_CODE_TEXTS.with_borrow(Clone::clone)
}
pub(crate) fn rendered_diff_code_text_count() -> usize {
    RENDERED_DIFF_CODE_TEXTS.with_borrow(|texts| texts.len())
}
pub(crate) fn clear_rendered_diff_code_count() {
    RENDERED_DIFF_CODE_TEXTS.with_borrow_mut(Vec::clear);
}

#[gpui::test]
fn diff_code_line_applies_ligature_features(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let palette = Palette::dark();
        let line = DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(1),
            new_line: Some(1),
            text: "a == b => c".into(),
        };
        for enabled in [true, false] {
            font::set(
                font::TypographyConfig {
                    code_ligatures: enabled,
                    ..Default::default()
                },
                cx,
            );
            let mut element = code_line(&line, None, &palette, 0.0, 0, cx);
            let features = element
                .style()
                .text
                .font_features
                .as_ref()
                .expect("Diff 必须设置连字样式");
            assert_eq!(
                features.tag_value_list(),
                &[
                    ("calt".into(), u32::from(enabled)),
                    ("liga".into(), u32::from(enabled))
                ]
            );
        }
    });
}

#[gpui::test]
fn diff_gutter_applies_semantic_gutter_tokens_for_add_and_removal(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        for palette in [Palette::dark(), Palette::light()] {
            for (kind, expected) in [
                (
                    DiffLineKind::Addition,
                    gutter_background(DiffLineKind::Addition, &palette),
                ),
                (
                    DiffLineKind::Removal,
                    gutter_background(DiffLineKind::Removal, &palette),
                ),
            ] {
                clear_rendered_diff_gutters();
                let line = DiffLine {
                    kind,
                    old_line: (kind == DiffLineKind::Removal).then_some(1),
                    new_line: (kind == DiffLineKind::Addition).then_some(1),
                    text: "x".into(),
                };
                let _ = line_cell(&line, None, &palette, 4, 0.0, 0, cx);
                let gutter = rendered_diff_gutters().pop().expect("行号槽必须记录");
                assert_eq!(
                    gutter.gutter_bg, expected,
                    "增删行号槽必须应用 SYNTAX_DIFF_*_GUTTER"
                );
                assert!(gutter.gutter_bg.is_some());
            }
            let context = DiffLine {
                kind: DiffLineKind::Context,
                old_line: Some(1),
                new_line: Some(1),
                text: "x".into(),
            };
            assert_eq!(gutter_background(context.kind, &palette), None);
        }
    });
}

#[gpui::test]
fn code_line_uses_current_typography_with_fixed_single_line_height(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let palette = Palette::light();
        let line = DiffLine {
            kind: DiffLineKind::Addition,
            old_line: None,
            new_line: Some(1),
            text: "很长的代码正文 ".repeat(64),
        };
        let mut typography = font::TypographyConfig::default().with_code_size_px(17.0);
        typography.code_family = "Fira Code".into();
        typography.ui_family = "Inter".into();
        for (follows_ui, expected_family) in [(false, "Fira Code"), (true, "Inter")] {
            typography.code_follows_ui = follows_ui;
            font::set(typography.clone(), cx);
            let mut element = code_line(&line, None, &palette, 0.0, 0, cx);
            let style = element.style();
            assert_eq!(style.text.font_family.as_deref(), Some(expected_family));
            assert_eq!(style.text.font_size, Some(px(17.0).into()));
            assert_eq!(style.text.line_height, Some(px(18.0).into()));
            assert_eq!(style.text.color, Some(palette.text_primary));
            assert_eq!(style.text.white_space, Some(gpui::WhiteSpace::Nowrap));
            assert!(
                style.text.text_overflow.is_none(),
                "长代码行由底部横向滚动条承接，不再省略号截断"
            );
        }
    });
}

#[gpui::test]
fn line_cell_reads_code_size_and_line_number_visibility(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let palette = Palette::light();
        let line = DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(3),
            new_line: Some(3),
            text: "line".into(),
        };
        for (side, show_numbers, size) in [
            (None, true, 13.0_f32),
            (None, false, 17.5),
            (Some(DiffSide::New), true, 15.0),
        ] {
            let typography = font::TypographyConfig {
                code_size_px: size,
                show_line_numbers: show_numbers,
                ..Default::default()
            };
            font::set(typography, cx);
            clear_rendered_diff_gutters();
            let _ = line_cell(&line, side, &palette, 4, 0.0, 0, cx);
            let gutters = rendered_diff_gutters();
            let Some(gutter) = gutters.last() else {
                panic!("line_cell 必须记录真实渲染");
            };
            assert_eq!(gutter.show_line_numbers, show_numbers);
            assert_eq!(gutter.gutter_size_px, size);
            assert_eq!(gutter.code_size_px, size);
            if show_numbers {
                let expected = if side.is_some() { 1 } else { 2 };
                assert_eq!(gutter.numbers.len(), expected);
                assert!(gutter.numbers.iter().all(|number| !number.is_empty()));
                let min_width = size * 0.6 * 4.0 + 12.0;
                assert!(
                    gutter.gutter_width_px >= min_width,
                    "行号槽宽度必须覆盖 4 位数字与间距：{} < {min_width}",
                    gutter.gutter_width_px
                );
            } else {
                assert!(gutter.numbers.is_empty());
            }
        }
    });
}

/// 17px 下 3 位与 4 位行号槽宽度随位数递增，且按补丁最大行号位数扩展。
#[test]
fn gutter_width_scales_with_font_size_and_line_digits() {
    let three = gutter_width_px(3, 17.0, 1);
    let four = gutter_width_px(4, 17.0, 1);
    assert!(four > three, "4 位行号槽必须宽于 3 位：{four} vs {three}");
    assert!(three >= 17.0 * 0.6 * 3.0 + 12.0);
    assert!(four >= 17.0 * 0.6 * 4.0 + 12.0);
    let unified_four = gutter_width_px(4, 17.0, 2);
    assert!(unified_four > four * 1.8, "统一视图双列槽必须容纳两列行号");
    let deep = vec![DiffLine {
        kind: DiffLineKind::Context,
        old_line: Some(12_345),
        new_line: Some(12_345),
        text: String::new(),
    }];
    assert_eq!(
        gutter_digits_for_lines(&deep),
        5,
        "超过 9999 行必须按 5 位计算"
    );
    assert_eq!(
        gutter_digits_for_lines(&[]),
        GUTTER_DIGITS,
        "空补丁至少保留固定槽宽位数"
    );
}

/// Diff 代码行按 `tab_size` 展开 `\t`，且字号配置改变时展开落点随配置变化。
#[gpui::test]
fn diff_code_line_expands_tabs_with_current_tab_size(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let palette = Palette::light();
        let line = DiffLine {
            kind: DiffLineKind::Addition,
            old_line: None,
            new_line: Some(1),
            text: "a\tb".into(),
        };
        for (tab_size, expected) in [(2usize, "a b"), (4usize, "a   b")] {
            font::set(
                font::TypographyConfig {
                    tab_size: tab_size as u8,
                    ..Default::default()
                },
                cx,
            );
            clear_rendered_diff_gutters();
            let _ = code_line(&line, None, &palette, 0.0, 0, cx);
            let texts = rendered_diff_code_texts();
            assert_eq!(
                texts.last().map(String::as_str),
                Some(expected),
                "Diff 代码行必须按 tab_size={tab_size} 展开 Tab"
            );
        }
        assert_eq!(expand_diff_tabs("é\tx", 4), "é   x");
    });
}
