---
name: gpui-interaction-crossplatform
description: "Soxu GPUI 焦点管理、键盘导航、快捷键、中文 IME 输入法与跨平台兼容规范。实现交互控件、TextInput/TextEditor、快捷键绑定或无障碍属性时必须读取并遵守。"
---

# GPUI 交互、键盘导航、IME 与跨平台规范

> 统一键盘焦点链、AccessKit `0.24.1` 无障碍语义、中文输入法（IME）候选框定位与 Windows / macOS / Linux 跨平台快捷键规范。

---

## 1. 焦点管理、Tab 序与 AccessKit 无障碍（MUST / SHOULD）

焦点以实际 FocusHandle 为准。卸载子控件时同步归还焦点。Action 先于按键事件时仍需核对 IME 组合状态。

- **MUST** 为每个可聚焦视图或交互控件提供跨帧唯一稳定的 `FocusHandle`：
  - `impl Render` 视图在初始化时创建 `focus_handle: cx.focus_handle()` 并实现 `Focusable`：
    ```rust
    impl gpui::Focusable for ComposerView {
        fn focus_handle(&self, _cx: &gpui::App) -> gpui::FocusHandle {
            self.focus_handle.clone()
        }
    }
    ```
  - `RenderOnce` 轻量控件使用 `window.use_keyed_state(id.clone(), cx, |_, cx| ...)` 持有稳定 `FocusHandle`，严禁在 `render()` 内每次新建句柄导致焦点丢失。
- **MUST** 在容器元素上显式绑定 `.track_focus(&focus_handle)` 与 `.focus_visible(|s| ...)`，使鼠标点击与键盘 Tab 导航有清晰视觉区分（键盘 Tab 出现高对比焦点环，鼠标点击不残余黑框）。
- **SHOULD** 按语义配置 `.tab_stop(bool)`、`.tab_index(isize)` 与 `.tab_group()`，使复合面板、列表与模态对话框内的 Tab 顺序符合预期。
- **MUST** 遵循组件库锁定的 `accesskit` 版本约束设置无障碍属性：
  - 使用 `StatefulInteractiveElement::role(accesskit::Role::Button / Switch / Tab / TextInput / ...)`；
  - **MUST NOT** 传入 `accesskit::Role::GenericContainer`（GPUI `elements/div.rs:1358` 在 debug 下会直接触发 `debug_assert!` panic）；
  - 通过 `window.is_a11y_active()` 检测读屏是否激活，并统一走 `crates/soxu-ui/src/a11y.rs`（`a11y::sync`、`A11yExt`）同步选中、展开与禁用状态。

---

## 2. `KeyContext`、`actions!` 与复合控件键盘导航（MUST）

- **MUST** 使用 `gpui::actions!(namespace, [ActionA, ActionB])` 声明静态动作（或 `#[derive(Action)]` 声明结构体动作），在可聚焦根节点挂载 `.key_context("Scope")` 与 `.on_action(cx.listener(Self::handle_action))`。
- **MUST** 在自定义复合组件内保证桌面级键盘可达性与五态一致性（Default / Hover / Active / Focus-visible / Disabled，以及异步控件的 Loading 态）：

| 控件类型 | 必备键盘操作 | 禁用 / 加载态边界（MUST） |
| --- | --- | --- |
| `Button` / `Switch` | `Enter` / `Space` 激活（复用 `keynav::is_activation`）；鼠标按下后移出范围取消按压态 | 禁用时忽略点击、按键激活与 Hover 高亮 |
| `Tabs` / 分段栏 | `Left`/`Right`（横向）或 `Up`/`Down`（纵向）、`Home`/`End` 切换、`Enter` 激活 | 跳过 Disabled 选项卡，不误触发切换 |
| `Menu` / `Select` / `Dropdown` | `Up`/`Down` 移动高亮、`Enter`/`Space` 确认、`Escape` 收起并恢复焦点 | 高亮项自动滚入可视区，阻止穿透底层事件 |
| `Tree` / `List` | `Up`/`Down` 移动焦点、`Right` 展开 / `Left` 折叠子节点 | 空列表有明确焦点着陆与占位提示 |

---

## 3. 文本输入、中文 IME 与剪贴板规范（MUST）

构建自研 `TextInput` / `TextEditor` 时必须完整实现 `EntityInputHandler`（`src/input.rs`），并在自定义元素的 `paint` 阶段调用 `window.handle_input(&focus_handle, gpui::ElementInputHandler::new(bounds, entity), cx)` 注册输入句柄（**注意注册器是 `ElementInputHandler::new`**）：

```rust
impl gpui::EntityInputHandler for TextEditorState {
    fn text_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> Option<String> { /* 经 byte_index_of_utf16 安全切片 */ }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> Option<gpui::UTF16Selection> { /* 返回当前 UTF-16 选区与逆序方向 */ }

    fn marked_text_range(&self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> Option<std::ops::Range<usize>> { /* ... */ }
    fn unmark_text(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) { /* ... */ }
    fn replace_text_in_range(&mut self, range_utf16: Option<std::ops::Range<usize>>, text: &str, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) { /* ... */ }
    fn replace_and_mark_text_in_range(&mut self, range_utf16: Option<std::ops::Range<usize>>, new_text: &str, new_selected_range: Option<std::ops::Range<usize>>, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) { /* ... */ }
    fn bounds_for_range(&mut self, range_utf16: std::ops::Range<usize>, element_bounds: gpui::Bounds<gpui::Pixels>, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> Option<gpui::Bounds<gpui::Pixels>> { /* ... */ }
    fn character_index_for_point(&mut self, point: gpui::Point<gpui::Pixels>, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> Option<usize> { /* ... */ }
}
```

### UTF-16 ↔ UTF-8 与中文 IME 关键守则（MUST）

1. **MUST** 复用 `soxu_ui::text_input::{utf16_len, byte_index_of_utf16, utf16_index_of_byte}`：所有传入/传出 `EntityInputHandler` 的区间均为 **UTF-16 码元偏移**；禁止拿 UTF-8 字节偏移直接索引，否则在中文、全角符号与 Emoji 下立即错位截断或 panic。
2. **MUST** 精准计算 `bounds_for_range`：基于缓存的 `ShapedLine` 光标 `x`/`line_height` 加上 `element_bounds.origin` 与滚动偏移返回窗口屏幕坐标，确保微软拼音、小鹤、搜狗与 macOS 输入法候选框紧贴光标。
3. **MUST** 对 `replace_text_in_range` 做好安全边界裁剪与撤销/重做事务合并；预编辑期间 `marked_text_range` 与选区视觉下划线同步更新。
4. **SHOULD** 为编辑器标配右键编辑菜单及标准剪切/复制/粘贴/全选/Undo/Redo（调用 `cx.read_from_clipboard()` / `cx.write_to_clipboard()`），并允许调用方自定义 `Enter` 提交与 `Shift+Enter` 换行策略。

---

## 4. 跨平台（Windows / macOS / Linux）快捷键与系统集成红线（MUST）

1. **MUST NOT 硬编码 `"cmd-"`，且 MUST NOT 将 `"secondary-"` 传入 `KeyBinding::new`**：
   - 本地源码实证（`src/keymap/binding.rs:35` & `platform/keystroke.rs:158`）：`KeyBinding::new(keystrokes, action, context)` 内部调 `Keystroke::parse(source)` 时固定传入 `os = None`，一旦遇到 `"secondary-"` 会**直接返回 `Err` 并 `.unwrap()` panic**！
   - **正确跨平台绑定写法（二选一）**：

```rust
// 方式 A（推荐）：运行期通过 KeyBinding::load(..., cx) 注入宿主操作系统解析 "secondary-"
if let Ok(binding) = gpui::KeyBinding::load(
    "secondary-c",
    Copy.boxed_clone(),
    Some(gpui::KeyBindingContextPredicate::parse("Editor")?),
    false,
    None,
    cx,
) {
    cx.bind_keys([binding]);
}

// 方式 B：静态注册表使用编译期平台分支
#[cfg(target_os = "macos")]
let copy_binding = gpui::KeyBinding::new("cmd-c", Copy, Some("Editor"));
#[cfg(not(target_os = "macos"))]
let copy_binding = gpui::KeyBinding::new("ctrl-c", Copy, Some("Editor"));
```

2. **MUST** 在 `KeyDownEvent` 手工判定主修饰键时调用 `event.keystroke.secondary(cx)`（或 `modifiers.secondary()`），避免 Windows 用户按 `Ctrl` 失效。
3. **SHOULD** 全部几何与字号基于逻辑 `Pixels`（`px(...)`）适配 HiDPI 缩放，且顶部标题栏预留系统窗口控制区安全间距（Windows 右上角 vs macOS 左上角红绿灯）。
4. **MUST** 清理组件内焦点与事件陷阱：
   - 当面板被隐藏或折叠（例如侧栏收起或弹窗关闭）时，若当前焦点仍停留在其内部子节点，**MUST** 主动将焦点恢复到主画布或触发按钮（`window.focus(&restore_handle, cx)`），防止键盘后续输入落入不可见的隐藏元素中；
   - **MUST** 对包含文本输入的滚动视图正确透传鼠标滚轮与选中拖拽边界，避免滚动条抢走编辑器拖拽选区状态；
   - **SHOULD** 在复合下拉/选择器打开时保持原输入框高亮轮廓一致，避免焦点切换瞬间界面视觉闪烁。

---

## 5. 鼠标按压一致性、长按与右键菜单交互守则（MUST / SHOULD）

1. **MUST** 正确实现原生按下—释放激活语义（复用 `soxu_ui::press` 与控件 `control_state`）：
   - 在 `on_mouse_down(MouseButton::Left, ...)` 记录按压开始并聚焦；
   - 仅当鼠标**在控件边界内释放**（`on_mouse_up` / `on_click`）时才触发 `on_click` 动作；若用户按下后拖出元素外释放（借助 `.on_mouse_up_out(MouseButton::Left, ...)`），必须只复位 `pressed = false` 而**不误触发**业务动作。
2. **MUST** 在自定义输入控件（`TextInput` / `TextEditor`）中完整支持光标导航与选择扩展：
   - 方向键移动（`Left`/`Right`/`Up`/`Down`）、`Home`/`End` 行首尾、按 `Shift` 扩展选区；
   - 词边界跳动在跨平台修饰键上使用 `secondary`（macOS 用 `Option`/`Alt`，Windows/Linux 用 `Ctrl`），并在中文多字词上按字符簇安全步进，绝不拆断多字节 UTF-8 码点。
3. **SHOULD** 为输入区域挂载原生右键上下文菜单（利用 `deferred` + `anchored` + `occlude`），至少包含：剪切、复制、粘贴、全选，并在只读态自动禁用「剪切 / 粘贴」。
4. **MUST** 确保任何全局快捷键绑定不会吞掉激活输入框内的正常中文打字、退格（`Backspace`）、删除（`Delete`）或换行输入：快捷键务必限定合理的 `KeyContext`（如 `"Composer"` vs `"Workspace"`）并按上下文优先级分派。
5. **SHOULD** 在多窗口或弹窗嵌套场景通过 `cx.subscribe(&editor_state, ...)` 监听 `TextInputEvent` / `TextEditorEvent`（提交、取消、焦点离开），不依赖全局静态广播变量传递输入事件。
6. **MUST** 区分 `KeyBinding::load` 六个参数职责，禁止错位：
   - 参数 1 `keystrokes: &str`：允许 `"secondary-enter"` 等平台无关别名；
   - 参数 2 `action: Box<dyn Action>`：使用 `MyAction.boxed_clone()` 传入；
   - 参数 3 `context_predicate: Option<Rc<KeyBindingContextPredicate>>`：由 `KeyBindingContextPredicate::parse("Scope")` 构造，**禁止**手写未校验上下文名；
   - 参数 4 `use_key_equivalents: bool` & 参数 5 `action_input: Option<SharedString>`：通常分别为 `false` 与 `None`；
   - 参数 6 `cx: &App`：注入当前宿主平台与键盘映射表完成按键解析。

---

## 6. 交互与跨平台自检清单

- [ ] `FocusHandle` 跨帧稳定，具备 `.focus_visible`、`.tab_stop` 与合法 `accesskit::Role`（0 个 `GenericContainer`）。
- [ ] 全键盘可导航、禁用态拦截全部触发，复合组件支持方向键 / `Home` / `End` / `Escape`。
- [ ] 文本输入实现完整 `EntityInputHandler` + `ElementInputHandler::new`，UTF-16 转换及中文 IME 候选框位置实测通过。
- [ ] 快捷键无裸 `"cmd-"` 且无 `KeyBinding::new("secondary-...")` 崩溃隐患，折叠/关闭浮层后焦点正确归还。
- [ ] 在 `#[gpui::test]` 中实际断言了中文 IME 组合输入与跨平台快捷键匹配。
- [ ] 鼠标按住移出边界释放后仅取消 `pressed` 高亮而不误触发 `on_click`。
- [ ] 右键上下文菜单具备剪切 / 复制 / 粘贴 / 全选，且只读与禁用态行为一致。
- [ ] 无全局按键监听吞掉输入框中文拼写与回车换行事件。
