# Soxu 内存安全与资源回收治理计划（2026-11-29）

> 证据基线：`main` = `9b33c30`（`#212`、`#213` 已合入）；只读复核覆盖 `crates/soxu-daemon`、`crates/soxu-desktop`、`apps/mobile-web`。
> 方法：两路只读调研（`pi` + `magpie/group/jev-adaptive`）+ 主控源码复核 + 参考项目既有 AOCI/CodeGraph + 官方文档。
> 纪律：**实测**与**预估**分列；未运行验证的组合写「未实测」，不把源码推断当作运行证据。
> 本文取代 [`resource-lifecycle-and-retention.md`](resource-lifecycle-and-retention.md) 的阶段状态；旧文档的方案设计仍有参考价值，但其「未修复」判断已过时。

## 1. 里程碑总览

| 里程碑 | 目标 | 交付物 | 验收口径 | 状态 |
| :--- | :--- | :--- | :--- | :--- |
| **M0** | 复核泄漏风险与回收现状 | 本文 + 两路调研报告 | 每条结论带 `file:line`；区分证实/未证实 | ✅ 本次完成 |
| **M1** | 事件日志字节硬上限 | 行数、时长之外的第三道字节预算；超限时允许突破 `min_age` | 满速 PTY 夹具下库体积不超上限 ±10% | ✅ `#213` 已实施 |
| **M2** | 线程与后台任务收口 | PTY 维护任务可停止（`#212`）；泵线程常态 join；脚本 drain 句柄纳管 | 100 次短会话后线程数回到平台期；shutdown 后 drain 归零 | 🟡 部分（`#212` 已收口维护任务） |
| **M3** | 进程树硬收敛 | Windows Job Object / Unix 进程组，成员级退出确认 | 派生孙进程后 shutdown，枚举确认无存活后代 | ⚪ 待设计（P1） |
| **M4** | 观测与回归基线 | 指标脚本扩展 + 固定负载采样；CI 不做长跑 | 同一 PID 三次采样波动 <10%；趋势图入报告 | ⚪ 待实施（P1） |
| **M5** | UI 追平与接线约束 | 修复 PWA 手动追平分页（P0）；桌面接线前落地保留/释放钩子 | 600 条积压全部送达；10k 轮模型 ≤500 轮且 ≤8 MB | 🟡 PWA 追平待修；桌面待接线 |
| **M6** | 留存与磁盘策略裁决 | VACUUM 默认值、PTY 输出保留下限、字节预算取值 | 用户书面裁决后更新 `DECISIONS.md` | 🟡 D1 已采用 1 GiB 默认，D2/D3 待裁决 |

顺序原则：**先保证磁盘与内存不会被单点打爆（M1），再收口任务句柄（M2），最后做进程树与 UI**。M1 不依赖 M2/M3，可立即并行推进。

## 2. 已实现且可证实的回收机制

以下机制在当前源码中**有生产调用者**，旧文档中对应的「缺失」判断应关闭。

| 机制 | 触发条件 | 默认 | 证据 |
| :--- | :--- | :--- | :--- |
| PTY 容量原子预留 | `open` 派生之前 | 上限 8 | `crates/soxu-daemon/src/pty/mod.rs:399` |
| PTY 终态摘表 + 归还许可 | `Exited` / `Closed` / `Failed` | 开启 | `pty/mod.rs:225`、`pty/session.rs:368` |
| PTY 墓碑（重复 close 幂等） | 终态后 | 64 条 / 300 秒 | `pty/mod.rs:158`、`mod.rs:480` |
| PTY 空闲回收 + 墓碑清理 | 周期任务 | 60 秒，`SOXU_PTY_REAP=off` 可关 | `pty/mod.rs:605` |
| PTY 维护任务可停止 | `shutdown` / `Drop` | `SOXU_PTY_REAP_SECS` 可调间隔 | `pty/mod.rs:518`（`#212`） |
| PTY/daemon 关停 | graceful shutdown / Drop | 有界等待，未确认写日志 | `pty/mod.rs:512`、`main.rs:341` |
| 脚本并发许可 | `run` 派生之前 | 上限 8 | `scripts/runner.rs:416` |
| 脚本输出预算 | 每个输出块 | 256 KiB/run，stdout+stderr 共享 | `scripts/runner.rs:115` |
| 脚本终态保留 | 运行结束 | 最近 64 条 | `scripts/runner.rs` 保留窗口 |
| 事件留存双序号 | 周期维护 | `H` 单调、`P` 已裁剪 | `store.rs:18`、`store.rs:754` |
| 事件批量删行 | 行数 >50k **且** 年龄 >7 天 | 5 分钟一轮，每批 5k | `store.rs:846`、`state.rs:654` |
| 事件 payload 字节预算 | 总量 > `SOXU_EVENT_MAX_BYTES` | 1 GiB，`0` 关闭；允许突破 `min_age` | `store.rs:912`（`#213`） |
| WAL PASSIVE checkpoint | 每轮留存维护 | 开启 | `state.rs:697` |
| VACUUM + TRUNCATE | 显式开关且有删除 | **默认关闭** | `store.rs:917` |
| 调度 tick | 周期任务 | 30 秒 | `main.rs:330` |
| 广播背压 | 慢消费者 | 容量 512，`Lagged` 后从持久日志补读 | `state.rs:523`、`server.rs:456` |
| 桌面时间线保留 | 快照构建 | 500 轮 **且** 8 MB，取更严格者 | `crates/soxu-desktop/src/timeline/model.rs:29` |
| PWA 轮次保留 | 消息 upsert | 500 轮 **且** 8 MB；进行中回合组与最后一条消息固定保留，待审批为独立切片 | `apps/mobile-web/src/lib/daemon-store.ts:331`、`daemon-store.ts:386` |

## 3. 残余风险（按严重度）

### M1-P0（已处置）：留存只有「行数 + 时长」，没有字节上限

`plan_retention` 取 `min(row_cap, age_cap)`：**必须同时超过 50,000 行和 7 天才删除**（`crates/soxu-daemon/src/store.rs:846`）。

PTY 输出按 16 KiB 分片写事件，1 万片实测主库 148 MB（见 §4）。按此换算：

| PTY 输出速率 | 每日事件量 | 7 天保留期内库体积（估算） |
| :--- | ---: | ---: |
| 10 KiB/s（轻交互） | ~0.86 GB | ~6 GB |
| 100 KiB/s（日志刷屏） | ~8.6 GB | ~60 GB |
| 1 MiB/s（`yes`/构建日志） | ~86 GB | ~600 GB |

7 天保护期内的年轻行永远不删，行数上限无法兜底。这是当前**唯一可把磁盘打满**的路径，且不需要异常代码，只要一个刷屏终端。

处置（`#213` 已合入）：新增 `SOXU_EVENT_MAX_BYTES`（默认 1 GiB，`0` 关闭）。超限时允许突破 `min_age`，从最旧行开始裁到预算内；最新一行永不被字节预算删除；`after < P` 的客户端走既有「需重取快照」路径。剩余裁决是默认值是否保持 1 GiB（M6-D1）。

### M2-P1：PTY 常态终态不 join 泵线程

`PtySession` 保存了 `Mutex<Option<JoinHandle<()>>>`，但终态回调 `notify_terminal` 只摘表、不 join（`pty/session.rs:368`）。句柄随会话释放而 detach；线程通常已返回，OS 资源会释放，但程序没有逐会话确认，长跑下线程峰值与栈回收缺乏证据。

处置：终态后把句柄交给一个有界「已完成线程回收器」，或周期 `try_join`；**不能在泵线程内 self-join**。

### M2-P1：脚本 drain 任务句柄未保存

`stdout`/`stderr` 各自 `tokio::spawn` 后丢弃句柄（`scripts/runner.rs:711`、`runner.rs:715`）。正常 EOF 会自行结束；父任务被 `abort` 时依赖 reader drop 传播，未 await 确认。单次运行最多 2 个任务，影响有界但不可观测。

处置：用 `JoinSet` 或保存两个句柄，run 终态/关停时有界 join 并计入回收报告。

### M3-P1：进程树收敛只有 `taskkill /T` 软证据

Windows 依赖 `taskkill /PID <pid> /T`，命令成功不等于成员级退出（`pty/backend.rs:200`、`scripts/runner.rs:858`）。ConPTY 句柄关闭也不等价于子孙树终止。

处置：创建进程时绑定 Job Object，`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`；回收报告记录成员数与确认状态。需评估与 `portable-pty` 的集成方式。

### M5-P0：PWA 手动追平只取 500 条，却把游标推到 `latest_seq`

`simulateSeqCatchup` 请求 `catch_up_events(after_seq, limit = 500)`，应用返回事件后直接 `setSeqCursor(max(prev, latest_seq))`（`apps/mobile-web/src/main.tsx:586`、`main.tsx:605`）。离线期间超过 500 条时，剩余事件永不补读，界面仍显示「追平完成」。

这是 `#164` 已修的 WS 握手缺陷在手动 RPC 路径上的残留：握手路径按固定头分页（`server.rs:264`、`server.rs:394`），手动路径没有。

处置：按「本页最后一条事件的 `seq`」续读，直到覆盖 `latest_seq`；中途失败必须保留原游标并显式报错，不能推进。

### M1-P1：磁盘空间默认不归还

删行后页进入 freelist；`VACUUM` 默认关闭（`store.rs:917`）。实测删空 148 MB 后文件仍 148 MB、空闲页 36,104。

这**不是泄漏**，是「文件不缩」。处置优先级低于 M1 字节上限：先保证不再增长，再谈缩容。建议提供显式维护命令（带备份与维护窗口），不默认自动 VACUUM。

### M4-P1：缺少可持续的内存观测

`scripts/collect-runtime-metrics.ps1` 已能采单 PID 指标，但没有固定负载回放与趋势记录；PTY/脚本/桌面/PWA 四项仍是未实测。没有基线就无法证伪「泄漏」。

### M5-P2：桌面时间线尚未接真实会话

`TimelineSnapshot` 的保留策略与虚拟窗口已实现，但当前仅被自身模块与测试引用，未接入真实会话数据。因此**今天不存在桌面长会话泄漏**，风险在接线时兑现：必须保留 `pinned`（待审批）与字节预算，不得用虚拟化代替模型上限。

补充：PWA 快聊归档后，每个归档对象仍可各持最多 500 条消息；单会话有界，但归档数量不受全局约束。当前没有隐藏页/定时释放机制，属于「有界但可累积」，不是泄漏。

## 4. 使用场景内存与磁盘占用

### 4.1 实测（2026-11-28，debug 构建，`main` = `2f3b7e3`）

| 场景 | 指标 | 实测值 |
| :--- | :--- | ---: |
| daemon 空载 | 工作集 / 私有字节 | 10.1 MB / 2.7 MB |
| daemon 空载 | 句柄 / 线程 | 94 / 20 |
| 1,000 条小事件（~200 B） | 主库 | 438 KB |
| 10,000 条 × 16 KiB | 主库 | 148 MB（36,127 页） |
| 上一步 `DELETE` 全部行 | 主库 / 空闲页 | 148 MB / 147.9 MB |

debug 数值高于 release，不能直接当发布版占用；同口径前后对比有效。

### 4.2 预估（标注依据，未实测）

| 场景 | daemon/宿主增量 | 依据 |
| :--- | :--- | :--- |
| +1 PTY（空闲） | +5–15 MB（daemon）+ 5–20 MB（shell 子进程） | ConPTY 缓冲 + 快照；子进程独立计 |
| 8 PTY（满载） | +40–120 MB + 子进程 40–160 MB | 上限 8，按单会话外推 |
| 1 次脚本运行 | +1–5 MB，输出上限 256 KiB | 输出预算 + 进程开销 |
| 8 脚本并发 | +8–40 MB | 并发上限 8 |
| 事件库 50k 行 × 16 KiB | ≈800 MB 磁盘（估算） | 行数上限 × 分片上限 |
| 桌面空闲 | 150–300 MB | GPUI + 渲染资源 |
| 桌面 10k 轮 | 模型 ≤8 MB；进程 200–350 MB | 保留策略已封顶，渲染另计 |
| PWA 单页签 | 80–150 MB；模型 ≤8 MB | 浏览器基线 + 保留策略 |

补充口径：桌面当前是占位壳层，时间线未接真实会话，因此桌面行全部是「接线后」的模型估算，不是当前运行实测；PWA 为空闲时 `turns` 为空数组，单页签内存主要是浏览器基线。

### 4.3 内存是否泄漏

**当前没有已证实的无限内存泄漏。** 所有已知增长面都有上界：PTY ≤8、脚本 ≤8 并发/64 条保留/256 KiB 输出、广播 512、墓碑 64 条/300 秒、事件留存 50k 行、UI 500 轮/8 MB。

不能证实的部分必须说清楚：

- `WorkingSet64` 不回落不等于 Rust 泄漏。allocator 保留 arena、SQLite 页缓存、WS 峰值都会让工作集停在平台期。
- 判定泄漏需要固定负载下的**单调增长**证据，并用 `dhat`/UMDH/ETW 对比分配栈；本轮未做插桩实测。
- 唯一「无界」的是 §3 的磁盘字节面（7 天保护期内），它属于容量治理，不是内存泄漏。

## 5. 分期实施

### M1：事件日志字节硬上限（P0，1 个小 PR）

- Owned Paths：`crates/soxu-daemon/src/store.rs`、`state.rs`、`tests/retention.rs`、`docs/dev/resource-lifecycle-and-retention.md`（补注）。
- 语义：`max_bytes` 默认 1 GiB；`target = min(row_cap, age_cap, byte_cap)`，其中 `byte_cap` 按 `SUM(LENGTH(payload_json))` 从旧到新累计到预算；超限时忽略 `min_age`。
- 保留 `H`/`P` 单调；`after < P` 继续返回可诊断错误；每批删除仍限量。
- 验收：10k×16 KiB 夹具把 `max_bytes` 设为 32 MiB，库体积稳定在 32 MiB ±10%；`P/H` 不回退；关闭留存后不删。
- 回滚：`SOXU_EVENT_MAX_BYTES=0` 表示不启用字节上限。

### M2：任务句柄收口（P1，两处可独立 PR）

- PTY：`pty/{mod,session}.rs`；终态把 pump 句柄交给回收器，避免 self-join；新增 100 次短会话后线程数平台期断言。
- 脚本：`scripts/runner.rs`；drain 句柄入 `JoinSet`，run 终态/关停有界 join；新增 abort/shutdown 后任务归零断言。

### M3：进程树硬收敛（P1，独立设计）

- Windows：创建进程后 `AssignProcessToJobObject`，job 设 `KILL_ON_JOB_CLOSE`；保留 `taskkill /T` 作为兜底。
- Unix：`setsid` + 进程组信号，非组长场景明确降级。
- 验收：PTY 内派生孙进程，shutdown 后枚举 PID 与 job 成员，全部退出；权限失败路径有日志与 `ReapUnconfirmed`。

### M4：观测基线（P1）

- `scripts/collect-runtime-metrics.ps1` 扩展：PTY 活动/墓碑、脚本 active/retained、drain 任务数、`freelist_count`、WAL 帧数。
- 固定负载表：空载 / 1 PTY / 8 PTY / 2 脚本 / 1k 事件 / 10k 事件；每项三次采样。
- 不在 CI 跑长负载；报告入 `docs/dev/runtime-baseline-*.md`。

### M5：UI 接线前置（P2）

- **先修 P0**：`simulateSeqCatchup` 改为分页续读，游标只推进到最后一条已应用事件；补 600/1200 条积压用例。
- 桌面时间线接入真实会话时，同 PR 内提供：`pinned` 保留、字节预算、切换会话释放旧模型、订阅取消。
- PWA 补「切换会话释放旧 `turns`」与 IndexedDB/本地存储配额检查。

## 6. 需要裁决

| 编号 | 问题 | 建议 | 影响 |
| :--- | :--- | :--- | :--- |
| D1 | 事件留存默认值 | 保留 50k 行 / 7 天，新增 1 GiB 字节上限 | 超限后旧客户端需重取快照 |
| D2 | `VACUUM` 是否默认开启 | 保持默认关闭，提供显式维护命令 | 磁盘不自动缩容，但避免锁与双倍空间 |
| D3 | PTY 输出是否单独设更短保留 | 建议 24 小时或 256 MiB，控制类事件保留 7 天 | 终端回放窗口变短 |
| D4 | Windows Job Object 是否纳入 | 建议纳入，作为进程树硬保证 | 增加平台代码与测试成本 |

## 7. 参考与来源

| 来源 | 采用点 | 边界 |
| :--- | :--- | :--- |
| **t3code** `OrchestrationEventStore.ts:47`、`apps/server/src/orchestration-v2/EventStore.ts` | 双游标 `H`/`P`、越界重取快照、分批删行 | 其 1 天留存是产品参数，不直接复用 |
| **paseo** `packages/server/src/terminal/terminal-restore.ts`、`terminal-session-controller.ts`、`chunked-transport.ts` | 快照成功才替换待发数据、按能力分块、背压 | 终端输出可被快照覆盖，审批/生命周期事件不可 |
| **padu** `apps/desktop/src/app/runtime.rs`（约 L2721） | 释放运行时前证明空闲（无 turn、无后台、Idle/Failed） | 其 provider 生命周期不等同 PTY/daemon 关停 |
| SQLite | `wal_checkpoint` 模式、`freelist_count`、`VACUUM` 代价 | PASSIVE 不缩 WAL；VACUUM 需双倍空间 |
| Tokio | `Lagged` 语义、`kill_on_drop` 边界、`JoinHandle` detach | 广播层不负责游标；drop 不保证子孙树 |
| Windows | Job Object、ConPTY 句柄所有权 | 句柄关闭 ≠ 子孙进程终止 |

官方链接：

- <https://sqlite.org/wal.html> · <https://sqlite.org/c3ref/wal_checkpoint_v2.html> · <https://sqlite.org/lang_vacuum.html>
- <https://docs.rs/tokio/latest/tokio/sync/broadcast/index.html> · <https://docs.rs/tokio/latest/tokio/process/struct.Command.html#method.kill_on_drop> · <https://docs.rs/tokio/latest/tokio/task/struct.JoinHandle.html>
- <https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects> · <https://learn.microsoft.com/en-us/windows/console/pseudoconsoles>
- <https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo> · <https://docs.rs/dhat/latest/dhat/>

## 8. 本轮调研的经验

1. **旧治理文档会滞后于代码**：`resource-lifecycle-and-retention.md` 的 7 项缺陷中 5 项已在 `#164`/`#168`/`#171`/`#172`/`#176` 修复。派发前必须先按 `file:line` 复核，不能把文档当现状。
2. **「泄漏」与「不归还」要分开**：RSS 平台期、freelist、allocator arena 都不是泄漏；只有固定负载下单调增长 + 分配栈证据才算。
3. **行数上限挡不住字节放大**：16 KiB 分片让 5 万行等于 800 MB；任何按行计的预算都必须配字节上限。
4. **`min_age` 是保护期，也是风险窗口**：它保证不删年轻数据，同时让突发写入在窗口内无界增长。
5. **SQLite `LENGTH(text)` 是字符数不是字节数**：中文 payload 会少算约 3 倍，字节预算必须用 `LENGTH(CAST(x AS BLOB))`，诊断与裁剪共用同一表达式，避免口径漂移。
6. **多条件留存要先定义集合运算**：行数与时长的「交集」是保护语义，字节预算的「并集」是硬上限；把三者一律取 `min` 会让字节上限被 7 天保护期架空。
