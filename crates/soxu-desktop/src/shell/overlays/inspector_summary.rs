//! 诊断摘要：复制到剪贴板/Issue 的纯文本投影（脱敏后输出）。

use crate::i18n::wave_e2_text as e2;

use super::data::InspectorData;
use super::inspector::{mask_private_ipv4, mode_label};

/// 脱敏后的环境摘要（复制到剪贴板/Issue 的纯文本）。
pub(super) fn summary(data: &InspectorData) -> String {
    let Some(diagnostics) = data.diagnostics.ready() else {
        return data.diagnostics.error().unwrap_or_default().to_owned();
    };
    let mut lines = Vec::new();
    lines.push(e2::environment_summary(mode_label(diagnostics.mode)));
    lines.push(e2::gateway_summary(
        if diagnostics.gateway_reachable {
            e2::REACHABLE
        } else {
            e2::UNREACHABLE
        },
        diagnostics
            .gateway_latency_ms
            .map_or_else(|| "-".to_owned(), |latency| latency.to_string()),
    ));
    lines.push(e2::mcp_summary(
        diagnostics.mcp.shared,
        diagnostics.mcp.direct,
        diagnostics.mcp.unknown,
    ));
    lines.push(e2::skill_summary(
        diagnostics.skills.routed,
        diagnostics.skills.direct,
        diagnostics.skills.unknown,
    ));
    for cli in &diagnostics.native_clis {
        lines.push(format!(
            "CLI {}：{} {}",
            cli.agent_id,
            if cli.installed {
                e2::CLI_INSTALLED
            } else {
                e2::CLI_NOT_INSTALLED
            },
            cli.version.as_deref().unwrap_or(e2::VERSION_UNKNOWN.text())
        ));
    }
    mask_private_ipv4(&lines.join("\n"))
}
