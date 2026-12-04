//! UI → 后台的请求通道契约（Soxu #306）。
//!
//! 语义边界：
//! - **非阻塞**：渲染线程只 `try_send` 命令并立即拿回 `request_id`，绝不 `block_on`；
//! - **单读循环**：请求响应与事件帧、追平响应共用后台线程的同一条 WS 读循环，
//!   按 `request_id` 精确关联，不额外开 socket、不另起线程；
//! - **不悬空**：断线、连接关闭、命令通道拒收、绝对超时都会为每个在途请求产出
//!   一次明确结局，UI 侧据此显示可执行 Toast（`summary_zh` + `remediation_zh`）。
//!
//! 本模块只承载纯数据与常量，不持有线程、不包含 I/O。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use soxu_protocol::{ActionableError, ErrorCode, RpcResponse, RpcResultData};

/// 桌面 UI 请求 ID 前缀（与追平内部请求 `desktop-catchup-*` 明确区分）。
pub const DESKTOP_REQUEST_PREFIX: &str = "desktop-rpc-";

/// 单个在途请求的绝对等待上限（超过即判定为传输失败，不无限等待）。
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// 单帧写入（把请求帧推入 WS）的等待上限。
pub const REQUEST_SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// 一次性请求 ID 生成器（进程内单调递增，测试可确定性断言前缀）。
#[derive(Debug, Default)]
pub struct RequestIdGenerator {
    next: AtomicU64,
}

impl RequestIdGenerator {
    /// 生成下一个请求 ID。
    pub fn next_id(&self) -> String {
        let seq = self.next.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        format!("{DESKTOP_REQUEST_PREFIX}{seq}")
    }
}

/// 一个请求的最终结局。
#[derive(Clone, Debug, PartialEq)]
pub enum RequestOutcome {
    /// 守护进程成功返回结果载荷。
    Ok(Box<RpcResultData>),
    /// 副连接握手快照已与主连接游标对齐，沿用主连接的状态与能力。
    SnapshotReconciled {
        snapshot: std::sync::Arc<soxu_protocol::StateSnapshot>,
        status: Box<super::status::DaemonStatus>,
        snapshot_floor_seq: u64,
    },
    /// 守护进程返回可执行错误（三要素中文文案）。
    Failed(Box<ActionableError>),
    /// 传输层失败（断线/超时/未连接）；`code` 固定为传输类错误码。
    Transport(Box<ActionableError>),
}

impl RequestOutcome {
    /// 由守护进程响应构造结局：`ok=false` 且缺错误体时补默认文案，绝不产生空错误。
    pub fn from_response(response: RpcResponse) -> Self {
        if response.ok {
            return response.result.map_or_else(
                || Self::Transport(Box::new(missing_result_error())),
                |result| Self::Ok(Box::new(result)),
            );
        }
        let error = response.error.unwrap_or_else(|| {
            ActionableError::new(
                ErrorCode::InternalError,
                "守护进程拒绝了该请求但未给出原因",
                "本次操作未生效",
                "重试一次；若持续失败请查看守护进程日志中的 request_id",
            )
        });
        Self::Failed(Box::new(error))
    }

    /// 是否为成功结局。
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok(_) | Self::SnapshotReconciled { .. })
    }

    /// 用于 Toast 的错误体（成功为 `None`）。
    pub fn error(&self) -> Option<&ActionableError> {
        match self {
            Self::Ok(_) | Self::SnapshotReconciled { .. } => None,
            Self::Failed(error) | Self::Transport(error) => Some(error),
        }
    }
}

/// 传输层失败的统一文案构造器。
pub fn transport_error(
    summary: impl Into<String>,
    remediation: impl Into<String>,
) -> ActionableError {
    ActionableError::new(
        ErrorCode::InternalError,
        summary,
        "该请求未生效，界面不会把它当作已完成",
        remediation,
    )
}

fn missing_result_error() -> ActionableError {
    transport_error(
        "守护进程返回成功但缺少结果载荷",
        "重试一次；若持续失败请查看守护进程日志中的 request_id",
    )
}

/// 未连接时拒绝请求的可执行错误。
pub fn not_connected_error() -> ActionableError {
    transport_error(
        "守护进程未连接，请求未发出",
        "等待状态栏回到「守护进程已连接」后重试，或点击状态栏的重连入口",
    )
}

/// 断线导致在途请求失败的可执行错误。
pub fn disconnected_error(reason: &str) -> ActionableError {
    transport_error(
        format!("与守护进程的连接中断：{reason}"),
        "等待自动重连完成后重试；剪贴板内容与草稿不会被清空",
    )
}

/// 请求超时的可执行错误。
pub fn timeout_error() -> ActionableError {
    transport_error(
        "守护进程在限定时间内未响应",
        "稍后重试；若持续超时请确认守护进程未被系统挂起",
    )
}

/// 连接正忙于追平事件时无法插入新请求的可执行错误。
///
/// 追平分页与 UI 请求共用同一条读循环，若在追平期间插入写帧会与分页响应交错，
/// 因此以明确错误结案，**不因为一次新建/查询请求而整条重连**。
pub fn busy_error() -> ActionableError {
    transport_error(
        "连接正在追平断开期间积压的事件，本次请求未发出",
        "等状态栏计数稳定后重试；本次操作未生效，不会重复执行",
    )
}

/// UI 侧提交请求的即时失败（命令未能进入后台线程）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestError {
    message: String,
}

impl RequestError {
    /// 以原因构造。
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// 面向用户的可执行错误。
    pub fn actionable(&self) -> ActionableError {
        transport_error(
            format!("请求未能送达后台：{}", self.message),
            "等待连接恢复后重试",
        )
    }
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RequestError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_ids_are_prefixed_and_monotonic() {
        let generator = RequestIdGenerator::default();
        let first = generator.next_id();
        let second = generator.next_id();
        assert!(first.starts_with(DESKTOP_REQUEST_PREFIX));
        assert_ne!(first, second);
        assert!(second.ends_with('2'), "序号必须单调递增：{second}");
        assert!(!first.contains("catchup"), "不得与追平请求 ID 混淆");
    }

    #[test]
    fn ok_response_without_payload_never_yields_empty_success() {
        let outcome =
            RequestOutcome::from_response(RpcResponse::ok("desktop-rpc-1", RpcResultData::Ack));
        assert!(outcome.is_ok());

        let empty = RequestOutcome::from_response(RpcResponse {
            request_id: "desktop-rpc-2".to_owned(),
            ok: true,
            result: None,
            error: None,
        });
        let error = empty.error().expect("缺载荷必须给出错误");
        assert!(!error.summary_zh.is_empty());
        assert!(!error.remediation_zh.is_empty());
    }

    #[test]
    fn failed_response_without_error_body_gets_default_copy() {
        let outcome = RequestOutcome::from_response(RpcResponse {
            request_id: "desktop-rpc-3".to_owned(),
            ok: false,
            result: None,
            error: None,
        });
        let error = outcome.error().expect("拒绝必须有错误体");
        assert!(!error.summary_zh.is_empty());
        assert!(!error.remediation_zh.is_empty());
        assert!(!error.impact_scope_zh.is_empty());
    }

    #[test]
    fn daemon_error_is_preserved_verbatim() {
        let original = ActionableError::new(
            ErrorCode::ValidationFailed,
            "标题过长",
            "会话未创建",
            "把标题缩短到 72 字以内后重试",
        );
        let outcome =
            RequestOutcome::from_response(RpcResponse::err("desktop-rpc-4", original.clone()));
        assert_eq!(outcome.error(), Some(&original));
    }

    #[test]
    fn transport_errors_always_carry_remediation() {
        for error in [
            not_connected_error(),
            disconnected_error("守护进程关闭了连接"),
            timeout_error(),
            missing_result_error(),
        ] {
            assert!(!error.summary_zh.is_empty());
            assert!(!error.remediation_zh.is_empty());
            assert!(!error.impact_scope_zh.is_empty());
        }
    }
}
