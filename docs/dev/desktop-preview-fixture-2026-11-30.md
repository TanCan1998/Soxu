# GPUI 桌面端程序版预览取证（空态 + 非空夹具，2026-11-30）

> 范围：Soxu #210 的内存/资源治理伞形任务只补「程序版（GPUI 桌面端）预览证据」。
> 本文件只记录现有 release 二进制的实测取证结果，不含业务源码改动，也不代表 Web/PWA 预览已交付。

## 1. 结论

1. **程序版可预览**：空态二进制与静态夹具二进制均能在 Windows 11 + DPI 144（scale 1.5）下正常起窗、渲染、`WM_CLOSE` 正常退出。
2. **空态**：`1138×640` 与 `800×600` 两个逻辑尺寸下，标题栏、中栏空态「要做点什么?」、输入舱、Statusbar「Daemon 未连接」全部在位，无裁切。
3. **非空夹具**：`800×600` 下静态夹具时间线正常渲染，可见 `live_steps`、`user_message`、`assistant_message`、`tool_card`、`approval_gate` 五类行（第 6 类 `ask_question` 只露出顶边），输入舱与 Statusbar 在位。
4. **`1138×640` 下夹具时间线存在横向裁切**：右侧审阅栏处于并排（Docked）态时，时间线内容按阅读上限宽度排版、超出中栏列宽，左右两侧被裁切（详见 §3.3 与 §6）。这是**观测事实**，本任务未改动源码、不做修复。
5. **这是静态夹具预览（`--preview-fixture`），不是真实 Daemon 会话**：没有 WS/RPC 连接、没有真实 agent 运行、没有流式事件，Statusbar 全程显示「Daemon 未连接」。
6. **5 分钟短窗资源采样**未见单调增长：工作集在启动首样本（54.7 MiB）后回落至 47.3–47.5 MiB 平台并保持到窗口结束，末样本 47.7 MiB；句柄 375→365、线程 26→23 全程微降。**该结论只覆盖 5 分钟静态夹具短窗，不能据此宣称「无泄漏」或「已完全回收」。**

## 2. 二进制与夹具

| 用途 | 路径（工作树相对 / 绝对根） | 字节 | SHA-256 | 来源 |
|---|---|---|---|---|
| 空态主程序版 | `F:\workplace\Paseo\work\Soxu\target\release\soxu-desktop.exe` | 11,443,200 | `80C6BAD3E09C0C924D7352156A4C9555722F1909AC2A435034107F3C291E69B1` | 主检出 `main`（含 #288/#289） |
| 非空夹具版 | `feat-210-gpui-session-fixture\target\release\soxu-desktop.exe` | 11,517,440 | `E129DCA5D0E814678432F122F60C27373DCAABDB0267D58FEC7FC003B1EEC7E8` | 分支 `feat/210-gpui-session-fixture`，HEAD `bb82a36 ✨ feat(desktop): 支持非空会话夹具装载（#210）` |
| 夹具 JSON | `feat-210-gpui-session-fixture\crates\soxu-desktop\tests\fixtures\session-preview.json`（复制到 `%TEMP%\soxu-preview-210\session-preview.json`，SHA-256 `67B742927D1AB0FE614B3128C0B874BFBC30A4EA872D788130B18FBFDF25E648`，2,192 B） | — | — | 同上 |

> **环境漂移（重要）**：两个二进制在取证开始时逐一核验通过（上表 SHA 与任务书一致）。取证完成后复核发现，非空夹具二进制的构建产物已被**另一并行代理重建**，当前 SHA-256 为 `1311A03001C3001BED9F8637CAF3734DF6C955CFF9F7E6FE02B803C60C221616`（同一源工作树 HEAD `bb82a36`，该工作树另有他人未提交改动 `crates/soxu-desktop/src/layout.rs`、`crates/soxu-desktop/src/timeline/view.rs`）。因此：
> - 本文全部夹具截图与采样证据**绑定到 `E129DCA5…`**（截图时间 13:00:51 / 13:01:29，采样进程启动 13:05:53，均早于 13:12:49 的重建时间戳）；
> - 该证据**不代表**重建后的 `1311A030…`，也不代表该工作树当前未提交改动；
> - 空态二进制 `80C6BAD3…` 复核未变。

## 3. 截图取证

取证方法：临时扩展脚本 `%TEMP%\soxu-preview-210\capture.ps1`（基于 `%TEMP%\soxu-286\capture.ps1`，仅新增 `-ExeArgs` 参数数组、PNG 摘要输出与 `-NoResize`/`-KeepAlive` 开关，仓库 `scripts/**` 未改动）。脚本保留：

- `SetThreadDpiAwarenessContext(-4)`（PER_MONITOR_AWARE_V2），保证 Win32 查询不被 DPI 虚拟化；
- 客户区物理尺寸 ↔ 逻辑尺寸换算（`logical = physical * 96 / dpi`）；
- `PrintWindow(PW_RENDERFULLCONTENT)` 取客户区位图；
- 结束用 `WM_CLOSE` + 15 秒等待，记录 `graceful_close_exited`。

因此所有截图均为 **DPI 感知**下的客户区位图，未使用 DPI unaware 截图。

### 3.1 空态

| 请求逻辑尺寸 | 实测物理客户区 | 实测逻辑客户区 | DPI / scale | PNG（`%TEMP%\soxu-preview-210\`） | PNG 字节 | PNG SHA-256 | 目视结果 |
|---|---|---|---|---|---|---|---|
| 1138×640 | 1707×960 | 1138×640 | 144 / 1.5 | `empty-1138x640.png` | 42,664 | `4E71D5612CE19FC7628CA199E3B48B0C6C378D150FD66D54A413D587EDB506CC` | 标题栏 + 中栏空态 + 输入舱 + Statusbar 均在位；左轨折叠、右审阅栏并排四栏（变更对比/文件树/脚本/终端）完整 |
| 800×600 | 1200×900 | 800×600 | 144 / 1.5 | `empty-800x600.png` | 25,623 | `1143F793DAF7053E9B0A455A8F1A7D7298F15B4E7F255276DD67D48FD7F1A837` | 右审阅栏与左轨进入 Drawer/Hidden 断点，中栏独占；空态、输入舱、Statusbar 无裁切 |

两个尺寸均 `printwindow_ok = true`、`graceful_close_exited = true`。

### 3.2 非空夹具

启动参数：`--preview-fixture %TEMP%\soxu-preview-210\session-preview.json`。

| 请求逻辑尺寸 | 实测物理客户区 | 实测逻辑客户区 | DPI / scale | PNG（`%TEMP%\soxu-preview-210\`） | PNG 字节 | PNG SHA-256 | 目视结果 |
|---|---|---|---|---|---|---|---|
| 1138×640 | 1707×960 | 1138×640 | 144 / 1.5 | `fixture-1138x640.png` | 43,471 | `B2CC58E2DBAB13A864AC479D54CCB6D10A25568C11C1120CA9900BCD03B31216` | 时间线**非空**：用户气泡、助手正文、`tool_card`（蓝边框、展开态）、`approval_gate`（橙边框）等行可见；**但内容列宽超出中栏列宽，左右两侧被裁切**（正文起始字形在列左边界被切、用户气泡在列右边界被切）；输入舱与 Statusbar 在位 |
| 800×600 | 1200×900 | 800×600 | 144 / 1.5 | `fixture-800x600.png` | 37,268 | `FAAFAA995673C2FC8C312BB8799583C13C6D8E94B9E3425BDAEB36BF3193D894` | 时间线**非空且排版正确**：顶部 `live_steps` 摘要条（「正在检查渲染状态 · 2/3」）、用户气泡（右对齐完整）、助手正文、`tool_card`（蓝边框展开）、`approval_gate`（橙边框）、紧随其后第 6 行 `ask_question` 仅露顶边（被输入舱遮挡）；输入舱与 Statusbar 在位无裁切 |

辅助诊断（同一临时目录，不计入交付证据）：

| 文件 | 用途 | PNG SHA-256 | 结果 |
|---|---|---|---|
| `diag-fixture-1138-settle8s.png` | 同参数、稳定时间 2.5s→8s | `B2CC58E2…B31216`（与 `fixture-1138x640.png` **完全一致**） | 裁切与稳定时间无关，不是陈旧帧 |
| `diag-fixture-natural.png` | 不调整窗口（自然 1120×720 逻辑） | `A56102482F3A9C0118ABBA467ECE88EF4A9390DBA172C2A48655AE0BBC8B7EE6`（47,187 B） | 自然尺寸下同样出现横向裁切，且 `checkpoint` 行（「检查点 1 · 布局状态已记录」）可见 |

### 3.3 裁切观测的边界

- 现象只在**右审阅栏并排（Docked）**时出现；`800×600` 断点下右栏退化为 Drawer，中栏拿满宽度，则排版正确。
- 现象与窗口调整时序无关（8 秒稳定与 2.5 秒稳定产出同一 PNG），也与 DPI unaware 无关（全程 PMv2）。
- 该裁切**不属于本任务修复范围**（本任务不得改业务源码），此处只作证据登记，交 #210 主控裁决是否另开修复。

## 4. 5 分钟资源采样

- 采集脚本：仓库只读脚本 `scripts/collect-runtime-metrics.ps1 -ProcessId <pid> -IncludeDescendants -SampleCount 31 -IntervalMilliseconds 10000 -Json`（`schemaVersion = 3`，返回码 0）。
- 目标进程：非空夹具实例 PID 52012（`soxu-desktop.exe`，自然启动尺寸 1120×720 逻辑 / 1680×1080 物理，DPI 144），进程树含 1 个 `conhost.exe` 子进程。
- 采样窗口：`2026-11-30T13:05:55+08:00` → `13:11:02+08:00`（约 5 分 7 秒，31 个样本，间隔 10 秒，0 缺测）。
- 原始 JSON：`%TEMP%\soxu-preview-210\fixture-5m.json`（70,294 B，SHA-256 `37E56AFE26711F9BA7FE34DA70A7A1A4BA47F615415D374AB6D39E760EE1C6A9`），不提交仓库。

### 4.1 主进程（PID 52012）

| 指标 | min | max | mean | 首样本 → 末样本 | max−min |
|---|---|---|---|---|---|
| 工作集 | 47.3 MiB (49,631,232 B) | 54.7 MiB (57,319,424 B) | 47.6 MiB (49,934,204 B) | 54.7 → 47.7 MiB | 7.3 MiB |
| 私有提交 | 28.6 MiB (30,019,584 B) | 36.3 MiB (38,060,032 B) | 29.0 MiB (30,361,798 B) | 36.3 → 28.7 MiB | 7.7 MiB |
| 句柄 | 365 | 378 | 369.5 | 375 → 365 | 13 |
| 线程 | 22 | 28 | 24.4 | 26 → 23 | 6 |

### 4.2 进程树合计（含 `conhost.exe`）

| 指标 | min | max | mean | 末样本 |
|---|---|---|---|---|
| 树成员数 | 2 | 2 | 2.0 | 2（`soxu-desktop` + `conhost`，全 31 样本 `status = ok`，无 `truncated`） |
| 树工作集 | 57.9 MiB (60,727,296 B) | 65.3 MiB (68,526,080 B) | 58.2 MiB (61,073,474 B) | 58.4 MiB |
| 树私有提交 | 30.1 MiB (31,604,736 B) | 38.0 MiB (39,837,696 B) | 30.6 MiB (32,035,344 B) | 30.3 MiB |
| 树句柄 | 509 | 530 | 518.2 | 509 |
| 树线程 | 24 | 34 | 28.0 | 29 |

### 4.3 判定与边界

- **峰值出现在首样本**（工作集 54.7 MiB / 树 65.3 MiB），第 2 个样本即回落至 47.5 MiB，随后 29 个样本在 47.3–47.5 MiB 之间平走；**不存在单调增长趋势**。
- **句柄/线程无线性累积**：句柄 375→378→371→369→365 阶梯回落；线程 26→28→25→23（末样本 25，属采样抖动范围，`conhost` 同步 +4）。
- **末值未反弹到峰值**：末样本工作集 47.7 MiB，比峰值低 7.0 MiB。
- **局限（必须一并阅读）**：
  - 仅 5 分钟静态夹具窗口，无真实会话、无流式渲染、无工具调用，**不能外推到长会话或真实 Daemon 场景**；
  - 32 位/64 位句柄口径以 Windows `HandleCount` 为准，未区分句柄类型；
  - 采样不包含 GPU 显存、DirectComposition 表面等非进程内存；
  - 本采样**只报告测量值**，不构成「无泄漏」「已完全回收」结论。

## 5. 退出与清理

- 每个实例结束均发送 `WM_CLOSE`，15 秒内全部确认退出（`graceful_close_exited = true`）：空态 PID 60412、6556；夹具 PID 41156、58664、49280（诊断）、55912（采样前的遗留实例，`wm_close_exited:True`）、52012（采样目标）。
- 收尾核对：`soxu-desktop` 仅剩主控实例 PID 34376（**全程未触碰**）；`conhost.exe` 侧与 `soxu-desktop` 关联的只有 PID 9188（父进程 34376），本次各实例的 `conhost` 随宿主退出，无残留。
- 临时证据全部保留在 `%TEMP%\soxu-preview-210\`（PNG、`capture.ps1`、`run-sampling.ps1`、`fixture-5m.json`、`session-preview.json`、各 `.stderr.txt`），供主控复核，不提交仓库。

## 6. 参考项目使用

参考仓库位于主检出根 `F:\workplace\Paseo\work\Soxu\.refs\`（本工作树 `.refs/` 被 `.gitignore` 忽略、不存在；经主控裁决允许只读访问该路径）。**只读复用，未复制/初始化/重建/同步任何参考索引。**

| 参考 | 索引身份 | 实际查询入口 | 查询内容 | 采用点 |
|---|---|---|---|---|
| padu | `aoci.txt`（Volumes v1：`meta` + `code` 卷，1,315 条 code 条目）、`.codegraph` 既有索引 | 直接读取 `aoci.code.txt` 条目 + `codegraph explore ... -p <padu 根>` | `transcript.rs` 条目（`calculate_transcript_content_width`）、`render.rs` 条目（`PanelFrame`/`slide_width`/面板裁剪）、`app.rs` 条目（`MIN_WINDOW_WIDTH`/`MIN_WINDOW_HEIGHT`）；随后 `codegraph explore "calculate_transcript_content_width panel width min width" -p <padu 根>` 取到该函数逐字节源码 | 用于**解释** §3.3 裁切：padu 的内容宽度是 `clamp(viewport − sidebar − right_dock − gutter, 1, CONTENT_MAX_WIDTH)`，即先扣并排栏宽再钳阅读上限；而 Soxu 夹具时间线在右栏 Docked 时呈现「按阅读上限排版、被列宽裁切」的表现，与该契约相反。**仅作对照解释，未据此改任何代码** |
| paseo | `aoci.txt`（Legacy 单文件，314 行，`packages/*` 覆盖） | 直接读取 `aoci.txt` 各目录段 | `packages/desktop/src/` 段条目（`main.ts` 桌面主进程入口、`preload.ts` 渲染进程桥接、`desktop-startup.ts` 启动分流等） | 用于确认「桌面端只承载壳层与桥接、布局语义在渲染层」的分层，佐证本次取证只对 GPUI 客户端做像素级取证、不涉及协议/守护进程。**paseo 索引未覆盖窗格最小宽度一类 UI 常量，未据此下任何布局结论** |
| t3code | **未使用 AOCI/CodeGraph**（该仓库无 `aoci.txt`，虽存在 `.codegraph` 目录但按主控裁决不查询、不初始化） | 未查询 | — | 裁决理由：该参考仓库体量大且无完整 `.git`，索引漂移风险高，本任务为证据复核、不需要全量符号图；如需源码级细节将直接只读阅读 |

## 7. 限制与未验证项

1. **静态夹具**：`--preview-fixture` 只在进程内构造时间线，不连 Daemon、不建立 WS/RPC、无真实 agent 事件；不能替代真实会话预览。
2. **无时长 > 5 分钟**：资源结论只覆盖 5 分钟静态窗口；长会话、流式渲染、工具审批往返、句柄压力场景未验证。
3. **无 PWA/Web 预览交付**：本任务不涉及 `apps/mobile-web`，也不提供 Web/PWA 截图。
4. **未验证 GPU 侧资源**：采样口径为进程内存与句柄/线程，未覆盖显存与合成表面。
5. **裁切缺陷未修复**：§3.3 的横向裁切只登记证据，未改源码、未验证修复。
6. **环境漂移**：夹具二进制在取证后被他方重建（§2），后续如需可复核性，应以本文记录的 `E129DCA5…` + PNG SHA 为准，或在新二进制上重新取证。

## 8. 验收命令与结果

| 命令 | 结果 |
|---|---|
| `git diff --check` | 无输出，退出码 0 |
| `pwsh -NoProfile -File scripts/check-all.ps1` | 退出码 0，7 项全通过：`[1/7]` Emoji + gitleaks 全仓隐私扫描「no leaks found」（228 commits / 12.53 MB）；`[2/7]`–`[7/7]` 按增量范围跳过（未触及前端/设计系统/Cargo 源码，故 cargo fmt/clippy/test 与 PWA 构建均未执行，符合本任务禁止编译的约束）。本次未触发 #281 的既有 AOCI 欠账失败 |
| `git status -sb` | 仅新增 `docs/dev/desktop-preview-fixture-2026-11-30.md`，无其他改动 |
