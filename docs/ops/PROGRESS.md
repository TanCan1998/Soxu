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
| **M4** | 移动 PWA 与 GPUI 工作台底座 | ✅ 完成 | PWA 去 Mock 接真实 WS、`rust-embed`、配对、13 组视口验收（`#126`）；GPUI 壳层/主题/焦点栈（`#125`）；桌面工作台静态预览与一键启服（`#241`/`#242`） |
| **M5** | GPUI 核心视图 | ✅ 完成 | 时间线合批与工具/审批卡、输入舱 6 档权限与统计、右栏 Diff/Files、7 分区设置与核心模态（`#131`/`#132`/`#134`） |
| **M6** | 脚本、PTY、检索与自动化 | ✅ 功能完成 | 契约（`#137`）、脚本 + 受控 PTY（`#142`）、检索/Onboarding（`#141`）、调度与 50k Diff（`#146`）、传输契约（`#149`）、端到端 26 项冒烟（`#152`）；剩余发版级打包 dry-run |
| **M7** | 资源生命周期与事件留存 | ✅ 完成 | 采集/门禁（`#158`/`#163`）、追平分页（`#164`）、PTY/脚本生命周期（`#168`）、事件留存双序号（`#171`）、桌面/PWA 上限（`#172`）、1 GiB 字节预算（`#213`） |
| **M8** | 内存与进程硬收敛 | 🟡 进行中 | 运行时指标 v2/v3（`#224`/`#229`）、PTY 泵线程有界回收（`#225`）、进程树硬收敛设计（`#227`）、P1 统一证明层（`#231`）、Windows PTY Job Object P2（`#234`）、PTY 最近快照双判据/脚本域 Job（`#237`/`#248`）、驱动域 Job/daemon 兜底（`#240`/`#251`）；`#252` ConPTY 可取消读隔离实验完成（结论：暂不接入）；`#255` 七场景 × 三次采样固定负载基线已完成（`#259`）；剩余 P3 Unix 成员枚举 |

---

## 2. 当前阶段（2026-11-30）

- **主线基线**：`main` = `1c64da6`（`#261` 收口 `#260`，只读运维脚本门禁归因修复；`#259` 收口 `#255` 固定负载基线）。
- **最近合入**：`#261` 只读运维脚本登记为治理级门禁范围（关闭 `#260`）、`#259` 固定负载基线七场景 × 三次采样（关闭 `#255`）、`#254` ConPTY 可取消读隔离实验与暂不接入结论（关闭 `#252`）、`#253` `#240` 收口与进展更新、`#251` 驱动域 7 类 Job 全覆盖 + daemon 兜底 Job（关闭 `#240`）、`#250` ConPTY 读泵可取消关闭方案、`#249` `#237` 收口与经验登记、`#248` Windows PTY 最近快照双判据 + 脚本域 Job、`#247` 桌面预览可用性巡检。
- **已完成（`#255`，Part of `#210`）**：固定负载运行时基线，七场景（`idle` / `pty-1` / `pty-8` / `script-1` / `script-2` / `events-1k` / `events-10k`）× 三次采样，负载全部经真实 RPC 驱动（`open_pty`/`write_pty`/`close_pty`、`run_script`/`stop_script`，事件由 PTY 真实输出写入 `event_log`，未直接插行造数）。口径固定为 debug 二进制（19,412,480 B，SHA-256 `6D1D6C1B…`）、`-IncludeDescendants -MaxTreeMembers 256`、间隔 1,000 ms；除 `script-2` 私有提交 `98,304 B`（约 2.2%）外，其余六个场景三次采样 `delta = 0`。事件过冲与口径：PTY 输出泵按约 6 KiB 切片，每行 16 KiB 文本约产生 3 条 `pty_activity` 事件，故行数偏差为 `events-1k` +3.9%（1,039 行）、`events-10k` +0.51%（10,051 行）。未测边界：PTY 满载吞吐、8 脚本并发、脚本输出预算打满、release、GPUI、PWA、留存触发、分钟级 soak、Linux 同口径。证据与复现命令见 [`docs/dev/runtime-baseline-2026-11-30.md`](../dev/runtime-baseline-2026-11-30.md)。
- **已完成（`#252`，Part of `#245`）**：Windows ConPTY 可取消读隔离最小实验（工作树 `wks_7666551bafa46fbe`）。Windows 11 build `26300.10075` 真机上，匿名同步管道的「取消早于读」与「读已阻塞后取消」两类时序均使专用读线程返回并 `join`；真实 ConPTY 三组（旧同步读 / 只释放端点 / 显式取消）各 5 轮全部返回、全部 `join`。**结论：暂不接入**——`portable-pty 0.9.0`、`conpty 0.7.0`、`cancelreader 0.2.0` 均无可取消读的安全接口，`windows-sys` / `windows` 需 `unsafe` 与本仓 `unsafe_code = forbid` 冲突；20+20 验收、故障注入、24H2 之前系统与 ETW 因果证明未覆盖，`#248` 卡读现象本轮未复现。两条实证（`CancelSynchronousIo` 成功 ≠ 读被中止；父进程 std 句柄被重定向时 ConPTY 子进程会绕开伪控制台）已记入 `L-027`。证据见 `docs/dev/conpty-cancel-experiment.md`，实验代码在 `scripts/experiments/conpty-cancel/`。
- **已完成（`#260`，PR `#261`，合入 `1c64da6`）**：把只读运维脚本登记为治理级门禁范围，避免 `detect-check-scope.ps1` 判为 `unattributed_path` 后回退全 workspace Rust，根因与防呆见 `L-028`。
- **进行中**：`#245` 等待上游：向 `wezterm/wezterm` 提交安全可取消 reader 接口提案，仅在「上游明确拒绝」「维护者确认 ConPTY 端点契约使 overlapped 方案不可行」「等待期结束且决定并行推进隔离路径」三类触发条件出现其一时才拆 helper Issue；期间保持 `unconfirmed` / `timed_out` 可见，不放宽 `PTY_PUMP_JOIN_GRACE`。
- **预览能力**：`#242` 已提供 `pnpm --dir apps/mobile-web run preview:desktop`（默认 `127.0.0.1:4176`）与 `verify:desktop` 真浏览器验收；静态预览消费 `preview-data.ts` Mock 数据，不接 Daemon/WS，状态栏与助手回复为演示态。`#246` 独立工作树复测（4177 端口）：构建 759,931 字节、HTTP 200 + `no-store`、仅绑回环、三视口与 5 项交互全通过、错误路径与中断退出符合预期。2026-11-30 在常驻 4176 服务复测：HTTP 200 + `no-store`、759,931 字节、三视口与 5 项交互全通过，预览 Node 进程约 67–70 MiB 工作集；巡检结论与未覆盖范围见 `docs/dev/desktop-preview.md`。该预览始终是静态 Mock，不接 Daemon/WS，不得表述为「真实 Daemon 预览」。
- **已接线**：`PreviewRewind`、`PreviewStructuredCommit`、`ListCheckpoints`、`CompareCheckpoints` 均走真实 `soxu-git` 只读路径。
- **仍未接线**：`ExecuteRewind` / `ExecuteStructuredCommit` 仍为 `Unsupported`，等待写入口授权模型的三项裁决（开关、hooks 适配、`prune` 立项）。
- **已知缺口**：`ClientHello` 无能力字段；M6 门控是守护进程级（`SOXU_DAEMON_FEATURES`，缺省全关）；调度节拍需宿主驱动，独立入口尚未起定时器。
- **已修复回归**：脚本生命周期事件晚于终态（`#179`/`#182`）；PTY 终态与摘表窗口写入（`#184`/`#185`）；Linux `anchored()` 重开 `/proc/self/fd` 导致 `ENOTDIR`（`#183`）；macOS 测试门控（L-013，`#226`）。
- **门禁**：Windows/Linux/macOS ARM64 Rust + PWA + 格式 + 隐私 + `CI Gate`；合入统一 `--match-head-commit`，合并后归档工作区与分支。

---

## 3. 当前产品面与资源基线

### 3.1 已实现界面与能力

- **GPUI 桌面端**：四栏工作台、时间线（工具卡/审批卡/提问卡）、输入舱（权限档位、移交、统计）、右栏 Diff/Files、7 分区设置、核心模态；脚本、PTY 终端、检索与调度中心已接真实 Daemon。
- **移动 PWA**：真实 Daemon WS、`#offer=`/6 位码配对、会话时间线、追平分页、审批与终端只读/受控操作；已做 13 组窄宽视口渲染验收。
- **桌面静态预览**：单文件 `desktop.html`（约 760 KB），支持 1440×900 / 1024×768 / 390×844 三视口和主题、设置、Diff、输入舱交互验收；一键启服不依赖 Python，端口占用/缺产物均显式失败。
- **Daemon**：SQLite WAL、`afterSeq` 追平、PTY 容量 8、脚本并发 8、事件留存（行数/年龄/字节三道闸）、幂等关闭与墓碑。
- **驱动层**：Codex、Pi、Claude、Qwen、Copilot、OpenCode、Antigravity 七类原生 CLI；Magpie 未安装时降级为原生目录扫描。Windows 下 7 类驱动已统一接入独立 Job，daemon 自身持有兜底 Job（`#251`）。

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

> 口径：`target/debug/soxu-daemon.exe`（19,412,480 B，SHA-256 `6D1D6C1B…`），采集参数 `-IncludeDescendants -MaxTreeMembers 256 -Json`，间隔 1,000 ms，负载全部经真实 RPC 驱动；`mean` 为三次采样算术均值，缺测不参与统计。**debug 数值不得外推 release**，跨版本对比须同构建类型。事件场景 payload 分别为 6,130,449 B / 59,967,821 B，全部场景 `freelist_count = 0`。完整数据与复现命令见 [`docs/dev/runtime-baseline-2026-11-30.md`](../dev/runtime-baseline-2026-11-30.md)。

| 其他项 | 占用 | 性质 |
| :--- | ---: | :--- |
| 事件库字节上限 | 1 GiB（`SOXU_EVENT_MAX_BYTES`，`0` 关闭） | 已实现（`#213`） |
| 桌面静态预览服务（4176，Node） | 约 67–70 MiB 工作集 | 实测（2026-11-30） |
| 两路 Rust 并行编译 | 可用内存下限约 6.4 GB，未触发 OOM | 实测（`CARGO_BUILD_JOBS=4`） |
| GPUI 桌面端常驻 | 约 80–150 MB RSS | 预估，未做独立进程采样 |
| PWA 单标签页 | 约 60–150 MB（浏览器进程口径） | 预估，随消息历史与浏览器实现波动 |

> **历史口径（勿与上表混比）**：2026-11-28 基线中 1 万条 × 16 KiB 事件占 148 MB，`DELETE` 全部行后仍占 148 MB（36,104 空闲页），说明 SQLite 空闲页需显式 `VACUUM` 才归还；本轮事件场景实际切片约 6 KiB/条，主库 62 MB，两者口径不同不可直接对比。预估值不作为验收证据；精确数字用 `scripts/collect-runtime-metrics.ps1` 与 `scripts/fixed-load-baseline.ps1` 复测。

### 3.3 回收与泄漏风险

- **已自动回收**：PTY 空闲会话 60 秒回收、终态墓碑 64 条/300 秒、脚本终态保留 64 条、事件留存每 5 分钟一轮、广播慢消费者背压后从持久日志补读、桌面/PWA 各 500 轮且 8 MB 上限。
- **已修复**：PTY 维护任务可停止（`#212`）、脚本 drain 句柄纳管（`#219`）、PTY 泵线程非阻塞交接 + 2 秒有界 join（`#225`）。
- **剩余风险**：P1 已统一证明语义，但仍无成员级证据；Windows `taskkill /T` 成功不等于成员级退出；`#237` 已将「进程树已收敛」与「输出泵已退出」拆开验证，并记录 Windows ConPTY 读端不保证 EOF 的平台边界（读泵未收敛计入 `unconfirmed`/`timed_out`，不用放宽 grace 代替）；Unix 非组长只能证明直接子进程；孙进程自行 `setsid`/breakaway 可逃逸；事件库删除后空闲页不自动归还（`freelist_count` 需显式 `VACUUM`）；GPUI/PWA 尚无固定负载长跑基线。
- **采样波动**：`#255` 七场景三次采样中，除 `script-2` 私有提交 `98,304 B`（约 2.2%）外，`idle`/`pty-1`/`pty-8`/`script-1`/`events-1k`/`events-10k` 的 `delta` 均为 `0`；该波动来自两次脚本各自启停落在采样间隔内，属短窗口抖动，**不作为泄漏结论**。
- **结论**：当前没有已证实的无界增长型泄漏；但「进程树硬收敛」与「固定负载观测」只到起点——`#255` 每场景仅覆盖约 20 s 稳定窗口与 debug 构建，PTY 满载吞吐、8 脚本并发、脚本输出预算打满、release、GPUI、PWA、留存触发、分钟级 soak 与 Linux 同口径均未测，不能宣称内存安全已完全收口。

---

## 4. 并发与构建策略

- **派发引擎**：仅 `pi` agent + 经 `pi --list-models` 核实的 `magpie/group/jev-adaptive`（`high`）；禁止新派发 `codex`/`claude`/`antigravity`。
- **并发上限**：同波最多两路编译；第三路待其一合入后放行。`CARGO_BUILD_JOBS=4`，并行前确认可用内存 ≥ 6.4 GB。
- **构建缓存**：`CARGO_TARGET_DIR` 指向各工作树 `target/`（已登记 `.gitignore`），归档工作树即回收；不使用共享 target。
- **工作树纪律**：独立 Worktree + 分支 + Owned Paths；共享接线点只允许单行挂载；合入后 `workspace archive`、删本地分支、关闭 Issue。

---

## 5. 下一步行动队列

1. **ConPTY 上游接口（`#245`）**：保持 OPEN 等待上游回应；三类触发条件（上游明确拒绝安全 reader API、维护者确认 ConPTY 端点契约使 overlapped 方案不可行、等待期结束且决定并行推进隔离路径）出现其一才拆 helper Issue。保留 `unconfirmed`/`timed_out` 证据，禁止调大 grace。
2. **P3 Unix 成员枚举**：`setsid` 会话/进程组枚举 + TERM→KILL；macOS 降级为组/父子级。
3. **内存治理（`#210`/`#155`）**：按 `docs/dev/memory-safety-plan-2026-11-29.md` 推进剩余 P1，并以 `#255` 同口径复测固定负载（PTY 满载吞吐、8 脚本并发、留存触发、分钟级 soak、release）。
4. **M3 写入口**：hooks/签名适配器与崩溃恢复执行；`Execute*` 仍需用户授权模型；整仓 `prune`/`repair` 写入口待范围与数据保全证据，`finish_schedule_run` 待宿主执行器接线。
5. **M6-D 发布核验**：正式 tag 前做一次打包 dry-run（需用户给版本号）。
6. **M2 收尾**：`direct` MCP 挂载、非 Windows 真机补测、Antigravity 项目入口与七代理全验收。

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
- [`LESSONS.md`](LESSONS.md)：活跃规则速查表（L-001…L-028）。
- [`DECISIONS.md`](DECISIONS.md)：ADR-001…ADR-013。
