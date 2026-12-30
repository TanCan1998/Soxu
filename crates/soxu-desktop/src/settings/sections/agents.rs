//! 分区 3：代理与路由器（真实诊断 + 探测间隔 + CLI 健康清单）。

use crate::i18n::wave_e2_text as e2;
use crate::i18n::{LocalizedStr, MsgKey, tf, tr};
use gpui::prelude::*;
use gpui::{AnyElement, Div, IntoElement, ParentElement, Styled, div, px};
use soxu_protocol::{EnvironmentDiagnostics, EnvironmentMode, NativeCliDiagnostics};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

use super::super::model::PROBE_INTERVAL_CHOICES_SECS;
use super::super::state::SettingsPatch;
use super::{SectionCtx, field_row, patch_handler, segmented_row, shell_handler};
use crate::shell::{
    Load, brand_icon, diagnostics_controls::rescan_button, gateway_label, probe_label,
    redact_export_text,
};
use crate::tokens::{sizing, spacing, typography};

const PROBE_LABELS: [LocalizedStr; 3] = [e2::SECONDS_15, e2::SECONDS_30, e2::SECONDS_60];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let rescan = shell_handler(ctx.shell, |shell, _, cx| {
        shell.load_environment_diagnostics(cx)
    });
    let disabled = ctx
        .diagnostics
        .rescan_disabled_reason(ctx.connected, ctx.diagnostics_supported);
    rows.push(field_row(
        e2::SETTING_ENVIRONMENT,
        e2::SETTING_ENVIRONMENT,
        Some(e2::ENVIRONMENT_MODE_HINT),
        rescan_button(
            "settings-rescan-trigger",
            "settings-agents-rescan",
            Button::new("settings-agents-rescan", e2::DIAGNOSTICS_RESCAN)
                .variant(ButtonVariant::Secondary)
                .on_click(rescan),
            disabled,
        ),
    ));
    rows.push(render_diagnostics(ctx, disabled).into_any_element());

    let selected = PROBE_INTERVAL_CHOICES_SECS
        .iter()
        .position(|seconds| *seconds == ctx.dialog.preferences().probe_interval_sec)
        .unwrap_or_default();
    let shell = ctx.shell.clone();
    rows.push(segmented_row(
        e2::SETTING_PROBE_INTERVAL,
        e2::SETTING_PROBE_INTERVAL,
        Some(crate::i18n::LocalizedStr::new(
            crate::i18n::MsgKey::SettingsProbeIntervalHint.as_str(),
        )),
        &PROBE_LABELS,
        selected,
        56.0,
        move |index, window, cx| {
            if let Some(seconds) = PROBE_INTERVAL_CHOICES_SECS.get(index).copied() {
                patch_handler(&shell, SettingsPatch::ProbeInterval(seconds))(window, cx);
            }
        },
    ));

    rows.push(field_row(
        e2::SETTING_COMPRESSION,
        e2::SETTING_COMPRESSION,
        Some(e2::COMPRESSION_HINT),
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(ctx.palette.text_tertiary)
            .child(e2::COMPRESSION_READ_ONLY),
    ));

    rows
}

fn render_diagnostics(ctx: &SectionCtx<'_>, disabled: Option<(&str, &str)>) -> Div {
    let block = div()
        .flex()
        .flex_col()
        .flex_none()
        .min_w_0()
        .gap(px(spacing::SPACE_2_PX))
        .p(px(spacing::SPACE_3_PX))
        .text_size(px(typography::TEXT_CAPTION_PX));
    let (state, text, danger) = match (disabled, ctx.diagnostics) {
        (Some((state, text)), _) => (state, text.to_owned(), false),
        (None, Load::Ready(data)) => return block.child(render_ready(ctx, data)),
        (None, Load::Failed(reason) | Load::Localized { text: reason, .. }) => (
            "failed",
            redact_export_text(reason, ctx.dialog.preferences().redact_home_path),
            true,
        ),
        _ => (
            "idle",
            tr(MsgKey::DiagnosticsWaiting.as_str()).to_owned(),
            false,
        ),
    };
    let selector = format!("settings-diagnostics:{state}:{text}");
    block
        .debug_selector(move || selector)
        .text_color(if danger {
            ctx.palette.semantic_danger
        } else {
            ctx.palette.text_secondary
        })
        .child(text)
}

fn render_ready(ctx: &SectionCtx<'_>, data: &EnvironmentDiagnostics) -> Div {
    let (mode, tone) = match data.mode {
        EnvironmentMode::MagpieManaged => (e2::ENVIRONMENT_MAGPIE_SHARED, BadgeTone::Accent),
        EnvironmentMode::StandaloneNative => (e2::ENVIRONMENT_STANDALONE, BadgeTone::Neutral),
        EnvironmentMode::Unknown => (e2::ENVIRONMENT_UNKNOWN, BadgeTone::Warning),
    };
    let (gateway, gateway_tone) = gateway_label(data);
    let selector = format!("settings-diagnostics:ready:{gateway}");
    div()
        .debug_selector(move || selector)
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(Badge::new(mode, tone))
                .child(e2::DIAGNOSTICS_GATEWAY)
                .child(Badge::new(gateway, gateway_tone)),
        )
        .child(
            div()
                .text_color(ctx.palette.text_secondary)
                .child(e2::SETTING_CLI_HEALTH),
        )
        .when(data.native_clis.is_empty(), |list| {
            list.child(e2::DIAGNOSTICS_CLI_EMPTY)
        })
        .children(
            data.native_clis
                .iter()
                .filter(|cli| cli.installed)
                .chain(data.native_clis.iter().filter(|cli| !cli.installed))
                .map(|cli| render_cli(ctx, cli)),
        )
}

fn render_cli(ctx: &SectionCtx<'_>, cli: &NativeCliDiagnostics) -> Div {
    let (_, tone) = probe_label(cli.executable_status);
    let (config, _) = probe_label(cli.config_status);
    let config = tf(
        MsgKey::DiagnosticsConfigStatus.as_str(),
        &[("status", config.to_owned())],
    );
    let redact_home = ctx.dialog.preferences().redact_home_path;
    let version = redact_export_text(
        cli.version.as_deref().unwrap_or(e2::VERSION_UNKNOWN.text()),
        redact_home,
    );
    let selector = format!(
        "settings-diagnostics-cli:{}:{version}:{config}",
        redact_export_text(&cli.agent_id, redact_home)
    );
    div()
        .debug_selector(move || selector)
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(spacing::SPACE_HALF_PX))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(brand_icon(&cli.agent_id).render_in(sizing::ICON_MD_PX, ctx.palette))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(redact_export_text(&cli.display_name, redact_home)),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(ctx.palette.text_secondary)
                        .child(version),
                )
                .child(Badge::new(
                    if cli.installed {
                        e2::CLI_INSTALLED
                    } else {
                        e2::CLI_NOT_INSTALLED
                    },
                    tone,
                )),
        )
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(ctx.palette.text_secondary)
                .child(config),
        )
}
