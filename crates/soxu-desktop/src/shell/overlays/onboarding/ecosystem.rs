//! 引导第一步：只展示当前连接已取得的环境事实。

use gpui::{Div, InteractiveElement, ParentElement, Styled, div, px};
use soxu_protocol::EnvironmentDiagnostics;
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

use super::{Hooks, OverlayContext, note_line};
use crate::i18n::{MsgKey, tf, tr, wave_e2_text as e2};
use crate::onboarding::{EcosystemSnapshot, PROMISE_BANNER};
use crate::shell::Load;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use crate::ui::state::WorkbenchAction;

pub(super) fn render(
    ecosystem: &EcosystemSnapshot,
    context: &OverlayContext,
    diagnostics: &Load<EnvironmentDiagnostics>,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let column = div().flex().flex_col().gap(px(spacing::SPACE_2_PX));
    let column = match diagnostics {
        Load::Ready(_) if context.connected && context.diagnostics => {
            let (mode, tone) = match ecosystem.magpie_managed {
                Some(true) => (e2::ONBOARDING_MAGPIE, BadgeTone::Accent),
                Some(false) => (e2::ONBOARDING_STANDALONE, BadgeTone::Neutral),
                None => (e2::ENVIRONMENT_UNKNOWN, BadgeTone::Warning),
            };
            let clis = ecosystem.clis_in_order();
            let count = tf(
                MsgKey::DiagnosticsAvailableClis.as_str(),
                &[("count", clis.len().to_string())],
            );
            let selector = format!("onboarding-diagnostics:ready:{count}");
            let row = div()
                .flex()
                .flex_wrap()
                .gap(px(spacing::SPACE_1_PX))
                .children(
                    clis.into_iter()
                        .map(|cli| Badge::new(cli, BadgeTone::Success)),
                );
            column
                .debug_selector(move || selector)
                .child(Badge::new(mode, tone))
                .child(note_line(count, palette))
                .child(row)
        }
        Load::Failed(reason) | Load::Localized { text: reason, .. } => {
            let selector = format!("onboarding-diagnostics:failed:{reason}");
            column.debug_selector(move || selector).child(
                div()
                    .text_color(palette.semantic_danger)
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .child(reason.clone()),
            )
        }
        _ => {
            let (state, text) = if !context.connected {
                ("offline", tr(MsgKey::DiagnosticsOffline.as_str()))
            } else if !context.diagnostics {
                ("unavailable", e2::DIAGNOSTICS_UNAVAILABLE.text())
            } else if diagnostics.is_loading() {
                ("loading", e2::DIAGNOSTICS_LOADING.text())
            } else {
                ("idle", tr(MsgKey::DiagnosticsWaiting.as_str()))
            };
            let selector = format!("onboarding-diagnostics:{state}:{text}");
            column
                .debug_selector(move || selector)
                .child(note_line(text, palette))
        }
    };
    let retry = if context.connected {
        Button::new("onboarding-rescan", e2::DIAGNOSTICS_RESCAN)
            .variant(ButtonVariant::Secondary)
            .disabled(!context.diagnostics || diagnostics.is_loading())
            .on_click(hooks.run(|shell, _, cx| shell.load_environment_diagnostics(cx)))
    } else {
        Button::new("onboarding-reconnect", crate::i18n::text::shell::RECONNECT)
            .variant(ButtonVariant::Secondary)
            .on_click(hooks.chrome().control(WorkbenchAction::ReconnectDaemon))
    };
    column
        .child(
            div()
                .debug_selector(|| "onboarding-diagnostics-retry".into())
                .child(retry),
        )
        .child(
            div()
                .p(px(spacing::SPACE_3_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .bg(palette.surface_card_muted)
                .text_size(px(typography::TEXT_CAPTION_PX))
                .child(PROMISE_BANNER),
        )
}
