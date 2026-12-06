//! 组件层回归测试：布局不重叠、模态焦点闭环、开关防重播与等分指示条。

use super::common::*;
use super::{Dialog, SettingRow, Toast, indicator_offset, should_toggle};
use gpui::{FocusHandle, IntoElement, Window, div, px};

#[gpui::test]
fn setting_row_keeps_label_and_fixed_control_disjoint(cx: &mut gpui::TestAppContext) {
    struct Fixture(f32);
    impl gpui::Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().w(px(self.0)).child(
                SettingRow::new("setting", "Theme and appearance with a long setting label")
                    .description("Description that wraps when the row is narrow")
                    .control(div().w(px(140.0)).h(px(32.0))),
            )
        }
    }
    let (fixture, cx) = cx.add_window_view(|_, _| Fixture(520.0));
    for width in [520.0, 216.0] {
        fixture.update(cx, |fixture, cx| {
            fixture.0 = width;
            cx.notify();
        });
        cx.run_until_parked();
        let label = cx.debug_bounds("setting-row-label:setting");
        let control = cx.debug_bounds("setting-row-control:setting");
        assert!(label.zip(control).is_some_and(|(label, control)| {
            label.right() <= control.left()
                && control.size.width == px(140.0)
                && control.right() <= px(width)
        }));
    }
}

#[gpui::test]
fn dialog_focuses_on_open_and_dismisses_only_for_escape_or_scrim(cx: &mut gpui::TestAppContext) {
    struct Host {
        open: bool,
        dismissed: usize,
        trigger: FocusHandle,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let host = cx.weak_entity();
            div().size_full().track_focus(&self.trigger).child(
                Dialog::new("modal")
                    .open(self.open)
                    .child(div().size(px(100.0)))
                    .on_dismiss(move |_, cx| {
                        let _ = host.update(cx, |host, cx| {
                            host.open = false;
                            host.dismissed += 1;
                            cx.notify();
                        });
                    }),
            )
        }
    }
    let (host, cx) = cx.add_window_view(|window, cx| {
        let trigger = cx.focus_handle();
        trigger.focus(window, cx);
        Host {
            open: false,
            dismissed: 0,
            trigger,
        }
    });
    let open = |host: &gpui::Entity<Host>, cx: &mut gpui::VisualTestContext| {
        host.update(cx, |host, cx| {
            host.open = true;
            cx.notify();
        });
        cx.run_until_parked();
        for _ in 0..2 {
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            cx.run_until_parked();
        }
    };
    open(&host, cx);
    let trigger = host.read_with(cx, |host, _| host.trigger.clone());
    let center = cx.update(|window, cx| {
        let focus = window.focused(cx).expect("弹窗打开应取得焦点");
        assert_ne!(focus, trigger);
        let size = window.viewport_size();
        gpui::point(size.width / 2.0, size.height / 2.0)
    });
    cx.simulate_click(center, gpui::Modifiers::default());
    assert_eq!(host.read_with(cx, |host, _| host.dismissed), 0);
    cx.simulate_keystrokes("escape");
    assert_eq!(host.read_with(cx, |host, _| host.dismissed), 1);
    cx.run_until_parked();
    assert!(cx.update(|window, _| trigger.is_focused(window)));

    open(&host, cx);
    cx.simulate_click(gpui::point(px(8.0), px(8.0)), gpui::Modifiers::default());
    assert_eq!(host.read_with(cx, |host, _| host.dismissed), 2);
}

#[test]
fn switch_only_emits_on_a_real_state_change() {
    assert!(should_toggle(None, true));
    assert!(!should_toggle(Some(true), true), "同值重播必须被拦下");
    assert!(should_toggle(Some(true), false));
}

#[test]
fn segmented_indicator_offsets_are_evenly_divided() {
    assert_eq!(indicator_offset(0, 3, px(300.0)), px(0.0));
    assert_eq!(indicator_offset(1, 3, px(300.0)), px(100.0));
    assert_eq!(indicator_offset(2, 3, px(300.0)), px(200.0));
    assert_eq!(indicator_offset(0, 0, px(300.0)), px(0.0), "空集合不得除零");
}

#[gpui::test]
fn dialog_keeps_an_inert_cover_during_the_exit_window(cx: &mut gpui::TestAppContext) {
    struct Host {
        open: bool,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Dialog::new("exit-modal")
                    .open(self.open)
                    .child(div().size(px(80.0))),
            )
        }
    }
    let (host, cx) = cx.add_window_view(|_, _| Host { open: true });
    cx.run_until_parked();
    assert!(cx.debug_bounds("soxu-dialog-panel").is_some());
    host.update(cx, |host, cx| {
        host.open = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("soxu-dialog-panel").is_some(),
        "退场窗口内面板必须仍然存在"
    );
    assert!(
        cx.debug_bounds("dialog-inert").is_some(),
        "退场窗口必须挂载 inert 遮罩阻断穿透"
    );
}

#[gpui::test]
fn dialog_and_toast_unmount_immediately_under_reduced_motion(cx: &mut gpui::TestAppContext) {
    struct Host {
        open: bool,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(Dialog::new("reduced-modal").open(self.open))
                .child(Toast::new("已保存", false).open(self.open))
        }
    }
    cx.update(|cx| cx.set_reduce_motion(true));
    let (host, cx) = cx.add_window_view(|_, _| Host { open: true });
    cx.run_until_parked();
    assert!(cx.debug_bounds("soxu-dialog-panel").is_some());
    assert!(cx.debug_bounds("toast-已保存").is_some());
    host.update(cx, |host, cx| {
        host.open = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("soxu-dialog-panel").is_none());
    assert!(cx.debug_bounds("dialog-inert").is_none());
    assert!(cx.debug_bounds("toast-已保存").is_none());
}

#[gpui::test]
fn toast_keeps_an_inert_cover_during_the_exit_window(cx: &mut gpui::TestAppContext) {
    struct Host {
        open: bool,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(Toast::new("已连接", false).open(self.open))
        }
    }
    let (host, cx) = cx.add_window_view(|_, _| Host { open: true });
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast-已连接").is_some());
    host.update(cx, |host, cx| {
        host.open = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("toast-已连接").is_some());
    assert!(cx.debug_bounds("toast-inert").is_some());
}
