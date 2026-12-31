//! 连接句柄：后台线程 + 双向有界通道的 UI 侧门面。
//!
//! 渲染线程只做两件事：`try_send` 命令、异步 `recv()` 更新。
//! 本类型不提供任何阻塞 API（没有 `join`、`block_on`、`blocking_recv`）。

use std::fmt;
use std::sync::Arc;
use std::thread::JoinHandle;

use soxu_protocol::{DaemonEvent, EventEnvelope, RpcCommand, StateSnapshot};
use tokio::sync::mpsc;

use super::endpoint::DaemonEndpoint;
use super::requests::{REQUEST_TIMEOUT, RequestError, RequestIdGenerator, RequestOutcome};
use super::retry::RetryPolicy;
use super::status::DaemonStatus;
use super::worker::{self, HANDSHAKE_TIMEOUT, WorkerCommand, WorkerConfig, WorkerRequest};
use crate::i18n::wave_f1_text as copy;
use crate::i18n::{LocalizedSource, SharedLocale};

/// 后台 → UI 更新通道容量（任务书要求 64–256 的有界通道）。
pub const UI_CHANNEL_CAPACITY: usize = 128;

/// UI → 后台命令通道容量。
///
/// 命令是极小体积的枚举，但壳层一次交互可能连续投递新建会话、取快照等两三条请求，
/// 因此留出 32 个槽位，避免连接繁忙时把用户操作误判为「通道已满」。
const COMMAND_CHANNEL_CAPACITY: usize = 32;

/// UI 提交的一次普通 RPC 请求。
#[derive(Clone, Debug, PartialEq)]
pub struct UiRequest {
    pub request_id: String,
    pub command: RpcCommand,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecordedRequest {
    /// 由 [`DaemonConnection::request`] 生成并立即返回给调用方的关联 ID。
    pub request_id: String,
    /// 待发送的协议命令。
    pub operation: WorkerRequest,
}

/// 后台线程投递给 UI 的更新。
#[derive(Debug)]
pub enum DaemonUpdate {
    /// 建连/重连后的首屏全量快照。
    Snapshot {
        snapshot: Arc<StateSnapshot>,
        status: DaemonStatus,
    },
    /// 已通过游标门控的事件批（单批不超过 [`super::cursor::EVENT_BUFFER_CAPACITY`] 条）。
    Events {
        events: Vec<EventEnvelope<DaemonEvent>>,
        status: DaemonStatus,
    },
    /// 仅状态变化（连接态/计数/游标/丢弃计数）。
    Status(DaemonStatus),
    /// 单个 UI 请求的最终结局（成功/守护进程拒绝/传输失败）。
    Response {
        request_id: String,
        outcome: RequestOutcome,
    },
    /// 断线等原因一次性失败的一批在途请求（不允许静默悬空）。
    RequestsFailed {
        request_ids: Vec<String>,
        outcome: RequestOutcome,
    },
}

/// 后台线程创建失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonConnectionError {
    source: LocalizedSource,
}

impl DaemonConnectionError {
    pub(crate) fn localized_source(self) -> LocalizedSource {
        self.source
    }
}

impl fmt::Display for DaemonConnectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.source.render())
    }
}

impl std::error::Error for DaemonConnectionError {}

/// 只读守护进程连接句柄。
#[derive(Debug)]
pub struct DaemonConnection {
    commands: mpsc::Sender<WorkerCommand>,
    endpoint: DaemonEndpoint,
    thread: Option<JoinHandle<()>>,
    request_ids: RequestIdGenerator,
    /// 与后台 worker 共享的界面语言（由 UI 切换语言时更新）。
    locale: Arc<SharedLocale>,
}

impl DaemonConnection {
    #[cfg(test)]
    pub(crate) fn recording() -> (Self, impl FnMut() -> Option<RecordedRequest>) {
        let (connection, mut receiver) = Self::test_channel(COMMAND_CHANNEL_CAPACITY);
        (connection, move || match receiver.try_recv().ok()? {
            WorkerCommand::Request {
                request_id,
                operation,
            } => Some(RecordedRequest {
                request_id,
                operation,
            }),
            _ => None,
        })
    }

    #[cfg(test)]
    fn test_channel(capacity: usize) -> (Self, mpsc::Receiver<WorkerCommand>) {
        let (commands, receiver) = mpsc::channel(capacity);
        let connection = Self {
            commands,
            endpoint: DaemonEndpoint::local(),
            thread: None,
            request_ids: RequestIdGenerator::default(),
            locale: Arc::new(SharedLocale::new(crate::i18n::runtime_locale())),
        };
        (connection, receiver)
    }

    /// 启动后台连接线程，返回句柄与 UI 侧更新接收端。
    pub fn start(
        endpoint: DaemonEndpoint,
        retry: RetryPolicy,
    ) -> Result<(Self, mpsc::Receiver<DaemonUpdate>), DaemonConnectionError> {
        Self::start_with_request_timeout(endpoint, retry, REQUEST_TIMEOUT)
    }

    /// 以指定的单请求等待上限启动（集成测试注入毫秒级预算，生产桌面宿主走 [`Self::start_desktop`]）。
    pub fn start_with_request_timeout(
        endpoint: DaemonEndpoint,
        retry: RetryPolicy,
        request_timeout: std::time::Duration,
    ) -> Result<(Self, mpsc::Receiver<DaemonUpdate>), DaemonConnectionError> {
        Self::start_configured(endpoint, retry, request_timeout, false)
    }

    /// 桌面宿主入口；预览与测试不允许派生真实守护进程。
    pub(crate) fn start_desktop(
        endpoint: DaemonEndpoint,
        retry: RetryPolicy,
        preview: bool,
    ) -> Result<(Self, mpsc::Receiver<DaemonUpdate>), DaemonConnectionError> {
        Self::start_configured(endpoint, retry, REQUEST_TIMEOUT, !preview && !cfg!(test))
    }

    fn start_configured(
        endpoint: DaemonEndpoint,
        retry: RetryPolicy,
        request_timeout: std::time::Duration,
        autostart: bool,
    ) -> Result<(Self, mpsc::Receiver<DaemonUpdate>), DaemonConnectionError> {
        let (update_tx, update_rx) = mpsc::channel(UI_CHANNEL_CAPACITY);
        let connection =
            Self::spawn_worker(endpoint, retry, request_timeout, autostart, update_tx)?;
        Ok((connection, update_rx))
    }

    #[cfg(test)]
    pub(crate) fn single_slot_worker(
        endpoint: DaemonEndpoint,
    ) -> (
        Self,
        mpsc::Sender<DaemonUpdate>,
        mpsc::Receiver<DaemonUpdate>,
    ) {
        let (send, recv) = mpsc::channel(1);
        let connection = Self::spawn_worker(
            endpoint,
            RetryPolicy::for_tests(),
            REQUEST_TIMEOUT,
            false,
            send.clone(),
        )
        .expect("启动测试后台线程");
        (connection, send, recv)
    }

    fn spawn_worker(
        endpoint: DaemonEndpoint,
        retry: RetryPolicy,
        request_timeout: std::time::Duration,
        autostart: bool,
        update_tx: mpsc::Sender<DaemonUpdate>,
    ) -> Result<Self, DaemonConnectionError> {
        let (command_tx, command_rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
        let locale = Arc::new(SharedLocale::new(crate::i18n::runtime_locale()));
        let config = WorkerConfig {
            endpoint: endpoint.clone(),
            retry,
            client_version: env!("CARGO_PKG_VERSION").to_owned(),
            handshake_timeout: HANDSHAKE_TIMEOUT,
            request_timeout,
            autostart,
            locale: Arc::clone(&locale),
        };
        let thread = std::thread::Builder::new()
            .name("soxu-daemon".to_owned())
            .spawn(move || worker::run(config, command_rx, update_tx))
            .map_err(|error| DaemonConnectionError {
                source: copy::daemon::connection_thread_failed_source(error),
            })?;
        Ok(Self {
            commands: command_tx,
            endpoint,
            thread: Some(thread),
            request_ids: RequestIdGenerator::default(),
            locale,
        })
    }

    /// 非阻塞提交一条 RPC 命令，返回请求 ID。
    ///
    /// 请求的真实结局只从 [`DaemonUpdate::Response`] / [`DaemonUpdate::RequestsFailed`] 回来，
    /// 与事件、追平响应共用后台同一条读循环；本方法不等待、不阻塞渲染线程。
    /// 命令通道已满或后台线程已退出时立即返回可执行错误（绝不假装已发出）。
    pub fn request(&self, command: RpcCommand) -> Result<String, RequestError> {
        self.enqueue(WorkerRequest::Rpc(Box::new(command)))
    }

    /// 请求带游标的在线快照同步，主连接继续处理在途请求。
    pub(crate) fn resync_snapshot(&self) -> Result<String, RequestError> {
        self.enqueue(WorkerRequest::ResyncSnapshot)
    }

    fn enqueue(&self, operation: WorkerRequest) -> Result<String, RequestError> {
        let request_id = self.request_ids.next_id();
        self.try_send(WorkerCommand::Request {
            request_id: request_id.clone(),
            operation,
        })?;
        Ok(request_id)
    }

    fn try_send(&self, command: WorkerCommand) -> Result<(), RequestError> {
        self.commands
            .try_send(command)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => RequestError::channel_full(),
                mpsc::error::TrySendError::Closed(_) => RequestError::thread_closed(),
            })
    }

    /// 同步后台 worker 使用的界面语言（语言切换时由壳层调用）。
    pub fn set_locale(&self, locale: &str) {
        self.locale.set(locale);
    }

    /// 当前连接的实际目标端点。
    pub(crate) fn endpoint(&self) -> &DaemonEndpoint {
        &self.endpoint
    }

    /// 只在后台仍接收命令时允许重连；暂时队列满由投递结果处理。
    pub fn can_reconnect(&self) -> bool {
        !self.commands.is_closed()
    }

    /// 非阻塞提交重连请求（清空退避阶梯），通道满或关闭时返回失败。
    pub fn request_reconnect(&self) -> Result<(), RequestError> {
        self.try_send(WorkerCommand::ReconnectNow)
    }

    /// 通知后台线程退出。
    ///
    /// 只投递信号，**不 join**：渲染线程不得阻塞。后台线程在每个 select 点检查命令：
    /// 退避等待、读帧、握手（连接/ClientHello/ServerHello/首屏快照）、追平分页均可中断，
    /// 因此正常路径在毫秒级退出。即使信号因命令通道满未送达，句柄释放导致命令通道关闭
    /// 同样会唤醒它；握手与追平均有绝对截止时间，不会无限滞留。
    pub fn shutdown(&mut self) {
        let _ = self.commands.try_send(WorkerCommand::Shutdown);
        // 丢弃 JoinHandle 即分离线程；线程由上述中断点保证在有限时间内结束。
        self.thread.take();
    }

    /// 后台线程是否已结束（诊断用，不阻塞）。
    pub fn is_finished(&self) -> bool {
        self.thread
            .as_ref()
            .is_none_or(std::thread::JoinHandle::is_finished)
    }
}

impl Drop for DaemonConnection {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_distinguishes_queued_full_and_closed_commands() {
        let (connection, mut commands) = DaemonConnection::test_channel(1);
        assert!(connection.can_reconnect());
        assert_eq!(connection.request_reconnect(), Ok(()));
        assert!(connection.can_reconnect(), "队列暂满不等于 worker 已退出");
        assert_eq!(
            connection.request_reconnect(),
            Err(RequestError::channel_full())
        );
        assert!(matches!(
            commands.try_recv(),
            Ok(WorkerCommand::ReconnectNow)
        ));
        assert_eq!(connection.request_reconnect(), Ok(()));
        commands.close();
        assert!(!connection.can_reconnect());
        assert_eq!(
            connection.request_reconnect(),
            Err(RequestError::thread_closed())
        );
    }
}
