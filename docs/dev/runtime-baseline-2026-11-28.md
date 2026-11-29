# 运行时资源基线（2026-11-28 首次实测）

> 工具：`scripts/collect-runtime-metrics.ps1`（PR #162，阶段 0 交付物）。
> 目的：为 `docs/dev/resource-lifecycle-and-retention.md` 的阶段 1–4 提供同一口径的起点数值。
> 纪律：只记录测量值，不做收益换算；预估与实测分开标注；不可外推的组合明确写「未实测」。

## 1. 环境与口径

| 项 | 值 |
| :--- | :--- |
| 主机 | Windows，31.4 GB 物理内存 |
| 二进制 | `target/debug/soxu-daemon.exe`（debug 构建，`main` = `2f3b7e3`） |
| 启动参数 | `SOXU_DATA_DIR=<非系统盘的临时目录>`、`SOXU_LISTEN=127.0.0.1:7798`、`SOXU_DAEMON_FEATURES=controlled_pty` |
| 采样 | `-SampleCount 3 -IntervalMilliseconds 1000`，取最后一次 |
| 进程口径 | `WorkingSet64` / `PeakWorkingSet64` / `PrivateMemorySize64` / 句柄数 / 线程数 |
| 数据口径 | 文件长度 + `page_size` / `page_count` / `freelist_count` + `event_log` 行数与 `MAX(seq)` |

debug 构建的内存与体积**普遍高于** release，下列数值不能直接当作发布版占用；但同口径的前后对比仍然有效。

## 2. 空载 daemon

| 指标 | 实测 |
| :--- | ---: |
| 工作集 `workingSetBytes` | 10.1 MB |
| 峰值工作集 | 10.1 MB |
| 私有字节 `privateMemorySizeBytes` | 2.7 MB |
| 句柄数 | 94 |
| 线程数 | 20 |
| 主库 `soxu-daemon.db` | 4,096 B（WAL 中还有 144,232 B） |
| `page_count` | 23 |

结论：空载常驻开销很低，此前 30–60 MB 的预估偏保守（且口径不同）。

## 3. 事件日志增长（合成事件，直接写库）

合成方式：在 daemon 停止后，用 `sqlite3` 直接向 `event_log` 插入行，随后 `PRAGMA wal_checkpoint(TRUNCATE)` 合并 WAL，再采集。**这不是通过 RPC 产生的真实事件**，只用于测量库体积与页分布。

| 场景 | 行数 | 主库文件 | `page_count` | 空闲页 |
| :--- | ---: | ---: | ---: | ---: |
| 空载基线 | 0 | 4 KB | 23 | 0 |
| 1,000 条小事件（约 200 B/条） | 1,000 | 438 KB | 107 | 0 |
| 再追加 9,000 条 16 KB 负载（模拟 PTY 分片） | 10,000 | **148 MB** | 36,127 | 0 |
| 在上一步库上 `DELETE FROM event_log` | 0 | **仍 148 MB** | 36,127 | **36,104 页（147.9 MB）** |

结论：

- `event_log` 每 16 KB PTY 分片一行，1 万片就是约 148 MB，且当前没有任何删除路径（阶段 3 的动机）。
- `DELETE` 只把页放进 freelist，文件不缩小；没有 `auto_vacuum` 与 `VACUUM` 时磁盘不会归还。`latest_seq = MAX(seq)` 在删空后还会回退到 0，而自增序号继续变大——阶段 3 必须引入独立的 `H`/`P` 双序号。

## 4. 未实测项（如实标注）

| 场景 | 状态 | 原因 |
| :--- | :--- | :--- |
| 1 PTY / 8 PTY 的 daemon RSS 与子进程树 | **未实测** | `soxu-cli` 无 PTY 子命令，需桌面端或 RPC 客户端驱动 |
| 脚本执行的并发与峰值内存 | **未实测** | 同上，需 RPC 触发 `run_script` |
| 桌面 GPUI 空闲/长会话 | **未实测** | 需构建并运行 `soxu-desktop`（GPUI 依赖树重） |
| PWA 页签内存 | **未实测** | 需浏览器长会话录制 |
| release 构建的常驻 | **未实测** | 本次为 debug 二进制 |

上述五项沿用 `docs/dev/resource-lifecycle-and-retention.md` §2 的预估值，直到有新的实测覆盖。

## 5. 复现命令

```powershell
$env:SOXU_DATA_DIR = '<非系统盘的临时目录>\run-<时间戳>'
$env:SOXU_LISTEN = '127.0.0.1:7798'
$env:SOXU_DAEMON_FEATURES = 'controlled_pty'
$p = Start-Process -FilePath '.\target\debug\soxu-daemon.exe' -PassThru -WindowStyle Hidden

pwsh -NoProfile -File scripts/collect-runtime-metrics.ps1 `
  -ProcessId $p.Id -DataDir $env:SOXU_DATA_DIR `
  -SampleCount 3 -IntervalMilliseconds 1000 -Json

Stop-Process -Id $p.Id
```

合成事件与删库测量见本文件 §3 的表格；脚本本身不执行任何写入。

## 6. 与方案文档的关系

- 阶段 0 完成：工具与首批基线已落地。
- 阶段 1（追平分页）合入后需要**重跑 §2**，确认逐页实现没有抬高常驻。
- 阶段 2（PTY 生命周期）合入后必须补齐 §4 的 PTY 场景，否则不能声称「容量与关停已修复」。
- 阶段 3（事件留存）应以 §3 的 148 MB / 36,104 空闲页为对照，给出删行 + checkpoint + `incremental_vacuum` 的实测差值。

## 7. 阶段 1 合入后复测

`#164`（追平分页与游标一致性）合入 `main` = `bc0d476` 后，用同一命令重建 debug daemon 并复测空载：

| 指标 | 阶段 0 基线 | 阶段 1 后 | 差值 |
| :--- | ---: | ---: | ---: |
| 工作集 | 10.1 MB | 10.0 MB | −0.1 MB |
| 峰值工作集 | 10.1 MB | 10.0 MB | −0.1 MB |
| 私有字节 | 2.7 MB | 2.6 MB | −0.1 MB |
| 句柄数 | 94 | 94 | 0 |
| 线程数 | 20 | 20 | 0 |

结论：逐页追平未抬高常驻；单页 500 条的上界只在追平期间短暂生效，空闲后回落。追平期间的峰值仍属**未实测**（需要 RPC 客户端制造 >1000 条积压），阶段 2 一并补齐。

## 8. 阶段 3 事件留存口径与固定负载夹具（`collect-runtime-metrics.ps1` v2）

`#222` 把观测脚本从「页级存储事实」扩展到「留存事实 + 可复现的写入压力」，报告契约版本由 1 升到 2（只做加法，既有字段语义不变）。

### 8.1 `retention` 块

字段名与 `crates/soxu-daemon/src/store.rs` 的 `RetentionState` 对齐：配置一侧由环境变量推断（缺省值镜像 Rust 常量），事实一侧只读自库。

| 字段 | 来源 | 口径 |
| :--- | :--- | :--- |
| `enabled` / `maxRows` / `maxBytes` / `minAgeSecs` / `vacuum` | `SOXU_EVENT_*` 环境变量，缺省 `true` / `50000` / `1073741824` / `604800` / `false` | 与 `RetentionConfig::from_env` 逐条对齐：留存只认 `off`/`0`/`false`/`no`/`disabled` 关断词，`VACUUM` 只认 `on`/`1`/`true`/`yes`/`enabled` 启开词；非法数字静默回落缺省 |
| `headSeq` | `meta.event_head_seq` | 键缺失（旧库或留存关闭）为 `null`，不报错 |
| `prunedThrough` | `meta.event_pruned_through` | 同上 |
| `payloadBytes` | `SUM(LENGTH(CAST(payload_json AS BLOB)))` | 与 Rust `PAYLOAD_BYTES_SQL` 同一条表达式；`LENGTH(text)` 返回字符数，多字节 UTF-8 会少算 |
| `eventRows` / `oldestSeq` / `newestSeq` | `event_log` | 空日志为 `0` / `null` / `null`（`newestSeq` 不用 0，避免与真实 `seq = 0` 混淆） |
| `source` / `envOverrides` | 脚本附加 | 事实取自哪个库（优先根级 `soxu-daemon.db`）、哪些环境变量真正生效 |

退化形态一律用 `0`（数量）或 `null`（序号）表达，原因写在 `warnings`。脚本**不复刻裁剪算法**：`H`/`P` 的推进策略，以及行数、最短时长、字节预算三条边界如何取交并集，全部由 `store.rs` 单方面定义。

### 8.2 `-Fixture`：固定负载夹具

- 把 `soxu-daemon.db`（及 `-wal`/`-shm`，若存在）复制到 `$env:TEMP` 下的临时目录，**所有写入只发生在副本**；源库只做文件复制，脚本前后哈希一致。
- 副本内以**单事务**插入 `-FixtureRows`（默认 10 000）条恰好 16 384 B 的合法 JSON `payload_json`（用 `substr(hex(zeroblob(9000)), 1, 16350)` 生成填充，SQL 文本不随行数增长）；副本缺 `event_log` 时按 store.rs 的 DDL 建表，并在 `fixture.createdEventLog` 标注。
- 报告插入前后的 `pageCount` / `freelistCount` / `payloadBytes` / `eventRows`；测量前对副本执行 `PRAGMA wal_checkpoint(TRUNCATE)`，避免未 checkpoint 的 WAL 让页数失真。
- 对账：`verification.deltaMatch` 要求「报告的 `delta.payloadBytes`」与「SQL 直查夹具行字节数」完全相等。
- 结束后删除临时目录；失败时保留路径并写入 `fixture.tempDir`（**绝对路径**，贴报告前请自行脱敏）。

2026-11-29 实测（现存 1 200 行、payload 265 560 B 的样例库副本）：

| 指标 | 插入前 | 插入后 | 差值 |
| :--- | ---: | ---: | ---: |
| `eventRows` | 1 200 | 11 200 | +10 000 |
| `payloadBytes` | 265 560 | 164 105 560 | +163 840 000 |
| `pageCount`（4 KiB 页） | 181 | 41 434 | +41 253 |
| `freelistCount` | 0 | 0 | 0 |

`verification`：`rowBytes = 16384`、`rowsMatch`/`bytesMatch`/`deltaMatch` 全为 `true`（误差 0）；源库 SHA-256 前后一致；单次耗时约 2.4 s。

复现：

```powershell
pwsh -NoProfile -File scripts/collect-runtime-metrics.ps1 -DataDir '<数据目录>' -Fixture -Json
# 不写源库的自检（含夹具小样本、双序号缺键、环境变量推断）：
pwsh -NoProfile -File scripts/collect-runtime-metrics.ps1 -SelfTest
```

结论与边界：这组数字只说明「写入 160 MB payload 会让主库增长约 161 MB、freelist 不变」，不构成对 Rust 裁剪实现的验收；裁剪收益（删行 + `wal_checkpoint` + `VACUUM` 的差值）仍须由阶段 3 的实测补齐。
