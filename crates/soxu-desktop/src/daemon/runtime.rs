//! 连接句柄：后台线程 + 双向有界通道的 UI 侧门面。
//!
//! 渲染线程只做两件事：`try_send` 命令、异步 `recv()` 更新。
//! 本类型不提供任何阻塞 API（没有 `join`、`block_on`、`blocking_recv`）。

use std::fmt;
use std::sync::Arc;
use std::thread::JoinHandle;

use soxu_protocol::{DaemonEvent, EventEnvelope, StateSnapshot};
use tokio::sync::mpsc;

use super::endpoint::DaemonEndpoint;
use super::retry::RetryPolicy;
use super::status::DaemonStatus;
use super::worker::{self, HANDSHAKE_TIMEOUT, WorkerCommand, WorkerConfig};

/// 后台 → UI 更新通道容量（任务书要求 64–256 的有界通道）。
pub const UI_CHANNEL_CAPACITY: usize = 128;

/// UI → 后台命令通道容量（命令极少，取小值即可）。
const COMMAND_CHANNEL_CAPACITY: usize = 8;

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
}

/// 后台线程创建失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonConnectionError {
    message: String,
}

impl fmt::Display for DaemonConnectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for DaemonConnectionError {}

/// 只读守护进程连接句柄。
#[derive(Debug)]
pub struct DaemonConnection {
    commands: mpsc::Sender<WorkerCommand>,
    thread: Option<JoinHandle<()>>,
}

impl DaemonConnection {
    /// 启动后台连接线程，返回句柄与 UI 侧更新接收端。
    pub fn start(
        endpoint: DaemonEndpoint,
        retry: RetryPolicy,
    ) -> Result<(Self, mpsc::Receiver<DaemonUpdate>), DaemonConnectionError> {
        let (command_tx, command_rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
        let (update_tx, update_rx) = mpsc::channel(UI_CHANNEL_CAPACITY);
        let config = WorkerConfig {
            endpoint,
            retry,
            client_version: env!("CARGO_PKG_VERSION").to_owned(),
            handshake_timeout: HANDSHAKE_TIMEOUT,
        };
        let thread = std::thread::Builder::new()
            .name("soxu-daemon".to_owned())
            .spawn(move || worker::run(config, command_rx, update_tx))
            .map_err(|error| DaemonConnectionError {
                message: format!("无法创建守护进程连接线程：{error}"),
            })?;
        Ok((
            Self {
                commands: command_tx,
                thread: Some(thread),
            },
            update_rx,
        ))
    }

    /// 请求立即重连（清空退避阶梯）；用于用户显式重试。
    pub fn request_reconnect(&self) {
        let _ = self.commands.try_send(WorkerCommand::ReconnectNow);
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
