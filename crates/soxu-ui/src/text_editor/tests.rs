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

    const INITIAL: &str = "L1\nL2\nL3\nL4\nL5\nL6\nL7\nL8";
    const EXPANDED: &str = "L1\nL2\nL3\nL4\nL5\nL6\nL7\nL8\nL9\nL10\nL11\nL12\nL13\nL14";

    let (view, cx) = cx.add_window_view(|window, cx| Harness {
        editor: cx.new(|cx| TextEditorState::new(window, cx).auto_grow(1, 5)),
        events: Vec::new(),
    });
    let editor = view.read_with(cx, |view, _| view.editor.clone());
    cx.run_until_parked();

    editor.update_in(cx, |editor, window, cx| {
        editor.focus_handle(cx).focus(window, cx);
        editor.insert_text(INITIAL, window, cx);
    });
    cx.run_until_parked();

    let old_geometry = editor.read_with(cx, |editor, _| {
        let layout = editor.layout.as_ref()?;
        let row = editor.row_height();
        let editor_height = layout
            .height()
            .clamp(row * editor.min_rows, row * editor.max_rows);
        let offset_y = editor.scroll.offset().y;
        Some((
            layout.family.to_string(),
            layout.height(),
            editor_height,
            -offset_y,
            offset_y,
        ))
    });
    let Some((old_family, old_height, old_editor_height, old_top, old_offset_y)) = old_geometry
    else {
        panic!("初始多行长草稿必须建立 Layout");
    };
    assert_eq!(old_family, FONT_SANS, "初始 Layout 必须使用默认界面字体");
    assert!(
        old_height > old_editor_height,
        "初始 8 行草稿必须真实超出 auto_grow 最大可视高度：height={old_height:?} viewport={old_editor_height:?}"
    );
    assert!(
        old_top > px(1.0),
        "初始长草稿必须真实滚动到底部而非负零：old_top={old_top:?} old_offset_y={old_offset_y:?}"
    );

    cx.update(|_, app| {
        typography_config::set(
            TypographyConfig {
                ui_family: "Wide Editor Font".into(),
                ..Default::default()
            },
            app,
        );
    });
    // GPUI 测试文本系统对所有字体返回同一度量；用同帧扩展为 14 行模拟更宽字体
    // 造成的换行增长，覆盖“旧 Layout 存在且 family 变化时揭示光标”的分支。
    editor.update_in(cx, |editor, _, cx| {
        editor.model.set_text(EXPANDED);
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
        let offset_y = editor.scroll.offset().y;
        Some((
            layout.family.to_string(),
            layout.height(),
            caret_y,
            row,
            editor_height,
            -offset_y,
        ))
    });
    let Some((family, height, caret_y, row, editor_height, new_top)) = rebuilt else {
        panic!("切换字体后必须重建 Layout");
    };
    assert_eq!(family, "Wide Editor Font", "Layout 必须采用新的 ui_family");
    assert!(
        height > old_height,
        "扩展后的换行高度必须大于旧布局：old={old_height:?} new={height:?}"
    );
    assert!(
        new_top > old_top + px(1.0),
        "family_changed 重绘必须向下滚动追随末尾光标：old_top={old_top:?} new_top={new_top:?}"
    );
    assert!(
        caret_y >= new_top && caret_y + row <= new_top + editor_height,
        "重建 Layout 后末尾光标必须仍位于滚动视口内：caret={caret_y:?} row={row:?} new_top={new_top:?} viewport={editor_height:?}"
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
