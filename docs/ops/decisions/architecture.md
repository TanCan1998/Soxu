# 架构与界面决策

下列状态与版本以决策日为准。当前适用范围由决策索引维护。

## ADR-001

**采用 GPUI 桌面端 + Rust 独立 Daemon + 内嵌响应式移动 Web/PWA（方案 1）**

- **状态**：已采纳并修订（2026-11-25）
- **背景**：桌面端需要承载多项目、多 Agent 高频并发流式输出、长上下文虚拟列表与实时代码 Diff；移动端主要用于远程查看状态、权限审批与中途发令（Steer/Queue），同时需要一套标准组件库确保高保真交互原型与真实客户端无障碍对齐。
- **决策**：核心逻辑下沉至纯 Rust `soxu-daemon` 与版本化 `soxu-protocol`；桌面端使用 **GPUI + `gpui-component`（shadcn 风格同源）** 获取极致原生性能；移动端与桌面交互设计原型采用 **TypeScript + React 19 + `shadcn/ui`（`radix-ui`）+ Tailwind CSS v4 + `lucide-react`** 构建响应式 PWA，经 `rust-embed` 内嵌进 `soxu-daemon` 单一可执行文件直接提供服务。

## ADR-002

**100% 复用本机已装原生 Agent CLI，暂不引入 ACP**

- **状态**：已采纳（2026-11-24）
- **决策**：`soxu-drivers` 直接驱动用户本机已安装并登录认证的原生 CLI（`claude`、`codex`、`pi`、`opencode`、`agy`、`copilot`、`qwen` 等）的原生流式/非交互接口与受控 PTY，并支持导入各 CLI 本地历史会话；当前阶段不开发 ACP 协议层。

## ADR-003

**Magpie 深度自动发现与未安装环境零依赖降级**

- **状态**：已采纳（2026-11-24）
- **决策**：`soxu-magpie` 启动时自动检测 `~/.config/magpie` 与 `magpie` CLI。若已安装，无损读取其模型网关路由、`shared`/`direct` MCP Router 及 `routed`/`direct` Skill Router 状态，并在新建 Git Worktree 时自动为 `direct` 类目录敏感型 MCP（如 AOCI、CodeGraph）补齐工作区上下文，严禁暴力覆写全局 CLI 配置文件；若未安装 Magpie，自动降级为 `StandaloneNative` 原生目录扫描，全部功能正常可用。

## ADR-004

**插件系统前期仅预留扩展槽位**

- **状态**：已采纳（2026-11-24）
- **决策**：前期聚焦核心多 Agent 编排、Git Worktree 隔离、桌面与移动协同体验，不建设外部插件运行时或市场；在 `soxu-core` 与协议层预留 `RuntimeExtensionHook` 等零开销扩展接口，确保后续演进无需重构底座。

## ADR-005

**UI/UX 设计系统严格前置（M0.5）、对标 ChatGPT 纯黑主题与双端令牌同源**

- **状态**：已采纳并深度升级（2026-11-25）
- **决策**：在实际功能编码开始前基于 `codeg`、`padu` 参考项目完成全端 UI/UX 设计系统：**深色主题明确对标 ChatGPT 纯黑色（Pure Black `#000000` 画布 + `#0D0D0D` / `#171717` / `#212121` 无色偏中性灰阶分层）**，映射为统一 CSS 变量（含 `shadcn/ui` 语义映射与 GPUI 常量）；前端全量使用 **`shadcn/ui` + Tailwind CSS v4 + `lucide-react` 开源图标**；实行极简收敛与悬停自动展开设计，提供独立 7 分区设置界面与开源免费双字体（界面字体 / 代码块字体独立设置或一键跟随），所有动效均提供 GPUI 1:1 可移植规范。

## ADR-012

**GPUI 依赖线采用 `gpui-pre =0.3.14` 改名包 + `gpui-component 0.11.0`**

- **状态**：已采纳（2026-11-28，`#118` / PR `#120`）
- **背景**：crates.io 原名 `gpui` 最新稳定版为 0.2.2（无非 yanked 的 0.3.x），而 `gpui-component` 最新稳定版 0.11.0 硬绑定 `gpui =0.3.14` 且 `package = "gpui-pre"`（Zed gpui 0.3.x 线的改名发行，上游 `zed-industries/zed`）。与 `gpui 0.2.2` 兼容的组件库最高仅 0.5.1；`gpui 0.2.2 + gpui-component 0.11.0` 虽可锁文件，但 `cargo tree` 实证同树出现两套互不兼容的 gpui 类型实现，映射层必然错位。
- **决策**：以「组件库保持最新稳定版 + gpui 单实现」为准，锁定 `gpui = { package = "gpui-pre", version = "=0.3.14" }` 与 `gpui-component = "0.11.0"`；PR 记录改名包来源与冲突证据，`[profile.dev.package."*"] opt-level = 3` 仅提速 dev 依赖包、不改 release。`exp/93-gpui-macos-probe` 基于 0.2.2 的测试蓝图在接入真实视图时须按 0.2.2→0.3.x 差异清单重新实测，不得直接沿用。

## ADR-013

**进程树硬收敛分阶段落地，先以证明语义和 Windows Job Object 收口**

- **状态**：已采纳（2026-11-29，设计与 P1 已合入，P2 由 `#234` 实施）
- **背景**：PTY、脚本与原生 CLI 驱动三条回收路径长期以终止命令退出码作为成功判据；Windows `taskkill /T` 与 Unix 组信号都可能出现「命令成功但后代仍存活」。`docs/dev/process-tree-convergence-plan.md` 已给出 E0–E3 证据分级、平台机制、失败矩阵与回滚方案。
- **决策**：
  1. P1 只统一证明报告，不改变机制；`is_success()` 继续与旧布尔值逐位一致，禁止把 E0 伪报成成员级或内核容器证据。
  2. Windows P2 采用每会话匿名 Job Object（`KILL_ON_JOB_CLOSE`，不设 breakaway），通过 `portable_pty::Child::as_raw_handle()` 在 spawn 后、会话可见前指派；指派失败降级 `taskkill /T` 并记录 `assign_denied`。
  3. 接受 D1 的建时竞态，收敛判定同时要求 Job 的 `active_processes == 0`（E3）与最近一次快照无该 root 的后代；创建时入 Job（C）另立任务，不 fork `portable-pty`。
  4. `sysinfo` 成员枚举、macOS 组/父子级上限与 Linux cgroup v2 默认关闭的可选强化归 P3；不阻塞 Windows 切片。
  5. 未收敛对外仍保持既有 `Failed`/`unconfirmed`，只新增内部证明字段，不改 `PtyExitStatus` 状态枚举。
  6. 宽限窗口沿用 5 秒，TERM→KILL 升级另计，总上限 10 秒；提供 `SOXU_TREE_JOB=off` 与 `SOXU_TREE_PROOF=off` 回退。
  7. 本波先接 PTY；脚本与驱动域在 P2b 复用同一语义。任何「命令退出 0」都不得升级为 E2/E3。
- **验证边界**：Windows Job 路径必须在真机验证 T1/T2/T6/T7；非 Windows 只以编译矩阵证明依赖不参与，不得声称 macOS/Linux 成员枚举已完成。P1 当前三处接线仅记录机制与证据等级，残留 PID 列表为空。
- **收口要求**：P2 合入必须附 `check-all`、真实 PTY 生命周期证据、`SOXU_TREE_JOB=off` 回退证据与 AOCI 对齐；未达到时保持 Issue 开放，不以任务书或设计文档替代运行证据。

## ADR-014

**Windows ConPTY 可取消读暂不接入产品，优先上游安全接口**

- **状态**：已采纳（2026-11-30，`#252` 实验 / PR `#254`；父 `#245` 保持开放）
- **背景**：`#237` 确认 Windows ConPTY 读端不保证 EOF，`#245` 需要可取消/可关闭读路径。`#252` 在 Windows 11 build `26300.10075`、PowerShell `7.6.9` 上完成匿名同步管道与真实 ConPTY 最小实验。
- **决策**：
  1. 本轮不把 `CancelSynchronousIo` 或任何 Win32 `unsafe` 接入产品；`unsafe_code = "forbid"` 不放宽。
  2. 保留现有 5 秒泵等待与 `unconfirmed`/`timed_out` 证据，禁止调大 `PTY_PUMP_JOIN_GRACE` 或清空证据。
  3. 优先推动 `portable-pty` 上游暴露可关闭 reader / 安全取消接口；上游不可行时再评独立 helper 进程。
  4. 任何未来接入必须满足：20 次 close + 20 次 shutdown、故障注入、24H2 前后系统、daemon 真实 std 句柄场景、读终态判据（`ERROR_OPERATION_ABORTED(995)`）而非仅 API 返回成功。
- **关键证据**：
  - `CancelSynchronousIo` 成功 ≠ 读被中止：C3 12 轮中 1 轮 API 成功但读仍取得 15 字节。
  - 父进程 std 句柄被重定向时，ConPTY 子进程会继承父句柄并绕开伪控制台；`CreateProcess` 期间临时清空并恢复三个 std 句柄后，三组各 5 轮 marker 全部命中。
  - `ERROR_BROKEN_PIPE(109)` 是 Windows 匿名管道 EOF，`filedescriptor 0.8.3` 映射为 `Ok(0)`。
- **回滚**：删除 `scripts/experiments/conpty-cancel/` 即完全回滚；未改 `crates/**`、依赖或默认路径。
- **未覆盖**：20+20、故障注入、24H2 之前系统、ETW 因果、`#248` 稳定复现、多机器/CI 真机。

## ADR-015

**GUI 重新设计与纯自研 GPUI 组件库（`crates/soxu-ui`）（2026-12-04）**

- **状态**：已采纳并细化（用户 2026-12-03 裁定转向重设计，2026-12-04 拍板一步到位方案；局部修订 `ADR-012` 中保留 `gpui-component` 的条款；完整方案见 [`docs/dev/gui-redesign-2026-12-04.md`](../../dev/gui-redesign-2026-12-04.md)）
- **背景**：`#309` 改前基线（`#330`）实机取证暴露 6 条缺陷（F1 重连告警滞留、F2 宽断点时间线左缘裁切、F3 设置行错行、F4 脚本过滤框预填清单文件名、F5 终端页签点击无响应且无禁用态、F6 未连接刷新无反馈）。对标 `arke` 与 `padu` 后发现，Soxu 仅在 3 处使用 `gpui-component 0.11.0`，却为此维护双轨皮肤桥接并受限于版本 pin；同时缺少独立复用的组件层、SVG 图标管线、共享帧调度层与系统化无障碍原语，且单一巨型 `WorkbenchShell` 导致整树重绘。
- **决策**：**冻结现有增量修补，转向以纯自研 GPUI 组件库为核心的分批重设计**：
  1. **新建独立零业务依赖 crate `crates/soxu-ui`**（吸收 `arke-ui` 分层）：只依赖原生 `gpui-pre =0.3.14` 与纯基础库，沉淀 `theme`（`tokens.rs`、`Palette`、`sp()`/`px()`）、SVG `assets`、`a11y`、`keynav`、`motion`（`PulseClock` 30fps+lease+stride、`WidthTween`、`Cue`/`Leaving`）、`measure`、`scrollbar`、`splitter`、`popup`/`menu`、`text_input`、`text_editor` 与全套复用控件；`soxu-desktop` 单向依赖并薄层重导出令牌。
  2. **一步到位彻底移除 `gpui-component` 与 `theme/bridge.rs`**：Wave 1（`#338`）即自研单行 `TextInput`、多行 `TextEditor`、自绘 `OverlayScrollbar` 与 `PrepaintMeasure`，从根 `Cargo.toml` 与 `soxu-desktop` 移除 `gpui-component`，解耦皮肤双轨；继续保持原生 `gpui-pre =0.3.14` 线，不迁移 `bezel-gpui`，不引入 `third_party` patch。
  3. **保留集中归约 + `Entity::cached` 局部重绘 + 原生高刷动效**：保留 `WorkbenchState` + `ActionBus` 单点归约与已单测业务纯逻辑，按 Wave 2–3 将 `WorkbenchShell` 拆分为 8 个以 `Entity::cached` 挂载的独立子实体与微叶节点，配合分域 `cx.observe` 实现只渲染变动组件；前台动效默认跟随显示器原生 VSync（90Hz–144Hz+，极端 CPU 压力保底 ≥ 60Hz，无租约/后台自动停表，不以 15–30Hz 低帧阉割流畅度），内置 `SOXU_FRAME_LOG` 零开销帧探针，逐批用 `#330` 四视口基线与 `REVIEW-TEMPLATE §2.4` 不变量表对照回归。
- **非目标 / 硬约束**：不改 `crates/soxu-protocol` 线缆、Daemon 服务端语义或 `apps/mobile-web` PWA；不改 `design-system/soxu/tokens.json` 值（仅更新 `sync-design-tokens.mjs` 输出路径至 `crates/soxu-ui/src/theme/tokens.rs`）。
- **构建隔离**：各工作树独立使用 `target/`，分离实施、巡检与独立审核职责。
- **与 `#322` 的关系**：`#322` 已于 `cd1492a`（PR `#328`）合入 `main`，后续 GUI 重设计直接复用其工作区注册与无会话 Diff 契约。

## ADR-016

**GUI 设计还原与工程防返工总重规划（2026-12-06）**

- **状态**：已采纳（2026-12-06，完整方案见 `docs/dev/gui-implementation-plan-2026-12-06.md`，追踪单据 `#353`–`#360`）
- **背景**：Wave 1–3 与 `r4` 预览包合入后，对照 `MASTER.md` / `pages/01–07` 及 `r4` 实机截图审计发现：空态存在双输入框与 `#307` 开发期占位文案、输入舱缺少一体化模型选择器与遥测分割线、大量结构图标仍用 Unicode 字符替代、桌面端 716 处硬编码中文未走 `i18n` 且缺 `zh-TW` 与插值、`sp()` 缩放与 `PreferencesStore` 未闭环、`popup.rs` 缺触发器左键豁免与单活互斥、多种 T1 动效尚未接入且 `shell.rs`/`composer/view.rs` 等巨石文件体量过大；同时 `check-all.ps1` 在仅改动 Rust GUI 时跳过了设计令牌与设计系统校验，Daemon 44 个 `RpcCommand` 中仍有 20 个未在桌面端接线。
- **决策**：在保持 `crates/soxu-ui` 独立底座与 `ADR-015` 局部重绘/高刷红线不变的前提下，按 **Wave A1 → Wave F**（`#353`–`#360`）执行系统性收口：
  1. **工程防呆前置（Wave A1 · `#353`）**：修复 `check-all.ps1` 对 Rust GUI 触发令牌与规范校验，落地 `verify-gui-hygiene.ps1` 机检门禁、`sync-i18n.mjs` 三语（`zh-CN`/`zh-TW`/`en-US`）强类型 `MsgKey` 同源生成器、`cargo-slot.ps1` 30 秒死槽回收、`wave-health-check.ps1` 与 `.agents/skills/soxu-gui-visual-spec/SKILL.md`；
  2. **`soxu-ui` 完备底座（Wave A2 · `#354`）**：拆解 `components/mod.rs`、补齐 45+ Lucide SVG 与 7 大 CLI 官方品牌矢量 + Soxu 徽标、支持动态强调色与 `TypographyConfig` / `UiLabels`、按 `padu` 契约升级 `popup/` 并落地 9 项自动化验收测试、补全 `Collapsible`/弹簧动效/`ProgressRing`/`MarkdownView` + `SelectableText`（`pulldown-cmark = 0.13.6`）；
  3. **分域还原与只读协议对齐（Wave B–F · `#355`–`#360`）**：按 `shell`（Wave B）→ `timeline` ∥ `composer`（Wave C/D）→ 只读诊断/历史协议扩展（Wave E0）→ `right_panel` / 7 分区 `settings` / 全套弹窗向导调度收件箱（Wave E）→ 黄金夹具与五视口×双主题×三语言 Anode 验收及 `r5` 交付（Wave F）逐波落地，单文件渲染软上限 500 行并彻底淘汰旧 `ui/widgets.rs` / `ui/text_field.rs`。
- **边界**：不越权打开 `ExecuteRewind` / `ExecuteStructuredCommit` 等 M3 写入口授权（Wave E 仅在能力位未开放时清晰禁用并给中文指引）。

## ADR-020

**在锁定 `gpui-pre =0.3.14` 上落地四档表面材质、Windows 11 默认 `MicaAlt` 与 Framed Paper 纸面浮岛（2026-12-29）**

- **状态**：已采纳（2026-12-29，`#430`/PR `#431` 实施，`#440` 矩阵验收与取证）。
- **背景**：桌面端需要在不升级依赖、不引入 `unsafe` 或私有 patch 的前提下，参考 Arke 提供接近 Windows 11 原生毛玻璃的工作台质感；同时保留 `Solid` 纯黑/纯净浅色契约，并避免半透明背景导致文字对比度不足、双层表面叠铺发灰或纯黑 1px 描边生硬。
- **决策**：
  1. 协议新增 `SurfaceMaterial::{Solid, Mica, MicaAlt, Acrylic}`（默认 `MicaAlt`），四档透明度、外框/纸面 alpha、Acrylic 增厚、文字对比度补偿与间隙/圆角全部由 `design-system/soxu/tokens.json` 的 `material` 节编译进 `soxu-ui::theme::tokens`，视图层不硬编码数值。
  2. 材质到 `WindowBackgroundAppearance` 的映射由 `soxu_ui::window_background_appearance` 单点推导：Windows 上 `Mica`/`MicaAlt` 映射为 `MicaBackdrop`/`MicaAltBackdrop`、`Acrylic` 走 `Blurred`；非 Windows 平台将 `Mica`/`MicaAlt` 统一降级为 `Blurred`（macOS 挂 `NSVisualEffectView`，Wayland 请求 `ext-background-effect`），禁止透传只在 Windows 生效的 Mica 语义以免留下透明破洞；`Solid` 保持 `Opaque` 且色板逐通道不变。
  3. Framed Paper 几何：毛玻璃档位下左栏、标题栏与状态栏作为外框玻璃，中栏与并排右栏装入圆角 `12px` 纸面浮岛；呼吸间隙常规 `6px`、逻辑窗口宽 `<640px` 收敛 `2px`，右栏同步内容宽度扣除右侧间隙与左右各 `1px` 纸面描边，任何操作控件不得越过纸面内边缘。
  4. 对比度守恒：`Palette::with_material` 以 `over_material(mica_alpha, cover)` 合成半透明表面并按材质向高对比方向移动次级/三级文字；以中灰壁纸（sRGB 0.5）为最坏背景，8 组材质×明暗 × 11 个表面的主/次文字对比度 ≥ 4.5:1，毛玻璃三级文字 ≥ 4.5:1，`Solid` 三级文字保持原色板且不低于 3.5:1 无回退。
  5. 双层光影与防黑描边：纸面/浮层以主文字色相的低 alpha 高光边（`border_hairline/subtle/strong` 0.08/0.12/0.18）配合 `elevation::paper_elevation` 等双层柔和阴影，替代纯黑细线；材质与主题热切换经色板插值并在 `reduced_motion` 下直接落终点。
- **替代方案**：不升级 `gpui`/引入私有 patch 以获取新窗口 API；不对非 Windows 强行保留 Mica 语义；不为毛玻璃空间另调色值导致 Solid 回归；不引入额外图片/壁纸资源。
- **后果与边界**：不改 `Cargo.toml`/`Cargo.lock`/`unsafe`；Windows 原生 DWM 观感、非 Windows Blurred 真机叠层、物理显示器高刷新率与人工视觉验收不在自动化范围；材质切换复用既有窗口背景通道、不新增背景资源。`Solid` 零间隙与既有视觉保持兼容。
- **验证**：`soxu-ui` 材质/对比度/映射单测；`shell/tests/material.rs`（Solid 零间隙、MicaAlt 纸面几何、600px 窄间隙、热切换、设置卡片持久化）；`shell/tests/wave_u5_matrix.rs` 4 视口 × 4 材质 × 双主题 × 双动效矩阵；Windows 11 隔离实机 `SOXU_FRAME_LOG` 冒烟见 `docs/ops/PROGRESS-ARCHIVE.md` 的 `2026-12-29` 段。
