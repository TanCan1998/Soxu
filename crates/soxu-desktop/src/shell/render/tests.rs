//! 只模拟宿主传入的辅助技术状态，验证输入舱的实际重绘与浮层布局。

use super::*;
use crate::composer::view::ComposerMenu;
use soxu_ui::redraw;

struct Host {
    composer: Entity<ComposerView>,
    a11y_active: bool,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        redraw::drawing(cx.entity_id());
        let viewport = window.viewport_size();
        let width = viewport.width.as_f32();
        let plan = crate::layout::LayoutPlan::for_width(width);
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_end()
            .child(mount_composer(
                &self.composer,
                ComposerGeometry::for_default_panels(width, &plan),
                viewport.height,
                self.a11y_active,
                cx,
            ))
    }
}

#[gpui::test]
fn composer_bypasses_cache_while_assistive_technology_is_active(cx: &mut gpui::TestAppContext) {
    cx.update(soxu_ui::init);
    let (host, cx) = cx.add_window_view(|window, cx| {
        let owner = cx.entity_id();
        Host {
            composer: cx.new(|cx| ComposerView::new(window, cx).with_cache_slot(owner)),
            a11y_active: false,
        }
    });
    let composer = host.read_with(cx, |host, _| host.composer.clone());
    // 让预绘制测得的真实高度回填到宿主后再记录基准。
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let frame = cx.debug_bounds("composer-frame");
    assert!(frame.is_some());

    for (menu, active, autocomplete, surface) in [
        (ComposerMenu::None, false, false, false),
        (ComposerMenu::None, true, false, false),
        (ComposerMenu::Plus, true, false, true),
        (ComposerMenu::Plus, false, false, true),
        (ComposerMenu::Permission, true, false, true),
        (ComposerMenu::Handoff, true, false, true),
        (ComposerMenu::Plus, true, true, false),
        (ComposerMenu::None, true, true, false),
        (ComposerMenu::None, false, true, false),
        (ComposerMenu::Stats, true, false, false),
        (ComposerMenu::Stats, false, false, false),
        (ComposerMenu::Stats, true, true, false),
        (ComposerMenu::None, true, false, false),
        (ComposerMenu::None, false, false, false),
        (ComposerMenu::Picker, true, false, false),
        (ComposerMenu::Picker, false, false, false),
        (ComposerMenu::Picker, true, true, false),
    ] {
        host.update(cx, |host, cx| {
            host.a11y_active = active;
            host.composer.update(cx, |view, cx| {
                if view.menu != menu {
                    view.toggle_menu(menu, cx);
                }
                view.autocomplete = autocomplete
                    .then(|| crate::composer::autocomplete::compute("#", &[]))
                    .flatten();
                cx.notify();
            });
            cx.notify();
        });
        cx.run_until_parked();

        // 连续只通知宿主，验证触发器与浮层的重绘不依赖输入舱自身失效。
        for _ in 0..2 {
            let parent_before = redraw::renders(host.entity_id());
            let before = redraw::renders(composer.entity_id());
            host.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            assert!(redraw::renders(host.entity_id()) > parent_before);
            assert_eq!(
                redraw::renders(composer.entity_id()) > before,
                active,
                "{menu:?} active={active} autocomplete={autocomplete}"
            );
        }
        assert_eq!(cx.debug_bounds("composer-frame"), frame, "{menu:?}");
        assert_eq!(
            cx.debug_bounds("composer-menu-surface").is_some(),
            surface,
            "{menu:?} active={active} autocomplete={autocomplete}"
        );
        assert_eq!(
            cx.debug_bounds("composer-picker-surface").is_some(),
            menu == ComposerMenu::Picker && !autocomplete,
            "{menu:?} active={active} autocomplete={autocomplete}"
        );
        assert_eq!(
            cx.debug_bounds("composer-stats-surface").is_some(),
            menu == ComposerMenu::Stats && !autocomplete,
            "{menu:?} active={active} autocomplete={autocomplete}"
        );
        assert_eq!(
            cx.debug_bounds("composer-autocomplete-surface").is_some(),
            autocomplete,
            "{menu:?} active={active}"
        );
    }
}
