//! 分区 3：代理与路由器（真实诊断 + 探测间隔 + CLI 健康清单）。

use gpui::{ParentElement, Styled, AnyElement, IntoElement, SharedString, div, px};
use soxu_protocol::{EnvironmentMode, ProbeStatus};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

use super::super::model::PROBE_INTERVAL_CHOICES_SECS;
use super::super::state::SettingsPatch;
use super::{SectionCtx, field_row, patch_handler, segmented_row, shell_handler};
use crate::tokens::{radius, spacing, typography};

const PROBE_LABELS: [&str; 3] = ["15 秒", "30 秒", "60 秒"];

pub(super) fn rows(ctx: &SectionCtx<'_>) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let (mode_label, mode_tone) = match ctx.diagnostics.map(|diagnostics| diagnostics.mode) {
        Some(EnvironmentMode::MagpieManaged) => ("Magpie 托管（共享路由）", BadgeTone::Accent),
        Some(EnvironmentMode::StandaloneNative) => ("原生独立直连", BadgeTone::Neutral),
        Some(EnvironmentMode::Unknown) => ("场景未知", BadgeTone::Warning),
        None => ("尚未探测", BadgeTone::Neutral),
    };
    let rescan = shell_handler(ctx.shell, |shell, _, cx| shell.load_environment_diagnostics(cx));
    rows.push(field_row(
        "协同与原生直连检测",
        "协同与原生直连检测",
        Some("Magpie 已安装时走共享网关；缺失时无缝降级为原生目录扫描"),
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .child(Badge::new(mode_label, mode_tone))
            .child(
                Button::new("settings-agents-rescan", "重新探测")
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
        "后台健康探测间隔",
        "后台健康探测间隔",
        Some("空闲期探测 CLI 与网关的存活状态"),
        &PROBE_LABELS,
        selected,
        84.0,
        move |index, window, cx| {
            if let Some(seconds) = PROBE_INTERVAL_CHOICES_SECS.get(index).copied() {
                patch_handler(&shell, SettingsPatch::ProbeInterval(seconds))(window, cx);
            }
        },
    ));

    rows.push(field_row(
        "上下文压缩建议阈值",
        "上下文压缩建议阈值",
        Some("协议暂未提供该字段，阈值仍由守护进程按会话长度给出建议（Wave F 补齐）"),
        div()
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(ctx.palette.text_ghost)
            .child("只读：暂无持久化字段"),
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
                    .text_color(ctx.palette.text_ghost)
                    .child("尚未探测：点击上方「重新探测」"),
            );
        }
        Some(diagnostics) if diagnostics.native_clis.is_empty() => {
            list = list.child(
                div()
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(ctx.palette.text_ghost)
                    .child("未探测到任何原生 CLI"),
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
                                .w(px(150.0))
                                .text_color(ctx.palette.text_primary)
                                .child(SharedString::from(cli.display_name.clone())),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(ctx.palette.text_tertiary)
                                .child(cli.version.clone().unwrap_or_else(|| "版本未知".to_owned())),
                        )
                        .child(Badge::new(
                            if cli.installed { "已安装" } else { "未安装" },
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
                .child("原生代理健康清单"),
        )
        .child(list)
        .into_any_element()
}
