//! 轻提示：`status` 不打断读屏，`alert` 立即朗读；220ms 入 / 150ms 退 + `inert()`。
//!
//! 卡片内部自持关闭键（可选回调），关闭键不进入焦点顺序、不抢焦点。

use super::common::*;
use crate::motion::{Presence, PresenceClock};

/// 入场时长。
pub const TOAST_ENTER_MS: u64 = 220;
/// 退场时长。
pub const TOAST_EXIT_MS: u64 = 150;
/// 微位移幅度（px）：入场自下方 8px 上浮到位，退场向下回落并淡出。
const TOAST_SLIDE_PX: f32 = 8.0;

/// 轻提示：`role=status` 时不打断读屏，`role=alert` 时立即朗读。
#[derive(gpui::IntoElement)]
pub struct Toast {
    message: SharedString,
    alert: bool,
    open: bool,
    id: Option<SharedString>,
    close: Option<ClickHandler>,
    close_label: Option<SharedString>,
}

impl Toast {
    /// 创建提示消息；警报模式会立即通过读屏播报。
    pub fn new(message: impl Into<SharedString>, alert: bool) -> Self {
        Self {
            message: message.into(),
            alert,
            open: true,
            id: None,
            close: None,
            close_label: None,
        }
    }

    /// 由宿主控制显隐；关闭时先走 150ms 退场，再由 `inert()` 阻断穿透。
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// 指定同屏唯一的稳定标识（缺省按文案派生；多条同文案 Toast 必须显式传入）。
    pub fn id(mut self, id: impl Into<SharedString>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// 在卡片内部提供关闭键；关闭键不参与焦点顺序，点击时不抢焦点。
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.close = Some(Rc::new(handler));
        self
    }

    /// 关闭键的无障碍名称（缺省使用组件库通用关闭文案）。
    pub fn close_label(mut self, label: impl Into<SharedString>) -> Self {
        self.close_label = Some(label.into());
        self
    }
}

impl RenderOnce for Toast {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let labels = crate::labels::current(cx);
        let role = if self.alert {
            gpui::Role::Alert
        } else {
            gpui::Role::Status
        };
        let id = self
            .id
            .unwrap_or_else(|| SharedString::from(format!("toast-{}", self.message)));
        let now = cx.background_executor().now();
        let presence =
            window.use_keyed_state(SharedString::from(format!("{id}-presence")), cx, |_, _| {
                PresenceClock::new_at(self.open, TOAST_ENTER_MS, TOAST_EXIT_MS, now)
            });
        let reduced = cx.reduce_motion();
        let phase = presence.update(cx, |clock, _| {
            clock.sync(self.open, now);
            clock.phase(now, reduced)
        });
        if matches!(phase, Presence::Entering(_) | Presence::Leaving(_)) {
            window.request_animation_frame();
        }
        if matches!(phase, Presence::Hidden) {
            return div().id(id).size_0();
        }
        let leaving = phase.is_leaving();
        let amount = phase.amount();
        let offset = (1.0 - amount) * TOAST_SLIDE_PX;
        let root_selector = id.to_string();
        let mut toast = div()
            .debug_selector(move || root_selector.clone())
            .id(id.clone())
            .relative()
            .top(px(offset))
            .flex()
            .items_start()
            .gap(px(tokens::spacing::SPACE_2_PX))
            .min_w_0()
            .max_w_full()
            .overflow_hidden()
            .whitespace_normal()
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(if self.alert {
                palette.semantic_danger
            } else {
                palette.border_strong
            })
            .bg(palette.surface_floating)
            .shadow(crate::theme::elevation::float_elevation(&palette))
            .text_color(palette.text_primary)
            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
            .opacity(amount)
            .a11y_live(role, self.message.clone())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .child(self.message),
            );
        if let Some(close) = self.close {
            let label = self.close_label.unwrap_or_else(|| labels.close.clone());
            let close_id = SharedString::from(format!("{id}-close"));
            let close_selector = close_id.to_string();
            toast = toast.child(
                div()
                    .id(close_id)
                    .debug_selector(move || close_selector.clone())
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(20.0))
                    .rounded(px(tokens::radius::RADIUS_XS_PX))
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .hover(|style| style.bg(palette.interaction_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_: &gpui::ClickEvent, window, cx| {
                        close(window, cx);
                        cx.stop_propagation();
                    })
                    .child(Icon::X.render(12.0, palette.text_secondary)),
            );
        }
        if leaving {
            toast = toast.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .debug_selector(|| "toast-inert".into()),
            );
        }
        toast
    }
}
