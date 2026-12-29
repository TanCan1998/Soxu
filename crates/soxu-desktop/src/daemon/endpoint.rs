//! 守护进程连接地址：默认本机回环，环境变量仅供测试与高级用法覆盖。
//!
//! 只接受 `host:port`（IP 字面量）形式，不解析域名、不写任何全局配置。

use crate::i18n::{LocalizedSource, MsgKey};
use std::fmt;
use std::net::SocketAddr;

/// 守护进程默认监听地址（与 `soxu-daemon` 默认绑定一致）。
pub const DEFAULT_DAEMON_ADDR: &str = "127.0.0.1:7698";

/// 覆盖守护进程地址的环境变量（仅测试/高级用法，不落盘）。
pub const DAEMON_ADDR_ENV: &str = "SOXU_DAEMON_ADDR";

/// 已验证的守护进程地址。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonEndpoint {
    addr: SocketAddr,
}

/// 地址解析失败。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndpointError;

impl EndpointError {
    pub(crate) fn localized_source(&self) -> LocalizedSource {
        LocalizedSource::new(MsgKey::LegacyDaemonFEndpointParseFailed.as_str())
            .with_raw("example", DEFAULT_DAEMON_ADDR)
    }
}

impl fmt::Display for EndpointError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.localized_source().render())
    }
}

impl std::error::Error for EndpointError {}

impl DaemonEndpoint {
    /// 默认本机地址。
    pub fn local() -> Self {
        Self {
            addr: SocketAddr::from(([127, 0, 0, 1], 7698)),
        }
    }

    /// 解析 `host:port`；容忍 `ws://` / `http://` 前缀与 `/ws` 路径。
    pub fn parse(raw: &str) -> Result<Self, EndpointError> {
        let trimmed = raw.trim();
        let without_scheme = trimmed
            .strip_prefix("ws://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .unwrap_or(trimmed);
        let authority = without_scheme
            .split('/')
            .next()
            .unwrap_or(without_scheme)
            .trim();
        let addr = authority.parse().map_err(|_| EndpointError)?;
        Ok(Self { addr })
    }

    /// 读环境变量覆盖；变量缺失或为空时回落默认地址。
    pub fn from_env() -> Result<Self, EndpointError> {
        match std::env::var(DAEMON_ADDR_ENV) {
            Ok(raw) if !raw.trim().is_empty() => Self::parse(&raw),
            Ok(_) | Err(std::env::VarError::NotPresent) => Ok(Self::local()),
            Err(std::env::VarError::NotUnicode(_)) => Err(EndpointError),
        }
    }

    /// 规范化后的 `host:port`。
    pub fn addr(&self) -> String {
        self.addr.to_string()
    }

    /// 仅回环 IP 允许自动启动本机守护进程。
    pub(crate) fn is_loopback(&self) -> bool {
        self.addr.ip().is_loopback()
    }

    /// WS 端点 URL（协议固定 `/ws`）。
    pub fn ws_url(&self) -> String {
        format!("ws://{}/ws", self.addr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_loopback_7698() {
        let endpoint = DaemonEndpoint::local();
        assert_eq!(endpoint.addr(), DEFAULT_DAEMON_ADDR);
        assert_eq!(endpoint.ws_url(), "ws://127.0.0.1:7698/ws");
    }

    #[test]
    fn parses_plain_and_decorated_forms() {
        for raw in [
            "127.0.0.1:1",
            " 127.0.0.1:1 ",
            "ws://127.0.0.1:1/ws",
            "http://127.0.0.1:1",
        ] {
            assert_eq!(
                DaemonEndpoint::parse(raw).expect("应接受回环地址").addr(),
                "127.0.0.1:1",
                "输入 {raw}"
            );
        }
    }

    #[test]
    fn rejects_hostname_and_missing_port() {
        for raw in ["localhost:7698", "127.0.0.1", "", "ws://"] {
            assert!(
                DaemonEndpoint::parse(raw).is_err(),
                "输入 {raw} 应被拒绝（不解析域名、端口必填）"
            );
        }
    }
}
