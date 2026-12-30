//! 原生元数据的保守准入规则。仅作拒绝判定，不回显命中的值。

pub(super) fn sensitive_fragment(value: &str) -> bool {
    let lower = value.to_lowercase();
    [
        "authorization", "bearer", "password", "passwd", "token", "secret", "credential",
        "api_key", "api-key", "apikey", "private key", "-----begin", "密钥", "密码", "凭据",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
        || value.contains('@') // 包含邮件或 URL userinfo 的引用不外发。
        || value.contains('=')
        || value.chars().any(|ch| ch.is_control() && !ch.is_whitespace())
        || value.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|part| part.len() >= 24)
}
