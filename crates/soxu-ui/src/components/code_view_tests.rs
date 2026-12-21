//! `CodeView` 回归：字体族、字号、换行、行号、Tab 展开与真实布局高度。

use super::*;
use crate::theme::typography::{self, TypographyConfig};
use gpui::{Context, Render};
use std::{cell::Cell, rc::Rc};

struct Fixture(Rc<Cell<bool>>);

impl Render for Fixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prefix = "中英混排ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".repeat(8);
        let spans = [
            CodeSpan::new(prefix.clone(), CodeRole::Plain),
            CodeSpan::new("可读末尾", CodeRole::Keyword),
        ];
        let mono = SharedString::from(tokens::typography::FONT_MONO);
        let (line, _) = styled_line(&spans, &state::current(cx).palette(), &mono, 4);
        let layout = line.layout().clone();
        let result = self.0.clone();
        div()
            .w(px(140.0))
            .whitespace_normal()
            .text_size(px(13.0))
            .child(line)
            .child(crate::measure::PrepaintMeasure::new(move |_, _, _| {
                if let (Some(first), Some(tail)) = (
                    layout.position_for_index(0),
                    layout.position_for_index(prefix.len()),
                ) {
                    let bounds = layout.bounds();
                    result.set(
                        tail.y > first.y && tail.y < bounds.bottom() && tail.x < bounds.right(),
                    );
                }
            }))
    }
}

#[gpui::test]
fn mixed_code_tail_wraps_inside_the_layout(cx: &mut gpui::TestAppContext) {
    let wrapped = Rc::new(Cell::new(false));
    let (_, window) = cx.add_window_view(|_, _| Fixture(wrapped.clone()));
    window.run_until_parked();
    assert!(wrapped.get());
}

struct CodeHost {
    explicit_family: Option<&'static str>,
}

impl Render for CodeHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let lines = vec![vec![
            CodeSpan::new("默认等宽", CodeRole::Plain),
            CodeSpan::new("显式覆盖", CodeRole::Keyword),
        ]];
        let view = match self.explicit_family {
            Some(family) => CodeView::new_with_family("code-view-family", lines, family),
            None => CodeView::new("code-view-family", lines),
        };
        div().w(px(400.0)).child(view)
    }
}

#[gpui::test]
fn default_code_view_uses_default_mono_without_global_typography(cx: &mut gpui::TestAppContext) {
    clear_rendered_code_families();
    let (_, window) = cx.add_window_view(|_, _| CodeHost {
        explicit_family: None,
    });
    window.run_until_parked();
    let (roots, runs) = rendered_code_families();
    let expected = tokens::typography::FONT_MONO;
    assert!(
        !roots.is_empty() && roots.iter().all(|family| family == expected),
        "未安装全局配置时根节点必须沿用 FONT_MONO，实际：{roots:?}"
    );
    assert!(
        !runs.is_empty() && runs.iter().all(|family| family == expected),
        "未安装全局配置时每个 TextRun 必须沿用 FONT_MONO，实际：{runs:?}"
    );
}

#[gpui::test]
fn default_code_view_follows_global_code_family_and_follow_ui(cx: &mut gpui::TestAppContext) {
    let mut config = TypographyConfig {
        ui_family: "IBM Plex Sans".into(),
        code_family: "Maple Mono".into(),
        code_follows_ui: false,
        ..Default::default()
    };
    for expected in ["Maple Mono", "IBM Plex Sans", "Fira Code"] {
        if expected == "IBM Plex Sans" {
            config.code_follows_ui = true;
        } else if expected == "Fira Code" {
            config.code_follows_ui = false;
            config.code_family = "Fira Code".into();
        }
        clear_rendered_code_families();
        cx.update(|cx| typography::set(config.clone(), cx));
        let (_, window) = cx.add_window_view(|_, _| CodeHost {
            explicit_family: None,
        });
        window.run_until_parked();
        let (roots, runs) = rendered_code_families();
        assert!(
            !roots.is_empty() && roots.iter().all(|family| family == expected),
            "默认 CodeView 根节点必须采用 {expected}，实际：{roots:?}"
        );
        assert!(
            !runs.is_empty() && runs.iter().all(|family| family == expected),
            "默认 CodeView 每个 TextRun 必须采用 {expected}，实际：{runs:?}"
        );
    }
}

#[gpui::test]
fn explicit_code_view_family_applies_to_root_and_text_runs(cx: &mut gpui::TestAppContext) {
    clear_rendered_code_families();
    let (_, window) = cx.add_window_view(|_, _| CodeHost {
        explicit_family: Some("Maple Mono"),
    });
    window.run_until_parked();
    let (roots, runs) = rendered_code_families();
    assert!(
        !roots.is_empty() && roots.iter().all(|family| family == "Maple Mono"),
        "显式字体族必须作用于 CodeView 根节点，实际：{roots:?}"
    );
    assert!(
        runs.len() >= 2 && runs.iter().all(|family| family == "Maple Mono"),
        "显式字体族必须同时写入每个 StyledText TextRun，实际：{runs:?}"
    );
}

#[test]
fn tab_size_expands_across_spans_with_utf8_byte_aligned_runs() {
    let spans = vec![
        CodeSpan::new("a\t", CodeRole::Plain),
        CodeSpan::new("中\tx", CodeRole::Keyword),
        CodeSpan::new("é\t", CodeRole::String),
    ];
    for (tab_width, expected) in [
        (4usize, ["a   ", "中   x", "é  "]),
        (2usize, ["a ", "中 x", "é  "]),
    ] {
        let (text, runs) = expanded_runs(&spans, tab_width);
        assert!(!text.contains('\t'), "展开后不得残留 Tab：{text:?}");
        assert_eq!(runs.len(), spans.len(), "每个输入片段都保留独立 TextRun");
        let mut offset = 0usize;
        for ((len, role), expected_chunk) in runs.iter().zip(expected) {
            let end = offset.saturating_add(*len);
            assert_eq!(
                text.get(offset..end),
                Some(expected_chunk),
                "TextRun 字节区间必须精确覆盖展开片段"
            );
            assert!(
                text.is_char_boundary(end),
                "TextRun 边界必须落在 UTF-8 字符边界"
            );
            offset = end;
            let _ = role;
        }
        assert_eq!(
            offset,
            text.len(),
            "所有 TextRun 字节长度之和必须等于文本字节数"
        );
    }
    let roles: Vec<CodeRole> = expanded_runs(&spans, 4)
        .1
        .into_iter()
        .map(|(_, role)| role)
        .collect();
    assert_eq!(
        roles,
        vec![CodeRole::Plain, CodeRole::Keyword, CodeRole::String]
    );
}

struct WrapHost {
    lines: Vec<String>,
}

impl Render for WrapHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let lines = self
            .lines
            .iter()
            .map(|line| vec![CodeSpan::new(line.clone(), CodeRole::Plain)])
            .collect();
        div()
            .w(px(160.0))
            .child(CodeView::new("code-view-wrap", lines))
    }
}

#[gpui::test]
fn code_word_wrap_changes_real_layout_height(cx: &mut gpui::TestAppContext) {
    let long_line = "中英混排ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".repeat(6);
    let mut heights = Vec::new();
    for wrap in [true, false] {
        cx.update(|cx| {
            typography::set(
                TypographyConfig {
                    code_word_wrap: wrap,
                    ..Default::default()
                },
                cx,
            );
        });
        let (_, visual) = cx.add_window_view(|_, _| WrapHost {
            lines: vec![long_line.clone()],
        });
        visual.run_until_parked();
        let Some(bounds) = visual.debug_bounds("code-view-root") else {
            panic!("CodeView 根节点必须完成布局");
        };
        heights.push(bounds.size.height.as_f32());
    }
    assert!(
        heights[0] > heights[1],
        "开启自动换行后的多行文本高度必须大于关闭换行的单行高度：{heights:?}"
    );
}

#[gpui::test]
fn typography_settings_reach_rendered_code_view(cx: &mut gpui::TestAppContext) {
    clear_rendered_code_styles();
    cx.update(|cx| {
        typography::set(
            TypographyConfig {
                code_size_px: 17.0,
                show_line_numbers: true,
                code_word_wrap: false,
                tab_size: 2,
                ..Default::default()
            },
            cx,
        );
    });
    let (_, visual) = cx.add_window_view(|_, _| CodeHost {
        explicit_family: None,
    });
    visual.run_until_parked();
    let styles = rendered_code_styles();
    let Some(style) = styles.last() else {
        panic!("CodeView 必须真实渲染");
    };
    assert_eq!(style.size_px, 17.0);
    assert!((style.line_height_px - 17.0 * 1.55).abs() < 0.01);
    assert!(!style.wrap);
    assert!(style.show_line_numbers);
    assert_eq!(style.tab_width, 2);
    assert_eq!(style.line_numbers, vec!["1".to_owned()]);
    assert!(
        visual.debug_bounds("code-view-gutter:0").is_some(),
        "开启行号后必须渲染行号槽"
    );
}

#[gpui::test]
fn show_line_numbers_toggles_rendered_gutter(cx: &mut gpui::TestAppContext) {
    for show in [true, false] {
        clear_rendered_code_styles();
        cx.update(|cx| {
            typography::set(
                TypographyConfig {
                    show_line_numbers: show,
                    ..Default::default()
                },
                cx,
            );
        });
        let (_, visual) = cx.add_window_view(|_, _| WrapHost {
            lines: vec!["first".to_owned(), "second".to_owned()],
        });
        visual.run_until_parked();
        let styles = rendered_code_styles();
        let Some(style) = styles.last() else {
            panic!("CodeView 必须真实渲染");
        };
        assert_eq!(style.show_line_numbers, show);
        if show {
            assert_eq!(style.line_numbers, vec!["1".to_owned(), "2".to_owned()]);
            assert!(visual.debug_bounds("code-view-gutter:0").is_some());
        } else {
            assert!(style.line_numbers.is_empty());
            assert!(visual.debug_bounds("code-view-gutter:0").is_none());
        }
    }
}
