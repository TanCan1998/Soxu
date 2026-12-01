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

`crates/soxu-desktop/tests/window_chrome.rs`（11 项）：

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

## 9. 参考项目（padu `fbe97a3`）采用与不采用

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
