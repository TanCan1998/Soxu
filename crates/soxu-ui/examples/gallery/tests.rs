use gpui::{
    Bounds, Entity, EntityInputHandler as _, Focusable as _, Modifiers, MouseButton,
    MouseDownEvent, OperatingSystem, Pixels, Point, TestAppContext, VisualTestContext, point,
};
use soxu_ui::{Palette, ThemeMode, frame_probe, px, theme::state};

use super::{GALLERY_GROUP_COUNT, Gallery, NARROW_WIDTH, frame_destination, secondary_k};

fn open(cx: &mut TestAppContext) -> (Entity<Gallery>, &mut VisualTestContext) {
    cx.update(soxu_ui::init);
    let (gallery, cx) = cx.add_window_view(|window, cx| Gallery::new(window, cx, false));
    cx.run_until_parked();
    (gallery, cx)
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    match cx.debug_bounds(id) {
        Some(bounds) => bounds,
        None => panic!("示例未绘制：{id}"),
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let center = bounds(cx, id).center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
}

fn group(gallery: &Entity<Gallery>, cx: &mut VisualTestContext, index: usize) {
    assert!(index < GALLERY_GROUP_COUNT, "分组下标越界");
    let filter = bounds(cx, "gallery-filter");
    cx.simulate_click(
        point(
            filter.left() + filter.size.width * ((index as f32 + 0.5) / GALLERY_GROUP_COUNT as f32),
            filter.center().y,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert_eq!(gallery.read_with(cx, |gallery, _| gallery.filter), index);
}

fn select_narrow(gallery: &Entity<Gallery>, cx: &mut VisualTestContext) {
    let widths = bounds(cx, "gallery-width");
    cx.simulate_click(
        point(widths.right() - px(32.0), widths.center().y),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert!(gallery.read_with(cx, |gallery, _| gallery.narrow));
}

fn wait_exit_window(cx: &mut VisualTestContext) {
    // 模态退场窗口为 150ms（220ms 入 / 150ms 出），期间由 inert 遮罩阻断穿透；
    // 需要立刻重新触发模态的用例必须推进虚拟时钟越过退场窗口后再点击。
    cx.update(|window, cx| {
        cx.background_executor()
            .advance_clock(std::time::Duration::from_millis(170));
        window.simulate_next_frame(cx);
    });
    cx.run_until_parked();
}

fn assert_tab_skips(cx: &mut VisualTestContext, disabled: &[Point<Pixels>]) {
    let start = cx.update(|window, cx| window.focused(cx));
    assert!(start.is_some());
    for step in 0..40 {
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        if let Some(focused) = cx.debug_bounds("focused-control") {
            assert!(disabled.iter().all(|center| !focused.contains(center)));
        }
        if cx.update(|window, cx| window.focused(cx)) == start {
            assert!(step > 0, "焦点必须经过至少一个其他可交互控件");
            return;
        }
    }
    panic!("焦点未回到起始控件");
}

#[gpui::test]
fn disabled_buttons_and_form_controls_skip_tab_and_ignore_activation(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 1);
    click(cx, "gallery-icon-enabled");
    let last_action = |cx: &VisualTestContext| {
        gallery.read_with(cx, |gallery, cx| gallery.basics.read(cx).last_button)
    };
    assert_eq!(last_action(cx), "信息");
    let mut disabled = Vec::new();
    for id in ["gallery-button-disabled", "gallery-icon-disabled"] {
        disabled.push(bounds(cx, id).center());
        click(cx, id);
        cx.simulate_keystrokes("enter space");
        assert_eq!(last_action(cx), "信息", "禁用控件触发：{id}");
    }
    click(cx, "gallery-icon-enabled");
    assert_tab_skips(cx, &disabled);

    group(&gallery, cx, 2);
    click(cx, "gallery-switch");
    let form_state = |cx: &VisualTestContext| {
        gallery.read_with(cx, |gallery, _| {
            let forms = &gallery.forms;
            (
                forms.switch_on,
                forms.toggles,
                forms.checked,
                forms.segment,
                forms.dropdown_open,
                forms.dropdown_index,
            )
        })
    };
    let before = form_state(cx);
    assert_eq!(before, (true, 1, true, 0, false, 0));
    let disabled = [
        bounds(cx, "gallery-switch-disabled").center(),
        bounds(cx, "gallery-checkbox-disabled").center(),
        bounds(cx, "gallery-segments").center(),
        bounds(cx, "gallery-dropdown-disabled").center(),
    ];
    for center in disabled {
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(form_state(cx), before);
        cx.simulate_keystrokes("enter space");
        cx.run_until_parked();
        assert_eq!(form_state(cx), before);
    }
    click(cx, "gallery-checkbox");
    assert_eq!(form_state(cx), (true, 1, false, 0, false, 0));
    assert_tab_skips(cx, &disabled);
}

#[gpui::test]
fn motion_switch_and_app_flag_disable_pulse_animation(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 1);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(cx.debug_bounds("pulse-animated").is_some());
    click(cx, "gallery-reduce-motion");
    assert!(cx.debug_bounds("pulse-animated").is_none());
    assert!(!cx.update(|_, cx| cx.reduce_motion()));
    click(cx, "gallery-reduce-motion");
    assert!(cx.debug_bounds("pulse-animated").is_some());
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.run_until_parked();
    assert!(cx.debug_bounds("pulse-animated").is_none());
}

#[gpui::test]
fn narrow_form_and_splitter_stay_within_preview_bounds(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    select_narrow(&gallery, cx);
    group(&gallery, cx, 2);
    let preview = bounds(cx, "gallery-preview");
    assert_eq!(preview.size.width, px(NARROW_WIDTH));
    for id in ["gallery-text-field", "gallery-text-editor"] {
        assert_horizontal_bounds(preview, bounds(cx, id));
    }
    let field = gallery.read_with(cx, |gallery, _| gallery.forms.field.clone());
    click(cx, "gallery-text-field");
    let text = "窄宽输入与横向滚动🧪".repeat(4);
    cx.simulate_input(&text);
    assert!(field.read_with(cx, |field, _| field.text() == text));
    assert_horizontal_bounds(preview, bounds(cx, "gallery-text-field"));

    group(&gallery, cx, 3);
    cx.update(|window, _| window.activate_window());
    click(cx, "gallery-reduce-motion");
    gallery.update(cx, |gallery, cx| {
        gallery.scroll.scroll_to_bottom();
        cx.notify();
    });
    cx.run_until_parked();
    let left = bounds(cx, "gallery-split-left");
    let start = bounds(cx, "gallery-splitter").center();
    let end = point(start.x + px(48.0), start.y);
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
    cx.run_until_parked();
    cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
    cx.run_until_parked();
    assert_eq!(
        bounds(cx, "gallery-split-left").size.width,
        left.size.width + px(48.0)
    );
    let far_right = point(end.x + px(220.0), end.y);
    cx.simulate_mouse_move(far_right, MouseButton::Left, modifiers);
    cx.run_until_parked();
    cx.simulate_mouse_up(far_right, MouseButton::Left, modifiers);
    cx.run_until_parked();

    let handle = bounds(cx, "gallery-splitter");
    let dragged_left = bounds(cx, "gallery-split-left");
    let right = bounds(cx, "gallery-split-right");
    let preview = bounds(cx, "gallery-preview");
    for part in [dragged_left, handle, right] {
        assert_horizontal_bounds(preview, part);
    }
    assert_eq!(dragged_left.right(), handle.left());
    assert_eq!(handle.right(), right.left());
    assert_eq!(right.size.width, px(80.0));

    cx.simulate_event(MouseDownEvent {
        position: handle.center(),
        button: MouseButton::Left,
        modifiers,
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_mouse_up(handle.center(), MouseButton::Left, modifiers);
    cx.run_until_parked();
    assert_eq!(bounds(cx, "gallery-split-left").size.width, left.size.width);
}

fn assert_horizontal_bounds(outer: Bounds<Pixels>, inner: Bounds<Pixels>) {
    assert!(inner.size.width > px(0.0));
    assert!(inner.left() >= outer.left() && inner.right() <= outer.right());
}

#[gpui::test]
fn first_frame_draws_all_three_groups(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    for id in ["gallery-basics", "gallery-forms", "gallery-advanced"] {
        assert!(bounds(cx, id).size.height > px(0.0));
    }
    assert_eq!(gallery.read_with(cx, |gallery, _| gallery.filter), 0);
}

#[gpui::test]
fn toolbar_switches_both_themes(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    let palette =
        |cx: &mut VisualTestContext| gallery.read_with(cx, |_, cx| state::current(cx).palette());
    cx.update(|_, cx| state::set_preference(ThemeMode::Light, cx));
    cx.run_until_parked();
    assert_eq!(palette(cx), Palette::light());
    click(cx, "gallery-theme");
    assert_eq!(palette(cx), Palette::dark());
    click(cx, "gallery-theme");
    assert_eq!(palette(cx), Palette::light());
    assert!(bounds(cx, "gallery-basics").size.width > px(0.0));
}

#[gpui::test]
fn form_controls_and_mixed_unicode_input(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 2);
    click(cx, "gallery-switch");
    click(cx, "gallery-checkbox");
    let segments = bounds(cx, "gallery-segments");
    cx.simulate_click(
        point(segments.right() - px(30.0), segments.center().y),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert_eq!(
        gallery.read_with(cx, |gallery, _| {
            let forms = &gallery.forms;
            (forms.switch_on, forms.toggles, forms.checked, forms.segment)
        }),
        (true, 1, false, 2)
    );

    click(cx, "gallery-dropdown");
    assert!(gallery.read_with(cx, |gallery, _| gallery.forms.dropdown_open));
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        gallery.read_with(cx, |gallery, _| (
            gallery.forms.dropdown_open,
            gallery.forms.dropdown_index
        )),
        (false, 1)
    );
    click(cx, "gallery-dropdown");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!gallery.read_with(cx, |gallery, _| gallery.forms.dropdown_open));
    click(cx, "gallery-dropdown");
    cx.simulate_click(point(px(4.0), px(4.0)), Modifiers::default());
    cx.run_until_parked();
    assert!(!gallery.read_with(cx, |gallery, _| gallery.forms.dropdown_open));

    let (field, editor) = gallery.read_with(cx, |gallery, _| {
        (gallery.forms.field.clone(), gallery.forms.editor.clone())
    });
    cx.update(|window, cx| field.read(cx).focus_handle(cx).focus(window, cx));
    cx.run_until_parked();
    cx.simulate_input("中文🚀");
    assert_eq!(
        field.read_with(cx, |field, _| field.text().to_owned()),
        "中文🚀"
    );
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.clear(window, cx));
        editor.read(cx).focus_handle(cx).focus(window, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, "首行🧪", Some(4..4), window, cx);
            assert_eq!(editor.marked_text_range(cx), Some(0..4));
            editor.replace_text_in_range(None, "首行🧪\n次行🚀", window, cx);
            assert_eq!(editor.marked_text_range(cx), None);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.value().to_owned()),
        "首行🧪\n次行🚀"
    );
}

#[gpui::test]
fn modal_escape_and_scrim_dismiss_and_restore_focus(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 3);
    let (trigger, close) = gallery.read_with(cx, |gallery, _| {
        (
            gallery.advanced.dialog_trigger.clone(),
            gallery.advanced.dialog_close.clone(),
        )
    });
    for escape in [true, false] {
        click(cx, "gallery-dialog-trigger");
        assert!(gallery.read_with(cx, |gallery, _| gallery.advanced.dialog_open));
        for _ in 0..2 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        assert!(cx.update(|window, _| close.is_focused(window)));
        cx.simulate_keystrokes("tab");
        assert!(!cx.update(|window, _| close.is_focused(window)));
        assert!(cx.debug_bounds("focused-dialog").is_some());
        cx.simulate_keystrokes("tab");
        assert!(cx.update(|window, _| close.is_focused(window)));
        if escape {
            cx.simulate_keystrokes("escape");
        } else {
            cx.simulate_click(point(px(4.0), px(4.0)), Modifiers::default());
        }
        cx.run_until_parked();
        assert!(!gallery.read_with(cx, |gallery, _| gallery.advanced.dialog_open));
        assert!(cx.update(|window, _| trigger.is_focused(window)));
        wait_exit_window(cx);
    }
}

#[gpui::test]
fn narrow_filter_and_frame_probe_keep_preview_usable(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 1);
    assert!(cx.debug_bounds("gallery-forms").is_none());
    let regular_button = bounds(cx, "long-button").size.width;
    let regular_badge = bounds(cx, "long-badge").size.width;
    select_narrow(&gallery, cx);
    let preview = bounds(cx, "gallery-preview");
    assert_eq!(preview.size.width, px(NARROW_WIDTH));
    for (id, regular_width) in [
        ("long-button", regular_button),
        ("long-badge", regular_badge),
    ] {
        let sample = bounds(cx, id);
        assert!(sample.size.width > px(0.0) && sample.size.width < regular_width);
        assert!(sample.left() >= preview.left() && sample.right() <= preview.right());
    }
    assert!(!gallery.read_with(cx, |gallery, _| gallery.probe_enabled));
    assert!(frame_probe::marker().is_none());
    group(&gallery, cx, 3);
    assert!(cx.debug_bounds("gallery-basics").is_none());
    assert!(cx.debug_bounds("gallery-advanced").is_some());
}

#[gpui::test]
fn static_code_view_reuses_frame_when_sibling_state_changes(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 3);
    let code = gallery.read_with(cx, |gallery, _| gallery.advanced.code.clone());
    let before = code.read_with(cx, |code, _| code.renders);
    assert!(before > 0);
    // 刷新 Gallery 的观测状态，代码视图的位置、尺寸及主题均保持稳定。
    gallery.update(cx, |gallery, cx| {
        gallery.probe_enabled = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(code.read_with(cx, |code, _| code.renders), before);
}

#[gpui::test]
fn shortcut_recorder_captures_and_restores_default(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 2);
    click(cx, "shortcut-recorder");
    assert!(gallery.read_with(cx, |gallery, _| gallery.forms.recording));
    cx.simulate_keystrokes("secondary-j");
    let (recording, keys, os) = gallery.read_with(cx, |gallery, cx| {
        (
            gallery.forms.recording,
            gallery.forms.keys.clone(),
            cx.platform_info().os,
        )
    });
    let expected = if os == OperatingSystem::Mac {
        "⌘J"
    } else {
        "ctrl-J"
    };
    assert!(!recording);
    assert_eq!(keys.as_ref(), expected);
    click(cx, "shortcut-reset");
    assert_eq!(
        gallery.read_with(cx, |gallery, _| gallery.forms.keys.to_string()),
        secondary_k(),
    );
}

#[gpui::test]
fn enabled_probe_records_rendered_frames(cx: &mut TestAppContext) {
    frame_probe::init(Some(frame_probe::Destination::Stderr));
    cx.update(soxu_ui::init);
    let (gallery, cx) = cx.add_window_view(|window, cx| Gallery::new(window, cx, true));
    assert!(frame_probe::marker().is_some());
    for width in 0..8 {
        gallery.update(cx, |gallery, cx| {
            gallery.narrow = width % 2 == 0;
            cx.notify();
        });
        cx.run_until_parked();
    }
    assert!(frame_probe::cpu_average().is_some());
}

#[test]
fn frame_probe_accepts_flags_and_preserves_output_path() {
    assert_eq!(frame_destination(None), None);
    assert_eq!(frame_destination(Some(" off ".as_ref())), None);
    assert_eq!(
        frame_destination(Some("1".as_ref())),
        Some(frame_probe::Destination::Stderr)
    );
    assert_eq!(
        frame_destination(Some(" 采样.tsv ".as_ref())),
        Some(frame_probe::Destination::File(" 采样.tsv ".into()))
    );
}

#[gpui::test]
fn fifth_group_renders_icons_and_markdown_and_keeps_filters_aligned(cx: &mut TestAppContext) {
    assert_eq!(GALLERY_GROUP_COUNT, super::GALLERY_GROUPS.len());
    let (gallery, cx) = open(cx);
    for index in 1..GALLERY_GROUP_COUNT {
        group(&gallery, cx, index);
        assert_eq!(gallery.read_with(cx, |gallery, _| gallery.filter), index);
    }
    group(&gallery, cx, 4);
    assert!(
        cx.debug_bounds("wave-a2-brands").is_some(),
        "第 5 段必须渲染品牌图标分组"
    );
    assert!(
        cx.debug_bounds("wave-a2-markdown").is_some(),
        "第 5 段必须渲染 Markdown 分组"
    );
}

#[gpui::test]
fn skeleton_primitive_is_shown_in_gallery_motion_group(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 4);
    let sample = bounds(cx, "wave-a2-skeleton");
    assert!(sample.size.width > px(0.0), "骨架屏示例行应真实布局");
    let primary = bounds(cx, "gallery-skeleton-primary");
    assert_eq!(primary.size, gpui::size(px(160.0), px(12.0)));
    assert!(
        primary.left() >= sample.left() && primary.right() <= sample.right(),
        "骨架屏主条必须落在示例行内"
    );
    assert!(cx.debug_bounds("skeleton").is_some(), "骨架屏原语应绘制");
    // 减弱动效下保留占位、尺寸不变且不崩溃。
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.run_until_parked();
    let reduced = bounds(cx, "gallery-skeleton-primary");
    assert_eq!(reduced.size, primary.size);
    assert!(cx.debug_bounds("skeleton").is_some());
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.run_until_parked();
    assert_eq!(bounds(cx, "gallery-skeleton-primary").size, primary.size);
}
