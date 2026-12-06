//! 模态：遮罩 + 焦点闭环 + 220ms / 150ms 入退场与退场 `inert()`。

use std::time::Instant;

use super::common::*;
use crate::motion::{Presence, PresenceClock};

/// 入场时长（`ease_out_expo`）。
pub const DIALOG_ENTER_MS: u64 = 220;
/// 退场时长。
pub const DIALOG_EXIT_MS: u64 = 150;

/// 模态：遮罩 + 焦点闭环（Tab/Shift+Tab 不出框），退场期间由 `inert()` 阻断穿透。
#[derive(gpui::IntoElement)]
pub struct Dialog {
    id: ElementId,
    body: Option<AnyElement>,
    initial_focus: Option<FocusHandle>,
    open: bool,
    dismiss: Option<ClickHandler>,
}

impl Dialog {
    /// 创建初始关闭的模态对话框。
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            body: None,
            initial_focus: None,
            open: false,
            dismiss: None,
        }
    }

    /// 根据宿主状态显示或隐藏对话框。
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// 设置对话框内容。
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.body = Some(child.into_any_element());
        self
    }

    /// 打开时聚焦内容区内指定的输入框或按钮。
    pub fn initial_focus(mut self, focus: FocusHandle) -> Self {
        self.initial_focus = Some(focus);
        self
    }

    /// 处理 Escape 或点击遮罩触发的关闭请求。
    pub fn on_dismiss(mut self, dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.dismiss = Some(Rc::new(dismiss));
        self
    }
}

struct DialogFocus {
    focus: FocusHandle,
    previously_focused: Option<FocusHandle>,
    open: bool,
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let root = window.use_keyed_state(self.id.clone(), cx, |_, cx| DialogFocus {
            focus: cx.focus_handle(),
            previously_focused: None,
            open: false,
        });
        let focus = root.read(cx).focus.clone();
        if root.read(cx).open != self.open {
            root.update(cx, |state, cx| {
                state.open = self.open;
                if self.open {
                    state.previously_focused = window.focused(cx);
                    let initial = self.initial_focus.unwrap_or_else(|| focus.clone());
                    crate::popup::focus_after_layout(initial, window);
                } else if let Some(previous) = state.previously_focused.take()
                    && (focus.contains_focused(window, cx) || window.focused(cx).is_none())
                {
                    previous.focus(window, cx);
                }
            });
        }

        let presence = window.use_keyed_state(
            SharedString::from(format!("dialog-presence-{:?}", self.id)),
            cx,
            |_, _| PresenceClock::new(self.open, DIALOG_ENTER_MS, DIALOG_EXIT_MS),
        );
        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let phase = presence.update(cx, |clock, _| {
            clock.sync(self.open, now);
            clock.phase(now, reduced)
        });
        if matches!(phase, Presence::Entering(_) | Presence::Leaving(_)) {
            window.request_animation_frame();
        }
        if matches!(phase, Presence::Hidden) {
            return div().id(self.id).size_0();
        }

        let dismiss = self.dismiss.clone();
        let dismiss_with_key = self.dismiss;
        let leaving = phase.is_leaving();
        let mut scrim = div()
            .id(self.id)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(palette.surface_scrim)
            .opacity(phase.opacity())
            .occlude()
            .debug_selector(|| {
                if focus.contains_focused(window, cx) {
                    "focused-dialog".into()
                } else {
                    String::new()
                }
            })
            .track_focus(&focus)
            .tab_group()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if let Some(dismiss) = &dismiss {
                    dismiss(window, cx);
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    keynav::step_within(&focus, !event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape"
                    && !event.keystroke.modifiers.modified()
                    && let Some(dismiss) = &dismiss_with_key
                {
                    dismiss(window, cx);
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .id("soxu-dialog-panel")
                    .debug_selector(|| "soxu-dialog-panel".into())
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .p(px(tokens::spacing::SPACE_4_PX))
                    .rounded(px(tokens::radius::RADIUS_LG_PX))
                    .bg(palette.surface_floating)
                    .border_1()
                    .border_color(palette.border_strong)
                    .a11y(
                        gpui::Role::Dialog,
                        crate::labels::current(cx).dialog_aria_label.clone(),
                    )
                    .children(self.body),
            );
        if leaving {
            scrim = scrim.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .debug_selector(|| "dialog-inert".into()),
            );
        }
        scrim
    }
}
