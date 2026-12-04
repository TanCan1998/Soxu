# Soxu 桌面端 GUI 重设计方案：独立 `crates/soxu-ui` 自定义 GPUI 组件架构（2026-12-04）

> **状态**：已拍板（关联 `ADR-015` / 追踪 Issue `#337` / Wave 1 实施 Issue `#338`）  
> **适用范围**：`crates/soxu-ui`（新建纯组件库）与 `crates/soxu-desktop`（GPUI 桌面工作台）  
> **唯一设计真相源**：`design-system/soxu/MASTER.md`、`design-system/soxu/tokens.json`、`design-system/soxu/pages/01..07`  
> **参考项目**：`arke`（`gpui-pre =0.3.14`，独立 `crates/ui` 组件库）与 `padu`（`.refs/padu` @ `fbe97a38`，`apps/desktop/src/ui` + `input.rs`）

---

## 1. 背景与已冻结输入

### 1.1 实机基线暴露的结构性问题

在 `#309` 改前基线取证（`docs/dev/desktop-preview-qa-baseline-2026-12-02.md`，`e3af5b8`，四视口 × 四模式共 33 张 PNG + sidecar）中，真实交互链暴露出 6 条可稳定复现的实机缺陷：

| 编号 | 实机现象 | 暴露的架构根因 |
| :--- | :--- | :--- |
| **F1** | Daemon 重连成功后，输入舱上方红色「守护进程未连接」告警滞留不清除 | 提示态缓存在子组件局部字段中，未从全局 `DaemonStatus` 单一事实源派生 |
| **F2** | 宽断点（1280×720 / 1120×720）下时间线文本左缘被左栏边界裁切 | 壳层统一拼装四栏几何与内容测量滞后，阅读列宽度与内边距依赖局部 `on_prepaint` 补丁 |
| **F3** | 设置弹窗「外观与主题」键值行错行，控件与相邻标签重叠 | 缺少标准化 `SettingRow`（弹性左侧标签 + 固定右侧控件）与 `label_scope` 无障碍作用域 |
| **F4** | 「脚本」页签过滤框在未选中工作区、未连接 Daemon 时预填 `paseo.json` | 过滤框混用了静态提示文本与编辑缓冲区初始值，缺少严格隔离的 `TextInput` 控件 |
| **F5** | 「终端」页签点击两次无响应，既不切换也不显示禁用态反馈 | 页签栏无统一的 `disabled` + `aria-disabled` + 原因 Tooltip 契约，拦截点击后静默失败 |
| **F6** | 未连接状态下点击右栏「刷新」无 loading、无 Toast、无任何可见反馈 | 动作缺少统一的用户反馈闭环（Toast / 内联状态），交互点各自散落 |

此外，原设计存在三处基础设施缺口：
1. **双轨皮肤维护成本**：全仓仅 3 处使用 `gpui-component 0.11.0`（`Textarea`/`TextareaState`、`ScrollableElement`、`ElementExt::on_prepaint`），却被迫维持 `theme/bridge.rs` 同步第二套全局主题状态，且被锁定在依赖版本号上。
2. **复用控件空心化与字符图标占位**：`crates/soxu-desktop/src/ui/widgets.rs` 仅 352 行裸函数，以 Unicode 字符替代矢量图标；缺少统一的 `Button`、`Switch`、`Checkbox`、`Segmented`、`Dialog`、`Menu`/`Dropdown`、`Tooltip`、`OverlayScrollbar`、`Splitter`、`ShortcutRecorder`、`HoverExpandDock` 与全量无障碍树节点（启动期报 `a11y: focused element ... has no accessibility node`）。
3. **单一巨型根视图整树重绘与缺少帧调度层**：`WorkbenchShell`（3,036 行）承载全量树拼装，全仓仅 6 个 `impl Render`，未使用 `Entity::cached` 隔离未变子树，也缺少原生高刷 `FrameClock` / `SpringAnimation` 与帧耗时探针。

### 1.2 已冻结前提与约束

- **工作区注册与无会话 Diff 已合入主线**：`#322`（`OpenWorkspace` / `ForgetWorkspace`）与 `#332`（`session_id=""` 工作区级 Diff）已分别于 `cd1492a`（PR `#328`）与 `ef94720` 合入 `main`，重设计可直接消费真实项目/工作区与 Diff 能力。
- **硬约束（非目标）**：
  - 不改 `crates/soxu-protocol` 线缆格式、`crates/soxu-daemon` 服务端语义或 `apps/mobile-web` PWA；
  - 不迁移 `bezel-gpui`（继续使用原生 `gpui-pre =0.3.14` + `gpui-pre-platform =0.3.14`），不引入 `third_party` 源码 fork 或平台 patch；
  - 不改 `design-system/soxu/tokens.json` 色值与几何值（仅允许将 Rust 编译目标路径迁往 `crates/soxu-ui/src/theme/tokens.rs`）。

---

## 2. 已拍板的核心架构决策

1. **新建零业务依赖的独立 workspace crate `crates/soxu-ui`（对标 `arke-ui`）**：
   - `crates/soxu-ui` 只依赖 `gpui`（`gpui-pre =0.3.14`）及纯基础工具 crate（如 `unicode-segmentation`、`serde`、`parking_lot` 等）；
   - **严禁**反向依赖 `soxu-protocol`、`soxu-core`、`soxu-daemon`、`soxu-git`、`soxu-drivers`、`soxu-magpie` 或 `soxu-desktop`；
   - 由 `soxu-desktop` 单向依赖 `soxu-ui`，并在 `crates/soxu-desktop/src/theme/mod.rs` 对 `soxu_ui::theme::tokens` 做薄层重导出，保护现有模块引用平稳过渡。
2. **一步到位彻底移除 `gpui-component` 与 `theme/bridge.rs`**：
   - 在 Wave 1 首波即从根 `Cargo.toml` 与 `crates/soxu-desktop/Cargo.toml` 删除 `gpui-component`；
   - 删除 `crates/soxu-desktop/src/theme/bridge.rs` 与 `gpui_component::init` / `Theme::change` 等双轨调用；
   - 以 `soxu_ui::text_input::TextInput`（单行）、`soxu_ui::text_editor::TextEditor`（多行）、`soxu_ui::scrollbar::OverlayScrollbar`、`soxu_ui::measure::PrepaintMeasure` 全面接管全部职责。
3. **只渲染变动的组件（`Entity::cached` + 分域 Store）**：
   - 保留已充分单测的 `WorkbenchState` + `ActionBus` 单点归约模型与纯逻辑层；
   - 将巨型 `WorkbenchShell` 拆分为 8 个职责单一的 GPUI `Entity` 加上微服务叶节点（如 Spinner/脉冲指示器），在父视图中以 **`Entity::cached(StyleRefinement)`** 挂载并按分域 Store 精准 `cx.observe`；**禁止调用 `window.refresh()` 击穿全窗缓存**。
4. **前台动效原生高刷流畅运行（90Hz / 120Hz / 144Hz+，极端压力保底 ≥ 60Hz）**：
   - 绝不以“全局限死 15–30fps”牺牲视觉流畅度；通过 **`Entity::cached` 子树隔离 + 微型叶节点** 把单帧重绘成本压至极低（目标 `< 2–4ms`），让过渡、弹簧物理、面板滑动与前台 Spinner 跑满显示器原生 VSync；仅在无动画/无租约/后台窗口时自动停表实现 **闲置 0 重绘**。

---

## 3. `arke` + `padu` 源码级架构融合与原生 API 核验

### 3.1 取精去芜融合对照表

| 架构域 | 吸收自 `arke`（`crates/ui` + `crates/app`） | 吸收自 `padu`（`apps/desktop/src/ui` + `input.rs`） | Soxu 落地规范 |
| :--- | :--- | :--- | :--- |
| **Crate 边界与组件签名** | `arke-ui` 零业务知识，`RenderOnce` + `Styled`（`StyleRefinement`）+ `into_div()` 逃生口 | `window.use_keyed_state` 稳定持久化 `FocusHandle`；`Button` 原生支持 `leading` / `trailing` / `kbd` 徽标 | `#[derive(IntoElement)]` + `RenderOnce` + `Styled`，所有组件显式接收 `id`、props、`disabled`、`tooltip` 与回调 |
| **局部重绘与缓存边界** | `redraw.rs` 分域 Store 精准 `cx.observe` + `drawing(id)` 渲染次数统计回归门禁 | 主工作台四栏与导航轨全部通过 `Entity::cached(StyleRefinement)` 挂载，侧栏滑动仅改外层裁剪盒宽、内层保持恒定内容宽（零重排） | `soxu-desktop` 各核心区域用 `Entity::cached(...)` 挂载 + 分域 `cx.observe` + `redraw` 渲染计数单测；禁止调用 `window.refresh()` |
| **缩放、图标与微交互** | `assets::Icon` 强类型枚举 + 编译期内嵌 SVG `AssetSource`；`press_guard` 失焦防卡死 | `sp(px)`（UI 铬层缩放）与 `px()`（内容表面与 OS chrome 定宽）隔离；`ActivationExt` 仅响应裸 `Enter`/`Space` | Lucide 1.75px SVG + `SoxuAssets`；Hover 预留 1px 透明边保证零布局抖动；`HoverExpandDock`（40ms 入/160ms 出） |
| **无障碍（A11y）体系** | `a11y::sync(window)`（`window.is_a11y_active()` 惰性构建）、`A11yExt`、`label_scope`/`described_scope` | 控件默认声明 `role`、`aria_label`、`aria_toggled`、`aria_expanded` 与统一 `focus_visible` 环 | 根视图首行调用 `soxu_ui::a11y::sync(window)`；交互控件默认带 `Role` 与 `focus_visible` |
| **高刷帧调度与动效** | 分级时长/缓动、`Cue` 瞬态线索、`Leaving` 退场幽灵 + `inert` 遮罩、`Switch` `LAST_TOGGLE`、`ARKE_FRAME_LOG` 零开销帧探针 | 共享租约时钟（无租约自动停表）+ `WidthTween` 手动面板宽度缓动（不触发重挂载、支持中途反向） | 原生 `SpringAnimation` / `Animation` + `FrameClock`（跟随显示器 90–144Hz+ VSync，极端 CPU 压力保底 ≥ 60Hz，无租约/后台自动停表）+ `SOXU_FRAME_LOG` |
| **滚动条与嵌套滚动** | `scrollbar::nested` 捕获阶段记录偏移，仅消费增量时 `stop_propagation()` | `OverlayScrollbar` 单 `canvas` quad（滚动显形 → `HOLD 900ms` → `FADE 350ms`，纯几何可单测） | 融合为 `OverlayScrollbar` + `contain_scroll` / `contain_horizontal_scroll`（含 `Shift+滚轮`） |
| **分栏拖拽器（Splitter）** | 捕获期起拖、仅拖拽期间挂全窗监听、`on_mouse_up_out` + 失焦兜底、双击重置 | —— | `soxu_ui::splitter::Splitter`，支持左/右栏拖拽与双击复位 |
| **弹层与文本输入** | 物理屏工作区钳制翻转；`TextInput` UTF-16 `EntityInputHandler` + IME 定位 + 右键编辑菜单 | 原生 `deferred(anchored(...))` + `on_mouse_down_out` + 2-frame 取焦 + `Menu > TextInput`；多行 `ComposerInput` 与两段 `Esc` | 自研 `Popup/Menu` + 单行 `TextInput` + 多行 `TextEditor`（均含右键编辑菜单、IME 护栏与 `ShapedLine` 缓存） |

### 3.2 原生 `gpui-pre =0.3.14` 帧率、缓存与交互 API 核验

> 严格依据本地 `gpui-pre-0.3.14` 与 `gpui-pre-windows-0.3.14` 源码核实（`REVIEW-TEMPLATE.md` §3）：

**已核实原生能力**：
- **VSync 刷新率**：Windows 底层 `gpui-pre-windows-0.3.14/src/vsync.rs:31-40` 使用 `DwmFlush()` 驱动 VSync，**天然跟随显示器原生刷新率（90Hz / 120Hz / 144Hz / 165Hz+）**；
- **局部子树缓存**：`Entity::cached(StyleRefinement)`（`src/view.rs:258`）在 `prepaint_view`（`src/view.rs:544-560`）与 `paint_view`（`src/view.rs:631-643`）校验 `bounds / content_mask / text_style / opacity / !dirty_views.contains / !window.refreshing`，命中即直接 `reuse_prepaint` + `reuse_paint` 跳过整棵子树重建；
- **原生动画与物理弹簧**：`Animation::new`、`Animation::repeat_synced`、`Animation::with_max_fps`（`src/elements/animation.rs:13-75`）与 **`SpringAnimation` / `AnimationExt::with_spring`**（`src/elements/animation.rs:132-160, 235-310`，自带位置与速度继承、支持 `cx.reduce_motion()`）；
- **无障碍、焦控与事件**：`App::reduce_motion`、`Window::use_keyed_state`、`Window::is_a11y_active`、`Div::on_mouse_down_out` / `on_mouse_up_out`、`tab_index` / `tab_stop` / `tab_group`、`focus_visible`、`role` / `aria_*` / `a11y_synthetic_children` / `on_a11y_action`、`deferred`、`anchored`、`canvas`、`EntityInputHandler`。

**`arke` 私有 Patch 禁区（禁止照搬，须采用原生替代）**：
1. `WindowKind::AnchoredPopup` → 改用原生 `deferred(anchored(...))` + 窗口 bounds 钳制；
2. `InteractiveElement::on_focused_bounds` → 改用容器聚焦事件 + `ScrollHandle::scroll_to_item` 或 `canvas` prepaint 检查 `focus_handle.is_focused(window)` 滚动入视口；
3. `a11y_key` / `a11y_parent` → 使用原生 `Role::TreeItem` + `aria_label`；
4. `TestWindow::simulate_a11y_activation` → 单测以 `TestAppContext` 验证点击、Tab/Enter/Space 激活、状态投影与 `redraw::drawing` 渲染次数断言。

### 3.3 高刷流畅动效与 CPU 自适应分级规则

| 层级 | 覆盖场景 | 帧率策略 | 低 CPU 保障机制 |
| :--- | :--- | :--- | :--- |
| **Tier 1 · 前台交互动效** | 面板滑出（`220ms`）、`Cmd+K`/Dialog/Menu 入退场（`80–220ms`）、`HoverExpandDock`（40ms/160ms）、开关/分段指示器、`SpringAnimation` 弹簧交互、主题色阶过渡、滚动惯性 | **原生满 VSync（90Hz / 120Hz / 144Hz+，不限帧）** | 外层裁剪 + 内层 `Entity::cached` 零重排；单帧目标 CPU `< 4ms` |
| **Tier 2 · 前台循环动画** | 运行中 Spinner、呼吸脉冲点、`LiveSteps` 进度脉冲 | **默认原生 VSync（不限至 15–30Hz）**；极端 CPU 压力时温和步进且 **保底 ≥ 60Hz** | 循环动画隔离为 **微型独立叶 `Entity`**（仅重绘几十像素矢量图），经共享 `FrameClock`（300ms 租约）驱动；无租约或窗口最小化/非激活自动停表 |
| **Tier 3 · 数据流文本合批** | SSE 流式吐字、PTY 终端刷屏 | 数据合批上限 `80–120ms`（轮次结束立即 flush） | 避免逐字触发 DirectWrite 重塑形；文本行通过 `ShapedLine` 缓存与虚拟化渲染 |
| **Tier 4 · 无障碍与例外** | 系统/偏好开启 `reduce_motion`；OS 窗口控制三键 | **`0ms` 即时终态**（零帧调度） | `App::reduce_motion()` 跳过中间帧；OS 三键遵循 `MASTER.md` §3.3 `0ms` 例外 |

> **CPU 压力自适应原则**：`FrameProbe` 持续测量单帧 UI CPU 耗时滑动均值。仅当连续多帧逼近刷新周期预算（如 `> 10ms`）时，允许非关键循环指示器退回 **60Hz 保底档**（仍保证肉眼顺滑、绝不跌入 15–30Hz 卡顿区间），**永远优先保障用户输入键入、指针响应与滚动的 90Hz+ 流畅度**。

---

## 4. `crates/soxu-ui` 模块结构与核心契约

```text
crates/soxu-ui/
├─ Cargo.toml                  # 仅依赖 gpui(=0.3.14), serde, unicode-segmentation, parking_lot 等纯基础 crate
├─ assets/icons/*.svg          # Lucide 1.75px 线性 SVG 图标集
└─ src/
   ├─ lib.rs                   # 公共导出与 `init(cx)`（集中注册键位绑定与资源源）
   ├─ theme/
   │  ├─ mod.rs                # sp() / px() / 字体预设解析
   │  ├─ tokens.rs             # 由 `node scripts/sync-design-tokens.mjs --write` 自动生成（禁止手改）
   │  ├─ palette.rs            # Palette（深/浅双色板映射 + `lerp` 过渡）
   │  └─ state.rs              # ThemeState（Dark / Light / System）
   ├─ assets.rs                # SoxuAssets (AssetSource) + Icon 强类型枚举
   ├─ a11y.rs                  # sync(window) / active() / A11yExt / label_scope / described_scope
   ├─ keynav.rs                # KeyStop / ActivationExt / step_within（模态焦点闭环）
   ├─ press.rs                 # is_double_click / 失焦与双路径按压防粘滞辅助
   ├─ motion.rs                # FrameClock（高刷 VSync+租约+后台暂停+≥60Hz 保底）/ Spring / WidthTween / Cue / Leaving / inert
   ├─ frame_probe.rs           # SOXU_FRAME_LOG=<file> 零开销帧探针 + 单帧 CPU 滑动统计
   ├─ redraw.rs                # 局部重绘计数辅助（#[cfg(test)] 验证未变缓存视图 0 重绘）
   ├─ measure.rs               # PrepaintMeasure（canvas 测量容器可用 bounds）
   ├─ scrollbar.rs             # ScrollbarState / OverlayScrollbar / contain_scroll / contain_horizontal_scroll
   ├─ splitter.rs              # Splitter（拖拽调宽 + 双击复位 + 全窗捕获防卡死）
   ├─ popup.rs                 # Menu / MenuItem / Dropdown / Popover / ContextMenu（deferred + anchored + 2-frame focus）
   ├─ text_input.rs            # 单行 TextInput（UTF-16 + IME marked_range 护栏 + 右键编辑菜单 + ShapedLine 缓存）
   ├─ text_editor.rs           # 多行 TextEditor + TextEditorState（自动换行/增高 + 内部滚动 + 撤销重做 + 右键菜单 + IME 护栏）
   └─ components/
      ├─ mod.rs
      ├─ badge.rs              # Badge / StatusDot
      ├─ button.rs             # Button + leading/trailing/kbd
      ├─ card.rs               # Card（L4 表面 + 1px 内聚边框）
      ├─ checkbox.rs           # Checkbox（Checked / Unchecked / Mixed）
      ├─ code_view.rs          # CodeView / RichText 槽位预留（绑定 14 色 syntax.* 令牌与 ShapedLine 缓存）
      ├─ dialog.rs             # Dialog（tab_group 焦点闭环 + 遮罩 + Leaving 退场）
      ├─ hover_dock.rs         # HoverExpandDock（40ms 入 / 160ms 出 / 弹层锁定 / 触屏点击降级）
      ├─ icon_button.rs        # IconButton（32×32 / 24×24 + 可选 Tooltip + disabled）
      ├─ keycap.rs             # Keycap / KbdCombo
      ├─ segmented.rs          # Segmented 分段选择器 / TabStrip（含 disabled + tooltip + aria + 弹簧指示条）
      ├─ setting_row.rs        # SettingRow（label_scope 作用域 + 弹性左栏 + 右侧固定槽）
      ├─ shortcut_recorder.rs  # ShortcutRecorder（快捷键录制与冲突校验）
      ├─ switch.rs             # Switch（LAST_TOGGLE 防重播 + 弹簧/平滑滑块）
      ├─ toast.rs              # ToastHost / ToastCard（Live 播报 + 一键动作）
      └─ tooltip.rs            # Tooltip 统一气泡视图
```

### 4.1 `TextEditor` 对 `ComposerView` 的接口对齐清单

- **状态实体**：`TextEditorState`（实现 `EntityInputHandler`、`Focusable`、`EventEmitter<TextEditorEvent>`、`Render`）。
- **核心方法**：`new(window, cx)`、`set_value(text, window, cx)`、`value(&self) -> &str`、`insert_text(text, window, cx)`、`clear(window, cx)`、`focus_handle(&self, cx) -> FocusHandle`、`marked_text_range(&self, cx) -> Option<Range<usize>>`、`selected_range(&self)`、`auto_grow(min_rows, max_rows)`。
- **事件枚举 `TextEditorEvent`**：
  - `Change`（仅真实编辑/粘贴/菜单操作/IME 上屏触发，`set_value` 不触发）；
  - `PressEnter { secondary: bool, shift: bool }`（仅 `!has_marked()` 非 IME 组合状态下派发）；
  - `Focus` / `Blur`。
- **共享编辑能力**：`TextInput` 与 `TextEditor` 共享 UTF-16/UTF-8 映射、IME 组合护栏、`ShapedLine` 行布局缓存及标准右键编辑菜单（剪切/复制/粘贴/全选/撤销）。

---

## 5. `crates/soxu-desktop` 状态归约与实体拆分边界

### 5.1 保留的底座

- 继续以 `ui::state::WorkbenchState` + `ActionBus` 作为全局状态唯一归约源；拆分为分域订阅视图信号，**严禁在交互路径调用 `window.refresh()`**；
- 保留各域已通过单测的纯逻辑模型：`timeline/model.rs`、`composer/{keys,chips,permission,stats,handoff,metrics}.rs`、`right_panel/{diff,files,scripts,terminal}.rs`、`search/{cache,rank,symbols}.rs`、`daemon/{projection,cursor,retry,worker}.rs`。

### 5.2 从 1 个巨型根实体演进为 8 个 `.cached()` 子 `Entity` + 微叶节点

| 实体 | 持有职责 | 缓存与刷新粒度 | 消除的痛点 |
| :--- | :--- | :--- | :--- |
| `WorkbenchShell` | Daemon 事件泵、RPC 分发、快捷键路由、外层容器尺寸裁剪 | 仅在顶层断点/主题/面板目标宽度变化时重绘外壳 | 解耦 3,036 行上帝视图；子面板均以 `.cached(...)` 挂载 |
| `TitlebarView` | 折叠开关、`HoverExpandDock`、居中检索触发条、OS 三键（`0ms`） | 仅订阅面板显隐、连接态摘要与窗口激活态 | 时间线高频流或输入框打字时 `0` 次重绘 |
| `SidebarView` | 项目/Worktree 聚簇树、归档列表；外层 `WidthTween` 裁剪 + 内层恒宽 `.cached()` | 仅订阅快照项目树与选中 ID；内含微型叶 `SpinnerIcon` | 滑动与流式输出期间项目树 `0` 重排、`0` 波及 |
| `TimelineView` | 虚拟化对话流、`LiveSteps`、工具/审批/提问/检查点卡、`OverlayScrollbar`、20px 轮次轨 | 仅订阅时间线快照（流式按 `80–120ms` 合批） | 使用 `PrepaintMeasure` + 跨行选区槽位根治 F2 |
| `ComposerView` | 多行 `TextEditor`、队列条、权限胶囊、`@` 移交/补全弹窗、实时连接警告派生 | 仅订阅输入与活跃会话状态；`DaemonStatus` 实时派生横幅 | 根治 F1；键入时侧栏/右栏 `0` 次重绘 |
| `RightPanelView` | Diff / Files / Scripts / Terminal 四页签、`Splitter`、`OverlayScrollbar`、局部过滤 `TextInput` | 仅订阅右栏状态与活动页签，各页签保留独立滚动句柄 | 根治 F4（空值与占位符分离）与 F5（明确禁用态） |
| `StatusbarView` | Daemon 五态指示、项目/工作区/会话/待审批计数、在途请求与重连按钮 | 仅订阅 `DaemonStatus` 与计数变化 | 极低频轻量局部刷新 |
| `OverlayHost` | `Cmd+K` 命令面板、7 分区设置中心（`SettingRow`）、模态对话框（`Dialog`）与 `ToastHost` | 关闭时零子节点开销，仅订阅浮层与 Toast 状态 | 根治 F3（设置行错行）与 F6（统一反馈入口） |

---

## 6. F1–F6 实机缺陷根治映射

| 编号 | 新架构根治方案 | 必须通过的自动化与实机断言 |
| :--- | :--- | :--- |
| **F1** | `ComposerView` 移除断线告警本地缓存字段；断线横幅仅当 `!daemon_status.is_connected()` 时实时派生渲染 | 杀隔离 Daemon 显现红字 → 重启 Daemon 重连后，不经人工交互即自动清除横幅且前后截图恢复正常态 |
| **F2** | 中栏外层统一 `px(0)` 严格裁剪边界 + `PrepaintMeasure` 回传真实内宽，消除宽屏与抽屉切回的像素漂移 | 1280×720 与 1120×720 夹具下时间线首字左缘保留完整 `16px` 呼吸区，0 像素裁切 |
| **F3** | 设置 7 分区全面使用 `soxu_ui::components::SettingRow`（左侧 `min_w_0 flex_1` + 右侧 `flex_none`）与 `a11y::label_scope` | 1280×720 / 800×600 下「外观与主题」所有键值行 0 重叠、行高与间距严格符合 4/8px 刻度 |
| **F4** | `TextInput` 强制隔离 `value: String` 与 `placeholder: SharedString`，placeholder 仅作绘制态灰字不入缓冲区 | 脚本页签初始过滤框 `value == ""`，仅绘制浅灰提示文字，清空/输入行为独立 |
| **F5** | `Segmented` / 页签头为不可用页签显式设置 `disabled(true)`、`opacity(0.45)`、`aria-disabled` 及原因 Tooltip；若允许切换空态则明确进入统一空态引导 | 未选中工作区时点击「终端」页签要嘛呈现清晰禁用态 + 悬停说明，要嘛显式切入含引导动作的空态页（两选一并在不变量表锁定） |
| **F6** | 所有动作统一经 `ActionBus` 返回可执行中文反馈；未连接点击「刷新」立刻推入 `Toast` 提示「守护进程未连接，请先启动或点击状态栏重连」 | 未连接状态下点击「刷新」，0.3s 内可见结构化 `Toast` 弹出并在超时后自动收敛 |

---

## 7. 不变量表（对齐 `REVIEW-TEMPLATE.md` §2.4）

| 不变量 | 涵盖约束 | 目标验证用例 / 证明方式 | 适用平台 |
| :--- | :--- | :--- | :--- |
| **局部重绘零波及** | 核心区经 `Entity::cached` 挂载；非目标视图不因兄弟输入/流式刷新触发 `render()`，且交互路径零滥用 `window.refresh()` | `soxu-ui::redraw` 渲染计数测试：输入舱打字时侧栏/右栏渲染增量 `== 0` | 全平台 |
| **前台高刷流畅与闲置零重绘** | 前台动效默认跟随显示器原生 VSync（90–144Hz+，极端压力保底 ≥ 60Hz）；无租约（>300ms）、后台窗口或 `reduce_motion()` 时 `FrameClock` 停表 | `soxu-ui::motion` `FrameClock` 租约过期停表 / `reduce_motion` 单测 + `SOXU_FRAME_LOG` 实机帧间隔采样 | 全平台 |
| **渲染零阻塞与状态原子性** | `Render::render` / `RenderOnce::render` 内零文件 `stat`、零 SQLite、零 Git/子进程；事件均由 `ActionBus` 单步归约 | 静态代码审计 + `WorkbenchShell` 离线状态机单测 | 全平台 |
| **唯一令牌真相源与无双轨主题** | 全部颜色/间距/圆角/字号源自 `soxu_ui::theme::tokens`；`cargo tree -p soxu-desktop` 不存在 `gpui-component` 与 `bridge.rs` | `node scripts/sync-design-tokens.mjs --check`、`verify-design-system.mjs`、`cargo tree` | 全平台 |
| **按压与拖拽双路径防粘滞** | 所有自绘点击/拖拽控件同时绑定 `on_mouse_up` + `on_mouse_up_out` + 失焦兜底，按住拖出松开不永久停留在按下色 | `soxu-ui` `Button` / `Splitter` 鼠标按下移出松开单测 | 全平台 |
| **禁用态可达「允许路径」** | 凡声称某控件在未连接/无工作区时禁用，必须同时提供激活工作区/连接 Daemon 后同一控件立即可点并成功触发的回归用例 | `soxu-ui` 控件状态切换单测 + `soxu-desktop` 集成测试 | 全平台 |
| **IME 组合安全护栏** | `TextInput` 与 `TextEditor` 在 `marked_range.is_some()` 期间，按下 `Enter` / `Shift+Enter` / `Mod+Enter` / `Esc` 绝对不触发提交或取消 | `soxu-ui` `text_input` / `text_editor` IME 组合态单测 | 全平台 |
| **平台条件编译与测试 `cfg` 收窄** | 凡按 OS 区分的导入与测试辅助必须以最窄 `cfg` 门控；严禁 `#[allow]` 掩盖未使用警告 | Windows / Linux / `aarch64-apple-darwin`（如适用） `--all-targets -- -D warnings` | Windows / Linux / macOS |

---

## 8. 三波次实施路线与同步清单

### Wave 1（Issue `#338`，当前待派发）：`crates/soxu-ui` 底座 + 彻底移除 `gpui-component`
- 新建 `crates/soxu-ui` 并加入根 `Cargo.toml` members 与 `[workspace.dependencies]`；
- 从根 `Cargo.toml` 与 `crates/soxu-desktop/Cargo.toml` 删除 `gpui-component`；
- 实现 `soxu-ui` 全量模块（`theme`、`assets`、`a11y`、`keynav`、`press`、`motion`、`frame_probe`、`redraw`、`measure`、`scrollbar`、`splitter`、`popup`、`text_input`、`text_editor` 及 `components/*` 含 `HoverExpandDock` 与 `CodeView` 槽位）与配套单测；
- 迁移 `soxu-desktop` 消费 `soxu_ui::{theme, text_editor, scrollbar, measure}`，删除 `theme/bridge.rs`；
- 同步更新以下脚本：
  1. `scripts/sync-design-tokens.mjs`：Rust 目标路径改至 `crates/soxu-ui/src/theme/tokens.rs` 并运行 `--write`；
  2. `scripts/verify-design-system.mjs`：同步检查新生成路径；
  3. `scripts/detect-check-scope.ps1` 与 `scripts/test-check-scope.ps1`：将 `soxu-ui` 加入 `$CrossHostConsumerPackages`（变更 `soxu-ui` 时展开反向依赖 `soxu-desktop` 并覆盖三平台 CI 矩阵）。

### Wave 2：壳层 `.cached()` 实体化与核心 Chrome 迁移
- 拆分 `WorkbenchShell` 为独立 `.cached()` 子 `Entity`（`TitlebarView`、`SidebarView`、`StatusbarView`、`OverlayHost`）+ 分域 `cx.observe` + 微叶循环动画节点；
- 全量替换为 `soxu-ui` 控件（`Button`、`IconButton`、`Icon` SVG、`HoverExpandDock`、`Switch`、`SettingRow`、`Dialog`、`Menu`、`Toast`、`WidthTween` 零重排滑出）；
- 落地根治 **F1 / F3 / F6**，执行局部重绘渲染次数回归与 `#330` 四视口对比复验。

### Wave 3：中右栏深度收敛、高刷验证与 `#309` 完整验收
- `TimelineView`、`RightPanelView`、`ComposerView` 全面对齐 `.cached()` 边界、`OverlayScrollbar`、`Splitter` 调宽、`ShortcutRecorder`、`CodeView` 语法高亮与虚拟化 `ShapedLine` 缓存调优；
- 落地根治 **F2 / F4 / F5**，完成全窗口 `Tab` 焦点遍历、UIA/无障碍节点验证、`SOXU_FRAME_LOG` 高刷（90Hz+）采样验收、Anode 四视口端到端交互链取证并交付 `r4` 预览包，最终收口 `#305` 与 `#309`。

### 8.1 低主控上下文的多角色调度与 F 盘随时清理纪律

- **模型与构建盘约束**：全波统一使用 Pi 模型 **`magpie/group/coding-high`**（编码/审核 `high`，监督巡检 `medium`）；所有 Worktree 的 `CARGO_TARGET_DIR` 固定落于 **F 盘本工作树内 `target/`**（禁止使用 D 盘）。
- **三角色低上下文分工**：
  1. **角色 A · Wave 实施工程师（`high`）**：在独立 F 盘 Worktree 专职实现、单测与提交 PR，遇阻即发 `[BLOCKED / NEED-DECISION]` 停手等主控裁决。
  2. **角色 B · 轻量监督与构建清理官（`medium` + 自动巡检心跳）**：承担高频巡检（代理卡死/异常、CPU > 85% 或 `cargo/rustc > 4` 时发 `steer` 降并发）、在无活动构建进程时运行 `scripts/clean-targets.ps1 -RemoveStale` 随时清理闲置缓存；无异常只输出 1 行摘要、PR 就绪或阻断才输出 ≤ 5 行浓缩简报，极大压缩主控上下文开销。
  3. **角色 C · 独立只读审核员（`high`）**：**延迟至 PR 创建后按需派发**（零提前空耗），严格按 `REVIEW-TEMPLATE.md` 六段与不变量表独立复核并给出结构化 verdict。
- **主控边界**：主控不轮询原始长编译日志、不直接改业务代码，只负责拍板阻塞、按需启动审核员及锁定 SHA 合入收口。
