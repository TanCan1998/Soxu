# 顶栏窗口控制、拖拽区与窗口边界钳制（Soxu #316 实施记录）

> 交付分支：`feat/316-window-chrome`（基于 `origin/main` `7687517`，已吸收 #318 / #307）
> 实施范围：`crates/soxu-desktop/**`（窗口创建、标题栏三区、窗口控制簇、拖拽槽、边界钳制、单测）
> 设计合同：Issue #316 D1–D7（R3 修订）；令牌由合同 PR #317 生成，本 PR 未改动 `design-system/**`

## 1. 结论

| 项 | 结果 |
| :--- | :--- |
| 三键（最小化 / 最大化·还原 / 关闭） | 落地，`WindowControlArea::{Min, Max, Close}` + 系统 caption 命中，Win11 snap layouts 生效 |
| 图标 | 线性 `PathBuilder` 描边 1.75px（`minus` / `square` / `copy` / `x`），**未复用字符或 Emoji** |
| 悬停 / 按下 | 即时切换（0ms，无过渡）；关闭键 `#C42B1C` / `#B02A1B` + 白色图标 |
| tooltip | `最小化` / `最大化` / `还原` / `关闭`，延迟 400ms |
| 拖拽 | 仅标题栏非交互空白（左槽 / 右槽 / 簇前 8px 槽），按钮与搜索条上无拖拽祖先 |
| 双击标题栏 | 原生 `HTCAPTION` 最大化（实测通过） |
| 标题栏三区 | 两态居中（真居中 / 等距居中）+ 四档显隐，任意 `W ≥ 360` 不重叠不裁切 |
| 窗口边界 | 可见区 90% / 88% 钳制 + 居中，四组可见区实测不溢出（含 #316 原始缺陷 1280×672） |
| 门禁 | `cargo fmt` / `clippy -D warnings` / `cargo test -p soxu-desktop`（423 + 27）/ `scripts/check-all.ps1` 全绿 |
| 资源 | 空转 301.4s CPU 359ms（**0.119% 单核**，0.0075% 整机），私有内存 5 分钟仅 +76KB |

## 2. 平台事实与「动作分流」决策（关键实现约束）

`gpui-pre-windows 0.3.14` 的真实行为（`gpui-pre-windows-0.3.14/src/events.rs`）：

- `handle_hit_test_msg`：`WindowControlArea::Min → HTMINBUTTON`、`Max → HTMAXBUTTON`、`Close → HTCLOSE`、`Drag → HTCAPTION`；窗口不可缩放时 `Max` 退化为 `HTCAPTION`（点击变拖动）。
- `handle_nc_mouse_up_msg`：命中成对时**原生**执行 `ShowWindowAsync(SW_MINIMIZE)`、`SW_MAXIMIZE/SW_NORMAL`、`PostMessageW(WM_CLOSE)`，同时仍会把 `MouseDown/MouseUp` 派发给 GPUI。

由此推导出两条硬规则，直接决定本模块实现：

1. **Windows 上不得再绑 `on_click`**。否则最大化会被「系统切换 + 应用 `zoom_window()`」双触发抵消、关闭会重复投递 `WM_CLOSE`。因此 `WindowChromePlan::resolve(Windows).native_caption_actions == true`，点击处理器只在 Linux CSD 注册。
2. **悬停/按下仍可实现**，因为 `WM_NCMOUSEMOVE` / `WM_NCLBUTTONDOWN/UP` 会被转成 `PlatformInput` 派发（实测红底 hover 与按下态均可达）。

`on_hover` 每帧重算色板即可满足「即时切换」，但为避免逐帧重绘整个壳层，三键封装为独立实体 `WindowControls`（`Render` 只重绘 138px 簇），hover/pressed 只 `cx.notify()` 该实体；最大化图标靠 `cx.observe_window_bounds`（事件驱动，无定时器、无轮询）。

## 3. D1–D7 对照

| 条款 | 实现位置 | 落地方式 |
| :--- | :--- | :--- |
| D1 簇几何 | `ui/window_controls.rs`、`layout::chrome` | 46×48 单键、`GAP=0`、簇左 1px `border_hairline`、图标 12px/1.75px 描边、簇宽 `3 × 46 = 138` 贴右上角无右内边距 |
| D2 状态与语义色 | `visual_for`、`WindowControls::close_color` | 常态透明 + `text_secondary`；hover `interaction.hover`；pressed `interaction.pressed`；关闭键读 `color.{dark,light}.interaction.windowClose{Hover,Pressed}`（`#C42B1C`/`#B02A1B`）+ `white()` 图标；禁用 `opacity 0.45` + `CursorStyle::Arrow` |
| D3 可用性与无障碍 | `WindowButtonAvailability`、`WindowChromePlan` | `window_controls()` 为假不渲染；最大化还需 `is_resizable()`；Windows 三键 `tab_stop` 关闭，Linux CSD 开启并绑 `Enter`/`Space`；每键 tooltip + `element_id`；关闭走 `remove_window()`；单键 46×48 ≥ `touchHitMin` |
| D4 拖拽区 | `window_controls::drag_slot` | 三个槽位（左/右/簇前 8px）各自 `.id()`，**绝不包裹**按钮或搜索条；Windows `WindowControlArea::Drag`；Linux CSD `start_window_move()` + `click_is_stationary(dx,dy)`（< 3px）后 `zoom_window()` |
| D5 三区布局 | `layout::TitlebarLayout` + `views::render_titlebar` | 恒等式 `L + g_left + S + g_right + R == W`；两态居中；四档显隐 |
| D6 窗口边界 | `layout::compute_default_window_bounds`、`main.rs` | `min(default, max(min, visible × 比例))` 再被可见区上限夹一次；`primary_display().visible_bounds()` 输入，无显示器退回 `Bounds::centered` |
| D7 动效与资源 | 全局 | 无过渡、无定时器、无轮询；空转 5 分钟 CPU 0.119% 单核（红线段 ≤1%） |

### 3.1 窗口控制簇

- 簇内首元素是 1px 分隔线（`chrome::WINDOW_CONTROL_SEPARATOR_PX`），其后按固定顺序渲染三键。
- 图标由 `PathBuilder::stroke(1.75).with_style(StrokeOptions { line_cap: Round, line_join: Round })` 在 `canvas` 中描边；还原图标为「前框完整 + 后框只描上/右两段」的两枚叠方。
- `canvas` 的绘制颜色在 `render` 时捕获，因此 hover/pressed 通过实体状态驱动重绘（不是样式继承），保证 0ms 即时且颜色准确。

### 3.2 两态居中（几何必然，非实现选择）

```
L = 212 (≥1024) | 86 (640–1023) | 44 (<640)
D = 146 (≥400)  | 108 (<400，三键)
R = D + 8(拖拽槽) + 1(分隔线) + 138(控制簇)
S = 320 (≥1024) | 240 (640–1023) | 32 (图标键，<640)
W_true = max(2L + S + 16, S + 2R + 16)
W ≥ W_true  → 搜索中心 = W/2（±1px），左右间隙分别计算
W < W_true  → 左右等距居中，g = (W − L − S − R) / 2 ≥ 8px
```

| 档位 | `L` | `S` | `R` | `W_true` | 实测行为 |
| :--- | :-: | :-: | :-: | :-: | :--- |
| `≥1024` | 212 | 320 | 293 | 922 | 1024–2560 全真居中（单测逐 1px 扫过） |
| `640–1023` | 86 | 240 | 293 | 842 | `900` 真居中；`800`/`640` 等距（`g = 90.5` / `10.5`） |
| `400–639` | 44 | 32 | 293 | 634 | `400` 等距 `g = 15.5` |
| `<400` | 44 | 32 | 255 | 558 | `360` 等距 `g = 14.5`，工具坞折三键 |

`360.0 → 2560.0` 每 7px 与 `360 → 2560` 每 1px 的扫描断言：三区不重叠、可见间隙 ≥ 8px、三区严格铺满、控制簇恒 138 且贴右。

### 3.3 边界钳制

`compute_default_window_bounds(visible, default_w, default_h, min_w, min_h)`：

| 显示器可见区 | 期望窗口 | 实测 |
| :--- | :--- | :--- |
| 1920×1040 | 1120×720 | ✓ 居中，无溢出 |
| 1280×672 | 1120×591.36 | ✓ **修复 #316 原始缺陷**（旧实现固定 720 高，纵向溢出 48px） |
| 800×600 | 720×528 | ✓ |
| 360×640 | 360×563.2 | ✓ |
| 1280×672 且原点 `(1920,0)` | 同尺寸、`x ≥ 1920` | ✓ 多显示器不越界 |

## 4. 与 #307（#318）的合并

- `git merge origin/main`（`7687517`）**无文本冲突**，`main.rs` / `shell.rs` / `ui/mod.rs` 自动合并后语义核对通过：
  - `main.rs`：保留 #307 的 `gpui_component::init` + 三处 `sync_component_theme` 生效点，叠加本 PR 的 `compute_default_window_bounds`；
  - `shell.rs`：保留 #307 的 `WorkbenchShell::new(window, cx)` 签名、composer/timeline/requests 接线，叠加 `window_controls: Option<Entity<WindowControls>>`（首帧创建，因需 `Window` 读平台能力）与 `chrome_plan` 计算；
  - `ui/mod.rs`：保留 `commands` / `interrupt` / `session_runtime`，追加 `window_controls` 与再导出。
- 合并后 `cargo fmt --check`、`cargo check -p soxu-desktop`、`cargo test -p soxu-desktop`（423 单测 + 27 集成）、`scripts/check-all.ps1` 全绿。
- 主题取色复用既有单一真相源：三键读 `theme_state::current(cx).palette()`（即 #307 `sync_component_theme` 所同步的同一模式），**未引入第二套主题同步路径**；`theme/bridge.rs` 未改动。

## 5. 单测清单（不依赖 GUI）

`crates/soxu-desktop/src/layout.rs`（内置 5 项）：

1. `default_window_bounds_never_overflow_visible_area`（4 组可见区 + 窄于最小宽 + 多显示器非零原点）
2. `titlebar_two_state_centering_matrix`（真居中/等距居中 + 360 的 `g = 14.5`）
3. `titlebar_regions_stay_disjoint_from_360_to_2560`（每 1px 扫描）
4. `titlebar_visibility_follows_breakpoints`（品牌/胶囊/图标键/三键工具坞）
5. 既有 `WorkbenchGeometry` 相关 4 项保持绿

`crates/soxu-desktop/tests/window_chrome.rs`（12 项）：

| 测试 | 覆盖 |
| :--- | :--- |
| `default_bounds_fit_and_center_on_四_displays` | D6 尺寸公式 + 双轴居中 |
| `regression_1280x672_no_vertical_overflow` | #316 原始缺陷回归 |
| `titlebar_two_state_centering_matrix` | D5 两态矩阵（1920/1280/1120/1024/900 真居中；800/640/400/360 等距） |
| `titlebar_regions_disjoint_and_cluster_intact` | 三区不重叠 + 簇恒 138 + 总宽守恒 |
| `titlebar_reserved_widths_match_contract` | `W_true` = 922 / 842 / 634 / 558 |
| `availability_never_renders_unsupported_keys` | D3 可用性矩阵 |
| `maximize_glyph_switches_with_window_state` | 图标切换 + tooltip 文案 |
| `visual_state_machine` | D2 禁用 > 按下 > 悬停 > 常态 |
| `pressed_clears_after_release_outside_button` | **D2 返工回归**：键外松开必须清 `pressed`，回到 `Normal` |
| `platform_chrome_gating` | Windows / macOS / Linux CSD & SSD |
| `click_slop_threshold` | D4 双击判定 2.9/3.0px |
| `drag_slots_never_overlap_interactive_regions` | 拖拽槽与三簇/搜索不重叠 |

## 6. Anode 后台 seat 证据

环境：Anode seat session 4，1280×720@100%（起）/ 演示期切换 1920×1080、1120×720、800×600；
二进制先复制到 `%TEMP%\soxu-316-window-chrome\`（L-031），以 `--preview-fixture` 静态夹具启动（**全程无新增 TCP**，未触碰 `127.0.0.1:7698`）。

- 二进制 SHA-256：合并后 `FCBEE7ED4BC697645F4FAD77FDD3BFF781BB5DEE168DBA075630DD79ADA72AFC`（合并前 `7E64B40C…3EB15EB`）
- 启动器：`run-soxu.cmd`（`cmd /c`，退出码写入 `close-<tag>.log`）

### 6.1 视口矩阵（三键可见、无裁切、搜索居中）

| 视口 | 客户端尺寸 | 布局档位 | 观测 |
| :--- | :--- | :--- | :--- |
| 1920×1080 显示器 | 1120×720 | Wide | 品牌 + 胶囊；搜索 320 中心 = 560（±1）；三键贴右完整 |
| 1280×720 显示器 | 1120×591.36 | Wide | 同上，纵向不溢出（`36+599 = 635 < 672` 可见区） |
| 1120×720 显示器 | 1008×591.36 | Regular | 品牌显示、胶囊隐藏；搜索 240 真居中；三键完整 |
| 800×600 显示器 | 720×492.8 | Regular | 品牌显示；搜索 240 等距居中（`g = 81`）；三键完整 |
| 360×480（窗口缩放） | 360×480 | UltraCompact | 仅开关 + 搜索图标键；工具坞折三键（设置/右栏/更多）；三键完整、`g = 14.5` |

### 6.2 交互取证（1280×720，客户端原点 80,44）

| 动作 | 坐标（seat 像素） | 结果 |
| :--- | :--- | :--- |
| hover 关闭 | (1185, 60) | 底色 `#C42B1C` + 白 × + tooltip「关闭」 |
| hover 最小化 | (1093, 60) | `interaction.hover` 底 + tooltip「最小化」 |
| hover 最大化 | (1139, 60) | `interaction.hover` 底 + tooltip「最大化」 |
| 点击最大化 | (1139, 60) | 窗口最大化；图标切为「两枚叠方」；tooltip 变「还原」 |
| 点击还原 | (1211, 20) | 还原到 1136×599 外层；图标回「单方框」 |
| 点击最小化 | (1085, 60) | 窗口最小化（seat 仅剩其他应用） |
| 还原窗口 | `seat_window restore` | 恢复原位置与尺寸 |
| 拖拽 | (350,60) → (470,160) | 窗口位移 +139 / +105（≥100px） |
| 双击标题栏空白 | (500, 162) ×2 | 最大化（`HTCAPTION` 原生） |
| 关闭 | 还原态 (1185,60) / 最大化态 (1257,22) | 进程退出，退出码 0 |

### 6.3 关闭与残留

10 次启动全部以「点击关闭键」退出，`close-*.log` 均为 `exitCode=0`；关闭后 `Get-Process soxu-desktop` 计数为 0（无残留进程、无僵尸窗口）。

## 7. 资源采样

`scripts/collect-runtime-metrics.ps1 -ProcessId <pid> -SampleCount 31 -IntervalMilliseconds 10000 -Json`（空转 301.4s，指针移出窗口）：

| 指标 | 值 |
| :--- | :--- |
| CPU 时间 | 359ms / 301.4s = **0.119%（单核）**，0.0075%（16 核整机） |
| 工作集 | min 34,648,064 B / mean 38,325,611 B / max 60,268,544 B（峰值在启动阶段） |
| 私有内存 | mean 37,869,238 B，5 分钟内 delta **+77,824 B**（无泄漏趋势） |
| 句柄 / 线程 | 598–606 / 34–36 |
| 采样缺测 | 0/31 |

结论：满足 D7「静态空态 5 分钟 CPU 均值 < 1%」；静态空态不产生持续重绘。

## 8. 偏差、未覆盖与需要主控裁决项

1. **`sizing.windowControlSeparator` 未在合同令牌中生成**：`crates/soxu-desktop/src/theme/tokens.rs` 只有 `windowControl_{Width,Height,Glyph,Gap}`。本 PR 不修改生成物（禁改），改用 `layout::chrome::WINDOW_CONTROL_SEPARATOR_PX = 1.0` 并在 PR 中登记；建议后续令牌 PR 补该令牌，届时替换为 `sizing::WINDOW_CONTROL_SEPARATOR_PX`。
2. **`Palette` 无 windowClose 字段**：`theme/gpui_colors.rs` 不在 Owned Paths，故三键危险色直接读 `tokens::color::{dark,light}::INTERACTION_WINDOW_CLOSE_{HOVER,PRESSED}`（`solid_hsla`），未新增第二套颜色层。
3. **主题过渡期间的取色**：壳层骨架用 340ms 混合色板，而窗口控制簇立即取目标模式色。这是有意为之——OS chrome 不应与应用内容一起淡入淡出（D2「即时切换 0ms」），已在代码注释与本文件说明。
4. **macOS 位置**：`appears_transparent`、`traffic_light_position`、`macosTrafficLightsInset = 78px` 未改动；78px 从几何宽度中先扣除，因此 macOS 上搜索结果居中于「剩余区域」而非整窗（Windows/Linux 无此扣除）。
5. **截图 SHA-256 无法产出**：Anode MCP 截图以会话内图像返回，不在本机落盘，故无法给出截图文件哈希。已改为登记二进制 SHA-256、seat 坐标、按键序列、启动命令与 10 份退出码日志作为可复核证据；如需截图哈希，请主控确认落盘方式。
6. **Linux CSD 与 macOS 仅有代码与单测覆盖**，本机（Windows seat）无法做该两平台的实物取证：`start_window_move` / Tab 聚焦 / CSD 门控均按 `WindowChromePlan` 纯函数单测断言。
7. **窗口位置/尺寸持久化、关闭前草稿确认**：按 Issue 非目标未实现。
8. **Anode 视口 `360×640`**：`seat_display` 最小宽为 640，故该档改用「窗口缩放到 360×480 客户端」等价覆盖（布局分支一致，均为 `UltraCompact`）。

## 9. 返工（审核 REQUEST-CHANGES 后逐项处置）

### 9.1 阻断修复：D2 pressed 粘滞

**根因**：`gpui-pre-0.3.14/src/elements/div.rs:215` 的 `OnMouseUp` 只在 `hitbox.is_hovered(window)` 为真时回调。指针在键上按下、移出后再松开时，常规 `on_mouse_up` 不会触发，旧实现只清了 `hovered`，`pressed` 永久残留——按钮停在 `interaction_pressed`，关闭键长期 `#B02A1B` 红底 + 白 ×。

**修复**（只取一种，未叠加）：新增 `.on_mouse_up_out(MouseButton::Left, …)`（`div.rs:283/1017`）清 `pressed` 并 `cx.notify()`；`on_hover(false)` **不**清 `pressed`（保持系统 caption「按住拖出仍为按下态」的语义）。

**结构改进**：指针状态收敛为纯值类型 `PointerState { hovered, pressed }` + `hover/press/release/visual` 四个方法，成为三键的唯一状态真相源，可在无窗口环境单测。

**回归用例**（`tests/window_chrome.rs::pressed_clears_after_release_outside_button`）：

```text
hover(true) → press      → visual == Pressed
hover(false)             → visual 仍 == Pressed   // 按住移出不得提前清除
release(outside=true)    → pressed == None 且 visual == Normal
release 重复调用          → 幂等，仍 == Normal
键内松开路径             → visual == Hover → hover(false) → Normal
```

**Anode 实物 A/B（seat 1280×720@100%，真实指针事件，`anode shot` 落盘）**：

| 项 | 复现步骤 | 截图 SHA-256 |
| :--- | :--- | :--- |
| 修复前对照构建 `E2A0AF37…`（仅删除 `on_mouse_up_out` 绑定） | 在最小化键上按下 → 指针移到中栏 → 键外松开 → 指针移出窗口 | `BACA2A0F654B22679608FD95D0D1BA2697E089A087CBBC98636DCD3BDEB7EEF9`（**最小化键粘滞在按下态**） |
| 修复后 `AE11D9A3…` | 同上 | `E6B0D8FA7CB480FA2A6DC9819AFB154A68BFADCF5C54F9B15638BF4171486091`（**三键均回 Normal**） |
| 按下态参考 | 在关闭键上按住不放 | `532C0F12037318FD0D0246153611A93D427A2D6CE38C91D159B921CECFD4741B`（`#B02A1B` 红底 + 白 ×） |

复现脚本（seat 内真实 `mouse_event`，与 Anode 自身输入同源）：

```powershell
# press-out-minimize.ps1（指针在最小化键按下 → 移到中栏 → 键外松开 → 指针移出窗口）
Add-Type -Namespace Seat -Name Native3 -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y); [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, System.IntPtr dwExtraInfo);'
[Seat.Native3]::SetCursorPos(1085, 60)
[Seat.Native3]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero)   # LEFTDOWN
[Seat.Native3]::SetCursorPos(640, 320)
[Seat.Native3]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)   # LEFTUP（键外松开）
[Seat.Native3]::SetCursorPos(640, 700)                          # 移出窗口，排除 hover 干扰
```

无头重跑：`anode run cmd.exe /c run-soxu.cmd <tag>` → `anode exec -- powershell.exe -File press-out-minimize.ps1` → `anode shot`。

### 9.2 同批采纳的低成本项

1. **去掉非测试 `expect`**：`WorkbenchShell::new(window, cx)` 已持 `&mut Window`，窗口控制簇改为 `new` 内创建，字段从 `Option<Entity<WindowControls>>` 改为 `Entity<WindowControls>`，删除首帧 `if is_none()` 与 `expect("首帧已创建窗口控制簇")`；`render` 只做 `clone()` + 每帧重算平台计划。
2. **Windows 三键指针改为锐头**：`pointer_cursor = if !enabled || plan.native_caption_actions { Arrow } else { PointingHand }`——Windows 走系统 caption 语义（箭头），Linux CSD 自绘装饰保留手型，禁用态统一箭头。
3. **`⋯` 按钮尺寸去硬编码**：`layout::chrome` 新增 `TITLEBAR_BUTTON_PX (32)` / `TITLEBAR_BUTTON_GAP_PX (6)`，并由此推导 `TOOL_DOCK_WIDTH_PX (4×32+3×6=146)`、`TOOL_DOCK_COMPACT_WIDTH_PX (3×32+2×6=108)`、`LEFT_WIDTH_TOGGLE_ONLY_PX (44)`、`LEFT_WIDTH_BRAND_ONLY_PX (86)`、`LEFT_WIDTH_FULL_PX (212)`；`views.rs` 的 `⋯` 按钮改用 `chrome::TITLEBAR_BUTTON_PX`。令牌一旦变更，右簇恒等式 `R = D + 8 + 1 + 138` 与左簇预留仍自动保持一致（`titlebar_reserved_widths_match_contract` 锁定具体数值）。

### 9.3 只记录、本 PR 不修（审核指定）

1. **`ButtonVisual::Disabled` 当前不可达**：`visible_buttons()` 已过滤不可用键，故 `visual_for(!enabled, …)` 不会在真实渲染中命中。保留理由：`PointerState::visual` 是公共纯函数契约，D2 确实定义了禁用态（`opacity 0.45` + 箭头），未来可能改为「渲染但禁用」；单测锁定其优先级（禁用 > 按下 > 悬停 > 常态）。若确认永不渲染禁用键，可在独立 PR 删除该分支。
2. **Linux CSD 双击可能连续触发两次 `zoom_window()`**：`on_mouse_down → start_window_move()` 与 `on_click` 的「位移 < 3px → `zoom_window()`」在真实双击下可能各触发一次（两次 `zoom_window()` = 最大化后立刻还原）。取舍：本机（Windows）走 `HTCAPTION` 原生路径不受影响；Linux CSD 需真机复测后再决定「抑制第二次」还是「改用 `click_count == 2` 判定」，本 PR 不在无法取证的平台上盲改，登记为后续 Linux 专属任务。
3. **无 `aria_label`**：三键目前只有 `element_id` + tooltip 文案；GPUI 无障碍标签体系归 #309 统一接入，本 PR 不引入私有 a11y 方案。
4. **截图与二进制未纳入仓库导致 SHA 不可交叉复算**：证据文件（`pressed-hold.png` / `prefix-stuck-pressed.png` / `fixed-after-out-release.png` 与 `%TEMP%` 下的二进制副本）均为一次性产物，仓库不含二进制资产。替代口径：PR 与本文登记「二进制 SHA-256 + 截图 SHA-256 + 复现脚本全文 + `anode 0.11.4` + seat `1280×720@100%` + 坐标序列」，复算口径是**行为可复现**（像素哈希会因光标、时钟、任务栏图标等屏上元素变化而不同）。

## 10. 参考项目（padu `fbe97a3`）采用与不采用

复用其既有 AOCI（`F:\workplace\Paseo\work\Soxu\.refs\padu\aoci.code.txt`，定向读取窗口 chrome 相关 Entry）与 `.codegraph`（只读，未复制、未重建）。

| 项 | 结论 |
| :--- | :--- |
| `WindowControlArea` 命中 + snap layouts | **采用** |
| 动作分流（Windows 交系统、CSD 自己调用） | **采用**，并据 gpui-pre 源码确认「不得再绑 `on_click`」 |
| tooltip + 可访问名称 | **采用**（每键 tooltip + `element_id`） |
| 可见区 90% / 88% + MIN 钳制 + 居中 | **采用**（纯函数化，比 padu 的 `clamp_window_bounds_to_display` 更易测） |
| `tab_stop(true)` on Windows | **不采用**（与系统 chrome 一致，Windows 三键不进入 Tab 序列） |
| 26px 圆键 / `danger_soft` | **不采用**（改用 46×48 平台度量 + `#C42B1C`） |
| CSD 10px 边框与自绘阴影 | **不采用**（不在 #316 范围，保持现有窗口装饰） |

