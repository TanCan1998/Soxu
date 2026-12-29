//! 连接状态与状态栏文案（纯逻辑，无 IO、无 GPUI 依赖）。

use std::time::Duration;

use crate::i18n::{I18n, LocalizedSource};
use soxu_protocol::{DaemonFeature, DaemonFeatureSet};

use super::projection::SnapshotCounts;

/// 连接状态机。
///
/// 与 t3code 一致：`NeedsPairing` 是终态等待显式唤醒，不得自行重试；
/// `Online` 只表示传输健康，数据新鲜度看 [`DaemonStatus::last_applied`] 与
/// [`DaemonStatus::latest_seq`] 的差值。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ConnectionState {
    /// 未连接（首次启动或握手被拒后停等）。
    #[default]
    Offline,
    /// 正在建立连接/握手。
    Connecting,
    /// 已连接并拿到首屏快照。
    Online,
    /// 断线退避中。
    Reconnecting {
        /// 本次重连轮次（1 起）。
        attempt: u32,
        /// 距下次尝试的剩余时间。
        next_in: Duration,
    },
    /// 守护进程要求配对（HTTP 401/403），等待显式重连或应用重启。
    NeedsPairing,
}

/// 状态栏与诊断所需的连接事实。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DaemonStatus {
    pub state: ConnectionState,
    pub daemon_version: Option<String>,
    pub protocol_version: Option<u32>,
    pub counts: SnapshotCounts,
    pub latest_seq: Option<u64>,
    pub last_applied: Option<u64>,
    pub dropped_events: u64,
    /// 最近一次失败原因，断连时在状态栏展示。
    pub last_error: Option<String>,
    /// 界面生成的连接错误来源，外部协议原因原样保留。
    pub last_error_source: Option<crate::i18n::LocalizedSource>,
    /// 本连接握手中守护进程声明的能力位。
    ///
    /// `None` 表示未知/旧版守护进程未声明：一律按「不可用」处理，绝不因连接成功
    /// 就认为新能力具备；重连时必须先清空（不得用上一次连接的结论）。
    pub capabilities: Option<DaemonFeatureSet>,
}

impl DaemonStatus {
    pub fn offline() -> Self {
        Self::default()
    }

    pub(crate) fn set_error_source(&mut self, source: LocalizedSource) {
        self.last_error_source = Some(source);
        self.relocalize_error();
    }

    pub(crate) fn relocalize_error(&mut self) {
        if let Some(source) = &self.last_error_source {
            self.last_error = Some(source.render());
        }
    }

    /// 本连接是否已协商某个能力位。
    ///
    /// 缺省关闭：未声明、未连接、旧版守护进程全部返回 `false`。
    #[must_use]
    pub fn supports(&self, feature: DaemonFeature) -> bool {
        self.capabilities
            .as_ref()
            .is_some_and(|declared| declared.is_enabled(feature))
    }

    /// 状态栏文案。模板占位符统一用 `{name}`。
    pub fn status_text(&self, i18n: &I18n) -> String {
        match &self.state {
            ConnectionState::Offline => i18n.t("shell.statusbar.daemon_offline").to_string(),
            ConnectionState::Connecting => i18n.t("shell.statusbar.daemon_connecting").to_string(),
            ConnectionState::Online => fill(
                &i18n.t("shell.statusbar.daemon_online"),
                &[
                    (
                        "version",
                        self.daemon_version
                            .clone()
                            .unwrap_or_else(|| "?".to_owned()),
                    ),
                    ("projects", self.counts.projects.to_string()),
                    ("workspaces", self.counts.workspaces.to_string()),
                    ("sessions", self.counts.sessions.to_string()),
                    ("approvals", self.counts.pending_approvals.to_string()),
                ],
            ),
            ConnectionState::Reconnecting { next_in, .. } => fill(
                &i18n.t("shell.statusbar.daemon_reconnecting"),
                &[("secs", ceil_secs(*next_in).to_string())],
            ),
            ConnectionState::NeedsPairing => {
                i18n.t("shell.statusbar.daemon_needs_pairing").to_string()
            }
        }
    }
}

/// 向上取整到秒，保证「重连中 · 0s」这种无意义文案不出现。
fn ceil_secs(duration: Duration) -> u64 {
    let millis = duration.as_millis();
    u64::try_from(millis.div_ceil(1000))
        .unwrap_or(u64::MAX)
        .max(1)
}

fn fill(template: &str, pairs: &[(&str, String)]) -> String {
    let mut text = template.to_owned();
    for (key, value) in pairs {
        text = text.replace(&format!("{{{key}}}"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: ConnectionState) -> DaemonStatus {
        DaemonStatus {
            state,
            daemon_version: Some("0.1.0".to_owned()),
            counts: SnapshotCounts {
                projects: 2,
                workspaces: 3,
                sessions: 4,
                pending_approvals: 1,
            },
            ..DaemonStatus::default()
        }
    }

    #[test]
    fn five_states_render_exact_chinese_copy() {
        let i18n = I18n::new();
        assert_eq!(
            status(ConnectionState::Online).status_text(&i18n),
            "守护进程已连接 · v0.1.0 · 项目 2 / 工作区 3 / 会话 4 / 待审批 1"
        );
        assert_eq!(
            status(ConnectionState::Connecting).status_text(&i18n),
            "正在连接守护进程…"
        );
        assert_eq!(
            status(ConnectionState::Reconnecting {
                attempt: 3,
                next_in: Duration::from_secs(4)
            })
            .status_text(&i18n),
            "守护进程重连中 · 4s"
        );
        assert_eq!(
            status(ConnectionState::NeedsPairing).status_text(&i18n),
            "需要配对"
        );
        assert_eq!(
            status(ConnectionState::Offline).status_text(&i18n),
            "Daemon 未连接"
        );
    }

    #[test]
    fn sub_second_backoff_never_renders_zero_seconds() {
        let i18n = I18n::new();
        let text = status(ConnectionState::Reconnecting {
            attempt: 1,
            next_in: Duration::from_millis(1),
        })
        .status_text(&i18n);
        assert_eq!(text, "守护进程重连中 · 1s");
    }

    #[test]
    fn online_without_version_falls_back_to_placeholder() {
        let i18n = I18n::new();
        let text = DaemonStatus {
            state: ConnectionState::Online,
            ..DaemonStatus::default()
        }
        .status_text(&i18n);
        assert_eq!(
            text,
            "守护进程已连接 · v? · 项目 0 / 工作区 0 / 会话 0 / 待审批 0"
        );
    }
}
