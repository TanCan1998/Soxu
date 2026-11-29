//! Windows 进程树容器（Job Object）与进程表快照的受审计安全封装。
//!
//! 设计依据：`docs/dev/process-tree-convergence-plan.md` §4.2（证据分级）、§8（Windows
//! 详细设计）与 ADR-013。本模块把「创建 / 指派 / 活动计数 / 成员列表 / 快照后代核对」
//! 收敛到一处，PTY 会话与脚本运行共用同一套判据。
//!
//! 证明边界（不得越过）：
//!
//! - Job 的 `active_processes == 0` 只证明**容器内**为空。方案 B 的建时竞态（从
//!   `CreateProcess` 返回到 `assign_process` 之间派生的后代）不在容器内，因此单靠计数
//!   不足以证明整棵树收敛。
//! - 因此 E3 必须**同时**满足：`active_processes == 0` 且最近一次进程表快照中，终止前
//!   记录的后代身份全部不可观测（见 [`crate::process_tree::TreeTerminationReport::from_windows_job_and_snapshot`]）。
//! - 成员身份是 `(pid, start_time)`，不是 PID：PID 会被复用，按 PID 判定既可能误杀
//!   无关进程，也可能把复用后的无关进程报成残留。
//! - 快照读不到、或身份取不到（`start_time == 0`）时一律记为未核实，绝不产生 E3，
//!   也绝不因为快照失败而额外发送终止信号。
//! - 快照只抓一次（终止前）与一次（计数归零后复核），不逐 PID 轮询全表。
//!
//! 平台边界：`win32job` 与 `sysinfo` 只挂在 `[target.'cfg(windows)'.dependencies]` 下，
//! Linux/macOS 目标既不编译 Job 分支也不编译快照 Windows 实现；身份比对等纯逻辑仍跨平台
//! 可测。

use crate::process_tree::SnapshotVerdict;
use std::collections::{BTreeMap, BTreeSet};

/// 终止机制开关：`SOXU_TREE_JOB=off|0|false` 时退回旧 `taskkill` 路径（E0）。
pub const TREE_JOB_ENV: &str = "SOXU_TREE_JOB";

/// 快照读取失败（进程表无法枚举）的稳定原因记号。
pub const SNAPSHOT_UNAVAILABLE: &str = "snapshot_unavailable";
/// 快照中仍有身份核实存活的后代的稳定原因记号。
pub const SNAPSHOT_RESIDUAL: &str = "snapshot_residual";
/// 快照成员身份无法核对（`start_time` 缺失或不可读）的稳定原因记号。
pub const SNAPSHOT_IDENTITY_UNVERIFIED: &str = "snapshot_identity_unverified";
/// 建时竞态：快照后代不在 Job 内，已逐个直接终止的稳定原因记号。
pub const SNAPSHOT_OUTSIDE_JOB: &str = "snapshot_outside_job";
/// 当前平台没有受支持的快照实现的稳定原因记号。
pub const SNAPSHOT_UNSUPPORTED: &str = "snapshot_unsupported";

/// 进程成员身份：`(pid, 出生时间)`。
///
/// `start_time` 为进程创建时刻（`sysinfo` 口径：自开机起的秒数）。取不到时为 `0`，
/// 表示该成员**身份未核实**，不得据其判断「已消失」。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProcessIdentity {
    /// 进程标识。
    pub pid: u32,
    /// 进程创建时刻；`0` 表示身份不可核对。
    pub start_time: u64,
}

impl ProcessIdentity {
    /// 以显式 `(pid, start_time)` 构造身份。
    #[must_use]
    pub const fn new(pid: u32, start_time: u64) -> Self {
        Self { pid, start_time }
    }

    /// 身份是否可核对（取到了出生时间）。
    #[must_use]
    pub const fn verified(&self) -> bool {
        self.start_time != 0
    }
}

/// 快照复核结论：身份核实后仍可观测的成员，与身份无法核对的成员分开。
///
/// 两者语义不同：「仍可观测」是残留证据；「无法核对」只能得出未核实，不能算残留，
/// 也不能算消失。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotCheck {
    /// 身份完全匹配、仍在进程表中可观测的 PID。
    pub alive: Vec<u32>,
    /// PID 仍在进程表中但身份无法核对的 PID（`start_time` 缺失）。
    pub unverified: Vec<u32>,
}

impl SnapshotCheck {
    /// 既无残留也无需核对的空结论。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.alive.is_empty() && self.unverified.is_empty()
    }

    /// 转换成证明层可消费的快照复核结论。
    #[must_use]
    pub fn into_verdict(self) -> SnapshotVerdict {
        if !self.unverified.is_empty() {
            // 身份对不上就不得宣称收敛：可能是 PID 复用，也可能是读不到出生时间。
            return SnapshotVerdict::Unavailable(SNAPSHOT_IDENTITY_UNVERIFIED.to_owned());
        }
        if self.alive.is_empty() {
            SnapshotVerdict::AllGone
        } else {
            SnapshotVerdict::Residual(self.alive)
        }
    }
}

/// 一次进程表快照（成员身份 + 父链）。
///
/// 只承载观测事实，不做任何终止动作：快照读失败不得导致误杀或假成功。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcessSnapshot {
    entries: Vec<SnapshotEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SnapshotEntry {
    identity: ProcessIdentity,
    parent: Option<u32>,
}

impl ProcessSnapshot {
    /// 按 `(pid, start_time, parent_pid)` 记录构造快照（回归与合成证据用）。
    #[must_use]
    pub fn from_records<I>(records: I) -> Self
    where
        I: IntoIterator<Item = (u32, u64, Option<u32>)>,
    {
        let mut entries: Vec<SnapshotEntry> = records
            .into_iter()
            .map(|(pid, start_time, parent)| SnapshotEntry {
                identity: ProcessIdentity::new(pid, start_time),
                parent,
            })
            .collect();
        entries.sort_by_key(|entry| entry.identity);
        Self { entries }
    }

    /// 抓一次进程表快照（仅在 Windows 上实现；其余平台返回不支持）。
    pub fn capture() -> Result<Self, SnapshotUnavailable> {
        #[cfg(windows)]
        {
            let mut system = sysinfo::System::new().map_err(|_| SnapshotUnavailable::Unreadable)?;
            system.refresh_processes_specifics(
                sysinfo::ProcessesToUpdate::All,
                true,
                sysinfo::ProcessRefreshKind::nothing(),
            );
            let records: Vec<(u32, u64, Option<u32>)> = system
                .processes()
                .iter()
                .map(|(pid, process)| {
                    (
                        pid.as_u32(),
                        process.start_time(),
                        process.parent().map(sysinfo::Pid::as_u32),
                    )
                })
                .collect();
            Ok(Self::from_records(records))
        }
        #[cfg(not(windows))]
        {
            Err(SnapshotUnavailable::Unsupported)
        }
    }

    /// 快照中的条目数（诊断用）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 快照是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 按父链收集 `root_pid` 的全部后代身份。
    ///
    /// **父链必须是经身份校验过的**：Windows 只给出 `ppid`，而父进程可能早已退出、PID
    /// 被复用；如果把「陈旧 ppid 恰好等于 root_pid」的无关长命进程当成后代，会同时导致
    /// 两个事故：误报残留（E3 永远无法成立）与误杀无关系统进程（启动竞态分支会逐个
    /// 终止容器外后代）。因此只接受同时满足两条的边：
    ///
    /// 1. 父进程**仍在本快照里**（否则该 `ppid` 已失效，无法归属）；
    /// 2. 父进程的出生时间**不晚于**子进程（子不可能先于父创建）。
    ///
    /// 该判定是保守的：宁可少认后代（那些后代若仍存活会由容器计数或其他证据暴露），
    /// 也绝不把无关进程当成树成员。
    #[must_use]
    pub fn descendants(&self, root_pid: u32) -> Vec<ProcessIdentity> {
        let by_pid: BTreeMap<u32, ProcessIdentity> = self
            .entries
            .iter()
            .map(|entry| (entry.identity.pid, entry.identity))
            .collect();
        let mut children: BTreeMap<u32, Vec<SnapshotEntry>> = BTreeMap::new();
        for entry in &self.entries {
            let Some(parent) = entry.parent.and_then(|pid| by_pid.get(&pid)) else {
                // 父进程已不在快照里：`ppid` 可能是复用后的 PID，不可归属。
                continue;
            };
            if parent.start_time > entry.identity.start_time {
                // 父进程比子进程更晚创建：`ppid` 一定是复用后的值，不可归属。
                continue;
            }
            children.entry(parent.pid).or_default().push(*entry);
        }
        let mut collected = Vec::new();
        let mut visited = BTreeSet::new();
        let mut pending = vec![root_pid];
        while let Some(current) = pending.pop() {
            let Some(kids) = children.get(&current) else {
                continue;
            };
            for kid in kids {
                if !visited.insert(kid.identity.pid) {
                    continue;
                }
                collected.push(kid.identity);
                pending.push(kid.identity.pid);
            }
        }
        collected.sort_unstable();
        collected
    }

    /// 取指定 PID 在当前快照里的成员身份。
    ///
    /// 返回 `start_time == 0` 的身份表示「PID 存在但出生时间不可读」：调用方不得据此
    /// 判断已消失，也不得对其下发终止请求。PID 不在表中时返回 `None`。
    #[must_use]
    pub fn identity(&self, pid: u32) -> Option<ProcessIdentity> {
        self.entries
            .iter()
            .find(|entry| entry.identity.pid == pid)
            .map(|entry| entry.identity)
    }

    /// 核对给定身份在当前快照中的可观测性。
    ///
    /// - 身份完全匹配 → [`SnapshotCheck::alive`]；
    /// - 同 PID 但出生时间不同 → PID 已被复用，**不算**残留；
    /// - 同 PID 但任一方出生时间缺失 → [`SnapshotCheck::unverified`]；
    /// - PID 不在进程表中 → 已不可观测。
    #[must_use]
    pub fn check(&self, known: &[ProcessIdentity]) -> SnapshotCheck {
        let by_pid: BTreeMap<u32, ProcessIdentity> = self
            .entries
            .iter()
            .map(|entry| (entry.identity.pid, entry.identity))
            .collect();
        let mut check = SnapshotCheck::default();
        for identity in known {
            let Some(observed) = by_pid.get(&identity.pid) else {
                continue;
            };
            if !identity.verified() || observed.start_time == 0 {
                // 任一方出生时间缺失：无法区分「同一进程」与「复用了同 PID」。
                check.unverified.push(identity.pid);
            } else if observed.start_time == identity.start_time {
                check.alive.push(identity.pid);
            }
            // 出生时间不同 → PID 已复用，不算残留。
        }
        check.alive.sort_unstable();
        check.alive.dedup();
        check.unverified.sort_unstable();
        check.unverified.dedup();
        check
    }
}

/// 快照不可用的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotUnavailable {
    /// 进程表无法枚举。
    Unreadable,
    /// 当前平台没有受支持的快照实现。
    Unsupported,
}

impl SnapshotUnavailable {
    /// 稳定小写记号（结构化日志与 `degraded_reason` 用）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unreadable => SNAPSHOT_UNAVAILABLE,
            Self::Unsupported => SNAPSHOT_UNSUPPORTED,
        }
    }
}

/// 终止窗口内的快照见证：记录终止前 root 的后代身份，并在计数归零后复核。
///
/// 「先记录、后复核」是本模块的核心：终止动作可能让 PID 迅速被复用，只有把身份固定
/// 在终止之前，复核才有意义。
///
/// **复核范围（重要）**：`sysinfo` 的出生时间只有秒级粒度，快速开关场景下同一秒内
/// PID 会被复用，全量核对会把「复用后的无关进程」误判成残留（已在 T7 100 轮实测）。
/// 容器内成员的存在性已由 Job 计数（E3，ADR-013 明确其「抗 PID 复用」）覆盖，快照
/// 判据要堵的是**建时竞态**——即快照中出现、但不在容器内的后代。因此：
///
/// - 拿到 Job 成员列表时：复核范围 = 不在容器内的后代（ [`Self::outside_job`] ）；
/// - 拿不到成员列表时：无法分类，保守退回全量后代。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotWitness {
    recorded: Vec<ProcessIdentity>,
    outside_job: Vec<ProcessIdentity>,
    /// 是否拿到了 Job 成员列表（决定复核范围）。
    members_known: bool,
    /// 首次快照是否成功；失败时复核只能给出未核实。
    available: bool,
}

impl SnapshotWitness {
    /// 用已抓到的快照构造见证，并按 Job 成员区分「漏在 Job 之外」的后代。
    #[must_use]
    pub fn from_snapshot(
        snapshot: &ProcessSnapshot,
        root_pid: u32,
        job_members: Option<&[u32]>,
    ) -> Self {
        let recorded = snapshot.descendants(root_pid);
        let outside_job: Vec<ProcessIdentity> = match job_members {
            Some(members) => recorded
                .iter()
                .copied()
                .filter(|identity| !members.contains(&identity.pid))
                .collect(),
            // 成员列表不可得时无法判断谁在容器外，不做猜测（保守：不额外终止任何进程）。
            None => Vec::new(),
        };
        Self {
            recorded,
            outside_job,
            members_known: job_members.is_some(),
            available: true,
        }
    }

    /// 终止开始前抓一次快照（Windows）；失败时返回不可用的见证，绝不影响终止动作本身。
    #[cfg(windows)]
    #[must_use]
    pub fn capture(root_pid: u32, job_members: Option<&[u32]>) -> Self {
        match ProcessSnapshot::capture() {
            Ok(snapshot) => Self::from_snapshot(&snapshot, root_pid, job_members),
            Err(_) => Self::unavailable(),
        }
    }

    /// 不可用的见证：复核只能给出未核实。
    #[must_use]
    pub fn unavailable() -> Self {
        Self::default()
    }

    /// 是否成功记录了终止前的快照。
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.available
    }

    /// 终止前记录的后代身份。
    #[must_use]
    pub fn recorded(&self) -> &[ProcessIdentity] {
        &self.recorded
    }

    /// 建时竞态遗漏在 Job 之外的后代（必须先逐个直接终止）。
    #[must_use]
    pub fn outside_job(&self) -> &[ProcessIdentity] {
        &self.outside_job
    }

    /// **可安全下发直接终止**的容器外后代：只包含身份已核实的成员。
    ///
    /// 父链归属已按「父仍在快照中且父出生时间不晚于子」过滤，但出生时间取不到
    /// （`start_time == 0`）的身份仍可能来自陈旧 `ppid` 命中的无关进程。对这类 PID
    /// 下发 `taskkill` 存在误杀受保护/系统进程的风险，因此**绝不可终止**：它们只留在
    /// [`Self::outside_job`] 作为诊断与复核范围，并使复核得出未核实。
    pub fn terminable_outside_job(&self) -> impl Iterator<Item = ProcessIdentity> + '_ {
        self.outside_job
            .iter()
            .copied()
            .filter(ProcessIdentity::verified)
    }

    /// 复核的成员集合：拿到成员列表时只看容器外的后代，否则保守退回全量。
    #[must_use]
    pub fn verified_scope(&self) -> &[ProcessIdentity] {
        if self.members_known {
            &self.outside_job
        } else {
            &self.recorded
        }
    }

    /// 计数归零后复核：复核范围内的后代身份是否全部不可观测。
    ///
    /// 快照读失败、或首次快照就不可用，一律返回未核实。
    #[must_use]
    pub fn verify(&self) -> SnapshotVerdict {
        if !self.available {
            return SnapshotVerdict::Unavailable(SNAPSHOT_UNAVAILABLE.to_owned());
        }
        if self.verified_scope().is_empty() {
            // 没有待核对的后代：不必再抓一次全表快照（实测每次约 18ms / 471 进程）。
            return SnapshotVerdict::AllGone;
        }
        match ProcessSnapshot::capture() {
            Ok(snapshot) => self.verify_with(&snapshot),
            Err(failure) => SnapshotVerdict::Unavailable(failure.as_str().to_owned()),
        }
    }

    /// 用给定快照做复核（纯函数，回归与故障注入用）。
    #[must_use]
    pub fn verify_with(&self, snapshot: &ProcessSnapshot) -> SnapshotVerdict {
        if !self.available {
            return SnapshotVerdict::Unavailable(SNAPSHOT_UNAVAILABLE.to_owned());
        }
        let scope = self.verified_scope();
        if scope.is_empty() {
            return SnapshotVerdict::AllGone;
        }
        if scope.iter().any(|identity| !identity.verified()) {
            // 复核范围内有出生时间不可读的成员：不得宣称收敛（也无法区分 PID 复用）。
            return SnapshotVerdict::Unavailable(SNAPSHOT_IDENTITY_UNVERIFIED.to_owned());
        }
        snapshot.check(scope).into_verdict()
    }
}

/// 守护进程兜底 Job 的开关：`SOXU_TREE_DAEMON_JOB=off|0|false` 时关闭。
pub const TREE_DAEMON_JOB_ENV: &str = "SOXU_TREE_DAEMON_JOB";

/// 兜底 Job 不可用的稳定原因：开关关闭（只降级，不阻断启动）。
pub const DAEMON_JOB_DISABLED: &str = "job_disabled";
/// 兜底 Job 不可用的稳定原因：匿名 Job 创建失败。
pub const DAEMON_JOB_CREATE_FAILED: &str = "job_create_failed";
/// 兜底 Job 不可用的稳定原因：指派当前进程被拒（嵌套层级、权限或目标 Job 的 UI 限制）。
pub const DAEMON_JOB_ASSIGN_DENIED: &str = "assign_denied";

/// 当前平台是否存在内核级兜底容器（只有 Windows 有 Job Object）。
///
/// 该事实只说明**容器机制是否存在**，不说明任何后代已经收敛。
#[must_use]
pub const fn daemon_job_supported() -> bool {
    cfg!(windows)
}

/// 兜底 Job 开关取值判定（与进程环境解耦，便于三平台回归）。
///
/// 默认打开；只有 `off` / `0` / `false`（大小写与首尾空白不敏感）才关闭。
#[must_use]
pub fn daemon_job_enabled_value(value: Option<&str>) -> bool {
    !value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "off" | "0" | "false"
        )
    })
}

/// 按进程环境读取兜底 Job 开关。
#[cfg(windows)]
#[must_use]
pub fn daemon_job_enabled() -> bool {
    daemon_job_enabled_value(std::env::var(TREE_DAEMON_JOB_ENV).ok().as_deref())
}

/// 终止机制开关是否打开（默认打开，只有 `off`/`0`/`false` 关闭）。
#[cfg(windows)]
#[must_use]
pub fn tree_job_enabled() -> bool {
    tree_job_enabled_value(std::env::var(TREE_JOB_ENV).ok().as_deref())
}

/// 开关取值判定（与进程环境解耦，便于回归）。
#[cfg(windows)]
#[must_use]
pub fn tree_job_enabled_value(value: Option<&str>) -> bool {
    !value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "off" | "0" | "false"
        )
    })
}

/// 每会话 / 每 run 的匿名 Windows Job Object（`KILL_ON_JOB_CLOSE`）。
///
/// 句柄随本对象释放而关闭：设了 `KILL_ON_JOB_CLOSE` 后，关闭最后一个句柄会由内核终止
/// 全部成员（`docs/dev/process-tree-convergence-plan.md` §8.1）。
#[cfg(windows)]
#[derive(Debug)]
pub struct ProcessJob {
    job: win32job::Job,
}

/// Job 创建结论：绝不把「被开关关闭」或「创建失败」伪装成可用容器。
#[cfg(windows)]
#[derive(Debug)]
pub enum ProcessJobState {
    /// 容器已创建，可指派与查询。
    Ready(ProcessJob),
    /// `SOXU_TREE_JOB` 关闭：走旧 `taskkill` 路径，只报告 E0。
    Disabled,
    /// 创建失败：降级 `taskkill`，并如实记录稳定原因。
    Failed,
}

#[cfg(windows)]
impl ProcessJobState {
    /// 降级原因记号（`job_disabled` / `job_create_failed`）；可用容器为 `None`。
    #[must_use]
    pub fn degraded_reason(&self) -> Option<&'static str> {
        match self {
            Self::Ready(_) => None,
            Self::Disabled => Some("job_disabled"),
            Self::Failed => Some("job_create_failed"),
        }
    }

    /// 取出可用容器。
    #[must_use]
    pub fn into_job(self) -> Option<ProcessJob> {
        match self {
            Self::Ready(job) => Some(job),
            Self::Disabled | Self::Failed => None,
        }
    }
}

#[cfg(windows)]
impl ProcessJob {
    /// 按 `SOXU_TREE_JOB` 开关创建带 `KILL_ON_JOB_CLOSE` 的匿名 Job。
    #[must_use]
    pub fn create() -> ProcessJobState {
        Self::create_with(tree_job_enabled())
    }

    /// 以显式开关创建（回归用）。
    #[must_use]
    pub fn create_with(enabled: bool) -> ProcessJobState {
        if !enabled {
            return ProcessJobState::Disabled;
        }
        let mut limits = win32job::ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        match win32job::Job::create_with_limit_info(&limits) {
            Ok(job) => ProcessJobState::Ready(Self { job }),
            Err(_) => ProcessJobState::Failed,
        }
    }

    /// 把进程句柄指派进容器；返回是否成功（失败不得向上说谎）。
    #[must_use]
    pub fn assign(&self, process_handle: isize) -> bool {
        self.job.assign_process(process_handle).is_ok()
    }

    /// 内核活动成员计数；查询失败返回 `None`。
    #[must_use]
    pub fn active_processes(&self) -> Option<u32> {
        self.job
            .query_basic_and_io_accounting_info()
            .ok()
            .map(|info| info.active_processes)
    }

    /// 成员 PID 列表；命中 `win32job` 的 1024 固定容量时标记截断。
    ///
    /// 列表只作诊断与残留报告，绝不作为唯一判据（§8.4）。
    #[must_use]
    pub fn members(&self) -> Option<JobMembers> {
        let pids = self.job.query_process_id_list().ok()?;
        let truncated = pids.len() >= JOB_MEMBER_LIST_LIMIT;
        Some(JobMembers {
            pids: pids
                .iter()
                .filter_map(|pid| u32::try_from(*pid).ok())
                .collect(),
            truncated,
        })
    }
}

/// 守护进程自身的兜底匿名 Job（`KILL_ON_JOB_CLOSE`）。
///
/// 与每会话 / 每 run 的 Job 是**不同的容器**：本类型只承载「守护进程整体被强杀或退出」
/// 这一种语义，绝不用于单会话终止（`docs/dev/process-tree-convergence-plan.md` §8.1）。
///
/// 证明边界（不得越过）：
///
/// - 句柄**不可继承**：`win32job` 以空安全属性调用 `CreateJobObjectW`，子进程不会继承；
///   否则守护进程死亡后句柄仍在，`KILL_ON_JOB_CLOSE` 不会触发。
/// - 句柄必须在守护进程整个生命周期内保活（调用方持有本对象即可），进程退出或被强杀时
///   由内核关闭句柄并终止成员。
/// - 「Job 创建成功 + 指派成功」只证明容器存在且本进程在容器内，**不证明**任何后代已经
///   收敛；后代是否收敛必须另有成员级证据。
#[cfg(windows)]
#[derive(Debug)]
pub struct DaemonJob {
    job: win32job::Job,
}

/// 兜底 Job 的装配结论：绝不把「被开关关闭」或「指派被拒」伪装成可用容器。
#[cfg(windows)]
#[derive(Debug)]
pub enum DaemonJobState {
    /// 容器已创建，且当前进程已指派进去。
    Ready(DaemonJob),
    /// `SOXU_TREE_DAEMON_JOB` 关闭：不建立兜底容器，只记录稳定原因。
    Disabled,
    /// 匿名 Job 创建失败：降级继续运行。
    CreateFailed,
    /// 指派当前进程被拒：降级继续运行（嵌套层级或权限不满足）。
    AssignDenied,
}

#[cfg(windows)]
impl DaemonJobState {
    /// 降级原因记号（`job_disabled` / `job_create_failed` / `assign_denied`）；可用容器为 `None`。
    #[must_use]
    pub fn degraded_reason(&self) -> Option<&'static str> {
        match self {
            Self::Ready(_) => None,
            Self::Disabled => Some(DAEMON_JOB_DISABLED),
            Self::CreateFailed => Some(DAEMON_JOB_CREATE_FAILED),
            Self::AssignDenied => Some(DAEMON_JOB_ASSIGN_DENIED),
        }
    }

    /// 取出可用容器（`Disabled` / `CreateFailed` / `AssignDenied` 均为 `None`）。
    #[must_use]
    pub fn into_job(self) -> Option<DaemonJob> {
        match self {
            Self::Ready(job) => Some(job),
            Self::Disabled | Self::CreateFailed | Self::AssignDenied => None,
        }
    }
}

#[cfg(windows)]
impl DaemonJob {
    /// 按 `SOXU_TREE_DAEMON_JOB` 开关创建匿名 Job 并指派当前进程。
    #[must_use]
    pub fn attach_current_process() -> DaemonJobState {
        Self::attach_with(daemon_job_enabled())
    }

    /// 以显式开关装配（回归用）。创建与指派分两步判定，失败原因不合并、不上推为致命错误。
    #[must_use]
    pub fn attach_with(enabled: bool) -> DaemonJobState {
        if !enabled {
            return DaemonJobState::Disabled;
        }
        let mut limits = win32job::ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        let Ok(job) = win32job::Job::create_with_limit_info(&limits) else {
            return DaemonJobState::CreateFailed;
        };
        let job = Self { job };
        if job.assign_current_process() {
            DaemonJobState::Ready(job)
        } else {
            // 容器随 `job` 一起丢弃：不留半装配的容器，也不改变守护进程的可运行性。
            DaemonJobState::AssignDenied
        }
    }

    /// 把**当前进程**指派进容器。
    ///
    /// 复用 `win32job` 的安全封装（`AssignProcessToJobObject` + `GetCurrentProcess`），
    /// 本项目 `unsafe_code = "forbid"` 因此不自行调用系统 API。
    #[must_use]
    pub fn assign_current_process(&self) -> bool {
        self.job.assign_current_process().is_ok()
    }

    /// 容器内的内核活动成员计数；查询失败返回 `None`。
    ///
    /// 只作诊断：该值非零不代表后代未收敛，为零也不单独构成成员级收敛证据。
    #[must_use]
    pub fn active_processes(&self) -> Option<u32> {
        self.job
            .query_basic_and_io_accounting_info()
            .ok()
            .map(|info| info.active_processes)
    }
}

/// `win32job::query_process_id_list` 的固定容量上限。
#[cfg(windows)]
pub const JOB_MEMBER_LIST_LIMIT: usize = 1024;

/// Job 成员列表快照（诊断与残留报告）。
#[cfg(windows)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobMembers {
    /// 成员 PID。
    pub pids: Vec<u32>,
    /// 是否命中固定容量上限（超限时列表不完整）。
    pub truncated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_identity_requires_start_time_to_be_verified() {
        assert!(ProcessIdentity::new(42, 7).verified());
        assert!(!ProcessIdentity::new(42, 0).verified());
    }

    #[test]
    fn process_snapshot_rejects_stale_parent_pid_attribution() {
        // 真实事故（#237）：长命系统进程 `AMDRSServ.exe` 的真实父进程早已退出，其
        // 陈旧 `ppid` 恰好等于当轮 shell 的 PID，被误当成 shell 的后代：既让 E3 永远
        // 无法成立，也会让「容器外后代」分支误杀无关系统进程。
        let snapshot = ProcessSnapshot::from_records([
            // root：刚刚创建（start_time 较大）
            (21500, 2_000_000, Some(4)),
            // 陈旧 ppid 命中的长命无关进程：出生时间远早于 root
            (20784, 1_000_000, Some(21500)),
            // 真实子进程：出生时间晚于 root
            (21501, 2_000_001, Some(21500)),
            // 父进程已不在快照里的孤儿：ppid 指向 root 但父链断不开也不可信
            (21502, 2_000_002, Some(21500)),
        ]);
        let descendants = snapshot.descendants(21500);
        assert_eq!(
            descendants,
            vec![
                ProcessIdentity::new(21501, 2_000_001),
                ProcessIdentity::new(21502, 2_000_002),
            ],
            "早于父进程创建的进程（陈旧 ppid）不得被当成后代"
        );

        // 父进程不在快照里时，该子进程的 ppid 不可信，不得归给 root。
        let orphan = ProcessSnapshot::from_records([
            (21500, 2_000_000, None),
            (21503, 2_000_003, Some(999)),
        ]);
        assert!(orphan.descendants(21500).is_empty());

        // 父链完整且时间单调时仍然能逐层下探。
        let chain = ProcessSnapshot::from_records([
            (10, 100, None),
            (11, 101, Some(10)),
            (12, 102, Some(11)),
        ]);
        assert_eq!(chain.descendants(10).len(), 2);
    }

    #[test]
    fn process_snapshot_walks_parent_chain_and_excludes_root() {
        let snapshot = ProcessSnapshot::from_records([
            (10, 100, None),
            (11, 101, Some(10)),
            (12, 102, Some(11)),
            (13, 103, Some(12)),
            (20, 200, None),
            (21, 201, Some(20)),
        ]);
        let descendants = snapshot.descendants(10);
        assert_eq!(
            descendants,
            vec![
                ProcessIdentity::new(11, 101),
                ProcessIdentity::new(12, 102),
                ProcessIdentity::new(13, 103),
            ]
        );
        // 兄弟树不属于该 root 的后代。
        assert_eq!(
            snapshot.descendants(20),
            vec![ProcessIdentity::new(21, 201)]
        );
        assert!(snapshot.descendants(999).is_empty());
        assert_eq!(snapshot.len(), 6);
        assert!(!snapshot.is_empty());
    }

    #[test]
    fn process_snapshot_does_not_treat_reused_pid_as_residual() {
        let known = vec![ProcessIdentity::new(4242, 100)];
        // 同 PID、不同出生时间 → PID 已复用，不得报成残留。
        let reused = ProcessSnapshot::from_records([(4242, 900, None)]);
        let check = reused.check(&known);
        assert!(check.alive.is_empty());
        assert!(check.unverified.is_empty());
        assert_eq!(check.into_verdict(), SnapshotVerdict::AllGone);

        // 身份完全匹配 → 残留证据。
        let same = ProcessSnapshot::from_records([(4242, 100, None)]);
        assert_eq!(
            same.check(&known).into_verdict(),
            SnapshotVerdict::Residual(vec![4242])
        );

        // 出生时间取不到 → 只能给未核实，不给残留也不给「已消失」。
        let unknown = ProcessSnapshot::from_records([(4242, 0, None)]);
        let check = unknown.check(&known);
        assert!(check.alive.is_empty());
        assert_eq!(check.unverified, vec![4242]);
        assert_eq!(
            check.into_verdict(),
            SnapshotVerdict::Unavailable(SNAPSHOT_IDENTITY_UNVERIFIED.to_owned())
        );

        // 进程已不在表中 → 已不可观测。
        let gone = ProcessSnapshot::from_records([(7, 1, None)]);
        assert_eq!(gone.check(&known).into_verdict(), SnapshotVerdict::AllGone);
    }

    #[test]
    fn process_witness_separates_outside_job_descendants() {
        let snapshot = ProcessSnapshot::from_records([
            (10, 100, None),
            (11, 101, Some(10)),
            (12, 102, Some(11)),
        ]);
        // 11 在 Job 内，12 是建时竞态漏在 Job 外的后代。
        let witness = SnapshotWitness::from_snapshot(&snapshot, 10, Some(&[10, 11]));
        assert_eq!(
            witness.outside_job(),
            vec![ProcessIdentity::new(12, 102)],
            "不在 Job 内的后代必须被单列"
        );
        assert_eq!(witness.recorded().len(), 2);
        assert!(witness.is_available());

        // 成员列表不可得：不猜测谁在容器外（不额外终止任何进程）。
        let witness = SnapshotWitness::from_snapshot(&snapshot, 10, None);
        assert!(witness.outside_job().is_empty());

        // 成员列表只有 root 时，两个后代都算「不在 Job 内」（建时竞态）。
        let witness = SnapshotWitness::from_snapshot(&snapshot, 10, Some(&[10]));
        assert_eq!(witness.recorded().len(), 2);
        assert_eq!(witness.outside_job().len(), 2);
    }

    #[test]
    fn process_witness_verifies_only_out_of_container_descendants() {
        let before = ProcessSnapshot::from_records([
            (10, 100, None),
            (11, 101, Some(10)),
            (12, 102, Some(11)),
        ]);
        // 11 在容器内（由内核计数负责）；12 是建时竞态逃在容器外的后代。
        let witness = SnapshotWitness::from_snapshot(&before, 10, Some(&[10, 11]));
        assert_eq!(witness.verified_scope(), witness.outside_job());
        assert_eq!(witness.verified_scope().len(), 1);

        // 容器内成员「同秒 PID 复用」不得被算成残留（它在复核范围之外）。
        let reused = ProcessSnapshot::from_records([(10, 100, None), (11, 101, None)]);
        assert_eq!(witness.verify_with(&reused), SnapshotVerdict::AllGone);

        // 容器外后代仍可观测 → 必须报残留。
        let alive = ProcessSnapshot::from_records([(10, 100, None), (12, 102, None)]);
        assert_eq!(
            witness.verify_with(&alive),
            SnapshotVerdict::Residual(vec![12])
        );

        // 容器外后代已不可观测 → 双判据成立。
        let gone = ProcessSnapshot::from_records([(10, 100, None), (11, 101, None)]);
        assert_eq!(witness.verify_with(&gone), SnapshotVerdict::AllGone);
    }

    #[test]
    fn process_witness_without_member_list_verifies_every_recorded_descendant() {
        let before = ProcessSnapshot::from_records([
            (10, 100, None),
            (11, 101, Some(10)),
            (12, 102, Some(11)),
        ]);
        // 成员列表不可得：无法分类，保守核对全量后代。
        let witness = SnapshotWitness::from_snapshot(&before, 10, None);
        assert_eq!(witness.verified_scope(), witness.recorded());
        let alive = ProcessSnapshot::from_records([(10, 100, None), (11, 101, None)]);
        assert_eq!(
            witness.verify_with(&alive),
            SnapshotVerdict::Residual(vec![11])
        );
    }

    #[test]
    fn process_witness_without_snapshot_must_stay_unverified() {
        let witness = SnapshotWitness::unavailable();
        assert!(!witness.is_available());
        assert_eq!(
            witness.verify(),
            SnapshotVerdict::Unavailable(SNAPSHOT_UNAVAILABLE.to_owned())
        );
    }

    #[test]
    fn process_witness_terminable_scope_excludes_unverified_identities() {
        // 真实风险：陈旧 `ppid` 命中的长命无关进程若出生时间又读不到，对它下发
        // `taskkill` 可能误杀受保护/系统进程。只有身份已核实的成员才可被直接终止。
        // 出生时间不可读的来源之一：root 自身读不到（start_time == 0），其子项因此也可能为 0。
        let before =
            ProcessSnapshot::from_records([(10, 0, None), (12, 101, Some(10)), (13, 0, Some(10))]);
        let witness = SnapshotWitness::from_snapshot(&before, 10, Some(&[10]));
        assert_eq!(witness.outside_job().len(), 2);
        assert_eq!(
            witness.terminable_outside_job().collect::<Vec<_>>(),
            vec![ProcessIdentity::new(12, 101)],
            "未核实的容器外成员不得进入可终止集合"
        );
        // 未核实成员仍留在诊断与复核范围里。
        assert_eq!(witness.verified_scope().len(), 2);
    }

    #[test]
    fn process_witness_unverified_outside_identity_forces_unavailable() {
        let mixed =
            ProcessSnapshot::from_records([(10, 0, None), (12, 101, Some(10)), (13, 0, Some(10))]);
        let witness = SnapshotWitness::from_snapshot(&mixed, 10, Some(&[10]));
        // 即使复核快照里那两个 PID 都已消失，只要范围里有不可核实的身份，
        // 就不得产出 E3。
        let gone = ProcessSnapshot::from_records([(10, 0, None)]);
        assert_eq!(
            witness.verify_with(&gone),
            SnapshotVerdict::Unavailable(SNAPSHOT_IDENTITY_UNVERIFIED.to_owned())
        );
    }

    #[test]
    fn process_witness_skips_second_capture_when_nothing_to_verify() {
        // 没有后代时不得再抓一次全表快照：非 Windows 上 `capture` 只会失败，
        // 因此这里必须得到 AllGone 才能证明第二个快照确实被跳过。
        let before = ProcessSnapshot::from_records([(10, 100, None)]);
        let witness = SnapshotWitness::from_snapshot(&before, 10, Some(&[10]));
        assert!(witness.recorded().is_empty());
        assert_eq!(witness.verify(), SnapshotVerdict::AllGone);
    }

    #[test]
    fn process_witness_marks_unobservable_identity_as_unavailable() {
        let before = ProcessSnapshot::from_records([(10, 100, None), (12, 101, Some(10))]);
        let witness = SnapshotWitness::from_snapshot(&before, 10, Some(&[10]));
        // 复核时同 PID 仍在表中但出生时间读不到：只能报未核实，既不是残留也不是已消失。
        let ambiguous = ProcessSnapshot::from_records([(10, 100, None), (12, 0, None)]);
        assert_eq!(
            witness.verify_with(&ambiguous),
            SnapshotVerdict::Unavailable(SNAPSHOT_IDENTITY_UNVERIFIED.to_owned())
        );
        // 身份可读时才可能得出确定结论。
        let reused = ProcessSnapshot::from_records([(10, 100, None), (12, 777, None)]);
        assert_eq!(witness.verify_with(&reused), SnapshotVerdict::AllGone);
        let alive = ProcessSnapshot::from_records([(10, 100, None), (12, 101, None)]);
        assert_eq!(
            witness.verify_with(&alive),
            SnapshotVerdict::Residual(vec![12])
        );
    }

    #[test]
    fn process_snapshot_reason_tokens_are_stable() {
        assert_eq!(
            SnapshotUnavailable::Unreadable.as_str(),
            "snapshot_unavailable"
        );
        assert_eq!(
            SnapshotUnavailable::Unsupported.as_str(),
            "snapshot_unsupported"
        );
        for token in [
            SNAPSHOT_UNAVAILABLE,
            SNAPSHOT_RESIDUAL,
            SNAPSHOT_IDENTITY_UNVERIFIED,
            SNAPSHOT_OUTSIDE_JOB,
        ] {
            assert!(!token.is_empty());
        }
    }

    #[cfg(windows)]
    #[test]
    fn process_tree_job_switch_only_recognizes_disable_values() {
        assert!(tree_job_enabled_value(None));
        assert!(tree_job_enabled_value(Some("on")));
        assert!(tree_job_enabled_value(Some("1")));
        for value in ["off", "OFF", " off ", "0", "false", "FaLsE"] {
            assert!(!tree_job_enabled_value(Some(value)), "{value} 必须关闭 Job");
        }
        let disabled = ProcessJob::create_with(false);
        assert_eq!(disabled.degraded_reason(), Some("job_disabled"));
        assert!(disabled.into_job().is_none());
    }

    #[test]
    fn daemon_job_switch_only_recognizes_disable_values() {
        assert!(daemon_job_enabled_value(None));
        assert!(daemon_job_enabled_value(Some("on")));
        assert!(daemon_job_enabled_value(Some("true")));
        for value in ["off", "OFF", " off ", "0", "false", "FaLsE"] {
            assert!(
                !daemon_job_enabled_value(Some(value)),
                "{value} 必须关闭兜底 Job"
            );
        }
        // 开关关闭时不得创建任何容器，且降级原因固定。
        #[cfg(windows)]
        {
            let state = DaemonJob::attach_with(false);
            assert_eq!(state.degraded_reason(), Some(DAEMON_JOB_DISABLED));
            assert!(state.into_job().is_none());
        }
        assert_eq!(DAEMON_JOB_CREATE_FAILED, "job_create_failed");
        assert_eq!(DAEMON_JOB_ASSIGN_DENIED, "assign_denied");
    }

    #[test]
    fn daemon_job_platform_support_is_windows_only() {
        // 非 Windows 平台没有内核级兜底容器：不得把「无容器」说成「成员已收敛」。
        assert_eq!(daemon_job_supported(), cfg!(windows));
        assert_eq!(TREE_DAEMON_JOB_ENV, "SOXU_TREE_DAEMON_JOB");
    }

    #[cfg(windows)]
    #[test]
    fn daemon_job_attaches_current_process_and_keeps_container_alive() {
        match DaemonJob::attach_with(true) {
            DaemonJobState::Ready(job) => {
                // 容器的成员至少包含当前进程；该计数只是诊断，不是收敛证据。
                let count = job.active_processes();
                assert!(
                    count.is_none_or(|count| count >= 1),
                    "当前进程必须已在容器内：{count:?}"
                );
                // 本测试把**自己和**测试进程指派进了容器：直接 `drop` 会关掉最后一个
                // 句柄，由 `KILL_ON_JOB_CLOSE` 立刻终止测试进程自身。这里刻意泄漏句柄，
                // 让它随测试进程退出而由内核关闭（与守护进程的实际生命周期一致）。
                std::mem::forget(job);
            }
            DaemonJobState::AssignDenied => {
                // 嵌套层级或权限受限的宿主（例如已被某不允许嵌套的 Job 框住）只能如实
                // 降级；这不是失败，而是本测试不声称该环境具备兜底 Job。
                eprintln!("当前宿主拒绝指派兜底 Job，按设计降级至无容器");
            }
            other => panic!("不得出现开关关闭或创建失败的结论：{other:?}"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn process_job_assigns_and_counts_real_process() {
        use std::os::windows::io::AsRawHandle;
        use std::process::{Command, Stdio};

        let state = ProcessJob::create_with(true);
        let shortage = state.degraded_reason();
        let Some(job) = state.into_job() else {
            panic!("Job 必须可创建：{shortage:?}");
        };
        // 空容器：计数为 0、成员列表为空。
        assert_eq!(job.active_processes(), Some(0));
        assert_eq!(job.members().map(|members| members.pids), Some(Vec::new()));

        let mut child = Command::new("cmd.exe")
            .args(["/c", "ping -n 300 127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("派生受控子进程");
        let pid = child.id();
        assert!(job.assign(child.as_raw_handle() as isize), "指派必须成功");
        assert_eq!(job.active_processes(), Some(1), "指派后计数必须反映成员");
        let members = job.members().expect("成员列表可查询");
        assert!(members.pids.contains(&pid), "成员列表必须包含受控子进程");
        assert!(!members.truncated);

        // 关闭最后一个句柄即由内核终止成员（KILL_ON_JOB_CLOSE）。
        drop(job);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if child.try_wait().ok().flatten().is_some() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "关闭 Job 句柄后成员必须被内核终止"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
