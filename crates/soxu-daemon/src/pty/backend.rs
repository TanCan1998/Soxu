//! 真实 PTY 后端：Windows ConPTY / Unix `openpty`（经 `portable-pty`）。
//!
//! 本工作区 `unsafe_code = "forbid"`，无法在本 crate 内直接封装 ConPTY 与 `openpty`，
//! 因此把系统调用面收敛到一个受审计的跨平台 crate；本模块只做参数换算、
//! 环境白名单注入与错误模型映射。
//!
//! 与脚本域的唯一区别：**终端必须派生交互 shell**（脚本域则严禁解释器）。
//! 该 shell 由 `SOXU_PTY_SHELL` 或平台默认值确定，属受控来源，不接受客户端指定。

use crate::pty::{PtyBackend, PtyChild, PtyControl, PtySpawnSpec};
use crate::scripts::manifest::child_facing_path;
use portable_pty::{
    Child, CommandBuilder, ExitStatus as PtyProcessStatus, MasterPty, PtyPair,
    PtySize as RawPtySize, native_pty_system,
};
use soxu_core::TreeTerminationReport;
#[cfg(unix)]
use soxu_core::terminate_unix_session_report;
#[cfg(windows)]
use soxu_core::{ProcessJob, SnapshotVerdict, SnapshotWitness, WindowsJobObservation};
#[cfg(not(unix))]
use soxu_core::{ProcessTreeMechanism, TreeTerminationOutcome};
use soxu_protocol::{ActionableError, ErrorCode, PtyExitStatus, PtySize};
use std::path::{Path, PathBuf};
#[cfg(not(unix))]
use std::process::{Command as StdCommand, Stdio as StdStdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
#[cfg(not(unix))]
use std::time::Instant;

/// 进程树终止的有界等待窗口（`taskkill` / `kill` 本身是短命令，绝不无限期阻塞）。
pub const TREE_TERMINATE_GRACE: Duration = Duration::from_secs(5);
/// 有界等待的轮询粒度（Unix 会话路径的轮询粒度在 `soxu-core` 内）。
#[cfg(not(unix))]
const TREE_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// 受控 shell 无法发现时的降级后端。
///
/// 宿主装配绝不应因为本机没有受控 shell 而整体启动失败：其他能力（脚本、调度、
/// 会话）与本机是否装有 PowerShell / `sh` 无关。本后端把发现阶段的错误原样保留，
/// 只在真正 `Open` 时以可执行错误回给客户端，且不派生任何进程。
#[derive(Debug, Clone)]
pub struct UnavailablePtyBackend {
    error: ActionableError,
}

impl UnavailablePtyBackend {
    /// 用发现阶段的可执行错误构造降级后端。
    #[must_use]
    pub fn new(error: ActionableError) -> Self {
        Self { error }
    }

    /// 降级原因（供宿主日志与健障）。
    #[must_use]
    pub fn error(&self) -> &ActionableError {
        &self.error
    }
}

impl PtyBackend for UnavailablePtyBackend {
    fn spawn(&self, _spec: &PtySpawnSpec) -> Result<PtyChild, ActionableError> {
        Err(self.error.clone())
    }
}

/// 发现受控 shell；失败时返回降级后端而不把错误上推为启动失败。
pub fn discover_or_unavailable() -> (Arc<dyn PtyBackend>, Option<ActionableError>) {
    match PortablePtyBackend::discover() {
        Ok(backend) => (Arc::new(backend), None),
        Err(error) => (
            Arc::new(UnavailablePtyBackend::new(error.clone())),
            Some(error),
        ),
    }
}

/// 受控 shell 的环境变量名（仅接受绝对路径的已存在文件）。
pub const PTY_SHELL_ENV: &str = "SOXU_PTY_SHELL";

/// 真实 PTY 后端。
#[derive(Debug, Clone)]
pub struct PortablePtyBackend {
    shell: PathBuf,
}

impl PortablePtyBackend {
    /// 按 `SOXU_PTY_SHELL` 或平台默认值确定受控 shell。
    pub fn discover() -> Result<Self, ActionableError> {
        Self::with_shell(resolve_shell()?)
    }

    /// 以显式 shell 构造（测试与宿主装配用）。
    pub fn with_shell(shell: PathBuf) -> Result<Self, ActionableError> {
        if !shell.is_absolute() {
            return Err(shell_error("终端 shell 必须是绝对路径"));
        }
        if !shell.is_file() {
            return Err(shell_error("终端 shell 不是已存在的文件"));
        }
        Ok(Self { shell })
    }

    /// 受控 shell 路径。
    #[must_use]
    pub fn shell(&self) -> &Path {
        &self.shell
    }
}

impl PtyBackend for PortablePtyBackend {
    fn spawn(&self, spec: &PtySpawnSpec) -> Result<PtyChild, ActionableError> {
        let pair = native_pty_system()
            .openpty(raw_size(spec.size))
            .map_err(|err| spawn_error("无法打开伪终端", err.to_string()))?;
        let PtyPair { master, slave } = pair;
        let mut builder = CommandBuilder::new(&self.shell);
        builder.cwd(child_facing_path(&spec.workdir).as_os_str());
        builder.env_clear();
        for (key, value) in platform_environment(&spec.environment) {
            builder.env(key, value);
        }
        #[cfg(windows)]
        let (mut job, mut job_degraded_reason) = {
            let state = ProcessJob::create();
            let reason = state.degraded_reason().map(str::to_owned);
            if let Some(reason) = reason.as_deref() {
                tracing::warn!(
                    mechanism = "windows_taskkill",
                    evidence = "unverified",
                    active_processes = Option::<u32>::None,
                    elapsed_ms = 0u64,
                    degraded_reason = reason,
                    "PTY Job Object 不可用，降级至 taskkill"
                );
            }
            (state.into_job(), reason)
        };
        let child = slave
            .spawn_command(builder)
            .map_err(|err| spawn_error("无法在伪终端内派生 shell", err.to_string()))?;
        #[cfg(windows)]
        if let Some(candidate) = job.take() {
            let assigned = child
                .as_raw_handle()
                .is_some_and(|handle| candidate.assign(handle as isize));
            if assigned {
                job = Some(candidate);
            } else {
                // 指派失败必须如实降级：后续终止走 taskkill，且只能报 E0。
                job_degraded_reason = Some("assign_denied".to_owned());
                tracing::warn!(
                    root_pid = child.process_id().unwrap_or_default(),
                    mechanism = "windows_taskkill",
                    evidence = "unverified",
                    active_processes = tracing::field::Empty,
                    elapsed_ms = 0u64,
                    degraded_reason = "assign_denied",
                    "PTY Job Object 指派失败，降级至 taskkill"
                );
            }
        }
        drop(slave);
        let reader = master
            .try_clone_reader()
            .map_err(|err| spawn_error("无法获取终端读端", err.to_string()))?;
        let writer = master
            .take_writer()
            .map_err(|err| spawn_error("无法获取终端写端", err.to_string()))?;
        let control: Arc<dyn PtyControl> = Arc::new(PortablePtyControl {
            master: Mutex::new(master),
            child: Mutex::new(child),
            #[cfg(windows)]
            job: Mutex::new(job),
            #[cfg(windows)]
            job_degraded_reason,
            termination_report: Mutex::new(None),
        });
        Ok(PtyChild {
            reader,
            writer,
            control,
        })
    }
}

struct PortablePtyControl {
    master: Mutex<Box<dyn MasterPty + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    #[cfg(windows)]
    job: Mutex<Option<ProcessJob>>,
    #[cfg(windows)]
    job_degraded_reason: Option<String>,
    termination_report: Mutex<Option<TreeTerminationReport>>,
}

impl PtyControl for PortablePtyControl {
    fn resize(&self, size: PtySize) -> Result<(), ActionableError> {
        lock(&self.master).resize(raw_size(size)).map_err(|err| {
            ActionableError::new(
                ErrorCode::Conflict,
                "终端尺寸调整失败",
                "本次尺寸未生效，会话仍按原尺寸运行",
                "请重试或重新打开终端会话",
            )
            .with_diagnostic(err.to_string())
        })
    }

    fn terminate(&self) -> Result<(), ActionableError> {
        // 先执行树终止；Windows Job 路径只有内核活动成员计数为零才报告 E3。
        let report = self.pid().map(|pid| {
            #[cfg(windows)]
            {
                self.terminate_with_job(pid)
            }
            #[cfg(not(windows))]
            {
                terminate_process_tree_report(pid, true)
            }
        });
        let tree_terminated = report
            .as_ref()
            .is_some_and(TreeTerminationReport::is_success);
        if let Some(report) = report {
            *lock(&self.termination_report) = Some(report);
        }
        let mut child = lock(&self.child);
        if let Err(err) = child.kill() {
            // 已经自然退出的会话视为终止成功，避免把幂等关闭变成错误。
            if child.try_wait().is_ok_and(|status| status.is_some()) {
                return Ok(());
            }
            if tree_terminated {
                return Ok(());
            }
            return Err(ActionableError::new(
                ErrorCode::Conflict,
                "终端 shell 终止失败",
                "会话标记为失败，输出流已结束",
                "请重新打开终端会话",
            )
            .with_diagnostic(err.to_string()));
        }
        Ok(())
    }

    fn try_wait(&self) -> Result<Option<PtyExitStatus>, ActionableError> {
        let mut child = lock(&self.child);
        child
            .try_wait()
            .map(|status| status.map(map_exit))
            .map_err(|err| {
                ActionableError::new(
                    ErrorCode::InternalError,
                    "无法查询终端 shell 退出状态",
                    "会话状态可能滞后，不会影响输出分片序号",
                    "请重新查询会话快照",
                )
                .with_diagnostic(err.to_string())
            })
    }

    fn pid(&self) -> Option<u32> {
        lock(&self.child).process_id()
    }

    fn termination_report(&self) -> Option<TreeTerminationReport> {
        lock(&self.termination_report).clone()
    }
}

#[cfg(windows)]
impl PortablePtyControl {
    /// Windows 终止路径：`taskkill /T /F` + 「Job 计数 + 最近快照」双判据。
    ///
    /// 顺序固定，不得调换：
    /// 1. 终止开始前抓一次进程表快照，按父链记录 root 的全部后代身份 `(pid, start_time)`；
    /// 2. 快照后代里不在 Job 内的成员是建时竞态遗漏，逐个直接终止并留下
    ///    `snapshot_outside_job` 痕迹；
    /// 3. 下发既有 `taskkill /T /F`（其退出码本身不构成 E3）；
    /// 4. 有界轮询 Job `active_processes`；
    /// 5. 计数归零后再抓一次快照，确认记录的后代身份全部不可观测；
    /// 6. 两条都成立才产出 E3，否则保留 `Unverified` 与稳定原因。
    fn terminate_with_job(&self, pid: u32) -> TreeTerminationReport {
        let started = Instant::now();
        let job_guard = lock(&self.job);
        let Some(job) = job_guard.as_ref() else {
            let report = terminate_process_tree_report(pid, true);
            let reason = self.job_degraded_reason.as_deref();
            let report =
                reason.map_or(report.clone(), |reason| report.with_degraded_reason(reason));
            log_termination_report(&report);
            return report;
        };

        // ① 终止开始前的唯一一次快照：身份必须固定在终止之前。
        //    成员列表同时取一次，用与区分「容器内」与「建时竞态漏在容器外」。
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
        // ② 建时竞态遗漏在 Job 之外的成员：只对**身份已核实**的后代逐个直接终止；
        //    未核实者不得 `taskkill`（可能误杀陈旧 ppid 而命中的系统进程），只留在诊断与复核范围。
        for outside in witness.terminable_outside_job() {
            let _ = terminate_process_tree_report(outside.pid, true);
        }

        // ③ 保留旧的 taskkill /T 作为显式树终止动作。
        let _taskkill_report = terminate_process_tree_report(pid, true);

        // ④ 有界轮询内核活动成员计数（不逐 PID 轮询全表）。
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
            std::thread::sleep(TREE_POLL_INTERVAL);
        }

        // ⑤ 计数归零后才有资格做第二次快照复核；否则不抓多余的全表。
        let snapshot = if active_processes == Some(0) && !query_failed {
            witness.verify()
        } else {
            SnapshotVerdict::NotChecked
        };
        // 残留诊断必须在终止动作之后取，否则会把已被内核终止的成员当成残留。
        let members = job.members();
        let observation = WindowsJobObservation {
            active_processes,
            member_pids: members
                .as_ref()
                .map(|members| members.pids.clone())
                .unwrap_or_default(),
            members_truncated: members.as_ref().is_some_and(|members| members.truncated),
        };
        let report = TreeTerminationReport::from_windows_job_and_snapshot(
            pid,
            observation,
            snapshot,
            &outside_job,
            started.elapsed(),
        );
        log_termination_report(&report);
        report
    }
}

fn log_termination_report(report: &TreeTerminationReport) {
    tracing::debug!(
        root_pid = report.root_pid,
        mechanism = report.mechanism.as_str(),
        evidence = report.evidence.as_str(),
        command_succeeded = report.command_succeeded,
        active_processes = report.active_processes,
        outside_job_pids = ?report.outside_job_pids,
        elapsed_ms = report.elapsed_ms,
        degraded_reason = report.degraded_reason.as_deref().unwrap_or(""),
        residual_pids = ?report.residual_pids,
        "PTY 进程树终止结论"
    );
}

/// 有界终止一个进程树（PTY 关闭与脚本关停共用，不引入新依赖）。
///
/// 证据边界：Windows 用 `taskkill /T`（系统枚举子孙进程）；Unix 走共享的会话/组成员
/// 枚举 + `TERM`→`KILL` 升级 + 身份复核（见 [`terminate_process_tree_report`]）。
/// 布尔返回值只表示「命令报告成功」，不代表已经逐个核对过进程树成员；成员级证据
/// 看 [`terminate_process_tree_report`] 的 `evidence`。
pub fn terminate_process_tree(pid: u32, force: bool) -> bool {
    terminate_process_tree_report(pid, force).is_success()
}

/// 有界终止一个进程树，返回证明结论。
///
/// - Windows：`taskkill` 成功只到 E0；Job 双判据由 `terminate_with_job` 产出 E3。
/// - Unix：共享实现枚举 `session_id == pid || group_id == pid` 的成员，终止前固定身份、
///   `TERM`→`KILL` 升级、终止后复核；全部不可观测才是 E2，否则 `unverified` 带稳定原因。
///   非组长只对枚举成员逐个发信号，并留下 `not_group_leader`；进程表不可读时不发任何信号。
/// - `command_succeeded` 始终只表示命令退出码，绝不把 E0 升级为 E2/E3。
pub fn terminate_process_tree_report(pid: u32, force: bool) -> TreeTerminationReport {
    #[cfg(unix)]
    {
        let report = terminate_unix_session_report(pid, force, TREE_TERMINATE_GRACE);
        // 证据等级、残留与降级原因由共享实现裁决；这里只如实上报。
        log_termination_report(&report);
        report
    }
    #[cfg(not(unix))]
    {
        let started = Instant::now();
        let mechanism = ProcessTreeMechanism::native();
        let requested_signal = ProcessTreeMechanism::native_signal(force);
        let outcome = run_tree_termination(pid, force);
        let report = TreeTerminationReport::from_outcome(
            pid,
            mechanism,
            requested_signal,
            started.elapsed(),
            outcome,
        );
        // 只如实播报证据等级：`Unverified` 不得被读成「已收敛」。
        tracing::debug!(
            root_pid = pid,
            mechanism = report.mechanism.as_str(),
            evidence = report.evidence.as_str(),
            command_succeeded = report.command_succeeded,
            forced = force,
            active_processes = Option::<u32>::None,
            elapsed_ms = report.elapsed_ms,
            degraded_reason = report.degraded_reason.as_deref().unwrap_or(""),
            "PTY 进程树终止结论"
        );
        report
    }
}

/// 执行一次树终止命令，并在 5 秒窗口内有界等待它结束。
#[cfg(not(unix))]
fn run_tree_termination(pid: u32, force: bool) -> TreeTerminationOutcome {
    let mut command = command_for_tree(pid, force);
    let Ok(mut child) = command.spawn() else {
        return TreeTerminationOutcome::SpawnFailed;
    };
    let deadline = Instant::now() + TREE_TERMINATE_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    TreeTerminationOutcome::Succeeded
                } else {
                    TreeTerminationOutcome::Failed
                };
            }
            Ok(None) => {}
            Err(_) => return TreeTerminationOutcome::Failed,
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return TreeTerminationOutcome::TimedOut;
        }
        std::thread::sleep(TREE_POLL_INTERVAL);
    }
}

#[cfg(not(unix))]
fn command_for_tree(pid: u32, force: bool) -> StdCommand {
    #[cfg(windows)]
    {
        let program = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|path| path.join("System32").join("taskkill.exe"))
            .filter(|path| path.is_file())
            .unwrap_or_else(|| PathBuf::from("taskkill.exe"));
        let mut command = StdCommand::new(program);
        command.args(["/PID", &pid.to_string(), "/T"]);
        if force {
            command.arg("/F");
        }
        command
            .stdin(StdStdio::null())
            .stdout(StdStdio::null())
            .stderr(StdStdio::null());
        command
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, force);
        StdCommand::new("false")
    }
}

/// 在客户端白名单之外补齐**机器级、无凭据**的基线变量。
///
/// ConPTY 的 `CreateProcessW` 要求环境块是「以 NUL 结尾的字符串块 + 结尾 NUL」；
/// 白名单为空时整块退化为单个 NUL，会被 Windows 判为参数错误（`os error 87`）。
/// 因此 Windows 上固定注入 `SystemRoot`/`WINDIR`（机器级、不涉用户凭据）作为最小基线，
/// 除此之外不会注入任何用户环境。Unix `openpty` 对空环境块没有这个约束，保持原样。
#[cfg(windows)]
fn platform_environment(allowlisted: &[(String, String)]) -> Vec<(String, String)> {
    let mut environment = allowlisted.to_vec();
    for key in ["SystemRoot", "WINDIR"] {
        let present = environment
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(key));
        if present {
            continue;
        }
        if let Ok(value) = std::env::var(key) {
            environment.push((key.to_owned(), value));
        }
    }
    environment
}

#[cfg(not(windows))]
fn platform_environment(allowlisted: &[(String, String)]) -> Vec<(String, String)> {
    allowlisted.to_vec()
}

fn raw_size(size: PtySize) -> RawPtySize {
    RawPtySize {
        rows: size.rows,
        cols: size.columns,
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn map_exit(status: PtyProcessStatus) -> PtyExitStatus {
    PtyExitStatus {
        exit_code: i32::try_from(status.exit_code()).ok(),
        exit_signal: status.signal().and_then(parse_signal),
    }
}

/// 信号名只在与协议 `i32` 字段可无损对应时回填，其余保持 `None`（不臆造信号号）。
fn parse_signal(raw: &str) -> Option<i32> {
    raw.trim()
        .strip_prefix("SIG")
        .and_then(|name| name.parse::<i32>().ok())
        .or_else(|| raw.trim().parse::<i32>().ok())
}

fn resolve_shell() -> Result<PathBuf, ActionableError> {
    if let Some(raw) = std::env::var_os(PTY_SHELL_ENV) {
        let path = PathBuf::from(raw);
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(shell_error(&format!(
            "{PTY_SHELL_ENV} 必须指向一个已存在的绝对路径"
        )));
    }
    #[cfg(windows)]
    {
        // 先取系统自带的稳定绝对路径：WindowsApps 包的 pwsh 别名目录
        // 在 CreateProcessW 下会以引号包裹的应用名启动失败（os error 87），
        // 属包别名层限制，不能当作可用受控 shell。
        if let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from) {
            let fallback = root
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe");
            if fallback.is_file() {
                return Ok(fallback);
            }
        }
        if let Some(path) = find_in_path("pwsh.exe").or_else(|| find_in_path("powershell.exe")) {
            return Ok(path);
        }
        Err(shell_error(
            "未找到可用的 PowerShell，可通过 SOXU_PTY_SHELL 指定",
        ))
    }
    #[cfg(unix)]
    {
        if let Some(raw) = std::env::var_os("SHELL") {
            let path = PathBuf::from(raw);
            if path.is_absolute() && path.is_file() {
                return Ok(path);
            }
        }
        let fallback = PathBuf::from("/bin/sh");
        if fallback.is_file() {
            return Ok(fallback);
        }
        Err(shell_error(
            "未找到可用的 shell，可通过 SOXU_PTY_SHELL 指定",
        ))
    }
    #[cfg(not(any(windows, unix)))]
    {
        Err(shell_error("当前平台不支持受控终端"))
    }
}

#[cfg(windows)]
fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .filter(|dir| {
            // 跳过应用包别名目录（`...\WindowsApps\...\`），其可执行仅能经包激活启动。
            !dir.components()
                .any(|component| component.as_os_str().eq_ignore_ascii_case("WindowsApps"))
        })
        .map(|dir| dir.join(binary))
        .find(|candidate| candidate.is_file())
}

fn shell_error(summary: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::DriverUnavailable,
        summary,
        "受控终端本次不可用，其他能力不受影响",
        "请安装受支持的 shell，或用 SOXU_PTY_SHELL 指向绝对路径的 shell 程序",
    )
}

fn spawn_error(summary: &str, detail: String) -> ActionableError {
    ActionableError::new(
        ErrorCode::InternalError,
        summary,
        "该请求未打开终端会话，未派生任何进程",
        "请重试；若持续失败请检查 shell 与工作目录权限",
    )
    .with_diagnostic(detail)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_shell_must_be_absolute_existing_file() {
        assert!(PortablePtyBackend::with_shell(PathBuf::from("pwsh")).is_err());
        assert!(PortablePtyBackend::with_shell(PathBuf::from("/definitely/not/here")).is_err());
    }

    #[test]
    fn discovery_yields_an_existing_shell_or_a_clear_error() {
        match PortablePtyBackend::discover() {
            Ok(backend) => assert!(backend.shell().is_file(), "受控 shell 必须真实存在"),
            Err(err) => {
                assert_eq!(err.code, ErrorCode::DriverUnavailable);
                assert!(!err.remediation_zh.is_empty());
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn job_switch_and_creation_report_stable_reasons() {
        // 开关与创建判定的回归已收敛到 soxu-core；这里只保证 PTY 侧消费的记号稳定。
        use soxu_core::ProcessJobState;
        assert_eq!(
            ProcessJobState::Disabled.degraded_reason(),
            Some("job_disabled")
        );
        assert_eq!(
            ProcessJobState::Failed.degraded_reason(),
            Some("job_create_failed")
        );
        assert!(ProcessJobState::Disabled.into_job().is_none());
        assert!(!soxu_core::process_job::tree_job_enabled_value(Some("off")));
        assert!(soxu_core::process_job::tree_job_enabled_value(None));
    }

    #[test]
    fn signal_names_map_only_when_numeric() {
        assert_eq!(parse_signal("SIG9"), Some(9));
        assert_eq!(parse_signal("9"), Some(9));
        assert_eq!(parse_signal("Killed"), None);
    }
}
