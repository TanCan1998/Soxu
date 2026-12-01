# 桌面窗口 chrome · 设计合同与令牌登记（#316，2026-12-01）

> 范围：`design-system/soxu/**`（令牌 + 规范）与本文档。**本 PR 不实现任何代码**，不触碰 `crates/soxu-desktop/**` 业务逻辑、`apps/mobile-web/**` 业务、协议与 `design-system/soxu/preview.html`。
> 配套规范：[`MASTER.md`](../../design-system/soxu/MASTER.md) §3.3 / §6.1、[`pages/01-desktop-workbench.md`](../../design-system/soxu/pages/01-desktop-workbench.md) §1.1 / §1.2 / §5.2 / §6。
> 上游 Issue：[#316](https://github.com/TanCan1998/Soxu/issues/316)（父史诗 #305）。

## 一、设计依据

### 1.1 缺陷事实（Issue #316 背景，实施前已复核）

| 事实 | 证据位置 |
| :--- | :--- |
| 主窗口以 `TitlebarOptions { appears_transparent: true }` 启动 | `crates/soxu-desktop/src/main.rs` |
| gpui-pre 的 Windows 后端在该选项下令 `hide_title_bar = true`，`WM_NCCALCSIZE` 把整个窗口变为客户区，系统不再绘制标题栏与非客户区按钮 | Issue #316「背景与证据」 |
| 因此当前顶栏既无最小化/最大化/关闭三键，也没有任何 `WindowControlArea`，窗口不能拖动、双击不最大化 | 同上 |
| 默认窗口用固定 `Bounds::centered(None, size(1120, 720), cx)`，不按显示器可见区钳制，`1280×720 @150%` 下纵向溢出 | 同上 + `docs/ops/PROGRESS.md` §2.2 |
| 设计系统此前只登记 `layout.macosTrafficLightsInset = 78px`，无 Windows/Linux 窗口控制几何、危险色、拖拽区与命中规则 | `tokens.json` / `MASTER.md` §6.1 |

### 1.2 设计原则映射

1. **平台度量优先**：OS 自有 chrome 的尺寸与留白由平台决定，设计系统只登记不改写（`sizing.windowControl*` 与既有 `layout.macosTrafficLightsInset = 78px` 同一原则）。
2. **即时反馈**：caption 三键 hover / pressed 为 `0ms` 即时态，是对 `motion.hoverDuration = 150ms` / `motion.pressDuration = 100ms` 的显式例外，理由写入 `MASTER.md` §3.3。
3. **颜色仅为语义保留**：关闭键的 `#C42B1C` / `#B02A1B` 是 OS caption 专属危险色，与应用内 `semantic.danger`（`#EF4444`）分离，且必须配纯白图标（对比度 ≥ 4.5:1）。
4. **零位移**：悬停只改背景与图标色，不改尺寸、不位移、不触发重排。
5. **可访问**：Windows 三键不入 Tab 序列（与系统 caption 一致，键盘路径为 `Alt + F4` / `Win + ↑` / `Win + ↓`）；Linux CSD 三键可 Tab + `Enter` / `Space`；每键具备 tooltip 与可访问名称。
6. **纯净界面铁律不被破坏**：三键是系统 chrome，不引入任何应用内彩色语义、角标或品牌元素。

### 1.3 与既有规范的关系

- `MASTER.md` §3.3 新增「OS 窗口 chrome 例外」条款（0ms、平台度量、Windows 不入 Tab、不复用 `semantic.danger`、禁用/焦点态）。
- `MASTER.md` §6.1 新增 4 条 `sizing.windowControl*` 令牌与一段平台度量说明（46×48 的来源、macOS 78px 先例）。
- `pages/01` §1.1 面板表新增「顶栏窗口控制簇」行（标题栏行同步改为两态居中口径）；新增 §1.2 完整章节（D1–D5，其中 §1.2.5 为 R3 修订后的两态居中）；§5.2 增补 3 条系统级快捷键；§6 anatomy 增补三键行；顶部 ASCII 图右上角补 `[—][□][✕]`。

### 1.4 D5 两态居中（R3 修订：原版断言几何不可行）

独立审核在 R3 指出：原 D5 的三条不变量（任意 `W ≥ 360` 真居中 / 间隙 `≥ 8` / 不重叠）**在几何上不可同时成立**，主控复核后采纳并修订 Issue 的 D5 与验收。本节同步修订后的规则。

**不可行区推导**：真居中要求 `center_x = W / 2`，且两侧同时留 `≥ 8px` 间隙，于是需同时满足

- `W / 2 − S / 2 ≥ L + 8` ⇒ `W ≥ 2L + S + 16`
- `W / 2 + S / 2 ≤ W − R − 8` ⇒ `W ≥ S + 2R + 16`

取 `W_true = max(2L + S + 16, S + 2R + 16)`。由于右簇 `R = D + 8 + 1 + 138 = 293px`（`D = 146` 的 4 键工具坞），真居中下界直接抬到 `922px`；`≥ 1024` 档的最小宽度 `1024px` 高于该下界，故该档恒可行，而 `640–1023` / `400–639` / `<400` 三档的最小宽度分别低于各自的 `W_true`（`842` / `634` / `558`），**因此窄档位不可能同时满足真居中与 `≥ 8px` 间隙**。这是原断言的错误，**不是实现妥协**；审核后续不得再把「窄窗等距居中」当作缺陷。

**参数（与实现任务书对齐，不得为公式美观改值）**：

| 参数 | 取值 | 构成 |
| :--- | :--- | :--- |
| `L`（左簇固定预留） | `212` / `86` / `44` | `12 + 32 + 6 + 36 + 6 + 120`（含胶囊）/ `12 + 32 + 6 + 36` / `12 + 32` |
| `D`（工具坞） | `146` / `108` | 4 键 `4×32 + 3×6` / `< 400` 三键 `3×32 + 2×6` |
| `R`（右簇合计） | `293` / `255` | `D + 8 + 1 + 138` |
| `S`（搜索偏好宽） | `320` / `240` / `32` | 触发条 / 触发条 / 图标键 |

左簇内容超长一律省略号截断，**不得**挤压搜索条。

**各档期望值**：

| 档位 | `L` | `S` | `R` | `W_true` | 真居中区间 | 其余 |
| :--- | :---: | :---: | :---: | :---: | :--- | :--- |
| `≥ 1024` | `212` | `320` | `293` | `922` | `922 – ∞` | — |
| `640 – 1023` | `86` | `240` | `293` | `842` | `842 – 1023` | `640 – 841` 等距居中 |
| `400 – 639` | `44` | `32` | `293` | `634` | `634 – 639` | `400 – 633` 等距居中 |
| `< 400` | `44` | `32` | `255` | `558` | 无（档位上限 `399 < 558`） | `360` 时 `g = 14.5` |

**两态定义**：`W ≥ W_true` 为真居中（`|center_x − W/2| ≤ 1px`）；`W < W_true` 为等距居中（`g = (W − L − S − R)/2 ≥ 8px`，`|g_left − g_right| ≤ 1px`）。两态均不得重叠，控制簇始终完整。

## 二、令牌清单与生成产物

### 2.1 新增令牌（逐字登记，未改名、未改值）

| 令牌键 | 值 | 用途 |
| :--- | :---: | :--- |
| `sizing.windowControlWidth` | `46px` | 单键宽度（Win11 caption 原生 46×32 平台度量） |
| `sizing.windowControlHeight` | `48px` | 单键高度，等于 `sizing.titlebarHeight`，整格可点 |
| `sizing.windowControlGlyph` | `12px` | 线性图标尺寸（1.75px 描边） |
| `sizing.windowControlGap` | `0px` | 三键间距：相连无缝 |
| `color.dark.interaction.windowCloseHover` | `#C42B1C` | 深色关闭键悬停底 |
| `color.dark.interaction.windowClosePressed` | `#B02A1B` | 深色关闭键按下底 |
| `color.light.interaction.windowCloseHover` | `#C42B1C` | 浅色关闭键悬停底 |
| `color.light.interaction.windowClosePressed` | `#B02A1B` | 浅色关闭键按下底 |

簇左 `1px` 分隔线**不单独建令牌**，复用 `color.<mode>.border.hairline`（`#1A1A1A`）。

### 2.2 生成物（由 `scripts/sync-design-tokens.mjs --write` 同批编译）

| 产物 | 新增内容 |
| :--- | :--- |
| `design-system/soxu/tokens.css` | `--soxu-size-window-control-{width,height,glyph,gap}`、`--soxu-interaction-window-close-{hover,pressed}`（深浅两段各一份） |
| `apps/mobile-web/src/tokens.generated.css` | 同上（与 tokens.css 逐字节同源） |
| `crates/soxu-desktop/src/theme/tokens.rs` | `sizing::WINDOW_CONTROL_{WIDTH,HEIGHT,GLYPH,GAP}_PX: f32`、`color::{dark,light}::INTERACTION_WINDOW_CLOSE_{HOVER,PRESSED}: u32`（`0xc42b1c` / `0xb02a1b`） |
| `design-system/soxu/preview.html` | 由 `pnpm run build:preview` 重新生成后提交：单文件内联 CSS 新增上述 8 条声明（差异 1 行，无手改、无结构重排） |

## 三、参考项目：采用与不采用

### 3.1 参考根与索引身份（读取边界如实声明）

- 参考根：`F:\workplace\Paseo\work\Soxu\.refs\padu`，HEAD `fbe97a3`（2026-11-17，`fix(release): retry create-dmg on interstitial mount race`）。**不是** `F:\workplace\padu`。
- AOCI 参考索引：`.refs/padu/aoci.code.txt`，本次实测 **1086 条 Entry**、1315 行、`sha256 = 10c0fa3aeab6714959cf48108ed8b9fcc887abb4698e1362024ce7f6885cdec4`。
  - **只做定向 Entry 读取**：`window_chrome.rs[AU7L]`（渲染自绘窗口装饰）与 `apps/desktop/src/app.rs` 相关 Entry（`background_work.rs` / `branches.rs` / `browse.rs` 等引用条目）。
  - **未做**参考仓库的全量 `aoci_overview` / Attestation，本文件**不声称**「已完成参考认知校验」。
  - Issue 提到的 `.agents/local/ui-program/reference-context.json` 在本工作树不存在（`.agents/local/` 被 `.gitignore` 排除，属本地文件），故索引身份为本次直接实测所得。
- CodeGraph：`.refs/padu/.codegraph`（Issue 声明 17,171 节点 / 61,175 边，本次未重新统计）**只读查询**，使用 `codegraph explore` 与 `codegraph node`；未 `init` / `index` / `sync`，未复制 `.codegraph` 到目标工作树。
- 参考源码：只读 `apps/desktop/src/app/window_chrome.rs`（全文 13,853 B）与 `apps/desktop/src/app.rs` 的窗口边界函数段（第 495–645 行）。未修改参考仓库任何文件、AOCI 正式资产或 CodeGraph 图。

### 3.2 采用点

| padu 位置（证据） | 采用内容 | Soxu 落点 |
| :--- | :--- | :--- |
| `window_chrome.rs::client_window_button` 内 `window_control_area(WindowControlArea::{Min,Max,Close})`，注释「Windows hit-tests the caption before it dispatches a mouse event… also what lets the maximize control show Windows 11's snap layouts on hover」 | 三键必须真实声明 `WindowControlArea`；snap layouts 是命中 `Max` 的系统副作用，不能用覆盖层伪造 | `pages/01` §1.2.3 |
| `render_client_window_controls` 的 Windows 分支：固定右侧 `[Minimize, Maximize, Close]`，注释「Windows keeps all three on the right, in this order, and has no per-user layout preference」 | 顺序 `最小化 → 最大化/还原 → 关闭`，关闭最右、贴右上角 | `pages/01` §1.2.1 |
| `client_window_button` 的 `Tooltip::text(label)`，标签取 `window.minimize` / `window.restore` / `window.maximize` / `menu.close_window` | 每键 tooltip 与可访问名称；还原态文案切换 | `pages/01` §1.2.3 |
| `activate_window_button`：`minimize_window()` / `zoom_window()` / `crate::platform::hide_window(window)` 三路分流 | 三键动作语义；关闭为立即关闭、无确认 | `pages/01` §1.2.3 |
| `client_window_button` 的 `enabled` 判定：`supported.minimize && window.is_minimizable()`、`supported.maximize && window.is_resizable()`、Close 恒可用 | 平台门控：`window_controls()` 为假时不渲染对应键；关闭键永不禁用 | `pages/01` §1.2.3 门控表 + 状态表 |
| `render_client_window_controls` 容器 `tab_group().tab_stop(false)` | 容器本身不入 Tab 序列（按键级差异见 §3.3） | `pages/01` §1.2.3 |
| Linux 分支读 `cx.button_layout()` / `WindowButtonLayout::linux_default()`，并按 `Decorations::Client` 才渲染 | Linux Server/Client 分流 + 读桌面按键偏好 | `pages/01` §1.2.3 门控表 |
| `app.rs::compute_default_window_bounds`：`0.90` / `0.88` 可见区比例、`.max(MIN.min(visible))` 钳制、`Bounds::centered_at(visible_bounds.center(), …)` | 默认窗口按可见区 90%/88% + MIN 钳制并居中（**归实施 PR**，见 §五 未覆盖项 1） | 本文档 + 实施 PR（D6） |
| `app.rs::clamp_window_bounds_to_display`：超屏/历史超大值回落默认、其余 `clamp` 到可见区 | 持久化窗口位置的钳制口径（本 Issue 非目标，仅登记为后续 Issue 的参考） | 本文档 §五 |

### 3.3 不采用项与理由

| padu 做法 | Soxu 不采用的理由 |
| :--- | :--- |
| 三键 `size(px(26.0)).rounded_full()` 圆键 + `gap(px(8.0))` + 容器 `px(px(10.0))` | Soxu 按平台度量取 `46×48`、`gap 0px`、相连整格、右侧无内边距；圆键与间隙会让三键看起来像应用内按钮，破坏「系统 chrome」心智，也低于 `touchHitMin = 44px` |
| 关闭键 hover 用 `theme.danger_soft`（应用内危险柔底） | 关闭键是 OS caption，使用 `windowCloseHover/Pressed`（`#C42B1C` / `#B02A1B`）+ 纯白图标；`semantic.danger` 保留给应用内拦截/打断/Diff 删除 |
| `CLIENT_FRAME_INSET = 10` + 自绘 1px 边框 + 圆角 + 阴影（`render_window_frame`） | Soxu 继续使用系统装饰（`appears_transparent` 不改、不做自绘边框/阴影/八向缩放手柄）；本 Issue 只补 caption 三键与拖拽区 |
| 三键 `tab_index(0).tab_stop(true)`（可 Tab 聚焦） | Windows 下三键 `tab_stop(false)`，与系统 caption 一致；可 Tab 聚焦仅限 Linux CSD |
| `focus_visible` 用 `theme.accent` 外描边 | Soxu 焦点环只出现在 Linux CSD，内缩 `1px` 且用 `border.focusRing`，不引入品牌色 |
| 图标用 `icon(icon_path, 14.0, …)` + `icons/*.svg` 资源管线 | Soxu 目标图标 `minus` / `square` / `copy` / `x` 取 `12px` + `1.75px` 描边（`windowControlGlyph`）；SVG 管线接入属实施 PR（见 §五 未覆盖项 3） |

## 四、验收口径

### 4.1 本 PR（设计合同）命令

```powershell
node scripts/sync-design-tokens.mjs --check
node scripts/verify-design-system.mjs
pwsh -NoProfile -File scripts/check-all.ps1
git diff --check
```

结果见 §4.3。

### 4.2 实施 PR（合同合入后）必须可断言的规范项

| 规范条目 | 可断言形式 |
| :--- | :--- |
| 三区居中（两态） | 每档取 `W ≥ W_true` 与 `W < W_true` 两个采样：前者断 `center_x == W/2 ±1px`；后者断 `g_left == g_right ±1px` 且 `g ≥ 8px`；建议采样 `1920 / 1024 / 922 / 841 / 640 / 634 / 633 / 400 / 360` |
| 控制簇完整 | 控制簇矩形 `width == 138px`、`right == window.width`、不被裁切、与工具坞/搜索矩形不相交 |
| 最小间距 | 等距居中态 `g ≥ 8px`；真居中态由 `W ≥ W_true` 保证两侧 `≥ 8px`；任意宽度 `≥ 360px` 不重叠 |
| 三键状态机 | 可用性（`window_controls()`）、最大化/还原图标切换、禁用 `opacity 0.45`、与 `reduce_motion` 无关（无过渡） |
| 拖拽区禁令 | 静态检查：`WindowControlArea::Drag` 所在元素的子树不含按钮/搜索触发条 |
| 窗口边界（D6） | 四组可见区（`1920×1040`、`1280×672`、`800×600`、`360×640`）下默认窗口不溢出、居中、尺寸符合 `min(1120, max(360, w×0.90))` / `min(720, max(480, h×0.88))` |

真机/截图类验收（Anode 后台 seat：三键可见、hover 红底、拖拽 ≥ 100px、双击最大化、关闭退出码 0、空转 5 分钟 CPU < 1%）由实施 PR 提供，本 PR 不含。

### 4.3 实测输出摘要

见 PR 正文「四条命令实测输出摘要」；命令均在目标工作树内、`CARGO_TARGET_DIR` 覆写为本工作树 `target` 后执行，未使用 `mise run`。

## 五、未覆盖项

1. **D6 窗口边界函数**：`compute_default_window_bounds` 等属实施 PR；本次仅在 §3.2 记录采用口径，未写入 `pages/01`（任务书的 9 处落点未包含 D6 章节）。
2. **`sizing.windowControlSeparator = 1px`**：Issue D1 表格中列出，但本合同的令牌清单为 8 条、不含该键；簇左分隔线映射到既有 `color.<mode>.border.hairline`（`#1A1A1A`）。如需独立令牌，走新的合同变更。
3. **SVG 图标资源管线**：`AssetSource` + `icons/*.svg` 未在本 PR 建立；当前 `crates/soxu-desktop` 用线性几何字形渲染图标（#306 现状），`minus` / `square` / `copy` / `x` 的接入属实施 PR，字形近似不视为合规实现。
4. **参考仓库全量认知校验未做**：仅定向读取 2 个文件的 Entry + 2 次 CodeGraph 查询，未做 `aoci_overview` / Attestation，故不声称完成参考认知校验。
5. **真机证据未做**：Windows snap layouts、关闭键红底、拖拽/双击最大化、CPU/工作集基线均由实施 PR 的 Anode seat 产出。
6. **关闭确认、窗口位置持久化**：Issue 明列为非目标，本合同同样不做规范承诺。

> `design-system/soxu/preview.html` **不属于**未覆盖项：它由 `pnpm run build:preview` 随令牌重新生成并提交（差异 1 行，两次构建 sha256 一致，`check-all` 跑完后无生成物漂移）。
