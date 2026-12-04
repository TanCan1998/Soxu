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
2. **复用控件空心化与字符图标占位**：`crates/soxu-desktop/src/ui/widgets.rs` 仅 352 行裸函数，以 Unicode 字符替代矢量图标；缺少统一的 `Button`、`Switch`、`Checkbox`、`Segmented`、`Dialog`、`Menu`/`Dropdown`、`Tooltip`、`OverlayScrollbar`、`Splitter`、`ShortcutRecorder` 与全量无障碍树节点（启动期报 `a11y: focused element ... has no accessibility node`）。
3. **单一巨型根视图整树重绘与缺少帧调度层**：`WorkbenchShell`（3,036 行）承载全量树拼装，全仓仅 6 个 `impl Render`，无共享 `PulseClock` 与宽度过渡状态机，高刷屏下单个旋转指示器或面板动画易放大整树重绘成本。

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
3. **保留集中式状态归约 + 拆分 8 个独立 `Entity` 视图**：
   - 保留已充分单测的 `WorkbenchState` + `ActionBus` 单点归约模型与纯逻辑层（`timeline/model.rs`、`composer/keys.rs`、`right_panel/*.rs`）；
   - 将巨型 `WorkbenchShell` 拆分为 8 个职责单一的 GPUI `Entity`：`WorkbenchShell`、`TitlebarView`、`SidebarView`、`TimelineView`、`ComposerView`、`RightPanelView`、`StatusbarView`、`OverlayHost`，按状态域订阅实现局部增量重绘。

---

## 3. `arke` + `padu` 源码级架构融合矩阵与原生 API 核验

### 3.1 取精去芜融合对照表

| 架构域 | 吸收自 `arke`（`crates/ui`） | 吸收自 `padu`（`apps/desktop/src/ui` + `input.rs`） | Soxu `crates/soxu-ui` 落地规范 |
| :--- | :--- | :--- | :--- |
| **Crate 边界与组件签名** | `arke-ui` 零业务知识，`RenderOnce` + `Styled`（`StyleRefinement`）+ `into_div()` 逃生口，全部文案与回调由调用方显式注入 | `window.use_keyed_state` 稳定持久化每控件 `FocusHandle`；`Button` 原生支持 `leading` / `trailing` / `kbd` 徽标 | `#[derive(IntoElement)]` + `RenderOnce` + `Styled`，所有组件统一显式接收 `id`、props、`disabled`、`tooltip` 与回调 |
| **缩放与图标系统** | `assets::Icon` 强类型枚举 + 编译期内嵌 SVG `AssetSource`（彻底告别字符占位） | `sp(px)`（随用户 UI 缩放比例缩放界面铬层）与 `px()`（内容表面与 OS chrome 定宽）严格隔离 | 补齐 Lucide 1.75px SVG 资源与 `SoxuAssets`，在 `soxu-ui::theme` 统一提供 `sp()` / `px()` 与 `Palette` |
| **无障碍（A11y）体系** | `a11y::sync(window)`（利用 `window.is_a11y_active()`，无读屏连接时零字符串构造开销）、`A11yExt`、`label_scope` / `described_scope` 自动为设置行右侧控件赋名 | 所有按钮/开关/弹层默认强制声明 `role`、`aria_label`、`aria_toggled`、`aria_expanded` 与统一 `focus_visible` 焦点环 | 根视图每帧首行调用 `soxu_ui::a11y::sync(window)`；所有交互控件默认绑定 `Role` 与 `focus_visible`，消除启动期空无障碍节点告警 |
| **键盘遍历与激活守卫** | `KeyStop::key_stop` 统一 `tab_index(0)` + `focus_visible`；`Dialog` `tab_group` 保持模态框焦点闭环 | `ActivationExt::on_activation` 只响应裸 `Enter`/`Space`（`!modifiers.modified()`），不吞掉全局/组件组合键 | 统一 `KeyStop` + `ActivationExt`；`Windows` 平台 OS 三键继续遵循 `MASTER.md` §3.3 的 `tab_stop(false)` 例外 |
| **帧调度与动效系统** | 明确分级时长与缓动函数、`Cue` 瞬态线索、`Leaving` 退场幽灵 + `inert` 透明遮罩（避免退场期间误触发点按）、`Switch` 的 `LAST_TOGGLE` 防止页面重绘重播 | **`PulseClock`（~30fps 共享时钟 + 300ms `PULSE_LEASE` + `stride` 节流 + 无租约自动停表）**；**`WidthTween` 手动评估侧栏/抽屉宽度过渡** | 合并为 `soxu_ui::motion`：脉冲/Spinner 必经 `PulseClock`；抽屉/侧栏宽度变化用 `WidthTween`（支持中途丝滑反向）；弹窗/Toast 入退场用 `Cue` + `Leaving`；全局尊重 `cx.reduce_motion()` |
| **滚动条与嵌套滚动** | `scrollbar::nested` 在捕获阶段记录内层滚动偏移，仅当实际消费滚动增量时才 `stop_propagation()`，到顶/到底自动释放给外层 | `OverlayScrollbar`：单 `canvas` quad 绘制（滚动显形 → `HOLD 900ms` → `FADE 350ms`，纯几何函数可单测，对长列表零布局子树成本） | 融合两者：`OverlayScrollbar` 负责视觉与拖拽，支持 `ScrollHandle` 与虚拟列表 `ListState`/`UniformList`，附带 `contain_scroll` 嵌套滚轮传递 |
| **分栏拖拽器（Splitter）** | 捕获期启动拖拽、仅拖拽期间挂载全窗 `MouseMove`/`MouseUp` 监听、`on_mouse_up_out` 兜底防卡死、双击重置默认宽度 | —— | 引入 `soxu_ui::splitter::Splitter`，用于桌面端左栏（260px）与右栏（380px）拖拽调宽与双击复位 |
| **弹层、菜单与命令面板** | 物理屏工作区钳制与对称翻转算法；子菜单延迟防抖与树状层级结构 | **原生 `deferred(anchored(...))` + `on_mouse_down_out` 点外关闭 + 2-frame 延迟取焦 + `Menu > TextInput` 上下文优先级让方向键/回车优先服务列表选择** | 选用 `padu` 的 `deferred(anchored)` 跨平台弹层底座 + `arke` 的翻转钳制几何，无需改造平台窗口层即可三平台一致工作 |
| **文本输入（单行+多行）** | `TextInput` 单行 UTF-16 `EntityInputHandler`、选区/撤销/右键编辑菜单与 IME 候选窗定位 | `ComposerInput` 多行架构、行布局/自动增高、两段 `Esc` 传播契约（非空先清/或空态透传给上层打断）、`Enter` vs `Shift+Enter` vs `Mod+Enter` 分离 | 自研单行 `TextInput` 与多行 `TextEditor`（共享 UTF-16/UTF-8 映射与 IME 组合护栏 `marked_range`），在 `TextEditor` 层暴露与 `ComposerView` 对齐的事件契约 |

### 3.2 原生 `gpui-pre =0.3.14` 可用性核验与 `arke` Patch 隔离清单

> 根据 `REVIEW-TEMPLATE.md` §3（声明核对）与 `L-035` 纪律，以下全部结论均已在本地 `gpui-pre-0.3.14` 源码中逐一核实：

**已核实原生 `gpui-pre =0.3.14` 直接提供的 API**：
- `App::reduce_motion(&self) -> bool`（`src/app.rs:1411`）
- `Window::use_keyed_state`（`src/window.rs:4766`）、`Window::is_a11y_active`（`src/window.rs:7546`）
- `AnimationExt::with_animation`（`src/elements/animation.rs:84`）、`Animation::with_max_fps`（`src/elements/animation.rs:69`）
- `Div::on_mouse_down_out` / `Div::on_mouse_up_out`（`src/elements/div.rs:263, 283`）
- `Interactivity` / `StatefulInteractiveElement`：`tab_stop` / `tab_index` / `tab_group`、`focus_visible`、`role`、`aria_label`、`aria_active_descendant`、`a11y_synthetic_children`、`aria_expanded`、`aria_toggled`、`aria_value`、`aria_min_numeric_value`、`on_a11y_action`（`src/elements/div.rs:824–1550`）
- `deferred`、`anchored`、`canvas`、`EntityInputHandler`、`ElementInputHandler`、`gpui::accesskit::{Action, Orientation, Role, Toggled}`

**`arke` 私有 Patch 禁区（严禁直接照搬，须采用 Soxu 原生替代）**：
1. `WindowKind::AnchoredPopup` / `PopupOptions`：属 `arke` 对 `gpui-pre-windows` 的私有 patch → **替代方案**：统一使用原生 `deferred(anchored(...))` + 窗口 bounds 钳制，三平台零 patch 一致运行。
2. `InteractiveElement::on_focused_bounds`：属 `arke` patch → **替代方案**：由容器内焦点变化事件配合 `ScrollHandle::scroll_to_item` 或 `canvas` prepaint 阶段检查 `focus_handle.is_focused(window)` 计算视口可见偏移。
3. `StatefulInteractiveElement::a11y_key` / `a11y_parent`：属 `arke` patch → **替代方案**：侧栏树与列表使用原生 `role(Role::TreeItem)` + `aria_label` 表达层级与状态，不改写树节点父子映射。
4. `TestWindow::simulate_a11y_activation`：属 `arke` test-support patch → **替代方案**：在 `soxu-ui` 单测中通过构建可测语义投影或 `TestAppContext` 验证点击、键盘 Tab/Enter/Space 激活与状态断言；真机无障碍树仍通过 Windows UIA / 启动日志实测验证。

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
   │  ├─ palette.rs            # Palette（深/浅双色板映射 + 线性插值 `lerp` 用于主题过渡）
   │  └─ state.rs              # ThemeState（Dark / Light / System 全局主题状态）
   ├─ assets.rs                # SoxuAssets (AssetSource) + Icon 强类型枚举
   ├─ a11y.rs                  # sync(window) / active() / A11yExt / label_scope / described_scope
   ├─ keynav.rs                # KeyStop / ActivationExt / step_within（模态焦点闭环）
   ├─ press.rs                 # is_double_click / 按压防粘滞辅助
   ├─ motion.rs                # PulseClock / Pulse / spin / spin_slow / WidthTween / Cue / Leaving / inert
   ├─ measure.rs               # PrepaintMeasure（canvas 测量容器可用 bounds，取代 gpui-component ElementExt）
   ├─ scrollbar.rs             # ScrollbarState / OverlayScrollbar / contain_scroll / contain_horizontal_scroll
   ├─ splitter.rs              # Splitter（拖拽调宽 + 双击复位 + 全窗捕获防卡死）
   ├─ popup.rs                 # Menu / MenuItem / Dropdown / Popover / ContextMenu（deferred + anchored + 2-frame focus）
   ├─ text_input.rs            # 单行 TextInput（UTF-16 选区 + IME marked_range 组合护栏）
   ├─ text_editor.rs           # 多行 TextEditor + TextEditorState（自动换行/增高 + 内部滚动 + 撤销重做 + IME 护栏）
   └─ components/
      ├─ mod.rs
      ├─ badge.rs              # Badge / StatusDot
      ├─ button.rs             # Button (Primary/Standard/Subtle/Quiet/Danger/Ghost) + leading/trailing/kbd
      ├─ card.rs               # Card（L4 表面 + 1px 内聚边框）
      ├─ checkbox.rs           # Checkbox（Checked / Unchecked / Mixed）
      ├─ dialog.rs             # Dialog（遮罩 + tab_group 焦点闭环 + Esc 取消 + Danger/Standard 按键栏）
      ├─ icon_button.rs        # IconButton（32×32 / 24×24 + 可选 Tooltip + disabled）
      ├─ keycap.rs             # Keycap / KbdCombo
      ├─ segmented.rs          # Segmented 分段选择器 / TabStrip（含 disabled + tooltip + aria）
      ├─ setting_row.rs        # SettingRow（label_scope 作用域 + 弹性左栏 + 右侧固定槽）
      ├─ shortcut_recorder.rs  # ShortcutRecorder（设置页快捷键录制与冲突校验）
      ├─ switch.rs             # Switch（LAST_TOGGLE 防重播 + 滑块动画）
      ├─ toast.rs              # ToastHost / ToastCard（politeness Live 播报 + 一键动作）
      └─ tooltip.rs            # Tooltip 统一气泡视图
```

### 4.1 `TextEditor` 对 `ComposerView` 的接口对齐清单

为保证 Wave 1 彻底移除 `gpui-component` 后 `ComposerView` 行为 100% 等价甚至更强，`soxu_ui::text_editor` 必须提供以下显式契约：
- **状态实体**：`TextEditorState`（实现 `EntityInputHandler`、`Focusable`、`EventEmitter<TextEditorEvent>`、`Render`）。
- **核心读写方法**：`new(window, cx)`、`set_value(text, window, cx)`、`value(&self) -> &str`、`insert_text(text, window, cx)`、`clear(window, cx)`、`focus_handle(&self, cx) -> FocusHandle`、`marked_text_range(&self, cx) -> Option<Range<usize>>`、`selected_range(&self)`、`auto_grow(min_rows, max_rows)`。
- **事件枚举 `TextEditorEvent`**：
  - `Change`（仅真实编辑/粘贴/IME 上屏触发，`set_value` 程序回填不触发循环）；
  - `PressEnter { secondary: bool, shift: bool }`（仅在 `!has_marked()` 非 IME 组合状态下派发；`Shift+Enter` 交由编辑动作换行或上层策略处理）；
  - `Focus` / `Blur`。
- **IME 与按键不变量**：`replace_and_mark_text_in_range` 期间（`marked_range.is_some()`），`Enter` / `Shift+Enter` / `Mod+Enter` / `Esc` 一律不派发 `PressEnter` 或透传为取消/打断，由平台 IME 独占消费。

---

## 5. `crates/soxu-desktop` 状态归约与实体拆分边界

### 5.1 保留的底座

- 继续以 `ui::state::WorkbenchState` + `ActionBus` 作为全局状态唯一归约源；
- 保留各域已通过单测的纯逻辑模型：`timeline/model.rs`、`composer/{keys,chips,permission,stats,handoff,metrics}.rs`、`right_panel/{diff,files,scripts,terminal}.rs`、`search/{cache,rank,symbols}.rs`、`daemon/{projection,cursor,retry,worker}.rs`。

### 5.2 从 1 个巨型根实体演进为 8 个独立 `Entity`

| 实体 | 持有职责 | 订阅与刷新粒度 | 消除的痛点 |
| :--- | :--- | :--- | :--- |
| `WorkbenchShell` | Daemon 事件泵、RPC 分发、快捷键路由、4 栏几何协调 | 只在顶层布局模式/主题切换时刷新自身框架 | 解耦 3,036 行单文件上帝视图 |
| `TitlebarView` | 左侧折叠开关、居中检索框触发条、右栏切换、自绘 OS 三键（`0ms` 瞬态例外） | 仅订阅面板显隐、连接态摘要与窗口激活态 | 独立于时间线高频流刷新 |
| `SidebarView` | 项目/Worktree 聚簇树、快速对话入口、归档列表、`WidthTween` 宽度控制 | 仅订阅快照项目树与选中 ID | 避免流式输出时重绘整棵项目树 |
| `TimelineView` | 虚拟化对话流、`LiveSteps`、工具/审批/提问/检查点卡、`OverlayScrollbar`、20px 轮次轨 | 按 120ms 流式节拍（`≤ 8.3 Hz`）刷新 | 使用 `PrepaintMeasure` + 独立实测宽度根治 F2 |
| `ComposerView` | 多行 `TextEditor`、队列条、权限胶囊、`@` 移交/补全弹窗、实时连接警告派生 | 由 `DaemonStatus` 直接派生横幅；运行态脉冲接入 `PulseClock` | 根治 F1（不再缓存断线错误态） |
| `RightPanelView` | Diff / Files / Scripts / Terminal 四页签、`Splitter`、`OverlayScrollbar`、局部过滤 `TextInput` | 仅订阅右栏状态与活动页签，各页签保留独立滚动句柄 | 根治 F4（过滤框空值与占位符分离）与 F5（明确禁用态） |
| `StatusbarView` | Daemon 五态指示、项目/工作区/会话/待审批计数、在途请求与重连按钮 | 仅订阅 `DaemonStatus` 与计数变化 | 极低频轻量局部刷新 |
| `OverlayHost` | `Cmd+K` 命令面板、7 分区设置中心（`SettingRow`）、模态对话框（`Dialog`）与 `ToastHost` | 仅在浮层打开或 Toast 队列变更时构建子节点 | 根治 F3（设置行错行）与 F6（统一反馈入口） |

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
| **渲染零阻塞与状态原子性** | `Render::render` / `RenderOnce::render` 内零文件 `stat`、零 SQLite、零 Git/子进程；事件均由 `ActionBus` 单步归约 | 静态代码审计 + `WorkbenchShell` 离线状态机单测 | 全平台 |
| **唯一令牌真相源与无双轨主题** | 全部颜色/间距/圆角/字号源自 `soxu_ui::theme::tokens`；`cargo tree -p soxu-desktop` 不存在 `gpui-component` 与 `bridge.rs` | `node scripts/sync-design-tokens.mjs --check`、`verify-design-system.mjs`、`cargo tree` | 全平台 |
| **按压与拖拽双路径防粘滞** | 所有自绘点击/拖拽控件同时绑定 `on_mouse_up` 与 `on_mouse_up_out`（及拖拽移出兜底），按住拖出松开不永久停留在按下色 | `soxu-ui` `Button` / `Splitter` 鼠标按下移出松开单测 | 全平台 |
| **禁用态可达「允许路径」** | 凡声称某控件在未连接/无工作区时禁用，必须同时提供激活工作区/连接 Daemon 后同一控件立即可点并成功触发的回归用例 | `soxu-ui` 控件状态切换单测 + `soxu-desktop` 集成测试 | 全平台 |
| **IME 组合安全护栏** | `TextInput` 与 `TextEditor` 在 `marked_range.is_some()` 期间，按下 `Enter` / `Shift+Enter` / `Mod+Enter` / `Esc` 绝对不触发提交或取消 | `soxu-ui` `text_input` / `text_editor` IME 组合态单测 | 全平台 |
| **闲置零重绘与 `PulseClock` 自动停表** | 无活跃 loader 租约（>300ms）或 `reduce_motion() == true` 时，`PulseClock::running` 必须降为 `false`，不向 GPUI 请求帧刷新 | `soxu-ui::motion` `PulseClock` 租约过期停表 & `reduce_motion` 单测 | 全平台 |
| **平台条件编译与测试 `cfg` 收窄** | 凡按 OS 区分的导入与测试辅助必须以最窄 `cfg` 门控；严禁 `#[allow]` 掩盖未使用警告 | Windows / Linux / `aarch64-apple-darwin`（如适用） `--all-targets -- -D warnings` | Windows / Linux / macOS |

---

## 8. 三波次实施路线与同步清单

### Wave 1（Issue `#338`，当前待派发）：`crates/soxu-ui` 底座 + 彻底移除 `gpui-component`
- 新建 `crates/soxu-ui` 并加入根 `Cargo.toml` members 与 `[workspace.dependencies]`；
- 从根 `Cargo.toml` 与 `crates/soxu-desktop/Cargo.toml` 删除 `gpui-component`；
- 实现 `soxu-ui` 全量模块（`theme`、`assets`、`a11y`、`keynav`、`press`、`motion`、`measure`、`scrollbar`、`splitter`、`popup`、`text_input`、`text_editor` 及 `components/*`）与配套单测；
- 迁移 `soxu-desktop` 消费 `soxu_ui::{theme, text_editor, scrollbar, measure}`，删除 `theme/bridge.rs`；
- 同步更新以下脚本：
  1. `scripts/sync-design-tokens.mjs`：Rust 目标路径改至 `crates/soxu-ui/src/theme/tokens.rs` 并运行 `--write`；
  2. `scripts/verify-design-system.mjs`：同步检查新生成路径；
  3. `scripts/detect-check-scope.ps1` 与 `scripts/test-check-scope.ps1`：将 `soxu-ui` 加入 `$CrossHostConsumerPackages`（变更 `soxu-ui` 时展开反向依赖 `soxu-desktop` 并覆盖三平台 CI 矩阵）。

### Wave 2：壳层实体化与核心 Chrome 迁移
- 拆分 `WorkbenchShell` 为独立子 `Entity`（`TitlebarView`、`SidebarView`、`StatusbarView`、`OverlayHost`）；
- 全量替换为 `soxu-ui` 控件（`Button`、`IconButton`、`Icon` SVG、`Switch`、`SettingRow`、`Dialog`、`Menu`、`Toast`、`WidthTween` 侧栏滑出）；
- 落地根治 **F1 / F3 / F6**，以 `#330` 四视口基线对比复验。

### Wave 3：中右栏深度收敛、无障碍与 `#309` 完整验收
- `TimelineView`、`RightPanelView`、`ComposerView` 全面对齐实体化边界、`OverlayScrollbar`、`Splitter` 调宽、`ShortcutRecorder` 与虚拟化性能调优；
- 落地根治 **F2 / F4 / F5**，完成全窗口 `Tab` 焦点遍历、UIA/无障碍节点验证、Anode 四视口端到端交互链取证并交付 `r4` 预览包，最终收口 `#305` 与 `#309`。
