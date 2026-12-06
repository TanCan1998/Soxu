---
name: soxu-gui-visual-spec
description: "Soxu 四栏像素规格、14 类 Popup 契约、T1–T4 动效矩阵与 UI 红线速查。Wave B–F 任何布局、浮层、动效、设置页或时间线开发与审核前必须读取并对照。"
---

# Soxu GUI 视觉规格速查（Wave B–F 施工卡）

> **唯一真相源**：`design-system/soxu/MASTER.md`、`design-system/soxu/tokens.json` 与 `design-system/soxu/pages/01`–`07`。
> 本技能只做高密度速查；与真相源冲突时以真相源为准，并立即修正本页。
> **数值纪律**：任何尺寸、圆角、字号、时长必须来自 `tokens.json` / `soxu-ui::theme::tokens`；`px(N)` 只允许 4/8 刻度与 tokens 已登记值，禁止魔术数。

---

## 1. 四栏 + 三条横梁像素规格卡

| 区域 | 高度 / 宽度 | 内边距 | 圆角 | 字号 | 颜色令牌 | 图标 |
| --- | --- | --- | --- | --- | --- | --- |
| **顶栏 Titlebar** | 高 `48px`；品牌簇左内边距 `12px` | `12px` 左右；按钮 `32×32` + `gap 6` | 无（通栏） | 品牌 `14px`；搜索 `13px` | `surface.sidebar #0D0D0D`；底边 `border.hairline #1A1A1A` | Lucide `16px / 1.75px` |
| **窗口控制簇** | 单键 `46×48`，三键 `138×48`，`gap 0` | 右侧 0；簇左 `1px` hairline | 无圆角 | — | 常态透明；关闭 hover `#C42B1C` / pressed `#B02A1B` | `minus / square / copy / x`（`12px`） |
| **页签条 Tabbar** | 高 `40px`；单标签高 `34px` | `8px` 左右 | `8px`（`sm`） | `13px` | `surface.sidebar`；状态圆点 `8px` | 关闭/归档 `20×20` 热区（命中 `44px`） |
| **子代理轨** | 高 `32px` | `8px`；芯片 `gap 6px` | `9999px` 胶囊 | `12px` | `surface.card #171717` | 状态微图标 `14px` |
| **左栏 Sidebar** | 默认 `264px`，`220–420px` | 行内 `12px`；行高 `36`（宽松 `42`） | 行 `8px` | `13px`；分组大写 `11px` | `surface.sidebar #0D0D0D` | 树节点 `16px`；导引线 `12px` + `1px #262626` |
| **中栏画布 Canvas** | `flex:1`，拖拽保护 `≥380px` | 内容列居中 ≤ `760px` | 消息气泡 `18px`（`lg`） | 正文 `14px`（`sp`） | `surface.canvas #000000` | 头像/CLI `16px` |
| **右栏 Inspector** | 默认 `380px`，`280–620px` | 卡片 `12px`；行 `8px` | 卡片 `12px`（`md`） | `13px`；Diff 代码 `13px` | `surface.sidebar`；卡片 `#171717` | 5 页签图标 `16px` |
| **底栏 Statusbar** | 高 `30px` | 左右 `12px`；`gap 16px` | 无 | `11.5px`（`sp`）+ `tabular-nums` | `surface.sidebar`；顶边 hairline | 状态点 `6–8px` + 文本标签 |
| **输入舱 Composer** | 宽 ≤ `720px`（与 760 内容列同容器）；高 `44–220px` | `12px 16px` | `22px`（`composer`） | 桌面 `14px / 21px`；移动 ≥ `16px` | `surface.composer #212121`；常态边 `#2E2E2E`，聚焦 `#424242` | 发送 `16px`；模式键 `16px` |
| **移动底栏 / DockPill** | 导航 `48px`；DockPill `40px` | 触控命中 ≥ `44px` | 胶囊 `9999px` | `15px` / 输入 `16px` | 同桌面语义令牌 | `20px`（移动主操作） |

**布局红线**：分隔条静态 `1px #1A1A1A`、命中热区 `9px`（±4px）；拖拽期间暂停宽度过渡；双击恢复默认宽（左 `264` / 右 `380`）。`< 900px` 左栏降级抽屉、`< 1120px` 右栏降级抽屉。

---

## 2. 表面海拔与文字令牌（Pure Black）

| 层级 | 令牌 | Dark | Light | 承载 |
| --- | --- | --- | --- | --- |
| L0 | `surface.inset` | `#000000` | `#EBEBEB` | 行号槽、分段器底槽 |
| L1 | `surface.canvas` | `#000000` | `#FFFFFF` | 主对话流、移动主背景 |
| L2 | `surface.terminal` | `#050505` | `#F7F7F8` | PTY / Bash 输出 |
| L3 | `surface.sidebar` | `#0D0D0D` | `#F9F9F9` | 左右栏、顶底横梁 |
| L4 | `surface.card` | `#171717` | `#FFFFFF` | 工具卡、审批卡、设置分组 |
| L5 | `surface.raised` / `composer` | `#212121` | `#F4F4F4` | 用户气泡、三态输入舱 |
| L6 | `surface.floating` | `#262626`+`#383838` 边 | `#FFFFFF` | 命令面板、补全层、模态 |
| L6+ | `surface.control` | `#2F2F2F` | `#E8E8E8` | 输入舱内胶囊控件 |

- `text.primary #ECECEC` / `text.secondary #B4B4B4` / `text.tertiary #8E8E8E` / `text.ghost #5E5E5E`。
- **`text.ghost` 只允许 placeholder、disabled 与纯装饰**；业务可读文案使用即 `verify-gui-hygiene.ps1` 拦截。
- 语义色必须配对 SVG 图标或文字标签：翠绿 `#19C37D`（在线/完成）、电光蓝 `#3B82F6`（running/steer）、琥珀 `#F59E0B`（待审批）、绯红 `#EF4444`（高危/失败）、紫罗兰 `#A855F7`（移交/检查点）。
- **纯黑禁外阴影**：层级只靠亮度阶差 + `1px` 内聚描边。

---

## 3. 输入舱三态投递契约

| 运行态 | 主键 | 快捷键 | 视觉 | 边界 |
| --- | --- | --- | --- | --- |
| Idle 空 | 禁用上箭头 | — | `#2A2A2A` 底 / `#666666` 标 | 不可提交 |
| Idle 非空 | 纯白圆 + 黑 `↑` | `Enter` 提交 / `Shift+Enter` 换行 | `#FFFFFF / #000000` | 新回合 `turn+1` |
| Preparing | 加载环 + 停止方块 | `Esc` 取消准备 | — | 防重复派发 |
| Running 空 | 纯白圆 + 黑 `■` | 双击 `Esc` 或点击 | — | 优雅中断 |
| Running · Queue | 白箭头 | `Enter` / `Ctrl+Shift+Enter` | 琥珀胶囊 | 入队不打断，回合结束自动发送 |
| Running · Steer | 蓝色闪电 | `Ctrl/Cmd+Enter` | 电光蓝描边 `#3B82F6` | 下一工具边界注入；不支持时显示 `↻ 将中断并带上下文续接`；未消费退回草稿 |
| Running · Interrupt | 红色 `⏹↑` | `Alt+Enter` | 绯红描边 `#EF4444` | 立即终止并新开回合 |

- 上下文圆环三档：`<65%` 绿、`65–88%` 琥珀、`≥88%` 绯红；一位小数。
- 权限按钮**绝不折叠**（`Alt+P` 循环）；`@` 移交面板选目标后仅切按钮选中态，图标与「移交」文字不变。
- 输入法护栏：所有可回车提交的输入（主舱 / Diff 批注 / 旁路追问 / 命令面板）首位判断 `isImeComposing(e)`。

---

## 4. 14 类 Popup 浮窗契约

| # | 类型 | 触发 / 场景 | 尺寸与圆角 | 焦点与键位 | 关闭 / 边界 |
| --- | --- | --- | --- | --- | --- |
| 1 | **Tooltip** | 纯图标按钮悬停 | 最大 `240px`；`8px` 圆角；`12px` | 永不抢焦；不拦截指针 | 移出即关；不得遮挡目标 |
| 2 | **HoverCard** | 工作区行/轮次悬停预览 | 最大 `360×280`；`12px` | 不抢焦；`160ms` 延迟展开 | 移出 `160ms` 收起；触屏禁用 |
| 3 | **DropdownMenu** | 顶栏工具坞 / 行内更多 | `8px` 圆角；行高 `32px` | 2 帧取焦；`↑↓`/`Enter`/`Esc` | `Esc` 单段关闭；点外关闭 |
| 4 | **Submenu** | 菜单内二级 | 与父同级；`8px` | `→` 展开 / `←` 返回 | 父级关闭时一并关闭；仅父子豁免互斥 |
| 5 | **ContextMenu** | 右击消息/树节点/Diff 行 | 最小 `200px`；`8px` | 2 帧取焦；`Shift+F10` 可开 | 点外/`Esc` 关闭；命中项不超过 8 行则滚动 |
| 6 | **Select** | 设置页枚举 | 触发同高 `32px`；面板 `8px` | `↑↓`/`Enter`；`Esc` | 单活互斥；设置弹窗内用 `priority=95` |
| 7 | **Combobox** | 模型/思考/字体可搜索 | 宽 ≥ 触发宽；`8px` | 输入态 `Esc` 先清空再关闭 | 选中后回焦输入 |
| 8 | **@ Mention** | 输入舱 `@` | 锚点上 `8px`；宽 `320px`；`12px`；行 `34px` | 2 帧取焦；`↑↓`/`Enter`/`Esc` | IME 组合中 `Enter` 不确认 |
| 9 | **Slash Skills** | 输入舱 `/` | 同上；命中 ≤ 8 行 | 同上；纯内存 `<1ms` | 无结果展示空态，不关闭 |
| 10 | **File/Symbol `#`** | 输入舱 `#` | 同上；文件行 `48px` | 同上；`Tab` 切分区 | 索引未就绪时提示而非报错 |
| 11 | **Command Palette** | `Ctrl/Cmd+K` | `640×440`；`16px`；搜索区 `52px` | 搜索框恒持焦；列表光标 `↑↓`/`Ctrl+N/P`；`↵` 执行 | 双段 `Esc`：先清空再关闭并还焦 |
| 12 | **Dialog Modal** | 设置/配对/提交/回退 | 设置 `820×580`；配对 `580`；提交 `540`；回退 `480`；`18px` | 2 帧取焦；焦点闭环；`Esc` 关（不冒泡到 `StopTurn`） | 遮罩 `modalScrim`；关闭还焦原触发器 |
| 13 | **Sheet / Drawer** | 窄屏侧栏、Bottom Sheet | 左/右滑出；移动高 `0.52/0.78` 视口；`18px` | 打开取焦首个可操作项 | 手势下滑关闭；背景 `inert` |
| 14 | **Toast** | 全局轻提示/失败归因 | 底部居上 `24px`；`12px`；最大 `480px` | 不抢焦、不阻断 | `3.5s` 自消退；同屏最多 3 条 |

**实现原语**（`soxu-ui/src/popup.rs`）：`deferred(anchored().position(..).snap_to_window_with_margin(px(8)))` + `dismissible()`（`.occlude()` + `.on_mouse_down_out`）+ `focus_after_layout()`（两帧取焦）+ `place()`（四边翻转与钳制）。
**单活互斥**：新开非模态浮层自动关闭上一个（父子 Submenu 除外）；`priority`：`Dialog 70`、`Palette 80`、弹窗内下拉 `95`、`Toast 100`。

---

## 5. Popup 9 项自动化验收（缺一即 `REQUEST-CHANGES`）

1. **穿透阻断**：浮层内点击与滚轮被 `.occlude()` 100% 拦截，底层增量 `== 0`。
2. **Toggle 幂等**：点触发器打开 → 再点同一触发器单次关闭。
3. **2 帧聚焦与还焦**：第 2 帧焦点落入浮层；关闭后还焦原 `FocusHandle`。
4. **键盘隔离 + 双段 `Esc`**：`Esc` 不触发底层 `StopTurn`，含搜索框时先清空再关闭。
5. **IME 保护**：`marked_text_range().is_some()` 时 `Enter`/`Esc` 不确认、不关闭。
6. **边缘翻转与极窄视口**：右下角与 `800×480` 下 100% 落在可见区、零裁切。
7. **单活互斥与模态穿透**：A/B 互斥；设置内下拉 `priority=95` 可点。
8. **退场 `inert()` 与虚拟时钟**：退场中点击/`Enter` 不二次触发；`reduce_motion` 首帧卸载。
9. **局部重绘**：轻量 Popover/Tooltip 开关时兄弟 `.cached()` 渲染增量 `== 0`。

---

## 6. T1–T4 动效矩阵（tokens.json → motion）

| 层级 | 场景 | 时长 / 曲线 | GPUI 实现约束 |
| --- | --- | --- | --- |
| **T1 微交互** | hover / press / 行级揭示 | hover `150ms`、press `100ms`、`ease_fast` | 只改背景/描边透明度，零位移零重排；系统 caption 三键 `0ms` 例外 |
| **T2 容器** | 侧栏推拉、工具坞展开、队列条 | panel `220ms`、dock 展开 `220ms` `ease_out_expo`、延迟 `40/160ms` | 拖拽中 `0ms`；折叠键 `220ms`；宽度插值不触发兄弟重绘 |
| **T3 浮层** | Popup/Dialog/Sheet 入退场 | 入 `220ms` `ease_out_expo`，退 `150ms` `ease_fast`；Sheet `260ms` | 退场 `inert()`；`reduce_motion` 下 `0ms` 首帧切换 |
| **T4 主题 / 状态** | 主题旋变、审批坍缩、流式脉冲 | 主题 `340ms`（图标 `280ms`）；审批坍缩 `200ms` `ease_in_out`；流式 ≤ `8.3Hz`、脉冲 ≤ `30Hz` | 径向渐变用 `Hsla` 插值；`reduce_motion` 跳帧；流式合批与末帧 flush |

**动效红线**：不得使用重排高开销滤镜；所有 T1/T2 动效须有虚拟时钟 + `reduce_motion` 单测；独立区域维持 `.cached()` 与兄弟零波及断言。

---

## 7. 常见禁令（审核直接判 `REQUEST-CHANGES`）

1. Unicode / Emoji 充当结构图标（`▸ ▾ ● ⚙ ✕ ↑ ⊗` 等），或混用手搓 `<svg>`、位图。
2. 业务文案使用 `text_ghost`；空态说明、路径、时间戳不得用低对比灰。
3. 同一画面出现双输入舱；空态叠加说明墙或常驻新手引导。
4. 左侧 `3px` 加宽色带表达审批/提问等级（必须四边等宽 `1px` 细描边）。
5. 高危审批不禁用「本会话允许」，或默认焦点不在「拒绝并指导」。
6. 权限按钮、`+`、`@` 折叠进「更多」菜单；或「移交」按钮选目标后改变图标/文字。
7. 点击交付「尚未接入 / 随 #307 接线」占位 Toast 的死按钮。
8. 裸 `rgb(` / `rgba(` / `hsla(` 与非 tokens 登记值的 `px(13)` 类魔术数。
9. 用 `window.refresh()` 击穿 `Entity::cached`；同帧重入 `Entity` 更新不 `cx.notify()`。
10. 把 `"secondary-"` 直接传给 `KeyBinding::new`，或硬编码 `"cmd-"` 前缀。
11. 嵌套滚动缺 `.min_h_0()` / `.min_w_0()`；浮层未用 `deferred + anchored + occlude + on_mouse_down_out`。

---

## 8. 单文件体量与交付自检

- 新增/重构渲染文件软上限 **500 行**；`> 500` 输出 WARN，`> 750` 在 `verify-gui-hygiene -Strict` 计阻塞。
- 提交前必跑：`node scripts/verify-design-system.mjs`、`node scripts/sync-i18n.mjs --check`、`pwsh -NoProfile -File scripts/verify-gui-hygiene.ps1`（Wave F 用 `-Strict`）。
- 文案一律走 `design-system/soxu/i18n/*.json` 与强类型 `MsgKey`；渲染代码禁止裸中文字面量（`tracing::*` 日志除外）。
- UI 控件必须与协议能力接线：无真实 RPC 时明确禁用并给出中文指引，禁止占位 Toast。
