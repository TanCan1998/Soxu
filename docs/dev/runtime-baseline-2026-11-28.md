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

## 9. 进程树观测 v3（`#229`）

`#229` 给观测脚本补上「树级收敛」与「多次采样摘要」两块只读能力，报告契约版本由 2 升到 3。**字段只做加法**：v2 的全部字段名称与语义不变，历史实测数字不动。

| 开关 | 新增字段 | 出现位置 |
| :--- | :--- | :--- |
| `-IncludeDescendants`（switch，默认关闭） | `processTree` | 每个进程样本（`processes[]` 与 `samples[].processes[]`） |
| `-SampleCount > 1` | `summary` | 报告顶层 |
| `-MaxTreeMembers`（默认 512，范围 1–4096） | 控制 `processTree` 规模 | — |

`schemaVersion` 升为 3；除此之外，不打开 `-IncludeDescendants`、且只采一次时，输出键集合与 v2 一致：单次采样时 `summary` 是**键缺席**（不是 `null`），关闭开关时进程样本里根本没有 `processTree` 键。脚本依旧只报告测量值，不做健康判定，退出码契约（0 / 3 / 1）不变。

### 9.1 `processTree` 字段

| 字段 | 口径 |
| :--- | :--- |
| `rootProcessId` / `rootProcessName` / `rootStartTime` | 根进程；`rootStartTime` 取直接进程样本的 ISO-8601（带偏移），样本取不到时退回全表快照 |
| `members[]` | `pid` / `parentPid` / `name` / `startTime` / `depth` / `identityVerified` + 四个数值字段（`workingSetBytes` / `privateMemorySizeBytes` / `handleCount` / `threadCount`） |
| `memberCount` / `maxDepth` / `truncated` | 根进程的 `depth = 0`；只统计实际收集到的成员 |
| `totals.*` | 只累加**可读**成员的同名字段；一个可读成员都没有时保持 `null`，不用 `0` 顶替 |
| `status` | `ok` / `partial` / `degraded` / `root-exited` |
| `degradedReason` | 非 `ok` 时的结构化原因，如 `truncated_at_512`、`unreadable_members_2`、`provider_unavailable`、`root_not_in_snapshot`、`invalid_root_pid` |
| `provider`（附加字段） | 实际用的提供方：`cim`（Windows）/ `ps` / `ps-no-starttime`（Unix 退化） |

结构示例（数值取自 2026-11-29 一次实测，成员只列前 2 项）：

```json
{
  "processTree": {
    "rootProcessId": 30100,
    "rootProcessName": "pwsh.exe",
    "rootStartTime": "2026-11-29T16:11:31.237+08:00",
    "memberCount": 3,
    "maxDepth": 1,
    "truncated": false,
    "provider": "cim",
    "status": "ok",
    "degradedReason": null,
    "totals": {
      "workingSetBytes": 214392832,
      "privateMemorySizeBytes": 82075648,
      "handleCount": 1180,
      "threadCount": 55
    },
    "members": [
      {
        "pid": 30100, "parentPid": 20700, "name": "pwsh.exe",
        "startTime": "2026-11-29T16:11:31.237+08:00", "depth": 0, "identityVerified": true,
        "workingSetBytes": 90341376, "privateMemorySizeBytes": 30621696,
        "handleCount": 527, "threadCount": 26
      },
      {
        "pid": 27996, "parentPid": 30100, "name": "conhost.exe",
        "startTime": "2026-11-29T16:11:31.902+08:00", "depth": 1, "identityVerified": true,
        "workingSetBytes": 8273920, "privateMemorySizeBytes": 1339392,
        "handleCount": 97, "threadCount": 2
      }
    ]
  }
}
```

树里出现 `conhost.exe` 这类平台辅助进程是正常结果：它以**真实父子关系**存在，脚本只按快照报告，不按名字过滤。

### 9.2 成员发现与 `startTime` 身份校验

1. **一次全表快照**：Windows 用 `Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name,CreationDate`（`-OperationTimeoutSec` 兜底），Unix 用 `ps -eo pid=,ppid=,lstart=,comm=`，不可用时依次回退 `-axo` 与去掉 `lstart` 的形态。每次采样只取**一次**全表，同一次采样里的多个根共用这份快照；全程**不做逐 PID 查询**。
2. **从根做 BFS**：先建 `pid -> (ppid, name, startTime)` 与 `ppid -> children` 索引，再从根逐层下降；子节点按 PID 升序，输出顺序稳定可复现。
3. **身份绑定 `startTime`**：每个成员的身份必须带启动时间才算可信。取不到启动时间（例如 Unix 退 `ps-no-starttime`、或 `ps` 的 `lstart` 无法解析）时 `identityVerified = false`，并在 warnings 记 `process_tree_identity_unverified`，**不把该成员静默当成同一进程**。
4. **PID 复用边界**：
   - 根的直接样本已 `exited`/`error`，但全表里出现了同号 PID（已被复用）→ `status = root-exited`，成员为空，绝不把新进程的树当成原根的树。
   - 全表里有根、且样本 `startTime` 与快照 `startTime` 相差超过 2 s → `status = root-exited`，`degradedReason = root_start_time_mismatch`。
   - 后代成员启动时间**早于**根（容差 2 s）→ 这条父链是被复用 PID 拼出来的，该成员 `identityVerified = false`，树降为 `partial`。
5. **不伪造成员**：纯 BFS 只沿快照里的真实父子边下降。父进程已退出时子进程会被系统重新归档（或被 `pid 1` 收养），这条边在快照里不存在，因此**不会**出现在结果中，也不会被补成假节点；`memberCount` 只反映实际收集到的成员。

### 9.3 `summary`：只是算术摘要

`-SampleCount > 1` 时出现，对每个请求的 PID 给出 `workingSetBytes` / `privateMemorySizeBytes` / `handleCount` / `threadCount` 四个指标（以及 `-IncludeDescendants` 时的 `processTree.totals` 同名字段）的 `min` / `max` / `mean` / `delta`（`max - min`）。

| 字段 | 口径 |
| :--- | :--- |
| `min` / `max` / `delta` | 整数；`delta = max - min` |
| `mean` | 数字（保留 3 位小数） |
| `meanText` | 同一均值的 `InvariantCulture` 文本（`0.###`），不受系统小数分隔符影响 |
| `observations` / `missing` | 参与统计的次数 / 缺测（`null` 或不可解析）的次数 |
| `sampleStatuses` / `processTreeTotals.statuses` | 逐样本的状态序列，原样回放，不做归约 |
| `arithmeticOnly` | 恒为 `true`：显式声明这里没有阈值语义 |

**缺测值不参与统计，也不以 0 顶替**：`observations + missing = sampleCount`，一个有效值都没有时四项统计全部为 `null`（`observations = 0`）。脚本不判断「是否正常/异常」，也不做平滑或收益换算。

```json
"summary": {
  "sampleCount": 2,
  "intervalMilliseconds": 300,
  "arithmeticOnly": true,
  "processes": [
    {
      "processId": 30100,
      "sampleStatuses": ["running", "running"],
      "metrics": {
        "workingSetBytes": { "min": 90337280, "max": 90341376, "mean": 90339328.0, "meanText": "90339328", "delta": 4096, "observations": 2, "missing": 0 }
      },
      "processTreeTotals": {
        "memberCount": { "min": 3, "max": 3, "mean": 3.0, "meanText": "3", "delta": 0, "observations": 2, "missing": 0 },
        "statuses": ["ok", "ok"],
        "metrics": {
          "workingSetBytes": { "min": 211767296, "max": 214392832, "mean": 213080064.0, "meanText": "213080064", "delta": 2625536, "observations": 2, "missing": 0 },
          "privateMemorySizeBytes": { "min": 80289792, "max": 82075648, "mean": 81182720.0, "meanText": "81182720", "delta": 1785856, "observations": 2, "missing": 0 },
          "handleCount": { "min": 1174, "max": 1180, "mean": 1177.0, "meanText": "1177", "delta": 6, "observations": 2, "missing": 0 },
          "threadCount": { "min": 55, "max": 55, "mean": 55.0, "meanText": "55", "delta": 0, "observations": 2, "missing": 0 }
        }
      }
    }
  ]
}
```

注意 `processTreeTotals` 在**所有样本都退化**（例如 provider 不可用、成员全不可读）时字段为 `null`，而不是全 0 的假合计。

### 9.4 平台口径差异与退化形态

| 场景 | Windows（CIM） | Unix（`ps`） | 报告形态 |
| :--- | :--- | :--- | :--- |
| 全表来源 | `Win32_Process`（1 次 WMI/CIM 查询） | `ps -eo …` / `-axo …` | `provider = cim` / `ps` |
| 启动时间 | `CreationDate`（本地时间，秒级） | `lstart`（本地时间，秒级） | 都归一为 ISO-8601 带偏移 |
| 启动时间不可得 | 极少（CIM 被裁字段） | 退到 `pid,ppid,comm` 形态 | `identityVerified = false` + warning |
| 提供方不可用 | CIM/WMI 服务异常、模块缺失 | 无 `ps` 或 `-eo`/`-axo` 都不解析 | `status = degraded`，`degradedReason = provider_unavailable` |
| 权限不足读某成员 | `GetProcessById` 被拒/已退出 | 同 | 该成员保留 `pid`/`depth`，数值为 `null`，warnings 记一次 `process_tree_member_unreadable` |
| 规模超限 | — | — | `truncated = true`，`status = partial`，`degradedReason = truncated_at_<N>` |
| 根进程退出 | — | — | `status = root-exited`，`memberCount = 0` |

warnings 代码（同一 `(code, target)` 只登记一次，`target` 为 `pid:<根>`）：

| 代码 | 含义 |
| :--- | :--- |
| `process_tree_provider_unavailable` | CIM/`ps` 全表不可用，树退化为空 |
| `process_tree_root_invalid` | 根 PID ≤ 1（内核/复用低位 PID），不当作根 |
| `process_tree_root_exited` | 根已退出或不在快照中 |
| `process_tree_root_identity_mismatch` | 根的 `startTime` 与快照不一致（PID 复用） |
| `process_tree_member_unreadable` | 有成员数值不可读（每棵树记一次） |
| `process_tree_identity_unverified` | 有成员缺少可信 `startTime`（每棵树记一次） |
| `process_tree_truncated` | 成员超过 `-MaxTreeMembers` 上限 |

**本次实测范围**：只有 Windows + CIM 分支在真机上跑过；Unix `ps` 分支（含 `ps-no-starttime` 回退）是同一套 BFS/身份逻辑的另一条输入路径，**未在本机实测**，不计入已验证结论。

### 9.5 复现命令与自检结果

```powershell
# 自检（含「父 + 2 子」短生命周期树夹具，结束时整树杀掉并逐个复核残留）
pwsh -NoProfile -File scripts/collect-runtime-metrics.ps1 -SelfTest

# 三次采样 + 进程树（建议先看结构，再按需要调 -MaxTreeMembers）
pwsh -NoProfile -File scripts/collect-runtime-metrics.ps1 `
  -ProcessId $PID -IncludeDescendants -SampleCount 3 -IntervalMilliseconds 500 -Json |
  ConvertFrom-Json |
  Select-Object -ExpandProperty processes |
  Select-Object -ExpandProperty processTree
```

2026-11-29 自检结果：**28/28 项通过**，其中 v3 相关 8 项：

| 断言 | 实测 |
| :--- | :--- |
| `tree-off-v2-compatible` | 不加开关时进程样本键仍为 v2 的 10 个字段（无 `processTree`） |
| `summary-absent-on-single-sample` | 单次采样报告键集合无 `summary` |
| `summary-arithmetic` | `observations = 3`、`delta = max - min`、`meanText` 匹配 `^\d+(\.\d{1,3})?$` |
| `tree-invalid-root` | `-ProcessId 1` → `status = degraded`、`degradedReason = invalid_root_pid`、`memberCount = 0` |
| `tree-fixture-discovery` | 夹具树 `status = ok`、`memberCount = 6`、`maxDepth = 2`、`totals.workingSetBytes > 0`、根成员 `identityVerified = true` |
| `tree-fixture-cleanup` | 夹具进程残留为空 |
| `json-roundtrip` | 单次采样 + 树：`processTree.memberCount ≥ 1`，且无 `summary` |
| `tree-summary-json-roundtrip` | 两次采样 + 树：`summary.processTreeTotals.memberCount.max ≥ 1`、`statuses` 原样回放 |

实测退化路径（同机验证）：`-MaxTreeMembers 1` → `status = partial`、`truncated = true`、`degradedReason = truncated_at_1`、warnings 含 `process_tree_truncated`；`-ProcessId 999999` → `status = root-exited`、`degradedReason = root_sample_status_exited`、`memberCount = 0`（退出码 3，沿用 v2 的「目标全部退化」语义）。

边界：本节的树数字来自 `pwsh.exe` 自身的短生命周期树，**不是** `soxu-daemon` 的 PTY/脚本/驱动子进程树；`#225` 的树级收敛验收仍需在真实 daemon 场景下用同一命令复测，本文不代替那一步。

