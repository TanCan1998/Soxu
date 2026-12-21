use super::*;

#[test]
fn shift_selection_keeps_the_anchor_when_reversing() {
    let mut model = TextModel::with_text("abc");
    model.move_caret(MoveDir::Left, true, false);
    model.move_caret(MoveDir::Left, true, false);
    assert_eq!(model.platform_selection().range, 1..3);
    assert!(model.platform_selection().reversed);
    model.move_caret(MoveDir::Right, true, false);
    assert_eq!(model.selection(), 2..3);
    model.move_caret(MoveDir::Right, false, false);
    assert_eq!(model.selection(), 3..3);
    model.set_selection(1..1);
    model.move_caret(MoveDir::Left, true, false);
    model.move_caret(MoveDir::Right, true, false);
    model.move_caret(MoveDir::Right, true, false);
    assert_eq!(model.platform_selection().range, 1..2);
    assert!(!model.platform_selection().reversed);
    model.move_caret(MoveDir::Left, false, false);
    assert_eq!(model.selection(), 1..1);
}

#[gpui::test]
fn placeholder_never_enters_the_edit_buffer(cx: &mut gpui::TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    let (field, cx) = cx.add_window_view(|_, cx| TextField::new("过滤文件路径", cx));
    field.update_in(cx, |field, window, cx| field.focus.focus(window, cx));
    cx.run_until_parked();
    assert!(field.read_with(cx, |field, _| field.is_empty()));
    cx.simulate_input("中文.rs");
    assert_eq!(
        field.read_with(cx, |field, _| field.text().to_owned()),
        "中文.rs"
    );
    cx.simulate_keystrokes("ctrl-a backspace");
    assert!(field.read_with(cx, |field, _| field.is_empty()));
    cx.simulate_input("源文件");
    assert_eq!(
        field.read_with(cx, |field, _| field.text().to_owned()),
        "源文件"
    );
}

#[gpui::test]
fn single_line_ime_uses_adjusted_utf16_and_window_coordinates(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext as _;

    struct Host(gpui::Entity<TextField>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .pl(px(90.0))
                .pt(px(30.0))
                .w(px(360.0))
                .child(self.0.clone())
        }
    }

    let (host, cx) = cx.add_window_view(|_, cx| {
        Host(cx.new(|cx| {
            let mut field = TextField::new("占位", cx);
            field.model.set_text("😀Wi");
            field.model.move_caret(MoveDir::Left, true, false);
            field
        }))
    });
    cx.run_until_parked();
    let field = host.read_with(cx, |host, _| host.0.clone());
    field.update_in(cx, |field, window, cx| {
        let mut adjusted = None;
        assert_eq!(
            field
                .text_for_range(1..2, &mut adjusted, window, cx)
                .as_deref(),
            Some("😀")
        );
        assert_eq!(adjusted, Some(0..2));
        let selection = field
            .selected_text_range(false, window, cx)
            .expect("应返回平台选区");
        assert_eq!(selection.range, 3..4);
        assert!(selection.reversed);
        let bounds = field.bounds.get().expect("应已测量单行输入区");
        assert!(bounds.origin.x >= px(90.0));
        let start = field
            .bounds_for_range(0..0, bounds, window, cx)
            .expect("应定位行首");
        let next = field
            .bounds_for_range(2..2, bounds, window, cx)
            .expect("应定位代理对之后");
        assert_eq!(start.origin, bounds.origin);
        assert!(next.origin.x > start.origin.x);
        assert_eq!(
            field.character_index_for_point(start.origin, window, cx),
            Some(0)
        );
        assert_eq!(
            field.character_index_for_point(next.origin, window, cx),
            Some(2)
        );
    });
}

#[gpui::test]
fn long_single_line_scrolls_to_typing_selection_and_ime_geometry(cx: &mut gpui::TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| TextField::new("占位", cx));
    cx.simulate_resize(size(px(118.0), px(80.0)));
    field.update_in(cx, |field, window, cx| field.focus.focus(window, cx));
    cx.simulate_input(&"中文😀Wi".repeat(18));
    let assert_geometry =
        |field: &mut TextField, window: &mut Window, cx: &mut Context<TextField>| {
            let bounds = field.bounds.get().expect("输入框已布局");
            let caret = field.model.caret();
            let candidate = field
                .bounds_for_range(caret..caret, bounds, window, cx)
                .expect("应返回候选框坐标");
            assert!(candidate.left() >= bounds.left());
            assert!(candidate.right() <= bounds.right());
            assert_eq!(
                field.character_index_for_point(candidate.origin, window, cx),
                Some(caret)
            );
        };
    let initial_scroll = field.read_with(cx, |field, _| field.scroll_x.get());
    assert!(initial_scroll > px(0.0));
    field.update_in(cx, assert_geometry);

    cx.simulate_input("继续输入");
    assert!(field.read_with(cx, |field, _| field.scroll_x.get()) > initial_scroll);
    cx.simulate_keystrokes("shift-home");
    assert_eq!(
        field.read_with(cx, |field, _| field.scroll_x.get()),
        px(0.0)
    );
    assert!(field.read_with(cx, |field, _| field.model.platform_selection().reversed));
    field.update_in(cx, assert_geometry);

    cx.simulate_keystrokes("end");
    field.update_in(cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, "组合", None, window, cx);
    });
    cx.run_until_parked();
    field.update_in(cx, |field, window, cx| {
        assert_geometry(field, window, cx);
        let bounds = field.bounds.get().expect("输入框已布局");
        let marked = field.model.marked_range().expect("仍处于组合态");
        let candidate = field
            .bounds_for_range(marked, bounds, window, cx)
            .expect("应返回组合区间坐标");
        assert!(candidate.left() >= bounds.left());
        assert!(candidate.right() <= bounds.right());
        let clipped_range = field
            .bounds_for_range(0..0, bounds, window, cx)
            .expect("应提供可见区边缘坐标");
        assert_eq!(clipped_range.left(), bounds.left());
    });
}

#[gpui::test]
fn single_line_shortcuts_use_the_platform_secondary_modifier(cx: &mut gpui::TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Mac,
        target: gpui::PlatformTarget::Native,
    });
    let (field, cx) = cx.add_window_view(|_, cx| TextField::new("占位", cx));
    let insert = |field: &mut TextField, window: &mut Window, cx: &mut Context<TextField>| {
        field.focus.focus(window, cx);
        field.replace_text_in_range(None, "abc", window, cx);
    };
    field.update_in(cx, insert);
    cx.simulate_keystrokes("ctrl-a ctrl-z");
    field.read_with(cx, |field, _| {
        assert_eq!(field.text(), "abc");
        assert_eq!(field.model.selection(), 3..3);
    });
    cx.simulate_keystrokes("cmd-a");
    assert_eq!(
        field.read_with(cx, |field, _| field.model.selection()),
        0..3
    );
    cx.simulate_keystrokes("cmd-z");
    assert!(field.read_with(cx, |field, _| field.is_empty()));

    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Windows,
        target: gpui::PlatformTarget::Native,
    });
    field.update_in(cx, insert);
    cx.simulate_keystrokes("ctrl-a");
    assert_eq!(
        field.read_with(cx, |field, _| field.model.selection()),
        0..3
    );
    cx.simulate_keystrokes("ctrl-z");
    assert!(field.read_with(cx, |field, _| field.is_empty()));
}

#[test]
fn utf16_offsets_round_trip_for_cjk_and_emoji() {
    let text = "设置abc😀";
    assert_eq!(utf16_len(text), 7);
    assert_eq!(byte_index_of_utf16(text, 2), 6);
    assert_eq!(byte_index_of_utf16(text, 7), text.len());
    assert_eq!(utf16_index_of_byte(text, 10_000), 7);
}

#[test]
fn typing_replaces_selection_and_moves_caret() {
    let mut model = TextModel::with_text("设置面板命令");
    model.set_selection(2..4);
    assert_eq!(model.text_for(2..4), "面板");
    model.replace(None, "主题");
    assert_eq!(model.text(), "设置主题命令");
    assert_eq!(model.selection(), 4..4);
}

#[test]
fn ime_composition_marks_then_commits() {
    let mut model = TextModel::new();
    model.replace_and_mark(None, "shezhi", None);
    assert!(model.has_marked());
    assert!(!model.can_submit());
    model.replace_and_mark(Some(0..6), "设置", Some(2..2));
    assert_eq!(model.text(), "设置");
    assert!(model.unmark());
    assert!(model.can_submit());
    assert!(!model.unmark());
}

#[test]
fn backspace_and_delete_respect_code_points() {
    let mut model = TextModel::with_text("设置😀");
    assert!(model.backspace());
    assert_eq!(model.text(), "设置");
    model.set_selection(0..0);
    assert!(model.delete_forward());
    assert_eq!(model.text(), "置");
    model.clear();
    assert!(!model.backspace());
    assert!(!model.delete_forward());
}

#[test]
fn undo_and_redo_walk_real_edits_only() {
    let mut model = TextModel::new();
    model.set_text("草稿");
    model.insert("一");
    model.insert("二");
    assert_eq!(model.text(), "草稿一二");
    assert!(model.undo());
    assert_eq!(model.text(), "草稿一");
    assert!(model.undo());
    assert_eq!(model.text(), "草稿");
    assert!(!model.undo(), "set_text 不进入撤销栈");
    assert!(model.redo());
    assert_eq!(model.text(), "草稿一");
}

#[test]
fn line_relative_home_and_end() {
    let mut model = TextModel::with_text("第一行\n第二行");
    assert_eq!(model.line_count(), 2);
    model.set_selection(5..5);
    model.move_caret(MoveDir::Home, false, true);
    assert_eq!(model.selection(), 4..4);
    model.move_caret(MoveDir::End, false, true);
    assert_eq!(model.selection(), 7..7);
    model.move_caret(MoveDir::Home, false, false);
    assert_eq!(model.selection(), 0..0);
}

#[test]
fn shift_selection_extends_from_anchor() {
    let mut model = TextModel::with_text("abc");
    model.set_selection(0..0);
    model.move_caret(MoveDir::Right, true, false);
    assert_eq!(model.selection(), 0..1);
    model.move_caret(MoveDir::End, true, false);
    assert_eq!(model.selection(), 0..3);
    model.move_caret(MoveDir::Left, false, false);
    assert_eq!(model.selection(), 0..0);
}

#[gpui::test]
fn shaped_line_font_family_follows_global_ui_family(cx: &mut gpui::TestAppContext) {
    use crate::theme::tokens::typography::FONT_SANS;
    use crate::theme::typography::{self as typography_config, TypographyConfig};
    use gpui::AppContext as _;

    struct Host(gpui::Entity<TextField>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(360.0)).child(self.0.clone())
        }
    }
    let (host, cx) = cx.add_window_view(|_, cx| {
        Host(cx.new(|cx| {
            let mut field = TextField::new("占位", cx);
            field.model.set_text("字体整形");
            field
        }))
    });
    let field = host.read_with(cx, |host, _| host.0.clone());
    cx.run_until_parked();
    assert_eq!(
        field
            .read_with(cx, |field, _| {
                field
                    .shaped
                    .as_ref()
                    .map(|(_, family, _)| family.to_string())
            })
            .as_deref(),
        Some(FONT_SANS),
        "默认态单行输入 ShapedLine 必须使用 FONT_SANS 整形"
    );

    cx.update(|_, app| {
        typography_config::set(
            TypographyConfig {
                ui_family: "IBM Plex Sans".into(),
                ..Default::default()
            },
            app,
        );
    });
    host.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(
        field
            .read_with(cx, |field, _| {
                field
                    .shaped
                    .as_ref()
                    .map(|(_, family, _)| family.to_string())
            })
            .as_deref(),
        Some("IBM Plex Sans"),
        "切换全局界面字体后 ShapedLine 缓存键必须失效并采用新的 ui_family"
    );
}
