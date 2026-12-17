//! 分区 3：代理与路由器（真实诊断 + 探测间隔 + CLI 健康清单）。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, px};
use soxu_protocol::{EnvironmentMode, ProbeStatus};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

use super::super::model::PROBE_INTERVAL_CHOICES_SECS;
use super::super::state::SettingsPatch;
use super::{SectionCtx, field_row, patch_handler, segmented_row, shell_handler};
use crate::tokens::{radius, spacing, typography};

const PROBE_LABELS: [LocalizedStr; 3] = [e2::SECONDS_15, e2::SECONDS_30, e2::SECONDS_60];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let (mode_label, mode_tone) = match ctx.diagnostics.map(|diagnostics| diagnostics.mode) {
        Some(EnvironmentMode::MagpieManaged) => (e2::ENVIRONMENT_MAGPIE_SHARED, BadgeTone::Accent),
        Some(EnvironmentMode::StandaloneNative) => (e2::ENVIRONMENT_STANDALONE, BadgeTone::Neutral),
        Some(EnvironmentMode::Unknown) => (e2::ENVIRONMENT_UNKNOWN, BadgeTone::Warning),
        None => (e2::DIAGNOSTICS_UNPROBED, BadgeTone::Neutral),
    };
    let rescan = shell_handler(ctx.shell, |shell, _, cx| {
        shell.load_environment_diagnostics(cx)
    });
    rows.push(field_row(
        e2::SETTING_ENVIRONMENT,
        e2::SETTING_ENVIRONMENT,
        Some(e2::ENVIRONMENT_MODE_HINT),
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .child(Badge::new(mode_label, mode_tone))
            .child(
                Button::new("settings-agents-rescan", e2::DIAGNOSTICS_RESCAN)
                    .variant(ButtonVariant::Secondary)
                    .on_click(rescan),
            ),
    ));

    let selected = PROBE_INTERVAL_CHOICES_SECS
        .iter()
        .position(|seconds| *seconds == ctx.dialog.preferences().probe_interval_sec)
        .unwrap_or_default();
    let shell = ctx.shell.clone();
    rows.push(segmented_row(
        e2::SETTING_PROBE_INTERVAL,
        e2::SETTING_PROBE_INTERVAL,
        Some(e2::PERSISTENCE_ONLY),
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

    rows.push(render_cli_health(ctx));
    rows
}

fn render_cli_health(ctx: &SectionCtx<'_>) -> AnyElement {
    let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
    match ctx.diagnostics {
        None => {
            list = list.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(ctx.palette.text_tertiary)
                    .child(e2::DIAGNOSTICS_RESCAN_HINT),
            );
        }
        Some(diagnostics) if diagnostics.native_clis.is_empty() => {
            list = list.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(ctx.palette.text_tertiary)
                    .child(e2::DIAGNOSTICS_CLI_EMPTY),
            );
        }
        Some(diagnostics) => {
            for cli in &diagnostics.native_clis {
                let tone = match cli.executable_status {
                    ProbeStatus::Available => BadgeTone::Success,
                    ProbeStatus::Missing => BadgeTone::Warning,
                    ProbeStatus::Unreadable | ProbeStatus::Invalid => BadgeTone::Danger,
                    ProbeStatus::NotChecked => BadgeTone::Neutral,
                };
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(spacing::SPACE_2_PX))
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(gpui::relative(0.4))
                                .text_color(ctx.palette.text_primary)
                                .child(SharedString::from(cli.display_name.clone())),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(ctx.palette.text_tertiary)
                                .child(
                                    cli.version
                                        .clone()
                                        .unwrap_or_else(|| e2::VERSION_UNKNOWN.to_owned()),
                                ),
                        )
                        .child(Badge::new(
                            if cli.installed {
                                e2::CLI_INSTALLED
                            } else {
                                e2::CLI_NOT_INSTALLED
                            },
                            tone,
                        )),
                );
            }
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(ctx.palette.surface_card_muted)
        .border_1()
        .border_color(ctx.palette.border_subtle)
        .child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(ctx.palette.text_secondary)
                .child(e2::SETTING_CLI_HEALTH),
        )
        .child(list)
        .into_any_element()
}
