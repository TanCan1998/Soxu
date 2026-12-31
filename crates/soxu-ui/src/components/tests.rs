//! 组件层回归测试：布局不重叠、模态焦点闭环、开关防重播与等分指示条。

use super::common::*;
use super::{Dialog, SettingRow, Sheet, Toast, indicator_offset, should_toggle};
use gpui::{FocusHandle, IntoElement, Window, div, point, px};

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
fn setting_row_stacked_places_content_below_and_scales_label_with_ui_size(
    cx: &mut gpui::TestAppContext,
) {
    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().w(px(420.0)).child(
                SettingRow::new("material", "表面材质")
                    .description("选择窗口表面材质与透叠效果")
                    .stacked()
                    .content(
                        div()
                            .debug_selector(|| "stacked-content".into())
                            .w_full()
                            .h(px(96.0)),
                    ),
            )
        }
    }
    cx.update(crate::init);
    let (host, cx) = cx.add_window_view(|_, _| Host);
    cx.run_until_parked();
    let label = cx
        .debug_bounds("setting-row-label:material")
        .expect("堆叠行标题");
    let content = cx.debug_bounds("stacked-content").expect("堆叠行扩展内容");
    assert!(
        content.top() >= label.bottom() - px(0.5),
        "扩展内容必须排在标题说明下方：label={label:?} content={content:?}"
    );
    assert!(
        content.left() <= label.left() + px(0.5) && content.right() >= label.right() - px(0.5),
        "堆叠行标题与内容都必须铺满整行：label={label:?} content={content:?}"
    );

    cx.update(|_, app| {
        crate::theme::typography::set(
            crate::theme::typography::TypographyConfig {
                ui_size_px: 17.0,
                ..Default::default()
            },
            app,
        );
    });
    host.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let scaled_label = cx
        .debug_bounds("setting-row-label:material")
        .expect("放大后堆叠行标题");
    assert!(
        scaled_label.size.height > label.size.height + px(0.5),
        "堆叠 SettingRow 标题必须随 ui_size_px 缩放：before={label:?} after={scaled_label:?}"
    );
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

#[gpui::test]
fn button_font_family_follows_global_ui_family(cx: &mut gpui::TestAppContext) {
    use crate::theme::tokens::typography::FONT_SANS;
    use crate::theme::typography::{self as typography_config, TypographyConfig};

    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().child(super::Button::new("font-button", "按钮"))
        }
    }
    let (host, cx) = cx.add_window_view(|_, _| Host);
    cx.run_until_parked();
    assert_eq!(
        super::button::last_rendered_button_family().as_deref(),
        Some(FONT_SANS),
        "默认态按钮字体族必须保持 FONT_SANS"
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
        super::button::last_rendered_button_family().as_deref(),
        Some("IBM Plex Sans"),
        "切换全局界面字体后按钮必须采用新的 ui_family"
    );
}

#[gpui::test]
fn popover_font_family_follows_global_ui_family(cx: &mut gpui::TestAppContext) {
    use crate::popup::{PopupState, PopupSurface};
    use crate::theme::tokens::typography::FONT_SANS;
    use crate::theme::typography::{self as typography_config, TypographyConfig};
    use gpui::AppContext as _;

    struct Host {
        state: gpui::Entity<PopupState>,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(PopupSurface::new(
                "font-popup",
                self.state.clone(),
                point(px(24.0), px(24.0)),
                gpui::size(px(160.0), px(120.0)),
                |_, _| div().size(px(120.0)).into_any_element(),
            ))
        }
    }
    let (host, cx) = cx.add_window_view(|_, cx| {
        let state = cx.new(PopupState::new);
        state.update(cx, |state, cx| state.open_at(None, None, cx));
        Host { state }
    });
    cx.run_until_parked();
    assert_eq!(
        PopupSurface::last_rendered_family().as_deref(),
        Some(FONT_SANS),
        "默认态浮层字体族必须保持 FONT_SANS"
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
        PopupSurface::last_rendered_family().as_deref(),
        Some("IBM Plex Sans"),
        "切换全局界面字体后浮层必须采用新的 ui_family"
    );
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

#[gpui::test]
fn sheet_panel_swallows_clicks_while_the_scrim_still_dismisses(cx: &mut gpui::TestAppContext) {
    struct Host {
        open: bool,
        dismissed: usize,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let host = cx.weak_entity();
            div().size_full().child(
                Sheet::new("sheet-test")
                    .open(self.open)
                    .width(240.0)
                    .pane(div().size_full())
                    .on_dismiss(move |_, cx| {
                        let _ = host.update(cx, |host, cx| {
                            host.dismissed += 1;
                            host.open = false;
                            cx.notify();
                        });
                    }),
            )
        }
    }
    let (host, cx) = cx.add_window_view(|_, _| Host {
        open: true,
        dismissed: 0,
    });
    cx.run_until_parked();
    let panel = cx.debug_bounds("sheet-panel").expect("抽屉面板必须渲染");
    cx.simulate_click(panel.center(), gpui::Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        host.read_with(cx, |host, _| host.dismissed),
        0,
        "点击面板内部不得关闭抽屉"
    );
    assert!(host.read_with(cx, |host, _| host.open));

    cx.simulate_click(point(px(4.0), px(4.0)), gpui::Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        host.read_with(cx, |host, _| host.dismissed),
        1,
        "点击遮罩必须关闭抽屉"
    );
    assert!(
        cx.debug_bounds("sheet-inert").is_some(),
        "退场窗口必须挂载 inert 遮罩"
    );
}

#[gpui::test]
fn sheet_renders_with_dialog_semantics_and_restores_focus(cx: &mut gpui::TestAppContext) {
    struct Host {
        open: bool,
        trigger: FocusHandle,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    div()
                        .size(px(40.0))
                        .track_focus(&self.trigger)
                        .debug_selector(|| "sheet-trigger".into()),
                )
                .child(
                    Sheet::new("sheet-focus")
                        .open(self.open)
                        .pane(div().size_full()),
                )
        }
    }
    let (host, cx) = cx.add_window_view(|window, cx| {
        let trigger = cx.focus_handle();
        trigger.focus(window, cx);
        Host {
            open: false,
            trigger,
        }
    });
    let trigger = host.read_with(cx, |host, _| host.trigger.clone());
    host.update(cx, |host, cx| {
        host.open = true;
        cx.notify();
    });
    cx.run_until_parked();
    for _ in 0..3 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("sheet-panel").is_some(), "抽屉必须渲染面板");
    host.update(cx, |host, cx| {
        host.open = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.update(|window, _| trigger.is_focused(window)),
        "关闭抽屉必须把焦点还给触发源"
    );
}

#[gpui::test]
fn dialog_flush_removes_default_padding_ring(cx: &mut gpui::TestAppContext) {
    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Dialog::new("flush-modal")
                    .flush()
                    .open(true)
                    .child(div().size(px(200.0)).debug_selector(|| "flush-body".into())),
            )
        }
    }
    cx.update(|cx| cx.set_reduce_motion(true));
    let (_host, cx) = cx.add_window_view(|_, _| Host);
    cx.run_until_parked();
    let panel = cx.debug_bounds("soxu-dialog-panel").expect("对话框面板");
    let body = cx.debug_bounds("flush-body").expect("对话框正文");
    assert!(
        body.left() - panel.left() <= px(2.0) && panel.right() - body.right() <= px(2.0),
        "flush 模式不得保留默认 20px 外框内边距：panel={panel:?} body={body:?}"
    );
    assert!(
        body.top() - panel.top() <= px(2.0) && panel.bottom() - body.bottom() <= px(2.0),
        "flush 模式上下也不得保留外框内边距：panel={panel:?} body={body:?}"
    );
}

#[gpui::test]
fn sheet_slides_out_and_fades_with_clock_driven_presence(cx: &mut gpui::TestAppContext) {
    struct Host {
        open: bool,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Sheet::new("sheet-slide")
                    .open(self.open)
                    .width(240.0)
                    .pane(div().size_full()),
            )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(false);
    });
    let window = cx.open_window(gpui::size(px(640.0), px(480.0)), |_, _| Host { open: true });
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    visual.run_until_parked();
    let early = visual
        .debug_bounds("sheet-panel")
        .expect("入场面板必须存在");
    let clock = cx.executor();
    let advance = |visual: &mut gpui::VisualTestContext, ms| {
        clock.advance_clock(std::time::Duration::from_millis(ms));
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
    };
    advance(visual, super::sheet::SHEET_ENTER_MS + 1);
    let settled = visual
        .debug_bounds("sheet-panel")
        .expect("入场收敛后仍存在");
    assert!(
        early.left() > settled.left() + px(120.0),
        "入场面板应从右侧滑入：early={early:?} settled={settled:?}"
    );
    window
        .update(cx, |host, _, cx| {
            host.open = false;
            cx.notify();
        })
        .expect("关闭抽屉");
    visual.run_until_parked();
    advance(visual, 80);
    let leaving = visual
        .debug_bounds("sheet-panel")
        .expect("退场窗口保留面板");
    assert!(
        visual.debug_bounds("sheet-inert").is_some(),
        "退场态必须 inert"
    );
    assert!(leaving.left() > settled.left(), "退场面板应向右滑出");
    advance(visual, super::sheet::SHEET_EXIT_MS);
    assert!(
        visual.debug_bounds("sheet-panel").is_none(),
        "退场结束即卸载"
    );
}

#[gpui::test]
fn dialog_default_padding_is_twenty_pixels(cx: &mut gpui::TestAppContext) {
    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Dialog::new("dialog-pad-20").open(true).child(
                    div()
                        .size(px(200.0))
                        .debug_selector(|| "dialog-pad-body".into()),
                ),
            )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_host, cx) = cx.add_window_view(|_, _| Host);
    cx.run_until_parked();
    let panel = cx.debug_bounds("soxu-dialog-panel").expect("对话框面板");
    let body = cx.debug_bounds("dialog-pad-body").expect("对话框正文");
    let inset = body.left() - panel.left();
    assert!(
        inset >= px(19.0) && inset <= px(22.0),
        "默认外框内边距必须升级为 20px：panel={panel:?} body={body:?} inset={inset:?}"
    );
}

#[gpui::test]
fn dialog_scales_and_translates_during_entrance(cx: &mut gpui::TestAppContext) {
    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Dialog::new("dialog-motion")
                    .open(true)
                    .child(div().size(px(200.0)).h(px(120.0))),
            )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(false);
    });
    let window = cx.open_window(gpui::size(px(800.0), px(600.0)), |_, _| Host);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    visual.run_until_parked();
    let early = visual.debug_bounds("soxu-dialog-panel").expect("入场面板");
    let clock = cx.executor();
    clock.advance_clock(std::time::Duration::from_millis(
        super::dialog::DIALOG_ENTER_MS + 40,
    ));
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    visual.run_until_parked();
    let settled = visual.debug_bounds("soxu-dialog-panel").expect("稳定面板");
    assert!(
        early.size.width < settled.size.width,
        "入场应有微缩放：early={early:?} settled={settled:?}"
    );
    assert!(
        early.top() > settled.top(),
        "入场应有微位移：early={early:?} settled={settled:?}"
    );
}

#[gpui::test]
fn shared_dialog_switching_width_after_close_is_not_clipped_by_stale_natural_size(
    cx: &mut gpui::TestAppContext,
) {
    struct Host {
        open: bool,
        width: f32,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Dialog::new("workbench-modal").open(self.open).child(
                    div()
                        .debug_selector(|| "shared-dialog-body".into())
                        .w(px(self.width))
                        .h(px(160.0)),
                ),
            )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(false);
    });
    let window = cx.open_window(gpui::size(px(1000.0), px(700.0)), |_, _| Host {
        open: true,
        width: 480.0,
    });
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let clock = cx.executor();
    let advance = |visual: &mut gpui::VisualTestContext, ms| {
        clock.advance_clock(std::time::Duration::from_millis(ms));
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
    };
    advance(visual, super::dialog::DIALOG_ENTER_MS + 1);
    let first = visual
        .debug_bounds("shared-dialog-body")
        .expect("第一个模态正文");
    assert_eq!(first.size.width, px(480.0));

    window
        .update(cx, |host, _, cx| {
            host.open = false;
            cx.notify();
        })
        .expect("关闭第一个模态");
    visual.run_until_parked();
    advance(visual, super::dialog::DIALOG_EXIT_MS + 1);
    assert!(
        visual.debug_bounds("soxu-dialog-panel").is_none(),
        "退场结束应卸载旧模态"
    );

    window
        .update(cx, |host, _, cx| {
            host.width = 580.0;
            host.open = true;
            cx.notify();
        })
        .expect("打开第二个模态");
    visual.run_until_parked();
    advance(visual, 30);
    let second = visual
        .debug_bounds("shared-dialog-body")
        .expect("第二个模态正文");
    assert_eq!(
        second.size.width,
        px(580.0),
        "共享模态切换到更宽内容时不得被上一次实测尺寸裁切：{second:?}"
    );
}

#[gpui::test]
fn toast_close_sits_inside_card_without_stealing_focus_and_slides_out(
    cx: &mut gpui::TestAppContext,
) {
    use std::cell::Cell;
    use std::rc::Rc;

    struct Host {
        open: bool,
        trigger: FocusHandle,
        closed: Rc<Cell<usize>>,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let host = cx.weak_entity();
            let closed = self.closed.clone();
            div().size_full().track_focus(&self.trigger).child(
                Toast::new("已保存", false)
                    .open(self.open)
                    .on_close(move |_, cx| {
                        closed.set(closed.get() + 1);
                        let _ = host.update(cx, |host, cx| {
                            host.open = false;
                            cx.notify();
                        });
                    }),
            )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(false);
    });
    let closed = Rc::new(Cell::new(0));
    let closed_for_host = closed.clone();
    let window = cx.open_window(gpui::size(px(600.0), px(400.0)), move |window, cx| {
        let trigger = cx.focus_handle();
        trigger.focus(window, cx);
        Host {
            open: true,
            trigger,
            closed: closed_for_host.clone(),
        }
    });
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let clock = cx.executor();
    let advance = |visual: &mut gpui::VisualTestContext, ms| {
        clock.advance_clock(std::time::Duration::from_millis(ms));
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
    };
    advance(visual, super::toast::TOAST_ENTER_MS + 1);
    let card = visual.debug_bounds("toast-已保存").expect("Toast 卡片");
    let close = visual
        .debug_bounds("toast-已保存-close")
        .expect("内置关闭键");
    assert!(
        close.left() >= card.left()
            && close.right() <= card.right()
            && close.top() >= card.top()
            && close.bottom() <= card.bottom(),
        "关闭键必须位于卡片内部：close={close:?} card={card:?}"
    );
    let trigger = window
        .update(cx, |host, _, _| host.trigger.clone())
        .expect("触发器可读");
    assert!(
        window
            .update(cx, |_, window, _| trigger.is_focused(window))
            .expect("窗口可读"),
        "初始焦点在触发器"
    );
    visual.simulate_click(close.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    assert_eq!(closed.get(), 1, "点击关闭键必须回调宿主");
    assert!(
        window
            .update(cx, |_, window, _| trigger.is_focused(window))
            .expect("窗口可读"),
        "点击关闭键不得抢走焦点"
    );
    let leaving = visual
        .debug_bounds("toast-已保存")
        .expect("退场窗口保留卡片");
    assert!(
        visual.debug_bounds("toast-inert").is_some(),
        "退场态必须 inert"
    );
    advance(visual, 75);
    let mid = visual.debug_bounds("toast-已保存").expect("退场中段仍保留");
    assert!(
        mid.top() > leaving.top(),
        "退场应向下微移：leaving={leaving:?} mid={mid:?}"
    );
    advance(visual, super::toast::TOAST_EXIT_MS);
    assert!(
        visual.debug_bounds("toast-已保存").is_none(),
        "退场收敛后必须卸载"
    );
}

#[gpui::test]
fn two_toasts_with_same_message_and_close_label_dismiss_independently(
    cx: &mut gpui::TestAppContext,
) {
    use std::cell::Cell;
    use std::rc::Rc;

    struct Host {
        open_a: bool,
        open_b: bool,
        closed_a: Rc<Cell<usize>>,
        closed_b: Rc<Cell<usize>>,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let host = cx.weak_entity();
            let closed_a = self.closed_a.clone();
            let closed_b = self.closed_b.clone();
            let host_a = host.clone();
            let host_b = host;
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    Toast::new("同文案", false)
                        .id("toast-a")
                        .open(self.open_a)
                        .on_close(move |_, cx| {
                            closed_a.set(closed_a.get() + 1);
                            let _ = host_a.update(cx, |host, cx| {
                                host.open_a = false;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    Toast::new("同文案", false)
                        .id("toast-b")
                        .open(self.open_b)
                        .on_close(move |_, cx| {
                            closed_b.set(closed_b.get() + 1);
                            let _ = host_b.update(cx, |host, cx| {
                                host.open_b = false;
                                cx.notify();
                            });
                        }),
                )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let closed_a = Rc::new(Cell::new(0));
    let closed_b = Rc::new(Cell::new(0));
    let (host, visual) = cx.add_window_view(|_, _| Host {
        open_a: true,
        open_b: true,
        closed_a: closed_a.clone(),
        closed_b: closed_b.clone(),
    });
    visual.run_until_parked();
    let close_a = visual.debug_bounds("toast-a-close").expect("第一条关闭键");
    visual.simulate_click(close_a.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    assert_eq!(
        host.read_with(visual, |host, _| (host.open_a, host.open_b)),
        (false, true),
        "点击第一条关闭键只应关闭第一条"
    );
    assert_eq!((closed_a.get(), closed_b.get()), (1, 0));
    assert!(visual.debug_bounds("toast-a").is_none());
    assert!(visual.debug_bounds("toast-b").is_some());
    let close_b = visual.debug_bounds("toast-b-close").expect("剩余关闭键");
    visual.simulate_click(close_b.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    assert_eq!(
        host.read_with(visual, |host, _| (host.open_a, host.open_b)),
        (false, false),
        "第二条关闭键应独立生效"
    );
    assert_eq!((closed_a.get(), closed_b.get()), (1, 1));
    assert!(visual.debug_bounds("toast-b").is_none());
}

#[gpui::test]
fn hover_expand_dock_animates_horizontal_expansion_and_keeps_idle_static(
    cx: &mut gpui::TestAppContext,
) {
    use super::HoverExpandDock;

    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(
                HoverExpandDock::new("dock-motion", Icon::LayoutGrid, "工具").child(
                    div()
                        .w(px(80.0))
                        .h(px(28.0))
                        .debug_selector(|| "dock-child".into()),
                ),
            )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(false);
    });
    let window = cx.open_window(gpui::size(px(400.0), px(120.0)), |_, _| Host);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("dock-child").is_none(),
        "收起态不挂子控件"
    );
    let collapsed_bounds = visual.debug_bounds("dock-clip").expect("坞裁剪层");
    let collapsed = collapsed_bounds.size.width;
    visual.simulate_mouse_move(collapsed_bounds.center(), None, gpui::Modifiers::none());
    visual.run_until_parked();
    let clock = cx.executor();
    let advance = |visual: &mut gpui::VisualTestContext, ms| {
        clock.advance_clock(std::time::Duration::from_millis(ms));
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
    };
    advance(visual, 45);
    advance(visual, 60);
    let mid = visual
        .debug_bounds("dock-clip")
        .expect("展开过渡中")
        .size
        .width;
    advance(visual, 220);
    let full = visual
        .debug_bounds("dock-clip")
        .expect("展开完成")
        .size
        .width;
    assert!(full > collapsed, "展开后宽度必须大于触发键：{full:?}");
    assert!(
        mid > collapsed && mid < full,
        "220ms 横展过渡必须产出中间宽度：collapsed={collapsed:?} mid={mid:?} full={full:?}"
    );
    assert!(
        visual.debug_bounds("dock-child").is_some(),
        "展开后子控件可见"
    );
    for _ in 0..3 {
        let pending = visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
        assert_eq!(pending, 0, "动画收敛后空闲帧不得继续请求补帧");
    }
    visual.simulate_mouse_move(
        gpui::point(px(390.0), px(110.0)),
        None,
        gpui::Modifiers::none(),
    );
    visual.run_until_parked();
    advance(visual, 165);
    advance(visual, 60);
    let closing = visual
        .debug_bounds("dock-clip")
        .expect("收起过渡中")
        .size
        .width;
    assert!(
        closing < full && closing > collapsed,
        "收起过渡必须平滑回收：closing={closing:?} full={full:?} collapsed={collapsed:?}"
    );
    advance(visual, 220);
    assert!(
        visual.debug_bounds("dock-child").is_none(),
        "收起后卸载子控件"
    );
}

#[gpui::test]
fn icon_button_sun_moon_rotation_runs_280ms_and_snaps_when_reduced(cx: &mut gpui::TestAppContext) {
    use super::IconButton;

    struct Host {
        icon: Icon,
    }
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(IconButton::new("theme-icon", self.icon, "切换主题"))
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(false);
    });
    let window = cx.open_window(gpui::size(px(200.0), px(100.0)), |_, _| Host {
        icon: Icon::Sun,
    });
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    assert_eq!(
        visual.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "首帧静态图标不得请求动画帧"
    );
    window
        .update(cx, |host, _, cx| {
            host.icon = Icon::Moon;
            cx.notify();
        })
        .expect("窗口可更新");
    visual.run_until_parked();
    assert_eq!(
        visual.update(|window, cx| window.simulate_next_frame(cx)),
        1,
        "Sun→Moon 必须启动 280ms 旋变帧"
    );
    visual.run_until_parked();
    let clock = cx.executor();
    clock.advance_clock(std::time::Duration::from_millis(140));
    assert!(
        visual.update(|window, cx| window.simulate_next_frame(cx)) > 0,
        "280ms 中途仍应继续动画"
    );
    visual.run_until_parked();
    clock.advance_clock(std::time::Duration::from_millis(200));
    visual.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    visual.run_until_parked();
    assert_eq!(
        visual.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "280ms 结束后回归静态、不再请求帧"
    );
    cx.update(|cx| cx.set_reduce_motion(true));
    window
        .update(cx, |host, _, cx| {
            host.icon = Icon::Sun;
            cx.notify();
        })
        .expect("窗口可更新");
    visual.run_until_parked();
    assert_eq!(
        visual.update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "减弱动效下 Sun↔Moon 必须立即切换、零补帧"
    );
}

#[gpui::test]
fn hover_expand_dock_panel_below_keeps_eight_pixel_gap(cx: &mut gpui::TestAppContext) {
    use super::HoverExpandDock;

    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().flex().justify_end().child(
                HoverExpandDock::new("dock-below", Icon::LayoutGrid, "工具")
                    .panel_below()
                    .locked(true)
                    .child(
                        div()
                            .w(px(96.0))
                            .h(px(28.0))
                            .debug_selector(|| "dock-below-child".into()),
                    ),
            )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let window = cx.open_window(gpui::size(px(320.0), px(200.0)), |_, _| Host);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    let clip = visual.debug_bounds("dock-clip").expect("坞裁剪层");
    let panel = visual.debug_bounds("dock-panel").expect("下方展开面板");
    let child = visual.debug_bounds("dock-below-child").expect("展开子项");
    let gap = panel.top() - (clip.top() + px(28.0));
    assert!(
        gap >= px(7.5) && gap <= px(8.5),
        "panel_below 触发键与下方展开面板必须留 8px 呼吸间距：clip={clip:?} panel={panel:?} gap={gap:?}"
    );
    assert!(
        child.top() >= panel.top() && child.bottom() <= panel.bottom(),
        "展开子项必须位于下方浮层面板内部：panel={panel:?} child={child:?}"
    );
    // 包装层只做布局/锚定/裁切，不得再额外绘制表面或加内边距：其边界必须紧贴调用方内容，
    // 否则会与外层浮层的背景、边框、圆角、阴影叠出双层外圈。
    assert!(
        (child.left() - panel.left()).abs() <= px(0.5)
            && (child.right() - panel.right()).abs() <= px(0.5)
            && (child.top() - panel.top()).abs() <= px(0.5)
            && (child.bottom() - panel.bottom()).abs() <= px(0.5),
        "panel_below 包装层不得加内边距或外扩：panel={panel:?} child={child:?}"
    );
}

#[gpui::test]
fn segmented_uses_38px_outer_height_contract(cx: &mut gpui::TestAppContext) {
    use super::Segmented;

    struct Host;
    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .w(px(240.0))
                    .debug_selector(|| "seg-wrap".into())
                    .child(Segmented::new(
                        "seg-height",
                        ["浅色", "深色", "系统"],
                        2,
                        px(240.0),
                    )),
            )
        }
    }
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_, visual) = cx.add_window_view(|_, _| Host);
    visual.run_until_parked();
    let wrap = visual.debug_bounds("seg-wrap").expect("分段控件外框");
    let thumb = visual
        .debug_bounds("segmented-thumb")
        .expect("分段选中滑块");
    assert_eq!(wrap.size.height, px(38.0));
    assert_eq!(thumb.size.height, px(30.0));
    assert_eq!(thumb.top() - wrap.top(), px(4.0));
    assert_eq!(wrap.bottom() - thumb.bottom(), px(4.0));
    assert_eq!(wrap.right() - thumb.right(), px(4.0));
}
