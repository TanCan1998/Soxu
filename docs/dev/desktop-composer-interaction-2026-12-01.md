# 桌面输入舱与时间线交互（#307 · MS1）

> 本文记录 #307 本轮（MS1 切片）落地范围、交互契约、已知边界与验收口径。
> 设计真相源：`design-system/soxu/MASTER.md`、`tokens.json`、`pages/02-composer-and-handoff.md`。

## 1. 交付范围

| 子项 | 状态 | 落点 |
|---|---|---|
| 输入舱真实编辑（焦点/光标/选区/剪贴板/撤销重做） | 完成（重做键位有边界） | `composer/view.rs`（`TextareaState`） |
| Shift+Enter 换行、自动增高至 220px、内部滚动 | 完成 | `composer/view.rs` render（`max_h(220)` + `overflow_y_scrollbar`） |
| 中文 IME 组合期 Enter 不提交 | 完成（单测覆盖） | `on_input_press_enter` + `handle_capture_key` 的 `marked_text_range` 护栏 |
| 草稿按会话保留 | 完成 | `set_active_session` / `submit_succeeded` |
| 发送 / 停止三态 | 完成 | `emit_submit` / `emit_stop` / `send_button_look_for` |
| 权限 6 档循环 + 弹层 | 完成 | `cycle_permission` + `render_menu(Permission)` |
| `+` 上下文菜单（文件/目录/Git Diff） | 完成 | `prompt_paths` / `add_diff_chip`；协议未提供项显式标注禁用 |
| `@` 移交代代理·模型·思考强度 + 范围开关 | 完成 | `render_menu(Handoff)` + `set_handoff` |
| 三态投递（Queue/Steer/Interrupt） | 完成 | 三态按钮 + 发送键走 `session.behavior`；裸 Enter 固定 Queue（见 §3） |
| 时间线工具卡展开/折叠、复制、失败自动展开 | 完成 | `timeline/view.rs` `row_element(ToolCard)` |
| 审批卡三动作 + loading/disabled + 失败保留 + 危险默认焦点拒绝 | 完成（动态证据受限于数据源） | `timeline/view.rs::approval_card` |
| 结构化提问卡提交 | 完成（动态证据受限于数据源） | `timeline/view.rs::ask_card` |
| 写命令按 `request_id` 关联 + 断线/超时/回滚 | 完成 | `ui/requests.rs` + `shell.rs` + `tests/daemon_requests.rs` |

## 2. 输入原语边界（禁止第三套编辑状态）

- 多行文档输入：`gpui-component` 的 `Textarea`/`TextareaState`，仅由 `ComposerView` 持有。
- 单行输入：`crate::ui::text_field::TextField` 仍是唯一原语（搜索、设置、审批拒绝指引、提问自定义补充）。
- 归约：输入舱只发 `ComposerEvent`，壳层仍由 `WorkbenchState`/`ActionBus` 归约；`ui/session_runtime.rs` 是纯投影，不接收 UI 动作。

## 3. 投递语义（与 paseo 对齐的边界）

- 裸 `Enter`：空闲 → `NewTurn`；运行中 → `Queue`。
- `Ctrl/Cmd+Enter`：运行中 → `Steer`（捕获层识别，输入器的 `PressEnter(secondary=true)` 会被丢弃，避免双发）。
- `Ctrl/Cmd+Shift+Enter`：运行中 → `Queue`。
- `Alt+Enter`：运行中 → 两阶段 `Interrupt`：先 `StopTurn`，收到停止确认且 `SessionUpdated(Idle)` 后重发；重发使用 `Queue`（已空闲，避免服务端再次拒绝 `Interrupt`）。
- 三态按钮只改变「发送键点击」使用的行为；键盘路径以修饰键为准。

## 4. 主题桥接（单一入口）

`theme/bridge.rs::sync_component_theme(dark, cx)` 是 gpui-component 皮肤层的唯一同步点，三处共用：
启动、用户偏好切换（`begin_theme_transition`，按目标模式立即同步）、系统外观变化（`observe_window_appearance`）。
删除启动期 `Theme::change(ThemeMode::Dark)` 硬编码；浅色调色板桥接尚未启用（实测未见明显偏离，避免双源）。

## 5. 会话与页签映射

新建快速对话只返回 `chat_id`，而写命令必须使用 `session_id`。`shell.rs` 维护
`chat_sessions: chat_id → session_id`（随 `StateSnapshot` 刷新），输入舱按解析后的
`session_id` 绑定活动会话；修复前点击「+」新建后发送会报「请先打开一个会话」。

## 6. 已知边界（MS1 未闭环 / MS2 未完成）

- `Ctrl+Shift+Z` 重做在组件内未绑定（撤销可用），重做快捷键待与 gpui-component 版本对齐。
- 审批允许/拒绝与结构化提问提交：隔离 daemon 只能创建只读快速对话，无法产生
  `ApprovalGate` / `PendingUserInputRequest` 数据，动态验收未覆盖，未伪造证据。
- 真实中文 IME 组合态无法通过 Anode `SendInput` 注入，组合期护栏由 4 个 ComposerView 真实事件路径单测覆盖。
- MS2 未完成：队列条暂停/上移/下移（协议 v1 无对应 RPC，按钮保持禁用并标注）、
  统计浮层数据来源仅遥测事件、轮次导航轨悬浮预览在虚拟列表上的稳定性待压测。

## 7. 验收口径

- 门禁：`cargo fmt --check`、`cargo clippy -p soxu-desktop --all-targets --locked -D warnings`、
  `cargo test -p soxu-desktop --locked`、`scripts/check-all.ps1`、`git diff --check`。
- 动态验收：Anode 后台 seat（1280x720）+ 隔离 daemon `127.0.0.1:17698`，
  桌面端经 `127.0.0.1:17699` 透传代理，帧摘要与截图 manifest 见 PR 附件。
