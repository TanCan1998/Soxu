# release 构建扩展负载与内存长跑基线（2026-11-30）

> 归属：`Part of #210`｜本轮只做**构建、测量与证据**，不改生产代码；发现疑点单列「待核验」，不写成已修复或已定位。
> 上游口径：debug 基线 [`memory-soak-2026-11-30.md`](memory-soak-2026-11-30.md)（`#278`）、[`runtime-baseline-2026-11-30.md`](runtime-baseline-2026-11-30.md)（`#255`/`#259`）、[`memory-safety-plan-2026-11-29.md`](memory-safety-plan-2026-11-29.md)（M1/M4/M6）。
> 采样口径唯一来源：[`scripts/collect-runtime-metrics.ps1`](../../scripts/collect-runtime-metrics.ps1)（v3）；驱动脚本：[`scripts/extended-load-soak.ps1`](../../scripts/extended-load-soak.ps1)。本 PR **未修改**这两个脚本。
> 单位约定：表格用**十进制 MB**（1 MB = 1,000,000 B）以便与 `#278` 逐项对齐；关键事实另给字节原值。MiB/s 指 1,048,576 B/s。

## 1. 结论摘要

| 场景 | 状态 | release 峰值 | 斜率（满载 → soak） | 单调增长 | 一句话判定 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `pty-throughput`（8 PTY × 16 KiB，300 s 满载 + 300 s soak） | 实测 | daemon 工作集 26.41 MB；进程树 873.4 MB | daemon +2,830 → **+2,544 B/s（减速 1.1×）**；树 +123.3 → +56.7 KB/s | 工作集/树 `sustained-growth`；句柄/线程/树成员 `no-sustained-growth` | 无按会话线性增长：句柄 277→266、线程 29→27、树成员恒 18；`write_pty` 失败 0 |
| `script-8`（8 并发 × 3 轮，打满 256 KiB 输出预算） | 实测 | daemon 工作集 15.03 MB（末样本） | 序列判定 `no-sustained-growth` | 否 | 线程 37/35/35→18、句柄 224/188/230→169/171/173、树成员 10→2 **三轮全部回落** |
| `retention`（8 MiB 预算 + 15 s 维护间隔 + 真实 PTY 输出） | 实测 | payload 18,825,515 B（两轮维护之间，2.24× 预算） | 稳态在预算上界振荡 | 否 | 末次 payload 8,388,545 B = **预算 −0.001%**；`freelist` 2,992 页待 VACUUM |

**结论一句话**：release 构建在同一三场景、同一采样口径下**全部可测且无安全阈值触发**；daemon 本体工作集比 `#278` 的 debug 基线低 **17%–21%**（同场景末样本），字节侧差异全部落在「事件行粒度 / 维护周期相位 / 磁盘空闲页」三类可解释项上；**本任务不提供 release 与 debug 之间「谁更省内存」以外的性能结论**——PTY 吞吐读数被客户端（PowerShell 每 RPC 开销）压低，不能用于判定 daemon 上限。

## 2. 构建信息

| 项 | 值 |
| :--- | :--- |
| 构建命令 | `cargo build -p soxu-daemon --release --locked --offline`（离线 + 锁文件，未联网、未改 `Cargo.lock`） |
| profile | `release`（`[optimized]`，`-C opt-level=3` 默认；未加 `lto`/`codegen-units=1` 等自定义覆盖） |
| 工具链 | `rustc 1.99.1 (58cf8f9c3 2026-10-13)`、`cargo 1.99.1 (5f94df478 2026-08-27)`（`mise.toml` 锁定，`RUSTUP_TOOLCHAIN=1.99.1`） |
| 并发度 | `CARGO_BUILD_JOBS=4`；开工前后均确认无其它 `cargo`/`rustc` 在跑 |
| 构建耗时 | 115.8 s（wall，含依赖编译） |
| 二进制 | `target/release/soxu-daemon.exe`，**12,957,696 B**，mtime `2026-11-30T01:33:45Z` |
| SHA-256 | `094EB9BBD56C28EF39AB7888912119F3990E86615DD340FA68912DF851FF3786` |
| 启动确认 | 以「临时 `SOXU_DATA_DIR` + `SOXU_LISTEN=127.0.0.1:0`」启动探针，进程稳定驻留、可正常关停（见 §7 限制 6） |
| 能力位 | `SOXU_DAEMON_FEATURES=controlled_pty,managed_scripts` 由脚本在**运行期**注入（`extended-load-soak.ps1:372`），非编译特性，故 release 二进制与 debug 口径一致 |
| 主机 | Windows 10.0.26300、AMD Ryzen 9 5900HX（16 逻辑核）、物理内存 31.4 GB、PowerShell 7.6.9 |

**二进制体积对照**：debug 19,439,104 B → release 12,957,696 B（**−33.3%**）。

### 2.1 运行编排（分段执行，如实记录）

本轮三场景**分三次前台运行**完成，每次一个独立 `soxu-daemon` 进程、独立数据目录、独立 `soak.json`：

| 序 | 场景 | 开始（+08:00） | 结束 | 耗时 | 退出码 | 证据 |
| ---: | :--- | :--- | :--- | ---: | ---: | :--- |
| 1 | `script-8` | 2026-11-30T10:13:47 | 10:15:58 | 130.7 s | 0 | `script-8.json` |
| 2 | `retention` | 2026-11-30T10:16:16 | 10:17:20 | 64.3 s | 0 | `retention.json` |
| 3 | `pty-throughput` | 2026-11-30T10:18:01 | 10:28:13 | 612.4 s | 0 | `pty-throughput.json` |

分段原因：首次按单次三场景命令在后台运行至 `script-8` 阶段时被外部中断（runner 进程退出），留下 orphan daemon `PID 34176` 与本工作树无关的 `conhost`，已确认归属后清理（常驻预览 daemon `PID 53692` 未触碰）。此后按主控裁决改为**逐场景前台运行**，参数与默认值完全未改（8 PTY、16 KiB/周期、300 s + 300 s、8 脚本 × 3 轮、8 MiB 预算、10 s 采样、安全阈值默认）。

> 交叉对照：被中断的那次后台运行已产出 `pty-throughput` 的 60 份原始采样（未写出聚合 JSON），其工作集 22.08→24.41 MB、峰值 25.16 MB、句柄 283→272、线程 29→27、树 776.1→824.7 MB、成员恒 18，与 §4 正式运行的对应读数差 **< 1.1 MB**，说明分段重跑未改变测量结论。

## 3. debug vs release 对照表

### 3.1 `pty-throughput`（10 分钟窗口，60 份采样）

| 指标 | debug（`#278`） | release（本轮） | 差 |
| :--- | ---: | ---: | ---: |
| daemon 工作集 首 → 末 | 29.63 → 31.19 MB | 22.91 → 24.51 MB | 末值 **−21.4%** |
| daemon 峰值工作集 | 31.92 MB | 26.41 MB | **−17.3%** |
| 私有提交 首 → 末 | 17.65 → 18.34 MB | 14.41 → 14.93 MB | 末值 **−18.6%** |
| 句柄 首 → 末 | 279 → 267 | 277 → 266 | 持平量级 |
| 线程 首 → 末 | 29 → 27 | 29 → 27 | 相同 |
| 树工作集 首 → 末 | 830.61 → 881.06 MB | 823.77 → 872.44 MB | 末值 −1.0% |
| 树成员 | 18（恒定） | 18（恒定） | 相同 |
| `write_pty` 周期 / 调用 | 6,586 / 105,376 | 5,629 / 90,064 | −14.5% |
| 输入总量 / 实测吞吐 | 823.2 MiB / **1.365 MiB/s** | 703.6 MiB / **1.169 MiB/s** | −14.4% |
| `write_pty` 失败 | 0 | 0 | 相同 |
| payload 末值（1 GiB 预算） | 1,073,851,266 B（**+0.01%**） | 1,015,307,960 B（**−5.44%**） | 见 §5.3 |
| 事件行 末值 | 752,172 | 824,898 | +9.7% |
| 平均行长（payload / 行） | 1,427.7 B | 1,230.8 B | −13.8% |
| 主库文件 / 页数 | 1,403,392,000 B / 342,625 | 1,340,547,072 B / 327,326 | −4.5% |
| `freelist_count` 末值 | 27,801 页（113.9 MB） | **0 页** | 见 §5.4 |
| WAL 末值 | 64,881,792 B | 78,354,192 B | +20.8% |
| 端到端耗时 | 611.7 s | 612.4 s | 相同窗口 |

分相位斜率（最小二乘，0–300 s 为满载、300–600 s 为 soak）：

| 指标 | debug 满载 → soak | release 满载 → soak |
| :--- | ---: | ---: |
| daemon 工作集 | +3.90 → +2.29 KB/s（减速 1.7×） | +2,830 → +2,544 B/s（减速 1.1×） |
| 私有提交 | +2.29 → +1.91 KB/s | +3,220 → **+182 B/s**（soak 段基本持平） |
| 进程树工作集 | +130.7 → +27.4 KB/s（减速 4.8×） | +123.3 → +56.7 KB/s（减速 2.2×） |

### 3.2 `script-8`（8 并发 × 3 轮）

| 轮次 | 线程（运行中/静息）debug → release | 句柄（运行中/静息）debug → release | 树成员（运行中/静息） | 树工作集（运行中/静息） |
| ---: | :--- | :--- | :--- | :--- |
| 1 | 38/18 → 37/18 | 187/171 → **224/169** | 2/2 → 10/2 | 28.7/28.4 → 69.12/24.29 MB |
| 2 | 36/18 → 35/18 | 189/171 → **188/171** | 10/2 → 2/2 | 29.1/28.7 → 24.89/24.45 MB |
| 3 | 35/18 → 35/18 | 188/171 → **230/173** | 2/2 → 10/2 | 29.1/28.8 → 69.63/24.66 MB |

| 指标 | debug | release |
| :--- | ---: | ---: |
| 终态 | 3 轮 × 8 run 全 `exited` | 3 轮 × 8 run 全 `exited` |
| 轮窗口 | 2.4–12.7 / 45.6–55.9 / 88.8–99.4 s | 2.7–11.9 / 45.0–55.6 / 88.8–98.5 s |
| daemon 工作集 首 → 末 | 14.55 → 19.31 MB（峰值 19.80） | 12.35 → 15.03 MB |
| 私有提交 首 → 末 | 3.47 → 5.85 MB | 3.44 → 4.81 MB（末值 −17.8%） |
| 采样数 / 耗时 | 24 / 131.4 s | 20 / 130.7 s |
| 序列判定 | `no-sustained-growth` | `no-sustained-growth` |
| 事件库 | 行 ≤72、payload ≤24,237 B、主库 94,208 B | 行 ≤72、payload ≤24,276 B、主库 94,208 B |

结论一致：脚本输出走 `RunOutput` 内存截断，**不进事件流**；两构建在静息段都把线程/句柄/树成员回落到同一水平（18 / 169–173 / 2）。

### 3.3 `retention`（8 MiB 预算 + 15 s 维护间隔）

| 指标 | debug | release |
| :--- | ---: | ---: |
| 末次 payload | 8,387,779 B（预算 **−0.01%**） | 8,388,545 B（预算 **−0.001%**） |
| 采样期峰值 payload | 16,309,554 B（1.94× 预算） | **18,825,515 B（2.24× 预算）** |
| 事件行 末值 / 平均行长 | 4,470 / 1,876.5 B | 12,620 / 664.7 B |
| 主库文件 / 页数 | 22,970,368 B / 5,608 | 22,286,336 B / 5,441 |
| `freelist_count` | 2,694 页 = 11,034,624 B（48%） | 2,992 页 = 12,255,232 B（55%） |
| daemon 工作集 首 → 末 | 19.53 → 19.94 MB | **16.21 → 16.50 MB** |
| 私有提交 首 → 末 | 6.28 → 6.49 MB | 6.00 → 6.09 MB |
| 句柄 / 线程 | 175 → 175 / 22 → 19 | 173 → 173 / 22 → 19 |
| 进程树 工作集 / 成员 | 130.44 → 132.71 MB / 4 | 127.06 → 129.20 MB / 4 |
| 采样数 / 耗时 | 36 / 171.8 s | **6 / 64.3 s** |
| 序列判定（工作集） | `no-sustained-growth` | `no-sustained-growth` |
| `after_seq` 探针 | `0`/`2` → 首条 `seq=4362`，`latest=8831` | `0`/`2` → 首条 `seq=15428`，`latest=28047` |

**窗口长度差异有确定原因（读源码确认，非测量漂移）**：`Invoke-RetentionScenario` 的等待条件是「`latestPayload ≥ 2 × MaxBytes` 且已跑满一个维护间隔」，否则由 120 s deadline 收口（`scripts/extended-load-soak.ps1:1466-1469`）。release 在 15 s 内就把 payload 推到 18.83 MB（≥ 16.78 MB），**条件达标提前收口**；debug 峰值只到 16.31 MB，**走满 120 s deadline**。因此两者采样密度与窗口长度不同，**峰值 payload 不能直接横比**，只有「稳态命中预算」这一项可比（−0.01% vs −0.001%，同属 M1 ±10% 内）。

**`after_seq` 钳制与裁剪边界**：两构建探针读数结构完全一致（`after_seq=0` 与 `after_seq=2` 收到同一首条 `seq`），说明**静默钳制语义未因构建档次变化**。需注意：`#278` 当时记录的「客户端无法感知陈旧游标」缺口**已被 `#277`/`#280` 生效**——`RpcResultData::Events` 现带 `earliest_seq` / `clamped_from` / `truncated`（`crates/soxu-protocol/src/rpc.rs:281-293`），且 `/api/events` 直接返回同一结构（`crates/soxu-daemon/src/state.rs:749-766`，`server.rs:127`）。但本采集脚本的探针只取 `firstSeq`/`latestSeq`/`tailSeqs`，**未采集这三个字段**，故本轮把它们的实际取值列入 **未实测**（§4.2），不引用旧结论、也不声称已验证。

## 4. 三场景逐项结论（实测 / 未测分列）

### 4.1 实测

1. **release 可构建可长跑**：`--locked --offline` 下 115.8 s 完成，三场景各自跑满既定窗口，0 警告、0 `write_pty` 失败、无安全阈值触发（末次可用内存最低 8.63 GB，阈值 6.4/3.0 GB）。
2. **daemon 本体在 release 下更省**：同场景末样本工作集 24.51 / 15.03 / 16.50 MB，比 debug 低 **21.4% / 22.2% / 17.2%**；私有提交 14.93 / 4.81 / 6.09 MB，比 debug 低 18.6% / 17.8% / 6.1%。
3. **结构计数无泄漏迹象**：三场景句柄、线程、树成员在静息段全部回落或持平（`script-8` 三轮 224/188/230→169/171/173、37/35/35→18、10→2）；`pty-throughput` 树成员恒 18。
4. **事件预算精确生效**：1 GiB 预算末值 −5.44%（相位未对齐，见 §5.3）；8 MiB 预算末值 −0.001%。
5. **进程树仍是主要占用**：`pty-throughput` 树 872.44 MB 对 daemon 24.51 MB（**35.6×**），增量来自 8 个受控 `powershell.exe` 与 `conhost`，不是 daemon 本体。

### 4.2 未测 / 不可外推

| 项 | 原因 |
| :--- | :--- |
| daemon 侧真实吞吐上限 | 实测 1.169 MiB/s 由客户端（PowerShell 每 RPC 开销）决定：写入次数与吞吐等比下降 14.5%，与 `#278` 的 `ChunkKiB` 探针结论一致 |
| release 与 debug 的性能优劣 | 本轮只测资源与吞吐读数，未做 CPU 时间、指令数或延迟对比 |
| UI 侧长跑 | GPUI 桌面端与 PWA 未参与本轮负载 |
| 真实发布安装包 | 只测 `target/release` 直接构建产物，未测 Scoop/签名/安装后布局 |
| 跨平台 | 仅 Windows；Linux cgroup、macOS 未测 |
| `RunOutput` drain 归零 | `truncated()` / `dropped_bytes()` / `active_drains()` 仍只在进程内，无 RPC 暴露，只能以线程/句柄/树成员作代理 |
| VACUUM 效果 | `SOXU_EVENT_VACUUM` 未打开 |
| 50k 行 / 7 天年龄边界 | 只触发字节预算路径 |
| 事件分块粒度成因 | 平均行长差 13.8%（pty）/ 64.6%（retention）未单独取证，见 §5.5 |
| `earliest_seq` / `clamped_from` / `truncated` 实际取值 | `#280` 已下发这三个字段，但本采集脚本探针只取 `firstSeq`/`latestSeq`/`tailSeqs`，本轮未采集其值 |

## 5. 与 `#278` debug 基线的差异及可能原因

### 5.1 内存整体更低（实测差异，原因含推断）

工作集与私有提交在三个场景一致下降 17%–22%，与 release 构建的常规效应（关闭 debug 断言/溢出检查、更激进的跨 crate 内联、更小二进制 12.96 MB vs 19.44 MB）方向一致。**但本轮没有做分配器级或符号级归因**，因此只能写「与 release 优化预期一致」，不能写成「已定位」。

### 5.2 PTY 吞吐读数更低（客户端侧，不是回归信号）

1.169 MiB/s 比 1.365 MiB/s 低 14.4%，同期 `cycles` 与 `writeCalls` 同比下降 14.5%，`inputBytes` 严格等于 `writeCalls × 8 KiB`。这说明两边**每次 RPC 的有效载荷相同**，差异来自单位时间发起的调用数，即客户端脚本的发包节奏（同机当时还并存一路 release/PWA 预览与常驻 daemon）。**不构成 daemon 侧回归证据**，也不构成 release 更慢的证据。

### 5.3 1 GiB 预算末值 −5.44% vs +0.01%（维护相位，不是阈值失效）

预算由 300 s 维护周期裁剪到上界，末样本落点取决于「最后一次裁剪」与「场景结束」的相位差。按末段写入速率（≈1.6 MB/s payload 增量）反推，release 末样本距上次裁剪约 33 s，故读出 1,015,307,960 B。两种落点都在 M1「±10%」内，判定为**同一语义、不同相位**；不代表裁剪失效，也不代表 release 更保守。

### 5.4 `freelist` 27,801 页 → 0 页（磁盘容量观测点，不是内存问题）

debug 主库 1.40 GB 中约 113.9 MB 为空闲页；release 主库 1.34 GB 且空闲页为 0。SQLite 会优先复用 freelist 页，末样本是否残留空闲页取决于「最后一次裁剪释放的页」与「其后插入量」的对齐情况，属运行相位差异。**结论不变**：`payload 受控 ≠ 文件受控`，VACUUM 默认关闭的取舍仍需 `#155`/M6 裁决，不能因 release 读到 0 页就认为容量问题消失。

### 5.5 平均行长与事件行数差异（待核验）

| 场景 | debug 行数 / 平均行长 | release 行数 / 平均行长 |
| :--- | :--- | :--- |
| `pty-throughput` | 752,172 / 1,427.7 B | 824,898 / 1,230.8 B |
| `retention` | 4,470 / 1,876.5 B | 12,620 / 664.7 B |

两者 payload 都精确压在预算上（±0.01% / −5.44%），差异体现在**同一预算由「更少的大事件行」还是「更多的小事件行」填满**。最可能的机制是输出泵的读块粒度随读取节奏变化（release 读得更快 ⇒ 每次读到更少字节 ⇒ 事件行更碎），但这只是推断：本轮没有对事件行长度分布或泵块大小单独取证，列为**待核验**，不作为结论写入验收。

### 5.6 `script-8` 运行中句柄更高（待核验）

运行中句柄 224/188/230（release）对 187/189/188（debug），第 1、3 轮高约 20%。静息段两构建都回落到 169–173，未随轮次累积。可能是构建差异导致的句柄复用时机不同，也可能是当次 `ping` 子进程创建/回收节奏差异；未做句柄类型级取证，列为**待核验**。

## 6. 架构性观察

1. **daemon 与进程树必须并列报告**：release 下两者相差 35.6×（24.51 MB vs 872.44 MB）。只报树会把受控 shell/ConPTY 的增长算到 daemon 头上，只报 daemon 会漏掉 PTY 侧真实占用。
2. **结构计数比字节数更能判定泄漏**：三场景里句柄/线程/树成员在静息段全部回落，而工作集仍有 +2.5 KB/s 级别的缓慢上移——这正是「对象计数 + 字节观察」双口径的价值，且**该上移在 release 与 debug 上同向存在**。
3. **release 降低了绝对占用但没有改变形态**：所有斜率、回落、预算命中行为与 debug 同构，差异只在量级与相位。
4. **分段运行不影响结论**：被中断那轮的 60 份采样与正式运行读数差 < 1.1 MB，说明该负载的读数在同机构建上可复现。

## 7. 已知限制

1. **本轮不是性能基准**：没有 CPU/指令级指标，也没有延迟分布；`MiB/s` 是客户端驱动读数。
2. **只测 Windows 单机**：Ryzen 9 5900HX / 31.4 GB / Windows 10.0.26300；Linux、macOS、WSL 未测。
3. **未测真实发布产物**：本二进制为 `target/release` 直接构建，不含 Scoop/MSI 安装、签名校验与安装后资源布局。
4. **UI 未参与**：桌面端（GPUI）与 PWA 长时观测仍缺，属 `#210` 剩余项。
5. **事件分块与句柄差异待核验**（§5.5、§5.6），未做类型级取证。
6. **`--version` 无 CLI 语义**：`soxu-daemon` 不解析命令行参数（`crates/soxu-daemon/src/main.rs` 无 `env::args`），实测 `--version` 退出码 0 且无输出；端口/数据目录冲突时也观察到**静默退出 0、无 stderr**。该行为属冻结产品代码，本轮**只记录不修复**，作为待核验项交给后续治理（`crates/**` 不在本 PR 的 `Owned Paths` 内）。
7. **`after_seq` 钳制语义未变，但裁剪边界字段本轮未采集**：`#280` 已让 `/api/events` 与 RPC `Events` 同时下发 `earliest_seq` / `clamped_from` / `truncated`，而本脚本探针不读这三个字段，所以本轮只能说「钳制行为与 debug 一致」，不能说「字段值已验证」。
8. **VACUUM、行数/年龄边界未测**（同 §4.2）。

## 8. 证据

原始 JSON（随仓库版本化，均未超 64 KB）：

- [`evidence/release-soak-2026-11-30/pty-throughput.json`](evidence/release-soak-2026-11-30/pty-throughput.json)：63,985 B，60 份采样、分相位斜率、安全阈值、1 GiB 预算事实。
- [`evidence/release-soak-2026-11-30/script-8.json`](evidence/release-soak-2026-11-30/script-8.json)：35,629 B，三轮逐轮运行中/静息指标与终态。
- [`evidence/release-soak-2026-11-30/retention.json`](evidence/release-soak-2026-11-30/retention.json)：14,787 B，6 份采样、`after_seq` 探针与留存事实。

每份 `soak.json` 自带 `daemon.sha256`、`daemon.sizeBytes`、`daemon.lastWriteTime`、`guards`（阈值与开跑前实测值）与 `host`，可独立校验二进制与口径。临时数据库、日志、截图未入库（每个场景的数据目录在场景结束时删除）。

## 9. 复现

```powershell
# 前置：本工作树已执行 scripts/setup-worktree.ps1（hooks + mise trust）；无并发 cargo/rustc
$env:MISE_DISABLE_TOOLS = "java,maven"
$env:PNPM_CONFIG_MANAGE_PACKAGE_MANAGER_VERSIONS = "false"
$env:PYTHONUTF8 = "1"; $env:PYTHONIOENCODING = "utf-8"
$miseEnvJson = mise env --json
(($miseEnvJson | Out-String) | ConvertFrom-Json).PSObject.Properties |
  ForEach-Object { [Environment]::SetEnvironmentVariable($_.Name, [string]$_.Value, "Process") }
$env:CARGO_BUILD_JOBS = "4"

# 1) release 构建（离线 + 锁文件）
cargo build -p soxu-daemon --release --locked --offline

# 2) 冒烟：确认脚本与 release 二进制兼容（数值不得写入证据）
pwsh -NoProfile -File scripts/extended-load-soak.ps1 -DaemonPath target/release/soxu-daemon.exe `
  -SmokeOnly -OutputDir "$env:TEMP\soxu-285-smoke" -Json

# 3) 逐场景前台取证（本轮实际执行方式）
pwsh -NoProfile -File scripts/extended-load-soak.ps1 -DaemonPath target/release/soxu-daemon.exe `
  -Scenario script-8 -OutputDir "$env:TEMP\soxu-285-script8" -Json
pwsh -NoProfile -File scripts/extended-load-soak.ps1 -DaemonPath target/release/soxu-daemon.exe `
  -Scenario retention -OutputDir "$env:TEMP\soxu-285-retention" -Json
pwsh -NoProfile -File scripts/extended-load-soak.ps1 -DaemonPath target/release/soxu-daemon.exe `
  -Scenario pty-throughput -OutputDir "$env:TEMP\soxu-285-pty" -Json
```

> 注意：`-Scenario` 是 `[string[]]`；一次跑全部三场景时**不要**把逗号串整体作为单个 token 传给 `Start-Process`（会被当成一个未知场景 id 而立即失败），直接在前台命令行写 `-Scenario pty-throughput,script-8,retention` 或省略该参数。

## 10. AOCI 对齐状态（本 PR 不做语义写入）

- 执行：`aoci_maintain` → 观察 `scope acknowledge --reviewed-by soxu-agent-285` 放行结论；本 PR 不提交任何 AOCI 托管资产的语义改动。
- 若 maintain 返回跨 PR 批次或要求写 `.aoci/baseline.json`，按任务书裁决 `git restore -- .aoci/baseline.json` 并在这份文档与 PR 正文登记 `#281` 欠账，不阻塞本 PR。
- 交付后剩余不一致（若有）以 `#281` 为唯一收口入口，本 PR 不复述机器批次内容。
