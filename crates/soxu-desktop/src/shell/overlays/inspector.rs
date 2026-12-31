//! 启动环境透视器：真实诊断 + 原生历史 + 脱敏折叠（`pages/04` §5.2）。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use gpui::prelude::*;
use gpui::{
    App, Div, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, px,
};
use soxu_protocol::{EnvironmentMode, NativeCliDiagnostics, ProbeStatus};

use super::data::{
    HistoryActionBlocker, InspectorData, Load, OverlayContext, history_action_blocker,
};
use super::inspector_summary::{normalize_title, redact_export_text};
use super::{Hooks, empty_line, note_line};
use crate::shell::diagnostics_controls::rescan_button;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use soxu_ui::components::{Badge, BadgeSize, BadgeTone, Button, ButtonSize, ButtonVariant};
use soxu_ui::{BrandIcon, TypographyExt, rhythm};

/// 非公网 IPv4 折叠，保留地址后的标点。
pub(super) fn mask_private_ipv4(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find(|character: char| character.is_ascii_digit()) {
        out.push_str(&rest[..index]);
        let tail = &rest[index..];
        let end = tail
            .find(|character: char| !(character.is_ascii_digit() || character == '.'))
            .unwrap_or(tail.len());
        let candidate = &tail[..end];
        let address = candidate.trim_end_matches('.');
        let private = address.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| {
            let [a, b, ..] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || (a == 100 && (64..=127).contains(&b))
        });
        if private {
            out.push_str(e2::LAN_ADDRESS_REDACTED.text());
            out.push_str(&candidate[address.len()..]);
        } else {
            out.push_str(candidate);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// 诊断可用性说明。
pub(super) fn mode_label(mode: EnvironmentMode) -> LocalizedStr {
    match mode {
        EnvironmentMode::MagpieManaged => e2::ENVIRONMENT_MAGPIE,
        EnvironmentMode::StandaloneNative => e2::ENVIRONMENT_STANDALONE,
        EnvironmentMode::Unknown => e2::ENVIRONMENT_UNKNOWN,
    }
}

pub(crate) fn probe_label(status: ProbeStatus) -> (LocalizedStr, BadgeTone) {
    match status {
        ProbeStatus::Available => (e2::PROBE_AVAILABLE, BadgeTone::Success),
        ProbeStatus::Missing => (e2::PROBE_MISSING, BadgeTone::Warning),
        ProbeStatus::Unreadable => (e2::PROBE_UNREADABLE, BadgeTone::Warning),
        ProbeStatus::Invalid => (e2::PROBE_INVALID, BadgeTone::Danger),
        ProbeStatus::NotChecked => (e2::PROBE_UNCHECKED, BadgeTone::Neutral),
    }
}

/// 两处诊断面板使用相同的网关检查结论与延迟文案。
pub(crate) fn gateway_label(
    diagnostics: &soxu_protocol::EnvironmentDiagnostics,
) -> (String, BadgeTone) {
    match (diagnostics.gateway_checked, diagnostics.gateway_reachable) {
        (true, true) => (
            diagnostics.gateway_latency_ms.map_or_else(
                || e2::GATEWAY_REACHABLE.to_owned(),
                e2::gateway_reachable_latency,
            ),
            BadgeTone::Success,
        ),
        (true, false) => (e2::GATEWAY_UNREACHABLE.to_owned(), BadgeTone::Danger),
        (false, _) => (e2::GATEWAY_UNCHECKED.to_owned(), BadgeTone::Neutral),
    }
}

pub(super) fn render(
    data: &InspectorData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
    cx: &App,
) -> Div {
    div().min_h_0().child(InspectorScroll {
        body: div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(rhythm::GAP_GROUP_PX))
            .pb(px(rhythm::GAP_GROUP_PX))
            .child(
                div()
                    .text_meta_app(palette, cx)
                    .child(e2::DIAGNOSTICS_PRIVACY),
            )
            .child(render_diagnostics(data, context, palette, hooks, cx))
            .child(render_history(data, context, palette, hooks, cx)),
    })
}

/// 主体限高滚动，给外层标题、模态内边距和视口边缘留出空间。
#[derive(gpui::IntoElement)]
struct InspectorScroll {
    body: Div,
}

impl RenderOnce for InspectorScroll {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let reserved = rhythm::BAR_HEIGHT_PX + rhythm::MODAL_PAD_PX * 2.0 + rhythm::GAP_GROUP_PX;
        div()
            .id("inspector-scroll")
            .min_h_0()
            .min_w_0()
            .max_h((window.viewport_size().height - px(reserved)).max(px(0.0)))
            .overflow_y_scroll()
            .child(self.body)
    }
}

fn render_diagnostics(
    data: &InspectorData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
    cx: &App,
) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(rhythm::GAP_SECTION_PX))
        .p(px(rhythm::CARD_PAD_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
    let disabled = data
        .diagnostics
        .rescan_disabled_reason(context.connected, context.diagnostics);
    let rescan = hooks.run(|shell, _, cx| shell.load_environment_diagnostics(cx));
    let copy = hooks.run(|shell, _, cx| shell.copy_environment_summary(cx));
    block = block.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_body_strong_app(palette, cx)
                    .child(e2::DIAGNOSTICS_TITLE),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(rescan_button(
                        "inspector-rescan-trigger",
                        "inspector-diagnostics-rescan",
                        Button::new("inspector-rescan", e2::DIAGNOSTICS_RESCAN)
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Md)
                            .on_click(rescan),
                        disabled,
                    ))
                    .child(
                        Button::new("inspector-copy", e2::DIAGNOSTICS_COPY)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Md)
                            .disabled(!context.diagnostics)
                            .on_click(copy),
                    ),
            ),
    );
    if let Some((state, text)) = disabled {
        let selector = format!("inspector-diagnostics:{state}:{text}");
        return block.child(note_line(text, palette).debug_selector(move || selector));
    }
    match &data.diagnostics {
        Load::Idle | Load::Loading => block.child(note_line(e2::DIAGNOSTICS_IDLE, palette)),
        Load::Failed(reason) | Load::Localized { text: reason, .. } => {
            let reason = redact_export_text(reason, context.redact_home);
            let selector = format!("inspector-diagnostics:failed:{reason}");
            block.child(
                div()
                    .debug_selector(move || selector)
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.semantic_danger)
                    .child(reason),
            )
        }
        Load::Ready(diagnostics) => {
            let gateway = gateway_label(diagnostics);
            let metrics = [
                (
                    e2::DIAGNOSTICS_MODE.to_owned(),
                    mode_label(diagnostics.mode).to_owned(),
                    BadgeTone::Accent,
                ),
                (e2::DIAGNOSTICS_GATEWAY.to_owned(), gateway.0, gateway.1),
                (
                    e2::DIAGNOSTICS_MCP.to_owned(),
                    e2::mcp_counts(diagnostics.mcp.shared, diagnostics.mcp.direct),
                    BadgeTone::Neutral,
                ),
                (
                    e2::DIAGNOSTICS_SKILLS.to_owned(),
                    e2::skill_counts(diagnostics.skills.routed, diagnostics.skills.direct),
                    BadgeTone::Neutral,
                ),
            ];
            let grid = div()
                .grid()
                .grid_cols(2)
                .gap(px(rhythm::GAP_CARD_PX))
                .min_w_0()
                .children(metrics.into_iter().map(|(label, value, tone)| {
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .min_w_0()
                        .gap(px(rhythm::GAP_INNER_PX))
                        .p(px(rhythm::INPUT_PAD_X_PX))
                        .rounded(px(radius::RADIUS_SM_PX))
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.surface_card)
                        .child(div().text_meta_app(palette, cx).child(label))
                        .child(Badge::new(value, tone).size(BadgeSize::Regular))
                }));
            block = block.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(rhythm::GAP_CARD_PX))
                    .child(
                        div()
                            .text_meta_app(palette, cx)
                            .child(e2::DIAGNOSTICS_METRICS),
                    )
                    .child(grid),
            );
            let (mcp_label, mcp_tone) = probe_label(diagnostics.mcp.services_status);
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(rhythm::GAP_INNER_PX))
                    .child(
                        Badge::new(e2::inspector_mcp_entries(mcp_label), mcp_tone)
                            .size(BadgeSize::Regular),
                    )
                    .child({
                        let (label, tone) = probe_label(diagnostics.skills.entries_status);
                        Badge::new(e2::inspector_skill_entries(label), tone)
                            .size(BadgeSize::Regular)
                    }),
            );
            block = block.child(render_cli_health(
                &diagnostics.native_clis,
                context.redact_home,
                palette,
                cx,
            ));
            block = block.child(super::inspector_env::render_env_presence(
                &diagnostics.environment,
                palette,
                cx,
            ));
            block
        }
    }
}

/// 原生 CLI 标识 → 官方品牌矢量。
pub(crate) fn brand_icon(agent_id: &str) -> BrandIcon {
    match agent_id {
        "claude" => BrandIcon::Claude,
        "codex" => BrandIcon::Codex,
        "pi" => BrandIcon::Pi,
        "agy" => BrandIcon::Agy,
        "opencode" => BrandIcon::OpenCode,
        "copilot" => BrandIcon::Copilot,
        "qwen" => BrandIcon::Qwen,
        _ => BrandIcon::Soxu,
    }
}
fn render_cli_health(
    clis: &[NativeCliDiagnostics],
    redact_home: bool,
    palette: &Palette,
    cx: &App,
) -> Div {
    if clis.is_empty() {
        return note_line(e2::DIAGNOSTICS_CLI_EMPTY, palette);
    }
    let grid = div()
        .grid()
        .grid_cols(2)
        .gap_x(px(rhythm::CARD_PAD_PX))
        .gap_y(px(rhythm::GAP_CARD_PX))
        .min_w_0()
        .children(clis.iter().map(|cli| {
            let (status, tone) = probe_label(cli.executable_status);
            let version = cli.version.as_deref().unwrap_or(e2::VERSION_UNKNOWN.text());
            let agent_id = cli.agent_id.clone();
            let badges_id = agent_id.clone();
            div()
                .debug_selector(move || format!("inspector-cli-cell:{agent_id}"))
                .flex()
                .flex_col()
                .gap(px(rhythm::GAP_INNER_PX))
                .min_w_0()
                .overflow_hidden()
                .p(px(rhythm::GAP_CARD_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .bg(palette.surface_card)
                .border_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .min_w_0()
                        .gap(px(rhythm::GAP_INNER_PX))
                        .child(div().flex_shrink_0().child(
                            brand_icon(&cli.agent_id).render_in(sizing::ICON_MD_PX, palette),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_body_strong_app(palette, cx)
                                .when(!cli.installed, |name| {
                                    name.text_color(palette.text_secondary)
                                })
                                .child(redact_export_text(&cli.display_name, redact_home)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .max_w(gpui::relative(0.45))
                                .truncate()
                                .text_meta_app(palette, cx)
                                .child(redact_export_text(version, redact_home)),
                        ),
                )
                .child(
                    div()
                        .debug_selector(move || format!("inspector-cli-badges:{badges_id}"))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .min_w_0()
                        .gap(px(spacing::SPACE_1_5_PX))
                        .child(Badge::new(status, tone).size(BadgeSize::Micro))
                        .when(cli.supports_thinking, |cell| {
                            cell.child(
                                Badge::new(e2::THINKING_SUPPORT, BadgeTone::Neutral)
                                    .size(BadgeSize::Micro),
                            )
                        })
                        .when(cli.supports_live_steer, |cell| {
                            cell.child(
                                Badge::new(e2::STEER_SUPPORT, BadgeTone::Neutral)
                                    .size(BadgeSize::Micro),
                            )
                        })
                        .when(cli.supports_history_listing, |cell| {
                            cell.child(
                                Badge::new(e2::HISTORY_SUPPORT, BadgeTone::Neutral)
                                    .size(BadgeSize::Micro),
                            )
                        }),
                )
        }));
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(rhythm::GAP_CARD_PX))
        .child(
            div()
                .text_body_strong_app(palette, cx)
                .child(e2::CLI_HEALTH_MATRIX),
        )
        .child(grid)
}

fn render_history(
    data: &InspectorData,
    context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
    cx: &App,
) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(rhythm::GAP_CARD_PX))
        .p(px(rhythm::CARD_PAD_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
    let load_all = hooks.run(|shell, _, cx| shell.load_native_history(None, cx));
    block = block.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_body_strong_app(palette, cx)
                    .child(e2::HISTORY_TITLE),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(
                        Button::new("inspector-history-all", e2::HISTORY_FETCH)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Md)
                            .pill()
                            .bordered(palette.border_subtle)
                            .disabled(!context.native_history)
                            .on_click(load_all),
                    )
                    .children(
                        (!context.native_history)
                            .then(|| Badge::new(e2::CLI_CAPABILITY_MISSING, BadgeTone::Warning)),
                    ),
            ),
    );
    let action_note = if !context.connected {
        Some(HistoryActionBlocker::Offline.label())
    } else if !context.native_history_actions {
        Some(HistoryActionBlocker::CapabilityMissing.label())
    } else if data.history_action.is_some() {
        Some(HistoryActionBlocker::InProgress.label())
    } else {
        None
    };
    if let Some(note) = action_note {
        block = block.child(note_line(note, palette));
    }
    if let Some(error) = &data.history_action_error {
        let error = redact_export_text(error, context.redact_home);
        block = block.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_danger)
                .child(error),
        );
    }
    match &data.history {
        Load::Idle => block.child(note_line(e2::HISTORY_IDLE, palette)),
        Load::Loading => block.child(note_line(e2::HISTORY_LOADING, palette)),
        Load::Failed(reason) | Load::Localized { text: reason, .. } => block.child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.semantic_danger)
                .child(redact_export_text(reason, context.redact_home)),
        ),
        Load::Ready(entries) if entries.is_empty() => {
            block.child(empty_line(e2::HISTORY_EMPTY, palette))
        }
        Load::Ready(entries) => {
            let mut list = div()
                .id("inspector-history")
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0();
            let mut groups: std::collections::BTreeMap<
                &str,
                Vec<&soxu_protocol::NativeHistoryEntry>,
            > = std::collections::BTreeMap::new();
            for entry in entries {
                groups
                    .entry(
                        entry
                            .project_label
                            .as_deref()
                            .unwrap_or(e2::HISTORY_UNGROUPED.text()),
                    )
                    .or_default()
                    .push(entry);
            }
            for (project, group) in groups {
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(spacing::SPACE_2_PX))
                        .py(px(spacing::SPACE_HALF_PX))
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_secondary)
                        .child(redact_export_text(project, context.redact_home))
                        .child(
                            div()
                                .text_color(palette.text_tertiary)
                                .child(e2::HISTORY_TURNS_UNAVAILABLE),
                        ),
                );
                for entry in group {
                    let blocker = history_action_blocker(context, data, &entry.entry_id);
                    let disabled = blocker.is_some();
                    let resume_id = entry.entry_id.clone();
                    let fork_id = entry.entry_id.clone();
                    let resume = hooks.run(move |shell, window, cx| {
                        shell.native_history_action(
                            &resume_id,
                            crate::ui::requests::NativeHistoryAction::Resume,
                            window,
                            cx,
                        )
                    });
                    let fork = hooks.run(move |shell, window, cx| {
                        shell.native_history_action(
                            &fork_id,
                            crate::ui::requests::NativeHistoryAction::Fork,
                            window,
                            cx,
                        )
                    });
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(rhythm::GAP_TIGHT_PX))
                            .min_w_0()
                            .border_t_1()
                            .border_color(palette.border_hairline)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .min_w_0()
                                    .min_h(px(42.0))
                                    .gap(px(rhythm::GAP_INNER_PX))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(rhythm::GAP_TIGHT_PX))
                                            .child(
                                                div().flex_shrink_0().child(
                                                    brand_icon(&entry.agent_id)
                                                        .render_in(sizing::ICON_MD_PX, palette),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_body_strong_app(palette, cx)
                                                    .child(normalize_title(
                                                        &entry.title,
                                                        context.redact_home,
                                                    )),
                                            )
                                            .child(
                                                Badge::new(
                                                    entry.agent_id.clone(),
                                                    BadgeTone::Neutral,
                                                )
                                                .size(BadgeSize::Micro),
                                            )
                                            .when(entry.read_only, |row| {
                                                row.child(
                                                    Badge::new(
                                                        e2::HISTORY_READ_ONLY,
                                                        BadgeTone::Neutral,
                                                    )
                                                    .size(BadgeSize::Micro),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap(px(rhythm::GAP_INNER_PX))
                                            .child(
                                                Button::new(
                                                    SharedString::from(format!(
                                                        "history-resume:{}",
                                                        entry.entry_id
                                                    )),
                                                    e2::HISTORY_RESUME,
                                                )
                                                .variant(ButtonVariant::Secondary)
                                                .size(ButtonSize::Compact)
                                                .pill()
                                                .bordered(palette.border_subtle)
                                                .disabled(disabled)
                                                .on_click(resume),
                                            )
                                            .child(
                                                Button::new(
                                                    SharedString::from(format!(
                                                        "history-fork:{}",
                                                        entry.entry_id
                                                    )),
                                                    e2::HISTORY_FORK,
                                                )
                                                .variant(ButtonVariant::Secondary)
                                                .size(ButtonSize::Compact)
                                                .pill()
                                                .bordered(palette.border_subtle)
                                                .disabled(disabled)
                                                .on_click(fork),
                                            ),
                                    ),
                            )
                            .when(
                                blocker == Some(HistoryActionBlocker::InvalidHandle),
                                |row| {
                                    row.child(note_line(
                                        HistoryActionBlocker::InvalidHandle.label(),
                                        palette,
                                    ))
                                },
                            ),
                    );
                }
            }
            block.child(list)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn health_matrix_wraps_badges_inside_equal_columns(cx: &mut gpui::TestAppContext) {
        struct Matrix;
        impl gpui::Render for Matrix {
            fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let clis = ["claude", "opencode"].map(|agent_id| NativeCliDiagnostics {
                    agent_id: agent_id.into(),
                    display_name: agent_id.into(),
                    version: Some("1.2.3-long-version".into()),
                    installed: true,
                    executable_status: ProbeStatus::Available,
                    supports_thinking: true,
                    supports_live_steer: true,
                    supports_history_listing: true,
                    ..Default::default()
                });
                div()
                    .w(px(420.0))
                    .child(render_cli_health(&clis, true, &Palette::dark(), cx))
            }
        }
        cx.update(soxu_ui::init);
        let (_, visual) = cx.add_window_view(|_, _| Matrix);
        visual.run_until_parked();
        let left = visual
            .debug_bounds("inspector-cli-cell:claude")
            .expect("左列代理卡");
        let right = visual
            .debug_bounds("inspector-cli-cell:opencode")
            .expect("右列代理卡");
        let badges = visual
            .debug_bounds("inspector-cli-badges:claude")
            .expect("左列能力徽标区");
        assert_eq!(left.origin.y, right.origin.y);
        assert_eq!(left.size.width, right.size.width);
        assert!(left.origin.x + left.size.width + px(rhythm::CARD_PAD_PX) <= right.origin.x);
        assert!(badges.origin.x + badges.size.width <= left.origin.x + left.size.width);
        assert!(
            badges.size.height > px(rhythm::MATRIX_BADGE_HEIGHT_PX),
            "徽标必须换行而不是挤到右列"
        );
    }

    #[test]
    fn private_addresses_are_folded_but_public_kept() {
        assert_eq!(
            mask_private_ipv4("连接 http://192.168.1.20:7698/#offer=x"),
            "连接 http://内网地址已折叠:7698/#offer=x"
        );
        assert_eq!(mask_private_ipv4("10.0.0.5"), "内网地址已折叠");
        assert_eq!(mask_private_ipv4("172.20.3.4"), "内网地址已折叠");
        assert_eq!(mask_private_ipv4("203.0.113.9"), "203.0.113.9");
        assert_eq!(mask_private_ipv4("版本 1.2.3"), "版本 1.2.3");
    }
}
