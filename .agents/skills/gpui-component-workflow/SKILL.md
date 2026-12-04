---
name: gpui-component-workflow
description: "Soxu GPUI 组件从实现到验收的标准交付闭环与故障定位规程。在 crates/soxu-ui 或 crates/soxu-desktop 新增、重构或验证任何组件时必须读取并遵守。"
---

# GPUI 组件标准交付闭环与验证流程

> 规范从组件实现、令牌同源对齐、文档导出、多态测试到增量门禁收口的完整研发流水线，防止半成品入库或环境配置踩坑。

---

## 1. 组件开发标准五步交付闭环（MUST / SHOULD）

新增或重大调整任一 GPUI 组件，必须依次走完以下 5 个阶段：

1. **核心原语实现（对齐 `gpui-api-truth` & `gpui-component-arch`）**：
   - 无业务依赖原语放入 `crates/soxu-ui/src/`，业务视图放入 `crates/soxu-desktop/src/`；
   - 有持久/输入状态拆分 `Entity<FooState>` + 轻量 `RenderOnce` 壳，高频循环动效拆入微叶 `Entity`；
   - 保持库内 0 `.unwrap()` / `.expect()` / `unsafe`、UTF-16 安全切片与完整无障碍/键盘/IME 绑定。
2. **主题令牌与设计系统对齐**：
   - 对照 `design-system/soxu/MASTER.md` 与 `tokens.json` 校验圆角、字号、语义色与交互五态；
   - 若确实新增全局令牌，只改 `design-system/soxu/tokens.json` 并跑 `node scripts/sync-design-tokens.mjs` 生成 `crates/soxu-ui/src/theme/tokens.rs`，禁止手改生成文件或污染 `design-system/soxu/preview.html`。
3. **模块导出与简体中文 Rustdoc**：
   - 在 `crates/soxu-ui/src/lib.rs`、`components/mod.rs` 导出公共组件、Props、Event 与 State 句柄；
   - 为每个 `pub` 类型、变体与方法补充简明准确的简体中文 Rustdoc。
4. **示例覆盖与多态行为测试 `[待确认：Gallery 示例结构]`**：
   - 待用户确认是否设立独立 `crates/soxu-ui/examples/gallery.rs` 示例入口（`[待确认]`）；
   - 当前阶段**MUST** 使用 `gpui` 的 `test-support`（`#[gpui::test]` / `TestAppContext`）编写覆盖以下场景的自动化单测：
     - 默认渲染与鼠标点击 / 键盘 `Enter`/`Space` 激活；
     - `disabled` / `loading` 拦截；
     - 焦点、Tab 导航与（针对输入框）中文 IME 预编辑/选区/剪贴板；
     - `ThemeMode::Light` / `Dark` 动态切换与极窄容器不越界；
     - **局部重绘门禁（`redraw`）**：断言静态父面板被 `Entity::cached` 命中、相邻控件状态变化时不触发全树重绘。
5. **增量门禁、工作树清理与 PR 收口**：
   - 确保 F 盘工作树内 `git status -sb` 干净、无越界 Owned Paths 变更、无个人绝对路径泄露，跑通完整门禁后提 PR。

---

## 2. 从 `gpui-component` 迁移至 `soxu-ui` 对照表（MUST）

在 `crates/soxu-desktop` 替换旧库原语时，一律按此映射收敛，严禁重新引入 `gpui-component` 或 `theme/bridge.rs`：

| 原 `gpui-component` / 桥接用法 | 迁移后 `soxu-ui` / 原生 GPUI 用法 | 注意事项 |
| --- | --- | --- |
| `gpui_component::init(cx)` | `soxu_ui::init(cx)` | 在 `Application` 构建后挂载 `SoxuAssets` 并于 `run` 内调用 |
| `theme::bridge::sync_component_theme(...)` | 直接移除；保留 `ThemeState` + `soxu_ui::a11y::sync(window)` | 主题单一事实源，无双轨同步 |
| `Textarea` / `TextareaState` / `InputEvent` | `soxu_ui::text_editor::{TextEditor, TextEditorState, TextEditorEvent}` | 对齐 UTF-16 `EntityInputHandler` 与标准右键菜单 |
| `.overflow_y_scrollbar()` | `div().overflow_y_scroll()` + `soxu_ui::scrollbar::vertical(...)` | 父链路必加 `.flex_1().min_h_0()` |
| `ElementExt::on_prepaint(...)` | `soxu_ui::measure::PrepaintMeasure::new(...)` | 不额外阻断父树缓存 |

---

## 3. 规定环境与固定验证命令（MUST）

- **MUST** 遵守 `AGENTS.md` 工具链与磁盘隔离纪律：
  - **禁止 `mise run ...`**（会重读 `mise.toml` 覆盖进程内 `CARGO_TARGET_DIR`）；
  - **禁止在 D 盘建立构建目录**（如 `D:/soxu-build`），所有 `target/` 必须留在当前工作树内（F 盘）；
  - 所有 `cargo check` / `cargo clippy` / `cargo test` **必须**经 `scripts/cargo-slot.ps1 --jobs 2` 运行以保护本机 CPU；
  - 闲置或波次结束后通过 `scripts/clean-targets.ps1` 及时回收过期构建缓存。

```powershell
# 第一步：新 PowerShell 7 会话内一次性注入锁定工具链（Rust 1.99.1 / Node 26.13.1 / pnpm 12.21.0）
$env:MISE_DISABLE_TOOLS = "java,maven"
$env:PNPM_CONFIG_MANAGE_PACKAGE_MANAGER_VERSIONS = "false"
$env:PYTHONUTF8 = "1"; $env:PYTHONIOENCODING = "utf-8"
$miseOut = mise env --json 2>&1
if ($LASTEXITCODE -ne 0) { throw "mise env --json 执行失败" }
$miseJson = ($miseOut | Where-Object { $_ -isnot [System.Management.Automation.ErrorRecord] }) | Out-String
$miseEnv = $miseJson | ConvertFrom-Json -ErrorAction Stop
foreach ($entry in $miseEnv.PSObject.Properties) {
  [Environment]::SetEnvironmentVariable($entry.Name, [string]$entry.Value, "Process")
}
$env:CARGO_TARGET_DIR = Join-Path $PWD.Path "target"
pwsh -NoProfile -File scripts/mise-doctor.ps1

# 第二步：设计令牌同步校验（改动令牌或样式后必跑）
node scripts/verify-design-system.mjs

# 第三步：受影响 crate 快速增量验收（--jobs 2 控并发）
cargo fmt --check
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo check -p soxu-ui -p soxu-desktop --all-targets --jobs 2"
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo clippy -p soxu-ui -p soxu-desktop --all-targets --jobs 2 -- -D warnings"
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo test -p soxu-ui -p soxu-desktop --jobs 2"

# 第四步：提 PR 前必跑统一仓库门禁（含 Git Emoji、gitleaks 隐私扫描与作用域回归）
pwsh -NoProfile -File scripts/check-all.ps1
```

---

## 4. GPUI 编译 / 生命周期报错排查 SOP（MUST）

遇到编译器报 Trait 未实现、borrow 冲突或未知字段/方法时，**禁止瞎改签名或连续盲试超过两轮**，严格执行以下三步：

1. **查本地锁定源码定义（第 1 步）**：
   - 在 `$env:CARGO_HOME/registry/src/*/gpui-pre-0.3.14/src` 用 `rg` 核实目标 Trait/方法真实签名与约束（例如 `StatefulInteractiveElement` 必须前置 `.id(...)` 才解锁 `.role()` / `.hover()` / `.focus_visible()`）。
2. **核查常见跨模块边界（第 2 步）**：
   - 参数顺序是否为 `(window: &mut Window, cx: &mut Context<Self>)` 或 `(window: &mut Window, cx: &mut App)`；
   - 是否误把 `cx.reduce_motion()` 写在了 `window` 上；
   - 是否把 `"secondary-"` 传进了 `KeyBinding::new` 而非 `KeyBinding::load(..., cx)`；
   - 是否使用 `accesskit::Role` 时不慎引用了不匹配的 `accesskit` 版本（只允许 `=0.24.1`）。
3. **两轮止损与 Fail-Fast 上报（第 3 步）**：
   - 经 2 轮源码定位仍无法解决，或发现需要跨 crate 修改冻结契约时，立即停手并按 `[BLOCKED / NEED-DECISION]` 模板上报主控裁决。

---

## 5. 最小组件单元与局部重绘测试模板（参考）

```rust
#[gpui::test]
fn cached_panel_skips_redraw_on_sibling_update(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| crate::init(cx));
    // 1. 构造含静态缓存面板 + 独立叶节点实体的测试窗口
    // 2. 在静态面板 render() 内记录 crate::redraw::drawing(cx.entity_id())
    // 3. 仅更新叶节点实体并 draw 后，断言静态面板 crate::redraw::renders(id) 未递增
}
```

### 测试必测维度（MUST）

1. **主题切换冒烟**：从 `ThemeMode::Light` 切至 `ThemeMode::Dark` 后重新 `draw`，确认无 panic 且关键色板值切换生效。
2. **UTF-16 / IME 边界测试（输入类控件）**：注入中文、Emoji（代理对）与换行混合字符串，断言 `text_for_range`、`replace_and_mark_text_in_range` 与 `bounds_for_range` 不越界且返回有效坐标。
3. **跨平台快捷键单测**：验证未向 `KeyBinding::new` 传入 `"secondary-"`，确认在 Windows（`ctrl-*`）与 macOS（`cmd-*`）下均可通过 `KeyBinding::load` 或 `cfg(target_os)` 正常加载。
4. **作用域与文档检查**：
   - 运行 `pwsh -NoProfile -File scripts/test-check-scope.ps1` 确保改动被 `detect-check-scope.ps1` 正确识别；
   - 运行 `git diff --check` 确认无尾随空格、BOM 或冲突标记；
   - 若修改了设计系统令牌文件，顺手检查 `git status -sb` 确认未意外改写 `design-system/soxu/preview.html`。

---

## 6. Gallery 示例规范 `[待确认：独立示例入口形态]`

- **现状**：截至本规范编写时，仓库尚未建立独立 `crates/soxu-ui/examples/gallery.rs`；新组件默认通过 `#[gpui::test]` 覆盖多状态，并在 `soxu-desktop` 实景接线验证。
- **待确认约定**：后续若由主控/用户决定启用独立 Gallery（`cargo run -p soxu-ui --example gallery`），每个新增控件都**SHOULD** 同步补充展示卡片，至少展示：
  1. 默认态、Hover/Active/Focus-visible 聚焦环；
  2. Disabled 禁用态与 Loading 加载态；
  3. 极端短文本、超长中文混排与窄宽度省略截断态；
  4. 顶部一键切换 `ThemeMode::Light` / `Dark` 及动效减弱模拟开关。
- **MUST** 在未确立独立 Gallery 前，不得为了临时调试而在 `crates/soxu-ui/src/` 下遗留未接入的实验性 `main.rs` 或带 `println!` 的演示入口；所有可运行手工验证例程应收敛在规范的 `examples/` 或 `#[cfg(test)]` 模块内。

---

## 7. 交付与提 PR 检查清单

- [ ] 组件实现、`tokens` 对齐、中文 Rustdoc、`#[gpui::test]` 与 `redraw` 局部重绘测试全数通过。
- [ ] `cargo fmt --check`、`clippy --all-targets -- -D warnings`、`cargo test` 与 `scripts/check-all.ps1` 全部 `exit 0`。
- [ ] Git 提交遵守 `<emoji> <type>(<scope>): <中文简明描述>`，严禁 `--no-verify`。
- [ ] `git status -sb` 无脏文件，无个人绝对路径，无 D 盘构建残余，F 盘过期 `target/` 已按需清理。
- [ ] PR 正文同步写明新增或修改的组件契约、参考来源采纳与回归测试证据。
- [ ] **禁止越权改动**：工作树严格受限于 Issue `Owned Paths`，不修改根 `soxu-protocol` 或其他并行分支正在修改的 crate；遇阻立即按 `[BLOCKED / NEED-DECISION]` 停手报批，不留到交付阶段才集中爆发。
- [ ] **实时桥接通知**：当里程碑完成、遇阻塞或创建 PR 后，及时触发上行通知脚本回报主控并交接验证证据。
