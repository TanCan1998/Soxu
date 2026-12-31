//! 只读守护进程连接层（Soxu #293）。
//!
//! 边界：只建立 WS 连接、握手取首屏快照、按事件游标追平并断线重连；
//! **不做**提交回合、审批、PTY、脚本、调度等写操作，也不持久化配对凭据。
//!
//! 线程模型（渲染线程零阻塞铁律的延伸）：
//! - [`DaemonConnection`] 独占一个后台线程与 `current_thread` tokio 运行时；
//! - 后台 → UI 只经有界 [`tokio::sync::mpsc`]，UI 侧 `cx.spawn` 异步 `recv()`；
//! - UI → 后台命令同样有界，渲染线程只 `try_send`，绝不 `block_on` / `blocking_recv` / `join`。
//!
//! 语义分层（对齐 t3code `docs/internals/09_connection-runtime.md`）：
//! - 传输重试只有本层一个所有者（[`RetryLadder`]）；
//! - 传输健康（[`ConnectionState::Online`]）不等于数据新鲜：
//!   `last_applied` 与 `latest_seq` 分开暴露，缺口必须追平或重取快照。

mod autostart;
pub mod cursor;
pub mod endpoint;
pub mod inspector;
pub mod projection;
pub mod requests;
pub mod retry;
pub mod runtime;
pub mod status;
mod worker;

pub use cursor::{CursorDecision, EVENT_BUFFER_CAPACITY, EventBuffer, EventCursor};
pub use endpoint::{DAEMON_ADDR_ENV, DEFAULT_DAEMON_ADDR, DaemonEndpoint, EndpointError};
pub use projection::{DaemonProjection, SnapshotCounts};
pub use requests::{
    DESKTOP_REQUEST_PREFIX, REQUEST_TIMEOUT, RequestError, RequestIdGenerator, RequestOutcome,
    UiTransportError, busy_error, busy_outcome, disconnected_outcome, disconnected_outcome_source,
    not_connected_error, not_connected_outcome, request_serialize_failed_outcome,
    snapshot_refresh_outcome, timeout_error, timeout_outcome, transport_error, transport_outcome,
};
pub use retry::{RetryLadder, RetryPolicy};
#[cfg(test)]
pub(crate) use runtime::RecordedRequest;
pub use runtime::{
    DaemonConnection, DaemonConnectionError, DaemonUpdate, UI_CHANNEL_CAPACITY, UiRequest,
};
pub use status::{ConnectionState, DaemonStatus};
#[cfg(test)]
pub(crate) use worker::WorkerRequest;
