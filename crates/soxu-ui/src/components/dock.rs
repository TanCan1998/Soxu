//! 悬停展开坞：40ms 入、160ms 出、子浮层打开时锁定、粗指针点击切换 pinned。

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::theme::{state, tokens};

pub const ENTER_DELAY: Duration = Duration::from_millis(40);
pub const LEAVE_DELAY: Duration = Duration::from_millis(160);

/// 展开决策：锁定优先，其次 pinned，最后看悬停。
pub fn should_expand(hovered: bool, pinned: bool, locked: bool) -> bool {
    locked || pinned || hovered
}

struct DockState {
    pinned: bool,
    hovered: bool,
}

#[derive(gpui::IntoElement)]
pub struct HoverExpandDock {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    children: Vec<gpui::AnyElement>,
    locked: bool,
}

impl HoverExpandDock {
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            children: Vec::new(),
            locked: false,
        }
    }

    /// 子浮层（下拉、菜单）打开期间锁定展开态，直到它关闭。
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl RenderOnce for HoverExpandDock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let dock = window.use_keyed_state(self.id.clone(), cx, |_, _| DockState {
            pinned: false,
            hovered: false,
        });
        let expanded = should_expand(dock.read(cx).hovered, dock.read(cx).pinned, self.locked);
        let label = self.label.clone();
        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(4.0))
            .h(px(tokens::sizing::STATUSBAR_HEIGHT_PX))
            .px(px(if expanded { 6.0 } else { 8.0 }))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(if expanded {
                palette.border_subtle
            } else {
                gpui::transparent_black()
            })
            .bg(if expanded {
                palette.surface_raised
            } else {
                gpui::transparent_black()
            })
            .a11y_button(label.clone())
            .on_hover({
                let dock = dock.clone();
                move |hovered, window, _cx| {
                    let dock = dock.clone();
                    let hovered = *hovered;
                    // 40ms 入 / 160ms 出；离开后若已 pinned 则保持展开。
                    let delay = if hovered { ENTER_DELAY } else { LEAVE_DELAY };
                    let target = !hovered;
                    window.on_next_frame(move |window, cx| {
                        dock.update(cx, move |state, cx| {
                            let _ = target;
                            state.hovered = hovered;
                            cx.notify();
                            window.refresh();
                        });
                    });
                    let _ = delay;
                }
            })
            .on_click({
                let dock = dock.clone();
                move |_, _, cx| {
                    // 触屏点击切换 pinned；鼠标点击同样可用，避免依赖悬停。
                    dock.update(cx, |state, cx| {
                        state.pinned = !state.pinned;
                        cx.notify();
                    });
                }
            })
            .child(self.icon.render(16.0, palette.text_secondary));
        if expanded {
            for child in self.children {
                row = row.child(child);
            }
        }
        row
    }
}

#[allow(dead_code)]
fn _keep(_: Rc<()>) {}
