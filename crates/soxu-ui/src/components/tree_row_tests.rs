//! TreeRow 树行回归测试（从 `tree_row.rs` 拆分，保持生产文件 ≤ 500 行）。

use super::*;
use gpui::px;

#[test]
fn row_heights_follow_single_and_two_line_contract() {
    let single = TreeRow::new("tree-single", "Soxu");
    assert_eq!(single.row_height(), 36.0);
    let subtitle = TreeRow::new("tree-subtitle", "Soxu").subtitle("~/soxu");
    assert_eq!(subtitle.row_height(), 52.0);
    let intent = TreeRow::new("tree-intent", "feat").intent("running");
    assert_eq!(intent.row_height(), 52.0);
    let compact = TreeRow::new("tree-compact", "Soxu").density(TreeRowDensity::Compact);
    assert_eq!(compact.row_height(), 32.0);
    let compact_two = TreeRow::new("tree-compact-two", "feat")
        .density(TreeRowDensity::Compact)
        .intent("running");
    assert_eq!(compact_two.row_height(), 44.0);
}

#[gpui::test]
fn subtitle_and_intent_slots_raise_rendered_height(cx: &mut gpui::TestAppContext) {
    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .flex_col()
                .w(px(260.0))
                .child(TreeRow::new("probe-single", "Soxu").trailing_meta("2m"))
                .child(
                    TreeRow::new("probe-double", "Soxu")
                        .depth(1)
                        .subtitle("~/soxu")
                        .intent("running")
                        .trailing_meta("刚刚"),
                )
        }
    }
    let (_, visual) = cx.add_window_view(|_, _| Host);
    visual.run_until_parked();
    let single = visual.debug_bounds("tree-row:probe-single").expect("单行");
    let double = visual.debug_bounds("tree-row:probe-double").expect("双行");
    let meta = visual
        .debug_bounds("tree-row-meta:probe-double")
        .expect("右侧元信息必须渲染");
    assert_eq!(single.size.height, px(36.0));
    assert_eq!(double.size.height, px(52.0));
    assert!(
        meta.right() <= double.right() && meta.left() >= double.left(),
        "右侧元信息必须落在行容器内：meta={meta:?} double={double:?}"
    );
}

#[gpui::test]
fn keyboard_tab_and_enter_or_space_activate_tree_row(cx: &mut gpui::TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    struct Host {
        activations: Rc<Cell<usize>>,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let activations = self.activations.clone();
            div().size_full().child(
                TreeRow::new("probe-keyboard", "键盘可达")
                    .on_click(move |_, _| activations.set(activations.get() + 1)),
            )
        }
    }
    let activations = Rc::new(Cell::new(0));
    let handle = activations.clone();
    let (_, visual) = cx.add_window_view(|_, _| Host {
        activations: handle,
    });
    visual.run_until_parked();
    // 桌壳把 Tab 翻译为 focus_next；此处等价推进到首个 Tab 停靠点。
    visual.update(|window, cx| window.focus_next(cx));
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("focused-control").is_some(),
        "Tab 必须把焦点移到 TreeRow"
    );
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    assert_eq!(activations.get(), 1, "Enter 激活 TreeRow");
    visual.simulate_keystrokes("space");
    visual.run_until_parked();
    assert_eq!(activations.get(), 2, "Space 激活 TreeRow");
}

#[gpui::test]
fn shift_f10_and_secondary_click_request_context_menu(cx: &mut gpui::TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    struct Host {
        requests: Rc<Cell<usize>>,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let requests = self.requests.clone();
            div().size_full().child(
                div().debug_selector(|| "ctx-row".into()).child(
                    TreeRow::new("probe-context", "上下文")
                        .on_context_menu(move |_, _, _| requests.set(requests.get() + 1)),
                ),
            )
        }
    }
    let requests = Rc::new(Cell::new(0));
    let (_, visual) = cx.add_window_view(|_, _| Host {
        requests: requests.clone(),
    });
    visual.run_until_parked();
    visual.update(|window, cx| window.focus_next(cx));
    visual.run_until_parked();
    visual.simulate_keystrokes("shift-f10");
    visual.run_until_parked();
    assert_eq!(requests.get(), 1, "Shift+F10 必须触发上下文菜单回调");
    let bounds = visual.debug_bounds("ctx-row").expect("树行已渲染");
    visual.simulate_mouse_down(
        bounds.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    visual.simulate_mouse_up(
        bounds.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    visual.run_until_parked();
    assert_eq!(requests.get(), 2, "鼠标右击必须触发上下文菜单回调");
}
