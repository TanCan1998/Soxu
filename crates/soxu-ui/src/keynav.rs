//! 统一 Tab 停靠、键盘可见焦点和不抢占修饰键组合的激活方式。

use std::rc::Rc;

use gpui::{
    AccessibleAction, App, Context, Div, FocusHandle, Hsla, InteractiveElement, KeyDownEvent,
    Modifiers, Stateful, StatefulInteractiveElement, Styled, Window,
};

pub trait KeyStop: StatefulInteractiveElement {
    fn key_stop(self, ring: Hsla) -> Self {
        self.tab_index(0)
            .focus_visible(move |style| style.border_color(ring))
    }
}

impl<T: StatefulInteractiveElement> KeyStop for T {}

pub fn is_activation(key: &str, modifiers: Modifiers) -> bool {
    !modifiers.modified() && matches!(key, "enter" | "space")
}

pub trait ActivationExt: Sized {
    fn on_activation<E: 'static>(
        self,
        cx: &mut Context<E>,
        activate: impl Fn(&mut E, &mut Window, &mut Context<E>) + 'static,
    ) -> Self;

    fn on_activate(self, activate: impl Fn(&mut Window, &mut App) + 'static) -> Self;
}

impl ActivationExt for Stateful<Div> {
    fn on_activation<E: 'static>(
        self,
        cx: &mut Context<E>,
        activate: impl Fn(&mut E, &mut Window, &mut Context<E>) + 'static,
    ) -> Self {
        let entity = cx.weak_entity();
        self.on_activate(move |window, cx| {
            let _ = entity.update(cx, |state, cx| activate(state, window, cx));
        })
    }

    fn on_activate(self, activate: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        let activate = Rc::new(activate);
        let click = activate.clone();
        let keyboard = activate.clone();
        self.on_click(move |_, window, cx| {
            click(window, cx);
            cx.stop_propagation();
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if is_activation(&event.keystroke.key, event.keystroke.modifiers) {
                if !event.is_held {
                    keyboard(window, cx);
                }
                // 阻止 GPUI 在释放该键时再合成一个 Click。
                cx.stop_propagation();
            }
        })
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            activate(window, cx)
        })
    }
}

/// 沿当前窗口的 Tab 顺序移动，只接受模态框内的目标；没有可停靠子项时留在根。
pub fn step_within(scope: &FocusHandle, forward: bool, window: &mut Window, cx: &mut App) {
    let start = window.focused(cx);
    for _ in 0..512 {
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        if scope.contains_focused(window, cx) {
            return;
        }
        if window.focused(cx) == start {
            break;
        }
    }
    window.focus(scope, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bare_activation_keys_are_handled() {
        assert!(is_activation("enter", Modifiers::default()));
        assert!(is_activation("space", Modifiers::default()));
        assert!(!is_activation(
            "enter",
            Modifiers {
                shift: true,
                ..Default::default()
            }
        ));
        assert!(!is_activation(
            "enter",
            Modifiers {
                control: true,
                ..Default::default()
            }
        ));
        assert!(!is_activation("tab", Modifiers::default()));
    }
}
