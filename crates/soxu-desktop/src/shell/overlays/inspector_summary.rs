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

/// 自由文本仅在所有凭据模式均未命中时才允许展示；路径偏好绝不关闭凭据屏蔽。
pub(crate) fn redact_export_text(value: &str, redact_home: bool) -> String {
    let lower = decode_ascii_escapes(value).to_ascii_lowercase();
    let userinfo = [value, lower.as_str()].into_iter().any(|text| {
        text.match_indices("://").any(|(index, _)| {
            text[index + 3..]
                .split(['/', '?', '#', ' ', '\t', '\r', '\n'])
                .next()
                .is_some_and(|authority| authority.contains('@'))
        })
    });
    if userinfo
        || is_sensitive_key(&lower)
        || [
            "authorization",
            "bearer ",
            "passwd=",
            "auth=",
            "offer=",
            "-----begin",
            "sk-",
            "ghp_",
            "github_pat_",
            "gho_",
            "xoxb-",
            "xoxp-",
            "aiza",
            "akia",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return MASK.to_owned();
    }
    let value = mask_url_query_and_fragment(value);
    let value = if redact_home {
        fold_home_paths(&value)
    } else {
        value
    };
    mask_private_ipv4(&mask_ipv6(&value))
}

/// 自由文本中的网络链接一律屏蔽查询串与片段，不依赖参数名黑名单。
fn mask_url_query_and_fragment(text: &str) -> String {
    const SCHEMES: [&str; 4] = ["http://", "https://", "ws://", "wss://"];
    let lower = text.to_ascii_lowercase();
    let mut masked = String::with_capacity(text.len());
    let mut cursor = 0;
    while cursor < text.len() {
        let next = SCHEMES
            .iter()
            .filter_map(|scheme| {
                lower[cursor..]
                    .find(scheme)
                    .map(|offset| (cursor + offset, scheme.len()))
            })
            .min_by_key(|(start, _)| *start);
        let Some((start, scheme_len)) = next else {
            masked.push_str(&text[cursor..]);
            break;
        };
        masked.push_str(&text[cursor..start]);
        let authority_start = start + scheme_len;
        let url_end = text[authority_start..]
            .find(|character: char| {
                character.is_whitespace()
                    || character.is_control()
                    || matches!(character, '"' | '\'' | '<' | '>' | '`')
            })
            .map_or(text.len(), |offset| authority_start + offset);
        let url = &text[start..url_end];
        if let Some(index) = url.find(['?', '#']) {
            masked.push_str(&url[..index]);
            masked.push_str(MASK);
        } else {
            masked.push_str(url);
        }
        cursor = url_end;
    }
    masked
}

/// 标题脱敏归一：折叠内网地址并压缩空白。
pub(super) fn normalize_title(title: &str, redact_home: bool) -> String {
    let masked = redact_export_text(title, redact_home);
    masked.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 仅用于识别经过百分号转义的敏感键/用户信息，不改变展示原文。
fn decode_ascii_escapes(value: &str) -> String {
    let mut bytes = value.as_bytes().iter().copied().peekable();
    let mut decoded = Vec::with_capacity(value.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut probe = bytes.clone();
            if let (Some(a), Some(b)) = (probe.next(), probe.next())
                && let (Some(a), Some(b)) = ((a as char).to_digit(16), (b as char).to_digit(16))
            {
                decoded.push((a * 16 + b) as u8);
                bytes = probe;
                continue;
            }
        }
        decoded.push(byte);
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn fold_home_paths(value: &str) -> String {
    value
        .split_inclusive(char::is_whitespace)
        .map(|part| {
            let mut folded = redact_home_in_paths(part);
            // 同一个文本片段可能包含多个路径；每次折叠至少消去一个主目录段。
            loop {
                let next = redact_home_in_paths(&folded);
                if next == folded {
                    break folded;
                }
                folded = next;
            }
        })
        .collect()
}

/// IPv6 字面量同样属于诊断隐私信息；对完整地址和疑似压缩地址保守屏蔽。
fn mask_ipv6(text: &str) -> String {
    let is_address_char = |c: char| c.is_ascii_hexdigit() || c == ':' || c == '.';
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(is_address_char) {
        result.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail.find(|c| !is_address_char(c)).unwrap_or(tail.len());
        let candidate = &tail[..end];
        let address = candidate.trim_end_matches('.');
        if address.parse::<std::net::Ipv6Addr>().is_ok() || address.contains("::") {
            result.push_str(e2::LAN_ADDRESS_REDACTED.text());
            result.push_str(&candidate[address.len()..]);
        } else {
            result.push_str(candidate);
        }
        rest = &tail[end..];
    }
    result.push_str(rest);
    result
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

    #[test]
    fn credentials_are_masked_independently_of_path_preference() {
        for input in [
            "https://person:fixture@host/path",
            "https://person:fixture%2Fvalue@host/path",
            "ws://fixture@host",
            "Https://fixture%40host/path",
            "Authorization: Basic fixture",
            "authorization: Bearer fixture",
            "Proxy-Authorization: Basic fixture",
            "https://host/?token=fixture",
            "https://host/?access_token=fixture",
            "https://host/?API_KEY=fixture",
            "https://host/?apikey=fixture",
            "https://host/?SECRET=fixture",
            "https://host/?Password=fixture",
            "https://host/?PASSWD=fixture",
            "https://host/?AUTH=fixture",
            "https://host/?key=fixture",
            "https://host/#offer=fixture",
            "https://host/?%61uth=fixture",
            "-----BEGIN fixture",
            "sk-fixture",
            "ghp_fixture",
            "github_pat_fixture",
            "gho_fixture",
            "xoxb-fixture",
            "xoxp-fixture",
            "AIzaFixture",
            "AKIAFixture",
        ] {
            for redact_home in [false, true] {
                assert_eq!(
                    redact_export_text(input, redact_home),
                    MASK,
                    "凭据格式须屏蔽"
                );
            }
        }
    }

    #[test]
    fn urls_mask_query_and_fragment_for_every_scheme_in_both_path_modes() {
        for scheme in ["http://", "https://", "ws://", "wss://", "HTTPS://"] {
            let url = format!("{scheme}example.test/download?sig=fixture");
            for redact_home in [false, true] {
                let output = redact_export_text(&url, redact_home);
                assert_eq!(output, format!("{scheme}example.test/download{MASK}"));
                assert!(!output.contains("sig"));
                assert!(!output.contains("fixture"));
            }
            let fragment = format!("{scheme}example.test/download#view=fixture");
            for redact_home in [false, true] {
                let output = redact_export_text(&fragment, redact_home);
                assert_eq!(output, format!("{scheme}example.test/download{MASK}"));
                assert!(!output.contains("view"));
                assert!(!output.contains("fixture"));
            }
            let both = format!("{scheme}example.test/download?sig=fixture#view=fixture");
            for redact_home in [false, true] {
                let output = redact_export_text(&both, redact_home);
                assert_eq!(output, format!("{scheme}example.test/download{MASK}"));
            }
            let fragment = format!("{scheme}example.test/download#offer=fixture");
            for redact_home in [false, true] {
                assert_eq!(redact_export_text(&fragment, redact_home), MASK);
            }
        }
        let inline = "连接 https://example.test/download?sig=fixture 失败";
        for redact_home in [false, true] {
            assert_eq!(
                redact_export_text(inline, redact_home),
                format!("连接 https://example.test/download{MASK} 失败")
            );
        }
    }

    #[test]
    fn titles_are_normalized() {
        assert_eq!(
            normalize_title("  项目   192.168.0.2  ", true),
            "项目 内网地址已折叠"
        );
    }

    #[test]
    fn path_switch_keeps_private_network_masking() {
        for path in [
            r"C:\Users\example\project",
            "C:/Users/example/project",
            "/home/example/project",
            "/Users/example/project",
        ] {
            assert_eq!(redact_export_text(path, true), "~/project");
            assert_eq!(redact_export_text(path, false), path);
        }
        let input = "C:/Users/example/project /home/example/other";
        assert_eq!(redact_export_text(input, true), "~/project ~/other");
        for addr in [
            "10.0.0.5",
            "192.168.1.20",
            "172.20.1.2",
            "127.0.0.1",
            "169.254.2.3",
            "fd00::1",
            "fe80::1",
            "::1",
        ] {
            for redact_home in [false, true] {
                let output = redact_export_text(&format!("fixture {addr}."), redact_home);
                assert!(!output.contains(addr), "私网地址不得外泄");
            }
        }
    }
}
