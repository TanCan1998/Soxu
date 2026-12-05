use gpui::{
    Bounds, Entity, EntityInputHandler as _, Focusable as _, Modifiers, Pixels, TestAppContext,
    VisualTestContext, point,
};
use soxu_ui::{Palette, ThemeMode, frame_probe, px, theme::state};

use super::{Gallery, NARROW_WIDTH, frame_destination, secondary_k};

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
    let filter = bounds(cx, "gallery-filter");
    cx.simulate_click(
        point(
            filter.left() + filter.size.width * ((index as f32 + 0.5) / 4.0),
            filter.center().y,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert_eq!(gallery.read_with(cx, |gallery, _| gallery.filter), index);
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
    }
}

#[gpui::test]
fn narrow_filter_and_frame_probe_keep_preview_usable(cx: &mut TestAppContext) {
    let (gallery, cx) = open(cx);
    group(&gallery, cx, 1);
    assert!(cx.debug_bounds("gallery-forms").is_none());
    let regular_button = bounds(cx, "long-button").size.width;
    let regular_badge = bounds(cx, "long-badge").size.width;
    let widths = bounds(cx, "gallery-width");
    cx.simulate_click(
        point(widths.right() - px(32.0), widths.center().y),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert!(gallery.read_with(cx, |gallery, _| gallery.narrow));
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
    assert!(gallery.read_with(cx, |gallery, _| {
        !gallery.forms.recording && gallery.forms.keys.to_ascii_lowercase().ends_with('j')
    }));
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
