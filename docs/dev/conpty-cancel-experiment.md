# Windows ConPTY 可取消读隔离实验（Soxu #252）

> 上游方案：`docs/dev/conpty-read-cancellation-plan.md`（#250 合入）。本文件只记录**隔离实验与实测证据**，不含产品实现。
> 实验代码位于 `scripts/experiments/conpty-cancel/`，不属于 workspace、不进入 `crates/**`、不改变任何产品依赖或 `unsafe_code = forbid`。

## 1. 结论（三选一）

**暂不接入。**

本轮既**没有**给出"进入实现 PR"的依据，也**没有**把 helper 方案推为下一步主路径：

1. **机制本身可用。** Windows 真机上，专用读线程在「取消早于读」与「读已阻塞后取消」两类时序下都能返回并 `join`；真实 ConPTY 三组对照（旧同步读 / 只释放端点 / 显式取消）在本机各 5 轮全部返回、全部 `join`，且三组都由 ConPTY 输出 reader 读到 PowerShell marker。
2. **但没有可审计的安全 Rust 封装。** `portable-pty 0.9.0` 的 `try_clone_reader()` 只返回 `Box<dyn Read + Send>`，没有取消能力；`conpty 0.7.0` 只有非阻塞开关；`cancelreader` 只覆盖 stdin；`windows-sys` / `windows` 需要 `unsafe`，与本仓库 `unsafe_code = forbid` 冲突（§5）。
3. **关键前提仍未闭合。** 本机 **没有复现** #248 的"E3 成立后仍卡读"现象，因此尚未定位触发条件；20 次 close + 20 次 shutdown 验收、故障注入、24H2 之前系统均未覆盖（§7）。

因此本轮把"取消原语可用"与"可以接线"分开记录，**不延长 `PTY_PUMP_JOIN_GRACE`、不清空 `unconfirmed` / `timed_out`、不伪造 join 成功**。后续优先级：先推动上游提供安全取消接口；上游不可行时再评独立 helper（§8）。

## 2. 实验环境

| 项 | 值 |
| :--- | :--- |
| OS | Windows 11（`ProductName` 注册表值仍为 Windows 10，按 build 判定），build `26300.10075`，DisplayVersion `26H2` |
| 架构 | AMD64，64 位进程 |
| PowerShell | 7.6.9（Core），file version 7.6.9.500 |
| 运行时 | .NET 10.0.14（`Add-Type` 编译实验夹具） |
| ConPTY 来源 | 系统 `CreatePseudoConsole` / `ClosePseudoConsole`（Kernel32 / ConDrv）；`System32` 下**没有** `conpty.dll` 旁加载文件，`OpenConsole.exe` 亦不存在 |
| 链环境 | 项目 `mise.toml`：Rust 1.99.1、Node 26.13.1、pnpm 12.21.0；实验本身不编译 Rust |

实验**只**在本机匿名同步管道与真实 ConPTY 上运行，不加载 `portable-pty`。实验用 `OpenThread(THREAD_TERMINATE)` 从 TID 打开线程句柄，产品路径需要持有真实线程句柄（见 §6）。

## 3. 方法

### 3.1 隔离层级

| 阶段 | 夹具 | 隔离目的 |
| :--- | :--- | :--- |
| 1 | `src/PipeCancelLab.cs` | 只验证读原语：`CreatePipe` + 专用读线程 + `CancelSynchronousIo`，排除 ConPTY、子进程与终端语义 |
| 2 | `src/ConPtyCancelLab.cs` | 真实 ConPTY + `pwsh` 负载，三组关闭路径对照 |

`CreatePipe` / `CreateProcess` / `ReadFile` 等句柄一律用 `SafeFileHandle` / `SafeHandleZeroOrMinusOneIsInvalid` 子类持有，`finally` 中显式 `Dispose`；不依赖 `CloseHandle` 裸值重复关闭。

### 3.2 两类取消时序的定义

- **时序 A（取消早于读）**：读线程停在「检查持久停止标志」与「调用 `ReadFile`」之间的闸门。此时取消必然找不到匹配请求，必须由持久停止标志覆盖这次读。
- **时序 B（读已阻塞后取消）**：读线程已调用 `ReadFile` 并阻塞（由「线程存活 + 未返回 + 等待窗口」推断），此时取消应使读返回 `ERROR_OPERATION_ABORTED`。

> 边界：B 的"已进入内核读"是**时间窗推断**，没有 ETW / 栈回溯证明。`CancelSynchronousIo` 返回成功也只表示请求已发出，不表示读被中止（§4.2 C3 直接证伪了这一点）。

### 3.3 真实 ConPTY 三组

| 组 | 关闭序列 |
| :--- | :--- |
| `legacy-sync-read` | 终止子进程 → 关闭输入 writer → **不取消**，等 5 s 观察读线程 |
| `release-endpoints-only` | 终止子进程 → 关闭输入 writer → `ClosePseudoConsole` → **不取消**，等 5 s |
| `explicit-cancel` | 置持久停止标志 → `CancelSynchronousIo` → `join` → 终止子进程 → `ClosePseudoConsole` |

每组在**独立 PowerShell worker 进程**中运行 5 轮，避免上一组 HPCON 析构或未回收读线程污染下一组；worker 自带 30 s 看门狗，驱动侧再加 180 s 外部超时。挂起也会产出部分结果文件，而不是静默丢失。

## 4. 结果

两轮完整运行（`.gitignore` 忽略的 `results/` 目录，可用 §9 命令重放）：
- 管道：`run-20261130-035742-846`
- ConPTY：`run-20261130-035839-942`

### 4.1 匿名同步管道：两类时序

| 用例 | 观测 | 结论 |
| :--- | :--- | :--- |
| A 取消早于读 | `CancelSynchronousIo` 返回 `FALSE` + `ERROR_NOT_FOUND(1168)`；放行闸门后读线程 `ReadCalls = 0`；线程退出并 `join`（≤1 ms） | 早到的取消不会丢失，由持久停止标志覆盖，**没有**进入 `ReadFile` |
| B 读阻塞后取消 | `cancel-enter` 早于 `read-return`；读返回 `FALSE` + `ERROR_OPERATION_ABORTED(995)`；线程退出并 `join`（≤1 ms） | 在途同步读可被唤醒返回；因果仍是推断（读返回时间戳早于 API 返回时间戳，见下） |
| A2 早取消 + 停止标志 | 同 A：`ERROR_NOT_FOUND`，`ReadCalls = 0`，已 `join` | 重复确认 A 的语义 |

B 的原始时间戳（同一轮，单调毫秒）：

```text
+983.208ms  thread  ReadFile-enter call=#1
+1235.982ms cancel  in-flight CancelSynchronousIo-enter
+1236.017ms thread  ReadFile-return call=#1 ok=0 bytes=0 err=ERROR_OPERATION_ABORTED
+1236.027ms cancel  in-flight CancelSynchronousIo-return ok=1 err=ERROR_SUCCESS
+1236.355ms join    B Thread.Join-return joined=True alive=False
```

读返回（1236.017 ms）**早于** `CancelSynchronousIo` 返回（1236.027 ms）。这说明"取消请求发出后读被打断"与"读因其他原因返回"在同一次采样里无法区分，因此只写**时间窗与错误码一致**，不写 ETW 级因果证明。

### 4.2 对照场景

| 用例 | 观测 | 结论 |
| :--- | :--- | :--- |
| C1 写端关闭后的读 | writer `Dispose` **先于**闸门放行完成；随后 `ReadFile` 返回 `FALSE` + `ERROR_BROKEN_PIPE(109)` | 匿名管道的 EOF 在 Win32 层是**破管错误**，不是 `TRUE + 0`；`filedescriptor 0.8.3` 正是把 109 映射为 `Ok(0)`。本夹具没有观测到 `TRUE + 0` |
| C2 有数据 | 写入 15 字节，读到 15 字节（`ok=1`） | 数据路径正常，无越界 |
| C3 数据与取消竞争 | 12 轮交替顺序：**读被中止 10 轮，数据胜出 2 轮**；API 成功 11 次、实际中止 10 次 | **`CancelSynchronousIo` 成功 ≠ 读被中止**。其中 1 轮 API 返回成功、但该次 `ReadFile` 仍正常取得 15 字节：属于**数据胜出、取消未生效**的合法竞态终态 |
| C4 重复关闭 | 同一 `SafeFileHandle` 连续 `Dispose` 两次 | 幂等，只触发一次底层释放；不对已释放的裸句柄再次 `CloseHandle` |
| C5 取消后不得重入 | 读返回 995，`ReadCalls` 恒为 1，已 `join` | 持久停止标志阻止取消后重新进入 `ReadFile` |

C3 的两种终态都是合法的，不能只保留"中止"一侧。产品侧若接入，必须把"数据胜出"当作正常路径处理，而不是当作取消失败。

### 4.3 真实 ConPTY 三组（每组 5 轮）

| 组 | marker | 读终态 | join | 5 轮句柄（GC 后绝对值） |
| :--- | :--- | :--- | :--- | :--- |
| `legacy-sync-read` | 5/5 `True` | `ERROR_BROKEN_PIPE(109)` 5/5 | 5/5 | 545, 545, 545, 545, 545 |
| `release-endpoints-only` | 5/5 `True` | `ERROR_BROKEN_PIPE(109)` 5/5 | 5/5 | 543, 543, 543, 543, 543（第 4 轮复核点 544） |
| `explicit-cancel` | 5/5 `True` | `ERROR_OPERATION_ABORTED(995)` 5/5 | 5/5 | 538, 538, 538, 538, 538（第 4 轮复核点 539） |

`marker` 指在 ConPTY 输出管道中读到 PowerShell 打印的 `SOXU252-CONPTY-READY`，用于证明负载确实通过伪控制台执行，而不是仅创建了 HPCON。

时间线摘录（`explicit-cancel` 单轮）：

```text
+366.341ms reader  marker-seen
+390.093ms cancel  CancelSynchronousIo-enter attempt=#1
+390.520ms reader  ReadFile-return call=#3 ok=0 bytes=0 err=ERROR_OPERATION_ABORTED
+390.524ms cancel  CancelSynchronousIo-return ok=1 err=ERROR_SUCCESS
+390.942ms join    reader Thread.Join-return joined=True alive=False
+392.497ms child   TerminateProcess-return ok=True
+407.512ms conpty  ClosePseudoConsole-return (0.31ms)
```

`ClosePseudoConsole` 在本机 0.25–0.56 ms 返回，未见旧版系统的阻塞析构。

**与 #248 的差异必须记录**：本轮 `legacy-sync-read` 组在"终止子进程 + 关闭输入"后读线程自行返回 `ERROR_BROKEN_PIPE` 并 `join`，**没有复现** #248 记录的"E3 成立后仍卡读、手 drop master 后 30 s 未见 EOF"。本轮只在终止子进程后关输入，没有重放 #248 的完整 master/HPCON 生命周期与 30 s 观察窗，因此**不能据此否定 #248**，只能说本机这一最小路径不卡。

### 4.4 资源计数

- **匿名管道**：每个用例在 `finally` 释放全部 `SafeFileHandle` 后，`GC.Collect + WaitForPendingFinalizers + 250 ms` 复核，句柄增量恒为 **0**，线程增量恒为 **0**。
- **ConPTY**：同一 worker 进程内连续 5 轮，**绝对句柄数**在首轮后固定（545 / 543 / 538），**没有逐轮累积**；第 4 轮出现 +1 的复核点抖动，随后回到同一绝对值。
- **首轮一次性增量**：ConPTY 首轮相对进程基线有 **+6**（之后每轮 `before → after` 为 +3，绝对值不变）。该 +6 在 250 ms / 1000 ms / 2000 ms 三次复核中**不回落**，本轮未定位到具体对象，按"未定位的一次性增量"记录，不写成"句柄全部回落"。
- 未做的事：没有 daemon 真实进程内的句柄/线程快照交叉核对，没有逐对象配对的创建/关闭事件。

## 5. 安全封装与上游接口审查

查询方式：`cargo info -q --registry crates-io <crate>`（实时版本）+ 本机 registry 源码 + docs.rs 公开签名。

| 候选 | 版本 / 许可 | 公开 safe 能力 | 判定 |
| :--- | :--- | :--- | :--- |
| `portable-pty` | 0.9.0 / MIT（`Cargo.lock` 已锁，crates.io 当前稳定版） | `try_clone_reader(&self) -> Result<Box<dyn std::io::Read + Send>, Error>`；源码中**没有** `CancelSynchronousIo` 或取消相关符号 | **否决**：不暴露 Windows 读句柄、关闭方法或取消令牌 |
| `filedescriptor` | 0.8.3 / MIT | `impl io::Read for FileDescriptor` 走同步 `ReadFile`，破管映射 `Ok(0)` | **否决**：无法把同步读变成可取消读 |
| `conpty` | 0.7.0 / MIT | `PipeReader::set_nonblocking` 只切换非阻塞模式；`impl Read` 仍是阻塞读；无 `cancel` API | **否决（可改造）**：改非阻塞轮询会改变泵语义（轮询节奏、CPU、与 sink 背压耦合），不是安全取消封装 |
| `cancelreader` | 0.2.0 / MIT | Windows 侧针对 stdin / `CONIN$` 的取消读 | **否决**：不覆盖匿名输出管道 |
| `windows-sys` | 0.61.2 / MIT OR Apache-2.0 | 直接导出 `CancelSynchronousIo`，调用点必须 `unsafe` | **否决**：与工作区 `unsafe_code = forbid` 冲突 |
| `windows` | 0.62.2 / MIT OR Apache-2.0 | 同上，`CancelSynchronousIo` 仍为 `unsafe` 调用 | **否决**：同上 |
| `pty-process` | 0.5.4 / MIT | 面向"把命令挂到 pty 上"的 spawn/execute，无取消读入口 | **否决**：不提供读取消 |

**结论：本轮没有找到即插即用的合格安全封装。** 这正是"暂不接入"的第一条硬约束：需要 `unsafe`（本仓库禁止）或上游新增接口（属外部依赖变更，须单独 PR）。

## 6. 实验中的两个关键发现

### 6.1 父进程 std 句柄被重定向时，ConPTY 子进程会绕开伪控制台

首次三组实验全部 **`marker = False`**：ConPTY 输出管道只收到 16 字节初始 VT 序列（`ESC[?9001h ESC[?1004h`），而 PowerShell 的 marker 出现在**worker 自己的 stdout**。`CreatePseudoConsole` 返回 `S_OK`、`UpdateProcThreadAttribute` 返回成功、`STARTUPINFOEX.cb = 112`，属性链路表面完好。

根因是 Windows 的行为：当父进程的 stdin/stdout/stderr 已被重定向（管道、文件、CI 采集），`CreateProcess` 会让子进程继承这些句柄，而不是连到 `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` 指定的伪控制台。上游 [microsoft/terminal#15814](https://github.com/microsoft/terminal/discussions/15814) 记录了同类现象。

修复方式（仅实验夹具）：在 `CreateProcess` 调用**期间**把本进程三个 std 句柄置空，调用后恢复：

```csharp
SetStdHandle(STD_INPUT_HANDLE,  IntPtr.Zero);
SetStdHandle(STD_OUTPUT_HANDLE, IntPtr.Zero);
SetStdHandle(STD_ERROR_HANDLE,  IntPtr.Zero);
// CreateProcessW(... EXTENDED_STARTUPINFO_PRESENT ...)
// finally: 恢复原句柄
```

修复后三组各 5 轮 `marker` 全部为 `True`。

**对后续实现的直接含义**：如果 daemon 的 std 句柄被重定向（服务化、日志重定向、CI 采集都是常态），仅设置 `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` 不足以保证子进程进入伪控制台。接入前必须在 daemon 真实进程里验证这一点，否则"取消读"会作用在错误的端点上。

### 6.2 `CancelSynchronousIo` 成功不等于读被中止

C3 的 12 轮里出现"API 返回成功、该次 `ReadFile` 仍正常取得数据"的样本。这是 Win32 的合法语义：取消请求只是排队，若读已完成则数据照常返回。任何接入方案都必须：

- 用**读终态**（`ERROR_OPERATION_ABORTED`）而不是 API 返回值判定"实际中止"；
- 把"数据胜出"当作正常路径，把已读到的末批数据交给解码器；
- 保留重启读前的持久停止标志检查，避免取消后重新进入读。

## 7. 证据边界与未覆盖范围

**已覆盖**：匿名同步管道的两类取消时序与 6 组对照；真实 ConPTY 三组 × 5 轮；`marker` 负载证明；句柄 GC 后复核；两组独立运行重放。

**未覆盖（接入前必须补）**：

1. **daemon 真实进程内的 20 次 close + 20 次 shutdown**。本轮只有单组 5 轮，且不在 daemon 内，不能替代方案 §7 的 20+20 报表。
2. **故障注入**：拒绝 `THREAD_TERMINATE` 权限、持续 `ERROR_NOT_FOUND`、慢 sink、UTF-8 跨片、回收队列满、读线程注册失败、探针保活。
3. **Windows 24H2 之前系统**。本轮只有 build 26300；旧版 `ClosePseudoConsole` 可能无限等待，需单独对照。
4. **ETW / 栈回溯因果证明**。当前"读已在内核"仅为时间窗推断。
5. **#248 现象的稳定复现**。本轮最小路径不卡，触发条件未定位。
6. **多机器 / CI 真机**。只在单台本机验证。
7. **上游修复追踪**。未检索 `wezterm/wezterm` 全部分支与提案，只确认已发布版本无此接口。

## 8. 回滚方案与后续路径

**回滚成本为零**：全部实验位于 `scripts/experiments/conpty-cancel/`，删除目录即完全回滚；未改 `crates/**`、`Cargo.toml`、`Cargo.lock`、协议、`apps/**`、`design-system/**` 或任何默认运行路径。

**后续路径（按优先级）**：

1. **推动上游接口**：让 `portable-pty`（或等价上游）提供安全的"读句柄 + 取消端"接口；Soxu 只调用 safe API。这是唯一不引入产品 `unsafe` 的进程内方案。
2. **上游不可行时再评独立 helper**：helper 独占 PTY 端点与读线程，父进程通过有界 IPC 传输出，失败时结束 helper 进程。代价是每会话多一个进程与协议。
3. **在此之前保持现状**：继续用 5 s `PTY_PUMP_JOIN_GRACE` 与 `unconfirmed` / `timed_out` 证据分层，不制造"已解决"的假象。

若未来接入，最小验收门槛是：本文件的 A/B 两时序 + C1–C5 对照 + ConPTY 三组 + 20+20 全部通过，且 daemon 场景下 `marker` 可观测。

## 9. 复现命令

```powershell
# 工作树环境（先执行一次）
pwsh -NoProfile -File scripts/setup-worktree.ps1

# 只跑匿名同步管道（两类时序 + 对照）
pwsh -NoProfile -File scripts/experiments/conpty-cancel/run-experiment.ps1 -Phase pipe

# 只跑真实 ConPTY 三组（每组独立 worker，默认 5 轮）
pwsh -NoProfile -File scripts/experiments/conpty-cancel/run-experiment.ps1 -Phase conpty -Repeat 5

# 全部
pwsh -NoProfile -File scripts/experiments/conpty-cancel/run-experiment.ps1 -Phase all
```

输出写入 `scripts/experiments/conpty-cancel/results/run-<时间戳>/`（已被 `.gitignore` 忽略）：`environment.json`、`pipe-cancel.json`、`conpty-cancel.json`、`summary.json`。

单组手工重放（便于定位某一组）：

```powershell
pwsh -NoProfile -File scripts/experiments/conpty-cancel/run-conpty-worker.ps1 `
  -Group explicit-cancel -OutputPath .\out.json -WaitMs 5000 -Repeat 5
```

## 10. 参考项目使用与回退

参考根均在主检出的 `.refs/<项目>`。本轮**未**初始化、重建、同步或复制任何参考索引；参考 AOCI 只做定向 `aoci_get_entries`（非完整认知，未通过 Attestation），CodeGraph 一律显式 `--path`。

| 来源 | 实际入口 | 采用点 | 限制 |
| :--- | :--- | :--- | :--- |
| paseo `7bcd598` | AOCI `aoci_rules` + `aoci_get_entries(paths=[...])` 返回**未收录**；CodeGraph `query retryUnconfirmedTerminalCleanup --path .../.refs/paseo` → `packages/server/src/terminal/terminal-worker-reaper.ts:114`；源码核对 `utils/tree-kill.ts:19` | "关闭超时 / 未确认"单列，`kill-timeout` 是独立终态，不并入成功 | 目标文件未被 AOCI 收录；CodeGraph 状态提示有漂移，行号已在源码复核。Node 进程退出不能证明 Win32 读完成 |
| padu `fbe97a3` | AOCI `aoci_get_entries` 命中 `command_env.rs[RG8L]`；CodeGraph `query init_job_object_for_process_tree --path .../.refs/padu` → `crates/padu-core/src/command_env.rs:143` | "顶层生命周期持有内核句柄、关闭即回收"的责任归属 | 不复制其 `unsafe` Win32 调用；Job 不能取消某个线程的读 |
| codeg `028d30e` | CodeGraph `query finish_terminal_reader --path .../.refs/codeg` → `src-tauri/src/terminal/manager.rs:1071`；源码核对 `:537`、`:983`、`:1028` | 同一代 reader 的迟到收尾防护（`Arc::ptr_eq` 比对 scrollback） | AOCI 未收录该文件；该实现仍是同步读，不能作为取消证据 |
| t3code 源码快照 | 仅在该参考根 `rg`：`ProcessLauncher.ts:137`（`process.kill(-pid)`）、`agentScope.ts`（`cgroup.events` 的 `populated`）、`SpawnWorker.ts:505`（`taskkill /T /F`） | 进程组 / cgroup / 直杀各自对应不同证据边界，直杀 child 只是有限降级 | 无 Git、无 AOCI；**未**使用可能误绑父仓的 CodeGraph。这些机制都不取消 daemon 的同步读 |

**回退记录**：paseo 与 codeg 的目标文件在 AOCI 中未收录，按任务书回退为源码 + CodeGraph 行号核对；t3code 按约束只做窄范围 `rg`。本轮没有把读取 `aoci.txt` 冒充完整认知验证。

## 11. AOCI 交接说明

本工作树的 `aoci_overview` 完整交付时被宿主截断（第 1/9 块返回后即停止），因此本轮**没有**完成 AOCI 完整认知验证，也**没有**调用 `aoci_maintain` 或提交任何条目更新。按主控裁决，AOCI 收尾与索引维护交由主控处理；本文件与 PR 不以"索引已校验"为前提。
