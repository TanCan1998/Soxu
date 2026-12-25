---
name: gpui-layout-theming
description: "Soxu GPUI 主题令牌、Taffy Flexbox 布局、浮层（Overlay）及高刷局部重绘性能规范。调整样式、主题、滚动容器、弹窗浮层、列表或动画时必须读取并遵守。"
---

# GPUI 主题、Taffy 布局与浮层规范

> 确保桌面端界面与 `design-system/soxu` 单源设计令牌 100% 同源，根治 Taffy 弹性盒高频坍塌与滚动失效坑，并守住 90–144Hz+ 高刷与局部重绘性能红线。

---

## 1. 主题系统与 Design Token 单源约束（MUST）

静态和兄弟活动期分别测掩码与焦点环对重绘的影响。终端颜色随主题同步切换，默认文字对比度至少 7:1，非灰阶 ANSI 至少 4.5:1。

- **MUST** 坚持单一设计令牌事实源链路：
  1. 编辑源：`design-system/soxu/tokens.json`（及 `design-system/soxu/MASTER.md`）；
  2. 同步命令：`node scripts/sync-design-tokens.mjs` → 自动生成 `crates/soxu-ui/src/theme/tokens.rs`；
  3. 门禁校验：`node scripts/verify-design-system.mjs`（同时核对桌面端令牌与 Web CSS 一致性）。
- **MUST NOT** 手工直接改写生成的 `tokens.rs`，也不得意外修改 `design-system/soxu/preview.html`。
- **MUST** 在组件和视图中全部通过 `Palette`、`ThemeState`、`tokens`、`px()` 与 `sp()` 取色值和尺寸：
  - 禁止裸写十六进制颜色（如 `gpui::rgb(0x1e1e1e)`）或魔法间距数字；
  - 特殊结构线宽（如 1px 分割线、最小热区）应从 `tokens` 语义常量引用，保证高分屏缩放与规范统一。
- **MUST** 支持 `ThemeMode::System | Light | Dark` 无缝切换：
  - 宿主在启动时通过 `soxu_ui::init(cx)` 初始化 `ThemeState`，并在 `window.observe_window_appearance` / 主题切换触发后更新全局 `ThemeState`，通知观察者局部刷新，严禁保留双轨桥接层。

---

## 2. Taffy Flexbox 高频踩坑与解法（MUST）

GPUI 布局引擎为 Taffy，以下五类布局缺陷在桌面端实测极易触发，编码时必须直接套用标准写法：

1. **嵌套可滚动区域滚不动 / 内容被截断**：
   - 根因：Taffy 默认 `min_height: auto` / `min_width: auto`，导致 Flex 子项向父容器索取完整内容尺寸，`.overflow_y_scroll()` 或 `uniform_list` 失去约束。
   - **MUST 解法**：从窗口内容根到滚动元素本身的**每一层 Flex 祖先**均沿主轴补 `.min_h_0()`（纵向滚动）或 `.min_w_0()`（横向滚动）：

```rust
div()
    .flex()
    .flex_col()
    .size_full()
    .min_h_0() // 关键：允许纵向压缩
    .child(top_toolbar)
    .child(
        div()
            .id("message-scroll-area")
            .flex_1()
            .min_h_0() // 关键：使滚动容器拿到视口剩余高度
            .overflow_y_scroll()
            .child(timeline_list),
    )
```

2. **长文本撑破同行右侧按钮 / 徽标**：
   - **MUST** 在弹性文字容器上组合 `.flex_1().min_w_0().overflow_hidden()`（或配合 `.truncate()`），并给右侧固定操作按钮加 `.flex_shrink_0()`。
3. **侧栏折叠 / 展开引起内部文字每帧重排卡顿**：
   - **MUST** 采用「外层裁切 + 内层恒宽」布局：动画只插值外层容器 `.w(cur_width).overflow_hidden()`；内层容器固定目标全宽 `.w(target_width).flex_shrink_0()`，避免每帧折行重算。
4. **Hover 显隐辅助按钮造成文字左右抖动**：
   - **SHOULD** 复用 `HoverExpandDock` 模式：提前为辅助区预留宽度或走独立覆盖层，配合短延时（展开 40ms / 收起 160ms）防误触闪烁。
5. **动态高度多行输入框撑满整个窗口**：
   - **MUST** 为 `TextEditor` 容器显式绑定最小与最大高度（如 `.min_h(px(...)).max_h(px(...))`）并开启内部纵向滚动与 `soxu_ui::scrollbar::vertical(...)`。
6. **滚动区域内弹窗、绝对定位与边框防挤压**：
   - **SHOULD** 保持所有 `border_1()` / `px` 宽度基于 `tokens` 语义值定义，固定边栏和图标列统一加 `.flex_shrink_0()`，禁止在弹性居中槽中遗漏 `.items_center()` 与 `.justify_between()`。
   - **MUST** 将需要随滚动位置偏移但脱离剪裁的浮动提示交给 `anchored()` 计算窗口空间位置，严禁手算脆弱的硬编码 `top`/`left` 坐标。
   - **MUST** 确保 `uniform_list` 外层容器具备确定高度（来自父链 `.flex_1().min_h_0()` 或显式 `.h(...)`），且每个渲染项具有一致行高；当行高随字体缩放变化时，务必通过统一的字号令牌同步调整。
   - **SHOULD** 为每个长列表保留空态占位组件（Empty State），空列表与加载态切换时不产生高度跳变。

---

## 3. 浮层组件规范（Popover / Dropdown / Modal / Tooltip / ContextMenu）

- **MUST** 使用原生 `deferred(...)`（`elements/deferred.rs`）与 `anchored()`（`elements/anchored.rs`）组合，或直接调用 `soxu_ui::popup::{floating, place, dismissible}`，确保浮层脱离祖先 `overflow_hidden` 裁切且绘制在正确优先级（`.with_priority(n)`）：

```rust
gpui::deferred(
    gpui::anchored()
        .anchor(gpui::Anchor::TopLeft)
        .position(anchor_point)
        .snap_to_window_with_margin(gpui::px(8.0))
        .child(
            gpui::div()
                .id("popover-surface")
                .occlude() // 阻断点击与滚轮穿透到底层
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    this.close(window, cx);
                }))
                .child(menu_items),
        ),
)
.with_priority(10)
```

- **MUST** 严格落实浮层四要素：
  1. 遮挡穿透：浮层根节点调用 `.occlude()`，防止点击或滚轮穿透至底层列表或输入框；
  2. 外部关闭：注册 `.on_mouse_down_out(...)` 并在激活态监听 `Escape` 动作关闭；
  3. 焦点收放：模态对话框（Modal）打开时保存触发源 `FocusHandle`、调用 `window.focus(...)`（或 `popup::focus_after_layout`）切换焦点到对话框并加 `.tab_group()` 约束 Tab 环绕，关闭时还原原焦点；
  4. 位置贴边：使用 `.snap_to_window()` 或 `.snap_to_window_with_margin(...)` 避免屏幕边缘裁切溢出。
- **SHOULD** 对 Tooltip 采用非抢占焦点设计与适度延迟（350–500ms），不截获鼠标点击事件。

---

## 4. 大列表、局部缓存与原生高刷动效（MUST / SHOULD）

1. **虚拟滚动选型**：
   - 等高集合（会话列表、命令面板、文件树平铺）**MUST** 使用 `uniform_list(id, count, |range, window, cx| ...)`：
     ```rust
     gpui::uniform_list("workspace-list", items.len(), move |range, _window, cx| {
         range
             .map(|idx| render_row(&items[idx], idx, cx))
             .collect()
     })
     .flex_1()
     .min_h_0()
     ```
   - 不等高流式内容（对话消息流、代码块混排）使用 `list(ListState, ...)` 或分域缓存卡片；**MUST NOT** 用普通 `.children(...)` 一次构建数千个复杂节点。
2. **自定义 `Element` 与 `canvas` 边界**：
   - 优先组合 `div()`，仅在自定义几何回传（`PrepaintMeasure`）、自绘滚动条滑块或光标/选区高亮渲染时使用 `Element` 三阶段或 `canvas(prepaint, paint)`；
   - **MUST** 保证 `request_layout` 仅算尺寸、`prepaint` 注册 Hitbox 与裁剪测量、`paint` 只读绘图零状态副作用。
3. **高刷流畅动效 + 严格局部重绘**：
   - **MUST** 前台交互与循环动效默认跟随显示器原生 VSync（Windows `DwmFlush` 原生支持 90Hz / 120Hz / 144Hz+），**禁止**硬编码 15～30Hz 降频；极端高压下需温和限帧时也必须守住 >= 60Hz 流畅底线；
   - **SHOULD** 优先用原生 `SpringAnimation` / `.with_spring(...)` / `Animation::new(...).repeat_synced()`，并按 `cx.reduce_motion()`（定义在 `App` 上）在系统开启减弱动效时切换为瞬态定位：

```rust
if cx.reduce_motion() {
    panel.w(target_width)
} else {
    panel.with_spring("sidebar-width", spring_anim, |this, width| this.w(gpui::px(width)))
}
```

   - **MUST** 对独立不常变的区域使用 `entity.clone().cached(StyleRefinement)` 隔离重绘边界（在 `bounds`、`content_mask`、`text_style`、`opacity` 未变且 `!dirty_views` 且 `!window.refreshing` 时直接复用 `prepaint`/`paint`）；严禁调用 `window.refresh()` 击穿全窗缓存。
   - **SHOULD** 开发期通过 `SOXU_FRAME_LOG` 配合 `soxu_ui::frame_probe::{frame_started, marker}` 观测真实帧率与冗余重绘。

---

## 5. `SOXU_FRAME_LOG` 帧探针与 `Entity::cached` 隔离准则（MUST / SHOULD）

1. **MUST** 满足 `Entity::cached(StyleRefinement)` 全部复用前置条件（`src/view.rs:544-560`）：
   - 仅当传入父级布局的 `bounds`、`content_mask`、`text_style`、`opacity` 均未改变，且自身不在 `dirty_views`，且窗口未执行 `window.refresh()` 时，GPUI 才会跳过子树直接执行 `reuse_prepaint` + `reuse_paint`。
   - **推论**：任何动画中改变外层静态面板自身 `opacity` 或容器 `bounds` 的做法都会击穿缓存；若需面板滑入/滑出，应将动画约束在独立包裹层或使用「外层裁剪 + 内层恒宽」模式。
2. **MUST** 将高频心跳或流式指示器与高文本密度区域（消息时间线、代码 diff）完全分树隔离：
   - 指示灯单独挂 `Entity<PulseDot>`，消息时间线保持静默或分卡片 `Entity::cached`，严禁把流式进度条 `cx.notify()` 挂在 Shell 根节点上。
3. **SHOULD** 在开发与性能优化期利用 `soxu-ui::frame_probe`（配合环境变量 `SOXU_FRAME_LOG=1`）：
   - 在根视图 `render` 开头调用 `soxu_ui::frame_probe::frame_started()`，尾部 `.children(soxu_ui::frame_probe::marker())`；
   - 默认未开启探针时零额外渲染开销，开启后可直观量化各子面板重绘频次与帧间隔，防止隐性掉帧回退。
4. **MUST** 保留所有可滚区对滚轮事件的平滑响应：使用 `soxu_ui::scrollbar::{ScrollbarState, vertical, horizontal}` 时确保 `ScrollbarState` 跨帧稳定（`Rc::clone` 或存在视图字段中），防止拖拽滑块中途状态丢失。

---

## 6. 主题与布局验收清单

- [ ] 仅通过 `Palette` / `tokens` 取样式，`node scripts/verify-design-system.mjs` 通过，Light/Dark 切换正确。
- [ ] Flex 滚动与截断链路完整（`.min_h_0()` / `.min_w_0()` / `.overflow_hidden()`），侧栏折叠无重排。
- [ ] 浮层使用 `deferred` + `anchored` + `.occlude()` + `.on_mouse_down_out` + `Escape`。
- [ ] 高刷动画按 `cx.reduce_motion()` 降级，循环动效隔离至微叶实体且 `Entity::cached` 未被 `window.refresh()` 破坏。
