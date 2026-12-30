//! 配对模态与引导第三步共享载荷门控、倒计时与剪贴板入口。

use super::{OverlayHost, data::PairingData};
use crate::i18n::{LocalizedSource, MsgKey};
use crate::modals::ModalKind;
use crate::ui::requests::RequestContext;
use crate::ui::state::ToastLevel;
use gpui::{ClipboardItem, Context};
use std::time::Duration;

mod address;
pub(super) use address::displayed_url;

impl OverlayHost {
    pub(super) fn pairing_visible(&self) -> bool {
        self.open_modal() == Some(ModalKind::Pairing) || self.onboarding.pairing_visible()
    }

    pub(in crate::shell) fn current_pairing_request(
        &self,
        context: Option<&RequestContext>,
    ) -> bool {
        self.context.connected
            && matches!(context, Some(RequestContext::PairingOffer { transport, generation })
                if self.pairing.in_flight == Some((*transport, *generation))
                    && self.pairing.desired == Some(*transport)
                    && self.pairing.generation == *generation)
    }

    pub(super) fn finish_current_pairing_request(
        &mut self,
        context: Option<&RequestContext>,
    ) -> bool {
        if !self.current_pairing_request(context) {
            return false;
        }
        self.pairing.in_flight = None;
        true
    }

    pub(in crate::shell) fn release_stale_pairing(
        &mut self,
        context: Option<&RequestContext>,
    ) -> bool {
        if self.current_pairing_request(context) {
            return false;
        }
        if matches!(context, Some(RequestContext::PairingOffer { transport, generation })
            if self.pairing.in_flight == Some((*transport, *generation)))
        {
            self.pairing.in_flight = None;
            self.pairing.offer = super::data::Load::Idle;
            return true;
        }
        false
    }

    fn pairing_countdown_running(&self) -> bool {
        self.context.connected
            && self.pairing_visible()
            && self
                .pairing
                .seconds_left()
                .is_some_and(|seconds| seconds > 0)
    }

    /// 同一任务驱动两个配对视图；关闭、断开或到期时停止，最后一帧显示过期态。
    pub(super) fn tick_pairing_countdown(&mut self, cx: &mut Context<Self>) {
        if !self.pairing_countdown_running() {
            self.pairing_countdown = None;
            return;
        }
        if self.pairing_countdown.is_some() {
            return;
        }
        self.pairing_countdown = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |host, cx| {
                    let keep = host.pairing_countdown_running();
                    cx.notify();
                    if !keep {
                        host.pairing_countdown = None;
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

impl PairingData {
    /// 只允许复制当前且未过期的真实 URL，避免复制脱敏占位或过期凭据。
    pub(super) fn copyable_url(&self) -> Option<&str> {
        let offer = self.offer.ready()?;
        (self.seconds_left()? > 0
            && address::phone_host_usable(&offer.code.offer_url)
            && address::phone_host_usable(&offer.offer.endpoint_url))
        .then_some(offer.code.offer_url.as_str())
    }
}

impl super::super::WorkbenchShell {
    pub(super) fn copy_onboarding_offer(&mut self, cx: &mut Context<Self>) {
        let host = self.overlay_host.read(cx);
        let url = if host.context.connected
            && host.onboarding.pairing_visible()
            && host.pairing.desired == Some(host.context.pairing_transport)
        {
            host.pairing.copyable_url().map(str::to_owned)
        } else {
            None
        };
        if let Some(url) = url {
            cx.write_to_clipboard(ClipboardItem::new_string(url));
            self.toasts_push_ui(
                ToastLevel::Success,
                LocalizedSource::new(MsgKey::OnboardingPairingCopied.as_str()),
                None,
                cx,
            );
        }
    }
}
