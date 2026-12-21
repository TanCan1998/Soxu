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

/// P1-1 / P2-1：关闭换行时滚动容器直接子项按 max-content 撑开，横滚可达行尾，
/// 且行号槽脱离滚动内容固定在视口左侧。
#[gpui::test]
fn code_word_wrap_off_enables_horizontal_scroll_with_sticky_gutter(cx: &mut gpui::TestAppContext) {
    clear_rendered_code_styles();
    cx.update(|cx| {
        typography::set(
            TypographyConfig {
                code_word_wrap: false,
                show_line_numbers: true,
                ..Default::default()
            },
            cx,
        );
    });
    let long_line = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".repeat(12);
    let (host, visual) = cx.add_window_view(|_, _| WrapHost {
        lines: vec![long_line.clone(), "second".to_owned()],
    });
    visual.run_until_parked();
    let Some(handle) = last_rendered_scroll_handle() else {
        panic!("关闭换行必须挂载横向滚动句柄");
    };
    let max_x = handle.max_offset().x;
    assert!(max_x > px(0.0), "横向滚动最大偏移必须 > 0，实际 {max_x:?}");
    let Some(bar) = visual.debug_bounds("code-view-horizontal-bar") else {
        panic!("关闭换行必须渲染底部横向滚动条");
    };
    assert_eq!(bar.size.height, px(0.0), "叠加滚动条不挤占行布局高度");
    let Some(viewport) = visual.debug_bounds("code-view-horizontal-scroll") else {
        panic!("必须渲染横向滚动视口");
    };
    let Some(gutter_before) = visual.debug_bounds("code-view-gutter:0") else {
        panic!("必须渲染行号槽");
    };
    let Some(row_before) = visual.debug_bounds("code-view-line:0") else {
        panic!("必须渲染代码行");
    };
    assert!(
        row_before.size.width > viewport.size.width,
        "关闭换行时代码行必须按 max-content 撑开并超出视口：{} <= {}",
        row_before.size.width.as_f32(),
        viewport.size.width.as_f32()
    );
    assert!(
        visual.debug_bounds("code-view-gutter-column").is_some(),
        "行号槽必须是独立固定列"
    );

    handle.set_offset(gpui::point(-max_x, px(0.0)));
    visual.update(|_, cx| {
        host.update(cx, |_, cx| cx.notify());
    });
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
    assert_eq!(handle.offset().x, -max_x, "必须可滚动到最大横向偏移");
    let Some(gutter_after) = visual.debug_bounds("code-view-gutter:0") else {
        panic!("滚动后行号槽必须仍可见");
    };
    assert_eq!(
        gutter_after.origin.x, gutter_before.origin.x,
        "横向滚动时行号槽必须固定在视口左侧"
    );
    let Some(row_after) = visual.debug_bounds("code-view-line:0") else {
        panic!("滚动后代码行必须仍可测量");
    };
    let Some(viewport_after) = visual.debug_bounds("code-view-horizontal-scroll") else {
        panic!("滚动后视口必须仍可测量");
    };
    assert!(
        row_after.left() < row_before.left(),
        "滚动后代码行必须随内容向左移动"
    );
    assert!(
        row_after.right() <= viewport_after.right() + px(1.0),
        "滚到最大偏移后行尾必须进入视口：row.right={} viewport.right={}",
        row_after.right().as_f32(),
        viewport_after.right().as_f32()
    );
    assert!(
        row_after.right() > viewport_after.right() - px(2.0),
        "滚到最大偏移后行尾应贴近视口右缘"
    );
}

/// wrap=true 时仅逐行折行，不创建横向滚动面。
#[gpui::test]
fn code_word_wrap_on_has_no_horizontal_scroll_surface(cx: &mut gpui::TestAppContext) {
    clear_rendered_code_styles();
    cx.update(|cx| {
        typography::set(
            TypographyConfig {
                code_word_wrap: true,
                show_line_numbers: true,
                ..Default::default()
            },
            cx,
        );
    });
    let (_, visual) = cx.add_window_view(|_, _| WrapHost {
        lines: vec!["ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".repeat(8)],
    });
    visual.run_until_parked();
    assert!(
        last_rendered_scroll_handle().is_none(),
        "开启折行不应挂载横向滚动句柄"
    );
    assert!(visual.debug_bounds("code-view-horizontal-scroll").is_none());
    assert!(visual.debug_bounds("code-view-horizontal-bar").is_none());
    assert!(visual.debug_bounds("code-view-gutter:0").is_some());
}

/// P2-2：17px + ≥1000 行（4 位行号）时行号槽宽度必须随位数与字号扩容。
#[gpui::test]
fn gutter_width_grows_with_line_digits_at_large_font(cx: &mut gpui::TestAppContext) {
    let mut widths = Vec::new();
    for count in [10usize, 1000] {
        clear_rendered_code_styles();
        cx.update(|cx| {
            typography::set(
                TypographyConfig {
                    code_size_px: 17.0,
                    show_line_numbers: true,
                    ..Default::default()
                },
                cx,
            );
        });
        let lines: Vec<String> = (1..=count).map(|index| format!("line {index}")).collect();
        let (_, visual) = cx.add_window_view(move |_, _| WrapHost { lines });
        visual.run_until_parked();
        let styles = rendered_code_styles();
        let Some(style) = styles.last() else {
            panic!("CodeView 必须真实渲染");
        };
        assert_eq!(style.line_numbers.len(), count);
        let Some(last_number) = style.line_numbers.last() else {
            panic!("行号列表不得为空");
        };
        assert_eq!(last_number, &count.to_string());
        let Some(gutter) = visual.debug_bounds("code-view-gutter:0") else {
            panic!("必须渲染行号槽");
        };
        assert!(
            gutter.size.width.as_f32() + 0.5 >= style.gutter_width_px,
            "渲染行号槽宽度必须与动态槽宽一致：{} < {}",
            gutter.size.width.as_f32(),
            style.gutter_width_px
        );
        widths.push(style.gutter_width_px);
    }
    let min_four_digits = 17.0 * 0.6 * 4.0 + 8.0;
    assert!(
        widths[1] >= min_four_digits,
        "17px 下 4 位行号槽必须覆盖数字宽度与内边距：{} < {min_four_digits}",
        widths[1]
    );
    assert!(
        widths[1] > widths[0],
        "1000 行（4 位）行号槽必须宽于 10 行（3 位）：{widths:?}"
    );
}
