use super::*;
use gpui::{AppContext as _, size};
use std::time::Duration;
fn bounds() -> Bounds<Pixels> {
    Bounds::new(gpui::point(px(10.0), px(10.0)), size(px(40.0), px(24.0)))
}
fn state(cx: &mut gpui::TestAppContext) -> Entity<PopupState> {
    cx.new(PopupState::new)
}
#[gpui::test]
fn trigger_click_toggles_once_and_never_reopens_while_leaving(cx: &mut gpui::TestAppContext) {
    let state = state(cx);
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state.on_trigger_click(
            Some(bounds()),
            None,
            cx
        ))),
        ToggleOutcome::Opened
    );
    assert!(cx.update(|app| state.read(app).is_open()));
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state.on_trigger_click(
            Some(bounds()),
            None,
            cx
        ))),
        ToggleOutcome::Closing
    );
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state.on_trigger_click(
            Some(bounds()),
            None,
            cx
        ))),
        ToggleOutcome::AlreadyClosing,
        "退场中再次点击不得重新打开（消灭关了又闪开）"
    );
    assert!(!cx.update(|app| state.read(app).is_open()));
}
#[gpui::test]
fn outside_click_is_exempt_inside_the_trigger_rect(cx: &mut gpui::TestAppContext) {
    let state = state(cx);
    cx.update(|app| state.update(app, |state, cx| state.open_at(Some(bounds()), None, cx)));
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state
            .dismiss_on_outside(gpui::point(px(20.0), px(20.0)), cx))),
        DismissOutcome::TriggerExempt
    );
    assert!(cx.update(|app| state.read(app).is_open()));
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state
            .dismiss_on_outside(gpui::point(px(200.0), px(200.0)), cx))),
        DismissOutcome::Dismissed
    );
}
#[gpui::test]
fn ime_composition_swallows_enter_and_escape(cx: &mut gpui::TestAppContext) {
    let state = state(cx);
    cx.update(|app| {
        state.update(app, |state, cx| {
            state.open_at(None, None, cx);
            state.set_ime_marked(true);
        })
    });
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Enter, cx))),
        KeyOutcome::Ignored
    );
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Escape, cx))),
        KeyOutcome::Ignored
    );
    assert!(cx.update(|app| state.read(app).is_open()));
}
#[gpui::test]
fn escape_is_two_stage_when_a_search_field_is_present(cx: &mut gpui::TestAppContext) {
    let state = state(cx);
    cx.update(|app| {
        state.update(app, |state, cx| {
            state.open_at(None, None, cx);
            state.set_has_search(true);
        })
    });
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Escape, cx))),
        KeyOutcome::Handled
    );
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Escape, cx))),
        KeyOutcome::Dismissed
    );
}
#[gpui::test]
fn reduced_motion_unmounts_on_the_first_frame(cx: &mut gpui::TestAppContext) {
    let state = state(cx);
    cx.update(|app| {
        state.update(app, |state, cx| {
            state.open_at(None, None, cx);
            state.begin_close(cx);
        })
    });
    let now = Instant::now();
    assert_eq!(
        cx.update(|app| state.read(app).phase(now, true)),
        PopupPhase::Closed
    );
}
#[gpui::test]
fn leaving_frames_ignore_keys_until_settled(cx: &mut gpui::TestAppContext) {
    let state = state(cx);
    cx.update(|app| {
        state.update(app, |state, cx| {
            state.open_at(None, None, cx);
            state.begin_close(cx);
        })
    });
    let now = Instant::now();
    assert!(matches!(
        cx.update(|app| state.read(app).phase(now, false)),
        PopupPhase::Leaving(_)
    ));
    assert_eq!(
        cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Enter, cx))),
        KeyOutcome::Ignored,
        "退场帧不得二次触发"
    );
    let settled = now + Duration::from_millis(POPUP_EXIT_MS + 1);
    assert_eq!(
        cx.update(|app| state.read(app).phase(settled, false)),
        PopupPhase::Closed
    );
}
#[gpui::test]
fn active_popover_slot_closes_the_previous_panel_but_keeps_submenus(cx: &mut gpui::TestAppContext) {
    let first = state(cx);
    let second = state(cx);
    let submenu = state(cx);
    cx.update(|app| {
        first.update(app, |state, cx| state.open_at(None, None, cx));
        activate_popover(app, &first);
        second.update(app, |state, cx| state.open_at(None, None, cx));
        activate_popover(app, &second);
    });
    assert!(
        !cx.update(|app| first.read(app).is_open()),
        "打开新浮层必须关闭上一个非模态浮层"
    );
    let second_id = cx.update(|app| second.read(app).parent());
    assert_eq!(second_id, None);
    let parent_id = second.entity_id();
    cx.update(|app| {
        submenu.update(app, |state, cx| {
            state.open_at(None, None, cx);
            state.set_parent(Some(parent_id));
        });
        activate_popover(app, &submenu);
    });
    assert!(
        cx.update(|app| second.read(app).is_open()),
        "合法父子 Submenu 不得被单活互斥关掉"
    );
}
#[rustfmt::skip]
thread_local! { static RENDERED_POPUP_FAMILY: std::cell::RefCell<Option<SharedString>> = const { std::cell::RefCell::new(None) }; }

#[test]
fn popup_radius_tiers_follow_design_tokens() {
    assert_eq!(PopupRadius::default(), PopupRadius::Sm);
    assert_eq!(PopupRadius::Sm.px(), px(tokens::radius::RADIUS_SM_PX));
    assert_eq!(PopupRadius::Md.px(), px(tokens::radius::RADIUS_MD_PX));
    assert_eq!(PopupRadius::Lg.px(), px(tokens::radius::RADIUS_LG_PX));
    assert_eq!(PopupRadius::Sm.px(), px(8.0));
    assert_eq!(PopupRadius::Md.px(), px(12.0));
    assert_eq!(PopupRadius::Lg.px(), px(18.0));
}
#[rustfmt::skip]
pub(super) fn record_rendered_family(family: &SharedString) { RENDERED_POPUP_FAMILY.with_borrow_mut(|slot| *slot = Some(family.clone())); }

#[rustfmt::skip]
impl PopupSurface { pub(crate) fn last_rendered_family() -> Option<String> { RENDERED_POPUP_FAMILY.with_borrow(|slot| slot.as_ref().map(ToString::to_string)) } }
