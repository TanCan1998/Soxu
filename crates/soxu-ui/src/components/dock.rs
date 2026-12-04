//! 悬停展开坞，支持键盘激活、触控固定及浮层锁定。

use std::time::Duration;

use gpui::{
    App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::keynav::{ActivationExt, KeyStop};
use crate::theme::{sp, state, tokens};

const ENTER_DELAY: Duration = Duration::from_millis(tokens::motion::HOVER_EXPAND_DELAY_MS);
const LEAVE_DELAY: Duration = Duration::from_millis(tokens::motion::HOVER_COLLAPSE_DELAY_MS);

struct DockState {
    pinned: bool,
    hovered: bool,
    focus: FocusHandle,
    task: Option<gpui::Task<()>>,
}

/// 悬停 40ms 后打开，移出 160ms 后关闭。触控和键盘可直接切换固定状态。
#[derive(gpui::IntoElement)]
pub struct HoverExpandDock {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    children: Vec<gpui::AnyElement>,
    locked: bool,
}

impl HoverExpandDock {
    /// 使用稳定 id 创建展开坞。
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            children: Vec::new(),
            locked: false,
        }
    }

    /// 子浮层打开期间保留展开状态。
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    /// 追加展开后显示的控件。
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl RenderOnce for HoverExpandDock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let dock = window.use_keyed_state(self.id.clone(), cx, |_, cx| DockState {
            pinned: false,
            hovered: false,
            focus: cx.focus_handle(),
            task: None,
        });
        let current = dock.read(cx);
        let focus = current.focus.clone();
        let expanded = current.hovered || current.pinned || self.locked;
        let hover_state = dock.downgrade();
        let activate = dock.downgrade();
        let dismiss = dock.downgrade();
        let escape = dock.downgrade();
        let locked = self.locked;
        let trigger = div()
            .id("dock-trigger")
            .flex()
            .items_center()
            .justify_center()
            .size(sp(28.0))
            .border_1()
            .border_color(gpui::transparent_black())
            .key_stop(palette.border_focus_ring)
            .track_focus(&focus)
            .cursor_pointer()
            .a11y_button(self.label)
            .aria_expanded(expanded)
            .on_activate(move |_, cx| {
                let _ = activate.update(cx, |state, cx| {
                    state.pinned = !state.pinned;
                    cx.notify();
                });
            })
            .child(self.icon.render(16.0, palette.text_secondary));
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(sp(4.0))
            .h(px(tokens::sizing::STATUSBAR_HEIGHT_PX))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(if expanded {
                palette.border_subtle
            } else {
                gpui::transparent_black()
            })
            .on_hover(move |hovered, _, cx| {
                let hovered = *hovered;
                let delay = if hovered { ENTER_DELAY } else { LEAVE_DELAY };
                let _ = hover_state.update(cx, |state, cx| {
                    state.task = Some(cx.spawn(async move |weak, cx| {
                        cx.background_executor().timer(delay).await;
                        let _ = weak.update(cx, |state, cx| {
                            state.hovered = hovered;
                            cx.notify();
                        });
                    }));
                });
            })
            .on_mouse_down_out(move |_, window, cx| {
                if expanded && !locked {
                    close(&dismiss, false, window, cx);
                }
            })
            .on_key_down(move |event, window, cx| {
                if expanded && !locked && event.keystroke.key == "escape" {
                    close(&escape, true, window, cx);
                    cx.stop_propagation();
                }
            })
            .child(trigger)
            .children(self.children.into_iter().filter(|_| expanded))
    }
}

fn close(dock: &gpui::WeakEntity<DockState>, refocus: bool, window: &mut Window, cx: &mut App) {
    let _ = dock.update(cx, |state, cx| {
        state.task = None;
        state.pinned = false;
        state.hovered = false;
        if refocus {
            state.focus.focus(window, cx);
        }
        cx.notify();
    });
}
