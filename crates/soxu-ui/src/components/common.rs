//! 组件子模块共享的私有原语：稳定焦点、真实按压态、处理器别名与共享导入。

#![allow(unused_imports)]

pub(crate) use std::rc::Rc;

pub(crate) use gpui::{
    AnyElement, App, Div, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, transparent_black,
};

pub(crate) use crate::a11y::A11yExt;
pub(crate) use crate::assets::Icon;
pub(crate) use crate::keynav;
pub(crate) use crate::keynav::{ActivationExt, KeyStop};
pub(crate) use crate::theme::{Palette, state, tokens};

pub(crate) struct Press {
    pub(crate) pressed: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) last_toggle: Option<bool>,
    _subscriptions: [gpui::Subscription; 2],
}

/// 每个控件持有稳定焦点，并在焦点或窗口激活丢失时清除按压。
pub(crate) fn control_state(
    id: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Entity<Press> {
    control_state_with_focus(id, None, window, cx)
}

pub(crate) fn control_state_with_focus(
    id: &ElementId,
    focus: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Entity<Press> {
    window.use_keyed_state(id.clone(), cx, |window, cx| {
        let focus = focus.unwrap_or_else(|| cx.focus_handle());
        let blur = cx.on_blur(&focus, window, |state: &mut Press, _, cx| {
            state.set_pressed(false, cx)
        });
        let activation = cx.observe_window_activation(window, |state: &mut Press, window, cx| {
            if !window.is_window_active() {
                state.set_pressed(false, cx);
            }
        });
        Press {
            pressed: false,
            focus,
            last_toggle: None,
            _subscriptions: [blur, activation],
        }
    })
}

impl Press {
    fn set_pressed(&mut self, pressed: bool, cx: &mut gpui::Context<Self>) {
        if self.pressed != pressed {
            self.pressed = pressed;
            cx.notify();
        }
    }
}

pub(crate) fn pressable(
    control: Stateful<Div>,
    state: &gpui::Entity<Press>,
    ring: Hsla,
    disabled: bool,
) -> Stateful<Div> {
    if disabled {
        return control.tab_stop(false).a11y_disabled(true);
    }
    let down = state.downgrade();
    let up = down.clone();
    let outside = down.clone();
    control
        .key_stop(ring)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            let _ = down.update(cx, |state, cx| {
                state.focus.focus(window, cx);
                state.set_pressed(true, cx);
            });
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            let _ = up.update(cx, |state, cx| state.set_pressed(false, cx));
        })
        .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
            let _ = outside.update(cx, |state, cx| state.set_pressed(false, cx));
        })
}

pub(crate) fn focused_control_selector(focus: &FocusHandle, window: &Window) -> String {
    if focus.is_focused(window) {
        "focused-control".into()
    } else {
        String::new()
    }
}
pub(crate) type ClickHandler = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub(crate) type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub(crate) type RecordHandler = Rc<dyn Fn(Option<gpui::Keystroke>, &mut Window, &mut App)>;
/// 便于在 `Stateful<Div>` 上继续链式调用。
pub type Boxed = Div;

/// 统一的按压双路径清理（供需要自定义元素的宿主复用）。
pub fn release(pressed: &mut bool) -> bool {
    crate::press::release_pressed(pressed)
}

#[allow(dead_code)]
fn _assert_stateful(_: Stateful<Div>) {}
