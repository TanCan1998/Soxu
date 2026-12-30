//! 原生元数据的保守准入规则。仅作拒绝判定，不回显命中的值。

/// 显式凭据文件名与相对路径准入；仅按路径片段与完整 token 判定，不回显原文。
pub(super) fn sensitive_path(value: &str) -> bool {
    let normalized = value.replace('\\', "/").to_lowercase();
    let parts: Vec<&str> = normalized
        .split(|ch: char| ch.is_whitespace() || "/\"'`()[]{}<>,;".contains(ch))
        .map(|part| part.trim_end_matches('.'))
        .filter(|part| !part.is_empty())
        .collect();
    for (index, part) in parts.iter().enumerate() {
        if *part == ".env"
            || part.starts_with(".env.")
            || *part == "id_rsa"
            || *part == "id_ed25519"
            || part.starts_with("id_rsa.")
            || part.starts_with("id_ed25519.")
            || *part == "credentials.json"
            || *part == "redact.key"
            || *part == "daemon-keypair.json"
            || *part == "local-credential"
            || part.ends_with(".pem")
            || part.ends_with(".key")
        {
            return true;
        }
        if parts.get(index.wrapping_sub(1)) == Some(&".git") && *part == "config" {
            return true;
        }
        if parts.get(index.wrapping_sub(1)) == Some(&".aws") && *part == "credentials" {
            return true;
        }
    }
    false
}

pub(super) fn sensitive_fragment(value: &str) -> bool {
    let lower = value.to_lowercase();
    [
        "authorization",
        "bearer",
        "password",
        "passwd",
        "token",
        "secret",
        "credential",
        "api_key",
        "api-key",
        "apikey",
        "private key",
        "private-key",
        "private_key",
        "access-key",
        "access_key",
        "-----begin",
        "密钥",
        "密码",
        "凭据",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
        || value.contains(['@', '='])
        || sensitive_path(value)
        || value.chars().any(hidden_control)
        || address_like(value)
        || opaque_value(value)
}

fn hidden_control(ch: char) -> bool {
    (ch.is_control() && !matches!(ch, '\t' | '\r' | '\n'))
        || matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

fn address_like(value: &str) -> bool {
    value
        .split(|ch: char| !ch.is_ascii_hexdigit() && !matches!(ch, '.' | ':'))
        .any(|part| {
            let part = part.trim_matches('.');
            part.parse::<std::net::IpAddr>().is_ok()
                || (part.bytes().filter(|&byte| byte == b'.').count() >= 3
                    && part
                        .bytes()
                        .all(|byte| byte == b'.' || byte.is_ascii_digit()))
        })
}

fn opaque_value(value: &str) -> bool {
    let mut adjacent_short_bytes: usize = 0;
    let mut adjacent_short_groups = 0;
    for part in value
        .split(|ch: char| !ch.is_ascii_alphanumeric() && !"-_.+".contains(ch))
        .filter(|part| !part.is_empty())
    {
        let digits = part.bytes().filter(u8::is_ascii_digit).count();
        let upper = part.bytes().filter(u8::is_ascii_uppercase).count();
        let lower = part.bytes().filter(u8::is_ascii_lowercase).count();
        let size = digits + upper + lower;
        if size >= 24
            || digits >= 9
            || (size >= 12 && digits >= 2 && upper + lower >= 3)
            || (size >= 12 && upper >= 3 && lower >= 3)
        {
            return true;
        }
        if (3..=8).contains(&size) && digits > 0 && upper + lower > 0 {
            adjacent_short_bytes += size;
            adjacent_short_groups += 1;
            if adjacent_short_groups >= 3 && adjacent_short_bytes >= 12 {
                return true;
            }
        } else {
            adjacent_short_bytes = 0;
            adjacent_short_groups = 0;
        }
    }
    false
}

pub(super) fn safe_history_text(text: &str, private_names: &[String]) -> bool {
    let lower = text.to_lowercase();
    !text.trim().is_empty()
        && !text.contains(['/', '\\', ':', '~'])
        && !sensitive_fragment(text)
        && !private_names.iter().any(|name| lower.contains(name))
}

pub(super) fn safe_project_name(name: &str, private_names: &[String]) -> bool {
    name.chars().count() <= 80
        && name.chars().any(char::is_alphabetic)
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || " -_".contains(ch))
        && name.trim() == name
        && safe_history_text(name, private_names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_path_blocks_explicit_secret_files_and_relative_paths() {
        for value in [
            ".env",
            ".env.local",
            "./.env.production",
            "config/.env",
            "id_rsa",
            "~/.ssh/id_rsa",
            "id_ed25519",
            "keys/id_ed25519.pub",
            "certs/client.pem",
            "keystore/service.key",
            "config/credentials.json",
            "redact.key",
            "daemon-keypair.json",
            "local-credential",
            "repo/.git/config",
            "home/.aws/credentials",
            r"windows\repo\.git\config",
        ] {
            assert!(sensitive_path(value), "必须拒绝敏感路径 {value}");
            assert!(
                sensitive_fragment(value),
                "统一准入必须拒绝敏感路径 {value}"
            );
        }
    }

    #[test]
    fn sensitive_path_keeps_ordinary_source_references() {
        for value in [
            "source.rs",
            "crates/soxu-daemon/src/lib.rs",
            "docs/.gitignore",
            "fixtures/credentials.json.example",
            "README.md",
        ] {
            assert!(!sensitive_path(value), "普通路径不得被误拒 {value}");
        }
    }
}
