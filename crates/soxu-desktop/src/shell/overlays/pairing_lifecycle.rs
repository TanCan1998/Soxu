//! 配对倒计时独立于浮层总入口。

use super::OverlayHost;
use crate::modals::ModalKind;
use gpui::Context;

impl OverlayHost {
    /// 配对倒计时自驱：载荷有效且配对模态在场时每秒重绘一次。
    pub(super) fn tick_pairing_countdown(&mut self, cx: &mut Context<Self>) {
        let running = self.open_modal() == Some(ModalKind::Pairing)
            && self
                .pairing
                .seconds_left()
                .is_some_and(|seconds| seconds > 0);
        if !running {
            self.pairing_countdown = None;
            return;
        }
        if self.pairing_countdown.is_some() {
            return;
        }
        self.pairing_countdown = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let alive = this.update(cx, |host, cx| {
                    let keep = host.open_modal() == Some(ModalKind::Pairing)
                        && host
                            .pairing
                            .seconds_left()
                            .is_some_and(|seconds| seconds > 0);
                    if keep {
                        cx.notify();
                    }
                    keep
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        }));
    }
}
