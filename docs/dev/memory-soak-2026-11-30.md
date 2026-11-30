# 扩展负载与内存长跑取证（2026-11-30）

> 归属：`Part of #210`｜本轮只做**测量与证据**，不改生产代码；发现疑点单列「待核验」，不写成已修复。
> 上游口径：[`memory-safety-plan-2026-11-29.md`](memory-safety-plan-2026-11-29.md)（M1/M4）、[`resource-lifecycle-and-retention.md`](resource-lifecycle-and-retention.md)。
> 采样口径唯一来源：[`scripts/collect-runtime-metrics.ps1`](../../scripts/collect-runtime-metrics.ps1)（v3）；驱动脚本：[`scripts/extended-load-soak.ps1`](../../scripts/extended-load-soak.ps1)。
> 前置固定负载七场景（约 20 秒窗口）见 `fixed-load-baseline.ps1`；本文只覆盖它未测的四类扩展负载。

## 1. 结论摘要

| 场景 | 状态 | 峰值 | 斜率 | 单调增长 | 一句话判定 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `pty-throughput`（8 PTY × 16 KiB，300 s 满载 + 300 s soak） | 实测 | daemon 工作集 31.9 MB；进程树 881 MB | daemon +3.9 KB/s（满载）→ **+2.3 KB/s（soak）**；树 +130.7 → +27.4 KB/s | 单调但**减速** | 无按会话线性增长迹象：句柄 +1、线程 −2、树成员恒定 18 |
| `script-8`（8 并发 × 3 轮，打满 256 KiB 输出预算） | 实测 | daemon 工作集 18.9 MB；树成员 10 | 序列判定 no-sustained-growth | 否 | 线程 38→18、句柄 189→171、树成员 10→2 **全部回落** |
| `retention`（8 MiB 预算 + 15 s 维护间隔 + 真实 PTY 输出） | 实测 | payload 16,309,554 B（两轮维护之间） | 稳态后 payload 在预算上界振荡 | 否 | 末次 payload 8,387,779 B = **预算 −0.01%**；`freelist` 2,694 页待 VACUUM |

**结论一句话**：三场景均未观察到 daemon 进程级的单调增长或回收失败；工作集在 10 分钟窗口里仍缓慢上移（+5.2%，且增速衰减 1.7×），配合「句柄/线程/树成员持平」更像分配器抖动而非对象泄漏，但这只是**观测事实**，成因待后续更长时间窗口核验。

## 2. 环境与口径

| 项目 | 值 |
| :--- | :--- |
| 二进制 | `target/debug/soxu-daemon.exe`，19,439,104 B，SHA-256 `30678721F8CC0296F79832DDB8C1B2FAD229E8AC3534CF676EA6667DBCB91E28`，构建时间 `2026-11-29T23:28:18Z` |
| 构建 | `cargo build -p soxu-daemon --locked`，Rust 1.99.1（mise 锁定），单路编译，耗时 141.6 s |
| 主机 | Windows 10.0.26300，AMD Ryzen 9 5900HX（8C/16T），物理内存 31.4 GB，PowerShell 7.6.9 |
| daemon 特性 | `SOXU_DAEMON_FEATURES=controlled_pty,managed_scripts`，每场景独立 `SOXU_DATA_DIR`（`$env:TEMP` 副本） |
| 采样 | 每 10 s（`script-8`/`retention` 为每 1~5 s）由采集子进程 `-SampleCount 1 -IncludeDescendants -MaxTreeMembers 512 -Json` 落一份报告；采样与加压并行，不阻塞吞吐读数 |
| 安全闸门 | 开跑前可用内存 ≥ 6.4 GB 且无并发 `cargo`/`rustc`；运行中可用内存 < 3 GB、进程树工作集 > 1.5 GiB、证据盘 < 5 GB 立即停机 |
| 统计纪律 | `delta = max - min`；缺测值不进 min/max/mean，不以 0 顶替；斜率是最小二乘算术结果，不做显著性判定 |

「单调增长」判定是**机器口径**：同一指标的相邻样本连续上升 ≥ 5 次且首末相对增幅 ≥ 0.5% 记为 `sustained-growth`。它只描述算术事实，**不等价于泄漏结论**——事件库字节在满速写入下必然判为增长。

## 3. 场景一：`pty-throughput`（8 PTY 满载 300 s + soak 300 s）

- 负载：8 个受控 PTY，每周期每 PTY 写入 16 KiB（协议单次上限 8 KiB，拆 2 片，每片以 CRLF 结束以适配控制台规范模式）；PTY 内执行读 stdin 并丢弃、每行回写 512 字符的消费端循环，形成输入/输出双向流量。
- 实际达成：6,586 周期 / 105,376 次 `write_pty` / 输入 823.2 MiB / 603.2 s ⇒ **1.365 MiB/s**，`write_pty` 失败 0 次，0 条警告。
- 目标 2 MiB/s **未达成**，原因在客户端侧而非 daemon：同脚本 `ChunkKiB=8/32/64` 探针分别为 2.17 / 1.19 / 1.15 MiB/s（并发升高反而变慢，是 PowerShell 每 RPC 的调用开销与线程争用所致），期间 daemon 工作集稳定在 29.6~31.9 MB、CPU 未见饱和。因此**不能**用这条读数断言 daemon 上限。

### 3.1 daemon 本体时间序列（10 分钟，60 份采样）

| 指标 | 满载 300 s 斜率 | soak 300 s 斜率 | 首→末 | 首/末 1 分钟均值 | 连续上升 |
| :--- | ---: | ---: | ---: | ---: | ---: |
| 工作集 | +3.90 KB/s（29.63→30.97 MB） | +2.29 KB/s（30.98→31.19 MB） | 29.63→31.19 MB（+5.2%） | +3.47% | 9 |
| 峰值工作集 | +4.19 KB/s | +2.36 KB/s | 29.63→31.92 MB | +3.94% | — |
| 私有提交 | +2.29 KB/s | +1.91 KB/s（末段 Δ −90 KB） | 17.65→18.34 MB | +4.05% | 2 |
| 句柄 | 0 | −0.1/s（281→267，回落） | 279→280 | +0.36% | 1 |
| 线程 | 0 | −0.1/s（28→27） | 29→28 | −4.41% | 1 |
| 进程树工作集 | +130.7 KB/s（830.6→869.3 MB） | +27.4 KB/s（870.4→881.1 MB） | 830.6→881.1 MB | +3.73% | 8 |
| 进程树成员数 | 0 | 0 | 18 | 0 | 0 |

**子进程拆分**：工作集增量几乎全在进程树而不在 daemon 本体——10 分钟里 daemon 只 +1.56 MB，进程树 +50.6 MB（8 个 `powershell.exe` 受控 shell 及其 conhost）。daemon 侧结构计数（句柄/线程/树成员）全程基本不动，说明**不是会话对象泄漏**；受控 shell 侧的持续上移（增速同样衰减 4.8×）更可能来自控制台回滚缓冲/ConPTY 输出缓存，属待核验项，见 §7。

### 3.2 事件库与 1 GiB 预算（默认配置，顺带取证）

| 事实 | 值 |
| :--- | :--- |
| 事件行数 | 14,776 → 818,620（末样本） |
| payload 字节 | 20.8 MB → **1,073,851,266 B** |
| 对 1 GiB（1,073,741,824 B）偏差 | **+0.01%**，落在 M1「±10%」验收内 |
| 主库文件 | 24.6 MB → 1,403,392,000 B |
| `freelist_count` | 27,801 页 = 113,872,896 B（页大小 4096） |
| 序号事实 | `headSeq = newestSeq = 818,620`、`prunedThrough = 66,448`、`oldestSeq = 66,449` |
| WAL | 4.1 MB → 64,881,792 B（维护轮次 `PASSIVE` checkpoint 后回落） |

即：默认 1 GiB 字节预算在 300 s 维护间隔下把 payload 精确压在预算上界，文件比 payload 多出的 ~113 MB 是**已删行留下的空闲页**，符合「VACUUM 默认关闭」的既定取舍（M6-D1 待裁决项）。

## 4. 场景二：`script-8`（8 并发受管脚本 × 3 轮，输出预算打满）

- 夹具：`ping -l 65500 -n 10 127.0.0.1`，单次输出约 655 KB，稳定越过 `SCRIPT_OUTPUT_LIMIT_BYTES = 256 KiB`（`crates/soxu-daemon/src/scripts/runner.rs:36`）；`ping` 非 shell 解释器，符合清单策略。
- 结果：3 轮 × 8 个 run 全部 `exited`，每轮窗口 ≈10.2 s（2.4~12.7 / 45.6~55.9 / 88.8~99.4 s），0 警告。

| 轮次 | 活动 run | 终态 | 线程（运行中/静息） | 句柄（运行中/静息） | 树成员（运行中/静息） | 树工作集（运行中/静息） |
| :--- | ---: | :--- | ---: | ---: | ---: | ---: |
| 1 | 8 | 全 `exited` | 38 / 18 | 187 / 171 | 2 / 2 | 28.7 / 28.4 MB |
| 2 | 8 | 全 `exited` | 36 / 18 | 189 / 171 | 10 / 2 | 29.1 / 28.7 MB |
| 3 | 8 | 全 `exited` | 35 / 18 | 188 / 171 | 2 / 2 | 29.1 / 28.8 MB |

- daemon 工作集 13.9→18.9 MB（含启动预热），整段序列判定 `no-sustained-growth`。
- 结束后 30 秒：线程回到 18（tokio 阻塞池按空闲超时收缩）、句柄回到 171（比运行中低 16~18）、进程树成员回到 2，**未见 drain 线程或子进程滞留**。
- 事件库几乎不动（行数 ≤72、payload ≤24,237 B、主库 94,208 B 恒定），说明脚本输出走内存预算而非事件流，符合 `runner.rs` 的 `RunOutput` 设计。

## 5. 场景三：`retention`（8 MiB 预算 + 15 s 维护间隔 + 真实 PTY 输出）

- 配置：`SOXU_EVENT_MAX_BYTES=8388608`、`SOXU_EVENT_MIN_AGE_SECS=0`、`SOXU_EVENT_RETENTION_INTERVAL_SECS=15`、`SOXU_EVENT_VACUUM` 未开（VACUUM 只在显式开关下测，本轮不测）。
- 负载：单 PTY 真实输出 1,600 行 × 8,180 字符 ≈ 13.1 MB，明显越过 8 MiB 预算。

| 事实 | 值 |
| :--- | :--- |
| 末次 payload | **8,387,779 B**，对预算 8,388,608 B 偏差 **−0.01%** |
| 采样期最大 payload | 16,309,554 B（两轮维护之间，+94.4%） |
| `headSeq` / `newestSeq` | 8,831 / 8,831 |
| `prunedThrough` / `oldestSeq` | 4,361 / 4,362（最旧现存行正好接在裁剪边界之后） |
| 事件行数 | 4,470（4470 × ~1877 B ≈ payload，口径自洽） |
| 主库 | 22,970,368 B / 5,608 页 |
| `freelist_count` | 2,694 页 = 11,034,624 B（占文件 48%） |
| daemon 工作集 | 19.53→19.94 MB（Δ 413,696 B）；句柄恒 175、线程 19~22、树成员 4 |

**判定**：字节预算确实按「突破 `min_age` 也要裁」的语义生效（`minAge=0` 只是把年龄条件也放开，二者同向）；两轮维护之间的 payload 峰值可达预算的 1.94 倍，**超调上界由维护间隔与写入速率共同决定**，不是固定 ±10%，这一点需要在验收口径里说清。

### 5.1 `after_seq` 探针与**待核验语义缺口**

| 探针 | 观测 |
| :--- | :--- |
| `GET /api/events?after_seq=0&limit=1` | 返回首条 `seq = 4362` |
| `GET /api/events?after_seq=2&limit=1` | 返回首条 `seq = 4362` |
| `GET /api/events?after_seq=0&limit=5` | `seq = 4362,4363,4364,4365,4366`；`latest_seq = 8831` |

行为与源码一致：`query_events_after` 在 `after_seq < pruned_through` 时**静默钳制**到 `pruned_through` 再续读（`crates/soxu-daemon/src/store.rs:1036-1043`），理由是「快照先行 ⇒ 钳制安全」，且报错会让客户端拿旧游标反复重连。

**待核验语义缺口（本轮未能判定为通过）**：
1. `RpcResultData::Events` 只有 `events` 与 `latest_seq` 两个字段（`crates/soxu-protocol/src/rpc.rs:271-274`），`EventsQuery` 也只接受 `after_seq`/`limit`（`crates/soxu-daemon/src/server.rs:20-23`），**没有 `earliest_available_seq` / `truncated` / `gap` 之类的显式标志**。
2. 因此客户端请求 `after_seq=0` 与 `after_seq=2` 拿到完全相同的结果，无法区分「本来就连续」与「中间 4,361 行已被裁剪」；WebSocket 握手侧虽然有 `snapshot_seq`，但也未表达裁剪边界。
3. 本轮只证明了「钳制不丢状态」这一设计意图在**服务端**成立（旧游标能推进、尾部可读完），**没有**证明客户端可感知陈旧游标。是否需要在协议里补一个显式标志，属于契约变更，需主控裁决后另开 PR。

## 6. 架构性观察

1. **daemon 本体与进程树要分开看**：满载 10 分钟里 daemon 只 +1.56 MB，进程树 +50.6 MB；只报「进程树工作集」会把受控 shell 的增长算到 daemon 头上，只报 daemon 会漏掉 PTY 侧的真实占用。两者必须并列。
2. **结构计数比字节数更能判定泄漏**：三场景里句柄、线程、进程树成员在稳态下全部持平或回落（`script-8` 结束后 38→18 / 189→171 / 10→2），而字节读数存在缓慢上移——这正是「按对象计数 + 按字节观察」双口径的价值。
3. **两套预算的语义差异**：事件 payload 预算（8 MiB/1 GiB，字节口径，突破 `min_age`）在实测里精确命中；脚本输出预算（256 KiB/run）走的是 `RunOutput` 内存截断，**不进事件流**，因此只能从内存与线程侧观察，无法从事件库取证。
4. **空闲页与 VACUUM**：8 MiB 预算下 freelist 占文件 48%，默认不 VACUUM 意味着「payload 受控 ≠ 文件受控」，两者差值需要写进 M6 的裁决依据。

## 7. 未测边界（不得外推）

| 项 | 原因 |
| :--- | :--- |
| release 二进制对比 | 时间/磁盘允许性未满足，本轮未构建 release；**禁止**用 debug 数值外推 release 的内存与吞吐 |
| 真实 ≥2 MiB/s 输入吞吐 | 客户端（PowerShell）每 RPC 开销把实测压在 1.365 MiB/s；daemon 上限仍未知 |
| 脚本输出截断事实 | `RunOutput::truncated()` / `dropped_bytes()` 与 `ScriptRunner::active_drains()` 只存在于进程内（`crates/soxu-daemon/src/scripts/runner.rs:471`），**无 RPC 暴露**；本轮只能用线程/句柄/树成员做代理，不能声称「drain 归零」 |
| 事件 `after_seq` 客户端可感知性 | 协议无显式陈旧游标标志，见 §5.1 |
| VACUUM 效果 | `SOXU_EVENT_VACUUM` 默认关闭，本轮未打开测（如需按 `-TestVacuum` 单独取证） |
| 默认 50k 行 / 7 天年龄裁剪 | 本轮只触发字节预算路径，行数与年龄两条边界未单独加压 |
| 平台与规模 | 仅 Windows / 单机 / 8 PTY；Linux cgroup、macOS 未测 |
| `retention` 的「2× 预算」等待条件 | 生产量约 13.1 MB 低于 2×8 MiB，等待条件由 120 s deadline 收口（脚本如实记录，不伪造达标） |

## 8. 证据

- 原始 JSON（每份 ≤ 64 KB，随仓库版本化）：[`evidence/memory-soak-2026-11-30/`](evidence/memory-soak-2026-11-30/)
  - `pty-throughput.json`：10 分钟 60 份采样时间序列、窗口对比、斜率、安全阈值。
  - `script-8.json`：三轮逐轮运行中/静息指标与终态。
  - `retention.json`：36 份采样、`after_seq` 探针与留存事实。
- 说明：`script-8.json` 由改标签前的脚本版本产出，其 `roundsDetail` 里的 `baselineMetrics` / `peakMetrics` 两个键**实际存的是运行期间相邻两份探针**（不是启动前基线），本文 §4 已按真实语义引用；标签问题已在脚本中更正。

## 9. 复现

```powershell
# 单路 debug 构建（其它场景共用同一二进制）
cargo build -p soxu-daemon --locked

# 场景一：8 PTY × 16 KiB，满载 300 s + soak 300 s
pwsh -NoProfile -File scripts/extended-load-soak.ps1 -Scenario pty-throughput

# 场景二：8 并发脚本 × 3 轮
pwsh -NoProfile -File scripts/extended-load-soak.ps1 -Scenario script-8

# 场景三：8 MiB 预算 + 15 s 维护间隔
pwsh -NoProfile -File scripts/extended-load-soak.ps1 -Scenario retention

# 算术与口径自检（不启动守护进程、不施加负载）
pwsh -NoProfile -File scripts/extended-load-soak.ps1 -SelfTest
```

## 10. AOCI 对齐状态（本 PR 不做语义写入）

- 已执行：`aoci_maintain` → `blocked / acknowledge_observed_evidence` → `aoci.exe scope acknowledge --reviewed-by soxu-agent-210`（`status=applied`，`observed_pending_review 7→0`，`managed_scope.aligned=true`）。
- 再次 `aoci_maintain` 返回 `authoring_required`，机器签发批次 `c85efaa2…` 共 **54 项**（29 新建 + 25 更新），其中 **29 项是与本 PR 无关的既有 unbaselined 欠账**（例如 `crates/soxu-core/src/process_job.rs`、`crates/soxu-core/src/process_tree.rs`、`apps/mobile-web/scripts/*.mjs`、`docs/dev/conpty-*.md`、`scripts/experiments/conpty-cancel/**`、`scripts/fixed-load-baseline.ps1`）。
- 裁决（主控，2026-11-30）：本测量 PR 不为上述既有欠账作者化语义，**AOCI 资产保持不动**（除已完成的 scope acknowledge）；对齐欠账另开治理项处理。
- 后果：本轮 AOCI 认知状态仍为 `uncertain`，本文新增的两个脚本与本文自身尚未进入正式索引；本 PR **不包含任何 AOCI 托管资产改动**（`aoci.txt` / `aoci.code.txt` / `aoci.meta.txt` / `.aoci/config.json` / `.aoci/baseline.json` 均与 `main` 逐字节一致，scope acknowledge 的机器基线指纹不随本 PR 提交）。
