# Windows ConPTY 输出泵的可取消读取方案

## 1. 决策摘要

**优先验证专用读线程上的同步 I/O 取消。** 保留 `portable-pty` 的同步管道，在可审计的上游安全接口中实现持久的停止请求、对在途 `ReadFile` 的 `CancelSynchronousIo` 以及读线程退出确认。Soxu 只调用安全 Rust API。先在独立夹具证明取消能跨越「检查停止标志 → 进入内核读」的竞态，再决定是否接入 daemon。目前核实的发布版本尚无这个接口。若找不到合格封装或旧版 Windows 无法安全拆除端点，保留现有证据路径，转评独立 helper 进程。

单关输入、关闭读句柄副本、线程 detach 均不能保证阻塞调用返回。固定 `PTY_PUMP_JOIN_GRACE`（5 秒）与回收窗口（2 秒），继续分别报告进程树、泵和回收器的结果。本文仅方案，不含实现。基线 `a87eab7`，调查日期 2026-11-30。

## 2. 现状与证据

| 要回答的问题 | 观测或源码位置 | 可得结论 |
|---|---|---|
| 后代是否已退出？ | `crates/soxu-core/src/process_job.rs:387`、`:512`；`docs/dev/process-tree-convergence-plan.md:188` | Job 活跃数为 0，且快照复核已知容器外身份为 `AllGone`，才支持 E3。身份未核实、快照失败或指派被拒各保留降级证据。 |
| 哪个端点还活着？ | `crates/soxu-daemon/src/pty/backend.rs:156`、`:181`；`pty/session.rs:187`、`:301`（下文 `pty/` 相对 `crates/soxu-daemon/src/`） | spawn 后已经 drop slave，控制对象持 master，泵独占 reader 副本。close 先落终态并终止树，再 take/drop 输入 writer。关闭输入不会回收泵的输出 reader。 |
| 什么会唤醒读线程？ | `pty/session.rs:463` | 数据、EOF 或错误返回后循环才能推进；`Interrupted` 会重读。`closed`、轮询子进程或 Tokio 取消标志都不能唤醒已进入同步调用的线程。 |
| 谁确认回收？ | `pty/mod.rs:285`、`:352`、`:440`、`:743`；`pty/session.rs:347` | 摘表后回收器接管 join。超时 detach 记 `timed_out`，队满或关闭记 `dropped`。shutdown 在并发 close **返回之后**起算共享等待期限，按 `pump_finished` 汇总。`pending == 0` 仅表明队列结算完毕。 |

#248 §3.1 记录 Windows 真机 PowerShell 在 E3 成立后仍卡读，手工 take/drop master 后 **30 秒观察窗内**仍未见 EOF。旧探针已删。本轮查阅记录与源码，没有重跑，不能据此确定最后一个写句柄归谁、每个系统版本都能复现、或线程永不返回。现有 `pty_lifecycle.rs:959` 用例检查 shell PID 消失、摘表及报告加和，也允许如实超时；历史 20 次全文件通过不能当作 20 次泵已退出。[历史 PR #248](https://github.com/TanCan1998/Soxu/pull/248) · [Issue #245](https://github.com/TanCan1998/Soxu/issues/245)

后续 Windows 实验的基线命令为 `cargo test -p soxu-daemon --locked --test pty_lifecycle windows_shutdown_leaves_no_pty_child_process -- --exact --nocapture`。用例向 PowerShell 回送 DSR，再等 `SOXU-SHELL=` 标记。另跑 `blocked_pump_is_bounded_and_counted` 建立人为阻塞对照。运行者须确认实际进入真机分支，记录 OS build、shell 和 ConPTY 来源；shell 缺失时该用例可提前返回。重建 30 秒探针需单独实验，以上命令并不包含它。

## 3. 依赖与 Windows 契约

- `Cargo.lock:4771` 锁定 `portable-pty 0.9.0`，`:1602` 锁定 `filedescriptor 0.8.3`。查询 crates.io 时两者均为对应最新稳定版。本机 registry 对应版本的 `portable-pty/src/lib.rs:97` 将 reader 擦除为 `Box<dyn Read + Send>`，不暴露 Windows 读句柄、关闭方法或取消令牌。child 的 raw handle 指向子进程。[portable-pty](https://crates.io/crates/portable-pty) · [filedescriptor](https://crates.io/crates/filedescriptor)
- `portable-pty/src/win/conpty.rs:13` 建立两组匿名管道，把输入读端和输出写端传给 ConPTY。master/slave 共享 `Arc<Mutex<Inner>>`，其中保留 HPCON、原始输出读端和可取走的输入写端。`:95` 克隆输出读端，`:99` 移出 writer。`filedescriptor/src/windows.rs:192` 用 `DuplicateHandle`，`:154` 在所有者 drop 时关闭其自身句柄。不同副本引用同一管道，各自负责关闭一次。
- `filedescriptor/src/windows.rs:429` 使用 `CreatePipe`，初始句柄不可继承；`:359` 用 `ReadFile`，`lpOverlapped = NULL`，破管映射为 `Ok(0)`。该路径不能靠把 `Read` 包进异步任务改成 overlapped。`portable-pty/src/win/psuedocon.rs:45` 优先选可用的旁加载 `conpty.dll`，`:75` 的 `Drop` 调 `ClosePseudoConsole`。系统版本之外还须记录实际加载的 DLL。
- `CreatePseudoConsole` 要求传入 ConPTY 的两端支持同步 I/O。`ClosePseudoConsole` 前应关闭输出管道或持续排空；Windows 11 24H2 起系统实现立即返回，较旧系统可能无限等待。HPCON 析构返回、输出管道 EOF 和 reader 完成应各自计时。[创建伪控制台](https://learn.microsoft.com/en-us/windows/console/createpseudoconsole) · [关闭伪控制台](https://learn.microsoft.com/en-us/windows/console/closepseudoconsole)
- 上游 #463 的作者通过调整 master/slave 所有权解决了其示例的 EOF 问题。该讨论关联的已合并 PR #437 为 child 增加 `Sync`。本轮对 `wezterm/wezterm` 的 `ConPTY cancel`、`pty reader` PR 检索未找到向此 reader 提供取消令牌的已发布修复；检索范围不足以排除其他分支或提案。[Issue #463](https://github.com/wezterm/wezterm/issues/463) · [PR #437](https://github.com/wezterm/wezterm/pull/437)

## 4. 候选决策矩阵

| 候选 | 安全性与 `unsafe` 边界 | 维护与平台 | 回滚与测试成本 | 决策 |
|---|---|---|---|---|
| 上游返回 reader 与独立取消端 | 上游管理内核对象。`try_clone` + `CloseHandle` 只关副本；跨线程关闭借来的数值可能撞上复用或双关闭。接口需保证停止后不再开始读、在途操作可唤醒 | 加可选能力，保留旧 trait 调用者与 Unix 后端 | 可退回旧 `Read` 并报告缺少能力；需 Windows 生命周期测试 | 首选接口归属，验收行为后采用 |
| 复用受审计封装 crate | 核实公开 safe 签名、内部 FFI/RAII、线程访问权、错误传播、依赖维护与支持系统。`windows-sys` 原函数要求 `unsafe`；`cancelreader` 的 Windows 取消针对 stdin/`CONIN$`，不能覆盖这里的匿名输出管道 | 仅在 `cfg(windows)` 引入已审候选。当前未核实有即插即用方案 | 适配器可撤销；审核与目标管道集成测试中等 | 不因 crate 名称或“safe”描述批准依赖。[windows-sys](https://docs.rs/windows-sys/latest/windows_sys/Win32/System/IO/fn.CancelSynchronousIo.html) · [cancelreader 后端](https://github.com/hey-jj/cancelreader) |
| 安全封装 `CancelSynchronousIo` | 以有 `THREAD_TERMINATE` 权限的**真实线程句柄**取消该线程的同步 I/O。调用不等待完成，可正常完成、报 `ERROR_OPERATION_ABORTED` 或其他错。专用线程、停止标志与有界重复唤醒缺一不可 | 兼容现有同步管道。FFI 留在可独立审计的外部库，不能把产品代码换个模块藏 `unsafe` | 增量较小；需覆盖丢唤醒、句柄移交、权限失败与终态输出 | 首选实验机制。[Microsoft API](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelsynchronousio) |
| 主机侧 overlapped 读 + `CancelIoEx` | 需新建端点；可实验命名管道非对称端点，ConPTY 端同步、主机端 overlapped。上游管理事件、缓冲及 `OVERLAPPED`，直到完成通知后才释放 | 更换 `openpty` 管道构造，验证连接顺序、管道访问控制、继承和各 Windows build。不能复用当前匿名句柄直接改标志 | 后端级回滚；改动和测试成本高 | 同步方案失败后再评。[CancelIoEx](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex) |
| 独立 helper 进程 | 由 helper 独占整套 PTY 端点和读线程，通过有界 IPC 传输出；失败时结束 **helper 进程**并等待其退出，内核释放其句柄。父进程保留 pid/Job 与 IPC 的收尾责任 | 每会话增加进程、协议、背压、崩溃和孤儿处理；需验证 #240 嵌套 Job/权限降级 | 整个后端切回，需真实强杀与大输出测试 | 无安全进程内方案时的备选 |
| 仅独立线程、detach、关输入/读副本、提前 drop master | Soxu 已有专用线程和关输入。detach 释放 join 所有权；强杀线程可能遗留锁及 Rust 析构。关副本无权取消原句柄上的读；调整 master 生命周期可减少持有，但 #248 已有反例 | 改动小，可作为对照；`child.try_wait()` 无法打断在途读 | 回滚容易，无法给出资源回收保证 | 不作为交付方案 |

## 5. 最小实验与否决条件

1. **先隔离读原语。** Windows 夹具持有空同步管道的写端，读线程已启动但没有数据，排除 EOF 假阳性。外部库交付可取消 reader 或接受专用线程的安全句柄。在线程注册完成前禁止暴露可用会话；注册失败时清理全部端点。记录单调时间、会话代次、读进入/返回、OS 错码、reader 析构、线程退出和 join。实验由后续 Issue 运行。
2. **主动制造两种时序。** 闸门 A 停在检查停止标志与调用 `ReadFile` 之间，此时取消可得到 `ERROR_NOT_FOUND`；放行后持久停止状态与限时再次请求必须覆盖这次读。闸门 B 让读实际在途（由线程栈或 ETW 核对），再取消并观察返回。另测同时到达数据、真实 EOF、两次 close、自然退出先于取消。停止后每次准备重读都要检查标志，包括 `Interrupted` 分支。把正常末批数据交给解码器，明确强制关闭时未读输出的边界和终结片顺序。
3. **用真实 ConPTY 替换管道。** 对相同 PowerShell/DSR 输入比较旧路径、只释放端点、显式取消三组。加一组大量待排空输出，覆盖旧版 HPCON 析构。终止请求、内核结果、reader drop、master 原始读端关闭、HPCON 析构进入与返回、join 分别留痕。若需要上游改变 `Inner` 析构顺序，单独提交上游设计；不得把可能永久阻塞的析构搬进 join 热路径。
4. **否决条件。** 任一次取消后仍有活读线程或输出读句柄、取消误中其他 I/O、需要产品 `unsafe`、依赖无可审安全入口、终态片后出现输出、旧系统析构卡死，均不能进入默认路径。`ERROR_NOT_FOUND` 只表明当时没有匹配请求；调用成功也只表明已发出。以读返回和资源回收作结论。

## 6. 所有权、并发与 daemon 退出

**线程句柄与 join 分开持有。** 在泵启动时绑定该次会话的真实线程对象（安全借用并复制为受控所有者），不能跨线程传伪句柄、凭裸 TID 重开，或在 join 所有者释放后使用裸值。一个 join 所有者负责 `take` 一次；取消端只在读阶段有效。请求取消时先置持久停止标志，再在现有期限内唤醒与复核，结束后撤销注册。泵现有路径还执行事件发送与 `collect_exit`；需隔离读阶段与其他同步 I/O，防止延迟取消打断 sink/日志。若只能保证线程级取消，就让该线程只负责读，并验证有界输出通道的背压退出。

**HPCON 与探针。** 泵自身持 `Arc<PtySession>`，session 持 control，control 持 master。额外保留的强 `Arc` 即使只用于断言，也可能延迟最后一次析构。用 `Weak`、复制的报告、独立计数或释放通知作探针；短暂升级后立即释放。比较无探针、强引用暂留、释放后的轨迹。当前 `Inner` 中 `con` 声明在 `readable` 之前；即便泵副本已 drop，旧系统调用 `ClosePseudoConsole` 时仍可能留着原始读端。后续适配器应能在终止输出时先释放**全部主机输出读端**，或保证另一个独立执行者在 HPCON 关闭期间持续排空。不可让待读线程同时承担同步排空和阻塞析构。

**关停顺序。** 停止维护和新会话进入，冻结当次会话集合；并行终止子树并保存原有证明，释放输入端。按上述排空/关端路径协调 reader 取消、末批输出与实际退出。终态回调只移交，泵不能 join 自己。继续覆盖句柄刚发布而自然 EOF 已摘表的竞态（`pty/mod.rs:661`）。join 后再释放取消端与残余控制对象，结算队列并 join 回收器。close、shutdown、宿主 Drop 共用幂等收尾；不能持 session/master/队列锁等待 I/O 或 join。分别测 close 阶段和 pump 阶段，避免把阻塞移到 5 秒计时起点之前。

**累积风险。** 每个挂起泵至少保留一个 OS 线程及其栈预留/已提交页、reader 句柄和被强引用的会话资源。8 个活动许可、128 个回收队列槽只约束同时在表/队列中的对象（`pty/mod.rs:54`、`:72`）；摘表归还许可后下一次 open 可以继续产生线程。若每次留下一个，连续 20 次可能留下 20 个，长寿 daemon 没有由此得到的累积上界。实际栈提交量、句柄数量和内存增长须采样，不能按固定 MB 推算。#240 的 daemon 兜底 Job 面向 daemon 死亡后的后代回收；正常运行期间不会替单会话取消 daemon 自己的线程。强杀 daemon 后其句柄由 OS 回收，仍需独立核验后代；不能据此给正常 close 记成功。[Issue #240](https://github.com/TanCan1998/Soxu/issues/240)

## 7. 验收计划

| 场景 | 固定负载与观测 | 通过标准 |
|---|---|---|
| 20 次 close | 同一预热 daemon，逐轮 open、DSR、回显唯一标记、等空读、close。每轮记录时间线和同代会话读端/线程标识 | 20/20 在原回收窗口内实际退出并 join；每轮专属输出读端归零。`dropped`、`timed_out` 增量为 0，`pending` 排空；重复 close 不重复终结或关闭句柄 |
| 20 次 shutdown | 同一测试进程内逐轮新建 host，各保留至少一个活动会话直接 shutdown；同时加一组多个活动会话并发关停。保留外部采样器直到核验结束 | 每轮在原共享 5 秒等待期限内完成泵退出；正常组 `confirmed == requested` 且 `unconfirmed` 空。对照 `confirmed + unconfirmed.len() == requested`，无遗漏的已摘表泵；端到端耗时单列 |
| 资源计数 | 无调试器持强引用。预热后、每轮打开时和结算后采 `Get-Process -Id $daemonPid` 的 `HandleCount`、`Threads.Count`、`PrivateMemorySize64`；记录泵线程 ID/创建与退出，夹具给原始与克隆读端分别配对创建/关闭事件。独立测试进程用 Windows 句柄/线程快照交叉核对 | 特定读端、取消端和泵线程逐一归零。进程总量与同负载空跑基线对照，无逐轮增长；总量噪声或句柄值复用不能替代逐对象配对。原始 master 保活与线程泄漏分别列数 |
| 故障注入 | 拒绝取消权限、`ERROR_NOT_FOUND`、取消与正常读同时完成、读端永久阻塞、回收队列满、读线程注册失败、探针保活、慢 sink 与 UTF-8 跨片。永久阻塞桩用可释放闸门或独立测试进程 | 故障组按实际阶段保留 `unconfirmed`、`timed_out` 或 `dropped`；不得把一次取消成功记为 join。自然退出尾数据完整、终态唯一。Job-off/指派拒绝继续记录降级；E3 与泵结果可独立失败 |
| 平台 | Windows 真机记录系统 build、已加载 DLL 版本、PowerShell、报告与采样表；Windows CI 运行确定性闸门与真 PTY。分别覆盖系统 24H2 前后，未覆盖列为待验 | 必测 Windows 任务发现 shell 缺失或根本没进入循环时显式报告缺测。Linux/macOS 仅验通用契约和原后端回归，不据此声称 Windows 取消或 Unix 成员级收敛 |

## 8. 后续 Issue 边界

1. **Windows 实验与上游接口审查。** 提交管道与真 ConPTY 时间线、旧系统排空对照、候选库的所有权与 FFI 审查；达不到 §5 条件时转 helper 可行性评估。此阶段不改协议。
2. **接入已验证的 Windows 后端。** 协调 `PtyChild`、`PtySession`、回收器的内部契约和启动失败路径，保持 Unix reader 兼容；保留返回现有同步读路径的回滚入口与未确认证据。若需上游发布，先解决版本、维护和审计归属。
3. **验收与启用。** 单列 Windows 真机/CI 资源验收、20+20 报表、故障注入和 #240 组合测试。全数通过后再决定默认启用。本方案不修改依赖、产品代码、测试或协议，不以延长等待、清零计数或强杀线程换取通过。

## 9. 参考使用与回退

参考根均在主检出的 `.refs/<项目>`。前三个项目在各自参考根以 `aoci --repo <参考根> mcp` 读取 `aoci_rules`、定向 `aoci_get_entries(paths=[目标文件])`，另以 `codegraph query <符号> --path <参考根> --limit 2` 定位后核对源码。AOCI 工具读取允许自身追加本地审计记录，属于**非完整认知/未通过 Attestation**。宿主截断的是 Soxu 工作树的 Overview 第 1 块，已停止该链，未补答 Challenge。没有修改正式索引、Baseline 或配置，未初始化、重建或同步参考图。

| 来源 | 实际入口与定位 | 采用点 | 限制或回退 |
|---|---|---|---|
| paseo `7bcd598` | CodeGraph `retryUnconfirmedTerminalCleanup` → `packages/server/src/terminal/terminal-worker-reaper.ts:114`；源码 `utils/tree-kill.ts:19` | 关闭超时和未确认单列；tree-kill 失败可降为直杀 child | AOCI 未收录目标 reaper。任务书提示图有漂移，`codegraph status` 显示 148292 节点且部分文件缺符号；上述路径与行号已在参考根复核。Node 进程退出无法证明 Win32 读完成 |
| padu `fbe97a3` | AOCI `command_env.rs[RG8L]`；CodeGraph `init_job_object_for_process_tree` → `crates/padu-core/src/command_env.rs:143` | Job 句柄保活与关闭责任归属于顶层生命周期 | 当前进程入 Job 提供整体兜底；不复制其 `unsafe` Win32 调用，不用 Job 取消某个线程 |
| codeg `028d30e` | CodeGraph `finish_terminal_reader` → `src-tauri/src/terminal/manager.rs:1071`；同文件 `:537`、`:983`、`:1028` | 校验完成的是同一代 reader，防止迟到收尾摘掉新会话 | AOCI 未收录该文件。该实现也为同步读，kill/wait 忽略错误；不能作为取消或成功回收的证据 |
| t3code 源码快照 | 仅 `rg`，`apps/server/src/process/ProcessLauncher.ts:137`、`agentScope.ts:151`、`SpawnWorker.ts:505` | 进程组信号、`cgroup.events` 的 `populated` 和 Windows `taskkill /T /F` 各自对应不同证据，直杀 child 是有限降级 | 无 Git/AOCI；未使用可能误绑父仓的 CodeGraph。上述机制均不取消 daemon 的读 |
