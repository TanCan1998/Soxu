//! 引导第三步：显示实际下发的有效载荷，凭据仅通过用户明确点击复制完整链接。

use crate::i18n::{MsgKey, tr, wave_e2_text as e2};
use crate::modals::inspector::MASK;
use crate::onboarding::SHORTCUT_CARDS;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use gpui::{Div, InteractiveElement, ParentElement, Styled, div, px};
use soxu_ui::components::{Button, ButtonVariant};

use super::super::{
    Hooks,
    data::{Load, PairingData},
    inspector::mask_private_ipv4,
    note_line,
};

/// 保留真实地址结构，但不在可截图文本中暴露一次性令牌。
fn displayed_url(url: &str) -> String {
    let base = url.split('#').next().unwrap_or_default();
    format!("{}#offer={MASK}", mask_private_ipv4(base))
}

pub(super) fn render(data: &PairingData, connected: bool, palette: &Palette, hooks: &Hooks) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(spacing::SPACE_2_PX));
    if !connected {
        column = column.child(status_line(MsgKey::OnboardingPairingOffline, palette));
    } else {
        match &data.offer {
            Load::Idle => {
                column = column.child(note_line(e2::ONBOARDING_PAIRING_CODE_EMPTY, palette));
            }
            Load::Loading => {
                column = column.child(note_line(e2::PAIRING_LOADING, palette));
            }
            Load::Failed(reason) | Load::Localized { text: reason, .. } => {
                column = column
                    .child(
                        div()
                            .text_color(palette.semantic_danger)
                            .child(reason.clone()),
                    )
                    .child(status_line(MsgKey::OnboardingPairingRetry, palette));
            }
            Load::Ready(offer) => {
                let seconds = data.seconds_left().unwrap_or_default();
                if seconds == 0 {
                    column = column.child(status_line(MsgKey::OnboardingPairingExpired, palette));
                } else {
                    column = column
                        .child(
                            note_line(
                                e2::onboarding_pairing_code(&offer.code.six_digit_code),
                                palette,
                            )
                            .debug_selector(|| "onboarding-pairing-code".into()),
                        )
                        .child(
                            div()
                                .text_size(px(typography::TEXT_CAPTION_PX))
                                .text_color(palette.text_secondary)
                                .debug_selector(|| "onboarding-pairing-countdown".into())
                                .child(format!("{seconds}s")),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .p(px(spacing::SPACE_2_PX))
                                .rounded(px(radius::RADIUS_XS_PX))
                                .bg(palette.surface_terminal)
                                .text_size(px(typography::TEXT_MICRO_PX))
                                .text_color(palette.text_code)
                                .truncate()
                                .debug_selector(|| "onboarding-pairing-url".into())
                                .child(displayed_url(&offer.code.offer_url)),
                        )
                        .child(note_line(e2::ONBOARDING_PAIRING_HINT, palette));
                }
            }
        }
    }
    column
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .debug_selector(|| "onboarding-pairing-copy".into())
                        .child(
                            Button::new(
                                "onboarding-pairing-copy",
                                tr(MsgKey::OnboardingPairingCopy.as_str()),
                            )
                            .variant(ButtonVariant::Secondary)
                            .disabled(!connected || data.copyable_url().is_none())
                            .on_click(hooks.run(|shell, _, cx| shell.copy_onboarding_offer(cx))),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "onboarding-pairing-regenerate".into())
                        .child(
                            Button::new("onboarding-pairing-regenerate", e2::PAIRING_REFRESH)
                                .variant(ButtonVariant::Ghost)
                                .disabled(!connected || data.offer.is_loading())
                                .on_click(
                                    hooks.run(|shell, _, cx| shell.refresh_pairing_offer(cx)),
                                ),
                        ),
                ),
        )
        .child(shortcuts(palette))
}

fn status_line(key: MsgKey, palette: &Palette) -> Div {
    let text = tr(key.as_str());
    note_line(text, palette).debug_selector(move || format!("onboarding-pairing-status:{text}"))
}

fn shortcuts(palette: &Palette) -> Div {
    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(spacing::SPACE_1_PX));
    for (chord, label) in SHORTCUT_CARDS {
        let chord_label = if cfg!(target_os = "macos") {
            chord.to_owned()
        } else {
            chord.replace('⌘', "Ctrl+").replace('⏎', "Enter")
        };
        let chord_selector = format!("onboarding-chord:{chord_label}");
        row = row.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(spacing::SPACE_HALF_PX))
                .px(px(spacing::SPACE_2_PX))
                .py(px(spacing::SPACE_1_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .bg(palette.surface_card_muted)
                .child(
                    div()
                        .debug_selector(move || chord_selector)
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_primary)
                        .child(chord_label),
                )
                .child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(label),
                ),
        );
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displayed_offer_does_not_reveal_token() {
        let text = displayed_url("http://192.168.1.2:7698/#offer=fixture");
        assert!(!text.contains("192.168.1.2"));
        assert!(!text.contains("fixture"));
        assert!(text.contains("#offer="));
    }
}
