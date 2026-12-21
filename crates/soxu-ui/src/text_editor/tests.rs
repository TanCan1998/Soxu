use super::*;

use gpui::{
    ClipboardItem, Context, Entity, EntityInputHandler, IntoElement, ParentElement, Render, Styled,
    Window, div, px,
};

use gpui::AppContext as _;

struct Harness {
    editor: Entity<TextEditorState>,
    events: Vec<TextEditorEvent>,
}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(180.0))
            .child(TextEditor::new("test-editor", &self.editor))
    }
}

#[gpui::test]
fn ime_preedit_blocks_shortcuts_and_emits_one_change_on_commit(cx: &mut gpui::TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| TextEditorState::new(window, cx).placeholder("提示文案"));
        cx.subscribe(
            &editor,
            |this: &mut Harness, _, event: &TextEditorEvent, _| this.events.push(*event),
        )
        .detach();
        Harness {
            editor,
            events: Vec::new(),
        }
    });
    let editor = view.read_with(cx, |view, _| view.editor.clone());
    editor.update_in(cx, |editor, window, cx| {
        assert_eq!(editor.value(), "");
        editor.focus_handle(cx).focus(window, cx);
        editor.set_value("前😀\n", window, cx);
        editor.replace_and_mark_text_in_range(None, "ni", None, window, cx);
        assert_eq!(
            EntityInputHandler::marked_text_range(editor, window, cx),
            Some(4..6)
        );
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter shift-enter ctrl-enter escape");
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.value().to_owned()),
        "前😀\nni"
    );
    assert!(view.read_with(cx, |view, _| {
        view.events
            .iter()
            .all(|event| matches!(event, TextEditorEvent::Focus | TextEditorEvent::Blur))
    }));
    editor.update_in(cx, |editor, window, cx| {
        editor.replace_text_in_range(None, "你好", window, cx);
        assert_eq!(editor.value(), "前😀\n你好");
    });
    cx.simulate_keystrokes("enter");
    let events = view.read_with(cx, |view, _| {
        view.events
            .iter()
            .copied()
            .filter(|event| !matches!(event, TextEditorEvent::Focus | TextEditorEvent::Blur))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        events,
        [
            TextEditorEvent::Change,
            TextEditorEvent::PressEnter {
                secondary: false,
                shift: false
            }
        ]
    );
}

#[gpui::test]
fn long_draft_keeps_the_caret_visible_after_insert_paste_and_navigation(
    cx: &mut gpui::TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|window, cx| Harness {
        editor: cx.new(|cx| TextEditorState::new(window, cx).auto_grow(1, 9)),
        events: Vec::new(),
    });
    let editor = view.read_with(cx, |view, _| view.editor.clone());
    editor.update_in(cx, |editor, window, cx| {
        editor.focus_handle(cx).focus(window, cx);
        editor.insert_text(&"a\n".repeat(12), window, cx);
    });
    cx.run_until_parked();
    let offset = |editor: &TextEditorState| editor.scroll.offset().y;
    let row = editor.read_with(cx, |editor, _| editor.row_height());
    assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), -row * 4.0);
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), -row * 5.0);
    cx.simulate_keystrokes(&vec!["up"; 13].join(" "));
    assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), px(0.0));
    cx.simulate_keystrokes(&vec!["down"; 13].join(" "));
    assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), -row * 5.0);
    editor.update_in(cx, |editor, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("\n粘贴".repeat(4)));
        editor.paste(cx);
    });
    cx.run_until_parked();
    assert_eq!(editor.read_with(cx, |editor, _| offset(editor)), -row * 9.0);
}

#[gpui::test]
fn editor_reports_the_active_end_and_adjusted_surrogate_range(cx: &mut gpui::TestAppContext) {
    let (editor, cx) = cx.add_window_view(TextEditorState::new);
    editor.update_in(cx, |editor, window, cx| {
        editor.set_value("😀abc", window, cx);
        editor.focus_handle(cx).focus(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("shift-left shift-left");
    editor.update_in(cx, |editor, window, cx| {
        let selection = editor
            .selected_text_range(false, window, cx)
            .expect("应返回平台选区");
        assert_eq!(selection.range, 3..5);
        assert!(selection.reversed);
        let mut adjusted = None;
        assert_eq!(
            editor
                .text_for_range(1..2, &mut adjusted, window, cx)
                .as_deref(),
            Some("😀")
        );
        assert_eq!(adjusted, Some(0..2));
    });
}

#[gpui::test]
fn editor_layout_font_family_follows_global_ui_family(cx: &mut gpui::TestAppContext) {
    use crate::theme::tokens::typography::FONT_SANS;
    use crate::theme::typography::{self as typography_config, TypographyConfig};

    let (view, cx) = cx.add_window_view(|window, cx| Harness {
        editor: cx.new(|cx| TextEditorState::new(window, cx).placeholder("提示文案")),
        events: Vec::new(),
    });
    let editor = view.read_with(cx, |view, _| view.editor.clone());
    cx.run_until_parked();
    assert_eq!(
        editor
            .read_with(cx, |editor, _| {
                editor
                    .layout
                    .as_ref()
                    .map(|layout| layout.family.to_string())
            })
            .as_deref(),
        Some(FONT_SANS),
        "默认态编辑器 Layout 必须使用 FONT_SANS 整形"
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
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(
        editor
            .read_with(cx, |editor, _| {
                editor
                    .layout
                    .as_ref()
                    .map(|layout| layout.family.to_string())
            })
            .as_deref(),
        Some("IBM Plex Sans"),
        "切换全局界面字体后编辑器 Layout 缓存必须重建并采用新的 ui_family"
    );
}

#[gpui::test]
fn editor_keeps_caret_visible_when_font_family_rebuilds_layout(cx: &mut gpui::TestAppContext) {
    use crate::theme::tokens::typography::FONT_SANS;
    use crate::theme::typography::{self as typography_config, TypographyConfig};

    let (view, cx) = cx.add_window_view(|window, cx| Harness {
        editor: cx.new(|cx| TextEditorState::new(window, cx).auto_grow(1, 5)),
        events: Vec::new(),
    });
    let editor = view.read_with(cx, |view, _| view.editor.clone());
    cx.run_until_parked();

    editor.update_in(cx, |editor, window, cx| {
        editor.focus_handle(cx).focus(window, cx);
        editor.insert_text(&"W".repeat(160), window, cx);
    });
    cx.run_until_parked();

    let old_layout = editor.read_with(cx, |editor, _| {
        editor
            .layout
            .as_ref()
            .map(|layout| (layout.family.to_string(), layout.height()))
    });
    let Some((old_family, old_height)) = old_layout else {
        panic!("初始长草稿必须建立 Layout");
    };
    assert_eq!(old_family, FONT_SANS, "初始 Layout 必须使用默认界面字体");
    let old_offset = editor.read_with(cx, |editor, _| editor.scroll.offset().y);
    assert!(old_offset < px(0.0), "初始长草稿应滚动到底部以露出末尾光标");

    cx.update(|_, app| {
        typography_config::set(
            TypographyConfig {
                ui_family: "Wide Editor Font".into(),
                ..Default::default()
            },
            app,
        );
    });
    // GPUI 测试文本系统对所有字体返回同一度量；用同帧扩展草稿模拟更宽字体
    // 造成的换行增长，覆盖“旧 Layout 存在且 family 变化时揭示光标”的分支。
    editor.update_in(cx, |editor, _, cx| {
        editor.model.set_text(&"W".repeat(320));
        assert!(!editor.reveal_caret, "前置渲染应已消费初始 reveal_caret");
        cx.notify();
    });
    cx.run_until_parked();

    let rebuilt = editor.read_with(cx, |editor, _| {
        let layout = editor.layout.as_ref()?;
        let caret_y = layout
            .position(crate::text_input::byte_index_of_utf16(
                editor.value(),
                editor.model.caret(),
            ))
            .y;
        let row = editor.row_height();
        let editor_height = layout
            .height()
            .clamp(row * editor.min_rows, row * editor.max_rows);
        let offset = editor.scroll.offset().y;
        let top = (-offset).clamp(px(0.0), (layout.height() - editor_height).max(px(0.0)));
        Some((
            layout.family.to_string(),
            layout.height(),
            caret_y,
            row,
            editor_height,
            top,
        ))
    });
    let Some((family, height, caret_y, row, editor_height, top)) = rebuilt else {
        panic!("切换字体后必须重建 Layout");
    };
    assert_eq!(family, "Wide Editor Font", "Layout 必须采用新的 ui_family");
    assert!(
        height > old_height,
        "模拟宽字体后的换行高度必须大于旧布局：old={old_height:?} new={height:?}"
    );
    assert!(
        caret_y >= top && caret_y + row <= top + editor_height + px(0.5),
        "重建 Layout 后末尾光标必须仍位于滚动视口内：caret={caret_y:?} row={row:?} top={top:?} viewport={editor_height:?}"
    );
}

#[test]
fn composition_state_blocks_enter_and_escape() {
    let mut model = TextModel::new();
    model.replace_and_mark(None, "nihao", None);
    assert!(model.has_marked());
    // 编辑器在组合期直接吞掉 Enter/Esc：事件派发点必须显式检查。
    assert!(!model.can_submit());
}

#[test]
fn auto_grow_clamps_rows() {
    let mut model = TextModel::new();
    model.set_text("一\n二\n三");
    assert_eq!(model.line_count(), 3);
    let min_rows = 1usize;
    let max_rows = 2usize.max(min_rows);
    let rows = model.line_count().clamp(min_rows, max_rows);
    assert_eq!(rows, 2, "超过上限必须止于 max_rows");
}

#[test]
fn multibyte_text_is_not_split_by_newline_insertion() {
    let mut model = TextModel::with_text("设置");
    model.insert("\n面板");
    assert_eq!(model.text(), "设置\n面板");
    assert_eq!(model.selection(), 5..5);
}
