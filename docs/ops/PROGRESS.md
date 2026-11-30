# Soxu 研发进度与跨会话交接看板（PROGRESS）

> **30 秒接手**：读 [`AGENTS.md`](../../AGENTS.md) → 本文件 §1 里程碑表与 §2 当前阶段 → 运行 `pwsh -NoProfile -File scripts/paseo-ctl.ps1 workspace ls --json`、`ls --json` 核对实况。
> **历史明细**已归档到 [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md)；本文件只保留当前状态、资源基线、风险与下一步。

---

## 1. 里程碑总览

| 里程碑 | 名称 | 状态 | 核心交付物 / 剩余项 |
| :--- | :--- | :--- | :--- |
| **M0** | 工程治理与仓库骨架 | ✅ 完成 | Rust 2024 + PWA 双端骨架；`.githooks` + `gitleaks`；三平台 Actions；Paseo 项目绑定 |
| **M0.5** | 纯黑设计系统与双端原型 | ✅ 完成 | 7 级海拔令牌、MASTER + 7 份分页面规范、设置/预览/移动遥控原型（`#4`） |
| **M1** | 协议、领域核心与 Daemon 主干 | ✅ 完成 | RPC/WS `seq` 契约、状态桶/能力协商、SQLite WAL + `afterSeq` 追平、6 位码配对、CLI 闭环（`#5`–`#7`） |
| **M2** | Magpie 发现与 7 原生 CLI 驱动 | 🟡 主体完成 | 双态发现、7 驱动、6 家只读对话、Pi Queue/Steer/Stop、Antigravity 快聊（`#55`）；剩余 Antigravity 项目入口、全代理验收、Copilot 历史/遥测/移动投递 |
| **M3** | Worktree 池、Checkpoint 与提交引擎 | 🟡 主体完成 | 只读身份/清单/Diff、受控注册/检出、Checkpoint、Rewind 预览/应用、结构化提交 C1–C3、`CompareCheckpoints` 只读 RPC（`#226`）；剩余 hooks/签名适配、整仓 `prune`/`repair` 写入口、`direct` MCP、Linux 真机端到端 |
| **M4** | 移动 PWA 与 GPUI 工作台底座 | ✅ 完成 | PWA 真实 WS、`rust-embed`、配对、13 组视口验收（`#126`）；GPUI 壳层/主题/焦点栈（`#125`）；静态预览与真实 Daemon 预览入口（`#241`/`#242`/`#264`/`#269`） |
| **M5** | GPUI 核心视图 | ✅ 完成 | 时间线合批与工具/审批卡、输入舱 6 档权限与统计、右栏 Diff/Files、7 分区设置与核心模态（`#131`/`#132`/`#134`） |
| **M6** | 脚本、PTY、检索与自动化 | ✅ 功能完成 | 契约（`#137`）、脚本 + 受控 PTY（`#142`）、检索/Onboarding（`#141`）、调度与 50k Diff（`#146`）、传输契约（`#149`）、端到端 26 项冒烟（`#152`）；剩余发版级打包 dry-run |
| **M7** | 资源生命周期与事件留存 | ✅ 完成 | 采集/门禁（`#158`/`#163`）、追平分页（`#164`）、PTY/脚本生命周期（`#168`）、事件留存双序号（`#171`）、桌面/PWA 上限（`#172`）、1 GiB 字节预算（`#213`） |
| **M8** | 内存与进程硬收敛 | 🟡 进行中 | 运行时指标 v2/v3（`#224`/`#229`）、PTY 泵线程有界回收（`#225`）、进程树硬收敛设计（`#227`）、P1 统一证明层（`#231`）、Windows PTY Job Object P2（`#234`）、PTY 快照双判据/脚本域 Job（`#237`/`#248`）、驱动域 Job/daemon 兜底（`#240`/`#251`）、固定负载七场景基线（`#255`/`#259`）、P3 Unix 成员枚举（`#265`/`#268`）；剩余 PTY 满载、8 脚本并发、留存触发、分钟级 soak、release 复测 |

---

## 2. 当前阶段（2026-11-30）

- **主线基线**：`main` = `81ebaab`（`#274` favicon 修复；`#272` 看板收口；`#267` AOCI 302 条；`#268` P3 Unix 成员枚举；`#270` 可预览构建包）。
- **最近合入**：`#274` PWA favicon 消除预览 404（关闭 `#273`）、`#272` 看板与预览产物状态收口、`#267` AOCI 认知收敛（关闭 `#263`）、`#271` 波次文档与看板收口、`#270` 可预览构建与三视口验收（关闭 `#269`）、`#268` Unix 会话组成员枚举与 TERM→KILL 身份复核（关闭 `#265`）、`#266` 真实 Daemon 预览入口（关闭 `#264`）、`#262` `#255` 基线收口、`#261` 门禁归因修复、`#259` 固定负载基线、`#258` ConPTY 上游接口裁决、`#253` `#240` 收口。
- **已完成（`#265`，PR `#268`，合入 `890c7d8`）**：Linux 从 `/proc/<pid>/stat` 读取真实进程组，macOS 用只读 `/bin/ps -axo pid=,pgid=` 全表查询并在失败时显式降级；`sysinfo::group_id()` 明确不作为进程组 ID。macOS 孙进程 12531 残留由真实 pgid 枚举修复，新增 `parse_ps_pgid_table` 回归；Windows/Linux/macOS + `CI Gate` 全绿。
- **已完成（`#269`，PR `#270`，合入 `f3dd604`）**：真实构建 `apps/mobile-web/dist`（756,975 B），独立端口 4181 / Daemon 7699 / CDP 9234 验收；真实配对 `200 pairing_claimed`、WS 101、`ServerHello`、真实 `preferences_changed`（seq=15，注入到收帧 4 ms）；三视口 `1440×900 / 1024×768 / 390×844` 全部 `overflowX=0`、`regionMode=session`。修复空态误判与伪造遥测（`$31.49 / 94.4 tok/s / 86.4%` 及假文件 chip 已移除）。
- **预览现状（已交付，可直接打开）**：
  - 真实 PWA：<http://127.0.0.1:4177/>（daemon `127.0.0.1:7698`，配对码 `/__preview/pairing`）。
  - 静态设计稿：<http://127.0.0.1:4176/desktop.html>（约 760 KB，Mock 数据，不接 Daemon）。
  - 4177 曾继续伺服 #270 合入前的旧 `dist`，页面仍显示伪造遥测；已从 `main` 重建为 `/assets/index-fnjI8B6R.js`（677,338 B），bundle 内 `$31.49 / 94.4 / 172800 / 1048e5` 等字面量均为 `False`，服务无需重启即可加载新产物。
  - favicon 修复后复核 **13/13 通过**：`/favicon.svg` 返回 200，浏览器实际加载 SVG 两次均 200，`/favicon.ico` 请求数为 0，HTTP/资源/控制台错误均为 0；证据在仓库外临时目录。
- **已完成（`#263`，PR `#267`，合入 `3544991`）**：AOCI 认知 `285 → 302` 条，`code_missing/stale/unbaselined/observed_pending/e_scale` 归零；rebase 到 `7c30105` 后重跑 `aoci check` 为 aligned，PR 全绿合入并归档工作树。
- **进行中（`#210` 扩展负载）**：工作树 `wks_eb0fd767a49b4cd3`（`feat/210-extended-load-soak`，代理 `5df92ebe-5a25-4959-a4cf-88bbe0403bdc`）。首个场景已完成：8 PTY × 16 KiB/周期，满载 300 s + soak 300 s，输入 823.2 MiB（实测 1.365 MiB/s，客户端 RPC 开销限制）；daemon 工作集 29.63→31.19 MB、私有提交 17.65→18.34 MB、句柄 279→280、线程 29→27，未见过线性增长；进程树 830→881 MB，成员恒为 18（8×PowerShell 约 86.8 MB + 8×conhost 约 12 MB），属子进程开销。事件 payload 精确达到 1 GiB 预算（偏差 +0.01%），DB 文件 1.4 GB（含 27,801 空闲页 ≈108 MB，VACUUM 默认关闭）。8 脚本并发与留存场景继续执行。
- **`#240` 回收记录**：Issue 已于 2026-11-29 关闭，功能经 PR `#251` 合入、PR `#253` 完成收口与经验登记；`feat-240-driver-job` 与 `feat-237-snapshot-script-job` 已是空目录，`19r49pwc/.cargo-target` 仍有 25,668 文件 / 14.51 GB，清理命令已交付用户，待明确同意后执行。
- **上游等待（`#245`）**：保持 OPEN；安全可取消 reader 接口提案已提交为 [`wezterm/wezterm#8418`](https://github.com/wezterm/wezterm/issues/8418)。仅在「上游明确拒绝」「维护者确认 overlapped 方案不可行」「等待期结束且决定并行推进隔离路径」三类触发之一出现时才拆 helper Issue；期间保持 `unconfirmed` / `timed_out` 可见，不放宽 `PTY_PUMP_JOIN_GRACE`。
- **已接线**：`PreviewRewind`、`PreviewStructuredCommit`、`ListCheckpoints`、`CompareCheckpoints` 均走真实 `soxu-git` 只读路径。
- **仍未接线**：`ExecuteRewind` / `ExecuteStructuredCommit` 仍为 `Unsupported`，等待写入口授权模型的三项裁决（开关、hooks 适配、`prune` 立项）。
- **已知缺口**：`ClientHello` 无能力字段；M6 门控是守护进程级（`SOXU_DAEMON_FEATURES`，缺省全关）；调度节拍需宿主驱动，独立入口尚未起定时器。
- **门禁**：Windows/Linux/macOS ARM64 Rust + PWA + 格式 + 隐私 + `CI Gate`；合入统一 `--match-head-commit`，合并后归档工作区与分支。

---

## 3. 当前产品面与资源基线

### 3.1 已实现界面与能力

- **GPUI 桌面端**：四栏工作台、时间线（工具卡/审批卡/提问卡）、输入舱（权限档位、移交、统计）、右栏 Diff/Files、7 分区设置、核心模态；脚本、PTY 终端、检索与调度中心已接真实 Daemon。
- **移动 PWA**：真实 Daemon WS、`#offer=`/6 位码配对、会话时间线、追平分页、审批与终端只读/受控操作；已做 13 组窄宽视口渲染验收。
- **真实 Daemon 预览**：`pnpm --dir apps/mobile-web run preview:real`，同源伺服构建产物并代理 `/api`、`/ws`；缺构建产物、端口占用、CDP 降级均显式失败并清理。
- **静态桌面预览**：单文件 `desktop.html`（约 760 KB），1440×900 / 1024×768 / 390×844 三视口与主题、设置、Diff、输入舱交互验收；始终为 Mock，不得表述为真实 Daemon。
- **Daemon**：SQLite WAL、`afterSeq` 追平、PTY 容量 8、脚本并发 8、事件留存（行数/年龄/字节三道闸）、幂等关闭与墓碑。
- **驱动层**：Codex、Pi、Claude、Qwen、Copilot、OpenCode、Antigravity 七类原生 CLI；Magpie 未安装时降级为原生目录扫描；Windows 下 7 类驱动统一接入独立 Job，daemon 持有兜底 Job（`#251`）。

### 3.2 资源占用（实测 / 预估分列）

#### 固定负载七场景（debug 构建，`#255`/`#259`，2026-11-30）

| 场景（每场景三次采样） | daemon 工作集 | 私有提交 | 句柄 / 线程 | 树工作集合计 / 成员 | 主库 |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `idle` 空载 | 14,548,992 B | 3,543,040 B | 158 / 21 | 25,403,392 B / 2 | 94,208 B |
| `pty-1` 1 个空闲 PTY | 17,059,840 B | 3,870,720 B | 174 / 22 | 39,706,624 B / 4 | 94,208 B |
| `pty-8` 8 个空闲 PTY | 18,079,744 B | 5,328,896 B | 237 / 29 | 123,351,040 B / 18 | 94,208 B |
| `script-1` 1 次受管脚本 | 17,321,984 B | 4,182,016 B | 168 / 23 | 33,759,232 B / 3 | 94,208 B |
| `script-2` 2 次脚本并发（mean） | 17,717,930.667 B | 4,587,520 B | 178.3 / 26.3 | 39,789,909.333 B / 4 | 94,208 B |
| `events-1k` 1,039 行 | 20,574,208 B | 6,819,840 B | 163 / 21 | 31,436,800 B / 2 | 5,849,088 B |
| `events-10k` 10,051 行 | 20,738,048 B | 7,196,672 B | 165 / 18 | 31,571,968 B / 2 | 62,414,848 B |

> 口径：`target/debug/soxu-daemon.exe`（19,412,480 B，SHA-256 `6D1D6C1B…`），采集参数 `-IncludeDescendants -MaxTreeMembers 256 -Json`，间隔 1,000 ms，负载全部经真实 RPC 驱动；`mean` 为三次采样算术均值。**debug 数值不得外推 release**。事件场景 payload 分别为 6,130,449 B / 59,967,821 B，全部场景 `freelist_count = 0`。完整数据见 [`docs/dev/runtime-baseline-2026-11-30.md`](../dev/runtime-baseline-2026-11-30.md)。

| 其他项 | 占用 | 性质 |
| :--- | ---: | :--- |
| 事件库字节上限 | 1 GiB（`SOXU_EVENT_MAX_BYTES`，`0` 关闭） | 已实现（`#213`） |
| 桌面静态预览服务（4176，Node） | 约 67–70 MiB 工作集 | 实测（2026-11-30） |
| 真实预览代理（4177，Node） | 约 72.6 MiB 工作集 | 实测（`#269`） |
| 真实预览守护进程（7698，debug） | 约 13.8–13.9 MiB 工作集 | 实测（`#269`） |
| 真实预览浏览器（Edge headless） | 约 208.6–222.6 MiB 工作集 | 实测（`#269`） |
| 8 PTY 满载 10 分钟（debug，823.2 MiB 输入） | daemon 29.6→31.2 MiB；私有 17.7→18.3 MiB；句柄 267–282；线程 26–29；树 830–881 MiB（8×PowerShell + 8×conhost） | 实测（`#210`） |
| 本机 Paseo 调度面（非产品进程） | daemon RSS 约 345 MB；17 个 idle agent 约 2.5 GB | 实测（2026-11-30，仅作并发预算） |
| 两路 Rust 并行编译 | 可用内存下限约 6.4 GB，未触发 OOM | 实测（`CARGO_BUILD_JOBS=4`） |
| GPUI 桌面端常驻 | 约 80–150 MB RSS | 预估，未做独立进程采样 |
| PWA 单标签页 | 约 60–150 MB（浏览器进程口径） | 预估，随消息历史波动 |

#### 使用场景内存估算

| 场景 | 预估常驻增量 | 依据 / 边界 |
| :--- | ---: | :--- |
| 仅 Daemon 空载 | ≈ 14–25 MiB | `idle` 实测，debug |
| Daemon + 1 PTY | ≈ 40 MiB 树合计 | `pty-1` 实测 |
| Daemon + 8 PTY | ≈ 123 MiB 树合计 | `pty-8` 实测，PTY 满载吞吐未测 |
| Daemon + 2 并发脚本 | ≈ 40 MiB 树合计 | `script-2` 实测，8 脚本并发未测 |
| Daemon + 1 万事件 | ≈ 32 MiB 树合计 / 62 MiB 主库 | `events-10k` 实测，留存触发与 VACUUM 未测 |
| 真实预览（Node + Daemon + 1 标签） | ≈ 295–310 MiB | `#269` 三项实测相加，不含桌面宿主 |
| PWA 单标签页（已配对） | ≈ 60–150 MiB | 浏览器口径预估 |
| GPUI 桌面端常驻 | ≈ 80–150 MiB | 预估，待独立采样 |
| 两路 Rust 编译峰值 | 需 ≥ 6.4 GB 可用内存 | 实测下限，非进程常驻 |

> 预估值不作为验收证据；精确数字用 `scripts/collect-runtime-metrics.ps1` 与 `scripts/fixed-load-baseline.ps1` 复测。

### 3.3 回收与泄漏风险

- **已自动回收**：PTY 空闲会话 60 秒回收、终态墓碑 64 条/300 秒、脚本终态保留 64 条、事件留存每 5 分钟一轮、广播慢消费者背压后从持久日志补读、桌面/PWA 各 500 轮且 8 MB 上限。
- **已修复**：PTY 维护任务可停止（`#212`）、脚本 drain 句柄纳管（`#219`）、PTY 泵线程非阻塞交接 + 2 秒有界 join（`#225`）、Unix 成员枚举补齐（`#265`）。
- **剩余风险**：Windows `taskkill /T` 成功不等于成员级退出；Unix 非组长只能证明直接子进程，孙进程自行 `setsid`/breakaway 可逃逸；事件库删除后空闲页不自动归还（需显式 `VACUUM`）；`#210` 首场景已证明 8 PTY 10 分钟下 daemon 本体稳定、payload 命中 1 GiB 预算，但 DB 文件仍达 1.4 GB（含约 108 MB 空闲页）；8 脚本并发、脚本输出预算打满、留存触发、release、GPUI/PWA 长跑仍待测。
- **采样波动**：`#255` 七场景三次采样中，除 `script-2` 私有提交 `98,304 B`（约 2.2%）外，其余六个场景 `delta = 0`；属短窗口抖动，不作为泄漏结论。
- **结论**：8 PTY 10 分钟实测未发现 daemon 本体无界内存泄漏；主要增长来自 8 个 PowerShell 子进程（每约 86.8 MB）与 conhost（每约 12 MB）。磁盘侧 payload 已被 1 GiB 预算限制，但 DB 文件因页/空闲页可达 1.4 GB，属容量治理而非内存泄漏；分钟级 release/UI 长跑仍待补。

---

## 4. 并发与构建策略

- **派发引擎**：仅 `pi` agent + 经 `pi --list-models` 核实的 `magpie/group/jev-adaptive`（`high`）；禁止新派发 `codex`/`claude`/`antigravity`。
- **并发上限**：同波最多两路 Rust 编译；第三路待其一合入后放行。`CARGO_BUILD_JOBS=4`，并行前确认可用内存 ≥ 6.4 GB。
- **构建缓存**：`CARGO_TARGET_DIR` 指向各工作树 `target/`（已登记 `.gitignore`），归档工作树即回收；不使用共享 target。
- **工作树纪律**：独立 Worktree + 分支 + Owned Paths；共享接线点只允许单行挂载；合入后 `workspace archive`、删本地分支、关闭 Issue；合并报 `Permission denied` 时先确认 PR `MERGED`，不要重跑合并。

---

## 5. 下一步行动队列

1. **内存治理（`#210`/`#155`）**：完成 8 脚本并发与留存触发场景；若确认 daemon 本体单调增长，再开最小修复 PR。当前证据不支持“内存泄漏”结论，磁盘文件膨胀需另立容量治理项。
2. **预览交付**：4177 真实 PWA 已 13/13 通过，保留为可直接打开版本；后续合并前端改动后需重建 `dist`，避免再次伺服旧产物。
3. **AOCI 收尾**：`#263` 已合入；后续业务 PR 只维护自身受影响 Entry，不再为历史漂移重复背书。
4. **过期工作树清理（待用户同意）**：`19r49pwc/.cargo-target` 25,668 文件 / 14.51 GB；`feat-237-snapshot-script-job`、`feat-240-driver-job` 空目录。清理命令已交付，执行前复核无活动进程。
5. **ConPTY 上游接口（`#245`）**：保持 OPEN 等待 [`wezterm/wezterm#8418`](https://github.com/wezterm/wezterm/issues/8418)；三类触发条件出现其一才拆 helper Issue，禁止调大 grace。
6. **M3 写入口**：hooks/签名适配器与崩溃恢复执行；`Execute*` 仍需用户授权模型；整仓 `prune`/`repair` 写入口待范围与数据保全证据，`finish_schedule_run` 待宿主执行器接线。
7. **M6-D 发布核验**：正式 tag 前做一次打包 dry-run（需用户给版本号）。
8. **M2 收尾**：`direct` MCP 挂载、非 Windows 真机补测、Antigravity 项目入口与七代理全验收。

---

## 6. 参考项目与索引

| 参考 | 版本 / 形态 | AOCI | CodeGraph | 说明 |
| :--- | :--- | :--- | :--- | :--- |
| `paseo` | Git `7bcd598` | 有 | 有（较大，存在漂移提示） | 工作区/Worktree/远控边界、tree-kill |
| `padu` | Git `fbe97a3` | 有（多卷） | 有 | GPUI 结构、Windows Job Object、Unix 进程组 |
| `t3code` | 源码快照（无 `.git`） | **无** | 有（约 2.2 GB） | 控制平面/contracts/client-runtime；进程组、Linux cgroup、taskkill 语义；禁止全量索引 |
| `codeg` | Git `028d30e` | 有 | 有 | 会话标签页/文件夹命令 |

> `.refs/` 不随仓库版本化；复用既有索引，禁止复制/重建/同步到目标工作树。参考索引不可用时回退源码 `rg`，不得把回退称作索引校验成功。

---

## 7. 历史归档

- [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md)：2026-11-28 前的波次记录、验收证据与旧行动队列。
- [`LESSONS.md`](LESSONS.md)：活跃规则速查表（`L-001`…`L-028`，25 条上限）。
- [`DECISIONS.md`](DECISIONS.md)：ADR-001…ADR-013。
