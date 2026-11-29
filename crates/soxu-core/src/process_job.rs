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
//! 平台边界：`win32job` 只挂在 `[target.'cfg(windows)'.dependencies]` 下，Linux/macOS
//! 目标不编译 Job 分支。`sysinfo` 在 Windows 与 Unix 都启用：Windows 提供父链快照，Unix
//! 提供 `(pid, start_time, parent, session_id, state)`；进程组 id（`pgrp`）在 Linux 上直接
//! 读 `/proc/<pid>/stat`——**`sysinfo` 的 `group_id()` 是用户主组 GID，不是进程组 id**，
//! 用它判定组成员会误判，故不做此用途。身份比对、成员筛选等纯逻辑仍跨平台可测。
//!
//! P3（#265）在快照之上新增 Unix 会话/进程组成员枚举（[`ProcessSnapshot::session_members`]）：
//! 成员 = `session_id == root_pid || group_id == root_pid`（排除 root 自身），`Z` 状态视为已终止，
//! `D` 状态单列为不可中断。快照仍只承载观测事实，不发任何信号。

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
/// 复核时仍有成员处于 `D`（不可中断睡眠）状态的稳定原因记号。
pub const SNAPSHOT_UNINTERRUPTIBLE: &str = "uninterruptible";
/// 进程表不可读（Unix）：此时**不得发送任何信号**，只如实报未核实。
pub const PROCESS_TABLE_UNREADABLE: &str = "process_table_unreadable";
/// root 不是进程组组长（Unix 降级路径的稳定原因记号）。
pub const NOT_GROUP_LEADER: &str = "not_group_leader";
/// 复核只观测到僵尸成员的稳定原因记号（僵尸已终止，仅等待父进程回收）。
pub const ZOMBIE_ONLY: &str = "zombie_only";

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

/// Unix 快照的输入记录：`(pid, start_time, parent, session, group, state)`。
///
/// 单独命名以避开超长元组类型，并让三平台回归夹具读得懂。
pub type UnixSnapshotRecord = (
    u32,
    u64,
    Option<u32>,
    Option<u32>,
    Option<u32>,
    Option<SnapshotState>,
);

/// 进程在快照中的状态（Unix 口径；Windows 快照恒为 `None`）。
///
/// 只区分与本议题判据相关的两种特殊状态：`Z` 已终止、`D` 不可中断。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotState {
    /// `Z`：已终止，仅等待父进程 `wait`。**不计入存活**。
    Zombie,
    /// `D`：不可中断睡眠，`SIGKILL` 不会立即生效。
    Uninterruptible,
    /// 其余可运行 / 可中断状态。
    Runnable,
}

/// 快照复核结论：身份核实后仍可观测的成员，与身份无法核对的成员分开。
///
/// 两者语义不同：「仍可观测」是残留证据；「无法核对」只能得出未核实，不能算残留，
/// 也不能算消失。僵尸成员（`Z`）已终止，单列在 [`Self::zombies`]，既不进残留也不进未核实。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotCheck {
    /// 身份完全匹配、仍在进程表中可观测的 PID。
    pub alive: Vec<u32>,
    /// PID 仍在进程表中但身份无法核对的 PID（`start_time` 缺失）。
    pub unverified: Vec<u32>,
    /// 身份匹配但状态为 `Z` 的 PID（已终止，仅等待父进程回收）。
    pub zombies: Vec<u32>,
    /// 身份匹配且状态为 `D` 的 PID（不可中断睡眠，`SIGKILL` 不立即生效）。
    /// 这些 PID 同时计入 [`Self::alive`]：它们确实还活着。
    pub uninterruptible: Vec<u32>,
}

impl SnapshotCheck {
    /// 既无残留也无需核对的空结论。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.alive.is_empty() && self.unverified.is_empty() && self.zombies.is_empty()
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
    /// Unix：会话 id（`getsid`）；Windows 或不可读时为 `None`。
    session: Option<u32>,
    /// Unix/Linux：进程组 id（`/proc/<pid>/stat` 字段 5）；不可读时为 `None`。
    group: Option<u32>,
    /// Unix：进程状态；Windows 为 `None`。
    state: Option<SnapshotState>,
}

impl ProcessSnapshot {
    /// 按 `(pid, start_time, parent_pid)` 记录构造快照（Windows 父链回归用）。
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
                session: None,
                group: None,
                state: None,
            })
            .collect();
        entries.sort_by_key(|entry| entry.identity);
        Self { entries }
    }

    /// 按 Unix 观测记录 `(pid, start_time, parent, session, group, state)` 构造快照。
    ///
    /// 纯逻辑，三平台可测：Unix 会话/组成员筛选与僵尸、`D` 状态判据都由它驱动，
    /// 不依赖本机真实 `/proc`。
    #[must_use]
    pub fn from_unix_records<I>(records: I) -> Self
    where
        I: IntoIterator<Item = UnixSnapshotRecord>,
    {
        let mut entries: Vec<SnapshotEntry> = records
            .into_iter()
            .map(
                |(pid, start_time, parent, session, group, state)| SnapshotEntry {
                    identity: ProcessIdentity::new(pid, start_time),
                    parent,
                    session,
                    group,
                    state,
                },
            )
            .collect();
        entries.sort_by_key(|entry| entry.identity);
        Self { entries }
    }

    /// 抓一次进程表快照。
    ///
    /// Windows：`sysinfo` 全表快照，供 Job 双判据的父链复核使用。
    /// Unix：`sysinfo` 全表快照 + Linux `/proc/<pid>/stat` 的进程组 id，供会话/组成员枚举使用。
    /// 其余平台返回 [`SnapshotUnavailable::Unsupported`]。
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
            if records.is_empty() {
                // 本机至少包含当前进程：空表只可能是读取失败，不得当作「没有成员」。
                return Err(SnapshotUnavailable::Unreadable);
            }
            Ok(Self::from_records(records))
        }
        #[cfg(unix)]
        {
            Self::capture_unix()
        }
        #[cfg(not(any(windows, unix)))]
        {
            Err(SnapshotUnavailable::Unsupported)
        }
    }

    /// Unix 快照：会话 id 来自 `getsid`，进程组 id 在 Linux 上读 `/proc/<pid>/stat`。
    #[cfg(unix)]
    fn capture_unix() -> Result<Self, SnapshotUnavailable> {
        let mut system = sysinfo::System::new().map_err(|_| SnapshotUnavailable::Unreadable)?;
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            sysinfo::ProcessRefreshKind::nothing(),
        );
        let group_ids = process_group_ids(system.processes().keys().map(|pid| pid.as_u32()));
        let mut entries = Vec::with_capacity(system.processes().len());
        for (pid, process) in system.processes() {
            let pid = pid.as_u32();
            entries.push(SnapshotEntry {
                identity: ProcessIdentity::new(pid, process.start_time()),
                parent: process.parent().map(sysinfo::Pid::as_u32),
                session: process.session_id().map(sysinfo::Pid::as_u32),
                group: group_ids.get(&pid).copied(),
                state: Some(process_state(process.status())),
            });
        }
        if entries.is_empty() {
            // 本机至少包含当前进程：空表只可能是读取失败（例如 /proc 不可见）。
            return Err(SnapshotUnavailable::Unreadable);
        }
        entries.sort_by_key(|entry| entry.identity);
        Ok(Self { entries })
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
    /// - 身份完全匹配且状态不是 `Z` → [`SnapshotCheck::alive`]（`D` 同时进
    ///   [`SnapshotCheck::uninterruptible`]）；
    /// - 身份完全匹配但状态为 `Z` → [`SnapshotCheck::zombies`]：已终止，不计存活；
    /// - 同 PID 但出生时间不同 → PID 已被复用，**不算**残留；
    /// - 同 PID 但任一方出生时间缺失 → [`SnapshotCheck::unverified`]；
    /// - PID 不在进程表中 → 已不可观测。
    #[must_use]
    pub fn check(&self, known: &[ProcessIdentity]) -> SnapshotCheck {
        let by_pid: BTreeMap<u32, &SnapshotEntry> = self
            .entries
            .iter()
            .map(|entry| (entry.identity.pid, entry))
            .collect();
        let mut check = SnapshotCheck::default();
        for identity in known {
            let Some(observed) = by_pid.get(&identity.pid) else {
                continue;
            };
            let observed = observed.identity;
            if !identity.verified() || observed.start_time == 0 {
                // 任一方出生时间缺失：无法区分「同一进程」与「复用了同 PID」。
                check.unverified.push(identity.pid);
            } else if observed.start_time == identity.start_time {
                match by_pid.get(&identity.pid).and_then(|entry| entry.state) {
                    Some(SnapshotState::Zombie) => check.zombies.push(identity.pid),
                    Some(SnapshotState::Uninterruptible) => {
                        check.alive.push(identity.pid);
                        check.uninterruptible.push(identity.pid);
                    }
                    Some(SnapshotState::Runnable) | None => check.alive.push(identity.pid),
                }
            }
            // 出生时间不同 → PID 已复用，不算残留。
        }
        for list in [
            &mut check.alive,
            &mut check.unverified,
            &mut check.zombies,
            &mut check.uninterruptible,
        ] {
            list.sort_unstable();
            list.dedup();
        }
        check
    }

    /// 枚举 `root_pid` 的会话/进程组成员（Unix 判据，纯逻辑）。
    ///
    /// 成员判据：`session_id == root_pid`（setsid 会话）**或** `group_id == root_pid`
    /// （进程组）。两个字段都不可用的平台只能给出空集合——**绝不猜归属**。
    ///
    /// 僵尸成员（`Z`）已终止，单列在 [`SessionMembers::zombies`]，既不参与终止也不参与复核。
    #[must_use]
    pub fn session_members(&self, root_pid: u32) -> SessionMembers {
        let mut observed = SessionMembers::default();
        if let Some(root) = self
            .entries
            .iter()
            .find(|entry| entry.identity.pid == root_pid)
        {
            observed.group_id = root.group;
            observed.session_id = root.session;
            observed.group_leader = root.group == Some(root_pid);
            observed.session_leader = root.session == Some(root_pid);
            if root.group.is_none() && observed.session_leader {
                // 读不到 pgid 的平台（macOS）：会话组长必然也是组长（`setsid` 语义
                // 使 `sid == pgid == pid`），该推断是充分的，不是猜测。
                observed.group_leader = true;
            }
            if root.state == Some(SnapshotState::Zombie) {
                observed.root_zombie = true;
            } else {
                observed.root = Some(root.identity);
            }
        }
        for entry in &self.entries {
            if entry.identity.pid == root_pid {
                continue;
            }
            if entry.session != Some(root_pid) && entry.group != Some(root_pid) {
                continue;
            }
            match entry.state {
                Some(SnapshotState::Zombie) => observed.zombies.push(entry.identity.pid),
                _ => observed.members.push(entry.identity),
            }
        }
        observed.members.sort_unstable();
        observed.zombies.sort_unstable();
        observed.zombies.dedup();
        observed
    }
}

/// 一次会话/进程组成员枚举的观测结果（纯事实，不含任何终止动作）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionMembers {
    /// root 自身（在表中且不是僵尸时为 `Some`）。
    pub root: Option<ProcessIdentity>,
    /// root 是否已是僵尸（已终止，等待回收）。
    pub root_zombie: bool,
    /// 会话或进程组内、除 root 外的成员身份（已排除僵尸）。
    pub members: Vec<ProcessIdentity>,
    /// 被排除的僵尸成员 PID（已终止，不计存活）。
    pub zombies: Vec<u32>,
    /// root 是否为进程组组长（`pgid == root_pid`）。
    pub group_leader: bool,
    /// root 是否为会话组长（`sid == root_pid`）。
    pub session_leader: bool,
    /// root 的进程组 id（不可读时 `None`）。
    pub group_id: Option<u32>,
    /// root 的会话 id（不可读时 `None`）。
    pub session_id: Option<u32>,
}

impl SessionMembers {
    /// 终止前记录、终止后需要复核的身份：root + 非僵尸成员。
    #[must_use]
    pub fn recorded(&self) -> Vec<ProcessIdentity> {
        let mut recorded: Vec<ProcessIdentity> = self.members.clone();
        if let Some(root) = self.root {
            recorded.push(root);
        }
        recorded.sort_unstable();
        recorded.dedup();
        recorded
    }

    /// 本次终止需要下发的 PID（root + 非僵尸成员）。
    #[must_use]
    pub fn targets(&self) -> Vec<u32> {
        self.recorded()
            .into_iter()
            .map(|identity| identity.pid)
            .collect()
    }

    /// 枚举时已经是僵尸的成员数。
    #[must_use]
    pub fn zombie_count(&self) -> usize {
        self.zombies.len()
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
    ///
    /// 「表不可读」在 Unix 终止路径上映射为 [`PROCESS_TABLE_UNREADABLE`]：该情形下不得
    /// 发送任何信号，只报未核实。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unreadable => PROCESS_TABLE_UNREADABLE,
            Self::Unsupported => SNAPSHOT_UNSUPPORTED,
        }
    }
}

/// Linux：读 `/proc/<pid>/stat` 的进程组 id（字段 5）。
///
/// **不使用 `sysinfo::Process::group_id()`**：该值是用户主组 GID，不是进程组 id（0.40.4
/// 实测），拿它判定组成员会把同用户的无关进程误判为树成员。
#[cfg(target_os = "linux")]
fn process_group_id(pid: u32) -> Option<u32> {
    let raw = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat_pgrp(&raw)
}

#[cfg(target_os = "linux")]
fn process_group_ids(pids: impl IntoIterator<Item = u32>) -> BTreeMap<u32, u32> {
    pids.into_iter()
        .filter_map(|pid| process_group_id(pid).map(|group| (pid, group)))
        .collect()
}

/// macOS：`sysinfo` 没有公开 `pgrp`，用一条 `ps` 全表查询读取真实进程组 id。
///
/// `ps -axo pid=,pgid=` 是只读系统进程表查询，不依赖 `unsafe` 或用户主组 GID。若命令
/// 不可用、非零退出或输出格式异常，则缺失项保持 `None`，成员归属会保守降级；不猜测。
#[cfg(target_os = "macos")]
fn process_group_ids(_pids: impl IntoIterator<Item = u32>) -> BTreeMap<u32, u32> {
    let output = std::process::Command::new("/bin/ps")
        .args(["-axo", "pid=,pgid="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return BTreeMap::new();
    };
    if !output.status.success() {
        return BTreeMap::new();
    }
    parse_ps_pgid_table(&String::from_utf8_lossy(&output.stdout))
}

/// 解析 `ps -axo pid=,pgid=` 的输出为 `pid → pgid` 映射。
///
/// 纯字符串逻辑，三平台可测：macOS 分支只负责调用 `ps`，解析行为由单测钉住。
/// 字段不足、非数字或空行一律跳过（缺项即视为「读不到」，不得猜值）。
#[must_use]
pub fn parse_ps_pgid_table(raw: &str) -> BTreeMap<u32, u32> {
    raw.lines()
        .filter_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
        })
        .collect()
}

/// 无 `/proc` 且非 macOS 的平台：进程组 id 不可读，返回空表（不得伪造）。
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn process_group_ids(_pids: impl IntoIterator<Item = u32>) -> BTreeMap<u32, u32> {
    BTreeMap::new()
}

/// 从 `/proc/<pid>/stat` 原文取进程组 id（字段 5）。
///
/// `comm`（字段 2）可含空格与括号，因此以**最后一个** `)` 为界切分，避免被进程名误导。
/// 纯字符串逻辑，三平台可测。
#[must_use]
pub fn parse_proc_stat_pgrp(raw: &str) -> Option<u32> {
    let rest = &raw[raw.rfind(')')? + 1..];
    let mut fields = rest.split_ascii_whitespace();
    let _state = fields.next()?;
    let _ppid = fields.next()?;
    fields.next()?.parse::<u32>().ok()
}

/// `sysinfo` 状态映射到本议题判据需要的三值语义。
#[cfg(unix)]
fn process_state(status: sysinfo::ProcessStatus) -> SnapshotState {
    match status {
        sysinfo::ProcessStatus::Zombie => SnapshotState::Zombie,
        sysinfo::ProcessStatus::UninterruptibleDiskSleep => SnapshotState::Uninterruptible,
        _ => SnapshotState::Runnable,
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
            "process_table_unreadable"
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
            SNAPSHOT_UNINTERRUPTIBLE,
            PROCESS_TABLE_UNREADABLE,
            NOT_GROUP_LEADER,
            ZOMBIE_ONLY,
        ] {
            assert!(!token.is_empty());
        }
    }

    /// Unix 快照记录：`(pid, start_time, parent, session, group, state)`。
    fn unix_records() -> Vec<UnixSnapshotRecord> {
        vec![
            // root：setsid 会话组长，`sid == pgid == pid`。
            (
                100,
                1000,
                None,
                Some(100),
                Some(100),
                Some(SnapshotState::Runnable),
            ),
            // 同会话同组的孙进程。
            (
                101,
                1001,
                Some(100),
                Some(100),
                Some(100),
                Some(SnapshotState::Runnable),
            ),
            // 同会话但自建进程组的成员（`setpgid` 未逃出会话）。
            (
                102,
                1002,
                Some(100),
                Some(100),
                Some(101),
                Some(SnapshotState::Runnable),
            ),
            // 无关进程：同用户的普通进程，`sid`/`pgid` 都不是 root。
            (
                200,
                1200,
                None,
                Some(200),
                Some(200),
                Some(SnapshotState::Runnable),
            ),
            (
                201,
                1201,
                None,
                Some(201),
                Some(1),
                Some(SnapshotState::Runnable),
            ),
        ]
    }

    #[test]
    fn unix_session_members_select_by_session_or_group_only() {
        let snapshot = ProcessSnapshot::from_unix_records(unix_records());
        let members = snapshot.session_members(100);
        assert!(members.group_leader, "setsid 后 pgid == pid");
        assert!(members.session_leader);
        assert_eq!(members.session_id, Some(100));
        assert_eq!(members.group_id, Some(100));
        assert_eq!(
            members.members,
            vec![
                ProcessIdentity::new(101, 1001),
                ProcessIdentity::new(102, 1002),
            ],
            "只按 session/pgid 归属，不把同用户的其他进程算进来"
        );
        assert_eq!(members.recorded().len(), 3, "root 自身也参与复核");
        assert_eq!(members.targets(), vec![100, 101, 102]);
        assert!(members.zombies.is_empty());
        // 无关 root 的会话不得被牽连。
        assert!(snapshot.session_members(999).recorded().is_empty());
    }

    #[test]
    fn unix_group_leader_detection_degrades_without_pgrp() {
        // macOS 类：读不到 pgid，但 root 是会话组长 → 充分推断为组长。
        let session_leader = ProcessSnapshot::from_unix_records([(
            100,
            1000,
            None,
            Some(100),
            None,
            Some(SnapshotState::Runnable),
        )]);
        assert!(session_leader.session_members(100).group_leader);

        // 读不到 pgid 且不是会话组长（`setpgid` 建组）：只能降级。
        let unknown = ProcessSnapshot::from_unix_records([(
            100,
            1000,
            None,
            Some(7),
            None,
            Some(SnapshotState::Runnable),
        )]);
        let members = unknown.session_members(100);
        assert!(!members.group_leader);
        assert!(!members.session_leader);

        // 明确读到 pgid != pid：不是组长。
        let follower = ProcessSnapshot::from_unix_records([(
            100,
            1000,
            None,
            Some(7),
            Some(7),
            Some(SnapshotState::Runnable),
        )]);
        assert!(!follower.session_members(100).group_leader);
    }

    #[test]
    fn unix_session_members_treat_zombies_as_terminated() {
        let snapshot = ProcessSnapshot::from_unix_records([
            // root 自己已是僵尸：会话/组 id 仍可读，但不得计入待复核身份。
            (
                100,
                1000,
                None,
                Some(100),
                Some(100),
                Some(SnapshotState::Zombie),
            ),
            (
                101,
                1001,
                None,
                Some(100),
                Some(100),
                Some(SnapshotState::Zombie),
            ),
            (
                102,
                1002,
                None,
                Some(100),
                Some(100),
                Some(SnapshotState::Runnable),
            ),
        ]);
        let members = snapshot.session_members(100);
        assert!(members.root_zombie);
        assert_eq!(members.root, None, "僵尸不得计入存活身份");
        assert_eq!(members.zombies, vec![101]);
        assert_eq!(members.members, vec![ProcessIdentity::new(102, 1002)]);
        assert_eq!(members.recorded(), vec![ProcessIdentity::new(102, 1002)]);
        assert_eq!(members.zombie_count(), 1);
    }

    #[test]
    fn unix_check_splits_zombie_uninterruptible_and_reused_pid() {
        let known = vec![
            ProcessIdentity::new(101, 1001),
            ProcessIdentity::new(102, 1002),
            ProcessIdentity::new(103, 1003),
            ProcessIdentity::new(104, 1004),
        ];
        let snapshot = ProcessSnapshot::from_unix_records([
            (
                101,
                1001,
                None,
                Some(100),
                Some(100),
                Some(SnapshotState::Zombie),
            ),
            (
                102,
                1002,
                None,
                Some(100),
                Some(100),
                Some(SnapshotState::Uninterruptible),
            ),
            (
                103,
                1003,
                None,
                Some(100),
                Some(100),
                Some(SnapshotState::Runnable),
            ),
            // 同 PID、不同出生时间 → PID 已复用，不算残留。
            (
                104,
                9999,
                None,
                Some(100),
                Some(100),
                Some(SnapshotState::Runnable),
            ),
        ]);
        let check = snapshot.check(&known);
        assert_eq!(check.zombies, vec![101], "Z 已终止，不计存活");
        assert_eq!(check.alive, vec![102, 103]);
        assert_eq!(check.uninterruptible, vec![102], "D 必须单列");
        assert!(check.unverified.is_empty());
        assert!(!check.is_empty());
    }

    #[test]
    fn unix_check_with_only_zombies_counts_as_gone() {
        let known = vec![ProcessIdentity::new(101, 1001)];
        let snapshot = ProcessSnapshot::from_unix_records([(
            101,
            1001,
            None,
            Some(100),
            Some(100),
            Some(SnapshotState::Zombie),
        )]);
        let check = snapshot.check(&known);
        assert!(check.alive.is_empty());
        assert_eq!(check.zombies, vec![101]);
        assert!(!check.is_empty(), "僵尸仍需被记录");
        assert_eq!(check.into_verdict(), SnapshotVerdict::AllGone);
    }

    #[test]
    fn proc_stat_pgrp_parses_the_field_after_the_last_paren() {
        assert_eq!(
            parse_proc_stat_pgrp("4242 (bash (tmux)) S 1 4242 4242 0 -1 4194304"),
            Some(4242)
        );
        assert_eq!(parse_proc_stat_pgrp("7 (sh) R 1 55 66"), Some(55));
        assert_eq!(parse_proc_stat_pgrp("garbage"), None);
        assert_eq!(parse_proc_stat_pgrp("7 (sh) S 1"), None);
        assert_eq!(parse_proc_stat_pgrp("7 (sh) S 1 x y"), None);
    }

    #[test]
    fn ps_pgid_table_parses_macos_output_and_skips_garbage() {
        // macOS `ps -axo pid=,pgid=` 实际输出：前导空格对齐、每行两个十进制字段。
        let table = parse_ps_pgid_table("  1     1\n  12527 12527\n  12531 12527\n");
        assert_eq!(table.get(&1), Some(&1));
        assert_eq!(table.get(&12531), Some(&12527), "孙进程与 root 同组");
        assert_eq!(table.len(), 3);
        // 字段不足、非数字与空行必须跳过：缺项等于「读不到」，不得猜值。
        assert!(parse_ps_pgid_table("").is_empty());
        assert!(parse_ps_pgid_table("42\n\nnot-a-pid 7\n7 (").is_empty());
        assert_eq!(parse_ps_pgid_table("42 42").get(&42), Some(&42));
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
