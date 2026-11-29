# ConPTY 可取消读隔离实验（Soxu #252）

> **这不是产品代码。** 本目录只在 Windows 真机上验证 `CancelSynchronousIo` 能否唤醒阻塞在同步 `ReadFile` 上的专用读线程。
> 它不属于 Cargo workspace，不进入 `crates/**`，不改变任何产品依赖、默认运行路径或 `unsafe_code = forbid`。
> 结论与完整证据见 [`docs/dev/conpty-cancel-experiment.md`](../../../docs/dev/conpty-cancel-experiment.md)。

## 目录

| 路径 | 说明 |
| :--- | :--- |
| `run-experiment.ps1` | 驱动：采环境、编译夹具、跑管道阶段与 ConPTY 三组 |
| `run-conpty-worker.ps1` | 单组 ConPTY worker，独立进程 + 看门狗，避免组间污染 |
| `src/PipeCancelLab.cs` | 匿名同步管道：两类取消时序 + EOF / 数据 / 竞争 / 重复关闭 / 不重入 |
| `src/ConPtyCancelLab.cs` | 真实 ConPTY 三组：旧同步读 / 只释放端点 / 显式取消 |
| `results/` | 运行时产物（`.gitignore` 忽略） |

## 运行

```powershell
pwsh -NoProfile -File scripts/setup-worktree.ps1
pwsh -NoProfile -File scripts/experiments/conpty-cancel/run-experiment.ps1 -Phase all
```

`-Phase pipe|conpty|all`，`-Repeat N`（ConPTY 每组轮数，默认 5），`-JoinTimeoutMs`。

## 边界

- 夹具用 `Add-Type` 在内存中编译 C#，不写 `bin/`、`obj/`，不引入 NuGet 依赖。
- 读线程句柄由 `OpenThread(THREAD_TERMINATE)` 从 TID 打开；**产品路径必须持有真实线程句柄**，不能照抄。
- "读已在内核阻塞"由线程存活、`ReadFile` 未返回与等待窗口推断，没有 ETW / 栈回溯证明。
- `CancelSynchronousIo` 返回成功不等于读被中止，判据一律用读终态错误码。
- ConPTY 子进程在父进程 std 句柄被重定向时会继承父句柄而绕开伪控制台；夹具在 `CreateProcess` 期间临时清空并恢复三个 std 句柄。

禁止把本目录的 `unsafe` P/Invoke、`SetStdHandle` hack 或 `OpenThread` 取句柄的做法搬进 `crates/**`。
