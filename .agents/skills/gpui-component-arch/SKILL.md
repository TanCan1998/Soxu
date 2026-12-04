---
name: gpui-component-arch
description: "Soxu 自定义 GPUI 组件库架构与 API 设计规范。设计或重构 crates/soxu-ui 组件、拆分 Entity/RenderOnce 边界、定义 Builder/Props/Callbacks/Rustdoc 时必须读取并遵守。"
---

# GPUI 组件架构与 Ergonomics 规范

> 规范 `crates/soxu-ui` 零业务依赖组件原语与 `crates/soxu-desktop` 业务视图之间的分层边界、状态拆分、Builder 约定与健壮性底线。

---

## 1. Crate 分层与单向依赖边界（MUST）

- **MUST** 保持 `crates/soxu-ui` **零业务依赖**：
  - 允许依赖：`gpui`（`gpui-pre =0.3.14`）、`accesskit = "=0.24.1"` 及轻量通用基础工具 crate（需先用 `cargo info` 核实最新稳定版）。
  - 严禁依赖：`soxu-core`、`soxu-protocol`、`soxu-daemon`、`soxu-git`、`soxu-drivers`、`tokio` 或任何会话/消息领域结构。
- **MUST** 由 `crates/soxu-desktop` 单向依赖 `soxu-ui` 并负责：
  - Daemon WebSocket 订阅、分域业务 Store、工作区/会话/面板编排与快捷键动作派发；
  - 通过 `crates/soxu-desktop/src/theme/mod.rs` 对 `soxu-ui::theme` 进行薄层重导出，**禁止保留双轨主题桥接或 `gpui-component`**。
- **MUST** 遵循 `crates/soxu-ui` 既定模块归属表，新原语按职责归位：

| 模块 | 职责边界 | 核心公开入口（已实证） |
| --- | --- | --- |
| `theme` / `assets` | 设计令牌单源生成、明暗色板、内嵌 SVG 图标 | `Palette`, `ThemeMode`, `ThemeState`, `Icon`, `SoxuAssets`, `px`, `sp` |
| `a11y` / `keynav` / `press` | 无障碍节点桥接、方向键/Tab 步进、真实按压状态 | `a11y::A11yExt`, `keynav::{KeyStop, ActivationExt, step_within}` |
| `measure` / `motion` | Prepaint 几何回传、高刷步进与静止节流器 | `PrepaintMeasure`, `motion::{lease, tick, stride, indicator_interval}` |
| `popup` / `scrollbar` / `splitter` | 浮层定位遮挡、Overlay 滚动条、拖拽分栏 | `popup::{place, floating, dismissible}`, `scrollbar::{ScrollbarState, vertical, horizontal}` |
| `text_input` / `text_editor` | 单/多行模型、UTF-16 转换、IME 与选区渲染 | `TextModel`, `utf16_len`, `byte_index_of_utf16`, `TextEditorState` |
| `frame_probe` / `redraw` | `SOXU_FRAME_LOG` 探针、`#[cfg(test)]` 局部重绘断言 | `frame_probe::{init, frame_started, marker}`, `redraw::{drawing, renders}` |
| `components` | 标准化复合控件（按钮、代码卡、Hover 停靠槽等） | `Button`, `ButtonVariant`, `CodeView`, `CodeRole`, `HoverExpandDock` |

---

## 2. 有状态 vs 无状态组件拆分准则（MUST / SHOULD）

| 组件类别 | 推荐形态 | 典型示例 | 生命周期与缓存策略 |
| --- | --- | --- | --- |
| 纯展示 / 轻量交互原语 | `#[derive(gpui::IntoElement)]` + `impl RenderOnce` | `Button`、`Badge`、`Tag`、`Divider`、`CodeView`、`HoverExpandDock` | 无长驻字段；需要跨帧瞬时焦点或按压态时调用 `window.use_keyed_state(id.clone(), cx, ...)` |
| 持久化输入 / 滚动器 | 独立 `FooState`（`Entity<FooState>` + `Focusable`）+ 轻量 `FooElement`（`RenderOnce` 壳） | `TextInput` / `TextInputState`、`TextEditor` / `TextEditorState`、`OverlayScrollbar` / `ScrollbarState` | 文本、UTF-16 光标、IME 预编辑、Undo 栈、滚动偏移归 `Entity<FooState>`；视图壳每帧零拷贝借用句柄装配样式 |
| 业务视图 / 局部缓存块 | `struct PanelView` + `impl Render` + 外包 `.cached(StyleRefinement)` | 侧栏、会话时间线、底部 `ComposerView`、独立右面板 | 每个面板只 `cx.observe` 自身相关域 Store，外层用 `entity.clone().cached(style)` 实现零重绘隔离 |
| 高频循环动效微叶 | 独立极小 `Entity<PulseDot>` + `impl Render` | 运行中状态脉冲点、流式加载条 | 将每帧 VSync 刷新锁在 `< 24px` 微叶实体内，绝不让父视图或消息列表跟着重绘 |

### 标准 `State` + `RenderOnce` 视图壳拆分示例

```rust
/// 持久化状态实体：负责文本、光标、IME 与 FocusHandle
pub struct TextEditorState {
    focus_handle: gpui::FocusHandle,
    // 内部 TextModel、选区与 marked_text_range ...
}

impl gpui::Focusable for TextEditorState {
    fn focus_handle(&self, _cx: &gpui::App) -> gpui::FocusHandle {
        self.focus_handle.clone()
    }
}

/// 轻量视图壳：每帧组装样式并透传状态实体引用
#[derive(gpui::IntoElement)]
pub struct TextEditor {
    id: gpui::ElementId,
    state: gpui::Entity<TextEditorState>,
    placeholder: gpui::SharedString,
    disabled: bool,
}
```

- **MUST** 禁止在 `render()` 中现建 `cx.new(|cx| ...State::new(...))`（每帧分配新实体会丢失全部状态与焦点）；持久化状态只能在构造期初始化或由 `window.use_keyed_state` 稳定托管。

---

## 3. 流式 Builder、Trait 透传与 `ElementId` 策略（MUST / SHOULD）

以 `crates/soxu-ui/src/components/mod.rs` 中的 `Button` 为基线：

1. **MUST 对所有可交互、可聚焦或有动画/滚动状态的组件强制接收 `id: impl Into<ElementId>` 作为首参**：
   - 同组件多实例渲染（如列表行操作按钮）必须要求调用方提供唯一稳定的 `ElementId`（例如 `("row-btn", idx)` 或 `SharedString`）。
2. **SHOULD 统一 Builder 链式签名风格**：
   - 入参灵活泛化：文案与标识符优先 `impl Into<SharedString>` / `impl Into<ElementId>`；
   - 装饰槽位：`leading(mut self, icon: Icon)`、`trailing(mut self, icon: Icon)`、`kbd(mut self, kbd: impl Into<SharedString>)`；
   - 变体与状态：`variant(...)`、`size(...)`、`disabled(bool)`、`selected(bool)`、`loading(bool)`；
   - 语义化事件：`on_click(impl Fn(&mut Window, &mut App) + 'static)`、`on_toggle(impl Fn(bool, &mut Window, &mut App) + 'static)`、`on_select(impl Fn(usize, &mut Window, &mut App) + 'static)`。
3. **SHOULD 为通用容器组件实现标准 Trait 透传**：
   - 容器类结构持有 `style: gpui::StyleRefinement` 与子元素列表，实现 `Styled`（返回 `&mut self.style`）与 `ParentElement`（`extend`）：

```rust
#[derive(gpui::IntoElement)]
pub struct PanelCard {
    style: gpui::StyleRefinement,
    children: smallvec::SmallVec<[gpui::AnyElement; 4]>,
}

impl gpui::Styled for PanelCard {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        &mut self.style
    }
}

impl gpui::ParentElement for PanelCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}
```

   - **MUST NOT** 在受控原子控件（如 `Button`）上盲目透传裸 `InteractiveElement` 导致内部 `on_click` / `track_focus` 被外部覆写破坏；仅高自由度容器按需透传。

---

## 4. 受控 / 非受控与 Slot 自定义渲染规范（SHOULD / MUST）

- **受控组件（Controlled）**：业务核心真值（如当前选中 Tab、开关状态、过滤器值）由父级持有，子组件只读取值并通过 `on_select` / `on_toggle` / `on_change` 上报意图；**MUST** 避免组件内另存一份平行真值副本造成撕裂。
- **非受控瞬时态（Uncontrolled）**：仅限于纯粹 UI 表现态（如 `Button` 的鼠标按压态、`HoverExpandDock` 的 40ms/160ms 展开定时器、Popover 打开开关），通过 `window.use_keyed_state` 就地管理。
- **Slot 与动态渲染器**：
  - 静态插槽接收 `impl IntoElement` 并内部立即 `.into_any_element()`；
  - 列表或下拉菜单项自定义渲染接收 `Rc<dyn Fn(&Item, bool, &mut Window, &mut App) -> AnyElement>`，**MUST** 在签名中只暴露公共状态参数（如是否选中、只读条目切片），不泄露 crate 内部私有实现结构；
  - 在事件回调中需要更新所属视图时，在视图内通过 `cx.listener(...)` 绑定并由 `soxu-ui` 回调透传 `(&mut Window, &mut App)`，避免回调捕获强引用 `Entity` 引起同帧重入。

---

## 5. 健壮性、并发边界与 Rustdoc 红线（MUST）

1. **MUST 遵守工作区 lint 与零 panic 底线**：
   - `unsafe_code = "forbid"`、`unwrap_used = "warn"`、`dbg_macro = "warn"`、`todo = "warn"`；
   - `crates/soxu-ui` 公共源码及所有回调内**严禁**使用 `.unwrap()`、`.expect()`、`panic!()` 或裸切片 `s[a..b]`（必须用 `.get(a..b)` 与 `saturating_*` 防御 UTF-8/UTF-16 越界与空集合访问）。
2. **MUST 为所有公开 API 编写简体中文 Rustdoc**：
   - 每个 `pub struct`、`pub enum`、`pub trait`、`pub fn` 均应标注核心职责、交互行为与是否依赖前置状态（如需要外层 `ThemeState`、必须传入唯一 `ElementId`）。
3. **SHOULD 控制单文件体量与导出收敛**：
   - 超过 350 行的复合组件拆分子模块（`state.rs`、`element.rs`、`tests.rs`），并在 `src/lib.rs` 与 `components/mod.rs` 统一导出公共符号。

---

## 6. 多组件组合与桌面端薄层适配规范（MUST / SHOULD）

1. **MUST** 保持 `crates/soxu-desktop/src/theme/mod.rs` 为极薄重导出层：只重新导出 `soxu_ui::theme::{tokens, palette, state}` 与便捷别名，**禁止**在 `soxu-desktop` 中复制第二套色板或重新发明 px/圆角常量。
2. **MUST** 对复用 `HoverExpandDock`、`CodeView`、`OverlayScrollbar` 等的业务列表项保持轻量：
   - 列表行数据转换为只读轻量 ViewModel / props 传入 `RenderOnce` 控件，避免把 `tokio::sync::RwLock` 或完整协议报文直接塞进 UI 组件库类型里。
3. **SHOULD** 复杂容器（如侧栏工作区树、右侧 Inspector、Composer 工具栏）按下面三层拆分：
   - **Store 层（`soxu-desktop`）**：持有业务状态与事件流，变更时仅 `cx.notify()` 对应小域；
   - **壳层 View（`soxu-desktop`，`impl Render` + `.cached(...)`）**：`cx.observe` 对应 Store 并组合 `soxu-ui` 控件；
   - **纯原语控件（`crates/soxu-ui`，`#[derive(IntoElement)]` + `RenderOnce`）**：与业务零耦合，可在无 Daemon 环境下独立单元测试。
4. **SHOULD** 新增任何第三方基础 crate 到 `crates/soxu-ui/Cargo.toml` 前，必须实测 `cargo info -q --registry crates-io <crate>` 核对最新稳定版，并确认不会拉入多版本冲突的 `gpui` 或 `accesskit`。

---

## 7. 架构审查检查清单

- [ ] `crates/soxu-ui` 无业务 crate 依赖，主题通过 `soxu-desktop/src/theme/mod.rs` 薄层重导出。
- [ ] 状态与视图清晰拆分，循环动效已隔离至微叶 `Entity`，静态面板具备 `Entity::cached` 能力。
- [ ] 交互控件首参强制 `ElementId`，Builder 命名、`Styled`/`ParentElement` 透传风格一致。
- [ ] 公共源码 0 `.unwrap()` / `.expect()` / `unsafe` / 裸切片，公开符号 100% 中文 Rustdoc。
