//! 进程树终止的证明语义（P1：只统一「结论如何描述」，不改变终止机制）。
//!
//! 三处回收路径（PTY 关闭、脚本关停、原生 CLI 驱动）都以「树终止命令退出码为 0」作为
//! 成功判据。按 `docs/dev/process-tree-convergence-plan.md` §4.2 的证据分级，这属于 E0
//! （`command_success`）：它只证明命令跑完了，**不证明**进程树成员已经消失。P1 把该结论
//! 提升为一等类型 [`TreeTerminationReport`]，让调用方描述「结论的依据」，而不是把 `bool`
//! 说成「树已收敛」。
//!
//! 本模块的证明边界：
//!
//! - [`TreeTerminationReport::is_success`] 与旧的 `bool` 返回值逐位一致，只读
//!   [`TreeTerminationReport::command_succeeded`]；
//! - [`TreeTerminationReport::from_outcome`] 保留 P1 映射：命令成功只产生 E0，绝不自动升级；
//! - P2 Windows Job 路径仅由显式构造器在内核成员计数为零时产生 E3；
//! - `residual_pids` 只记录 Job 成员查询实际返回的 PID，不虚构成员级证据；
//! - 不实现 `Serialize`/`Deserialize`，不进入协议层，也不改变任何对外行为。

use std::time::Duration;

/// 一次树终止实际使用的机制。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessTreeMechanism {
    /// Windows：匿名 Job Object，按内核成员计数证明会话容器为空。
    WindowsJobObject,
    /// Windows：`taskkill /PID <pid> /T [/F]`（由系统枚举子孙进程）。
    WindowsTaskkill,
    /// Unix：向以 root pid 为组长的进程组发信号（子进程非组长时只能覆盖直接子进程）。
    UnixGroupSignal,
    /// 只能证明直接子进程（当前 P1 未使用，保留给「非组长」降级路径）。
    DirectChild,
    /// 当前平台没有可用的树终止机制。
    Unsupported,
}

impl ProcessTreeMechanism {
    /// 当前平台的进程树终止机制。
    #[must_use]
    pub const fn native() -> Self {
        #[cfg(windows)]
        {
            Self::WindowsTaskkill
        }
        #[cfg(unix)]
        {
            Self::UnixGroupSignal
        }
        #[cfg(not(any(unix, windows)))]
        {
            Self::Unsupported
        }
    }

    /// 本次实际下发的终止请求记号：Unix 为信号名，Windows 为 `taskkill` 力度。
    ///
    /// 该值只用于证明报告与结构化日志的诊断，不是协议字段，也不是 POSIX 信号本身。
    #[must_use]
    pub fn native_signal(force: bool) -> Option<String> {
        #[cfg(unix)]
        {
            Some(if force { "KILL" } else { "TERM" }.to_owned())
        }
        #[cfg(windows)]
        {
            Some(if force { "TASKKILL_FORCE" } else { "TASKKILL" }.to_owned())
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = force;
            None
        }
    }

    /// 稳定小写记号，供结构化日志使用（不进入协议）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WindowsJobObject => "windows_job_object",
            Self::WindowsTaskkill => "windows_taskkill",
            Self::UnixGroupSignal => "unix_group_signal",
            Self::DirectChild => "direct_child",
            Self::Unsupported => "unsupported",
        }
    }
}

/// 终止结论的证据等级（E0/E1/E2/E3 与未收敛）。
///
/// `from_outcome` 只会产出 [`Self::CommandSuccess`] 与 [`Self::Unverified`]；更高等级必须由
/// 明确对应的成员或内核容器观测构造，命令退出码不能自动升级证据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminationEvidence {
    /// E0：终止命令报告成功。只证明命令跑完，不证明任何成员消失。
    CommandSuccess,
    /// E1：直接子进程（组长）已退出。P1 未产出。
    LeaderExited,
    /// E2：成员枚举前后对比，身份匹配的成员全部不可观测。P1 未产出。
    MembersObservedGone,
    /// E3：内核容器不再持有成员（Job / cgroup）。P1 未产出。
    KernelContainerEmpty,
    /// 未收敛：命令失败、超时或无法启动，没有任何成员级证据。
    Unverified,
}

impl TerminationEvidence {
    /// 稳定小写记号，供结构化日志使用（不进入协议）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CommandSuccess => "command_success",
            Self::LeaderExited => "leader_exited",
            Self::MembersObservedGone => "members_observed_gone",
            Self::KernelContainerEmpty => "kernel_container_empty",
            Self::Unverified => "unverified",
        }
    }
}

/// 终止命令的实际结果。
///
/// 调用方只上报自己观测到的事实，等级映射由 [`TreeTerminationReport::from_outcome`]
/// 统一裁决，避免三处回收路径各写一套映射。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeTerminationOutcome {
    /// 命令以成功状态退出。
    Succeeded,
    /// 命令以非成功状态退出。
    Failed,
    /// 命令在宽限窗口内未结束，已被有界中止。
    TimedOut,
    /// 命令无法启动（程序缺失、权限不足等）。
    SpawnFailed,
    /// 当前平台没有可用的树终止机制，未下发任何命令。
    Unsupported,
}

/// 一次进程树终止的证明结论（三处回收路径共用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeTerminationReport {
    /// 被请求终止的树根 PID。
    pub root_pid: u32,
    /// 实际使用的机制。
    pub mechanism: ProcessTreeMechanism,
    /// 本次结论的证据等级。
    pub evidence: TerminationEvidence,
    /// 终止命令是否报告成功；[`Self::is_success`] 的唯一依据。
    pub command_succeeded: bool,
    /// 本次下发的终止请求记号（Unix 信号名 / Windows `taskkill` 力度）。
    pub requested_signal: Option<String>,
    /// 未收敛的成员 PID；仅在成员查询实际返回时填充。
    pub residual_pids: Vec<u32>,
    /// 未收敛或降级原因（稳定记号，不是用户可见文案）。
    pub degraded_reason: Option<String>,
    /// 从下发命令到得出结论的耗时（毫秒）。
    pub elapsed_ms: u64,
}

impl TreeTerminationReport {
    /// 按 Job Object 的内核活动成员计数构造证明；只有计数为零才产生 E3。
    #[must_use]
    pub fn from_windows_job_active_processes(
        root_pid: u32,
        active_processes: u32,
        residual_pids: Vec<u32>,
        elapsed: Duration,
    ) -> Self {
        if active_processes == 0 {
            return Self {
                root_pid,
                mechanism: ProcessTreeMechanism::WindowsJobObject,
                evidence: TerminationEvidence::KernelContainerEmpty,
                command_succeeded: true,
                requested_signal: Some("JOB_OBJECT_AND_TASKKILL".to_owned()),
                residual_pids: Vec::new(),
                degraded_reason: None,
                elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            };
        }
        Self::windows_job_unverified(root_pid, "residual_after_taskkill", residual_pids, elapsed)
    }

    /// Job Object 路径无法证明容器为空时保留 Unverified 及可得残留 PID。
    #[must_use]
    pub fn windows_job_unverified(
        root_pid: u32,
        reason: impl Into<String>,
        residual_pids: Vec<u32>,
        elapsed: Duration,
    ) -> Self {
        Self {
            root_pid,
            mechanism: ProcessTreeMechanism::WindowsJobObject,
            evidence: TerminationEvidence::Unverified,
            command_succeeded: false,
            requested_signal: Some("JOB_OBJECT_AND_TASKKILL".to_owned()),
            residual_pids,
            degraded_reason: Some(reason.into()),
            elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        }
    }

    /// 把「命令结果」按兼容的 P1 规则映射为证明结论。
    ///
    /// - [`TreeTerminationOutcome::Succeeded`] → [`TerminationEvidence::CommandSuccess`]，
    ///   `command_succeeded = true`；
    /// - 其余一切结果 → [`TerminationEvidence::Unverified`]，`command_succeeded = false`，
    ///   并写入对应 `degraded_reason`（`command_failed` / `grace_window_exceeded` /
    ///   `command_spawn_failed` / `mechanism_unsupported`）；
    /// - [`TreeTerminationOutcome::Unsupported`] 会把机制改写为
    ///   [`ProcessTreeMechanism::Unsupported`]，不保留调用方声称的机制。
    ///
    /// `residual_pids` 恒为空：本入口只处理命令结果，不做成员枚举，绝不虚构成员级证据。
    #[must_use]
    pub fn from_outcome(
        root_pid: u32,
        mechanism: ProcessTreeMechanism,
        requested_signal: Option<String>,
        elapsed: Duration,
        outcome: TreeTerminationOutcome,
    ) -> Self {
        let (mechanism, evidence, command_succeeded, degraded_reason) = match outcome {
            TreeTerminationOutcome::Succeeded => {
                (mechanism, TerminationEvidence::CommandSuccess, true, None)
            }
            TreeTerminationOutcome::Failed => (
                mechanism,
                TerminationEvidence::Unverified,
                false,
                Some("command_failed".to_owned()),
            ),
            TreeTerminationOutcome::TimedOut => (
                mechanism,
                TerminationEvidence::Unverified,
                false,
                Some("grace_window_exceeded".to_owned()),
            ),
            TreeTerminationOutcome::SpawnFailed => (
                mechanism,
                TerminationEvidence::Unverified,
                false,
                Some("command_spawn_failed".to_owned()),
            ),
            TreeTerminationOutcome::Unsupported => (
                ProcessTreeMechanism::Unsupported,
                TerminationEvidence::Unverified,
                false,
                Some("mechanism_unsupported".to_owned()),
            ),
        };
        Self {
            root_pid,
            mechanism,
            evidence,
            command_succeeded,
            requested_signal,
            residual_pids: Vec::new(),
            degraded_reason,
            elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        }
    }

    /// 与旧 `bool` 返回值逐位一致的判据：只看终止命令是否报告成功。
    ///
    /// 刻意不叫 `converged()`：P1 的成功只到 E0，不得描述为「进程树已收敛」。
    #[must_use]
    pub fn is_success(&self) -> bool {
        self.command_succeeded
    }

    /// 覆盖降级原因（P2/P3 用于更精确的记号，如 `not_group_leader`）。
    ///
    /// 只影响诊断信息，不改变 [`Self::is_success`] 与 [`Self::evidence`]。
    #[must_use]
    pub fn with_degraded_reason(mut self, reason: impl Into<String>) -> Self {
        self.degraded_reason = Some(reason.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(outcome: TreeTerminationOutcome) -> TreeTerminationReport {
        TreeTerminationReport::from_outcome(
            4242,
            ProcessTreeMechanism::native(),
            ProcessTreeMechanism::native_signal(true),
            Duration::from_millis(37),
            outcome,
        )
    }

    #[test]
    fn command_success_is_e0_and_matches_legacy_bool() {
        let report = report(TreeTerminationOutcome::Succeeded);
        assert_eq!(report.evidence, TerminationEvidence::CommandSuccess);
        assert!(report.command_succeeded);
        assert!(report.is_success());
        assert_eq!(report.root_pid, 4242);
        assert_eq!(report.elapsed_ms, 37);
        assert_eq!(report.degraded_reason, None);
        // P1 不做成员枚举：残留列表必须为空，且不得伪报成员级证据。
        assert!(report.residual_pids.is_empty());
        assert_ne!(report.evidence, TerminationEvidence::MembersObservedGone);
        assert_ne!(report.evidence, TerminationEvidence::KernelContainerEmpty);
    }

    #[test]
    fn failure_timeout_and_spawn_error_map_to_unverified() {
        for (outcome, reason) in [
            (TreeTerminationOutcome::Failed, "command_failed"),
            (TreeTerminationOutcome::TimedOut, "grace_window_exceeded"),
            (TreeTerminationOutcome::SpawnFailed, "command_spawn_failed"),
        ] {
            let report = report(outcome);
            assert_eq!(report.evidence, TerminationEvidence::Unverified);
            assert!(!report.command_succeeded);
            assert!(!report.is_success());
            assert_eq!(report.degraded_reason.as_deref(), Some(reason));
            assert!(report.residual_pids.is_empty());
        }
    }

    #[test]
    fn unsupported_outcome_never_claims_success_or_panics() {
        let report = TreeTerminationReport::from_outcome(
            1,
            ProcessTreeMechanism::WindowsTaskkill,
            None,
            Duration::ZERO,
            TreeTerminationOutcome::Unsupported,
        );
        assert_eq!(report.mechanism, ProcessTreeMechanism::Unsupported);
        assert_eq!(report.evidence, TerminationEvidence::Unverified);
        assert!(!report.command_succeeded);
        assert!(!report.is_success());
        assert_eq!(
            report.degraded_reason.as_deref(),
            Some("mechanism_unsupported")
        );
        assert_eq!(report.elapsed_ms, 0);
        assert!(report.residual_pids.is_empty());
    }

    #[test]
    fn identical_inputs_yield_identical_reports_with_empty_residuals() {
        let first = report(TreeTerminationOutcome::Succeeded);
        let second = report(TreeTerminationOutcome::Succeeded);
        // 同样的输入产出同样的报告：P1 的空残留列表本身也是稳定可断言的事实。
        assert_eq!(first, second);
        assert!(first.residual_pids.is_empty());
    }

    #[test]
    fn evidence_and_mechanism_tokens_are_stable() {
        let mechanisms = [
            ProcessTreeMechanism::WindowsJobObject,
            ProcessTreeMechanism::WindowsTaskkill,
            ProcessTreeMechanism::UnixGroupSignal,
            ProcessTreeMechanism::DirectChild,
            ProcessTreeMechanism::Unsupported,
        ];
        for mechanism in mechanisms {
            assert!(!mechanism.as_str().is_empty());
        }
        let evidences = [
            TerminationEvidence::CommandSuccess,
            TerminationEvidence::LeaderExited,
            TerminationEvidence::MembersObservedGone,
            TerminationEvidence::KernelContainerEmpty,
            TerminationEvidence::Unverified,
        ];
        for evidence in evidences {
            assert!(!evidence.as_str().is_empty());
        }
    }

    #[test]
    fn windows_job_empty_is_explicit_e3_and_taskkill_success_stays_e0() {
        let report = TreeTerminationReport::from_windows_job_active_processes(
            8181,
            0,
            Vec::new(),
            Duration::from_millis(12),
        );
        assert_eq!(report.mechanism, ProcessTreeMechanism::WindowsJobObject);
        assert_eq!(report.evidence, TerminationEvidence::KernelContainerEmpty);
        assert!(report.command_succeeded);
        assert_eq!(
            report.requested_signal.as_deref(),
            Some("JOB_OBJECT_AND_TASKKILL")
        );
        assert_eq!(report.degraded_reason, None);
        assert!(report.residual_pids.is_empty());
        assert_eq!(report.elapsed_ms, 12);
        assert_eq!(
            ProcessTreeMechanism::WindowsJobObject.as_str(),
            "windows_job_object"
        );
        assert_eq!(
            TreeTerminationReport::from_outcome(
                8181,
                ProcessTreeMechanism::WindowsTaskkill,
                None,
                Duration::ZERO,
                TreeTerminationOutcome::Succeeded,
            )
            .evidence,
            TerminationEvidence::CommandSuccess,
            "旧 from_outcome 成功不能自动升级为 E3"
        );
    }

    #[test]
    fn windows_job_nonzero_count_and_query_failure_stay_unverified() {
        let report = TreeTerminationReport::from_windows_job_active_processes(
            8181,
            2,
            vec![91, 92],
            Duration::from_millis(4),
        );
        assert_eq!(report.evidence, TerminationEvidence::Unverified);
        assert!(!report.command_succeeded);
        assert_eq!(report.residual_pids, vec![91, 92]);
        assert_eq!(
            report.degraded_reason.as_deref(),
            Some("residual_after_taskkill")
        );
        let report = TreeTerminationReport::windows_job_unverified(
            8181,
            "job_query_failed",
            vec![91, 92],
            Duration::from_millis(4),
        );
        assert_eq!(report.evidence, TerminationEvidence::Unverified);
        assert!(!report.command_succeeded);
        assert_eq!(report.residual_pids, vec![91, 92]);
        assert_eq!(report.degraded_reason.as_deref(), Some("job_query_failed"));
    }

    #[test]
    fn degraded_reason_is_diagnostic_only() {
        let report =
            report(TreeTerminationOutcome::Succeeded).with_degraded_reason("not_group_leader");
        assert_eq!(report.degraded_reason.as_deref(), Some("not_group_leader"));
        assert_eq!(report.evidence, TerminationEvidence::CommandSuccess);
        assert!(report.is_success());
    }
}
