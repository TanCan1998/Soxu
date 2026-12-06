//! 开关：宿主控制值，弹簧滑块，`LAST_TOGGLE` 防重播。

use super::common::*;
use gpui::AnimationExt as _;

/// 开关防重播：只有目标状态与上次派发不同才回调。
pub fn should_toggle(last: Option<bool>, next: bool) -> bool {
    last != Some(next)
}
/// 由宿主控制开关值，并为辅助技术提供名称和状态。
#[derive(gpui::IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    on: bool,
    disabled: bool,
    toggle: Option<ToggleHandler>,
}

impl Switch {
    /// 以宿主提供的开关状态创建控件。
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on,
            disabled: false,
            toggle: None,
        }
    }

    /// 设置开关是否可操作。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 监听用户请求切换到的新状态。
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let control = control_state(&self.id, window, cx);
        let focus = control.read(cx).focus.clone();
        control.update(cx, |state, _| {
            if state.last_toggle == Some(self.on) {
                state.last_toggle = None;
            }
        });
        let on = self.on;
        let disabled = self.disabled;
        let toggle = self.toggle.clone();
        let track = if on {
            palette.semantic_accent
        } else {
            palette.surface_control
        };
        let mut knob = div()
            .id(self.id)
            .relative()
            .w(px(36.0))
            .h(px(20.0))
            .rounded_full()
            .border_1()
            .border_color(if on {
                palette.semantic_accent_border
            } else {
                palette.border_subtle
            })
            .bg(track)
            .track_focus(&focus.clone().tab_stop(!disabled))
            .debug_selector(|| focused_control_selector(&focus, window))
            .a11y(gpui::Role::Switch, self.label.clone())
            .a11y_switch(on)
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(2.0))
                    .size(px(14.0))
                    .child(div().size(px(14.0)).rounded_full().bg(if on {
                        palette.action_on_inverse
                    } else {
                        palette.text_tertiary
                    }))
                    .with_animation(
                        "switch-knob",
                        gpui::Animation::new(std::time::Duration::from_millis(
                            if cx.reduce_motion() { 1 } else { 220 },
                        )),
                        move |wrapper, t| wrapper.left(px(2.0 + 16.0 * t)),
                    ),
            );
        knob = pressable(knob, &control, palette.border_focus_ring, disabled);
        if let Some(toggle) = toggle
            && !disabled
        {
            let control = control.downgrade();
            knob = knob.on_activate(move |window, cx| {
                let accepted = control
                    .update(cx, |state, _| {
                        if !should_toggle(state.last_toggle, !on) {
                            return false;
                        }
                        state.last_toggle = Some(!on);
                        true
                    })
                    .unwrap_or(false);
                if accepted {
                    toggle(!on, window, cx);
                }
            });
        }
        knob
    }
}
