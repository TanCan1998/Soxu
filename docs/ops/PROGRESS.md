# Soxu 研发进度与跨会话交接看板（PROGRESS）

> **30 秒接手**：读 [`AGENTS.md`](../../AGENTS.md) → 本文件 §1 里程碑表与 §2 当前阶段 → 运行 `pwsh -NoProfile -File scripts/paseo-ctl.ps1 workspace ls --json`、`pwsh -NoProfile -File scripts/paseo-ctl.ps1 ls --json` 核对实况。
> **历史明细**已归档到 [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md)；本文件只保留当前状态、资源基线、风险与下一步。

---

## 1. 里程碑总览

| 里程碑 | 状态 | 关键交付（去重表述） |
| :--- | :--- | :--- |
| **M0** 工程治理骨架 | ✅ | Rust 2024 + PWA 双端骨架；`.githooks`/`gitleaks`；三平台 Actions；Paseo 绑定 |
| **M0.5** 设计系统 | ✅ | 纯黑 7 级海拔令牌；`MASTER.md` + 分页面规范；双端原型（`#4`） |
| **M1** 协议与 Daemon 主干 | ✅ | RPC/WS `seq` 契约；SQLite WAL + `afterSeq` 追平；6 位码配对；CLI 闭环（`#5`–`#7`） |
| **M2** Magpie 与 7 驱动 | 🟡 主体完成 | 双态发现；7 驱动；6 家只读对话；Pi Queue/Steer/Stop；剩余 `direct` MCP、Antigravity 项目入口、七代理全验收 |
| **M3** Worktree 与提交引擎 | 🟡 主体完成 | 只读身份/清单/Diff、受控注册/检出、Checkpoint、Rewind 预览、结构化提交 C1–C3、`CompareCheckpoints`（`#226`）；剩余 hooks/签名适配、`prune`/`repair` 写入口、`Execute*` 授权 |
| **M4** 移动 PWA 与桌面底座 | ✅ | PWA 真实 WS、`rust-embed`、配对、13 组视口（`#126`）；GPUI 壳层（`#125`）；静态与真实预览入口（`#241`/`#242`/`#264`/`#269`/`#276`） |
| **M5** GPUI 核心视图 | ✅ | 时间线合批与工具/审批卡；输入舱 6 档权限与统计；右栏 Diff/Files；7 分区设置与模态（`#131`/`#132`/`#134`） |
| **M6** 脚本/PTY/检索/调度 | ✅ 功能完成 | 契约（`#137`）、脚本 + 受控 PTY（`#142`）、检索/Onboarding（`#141`）、调度与 50k Diff（`#146`）、传输契约（`#149`）、26 项端到端冒烟（`#152`）、GPUI 程序版可预览（`#286`）；剩余发版级打包 dry-run（需版本号） |
| **M7** 资源生命周期与留存 | ✅ | 采集/门禁、追平分页、PTY/脚本生命周期、事件留存双序号、端侧上限、1 GiB 字节预算（`#213`）；追平裁剪边界显式化（`#277`） |
| **M8** 内存与进程硬收敛 | 🟡 收尾 | 运行时指标 v2/v3、PTY 泵有界回收、进程树证明层 E0–E3、Windows Job 全覆盖、Unix 成员枚举（`#265`）、固定负载七场景、debug/release 扩展负载三场景（`#255`/`#259`/`#278`/`#285`）、GPUI release 空态 10 分钟（`#286`）；剩余真实非空 GPUI 会话与 PWA 长时观测 |

---

## 2. 当前阶段（2026-11-30）

### 2.1 主线与预览入口

- **主线基线**：`main` = `11555d9`（`#286` 经 PR `#288` 合入）。
- **本轮交付口径**：只交付 **GPUI 程序版预览**；Web/PWA 预览保留既有验收记录，不作为本轮交付物或完成判据。
- **本轮可交付的程序版入口**：
  - **GPUI 桌面端**：`target/release/soxu-desktop.exe`（11,443,200 B，SHA-256 `80C6BAD3…291E69B1`），直接启动即可；不依赖 4176/4177/7698，空态四栏、输入舱与 Statusbar 已在 `1138×640`、`1023×640`、`800×600`、`800×480` 实机复核。
  - 验收记录：[`docs/dev/desktop-preview-2026-11-30.md`](../dev/desktop-preview-2026-11-30.md)（DPI 客户区、截图、release 构建与 10 分钟空闲采样）。
- **旁路预览入口（非本轮交付物，可供对照）**：
  - **静态 Mock 设计稿**：<http://127.0.0.1:4176/desktop.html> —— `dist-preview/desktop.html`（750,562 B），Mock 数据、不接 Daemon。
  - **真实 PWA**：<http://127.0.0.1:4177/> —— 同源代理 `/api`、`/ws`，真实 daemon `127.0.0.1:7698`；配对码 `/__preview/pairing`。
  - 验收取证与限制：[`docs/dev/preview-verification-2026-11-30.md`](../dev/preview-verification-2026-11-30.md)（三视口、零错误、产物指纹、漂移定位）。
- **门禁**：Windows/Linux/macOS ARM64 Rust + PWA + 格式 + 隐私 + `CI Gate`；合入统一 `gh pr merge --squash --delete-branch --match-head-commit <reviewed_sha>`。

### 2.2 最近合入

| PR / Issue | 合入 | 内容 |
| :--- | :--- | :--- |
| `#288` / `#286` | `11555d9` | GPUI 程序版空态预览：`WorkbenchGeometry` 固化逻辑视口高度预算，Titlebar/主体/Statusbar 禁止挤压；DPI 感知实机截图与纯逻辑断点测试补齐 |
| `#287` / `#285` | `48f2d2b` | release 构建扩展负载与内存长跑：8 PTY 满载、8 脚本并发、留存触发三场景；daemon 工作集较 debug 下降 17.2%–22.2%，安全阈值未触发 |
| `#284` / `#282` | `28d14f3` | 重建并提交 `design-system/soxu/preview.html` 到当前基线 |
| `#280` / `#277` | `9de11d3` | 追平事件显式返回裁剪边界：`RpcResultData::Events` 新增 `earliest_seq` / `clamped_from` / `truncated`（保留钳制语义，只把「被钳制」与「最早可用 seq」下发）；`store`/`state`/`server` 与 `retention`、`rpc_ws_e2e`、`m6_transport` 回归 |
| `#279` / `#276` | `f7311fc` | 可复现界面预览交付与零错误观测：`desktop-preview-verify.mjs` 增网络/控制台断言、`real-preview-verify.mjs` 增空态与伪造遥测断言、`DesktopWorkbench.tsx` 精简；`#276` 已人工关闭 |
| `#278` / `#210` | `4343c7e` | 扩展负载与内存长跑取证：`scripts/extended-load-soak.ps1` + 三场景证据（8 PTY 10 分钟、8 脚本并发、留存触发）与 [`memory-soak-2026-11-30.md`](../dev/memory-soak-2026-11-30.md) |
| `#275` | `3986c80` | 收口预览 13/13 与 8 PTY 长跑基线 |
| `#274` | — | PWA favicon 修复，消除预览资源 404（关闭 `#273`） |
| `#272` / `#271` | — | 看板与预览产物状态收口 |
| `#270` / `#269` | `f3dd604` | 可预览构建包与三视口验收；修复空态误判与伪造遥测 |
| `#268` / `#265` | `890c7d8` | Unix 会话组成员枚举与 TERM→KILL 身份复核 |
| `#267` / `#263` | `3544991` | AOCI 认知 `285 → 302` 条，`missing/stale/unbaselined` 归零 |

### 2.3 进行中

- **`#286` 程序版预览（已合入 `11555d9`）**：`WorkbenchGeometry` 固化 Titlebar/主体/Statusbar 与并排栏宽预算，三门禁与 DPI 感知实机截图已过；release 程序版构建与长时采样由主控继续收口。先前“输入舱/Statusbar 被顶出”的首轮取证已判定为 DPI-unaware 夹具伪影，不作为产品缺陷证据。
- **`#210` 内存治理（OPEN，伞形）**：debug 三场景由 `#278` 交付，**release daemon 三场景已由 `#285` 补齐**（结论见 §3.2）；GPUI release 空态 10 分钟空闲采样已由 `#286` 跟进完成（61 次采样，无单调增长、末值回落）。本子项新增 GPUI `--preview-fixture <path>` 非空快照入口与七类行夹具，`soxu-desktop` 测试 296 项通过（294 单元 + 2 集成），release 离线构建、clippy 与增量门禁通过；修复了右栏并排时时间线阅读列溢出被裁切的布局缺陷（阅读列改为对 760px 上限、实际中栏宽度与导航轨占宽取小），修复后 `1138×640`（DPI 144 / scale 1.5）截图已取得且左右无裁切。`800×600` 修复后夹具截图与至少 5 分钟非空采样待补。剩余真实 Daemon 会话长时观测、PWA 观测与容量治理（DB 空闲页）未做。详细证据见 [`desktop-preview-2026-11-30.md`](../dev/desktop-preview-2026-11-30.md) 的 #210 小节。
- **`#155` 事件留存与定时回收（OPEN）**：行数/年龄/字节三道闸与追平边界语义已到位；容量侧（VACUUM 策略）仍待裁决。
- **`#245` ConPTY 可取消读（OPEN，上游等待）**：保持 `unconfirmed`/`timed_out` 可见，不放宽 `PTY_PUMP_JOIN_GRACE`；安全可取消 reader 提案见 [`wezterm/wezterm#8418`](https://github.com/wezterm/wezterm/issues/8418)。仅在「上游明确拒绝」「维护者确认 overlapped 不可行」「等待期结束且决定并行推进」之一出现时拆 helper Issue。
- **`#281` AOCI 跨 PR 欠账（OPEN）**：一次性收口认知欠账与机器基线。`11555d9` 实测：`code` 源 323 / Entry 309，`code_missing 14`、`code_stale 15`、`unbaselined 14`、`orphan 0`、`observed_pending_review 4`；本文档 PR 还会新增/更新两份 ops 文档，最终清单由 `#281` 在文档合入后重新实测。
- **`#240` 已收口（Issue 已关闭，2026-11-29）**：功能经 PR `#251` 合入、PR `#253` 完成文档与经验登记。**残留目录未清理**：`19r49pwc/feat-240-driver-job`、`19r49pwc/feat-237-snapshot-script-job` 仍是 0 文件的空目录；`19r49pwc/.cargo-target` 仍有 25,668 文件 / **14.51 GiB**，清理需用户明确同意后执行。
- **仍未接线**：`ExecuteRewind` / `ExecuteStructuredCommit` 为 `Unsupported`，等待写入口授权模型三项裁决（开关、hooks 适配、`prune` 立项）；`ClientHello` 无能力字段（M6 门控是守护进程级）；调度节拍需宿主驱动。

### 2.4 下一步队列

1. **真实非空 GPUI 会话观测**：#210 已交付只读 JSON 夹具入口，先完成独立桌面可用时的 `1138×640` / `800×600` 截图与至少 5 分钟资源采样，再复测真实 Daemon 会话、工具卡展开、长会话裁剪与 10 分钟以上资源曲线。
2. **内存与容量治理（`#210`/`#155`）**：release daemon 长跑与 GPUI 空态长跑已完成；剩余真实非空会话、PWA 长时观测，以及 DB 空闲页（debug 1.4 GB 文件中约 113 MB）与 VACUUM 策略单独立项，不混入「内存泄漏」结论。
3. **AOCI 收尾（`#281`）**：`11555d9` 实测为 14 个 `missing`、15 个 `stale`、14 个 `unbaselined`、4 个 `observed_pending`；文档 PR 合入后再次刷新，统一在独立治理 PR 收口，不夹带业务源码；`.aoci/baseline.json` 仅按 AOCI Guide 在治理 PR 内更新。
4. **过期缓存与空目录清理（待用户同意）**：`19r49pwc/.cargo-target` 14.51 GiB、`feat-240-driver-job` 与 `feat-237-snapshot-script-job` 空目录；执行前复核无活动进程。
5. **ConPTY 上游（`#245`）**：保持 OPEN 等待上游，禁止调大 grace。
6. **M3 写入口**：hooks/签名适配与崩溃恢复执行；`Execute*` 仍需用户授权模型。
7. **M6-D 发布核验**：正式 tag 前做一次打包 dry-run（需用户给版本号）。
8. **M2 收尾**：`direct` MCP 挂载、非 Windows 真机补测、Antigravity 项目入口与七代理全验收。

---

## 3. 当前产品面与资源基线

### 3.1 已实现界面与能力

- **GPUI 桌面端（程序版可预览）**：四栏工作台、时间线（工具/审批/提问卡）、输入舱（权限档位、移交、统计）、右栏 Diff/Files、7 分区设置、核心模态；脚本、PTY 终端、检索与调度中心已接真实 Daemon。`#286` 后空态在 `1138×640`、`1023×640`、`800×600`、`800×480` 均完整可见，不依赖 Web/PWA 预览。
- **移动 PWA**：真实 Daemon WS、`#offer=`/6 位码配对、会话时间线、追平分页、审批与终端只读/受控操作；13 组窄宽视口渲染验收。
- **真实 Daemon 预览**：`pnpm --dir apps/mobile-web run preview:real`，同源伺服构建产物并代理 `/api`、`/ws`；缺产物、端口占用、CDP 降级均显式失败并清理。
- **静态桌面预览**：单文件 `desktop.html`（约 760 KB），三视口 + 主题、设置、Diff、输入舱交互验收；始终为 Mock，不得表述为真实 Daemon。
- **Daemon**：SQLite WAL、`afterSeq` 追平（含 `earliest_seq` / `truncated` 边界）、PTY 容量 8、脚本并发 8、事件留存三道闸、幂等关闭与墓碑。
- **驱动层**：Codex、Pi、Claude、Qwen、Copilot、OpenCode、Antigravity 七类原生 CLI；Magpie 未安装时降级原生目录扫描；Windows 下统一接入独立 Job + daemon 兜底 Job。

### 3.2 资源基线（实测 / 预估分列）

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

> 口径：`target/debug/soxu-daemon.exe`，采集参数 `-IncludeDescendants -MaxTreeMembers 256 -Json`，间隔 1,000 ms，负载全部经真实 RPC 驱动；`mean` 为三次采样算术均值。**debug 数值不得外推 release**。详见 [`runtime-baseline-2026-11-30.md`](../dev/runtime-baseline-2026-11-30.md)。

#### 扩展负载三场景（debug 构建，`#278`，2026-11-30）

| 场景 | 负载 | 峰值 | 斜率 / 序列判定 | 回收 |
| :--- | :--- | :--- | :--- | :--- |
| `pty-throughput` | 8 PTY × 16 KiB，满载 300 s + soak 300 s | daemon 工作集 31.9 MB；进程树 881 MB（恒 18 成员） | daemon +3.9 KB/s → soak **+2.3 KB/s（减速 1.7×）**；树 +130.7 → +27.4 KB/s | 句柄 +1、线程 −2，无按会话线性增长迹象 |
| `script-8` | 8 并发 × 3 轮，单次输出越过 256 KiB 预算 | daemon 工作集 18.9 MB | `no-sustained-growth` | 线程 38→18、句柄 189→171、树成员 10→2 **全部回落** |
| `retention` | 8 MiB 预算 + 15 s 维护间隔 + 真实 PTY 输出 | payload 16,309,554 B（两轮维护之间） | 稳态在预算上界振荡 | 末次 payload 8,387,779 B = **预算 −0.01%**；`freelist` 2,694 页待 VACUUM |

**1 GiB 预算结论**：8 PTY 满载场景顺带把事件 payload 精确压在 1 GiB 上界（偏差 **+0.01%**），文件比 payload 多出约 113 MB 已删行空闲页，符合「VACUUM 默认关闭」的既定取舍；DB 文件达 1.4 GB。**判定**：磁盘侧属容量治理，不是内存泄漏。详见 [`memory-soak-2026-11-30.md`](../dev/memory-soak-2026-11-30.md)。

#### 扩展负载三场景（release 构建，`#285`，2026-11-30）

| 场景 | debug 末值工作集 → release | 峰值（payload / 树） | 回收与判定 |
| :--- | :--- | :--- | :--- |
| `pty-throughput` | 31.19 → **24.51 MB（−21.4%）**；私有 18.34 → 14.93 MB | 树 873.4 MB | 句柄 277→266、线程 29→27、树成员恒 18；`write_pty` 失败 0 |
| `script-8` | 19.31 → **15.03 MB（−22.2%）**；私有 5.85 → 4.81 MB | 树 69.6 MB（运行中） | 三轮线程/句柄/树成员全部回落至 18 / 169–173 / 2 |
| `retention` | 19.94 → **16.50 MB（−17.2%）**；私有 6.49 → 6.09 MB | payload 18,825,515 B（2.24× 预算） | 末次 payload 8,388,545 B = 预算 **−0.001%**；`freelist` 2,992 页待 VACUUM |

- 二进制：`target/release/soxu-daemon.exe`，12,957,696 B，SHA-256 `094EB9BB…FF3786`，`cargo build -p soxu-daemon --release --locked --offline`（115.8 s，Rust 1.99.1）。
- 口径：与 `#278` 完全同参数（8 PTY、16 KiB/周期、300 s + 300 s、8 脚本 × 3 轮、8 MiB 预算、10 s 采样、默认安全阈值），安全阈值全程未触发。
- 差异归因：PTY 吞吐 1.365 → 1.169 MiB/s 与写入次数同比 −14.5%（客户端发包节奏决定，非 daemon 回归）；1 GiB 预算末值 −5.44% 与 `freelist` 0 页属维护相位差异；事件行粒度与 `script-8` 运行中句柄差列为待核验。详见 [`release-soak-2026-11-30.md`](../dev/release-soak-2026-11-30.md)。
- GPUI 程序版：`target/release/soxu-desktop.exe`，11,443,200 B，SHA-256 `80C6BAD3…291E69B1`，`cargo build -p soxu-desktop --release --locked --offline`（415 crates，4 分 59 秒，Rust 1.99.1）；相对 debug 14,467,072 B 缩小 20.9%。

#### 进程级实测

| 项目 | 占用 | 性质 |
| :--- | ---: | :--- |
| 静态预览服务（4176，Node） | 70.6 MiB 工作集 / 66.0 MiB 私有 | 实测（2026-11-30 验收） |
| 真实预览代理（4177，Node） | 72.7 MiB / 68.6 MiB | 实测（2026-11-30 验收） |
| 真实预览守护进程（7698，debug） | 13.9 MiB / 3.5 MiB | 实测（2026-11-30 验收） |
| 真实预览浏览器（Edge headless） | 209.4–211.4 MiB 工作集 | 实测（验收工具开销） |
| 8 PTY 满载 10 分钟（debug，输入 823.2 MiB） | daemon 29.6→31.2 MB；私有 17.7→18.3 MB；树 830–881 MB | 实测（`#210`/`#278`） |
| 8 PTY 满载 10 分钟（release，输入 703.6 MiB） | daemon 22.9→24.5 MB；私有 14.4→14.9 MB；树 824–872 MB | 实测（`#210`/`#285`） |
| GPUI 程序版空态静置 60 秒（debug，6 次采样） | 70.3 MiB 工作集 / 37.9 MiB 私有提交 / 500 句柄 / 33 线程；树 84.97 MiB / 2 成员 | 实测（2026-11-30，零增长；短窗口，不替代长时观测） |
| GPUI release 空态空闲 10 分钟（61 次采样） | 40.82→41.21 MiB 工作集（均值 41.02）；私有 29.83→29.68；句柄 375→364；线程 28→24；树 51.92→52.58 MiB / 2 成员 | 实测（`#286`，无单调增长、末值回落；空态，不替代真实会话） |
| 事件库字节上限 | 1 GiB（`SOXU_EVENT_MAX_BYTES`，`0` 关闭） | 已实现（`#213`），实测命中 |
| 本机 Paseo 调度面（非产品进程） | daemon RSS 约 345 MB；17 个 idle agent 约 2.5 GB | 实测，仅作并发预算 |
| 两路 Rust 并行编译 | 可用内存下限约 6.4 GB，未触发 OOM | 实测（`CARGO_BUILD_JOBS=4`） |

#### 使用场景内存估算（均为**预估**，不作验收证据）

| 场景 | 预估常驻增量 | 依据 / 边界 |
| :--- | ---: | :--- |
| 仅 Daemon 空载 | ≈ 14–25 MiB | **预估**，上界取自 `idle` 实测 |
| Daemon + 1 PTY | ≈ 40 MiB 树合计 | **预估**，`pty-1` 实测外推 |
| Daemon + 8 PTY | ≈ 123 MiB 树合计 | **预估**，`pty-8` 实测外推；满载吞吐见 `pty-throughput` |
| Daemon + 2 并发脚本 | ≈ 40 MiB 树合计 | **预估**，`script-2` 实测外推 |
| Daemon + 8 并发脚本 | ≈ 45 MiB 树合计 | **预估**，`script-8` 仅取证进程/线程回落 |
| Daemon + 1 万事件 | ≈ 32 MiB 树合计 / 62 MiB 主库 | **预估**，`events-10k` 实测外推 |
| 真实预览（Node + Daemon + 1 标签） | ≈ 295–310 MiB | **预估**，§3.2 进程级实测相加 |
| PWA 单标签页（已配对） | ≈ 60–150 MiB | **预估**，浏览器口径 |
| GPUI 桌面端常驻 | 40–150 MiB | release 空态 10 分钟实测 40.82–41.21 MiB；debug 短样本 58.8–68.3 MiB；加载长会话/工具卡后的上界仍为**预估** |

> 预估值不作为验收证据；精确数字用 `scripts/collect-runtime-metrics.ps1`、`scripts/fixed-load-baseline.ps1` 与 `scripts/extended-load-soak.ps1` 复测。

### 3.3 回收与泄漏风险

- **已自动回收**：PTY 空闲会话 60 秒回收、终态墓碑 64 条/300 秒、脚本终态保留 64 条、事件留存每 5 分钟一轮、广播慢消费者背压后从持久日志补读、桌面/PWA 各 500 轮且 8 MB 上限。
- **已修复**：PTY 维护任务可停止（`#212`）、脚本 drain 句柄纳管（`#219`）、PTY 泵线程非阻塞交接 + 2 秒有界 join（`#225`）、Unix 成员枚举补齐（`#265`）、**追平事件 `earliest_seq`/`truncated` 缺口**（`#277`：客户端不再靠猜测区分「连续续读」与「游标早于裁剪边界被钳制」）。
- **剩余风险**：Windows `taskkill /T` 成功不等于成员级退出；Unix 非组长只能证明直接子进程，孙进程自行 `setsid`/breakaway 可逃逸；事件库删除后空闲页不自动归还（需显式 `VACUUM`，`retention` 场景 `freelist` 2,694 页 = 文件 48%）；`script-8` 已证 8 并发脚本无 drain/子进程滞留；GPUI release 空态 10 分钟无泄漏信号，但真实非空时间线、工具卡展开、长会话裁剪与 PWA 长时观测仍缺，不能把空态结论外推为全场景零泄漏。
- **结论**：8 PTY 10 分钟与 8 脚本并发均未发现 daemon 本体无界内存增长（工作集缓慢上移 + 增速衰减 + 句柄/线程/成员持平，更像分配器抖动）；release GPUI 空态 10 分钟工作集仅 +384 KiB、句柄/线程回落，也未观察到空闲泄漏。主要增长仍来自 PowerShell 子进程（每约 86.8 MB）与 conhost（每约 12 MB）；磁盘侧 payload 由 1 GiB 预算钉住，但 DB 文件因空闲页可达 1.4 GB。

---

## 4. 并发与构建策略

- **派发引擎**：仅 `pi` agent + 经 `pi --list-models` 核实的 `magpie/group/jev-adaptive`（`high`）；禁止新派发 `codex`/`claude`/`antigravity`。
- **并发上限**：同波最多两路 Rust 编译；第三路待其一合入后放行。`CARGO_BUILD_JOBS=4`，并行前确认可用内存 ≥ 6.4 GB。
- **构建缓存**：`CARGO_TARGET_DIR` 指向各工作树 `target/`（已登记 `.gitignore`），归档工作树即回收；不使用共享 target。
- **工作树纪律**：独立 Worktree + 分支 + Owned Paths；共享接线点只允许单行挂载；合入后 `workspace archive`、删本地分支、关闭 Issue；合并报 `Permission denied` 时先确认 PR `MERGED`，不要重跑合并。
- **前端产物**：`build` 与 `build:preview` 是两条产物线（`dist/` 与 `dist-preview/`），改完前端必须重建被伺服的那一条；`build:preview` 会重写受版本控制的 `design-system/soxu/preview.html`，跑完必须 `git restore`（`L-024`/`L-029`）。

---

## 5. 参考项目与索引

| 参考 | 版本 / 形态 | AOCI | CodeGraph | 说明 |
| :--- | :--- | :--- | :--- | :--- |
| `paseo` | Git `7bcd598` | 有 | 有（较大，存在漂移提示） | 工作区/Worktree/远控边界、tree-kill |
| `padu` | Git `fbe97a3` | 有（多卷） | 有 | GPUI 结构、Windows Job Object、Unix 进程组 |
| `t3code` | 源码快照（无 `.git`） | **无** | 有（约 2.2 GB） | 控制平面/contracts/client-runtime；进程组、Linux cgroup、taskkill 语义；禁止全量索引 |
| `codeg` | Git `028d30e` | 有 | 有 | 会话标签页/文件夹命令 |

> `.refs/` 不随仓库版本化；复用既有索引，禁止复制/重建/同步到目标工作树。参考索引不可用时回退源码 `rg`，不得把回退称作索引校验成功。

---

## 6. 历史归档

- [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md)：2026-11-28 前的波次记录、验收证据与旧行动队列。
- [`LESSONS.md`](LESSONS.md)：活跃规则速查表（25 条上限）与已自动化防呆归档区。
- [`DECISIONS.md`](DECISIONS.md)：ADR-001…ADR-014。
