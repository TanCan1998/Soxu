use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;

use serde_json::{Value, json};
#[cfg(not(unix))]
use soxu_core::TreeTerminationOutcome;
#[cfg(unix)]
use soxu_core::terminate_unix_session_report;
use soxu_core::{ProcessTreeMechanism, TreeTerminationReport};
// 双判据只在 Windows 分支使用；Linux/macOS 目标既不建容器也不抓快照，因此不引入这些符号，
// 否则 `-D warnings` 会因未使用导入失败。
#[cfg(windows)]
use soxu_core::{SnapshotVerdict, SnapshotWitness, WindowsJobObservation};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, watch};

use crate::events::Decoder;
use crate::invocation::{Input, invocation};
use crate::{
    ControlSupport, DriverEvent, NativeCliKind, Outcome, ResolvedExecutable, RunRequest,
    resolve_executable_in_path,
};

#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    #[error("未找到原生 CLI")]
    BinaryNotFound,
    #[error("Windows 入口无法安全静态解析，请指定原生 EXE 或 Node EXE 与 JS 入口")]
    ScriptShim,
    #[error("可执行文件与工作目录必须使用绝对路径")]
    RelativePath,
    #[error("无效运行参数：{0}")]
    InvalidRequest(&'static str),
    #[error("该适配器不支持：{0}")]
    Unsupported(&'static str),
    #[error("待处理控制请求已满")]
    ControlBackpressure,
    #[error("当前轮次已结束")]
    Closed,
    #[error("无法启动 CLI（{0:?}）")]
    Spawn(io::ErrorKind),
}

pub struct NativeDriver {
    kind: NativeCliKind,
    program: PathBuf,
    prefix: Vec<OsString>,
    arguments: Vec<OsString>,
    version: Option<String>,
    environment: Vec<(OsString, Option<OsString>)>,
    inherit_environment: bool,
}

impl NativeDriver {
    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn discover(kind: NativeCliKind) -> Result<Self, DriverError> {
        Self::from_resolved(
            kind,
            resolve_executable_in_path(kind.binary_name(), std::env::var_os("PATH").as_deref())?,
        )
    }

    /// 把静态解析结果用作驱动入口。
    pub fn from_resolved(
        kind: NativeCliKind,
        executable: ResolvedExecutable,
    ) -> Result<Self, DriverError> {
        Self::with_program(kind, executable.program, executable.prefix)
    }

    /// 入口的固定参数，不含会话参数或环境。
    pub fn prefix(&self) -> &[OsString] {
        &self.prefix
    }

    /// 实际派生子进程的固定参数。保留原始入口供身份校验与版本缓存使用。
    pub fn spawn_prefix(&self) -> impl Iterator<Item = &OsStr> {
        #[cfg(windows)]
        {
            self.prefix
                .iter()
                .map(OsString::as_os_str)
                .map(normalize_windows_spawn_arg)
        }
        #[cfg(not(windows))]
        {
            self.prefix.iter().map(OsString::as_os_str)
        }
    }

    /// 宿主已探测的版本（未知时保持 None）。
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    pub fn with_version(mut self, version: Option<String>) -> Self {
        self.version = version;
        self
    }

    /// 追加仅用于正式会话的宿主参数，不传给版本探针。
    pub fn with_arguments(mut self, args: impl IntoIterator<Item = OsString>) -> Self {
        self.arguments.extend(args);
        self
    }

    /// `prefix` 仅接受 Daemon 信任的静态启动参数，例如 Node 应运行的绝对 JS 路径。
    pub fn with_program(
        kind: NativeCliKind,
        program: PathBuf,
        prefix: impl IntoIterator<Item = OsString>,
    ) -> Result<Self, DriverError> {
        if !program.is_absolute() {
            return Err(DriverError::RelativePath);
        }
        if cfg!(windows)
            && !program
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Err(DriverError::ScriptShim);
        }
        Ok(Self {
            kind,
            program,
            prefix: prefix.into_iter().collect(),
            arguments: Vec::new(),
            version: None,
            environment: Vec::new(),
            inherit_environment: true,
        })
    }

    /// 只把显式配置的环境变量传给子进程。
    pub fn without_inherited_env(mut self) -> Self {
        self.inherit_environment = false;
        self
    }

    /// 仅对当前驱动的子进程设置或移除环境变量。
    pub fn with_env(mut self, key: impl Into<OsString>, value: Option<OsString>) -> Self {
        self.environment.push((key.into(), value));
        self
    }

    pub fn start(&self, request: RunRequest) -> Result<RunningTurn, DriverError> {
        self.start_with_assets(request, Vec::new())
    }

    /// 将校验过的资产句柄保留到原生进程退出。
    pub fn start_with_assets(
        &self,
        request: RunRequest,
        assets: Vec<std::fs::File>,
    ) -> Result<RunningTurn, DriverError> {
        let (args, input) = invocation(self.kind, &request)?;
        let directory = request.target.directory();
        if !directory.is_absolute() {
            return Err(DriverError::RelativePath);
        }
        let mut command = Command::new(&self.program);
        if !self.inherit_environment {
            command.env_clear();
        }
        // Windows：每一次 spawn 都建独立匿名 Job（7 类 `NativeCliKind` 全覆盖），
        // 容器必须在派生**之前**建好，才能在拿到子进程句柄后立刻指派。
        // Unix：仍只在 Antigravity 上建立自有进程组（其余类别保持既有直接子进程语义）。
        let tree_reaper = if cfg!(windows) || self.kind == NativeCliKind::Antigravity {
            Some(ProcessTreeReaper::configure(&mut command, self.kind)?)
        } else {
            None
        };
        if self.kind == NativeCliKind::OpenCode {
            command.env("OPENCODE_PERMISSION", r#"{"*":"deny"}"#);
        }
        command
            .args(self.spawn_prefix())
            .args(&self.arguments)
            .args(args)
            .current_dir(directory)
            .stdin(if matches!(input, Input::Argument) {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for (key, value) in &self.environment {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        if tokio::runtime::Handle::try_current().is_err() {
            return Err(DriverError::InvalidRequest("Tokio runtime"));
        }
        let mut child = command
            .spawn()
            .map_err(|err| DriverError::Spawn(err.kind()))?;
        // 指派必须在派生后**立即**完成，且早于任何输入写入：越晚指派，建时竞态
        // （从 `CreateProcess` 返回到 `assign_process` 之间派生的后代）窗口越大。
        let tree_reaper = tree_reaper.map(|reaper| reaper.assign_child(&child));
        let Some(stdout) = child.stdout.take() else {
            return Err(DriverError::Spawn(io::ErrorKind::BrokenPipe));
        };
        let stdin = child.stdin.take();
        let (events, receiver) = mpsc::channel(64);
        let (commands, pending) = mpsc::channel(16);
        let (cancel, mut cancelled) = watch::channel(false);
        let (active, activity) = watch::channel(false);
        let kind = self.kind;
        tokio::spawn(async move {
            let mut outcome = tokio::select! {
                biased;
                _ = cancelled.wait_for(|value| *value) => Outcome::Cancelled,
                _ = events.closed() => Outcome::Cancelled,
                result = async {
                    let result = drive(kind, input, request.prompt, stdin, stdout, pending, (&events, &active)).await;
                    match result {
                        Ok(outcome) => match child.wait().await {
                            Ok(status) if status.success() || outcome == Outcome::Cancelled => outcome,
                            Ok(status) => Outcome::ProcessFailed { code: status.code() },
                            Err(_) => Outcome::IoFailed,
                        },
                        Err(_) => Outcome::IoFailed,
                    }
                } => result,
            };
            active.send_replace(false);
            if matches!(outcome, Outcome::Cancelled | Outcome::IoFailed) {
                if let (Some(reaper), Some(pid)) = (tree_reaper, child.id()) {
                    // 报告只在双判据成立时才是 E3；其余情况一律 `unverified` 并带稳定原因。
                    // 只有 Antigravity 保持 P1 契约（回收未确认时本轮判 IO 失败），其余 6 类
                    // 只记录诊断，避免把已经取消的会话误报成 IO 失败。
                    let escalate = reaper.escalates_outcome();
                    let report = reaper.terminate(pid).await;
                    if escalate && !report.is_success() {
                        outcome = Outcome::IoFailed;
                    }
                }
                let _ = child.start_kill();
                if child.wait().await.is_err() {
                    outcome = Outcome::IoFailed;
                }
            }
            drop(assets);
            let _ = events.send(DriverEvent::Finished(outcome)).await;
        });
        Ok(RunningTurn {
            receiver,
            control: TurnControl {
                kind: self.kind,
                cancel,
                commands,
                activity,
            },
        })
    }
}

/// Node 的模块加载器不能可靠处理逐字盘符路径；只转换普通 Win32 语义等价的短路径。
#[cfg(windows)]
fn normalize_windows_spawn_arg(arg: &OsStr) -> &OsStr {
    let Some(path) = arg.to_str().and_then(|text| text.strip_prefix(r"\\?\")) else {
        return arg;
    };
    if !matches!(path.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
        || path.encode_utf16().count() >= 248
    {
        return arg;
    }
    // 普通 Win32 路径会解析相对段、分隔符、尾随点/空格及 DOS 设备名，不能改变这些路径的含义。
    let unsafe_component = path[3..].split('\\').any(|component| {
        let stem = component
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches(' ');
        let stem = stem.to_ascii_uppercase();
        component.is_empty()
            || component.ends_with(['.', ' '])
            || component.contains(['/', ':', '<', '>', '"', '|', '?', '*'])
            || component.chars().any(char::is_control)
            || matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
    });
    if unsafe_component {
        arg
    } else {
        OsStr::new(path)
    }
}

struct ProcessTreeReaper {
    /// Windows：`taskkill.exe` 的绝对路径（Unix 走共享会话终止器）。
    #[cfg(windows)]
    program: PathBuf,
    /// Windows：本轮的匿名 Job（未启用/创建失败/指派被拒时为 `None`）。
    #[cfg(windows)]
    job: Option<soxu_core::process_job::ProcessJob>,
    /// Windows：Job 不可用的稳定原因（`job_disabled` / `job_create_failed` / `assign_denied`）。
    #[cfg(windows)]
    degraded_reason: Option<String>,
    /// 回收未确认时是否把本轮判为 IO 失败（只有 Antigravity 保持既有契约）。
    escalate_on_unverified: bool,
}

/// 计数归零的有界轮询总预算（与 PTY / 脚本域同一口径）。
#[cfg(any(unix, windows))]
const TREE_TERMINATE_GRACE: Duration = Duration::from_secs(5);
/// 计数轮询间隔（不逐 PID 轮询全表）。
#[cfg(windows)]
const TREE_POLL_INTERVAL: Duration = Duration::from_millis(20);

impl ProcessTreeReaper {
    fn configure(command: &mut Command, kind: NativeCliKind) -> Result<Self, DriverError> {
        let escalate_on_unverified = kind == NativeCliKind::Antigravity;
        #[cfg(unix)]
        {
            command.process_group(0);
            // Unix 的终止与复核统一由 `soxu-core` 的会话/组成员实现负责（与 PTY / 脚本同源）。
            soxu_core::unix_kill_program()
                .map(|_| Self {
                    escalate_on_unverified,
                })
                .ok_or(DriverError::Unsupported("系统缺少进程组终止程序"))
        }
        #[cfg(windows)]
        {
            let _ = command;
            let program = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|path| path.join("System32").join("taskkill.exe"))
                .filter(|path| path.is_file())
                .unwrap_or_else(|| PathBuf::from("taskkill.exe"));
            // Job 必须在 spawn 之前创建，才能在派生后立即指派。
            let state = soxu_core::process_job::ProcessJob::create();
            let degraded_reason = state.degraded_reason().map(str::to_owned);
            if let Some(reason) = degraded_reason.as_deref() {
                tracing::warn!(
                    kind = kind.binary_name(),
                    mechanism = "windows_taskkill",
                    evidence = "unverified",
                    active_processes = Option::<u32>::None,
                    elapsed_ms = 0u64,
                    degraded_reason = reason,
                    "驱动域 Job Object 不可用，降级至 taskkill"
                );
            }
            Ok(Self {
                program,
                job: state.into_job(),
                degraded_reason,
                escalate_on_unverified,
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (command, escalate_on_unverified);
            Err(DriverError::Unsupported("当前系统无法回收原生进程树"))
        }
    }

    /// 回收结论是否影响本轮结果（只对 Antigravity 保持既有语义）。
    #[must_use]
    fn escalates_outcome(&self) -> bool {
        self.escalate_on_unverified
    }

    /// spawn 之后、写入任何输入之前把子进程指派进 Job。
    ///
    /// 指派失败必须如实降级：继续用 `taskkill /T` 回收并在报告里留下 `assign_denied`；
    /// 绝不因为 Job 不可用而拒绝启动用户会话。
    fn assign_child(self, child: &tokio::process::Child) -> Self {
        #[cfg(windows)]
        {
            let mut this = self;
            let Some(job) = this.job.take() else {
                return this;
            };
            let assigned = child.raw_handle().map(|handle| job.assign(handle as isize));
            if assigned == Some(true) {
                this.job = Some(job);
            } else {
                this.degraded_reason = Some("assign_denied".to_owned());
                tracing::warn!(
                    mechanism = "windows_taskkill",
                    evidence = "unverified",
                    active_processes = Option::<u32>::None,
                    elapsed_ms = 0u64,
                    degraded_reason = "assign_denied",
                    "驱动域 Job Object 指派失败，降级至 taskkill"
                );
            }
            this
        }
        #[cfg(not(windows))]
        {
            let _ = child;
            self
        }
    }

    async fn terminate(self, pid: u32) -> TreeTerminationReport {
        #[cfg(windows)]
        {
            if let Some(job) = self.job.as_ref() {
                return self.terminate_with_job(job, pid).await;
            }
            let report = self.terminate_with_taskkill(pid).await;
            match self.degraded_reason.as_deref() {
                Some(reason) => report.with_degraded_reason(reason),
                None => report,
            }
        }
        #[cfg(unix)]
        {
            let _ = self.escalate_on_unverified;
            // 共享 Unix 实现是阻塞的（全表快照 + 有界轮询）：放到阻塞线程池，不占用异步执行器。
            match tokio::task::spawn_blocking(move || {
                terminate_unix_session_report(pid, true, TREE_TERMINATE_GRACE)
            })
            .await
            {
                Ok(report) => report,
                Err(_) => TreeTerminationReport::unverified_with(
                    pid,
                    ProcessTreeMechanism::UnixGroupSignal,
                    None,
                    "termination_task_failed",
                    Vec::new(),
                    Duration::ZERO,
                ),
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = self.escalate_on_unverified;
            TreeTerminationReport::from_outcome(
                pid,
                ProcessTreeMechanism::Unsupported,
                None,
                Duration::ZERO,
                TreeTerminationOutcome::Unsupported,
            )
        }
    }

    /// Windows 双判据终止：`taskkill /T /F` + 「Job 计数 + 最近快照」。
    ///
    /// 顺序固定，不得调换（与 PTY / 脚本域同一套）：
    /// 1. 终止开始前抓一次快照，按父链记录 root 的后代身份 `(pid, start_time)`；
    /// 2. 快照中不在 Job 内的后代是建时竞态遗漏，只对**身份已核实**者逐个直接终止；
    /// 3. 下发既有 `taskkill /T /F`（其退出码本身不构成 E3）；
    /// 4. 有界轮询 Job `active_processes`；
    /// 5. 计数归零后再抓一次快照，复核容器外后代是否全部不可观测；
    /// 6. 两条都成立才产出 E3，否则保留 `Unverified` / `Residual` 与稳定原因。
    #[cfg(windows)]
    async fn terminate_with_job(
        &self,
        job: &soxu_core::process_job::ProcessJob,
        pid: u32,
    ) -> TreeTerminationReport {
        let started = Instant::now();
        let before_members = job.members();
        let witness = SnapshotWitness::capture(
            pid,
            before_members
                .as_ref()
                .map(|members| members.pids.as_slice()),
        );
        let outside_job: Vec<u32> = witness
            .outside_job()
            .iter()
            .map(|identity| identity.pid)
            .collect();
        // 只终止身份已核实的容器外后代：`start_time == 0` 的身份可能来自陈旧 `ppid`
        // 命中的无关系统进程，`taskkill` 会误杀，因此只保留在诊断与复核范围里。
        for outside in witness.terminable_outside_job() {
            let _ = self.terminate_with_taskkill(outside.pid).await;
        }
        let _ = self.terminate_with_taskkill(pid).await;

        let deadline = Instant::now() + TREE_TERMINATE_GRACE;
        let mut active_processes = None;
        let mut query_failed = false;
        loop {
            match job.active_processes() {
                Some(count) => {
                    active_processes = Some(count);
                    if count == 0 {
                        break;
                    }
                }
                None => {
                    query_failed = true;
                    break;
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(TREE_POLL_INTERVAL).await;
        }

        let snapshot = if active_processes == Some(0) && !query_failed {
            witness.verify()
        } else {
            SnapshotVerdict::NotChecked
        };
        // 残留诊断必须在终止动作之后取，否则会把已被内核终止的成员当成残留。
        let members = job.members();
        let report = TreeTerminationReport::from_windows_job_and_snapshot(
            pid,
            WindowsJobObservation {
                active_processes,
                member_pids: members
                    .as_ref()
                    .map(|members| members.pids.clone())
                    .unwrap_or_default(),
                members_truncated: members.as_ref().is_some_and(|members| members.truncated),
            },
            snapshot,
            &outside_job,
            started.elapsed(),
        );
        tracing::debug!(
            root_pid = pid,
            mechanism = report.mechanism.as_str(),
            evidence = report.evidence.as_str(),
            command_succeeded = report.command_succeeded,
            active_processes = report.active_processes,
            outside_job_pids = ?report.outside_job_pids,
            residual_pids = ?report.residual_pids,
            elapsed_ms = report.elapsed_ms,
            degraded_reason = report.degraded_reason.as_deref().unwrap_or(""),
            "驱动域进程树终止结论"
        );
        report
    }

    #[cfg(windows)]
    async fn terminate_with_taskkill(&self, pid: u32) -> TreeTerminationReport {
        let started = Instant::now();
        let requested_signal = ProcessTreeMechanism::native_signal(true);
        let mut command = Command::new(&self.program);
        command.args(["/PID", &pid.to_string(), "/T", "/F"]);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let outcome = match tokio::time::timeout(Duration::from_secs(5), command.status()).await {
            Ok(Ok(status)) if status.success() => TreeTerminationOutcome::Succeeded,
            Ok(Ok(_)) => TreeTerminationOutcome::Failed,
            Ok(Err(_)) => TreeTerminationOutcome::SpawnFailed,
            Err(_) => TreeTerminationOutcome::TimedOut,
        };
        let report = TreeTerminationReport::from_outcome(
            pid,
            ProcessTreeMechanism::native(),
            requested_signal,
            started.elapsed(),
            outcome,
        );
        // 只记录机制与证据等级，不新增用户可见文案。
        tracing::debug!(
            root_pid = pid,
            mechanism = report.mechanism.as_str(),
            evidence = report.evidence.as_str(),
            command_succeeded = report.is_success(),
            elapsed_ms = report.elapsed_ms,
            degraded_reason = report.degraded_reason.as_deref().unwrap_or(""),
            "驱动域进程树终止结论"
        );
        report
    }
}

pub struct RunningTurn {
    receiver: mpsc::Receiver<DriverEvent>,
    control: TurnControl,
}

impl RunningTurn {
    pub async fn next_event(&mut self) -> Option<DriverEvent> {
        self.receiver.recv().await
    }

    pub fn control(&self) -> TurnControl {
        self.control.clone()
    }
}

#[derive(Clone)]
pub struct TurnControl {
    kind: NativeCliKind,
    cancel: watch::Sender<bool>,
    commands: mpsc::Sender<(u64, Control)>,
    activity: watch::Receiver<bool>,
}

pub enum Control {
    Queue(String),
    Steer(String),
    Interrupt,
}

impl TurnControl {
    pub fn is_active(&self) -> bool {
        *self.activity.borrow() && !*self.cancel.borrow() && !self.commands.is_closed()
    }

    /// 请求终止所属 CLI 进程。可跨任务调用，且不受输出通道背压影响。
    pub fn cancel(&self) {
        self.cancel.send_replace(true);
    }

    /// 调用方为每个待处理控制请求提供唯一的 ID。Pi 的响应通过 `ControlAck` 返回。
    pub fn send(&self, id: u64, command: Control) -> Result<ControlSupport, DriverError> {
        if *self.cancel.borrow() || self.commands.is_closed() {
            return Err(DriverError::Closed);
        }
        let caps = self.kind.capabilities();
        let support = match command {
            Control::Queue(_) => caps.queue,
            Control::Steer(_) => caps.steer,
            Control::Interrupt => caps.interrupt,
        };
        match support {
            ControlSupport::Native => {
                self.commands
                    .try_send((id, command))
                    .map_err(|err| match err {
                        mpsc::error::TrySendError::Closed(_) => DriverError::Closed,
                        mpsc::error::TrySendError::Full(_) => DriverError::ControlBackpressure,
                    })?;
            }
            ControlSupport::Process => self.cancel(),
            _ => {}
        }
        Ok(support)
    }
}

struct Records {
    reader: BufReader<ChildStdout>,
    bytes: Vec<u8>,
    oversized: bool,
}

impl Records {
    async fn next(&mut self) -> io::Result<Option<Result<Value, ()>>> {
        const MAX_RECORD_BYTES: usize = 4 * 1024 * 1024;
        loop {
            let chunk = self.reader.fill_buf().await?;
            let newline = chunk.iter().position(|byte| *byte == b'\n');
            let count = newline.map_or(chunk.len(), |index| index + 1);
            if count == 0 && self.bytes.is_empty() && !self.oversized {
                return Ok(None);
            }
            self.oversized |= self.bytes.len() + count > MAX_RECORD_BYTES;
            if !self.oversized {
                self.bytes.extend_from_slice(&chunk[..count]);
            }
            self.reader.consume(count);
            if newline.is_some() || count == 0 {
                let record = if self.oversized {
                    Err(())
                } else if self.bytes.iter().all(u8::is_ascii_whitespace) {
                    self.bytes.clear();
                    continue;
                } else {
                    serde_json::from_slice(&self.bytes).map_err(|_| ())
                };
                self.bytes.clear();
                self.oversized = false;
                return Ok(Some(record));
            }
        }
    }
}

async fn drive(
    kind: NativeCliKind,
    input: Input,
    prompt: String,
    stdin: Option<ChildStdin>,
    stdout: ChildStdout,
    mut pending: mpsc::Receiver<(u64, Control)>,
    output: (&mpsc::Sender<DriverEvent>, &watch::Sender<bool>),
) -> io::Result<Outcome> {
    let (events, active) = output;
    let mut writes = Vec::new();
    match input {
        Input::Text => {
            writes.push(prompt.into_bytes());
        }
        Input::Rpc => {
            writes.push(rpc_bytes(json!({"id":"state","type":"get_state"})));
            writes.push(rpc_bytes(
                json!({"id":"prompt","type":"prompt","message":prompt}),
            ));
        }
        Input::Argument => {}
    }
    let rpc = matches!(input, Input::Rpc);
    let (write, mut queued) = mpsc::channel::<Vec<u8>>(16);
    let send_input = async move {
        if let Some(mut stdin) = stdin {
            for packet in writes {
                stdin.write_all(&packet).await?;
            }
            if rpc {
                while let Some(packet) = queued.recv().await {
                    stdin.write_all(&packet).await?;
                }
            }
            stdin.shutdown().await?;
        }
        Ok::<(), io::Error>(())
    };
    tokio::pin!(send_input);

    let mut records = Records {
        reader: BufReader::new(stdout),
        bytes: Vec::new(),
        oversized: false,
    };
    let mut decoder = Decoder::new(kind);
    let mut write = rpc.then_some(write);
    let mut input_finished = false;
    let mut pending_ids = std::collections::BTreeSet::new();
    let mut stats_received = false;
    let mut close_deadline = None;
    loop {
        if close_deadline.is_some() && stats_received && pending_ids.is_empty() {
            write.take();
            close_deadline = None;
        }
        tokio::select! {
            result = &mut send_input, if !input_finished => {
                input_finished = true;
                if let Err(error) = result
                    && error.kind() != io::ErrorKind::BrokenPipe
                {
                    return Err(error);
                }
            }
            record = records.next() => {
                let Some(record) = record? else { break };
                let decoded = match record {
                    Ok(record) => {
                        stats_received |= rpc && record["type"] == "response" && record["id"] == "stats";
                        decoder.decode(&record)
                    }
                    Err(()) => vec![DriverEvent::MalformedOutput],
                };
                active.send_replace(decoder.accepts_controls());
                for event in decoded {
                    if let DriverEvent::ControlAck { id, .. } = &event
                        && !pending_ids.remove(id)
                    {
                        continue;
                    }
                    let _ = events.send(event).await;
                }
                if decoder.is_terminal() && close_deadline.is_none()
                    && let Some(write) = &write
                {
                    close_deadline = Some(tokio::time::Instant::now() + Duration::from_secs(2));
                    if !input_finished {
                        let _ = write.try_send(rpc_bytes(json!({"id":"stats","type":"get_session_stats"})));
                    }
                    pending.close();
                }
            }
            _ = async {
                if let Some(deadline) = close_deadline {
                    tokio::time::sleep_until(deadline).await;
                }
            }, if close_deadline.is_some() => {
                write.take();
                close_deadline = None;
            }
            Some((id, control)) = pending.recv(), if write.is_some() && close_deadline.is_none() => {
                let Some(write) = &write else { continue };
                let packet = match control {
                    Control::Queue(message) => json!({"id":id.to_string(),"type":"follow_up","message":message}),
                    Control::Steer(message) => json!({"id":id.to_string(),"type":"steer","message":message}),
                    Control::Interrupt => json!({"id":id.to_string(),"type":"abort"}),
                };
                if !decoder.accepts_controls() || pending_ids.len() >= 15 || pending_ids.contains(&id) || write.try_send(rpc_bytes(packet)).is_err() {
                    let _ = events.send(DriverEvent::ControlAck { id, accepted: false }).await;
                } else {
                    pending_ids.insert(id);
                }
            }
        }
    }
    pending.close();
    while let Ok((id, _)) = pending.try_recv() {
        let _ = events
            .send(DriverEvent::ControlAck {
                id,
                accepted: false,
            })
            .await;
    }
    Ok(decoder.outcome())
}

fn rpc_bytes(value: Value) -> Vec<u8> {
    let mut bytes = value.to_string().into_bytes();
    bytes.push(b'\n');
    bytes
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn spawn_prefix_only_converts_safe_short_verbatim_disk_paths() {
        let short = format!(r"C:\{}.cjs", "a".repeat(240));
        let long = format!(r"C:\{}.cjs", "a".repeat(241));
        assert_eq!(short.encode_utf16().count(), 247);
        assert_eq!(long.encode_utf16().count(), 248);
        let cases = [
            (
                r"\\?\C:\foo\bar.cjs".to_owned(),
                r"C:\foo\bar.cjs".to_owned(),
            ),
            (
                r"\\?\d:\目录\a b.cjs".to_owned(),
                r"d:\目录\a b.cjs".to_owned(),
            ),
            (format!(r"\\?\{short}"), short),
        ];
        let unchanged = [
            r"\\?\UNC\server\share\a.cjs".to_owned(),
            format!(r"\\?\{long}"),
            format!(r"\\?\C:\{}.cjs", "😀".repeat(121)),
            "--expose-gc".to_owned(),
            r"C:\foo\bar.cjs".to_owned(),
            r"\\?\1:\foo\bar.cjs".to_owned(),
            r"\\?\C:relative.cjs".to_owned(),
            r"\\?\C:\foo\..\bar.cjs".to_owned(),
            r"\\?\C:\foo\.\bar.cjs".to_owned(),
            r"\\?\C:\foo/bar.cjs".to_owned(),
            r"\\?\C:\foo.\bar.cjs".to_owned(),
            r"\\?\C:\foo \bar.cjs".to_owned(),
            r"\\?\C:\foo\NUL.cjs".to_owned(),
            r"\\?\C:\foo\LPT¹.cjs".to_owned(),
        ];
        for (input, expected) in cases
            .into_iter()
            .chain(unchanged.into_iter().map(|arg| (arg.clone(), arg)))
        {
            let driver = NativeDriver::with_program(
                NativeCliKind::ClaudeCode,
                PathBuf::from(r"C:\node.exe"),
                [OsString::from(&input)],
            )
            .expect("静态入口");
            assert_eq!(
                driver.spawn_prefix().collect::<Vec<_>>(),
                [OsStr::new(&expected)],
                "{input}"
            );
            assert_eq!(
                driver.prefix(),
                [OsString::from(input)],
                "原始解析结果不得改变"
            );
        }
    }
}
