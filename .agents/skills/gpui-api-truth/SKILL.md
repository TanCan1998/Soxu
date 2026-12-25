---
name: gpui-api-truth
description: "Soxu GPUI防幻觉事实源与 API 签名速查。编写、修改或排查 crates/soxu-ui 与 crates/soxu-desktop 任何 GPUI 代码前必须读取并遵守。"
---

# GPUI API 事实源与防幻觉规约

> 本技能记录 Soxu 锁定的 `gpui-pre` 的本地源码实证签名与安全红线。**禁止凭记忆编写或猜测任何 GPUI API。**

---

## 1. 锁定版本与本地源码定位（MUST）
- 以[工作区清单](../../../Cargo.toml)、[锁文件](../../../Cargo.lock)及 [UI](../../../crates/soxu-ui/Cargo.toml)、[桌面](../../../crates/soxu-desktop/Cargo.toml)依赖为准。查本地源码后再写代码，禁照搬私有补丁。
- 在工作树根按锁文件定位 Cargo 注册表里的确切版本。对同名多版本先核对依赖来源。

```powershell
$metadata = cargo metadata --locked --offline --format-version 1 | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "请先核实本地依赖完整性" }
$metadata.packages | Where-Object name -in 'gpui-pre','gpui-pre-scheduler','gpui-pre-platform','accesskit' |
    Select-Object name, version, manifest_path
```

从对应 manifest_path 旁的 `src` 目录用 `rg` 查 `Render`、`EntityInputHandler`、`KeyBinding` 等具体定义。事件驱动的变更在绘制期外提交并通知，避免缓存复用旧帧。

## 2. 核心渲染与元素 Trait 真实签名（`src/element.rs` / `src/styled.rs`）

### 2.1 `Render` vs `RenderOnce`（MUST 严守参数顺序：`window` 在前，`cx` 在后）

```rust
// 有状态视图：挂在 Entity<T> 上使用
pub trait Render: 'static + Sized {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement;
}

// 无状态 / 轻量构造器视图壳：配合 #[derive(gpui::IntoElement)]
pub trait RenderOnce: 'static {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement;
}
```

### 2.2 `IntoElement`、`ParentElement`、`Styled` 与 `Element`

```rust
pub trait IntoElement: Sized {
    type Element: Element;
    fn into_element(self) -> Self::Element;
    fn into_any_element(self) -> AnyElement;
}
// 所有 IntoElement 自动获得 FluentBuilder（.when / .when_some / .map）

pub trait ParentElement {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>);
    fn child(mut self, child: impl IntoElement) -> Self where Self: Sized;
    fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self where Self: Sized;
}

pub trait Styled: Sized {
    fn style(&mut self) -> &mut StyleRefinement;
    // 其余布局/样式链式方法由 gpui_macros::style_helpers!() 与 visibility_style_methods!() 生成
}

pub trait Element: 'static + Sized {
    type RequestLayoutState: 'static;
    type PrepaintState: 'static;
    fn id(&self) -> Option<ElementId>;
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>>;
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState);
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState;
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    );
}
```

---

## 3. 状态实体、订阅、异步任务与内存安全（MUST）

| 类型 / 上下文 | 本地实证方法与签名要点 | 硬性安全约束 |
| --- | --- | --- |
| `Entity<T>` | `entity_id()`, `downgrade() -> WeakEntity<T>`, `read<'a>(&'a App) -> &'a T`, `read_with(cx, f)`, `update(&mut C, \|&mut T, &mut Context<T>\|)`, `update_in(&mut C, \|&mut T, &mut Window, &mut Context<T>\|)`, `cached(StyleRefinement) -> ViewElement<Entity<T>>` | **MUST** 禁止同一 `Entity<T>` 在更新闭包内再次 `read`/`update` 自身，否则触发 `double_lease_panic` |
| `WeakEntity<T>` | `upgrade() -> Option<Entity<T>>`, `update<C, R>(&mut C, ...) -> anyhow::Result<R>` | **MUST** 在跨异步 `.await` 或长生命闭包中只持 `WeakEntity<T>`，避免循环强引用导致视图无法释放 |
| `Context<T>` | `entity() -> Entity<T>`, `weak_entity()`, `notify()`, `observe(&Entity<W>, cb) -> Subscription`, `subscribe<T2, Evt>(&Entity<T2>, cb) -> Subscription`, `spawn(AsyncFnOnce(WeakEntity<T>, &mut AsyncApp) -> R) -> Task<R>`, `listener(cb)`, `focus_handle()` | **MUST** 在任何影响画面状态变更后调用 `cx.notify()` |
| `Subscription` | `detach(self)`（`src/subscription.rs:262`） | **MUST** 存入实体字段（如 `_subscriptions: Vec<Subscription>`）随实体销毁自动解绑，或明确长驻后显式 `.detach()`；丢弃即退订 |
| `Task<T>` | `detach(self)`（`gpui-pre-scheduler` `executor.rs`） | **MUST** 保存至实体字段（实现新任务覆盖旧任务即取消）、`.await` 或 `.detach()`；直接丢弃局部变量会立刻取消后台 future |

### `observe` / `subscribe` / `spawn` 正反例速查

```rust
// 正例：Subscription 由 _subscriptions 持有，异步回调经 WeakEntity 更新
let sub = cx.observe(&theme_state, |this, _state, cx| {
    this.sync_theme(cx);
    cx.notify();
});
self._subscriptions.push(sub);

self._task = cx.spawn(async move |weak, cx| {
    let data = fetch_async().await;
    let _ = weak.update(cx, |this, cx| {
        this.apply(data);
        cx.notify();
    });
});
```

---

## 4. 交互、浮层、窗口、缓存与版本差异陷阱（MUST）

- **交互 Trait（`src/elements/div.rs`）**：
  - `InteractiveElement`：`interactivity()`、`group`、`track_focus(&FocusHandle)`、`tab_stop(bool)`、`tab_index(isize)`、`tab_group()`、`on_mouse_down_out`、`on_mouse_up_out`、`occlude()`、`key_context`、`on_action`。
  - `StatefulInteractiveElement: InteractiveElement`：由 `.id(...)` 解锁，提供 `role(accesskit::Role)`、`hover`、`active`、`focus_visible`。注意 debug 下传入 `accesskit::Role::GenericContainer` 会命中 `debug_assert!`。
- **浮层、虚拟列表与自绘原语**：
  - `deferred(child).with_priority(n)`（`elements/deferred.rs`）+ `anchored().anchor(...).offset(...).snap_to_window()`（`elements/anchored.rs`）。
  - `uniform_list(id, item_count, |range, window, cx| ...)`（`elements/uniform_list.rs`）与 `list(state: ListState, render_item)`（`elements/list.rs`）。
  - `canvas(prepaint, paint)`（`elements/canvas.rs`）。
- **窗口与动画真实接口**：
  - `window.use_keyed_state(key, cx, |window, cx| ...)`（`window.rs:4766`）为 `RenderOnce` 绑定跨帧稳定状态；
  - `window.on_next_frame(|window, cx| ...)`（`window.rs:3076`）驱动下一帧动画而不强刷全树；
  - `window.is_a11y_active()`、`window.focus(&handle, cx)`、`window.handle_input(&focus_handle, ElementInputHandler::new(bounds, entity), cx)`；
  - `Animation`（`.repeat_synced()` / `.with_max_fps(f32)`）、`SpringAnimation`、`AnimationExt::with_animation` / `with_spring`（`elements/animation.rs`）。

### 高危版本陷阱（`gpui-pre =0.3.14` 专属实证）

1. **MUST NOT 滥用 `window.refresh()`**：`window.rs:2734` 会将 `self.refreshing = true`，直接击穿全窗口所有 `Entity::cached(StyleRefinement)` 缓存。局部更新一律只用 `cx.notify()`。
2. **MUST 区分 `cx.reduce_motion()` 归属**：`reduce_motion(&self) -> bool` 在 **`App`（`src/app.rs:1411`）** 上，**不在 `Window` 上**。
3. **MUST NOT 向 `KeyBinding::new` 传 `"secondary-"`**：`keymap/binding.rs:35` 的 `KeyBinding::new` 内部调 `Keystroke::parse(source)` 时传入 `os = None`，包含 `"secondary-"` 会直接 panic！跨平台绑定必须使用 `KeyBinding::load(..., cx)` 或 `#[cfg(target_os = "macos")]` 编译期分枝。
4. **MUST NOT 照搬私有 patch 原语**：`bezel-gpui` 或 `arke/third_party` 中的 `WindowKind::AnchoredPopup`、`on_focused_bounds`、`a11y_key`、`a11y_parent` 均不存在于原生 `gpui-pre =0.3.14`。

---

## 5. 渲染纯度与提交前检查清单（MUST）

1. **MUST** 保持 `render()`、`request_layout()`、`prepaint()`、`paint()` 纯净：严禁同步文件 I/O、阻塞网络、睡眠或 `println!` / `dbg!`。
2. **MUST** 确保每次修改组件源码后，所有引用的 `gpui::*` 与 `accesskit::*` 符号均经本地源码或 `cargo check` 证实，不猜写 API。
3. **SHOULD** 优先用 `FluentBuilder`（`.when` / `.when_some`）组合可选样式与子节点。
4. **SHOULD** 遇编译器 Trait/生命周期报错时先检索上文定位的本地 `gpui-pre` 源码，连续两轮定位无果立即上报 `[BLOCKED / NEED-DECISION]`。
