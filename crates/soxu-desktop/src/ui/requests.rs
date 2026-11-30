//! UI 侧「在途请求登记」：把后台回来的请求结局精确分派回发起它的控件。
//!
//! 设计约束（Soxu #306）：
//! - **不悬空**：每个 `begin` 都必须有且只有一次 `resolve`；断线时用
//!   [`RequestTracker::resolve_many`] 按后台给出的 ID 集合一次性收口；
//! - **不猜**：未知 `request_id`（例如已被收口的后到响应）一律忽略并计数，
//!   绝不把上一个请求的结局套到当前控件上；
//! - 纯内存、无 I/O、无时钟，可在无 GPU 环境下完整单测。

use std::collections::BTreeMap;

use crate::daemon::{RequestOutcome, transport_error};

/// 一次 UI 请求的语义种类（决定结局回到哪个控件、Toast 用什么标题）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PendingRequestKind {
    /// 左栏 `+` 新建快速对话。
    CreateQuickChat,
    /// 新建工作区/Worktree 会话。
    CreateSession,
    /// 主动重取首屏快照。
    GetStateSnapshot,
    /// 其他（保留扩展点，仍会得到明确失败）。
    Other,
}

impl PendingRequestKind {
    /// 成功 Toast 文案。
    pub const fn success_label(self) -> &'static str {
        match self {
            Self::CreateQuickChat => "已新建快速对话",
            Self::CreateSession => "已新建会话",
            Self::GetStateSnapshot => "已刷新工作台状态",
            Self::Other => "请求已完成",
        }
    }

    /// 失败 Toast 标题（细节文案由 `ActionableError.summary_zh` 提供）。
    pub const fn failure_title(self) -> &'static str {
        match self {
            Self::CreateQuickChat => "新建快速对话失败",
            Self::CreateSession => "新建会话失败",
            Self::GetStateSnapshot => "刷新工作台状态失败",
            Self::Other => "请求失败",
        }
    }
}

/// 一次结局分派：把后台的 `request_id` 还原为 UI 语义。
#[derive(Clone, Debug, PartialEq)]
pub struct RequestResolution {
    /// 原始请求 ID（证据与日志用）。
    pub request_id: String,
    /// 发起的控件语义。
    pub kind: PendingRequestKind,
    /// 后台给出的最终结局。
    pub outcome: RequestOutcome,
}

/// 在途请求登记表。
#[derive(Debug, Default)]
pub struct RequestTracker {
    pending: BTreeMap<String, PendingRequestKind>,
    /// 未知 ID 的忽略计数（诊断：说明结局早于登记或已收口）。
    ignored: u64,
}

impl RequestTracker {
    /// 空登记表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一个刚发出的请求。
    pub fn begin(&mut self, request_id: impl Into<String>, kind: PendingRequestKind) {
        self.pending.insert(request_id.into(), kind);
    }

    /// 结算单个请求；未知 ID 返回 `None` 并记入忽略计数。
    pub fn resolve(
        &mut self,
        request_id: &str,
        outcome: RequestOutcome,
    ) -> Option<RequestResolution> {
        let Some(kind) = self.pending.remove(request_id) else {
            self.ignored = self.ignored.saturating_add(1);
            return None;
        };
        Some(RequestResolution {
            request_id: request_id.to_owned(),
            kind,
            outcome,
        })
    }

    /// 按后台给出的 ID 集合批量结算（断线、重连、连接关闭）。
    pub fn resolve_many(
        &mut self,
        request_ids: &[String],
        outcome: RequestOutcome,
    ) -> Vec<RequestResolution> {
        let mut resolved = Vec::with_capacity(request_ids.len());
        for request_id in request_ids {
            // 同一结局可复制给多个请求；未登记的 ID 仍按未知处理。
            if let Some(resolution) = self.resolve(request_id, outcome.clone()) {
                resolved.push(resolution);
            }
        }
        resolved
    }

    /// 收口全部在途请求（例如连接句柄被整体释放）。
    ///
    /// 返回的 ID 集合按字典序稳定排序，便于测试断言与证据复现。
    pub fn drain_all(&mut self, reason: &str) -> Vec<RequestResolution> {
        let ids: Vec<String> = self.pending.keys().cloned().collect();
        let outcome = RequestOutcome::Transport(Box::new(transport_error(
            format!("在途请求已中止：{reason}"),
            "等待连接恢复后重试；界面不会把这些请求显示为已完成",
        )));
        self.resolve_many(&ids, outcome)
    }

    /// 登记的请求语义（测试与状态栏诊断用）。
    pub fn kind_of(&self, request_id: &str) -> Option<PendingRequestKind> {
        self.pending.get(request_id).copied()
    }

    /// 在途请求数。
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// 是否没有在途请求。
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// 被忽略的未知 ID 计数。
    pub fn ignored(&self) -> u64 {
        self.ignored
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxu_protocol::{ActionableError, ErrorCode, RpcResultData};

    fn failed(summary: &str) -> RequestOutcome {
        RequestOutcome::Failed(Box::new(ActionableError::new(
            ErrorCode::InternalError,
            summary,
            "本次操作未生效",
            "重试一次",
        )))
    }

    #[test]
    fn resolve_returns_kind_and_removes_entry() {
        let mut tracker = RequestTracker::new();
        tracker.begin("desktop-rpc-1", PendingRequestKind::CreateQuickChat);
        assert_eq!(tracker.len(), 1);

        let resolution = tracker
            .resolve(
                "desktop-rpc-1",
                RequestOutcome::Ok(Box::new(RpcResultData::Ack)),
            )
            .expect("已登记的请求必须能结算");
        assert_eq!(resolution.kind, PendingRequestKind::CreateQuickChat);
        assert!(resolution.outcome.is_ok());
        assert!(tracker.is_empty());
        assert_eq!(tracker.ignored(), 0);
    }

    #[test]
    fn unknown_request_id_is_ignored_and_counted() {
        let mut tracker = RequestTracker::new();
        tracker.begin("desktop-rpc-1", PendingRequestKind::Other);

        assert!(tracker.resolve("desktop-rpc-9", failed("x")).is_none());
        assert_eq!(tracker.ignored(), 1);
        assert_eq!(tracker.len(), 1, "未知 ID 不得影响已登记请求");

        // 同一 ID 只结算一次。
        assert!(tracker.resolve("desktop-rpc-1", failed("x")).is_some());
        assert!(tracker.resolve("desktop-rpc-1", failed("x")).is_none());
        assert_eq!(tracker.ignored(), 2);
    }

    #[test]
    fn resolve_many_fails_every_listed_request_once() {
        let mut tracker = RequestTracker::new();
        for (id, kind) in [
            ("desktop-rpc-1", PendingRequestKind::CreateQuickChat),
            ("desktop-rpc-2", PendingRequestKind::GetStateSnapshot),
            ("desktop-rpc-3", PendingRequestKind::CreateSession),
        ] {
            tracker.begin(id, kind);
        }

        let ids = vec![
            "desktop-rpc-1".to_string(),
            "desktop-rpc-2".to_string(),
            "desktop-rpc-3".to_string(),
            "desktop-rpc-404".to_string(),
        ];
        let resolved = tracker.resolve_many(&ids, failed("连接中断"));
        assert_eq!(resolved.len(), 3, "只有已登记的 ID 会被结算");
        let kinds: Vec<PendingRequestKind> = resolved.iter().map(|r| r.kind).collect();
        assert_eq!(
            kinds,
            vec![
                PendingRequestKind::CreateQuickChat,
                PendingRequestKind::GetStateSnapshot,
                PendingRequestKind::CreateSession,
            ]
        );
        assert!(tracker.is_empty());
        assert_eq!(tracker.ignored(), 1, "未登记的 ID 记入忽略计数");
        for resolution in resolved {
            let error = resolution.outcome.error().expect("断线必须是失败结局");
            assert!(!error.remediation_zh.is_empty());
        }
    }

    #[test]
    fn drain_all_clears_pending_with_actionable_error() {
        let mut tracker = RequestTracker::new();
        tracker.begin("desktop-rpc-1", PendingRequestKind::Other);
        tracker.begin("desktop-rpc-2", PendingRequestKind::Other);

        let drained = tracker.drain_all("应用窗口已关闭");
        assert_eq!(drained.len(), 2);
        assert!(tracker.is_empty());
        for resolution in drained {
            let error = resolution.outcome.error().expect("必须给出失败");
            assert!(error.summary_zh.contains("应用窗口已关闭"));
            assert!(!error.remediation_zh.is_empty());
        }
    }

    #[test]
    fn labels_are_never_empty() {
        for kind in [
            PendingRequestKind::CreateQuickChat,
            PendingRequestKind::CreateSession,
            PendingRequestKind::GetStateSnapshot,
            PendingRequestKind::Other,
        ] {
            assert!(!kind.success_label().is_empty());
            assert!(!kind.failure_title().is_empty());
        }
    }
}
