//! Diff 行渲染回归：固定单行高度、字号联动与行号槽显隐。

use super::*;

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
            let mut element = code_line(&line, &palette, cx);
            let style = element.style();
            assert_eq!(style.text.font_family.as_deref(), Some(expected_family));
            assert_eq!(style.text.font_size, Some(px(17.0).into()));
            assert_eq!(style.text.line_height, Some(px(18.0).into()));
            assert_eq!(style.text.color, Some(palette.text_primary));
            assert_eq!(style.text.white_space, Some(gpui::WhiteSpace::Nowrap));
            assert!(matches!(
                style.text.text_overflow,
                Some(gpui::TextOverflow::Truncate(_))
            ));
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
            let _ = line_cell(&line, side, &palette, cx);
            let gutters = rendered_diff_gutters();
            let Some(gutter) = gutters.last() else {
                panic!("line_cell 必须记录真实渲染");
            };
            assert_eq!(gutter.show_line_numbers, show_numbers);
            assert_eq!(gutter.gutter_size_px, size);
            assert_eq!(gutter.marker_size_px, size);
            assert_eq!(gutter.code_size_px, size);
            if show_numbers {
                let expected = if side.is_some() { 1 } else { 2 };
                assert_eq!(gutter.numbers.len(), expected);
                assert!(gutter.numbers.iter().all(|number| !number.is_empty()));
            } else {
                assert!(gutter.numbers.is_empty());
            }
        }
    });
}
