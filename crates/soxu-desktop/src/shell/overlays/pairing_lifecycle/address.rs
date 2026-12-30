//! 只做地址词法判定，不把非回环地址误称为已实测连通。

use std::net::IpAddr;
use tokio_tungstenite::tungstenite::http::Uri;

pub(super) fn phone_host_usable(url: &str) -> bool {
    let Some(uri) = parse_http_url(url) else {
        return false;
    };
    let Some(host) = uri.host() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host.parse::<IpAddr>() {
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
            _ => ip,
        };
        return !ip.is_loopback() && !ip.is_unspecified();
    }
    // 浏览器可能把非规范数字地址解释为 IPv4；拒绝此类歧义及本地域名。
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    !host.is_empty()
        && host != "localhost"
        && !host.ends_with(".localhost")
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
        && host.split('.').next_back().is_some_and(|label| {
            !label.is_empty()
                && !label.bytes().all(|byte| byte.is_ascii_digit())
                && !label.starts_with("0x")
        })
}

fn parse_http_url(url: &str) -> Option<Uri> {
    let uri = url.split('#').next()?.parse::<Uri>().ok()?;
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || uri.authority()?.as_str().contains('@')
    {
        return None;
    }
    Some(uri)
}

/// 仅投影真实 scheme/authority；路径、查询和片段可能携带凭据，不直接展示。
pub(in crate::shell::overlays) fn displayed_url(url: &str) -> String {
    let base = parse_http_url(url)
        .and_then(|uri| Some(format!("{}://{}", uri.scheme_str()?, uri.authority()?)))
        .unwrap_or_default();
    format!(
        "{}/#offer={}",
        super::super::inspector::mask_private_ipv4(&base),
        crate::modals::inspector::MASK
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_mobile_unreachable_and_ambiguous_hosts() {
        for url in [
            "http://127.0.0.1:7698/#offer=fixture",
            "http://127.8.0.2",
            "http://localhost:7698",
            "https://LOCALHOST./",
            "http://[::1]:7698",
            "http://0.0.0.0:7698",
            "http://[::]",
            "http://[::ffff:127.0.0.1]",
            "http://127.1",
            "http://2130706433",
            "http://0x7f000001",
            "http://fixture@192.168.1.2",
            "not-a-url",
        ] {
            assert!(!phone_host_usable(url), "{url}");
        }
        for url in [
            "http://192.168.1.2:7698/#offer=fixture",
            "https://relay.example.org/",
            "http://[fd00::2]:7698/",
        ] {
            assert!(phone_host_usable(url), "{url}");
        }
    }

    #[test]
    fn display_strips_query_fragment_and_userinfo() {
        let text = displayed_url("http://192.168.1.2:7698/?auth=fixture#offer=fixture");
        assert!(!text.contains("192.168.1.2") && !text.contains("fixture"));
        assert!(text.contains("#offer="));
        assert!(!displayed_url("https://fixture@host/#offer=fixture").contains("fixture"));
    }
}
