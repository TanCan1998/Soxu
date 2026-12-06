//! 启动环境透视器：真实诊断 + 原生历史 + 脱敏折叠（`pages/04` §5.2）。

use gpui::prelude::*;
use gpui::{Div, ParentElement, SharedString, Styled, div, px};
use soxu_protocol::{EnvironmentMode, NativeCliDiagnostics, ProbeStatus};

use super::data::{InspectorData, Load, OverlayContext};
use super::{Hooks, empty_line, note_line};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

/// 内网 IPv4 折叠：把 `10/8`、`192.168/16`、`172.16/12` 段替换为占位词。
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
        let octets: Vec<&str> = candidate.split('.').collect();
        let private = octets.len() == 4
            && octets[0] == "10"
            || (octets.len() == 4 && octets[0] == "192" && octets[1] == "168")
            || (octets.len() == 4
                && octets[0] == "172"
                && octets[1].parse::<u8>().is_ok_and(|value| (16..=31).contains(&value)));
        if private && octets.iter().all(|octet| octet.parse::<u8>().is_ok()) {
            out.push_str("内网地址已折叠");
        } else {
            out.push_str(candidate);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// 诊断可用性说明。
pub(super) fn mode_label(mode: EnvironmentMode) -> &'static str {
    match mode {
        EnvironmentMode::MagpieManaged => "Magpie 托管",
        EnvironmentMode::StandaloneNative => "原生独立直连",
        EnvironmentMode::Unknown => "场景未知",
    }
}

fn probe_label(status: ProbeStatus) -> (&'static str, BadgeTone) {
    match status {
        ProbeStatus::Available => ("可用", BadgeTone::Success),
        ProbeStatus::Missing => ("缺失", BadgeTone::Warning),
        ProbeStatus::Unreadable => ("不可读", BadgeTone::Warning),
        ProbeStatus::Invalid => ("格式非法", BadgeTone::Danger),
        ProbeStatus::NotChecked => ("未检测", BadgeTone::Neutral),
    }
}

pub(super) fn render(
    data: &InspectorData,
    _context: &OverlayContext,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .min_h_0();
    column = column.child(note_line("只读 · 敏感键已脱敏 · 内网地址已折叠", palette));
    column = column.child(render_diagnostics(data, palette, hooks));
    column = column.child(render_history(data, palette, hooks));
    column
}

fn render_diagnostics(data: &InspectorData, palette: &Palette, hooks: &Hooks) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .p(px(spacing::SPACE_3_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card_muted)
        .border_1()
        .border_color(palette.border_subtle);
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
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child("本机启动环境与路由"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(
                        Button::new("inspector-rescan", "重新探测")
                            .variant(ButtonVariant::Ghost)
                            .on_click(rescan),
                    )
                    .child(
                        Button::new("inspector-copy", "复制摘要")
                            .variant(ButtonVariant::Secondary)
                            .on_click(copy),
                    ),
            ),
    );
    match &data.diagnostics {
        Load::Idle => block.child(note_line("尚未请求诊断", palette)),
        Load::Loading => block.child(note_line("正在探测本机环境…", palette)),
        Load::Failed(reason) => block.child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.semantic_danger)
                .child(reason.clone()),
        ),
        Load::Ready(diagnostics) => {
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(Badge::new(mode_label(diagnostics.mode), BadgeTone::Accent))
                    .child(match (diagnostics.gateway_checked, diagnostics.gateway_reachable) {
                        (true, true) => Badge::new(
                            match diagnostics.gateway_latency_ms {
                                Some(latency) => format!("网关可达 {latency}ms"),
                                None => "网关可达".to_owned(),
                            },
                            BadgeTone::Success,
                        ),
                        (true, false) => Badge::new("网关不可达", BadgeTone::Danger),
                        (false, _) => Badge::new("网关未探测", BadgeTone::Neutral),
                    })
                    .child(Badge::new(
                        format!(
                            "MCP 共享 {} / 直连 {}",
                            diagnostics.mcp.shared, diagnostics.mcp.direct
                        ),
                        BadgeTone::Neutral,
                    ))
                    .child(Badge::new(
                        format!(
                            "Skill 路由 {} / 直连 {}",
                            diagnostics.skills.routed, diagnostics.skills.direct
                        ),
                        BadgeTone::Neutral,
                    )),
            );
            let (mcp_label, mcp_tone) = probe_label(diagnostics.mcp.services_status);
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(Badge::new(format!("MCP 服务清单：{mcp_label}"), mcp_tone))
                    .child({
                        let (label, tone) = probe_label(diagnostics.skills.entries_status);
                        Badge::new(format!("Skill 路由表：{label}"), tone)
                    }),
            );
            block = block.child(render_cli_health(&diagnostics.native_clis, palette));
            block
        }
    }
}

fn render_cli_health(clis: &[NativeCliDiagnostics], palette: &Palette) -> Div {
    if clis.is_empty() {
        return note_line("未探测到任何原生 CLI", palette);
    }
    let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
    for cli in clis {
        let (status, tone) = probe_label(cli.executable_status);
        let version = cli.version.as_deref().unwrap_or("版本未知");
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .text_size(px(typography::TEXT_MICRO_PX))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(150.0))
                    .text_color(if cli.installed {
                        palette.text_primary
                    } else {
                        palette.text_ghost
                    })
                    .child(cli.display_name.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(palette.text_tertiary)
                    .child(version.to_owned()),
            )
            .child(Badge::new(status, tone));
        if cli.supports_thinking {
            row = row.child(Badge::new("思考档", BadgeTone::Neutral));
        }
        if cli.supports_live_steer {
            row = row.child(Badge::new("热纠偏", BadgeTone::Neutral));
        }
        if cli.supports_history_listing {
            row = row.child(Badge::new("历史可读", BadgeTone::Neutral));
        }
        list = list.child(row);
    }
    list
}

fn render_history(data: &InspectorData, palette: &Palette, hooks: &Hooks) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .p(px(spacing::SPACE_3_PX))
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
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child("本机原生历史（只读）"),
            )
            .child(
                Button::new("inspector-history-all", "读取最近 50 条")
                    .variant(ButtonVariant::Secondary)
                    .on_click(load_all),
            ),
    );
    match &data.history {
        Load::Idle => block.child(note_line("尚未读取原生历史", palette)),
        Load::Loading => block.child(note_line("正在读取…", palette)),
        Load::Failed(reason) => block.child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.semantic_danger)
                .child(reason.clone()),
        ),
        Load::Ready(entries) if entries.is_empty() => {
            block.child(empty_line("没有可读的原生历史条目", palette))
        }
        Load::Ready(entries) => {
            let mut list = div()
                .id("inspector-history")
                .flex()
                .flex_col()
                .max_h(px(220.0))
                .overflow_y_scroll();
            for entry in entries {
                let project = entry
                    .project_label
                    .as_deref()
                    .map_or_else(String::new, |project| format!(" · {project}"));
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(spacing::SPACE_2_PX))
                        .py(px(spacing::SPACE_HALF_PX))
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(palette.text_tertiary)
                                .child(entry.agent_id.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(palette.text_primary)
                                .child(format!("{}{project}", normalize_title(&entry.title))),
                        ),
                );
            }
            block.child(list)
        }
    }
}

/// 标题脱敏归一：折叠内网地址并压缩空白。
fn normalize_title(title: &str) -> String {
    let masked = mask_private_ipv4(title);
    SharedString::from(masked.split_whitespace().collect::<Vec<_>>().join(" ")).to_string()
}

/// 脱敏后的环境摘要（复制到剪贴板/Issue 的纯文本）。
pub(super) fn summary(data: &InspectorData) -> String {
    let Some(diagnostics) = data.diagnostics.ready() else {
        return data.diagnostics.error().unwrap_or_default().to_owned();
    };
    let mut lines = Vec::new();
    lines.push(format!("环境：{}", mode_label(diagnostics.mode)));
    lines.push(format!(
        "网关：{} / 延迟 {}ms",
        if diagnostics.gateway_reachable {
            "可达"
        } else {
            "不可达"
        },
        diagnostics
            .gateway_latency_ms
            .map_or_else(|| "-".to_owned(), |latency| latency.to_string())
    ));
    lines.push(format!(
        "MCP：共享 {} / 直连 {} / 未知 {}",
        diagnostics.mcp.shared, diagnostics.mcp.direct, diagnostics.mcp.unknown
    ));
    lines.push(format!(
        "Skill：路由 {} / 直连 {} / 未知 {}",
        diagnostics.skills.routed, diagnostics.skills.direct, diagnostics.skills.unknown
    ));
    for cli in &diagnostics.native_clis {
        lines.push(format!(
            "CLI {}：{} {}",
            cli.agent_id,
            if cli.installed { "已安装" } else { "未安装" },
            cli.version.as_deref().unwrap_or("版本未知")
        ));
    }
    mask_private_ipv4(&lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn titles_are_normalized() {
        assert_eq!(normalize_title("  项目   192.168.0.2  "), "项目 内网地址已折叠");
    }
}
