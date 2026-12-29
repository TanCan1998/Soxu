use super::*;
use gpui::{Context, Modifiers, Render, TestAppContext, VisualTestContext, size};

struct Host {
    in_modal: bool,
    open: bool,
    selected: Rc<Cell<Option<usize>>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected.clone();
        let host = cx.weak_entity();
        let dropdown = Dropdown::new("test", "字体", ["One", "Two", "Three", "Four", "Five"])
            .open(self.open)
            .when_some(selected.get(), Dropdown::selected)
            .on_toggle(move |open, _, cx| {
                let _ = host.update(cx, |host, cx| {
                    host.open = open;
                    cx.notify();
                });
            })
            .on_select(move |ix, _, _| selected.set(Some(ix)));
        let root = div().size_full().pt(px(68.)).pl(px(24.));
        if self.in_modal {
            root.child(div().w(px(144.)).child(dropdown.in_modal()))
        } else {
            root.child(div().w(px(144.)).child(dropdown)).child(
                gpui::deferred(div().absolute().inset_0().occlude())
                    .with_priority(tokens::z_index::MODAL as usize),
            )
        }
    }
}

fn settle(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.update(|window, cx| window.simulate_next_frame(cx));
    visual.run_until_parked();
}

fn required_bounds(
    visual: &mut VisualTestContext,
    selector: &'static str,
    step: &str,
) -> gpui::Bounds<gpui::Pixels> {
    match visual.debug_bounds(selector) {
        Some(bounds) => bounds,
        None => panic!("{step}: 缺少布局边界 {selector}"),
    }
}

fn assert_highlight_visible(visual: &mut VisualTestContext, index: usize, step: &str) {
    const OPTIONS: [&str; 5] = [
        "dropdown-option:test:0",
        "dropdown-option:test:1",
        "dropdown-option:test:2",
        "dropdown-option:test:3",
        "dropdown-option:test:4",
    ];
    let row = required_bounds(visual, OPTIONS[index], step);
    let menu = required_bounds(visual, "dropdown-options:test", step);
    let (highlight, scale) = visual.update(|window, cx| {
        let color = gpui::solid_background(state::current(cx).palette().interaction_selected);
        let highlight = window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.background == color);
        (highlight, window.scale_factor())
    });
    let highlight = highlight
        .unwrap_or_else(|| panic!("{step}: 高亮项 {index} 被裁掉；选项 {row:?}，菜单 {menu:?}"));
    let rect = gpui::Bounds::from_corners(
        row.origin
            .scale(scale)
            .map(|v| gpui::ScaledPixels(v.0.round())),
        row.bottom_right()
            .scale(scale)
            .map(|v| gpui::ScaledPixels(v.0.round())),
    );
    assert_eq!(highlight.bounds, rect, "{step}: 高亮项下标");
    let viewport = highlight.content_mask.bounds;
    assert!(
        rect.top() >= viewport.top() && rect.bottom() <= viewport.bottom(),
        "{step}: 高亮项 {index} 的边界 {rect:?} 超出实际裁切区 {viewport:?}"
    );
}

#[gpui::test]
fn modal_dropdown_scrolls_keyboard_highlight_into_view(cx: &mut TestAppContext) {
    let selected = Rc::new(Cell::new(None));
    let handle = cx.open_window(size(px(320.), px(160.)), |_, _| Host {
        in_modal: true,
        open: false,
        selected: selected.clone(),
    });
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    settle(visual);
    let trigger = required_bounds(visual, "dropdown-trigger:test", "首次打开前");
    visual.simulate_click(trigger.center(), Modifiers::none());
    settle(visual);
    assert_highlight_visible(visual, 0, "首次打开");
    let menu = required_bounds(visual, "dropdown-options:test", "首次打开");
    let last = required_bounds(visual, "dropdown-option:test:4", "首次打开");
    assert!(menu.bottom() < trigger.top() && last.top() > menu.bottom());

    for (key, index) in [
        ("end", 4),
        ("home", 0),
        ("down", 1),
        ("down", 2),
        ("up", 1),
        ("up", 0),
        ("up", 4),
        ("down", 0),
        ("end", 4),
    ] {
        visual.simulate_keystrokes(key);
        settle(visual);
        assert_highlight_visible(visual, index, key);
        assert_eq!(selected.get(), None, "导航不得提交");
    }
    let enter = match gpui::Keystroke::parse("enter") {
        Ok(enter) => enter,
        Err(error) => panic!("确认高亮末项前无法解析 Enter：{error}"),
    };
    visual.simulate_event(KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    visual.simulate_event(gpui::KeyUpEvent { keystroke: enter });
    settle(visual);
    assert_eq!(selected.get(), Some(4), "Enter 确认画面中已高亮的末项");
    assert!(visual.debug_bounds("dropdown-options:test").is_none());

    visual.simulate_click(trigger.center(), Modifiers::none());
    settle(visual);
    assert_highlight_visible(visual, 4, "重新打开时末项已选中");
    visual.simulate_keystrokes("home");
    settle(visual);
    assert_highlight_visible(visual, 0, "滚回首项，保留已提交的末项");
    visual.simulate_keystrokes("escape");
    settle(visual);
    assert!(visual.debug_bounds("dropdown-options:test").is_none());
    assert_eq!(selected.get(), Some(4));
    visual.simulate_keystrokes("enter");
    settle(visual);
    assert_highlight_visible(visual, 4, "Esc 后由原触发器打开，重新定位到末项");

    let position = menu.center();
    visual.simulate_mouse_move(position, None, Modifiers::none());
    visual.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(240.))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    settle(visual);
    let first = required_bounds(visual, "dropdown-option:test:0", "滚轮滚回后");
    assert!(first.top() >= menu.top() && first.bottom() <= menu.bottom());
    visual.simulate_click(first.center(), Modifiers::none());
    settle(visual);
    assert_eq!(selected.get(), Some(0), "滚轮滚回后可点击首项");
    assert!(visual.debug_bounds("dropdown-options:test").is_none());
}

#[gpui::test]
fn modal_dropdown_is_height_limited_and_dock_menu_cannot_cover_modal(cx: &mut TestAppContext) {
    for in_modal in [true, false] {
        let selected = Rc::new(Cell::new(None));
        let handle = cx.open_window(size(px(320.), px(160.)), |_, _| Host {
            in_modal,
            open: true,
            selected: selected.clone(),
        });
        let visual = VisualTestContext::from_window(*handle, cx).into_mut();
        visual.run_until_parked();
        let step = if in_modal {
            "模态内菜单初次布局"
        } else {
            "被模态覆盖的停靠菜单初次布局"
        };
        let option = required_bounds(visual, "dropdown-option:test:0", step);
        if in_modal {
            let trigger = required_bounds(visual, "dropdown-trigger:test", step);
            let menu = required_bounds(visual, "dropdown-options:test", step);
            assert!(
                menu.top() >= px(8.) && menu.bottom() < trigger.top(),
                "限高后向上展开：{menu:?}, {trigger:?}"
            );
            assert!(menu.size.height < option.size.height * 5. && menu.contains(&option.center()));
        }
        visual.simulate_click(option.center(), Modifiers::none());
        assert_eq!(
            selected.get(),
            in_modal.then_some(0),
            "只有模态内的菜单可点"
        );
    }
}
