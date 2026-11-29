# 运行时资源基线（2026-11-30 固定负载三次采样）

> 工具：`scripts/collect-runtime-metrics.ps1`（采样，未改动）+ `scripts/fixed-load-baseline.ps1`（本轮新增：起负载、按间隔调用采集脚本、只做算术）。
> 目的：为 `docs/dev/memory-safety-plan-2026-11-29.md` 的 M4「指标脚本扩展 + 固定负载采样」提供同一口径的实测起点。
> 纪律：只记录测量值，不做收益换算、不做健康判定；实测与未测分列；debug 构建不与 release 对比。

## 1. 环境与口径

| 项 | 值 |
| :--- | :--- |
| 主机 | Windows 10.0.26300（31.4 GB 物理内存），PowerShell 7.6.9 |
| 工具链 | 项目 `mise` 锁定：rust 1.99.1、node 26.13.1、pnpm 12.21.0；`mise env --json` 注入后显式 `CARGO_TARGET_DIR=<worktree>/target` |
| sqlite3 | 3.50.6（采集脚本只读打开） |
| 二进制 | `target/debug/soxu-daemon.exe`（debug），19,412,480 B，构建于 2026-11-29T20:34:42Z |
| 二进制 SHA-256 | `6D1D6C1BE2ACFF6628314997CAD3A47322D431AFD6E35A89CCC05D1110540748` |
| 启动参数 | `SOXU_DATA_DIR=<TEMP 下场景目录>`、`SOXU_LISTEN=127.0.0.1:<内核分配的空闲端口>`、`SOXU_DAEMON_FEATURES=controlled_pty,managed_scripts` |
| 采样 | 每场景 3 次，间隔 1,000 ms；每个样本都是一份完整的采集脚本报告（`-IncludeDescendants -MaxTreeMembers 256 -Json`） |
| 汇总口径 | `min/max/mean/delta` 只做算术；缺测值不参与统计、不用 0 顶替；`delta = max - min` |
| 内存闸门 | 开跑前与每个场景前校验可用物理内存 ≥ 6.4 GB，并确认无并发 `cargo`/`rustc`；本次开跑时可用 9.84 GB |
| 进程口径 | `WorkingSet64` / `PeakWorkingSet64` / `PrivateMemorySize64` / 句柄数 / 线程数；进程树合计只累加可读成员 |
| 数据口径 | 文件长度 + `page_size` / `page_count` / `freelist_count` + `event_log` 行数与 `payload_json` 字节（`LENGTH(CAST(payload_json AS BLOB))`） |

负载全部经真实 RPC（`POST /api/rpc`）驱动：PTY 用 `open_pty`/`write_pty`/`close_pty`，脚本用 `run_script`/`stop_script`，事件由 PTY 真实输出写入 `event_log`。工作区在场景的临时数据目录里登记（`projects`/`workspaces` 行），脚本清单来自工作区根的 `paseo.json`——与产品同一条解析路径。**没有**直接向 `event_log` 插行造数据。

debug 构建的内存与体积普遍高于 release，下列数值不能直接当作发布版占用；同口径前后对比仍然有效。

## 2. 七场景实测（每场景三次采样）

单位：字节（`mean` 为三次采样算术均值）；`事件行`/`payload`/`主库` 取场景稳定后的同一观测点。

| 场景 | daemon 工作集 | 峰值工作集 | 私有提交 | 句柄 | 线程 | 树工作集合计 | 树私有合计 | 树成员 | 事件行 | payload | 主库文件 | page_count |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| idle（空载） | 14,548,992 | 14,548,992 | 3,543,040 | 158 | 21 | 25,403,392 | 5,419,008 | 2 | 0 | 0 | 94,208 | 23 |
| pty-1（1 PTY 空闲 shell） | 17,059,840 | 17,059,840 | 3,870,720 | 174 | 22 | 39,706,624 | 7,745,536 | 4 | 1 | 136 | 94,208 | 23 |
| pty-8（8 PTY 空闲 shell） | 18,079,744 | 18,079,744 | 5,328,896 | 237 | 29 | 123,351,040 | 23,207,936 | 18 | 8 | 1,088 | 94,208 | 23 |
| script-1（1 次脚本） | 17,321,984 | 17,321,984 | 4,182,016 | 168 | 23 | 33,759,232 | 7,024,640 | 3 | 2 | 659 | 94,208 | 23 |
| script-2（2 次脚本并发） | 17,717,930.667 | 17,717,930.667 | 4,587,520 | 178.333 | 26.333 | 39,789,909.333 | 8,440,490.667 | 4 | 4 | 1,318 | 94,208 | 23 |
| events-1k（目标 1,000 行） | 20,574,208 | 21,606,400 | 6,819,840 | 163 | 21 | 31,436,800 | 8,691,712 | 2 | 1,039 | 6,130,449 | 5,849,088 | 1,604 |
| events-10k（目标 10,000 行） | 20,738,048 | 21,757,952 | 7,196,672 | 165 | 18 | 31,571,968 | 9,035,776 | 2 | 10,051 | 59,967,821 | 62,414,848 | 15,491 |

补充事实：

- 所有场景 `freelist_count = 0`（没有删除路径，页不会进入空闲表）。
- `-wal` 长度随写入波动：idle 0 B、pty-1 均值 8,272 B、pty-8 均值 65,952 B、script-2 均值 32,992 B、事件场景 4,136,512 B（未 checkpoint 的增量都在 WAL 里）。
- 事件场景在达到目标后先关闭 PTY 再采样，因此 `树成员 = 2`（只剩 daemon 与它的 conhost 类子进程），事件库仍被 daemon 持有。

## 3. 三次采样的波动（min / max / delta）

除 `script-2` 外，本次 7 个场景的 daemon 指标在三次采样中完全一致（`delta = 0`）：`idle`、`pty-1`、`pty-8`、`script-1`、`events-1k`、`events-10k` 的 `workingSetBytes` / `privateMemorySizeBytes` / `handleCount` / `threadCount` 均无抖动。

`script-2` 是唯一有可见抖动的场景（两次脚本各自的启停窗口落在采样间隔内）：

| 指标 | min | max | delta |
| :--- | ---: | ---: | ---: |
| 工作集 | 17,690,624 | 17,731,584 | 40,960 |
| 私有提交 | 4,521,984 | 4,620,288 | 98,304 |
| 句柄 | 177 | 179 | 2 |
| 线程 | 25 | 27 | 2 |
| 树工作集合计 | 39,759,872 | 39,809,024 | 49,152 |
| 树私有合计 | 8,372,224 | 8,478,720 | 106,496 |

波动幅度（`delta / max`）最大约 2.2%（私有提交），远低于 M4 验收线「同一 PID 三次采样波动 <10%」。注意这只覆盖同一场景内的短窗口抖动，不构成长时间泄漏结论。

## 4. 事件场景：目标与实际行数

| 场景 | 目标行数 | 停止时 `latest_seq` 增量 | 采集脚本实测行数 | 偏差 | payload | 主库 |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| events-1k | 1,000 | 1,031 | 1,039 | +3.9% | 6,130,449 B | 5,849,088 B |
| events-10k | 10,000 | 10,043 | 10,051 | +0.51% | 59,967,821 B | 62,414,848 B |

口径说明：

- 事件由受控 PTY 的真实输出写入。生产命令每行 16 KiB 文本并每 4 行停顿 120 ms；PTY 输出泵按约 6 KiB 的读缓冲切片，因此**每行文本约产生 3 条 `pty_activity` 事件**，行数不等于事件数。
- 「达标即停」用守护进程自己的事件接口（`GET /api/events` 的 `latest_seq`）做 150 ms 轻量轮询；行数事实仍以采集脚本的 `retention.eventRows` 为准，两者相差 8 行（PTY 关闭与控制事件），属于口径差异而不是漏采。
- 达到目标后立即 `close_pty` 再采样：否则生产循环会在采样期间继续写事件，实测会明显超过目标值（首轮调试时 1,000 目标曾冲到 3,011 行）。

按 16 KiB/事件分片换算，1 万条约 60 MB payload、62 MB 主库，与 `memory-safety-plan-2026-11-29.md` §4「1 万片 ≈ 148 MB」同量级（该估算按 16 KiB/行满额计；本轮实际切片更小）。

## 5. 实测 / 未测分列

| 项 | 状态 | 说明 |
| :--- | :--- | :--- |
| daemon 空载常驻 | **实测** | 工作集 14.5 MB、私有 3.5 MB、158 句柄、21 线程 |
| 1 PTY / 8 PTY（空闲 shell） | **实测** | daemon 增量 2.5 MB / 3.5 MB 工作集；树成员 4 / 18 |
| 1 次 / 2 次受管脚本 | **实测** | 稳态用系统自带 `ping` 维持 120 s；树成员 3 / 4 |
| 1k / 10k 事件（真实写入） | **实测** | 行数、payload、主库页分布见 §2、§4 |
| PTY 满载吞吐（持续大流量输出） | **未测** | 本轮只采「空闲 shell 常驻」的占用，不覆盖持续冲刷 |
| 8 脚本并发 | **未测** | 本轮上限只到 2 次；脚本并发许可上限 8 |
| 脚本输出预算打满（256 KiB/run） | **未测** | 需要产出 256 KiB 的受管脚本，本轮未构造 |
| release 构建常驻 | **未测** | 只构建了一次 debug 二进制 |
| 桌面 GPUI（空闲 / 长会话） | **未测** | 需运行 `soxu-desktop`，且时间线尚未接真实会话 |
| PWA 页签内存 | **未测** | 需浏览器长会话录制 |
| 事件留存触发（50k 行 / 7 天 / 1 GiB） | **未测** | 10k 行远低于行数与字节上限，未触发删除与 VACUUM |
| 分钟级以上 soak / 泄漏趋势 | **未测** | 每场景只覆盖约 20 s 的稳定窗口，三次采样同点 |
| Linux CI 同口径 | **未测** | 本轮在 Windows 本机执行；脚本内 `ps` / `/proc/meminfo` 分支未实测 |

## 6. 复现命令

```powershell
# 1) 一次性构建（唯一一次，串行）
$env:CARGO_BUILD_JOBS = '4'
cargo build -p soxu-daemon --locked

# 2) 采集脚本自检与夹具基线（不启动守护进程）
pwsh -NoProfile -File scripts/collect-runtime-metrics.ps1 -SelfTest
pwsh -NoProfile -File scripts/fixed-load-baseline.ps1 -SelfTest

# 3) 固定负载七场景（默认输出到 $env:TEMP/soxu-runtime-baseline-<时间戳>）
pwsh -NoProfile -File scripts/fixed-load-baseline.ps1 -IntervalMilliseconds 1000

# 只跑某几个场景 / 保留临时数据目录排查
pwsh -NoProfile -File scripts/fixed-load-baseline.ps1 -Scenario events-10k -KeepData -Json
```

产物结构（全部在 `$env:TEMP` 下，默认不保留数据目录）：

```text
<输出目录>/
  baseline.json                     # 聚合结果：环境、二进制、七场景 metrics（min/max/mean/delta）
  scenarios/<id>/sample-1..3.json   # 每次采样的完整采集脚本报告（原始 JSON）
  scenarios/<id>/daemon.log(.err)   # 该场景守护进程日志
  template-data/ workspace/         # 工作区登记模板与 paseo.json 夹具
```

## 7. 参考口径的采用与边界

| 来源 | 本轮采用点 | 未采用 / 边界 |
| :--- | :--- | :--- |
| 仓库内既有调研（`docs/dev/resource-lifecycle-and-retention.md` §7、`memory-safety-plan-2026-11-29.md` §7）对 t3code `H`/`P` 双序号的结论 | 事件「行数 + payload 字节 + 双序号」三项分开报告，不用行数代替字节 | 不复刻裁剪算法，也不触发留存 |
| 同一调研对 paseo 终端快照/分块/背压的结论 | 终端占用按「daemon 进程 + 进程树成员合计」两列分列，PTY 输出分片按 16 KiB 口径解释 | 不驱动终端快照重放与背压路径 |
| `scripts/collect-runtime-metrics.ps1` v3（进程/进程树/摘要） | 采样全部复用该脚本，未新增字段 | 本轮没有需要新增的采集字段 |

本轮没有初始化、扫描或同步任何参考仓库的 AOCI / CodeGraph 索引，也没有复制参考项目的代码；参考认知来自本仓库已提交的调研文档。

## 8. 风险与限制

1. **debug 口径**：所有数值来自 debug 二进制，不可直接外推到 release；跨版本对比必须同构建类型。
2. **PTY 是空闲态**：`pty-1` / `pty-8` 只是「shell 常驻」，不代表大流量终端；峰值工作集只比稳态高约 1 MB。
3. **采样粒度 1 s**：抓不到亚秒级尖峰；三次采样同点也覆盖不了长时间缓慢增长。
4. **事件行数的两个口径**：`latest_seq`（含被关闭会话的控制事件）与 `retention.eventRows`（现存行）相差 8 行，报告里两者都给出，避免把口径差异当成漏采。
5. **夹具直接登记工作区**：当前没有「创建工作区」的 RPC，负载夹具按 `store.rs` 的列结构在临时库里写入 `projects`/`workspaces` 行；这是夹具构造，不改变被测代码路径（PTY/脚本/事件仍走真实 RPC 与真实落库）。
6. **Windows 受控 shell 的启动握手**：受控 shell 是 `powershell.exe`，PSReadLine 启动时会发 `ESC[6n` 光标查询；驱动方必须先回 `ESC[1;1R`，否则后续输入不会被执行。该细节已写进基线脚本注释，后续驱动 PTY 的脚本会踩同一个坑。
7. **数据目录隔离**：每场景独立目录副本，场景结束即删除；本轮 7 个场景均无残留子进程（`residualProcessIds` 全为空）。

## 9. 与既有预估的对照（仅作口径校准，不作结论）

`memory-safety-plan-2026-11-29.md` §4.2 给的是「接线后」的模型估算；本轮可对照的只有前四项：

| 场景 | 旧预估 | 本轮实测（debug） |
| :--- | :--- | :--- |
| daemon 空载 | 10.1 MB（2026-11-28 debug 基线） | 14.5 MB 工作集（不同提交与构建，非回归判定） |
| +1 PTY | +5–15 MB（daemon） | +2.5 MB 工作集，树成员 +2 |
| 8 PTY | +40–120 MB | +3.5 MB daemon 工作集；树工作集合计 123 MB（含 8 个 shell） |
| 1 次脚本 | +1–5 MB | +2.8 MB 工作集（稳态） |

其余行（桌面、PWA、8 脚本、release、留存触发）仍为未测，沿用旧文档的估算标注。
