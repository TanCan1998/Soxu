# Soxu 研发进度与跨会话交接看板 (PROGRESS)

> **30 秒接手**：先读 [`AGENTS.md`](../../AGENTS.md) → 本文件 §1 里程碑总览与 §2 当前阶段 → 运行 `pwsh -NoProfile -File scripts/paseo-ctl.ps1 workspace ls --json` 与 `ls --json` 盘点实况。
> **历史明细**（逐波次交付、验收证据、旧行动队列）已归档至 [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md)，本文件只保留当前状态与下一步。

---

## 1. 里程碑总览

| 里程碑 | 名称 | 状态 | 核心交付物 |
| :--- | :--- | :--- | :--- |
| **M0** | Bootstrap & Engineering Governance | ✅ 已完成 | 仓库骨架（Rust 2024 + PWA）、`.githooks` + `gitleaks` 隐私与 Emoji 门禁、Actions CI、三层文档、Paseo `git` 项目绑定 |
| **M0.5** | Pure Black Design System & Dual Prototypes | ✅ 已完成 | 纯黑 7 级海拔 `tokens.json` + `shadcn/ui` 变量、MASTER + 7 份分页面规范、双端原型与 7 分区设置、`preview.html`、移动遥控 PWA 原型（PR `#4`） |
| **M1** | Protocol v1, Domain Core & Daemon Spine | ✅ 已完成 | `soxu-protocol` RPC/WS `seq` 契约、`soxu-core` 状态桶/能力协商/红线/队列、`soxu-daemon` SQLite WAL + `afterSeq` 追平 + `#offer=`/6 位码鉴权、`soxu-cli` 闭环（`#5`/`#6`/`#7`） |
| **M2** | Magpie Discovery & 7 Native CLI Drivers | 🟡 主体完成 | 双态发现、7 原生驱动、Codex/Pi/Claude/Qwen/Copilot/OpenCode 只读对话、Pi 原生 Queue/Steer/Stop、Antigravity 隔离快聊（PR `#55`）；**剩余**：Antigravity 项目目录入口、七代理全验收、Copilot 钩子/历史导入/遥测/移动投递 |
| **M3** | Git Worktree Pool, Checkpoints & Commit Engine | 🟡 主体完成 | 只读身份/清单/Diff、受控注册/检出、原生只读会话、显式 Init/Clone、公开 Git 操作契约、Checkpoint 底座、恢复预览与执行+journal（`#156`）、Rewind 捕获/预览/应用（`#178`/`#183`/`#189`）、结构化提交 C1/C2/C3（`#191`/`#194`/`#197`）；**剩余**：hooks/签名适配器、整仓 `prune`/`repair` 写入口、`direct` MCP 挂载、Linux 真机端到端 |
| **M4** | Live Mobile PWA & GPUI Workbench Foundation | ✅ 已完成 | PWA 去 Mock 接真实 Daemon WS、`rust-embed` 伺服、`#offer=`/6 位码配对、13 组视口真实渲染验收（PR `#126`）；GPUI App/主题/字体/i18n/焦点栈/四栏壳层（PR `#125`）；令牌三产物零漂移（PR `#120`） |
| **M5** | GPUI Core Views: Transcript, Composer & Inspector | ✅ 已完成 | 时间线（`<=8.3Hz` 合批、5 类工具卡/审批卡/提问卡、20px 导航轨，PR `#132`）；输入舱（760px 同步宽、6 档权限、移交、三色圆环 + 11 项统计，PR `#131`）；右栏 Diff/Files、7 分区设置、核心模态（PR `#134`） |
| **M6** | Scripts, PTY Terminal, Search & Automation | ✅ 功能完成 | 契约（PR `#137`）；脚本执行器 + 受控 PTY（PR `#142`）；检索 + Onboarding（PR `#141`）；调度中心 + 50k Diff（PR `#146`）；传输契约（PR `#149`）；daemon 端到端接线 + 真实冒烟 26 项（PR `#152`）。**剩余**：发版级打包 dry-run（需正式 tag，属用户发布决策） |
| **M7** | Resource Lifecycle & Event Retention | ✅ 已完成 | 方案（PR `#157`）；采集脚本与门禁归因（`#162`/`#163`）+ 首批实测（PR `#165`/`#166`）；追平分页与游标（PR `#164`）；PTY/脚本生命周期与优雅关停（PR `#168`）；事件留存（PR `#171`）；桌面/PWA 模型上限（PR `#172`）。 |

---

## 2. 当前阶段（2026-11-29）

- **主线基线**：`main` = `9231ef5`（脚本 drain 任务已纳管）。
- **最近合入**：脚本 drain 任务纳管（`#219`）；内存安全治理计划（`#216`）；PWA 追平分页（`#215`）；事件日志字节预算（`#213`）；PTY 维护任务可停止与回收回归（`#212`）。
- **资源治理复核（`#210`）**：两路只读调研确认 PTY/脚本/事件留存/UI 上限的回收机制均已上线；旧方案文档中的 5 项缺陷已关闭。已落地：事件日志 1 GiB 字节预算（`#213`）、PTY 维护任务可停止与 100 次开关回归（`#212`）、PWA 追平按页续读（`#215`）、脚本 drain 句柄纳管与有界归集（`#219`）。剩余风险与顺序见 [`memory-safety-plan-2026-11-29.md`](../dev/memory-safety-plan-2026-11-29.md)：PTY 泵线程常态 join、Windows Job Object 硬收敛、观测基线扩展。
- **阶段 0–4 已完成**：采集脚本 `#158`、门禁归因 `#163`、基线报告 `#165`/`#166`；空载 daemon 实测 10.1 MB 工作集，1 万条 16 KB 事件 148 MB，删空后仍占 148 MB（36,104 空闲页）；阶段 1 后空载 10.0 MB。
- **已知缺口（真实）**：`ClientHello` 无能力字段，M6 门控是守护进程级（`SOXU_DAEMON_FEATURES`，缺省全关）而非按连接级；调度节拍需宿主驱动，独立入口尚未起定时器。
- **资源治理进展**：追平分页（`#164`）、PTY 生命周期与容量竞态/优雅关停（`#168`）、事件留存双序号（`#171`）、桌面/PWA 会话模型上限（`#172`）、调度 tick 宿主接线（`#176`）均已完成；M7 阶段 0–4 全部收口。
- **进行中**：无；`ExecuteRewind`/`ExecuteStructuredCommit` 仍为 `Unsupported`，写入口待授权模型。
- **写入口方案**：授权模型、分期与验收已写入 [`git-write-entry-authorization.md`](../dev/git-write-entry-authorization.md)，待三条裁决（开关、hooks 适配、`prune` 立项）。
- **已接线**：`PreviewRewind` / `PreviewStructuredCommit` 走真实 `soxu-git` 预览；`ListCheckpoints` 走只读记录枚举（按轮次升序、损坏记录跳过、scope 隔离）。`CompareCheckpoints` 与 `Execute*` 仍未接。
- **已修复**：脚本生命周期事件晚于终态（`#179`/`#182`）；PTY 终态与摘表窗口内写入仍成功（`#184`/`#185`）；Linux `anchored()` `/proc/self/fd` 路径被重开导致 `ENOTDIR`（`#183` 收口修正）。
- **门禁**：三平台 Rust（windows/linux/macos-arm64）+ PWA + 格式 + 隐私 + `CI Gate`；合入统一 `--match-head-commit`，合并后归档工作树与分支。
- **尚未交付**：Git 写入口（`Execute*`）、hooks/签名适配器、整仓 `prune`/`repair` 写入口、`direct` MCP 运行时挂载、非 Windows 宿主真机补测、Antigravity 项目入口与全代理验收、正式发布（未核验原生测试）。

---

## 3. 并发与构建策略

- **派发引擎**：仅 `pi` agent + 经 `pi --list-models` 核实的 `magpie/group/jev-adaptive`（`high`）；严禁 `codex`/`claude`/`antigravity` 派发。
- **并发上限**：同波最多两路编译（GPUI 依赖树较重）；第三路待其一合入后放行。`CARGO_BUILD_JOBS=4`，实测可用内存下限约 6.4 GB，未触发 OOM。
- **构建缓存**：`CARGO_TARGET_DIR` 已改为各检出自带 `target/`（`mise.toml` + `.gitignore` `/target/`），工作树归档即回收；不再使用共享 `.cargo-target`。
- **工作树纪律**：每路独立 Worktree + 分支 + Owned Paths；共享接线点（如 `shell.rs`/`lib.rs`）仅允许单行挂载，冲突由主控合流解决；合入后立即 `workspace archive` 并回收本地分支。

---

## 4. 下一步行动队列（Next Actions）

1. **资源治理 M2**：PTY 泵线程常态 join（避免 self-join，剩余一项）。
2. **资源治理 M3/M4**：Windows Job Object 硬收敛设计；`collect-runtime-metrics.ps1` 扩展 PTY/脚本/drain/DB 口径并补固定负载采样。
3. **M3 结构化提交**：C1/C2/C3 已合入（`#191`/`#194`/`#197`）→ hooks/签名适配器与崩溃恢复执行；`CompareCheckpoints` 只读 RPC 可先接线。
4. **M3 剩余**：整仓 `prune`/`repair` 写入口待范围与数据保全证据；`finish_schedule_run` 仍待宿主执行器接线。
5. **M6-D 打包与发布核验**：四平台构建已含 `pnpm build` 前置；正式发版前补一次 tag 级 dry-run（需用户给版本号）。
6. **`direct` MCP 挂载 / 非 Windows 补测 / M2 收尾**：协议冻结后接入；`#49`/`#51`/`#56`/`#69` 真机补测；Antigravity 入口与七代理全验收。

---

## 5. 参考项目与索引

| 参考 | 版本 | AOCI | CodeGraph | 说明 |
| :--- | :--- | :--- | :--- | :--- |
| `paseo` | `7bcd598` | 202 条 | 148,292 节点（有漂移提示） | 工作区/Worktree/远控边界 |
| `codeg` | `028d30e` | 177 条 | 84,541 节点 | 会话标签页/文件夹命令 |
| `padu` | `fbe97a38` | 1,086 条 | 17,171 节点 | GPUI 主题/焦点/布局结构 |
| `t3code` | `f3e36337` | **无（用户决策：仓库过大不全量建）** | 541,919 节点 | 控制平面/contracts/client-runtime 源码级参考 |

> `.refs/` 不随仓库版本化；复用既有索引，禁止复制/重建/同步到目标工作树；索引不可用时回退 `rg` + 源码。

---

## 6. 历史归档

- [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md)：2026-11-28 前的完整波次记录、验收证据边界与旧行动队列（M0–M3 CI 攻坚、Wave 3.x/4.x、热修复链）。
- [`LESSONS.md`](LESSONS.md)：活跃规则速查表（L-001…L-024）。
- [`DECISIONS.md`](DECISIONS.md)：ADR-001…ADR-012。


