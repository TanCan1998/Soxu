//! 模态：遮罩 + 焦点闭环 + 220ms / 150ms 入退场与退场 `inert()`。

use std::time::Instant;

use super::common::*;
use crate::measure::PrepaintMeasure;
use crate::motion::{Presence, PresenceClock};

/// 入场时长（`ease_out_expo`）。
pub const DIALOG_ENTER_MS: u64 = 220;
/// 退场时长。
pub const DIALOG_EXIT_MS: u64 = 150;
/// 默认外框内边距（`20px`）。
pub const DIALOG_DEFAULT_PADDING_PX: f32 = 20.0;
/// 入场起始微缩放比例。
pub const DIALOG_MIN_SCALE: f32 = 0.97;
/// 入场起始微位移（px）。
pub const DIALOG_OFFSET_PX: f32 = 6.0;

/// 模态：遮罩 + 焦点闭环（Tab/Shift+Tab 不出框），退场期间由 `inert()` 阻断穿透。
#[derive(gpui::IntoElement)]
pub struct Dialog {
    id: ElementId,
    body: Option<AnyElement>,
    initial_focus: Option<FocusHandle>,
    open: bool,
    top_inset: Option<gpui::Pixels>,
    padding: Option<gpui::Pixels>,
    flush: bool,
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
            top_inset: None,
            padding: None,
            flush: false,
            dismiss: None,
        }
    }

    /// 根据宿主状态显示或隐藏对话框。
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// 从视口顶部定位自带内边距的内容（如命令面板）；缺省仍居中。
    pub fn top_inset(mut self, inset: gpui::Pixels) -> Self {
        self.top_inset = Some(inset);
        self
    }

    /// 自定义外框内边距（缺省 `20px`；`top_inset` 与 `.flush()` 模式下忽略）。
    pub fn padding(mut self, padding: gpui::Pixels) -> Self {
        self.padding = Some(padding);
        self
    }

    /// 取消外框默认 `16px` 内边距并按圆角外框裁切内部（双栏设置弹窗等）。
    pub fn flush(mut self) -> Self {
        self.flush = true;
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
    natural: Option<(gpui::Pixels, gpui::Pixels)>,
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let root = window.use_keyed_state(self.id.clone(), cx, |_, cx| DialogFocus {
            focus: cx.focus_handle(),
            previously_focused: None,
            open: false,
            natural: None,
        });
        let focus = root.read(cx).focus.clone();
        if root.read(cx).open != self.open {
            root.update(cx, |state, cx| {
                state.open = self.open;
                if self.open {
                    state.previously_focused = window.focused(cx);
                    let initial = self.initial_focus.unwrap_or_else(|| focus.clone());
                    let owner = root.downgrade();
                    crate::popup::focus_after_layout_if(initial, window, move |cx| {
                        owner.upgrade().is_some_and(|owner| owner.read(cx).open)
                    });
                } else if let Some(previous) = state.previously_focused.take()
                    && (focus.contains_focused(window, cx) || window.focused(cx).is_none())
                {
                    previous.focus(window, cx);
                }
            });
        }

        let now = Instant::now();
        let presence = window.use_keyed_state(
            SharedString::from(format!("dialog-presence-{:?}", self.id)),
            cx,
            |_, _| PresenceClock::new(self.open, DIALOG_ENTER_MS, DIALOG_EXIT_MS),
        );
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
        let amount = phase.amount();
        let scale = DIALOG_MIN_SCALE + (1.0 - DIALOG_MIN_SCALE) * amount;
        let offset_y = (1.0 - amount) * DIALOG_OFFSET_PX;
        let natural = root.read(cx).natural;
        let record_size = natural.is_none() || phase == Presence::Visible;
        let size_owner = root.downgrade();
        let padding = if self.top_inset.is_some() || self.flush {
            None
        } else {
            Some(
                self.padding
                    .unwrap_or_else(|| px(DIALOG_DEFAULT_PADDING_PX)),
            )
        };
        let scaled = natural.filter(|_| scale < 1.0 || offset_y > 0.0);
        let mut scrim = div()
            .id(self.id)
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .when(self.top_inset.is_none(), |scrim| scrim.justify_center())
            .when_some(self.top_inset, |scrim, inset| scrim.pt(inset))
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
                if !leaving && let Some(dismiss) = &dismiss {
                    dismiss(window, cx);
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if leaving {
                    cx.stop_propagation();
                } else if event.keystroke.key == "tab" {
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
                    .relative()
                    .top(px(offset_y))
                    .when_some(scaled, |card, (width, height)| {
                        card.max_w(px(f32::from(width) * scale))
                            .max_h(px(f32::from(height) * scale))
                            .overflow_hidden()
                    })
                    .when_some(padding, |card, padding| card.p(padding))
                    .when(self.flush, |card| card.overflow_hidden())
                    .rounded(px(tokens::radius::RADIUS_LG_PX))
                    .bg(palette.surface_floating)
                    .border_1()
                    .border_color(palette.border_strong)
                    .shadow(crate::theme::elevation::dialog_elevation(&palette))
                    .a11y(
                        gpui::Role::Dialog,
                        crate::labels::current(cx).dialog_aria_label.clone(),
                    )
                    .children(self.body)
                    .child(PrepaintMeasure::new(move |bounds, _, cx| {
                        if !record_size {
                            return;
                        }
                        let size = (bounds.size.width, bounds.size.height);
                        let _ = size_owner.update(cx, |state, _| {
                            if state.natural != Some(size) {
                                state.natural = Some(size);
                            }
                        });
                    })),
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
