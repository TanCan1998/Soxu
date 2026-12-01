# 01 · GPUI 桌面四栏工作台与键盘导航规范 (`soxu-desktop`)

> **继承主规范**：[`../MASTER.md`](../MASTER.md)  
> **目标模块**：`crates/soxu-desktop`（M4–M6 里程碑实现）  
> **参考对标**：`padu`（GPUI 焦点栈、面板极值与零 I/O 渲染） + `paseo`（项目/Worktree 树与状态桶排序） + `codeg`（会话标签页与右侧审阅抽屉）

---

## 一、极致纯净的四区自适应骨架（Workbench Spatial Grid）

> **纯净界面铁律**：真实工作台顶栏采用三栏对称 Grid（左右等宽 + 中央搜索触发条恒定水平居中），只保留「左栏开关 / 恒定居中搜索条 / 无角标悬停收纳工具坞 / 纯图标主题键 / 设置齿轮 / 右栏开关」，**严禁在真实工作台中出现任何多界面视角演示切换栏**，**新手引导亦不常驻于主工作区与左栏**。

```text
┌──────────────────────────────────────────────────────────────────────────────────────────┐
│ [● ○ ○] Soxu  ◧ feat/12    │     [⌘K 搜索会话 / 文件 / 命令...]     │ [⊞] [◐] [⚙] [◨] [—][□][✕] │ 48px Titlebar
├───────────────────┬────────────────────────────────────────────┬─────────────────────────┤
│ 快速对话与项目树   │ [● M1 协议 ×] [● 驱动 ×]          │ [+]  │ [变更对比] [文件树] [脚本]│ 40px Tab Header
│ (#0D0D0D，可拖拽) ├────────────────────────────────────────────┤ (#0D0D0D，可拖拽调宽)   │
│ ▾ 快速对话 (无项目)│ ↳ 子代理轨: [agy 索引校验 ✓] [pi 单测 ⟳]    │                         │ 32px Subagent Bar
│   ● 架构灵感头脑风暴├────────────────────────────────────────────┤ crates/soxu-core/lib.rs │
│ ▾ Soxu (项目文件夹)│                                            │ 22 + pub struct Id      │
│   ● main (主目录)  │        主对话画布 (#000000 Pure Black)      │                         │
│   ⏳ feat/m1-rpc   │          内容与输入框同步同宽 (≤760px)      │ ─────────────────────── │
│   ▸ worktree 子树  │                                            │ ▸ 工作区脚本            │
│ ▸ 已归档对话 (1)   │        ┌──────────────────────────┐        │   ● mobile-dev :5173    │
│                   │        │   输入舱 (同宽自适应)     │        │   ○ check-all           │
├───────────────────┴────────┴──────────────────────────┴────────┴─────────────────────────┤
│ ● Daemon 127.0.0.1:7698 (seq #1056) │ Magpie :3425 │ git: ui/3-m0.5 │ 2 台设备在线        │ 30px Statusbar
└──────────────────────────────────────────────────────────────────────────────────────────┘
```

### 1.1 面板尺寸、拖拽极值、窄屏双抽屉与渐进收缩策略（Progressive Shrink）

| 区域 | 默认宽度/高度 | 最小极值 | 最大极值 | 颜色令牌 | 窗口收缩响应策略 |
| :--- | :---: | :---: | :---: | :--- | :--- |
| **顶部自定义标题栏** | 高 `48px` | 固定 | 固定 | `--soxu-surface-sidebar` (`#0D0D0D`) | 采用三栏对称网格保证中央搜索框（高 `32px`）恒定水平居中，按钮统一增至 `32×32px` + `gap 6px` 防触屏笔记本/Pad 误触；角标上下留白充足绝不贴边；悬停工具坞 `< 1024px` 转为下拉胶囊浮层 |
| **顶栏窗口控制簇** | 单键 `46×48px`，三键簇 `138×48px` | 固定（三键永不裁切） | 固定 | 常态透明底 + `text.secondary` 图标；关闭键 hover `#C42B1C` / pressed `#B02A1B` | 贴窗口右上角、`gap 0px` 相连、右侧无内边距，簇左 `1px` `border.hairline`；四档收缩只挤品牌名与工具坞，控制簇**始终完整保留**（详见 §1.2） |
| **左栏：快速对话与项目树** | `264px` | `220px` | `420px` | `--soxu-surface-sidebar` (`#0D0D0D`) | `Ctrl/Cmd + B` 折叠；支持右缘拖拽实时调宽与双击重置默认宽；`< 900px` 自动降级为左侧滑出抽屉（`Sheet side="left"`） |
| **中栏：多代理会话画布** | 自适应 `flex: 1` | `0px`（拖拽保护 `380px`） | 无上限（对话与输入框同宽 ≤ `760px`） | `--soxu-surface-canvas` (`#000000`) | 最高保留优先级；宽屏拖拽左右分隔条时不得挤压中栏低于 `380px`；窄屏支持退至 `320px` 无横向溢出 |
| **右栏：上下文与审阅栏** | `380px` | `280px` | `620px` | `--soxu-surface-sidebar` (`#0D0D0D`) | `Ctrl/Cmd + J` 显隐；支持左缘拖拽实时调宽与双击重置默认宽；`< 1120px` 自动降级为右侧滑出抽屉（`Sheet side="right"`） |
| **底部全局状态横梁** | 高 `30px` | 固定 | 固定 | `--soxu-surface-sidebar` (`#0D0D0D`) | 顶边 `1px` `--soxu-border-hairline` (`#1A1A1A`)，字号 `sp(11.5)` + `tabular-nums` |

- **分隔条（Resize Handle）交互**：静态为 `1px` `#1A1A1A` 细线，但鼠标命中热区向两侧各扩展 `4px`（总计 **`9px` 热区**）；拖拽期间暂停侧栏宽度 `transition` 缓动以零迟滞跟手；双击分隔条恢复默认宽度（左栏 `264px` / 右栏 `380px`）并自动持久化至用户偏好。

### 1.2 窗口 chrome：控制簇、拖拽区与三区真居中

> 规范来源：Issue #316 的 D1–D5。令牌见 `tokens.json` 的 `sizing.windowControl*` 与 `color.<mode>.interaction.windowClose*`；主规范例外条款见 [`MASTER.md` §3.3](../MASTER.md) 与 §6.1。
> 当前实现现状：`crates/soxu-desktop` 以 `TitlebarOptions { appears_transparent: true }` 启动主窗口，在 gpui-pre 的 Windows 后端该选项令 `WM_NCCALCSIZE` 把整个窗口变为客户区、系统不再绘制标题栏与三键；因此**本节的控件簇不是可选项**，缺失即用户只能靠 `Alt + F4` 或任务栏菜单关窗。

#### 1.2.1 控制簇几何（D1）

- **顺序固定**：`最小化 → 最大化/还原 → 关闭`；关闭永远是最右一格，**贴窗口右上角，右侧无内边距**；还原态与最大化态共用同一格，只切换图标。
- **尺寸**：单键 `sizing.windowControlWidth = 46px` × `sizing.windowControlHeight = 48px`（等于 `sizing.titlebarHeight`，整格可点），三键簇合计 `138×48px`；键间距 `sizing.windowControlGap = 0px`（三键相连、无缝、无圆角、无胶囊化）。
- **簇左分隔**：簇左侧 `1px` 竖线，复用 `color.<mode>.border.hairline`（`#1A1A1A`），不单独建令牌；该线属于工具坞与控制簇之间的唯一分隔，簇内部**不再**出现任何竖线。
- **图标**：`sizing.windowControlGlyph = 12px`、`1.75px` 线性描边，取 Lucide 线性图标名 `minus` / `square` / `copy`（还原态，两枚叠方）/ `x`。**严禁**用 Emoji、字符字形（`—` `□` `✕` `＋`）或字体近似替代，也不得用位图。
- **平台度量例外**：本组数值按 Windows 11 caption 原生 `46×32` 取整格，**不参与** §1.1 与 `MASTER.md` §3.2 的 4/8 韵律；与 macOS 红绿灯 `layout.macosTrafficLightsInset = 78px` 同一原则——OS 自有 chrome 的度量由平台决定，设计系统只登记不改写。

#### 1.2.2 状态与语义色（D2）

| 状态 | 最小化 / 最大化-还原 | 关闭 | 实现要求 |
| :--- | :--- | :--- | :--- |
| **常态** | 透明底 + `text.secondary` 图标 | 同左 | 无描边、无阴影、无圆角 |
| **Hover** | 底 `color.<mode>.interaction.hover` + `text.primary` 图标 | 底 `color.<mode>.interaction.windowCloseHover` (`#C42B1C`) + **纯白**图标 | 0ms 即时切换，不启动过渡 |
| **Pressed** | 底 `color.<mode>.interaction.pressed` + `text.primary` 图标 | 底 `color.<mode>.interaction.windowClosePressed` (`#B02A1B`) + **纯白**图标 | 按下即生效，松开即离开 |
| **禁用** | `opacity 0.45` + `cursor_default`，不响应点击 | 同左 | 关闭键**永不**禁用 |
| **焦点（仅 Linux CSD）** | 内缩 `1px` `color.<mode>.border.focusRing` | 同左 | Windows 不出现焦点环（三键不入 Tab） |

- **0ms 例外**：caption 三键的 hover / pressed **不读** `motion.hoverDuration`（`150ms`）与 `motion.pressDuration`（`100ms`），也不参与 `motion.themeTransitionDuration` 的主题过渡；理由见 `MASTER.md` §3.3「OS 窗口 chrome 例外」。
- **危险色不复用**：`#C42B1C` / `#B02A1B` 是 OS caption 专属色，**严禁**以 `semantic.danger`（`#EF4444`）替代；`#C42B1C` 对纯白图标对比度 ≥ `4.5:1`。
- **零位移**：悬停与按下只改背景与图标色，不改尺寸、不位移、不触发周围布局重排。

#### 1.2.3 命中、平台门控与无障碍（D3）

- **Windows 命中**：三键必须真实声明 `WindowControlArea::{Min, Max, Close}`。GPUI 的 `on_hit_test_window_control` 在**鼠标事件派发之前**由平台回调触发，命中到 `Max` 才会让系统绘制 Windows 11 **snap layouts** 悬停浮层；因此不能用透明覆盖层或纯 `on_click` 伪造命中，否则三键既失去 snap layouts 也失去系统级拖动/双击语义。
- **平台门控**：

| 平台 / 装饰模式 | 渲染策略 |
| :--- | :--- |
| Windows（`appears_transparent = true`，全客户区） | **自绘**三键簇；`window.window_controls()` 为假时不渲染对应键（如不可最小化的固定尺寸窗） |
| macOS | **不绘制**自有簇，沿用系统红绿灯；保留 `layout.macosTrafficLightsInset = 78px` 左上安全留白，品牌名不得压入该区 |
| Linux + Server 装饰（X11 / KWin 等） | 用系统标题栏按键，**不绘制**自有簇 |
| Linux + Client 装饰（GNOME Wayland CSD） | **自绘**三键簇，按键顺序读 `button_layout()`（左/右侧由桌面偏好决定），缺省用 Linux 默认 |

- **触控命中**：单键 `46×48` ≥ `sizing.touchHitMin = 44px`，无需额外 `.soxu-hit-44` 外延。
- **键盘策略**：Windows 三键**不进入 Tab 序列**（`tab_stop(false)`，与系统 caption 一致），键盘用户使用 `Alt + F4` / `Win + ↑` / `Win + ↓`；Linux CSD 三键可 `Tab` 聚焦并支持 `Enter` / `Space` 触发，`Esc` 不得关闭窗口。
- **tooltip 与可访问名称**：每键必须同时具备 tooltip 与 `aria-label`，文案固定为 `最小化`、`最大化` / `还原`（按当前最大化态切换）、`关闭`；还原态不得写成「向下还原」等非系统文案。
- **关闭语义**：关闭键即 `window.remove_window()` 立即关闭；P0 **不做**未发送草稿/运行中回合的确认弹层（Issue #316 非目标）。

#### 1.2.4 拖拽区禁令（D4）

- **只允许覆盖非交互空白**：可拖拽区仅限品牌簇、中央搜索与右工具坞之间的槽、以及控制簇左侧 `8px` 槽；拖拽区**不得**延伸到三键、工具坞按钮或搜索触发条之上。
- **禁止祖先 Drag 包裹交互控件**：GPUI 的 `on_hit_test_window_control` 遍历渲染帧的 `window_control_hitboxes`，**按插入顺序返回第一个命中**的 control area。把 `WindowControlArea::Drag` 挂在按钮或搜索条的**祖先**容器上，祖先会先插入、先命中，于是所有子按钮的点击、hover 与 snap layouts 全部被吞掉——这是本规范最容易被写错的点，代码评审必须显式检查拖拽容器的子树里没有交互元素。
- **Windows**：拖拽区声明 `WindowControlArea::Drag` → 系统按 `HTCAPTION` 处理，拖动、双击最大化、`Win + ↑/↓` 全部由系统原生完成，不得在应用层再实现一份。
- **Linux CSD**：`on_mouse_down` 触发 `start_window_move()`；`on_click` 且指针位移 `< 3px` 时调用 `zoom_window()`（双击最大化）。
- **禁止项**：搜索触发条、工具坞按钮、三键上不得出现拖拽、双击最大化或 `start_window_move`。

#### 1.2.5 三区真居中与四档渐进收缩（D5）

- **三段结构**：左品牌簇（左内边距 `12px`）／中央搜索／右工具坞 + `1px` 分隔 + 窗口控制簇；高度恒 `48px`、底边 `1px` `border.hairline`、底色 `surface.sidebar`。
- **真居中定义**：搜索触发条矩形中心 x 必须等于**窗口逻辑宽度 / 2**（取整误差 ±`1px`），不随左右簇宽度变化漂移。**禁止**用「flex 剩余空间居中」代替——左右簇宽度不等时该做法必然漂移，测试须直接断言 `search.center_x == window.width / 2`。
- **四档渐进收缩（只看实时窗口宽度，不看设备型号或方向）**：

| 窗口宽度 | 品牌名 | 工作区胶囊 | 搜索 | 右工具坞 |
| :--- | :--- | :--- | :--- | :--- |
| `≥ 1024px` | 显示 | 显示 | `320px` 触发条 | 4 键 + 控制簇 |
| `640 – 1023px` | 显示 | 隐藏 | `240px` 触发条 | 4 键 + 控制簇 |
| `400 – 639px` | 隐藏（保留侧栏开关） | 隐藏 | `32×32px` 图标键 | 4 键 + 控制簇 |
| `< 400px` | 隐藏 | 隐藏 | `32×32px` 图标键 | 设置 + 右栏开关 + `⋯` 溢出 + 控制簇 |

- **不变量**：任意窗口宽度 `≥ 360px` 时，控制簇**不得被裁切**、不得与搜索或工具坞重叠，搜索条与两侧簇的间距 `≥ 8px`；收缩顺序永远是「先隐藏品牌名与工作区胶囊 → 再缩搜索条 → 最后折叠工具坞」，控制簇不参与收缩。

---

## 二、左栏：无项目快速对话、项目文件夹 → 工作树层级与归档区

1. **无项目快速对话区（Quick Chat）**：位于左栏最顶部，支持不绑定任何本地磁盘仓库或 Git 项目即可直接与任意代理自由对话（用于技术咨询、方案推演与通用问答），支持一键新建与归档。
2. **项目文件夹 → Worktree 二级树**：
   - **一级节点（项目文件夹）**：展示文件夹图标、项目名称、脱敏根目录路径与项目级状态聚合，支持折叠/展开与右侧 `+` 按钮新建隔离工作树；
   - **二级节点（工作树与主干）**：在所属项目文件夹下带 `12px` 左侧树状缩进导引线排列，清晰展示当前仓库下的本地主工作区与各 `worktree` 隔离分支。
3. **状态桶聚合与排序规则（Workspace State Buckets）**：

| 优先级 | 状态桶枚举 | 视觉指示器（圆点 + 色彩双编码） | 触发条件 |
| :---: | :--- | :--- | :--- |
| **P0 (最高)** | `needs_input` | 琥珀实心圆点 `#F59E0B` + 右侧胶囊数字 `[待批]` | 存在待人工确认的权限审批或提问卡 |
| **P1** | `failed` | 绯红圆点 `#EF4444` + `[失败]` | 存在未读异常退出或脚本崩溃 |
| **P2** | `running` | 电光蓝呼吸圆点 `#3B82F6` + 耗时秒表 | 主代理或子代理正在流式运行 |
| **P3** | `attention` | 翠绿实心圆点 `#22C55E` + `[新完成]` | 后台回合完成待查 |
| **P4 (最低)** | `done` / `idle` | 中性灰圆点 `#8E8E8E` | 所有会话空闲且已读 |

4. **已归档对话折叠区（Archived Drawer）**：位于左栏底部，支持将已完成的历史快速对话或工作树会话一键归档收起，亦可随时展开恢复至活跃列表。

---

## 三、中栏顶区：可关闭/归档会话页签、前置状态圆点与子代理轨道

1. **主会话标签栏（Session Tab Strip，高 `36px`）**：
   - **去掉标签顶部 2px 绿色横条**，统一在标签文字最前方放置 **`8×8px` 语义颜色状态小圆点**（运行中电光蓝、待确认琥珀、失败绯红、新完成翠绿、空闲中性灰）直观区分运行态；
   - **页签弹性缩窄与自隐式横向滚动条**：单个标签采用 `flex-1 basis-[196px] max-w-[220px] min-w-[116px]`，页签较多时优先均匀缩窄宽度；当总页签最小宽度之和超出标签条可用空间后，在标签条最底部自动启用 `.soxu-auto-scrollbar`（平时隐藏，悬停、聚焦或滚轮横向滚动时自动显现），同时右侧 `+` 新建对话按钮固定在滚动容器外不滚出；
   - 标签元素依次为：`[前置状态小圆点]` + `[代理标识]` + `会话标题` + `悬停显示 [归档] 与 [关闭 ×] 按钮`（使用语义 `role="tab"` 容器避免按钮嵌套）；
   - 支持逐个关闭全部标签页；当关闭最后一个标签时移除底部重叠输入框，居中铺满 `.soxu-dot-grid` 微点阵与微光引导首页（双几何 Soxu 矢量徽标 + `要做点什么？` + 即用圆角输入舱，输入首条消息自动创建无项目自由对话，底部附分诊台/工作树/历史快捷入口）；
   - **草稿保留不变量**：每个会话保留独立未发送草稿，切换或关闭前妥善防抖保存（`250ms`）。
2. **子代理委派轨道（Subagents Track，高 `28px`，仅当存在子代理时展开）**：
   - 当主 Agent 派生子代理时，在标签栏下方平滑展开一条 `#0D0D0D` 细轨，横向排列子代理胶囊：`[↳ research · 索引扫描 ✓ 12s]`、`[↳ codex · 协议单测 ⟳ 00:18]`。
   - 点击子代理胶囊可内联抽屉预览其流式日志；点击胶囊右侧 **「独立成页签 (Detach)」** 图标，可将该子代理提升为当前工作区的独立标签页继续追加人工提示，同时保留其父子溯源关系标签。

---

## 四、右栏：四合一上下文与审阅检视器（Context Inspector）

右栏顶部提供 4 个固定语义页签（支持拖拽排序，复用同一类型页签避免重复堆积）：

1. **`Diff`（实时工作树差异审阅）**：
   - 顶部工具栏：基准切换（`Uncommitted` vs `vs baseRef(origin/main)` vs `指定 Checkpoint`）、视图切换（Unified 单栏 / Split 双栏，宽 `< 480px` 时强制 Unified）、`/` 键快速过滤文件路径。
   - 支持一键打开 **Git 提交模态窗**：自动调用选定的轻量模型（如 `deepseek-v4.1-flash`）按仓库 `<emoji> <type>(<scope>): <中文描述>` 规范生成 Commit Message 草稿，并在提交前实时显示 `.githooks` 门禁预检状态。
2. **`Files`（零阻塞工作区文件树）**：
   - 目录遍历严格在后台线程执行，按 `token + workspace_path` 双重校验回填快照；点击转录区中的文件链接（如 `crates/soxu-protocol/src/lib.rs:42`）采用纯词法路径归一化（防止越界逃逸），自动展开右栏并高亮目标行。
3. **`Scripts`（`paseo.json` / 工作区受管脚本面板）**：
   - 列出 `daemon-dev`、`desktop-dev`、`mobile-dev`、`check-all` 等配置脚本，展示生命周期状态（`Running` / `Stopped` / `Exited(1)`）、监听端口徽章（如 `:7698`、`:5173` 一键打开预览）及启停控制键。
4. **`Terminal`（受控多窗格 PTY 终端）**：
   - 底色 `#050505`，支持水平/垂直分屏；Windows/Linux 下 `Ctrl+Shift+C` 复制、`Ctrl+C` 保留给进程 `SIGINT` 中断信号；支持断线后 `live / visible-snapshot` 恢复。

---

## 五、GPUI 键盘焦点上下文栈与全局快捷键矩阵

### 5.1 焦点上下文优先级栈（Focus Context Hierarchy）
为彻底消灭「按 `Esc` 关弹窗却误停后台 Agent」或「弹窗刚打开打字落入底层输入框」的经典桌面端 Bug，GPUI 键位绑定必须严格按以下从内到外的作用域隔离（内层处理后调用 `cx.stop_propagation()`）：

```text
ModalDialog (延迟 2 帧安全聚焦)
  ＞ CommandPalette ("Cmd+K", 输入非空时 Esc 先清空输入，再按关闭面板)
    ＞ AutocompletePopup ("@agent" / "/skill" / "#file"，必须在 Input 之后注册以接管上下键与 Enter)
      ＞ InlineRename ("SessionRename > TextInput"，Esc 仅取消重命名，绝不触发窗口级 Stop)
        ＞ ReviewDiff / ReviewDiffTree ("/" 聚焦过滤，方向键按树深度展开折叠)
          ＞ ComposerInput (Enter / Shift+Enter / Ctrl+Enter / Alt+Enter)
            ＞ WorkbenchGlobal (全局面板开关与会话切换)
```

### 5.2 核心快捷键标准表

| 功能动作 | Windows / Linux | macOS | 焦点作用域 |
| :--- | :--- | :--- | :--- |
| 打开全局命令与会话搜索面板 | `Ctrl + K` | `Cmd + K` | `WorkbenchGlobal` |
| 新建当前工作区 Agent 会话 | `Ctrl + N` | `Cmd + N` | `WorkbenchGlobal` |
| 新建隔离 Git Worktree 会话 | `Ctrl + Shift + N` | `Cmd + Shift + N` | `WorkbenchGlobal` |
| 折叠 / 展开左侧项目工作区栏 | `Ctrl + B` | `Cmd + B` | `WorkbenchGlobal` |
| 折叠 / 展开右侧上下文审阅栏 | `Ctrl + J` | `Cmd + J` | `WorkbenchGlobal` |
| 切换上/下一个活跃会话标签 | `Ctrl + PageUp / PageDown` | `Cmd + Shift + [ / ]` | `WorkbenchGlobal` |
| 快速跳至首个 `needs_input` 待审批项 | `Ctrl + Shift + A` | `Cmd + Shift + A` | `WorkbenchGlobal` |
| 打开手机扫码遥控配对浮层 | `Ctrl + Shift + M` | `Cmd + Shift + M` | `WorkbenchGlobal` |
| 批准当前聚焦权限审批卡（允许一次） | `Alt + Y` | `Cmd + Enter` (审批卡聚焦时) | `PermissionCard` |
| 拒绝当前聚焦权限审批卡并聚焦反馈框 | `Alt + N` | `Cmd + Backspace` | `PermissionCard` |
| 关闭当前窗口（**系统级**） | `Alt + F4` | `Cmd + W`（系统默认） | `SystemWindow`：不注册为 GPUI 键绑定，由 OS 处理 |
| 最大化 / 还原窗口（**系统级**） | `Win + ↑` | 双击标题栏（系统默认） | `SystemWindow`：拖拽区 `WindowControlArea::Drag` → `HTCAPTION` |
| 最小化窗口（**系统级**） | `Win + ↓` | `Cmd + M`（系统默认） | `SystemWindow`：最大化态先还原，再按一次最小化 |

> **系统级快捷键说明**：上表最后三行由操作系统窗口管理器直接处理，**不进入** §5.1 的焦点上下文栈，也不得在 `WorkbenchGlobal` 里重复绑定（重复绑定会导致 Windows 上双击标题栏或 `Win + ↑` 被应用层截断）。它们存在的意义是：Windows 三键按 §1.2.3 不入 Tab 序列，键盘用户的窗口控制路径就是这三条系统快捷键。

---

## 六、组件像素级解剖表（GPUI Implementation Anatomy）

| 组件部位 | 高度 / 尺寸 | 内边距 / 间距 | 字体规格 | 常态外观令牌 | 悬停 / 选中 / 按下 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **顶部 Titlebar** | `h = 48px` | `px(12)`, `gap(8)` | `sp(13.5)` `600` | `--soxu-surface-sidebar` + `1px` 底边 `#1A1A1A` | `Cmd+K` 胶囊居中限宽 `380px`, `h=32px`, `#171717` 底 + `#262626` 边 |
| **窗口控制键（三键）** | 单键 `46×48px`，图标 `12px` | 无内边距（图标居中）、键间 `gap 0px` | 纯图标（无文字） | 透明底 + `text.secondary` 图标，簇左 `1px` `border.hairline` | Hover `interaction.hover` / 关闭 `#C42B1C` + 白图标；Pressed `interaction.pressed` / 关闭 `#B02A1B` + 白图标；**0ms 即时**、禁用 `opacity 0.45`、仅 Linux CSD 有 `1px` 内缩焦点环 |
| **左栏 Worktree 行** | `h = 36px/42px` | `px(10)`, `gap(8)` | `sp(13)` `400/500` | 透明底 + `rounded(8)` | Hover: `interaction.hover` (`5%` 白)；Selected: `interaction.selected` (`9%` 白) + `#ECECEC` 字 |
| **会话标签页 (Tab)** | `h = 40px` | `px(12)`, `gap(8)` | `sp(12.5)` `500` | `#0D0D0D` 轨底，`max-w: 236px` | 活跃页签高 `34px` 衔接 `#000000` 主画布，前端 `8×8px` 状态圆点区分运行态 |
| **Subagents 细轨** | `h = 32px` | `px(12)`, `gap(8)` | `sp(11.5)` `500` | `#0D0D0D` 底 + `1px` 底边 `#1A1A1A` | 胶囊 `h=20px`, `rounded-full`, `#171717` 底, 含 `[独立成页签]` 小按钮 |
| **右栏 Context 页签头** | `h = 44px` | `px(12)`, `gap(8)` | `sp(12)` `500` | `#0D0D0D` 底 + `1px` 底边 `#1A1A1A` | 选中项采用 `--soxu-surface-raised` (`#212121`) + `border-subtle` |
| **底部 Statusbar** | `h = 30px` | `px(12)`, `gap(16)` | `sp(11.5)` `tabular` | `#0D0D0D` 底 + `1px` 顶边 `#1A1A1A` | 每一项均带明确点击态（如点击 `seq` 查看事件流延迟，点击 `设备数` 弹出配对弹窗） |

---

## 七、轮次迷你导航轨（`ConversationNavigationRail`）与工作区标签/恢复机制

### 7.1 对话右侧轮次迷你刻线导航轨（对标 `padu/transcript_view.rs`）
当对话超过 2 轮时，在主对话滚动容器最右侧贴边浮动一条宽 `20px` 的迷你导航轨（`zIndex.rail = 15`，不挤占 `760px` 阅读列）：
- **刻度视觉规则**：每个用户+Agent 回合对应一条高 `3px`、宽 `10px`~`14px` 的水平微缩刻度线：
  - 普通已读轮次：`#383838`；当前可视窗口中的活跃轮次：加宽至 `16px` + **`#FFFFFF`**；
  - 含 `needs_input` 待审批轮次：琥珀 `#F59E0B`；含 `Checkpoint` 快照轮次：紫罗兰 `#A855F7` 点缀。
- **悬停气泡与点击跳转**：鼠标悬停任意刻线时，向左侧弹出宽 `240px` 的 `#262626`（`#383838` 边）浮窗，展示轮次号、前 48 字用户提问摘要及 Checkpoint 文件变更统计；点击后平滑滚动定位至该轮顶部。
- **GPUI 性能约束**：导航轨快照只通过 `Rc::ptr_eq(&self.turns, &other.turns)` 做 `O(1)` 指针相等性比较，禁止每帧深度遍历消息切片。

### 7.2 工作区彩色语义标签（Workspace Labels）与异常恢复卡
- **彩色标签**：对齐 `paseo` 工作区标签契约，左栏支持为 Worktree 附加精简语义小胶囊（如 `[契约先行]`、`[阻塞]`、`[待合并]`），圆点 `6px` + `11px` 文字，配色复用品牌/语义柔色底。
- **工作区恢复卡（Workspace Recovery）**：当用户在外部手动删除了 Worktree 目录导致 `path` 不存在或 `.git` 元数据损坏时，不在后台静默崩溃，而是在中栏顶部展示可执行恢复卡：提供 **`[从主仓重建 Worktree]`**（保留原历史聊天时间线，重新挂载对应分支）或 **`[仅以只读归档保留历史]`**。

---

## 八、Oryn / Codex / AGY 融合工作台增补规范

1. **左栏收件箱分诊入口与已置顶工作树**：
   - 左栏顶部置顶 **`收件箱 (Inbox)`** 按钮并聚合高风险待批 + `needs_input`/`failed`/`attention` 计数徽章，点击可将中栏原地切入 `InboxTriageView`（支持按状态/项目分组、一键批示或跳转回复、全部标为已读）；
   - 支持 **`已置顶` (`pinned`)** 星标工作区置顶区；运行中或待办工作树第二行展示当前工具意图（`activeIntent`）；
   - 所有左栏与页签行的悬浮辅助按钮改用 `.soxu-reveal-action`（触屏 `opacity: 0.88` 永不藏匿，鼠标悬停或激活项清晰可见）。
2. **Titlebar 平台原生留白与导航轨精准滚动**：
   - 在 macOS 或开启窗口风格预览时，标题栏左侧预留 `78px` 交通灯安全区；`Soxu` 品牌名前严禁放置状态圆点；快捷键徽标通过 `formatShortcut` 自动区分 `Cmd` 与 `Ctrl`；
   - 点击右侧迷你导航轨刻线时对滚动容器 `transcriptScrollRef` 计算偏移后调用 `scrollTo`（取代 `scrollIntoView`），避免桌面整体容器发生错位。
3. **右栏全宽审阅模式、Artifact 预览与行级内联 Diff 批注**：
   - 右栏新增 **`产物 (Artifact)`** 页签渲染计划/审阅报告并支持一触「批准执行」；头部右侧增加 **`全宽审阅模式`** 按钮（快捷键或 `Esc` 还原）；
   - **`变更对比 (Diff)`** 升级为多文件清单（`INITIAL_DIFF_FILES`）+ `/` 路径实时过滤 + `未提交改动` / `对比 origin/main` / `对比检查点 #04` 基准切换，单栏与双栏任意代码行点击均可唤起内联评审意见输入条并一键附着为 `review` 芯片注入输入舱；
   - 左右分隔条均支持键盘无障碍操作（`tabIndex={0}`、`aria-valuemin/max/now`、`ArrowLeft`/`ArrowRight` 步进 `24px`、`Home` 恢复默认宽）。
