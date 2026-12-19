# GPUI 桌面端程序版预览取证（空态 + 非空夹具，2026-11-30）

> 范围：Soxu #210 的内存/资源治理伞形任务只补「程序版（GPUI 桌面端）预览证据」。
> 本文件只记录现有 release 二进制的实测取证结果，不含业务源码改动，也不代表 Web/PWA 预览已交付。
>
> **当前版本（v2，修复后）**：非空夹具在 `1138×640` 右栏并排（Docked）时**不再横向裁切**。
> v1（修复前 `E129DCA5…`）的取证已整体标为历史并被本文 §3 取代（superseded），仅作对照保留于 §3.4。
>
> **v3 取证更正（2026-11-30，#294）**：§3.5 更正「Regular 断点轮次导航轨被右缘裁切」的结论——该现象是 `PrintWindow(PW_RENDERFULLCONTENT)` **按 client 尺寸建图**导致的 11 物理 px 画面右移伪影，**UI 并未裁切**。§3 与 §3.4 的全部截图（含 `800×600` 的 `FAAFAA99…`）均出自该旧方法，只保留作历史对照，**不再用于裁切判定**。

## 1. 结论

1. **当前存在可直接启动的有界面程序版**：修复后二进制 `1FB60BE0…` 双击即可起窗，无需 Daemon、无需额外参数（带 `--preview-fixture` 时为静态夹具预览）。
2. **空态**：`1138×640` 与 `800×600` 两个逻辑尺寸下，标题栏、中栏空态「要做点什么?」、输入舱、Statusbar「Daemon 未连接」全部在位，无裁切；两张 PNG 与修复前**像素完全一致**（同 SHA），说明本次修复未触及空态渲染。（2026-11-30 取证边界：这两张图同样来自 client 尺寸建图的旧方法，存在 11 物理 px 右移；空态不渲染导航轨，故结论不受影响，详见 §3.5。）
3. **非空夹具 `1138×640`（关键回归点）**：右审阅栏 Docked 时时间线**排版正确、无横向裁切**——助手标题「助手」完整、正文首字「这」完整、`tool_card` 左右描边闭合、用户气泡右侧圆角完整、轮次导航轨独立占位，输入舱与 Statusbar 在位。（2026-11-30 边界更正：该判定只覆盖**正文与导航轨**——Wide 下导航轨右缘在画布列内 x = 1137 物理，11 px 右移只裁到右栏最右 11 px 的同色背景，故「无裁切」在正文范围内成立，但不证明右栏未被裁。详见 §3.5。）
4. **非空夹具 `800×600`**：Drawer 断点下正常，`live_steps` / `user_message` / `assistant_message` / `tool_card` / `approval_gate` 五类行可见（`ask_question` 只露顶边），PNG 与修复前同 SHA，说明修复只影响 Docked 并排路径。（2026-11-30 更正：该 PNG `FAAFAA99…` 来自 client 尺寸建图的旧方法，右侧导航轨实际被客户区边界截断 11 物理 px；这是**取证伪影而非 UI 缺陷**，同尺寸按 window 尺寸建图 + 客户区裁剪后刻度完整，详见 §3.5。）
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

> 2026-11-30 复核：上述「同 SHA」与「无裁切」两个判定在**正文范围**内仍成立，但两张图都出自 client 尺寸建图的旧方法，右侧存在 11 物理 px 裁边（导航轨在 Regular 下首当其冲）。取证方法更正与四尺寸像素复测见 §3.5。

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

### 3.5 导航轨裁切更正（#294，2026-11-30）

> 本节更正 §1 第 2–4 条与 §3.2 中「Regular 断点轮次导航轨被右缘裁切」的结论。
> **结论：UI 没有裁切，旧截图的「裁切」是 `PrintWindow` 取证方法造成的伪影。** 本节**不涉及任何业务源码改动**（`crates/**` 相对 `origin/main` 零 diff）。

#### 3.5.1 复现与根因

| 步骤 | 实测（DPI 144 / scale 1.5，请求 `1023×640` 逻辑） |
| :--- | :--- |
| `GetClientRect` | `1534×960` 物理（= 1022.67 × 640 逻辑） |
| `GetWindowRect` | `1556×971` 物理 |
| `ClientToScreen(0,0)` 相对窗口原点 | `ClientOffsetX = 11`、`ClientOffsetY = 0` |

- **旧方法（本文 §3 与 §3.4 的全部截图）**：按 **client 尺寸**（如 `1534×960`）建位图后调用 `PrintWindow(PW_RENDERFULLCONTENT)`。`PrintWindow` 绘制的是**整窗内容**，客户区在窗口内的左偏移（本机 DPI 144 为 11 物理 px）不会被自动扣除，于是画面整体右移 11 px：左侧多出 11 px 黑边，右侧 11 px 被位图边界裁掉。
- 导航轨是 Regular 断点下**紧贴客户区右缘的最后一列**（`w(20) + min_w(20) + flex_shrink_0`，刻度在 20 px 轨内 `justify_end` 右对齐），因此这 11 px 右移**正好落在导航轨上**：活跃刻度由 24 物理 px 掉到 12.9 px、普通刻度由 15 px 掉到 3.9 px、右缘 gap = 0，视觉上等价于「轨列整体向右溢出约 7.3 逻辑 px」。
- Wide 断点下导航轨右缘在画布列内（`1138×640` 时 x = 1137 物理），右移 11 px 只裁到右栏最右 11 px 的同色背景，所以 §3.3 的「无横向裁切」在**正文与导航轨范围**内仍然成立，但它并不证明右栏未被裁。
- **新方法（本节）**：按 **window 尺寸**（如 `1556×971`）建位图后 `PrintWindow`，再按 `ClientToScreen` 得到的 `ClientOffsetX = 11` 裁出客户区，得到与真实客户区逐像素对齐的图。

#### 3.5.2 两种捕获方式的像素对照（同一二进制、同一夹具、同一 DPI）

| 场景 | 旧：client 尺寸建图（活跃 / 普通） | 新：window 尺寸建图 + offset 11 裁剪（活跃 / 普通） | 新捕获刻度右缘距客户区右缘 |
| :--- | :--- | :--- | ---: |
| `1023×640`（Regular） | 12.92 / 3.91 物理 px，右缘 gap 0 | **23.84 / 14.82 物理 px**（= 15.89 / 9.88 逻辑） | 0.08 物理 px |
| `800×600`（Regular） | 12.92 / 3.91 物理 px，右缘 gap 0 | **23.84 / 14.82 物理 px** | 0.08 物理 px |
| `800×480`（Regular） | 12.92 / 3.91 物理 px，右缘 gap 0 | **23.84 / 14.82 物理 px** | 0.08 物理 px |
| `1138×640`（Wide） | 23.84 / 14.82（轨右缘 1136.92，未受影响） | **23.84 / 14.82**（轨右缘 1136.92） | 0.08 物理 px（距轨右缘 1137） |

- **宽度口径**：按行统计刻度色覆盖率之和（白 `R/255`、灰 `R/56`），即含圆角抗锯齿的等效宽度。设计值 16 / 10 逻辑 px × 1.5 = **24 / 15 物理 px**，实测 23.84 / 14.82 与设计值相差 < 0.2 px（末列抗锯齿覆盖约 92%）。
- **阈值口径**（白 `≥235`、灰 `56±4`）读数会少 2 px：活跃 22 px、普通 13 px、右缘 1–2 px。**这 2 px 是抗锯齿像素未过阈值，不是空白边距。**
- 三个 Regular 尺寸的刻度高度仍为 4 物理 px 行高（= 3 逻辑 px），与 §3 一致；Regular 下导航轨本身未被裁，只是旧图把它画到了位图外。

#### 3.5.3 四尺寸新截图与 SHA（`%TEMP%\soxu-294\captures\`，不提交仓库）

| 请求逻辑尺寸 | 实测客户区（物理） | `ClientOffsetX` | window 尺寸建图（PNG / 字节 / SHA-256） | 客户区裁剪图（判定用，PNG / 字节 / SHA-256） |
| :--- | :--- | ---: | :--- | :--- |
| `1023×640` | 1534×960 | 11 | `1023x640.window-sized.png` / 43,904 / `5EE53E8807BD6F65265FB29F3FE08F3EEC333D904FD5121C9594FD8BBE47A8BD` | `1023x640.window-sized-client-crop.png` / 42,702 / `079DD29E1D2BE14FA6DD4540AB9EBEFBA4BB674CDAD7BAEF9FDAF83E356463EB` |
| `800×600` | 1200×900 | 11 | `800x600.window-sized.png` / 38,993 / `F10FD753DCA78553981F0960EAFCF40A956611A094DD34B0154086BCDBC490D6` | `800x600.window-sized-client-crop.png` / 37,312 / `E92A769DAC60D39F2C3E83F9402E9927C488AD8F21FB57F90A8A1AFFD9E2E0E7` |
| `800×480` | 1200×720 | 11 | `800x480.window-sized.png` / 34,214 / `27C71012F53B8706A793F259AC81835A1F8B55E0FBFDB2169D7F8D9A5284CE24` | `800x480.window-sized-client-crop.png` / 32,677 / `A79CFDE4A3290DB621ECE3D872BBC1A2EDE9621B01A48CDDE5B291C6F4202AEE` |
| `1138×640` | 1707×960 | 11 | `1138x640.window-sized.png` / 62,537 / `B382729D58964B49FC7D66A32575663E7FC7477AEA61D26D9C779751D3451331` | `1138x640.window-sized-client-crop.png` / 55,778 / `F7C26FC4DD654D66F76A28ED414699CB51162F7CFEA9FD874280962A2DEBCFDA` |

同轮同时用**旧方法**复现了四张对照图，SHA 与仓库既有证据**逐字节一致**，反证旧图确实出自 client 尺寸建图：

| 尺寸 | 旧方法复现图 SHA-256 | 对应既有证据 |
| :--- | :--- | :--- |
| `1023×640` | `967F232A15EA430FE92221E3E9D63CCCD6CF81D4C1832D1A00D755D20060D433` | `%TEMP%\soxu-preview-package-20261130\fixture-1023x640.png`（42,623 B，同 SHA） |
| `800×600` | `FAAFAA995673C2FC8C312BB8799583C13C6D8E94B9E3425BDAEB36BF3193D894` | 本文 §3.2 的 `fixed-fixture-800x600.png`（37,268 B，同 SHA） |
| `800×480` | `97AEB8E35A7C395CB1D9C699BED3C1A0A8744574AA867B137E053EFB450DC0C3` | `%TEMP%\soxu-preview-package-20261130\fixture-800x480.png`（32,631 B，同 SHA） |
| `1138×640` | `0DC07579C459AE006A1F215BDFACCD28A8543595C5CC99B4845C5159F5EE94EB` | 本文 §3.2 的 `fixed-fixture-1138x640.png`（55,857 B，同 SHA） |

#### 3.5.4 旧 SHA 的处置

- `800×600` 旧 SHA `FAAFAA99…` **不是 UI 缺陷**：它的右侧导航轨被客户区边界截断 11 物理 px，属取证方法伪影。该 SHA 只保留作历史对照，**不再用于裁切判定**。
- §3.4 的四张历史图（`B2CC58E2…`、`A5610248…` 等）同理：其中「横向裁切」判定混入了 11 px 右移，若需重新裁决必须按 §3.5.1 的新方法重拍。
- 空态两张（`4E71D561…` / `1143F793…`）结论不受影响（空态无导航轨），但它们的像素也包含 11 px 右移，后续引用时应注明取证方法。

#### 3.5.5 未改布局代码与本次边界

- **零布局改动**：`git diff --name-only origin/main -- crates/` 为空；`timeline/view.rs`、`timeline/rail.rs`、`layout.rs`、`crates/soxu-desktop/tests/**` 均未改动，未引入任何 `padding_right` 之类魔法偏移。
- **未重新编译**：取证复用 `%TEMP%\soxu-preview-package-20261130\soxu-desktop-preview.exe`（11,517,440 B，SHA `1FB60BE0E9C0473DB7AEC885DCE5D8EDB69E9A0FD06B6AC8F9873D350A0AE7F3`）。该产物构建于 `e4d5f68`，而 `git diff --stat 5046d36 e4d5f68` 只含 2 个 `docs/**` 文件、`5046d36..ff00d9a` 也只含 `docs/**`，故其 `crates/**` 与当前基线 `ff00d9a` 同源。
- **未实机截图的尺寸**：`360×480`（UltraCompact）与 `1280×720` 仍只有纯逻辑测试覆盖（`layout::tests::preview_viewports_preserve_chrome_and_panel_width_invariants` 与 `layout::tests::canvas_content_width_never_exceeds_actual_canvas`，两者均含 1280 / 1138 / 1023 / 800 / 360 尺寸断言），**不得**据本节写成「所有断点全部验证」。
- **真实几何边界（需产品裁决）**：刻度在 20 px 轨内右对齐，其右缘与客户区右缘**齐平**——实测余量 0.08 物理 px ≈ 0.05 逻辑 px，仅抗锯齿列。因此任务书中的「距右缘 ≥ 1 逻辑 px 安全边距」在当前设计下**并不成立**；若产品确需该留白，属布局/令牌变更（如轨内 `padding_right` 或轨宽调整），须另开任务并在 `design-system/soxu` 同步，本节不擅自引入。
- **未覆盖**：右栏拖拽中的滑动态、滚动/悬停刻度（`14 px`）与点击跳转均未在本轮截图取证。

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
5. **未验证极窄/极宽其它尺寸**：仅按任务要求覆盖 `1138×640`（Docked）与 `800×600`（Drawer）；`1024` 断点边界、右栏拖拽中的滑动态未取证。（2026-11-30 补充：已按 §3.5.1 的新捕获方法追加 `1023×640`、`800×480` 与 `1138×640`；`360×480` 与 `1280×720` 仍只有纯逻辑测试覆盖，未实机截图。）
6. **未做交互验证**：未点击工具卡展开/折叠、未触发审批交互、未验证虚拟滚动，仅验证首屏静态排版。
7. **二进制生命周期**：本文证据绑定 `1FB60BE0…`（源码 HEAD `e4d5f68`）。若该 release 被再次重建，本文截图/采样需重新取证。

## 8. 验收命令与结果

| 命令 | 结果 |
|---|---|
| `git diff --check` | 无输出，退出码 0 |
| `pwsh -NoProfile -File scripts/check-all.ps1` | 退出码 0，7/7 通过：`[1/7]` Emoji + gitleaks 全仓隐私扫描「no leaks found」（231 commits / 12.55 MB）；`[2/7]`–`[7/7]` 按 docs-only 增量跳过（cargo fmt/clippy/test 与 PWA 构建未执行，符合本任务禁止编译的约束） |
| `git status -sb` | 仅本文件修改 |

## 9. 类型化工具卡 / 审批卡离线预览夹具（#309 / #407，2026-12-19）

> 目的：让显式 `--preview-fixture` 可加载脱敏合成的类型化展示数据，使时间线按 `TimelineRowTarget::Tool` 与 `TimelineRowTarget::Approval` 分派进入真实 `tool_card` / `approval_card` 渲染路径（而非兜底 `generic_card`），覆盖 #407 接通的三处代码字体表面（工具卡伪命令行、工具卡输出预览、审批卡命令文本）。既有 `session-preview.json` 保持零改动与原有默认行为。

### 9.1 夹具路径、离线验证与安全复验前置条件

- **新增独立夹具**：`crates/soxu-desktop/tests/fixtures/timeline-fonts-preview.json`（完全脱敏合成数据，不含真实可执行命令、真实主机名或用户路径）。
- **离线自动化复验口径**（不启动桌面程序、不连 Daemon、不读写任何偏好目录）：
  ```powershell
  pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo test -p soxu-desktop preview::tests --locked --jobs 2"
  ```
- **后续如需实机目视复验的前置条件与命令**（本单未做实机启动；以下条件**任一项无法确认即不得启动**）：
  1. 必须显式传入 `--preview-fixture crates/soxu-desktop/tests/fixtures/timeline-fonts-preview.json`（漏传会走普通启动路径并尝试连接 Daemon、读写真实应用数据目录）；
  2. 偏好目录必须隔离：要么**不设置** `SOXU_PREVIEW_APPDATA` 且确认 `LOCALAPPDATA` 未指向 Windows 历史约定目录 `%TEMP%\soxu-preview-r5\appdata`（进入纯内存 `data_dir = None` 模式），要么将 `SOXU_PREVIEW_APPDATA` 指向**本次新建、独占、绝对路径、不含 `..`、确认不与正常应用数据根重叠、且目标目录及全部父路径均无重解析点（符号链接 / 目录联接）**的一次性目录；
  3. 显式关闭帧日志环境变量 `SOXU_FRAME_LOG`（移除或设为 `0`），避免向外部路径写帧日志；
  4. 复验全程**不点击任何审批动作按钮**，仅核对时间线卡片展示与字体切换。

  前置目录核验与启动示例（PowerShell 7；目录不满足独占/非重叠/无重解析点时立即中止）：
  ```powershell
  # 1. 新建本次独占临时目录并核验目标与所有父路径均无重解析点，且不与正常数据根重叠
  $previewRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("soxu-preview-isolated-" + [guid]::NewGuid().ToString("N"))
  New-Item -ItemType Directory -Path $previewRoot -ErrorAction Stop | Out-Null
  $normalRoots = @($env:LOCALAPPDATA, $env:XDG_DATA_HOME) | Where-Object { $_ } | ForEach-Object { [System.IO.Path]::GetFullPath($_) }
  $cursor = [System.IO.Path]::GetFullPath($previewRoot)
  while ($cursor) {
    $item = Get-Item -LiteralPath $cursor -Force -ErrorAction Stop
    if ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) { throw "检测到重解析点，禁止启动：$cursor" }
    if ($normalRoots -contains $cursor) { throw "与正常应用数据根重叠，禁止启动：$cursor" }
    $parent = Split-Path -Parent $cursor
    if ($parent -eq $cursor) { break }
    $cursor = $parent
  }

  # 2. 显式绑定隔离环境变量并关闭 SOXU_FRAME_LOG，仅以 --preview-fixture 启动（切勿点击审批动作）
  $env:SOXU_PREVIEW_APPDATA = $previewRoot
  $env:SOXU_FRAME_LOG = "0"
  soxu-desktop --preview-fixture crates/soxu-desktop/tests/fixtures/timeline-fonts-preview.json
  ```

### 9.2 源码级隔离边界（区分离线路径与启动参数依赖）

1. **Daemon 与审批隔离（由显式 `--preview-fixture` 路径保证离线）**：
   - `crates/soxu-desktop/src/main.rs` 仅在显式 `--preview-fixture` 存在时于启动前读取只读 JSON 并注册 `PreviewTimeline` 全局；
   - `crates/soxu-desktop/src/shell/lifecycle.rs` 检测到 `PreviewTimeline` 后强制 `connection = None`，不调用 `start_daemon`，也不建立 WS/IPC 连接；
   - `TimelineView::approval_card`（`crates/soxu-desktop/src/timeline/view/approval_card.rs`）在 `target.audit.is_some()` 时会提前收拢为单行 `audit_row`，不会渲染审批命令代码块，因此验证 #407 审批命令文本表面必须构造 `audit: None` 的展开态展示数据；
   - 解析层 DTO（`crates/soxu-desktop/src/preview.rs`）启用 `#[serde(deny_unknown_fields)]`，严格校验行类型与目标匹配、`approval_id` 格式与唯一性及展示文本非空，拒绝注入 `high_risk`、`allow_session_permitted`、`audit` 或任何通用事件/RPC 字段，并固定 `high_risk = false`、`allow_session_permitted = false`（UI 层「本会话允许」保持禁用、无回调）；
   - 即便在壳层中误触审批按钮，`crates/soxu-desktop/src/shell/composer_events.rs` 的 `on_timeline_event` 首行因 `runtime.pending_approval` 为空直接拦截，次层 `crates/soxu-desktop/src/shell/requests_out.rs` 的 `send_request_with_context` 也因 `connection = None` 拒绝发包，不具备真实授权或命令执行能力。
2. **偏好目录隔离（取决于启动路径与环境变量，非无条件免疫）**：
   - `crates/soxu-desktop/src/shell/lifecycle.rs` 在 `isolated || explicit.is_some()` 分支下调用 `crates/soxu-desktop/src/shell/helpers.rs::preview_preferences_dir`；非预览启动且未设 `SOXU_PREVIEW_APPDATA` 时则会回落至 `offline_data_dir()`（本机真实应用数据目录）；
   - `preview_preferences_dir` 仅校验 `SOXU_PREVIEW_APPDATA` 为绝对路径且不含 `..` 父目录段（未设该变量且未命中 Windows 历史约定目录 `%TEMP%\soxu-preview-r5\appdata` 时返回 `None`，进入纯内存无落盘态）；该函数**本身不校验**目录是否与真实数据根重叠，也不检测符号链接/目录联接等重解析点；
   - 当 `data_dir` 非 `None` 时，启动阶段会执行 `shell.preferences.load()`（`shell/lifecycle.rs`），设置变更且离线时会执行 `self.preferences.try_persist()`（`crates/soxu-desktop/src/shell/snapshot_sync.rs`）写入 `<data_dir>/preferences.json`。因此必须严格遵守 §9.1 的前置目录核验，不能确认目录安全时不得启动。

### 9.3 类型化目标保留裁齐与显式预览预算

- **保留摘要行 ID 保留字校验**：`preview.rs` 直接使用共享常量 `RETENTION_SUMMARY_ROW_ID`（`u64::MAX`）校验所有夹具输入行 ID，拒绝任何使用该内部 ID 的行，确保超轮次裁剪生成的保留摘要行不会与夹具行 ID 冲突或继承任一夹具目标。
- **保留裁剪同步**：共享 `TimelineSnapshot::new_with_retention` 裁剪超限轮次/行时不会同步裁剪 `targets`，且共享 `TimelineSnapshot::estimated_bytes()` 仅统计轮次与行的估算字节，**不包含** `targets` 文本。`preview.rs` 在存在类型化目标时先以共享保留策略做确定性只读预演，并剔除所有已裁剪行对应的 `target`，保证最终快照只保留留存行的目标。
- **显式溢出安全预算（文本字节 + 工具行元素数双边界）**：
  - **文本字节预算**：`preview.rs` 在解析层独立强制总字节上限 `MAX_PREVIEW_TARGET_TEXT_BYTES = DEFAULT_RETENTION_MAX_BYTES / 8`（`1,048,576` 字节 = `1 MiB`，与共享 8 MiB 保留预算协调），覆盖夹具内全部类型化工具卡文本字段（`pseudo_lines`、`preview_lines`、`intent`、`summary`）与审批卡文本字段（`command`、`approval_id`、`tool_label`、`branch`、`warning`、`source`、`created_at`）的 UTF-8 字节累加；
  - **工具行元素总数上限**：与 `1 MiB` 文本字节预算独立计量，`preview.rs` 另对全夹具所有类型化工具卡的 `pseudo_lines` 与 `preview_lines` 施加累计元素数量上限 `MAX_PREVIEW_TOOL_LINES = 4,096`（空字符串元素同样计入，不改变普通合法夹具格式或 `1 MiB` UTF-8 文本预算口径）；
  - **拒绝行为**：两项累加均使用溢出安全算术（`checked_add`）；单条或跨行累计超限或触发算术溢出时，直接拒绝加载并返回夹具构建错误（`preview target text exceeds budget` / `preview target text budget overflow` / `preview tool line count exceeds limit` / `preview tool line count overflow`）。

### 9.4 局限与未覆盖项

- 本新增夹具的自动化验证仅包含离线解析校验、保留裁齐/预算边界测试，以及 `#[gpui::test]` 虚拟窗口下的行分派、`effective_code_family()` 字体族传递与禁用态断言；
- **不包含**实机桌面进程启动、Anode 探针或像素截图、操作系统真实字形渲染与缺失字体回退，也**不构成**人工桌面焦点、IME 输入或 DPI 缩放交互证据；
- 仅覆盖工具卡（伪命令行/输出预览）与审批卡（合成命令文本）两类只读展示数据，不支持也不开放通用事件回放、RPC 注入或真实审批执行。
