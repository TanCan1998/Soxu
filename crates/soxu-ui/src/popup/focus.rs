//! 浮层焦点收放：打开两帧后取焦、关闭后精准还焦。

use gpui::{App, FocusHandle, Window};

/// 两帧后再取焦：首帧完成布局，第二帧焦点才稳定落在浮层内部。
///
/// 首帧布局尚未提交时 `FocusHandle::is_rendered` 为假，直接取焦会被丢弃；因此固定
/// 等待两帧，并在真正取焦前复核「已渲染且尚未持有焦点」，避免抢走浮层内部输入框的焦点。
pub fn focus_after_layout(focus: FocusHandle, window: &mut Window) {
    focus_after_layout_if(focus, window, |_| true);
}

/// 退场中仍可能渲染目标；两帧后必须同时确认其所属层仍打开。
pub(crate) fn focus_after_layout_if(
    focus: FocusHandle,
    window: &mut Window,
    active: impl FnOnce(&App) -> bool + 'static,
) {
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, cx| {
            if active(cx) && focus.is_rendered(window) && !focus.contains_focused(window, cx) {
                focus.focus(window, cx);
            }
        });
    });
}

/// 关闭浮层后把焦点还给触发源；触发源已销毁或不可渲染时保持当前焦点不变。
pub fn restore_focus(focus: Option<&FocusHandle>, window: &mut Window, cx: &mut App) {
    if let Some(focus) = focus
        && focus.is_rendered(window)
    {
        focus.focus(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _,
        div, px,
    };

    struct Host {
        first: FocusHandle,
        second: FocusHandle,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(div().size(px(10.0)).track_focus(&self.first))
                .child(div().size(px(10.0)).track_focus(&self.second))
        }
    }

    #[gpui::test]
    fn focus_lands_after_two_frames_from_a_real_fixture(cx: &mut gpui::TestAppContext) {
        let (host, cx) = cx.add_window_view(|window, cx| {
            let first = cx.focus_handle();
            let second = cx.focus_handle();
            first.focus(window, cx);
            Host { first, second }
        });
        let target = host.read_with(cx, |host, _| host.second.clone());
        cx.update(|window, _cx| focus_after_layout(target.clone(), window));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert!(cx.update(|window, _| target.is_focused(window)));
    }

    #[gpui::test]
    fn restore_focus_returns_to_the_trigger(cx: &mut gpui::TestAppContext) {
        let (host, cx) = cx.add_window_view(|window, cx| {
            let first = cx.focus_handle();
            let second = cx.focus_handle();
            first.focus(window, cx);
            Host { first, second }
        });
        let (first, second) =
            host.read_with(cx, |host, _| (host.first.clone(), host.second.clone()));
        cx.update(|window, cx| {
            second.focus(window, cx);
            restore_focus(Some(&first), window, cx);
        });
        assert!(cx.update(|window, _| first.is_focused(window)));
    }
}
