//! 诊断摘要：复制到剪贴板/Issue 的纯文本投影（脱敏后输出）。

use crate::i18n::wave_e2_text as e2;

use super::data::InspectorData;
use super::inspector::{mask_private_ipv4, mode_label};

impl crate::shell::WorkbenchShell {
    pub(in crate::shell) fn environment_summary_for_preferences(
        &self,
        cx: &gpui::Context<Self>,
    ) -> String {
        self.overlay_host
            .read(cx)
            .environment_summary(self.preferences.current().redact_home_path)
    }
}
use crate::modals::inspector::{MASK, is_sensitive_key, redact_home_in_paths};

/// RPC 不提供凭据明文；额外防护外部失败/标题中的疑似敏感字段，独立于路径偏好。
pub(super) fn redact_export_text(value: &str, redact_home: bool) -> String {
    let lower = value.to_ascii_lowercase();
    if is_sensitive_key(&lower)
        || ["sk-", "ghp_", "github_pat_", "-----begin", "bearer "]
            .iter()
            .any(|marker| lower.contains(marker))
    {
        return MASK.to_owned();
    }
    let value = if redact_home {
        redact_home_in_paths(value)
    } else {
        value.to_owned()
    };
    mask_private_ipv4(&value)
}

/// 脱敏后的环境摘要（复制到剪贴板/Issue 的纯文本）。
pub(super) fn summary(data: &InspectorData, redact_home: bool) -> String {
    let Some(diagnostics) = data.diagnostics.ready() else {
        return redact_export_text(data.diagnostics.error().unwrap_or_default(), redact_home);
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
            redact_export_text(&cli.agent_id, redact_home),
            if cli.installed {
                e2::CLI_INSTALLED
            } else {
                e2::CLI_NOT_INSTALLED
            },
            redact_export_text(
                cli.version.as_deref().unwrap_or(e2::VERSION_UNKNOWN.text()),
                redact_home
            )
        ));
    }
    mask_private_ipv4(&lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::super::data::Load;
    use super::*;

    #[test]
    fn export_path_preference_never_turns_off_secret_masking() {
        let path = "C:/Users/example/project";
        let mut data = InspectorData {
            diagnostics: Load::Failed(path.into()),
            ..Default::default()
        };
        assert_eq!(summary(&data, true), "~/project");
        assert_eq!(summary(&data, false), path);
        data.diagnostics = Load::Failed("TOKEN=fixture-value".into());
        assert_eq!(summary(&data, true), MASK);
        assert_eq!(summary(&data, false), MASK);
        assert_eq!(
            redact_export_text("/home/example/project", true),
            "~/project"
        );
        assert_eq!(
            redact_export_text("/home/example/project", false),
            "/home/example/project"
        );
    }
}
