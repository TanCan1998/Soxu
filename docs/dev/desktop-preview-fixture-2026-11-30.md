# GPUI 桌面端程序版预览取证（空态 + 非空夹具，2026-11-30）

> 范围：Soxu #210 的内存/资源治理伞形任务只补「程序版（GPUI 桌面端）预览证据」。
> 本文件只记录现有 release 二进制的实测取证结果，不含业务源码改动，也不代表 Web/PWA 预览已交付。
>
> **当前版本（v2，修复后）**：非空夹具在 `1138×640` 右栏并排（Docked）时**不再横向裁切**。
> v1（修复前 `E129DCA5…`）的取证已整体标为历史并被本文 §3 取代（superseded），仅作对照保留于 §3.4。

## 1. 结论

1. **当前存在可直接启动的有界面程序版**：修复后二进制 `1FB60BE0…` 双击即可起窗，无需 Daemon、无需额外参数（带 `--preview-fixture` 时为静态夹具预览）。
2. **空态**：`1138×640` 与 `800×600` 两个逻辑尺寸下，标题栏、中栏空态「要做点什么?」、输入舱、Statusbar「Daemon 未连接」全部在位，无裁切；两张 PNG 与修复前**像素完全一致**（同 SHA），说明本次修复未触及空态渲染。
3. **非空夹具 `1138×640`（关键回归点）**：右审阅栏 Docked 时时间线**排版正确、无横向裁切**——助手标题「助手」完整、正文首字「这」完整、`tool_card` 左右描边闭合、用户气泡右侧圆角完整、轮次导航轨独立占位，输入舱与 Statusbar 在位。
4. **非空夹具 `800×600`**：Drawer 断点下正常，`live_steps` / `user_message` / `assistant_message` / `tool_card` / `approval_gate` 五类行可见（`ask_question` 只露顶边），PNG 与修复前同 SHA，说明修复只影响 Docked 并排路径。
5. **这是静态夹具预览（`--preview-fixture`），不是真实 Daemon 会话**：无 WS/RPC、无真实 agent 事件、无流式渲染，Statusbar 全程「Daemon 未连接」。
6. **5 分钟短窗资源采样**未见单调增长：工作集全程 39.5–39.8 MiB 平台，首样本 39.5 → 末样本 39.8 MiB；句柄 379→373、线程 26→25 微降。**该结论只覆盖 5 分钟静态夹具短窗，不能据此宣称「无泄漏」或「已完全回收」。**

## 2. 二进制与夹具

| 用途 | 路径 | 字节 | SHA-256 | 来源 |
|---|---|---|---|---|
| **当前（修复后）** 空态 + 非空夹具 | `feat-210-gpui-session-fixture\target\release\soxu-desktop.exe`，取证时复制到 `%TEMP%\soxu-preview-210\soxu-desktop-fixed-1fb60be0.exe` 并从副本启动 | 11,517,440 | `1FB60BE0E9C0473DB7AEC885DCE5D8EDB69E9A0FD06B6AC8F9873D350A0AE7F3` | 分支 `feat/210-gpui-session-fixture`，源码 HEAD `e4d5f68 💄 ui(desktop): 钳制时间线阅读列到实际中栏宽度（#210）` |
| 空态主程序版（`main`，仅作对照） | `F:\workplace\Paseo\work\Soxu\target\release\soxu-desktop.exe` | 11,443,200 | `80C6BAD3E09C0C924D7352156A4C9555722F1909AC2A435034107F3C291E69B1` | 主检出 `main` |
| 历史（v1，已 superseded） | 同夹具工作树旧产物 | 11,517,440 | `E129DCA5D0E814678432F122F60C27373DCAABDB0267D58FEC7FC003B1EEC7E8` | `bb82a36`（修复前，见 §3.4） |
| 夹具 JSON | `feat-210-gpui-session-fixture\crates\soxu-desktop\tests\fixtures\session-preview.json` → `%TEMP%\soxu-preview-210\session-preview.json` | 2,192 | `67B742927D1AB0FE614B3128C0B874BFBC30A4EA872D788130B18FBFDF25E648` | 同上工作树 |

- 取证前对源二进制与临时副本各做一次 SHA 核验，两者一致；副本字节数相同（11,517,440 B）。
- **全程从 `%TEMP%` 副本启动**，未长期占用 #290 工作树的 `target\release\soxu-desktop.exe`；本任务未编译任何 Rust。
- 本任务固定使用 Pi + `magpie/group/jev-adaptive`；未接 Web/PWA。

## 3. 截图取证（当前二进制 `1FB60BE0…`）

取证方法：`%TEMP%\soxu-preview-210\capture.ps1`（仓库 `scripts/**` 未改动）。脚本保留：

- `SetThreadDpiAwarenessContext(-4)`（PER_MONITOR_AWARE_V2），Win32 查询不被 DPI 虚拟化；
- 客户区物理 ↔ 逻辑换算（`logical = physical * 96 / dpi`）；
- `PrintWindow(PW_RENDERFULLCONTENT)` 取客户区位图；
- 结束以 `WM_CLOSE` + 15 秒等待，记录 `graceful_close_exited`。

因此全部截图为 **DPI 感知**下的客户区位图，非 DPI unaware 截图。

### 3.1 空态

| 请求逻辑尺寸 | 实测物理客户区 | 实测逻辑客户区 | DPI / scale | PNG（`%TEMP%\soxu-preview-210\`） | 字节 | SHA-256 | 目视结果 |
|---|---|---|---|---|---|---|---|
| 1138×640 | 1707×960 | 1138×640 | 144 / 1.5 | `fixed-empty-1138x640.png` | 42,664 | `4E71D5612CE19FC7628CA199E3B48B0C6C378D150FD66D54A413D587EDB506CC` | 标题栏 + 中栏空态 + 输入舱 + Statusbar 全在位；左轨折叠、右审阅栏并排四栏完整 |
| 800×600 | 1200×900 | 800×600 | 144 / 1.5 | `fixed-empty-800x600.png` | 25,623 | `1143F793DAF7053E9B0A455A8F1A7D7298F15B4E7F255276DD67D48FD7F1A837` | 右审阅栏与左轨进入 Drawer/Hidden 断点，中栏独占；无裁切 |

两张均 `printwindow_ok = true`、`graceful_close_exited = true`（PID 42004 / 59944）。
两张 SHA 与 §3.4 历史空态截图**完全相同**：修复未改变空态像素。

### 3.2 非空夹具

启动参数：`--preview-fixture %TEMP%\soxu-preview-210\session-preview.json`（从 `%TEMP%` 副本可执行文件启动）。

| 请求逻辑尺寸 | 实测物理客户区 | 实测逻辑客户区 | DPI / scale | PNG（`%TEMP%\soxu-preview-210\`） | 字节 | SHA-256 | 目视结果 |
|---|---|---|---|---|---|---|---|
| **1138×640** | 1707×960 | 1138×640 | 144 / 1.5 | `fixed-fixture-1138x640.png` | 55,857 | `0DC07579C459AE006A1F215BDFACCD28A8543595C5CC99B4845C5159F5EE94EB` | **无横向裁切**：`live_steps` 摘要条「正在检查渲染状态 · 2/3」完整；用户气泡右对齐、右侧圆角完整；助手标题「助手」与正文首字「这」完整；`tool_card`（蓝边框、展开）左右描边闭合；`approval_gate`（橙边框）与 `ask_question`（橙边框，露出上半）完整；输入舱与 Statusbar 在位 |
| 800×600 | 1200×900 | 800×600 | 144 / 1.5 | `fixed-fixture-800x600.png` | 37,268 | `FAAFAA995673C2FC8C312BB8799583C13C6D8E94B9E3425BDAEB36BF3193D894` | 排版正确：`live_steps`、用户气泡、助手正文、`tool_card`、`approval_gate` 完整，`ask_question` 露顶边；输入舱与 Statusbar 在位 |

两张均 `printwindow_ok = true`、`graceful_close_exited = true`（PID 4972 / 21748）。
`800×600` 的 SHA 与历史版本**相同**，说明修复只作用于 Docked 并排路径；`1138×640` 从 `B2CC58E2…`（裁切）变为 `0DC07579…`（`55,857 B`，比裁切版多约 12 KB 像素信息，对应完整描边与未被切断的文字）。

### 3.3 `1138×640` 裁切复核（逐项目视判定）

| 复核项 | 判定 | 依据 |
|---|---|---|
| 助手标题「助手」 | ✅ 完整 | 时间线列左侧，字形未被列边界切断 |
| 助手正文首字「这是……」 | ✅ 完整 | 首字「这」左边缘完整可见，与列内边距对齐 |
| `tool_card` 左右描边 | ✅ 闭合 | 蓝色描边在左右两侧均与圆角连续闭合 |
| 用户气泡右侧圆角 | ✅ 完整 | 气泡右圆角在列右内边距内收口，未被右栏遮断 |
| 轮次导航轨独立占位 | ✅ 存在 | 时间线列右侧有独立轨道列，轨内标记完整落在轨道内，不压内容 |
| 左右横向溢出 | ✅ 不存在 | 内容最左/最右均未越出中栏列边界；无跨列切断字形 |

补充：本次四张图与历史图使用同一脚本、同一 DPI（144 / 1.5）、同一稳定时间（2.5 s），因此差异只来自二进制本身。

### 3.4 历史取证（v1，`E129DCA5…`，已 superseded）

保留以说明修复前后差异，**不再作为当前证据**：

| 场景 | 请求逻辑 | PNG（`%TEMP%\soxu-preview-210\`） | 字节 | SHA-256 | 结果 |
|---|---|---|---|---|---|
| 空态 | 1138×640 | `empty-1138x640.png` | 42,664 | `4E71D561…B506CC` | 正常（与当前同 SHA） |
| 空态 | 800×600 | `empty-800x600.png` | 25,623 | `1143F793…F1A837` | 正常（与当前同 SHA） |
| 夹具 | 1138×640 | `fixture-1138x640.png` | 43,471 | `B2CC58E2DBAB13A864AC479D54CCB6D10A25568C11C1120CA9900BCD03B31216` | **横向裁切**：正文首字与气泡左右被切断 |
| 夹具 | 800×600 | `fixture-800x600.png` | 37,268 | `FAAFAA99…93D894` | 正常（与当前同 SHA） |
| 诊断 | 1138×640（8 s 稳定） | `diag-fixture-1138-settle8s.png` | 43,471 | `B2CC58E2…B31216` | 与 2.5 s 稳定同 SHA，排除陈旧帧 |
| 诊断 | 自然尺寸 1120×720 | `diag-fixture-natural.png` | 47,187 | `A56102482F3A9C0118ABBA467ECE88EF4A9390DBA172C2A48655AE0BBC8B7EE6` | 同样裁切，`checkpoint` 行可见 |

历史采样的旧结论（工作集 47.3–54.7 MiB）同样**已被 §4 取代**。

## 4. 5 分钟资源采样（当前二进制 `1FB60BE0…`）

- 采集脚本：仓库只读脚本 `scripts/collect-runtime-metrics.ps1 -ProcessId <pid> -IncludeDescendants -SampleCount 31 -IntervalMilliseconds 10000 -Json`（`schemaVersion = 3`，返回码 0）。
- 目标进程：`%TEMP%` 副本启动的夹具实例 PID 33228（自然启动尺寸 1120×720 逻辑 / 1680×1080 物理，DPI 144），进程树含 1 个 `conhost.exe`。
- 采样窗口：`2026-11-30T13:26:00+08:00` → `13:31:08+08:00`（约 5 分 8 秒，31 个样本，间隔 10 秒，0 缺测，`warnings` 为空）。
- 原始 JSON：`%TEMP%\soxu-preview-210\fixture-5m-fixed.json`（71,731 B，SHA-256 `FB457A79D13CDE304E72604699308ED9DF316D7B241D0A1C412FB810A5219BD6`），不提交仓库。

### 4.1 主进程（PID 33228）

| 指标 | min | max | mean | 首样本 → 末样本 | max−min |
|---|---|---|---|---|---|
| 工作集 | 39.5 MiB (41,381,888 B) | 39.8 MiB (41,701,376 B) | 39.5 MiB (41,419,809 B) | 39.5 → 39.8 MiB | 0.3 MiB |
| 私有提交 | 28.8 MiB (30,187,520 B) | 36.5 MiB (38,252,544 B) | 29.1 MiB (30,498,155 B) | 36.5 → 28.9 MiB | 7.7 MiB |
| 句柄 | 371 | 382 | 374.6 | 379 → 373 | 11 |
| 线程 | 23 | 28 | 24.4 | 26 → 25 | 5 |

### 4.2 进程树合计（含 `conhost.exe`）

| 指标 | min | max | mean | 末样本 |
|---|---|---|---|---|
| 树成员数 | 2 | 2 | 2.0 | 2（`soxu-desktop` + `conhost`；31/31 样本 `status = ok`，无 `truncated`） |
| 树工作集 | 50.1 MiB (52,502,528 B) | 50.5 MiB (52,961,280 B) | 50.1 MiB (52,569,121 B) | 50.5 MiB |
| 树私有提交 | 30.4 MiB (31,830,016 B) | 38.2 MiB (40,046,592 B) | 30.7 MiB (32,197,995 B) | 30.9 MiB |
| 树句柄 | 517 | 534 | 522.9 | 517 |
| 树线程 | 25 | 34 | 27.9 | 29 |

### 4.3 判定与边界

- **工作集近平走**：除首末样本 39.5–39.8 MiB 抖动外，29 个样本稳定在 39.5 MiB；无单调增长。
- **私有提交峰值在首样本**（36.5 MiB，启动期 D3D/字体加载），第 2 样本即回落 29.0 MiB，此后稳定 28.8–29.0 MiB。
- **句柄/线程无线性累积**：句柄 379→382→375→373，线程 26→28→25；末样本线程 25 属采样抖动范围（`conhost` 同步 +4）。
- **与修复前对比（仅陈述事实）**：工作集平台从 47.3–47.5 MiB 降至 39.5 MiB，树工作集从 57.9–58.4 MiB 降至 50.1–50.5 MiB。修复改变了时间线布局宽度，可能同时减少绘制/布局缓冲；本任务**不推断因果**。
- **局限（必须一并阅读）**：
  - 仅 5 分钟静态夹具窗口，无真实会话、无流式渲染、无工具调用，**不能外推到长会话或真实 Daemon 场景**；
  - 句柄口径为 Windows `HandleCount`，未区分句柄类型；
  - 采样不含 GPU 显存与 DirectComposition 表面等非进程内存；
  - 本采样**只报告测量值**，不构成「无泄漏」「已完全回收」结论。

## 5. 退出与清理

- 本次全部实例均以 `WM_CLOSE` 结束，15 秒内确认退出（`graceful_close_exited = true`）：空态 PID 42004、59944；夹具 PID 4972、21748；采样 PID 33228（`close_pid_33228=wm_close_exited:True`）。
- 收尾核对：`soxu-desktop` 仅剩主控实例 PID 34376（**全程未触碰**）；本次各实例的 `conhost` 随宿主退出，无残留。
- `%TEMP%\soxu-preview-210\` 内证据保留供复核，不提交仓库：4 张当前 PNG + 6 张历史/诊断 PNG + `fixture-5m-fixed.json` + `fixture-5m.json`（历史）+ `soxu-desktop-fixed-1fb60be0.exe` + `capture.ps1` / `run-sampling.ps1` + `session-preview.json` + 各 `.stderr.txt`。

## 6. 参考项目使用

参考仓库位于主检出根 `F:\workplace\Paseo\work\Soxu\.refs\`（本工作树 `.refs/` 被 `.gitignore` 忽略、不存在；经主控裁决允许只读访问）。**只读复用，未复制/初始化/重建/同步任何参考索引。**

| 参考 | 索引身份 | 实际查询入口 | 采用点 |
|---|---|---|---|
| padu | `aoci.txt`（Volumes v1：`meta` + `code` 卷，1,315 条 code 条目）、`.codegraph` 既有索引 | 读 `aoci.code.txt` 条目 + `codegraph explore "calculate_transcript_content_width panel width min width" -p <padu 根>` | padu 的内容宽度契约为 `clamp(viewport − sidebar − right_dock − gutter, 1, CONTENT_MAX_WIDTH)`：先扣并排栏宽、再钳阅读上限。修复后 Soxu 在 Docked 下的表现与之一致（内容宽度按实际中栏列宽收敛），因此 §3.3 的「无裁切」判定按该契约理解。**仅作对照解释，未据此改任何代码** |
| paseo | `aoci.txt`（Legacy 单文件，314 行） | 读 `packages/desktop/src/` 段条目 | 确认「桌面端承载壳层与桥接、布局语义在渲染层」的分层，佐证本任务只对 GPUI 客户端做像素级取证、不涉及协议/守护进程；其索引未覆盖窗格最小宽度常量，未据此下布局结论 |
| t3code | **未使用 AOCI/CodeGraph** | 未查询 | 按主控裁决：该仓库体量大、无完整 `.git`、索引漂移风险高，本任务为证据复核，不需要全量符号图 |

## 7. 限制与未验证项

1. **静态夹具**：`--preview-fixture` 只在进程内构造时间线，不连 Daemon、不建 WS/RPC、无真实 agent 事件；不能替代真实会话预览。
2. **无时长 > 5 分钟**：资源结论只覆盖 5 分钟静态窗口；长会话、流式渲染、工具审批往返、句柄压力场景未验证。
3. **无 PWA/Web 预览交付**：不涉及 `apps/mobile-web`，不提供 Web/PWA 截图。
4. **未验证 GPU 侧资源**：采样口径为进程内存与句柄/线程，未覆盖显存与合成表面。
5. **未验证极窄/极宽其它尺寸**：仅按任务要求覆盖 `1138×640`（Docked）与 `800×600`（Drawer）；`1024` 断点边界、右栏拖拽中的滑动态未取证。
6. **未做交互验证**：未点击工具卡展开/折叠、未触发审批交互、未验证虚拟滚动，仅验证首屏静态排版。
7. **二进制生命周期**：本文证据绑定 `1FB60BE0…`（源码 HEAD `e4d5f68`）。若该 release 被再次重建，本文截图/采样需重新取证。

## 8. 验收命令与结果

| 命令 | 结果 |
|---|---|
| `git diff --check` | 无输出，退出码 0 |
| `pwsh -NoProfile -File scripts/check-all.ps1` | 退出码 0，7/7 通过：`[1/7]` Emoji + gitleaks 全仓隐私扫描「no leaks found」（231 commits / 12.55 MB）；`[2/7]`–`[7/7]` 按 docs-only 增量跳过（cargo fmt/clippy/test 与 PWA 构建未执行，符合本任务禁止编译的约束） |
| `git status -sb` | 仅本文件修改 |
