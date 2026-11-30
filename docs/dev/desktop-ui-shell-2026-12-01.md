# 桌面可交互壳层 · 实现与验收证据（#306，2026-12-01）

> 范围：`crates/soxu-desktop`。本文件记录 #306 的实现边界、测试证据、Anode 实机取证与**未覆盖项**。
> 配套设计规范：[`design-system/soxu/MASTER.md`](../../design-system/soxu/MASTER.md)、`pages/01`、`pages/06`、`pages/07`。

## 一、实现摘要

| 目标 | 落点 |
| :--- | :--- |
| 可测试工作台状态/动作 reducer | `src/ui/state.rs`：`WorkbenchState`、`WorkbenchAction`、`ActionContext`、`Effect`、`ActionBus`、`ToastQueue`、`Density` |
| 覆盖层宿主与 Esc 单一裁决 | `src/ui/overlay.rs`：`OverlayHost`、`OverlayKind`、`EscOutcome`、`FocusReturn`、`OverlayOpen` |
| 会话页签 | `src/ui/tabs.rs`：`SessionTabs`（按 ID 保位、关闭相邻回落、`ClosedLast` 空态、`TabGeometry` 弹性缩窄→横向滚动） |
| 左栏树 | `src/ui/tree.rs`：`SidebarTree::build`（快速对话 / 项目 → 工作区 / 已归档，状态桶优先级 + `updated_at` 稳定性排序） |
| 真实文本输入（含 IME） | `src/ui/text_field.rs`：`TextFieldModel`（UTF-16 选区 + 组合区间）＋ `TextField`（`EntityInputHandler` 实现、插入符与组合下划线绘制、`handle_input`） |
| 图标按钮与动效 | `src/ui/widgets.rs`：`icon_button` / `pill_button`（`hover` / `active` / `focus_visible` 声明式反馈）、`ease_out_expo`、`THEME_MS` 等取自 `tokens.motion` |
| 壳层挂载 | `src/shell.rs`：Titlebar／左栏／页签条／中栏／右栏／Statusbar／覆盖层／Toast 全部挂载，动作为 `ActionBus` 单入口 |
| UI → Daemon 请求通道 | `src/daemon/requests.rs`（`RequestOutcome`、`RequestIdGenerator`、三要素错误文案）＋ `daemon/worker.rs`（同一读循环关联 `request_id`、定时器超时、会话结束 flush）＋ `src/ui/requests.rs`（`RequestTracker` 在途登记与分派） |
| 主题短过渡 | `src/theme/gpui_colors.rs`：`Palette::lerp`（HSLA 逐通道 + 色相最短弧）；`shell.rs::palette_for_frame` 按 340ms + `ease_out_expo` 逐帧混合，`request_animation_frame` 驱动；`reduce_motion` 只把插值推到终点 |

### 1.1 关键不变量

1. **不静默无反应**：未开放的入口（提交/回退写操作、调度面板、符号插入等）一律产出带修复建议的 Toast；模态互斥被拒绝时同样有反馈。
2. **不悬空**：每个 `RequestTracker::begin` 必有一次 `resolve`；断线/超时/命令通道拒收都会给出明确失败结局。
3. **不重连放大**：追平期间到达的 UI 请求以 `busy` 明确失败，**不触发整条连接重连**。
4. **落盘不丢弃**：失败批次等待 UI 通道许可而非定时丢弃，只有在 UI 已释放时才终止交付。

## 二、门禁与测试证据

命令（工作树内、`CARGO_TARGET_DIR=<worktree>/target`）：

```powershell
cargo fmt --all -- --check
cargo clippy -p soxu-desktop --all-targets --locked -- -D warnings
cargo test -p soxu-desktop --locked
pwsh -NoProfile -File scripts/check-all.ps1
```

| 目标 | 结果 |
| :--- | :--- |
| `cargo fmt --all -- --check` | 通过（无 diff） |
| `cargo clippy -p soxu-desktop --all-targets --locked -- -D warnings` | 通过（0 warning） |
| `cargo test -p soxu-desktop --locked` | 370 单元 + 8 `daemon_connect` + 4 `daemon_requests` + 2 `preview_fixture`，全绿 |
| `scripts/check-all.ps1` | 7 项全绿（末尾 `✓ 所选范围门禁检查全部通过！`） |

### 2.1 新增单测覆盖（节选，均可在无 GPU 环境复现）

| 用例 | 断言要点 |
| :--- | :--- |
| `ui::state::tests::search_palette_opens_and_esc_clears_then_closes` | 双段 Esc：第一次只清空、第二次关闭并还焦到 `SearchTrigger` |
| `ui::state::tests::search_confirm_maps_known_commands_and_reports_unknown` | 已知命令真的打开设置；未知命令产出「尚未实现」警告 Toast |
| `ui::state::tests::commit_and_rewind_modal_report_unavailable_write_ops` | 提交/回退入口打开预览时同时给出「尚未开放写操作」可执行错误 |
| `ui::state::tests::create_quick_chat_requires_connection_and_reports_offline` | 离线产出 danger Toast；在线产出 `Effect::Daemon(CreateQuickChat)` |
| `ui::state::tests::toast_queue_stacks_caps_and_expires` | 最多 3 条可见、按级别 3.2s/4.5s/6s 消退 |
| `ui::overlay::tests::escape_closes_exactly_one_layer_in_priority_order` | 模态 → 面板（清空 → 关闭）→ 抽屉，一次只关一层 |
| `ui::overlay::tests::modal_lock_rejects_palette_and_drawers` | 模态锁定期间面板与抽屉均不得夺焦 |
| `ui::tabs::tests::closing_selects_neighbour_then_clears_on_last` | 关闭最后一个页签返回 `ClosedLast` 且选中态清空、不 panic |
| `ui::tabs::tests::geometry_shrinks_then_scrolls` | 均分 > 最小宽时不滚动；拥挤时钳到 116px 并转横向滚动 |
| `ui::tree::tests::expansion_reveals_children_with_depth_and_status` | 展开深度、待批徽章、运行态覆盖状态桶 |
| `ui::text_field::tests::composition_blocks_submit_and_cancel` | **IME 组合期 `can_submit()` 为假**；`unmark` 后恢复 |
| `ui::text_field::tests::backspace_respects_utf16_boundaries` | 中文/emoji 按码点删除，空文本返回 `false` 不 panic |
| `ui::widgets::tests::reduce_motion_jumps_to_endpoint` | 减弱动效直接落到 `t = 1` |
| `theme::gpui_colors`（新增 `Palette::lerp`） | 端点与单调性由 `shell`/`widgets` 测试间接约束 |

### 2.2 stub WS 集成测试（`crates/soxu-desktop/tests/daemon_requests.rs`）

| 用例 | 关键断言 |
| :--- | :--- |
| `quiet_connection_times_out_per_request` | 连接完全安静时，`REQUEST_TIMEOUT`（测试注入 300ms）由定时器分支唤醒；拿到 `Transport` 失败，`summary_zh` 含「未响应」且 `remediation_zh` 非空 |
| `response_arriving_with_disconnect_is_still_delivered` | 响应到达后立即断线，该请求仍恰好交付一次成功结局（`take_outcomes` 路径），不被断线失败覆盖 |
| `request_during_catch_up_fails_explicitly_without_reconnect` | 追平期间提交的请求以 `busy`（含「追平」）结案；`accept` 计数保持 1，证明未触发重连 |
| `failure_batch_waits_for_capacity_instead_of_being_dropped` | 400 条事件灌满 128 容量通道后断线，排空后仍收到全部 3 个在途请求的失败（不静默丢弃） |

## 三、Anode 后台 seat 实机证据

- seat 分辨率 1280×720、100% 缩放；截图取自 **Anode 后台 seat**（`seat_screenshot`），仅裁剪 Soxu 客户区。
- **客户区实测**：`x=80, y=8, 1120×654`（由 seat 实际像素测得；720 高屏幕受任务栏与窗口边框钳制，**不是**逻辑 720）。
- 裁剪脚本与原始整屏图不入库（`target/evidence/306/` 已被 `.gitignore` 的 `/target/` 忽略），PR 中按下列相对路径 + SHA-256 引用。

| 文件（`target/evidence/306/`） | 操作序列 | SHA-256 |
| :--- | :--- | :--- |
| `01-default-1280x720.png` | 启动即默认态；页签由**真实守护进程快照**驱动（会话 1），Statusbar 显示「守护进程已连接 · v0.1.0 · 项目 0 / 工作区 0 / 会话 1 / 待审批 0」 | `EB46A3C8725C27F70E8D3788C0AE5C62FEC305B8A48D6274CD2AEFF297011434` |
| `02-palette-query-1280x720.png` | `Ctrl+K` 打开命令面板 → `seat_type "设置"` → 结果收窄到 `COMMANDS` 六项；Statusbar 显示 `覆盖层 CommandPalette` | `8B0BFB4ECDE7E98E86873D7015BACCEE99660CBE48B702190CDCF7CECBC6A4C3` |
| `03-theme-light-toast-1280x720.png` | 点击 Titlebar 主题按钮 → 整屏切换到「纯净浅色」+ 主题按钮呈 selected（Sun 高亮）+ Toast「[提示] 主题已切换为「纯净浅色」」 | `A7689B94428A7EA6535FFEBA55985C8D85549C5354B58800EBDF496A562FAE93` |

补充实测（未截图、仅有交互记录）：

- 点击 Titlebar 设置齿轮 → 设置覆盖层打开（7 分区导航、主题/语言/密度/减弱动效四行控件）；`Esc` 关闭且 Statusbar 覆盖层回到 `WorkbenchGlobal`。
- 设置内点击「纯净浅色」→ 全局主题即时变浅（同一进程内可见）。
- `Ctrl+K` 在加入根焦点句柄前**不生效**（首帧焦点为空）；修复后实测生效——这条记录对应“可见但无响应”的实证排查。

### 3.1 证据缺口（必须以独立复核补齐）

| 缺口 | 说明 |
| :--- | :--- |
| 1120×720 / 800×600 / 800×480 三组视口 | **本次未取证**。`seat_window` 调整窗口尺寸后需重新测量客户区并逐张裁剪，本轮时间用于修复 `Ctrl+K` 不派发与主题反馈缺陷，未完成。需独立审核代理按同一方法（seat 实拍 + 客户区裁剪 + SHA-256 + 抓图时刻）补齐。 |
| 无 Daemon 启动 | **本次未取证**。本轮 seat 实测实例连到真实守护进程；`SOXU_DAEMON_ADDR` 指向未监听端口的离线取证未完成。代码路径已实现并通过单测（`create_quick_chat_requires_connection_and_reports_offline`），但缺少实机截图。 |
| 点击/键盘矩阵全量 | 已实测 Titlebar 设置/主题、`Ctrl+K`、命令面板输入、`Esc` 分层关闭；左栏项目展开、页签点击切换/关闭、Inspector/Pairing 打开未逐项留图。 |
| 中文 IME 真机组合 | seat 内无法构造中文输入法候选窗，组合期护栏仅由 `ui::text_field` 单测证明（`composition_blocks_submit_and_cancel`）；真机 IME 需人工或带输入法注入的复核。 |

## 四、与设计令牌/规范的偏差登记（交 #309 统一裁决）

| 项 | 现状 | 偏差 |
| :--- | :--- | :--- |
| 图标 | 线性几何字形（`◧ ◨ ⌕ ⚙ ☀ ◐ ◑ ＋ ✕ ▸ ▾ ▣ ◷ ↻`） | 仓库无 SVG 资源管线（`AssetSource` + `icons/*.svg`），新增资源目录不在 #306 Owned Paths；**未使用任何 Emoji 结构图标**。 |
| 左栏默认宽 | `tokens.layout.sidebarDefault = 260px` | `pages/01` §1.1 写 `264px`。按令牌实现，未改共享令牌。 |
| 右栏抽屉断点 | `layout.breakpointWide = 1024px`（`Docked`） | `pages/01` §1.1 写 `< 1120px` 降级抽屉。按令牌实现。 |
| 搜索触发条宽度 | `PALETTE_WIDTH_PX * 0.5 = 320px` | `pages/01` §6 写「限宽 380px」。按现有搜索模块常量实现。 |
| 密度行高 | 令牌中无密度项；紧凑 32px 在 `ui/state.rs` 单点声明 | `pages/07` §7.2 要求 `32px vs 38px`；令牌仅 `sizing.sidebarRowHeight = 36px`。 |
| 页签条高度 | `ui/tabs.rs::TAB_STRIP_HEIGHT_PX = 40px`（= `sizing.tabbarHeight`） | `pages/01` §3 同时出现 36px 与 40px 两种表述。 |

## 五、已知边界

1. **输入舱与时间线仍为 M5-A/M5-B 既有视图**：页签切换不切换时间线内容（时间线由 `TimelineView` 快照驱动），输入舱接线属 #307。
2. **右栏数据未接**：右栏仍为 `right_panel::render_default`（空态），Diff/Files/Scripts/Terminal 属 #308。
3. **设置不做持久化**：主题/语言/密度/减弱动效仅在本进程内生效；未写入 `preferences.json`（避免与 Daemon 偏好写通道冲突，属后续任务）。
4. **字体跟随开关**：当前只切换状态并给提示，字体渲染管线未接入（#309）。
5. **插图符/打开文件**：命令面板的 `OpenFile` 只展开右栏并提示；`InsertSymbol` 明确给出「尚未可插入」。
6. **抽屉（窄视口）**：`OverlayHost` 已实现打开/关闭与 Esc 层级，但窄断点下的抽屉面板渲染沿用并排渲染分支（`rendered(plan.sidebar)`），窄屏下侧栏以「不并排」呈现；抽屉浮层视觉待 #309 统一。

