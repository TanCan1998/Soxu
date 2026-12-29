//! 轻提示：`status` 不打断读屏，`alert` 立即朗读；220ms 入 / 150ms 退 + `inert()`。

use std::time::Instant;

use super::common::*;
use crate::motion::{Presence, PresenceClock};

/// 入场时长。
pub const TOAST_ENTER_MS: u64 = 220;
/// 退场时长。
pub const TOAST_EXIT_MS: u64 = 150;

/// 轻提示：`role=status` 时不打断读屏，`role=alert` 时立即朗读。
#[derive(gpui::IntoElement)]
pub struct Toast {
    message: SharedString,
    alert: bool,
    open: bool,
}

impl Toast {
    /// 创建提示消息；警报模式会立即通过读屏播报。
    pub fn new(message: impl Into<SharedString>, alert: bool) -> Self {
        Self {
            message: message.into(),
            alert,
            open: true,
        }
    }

    /// 由宿主控制显隐；关闭时先走 150ms 退场，再由 `inert()` 阻断穿透。
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
}

impl RenderOnce for Toast {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let role = if self.alert {
            gpui::Role::Alert
        } else {
            gpui::Role::Status
        };
        let id = SharedString::from(format!("toast-{}", self.message));
        let presence =
            window.use_keyed_state(SharedString::from(format!("{id}-presence")), cx, |_, _| {
                PresenceClock::new(self.open, TOAST_ENTER_MS, TOAST_EXIT_MS)
            });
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
            return div().id(id).size_0();
        }
        let leaving = phase.is_leaving();
        let mut toast = div()
            .debug_selector(|| id.to_string())
            .id(id)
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
            .opacity(phase.opacity())
            .a11y_live(role, self.message.clone())
            .child(self.message);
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
