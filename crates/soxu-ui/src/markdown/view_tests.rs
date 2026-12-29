//! `MarkdownView` 块级渲染测试：从 `view.rs` 拆出，保持渲染文件单文件 < 500 行。

use super::*;

#[test]
fn flatten_tracks_utf8_byte_ranges_for_links() {
    let palette = Palette::dark();
    let blocks = super::super::parser::parse("见 [main.rs:12](main.rs:12) 与 😀");
    let Block::Paragraph(content) = &blocks[0] else {
        panic!("必须是段落");
    };
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut links = Vec::new();
    flatten(
        content,
        &palette,
        tokens::typography::FONT_MONO,
        RunStyle::body_with_family(&palette, &crate::TypographyConfig::default().ui_family),
        &mut text,
        &mut runs,
        &mut links,
    );
    assert_eq!(links.len(), 1);
    let (range, target) = &links[0];
    assert_eq!(target, "main.rs:12");
    assert_eq!(text.get(range.clone()), Some("main.rs:12"));
    assert_eq!(runs.iter().map(|run| run.len).sum::<usize>(), text.len());
}

#[test]
fn prose_and_nested_code_use_their_effective_families() {
    let palette = Palette::dark();
    let blocks = super::super::parser::parse("text **`print(123)`**");
    let [Block::Paragraph(content)] = blocks.as_slice() else {
        panic!("必须是单个段落");
    };
    for (ui, follows, expected) in [
        ("Inter", false, "Cascadia Code"),
        ("Noto Sans SC", false, "Cascadia Code"),
        ("Noto Sans SC", true, "Noto Sans SC"),
    ] {
        let config = crate::TypographyConfig {
            ui_family: ui.into(),
            code_family: "Cascadia Code".into(),
            code_follows_ui: follows,
            ..Default::default()
        };
        let (mut text, mut runs, mut links) = (String::new(), Vec::new(), Vec::new());
        flatten(
            content,
            &palette,
            &config.effective_code_family(),
            RunStyle::body_with_family(&palette, &config.ui_family),
            &mut text,
            &mut runs,
            &mut links,
        );
        assert_eq!(text, "text print(123)");
        assert_eq!(runs[0].font.family.as_ref(), ui);
        assert_eq!(runs[1].font.family.as_ref(), expected);
        assert_eq!(runs[1].background_color, Some(palette.semantic_code_wash));
    }
}

#[gpui::test]
fn inline_code_ligatures_rebuild_mounted_markdown_layout(cx: &mut gpui::TestAppContext) {
    use super::super::text_view::layout_probe;
    use gpui::{Context, IntoElement, ParentElement as _, Render, Window, div, px};

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(480.0)).child(MarkdownView::from_markdown(
                "md-ligatures",
                "text **`a == b => c`**\n\n```rust\na == b\n```",
            ))
        }
    }

    let mut fonts = crate::TypographyConfig {
        code_follows_ui: true,
        code_ligatures: true,
        ..Default::default()
    };
    cx.update(|cx| crate::theme::typography::set(fonts.clone(), cx));
    let (host, visual) = cx.add_window_view(|_, _| Host);
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
    for enabled in [false, true] {
        layout_probe::reset();
        fonts.code_ligatures = enabled;
        visual.update(|_, cx| {
            crate::theme::typography::set(fonts.clone(), cx);
            host.update(cx, |_, cx| cx.notify());
        });
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        visual.run_until_parked();
        assert!(
            layout_probe::shaped_count() > 0,
            "切换连字必须重新整形行内代码"
        );
        assert!(visual.debug_bounds("code-view-root").is_some());
    }
}

#[test]
fn inline_code_features_do_not_leak_to_prose_when_families_match() {
    let palette = Palette::dark();
    let blocks = super::super::parser::parse("text **`a == b`**");
    let [Block::Paragraph(content)] = blocks.as_slice() else {
        panic!("必须为段落");
    };
    for enabled in [true, false] {
        let fonts = crate::TypographyConfig {
            code_follows_ui: true,
            code_ligatures: enabled,
            ..Default::default()
        };
        let ctx = BlockContext {
            palette,
            code_family: fonts.effective_code_family(),
            code_features: fonts.code_font_features(),
            ui_family: fonts.ui_family,
            line_height: fonts.ui_line_height,
            body: px(14.0),
            row: px(20.0),
            on_link: None,
            selection: None,
            on_selection: None,
            on_code_copy: None,
            copy_label: SharedString::from("Copy"),
        };
        let (mut text, mut runs, mut links) = (String::new(), Vec::new(), Vec::new());
        flatten(
            content,
            &palette,
            &ctx.code_family,
            RunStyle::body_with_family(&palette, &ctx.ui_family),
            &mut text,
            &mut runs,
            &mut links,
        );
        apply_inline_code_features(&mut runs, &ctx);
        assert_eq!(runs[0].font.features, gpui::FontFeatures::default());
        assert_eq!(
            runs[1].font.features.tag_value_list(),
            &[
                ("calt".into(), u32::from(enabled)),
                ("liga".into(), u32::from(enabled))
            ]
        );
    }
}

#[test]
fn markdown_plain_text_drops_inline_markup() {
    let blocks = super::super::parser::parse("# 标题\n\n正文**加粗**。\n");
    assert_eq!(markdown_plain_text(&blocks), "标题\n\n正文加粗。");
}

#[gpui::test]
fn dragging_across_blocks_copies_the_combined_document_text(cx: &mut gpui::TestAppContext) {
    use gpui::{
        Context, IntoElement, Modifiers, MouseButton, ParentElement as _, Render, Window, div,
        point, px,
    };
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Host {
        selected: Rc<RefCell<String>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let sink = self.selected.clone();
            div().size_full().w(px(480.0)).child(
                MarkdownView::from_markdown("md-drag", "第一段落文本\n\n第二段落文本\n")
                    .on_selection_change(move |text, _, _| {
                        *sink.borrow_mut() = text.to_string();
                    }),
            )
        }
    }

    let selected = Rc::new(RefCell::new(String::new()));
    let sink = selected.clone();
    let (_host, cx) = cx.add_window_view(move |_, _| Host { selected: sink });
    cx.run_until_parked();
    // 文本块需要先完成一次宽度测量，布局高度才非零、命中测试才生效。
    for _ in 0..2 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    let first = cx.debug_bounds("markdown-block-0").expect("第一段必须渲染");
    let second = cx.debug_bounds("markdown-block-1").expect("第二段必须渲染");
    assert!(
        first.size.height > px(4.0),
        "文本块必须完成布局才有命中区域"
    );
    let start = point(first.left() + px(30.0), first.center().y);
    let end = point(second.left() + px(70.0), second.center().y);
    cx.simulate_mouse_move(start, None, Modifiers::default());
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let copied = selected.borrow().clone();
    assert!(
        copied.contains('\n'),
        "跨块选区必须保留块间换行，实际：{copied:?}"
    );
    assert!(
        copied.starts_with("文本"),
        "选区必须从第一段内部开始，实际：{copied:?}"
    );
    assert!(
        copied.ends_with("第二段落文本"),
        "选区必须跨越到第二段末尾，实际：{copied:?}"
    );
}

/// 仅切换主题（窗口尺寸不变）必须重建 `TextLayout`，否则深色近白字会残留在浅色背景上。
#[gpui::test]
fn theme_switch_reshapes_markdown_text_with_light_palette(cx: &mut gpui::TestAppContext) {
    use gpui::{Context, IntoElement, ParentElement as _, Render, Window, div, px};

    // 观测点：元素渲染路径在缓存失效时记录首段前景色（不经过 `TextLayout::new`）。
    use super::super::text_view::layout_probe;
    use crate::theme::state::{ThemeMode, ThemeState};

    layout_probe::reset();
    cx.update(|cx| cx.set_global(ThemeState::pure_black()));

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(480.0))
                .child(MarkdownView::from_markdown("md-theme", "深色转浅色正文\n"))
        }
    }

    let (host, visual) = cx.add_window_view(|_, _| Host);
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();

    let dark = Palette::dark();
    let light = Palette::light();
    assert_ne!(
        dark.text_primary, light.text_primary,
        "两套色板前景色必须不同"
    );
    assert!(
        layout_probe::shaped_count() > 0,
        "深色主题首次渲染必须完成一次真实整形"
    );
    let shaped_dark = layout_probe::last_color().expect("深色主题必须完成一次整形");
    assert_eq!(
        shaped_dark, dark.text_primary,
        "深色主题正文必须使用深色色板前景"
    );

    layout_probe::reset();

    // 关键：只切主题、不改窗口尺寸。旧实现此处不会重排，白字会一直残留。
    visual.update(|_, cx| theme_state::set_preference(ThemeMode::Light, cx));
    visual.update(|_, cx| host.update(cx, |_, cx| cx.notify()));
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();

    assert!(
        layout_probe::shaped_count() > 0,
        "主题切换后必须重新整形可选中文本布局"
    );
    let shaped_light = layout_probe::last_color().expect("浅色主题必须完成整形");
    assert_eq!(
        shaped_light, light.text_primary,
        "浅色主题正文必须改用浅色色板前景"
    );
}

/// 正文行距三档必须真实改变段落行高，并保持紧凑 < 标准 < 舒展的单调关系。
#[gpui::test]
fn paragraph_row_height_follows_three_ui_line_height_modes(cx: &mut gpui::TestAppContext) {
    use gpui::{Context, IntoElement, ParentElement as _, Render, Window, div, px};

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(480.0))
                .child(MarkdownView::from_markdown("md-line-height", "单行正文"))
        }
    }

    let mut heights = Vec::new();
    for factor in [1.35_f32, 1.45, 1.6] {
        cx.update(|cx| {
            crate::theme::typography::set(
                crate::TypographyConfig {
                    ui_line_height: factor,
                    ..Default::default()
                },
                cx,
            );
        });
        let (host, visual) = cx.add_window_view(|_, _| Host);
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        visual.run_until_parked();
        let Some(bounds) = visual.debug_bounds("markdown-block-0") else {
            panic!("段落必须完成布局并具备可测高度");
        };
        let actual = bounds.size.height.as_f32();
        let expected = tokens::typography::TEXT_BODY_PX * factor;
        assert!(
            (actual - expected).abs() <= 1.0,
            "行距 {factor} 下单行段落高度应约为 {expected}，实际 {actual}"
        );
        heights.push(actual);
        drop(host);
    }
    assert!(
        heights[0] < heights[1] && heights[1] < heights[2],
        "三档行距必须产生递增的真实段落高度：{heights:?}"
    );
}

/// 列表项 marker（项目符号）必须同步三档 `ui_line_height`，与首行正文基线对齐。
#[gpui::test]
fn list_marker_height_follows_three_ui_line_height_modes(cx: &mut gpui::TestAppContext) {
    use gpui::{Context, IntoElement, ParentElement as _, Render, Window, div, px};

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(480.0)).child(MarkdownView::from_markdown(
                "md-list-height",
                "- 列表项正文",
            ))
        }
    }

    let mut heights = Vec::new();
    for factor in [1.35_f32, 1.45, 1.6] {
        cx.update(|cx| {
            crate::theme::typography::set(
                crate::TypographyConfig {
                    ui_line_height: factor,
                    ..Default::default()
                },
                cx,
            );
        });
        let (host, visual) = cx.add_window_view(|_, _| Host);
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        visual.run_until_parked();
        let Some(marker) = visual.debug_bounds("markdown-list-marker") else {
            panic!("列表 marker 必须渲染并可测量");
        };
        let actual = marker.size.height.as_f32();
        let expected = tokens::typography::TEXT_BODY_PX * factor;
        assert!(
            (actual - expected).abs() <= 0.25,
            "行距 {factor} 下列表 marker 自身高度必须等于正文行高 {expected}，实际 {actual}"
        );
        heights.push(actual);
        drop(host);
    }
    assert!(
        heights[0] < heights[1] && heights[1] < heights[2],
        "三档行距下列表 marker 高度必须递增：{heights:?}"
    );
    assert!(
        (heights[1] - heights[0]).abs() > 1.0 && (heights[2] - heights[1]).abs() > 1.5,
        "三档行距差值必须显著大于测量误差：{heights:?}"
    );
}

#[gpui::test]
fn multiple_code_blocks_render_headers_and_copy_via_mouse_and_keyboard(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{Context, IntoElement, Modifiers, ParentElement as _, Render, Window, div, px};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Host {
        copied: Rc<RefCell<Vec<String>>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let sink = self.copied.clone();
            div().size_full().w(px(520.0)).child(
                MarkdownView::from_markdown(
                    "md-two-code-blocks",
                    "```rust\nfn a() {}\n```\n\n```python\nprint(1)\n```",
                )
                .on_code_copy(move |code, _, _| {
                    sink.borrow_mut().push(code.to_owned());
                }),
            )
        }
    }

    let copied = Rc::new(RefCell::new(Vec::new()));
    let sink = copied.clone();
    let (_host, cx) = cx.add_window_view(move |_, _| Host { copied: sink });
    cx.run_until_parked();
    for _ in 0..3 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    let first_block = cx
        .debug_bounds("markdown-block-0")
        .expect("第一块代码必须渲染");
    let second_block = cx
        .debug_bounds("markdown-block-1")
        .expect("第二块代码必须渲染");
    assert!(
        first_block.size.height > px(4.0) && second_block.size.height > px(4.0),
        "两个代码块必须同屏真实布局"
    );
    assert!(
        cx.debug_bounds("markdown-code-language-rust").is_some(),
        "rust 语言头必须显示"
    );
    assert!(
        cx.debug_bounds("markdown-code-language-python").is_some(),
        "python 语言头必须显示"
    );

    // 键盘：沿 Tab 顺序聚焦第一个复制按钮，Enter 激活写剪贴板并回调。
    let mut keyboard_copied = false;
    for _ in 0..12 {
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        if !copied.borrow().is_empty() {
            keyboard_copied = true;
            break;
        }
    }
    assert!(keyboard_copied, "键盘激活复制按钮必须触发 on_code_copy");
    assert_eq!(
        copied.borrow().as_slice(),
        ["fn a() {}\n"],
        "键盘激活复制按钮必须回调对应代码块原文"
    );
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some("fn a() {}\n"),
        "键盘激活复制按钮必须写入剪贴板"
    );

    // 鼠标：debug bounds 记录最后一个代码块的复制按钮（同屏共存时第二块）。
    let copy_button = cx
        .debug_bounds("markdown-code-copy")
        .expect("代码块复制按钮必须渲染");
    cx.simulate_click(copy_button.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        copied.borrow().as_slice(),
        ["fn a() {}\n", "print(1)\n"],
        "鼠标点击复制按钮必须回调对应代码块原文"
    );
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some("print(1)\n"),
        "鼠标点击复制按钮必须写入剪贴板"
    );
}
