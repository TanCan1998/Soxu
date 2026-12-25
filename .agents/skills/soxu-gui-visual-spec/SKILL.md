---
name: soxu-gui-visual-spec
description: "Soxu 四栏像素规格、14 类 Popup 契约、T1–T4 动效矩阵与 UI 红线速查。任何布局、浮层、动效、设置页或时间线开发与审核前必须读取并对照。"
---

# Soxu GUI 视觉规格速查

> 页面布局与数值按[主规范](../../../design-system/soxu/MASTER.md)及其页面索引核对。
> **数值纪律**：任何尺寸、圆角、字号、时长必须来自 `tokens.json` / `soxu-ui::theme::tokens`；`px(N)` 只允许 4/8 刻度与 tokens 已登记值，禁止魔术数。

---

## 1. 布局与文字

按[工作台](../../../design-system/soxu/pages/01-desktop-workbench.md)验证四栏、三条横梁与断点。表面、文字按[设计令牌](../../../design-system/soxu/tokens.json)取值。

## 2. 输入舱三态投递契约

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

## 3. 14 类 Popup 浮窗契约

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

## 4. Popup 9 项自动化验收（缺一即 `REQUEST-CHANGES`）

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

## 5. 动效

按[字体与动效](../../../design-system/soxu/pages/07-settings-fonts-and-motion.md)核验 T1–T4 曲线、时长和减弱动效。320px 浮层的禁用原因单独换行，覆盖高度、裁切与禁用点击。

## 6. 常见禁令（审核直接判 `REQUEST-CHANGES`）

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

## 7. 单文件体量与交付自检

- 体量与回归证据见[审核模板](../../../docs/ops/REVIEW-TEMPLATE.md)。
- 文案一律走 `design-system/soxu/i18n/*.json` 与强类型 `MsgKey`；渲染代码禁止裸中文字面量（`tracing::*` 日志除外）。
- 控件接线与原始检查输出按审核模板逐项取证。
