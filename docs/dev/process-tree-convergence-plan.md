# Soxu 进程树硬收敛与成员级回收设计（#227）

## 1. 证据基线与方法

> 证据基线：`design/227-process-tree-convergence` = `98810f1`（`origin/main`）。Soxu 侧所有事实均在本检出实测（`rg`/`read`，行号按当前文件计）。
> 方法：**实测**（本机源码、`cargo info`、Cargo.lock、portable-pty 0.9.0 本地 registry 源码）／**参考索引**（paseo、padu 既有 AOCI 与 CodeGraph；t3code 既有 CodeGraph + 指定源码）／**官方文档**（Microsoft Learn、man-pages、Linux kernel docs、crates.io/docs.rs）三类分开标注。未实测的运行行为一律写「未实测」，不把源码推断当作运行证据。
> 环境：`mise.toml` 锁定 Rust `1.99.1`、Node `26.13.1`、pnpm `12.21.0`，`CARGO_TARGET_DIR=target/`。本文档为纯设计，无编译、无运行验证。
> AOCI 限制记录：本任务授权的 Soxu `aoci_rules` + `aoci_overview` 已执行，但 Overview 分块（285 条 / 9 块）在首块即被宿主截断，认知链按合同停止且不再重试，主控裁决本次设计豁免 Soxu AOCI 启动。因此**本文不含任何来自 Soxu AOCI 索引的语义**，Soxu 结论一律来自源码实测。参考项目索引复用情况见 §5 与 §15。

---

## 2. 里程碑总览

| 里程碑 | 目标 | 关键交付 | 验收口径（可执行） | 状态 |
| :--- | :--- | :--- | :--- | :--- |
| **M0** | 现状与缺口取证 | 本文件 | 每条缺口带 `file:line`；区分命令成功/成员枚举/内核保证 | ✅ 本次完成 |
| **M1** | 证明层（无新依赖、跨平台） | 统一 `TreeTermination` 证明类型 + 三处回收路径（PTY/脚本/驱动）收敛到同一报告；`unconfirmed` 语义显式化 | 现有行为不变（机制未换）下，报告能区分 `leader_exited` 与 `unverified`；既有 5 秒窗口与终态语义不回归 | ⚪ 待实施（P0，单独可合入） |
| **M2** | Windows 内核级收敛 | 每会话 Job Object（`win32job`）+ `KILL_ON_JOB_CLOSE` + 成员枚举/计数证明；`taskkill /T` 降级为兜底 | 派生孙进程后 close/shutdown，Job 计数证明为 0；daemon 被强杀后无残留后代；`ERROR_ACCESS_DENIED` 走降级且有 `degraded_reason` | 🟡 P2 PTY 切片（`#234`）、P2b 双判据 + 脚本域（`#237`）与 P2c 驱动域全覆盖 + daemon 兜底 Job + T8（`#240`）已实现；Unix 成员枚举（M3）仍未纳入 |
| **M3** | Unix 会话/组成员级收敛 | 于 setsid 会话（Linux `sid`/`pgid`、macOS `group_id`）枚举成员、TERM→KILL 升级、逃逸成员识别 | Linux：`setsid` 逃逸子进程被单列为残留而非谎报收敛；非组长场景不再静默降级；macOS 证明等级显式降为会话级 | 🟡 P3 第一切片（`#265`）已实现：`soxu-core` 统一成员枚举 + TERM→KILL + 身份复核，PTY/脚本/驱动三处接入，Linux 真机 E2 已实测；**未纳入**：cgroup v2（E3）、`SOXU_PTY_ID` 逃逸归因、macOS 真机验证 |
| **M4** | 观测与回归 | §11 字段落地 + §12 测试矩阵 + CI 分平台覆盖 | `proof_kind` 覆盖率指标；100 次开关无残留；PID 复用用例不误杀 | ⚪ 待实施（P1） |
| **M5** | 收口 | 本文修订、`docs/ops/PROGRESS.md`/`LESSONS.md` 更新、AOCI 维护 | 门禁 `scripts/check-all.ps1` 全绿；AOCI aligned | ⚪ 待派发（不在本任务） |

依赖顺序：**M1 证明层先落地**（不改机制、风险最低、可独立合入），Windows（M2）与 Unix（M3）可并行但分别合入，M4 依赖 M1 的类型，M5 收口在 M2/M3 合入后。

---

## 3. 当前实现与缺口

### 3.1 三条回收路径的共同形态

| 位置 | 机制 | 证据边界 | 备注 |
| :--- | :--- | :--- | :--- |
| `crates/soxu-daemon/src/pty/backend.rs:153-176` | 先 `terminate_process_tree(pid, true)`，失败才 `child.kill()` | `tree_terminated == true` 时**即使 `child.kill()` 失败也返回 `Ok`**（`backend.rs:163-166`） | PTY 会话关闭的「成功」= `taskkill`/`kill` 命令退出码为 0 |
| `crates/soxu-daemon/src/pty/backend.rs:200-224` | `terminate_process_tree`：`command_for_tree` + 5 秒有界轮询 | 注释已自陈「返回值为『命令报告成功』，不代表已经逐个核对过进程树成员」（`backend.rs:204-205`） | 窗口 5 s（`backend.rs:23`），轮询 10 ms（`backend.rs:25`） |
| `crates/soxu-daemon/src/pty/backend.rs:226-257` | Windows `taskkill /PID <pid> /T [/F]`；Unix `kill -s <SIG> -- -<pid>`，非组长退化为直接子进程 | 平台命令自身语义 | Unix 侧「子进程不是组长时退化为直接子进程终止」（`backend.rs:250-252`） |
| `crates/soxu-daemon/src/scripts/runner.rs:935-968` | `terminate_and_reap`：reaper 终止 → 有界 `poll_exit` → 补硬终止 | 只证明**直接子进程**退出；`ReapOutcome::ReapUnconfirmed`（`runner.rs:82-89`） | 已有五态判别雏形（`runner.rs:35`、`:82`） |
| `crates/soxu-daemon/src/scripts/runner.rs:1047-1097` | 脚本域 `ProcessTreeReaper` | Unix `process_group(0)` + 组信号；Windows `taskkill /T` | 与 PTY 同构，未共享实现 |
| `crates/soxu-drivers/src/process.rs:140-141` | ~~只有 `NativeCliKind::Antigravity` 装配 `ProcessTreeReaper`~~ | 其余驱动仅 `kill_on_drop(true)` + `start_kill()` | **`#240` 已修复**：7 类 `NativeCliKind` 在 Windows 上共用同一段 Job 接线（见 §8.6） |
| `crates/soxu-drivers/src/process.rs:225-271` | 驱动域 `ProcessTreeReaper`（Unix `process_group(0)`，Windows `taskkill /T /F`） | 同上，命令退出码 | `#240` 起 Windows 分支改为双判据（见 §8.6）；Unix 分支行为不变 |

### 3.2 缺口清单

| 编号 | 缺口 | 证据 | 后果 |
| :--- | :--- | :--- | :--- |
| G1 | 「命令成功」冒充「成员消失」 | `backend.rs:163-166`、`backend.rs:204-205`、`runner.rs:946-951` | 孙进程存活（如 `cmd /c start`、`setsid` 守护进程）时仍报成功 |
| G2 | 无成员枚举 | 三处 reaper 均不读进程表、不读 Job 成员列表 | 无法产出「残留 PID」证据，事后只能靠日志猜 |
| G3 | PTY 会话无内核容器 | `pty/mod.rs:105-118` 控制面只有 `terminate/try_wait/pid`；`soxu-protocol/src/pty.rs:231-241` 快照无证明字段 | 关停只靠启发式，宿主强杀后子孙全留 |
| G4 | Unix 非组长静默降级 | `backend.rs:250-252` | 非 portable-pty 派生的 shell（未来扩展/脚本域）只杀直接子进程，且返回「成功」 |
| G5 | 驱动域覆盖不全 | `process.rs:140-141` | 只有 Antigravity 有树收敛；`claude`/`codex`/`pi` 等被 `kill_on_drop` 处理，后代无保证 —— **`#240` 已修复**（7 类全覆盖，见 §8.6） |
| G6 | 关停报告的「未确认」只到会话级 | `pty/mod.rs:738-770`（`unconfirmed` 为 `pty_id` 列表）、`runner.rs:82-89` | 无 PID、无机制、无降级原因，排障信息不足 |
| G7 | 无 PID 复用防护 | 所有路径仅用 `pid: u32` | 极端情况下对已复用 PID 的新进程发信号 |
| G8 | 无逃逸识别 | 无环境标记、无创建时间比对 | `setsid`/`CREATE_BREAKAWAY_FROM_JOB` 逃逸成员不可见 |

### 3.3 一条被任务书误判的前提（实测纠正）

任务书写「`portable-pty` 0.9.0 的 `WinChild` 不公开进程句柄」。**实测不成立**：

- `portable-pty` `src/lib.rs:142-145`：`trait Child` 声明 `#[cfg(windows)] fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle>`（注释：`Only available on Windows.`）。
- `portable-pty` `src/win/mod.rs:21-23`：`pub struct WinChild { proc: Mutex<OwnedHandle> }`；`:117-120` 实现 `as_raw_handle()`，返回该 `OwnedHandle` 的裸句柄。

因此在 `forbid(unsafe_code)` 下，**Soxu 能安全拿到 PTY 子进程的进程句柄**，并可把它交给安全封装 crate（`win32job::Job::assign_process(&self, proc_handle: isize)`）。获取句柄与 `as isize` 指针转换在 Rust 中都属安全操作。这一纠正直接改变 §6 的 B 方案可行性判断。

---

## 4. 目标语义与证明等级

### 4.1 「已收敛」的定义

对一次终止请求 `(tree_id, root_pid, members_identity)`，称其**已收敛**当且仅当：

1. 在 `grace_ms` 窗口内，`members_identity` 中每个成员的**身份**（`(pid, start_time)` 或内核容器成员身份）不再可观测；并且
2. 最后一次观测是**成员级证据**，不是命令退出码；并且
3. 不存在**已知逃逸成员**未被单列（逃逸成员存在时必须降级并列入 `residual_pids`/`escape_suspected`）。

否则结论为**未收敛（`unverified`）**，且必须携带 `degraded_reason`。

### 4.2 四级证据等级（必须区分，不可互相替代）

| 等级 | 名称 | 含义 | 可观测方式 | 能否宣称收敛 |
| :--- | :--- | :--- | :--- | :--- |
| E0 | `command_success` | `taskkill`/`kill` 子命令退出码 0 | 子命令 `ExitStatus` | ❌ 只能证明**命令**跑了 |
| E1 | `leader_exited` | 直接子进程（组长）退出 | `try_wait` / 组句柄 `exit` | ❌ 不能证明后代 |
| E2 | `members_observed_gone` | 成员枚举前后对比，身份匹配的成员全部不可观测 | 进程表快照（`/proc`、`sysinfo`）、会话/组成员 | ✅ 成员级证明 |
| E3 | `kernel_container_empty` | 内核容器不再持有成员 | Windows：Job `ActiveProcesses == 0`（`TerminateJobObject` 后）/ 句柄关闭；Linux：cgroup v2 `cgroup.events` 的 `populated 0` | ✅ 最强，且抗 PID 复用 |

「句柄关闭」与「成员枚举为空」是**不同**证据：句柄关闭只说明 `CloseHandle`/`Drop` 执行过；只有 `KILL_ON_JOB_CLOSE`（Windows）或 `cgroup.kill`（Linux）才把「关闭/写控制文件」与「成员被内核终止」绑定成内核保证（E3）。Soxu 现有实现停在 E0/E1，且把 E0 当 E1 用。

### 4.3 与既有工程纪律的一致性

`docs/ops/LESSONS.md:131` 已确立「超时只允许声称回收**直接子进程**，不得写成对后代进程的证明」。本设计把该纪律从测试夹具推广到生产回收路径，等级命名与 `runner.rs:82-89` 的五态保持可映射：`ExitedAfterStop` → E1/E2、`ReapUnconfirmed` → 未收敛。

---

## 5. 参考项目对照

| 维度 | paseo | padu | t3code（源码快照，无 Git/无 AOCI） |
| :--- | :--- | :--- | :--- |
| 做法 | `terminateWithTreeKill`：SIGTERM → 有界等待 → SIGKILL，结果枚举 `already-exited/terminated/killed/kill-timeout`（`packages/server/src/utils/tree-kill.ts:32-62`）；终端 worker 统一回收器（同 package `terminal/terminal-worker-reaper.ts`）：读**进程表快照**、按**出生时间**判身份、用 `PASEO_TERMINAL_ID` 环境标记证明会话成员，未确认则写 `closing` 记录并抛 `TerminalCleanupNotConfirmedError`；入口 `reapTerminalWorkers` / `collectCandidates` / `proveTerminalMember`，注释与异常类见 `:30-58`、`:73` | `ensure_job_object_for_process_tree`：`CreateJobObjectW` + `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + `AssignProcessToJobObject(当前进程)`，句柄**故意保活**到进程结束，`OnceLock` 缓存失败结果（`crates/padu-core/src/command_env.rs:96-190`）；Unix `kill(child)` 后再 `kill(-child)`（`crates/padu-core/src/terminal.rs:170-190`） | Linux：cgroup v2 租约 + `cgroup.kill` + `cgroup.events` 的 `populated`（`packages/provider-acp/src/server/AcpSessionRuntime.ts:222-440`）；Windows：`taskkill /PID /T /F` 且注释明确「leader 消失不能证明继承的后代退出」（`:1043-1085`）；`detached` 在 win32 关闭（`:1525-1560`）；`signalProcessGroup` 带 `pid <= 1` 防护（`packages/provider-core/src/server/processGroup.ts:1-8`） |
| 可直接借鉴 | ① 「未确认」必须抛错并持久化记录、下次重试；② 成员身份 = `(pid, 出生时间)`；③ 环境标记证明会话归属；④ 上限窗口 + 轮询而非无限等待 | ① `KILL_ON_JOB_CLOSE` + 句柄保活的生命周期设计；② 初始化失败**缓存**并对每次 spawn 报错的 fail-fast 哲学 | ① `cgroup.kill` + `populated 0` 是真正的内核级成员证明；② Windows 侧「不得由 leader 消失推断后代消失」的显式否定；③ `pid <= 1` 防护 |
| 不可照搬 | Node 的 `tree-kill` 库与 worker socket 鉴权模型；paseo 依赖 worker 协议做优雅关停，Soxu 无等价控制通道 | `unsafe` 直接调 `windows_sys`/`libc`（Soxu `Cargo.toml:55` `unsafe_code = "forbid"`）；**绑定的是当前进程**，只能整体收敛、无法按会话选择性终止（Soxu 需要每会话粒度） | TS/Node 运行时语义，且其 cgroup 方案假定可写 cgroupfs（Soxu 普通用户默认无委派） |
| 索引复用实况 | CodeGraph `explore "terminateWithTreeKill signalProcessTree" -p <paseo>` 命中 `tree-kill.ts:32`、`:56`，与源码一致；`aoci.txt` 中无该文件条目（Legacy 索引未覆盖），未据此声称 AOCI 校验 | CodeGraph `explore "ensure_job_object_for_process_tree ..."` 命中 `command_env.rs:96`；AOCI `aoci.code.txt:930` 条目 `command_env.rs[RG8L]` 明确记载 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`、`OnceLock` 仅一次、失败缓存不重试，与源码一致 | CodeGraph `explore "AcpLinuxCgroupLease cgroup kill populated"` 命中 `AcpSessionRuntime.ts:222` 及 `terminateLinuxCgroupLease` 调用关系；**无 `aoci.txt`/`.aoci`**，只作源码快照证据 |

---

## 6. 候选方案对比（A/B/C/D）

前提：所有方案都必须**同时**有证明层（M1），否则仍只是 E0/E1。

| 维度 | A：daemon 自身入 Job | B：spawn 后按句柄/PID 入 Job | C：创建时入 Job（`PROC_THREAD_ATTRIBUTE_JOB_LIST`） | D：`taskkill /T` + 快照验证 |
| :--- | :--- | :--- | :--- | :--- |
| 粒度 | 全局（一个 Job 装全部会话） | **每会话一个 Job** | 每会话一个 Job | 每进程树 |
| 内核保证 | 仅「daemon 退出/句柄关闭」时全树终止 | 是（`KILL_ON_JOB_CLOSE` + `TerminateJobObject`） | 是，且**从第一个指令周期起** | 否 |
| 竞态 | 无（daemon 起步即入 Job） | **存在**：从 `CreateProcess` 返回到 `assign_process` 之间派生的后代不在 Job | 无（创建即入 Job） | 无竞态，但证据弱 |
| 选择性终止 | ❌ 只能整体 | ✅ | ✅ | ✅ |
| unsafe 影响 | 无（`win32job::Job::assign_current_process`） | 无（`Child::as_raw_handle()` + `Job::assign_process(isize)`） | **有**：需要 `InitializeProcThreadAttributeList`/`UpdateProcThreadAttribute`，**必须改 lint 或走上游/新 crate** | 无 |
| 改动面 | 极小（启动期一行） | 中（PTY/脚本/驱动三处 + 新依赖） | 大（替换 ConPTY spawn 路径或上游 PR） | 小（仅证明层） |
| 平台覆盖 | Windows | Windows | Windows | 三平台 |
| 回滚 | 关开关即可 | 关开关 + 降级 `taskkill` | 需回退 crate 层 | 无回滚成本 |
| 结论 | 作为**兜底**叠加在 B 之上（覆盖 daemon 强杀） | **推荐主体** | **推荐为后续硬化（独立任务）** | **保留为降级路径（必须实现）** |

**裁决**：M2 采用 **A + B 组合**（A 兜底整体收敛，B 提供每会话粒度），**D 作为强制降级路径**，**C 单列后续契约任务**（理由见 §8.2 与 §14-D2）。

**`unsafe_code = "forbid"` 的正面裁决**（对应 `Cargo.toml:54-55`）：

- **无需 unsafe**：A（`Job::assign_current_process`）、B（`Child::as_raw_handle()` + `Job::assign_process(isize)`，纯安全句柄传递与指针→`isize` 转换）、D（`taskkill` + 快照）、Linux cgroup（纯文件 I/O）、Unix `sysinfo`/`/proc` 枚举（安全 API 与文件读取）。以上均可在**不改 lint** 的前提下落地。
- **必须改 lint 或走独立 crate**：只有 C（创建时入 Job）。`InitializeProcThreadAttributeList`/`UpdateProcThreadAttribute`/`CreatePseudoConsole` 均为 `unsafe`，而 `portable-pty` 未开放注入口（§8.2）。因此 C 的合法路径只有两条：给 `portable-pty` 提上游 PR（由该 crate 承担 `unsafe`，与本项目既有「系统调用面收敛到受审计 crate」的做法一致），或新建受审计 crate。**不得**为本议题降低工作区 lint。
- 结论：**本设计的推荐主体路径不触碰 lint 红线**；C 的 lint 问题不在本任务内解决，以独立契约/依赖 PR 处理。

---

## 7. 推荐路径与分期

### 7.1 一句话推荐

**先用「证明层 + 快照成员枚举」把递归终止从「命令成功」升级为「成员级证据」（M1，无新依赖、可独立合入），再在 Windows 用每会话 Job Object 取得内核级保证（M2，`win32job` 2.1.0，无需 unsafe），Unix 用 setsid 会话/组成员枚举 + TERM→KILL 升级取得成员级证据（M3，`sysinfo`）；`taskkill /T` 永不作最终判据，只作降级手段。**

### 7.2 分期与独立合入边界

| 期 | 内容 | Owned Paths 估算 | 可独立合入的理由 | 风险 |
| :--- | :--- | :--- | :--- | :--- |
| P1（M1） | 新增 `TreeTerminationReport` 类型与三处路径统一（`proof_kind`、`mechanism`、`residual_pids`、`degraded_reason`、`elapsed_ms`）；`terminate()` 返回值语义从 `bool` 改为证明结构；日志与关停报告扩展 | `crates/soxu-daemon/src/pty/{backend,mod,session}.rs`、`crates/soxu-daemon/src/scripts/runner.rs`、`crates/soxu-drivers/src/process.rs`、`crates/soxu-protocol/src/pty.rs`（仅在需要透出时） | 不改机制、不改时序，只改「如何描述结论」；既有 `unconfirmed` 语义不变，向后兼容 | 低；需避免把 `unconfirmed` 从「会话级」改成「成员级」时破坏 `PtyShutdownReport` 契约（建议新增字段而非改既有字段） |
| P2（M2） | Windows：每会话 Job（`win32job`）+ daemon 自身入兜底 Job + `TerminateJobObject`/计数证明 + D 降级 | `pty/backend.rs`（Windows 分支）、`scripts/runner.rs`、`drivers/process.rs`、`crates/soxu-daemon/Cargo.toml`（`[target.'cfg(windows)'.dependencies]`） | 平台条件依赖，Linux/macOS 构建零影响；开关 `SOXU_TREE_PROOF` 可关 | 中；嵌套 Job/权限/`CREATE_BREAKAWAY` 兼容需真机矩阵（§12） |
| P3（M3） | Unix：会话/组成员枚举（`sysinfo` + Linux `/proc/<pid>/stat`）、TERM→KILL 升级、逃逸识别（Linux `/proc/<pid>/environ` 标记）、macOS 降级为会话级 | `pty/backend.rs`、`scripts/runner.rs`、`drivers/process.rs`、`crates/soxu-core/{process_job,process_tree}.rs`、`crates/soxu-core/Cargo.toml`（`sysinfo`） | 与 P2 无耦合，可并行；`sysinfo` 已在锁文件中以 0.31.4 传递存在 | 中；`sysinfo` 版本决策（§14-D3）与 macOS 能力上限。**实测修正**：`sysinfo` 的 `group_id()` 是用户主组 GID、不是进程组 id，`pgrp` 必须直读 `/proc/<pid>/stat`（§9.2） |
| P4（M4） | 观测字段落地 + 指标 + §12 矩阵用例 | 测试与 `scripts/`（若做指标脚本） | 纯增量 | 低 |
| P5（M5） | 文档/看板/LESSONS/AOCI 收口 | `docs/ops/*`、`aoci*.txt`、`.aoci/**` | 收口 | 低 |

> P1 与 P2/P3 不共享 Owned Paths 也可串行；若并行，P2/P3 必须基于 P1 合入后的 `main` 吸收冲突，不得各写一套证明类型。

---

## 8. Windows 详细设计

### 8.1 机制与生命周期

1. **每会话 Job 创建**（`win32job::Job::create_with_limit_info`，`ExtendedLimitInfo` 置 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）。
   - 语义依据：Job 内进程默认包含其子进程；关闭最后一个 Job 句柄且置 `KILL_ON_JOB_CLOSE` 时，内核终止全部关联进程（[Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)）。
   - **句柄必须不可继承**：`CreateJobObjectW` 传空安全属性即默认不可继承；落地时以实测核对（本设计未实测）。若句柄被子进程继承，daemon 死亡后句柄仍在，`KILL_ON_JOB_CLOSE` 不会触发——这是「daemon 强杀仍收敛」能否成立的唯一前提。
2. **关联成员**（B 方案）：`portable_pty::Child::as_raw_handle()`（`portable-pty` `src/lib.rs:142-145`、`src/win/mod.rs:117-120`）→ `job.assign_process(handle as isize)`（`win32job` `job.rs:87-92`）。
   - 必须在 **spawn 返回后、写入任何客户端字节前** 完成，并在之前不向客户端回 `OpenPtyResponse`，把竞态窗口压到最小。
   - 授权要求：`AssignProcessToJobObject` 需要进程句柄带 `PROCESS_SET_QUOTA | PROCESS_TERMINATE`（[AssignProcessToJobObject](https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-assignprocesstojobobject)）；`CreateProcess` 返回的句柄具备该权限。
3. **兜底整体 Job**（A 方案）：daemon 启动时另建一个 Job 并 `assign_current_process()`，只有「关停整个 daemon」语义，不用于单会话终止（padu 同构做法见 `padu/crates/padu-core/src/command_env.rs:96-190`）。
   - 与每会话 Job 的关系是**嵌套 Job**：Windows 8 起允许进程属于多个 Job 的层级结构（[Nested Jobs](https://learn.microsoft.com/en-us/windows/win32/procthread/nested-jobs)），先保证指派顺序为「根（daemon Job）→ 子（会话 Job）」，否则 `AssignProcessToJobObject` 会因「子 Job 含父 Job 之外的进程」而失败（同页「Creating a Nested Job Hierarchy」）。
4. **终止**：`TerminateJobObject(job)`（`win32job` 未直接暴露；`process-wrap` 的 `JobObjectHandle::kill` 即此调用）或直接 `Drop` Job（触发 `KILL_ON_JOB_CLOSE`）。
5. **证明**：`job.query_basic_and_io_accounting_info().active_processes == 0`（E3，便宜且抗 PID 复用）→ 或用 `job.query_process_id_list()` 交叉核对成员 PID 集合（E2，注意 1024 上限，见 §8.3）。

### 8.2 为什么 C 必须另立任务

`PROC_THREAD_ATTRIBUTE_JOB_LIST` 存在且语义正确（[UpdateProcThreadAttribute](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute)），但：

- `portable-pty` 0.9.0 内部构建属性列表时**容量固定为 1**，只放 `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`（`src/win/psuedocon.rs:127-129`、`src/win/procthreadattr.rs:8-61`），没有注入口。
- 在 Soxu 内自建 ConPTY spawn 需要 `InitializeProcThreadAttributeList`/`UpdateProcThreadAttribute`/`CreatePseudoConsole`，全部是 `unsafe`，被 `Cargo.toml:55` 的 `unsafe_code = "forbid"` 阻断。
- 现成替代 crate 不可用：`pty-process` 0.5.4 特性只有 `async`/`tokio`，**无 job-object 特性**（`cargo info --registry crates-io pty-process`，实测）。

因此 C 的唯一合规实现是：① 给 `portable-pty` 上游提 PR，暴露「创建时注入 Job 句柄列表」；或 ② 新增一个受审计的封装 crate（沿用本项目既有「把系统调用面收敛到受审计 crate」的做法，见 `crates/soxu-daemon/src/pty/backend.rs:1-6` 与 `crates/soxu-daemon/Cargo.toml:19-20` 注释）。两条路径都需要独立的契约/依赖 PR。

### 8.3 已实现：双判据与每 run Job（`#237`）

P2b 在 `#234` 的 PTY Job 切片上补齐 ADR-013 要求的**双判据**，并把 Job 接入脚本域。实现位置：`crates/soxu-core/src/process_job.rs`（容器与快照封装）+ `crates/soxu-core/src/process_tree.rs`（证明裁决）。

1. **E3 的两个必要条件**（缺一不可）：
   - Job `active_processes == 0`；
   - 终止前快照记录的后代身份 `(pid, start_time)` 在计数归零后的复核快照中**全部不可观测**。
2. **终止时序**（PTY 与脚本域同一套）：终止开始前抓一次快照 → 快照后代中不在 Job 内的成员逐个直接终止并记 `snapshot_outside_job` → 既有 `taskkill /T /F`（退出码不构成 E3）→ 有界轮询 Job 计数（仍受 5 秒宽限）→ 计数归零后再抓一次快照复核。快照总量固定为 0/1/2 次，不逐 PID 轮询全表。
3. **稳定降级原因**：`snapshot_residual`（仍有存活后代）、`snapshot_unavailable`（进程表不可读）、`snapshot_identity_unverified`（出生时间取不到）、`snapshot_outside_job`（建时竞态成员已单独终止）、`residual_after_taskkill` / `job_list_truncated` / `job_query_failed`。
4. **脚本域**：每个 run 一个匿名 Job（`KILL_ON_JOB_CLOSE`），spawn 后、`Running` 事件与输出对外可见前指派；指派失败降级 `taskkill /T` 并记 `assign_denied`；`SOXU_TREE_JOB=off` 跳过 Job 并只报 E0。证明报告带 `run_id` 写入 `tracing`，作为 daemon 内部字段保存（`ScriptRunner::termination_report`），**不进入协议**，`PtyExitStatus` 与 `ScriptRunSnapshot` 不变。
5. **平台边界**：`win32job` 与 `sysinfo` 均挂在 `[target.'cfg(windows)'.dependencies]`；Linux 依赖树中不出现这两个 crate（`cargo tree -p soxu-daemon --target x86_64-unknown-linux-gnu | grep -E 'win32job|sysinfo'` 为空）。

### 8.4 ConPTY 不保证 EOF：进程树证明与输出泵收敛必须分层（`#237` 实测）

实测事实（Windows 真机，`#237`）：`powershell.exe` 会话被 `taskkill /T /F` 终止、且 Job
`active_processes` 已为 `0`（E3 成立）后，输出泵线程仍可能**一直阻塞在 ConPTY 主端
读上**——不是被饿死，也不是 HPCON 未关：手工 `take/drop` 掉 `master`（触发
`ClosePseudoConsole`）后，泵线程 30 秒内仍未收到 EOF（相关探针已删）。因此在 Windows
上「子进程已退出」与「读端返回 EOF」**不是同一件事**。

由此确定的分层契约：

- **进程树收敛（E3）**：只由「Job `active_processes == 0` + 快照中容器外后代不可观测」
  预定；与读端是否 EOF **无关**。
- **父链归属必须经身份校验**（`#237` 真机事故）：Windows 只给 `ppid`，父进程可能早已
  退出且 PID 被复用。实测中长命系统进程 `AMDRSServ.exe`（数天前启动）的陈旧 `ppid`
  恰好等于当轮 shell 的 PID，被误判为「后代」：既让 E3 永远无法成立，又会让「容器外
  后代逐个终止」分支去 `taskkill` 一个无关系统服务。因此 `descendants` 只接受同时满足
  两条的边：父进程仍在同一快照里，且父出生时间不晚于子。宁可少认后代，绝不误认。
- **输出泵收敛**：独立证据。`shutdown` 在有界窗口内 `wait_pump`，未收敛则登记进
  `PtyShutdownReport::unconfirmed` 并保留回收器 `timed_out` 计数，绝不把
  「没法确认」写成「已回收干净」；`confirmed + unconfirmed == requested` 必须可相加核对。
- **测试口径**：PTY 关停用例断言「直接 shell PID 在窗口内消失 + 会话已摘表 + 不收敛时
  能看到确切证据」，**不**把「泵必然 EOF」当作断言（否则会变成平台依赖的伪回归）。

残余风险（后续任务）：泵线程卡在阻塞 `read` 时无法用安全 API 取消；可评估
「`child.try_wait` 早退 + 有界 `wait_pump` + 回收器 detach」常态化，或引入可取消读
（overlapped/异步适配器，需另议受审计 crate）。**禁止**用调大 `PTY_PUMP_JOIN_GRACE`
代替根因处理。

### 8.5 已知限制与降级

| 限制 | 事实 | 处置 |
| :--- | :--- | :--- |
| 成员列表 1024 上限 | `win32job` `query_process_id_list()` 固定 `[usize; 1024]`，源码 TODO 自陈超限会出错（`query.rs:39-46`） | 不作为唯一判据：优先 `active_processes` 计数；成员列表仅用于诊断与 `residual_pids`，超限时记录 `degraded_reason = job_list_truncated` 并降级到 E2 快照 |
| 进程已在其他 Job 且目标 Job 不允许嵌套 | 指派要求「目标 Job 为空或处于同一嵌套层级，且不得设置 UI 限制」；Windows 7 及更早直接 `ERROR_ACCESS_DENIED`（[AssignProcessToJobObject](https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-assignprocesstojobobject)） | 捕获指派失败 → `mechanism = taskkill_degraded`，`degraded_reason = assign_denied`，仍执行 D 并做快照验证 |
| 父链陈旧 ppid 误归属 | `#237` 实测：长命无关进程的 `ppid` 等于当轮 shell PID | `descendants` 只接受「父仍在快照中且父出生时间不晚于子」的边；宁可少认（§8.4） |
| ConPTY 读端不保证 EOF | `#237` 实测：Job 计数已 0 但泵仍阻塞在读 | 进程树证明与泵收敛分层；未收敛计入 `unconfirmed`/`timed_out`，不得当作已收敛（见 §8.4） |
| 子进程主动 breakaway | 目标 Job 若未设 `BREAKAWAY_OK`/`SILENT_BREAKAWAY_OK`，子进程不能脱离（[Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)） | **默认两个 breakaway 标志都不设**，并用 §12 用例验证「拒绝 breakaway 后 `npm`/`cmd start` 等仍可工作」；若实测出现兼容性问题，再评估只在特定会话类别开 `BREAKAWAY_OK` 并接受「显式 breakaway 成员成为已知逃逸」 |
| 建时竞态（B 固有） | `CreateProcess` 返回到 `assign_process` 之间派生的后代不在 Job | ① 指派前不放行客户端输入/不回快照；② 若 shell 启动脚本已在窗口内派生进程，Job 计数只能证明「Job 内为空」，不能证明「树内为空」——因此 **收敛判定必须同时满足 E3 与最后一次快照无该 root 的后代**（若快照可用）；③ 长期由 C 消灭 | 已实现（`#237`）：E3 = Job 计数 0 **且** 快照复核无后代；快照后代中不在 Job 内的成员逐个直接终止并记 `snapshot_outside_job` |

---

### 8.6 已实现：驱动域全覆盖与 daemon 兜底 Job（`#240`）

P2c 在 `#237` 的双判据上补齐驱动域与 daemon 自身的容器覆盖。

**驱动域（7 类 `NativeCliKind` 全覆盖）**

1. **接入点唯一**：`crates/soxu-drivers/src/process.rs` 的 `start_with_assets`。Windows 上无论哪一类适配器都走同一段 `ProcessTreeReaper::configure`，不存在「只覆盖 Antigravity」的分支。
2. **时序**：Job 在 `command.spawn()` **之前**创建，句柄拿到后**立即**指派，早于任何输入写入与回合事件对外可见。指派前派生的后代属于建时竞态，由快照判据覆盖。
3. **降级稳定原因**：`job_disabled`（`SOXU_TREE_JOB=off`）/ `job_create_failed` / `assign_denied`。三种情况都不阻断用户会话，终止退回 `taskkill /T /F`，只报告 E0。
4. **终止双判据**：与 PTY / 脚本域同一套——终止前快照 → 只对 `terminable_outside_job()`（身份已核实）逐个直接终止 → `taskkill /T /F` → 有界轮询 `active_processes` → 计数归零后再抓快照复核。只有「计数 0 且复核 `AllGone`」才产出 `KernelContainerEmpty`；其余保留 `Unverified`/`Residual` 与稳定原因。`start_time == 0` 的身份绝不 `taskkill`。
5. **回合结论不受牵连**：只有 Antigravity 保持 P1 契约（回收未确认时本轮判 `IoFailed`）；其余 6 类只把报告写入结构化日志，**不**把已取消的会话误报成 IO 失败。
6. **Unix 边界**：其余 6 类仍只用 `kill_on_drop` + `start_kill()`，本轮不改变 Unix 终止机制（M3 负责）。

**daemon 兜底 Job**

1. 位置：`crates/soxu-daemon/src/main.rs` 的 `main` 开头，早于监听、数据目录锁与任何子进程派生。
2. 句柄生命周期：绑定在 `main` 的局部变量上，只活到 `main` 返回；守护进程退出或被强杀时由内核关闭句柄并触发 `KILL_ON_JOB_CLOSE`。
3. 不可继承：`win32job::Job::create_with_limit_info` 以空安全属性调用 `CreateJobObjectW`（句柄默认不可继承）；若句柄可被子进程继承，守护进程死亡后句柄仍在，`KILL_ON_JOB_CLOSE` 不会触发。`DaemonJob::attach_with` 还把「创建失败」与「指派被拒」分开报告，并丢弃半装配的容器。
4. 安全封装：`soxu-core` 新增 `DaemonJob::assign_current_process()`，复用 `win32job` 的 `AssignProcessToJobObject(GetCurrentProcess())`，**不引入任何 `unsafe`**（工作区 `unsafe_code = "forbid"`）。
5. 降级：`SOXU_TREE_DAEMON_JOB=off` → `job_disabled`；创建失败 → `job_create_failed`；嵌套层级/权限不满足 → `assign_denied`。三者都只记录稳定原因并继续运行。
6. 嵌套顺序：兜底 Job 是根，每会话/每 run Job 是子。必须先建根再建子（Windows 8+ Nested Jobs）；`#240` 的 T8 在真机上实测该顺序下 `assign_denied` 未出现。
7. 不得混用：兜底 Job 只表达「关停整个守护进程」，绝不用于单会话终止；也不把「容器创建成功」说成「后代已收敛」（就绪日志带 `evidence="unverified"`）。

**T8：真实二进制强杀验证（Windows 真机）**

- 用例：`crates/soxu-daemon/tests/daemon_job.rs`。启动真实 `soxu-daemon` 二进制（`CARGO_BIN_EXE_soxu-daemon`）→ 通过 `/api/rpc` 打开**真实 PTY**（`SOXU_DAEMON_FEATURES=controlled_pty`）→ 在受控 shell 里派生一个长命后代 → 用 `TerminateProcess`（`std::process::Child::kill` 在 Windows 上直调它，不经关停信号）强杀守护进程 → 有界等待该后代的**身份** `(pid, start_time)` 不再可观测。
- 实测细节（`#240`）：
  - 交互式 PowerShell 在 ConPTY 里先发 DSR（`ESC[6n]`）并等位置回报，等不到就不处理后续输入；用例先回 `ESC[1;1R` 再敲命令（与 `pty_lifecycle` 真机经验一致）。
  - 受控 PTY 环境已 `env_clear`（只留 `SystemRoot`/`WINDIR`），所以命令必须用绝对路径；也不能依赖 `PATH`。
  - 夹具孙进程必须 `detached`：Node 会把非 `detached` 的子进程在父进程退出时一并回收，那样就无法区分「有无容器」。同时实测：本项目的 Job 未开 breakaway，`detached` 子进程仍然留在容器内。
- **归属边界（不得夸大）**：T8 证明的是「守护进程被强杀后其后代不再可观测」。该结论由兜底 Job 与每会话 Job 的句柄同时随进程消失共同保证，用例**不**把结果单独归因于兜底 Job；就绪日志只报容器存在与 `active_processes`。
- **平台边界**：`SOXU_TREE_DAEMON_JOB=off` 用例只断言 `job_disabled` 稳定原因与 PTY 仍可用，并明确**不**断言收敛；Linux/macOS 由独立用例断言 `daemon_job_supported() == false`，即「不承诺成员级收敛」。

**驱动域回归用例与证据边界（`#240`）**

| 用例 | 覆盖路径 | 可观测断言 | 证据边界 |
| :--- | :--- | :--- | :--- |
| 7 类 × 正常结束 | 回合正常结束 → 容器句柄释放 | 回合为 `Succeeded`；`detached` 孙进程 10s 内不可观测 | 不观测内部报告 |
| 7 类 × `cancel()` | `TurnControl::cancel()` → `terminate`（双判据 + `taskkill`） | 取消前后代父子都存活；终态为 `Cancelled`；孙进程 10s 内不可观测 | **不**声称「Job 计数 0 + 快照 `AllGone`」：该报告只写 `tracing::debug!`，未向调用方/测试暴露；也不注入 tracing 订阅器（需新增 dev-dependency） |
| 7 类 × `SOXU_TREE_JOB=off` | 无容器分支 | 回合仍 `Succeeded`；孙进程仍存活（随后由用例自行 `taskkill` 收尾） | 只证明「未建立容器且会话不受影响」，不声称任何成员级结论 |
| 真实 CLI 冒烟（`#[ignore]`） | 真实二进制在同一 spawn 路径下完成回合 | 至少 2 类安装时至少 2 类在 Job 内 `Succeeded` | 本轮实测：`codex`/`agy` 通过，`claude` 退出码 1（未鉴权/环境限制），其余为 `.ps1` shim 或无安装 |

夹具事实（用于避免自证式断言）：Node 会在父进程退出时回收**非 `detached`** 的子进程，因此孙进程必须 `detached`：否则「孙进程消失」在有无容器时都成立，判据无效。同时实测本项目的 Job 未开 breakaway，`detached` 子进程仍留在容器内（`SOXU_TREE_JOB=off` 时则存活）。

---

## 9. Unix 详细设计
### 9.1 事实基线

- `portable-pty` 0.9.0 在 `pre_exec` 中调用 `libc::setsid()`（`src/unix.rs:257`，注释 `Establish ourselves as a session leader.`）。`setsid()` 语义：调用者成为新会话 leader，**其 `sid` 与 `pgid` 均等于自身 `pid`**（[setsid(2)](https://man7.org/linux/man-pages/man2/setsid.2.html)）。因此 PTY shell 的 `pgid == pid == sid`，对 `-pid` 发信号即可覆盖整个会话的初始成员。
- `kill(-pgid, sig)` 只作用于**该进程组的成员**（[kill(2)](https://man7.org/linux/man-pages/man2/kill.2.html)）；组内成员调用 `setsid()`/`setpgid()` 即脱离，`kill(-pgid)` 不再覆盖。
- Linux 成员归属可由 `/proc/<pid>/stat` 字段 **(4) ppid、(5) pgrp、(6) session** 判定（[proc_pid_stat(5)](https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html)）。
- 更大容器：cgroup v2 的 `cgroup.kill`（写 `1` 终止该 cgroup 及全部后代，且「deals with concurrent forks appropriately and is protected against migrations」）与 `cgroup.events` 的 `populated`（0 表示子树无活进程）（[Control Group v2](https://docs.kernel.org/admin-guide/cgroup-v2.html)）。这是 Unix 侧唯一的 E3 等价物，但普通用户默认无 cgroupfs 委派。

### 9.2 机制

1. **组信号 + 成员枚举**：signature `(root_pid)`；`pgid = root_pid`（setsid 保证）。先 `SIGTERM`，有界等待；升级 `SIGKILL`。
2. **成员集合定义**（三档，取可用者）：
   - **实测修正（#265）**：`sysinfo` 的 `Process::group_id()` 返回的是**用户主组 GID**（`refresh_user_group_ids` 取 `getgrgid` 结果），**不是进程组 id**；拿它做 `group_id() == root_pid` 判定会把同用户无关进程误判为成员。因此**不用**它做成员归属。
   - 会话维度：`sysinfo::Process::session_id()`（内部 `getsid(pid)`，Linux/macOS 可用）。
   - 进程组维度：Linux 直读 `/proc/<pid>/stat` 第 5 字段 `pgrp`（纯文件 I/O，无 `unsafe`）；以**最后一个** `)` 为界切分，`comm` 含空格或括号时不会被误导。macOS 的 `sysinfo` 同样不公开 `pgrp`，改用一条只读 `/bin/ps -axo pid=,pgid=` 全表查询；若不可用则字段留空，成员归属显式降级为 `not_group_leader`，不得伪造。
   - 成员 =（`session_id == root_pid`）∨（`pgrp == root_pid`），排除 root 自身；`Z` 状态已终止、不计存活；`D` 状态单列为不可中断。
   - 逃逸识别（仅 Linux）：读取 `/proc/<pid>/environ`（同用户可读）中 daemon 注入的 `SOXU_PTY_ID=<pty_id>`；有标记但 `sid` 不匹配 → `escape`（成员已 `setsid`），无标记 → `unknown`（不臆判归属，参照 paseo `proveTerminalMember` 的三值判定）。
3. **身份与 PID 复用**：成员身份 = `(pid, start_time)`（`sysinfo::Process::start_time()`）。签名前复核身份，不匹配则视为「旧成员已消失、PID 已复用」，不对其发信号。
4. **非组长场景**：驱动/脚本路径已用 `process_group(0)`（`crates/soxu-drivers/src/process.rs:233`、`crates/soxu-daemon/src/scripts/runner.rs:1052-1070`）建立自有组，可直接 `-pgid`；若未知 pgid（外部代管），**不再静默降级为「杀直接子进程并报成功」**，而是 `mechanism = direct_child_only` + `proof_kind = leader_exited` 并标记 `degraded_reason = not_group_leader`。
5. **不可杀成员**：`D` 状态（不可中断睡眠）下 `SIGKILL` 不会立即生效；僵尸（`Z`）已经终止、只需父进程 `wait`。判定规则：`Z` → 视为已消失（E2 成立，注释说明「僵尸不计存活」）；`D`/存活 → `residual_pids` 记录并 `unverified`。
6. **macOS**：无 `/proc`，无 cgroup；`sysinfo::Process::group_id()` 是用户主组 GID，不用于进程组归属。通过只读 `/bin/ps -axo pid=,pgid=` 获取真实进程组 id；查询失败时保持 `None` 并显式降级。**本切片不承诺 macOS E3，也未做 macOS 真机专项验收**；cgroup 与会话逃逸识别仍不在范围内。

### 9.3 可选强化：Linux cgroup v2

若检测到可写的 cgroup2 委派子树（`/sys/fs/cgroup` 下当前用户可创建子目录，且 `cgroup.kill`/`cgroup.events` 可读写），则可按 t3code 语义取得 E3：写 `cgroup.kill=1`，读 `cgroup.events` 的 `populated 0` 作为内核级收敛证据。**纯文件 I/O，无 unsafe**，与 `forbid(unsafe_code)` 兼容。默认关闭，`SOXU_TREE_CGROUP=on` 开启；不可用时 `degraded_reason = cgroup_unavailable`（与 t3code 的「租约创建失败即回退」一致）。

### 9.4 已实现（#265 第一切片）

本切片把「成员级证据」落到 `soxu-core` 一处，PTY / 脚本 / 驱动只调用，不各写一套：

| 组成 | 位置 | 语义 |
| :--- | :--- | :--- |
| 快照与成员枚举 | `crates/soxu-core/src/process_job.rs`（`ProcessSnapshot::capture`、`session_members`） | Unix 记录 `(pid, start_time, parent, session, pgrp, state)`；身份仍为 `(pid, start_time)`；`Z` 排除、`D` 单列；表读不到 → `Unreadable` |
| 证明裁决 | `crates/soxu-core/src/process_tree.rs`（`from_unix_members`） | 全部不可观测 → E2；残留 → `unverified` + `residual_pids`；身份无法核对 → `identity_unverified`；`D` → `uninterruptible`；非组长 → `not_group_leader`；只剩僵尸 → `zombie_only` |
| 终止驱动 | `terminate_unix_session_report` | 抓快照→定身份→`TERM`（组长发组、非组长逐成员）→ 有界等待→ 对仍存活身份 `KILL`（组长补组 KILL 兜底）→ 再复核；总预算 5s，不因枚举线性放大；表不可读**不发任何信号** |
| 三处接入 | `pty/backend.rs`、`scripts/runner.rs`、`drivers/process.rs` | 共用同一实现；异步两处在 `spawn_blocking` 中调用，不做阻塞轮询 |

已实测事实：

- **Unix 平台能力**：Linux 从 `/proc/<pid>/stat` 读 `pgrp`；macOS 通过只读 `ps -axo pid=,pgid=` 获取真实 `pgid`（`sysinfo::group_id()` 仍是用户 GID，绝不用于成员筛选）。若 `ps` 查询失败，`pgid` 保持不可用并按 `not_group_leader` 降级。该修复没有增加 macOS E3 承诺，也没有 macOS 真机专项验收。
- `kill -s TERM -- -<pgid>` 在目标组已空时返回非零（ESRCH）：若把 ESRCH 记成「终止失败」，`command_succeeded` 会随「先快照、后发信号」的毫秒级时差跳动，把正常取消误报为失败。实现把 `LC_ALL=C` 下的 `No such process` 视为「命令跑完、无对象可杀」，其余非零仍记失败。
- Linux 真机：组长树（`sh` + 后台 `sleep`）停止后得到 `evidence = members_observed_gone`、`residual_pids` 为空；非组长得到 `mechanism = direct_child` + `degraded_reason = not_group_leader`；PTY 反复 20 轮开关无残留；脚本域停止得到 E2（孙进程可能是短暂僵尸 → `zombie_only`）。

本切片明确不包含（后续独立 PR）：macOS 真机与 E3 承诺、cgroup v2（§9.3）、`SOXU_PTY_ID` 逃逸归因（§9.2-2）、`PTY_PUMP_JOIN_GRACE` 调优。

---

## 10. 失败模式与降级矩阵

| 场景 | 触发面 | 观测 | 降级动作 | 最终 `proof_kind` / `degraded_reason` |
| :--- | :--- | :--- | :--- | :--- |
| `taskkill` 退出 0 但孙进程存活 | Windows 现状 | 快照/Job 计数发现残留 | 保留残留 PID，硬终止一次，再有界复核 | `unverified` / `snapshot_residual`（`#237` 已实现） |
| Job 计数为 0 但快照仍可观测后代 | Windows B | 快照复核命中身份匹配成员 | 保留 `residual_pids`，不升级为 E3 | `unverified` / `snapshot_residual` |
| 快照读不到 / 出生时间取不到 | Windows | `ProcessSnapshot::capture` 失败或 `start_time == 0` | 不发送额外信号，不宣称收敛 | `unverified` / `snapshot_unavailable` 或 `snapshot_identity_unverified` |
| 快照后代不在 Job 内（建时竞态） | Windows B | 快照后代 ∪ 成员列表差集 | 逐个直接终止，并在报告与日志里留下 PID | E3 + `degraded_reason = snapshot_outside_job` |
| Job 指派被拒（权限/嵌套/UI 限制） | Windows B | `AssignFailed` | 走 D + 快照验证 | `unverified` / `assign_denied` |
| 目标进程已在不允许嵌套的 Job | Windows B | 同上级 | 同上 | `unverified` / `nested_job_rejected` |
| 成员数 > 1024 | Windows B | `query_process_id_list` 出错 | 用 `active_processes` 计数 + 快照 | `kernel_container_empty` / `job_list_truncated` |
| 子进程显式 `CREATE_BREAKAWAY_FROM_JOB`（仅在开 `BREAKAWAY_OK` 时可能） | Windows | 快照中存活但不在 Job | 列入 `residual_pids`，不强杀 | `unverified` / `breakaway_member` |
| daemon 被 `TerminateProcess`（强杀） | Windows A | 句柄关闭 → Job 终止成员 | 无（下次启动可核对遗留记录） | `kernel_container_empty`（由 Job 语义保证） |
| 非组长（未知 pgid） | Unix | 无法组信号 | 直接子进程信号 + 快照 | `leader_exited` / `not_group_leader` |
| 成员 `setsid` 逃逸（Linux 有 `SOXU_PTY_ID` 标记） | Unix | `sid` 不匹配、标记命中 | 按身份逐个 TERM→KILL；失败列入残留 | `members_observed_gone` 或 `unverified` / `escaped_member` |
| 成员 `setsid` 逃逸（无标记，如 `env -i`） | Unix | 无标记、`sid` 不匹配 | 不做归属猜测，只报残留候选 | `unverified` / `unattributed_member` |
| `D` 状态不可杀 | Unix | 快照状态 `D` | 有界等待后放弃 | `unverified` / `uninterruptible` |
| 僵尸 | Unix | 状态 `Z` | 视为已终止（需父进程 wait） | `members_observed_gone` / `zombie_only` |
| PID 复用 | 三平台 | `(pid, start_time)` 不匹配 / Job 成员身份不匹配 | 不对该 PID 发信号 | `members_observed_gone` / `pid_reused` |
| 进程表不可读 | Unix | `sysinfo`/`/proc` 读取失败 | **不发送信号**（避免失去后续可达性），记录未确认 | `unverified` / `process_table_unreadable`（与 paseo「table 不可读则一律不信号」一致） |
| 无权限读 `/proc/<pid>/environ` | Linux | `PermissionDenied` | 该成员标 `unknown`，不臆判归属 | `unverified` / `member_unidentified` |

判定顺序（必须实现为显式状态机）：`leader_exited` 且成员枚举为空 → E2；Job/cgroup 证据成立 → E3；两者皆无 → `unverified` + 原因；**任何路径都不得把 E0 升级为 E1/E2**。

---

## 11. 观测字段与验收指标

### 11.1 建议字段（类型草图，非实现）

```rust
/// 一次进程树终止的证明结论（三处回收路径共用）。
pub struct TreeTerminationReport {
    pub tree_id: TreeId,              // 会话/脚本运行/驱动的稳定标识
    pub root_pid: Option<u32>,        // 无 pid 时为 None（spawn 失败）
    pub platform: Platform,           // Windows / Linux / MacOs / Other
    pub mechanism: TreeMechanism,     // JobObject / CgroupV2 / ProcessGroup / Taskkill / DirectChildOnly / None
    pub assigned_members: u32,        // 已知成员数（Job 计数或快照统计）
    pub requested_signal: TreeSignal, // Term / Kill / JobTerminate / CgroupKill
    pub grace_ms: u64,
    pub residual_pids: Vec<u32>,      // 未收敛成员（身份已核对）
    pub proof_kind: ProofKind,        // CommandSuccess / LeaderExited / MembersObservedGone / KernelContainerEmpty / Unverified
    pub degraded_reason: Option<DegradedReason>,
    pub elapsed_ms: u64,
    pub escape_suspected: u32,        // 疑似逃逸成员数（有标记但容器不匹配）
}
```

### 11.2 透出边界

- 协议层**新增** `PtySessionSnapshot` 的可选字段（`serde(default)`），不改既有字段；`PtyExitStatus`（`crates/soxu-protocol/src/pty.rs:225-229`）不动。
- `PtyShutdownReport`（定义 `pty/mod.rs:154-161`，`unconfirmed` 于 `:766` 填充）保留 `unconfirmed: Vec<String>`，**新增** `proofs: Vec<TreeTerminationReport>`，避免破坏既有消费者。
- 日志：沿用 `tracing`，必带 `pty_id`/`run_id`、`proof_kind`、`residual_pids`、`elapsed_ms`、`degraded_reason`；不打印环境变量值。

### 11.3 验收指标

| 指标 | 目标 | 采集方式 |
| :--- | :--- | :--- |
| 成员级证明覆盖率 | Windows/Linux ≥ 95% 终止事件为 E2/E3；macOS ≥ 80%（会话级） | 统计 `proof_kind` 分布 |
| 未收敛率 | 正常 shell/短会话/派生孙进程 ≤ 0.1% | `proof_kind = unverified` 占比 |
| 假阳性「残留」 | 0（僵尸不计残留） | 用例交叉断言 |
| 关停时长 | `shutdown` 不超过既有 `grace` + 每会话 `grace_ms`（不因枚举而线性放大） | 计时断言，参照 `pty/mod.rs:738-770` 的并发关闭 |
| 100 次开关零残留 | 100/100 | §12 用例 |

---

## 12. 测试矩阵

| # | 用例 | Windows | Linux | macOS | 是否必须真机 CI |
| :--- | :--- | :--- | :--- | :--- | :--- |
| T1 | 正常 shell：close → 无残留 | Job 计数 0 | 会话成员空 | 组空 | ✅ `windows-latest`、`ubuntu-24.04` |
| T2 | 派生孙进程（`cmd /c` 链 / `sh -c 'sleep &'`） | 孙进程被 Job 收走 | 组内成员被收 | 组内成员被收 | ✅ 双平台 |
| T3 | 孙进程逃逸（`setsid`/`start /b`） | 若未开 breakaway：不可能逃逸（断言指派人失败路径） | 逃逸成员列为 `escape_suspected` | 能力上限：不承诺 | ✅ Linux（Windows 只断言不逃逸） |
| T4 | 进程已在 Job 内/拒绝嵌套 | `nested_job_rejected` 降级 | n/a | n/a | ✅ Windows（可用 `Start-Job` 构造宿主 Job，未实测） |
| T5 | 权限拒绝：跨用户/受保护进程 | `assign_denied` 降级 | `EPERM` → 残留 | 同 | ✅ Windows + Linux |
| T6 | 极短会话（spawn 后立即 close） | 竞态窗口内无残留或显式 `unverified` | 同 | 同 | ✅ 双平台 |
| T7 | 100 次开关 | 100/100 无残留、句柄不泄漏（Job 计数回落） | 无残留进程、无僵尸累积 | 同 | ✅ 双平台（CI 内做 100 次，短链路） |
| T8 | daemon 强杀（`TerminateProcess` / `SIGKILL`） | Job 语义终止成员 | 不保证（无内核容器）→ 必须报 `unverified` 语义（下次启动扫描） | 不保证 | ✅ Windows 必须；Linux 断言「不承诺」 |
| T9 | PID 复用 | 身份不匹配不误杀（可用 Job 成员身份构造） | `(pid, start_time)` 不匹配不误杀 | 同 | ⚠️ Linux 可用合成快照单测；Windows 真机难构造 → 以单测覆盖判定逻辑 |
| T9b | 终止前快照 ↔ 计数双判据 | 计数 0 但快照有后代 → `snapshot_residual`；快照失败 → `snapshot_unavailable`（均不得产出 E3） | 单测同构 | 单测同构 | ✅ Windows 真机 + 三平台单测（`cargo test -p soxu-core process_`） |
| T9c | 脚本域每 run Job | `stop` 后 E3（计数 0 + 快照无后代），孙进程被独立探针确认消失；`SOXU_TREE_JOB=off` 只报 E0 | n/a | n/a | ✅ Windows 真机 |
| T10 | 进程表不可读 | Job 路径不依赖进程表 | 注入读取失败 → 不信号 + `unverified` | 同 | ⚠️ 单测（故障注入） |
| T11 | `D` 状态/僵尸 | n/a | `D` → `uninterruptible`；`Z` 不算残留 | 同 | ⚠️ Linux 难稳定构造 `D`，以单测覆盖判定；`Z` 可构造 |
| T12 | cgroup v2 可用性 | n/a | 有委派时 E3；无委派 `cgroup_unavailable` | n/a | ⚠️ 仅在容器/CI 有委派时跑，默认跳过并显式标记跳过原因 |

CI 原则（沿用 `docs/dev/ci-and-testing-architecture.md` 的分平台矩阵思路）：**T1/T2/T7 为阻塞门禁**；T3/T4/T5/T8 至少在 `windows-latest` 与 `ubuntu-24.04` 各跑一次；T9–T12 用单测/故障注入覆盖，不要求长跑。

---

## 13. 回滚方案与兼容性

| 维度 | 方案 |
| :--- | :--- |
| 特性开关 | `SOXU_TREE_PROOF=off` 关闭证明层新语义（退回 E0 日志）；`SOXU_TREE_JOB=off` 关闭 Windows Job；`SOXU_TREE_CGROUP=on` 显式开启 cgroup（默认关） |
| 依赖隔离 | `win32job` 只在 `[target.'cfg(windows)'.dependencies]`；`sysinfo` 为跨平台可选依赖。任一 crate 撤除只影响对应 `cfg` 分支 |
| 版本成本 | `win32job` 2.1.0 依赖 `windows ^0.62`，与本仓 `Cargo.lock` 已有 `windows 0.62.2`（`Cargo.lock:7610-7611`）同线，**不新增 `windows` 大版本**；`sysinfo` 最新稳定 0.40.4，锁文件已有 0.31.4 传递依赖（`Cargo.lock:6385-6386`），升级需独立验证 |
| 协议兼容 | 只增字段（`serde(default)`），旧客户端忽略；`PtyExitStatus`、`ReapOutcome` 语义不变 |
| UI 兼容 | 桌面/PWA 不新增必需字段；「未收敛」沿用既有 `Failed`/`unconfirmed` 呈现，后续可选增强 |
| 回退顺序 | 关 `SOXU_TREE_JOB` → Job 路径消失、自动落回 D（`taskkill /T` + 快照）；再关 `SOXU_TREE_PROOF` → 回到当前行为 |
| 风险 | daemon 整体 Job（A）一旦建错（例如把 daemon 放进用户已有的严格 Job 并设 `KILL_ON_JOB_CLOSE`），daemon 退出会连带杀掉同 Job 的其他进程；因此 A 必须使用**独立匿名 Job + 不可继承句柄 + 只在 daemon 生命周期内保活**，并把「指派失败」处理为可降级而非致命 |

---

## 14. 开放问题与需用户裁决项

| 编号 | 问题 | 影响 | 建议裁决 |
| :--- | :--- | :--- | :--- |
| D1 | 是否接受 B 方案的「建时竞态窗口」（spawn 到 assign 之间派生的后代可能不在 Job）？ | 决定 M2 能否以 `win32job` 收口，或必须先做 C | 建议：**接受 B 作为 M2 收口**，同时以「E3 + 最后一次快照」双重判据兜住；C 另立任务（§8.2） |
| D2 | 是否为 C（创建时入 Job）立项？两条路径：上游 `portable-pty` PR，或新增受审计 crate | 需要契约/依赖 PR，工期最长 | 建议：**先提上游 PR**（改动面集中在 `procthreadattr.rs`），失败再评估自有 crate |
| D3 | 是否引入 `sysinfo`？版本取 0.40.4 还是沿用锁文件 0.31.4 | Linux/macOS 成员枚举的可用性与 `process_group`/`session` 能力 | 建议：**新增显式依赖并取最新稳定 0.40.4**（遵循「最新稳定版优先」），并为其单独跑一次 `check-all` |
| D4 | macOS 是否接受「只到会话/组级证明」？ | 影响「收敛」在 macOS 的宣称边界 | 建议：**接受**，并在观测字段中显式标注能力上限 |
| D5 | 是否启用 Linux cgroup v2 可选路径（`SOXU_TREE_CGROUP`）？ | 唯一能拿到 E3 的 Unix 方案，但需委派检测 | 建议：**实现但默认关闭**，有委派时自动升级并在指标中区分 |
| D6 | 「未收敛」的对外语义：保持 `Failed`（现状，`pty/session.rs:311-325`）还是新增独立状态？ | 影响协议与 UI | 建议：**保持既有状态机**，仅新增证明字段与 `residual_pids`，不改状态枚举 |
| D7 | 默认 `grace_ms` 是否沿用 5 s（`backend.rs:23`、`runner.rs:35`）？ | 关停时长与「未收敛」误报率 | 建议：**沿用 5 s**，终止信号升级的另一 5 s 另计（总上限 10 s），并写入指标 |
| D8 | 驱动域是否全面接入（当前只有 Antigravity，`process.rs:140-141`）？ | 6 类原生 CLI 的后代回收 | 建议：**全面接入**，与 P1 同期先统一证明类型，P2/P3 期间按平台接机制 |

---

## 15. 证据表

### 15.1 Soxu 实测（当前检出）

| 事实 | 位置 |
| :--- | :--- |
| 工作区禁止 unsafe | `Cargo.toml:54-55`（`[workspace.lints.rust] unsafe_code = "forbid"`） |
| PTY 模块说明「系统调用面收敛到受审计跨平台 crate」 | `crates/soxu-daemon/src/pty/backend.rs:1-6` |
| 终止窗口与轮询 | `crates/soxu-daemon/src/pty/backend.rs:23`、`:25` |
| `terminate` 以 `tree_terminated` 短路成功 | `crates/soxu-daemon/src/pty/backend.rs:153-176`（关键分支 `:163-166`） |
| `terminate_process_tree` 证据边界自陈 | `crates/soxu-daemon/src/pty/backend.rs:200-224`（`:204-205`） |
| `command_for_tree` 两平台命令 | `crates/soxu-daemon/src/pty/backend.rs:226-257` |
| 控制面 trait（无证明字段） | `crates/soxu-daemon/src/pty/mod.rs:105-118` |
| 关停 `unconfirmed` 仅会话级 | `crates/soxu-daemon/src/pty/mod.rs:738-770`（`:766`） |
| 会话 close 把终止错误降级为 `Failed` | `crates/soxu-daemon/src/pty/session.rs:305-330`（`:311`） |
| 脚本回收窗口/五态 | `crates/soxu-daemon/src/scripts/runner.rs:35`、`:82-89`、`:935-968` |
| 脚本 reaper | `crates/soxu-daemon/src/scripts/runner.rs:1047-1097` |
| 驱动域只对 Antigravity 装 reaper | `crates/soxu-drivers/src/process.rs:140-141` |
| 驱动 reaper 与 Unix 组 | `crates/soxu-drivers/src/process.rs:225-271`（`:233`、`:259`） |
| PTY 快照无证明字段 | `crates/soxu-protocol/src/pty.rs:225-241` |
| 已有 `windows 0.62.2` / `sysinfo 0.31.4`（均无直接使用） | `Cargo.lock:7610-7611`、`:6385-6386` |
| `portable-pty` 依赖与理由注释 | `crates/soxu-daemon/Cargo.toml:19-20` |
| 既有纪律「超时只能声称回收直接子进程」 | `docs/ops/LESSONS.md:131` |
| 本议题在上游计划中的状态（M3「待设计」） | `docs/dev/memory-safety-plan-2026-11-29.md:15`、`:77-83` |

### 15.2 `portable-pty` 0.9.0（本地 registry 源码，实测）

| 事实 | 位置 |
| :--- | :--- |
| `Child::as_raw_handle`（Windows-only）存在 | `src/lib.rs:142-145` |
| `WinChild` 持有 `OwnedHandle` 并实现 `as_raw_handle` | `src/win/mod.rs:21-23`、`:117-120` |
| Unix `pre_exec` 调用 `libc::setsid()` | `src/unix.rs:257` |
| Master 侧 `process_group_leader()`（`tcgetpgrp`） | `src/unix.rs:374-379`、`src/lib.rs:107` |
| ConPTY 属性列表容量固定为 1（仅伪控制台） | `src/win/psuedocon.rs:127-129`、`src/win/procthreadattr.rs:8-11`、`:43-61` |

### 15.3 参考项目（索引 + 源码）

| 事实 | 入口与位置 |
| :--- | :--- |
| `terminateWithTreeKill` 四态与信号升级 | CodeGraph `explore` 命中 `paseo/packages/server/src/utils/tree-kill.ts:32`、`:56`；源码 `:32-62` |
| 进程表快照 + 出生时间 + 环境标记 + `closing` 记录重试 | 源码 `paseo/packages/server/src/terminal/terminal-worker-reaper.ts:30-58`（注释）、`:73`（异常类）、`proveTerminalMember`（环境标记三值判定） |
| `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + 当前进程指派 + `OnceLock` 缓存 | CodeGraph 命中 `padu/crates/padu-core/src/command_env.rs:96`；源码 `:96-190`；AOCI 条目 `padu/aoci.code.txt:930`（`command_env.rs[RG8L]`） |
| Unix 先 `kill(pid)` 再 `kill(-pid)` | 源码 `padu/crates/padu-core/src/terminal.rs:170-190` |
| cgroup v2 租约 / `cgroup.kill` / `populated` | CodeGraph 命中 `t3code/packages/provider-acp/src/server/AcpSessionRuntime.ts:222`（`terminateLinuxCgroupLease` 调用链）；源码 `:222-440` |
| Windows「leader 消失不能证明后代退出」 | 源码 `t3code/packages/provider-acp/src/server/AcpSessionRuntime.ts:1043-1085` |
| win32 关闭 `detached` | 源码 `t3code/packages/provider-acp/src/server/AcpSessionRuntime.ts:1525-1560` |
| `kill(-pid)` 的 `pid <= 1` 防护 | 源码 `t3code/packages/provider-core/src/server/processGroup.ts:1-8` |

> t3code 根为**源码快照**（无 `.git`、无 `aoci.txt`/`.aoci`，实测），其结论只作源码证据，不声称 AOCI 认知校验通过、不声称有可核验 commit。

### 15.4 官方文档与 crate

| 主题 | 来源 |
| :--- | :--- |
| Job Objects 语义、子进程默认入 Job、breakaway 限制、`TerminateJobObject`、`KILL_ON_JOB_CLOSE` | https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects |
| `AssignProcessToJobObject`（权限、已在 Job 时的嵌套要求、Win7 及更早 `ERROR_ACCESS_DENIED`） | https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-assignprocesstojobobject |
| 嵌套 Job（层级构造顺序、终止级联） | https://learn.microsoft.com/en-us/windows/win32/procthread/nested-jobs |
| `JOBOBJECT_BASIC_PROCESS_ID_LIST`（含嵌套子 Job 成员；`NumberOfAssignedProcesses`/`NumberOfProcessIdsInList`） | https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_process_id_list |
| `QueryInformationJobObject` | https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-queryinformationjobobject |
| `PROC_THREAD_ATTRIBUTE_JOB_LIST` 存在性 | https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute |
| `kill(2)`（负 pid = 进程组、`EPERM`/`ESRCH`、僵尸） | https://man7.org/linux/man-pages/man2/kill.2.html |
| `setsid(2)`（新会话 leader，`sid == pgid == pid`） | https://man7.org/linux/man-pages/man2/setsid.2.html |
| `/proc/pid/stat` 字段 (4) ppid / (5) pgrp / (6) session | https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html |
| cgroup v2 `cgroup.kill`、`cgroup.events` 的 `populated` | https://docs.kernel.org/admin-guide/cgroup-v2.html |
| `win32job` 2.1.0（`create*`/`assign_process(isize)`/`assign_current_process`/`query_process_id_list` 1024 上限/accounting） | https://crates.io/crates/win32job/2.1.0 ；https://docs.rs/win32job/2.1.0/ ；依赖 `windows ^0.62`（https://crates.io/api/v1/crates/win32job/2.1.0/dependencies） |
| `process-wrap` 11.0.0（`JobObject` 恒 `CREATE_SUSPENDED` 后指派再恢复；`JobObjectHandle::kill` = `TerminateJobObject`；`KillOnDrop`；Unix `ProcessGroup`/`ProcessSession`） | https://crates.io/crates/process-wrap/11.0.0 ；https://docs.rs/process-wrap/11.0.0/x86_64-pc-windows-msvc/process_wrap/std/struct.JobObject.html ；`.../struct.JobObjectHandle.html` |
| `sysinfo` 0.40.4（`group_id()`/`session_id()`/`start_time()`/`parent()`；Windows `group_id()` 恒 `None`；`refresh_processes`/`processes`） | https://crates.io/crates/sysinfo ；https://docs.rs/sysinfo/0.40.4/sysinfo/struct.Process.html |
| `pty-process` 0.5.4 无 job-object 特性（排除 C 的捷径） | `cargo info --registry crates-io pty-process`（实测） |
| `taskkill` 命令参考（`/T` 与退出码；**不作内核保证证据**） | https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/taskkill |

### 15.5 未实测项（明确标注）

1. Job 句柄默认不可继承 → 需真机 `Handle` 继承检查核对（§8.1）。
2. Windows 上「不开 breakaway 标志」时 `npm`/`cmd start`/`msys2` 等是否仍能正常工作 → 需 T3/T4 真机矩阵。
3. `sysinfo` 在 macOS 的 `session_id()` 实际可用性 → 需 macOS 单测。
4. `D` 状态进程的稳定构造方式 → 目前只承诺单测覆盖判定逻辑。
5. cgroup v2 委派在目标 Linux 发行版/CI 的可用性 → 需 `cgroup_unavailable` 实测比例。
6. 本文所有「证明等级」均为设计约定，**尚无代码实现**，不得作为运行时证据引用。
