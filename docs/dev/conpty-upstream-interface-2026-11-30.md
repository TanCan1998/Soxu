# Windows ConPTY 读泵上游接口与 helper 取舍（Soxu #245）

> 调查截止：2026-11-30。本文只裁决上游接口与实现路径，不改产品代码，不改变 `PTY_PUMP_JOIN_GRACE`，不清空 `unconfirmed` / `timed_out`，不引入产品 `unsafe`。

## 1. 结论摘要

**推荐 A：向 `wezterm/wezterm` 提交安全 reader 取消接口提案，并在上游接受且经 Windows 验收前保持 Soxu 现状。** 具体实现应让 ConPTY 子系统继续使用同步端点，同时让宿主持有的输出读端使用 overlapped I/O；上游在内部负责 `OVERLAPPED`、事件、缓冲及取消后完成通知，向 Rust 调用者暴露具备明确完成语义的安全取消/关闭能力。不要向调用方暴露可自行关闭的裸 HANDLE。

这条路最贴合 `portable-pty` 的职责边界，避免每个 Soxu 会话增加进程和 IPC，也可将 FFI/`unsafe` 封装留在维护 PTY 后端的上游。其可行性仍须由上游确认：Microsoft 的 ConPTY 两个端点必须支持同步 I/O 的契约意味着，不能直接把当前交给 ConPTY 的端点改为 overlapped；需要重新设计一侧为同步 client、另一侧为 overlapped named-pipe server 的配对，并证明建连、继承及取消生命周期正确。若上游无法接受这类管道重构，下一步再独立建 helper Issue 评估，不提前做 helper 实现。

**对 #245 的建议：保持 OPEN，等待上游对接口提案作出回应；不要现在拆 helper 实现 Issue，也不要关闭 #245。** 提案已于 2026-11-30 提交为 [wezterm/wezterm#8418](https://github.com/wezterm/wezterm/issues/8418)。若上游拒绝、长期无可执行反馈，或验证证明 overlapped 端点设计不成立，再把 helper 设计与实现拆成独立 Issue，由新证据触发裁决。

本地隔离实验的结论仍有效：取消 API 成功不等于读已被中止；12 轮竞态中出现 1 轮 API 成功而读仍返回 15 字节。真实 ConPTY 三组各 5 轮 marker 均命中并 join，但没有重现 #248 的卡读路径。因此当前证据支持继续保持 `unconfirmed` / `timed_out` 的真实语义，不能据这批样本宣称问题已解决。

## 2. 上游现状与证据

### 2.1 查询身份

- crates.io：`portable-pty 0.9.0`、`filedescriptor 0.8.3`、`conpty 0.7.0`、`cancelreader 0.2.0`。通过 `cargo info -q --registry crates-io <crate>` 核对版本与仓库来源；本机 registry 源码按任务书指定目录逐项检查。
- `wezterm/wezterm`：`main` 在 2026-11-29 为 `55770be5a95c7fc2ec08babb0574501e7da8f9ab`。下列行号均指该 commit 的源码：[`pty/src/lib.rs`](https://github.com/wez/wezterm/blob/55770be5a95c7fc2ec08babb0574501e7da8f9ab/pty/src/lib.rs)、[`pty/src/win/conpty.rs`](https://github.com/wez/wezterm/blob/55770be5a95c7fc2ec08babb0574501e7da8f9ab/pty/src/win/conpty.rs)、[`pty/src/win/pseudocon.rs`](https://github.com/wez/wezterm/blob/55770be5a95c7fc2ec08babb0574501e7da8f9ab/pty/src/win/pseudocon.rs)。注意文件名是 `pseudocon.rs`，不是旧文档中的拼写 `psuedocon.rs`。

### 2.2 reader、管道与关闭能力

| 证据 | 源码位置 | 观察 |
|---|---|---|
| `MasterPty` reader API | `portable-pty 0.9.0/src/lib.rs:87-102`；上游 main `pty/src/lib.rs:90-107` | `try_clone_reader` 返回 `Box<dyn Read + Send>`；没有取消 token、`close_reader` 或 reader join/completion API。`take_writer` 只管理输入 writer。 |
| ConPTY 管道配对 | `portable-pty 0.9.0/src/win/conpty.rs:13-43` | `Pipe::new()` 建立 stdin/stdout 管道，将 stdin 读端和 stdout 写端交给 `PsuedoCon::new`，master 保留 stdout 读端。 |
| reader 克隆 | `portable-pty 0.9.0/src/win/conpty.rs:46-50, 95-97`；上游 main `pty/src/win/conpty.rs:46-49, 145-149` | `try_clone_reader` 是对读句柄做 `try_clone` 并装进 `Read` trait object；不提供关闭原 reader 或取消在途读的接口。 |
| `filedescriptor` 句柄副本与关闭 | `filedescriptor 0.8.3/src/windows.rs:153-165, 176-210` | `Drop` 关闭**该 OwnedHandle 自身**；`try_clone` 通过 `DuplicateHandle` 得到另一个句柄。关闭一个副本不等于取消另一个副本上已经提交的同步读。 |
| 同步读取 | `filedescriptor 0.8.3/src/windows.rs:337-378` | 普通句柄使用 `ReadFile(..., lpOverlapped = NULL)`；`ERROR_BROKEN_PIPE` 映射成 `Ok(0)`。此实现没有 `CancelIoEx` 或完成端口路径。 |
| 匿名管道 | `filedescriptor 0.8.3/src/windows.rs:420-446` | `Pipe::new` 用 `CreatePipe`，不是可配置 overlapped 的命名管道创建器。不能将其现有 handle 标志原地变成 overlapped。 |
| `ClosePseudoConsole` | crates `portable-pty 0.9.0/src/win/psuedocon.rs:45-81`；上游 main `pty/src/win/pseudocon.rs:32-40, 71-81` | HPCON 的 `Drop` 同步调用 `ClosePseudoConsole`；没有 reader cancel 接口。ConPTY 本身是否关闭、管道 EOF 与宿主 reader 是否完成是不同事件。 |
| `cancelreader` 适用范围 | `cancelreader 0.2.0/src/windows.rs:1-15, 171-198` | 其可取消路径针对共享 stdin 的 `CONIN$`；输入不共享 stdin 句柄时退回 fallback，不能直接为任意 ConPTY 输出管道提供取消。该实现自身也包含 `unsafe` 封装，不能因此视为本项目已有合规 reader。 |
| `conpty` crate | `conpty 0.7.0/src/io/reader.rs:24-56, 99-113` | 有 blocking/nonblocking 读取差异，没有通用取消 reader 的公开 API；轮询会改变泵语义、CPU 与背压特征。 |

**截至 2026-11-30，以上 crate 与 `wezterm/wezterm` main 均无可由调用者使用的通用安全 reader 关闭/取消接口。** 本结论范围是指定发布 crate 与指定上游 commit；不是对所有未发布分支或外部 fork 的断言。

### 2.3 上游历史议题

- [Issue #8338](https://github.com/wez/wezterm/issues/8338)：说明 `portable-pty 0.9.0`（2025-02-11 发布）早于 Windows child kill 修复 `8afe0ad307`（2026-06-07）；它证明发布 crate 与 main 有能力差异，但讨论的是 `kill()` 返回值，**不是** reader 取消接口。
- [Issue #463](https://github.com/wez/wezterm/issues/463)：Windows 10 19042.746、`portable_pty 0.3.1` 的 `try_clone_reader()` EOF 卡住报告。它是 reader EOF/所有权问题的历史旁证，不证明今天版本有取消能力，也不证明其复现条件等同 Soxu #248。
- [PR #437](https://github.com/wez/wezterm/pull/437)：为 PTY spawn 出来的 child 加 `Sync`，不涉及 reader 关闭或取消。
- 对 `55770be...` 的 `MasterPty`、ConPTY 实现与 pseudo console Drop 路径检查未发现新增取消/关闭 reader API。

## 3. 候选矩阵

| 路径 | API 语义 | 改动面与 Windows 版本/竞态 | Unix、测试成本、`unsafe` 约束 | 回滚 |
|---|---|---|---|---|
| **A. 上游 overlapped named pipe + `CancelIoEx` / 完成通知** | 安全 API 表达“请求停止并等待/观察该 reader 的最终完成”；不能把 API 请求已发出当作读已中止。若读与取消竞争，数据可先完成，必须交付末批数据再终止；取消后不得新开读。句柄仅由上游所有者管理。 | 需要重做 Windows 输出端点：给 ConPTY 的 pipe client 仍保持同步，宿主持有的 server read 端以 `FILE_FLAG_OVERLAPPED` 建立；上游维护 `OVERLAPPED`、事件/IOCP、缓冲和取消后 drain。`CancelIoEx` 仅请求取消，已完成的操作仍可能成功，必须收割完成通知后才能释放 `OVERLAPPED` 与 buffer。命名管道/overlapped 支持较早 Windows 版本，但 ConPTY 本身从 Windows 10 1809 起；仍须在 24H2 前后验证 ConPTY 建连、关闭与竞态。主要风险是 ConPTY 同步端点契约、连接时序、取消与完成并发、句柄继承及旧系统 `ClosePseudoConsole` 阻塞。 | 对 Unix API 可提供默认“不支持”能力或保留现有 `Read` 路径，不应改变 Unix 后端。测试成本最高之一：管道夹具、真实 ConPTY、20+20、故障注入、旧系统、daemon 重定向 std handles 与 ETW。所有 Win32 `unsafe` 必须由上游安全封装；Soxu 仍 `unsafe_code = forbid`。 | Soxu 在独立适配层保留旧同步 reader 回退，按能力选择；删除适配层即可回退。不接受在 Soxu 中复制 HANDLE 或 FFI。上游 API 若破坏 trait 兼容性，则等新版本或引入仅 Windows 的可选扩展。 |
| **B. 每 PTY 一个 helper 进程** | helper 独占 PTY、读线程与 HPCON，通过有界 IPC 把输出交给父进程；父进程 kill helper 后等进程确认退出，OS 回收 helper 的线程与内核句柄。IPC 消息和最终状态需区分“数据传完”“helper 退出”“子进程树结束”。 | 新增 helper 可执行物、spawn/Job 管理、IPC framing、版本协商、重启/崩溃处理、输出背压与日志。强杀 helper 可以回收 helper 内同步读线程，但不自动证明 PTY 子进程树退出；需让 helper 与 PTY 子进程纳入合适 Job/进程所有权范围并处理嵌套 Job 限制。Win32 管道/Job 仍需安全实现。helper 崩溃、IPC 断连、父子同时退出、Windows 服务/打包路径均有竞态。 | Unix 可以继续原生 reader，也可统一 helper，但统一会带来跨平台协议维护；测试成本很高，需 Windows/Linux/macOS 进程与 IPC 故障测试。helper 内仍需 `unsafe` 的系统调用由独立 crate/上游封装承担，不能进入 Soxu 产品 crate。 | 功能开关或 PTY backend factory 可恢复原进程内 reader；需同时保留 helper 版本兼容与启动失败降级策略。移除 helper 需要清理安装、打包、Job 和 IPC 契约。 |
| **C. `CancelSynchronousIo` 或关闭句柄副本** | `CancelSynchronousIo` 针对指定线程当前同步 I/O 发出取消请求；返回成功不代表 I/O 已中止，数据可能先完成。关闭另一个 duplicated handle 只释放该副本，不等于关闭在途读使用的 handle 或取消线程操作。 | 改动看似小，但需要真实线程句柄、专用线程、停止标志与避免丢失取消时序；必须处理 `ERROR_NOT_FOUND`、取消失败和正常读胜出。父线程关闭句柄有 handle 复用/并发关闭风险。系统 API 可用范围广，但可靠行为仍依赖目标句柄、线程及真实 ConPTY 时序。实验已证伪“API 成功 = 已中止”。 | Unix 无对应成员语义，须 cfg 分路；测试成本中等偏高，尤其要测竞态和资源收尾。Windows API 调用需要 `unsafe`，直接在 Soxu 中不可接受；外部 crate 即便封装，当前未找到满足任意输出管道场景的实现。 | 可移除取消注册并回到现有同步读，但失败仍可能遗留读泵；不得把超时标成成功或清除计数。 |
| **D. 维持当前证据分层** | close/shutdown 继续报告各自阶段；join 在期限内成功才算泵完成，`unconfirmed` / `timed_out` 保留失败事实。 | 无系统与 PTY 架构改动；旧 Windows `ClosePseudoConsole` 风险仍在，已有 5 秒 grace 和有限回收窗口继续生效。不能解决阻塞读，只避免错误声称成功。 | Unix 行为不变。新增测试成本低，但须保留已有 close/shutdown、shutdown 期间泵结果检查。无需新增 `unsafe`。 | 无新增实现，未来切换 A 或经批准的 B 即可；当前最易回滚、也是默认状态。 |

### A 路径的关键技术边界

`CreatePseudoConsole` 接收的管道端点必须满足同步 I/O 条件，因此方案不是“将传入 ConPTY 的匿名管道直接改成 overlapped”。可评估的形状是 named-pipe client/server 一对：ConPTY 端拿同步 client handle，宿主拿 overlapped server handle；具体管道方向、连接者与所有权须由上游实现者确认。`CancelIoEx(handle, &overlapped)` 之后仍需 `GetOverlappedResult`/IOCP 收割操作终态；取消请求和读完成同时发生时，数据完成仍是合法结果。`ClosePseudoConsole` 的返回也不能代替 overlapped reader 的完成证明。

建议上游扩展为**能力 API**而非直接暴露原始句柄，例如新增默认不支持的 `try_clone_reader_with_cancel() -> Result<Option<CancelableReader>, Error>`。`CancelableReader` 将安全的读接口与 `request_cancel` / `wait_completed` 组合；文档定义并发 `Read`、重复取消、自然 EOF、取消与数据竞争、错误传播和 drop 等语义。若维护者不接受这个 trait 形状，应由其选择等价兼容设计；不可由 Soxu 对上游 raw HANDLE 自行拼装安全性。

## 4. 上游 issue 草稿

**标题**：Windows ConPTY: expose a safe, completion-aware cancellable output reader

**问题**

`MasterPty::try_clone_reader()` exposes only `Box<dyn Read + Send>`. On Windows ConPTY, a reader can remain blocked in synchronous `ReadFile`; dropping another duplicated reader handle does not provide a cancellation/completion contract. Applications therefore cannot safely establish that the output reader thread has exited before reporting PTY shutdown complete. `CancelSynchronousIo` is thread-specific and only requests cancellation: if output wins the race, the read may complete normally. Calling it also requires a real thread handle and an unsafe Windows API wrapper.

**现状与复现**

At `55770be5a95c7fc2ec08babb0574501e7da8f9ab`, `pty/src/lib.rs:90-107` defines `try_clone_reader` as `Box<dyn Read + Send>`; `pty/src/win/conpty.rs:14-29,46-49,145-149` uses `filedescriptor::Pipe` and clones the stdout reader; `pty/src/win/pseudocon.rs:71-81` calls `ClosePseudoConsole` in Drop. There is no safe reader cancellation/completion API in this path. A downstream Windows reproduction should create a real ConPTY, start a dedicated output reader, keep the output idle, close/terminate through the supported lifecycle, and record whether reader completion can be joined without detaching or relying on a fixed timeout. Please confirm the upstream-supported close ordering and Windows versions.

A separate downstream experiment found that `CancelSynchronousIo` returned success while a racing read still returned 15 bytes. That result is expected for a completed operation and shows why an API must report final operation completion rather than only cancellation request success.

**API proposal**

Please consider an additive, object-safe capability API for a cancellable reader, defaulting to unsupported for existing backends/implementors. For example, `try_clone_reader_with_cancel() -> Result<Option<CancelableReader>, Error>`, where the returned object exposes safe `Read`, a cancellation request, and an observable completion result. The implementation must keep raw HANDLE/`OVERLAPPED` ownership internal. Unix backends may return `None` or provide their native equivalent without changing existing `Read` behavior. The exact names and trait shape are open to maintainer preference.

For ConPTY, please evaluate a named-pipe pair where the handle passed into ConPTY remains synchronous and the host-owned output reader endpoint uses overlapped I/O. If the ConPTY contract or Windows behavior rules this out, please document the constraint and suggest an upstream-owned alternative.

**Acceptance criteria**

1. Existing `MasterPty` users and non-Windows backends remain source-compatible, or the migration is documented with a clear compatibility reason.
2. The API distinguishes a cancellation request from final read completion; callers can wait for completion before dropping operation state.
3. Data that wins a cancel race remains observable and no read starts after cancellation is committed.
4. Repeated cancellation, natural EOF, close during an outstanding read, errors, and concurrent drop do not double-close handles or free an outstanding `OVERLAPPED`/buffer.
5. Windows tests cover deterministic cancel-before-read and cancel-during-read interleavings, output marker delivery through real ConPTY, and handle/thread cleanup.
6. CI or documented manual matrix covers Windows 24H2 and at least one supported pre-24H2 system; any unsupported version is explicit.
7. `ClosePseudoConsole` timing is measured separately from reader completion; tests do not treat HPCON drop as proof that the reader joined.
8. The public API contains no raw-handle close sequence that requires applications to rely on undocumented Win32 races.

**Alternatives considered**

- `CancelSynchronousIo`: thread-specific, request-only semantics, and caller must hold a real thread handle; a success return does not prove cancellation.
- Closing a duplicated reader: releases that handle only and does not specify completion of an outstanding read on another handle.
- Per-PTY helper process: strong isolation boundary but adds a process, IPC, backpressure and packaging/lifecycle complexity to each downstream application.
- Keep synchronous `Read` and let applications time out: leaves shutdown unconfirmed and does not provide a safe completion guarantee.

## 5. 验收清单与未覆盖边界

| 检查 | 通过证据 | 当前状态 |
|---|---|---|
| 20 次 close | 同一预热 daemon 每轮 open、发送 DSR/marker、等待空读、close；记录同代 reader 终态、join、句柄/线程。20/20 在既有回收窗口内退出，`timed_out`/`unconfirmed` 不增加 | **未覆盖**。当前真实 ConPTY 只有三组各 5 轮，且不在 daemon 真实进程内。 |
| 20 次 shutdown | 20 次新 host 各持活动会话 shutdown，另测多个会话并发关停；期限内泵均退出，报告 `confirmed == requested`，pending 归零 | **未覆盖**。不能用历史 PTY 测试次数替代泵 join 证据。 |
| marker 与 std 句柄重定向 | 通过真实 ConPTY 的 PowerShell marker；daemon stdin/stdout/stderr 被管道、文件或 CI 重定向时仍确认 child 进入 pseudoconsole，而不是写到父进程 stdout | **隔离实验覆盖**：修复实验夹具后 marker 三组各 5/5；daemon 真实路径未覆盖。 |
| 句柄/线程残留 | 对原始/克隆输出端、取消端、HPCON 与泵线程逐对象配对 create/close；进程 handle/thread/private bytes 对照空跑基线；不得以句柄总数噪声掩盖对象未回收 | **部分覆盖**：隔离实验管道句柄/线程增量为 0；ConPTY 有未定位的一次性 +6 句柄，未做 daemon 交叉核对或逐对象事件配对。 |
| 取消竞态与尾数据 | 确定性闸门覆盖取消早于读、在途读、数据先完成、自然 EOF、重复 close；完成读的数据送入 decoder，取消后不重入 | **部分覆盖**：同步管道夹具覆盖多种顺序；C3 12 轮有 1 轮取消 API 成功但数据胜出。ETW 未证明内核读因果。 |
| Windows 24H2 前系统 | 至少一台 Windows 11 24H2 前系统运行 marker、20+20、ClosePseudoConsole 与读端完成分开的时间线；记录 OS build 与实际加载的 ConPTY DLL | **未覆盖**。实验只在 build 26300 / 26H2。旧系统 `ClosePseudoConsole` 可能长期等待，须单独验证。 |
| ETW 因果 | ETW/线程栈记录证明 read 已在内核阻塞、取消事件、I/O 完成状态及线程退出的因果顺序 | **未覆盖**。当前“已阻塞”依时间窗推断，时间戳不能排除读因其他原因完成。 |
| 慢 sink、故障注入、权限与队列 | 覆盖慢 sink、UTF-8 跨片、取消权限被拒、持续 `ERROR_NOT_FOUND`、读线程注册失败、回收队列满、探针额外引用 | **未覆盖**。 |
| 多机器/CI | Windows CI 确认真实进入测试分支；至少两类 Windows build 或多机重复；shell 不存在时显式报告缺测 | **未覆盖**。 |
| Unix 回归 | 原有 Unix reader、EOF、shutdown 语义保持；新增能力不可误判为所有平台都能取消 | A 尚未实现；需上游 API 测试后补验。 |

当前隔离实验的真实 ConPTY 三组各 5 轮均读到 `SOXU252-CONPTY-READY` 并 join。该结果不能代替上表 daemon 20+20，也未重放 #248 的完整 master/HPCON 生命周期与 30 秒观察窗。`ClosePseudoConsole`、输出 EOF、读泵 join、进程树 E3 必须继续分别报告。

## 6. #245 裁决建议

**保持 OPEN，等待上游反馈；当前不创建 helper 实现 Issue。** §4 草稿已提交到 [`wezterm/wezterm#8418`](https://github.com/wezterm/wezterm/issues/8418)，并已在 Soxu #245 记录链接。上游评估期间继续使用现有同步 reader 与既定 grace，保持 `unconfirmed` / `timed_out` 可见。

出现以下任一证据后再拆 helper Issue：上游明确拒绝安全 reader API；维护者确认 ConPTY 端点契约使 overlapped 方案不可行；或等待期结束且 #245 维护者决定需要并行推进隔离路径。helper Issue 需另行界定 IPC 契约、Job/子进程边界、背压上限、helper 崩溃收尾、打包发布、内存/线程预算和平台策略；本裁决不授权直接实现。

## 7. 参考项目实际使用与回退记录

参考根均为 `F:\workplace\Paseo\work\Soxu\.refs\<项目>`。本轮未初始化、重建、同步或复制任何索引/图，也没有修改参考文件。AOCI `status --json` 是只读状态盘点，不等价于完整 Overview/Attestation；CodeGraph 仅作定向查询并以参考源码复核。

**版本身份口径**：本轮逐个核实了 `hasDotGit` 与 `rev-parse --show-toplevel`。`.refs/paseo`、`.refs/codeg`、`.refs/padu` 均有独立 `.git`，根分别指向自身，故可记录 commit。`.refs/t3code` **没有 `.git`**，`git -C .refs/t3code rev-parse` 会沿目录向上绑定到 `F:/workplace/Paseo/work/Soxu`，其返回值是 Soxu 的 HEAD，不能当作 T3Code 的版本。因此本文件把 T3Code 记为无 commit 身份的源码快照，不引用任何 `rev-parse` 结果，也不以其目录内文件推断上游版本。

| 项目 | 本轮实际使用 | 采用点与边界 |
|---|---|---|
| Paseo (`7bcd598`) | AOCI `status --json`：202 entries、baseline 存在；CodeGraph `query retryUnconfirmedTerminalCleanup --path <paseo>` 命中 `packages/server/src/terminal/terminal-worker-reaper.ts:114`，并核对其重试清理语义 | 将 cleanup unconfirmed 与成功分开记录。Paseo worker 进程退出无法证明 Soxu daemon 内 Win32 同步读完成；不移植其实现。 |
| Codeg (`028d30e`) | AOCI `status --json`：177 entries、baseline 存在；CodeGraph `query finish_terminal_reader --path <codeg>` 命中 `src-tauri/src/terminal/manager.rs:1071` | 仅借鉴按会话/reader 代次确认迟到收尾归属的检查点；其同步读路径不能作为 ConPTY 取消证据。AOCI 状态不是完整认知校验。 |
| Padu (`fbe97a3`) | AOCI `status --json`：1086 entries、baseline 存在、Volumes v1 code/meta present/database absent；CodeGraph `query init_job_object_for_process_tree --path <padu>` 命中 `crates/padu-core/src/command_env.rs:143` | Job Object 管进程树生命周期，不取消 daemon 某个线程的同步读；不复制其 `unsafe` Win32 实现。 |
| T3Code（源码快照，**无独立 Git 根**） | 无 AOCI。仅在 `apps/server/src/process` 限定目录执行窄 `rg`，核对 `ProcessLauncher.ts:137`、`agentScope.ts:151,277-284`、`SpawnWorker.ts:493-510` 的进程组、cgroup `populated`、Windows `taskkill /T /F` 路径 | 不查询全量 CodeGraph，不克隆/索引。上述证据分别描述组信号、cgroup 成员事实、Windows child/tree kill；均不提供 daemon 内读线程完成证明。 |

参考 AOCI/CodeGraph 查询可能追加其自身本地审计；本轮不宣称严格零写入。所有参考路径与符号定位均已按对应参考根执行；未读取 Soxu 全量 AOCI Overview，也未将局部索引状态表述为认知验证。
