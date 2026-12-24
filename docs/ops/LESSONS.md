# Soxu 主控工程经验库与流程演进台账 (LESSONS)

> 本文件支撑 `AGENTS.md` 第三章第 5 条「自主经验收集与流程自优化闭环」。所有条目须经实战验证并严格脱敏（严禁写入个人用户名路径或运行凭据）。对照规则参考 `docs/ops/CODE_STANDARDS.md`。

---

## 一、使用约定与晋升剪枝规则

1. **派发前 10 秒预检**：主控起草新波次任务书前扫读下方「活跃规则速查表」，将适用条目直接内嵌任务书的「规定环境」「工具边界」或「验收门禁」。
2. **复现计数与三级晋升漏斗（对标 Magpie 实践）**：
   - `L1`：单次偶发观察，仅留在 PR 说明，不进入本台账；
   - `L2`：可复用避坑经验，写入本台账并标注 `Seen N× (YYYY-MM-DD)`；
   - `L3`：高危阻断、跨平台陷阱或 **在不同日期/波次复现 `Seen >= 3×`**：主控自主晋升写入 `docs/ops/CODE_STANDARDS.md`、`SKILL.md` / `AGENTS.md` 或防呆脚本/测试 PR。
3. **容量控制（上限 25 条）**：活跃规则速查表长期控制在 **<= 25 条**；已被脚本或测试完全机器防呆且连续两波无复发的条目移入「四、已自动化防呆归档区」。

---

## 二、活跃规则速查表（派发前 10 秒必扫）

| ID | 适用环节 | 强制动作 / 禁忌 | 级别 / 计数 | 当前落点 |
| :--- | :--- | :--- | :--- | :--- |
| `L-002` | WSL/Linux 复验 | 前置真实 Rust/Node `bin` 绕开 `mise` shims 并独立 cache；不在 WSL 内跑 `git` | `L3 · Seen 2×` | `SKILL.md` / 本文 |
| `L-004` | AOCI stdio MCP | `$env:TEMP` 独立 `.mjs` 首包发 `id: 1` `initialize`；**Overview/Maintain 遇宿主单条结果上限截断即停该链**（禁读落地溢出/Search/Entry/scope/源码补 Challenge）；只允许对**同一机器签发批次**做保留 `candidate_id`/`source_sha256`/批次身份的只读分段搬运；source-bound 续做与完整认知验证严格区分 | `L3 · Seen 4×` | `SKILL.md` / 本文 |
| `L-006` | 双平台真机门禁 | 含条件编译/文件系统/工作树/进程语义的变更，合入前必跑 WSL 全仓 Clippy + 目标集成测试 | `L3 · Seen 2×` | `CODE_STANDARDS.md` / 本文 |
| `L-013` | 平台矩阵告警 | `-D warnings` 只译当前平台分支，且覆盖范围必须是全 workspace `--all-targets`（含集成测试目标）；平台专用符号的 `use` **与测试辅助方法**（如 `RecordingSink::text`）都必须与用例同 `cfg` 门控，合并导入时逐符号按最窄使用点拆分；缺 Darwin C 工具链时可用已装 Darwin ARM64 target 跑 `--workspace --exclude <C 依赖 crate> --all-targets` 交叉，并**单列排除范围与原生待办**；不加 `#[allow]`、不移栽 Linux 原语 | `L2 · Seen 5×` | 本文 / 波次验收 |
| `L-014` | 测试夹具后台维护 | 夹具 Git 命令必须与生产只读入口同源加 `-c maintenance.auto=false -c gc.auto=0`，且集中到唯一构造点；回归用 trace2 `child_start`/`child_exit`，启动与退出须同 `sid` + 同 `child_id`；正向对照加 `*autoDetach=false`；trace 目标须去掉 Windows `canonicalize` 的 `\\?\` 前缀（Git 会静默不写，UNC 需降为 `\\server\share`），`written=false` 一律判观察无效；trace 名在独占夹具根内唯一，不预删 | `L3 · Seen 3×` | 本文 / 波次验收（`SKILL.md`、防呆脚本均待主控落地） |
| `L-024` | 前端预览生成物越界 | `build:preview` / 设计门禁会重写 `design-system/soxu/preview.html`（常不在任务的 Owned Paths 内）：跑完必 `git restore -- design-system/soxu/preview.html`，PR 不得携带该生成物；确需更新预览页另开设计系统任务 | `L3 · Seen 3×` | 本文 / 波次验收（`CODE_STANDARDS.md` 与防呆脚本待主控落地） |
| `L-025` | 工作树创建、回收与合入判定 | 创建时显式传 `--path` 并核对 `git worktree list`（Paseo 可能空 stdout 但已建树，重复调用会生成 `-1` 后缀）；`gh pr merge --squash --delete-branch` 报 `failed to delete ... Permission denied` 时合并已生效：以 PR `state=MERGED` 与 `main` HEAD 为准，不要重跑合并。回收顺序为 `paseo workspace archive <wks>` → 确认 `git worktree list` 已无该树 → `git diff --stat main <branch>` 为空 → `git branch -D <branch>`；目录可能已被 Paseo 回收，禁止先 `git worktree remove --force`。若代理仍以该目录为 cwd，先 `paseo stop <agent>` 再归档 | `L2 · Seen 4×` | 本文 / 波次验收 |
| `L-030` | PR 正文与最终 diff | 向已开 PR 追加提交后，正文里的范围/文件清单/证据会与最终 diff 脱节：每次追加提交都要重写正文的「改动范围/证据/已知边界」，合入前以 `gh pr diff --name-only` 对照正文自检，禁止沿用首版描述 | `L2 · Seen 1× (2026-11-30)` | 本文 / 波次验收 |
| `L-031` | GPUI 程序预览取证与并发锁 | 七点必须同帧闭合：① GPUI 逻辑视口不得再按 `scale_factor` 二次相除；② Win32 取证线程先设 per-monitor-aware V2，再用客户区/`PrintWindow(PW_RENDERFULLCONTENT)` 截图，DPI-unaware 的窗口几何与截图不得作为缺陷证据；③ 壳层以 `titlebar + body + statusbar == 逻辑高度` 显式预算，固定三段不 shrink，并用纯逻辑测试覆盖屏幕不可达的 `1280×720` 等尺寸；④ 阅读列宽必须是 `min(760, 实际中栏宽 − 导航轨占宽)`，空态不能暴露裁切，必须用非空夹具在右栏 Docked 验证；⑤ Windows GUI 采样会锁住 `target\release\*.exe`：先复制到 `%TEMP%` 再启动，禁止为解锁杀对端进程或另起 target 重编；⑥ `PrintWindow(PW_RENDERFULLCONTENT)` 若按 **client 尺寸**建图，窗口边框（本机 DPI 144 为 11 px）会让画面整体右移并把紧贴右缘的 UI 伪装成「右侧裁切」：必须按 **window 尺寸**建图，再用 `ClientToScreen(0,0)` 相对窗口原点的偏移裁出客户区，旧 client 尺寸图的 SHA 不得用于裁切判定；⑦ 结论更正后必须同批刷新 README、findings、manifest 与压缩包文件名，旧图只标记历史并退出验收；重新打包后逐文件复核字节/SHA，禁止沿用旧清单；⑧ 同场景重复取证 SHA 必须一致，与上一轮包同场景逐字节一致才能声称「渲染零回归」；⑨ `gpui-pre-windows 0.3.14` 关闭期打印无效句柄日志（`0x80070578`/`0x80040102`）属上游 `Drop` 关闭顺序噪声：只有 exit 0 + residual 0 + 句柄/线程从峰值回落三者同时成立才可如此判定，不得据此声称无泄漏，也不得靠升级依赖掩盖 | `L2 · Seen 5× (2026-11-30，#288/#290/#294 + 独立复核 + r3)` | 本文 / 程序预览验收（`CODE_STANDARDS.md` 晋升待主控落地） |
| `L-033` | 指针状态机（GPUI 类） | 自绘可点击控件的「按下」必须**双路径清理**：`on_mouse_up` 只在 `hitbox.is_hovered(window)` 为真时回调，故还须绑 `on_mouse_up_out` 清 `pressed`（按住拖出时仍保持按下态，仅松开时清），否则按钮永久停在按下色 | `L2 · Seen 1×` | `ui/window_controls.rs` / 本文 |
| `L-034` | CI 红灯归因与测试稳健性 | 偶发测试先对照 diff、串行复现、定位时序；历史门禁区分临时合并、PR 新增、主干祖先及扫描是否执行；Windows 盘符路径通过不能证明 Unix CLI 参数转换正确，真实浅克隆先断言 shallow 为 `true` 和可达提交数，再测门禁拒绝。不盲目重跑、不重写历史 | `L2 · 测试 Seen 2×；历史门禁 3 次运行；跨平台夹具 Seen 1×（2026-12-18）` | `daemon_connect.rs` / `pty_lifecycle.rs` / `scripts/test-git-emoji-scope.ps1` / 本文 |
| `L-037` | 修复轮提交粒度 | 一条阻断 = 一个可回退提交，禁止把多条阻断压进单个巨提交：否则下轮只能整块重验、无法分条归因（`#322` R1 的 `a044f03` 一次改 22 文件，直接导致 R2 冒出 3 条新缺陷却无法定位来源） | `L2 · Seen 1× (2026-12-02)` | `docs/ops/REVIEW-TEMPLATE.md` §2.4 / 本文 |
| `L-038` | 拒绝语义可达性 | 新增「拒绝」分支时必须同时写一条**「允许路径可达」**用例：`#322` 的 `ForgetWorkspace` 先拒绝活动会话，而全仓会话只归档不删除 → 任何建过会话的工作区永久删不掉，两轮审核才发现 | `L2 · Seen 1× (2026-12-02)` | `docs/ops/REVIEW-TEMPLATE.md` §2.4 / 本文 |
| `L-039` | GPUI 跨平台键绑定与 Action-IME 护栏 | ① `gpui-pre-0.3.14` `KeyBinding::new` 以 `os = None` 解析键位串，传入 `"secondary-..."` 会运行期 panic：必走 `KeyBinding::load(..., cx)` 或 `#[cfg(target_os = "macos")]` + `keystroke.secondary(cx)`，禁写 `platform \|\| control`；② GPUI 先派发 `Action` 再走 `on_key_down`，`ConfirmEntry` 等 Action 须显式查 `marked_text_range().is_some()` 保护 IME | `L2 · Seen 1× (2026-12-04, #338)` | `.agents/skills/gpui-interaction-crossplatform/SKILL.md` / 本文 |
| `L-041` | GPUI `Entity::cached` 掩码边界与焦点环刷新 | ① `view.rs:544-585` 缓存键包含 `content_mask` 与 `bounds`，外层 `overflow_hidden` 宽度动效帧必 miss（仅保证内层恒宽不折行跳变），局部重绘 `0` 重绘断言须测静止与兄弟活动期；② `window.rs:6117-6126` 首次键盘切入触发焦点环全窗刷新，计数基线前须先稳定输入模态 | `L2 · Seen 1× (2026-12-05, #342)` | `shell.rs` / 本文 |
| `L-043` | GPUI 焦点单一事实源与节点卸载还焦 | ① 过滤框快捷键（`/`）与 `Escape` 路由禁止用异步/局部布尔标记 `filter_focus` 替代真实 `FocusHandle::is_focused(window)`，否则鼠标或 `Tab` 进出后会吞字清空或让导航脱节；② 终端/子输入节点因断线、失能、工作区移除或非鼠标切页卸载时，即便外层容器仍可见，也必须在同步阶段检测实际焦点句柄并集中还焦至可见控件 | `L2 · Seen 1× (2026-12-05, #345)` | `shell.rs` / `ui/keyboard.rs` / 本文 |
| `L-045` | GPUI 抽屉/动效退场与预览包一致性 | ① `<900px`/`<1120px` 双断点抽屉必须把 `tab_group()` 换成显式双向 Tab 环绕（`soxu_ui::keynav::step_within`），且在退场动画帧阻断内部键入/聚焦、仅放行反向重开与卸载后延迟还焦，并用虚拟时钟补常规动效单测；② Anode 坐标点击需以实时客户区矩形换算并配合硬件扫描码测试 ConPTY；③ 预览包 r4 重新打包后必须用脚本核验包内 sidecar/matrix 与主源码 commit 及 SHA 同源，删除已失效历史条目防过时引用 | `L2 · Seen 1× (2026-12-05, #309)` | `shell.rs` / `desktop-preview-qa-r4` / 本文 |
| `L-048` | Anode 座席与 Paseo 结构化输出 | Windows Store MSIX `pwsh.exe` 在 Anode Session 4 内执行报 `Access Denied`（exit 1）：`cargo build` 与 PowerShell 门禁一律在**宿主机**运行，只有原生 `.exe`/`.cmd`/Python 取证脚本在 Session 4 内运行；调用 `paseo-run-claude.ps1`/`paseo-dispatch.ps1`/`paseo-ctl.ps1` 与 `gh` 等需解析 JSON/`agentId` 的命令统一前置 `rtk bypass`，避免浓缩输出截断关键结构化字段 | `L2 · Seen 1× (2026-12-07, #360)` | `scripts/paseo-run-claude.ps1` / 本文 |
| `L-049` | 实机矩阵截图验收 | `verify-evidence.ps1` 只校验文件存在、sidecar 完整性与清单 SHA-256，**不替代**交互内容断言（命令面板含过滤词时首次 `Esc` 只清词、二次 `Esc` 才关闭，单次 `Esc` 会拍出与打开态逐字节相同的 PNG）；交稿前须对全量截图做 SHA-256 分组查重与 UIA 目标节点归零核验，零视觉增量/同字节帧须单独列明原因，严禁把未生效交互写成已核对 | `L2 · Seen 1× (2026-12-07, #360)` | `scripts/verify-evidence.ps1` / 本文 |
| `L-050` | 跨平台标题栏几何与浮层锚点 | 依赖标题栏/窗口控件位置的工具坞与浮层必须复用**同一平台 overlay inset 单一来源**（macOS 红绿灯 `inset=78` 须参与锚点算术）：漏加只在 macOS 偏移；把锚点算术抽成参数化 `inset` 的纯函数并用 `inset=0/78` × 多宽度单测防回归；本机缺 macOS `metal` 工具链时以远端 `macos-arm64` CI 为权威，不提前声称已通过 | `L2 · Seen 1× (2026-12-17, #388)` | `shell/chrome/tools.rs` / 本文 |
| `L-051` | 高危审批自动取焦与壳层权威守卫 | 卡片局部状态不得独立抢焦：焦点行为必须由壳层每帧权威守卫同步（modal/设置/命令面板/inbox/引导/调度/左右抽屉/终端持焦/输入舱 IME 组合），阻塞期间不调度、不写 `approval_focus_attempted`，仅 `FocusHandle::is_focused` 真正成立后标记，补试帧可重试，守卫解除触发补焦；显式焦点句柄先写 `tab_stop/tab_index` 再 `track_focus`；不得新增重复权威状态 | `L2 · Seen 1× (2026-12-17, #390)` | `timeline/view/focus_guard.rs` / `shell/runtime_frame.rs` / 本文 |
| `L-052` | 浅色主题终端 ANSI 配色 | 终端不能用一套仅适配深色底的固定 ANSI 色表；改为 `term_color(color, palette)` 主题感知：Default 取 `palette.text_code`、16 色按 `palette.is_dark` 映射既有 `tokens::color::{dark,light}::ANSI_*`（不加新硬编码色），并写令牌映射与对比度断言（Default ≥7:1、非灰阶 ANSI ≥4.5:1）；主题切换过渡若前景立即切换而背景渐变会短暂闪变，应让前景背景同源过渡或同步直接切换 | `L2 · Seen 1× (2026-12-17, #390)` | `right_panel/terminal/view.rs` / 本文 |
| `L-053` | GPUI 绘制期状态提交与缓存实体 | 绘制期 `cx.notify()` 会被吞且 `.cached()` 可能复用旧 prepaint：事件驱动的状态提交（如时间线快照）必须在绘制期外（`tick`/`apply_daemon_update` 事件通道）执行并 `cx.notify()`，render 路径只同步绑定；回归走真实事件通道 + 虚拟时钟断言无输入重绘且收敛后静置 0 重绘 | `L2 · Seen 1× (2026-12-17, #396/#397)` | `shell/runtime_frame.rs` / 本文 |
| `L-054` | 实机无输入重绘验收 | 区分「数据已收敛」与「屏幕无输入也重绘」：事件后全程不发指针/键盘/尺寸输入，按精确时序抓帧（+2s/+5s/+15s/+18s）并逐帧记 SHA；静置同哈希只说明停稳，不能单独证明已重绘；须对照旧构建同场景 stale 帧并保留事件 seq/`resolved_by` 佐证 | `L2 · Seen 1× (2026-12-17, #392/#398)` | `docs/dev/desktop-preview-qa-g1-2026-12-17.md` / 本文 |
| `L-055` | 320px 浮层长禁用原因 | 320px 宽浮层内禁用项标签与原因必须分行并 `whitespace_normal()` 自动换行（`menu_row_with_reason`），行高随内容自增，不得单行右缘截断；回归断言标签底 ≤ 原因顶、原因/行 bounds 在浮层内且行高 > 单行、点击禁用项无副作用 | `L2 · Seen 1× (2026-12-17, #396/#397)` | `composer/view/overlays.rs` / 本文 |

---

## 三、经验明细（L2 / L3）

### `L-001` 并行隔离禁止 `mise run`，必须进程内注入环境并使用检出内 `CARGO_TARGET_DIR`
- **场景与根因**（`Seen 3× (2026-11-25, 2026-11-26)`）：`mise run check-all` 会按 `mise.toml` 重新加载 `CARGO_TARGET_DIR`，历史上默认共享 `../.cargo-target/soxu`，多条 Worktree 并行时抢占同一 Cargo 文件锁。
- **预防动作**：先注入 `mise env --json`（`MISE_DISABLE_TOOLS=java,maven`、`PYTHONUTF8=1`）到当前进程，再确认 `$env:CARGO_TARGET_DIR`；`mise.toml` 自 2026-11-28 起默认指向检出内 `target/`（`.gitignore` 已注册 `/target/`），各 Worktree 天然隔离且归档时随目录回收；如需额外隔离（如主检出与 Worktree 同时构建）再显式覆写独立目录，随后直接执行 `mise-doctor.ps1`、`cargo` 或 `check-all.ps1`。
- **验证方式**：多路并行无 `Blocking waiting for file lock` 且产物落入各自缓存目录；**状态**：活跃（已晋升入 `CODE_STANDARDS.md`）。

### `L-002` WSL Linux 真机构建绕开 `mise` shims 与 Windows `.git` 隔离约定
- **场景与根因**（`Seen 2× (2026-11-26)`）：在 WSL 调用 `mise` shims 会覆盖 `CARGO_TARGET_DIR` 指向 `/mnt/...` 导致慢且污染共享缓存；宿主 Worktree `.git` 含 Windows 路径导致 WSL `git` 报错。
- **预防动作**：WSL 内运行 `cargo` 前将真实 Rust/Node toolchain `bin` 目录前置到 `PATH` 并设 Linux 本地 `CARGO_TARGET_DIR=/root/.cache/<isolated-dir>`；所有 `git`/`gh` 留在本机执行。
- **补充（`Seen 1× (2026-11-29)`）**：Linux 专用路径语义不能照搬 Windows——`checkpoint::platform::Directory::anchored()` 在 Linux 返回 `/proc/self/fd/<fd>`，任何「按路径重新打开」的 API 再吃这个路径都会得到 `ENOTDIR`（no-follow + O_DIRECTORY 对符号链接）。fd 相对打开用 `Directory::child()`，需要真实路径的 API 传 `dir.path().join(name)`。Windows 上 `anchored()` 是真实路径，故此类缺陷只在 Linux 暴露。
- **验证方式**：WSL 复验零污染宿主机共享 target；**状态**：活跃。

### `L-003` Pi 子代理模型路由选型以 `pi --list-models` 实测为准且优先自动路由组
- **场景与根因**（`Seen 2× (2026-11-26)`）：单点上游长上下文可能发生 SSE JSON 畸形或连接中断，且不得凭记忆拼写模型名。
- **预防动作**：派发前先以 `pi --list-models` 核对真实 ID，当前默认采用 `magpie/auto/deepseek-v4.1-flash-1017`（思考强度 `high`）。
- **验证方式**：长程 AOCI 与双平台构建连续稳定完成；**状态**：已归档。
- **2026-11-30 归档说明**：本条已被 `AGENTS.md` 第三章第 4 条的硬规则接管——后续 Paseo 派发**仅用 `pi` agent**（`magpie/group/jev-adaptive`，思考强度按 Issue 指定），**禁止**新派发或续派 `codex`/`claude`/`antigravity`；上文「默认采用 `magpie/auto/deepseek-v4.1-flash-1017`」的路由建议已过时，仅作历史留存（仍保留「以 `pi --list-models` 实测为准、不得凭记忆拼写模型名」的一般教训）。

### `L-004` AOCI stdio MCP 稳定初始化握手与宿主截断降级协议
- **场景与根因**（`Seen 3× (2026-11-26)`）：内联 `node -e` 易引文冲突且缺少首包 `id: 1` `initialize` 会挂起；宿主插件下 `aoci_overview` 可能被截断。
- **预防动作**：`$env:TEMP` 独立 `.mjs`/Python 脚本严格发 `id: 1` `initialize` → `notifications/initialized` → `tools/call`；`aoci_overview` 出现 `continuation_required=false` 以外的截断信号（Host 截断、缺块、乱序、cursor 失败、Index/chunk 变化）时，**立即停止本次认知链**：禁止读取落地溢出文件，禁止用 `aoci_search` / `aoci_get_entries` / 改 `scope` / 读源码回补 Challenge，也禁止自行调小 `overview_delivery.chunk_tokens` 后自动重开（只提示用户）。截断后可继续 source-bound 调查与工程，但不得声称已具备完整系统认知；完整认知验证必须由一次干净的完整传输重新完成。严禁改 `.aoci/config.json`。
- **验证方式**：`aoci_maintain`、`aoci_update_entry` 与 `aoci verify`/`check` 可重复通过；**状态**：活跃。
- **补充（`Seen 1× (2026-11-29)`）**：`.refs/t3code` 这类**非 Git 根**在运行 `codegraph explore --path <该目录>` 时，工具可能向上找到父仓库（Soxu）的 `.git` 并把查询绑定到本仓索引——表现为「返回的符号全是 Soxu 自己的」，而不是参考项目内容。判定方式：先看返回路径是否落在 `<该目录>` 之下；不满足就按任务书回退到直接读参考源码，不能把父仓的命中当作参考证据。
- **补充（`Seen 1× (2026-11-30)`）**：`overview_delivery.chunk_tokens` 是仓库 `.aoci/config.json` 的配置，不是 `aoci_overview` 的 MCP 请求参数；`.aoci/config.local.json` 不会覆盖它。宿主单块约 7k tokens 发生截断时，按本条停止该链并报告，不得为「过链」临时改仓库配置或自动重开；本次桌面子任务曾临时改小后还原，仍应视为反例，不作为标准处置。
- **补充（`Seen 1× (2026-11-30)`，`#281`/`#301` 与本波文档收口）**：宿主（Pi）单条工具结果上限约 **5.5k tokens**，而仓库 `.aoci/config.json` 的 `overview_delivery.chunk_tokens = 7000`，所以完整 Overview 的**第 1/10 块**就可能被宿主截断——这既不是索引损坏，也不是模型没读懂，按本条停链即可，不得据此把机器基线 aligned 写成完整认知通过。同类上限也会命中 `aoci_maintain`：约 **24 KiB** 的机器签发批次同样可能被单条结果上限截断。此时**唯一**允许的补救是对**同一机器签发批次**做只读分段搬运（原样保留每项 `candidate_id`、`source_sha256` 与批次身份后再提交），**禁止**借此补写或重读 Overview/Challenge，也不得把分段成功写成完整认知验证通过。

### `L-005` AOCI `scope acknowledge` 审查署名脱敏规范
- **场景与根因**（`Seen 2× (2026-11-26)`）：白名单文档/测试触发 `observe` 确认时填写个人用户名既不合规又易泄露隐私。
- **预防动作**：经授权的白名单 `observe` 确认统一使用 `aoci scope acknowledge --reviewed-by "soxu-agent-<issue>" --json`。
- **验证方式**：`aoci verify`/`check` 通过且全仓隐私扫描零告警；**状态**：活跃。

### `L-006` Windows 单平台 CI 会掩盖 Linux 真机边界与 Clippy 告警
- **场景与根因**（`Seen 2× (2026-11-26)`）：Windows CI 不编译 `#[cfg(target_os = "linux")]` 与 Linux Clippy（如 `blocks_in_conditions`、`non_octal_unix_permissions`），容易把历史缺陷带到集成期。
- **预防动作**：涉平台条件编译、文件系统、目录身份与 Git 工作树语义的改动，合入前须在 WSL 实测全仓 Clippy 与目标集成测试。
- **验证方式**：同时留存 Windows 门禁 + 远端 CI + WSL 实测通过证据；**状态**：活跃（已关联 `CODE_STANDARDS.md`）。

### `L-007` 子代理遇冻结缺陷或两轮未果须即时上报，由主控拆单热修复
- **场景与根因**（`Seen 3× (2026-11-25, 2026-11-26)`）：在受限 `Owned Paths` 内围绕冻结 crate 历史缺陷盲目重试既越界又浪费上下文。
- **预防动作**：严格执行 Fail-Fast：遇冻结缺陷或两轮排查未果立刻发 `[BLOCKED / NEED-DECISION]` 并暂停，由主控拆独立热修复 PR 先行治本。
- **验证方式**：多路并行零互踩且热修复清晰解耦；**状态**：活跃（已晋升入 `CODE_STANDARDS.md`）。

### `L-008` 系统盘 `%TEMP%` 防爆规约与高速非系统盘联接边界
- **场景与根因**（`Seen 1× (2026-11-27)`）：多路测试夹具与工具下载会在系统盘 `%TEMP%` 堆积数十 GB；直接把 `%TEMP%` 根目录设为 Junction 会触发祖先 `ReparsePoint` 安全拦截。
- **预防动作**：禁止把大型 `CARGO_TARGET_DIR` 放系统盘；禁止把 `%TEMP%` 根目录建为 Junction，仅可将高增长纯缓存子目录（如 `%TEMP%\mise`、`npm-cache`、`pnpm-cache`）联接至独立高速 NVMe 盘；波次收口巡检系统盘空间。
- **验证方式**：`%TEMP%` 根目录无 `ReparsePoint` 且系统盘可用空间充足；**状态**：活跃。

### `L-009` PowerShell 回归脚本末尾必写显式 `exit 0` 防 CI 继承负向退出码
- **场景与根因**（`Seen 1× (2026-11-27)`）：在 `test-paseo-orchestration.ps1` 中调用负向测试用例会留下 `$LASTEXITCODE = 1`，随后末尾 `Write-Host` 不清零该状态；在 GitHub Actions `shell: pwsh`（以 `-Command ". './script.ps1'"` 执行）下会被直接判定步骤失败。
- **预防动作**：凡调用外部子进程的 `.ps1` 检查或回归脚本，在确认所有断言通过后末尾必须显式写 `exit 0`。
- **验证方式**：使用 `pwsh -NoProfile -Command ". './scripts/<name>.ps1'"` 在本地与 `ubuntu-latest` CI 均返回退出码 `0`；**状态**：活跃。

### `L-010` PR 自动关单格式与合入锁死已审 SHA 纪律
- **场景与根因**（`Seen 1× (2026-11-27)`）：PR 正文中写成 `` `Closes #74` ``（带反引号）时 GitHub 不识别自动关单；审查与合入之间若有新提交推送可能发生未审先合。
- **预防动作**：PR 正文始终裸写 `Closes #<issue>`；主控合并一律使用 `gh pr merge <pr> --squash --delete-branch --match-head-commit <reviewed_sha>`。
- **验证方式**：合入后对应 Issue 自动变为 `CLOSED` 且合入 SHA 与已审 SHA 完全一致；**状态**：活跃（已晋升入 `CODE_STANDARDS.md`）。

### `L-011` Windows CP936 无终端下 `.ps1` 读取 Git 输出防乱码
- **场景与根因**（`Seen 1× (2026-11-27)`）：无 TTY 宿主在中文 Windows 下默认代码页为 CP936，直接从管道读 `git log` / `mise env --json` 的 UTF-8 中文内容会截断成 `` 或破坏反斜杠转义导致 `ConvertFrom-Json` 与提交规范校验误报失败。
- **预防动作**：在读取外部工具 UTF-8 输出的 `.ps1` 门禁脚本开头显式设置 `[Console]::OutputEncoding = [Text.Encoding]::UTF8` 与 `$OutputEncoding = [Text.Encoding]::UTF8`，并加 `git -c i18n.logOutputEncoding=utf-8 -c core.quotepath=false`。
- **验证方式**：在 CP936 Python `subprocess` 宿主中直接运行 `scripts/check-all.ps1` 与 `verify-commits-and-privacy.ps1` 零乱码通过；**状态**：活跃。

### `L-012` Pi 项目级隔离 `context-mode` 与 Worktree 祖先信任兜底
- **场景与根因**（`Seen 1× (2026-11-27)`）：`npm:context-mode@2.2.1` 对超过 16 KB 未分段 `read` 直接拒读、>4 KB 结果截断入 FTS5，且在 `before_agent_start` 拼接输出损伤 Prompt Cache；同时默认 `ask` 信任模式下若 worktrees 父目录未列入全局 `trust.json`，非交互启动会跳过 `.pi/settings.json` 与 `aoci` MCP。
- **预防动作**：在仓内 `.pi/settings.json` 设 `"autoload": false` 与 `"extensions": ["!**"]` / `"skills": ["!**"]` 复用全局包禁用 `npm:context-mode`（缺 `autoload: false` 会触发 Pi 在工作树安装 `.pi/npm/` 并引发 AOCI `missing` 漂移），配合 `.gitignore` 忽略 `/.pi/npm/`，改由 AOCI + CodeGraph + 作用域门禁与独立探索会话协作；同步确认本机 Pi `trust.json` 已信任仓库与 worktrees 祖先目录。
- **验证方式**：AOCI `verify`/`check` 对齐、新工作树 `setup-worktree.ps1` 就绪且 Pi 启动不触发 `ctx_*` 拒读循环；**状态**：活跃（已同步写入 `ADR-010`）。

### `L-013` 平台矩阵告警只在目标平台编译时可见，必须交叉 Clippy 取证
- **场景与根因**（`Seen 4× (2026-11-27, 2026-11-28)`）：`cargo clippy ... -- -D warnings` 只编译当前主机的 `cfg` 分支。`soxu-git` 的 `open_handle` 在 `#[cfg(not(any(target_os = "linux", windows)))]` 分支上留下未使用参数与 `needless_return`，Windows/Linux 本地与远端都不报警，直到 `macos-15` ARM64 原生 Runner 才暴露；反之 Linux 专属告警在 Windows 同样隐形。第二次同因不同面：`crates/soxu-daemon/tests/worktree_lifecycle.rs` 把 `state::WorktreeAdmissionRequest`、`soxu_git::GitProbe`、`WORKTREE_CONTEXT_FILE` 写成顶层无条件 `use`，而使用点全在 `#[cfg(windows)]` 用例与 `#[cfg(target_os = "linux")]` 模块内，macOS 编译面零使用点，遂在集成测试目标上报三条 `unused import`（run `45929401718` / job `140278345298`，测试步骤 skipped，证据为 `build_failed`）。第三次同因不同面：`crates/soxu-magpie/tests/worktree_context.rs` 把 `WORKTREE_CONTEXT_FILE` 与 `WorktreeContextServer` 写成顶层无条件 `use`，两者使用点全部落在 `#[cfg(any(windows, target_os = "linux"))]` 的三个用例内，macOS 编译面零使用点，遂在集成测试目标上报两项 `unused import`（run `45934505956` attempt 1 / Darwin job `140294571285`，检出 `fc5d9034`，测试步骤 skipped）。三次都落在“平台专用符号的导入面/分支面”上，且都是 Darwin 面先于本机暴露。第四次同因：`#119`（M3 #57-2）的 `crates/soxu-git/tests/worktree_recovery_preview.rs` 把 `TargetState` 与 `WorktreeRegistrationCoordinator` 合并写在同一个 `#[cfg(not(windows))]` 导入里，但 `TargetState` 唯一使用点在 `#[cfg(target_os = "linux")]` 用例内——Darwin 编译面（`not(windows)` 成立而 `linux` 不成立）零使用点，macos-15 Runner 报单条 `unused import: TargetState`（run `46057316808`，检出 `aa208cf`）。教训细化：合并多个平台导入到一个 cfg 时，必须以**最窄使用点**的 cfg 为准逐符号拆分，不能因为两个符号“都是平台相关”就共用一个宽 cfg。
- **预防动作**：涉及平台条件编译的 crate 合入前必查 `rustup target list --installed`，并用 `cargo clippy -p <crate> --all-targets --target aarch64-apple-darwin --locked -- -D warnings` 补交叉编译证据。修法必须按 `cfg` 拆函数、保持 `UnsupportedPlatform` 等 fail-closed 语义，禁止 `#[allow]` 掩盖、禁止把 Linux 原语（`O_NOFOLLOW`/`O_DIRECTORY`）放宽到 Darwin。由本次新增三点：①覆盖范围口径写“全 workspace `--all-targets`”，不得用某个 crate（如 `soxu-git`）的交叉 Clippy 代表其它 crate 的集成测试目标已验证；②写测试时，平台专用符号的 `use` 必须与使用它的用例同 `cfg` 门控（形如 `#[cfg(any(windows, target_os = "linux"))] use ...;`），不要先写顶层无条件导入、等 CI 报错再拆；③没有 Darwin C SDK 时交叉仍**不是不可得**：复用已装的 Darwin ARM64 target，跑 `cargo clippy --workspace --exclude soxu-daemon --all-targets --target aarch64-apple-darwin --locked -- -D warnings`，并在同一份证据里**单列排除范围**（`soxu-daemon` 因 `libsqlite3-sys` 需要本机未提供的 Darwin 编译器/SDK）与**被排除范围的原生待办**，不得把 `--exclude` 后的全绿写成“全仓 Darwin 已验证”。
- **验证方式**：交叉 Clippy 零告警 + 远端对应平台 Runner 原生门禁；报告中严格区分「交叉编译证据」与「真机执行」，不得把前者写成后者。若交叉本身被环境阻断，必须如实公示并标未验：本次 `--target aarch64-apple-darwin` `exit 101`，停在 `libsqlite3-sys` 的 `cc-rs: failed to find tool "cc"`（无 Darwin C 工具链/SDK），属 C 构建边界而非“测试目标 Clippy 已通过”；不得为此装 SDK、反复重试交叉或修改依赖，改用“macOS 编译面只保留无条件顶层代码”逐处比对使用点（人工使用点审查只用于定位，双平台全绿不证明 Darwin lint 通过），并交由 `#88` 合流后的真实 `macos-15` Runner 用“原错误 + 修复后同目标 Clippy”组成回退证据。`#96` 已用③的口径取得本机交叉回退证据：同一 `--workspace --exclude soxu-daemon --all-targets --target aarch64-apple-darwin` 命令修复前 `exit 101`（`15.47s`，2 条 error，`worktree_context.rs:2:22`），修复后 `exit 0`（`0.86s`，0 error / 0 warning）；该 `exit 0` 仅覆盖排除 `soxu-daemon` 后的目标面，不能冒称全仓或 Darwin 原生通过。**状态**：活跃。

### `L-014` 测试夹具的 Git 命令必须与生产只读入口同源禁用后台维护
- **场景与根因**（`Seen 3× (2026-11-27)`）：run `45914578287` 的 Ubuntu 24.04 任务上，`binary_and_non_utf8_text_keep_distinct_output_contracts` 的整树快照只差 `.git/objects/maintenance.lock` 的增删与 `.git/objects` 的 mtime。根因是**夹具自己的 `git commit`** 派生了 detached `git maintenance run --auto`（trace2 可见 `child_start` 带 `--detach`），它持有 `objects/maintenance.lock` 并推进目录 mtime，与快照断言并发写。生产只读入口（`probe.rs`、`checkpoint/git.rs`、`repository_create/sandbox.rs`）都已用 `-c maintenance.auto=false -c gc.auto=0` 关闭，夹具漏了这套同源守卫。第二次同因不同面：`crates/soxu-git/tests/repository_create.rs::git` 同样缺少这套守卫，`#89` head `b8ca5fcd` 的 run `45951887087`（Linux job `140349512352`）在 `clone_records_authorized_source_without_temporary_path` 失败，源快照唯一差异也是 `.git/objects/maintenance.lock`（before 有、after 无）；`#103` 以 trace2 正负对照取得实际派生证据后才定因，**不把锁文件名字当作完整定因**。第三次同因更广：`#105` 指向 `probe.rs` 的 `Fixture::run`，同 crate 的 `fixed_diff.rs::command`、`project.rs::Fixture::run`、`worktrees.rs::Fixture::run` 三处属同一构造点缺口（各自夹具先自行提交、再对整根含 `.git` 做零写入断言）。`probe.rs` 的 `file_bytes` 只比较**文件集合与字节**（不含目录 mtime），`PR #89` run `45976349619` attempt 1（head `32969a0`、实际检出 `b724235`、`macos-15` ARM64 job `140429021160`、Git `2.56.1`）的两份 map 为 28 比 27 个文件、`left_only` 仅 `.git/objects/maintenance.lock`，该快照只能证明文件集合差异；**派生链由本轮夹具 trace2 对照取得，不把该历史 run 说成已追踪到后台进程**。
- **预防动作**：把守卫集中到夹具 Git 命令的唯一构造点（单一 `command_with` helper；`repository_create.rs` 为 `git_command`，`extra_args` 追加在守卫之后）。回归用 `GIT_TRACE2_EVENT` 的 `child_start`/`child_exit` 直接断言行为，不用 `sleep`、不删断言、不靠反复重跑；正向对照必须追加 `-c maintenance.autoDetach=false -c gc.autoDetach=false`（已验证 Git 2.53/2.56 均支持），让提交同步等待维护结束，并以**同 `sid` + 同 `child_id`** 的 `child_exit` 核实对照确实等到了该维护子进程退出；只表述对照实际观察到的退出证据，不认定其后代进程已全部回收。对照必须用**有界等待 + 无管道收集**（见 `L-016`），不得用 `Command::output()` 等可能派生子进程的命令。注意 `gc.auto=0` 单独并不足以阻止派生（Linux Git 2.53 实测仍派生），`maintenance.auto=false` 才是关键；对照只翻 `maintenance.auto=true`，`gc.auto` 保持 `0`，不要为了“让维护真跑一下”去开 `gc.auto`。观察用 trace 文件写在夹具自建的真实根内（名字在该 fixture 私有根内唯一），不复用系统临时目录的独立裸文件，也不预删可能碰撞的路径；**trace 目标必须去掉 Windows `canonicalize` 产生的 `\\?\` 前缀**——`#105` 实测该前缀会让 Git 静默不写 trace 文件，表现为 `written=false`，若把它读成“未派生”就是空断言；去掉前缀时必须仍得绝对路径（`\\?\UNC\s\share` 降为 `\\s\share`），不做无条件 `trim`。
- **验证方式**：删掉夹具守卫后回归用例如期失败（`started: true, detached: true`），恢复后受测字节 SHA-256 不变并通过；修复前旧实现重跑 40 次全部通过，证明重跑不能作为修复证据。`#103` 以同一判据在 `repository_create.rs` 上复现：移除 `git_command` 的两行守卫后 `fixture_commits_never_start_background_maintenance` 确定性失败（`MaintenanceTrace { written: true, started: true, detached: true, exited: true }`，`exit 101`），恢复后源文件 SHA-256 与重建的受测二进制 SHA-256 均回到移除前同一值。`#105` 在 `probe.rs` 复现同一判据：仅删 `Fixture::command` 的两行守卫后重建，`probe.rs` 源 `5601BE90…`、`probe` 二进制 `D044B3A2…`，同一回归 `0.34s` 内 `exit 101` 且 trace 为 `written/started/detached/exited` 全 `true`；恢复后源回到 `B4ED49E2…`、重建二进制 `F2E4E91F…`，`10 passed / 0 failed`。**同一回退态下 Windows 上原两个快照用例本次仍通过**，只能说明本次 Windows 回退未再现历史快照差异，不得据此说该竞态“在 Windows 不复现”；守卫的依据是 trace2 派生事实，而不是本地复现 Darwin 快照差异。**状态**：活跃（`L3`，第三次同类实测已触发晋升；`SKILL.md` / `CODE_STANDARDS.md` 的落地与「扫描 `crates/*/tests/**` 夹具构造点、凡有整树零写入断言却缺 `maintenance.auto=false` 即失败」的防呆脚本均由主控另行排期，本轮未改白名单以外文件）。

### `L-015` 管道会吞掉子进程退出码，重跑前必须重建二进制
- **场景与根因**（`Seen 1× (2026-11-27)`）：`cargo test ... | tail` 的退出码是 `tail` 的 `0`，编译或测试失败会被静默当作成功；另一次竞态重复实验中，回退实验后恢复源码却没有重新构建，直接跑到了回退实验遗留的旧二进制，得出「全仓套件 8/8 失败」的错误结论。后者是操作疏漏，不是工具缺陷：`cargo test` 已按 mtime 判断，只是当时没有触发重建。
- **预防动作**：WSL/Linux 验证脚本统一 `set -euo pipefail` 或显式检查 `${PIPESTATUS[0]}`；先重定向到日志文件、单独检查退出码、再 `tail` 日志。做过任何源码回退/恢复实验后，重复实验前必显式显示 `cargo test --no-run` 输出并打印二进制 `mtime` 与 SHA-256，确认跑的是当前源码。
- **验证方式**：每一步都留下 `exit=0` 逐条痕迹，且旧二进制误判不再出现。**状态**：活跃。

### `L-016` 测试内子进程必须无管道、有界等待，失败证据必须有界脱敏
- **场景与根因**（`Seen 1× (2026-11-27)`）：PR `#91` 原 head 的 Windows `rust-check`（run `45917865092` job `140241392408`）在 `Run scoped unit & integration tests` 触到 30 分钟 job 级上限后 cancelled，且 job/run 日志均 `log not found`，远端无任何 per-binary 粒度。同范围本地运行（`-p soxu-daemon -p soxu-git`）**未复现**该超时（原候选 `111s`、最终源码 `94s`），因此远端超时仍属未定因。本条针对的是本用例阳性对照自身的、可独立证实的风险：旧实现刻意重新打开后台维护，并用 `Command::output()` 无界收集 stdout/stderr；`output()` 要读到管道所有写端关闭，一旦有继承写端的子/孙进程存活就会永久阻塞，表现为 step 永不结束、日志无后续行。
- **预防动作**：凡“观察某子进程是否被派生”的用例，受测进程一律 `stdin(Stdio::null())` 与 `stdout/stderr` 不接管道，证据只从 trace2 文件读；等待改成 `spawn` + `try_wait` 轮询 + 截止时间 + 超时 `kill` + 回收窗口，并让“成功 / 非零退出 / 超时 / 观察异常 / 回收未确认”五种结局可分别判定（`try_wait` 自身失败也必须走 kill + 有界回收，不得直接丢弃可能存活的直接子进程）。作为证据的事件必须**按发出进程 `sid` 绑定**：`child_id` 只是该进程内部的子进程序号，启动与退出必须同 `sid` + 同 `child_id` 才算闭环，否则会把后一层 Git 子进程的同号事件误当成顶层维护进程已结束（依据 Git 官方 `api-trace2.html` 的 Event 语义）。超时只允许声称回收**直接子进程**，不得写成对后代进程的证明。断言失败信息只输出布尔与计数摘要，**禁止**在 CI 转储原始 trace2 或整份环境。
- **验证方式**：移除夹具守卫后用例确定性失败且 `0.3s` 内结束；把期限临时改成 `0` 得到 `timed_out` 且 `0.14s` 结束；把 `sid` 绑定退回只看 `child_id` 时负例用例失败；恢复字节后 SHA-256 一致。**状态**：活跃。

### `L-018` 断言路径校验的测试夹具根必须先取真实路径，且规范化只在 Unix 生效
- **场景与根因**（`Seen 1× (2026-11-27)`）：`NativeAssetGuard` 按设计拒绝任何含符号链接的祖先目录，但夹具根直接取自未规范化的系统临时目录。`macos-15` ARM64 CI（run `45940068623`）的 `soxu-daemon --test native_assets` 因此 1 通过 / 5 失败、退码 `101`，失败点全在正向构造（`NativeAssetGuard::new`）而非被测的拒绝分支；同套件唯一“通过”的用例全以 `is_err()` 断言，属于负向断言没走到分支的**伪通过**。用受控 symlink 作 `TMPDIR` 在 Linux 可确定性复现同一根因：全仓 7 个测试目标失败（`soxu-daemon` lib / `native_assets` / 集成 WS、`soxu-drivers` native、`soxu-git` lib / `repository_create`、`soxu-magpie` `worktree_context`）。
- **预防动作**：凡“拒绝链接/重解析点/路径逃逸”的夹具，先创建自己的临时目录，再以 `canonicalize` 取真实路径为根，**全部资产、启动目录、日志与重验目标都从这一个真实根派生**，让正向构造真正成功、负向断言真正落到被测分支。**有意构造**的资产链接、祖先链接、junction、目录替换与 `..` 路径仍原样传给被测函数，不得提前规范化。规范化必须限定在 `#[cfg(unix)]`：Windows 上 `canonicalize` 会附加 `\\?\` 扩展路径前缀，实测会让 `soxu-drivers --test native` 由 `10 passed` 退化为 `4 passed / 6 failed`（Node 夹具 `process.cwd()` 的物理路径与 `SOXU_FIXTURE_CWD` 不再字符串相等，子进程断言退出），并使 `cmd mklink /J` 失效。
- **验证方式**：`TMPDIR` 指向受控 symlink 的 Linux 全仓 `cargo test --workspace --locked --no-fail-fast` 修复前 `exit 101` / 修复后 `exit 0`，普通目录对照 `exit 0`，两者均 40 条 `test result` 汇总全部通过（含夹具派生子进程输出，不能据此称 40 个独立套件）；逐目标计数分别回到 `2 / 6 / 16 / 9 / 27 / 28 / 6` 通过，且负向用例仍在。**状态**：活跃（未晋升，待复现计数或脚本防呆）。

### `L-019` 非法 UTF-8 文件名的夹具只在 Linux 建立盘语义，用具体目标而非 `unix` 桶
- **场景与根因**（`Seen 1× (2026-11-27)`）：`#89` head `b8ca5fcd` 的 run `45951887087`（`macos-15` ARM64）在 `crates/soxu-git/tests/diff.rs::unix_preserves_raw_linebreak_name_and_refuses_a_replaced_symlink` 的 `fs::write` 报 `EILSEQ`。夹具文件名 `line\nbyte\xff` 含非法 UTF-8 字节，而**当前 `macos-15` Runner 所用文件系统对该夹具返回 `EILSEQ`**；Linux 是本项目明确验证支持原始字节路径语义的运行面。属“平台能力明确却写成 `cfg(unix)` 广域桶”的类型错误，与 `L-013` 的导入面/分支面问题同族但根因不同（这次是测试**建盘语义**的平台边界，不是 lint 面）。
- **预防动作**：依赖“文件系统可表示非法字节路径”的用例一律 `#[cfg(target_os = "linux")]`，与仓库既有 `checkpoint.rs::linux_rejects_links_fifos_...`、`repository_create.rs` 同口径；测试名同步改成 `linux_...` 并在注释里写清实测 Runner 的 `EILSEQ` 边界，**不往“某种文件系统只接受合法 UTF-8”这类泛化结论写**。不得为让它“能跑”而删用例、加 `#[allow]`、改被测代码或把夹具改成 lossy。改完必须定向搜全仓同因：`rg -n -g '*.rs' 'from_bytes|from_vec' crates` 配合 `\xff`/`\xfe` 字面量（PS7 不展开 `crates/**/*.rs` 这类 glob，必须交给 `rg` 的 `-g`），并逐个区分“建盘夹具”与“纯内存字节解析”——本次即据此发现 `tests/probe.rs`、`tests/worktrees.rs` 各一处同因建盘夹具（受 `diff` 先行失败掩盖），而 `status.rs`、`worktrees.rs` 的清单解析与 `diff.rs` 的 `\xff` 文件**内容**属跨平台安全，一并保留。
- **验证方式**：Linux 全仓 `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` 与 `cargo test --workspace --locked --no-fail-fast --offline` 均 `exit 0`，三处原始字节用例在 Linux **实际执行**并通过；Windows 同目标分别 `15 / 8 / 10 passed`（三处 Linux 用例不编译）；Darwin 交叉 `cargo clippy --workspace --exclude soxu-daemon --all-targets --target aarch64-apple-darwin` `exit 0`；三者均不得陈述为 macOS 原生通过。**状态**：活跃。

### `L-020` 同因扩围由主控裁决并入同一 PR，不越权也不碎片化
- **场景与根因**（`Seen 1× (2026-11-27)`）：`#100` 首轮只修 `diff.rs` 一处，定向扫描发现 `probe.rs`/`worktrees.rs` 两处同因用例不在 Owned Paths 内。若子代理自行扩面即越权；若各自另开 Issue/PR，则需三轮独立验证、三轮 Darwin 重跑才能全部闭合，且每轮都会被前一处先行失败掩盖。
- **预防动作**：先按 `[BLOCKED / NEED-DECISION]` 上报精确复现、目标执行顺序与掩盖机制，不动手修改；主控裁决后由主控把 Owned Paths 正式扩至同因文件，执行代理在同一工作树/分支续做并保留原环境、参考索引复用与安全边界，不重启代理或另开分支。起草任务书时先用 `rg` 定位符号的**真实文件**再写白名单（`#160` 的 `ServerHello` 实际在 `soxu-protocol/src/rpc.rs`，任务书却写了 `events.rs`，导致开工即阻塞）。
- **验证方式**：三处用例在同一 PR 内同口径门控与改名，一次 WSL 全仓复验三处均实际执行通过；PR 正文与看板同步记录裁决与扩围原因。**状态**：活跃。

### `L-021` GitHub Actions 并发块按运行时求值，`queue: max` 不能与动态取消共存
- **场景与根因**（`Seen 1× (2026-11-27)`）：`#92` 首版把并发块写成「组名按事件分组 + `cancel-in-progress: ${{ github.event_name == 'pull_request' }}` + `queue: max`」。YAML 里 `cancel-in-progress` 不是字面量 `true`，静态看上去合法；实际推送后 run `46023242089` 只有 run 记录、**零 job**，注解原文：`evaluate plan concurrency: Error when evaluating 'concurrency'. .github/workflows/ci.yml (Line: 26, Col: 10): The combination of 'queue: max' and 'cancel-in-progress: true' is not allowed`。
- **预防动作**：GitHub 先按事件解析表达式再校验组合，因此动态表达式同样触发非法判定。一个 workflow 若必须同时满足「PR 取消旧 run」与「main 保留在途并排队」，只能显式写 `queue: single`；要真正用 `queue: max`，就得把取消与非取消拆到不同 workflow（或不同 job 级并发），不能放在同一并发块。把这条规则写进静态契约（`concurrency_queue_max_with_dynamic_cancel`），并补一条「把 `single` 改成 `max` 必须失败」的负向回归。
- **验证方式**：修复后同一 PR 的 run `46024301919`（attempt 1）全 8 job success；契约负例在本地回归矩阵中拦截该组合。**状态**：活跃。

### `L-022` 工具链版本只从 `mise.toml` 读一次，且装完必须实测比对
- **场景与根因**（`Seen 1× (2026-11-27)`）：仓库以 `mise.toml` 锁定 Rust/Node/pnpm，但工作流里同时存在 `toolchain: 1.99.1` 与 `node-version: '26'`、`pnpm version: 12` 三类硬编码，发布仓更是 `toolchain: stable`。任何一次版本升级都只改 `mise.toml`，CI 与发布树则继续用旧值，且**不会报错**——证据里真正跑出来的版本与声明不同，逐平台证据因此失真。
- **预防动作**：① 新增严格解析器，只在检测作业读一次并写成 outputs；② 其余作业一律消费 outputs，禁止再写字面量；③ 安装后立刻跑 `-AssertInstalled` 把实测 rustc/node/pnpm 与声明比对，让「参数写对但没真装上」也失败；④ 解析器对缺项、范围/浮动/复合版本、重复声明、未知工具与畸形 TOML 一律非零退出，绝不回退内置默认值；⑤ 缓存键把工具链版本作为维度，避免跨版本复用缓存把证据混在一起。
- **验证方式**：冷/热两次同 SHA run 的三平台证据均为 `rustc 1.99.1` / `cargo 1.99.1`，PWA 证据为 `node v26.13.1` / `pnpm 12.21.0`，与 `mise.toml` 一致；本地 `test-read-mise-versions.ps1` 81 项断言与 `test-ci-gate.ps1` 的硬编码负向变体共同防守。**状态**：活跃。

---

### `L-023` GitHub `pull_request` 触发丢失时的 dispatch 兜底复验
- **场景与根因**（`Seen 1× (2026-11-28)`）：PR `#121` 的热修提交（`592eb2a`）与空提交强制触发（`3667f99`）均未产生任何 CI run，`gh api actions/runs?head_sha=<sha>` 计数为 0；期间主线 push run 正常创建，说明并非配额或仓库级禁用，属单次事件投递丢失。关闭再重开 PR 亦未触发。
- **预防动作**：确认 head_sha 无 run 后不盲推、不无脑重开；等待一个队列周期（同并发组在途 run 完成）后仍未触发，改用 `gh workflow run ci.yml --ref <分支> -f mode=scope` 对同一棵树做 workflow_dispatch 复验（独立并发分组，不占主线槽位），并在 PR 说明单列该 run 作为三平台证据；本次在合并 `origin/main` 后的推送中事件自然恢复，最终以正式 pull_request run `46065749309` 作为合并门禁。
- **补充（`Seen 1× (2026-11-29)`）**：本仓 CI Gate 要求「同一 run/attempt」的三平台证据。对失败作业用 `gh run rerun --failed` 只会重跑部分平台，gate 会报 `evidence_platform_missing:linux/macos-arm64` 与 `matrix_job_from_previous_attempt`；要么整轮 `gh run rerun <id>`，要么推一个新提交触发全新 run。
- **验证方式**：dispatch run `46063223938`（Darwin Clippy 通过）与 pull_request run `46065749309`（全绿）双证据落档；**状态**：活跃。

### `L-024` 前端构建会重写设计系统预览页，必须按白名单恢复
- **场景与根因**（`Seen 3× (2026-11-28, 2026-11-30)`）：`#123` 的 PWA 任务执行 `pnpm run build:preview` 后，`design-system/soxu/preview.html` 被重新生成并出现在 `git status`，超出该任务 Owned Paths；若随 PR 提交会把构建副作用混入业务 PR。第三次同类：`#278`、`#276`、`#279` 三个连续 PR 均在跑完前端构建后重写了该文件，均由执行代理手工 `git restore` 撤销——同一动作第三次靠人记得，说明只靠纪律已经不够。
- **预防动作**：前端/移动端任务在构建验证后统一 `git restore -- design-system/soxu/preview.html`（或按任务书指定路径恢复），并在 PR 的「已知边界」注明该生成物未纳入本 PR；确需更新预览页时交由设计系统专门任务。
- **早日晋升评估（Seen 3× 已触发 `L3`）**：应把「构建后自动 `git restore` 受控生成物」固化进 `scripts/check-all.ps1` 前端分支（构建结束即检查并对白名单外生成物执行恢复，或直接失败提示），并写入 `CODE_STANDARDS.md` 的前端构建条款。本文件与 `PROGRESS.md` 所在的文档 PR 无权修改 `check-all.ps1` 与 `CODE_STANDARDS.md`，**防呆落地需主控单开治理 PR**；落地后可将本条移入归档区。
- **验证方式**：`#123`、`#278`、`#276`、`#279` 最终 PR 文件清单均不含该文件、`git status` 干净；**状态**：活跃（`L3`，防呆待落地）。
- **生成物陈旧提醒**：`git restore` 只保住提交洁净，不刷新产物——随后的本地验收仍可能读到上一个基线的 `preview.html`，详见 `L-029`。

### `L-025` 工作树删除失败不代表合入失败，回收须按固定顺序取证
- **场景与根因**（`Seen 1× (2026-11-28)`）：`#156` 以 `--squash --delete-branch` 合入后，`gh` 报 `Could not remove worktree ... error: failed to delete ... Permission denied`，本地分支保留。此时子代理刚结束、工作树目录被进程或 Paseo 工作树池占用，属删除阶段的权限/句柄问题，与补丁合并无关；若把它当作合并失败重跑，会得到「已合并」错误或重复尝试删除。
- **预防动作**：先只读确认 `gh pr view <n> --json state,mergedAt` 为 `MERGED` 且 `git log -1 main` 已含该提交；再 `paseo workspace archive <wks> --json`；随后 `git worktree list` 确认目标树已不在列表（Paseo 归档可能已删目录，此时不要 `git worktree remove --force`）；最后 `git diff --stat main <branch>` 为空才 `git branch -D <branch>`。squash 合并后 `git branch -d` 会因「未合并」拒绝，属预期。
- **工作树补充**：工作树内禁止 `git stash push/pop`（共享仓库的 stash ref 与 index 语义容易把其他工作树的改动卷进来）；需要临时保存时用 `git stash create` 或 `git diff > <工作树外文件>`，恢复后核对 `git status` 与文件 SHA-256。
- **验证方式**：`#156` 回收后 `git worktree list` 仅剩主检出、`git status -sb` 干净、`main` 为 `d6b2aad`；`#237`/`#248` 同因复现：PR 报 `Permission denied` 但 `state=MERGED`、`main` 已推进到 `0fab23a`，归档工作区后目录仍可能残留，删除前必须确认无进程占用并单独授权。**状态**：活跃。
- **补充（`Seen 1× (2026-11-30)`，`#265`/PR `#268`）**：`gh pr merge` 已把远端分支删除并移除 worktree 注册，但代理进程仍以该目录为 cwd，导致目录未完全删除且代理后续命令报 `fatal: not a git repository`。正确顺序是：先确认 PR `MERGED`，再 `paseo stop <agent>`，随后 `paseo workspace archive <wks>`；`git worktree list` 已无该树后，用 `git branch -d`（squash 后可能提示未合入）或经确认的 `-D` 回收本地分支，最后 `git fetch --prune`。不要把删除阶段的权限错误当成合并失败，也不要在代理 cwd 未释放时先做递归删除。
- **补充（`Seen 1× (2026-11-30)`，本波预览复核）**：`paseo workspace create --project ... --isolation worktree ...` 未显式传 `--path` 时曾出现退出码 0、stdout 为空，但 `git worktree list` 已新增同名树；再次带 `--path` 调用又生成 `-1` 后缀的重复树。创建命令必须显式传 `--path`，并在启动代理前用 `git worktree list` 与目标目录 `git status -sb` 核对唯一性；发现重复树先确认没有代理 cwd 占用，再按归档顺序回收，禁止直接递归删除。

### `L-026` Windows 进程身份必须绑定出生时间，未核实身份绝不终止
- **场景与根因**（`Seen 1× (2026-11-30)`）：`#237` 真机排查发现长命系统进程 `AMDRSServ.exe` 的父进程早已退出，其陈旧 `ppid` 恰好等于当轮 shell 的 PID，被父链误判为后代；同时若出生时间读不到（`start_time == 0`），仅凭 PID 更无法区分 PID 复用，直接 `taskkill` 可能误杀受保护/系统进程。
- **预防动作**：父链归属必须校验「父仍在同一快照」且「父出生时间不晚于子」；终止集合只取 `identity.verified()`（`start_time != 0`）的容器外后代；未核实者保留在诊断与复核范围，并使复核返回 `Unavailable(snapshot_identity_unverified)`，不得产出 E3。回归必须同时覆盖「未核实身份不进入可终止集合」与「未核实身份强制 Unavailable」。
- **补充（`Seen 1× (2026-11-30)`，`#251`）**：驱动域 7 类 CLI 统一在 `start_with_assets` 建立 Job 并在 spawn 后立即指派；daemon 启动早期持有不可继承兜底 Job。T8 交互式 PowerShell 测试须先回 DSR `ESC[1;1R`，受控 PTY 的 `env_clear` 启动需绝对路径；Node 夹具子进程必须 `detached` 才能区分“有无容器”，否则会随父退出被回收；子进程测试显式固定 `RUST_LOG=info`，避免宿主默认 `warn` 吞掉证据。
- **补充（`Seen 1× (2026-11-30)`，`#265`）**：`sysinfo::Process::group_id()` 是用户主组 GID，不是进程组 ID，**不能**据此判 `pgrp`。Linux 必须从 `/proc/<pid>/stat` 读取进程组，解析时以最后一个 `)` 为界（comm 可含空格/括号）；macOS 无 `pgrp` 时只能降级为 `sid == pid` 或父子级推断，并在报告里保留 `not_group_leader` / `process_table_unreadable` 等降级原因。Unix 专属 `use` 与辅助函数必须按最窄 `cfg` 门控，否则 WSL `-D warnings` 会报 `unused_imports` / `dead_code`。
- **验证方式**：`soxu-core` 纯逻辑回归 27 passed；`pty_lifecycle` 20/20 连跑、`scripts_pty` 24 passed；`#251` 驱动域 7 类正常结束/cancel/Job-off 对照与 T8 真机通过，Windows/Linux/macOS CI + `CI Gate` 全绿；**状态**：活跃。

### `L-027` Windows ConPTY EOF 不保证，进程树证明与输出泵收敛必须分层
- **场景与根因**（`Seen 1× (2026-11-30)`）：`#237` 实测 Job `active_processes == 0`、快照 `AllGone` 后，输出泵线程仍可能长期阻塞在 ConPTY `read`；手工 drop `master`/关闭 HPCON 后 30 秒仍不返回。调大 `PTY_PUMP_JOIN_GRACE` 只会掩盖阻塞，不会产生可核对证据。
- **预防动作**：把「进程树已收敛（E3）」与「输出泵已退出」拆成两层证据；未收敛计入 `PtyShutdownReport::unconfirmed` 与回收器 `timed_out`，并要求 `confirmed + unconfirmed == requested` 可相加核对；不得断言泵必然 EOF，也不得为通过测试放宽 grace。可取消读路径由 `#245` 先做方案与风险评估。
- **验证方式**：`pty_lifecycle` 20/20 连跑、`scripts_pty` 24 passed；Windows/Linux/macOS CI + CI Gate 全绿；**状态**：活跃。
- **补充（`Seen 1× (2026-11-30)`，`#252` / PR `#254`）**：匿名管道 C3 12 轮中 10 轮读被 `ERROR_OPERATION_ABORTED(995)` 中止、2 轮数据胜出；其中 1 轮 `CancelSynchronousIo` 返回成功但读仍取得 15 字节，证明 API 成功不能作为中止判据。真实 ConPTY 三组各 5 轮 marker 全命中并 join，旧同步读本轮未复现 `#248` 的挂起。父进程 std 句柄被重定向时，ConPTY 子进程会继承父句柄而绕开伪控制台；`CreateProcess` 期间临时 `SetStdHandle(NULL)` 三件套后恢复，三组 marker 全部恢复。`filedescriptor 0.8.3` 将 `ERROR_BROKEN_PIPE(109)` 映射为 `Ok(0)`。结论：暂不接入，优先上游安全接口。

### `L-028` 本地门禁被外层超时终止不等于测试失败，判定前先看作用域计划
- **场景与根因**（`Seen 1× (2026-11-30)`）：本地 `check-all` 被外层 900 秒超时终止时，日志可能停在某个 `running N tests`，既没有最终通过标记，也不是测试失败。本次根因是新增的只读脚本被 `detect-check-scope.ps1` 判为 `unattributed_path`，门禁因此回退到全 workspace Rust，编译与测试耗时远超外层窗口。
- **预防动作**：遇到「日志停在 `running`」时按顺序取证，不得跳步：① 跑 `pwsh -NoProfile -File scripts/detect-check-scope.ps1 -IncludeWorkingTree -Json`，看增量计划与 `fallbackReasons`，确认是否发生全量回退及具体回退原因；② 确认是否还有活动的 `cargo`/`rustc` 进程（超时通常只终止父进程，编译子进程可能继续跑）；③ 读完整日志尾部与真实退出码/退出证据，而不是只看最后几行。新增只读脚本先修归因（`#260` 已合入 `1c64da6`，PR `#261`）再跑门禁；确需全量时改为后台运行并捕获真实退出码。禁止用截断日志、末尾 `running` 或「没看到红色」冒充全绿，也禁止据此判定测试失败或反复重跑同一条命令。
- **验证方式**：`detect-check-scope.ps1` 输出显示该脚本已归因、`fallbackReasons` 为空，增量门禁在窗口内跑完并留下 `exit 0` 证据；**状态**：活跃（`L2`，待复现或脚本防呆后归档）。
- **补充（`Seen 1× (2026-11-30)`，`#264`/`#265`）**：两类“假成功”必须单独防呆：① Paseo 包装脚本 `logs` / `inspect` 可能静默返回空且 exit 0，不能据此判断代理空闲或结束，改用 `ls --all --format json`、代理元数据与 Pi 会话 JSONL（`user_message.text` / 最后 assistant 文本）交叉核对；② WSL/Linux 命令接 `| tail` 后看到 `EXIT=0` 只代表 `tail`，必须 `set -euo pipefail` 或无管道保留真实退出码。预览/验收脚本的失败路径必须统一 `await teardown()` 并在 `finally` 收敛 daemon、浏览器、CDP 与端口，禁止用 `process.exit()` 绕过清理；负向回归要断言失败后进程/端口无残留。

### `L-029` 预览伺服的是构建产物，`dist` 与 `dist-preview` 是两条产物线
- **场景与根因**（`Seen 3× (2026-11-30，#270/#276/#279)`）：`#270` 后 4177 继续伺服合入前的旧 `dist`，页面仍显示已删除的伪造遥测；`#276` 与 `#279` 又各自改动前端源码，而常驻 4176/4177 读的是**已经构建好的产物目录**，不随源码自动更新。两个入口读的还不是同一条产物：4176 读 `dist-preview/desktop.html`（单文件静态稿），4177 读 `dist/`（PWA 多文件）。本轮实测再次命中：4177 伺服的 `dist` 构建于 `07:31`，早于 `f7311fc`（`08:57`），CSS 因而缺 `.leading-4`、`.py-px`；而受版本控制的 `design-system/soxu/preview.html` 则是更早一个提交的产物（缺 `f7311fc` 新增的 favicon 链接）。
- **预防动作**：① 合入或验收前先比对「伺服产物字节/SHA」与「当前基线重新构建的产物字节/SHA」，不一致就不能写「预览为当前版本」；② 改完前端后按被伺服的那一条重建（静态稿 `build:preview`，真实 PWA `build`），不要用同一条命令代捐；③ 写验收报告时把差异分类：JS 字节相同仅 CSS 差工具类、差集工具类是否进入运行时、提交版产物与构建产物的差异。本轮 `leading-4`/`py-px` 只出现于 `DesktopWorkbench.tsx`（桌面静态稿专用），因此对移动 PWA 无可见影响，但该判定必须靠源码检索取证，不靠目测。
- **验证方式**：本工作树在 `f7311fc` 重建 `dist-preview/desktop.html` 得到 750,562 B / `1ce253e7…`，与主检出产物逐字节一致（可复现）；重建 `dist` 的主 JS 与伺服版 SHA-256 相同，CSS 差集只有两个桌面专用工具类；4176 实际伺服版与基线产物同指纹。证据见 [`docs/dev/preview-verification-2026-11-30.md`](../dev/preview-verification-2026-11-30.md) §7。**状态**：活跃（`L3`，防呆脚本待主控排期）。

### `L-030` 追加提交后 PR 正文必须随最终 diff 重写
- **场景与根因**（`Seen 1× (2026-11-30)`）：向已开 PR 追加提交（新证据、拆出范围、去掉越界文件）后，正文仍停在首版的「改动范围 / 验收证据 / 已知边界」，评审看到的是不存在的 diff；尤其当追加提交把某些文件移出范围时，正文会谎报包含项，而门禁与合入以实际 diff 为准。
- **预防动作**：每次追加提交后重写正文的「改动范围、证据、已知边界」三节，并以 `gh pr diff --name-only` 对照正文自检；不得沿用首版描述向后合入。文案仍要区分「已验证」「待验证」「不属本 PR」。
- **验证方式**：合入后正文文件清单与 squash 提交 `--stat` 一致；**状态**：活跃（`L2`，待复现或脚本防呆）。

### `L-031` GPUI 程序版预览必须以同一帧逻辑视口、DPI 感知截图与实际中栏宽度取证
- **场景与根因一**（`Seen 1× (2026-11-30，#286/PR #288)`）：首次桌面截图由 DPI-unaware 线程调用 Win32 几何接口，窗口尺寸被虚拟化，脚本又把换算值当作物理客户区传给 `SetWindowPos` 与 `PrintWindow`，于是同一张图里请求尺寸、GPUI 布局尺寸和截图位图不同口径，误判为「输入舱/Statusbar 被顶出、右栏缺失」。源码与同帧日志进一步确认 gpui-pre-windows 0.3.14 已在 `handle_size_change` 中把设备像素换算为逻辑 `Pixels`，再次按 `scale_factor` 相除会引入反向错误。
- **场景与根因二**（`Seen 2× (2026-11-30，#288/#290)`）：壳层与非空时间线的「阅读列宽」曾按整窗宽度固定取 760px 上限，右栏 Docked 并排后真实中栏只剩约 498px，内容溢出被裁切；而空态没有长文本，不暴露该缺陷，只看空态截图会漏判。取证实务上还会撞到第二类摩擦：Windows 上只要 `target\release\*.exe` 还在运行，采样/截图进程就会长期持有该文件句柄，随后的构建报 `Access is denied`。
- **预防动作**：① 取证进程先设 `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`，将物理客户区、DPI、逻辑客户区分别记录，并使用 `PrintWindow(hWnd, hdc, PW_RENDERFULLCONTENT)`；GPUI 内部只消费一次逻辑视口快照。② 壳层把 `titlebar + body + statusbar` 固定为逻辑窗口高度，三段显式高度且 `flex_shrink_0`；屏幕不可达的断点尺寸用纯逻辑不变量测试覆盖，不靠改系统分辨率或缩放「制造」证据。③ 阅读列宽一律取 `min(760, 实际中栏宽 − 导航轨占宽)`（`WorkbenchGeometry::canvas_content_width(reserved_width)`），禁止按整窗宽度取上限；**空态截图通过不等于布局无裁切**，必须用非空夹具在右栏 Docked 下复验。④ GUI 取证与采样前先把 release 二进制复制到 `%TEMP%` 并从副本启动；构建/重编前确认该进程已按 `WM_CLOSE` 退出，**禁止**为解锁杀对端进程、也禁止另起 target 目录重编（会与并行任务抢 target 并污染基线产物）。⑤ 截图必须**按 window 尺寸建图**再按 `ClientToScreen(0,0)` 相对窗口原点的偏移裁出客户区（本机 DPI 144 为 11 px）；直接按 client 尺寸建图会整体右移并裁掉右缘，把紧贴右缘的导航轨误报为「UI 裁切」。
- **验证方式**（一）：DPI 144 / scale 1.5 下，`1138×640` 四栏与输入舱/Statusbar 全可见，`1023×640` 右栏按断点收起，`800×600` 与 `800×480` 无纵向裁切；`cargo fmt`、`clippy -D warnings`、桌面包 289 tests 与真实窗口截图同时留证。
- **验证方式**（二）：#290 的 `canvas_content_width(reserved_width)` 修复配合 `layout::tests::canvas_content_width_never_exceeds_actual_canvas`（覆盖 1280×720 / 1138×640 / 1023×720 / 800×600 / 360×480 与零宽、超大保留宽度），`soxu-desktop` 296 项测试通过（294 单元 + 2 集成）；同夹具同 DPI 下 `1138×640` 从 `B2CC58E2…`（43,471 B，助手首字与气泡左右被切断）变为 `0DC07579…`（55,857 B，描边闭合、无跨列切断），`800×600` 保持 `FAAFAA99…`（37,268 B）不变，证明修复只作用于 Docked 并排路径；空态两张（`4E71D561…` / `1143F793…`）与修复前同 SHA，证明未触及空态渲染。
- **场景与根因三**（`Seen 3× (2026-11-30，#294)`）：Regular 断点（`640 <= width < 1024`）下曾报告「轮次导航轨被右缘裁切、活跃刻度只剩 13 物理 px」。#294 复现发现 `GetClientRect = 1534×960`、`GetWindowRect = 1556×971`、`ClientToScreen(0,0)` 相对窗口原点 `ClientOffsetX = 11`；按 client 尺寸建 1534×960 位图后 `PrintWindow(PW_RENDERFULLCONTENT)`，画的是**整窗内容**，客户区的 11 px 左偏移不被扣除，画面整体右移 11 px：左侧多出 11 px 黑边、右侧 11 px 被位图边界裁掉。导航轨是 Regular 下紧贴客户区右缘的最后一列（20 px 轨内 `justify_end`），于是 11 px 右移正好落在轨上，活跃/普通刻度从 24/15 物理 px 掉到 12.92/3.91 px、右缘 gap 0——看起来就像「轨列向右溢出约 7.3 逻辑 px」。Wide（1138×640）导航轨右缘在画布列内 x = 1137，11 px 只裁到右栏背景，所以旧图「Wide 无裁切」的结论在正文范围内仍成立，却掩盖了取证口径错误。
- **验证方式**（三）：同一二进制、同一夹具、同一 DPI 144 下，改用 **window 尺寸建图 + `ClientOffsetX` 裁剪**后，`1023×640` / `800×600` / `800×480` 的活跃刻度覆盖率等效宽度 23.84 物理 px、普通 14.82 px（设计 24/15），右缘距客户区 0.08 px（仅抗锯齿列）；`1138×640` 不变。同时用旧方法复现的四张图 SHA（`967F232A…` / `FAAFAA99…` / `97AEB8E3…` / `0DC07579…`）与既有证据逐字节一致，反证旧图确实出自 client 尺寸建图。阈值口径（白 `≥235`）读数少 2 px，**不得把阈值差当作空白边距或裁切证据**。
- **验证方式**（四）：r2 预览包新增 `capture-correction.json`，主截图切到 `screenshots-corrected/` 四张客户区裁剪图，旧 `screenshots/` 只作历史；`manifest.json` 重新计算 23 个普通文件字节/SHA 并通过全量比对，r2 zip 24 条目、4,957,346 B、`A65F1BFD…430`。二进制仍为 `1FB60BE0…7F3`，未重新编译。
- **验证方式**（五，`Seen 4×` 依据）：2026-11-30 独立复核在 150% DPI 下按本条 ⑦ 点口径重做取证——原生窗口类 `Zed::Window`、标题 `Soxu`、默认真实客户区 1680×1080，四栏/时间线/工具卡/审批卡/输入舱/右栏/状态栏/导航轨全部可见；5 次启动（4 次夹具 + 1 次空态）均 `WM_CLOSE` 退出码 0、关闭 27–42 ms、无残留预览进程、TCP 全程 0；126.2 s / 25 点采样工作集 37.92→37.91 MB（峰 38.00）、私有 35.68→28.37 MB、句柄 362→356、线程 26→24。首轮 `fixture-wide*.png` 的「输入舱/右栏缺失」确认为 DPI-unaware 取证伪影并**作废，不得再写成产品缺陷**；仍属短窗，不宣称零泄漏。
- **验证方式**（六，`Seen 5×` 依据，r3 复现性）：r3 程序预览（`b1ca332`，release）在同一二进制、同一夹具、150% DPI 下两次独立启动，截图 SHA-256 完全一致（`fixture-default-run1/run2` client `53E8C006…` / window `811A45A3…`；`empty-default-run1/run2` client `FFB56EFE…` / window `D3C77C05…`），且静态夹具默认窗口截图与 r2 同场景**逐字节一致**（client `53E8C006…`、window `811A45A3…`），即 **r2→r3 渲染零回归**。两组 5 分钟采样（32 点/组）仅见短窗波动：静态夹具工作集 38.40→38.70 MB、私有 36.20→28.58 MB（−7.62）；空态 41.86→39.69 MB、私有 38.37→28.82 MB（−9.55）；句柄/线程均从峰值回落，退出码 0、关闭 26 ms、残留 0。
- **关闭期日志判据（同批定位）**：关闭时控制台打印 `gpui-pre-windows 0.3.14` 的无效句柄日志（`0x80070578` / `0x80040102`）。源码位置为 `gpui-pre-windows-0.3.14/src/window.rs` 的 `impl Drop for WindowsWindow`：先 `ShowWindowAsync(hwnd, SW_HIDE)`，再在异步任务里 `RevokeDragDrop` + `DestroyWindow`，而 `WM_CLOSE` 的默认处理已销毁窗口，两个调用遂落在已销毁句柄上。**只有 exit 0 + residual 0 + 句柄/线程从峰值回落三者同时成立**才可判为关闭期噪声；不得据此宣称无泄漏，也不得靠升级依赖掩盖（crates.io 最新 `0.3.15`，升级另立任务评估）。
- **状态**：活跃（`L2`，`Seen 5×`，待脚本防呆；晋升 `CODE_STANDARDS.md` 需另开治理 PR）。

### `L-032` 子代理不得自行创建下一层 Paseo 代理，需要时上报主控
- **场景与根因**（`Seen 1× (2026-11-30)`）：`#295` 的一个文档子任务在收到明确任务边界后，**误建了一个下一层 Paseo 代理**去处理新发现的缺口，相当于把主控的派发权与 Owned Paths 白名单同时绕开。该代理被主控发现后**立即停止**，全程无任何文件写入，也未保留工作树。这属于**编排边界越权**，不是产品缺陷。现存 `AGENTS.md` 第三章第 4 条只规定「唯一派发引擎」与主控统一派发，**尚未**写入子代理侧禁令，因此本条是该规则待晋升的来源，不得描述为已固化。
- **预防动作**：任务书与开工回执都把「不得创建、派发或续派下一层 Paseo 代理」写成硬条款；子代理发现存在需要新会话/新代理的需求（并行拆单、跳仓库调查、长任务托管、任务书缺参考入口）时，立即按 `[BLOCKED / NEED-DECISION]` 上报「需要何种代理、目标工作树、Owned Paths、预计范围与依赖」，由主控决定派发或并入本任务。子代理不自行调用 `paseo run` / `workspace create` / `send`，也不以「顺手开一个」规避白名单。
- **验证方式**：`pwsh -NoProfile -File scripts/paseo-ctl.ps1 ls --json` 核查代理列表最终只剩主控派发的会话；被停止的误建代理未留下工作树，也未改动任何文件；三份文档提交的 `git diff --name-only` 仅含 Owned Paths。**状态**：活跃（`L2`，`Seen 1×`，待晋升 `AGENTS.md` 或 `SKILL.md` 硬条款）。

### L-033 自绘窗口控件「pressed 粘滞」：`on_mouse_up_out` 必须与 `on_mouse_up` 成对

- **场景**：`#316` 自绘 Windows 三键（46×48，`WindowControlArea` 命中）。首轮实现只绑 `on_mouse_up` 清 `pressed`。
- **现象**：任三键上按下、把指针拖出该键后再松开，`pressed` 永不清除；关闭键长期停在 `#B02A1B` 红底 + 白 ×，最大化键长期按下灰底。
- **根因**：`gpui-pre-0.3.14/src/elements/div.rs:215-223` 的 `OnMouseUp` 监听器只在 `hitbox.is_hovered(window)` 为真时回调；`on_hover(false)`（`:360-371`）只清 `hovered` 不清 `pressed`。
- **修法**：抽出纯值类型 `PointerState { hovered, pressed }`（`hover/press/release/visual`），`release(button, outside)` 两条路径都清 `pressed`，并额外绑 `on_mouse_up_out(MouseButton::Left, …)`（`div.rs:283-296`）。**不要**在 `on_hover(false)` 里清 `pressed`——系统 caption 语义要求按住拖出仍保持按下态。
- **验证**：单测 `pressed_clears_after_release_outside_button`（进入→按下→移出仍 Pressed→键外松开→Normal→重复 release 幂等）+ Anode 实物（关闭键/最大化键按下拖出松开后三键无残留高亮）。
- **外推**：任何「只有 `on_mouse_up` 清理按下态」的自绘按钮都适用，包括后续右栏与时间线交互控件。

### L-034 CI 红灯先归因：零改动证明 + 本机重复 + 时序假设

- **场景**：`#319` 的 `Rust (windows)` 在 `crates/soxu-desktop/tests/daemon_connect.rs:472` 失败（`pending_overflow_forces_resync_snapshot`，21.01s 处 tokio `Elapsed`）。
- **归因步骤（固定顺序）**：① `git diff 7687517..2f9fb12 -- crates/soxu-desktop/tests/daemon_connect.rs` 输出为空 → 本 PR 零改动；② 本机串行重复 10 次全部 0.71–0.72s 通过；③ 读用例定位到 `sleep(700ms)` 的「客户端已消化 >1024 条触发溢出」假设，在慢 runner 上不成立 → 命中 `TEST_BUDGET=20s`；④ 判为**既有 flaky**，独立测试稳健性 PR 处理，不塞进业务 PR。
- **反例（禁止）**：直接改业务代码「顺手修好」、用 `rerun` 反复撞绿、或把 flaky 记成「环境问题」而不留证据。
- **衍生**：合入结论必须写清「哪些绿灯是本 PR 的、哪些是重跑偶然」，`--match-head-commit` 只锁 SHA 不代表门禁稳定。
- **滚动历史门禁（2026-12-17/18，`#402` / `#403` / `#404`）**：先绑定 run、事件、PR head 与实际检出的临时合并/主线 SHA；对照合并父节点、PR 新增提交清单及 `git merge-base --is-ancestor <失败提交> <本轮 main 基线>`，把失败题名和精确 SHA 绑定。`#402` 主线 push run `50084596391`（检出 `3baade0`）、`#403` PR run `50127302100`（检出临时合并 `f34bb74`）与 `#404` PR run `50223322623`（检出临时合并 `c1160af`）的失败标题都属于主干祖先 `d230d68`，并非 PR 新增提交；`#402` 合入后的旧标题阻断属治理历史，不是 G2-A 业务失败。再检查 `CI Gate` 失败键和治理 job 的逐步结论：提交标题校验失败不是扫描命中，独立扫描 `SKIPPED` 不是 `PASS`，也不能由其他候选或本地扫描补作远端通过。不盲目重跑或重写旧提交；门禁政策调整须另行裁决，本记录不授权变更。
- **跨平台 CLI 参数与真实 Git 夹具（`#405`）**：Windows 盘符路径测试成功，不证明同一 PowerShell 转换在 Unix 会生成有效的 CLI 参数。R2 run `50302461282` 的 Linux 夹具把路径转成 URI 后丢失源参数，`git clone` 因参数移位退出 `128`，不是门禁负向用例通过。R3 直接按独立参数传入含空格、符号和中文的原生路径，用 `--no-local --depth=1` 生成真实浅克隆：源分支至少两条提交，先断言 `git rev-parse --is-shallow-repository` 返回 `true` 且 `git rev-list --count HEAD` 为 `1`，再断言原本合法的同端点范围明确因浅历史而被拒绝。只看到 clone 成功或门禁非零退出都不足为证。R3 PR run `50307090686` 的 `525/525` 不补作 R2 的通过记录。
- **合入后逐次留证（`#402` / `#403` / `#404`）**：按「已审 head → PR 事件 run → squash SHA／树对象 → `main` push 事件 run」核对，树对象一致仍不等于两次 CI 都通过。`#402` PR run `50082642258` 实扫 273 个提交，但合入后 `main` push run `50084596391` 被旧标题阻断且扫描 `skipped`；`#403` PR/主线实扫 270 / 269 个提交；`#404` 的 `50326766981` 为 8/8，Gitleaks 实扫 270 个提交，主线 `50330776572` 实扫 266 个提交。同一成功 run 仍有条件专项 `skipped`，不能借 `#405` 的专项成功补作本次证据。只按回读时点记录运行中、跳过或成功；候选版 Anode 截图也不能改挂到合入版名下。
- **Linux 容器验收**：临时目录位于含 `.git` 的祖先下时，原生启动资产守卫会按预期拒绝。将 `TEMP`、`TMP`、`TMPDIR` 统一指向无此类祖先的私有临时目录。若容器 PID 1 不回收孤儿进程留下的僵尸进程，用环境中预装的 `tini -s --` 包装原验收命令，保留 `/proc` 回收断言。测试断言退出输出前，先确认子进程退出，再并发等待 stdout 和 stderr 采集读到 EOF，避免误读空缓冲区。见 `crates/soxu-daemon/tests/cli_args.rs`。

---

### L-035 不要凭 grep 印象断言「框架不支持」

- **两次实例**：① `#308` 声称「`gpui-pre 0.3.14` 无元素级动画 API」，实际 `src/elements/animation.rs:15/82` 有 `Animation`/`AnimationExt`，`src/app.rs:1411` 有 `reduce_motion`；② 声称「无 `ScrollHandle` 无法保位」，实际 `src/elements/div.rs:1596 track_scroll`、`:4362 offset`、`:4498 set_offset_real`。
- **代价**：错误结论进了文档与 PR 正文，审核第 4、5 轮才纠正，等于多花两轮。
- **规矩**：否定性断言必须附依赖源码 `file:line`；区分「框架做不到」与「本轮没做」；审核模板的「声明核对」段专门查这个。

### L-036 GUI 证据必须脚本化核对

- **实例**：`#308` 手写证据表出现 3 处 SHA 与落盘不符、4 张新图未登记；`#319` 也曾因截图未落盘导致「哈希不可复算」。
- **做法**：截图统一落 `%TEMP%\soxu-<issue>\shots\`，每张配 sidecar（首行 `method / request_id / behavior / result`）；`scripts/verify-evidence.ps1` 重算 SHA、检查 sidecar、与 manifest 对账并直接输出可贴 PR 的 Markdown 表；`-SelfTest` 覆盖三条退出码路径。
- **判据**：PR 证据表与脚本输出必须同源；出现「未登记 / SHA 不一致 / 缺 sidecar」先修再交。

---

### L-037 一条阻断 = 一个可回退提交

- **实例**：`#322` R1 六条阻断被压成一个 22 文件、+2069/−291 的提交 `a044f03`；R2 判出的 3 条新缺陷（ABBA 死锁、激活会话不切换工作区、拒绝语义不可达）全部来自这同一提交，无法分条归因，只能整块重验。
- **做法**：修复轮按阻断分提交（`fix(tx)` / `fix(identity)` / `fix(git)` / `fix(desktop)` / `fix(registry)` / `docs+test`），每个提交自身可编译、可回退。
- **判据**：审核模板 §2.4 要求作者给出「阻断 → 提交 SHA」映射；缺失即 REQUEST-CHANGES。

### L-038 拒绝语义必须证明「允许路径可达」

- **实例**：`ForgetWorkspace` 为安全先拒绝「仍有活动会话」的移除，但仓库里 `sessions` 只打 `archived` 标记、从无 `DELETE`，于是 `workspace_has_sessions` 恒真 —— 拒绝分支吃掉了全部正常路径，功能实际永久不可用。
- **做法**：每写一个 `ErrorCode` 拒绝分支，同时补一条「条件满足时真的能成功」的用例（如 `forget_after_archived_session_succeeds`）。
- **判据**：`docs/ops/REVIEW-TEMPLATE.md` §2.4 第 5 行；缺该用例即 REQUEST-CHANGES。

### `L-039` GPUI `KeyBinding::new("secondary-...")` panic 与 Action-before-key_down IME 护栏

- **场景与根因**（`Seen 1× (2026-12-04, #338/PR #341)`）：① `gpui-pre-0.3.14` 中 `KeyBinding::new` 内部以 `os = None` 解析按键串，传入 `"secondary-..."` 会直接运行期 panic；若改为 `keystroke.modifiers.platform || keystroke.modifiers.control`，在 macOS 上又会把 `Control+A/Z` 误判为主修饰键；② GPUI 事件分发先匹配 `Action`（如补全 `ConfirmEntry`）再进入 `capture_key_down` / `on_key_down`，仅在键盘回调检查 IME 组合状态会被 Action 绕过。
- **预防动作**：① 跨平台主修饰键绑定一律走 `KeyBinding::load(..., cx)`（推荐）或 `#[cfg(target_os = "macos")]`，事件判定用 `keystroke.secondary(cx)` 或平台显式分支；② 凡可能在输入焦点激活的 `Action` 处理器（如 `ConfirmEntry` / `DismissMenu`）必须首先检查编辑器的 `marked_text_range().is_some()`，组合态下让位给系统 IME。
- **验证方式**：`crates/soxu-ui` 平台键位与 `ConfirmEntry` IME 组合护栏单测全绿（`PR #341` `55b43a5`）。

### `L-040` Paseo 快照缓存清理与主导者派发档位约束

- **场景与根因**（`Seen 1× (2026-12-04, #338)`；`2026-12-17` 切换派发体制补充）：① 修复本机 Node/CLI 工具链后 Paseo 仍在毫秒级复用旧 `pid` 失败信息，根因是 `provider-snapshot-manager` 在内存中缓存了上次失败快照，且 `paseo reload` 不清内存状态；② 路由组 `magpie/group/coding-high` 仅允许 `thinkingOptionIds: ["high"]`，传入 `medium` 会被网关直接拒绝。
- **预防动作**：① 工具链修复后若 Paseo 毫秒级复现旧报错，经用户明确授权后执行 `paseo restart`（不加 `--kill-terminals`）清空内存快照；② 2026-12-17 起主导者派发统一走 `scripts/paseo-run-claude.ps1`，固定 `--provider claude`、`-Model "auto/deepseek-v4.1-flash-1214[1m]"`（显示名 `DeepSeek V4.1 Flash · routing group`）、`-Thinking "high"`；波次派发用 `scripts/paseo-launch-wave.ps1` 默认值并拒绝非 `high` 档位；模型/档位变更前必须先跑 `pwsh -NoProfile -File scripts/paseo-ctl.ps1 provider models claude --json` 核实。
- **验证方式**：`paseo restart` 后角色首包恢复正常执行，派发与巡检闭环稳定。

### `L-041` GPUI `Entity::cached` 掩码边界与首帧焦点环全窗刷新

- **场景与根因**（`Seen 1× (2026-12-05, #342/PR #344)`）：① 本地 `gpui-pre-0.3.14/src/view.rs:544-585` 将 `(bounds, content_mask, text_style, opacity)` 全部纳入 `ViewElementCacheKey`；外层 `overflow_hidden` 宽度变化动画会更改子视图 `content_mask`，使内层恒宽 `.cached()` 在过渡帧 `cache miss` 并重新布局；② `window.rs:6117-6126` 首次从鼠标切入键盘模式时触发全窗刷新更新焦点环。
- **预防动作**：① 侧栏/抽屉滑动动画采用「外层裁剪 + 内层恒宽 `.cached()`」，如实区分「过渡期恒宽无折行跳变」与「静止及兄弟面板活动期 `0` 次重绘」，不在动画过渡帧强行断言 cache hit；② 局部重绘计数 `#[gpui::test]` 先完成输入模态稳定后再采集 `renders(...)` 基线。
- **验证方式**：`PR #344` `shell::tests::composer_typing_preserves_cached_chrome` 连续三轮中文输入时三大 Chrome 增量严格为 `0`。

### `L-042` 桌面端副握手双轨水位线与跨水位/跨广播待结算保护

- **场景与根因**（`Seen 1× (2026-12-05, #342/PR #344)`）：① `GetStateSnapshot` 线缆无 `seq` 且与服务端事件广播分通道到达；若改用只读副连接 `ServerHello { snapshot_seq }` 并直接前推主 `EventCursor` 至 `baseline` 或丢弃水位内事件，会漏掉快照不承载的 PTY 输出/队列/打断 `Idle`/请求原文；② 审批先写库清除待办再发布 `ApprovalResolved`，结算可落在 `seq > H` 或夹杂主连接 `SnapshotSynced(H+1)`；③ CI 慢机下断线结案 `Response(Transport)` 与 `RequestsFailed` 顺序不固定。
- **预防动作**：① 严格分离主事件游标 `EventCursor`（逐帧不跳）与快照覆盖水位 `snapshot_floor_seq`（仅拦截水位内整表/摘要覆写，穷举 `DaemonEvent` 无 `_ =>` 通配符）；② 在线副快照、`SnapshotSynced` 广播与 `apply_snapshot` 分离（同连接广播走 `reconcile_snapshot`，首屏与重连才全量清理），待结算原载荷用有界 64 条缓存保留至同 ID 结算或会话移除；应用 `Idle` 副快照与广播均同步唤醒 `InterruptCoordinator`；③ 跨平台断线断言按 `request_id` 在有界循环匹配两种传输失败结局并串行复跑验证稳定。
- **验证方式**：`PR #344` R1–R9（`b27e677`）本地 596 项复跑、跨水位/跨广播/两种打断顺序回环及远端三平台 CI 8/8 全绿。

### `L-043` GPUI 焦点单一事实源与终端/子控件卸载集中还焦

- **场景与根因**（`Seen 1× (2026-12-05, #345/PR #347)`）：① 过滤框依赖快捷键触发时手动置位的 `filter_focus` 布尔标记，鼠标点击或 `Tab` 进出过滤框不会更新它，导致键入 `src/` 被壳层误拦截清空已有文本，或 `Tab` 移出后导航状态脱节；② 仅在整栏隐藏时还焦，当断线、PTY 能力丢失、当前选中工作区被移除或非鼠标切页卸载终端输出节点时，外层检视器仍可见导致终端焦点掉进 GPUI 回退根节点。
- **预防动作**：① 所有冒泡快捷键与输入路由一律以真实 `FocusHandle::is_focused(window)` + `marked_text_range().is_some()` 为唯一事实源，禁止旁路布尔副本；② 受控交互子控件因状态/权限变化或页签切换即将卸载时，在渲染同步期依据真实句柄集中还焦到检视器根或开关按钮。
- **验证方式**：`PR #347` R3（`fd5ef9a`）`real_filter_focus_preserves_slash_and_releases_tab_navigation` 与 `terminal_focus_returns_to_visible_control_when_input_disappears` 覆盖三种入口与六种失焦场景全绿。

### `L-044` Pi 缓存门禁隔离、孤立测试进程锁回收与 `clean-targets` 保护回归

- **场景与根因**（`Seen 1× (2026-12-05, #345/PR #347)`）：① 工作树中 `pi` 运行生成的 `.pi/agent/.agentrouter-models-cache.json` 与 `.agentrouter-pacing` 不在 `.gitignore`，触发 `detect-check-scope -IncludeWorkingTree` 判为未归因路径并回退全仓 Rust + PWA 构建；② Anode 预览失败遗留孤立测试进程 `soxu-desktop.exe`（PID 66316）导致 Cargo 覆写报 `os error 5`；③ `scripts/clean-targets.ps1` 第 91 行报错提示写「最近 30 秒内仍有写入」，实际传入 `Test-Idle $Path 30`（单位分钟），且直接对主检出 `target` 执行 `-Remove` 会整目录递归误删 `target/preview-evidence/`。
- **预防动作**：① `.gitignore` 已精准纳入上述 `.agentrouter-*` 缓存；② 遇 `os error 5` 核验 `Win32_Process` `ExecutablePath` 且报批后仅停该孤立 PID；③ 已将 `scripts/clean-targets.ps1` 拆清为 `Test-IdleSeconds 30` 并新增 `$ProtectedSubdirs = @('preview-evidence')` 保护与 `scripts/tests/test-clean-targets.ps1` 夹具回归；④ 同步把 `daemon_connect` 700ms 固定睡眠改为首连接溢出断连 `oneshot` 信号、把 `pty_lifecycle.rs:1306` `strip_prefix` 改为兼容 `RUST_TEST_THREADS=1` 拼接行的 `split_once("SOXU-GRANDCHILD=")`（`L-034`）。
- **验证方式**：`test-clean-targets.ps1` 全绿、`daemon_connect` 20 次连跑通过、`pty_lifecycle` 在 `RUST_TEST_THREADS=1` 与 `2` 下双模式通过。

### `L-045` GPUI 抽屉双断点环绕、退场键入隔离与 `r4` 预览包一致性校验

- **场景与根因**（`Seen 1× (2026-12-05, #309/PR #349)`）：① 窄视口（`<900px` 左抽屉、`<1120px` 右抽屉）使用默认 `tab_group()` 只做普通 Tab 组而不阻断或环绕，连续 Tab/Shift+Tab 会穿透至被遮罩覆盖的底层控件；且左抽屉 220ms 退场过渡期间若即刻交还焦点到标题栏，退场中帧按下 `Tab`/`Enter`/`Space` 仍会触发遮罩下方控件；② Anode 桌面复测初期若混用缩窗前绝对坐标和 Unicode 文本注入（未换算实时客户区矩形并用硬件扫描码），会导致 ConPTY 终端交互出现假阴性 P1；③ `r4` 重新打包及多轮复审修正后，旧轮次的 sidecar 与 QA 矩阵行若不随同删旧重算，易残留与最新程序 commit 不一致的历史引用。
- **预防动作**：① 抽屉与模态层必须用 `soxu_ui::keynav::step_within` 实现双向 Tab 环绕，退场动画期间根节点捕获并截断键入/激活、仅放行反向重开（`Ctrl/Cmd+B`）并把 `RestoreLeftDrawerFocus` 延后至遮罩卸载帧，同时在 GPUI 常规动效下用虚拟时钟覆盖全路径单测；② Anode 实窗点击一律按实时 `ClientToScreen` 客户区换算并配合硬件扫描码验证 ConPTY；③ 重新打包 `r4`（及清理主检出 `target/debug`）后必须用脚本逐文件复核 ZIP/manifest SHA-256 与源码 commit 一致性，清除失效矩阵历史行，且清缓存严禁对含 `target/preview-evidence/` 的根目录跑整树递归删除。
- **验证方式**：PR `#349` R1–R4 审核 `P0=0/P1=0/P2=0`，桌面 560 测试全绿，`r4` 包 13/13 + `manifest.json`（ZIP `7,523,386 B` / `BD5F0687...`）双次冷启动截图逐字节一致且与 `32c71a2` 主线源码零代码差异。

### `L-046` Paseo `send` 长文本不得走命令行位置参数

- **场景与根因**（`Seen 1× (2026-12-06, #353-FOLLOWUP)`）：多行任务书直接作为 `paseo send` 的位置参数传入时，Windows 侧 PowerShell/批处理包装按空白切分参数，`#` 与空格使其在首个单词处截断，代理收到的 `user_message.text` 只剩一行标题，任务书正文丢失而调用侧退出码仍为 0。
- **预防动作**：多行任务书一律写入 UTF-8 文件，经 `scripts/paseo-dispatch.ps1` 以 `--prompt-file` 投递并核验 SHA-256；投递后必须回核目标代理日志里的 `user_message.text` 与文件全文逐字一致，缺失或截断时向同一代理补发并复核，不得以退出码 0 代替全文送达。
- **验证方式**：本波任务书经 `--prompt-file` 投递后日志全文与源文件一致（含 `#353`、`B1–B6` 等含空格/井号片段），开工回执可完整引用任务书小节。

### `L-047` `cargo test` 默认目标集不含 `examples/*.rs`

- **场景与根因**（`Seen 1× (2026-12-06, #351/#362)`）：Wave A1 审核发现 7/12 项示例测试失败未在本地门禁与远端 CI 暴露——`cargo test --workspace` 与 `cargo test -p soxu-ui` 均不编译 `examples/gallery.rs`，其中的 `#[gpui::test]` 从未执行，分段数变更类回归因此双重隐身。
- **预防动作**：本地 `scripts/check-all.ps1` 在 `[6/7]` 的 `workspace` 分支与命中 `soxu-ui` 的增量分支显式追加 `cargo test -p soxu-ui --examples --locked`；`.github/workflows/ci.yml` 的 `Run scoped unit & integration tests` 在 `RUST_SCOPE=workspace` 或包参数含 `soxu-ui` 时同口径追加，示例日志合并进同一份 `cargo-test` 阶段证据（计数由采集脚本汇总全部 `test result` 行）。
- **验证方式**：`verify-ci-gate.ps1 -Mode Contract` 与 `test-ci-gate.ps1` 静态断言仍全部满足（阶段名、`-ExitCode`、采集调用形态不变）；断开示例测试后本地门禁与 CI 均可复现失败。

### `L-048` Anode Session 4 宿主机/座席双环境边界与 `rtk bypass` 结构化输出保护

- **场景与根因**（`Seen 1× (2026-12-07, #360/PR #380)`）：① 座席内 PowerShell 来自 Windows Store 的 MSIX 包，其执行别名只在交互式桌面会话内解析，在 Anode Session 4 的后台会话里调用 `pwsh.exe` 直接 `Access Denied`（exit 1），并非脚本错误；② 经 `rtk` 包装的 `paseo-ctl.ps1`、`paseo-dispatch.ps1`、`gh` 等命令会走精简/浓缩输出，`--json` 结果被折叠后丢失 `agentId`、`request_id`、`user_message.text` 等关键字段，据此判断代理状态会得出相反的结论（与 `L-028` 的「`logs`/`inspect` 静默空且 exit 0」同族但根因不同：这次是输出被压缩而非命令空返回）。
- **预防动作**：① 职责二分——`cargo build`/`cargo test`/`clippy`、`check-all.ps1`、`mise-doctor.ps1`、`verify-gui-hygiene.ps1` 等 PowerShell 门禁**只在宿主机**运行；Anode Session 4 内只运行原生 `.exe`/`.cmd` 与 Python 取证脚本（`PrintWindow`、`SetWindowPos`、`UIA` 快照、帧探针采样）。不要试图给座席装 PowerShell 或用 `cmd.exe` 转发 `pwsh`。② 凡需要读取结构化字段的命令一律前置 `rtk bypass` 直取原文，并在 `--json` 后按需用 `--jq` 收敛字段，而不是靠目测浓缩摘要。
- **验证方式**：Wave F3 全程 `cargo build --release --locked --jobs 2 -p soxu-desktop -p soxu-daemon` 经 `scripts/cargo-slot.ps1` 在宿主机完成（1 分 42 秒），座席侧只执行 `anode exec` → `cmd.exe` 启动预览与 Python 取图；`paseo-ctl.ps1 ls --json`、`gh pr view --json` 加 `rtk bypass` 后字段完整，代理 ID 与任务书全文核验一致。**状态**：活跃（`L2 · Seen 1×`）。

### `L-049` 实机矩阵截图必须做全量散列查重与 UIA 节点归零自证

- **场景与根因**（`Seen 1× (2026-12-07, #360/PR #380)`）：`scripts/verify-evidence.ps1` 的职责是「文件存在 + sidecar 完整性 + 清单 SHA-256 对账」，它对 64 张截图全部通过并不蕴含「每张图拍到了预期的交互结果」。Wave F3 中命令面板存在过滤词时首次 `Esc` 只清空过滤词、面板仍在，此时取图会得到与打开态**逐字节相同**的 PNG；同理权限胶囊 6 次点击保持单档时，`c-permission-1..6` 六张图与 `a-rich-dark-1280x720` 字节完全一致。若只跑 SHA 对账，这类「未生效交互」会被当成已核对证据。
- **预防动作**：① 交稿前对全量截图按 SHA-256 分组查重，同字节帧必须单独成表并逐组写出原因（能力降级、交互未生效、确定性复现），不得混入独立视觉证据计数；② 对每个「应当发生变化」的交互，同时核验 UIA 节点归零/新增断言（如关闭后目标输入框节点数应为 0、按钮节点数从 N 降为 0），把「节点变化」而不是「图像看起来不同」作为判据；③ 交互断言与静态截图分开归档，静态帧只证明布局与配色，不证明交互链路；④ 脚本校验通过不得写成「交互已全部核对」。
- **验证方式**：Wave F3 交付把 `c-permission-1..6` 明确标注为「仅作逐次点击记录，不作独立视觉证据」，命令面板关闭态以「UIA 面板输入框 0 个、节点数 22→7」为判据并写进验收矩阵，`c-palette-open`/`c-palette-filter`/`c-palette-closed` 三张分别对应打开、过滤词、真关闭三态。**状态**：活跃（`L2 · Seen 1×`）。

### `L-050` 跨平台标题栏几何必须把平台 overlay inset 计入锚点算术

- **场景与根因**（`Seen 1× (2026-12-17, #384/PR #388)`）：macOS 标题栏左侧为红绿灯预留 `MACOS_TRAFFIC_LIGHTS_INSET_PX = 78`（`shell/chrome.rs`），`TitlebarLayout` 按 `window_width - inset` 计算，并在标题栏最左侧插入等宽占位 `div`；工具坞锚点却只按 `titlebar.right_cluster_left()` 计算，未加 `inset`，导致 macOS 上触发键比标题栏占位按钮左偏 78px、真实点击命中不到触发键，Windows/Linux 全绿而 macOS CI 才失败。
- **预防动作**：任何依赖标题栏/窗口控件几何的锚定浮层必须从同一平台 inset 单一来源推导；将锚点表达式抽成参数化 `inset` 的纯函数（`shell/chrome/tools.rs` `dock_anchor_right_edge(titlebar, inset)`），由 `chrome.rs` 传入标题栏实际 `inset`，并在 800/1280 宽度 × `inset=0/78` 下用不依赖 macOS 宿主的纯逻辑断言覆盖占位按钮右缘与预留区恒等式。本机 `aarch64-apple-darwin` 交叉检查因缺 `xcrun metal` 生成的 `shaders.metallib` 无法运行，macOS 实跑结论只能以远端 `Rust (macos-arm64)` CI 为准，不提前声称通过。
- **验证方式**：`shell::chrome::tools::tests::dock_anchor_includes_macos_traffic_light_inset` 通过；返工提交 `0537bac` 后远端 macOS CI 的 `tool_dock_expands_within_viewport_and_keeps_controls_visible` 与 `dock_click_shows_offline_board_and_releases_keyboard` 转绿。**状态**：活跃（`L2 · Seen 1×`）。

### `L-051` 高危审批自动取焦必须由壳层权威守卫约束，聚焦成功后才标记尝试

- **场景与根因**（`Seen 1× (2026-12-17, #385/PR #390)`）：高危审批卡默认焦点落「拒绝并指导修改」，但若由卡片自身局部状态直接调度焦点，会与命令面板、设置弹窗、左右抽屉、IME 组合、终端持焦等壳层权威上下文抢焦；审核 P1 要求合法场景外不得抢焦，且尝试标记不得先于真实聚焦。
- **预防动作**：由壳层在 `shell/runtime_frame.rs` 的 `flush_runtime_bindings` 末尾每帧计算并同步 `TimelineFocusGuard` 到 `timeline.sync_focus_guard(guard, cx)`，阻塞范围覆盖模态/设置/命令面板/inbox/引导/调度面板、左右抽屉、输入舱 IME 组合态与终端持焦；阻塞期间不调度焦点、不写 `approval_focus_attempted`，仅在 `FocusHandle::is_focused` 真正成立后标记，`is_rendered=false`/取焦失败可在补试帧与后续渲染重试，守卫解除时触发重绘补焦；显式焦点句柄须在 `track_focus` 前写入 `tab_stop/tab_index`；不新增重复权威状态。
- **验证方式**：PR `#390` R3 对 head `5c0581c` APPROVE（`P0=0/P1=0/P2=4`）；`focus_tests.rs` 覆盖设置弹窗、命令面板、IME 组合、终端持焦、左/右抽屉到达高危审批不抢焦及关闭/退出后补焦拒绝按钮的真实宿主回归。**状态**：活跃（`L2 · Seen 1×`）。

### `L-052` 浅色终端 ANSI 配色须主题令牌化并做对比度断言

- **场景与根因**（`Seen 1× (2026-12-17, #385/PR #390)`）：受控终端沿用固定深色 ANSI 色表，浅色主题下彩色输出对比度不足；初版 `term_color` 未按调色板区分深浅主题。另留下非阻断 P2：主题切换淡入淡出时 `term_color` 按 `palette.is_dark` 立即切换而 `surface_terminal` 仍在渐变，彩色文字会短暂出现浅字浅底/深字深底。
- **预防动作**：终端前/背景与 ANSI 色一律走当前主题令牌，不硬编码深色专用色；`term_color(color, palette)` 按 `palette.is_dark` 映射既有 `tokens::color::{dark,light}::ANSI_*`，Default 使用 `palette.text_code`；补令牌映射单测与对比度断言（Default ≥ 7:1、非灰阶 ANSI ≥ 4.5:1）。主题过渡时前景与背景应同源过渡，或二者直接同步切换，避免颜色与底色短暂错配。
- **验证方式**：`cargo test -p soxu-desktop`（R3 报告 lib 681 passed + 全部集成测试通过）与 clippy/fmt/设计系统/i18n/GUI 门禁通过；三平台 Rust 与 PWA CI 通过。**状态**：活跃（`L2 · Seen 1×`）。

### `L-053` GPUI 绘制期禁止提交时间线快照：draw-phase `cx.notify` 会被吞且 `.cached()` 复用旧帧

- **场景与根因**（`Seen 1× (2026-12-17, #396/#397)`）：`c490ff7` 实机中远端 RPC 消解审批后收件箱与底栏待审批计数即时更新，但时间线审计行静置 12s/49s 不出现（与消解前同哈希 `55F197DA…`/`8A113E20…`），一旦指针移动或窗口尺寸变化立即可见。根因：`WorkbenchShell::render` 调 `flush_runtime_bindings`，在 GPUI `Window::draw` 绘制期内调用 `TimelineView::apply_snapshot`；绘制期 `cx.notify()` 只把实体登记进 `dirty_views`，既不置脏窗口也不唤醒平台帧源，同时 `timeline_dirty` 被清空，时间线 `.cached()` 命中旧 prepaint 停在旧帧。
- **预防动作**：绘制期内只同步绑定（`flush_render_bindings`），把事件驱动的状态提交（`flush_timeline_if_due`，保留 120ms 合批与首屏/会话切换强制语义）放到绘制期之外：`tick` 与 `apply_daemon_update` 事件通道提交并 `cx.notify()`；需要「无输入也重绘」的状态不得依赖 render 内副作用。回归走真实 `DaemonUpdate::Events` 通道 + 虚拟时钟 `tick`（`shell/tests/remote_repaint.rs`），断言无指针/键盘/尺寸输入即渲染出审计行、`soxu_ui::redraw::renders` 递增、收敛后有限收尾帧停止且静置 6 帧计数不变。
- **验证方式**：`remote_approval_resolution_repaints_without_pointer_keyboard_or_resize` 通过（lib 687 passed + 集成测试全过；clippy/fmt/设计系统/i18n/GUI 门禁通过）；实机 `#398`/`#399` 在 `f084994` 新构建上 reject `+2.023s`/approve `+2.010s` 自动出现审计行，t5/15/18s 同哈希（`4FC257FE…`/`B0EB7E35…`）。**状态**：活跃（`L2 · Seen 1×`）。

### `L-054` 实机验收必须区分「数据已收敛」与「无输入也重绘」并保留时序 SHA

- **场景与根因**（`Seen 1× (2026-12-17, #392/#398)`）：`#392` 的 P2-1 中计数/收件箱先更新而时间线停在旧帧，静置 12s/49s 截图同哈希不能证明已重绘完整；反之修复后只抓单帧也无法证明「无需任何输入」即可收敛以及收敛后无持续空转重绘。
- **预防动作**：把「数据收敛（守护事件/快照）」与「屏幕重绘」分开取证：① 事件后全程不发送指针/键盘/窗口尺寸输入；② 在 RPC 响应后记录精确时刻并按时序抓帧（如 +2s/+5s/+15s/+18s），逐帧记 SHA-256；③ 多帧同哈希用于证明停稳，不能替代「停稳前出现新哈希」；④ 对照旧构建同场景 stale 帧（附事件 seq 与 `resolved_by`）证明修复有效；⑤ 既有交互回归帧与旧基线逐字节一致才称「不回归」。
- **验证方式**：`#398`（`f084994`，desktop `F9FEFAD2…`/daemon `24BB03B5…`）reject/approve 时序证据（`4FC257FE…`/`B0EB7E35…`）与旧 `c490ff7` stale 帧（`8A113E20…`/`55F197DA…`）对照；33 张 PNG+sidecar 经 `verify-evidence.ps1 -FailOnMissingSidecar -RequireInteractionChain` 退出 0。**状态**：活跃（`L2 · Seen 1×`）。

### `L-055` 320px 浮层内长禁用原因必须分行换行而非单行截断

- **场景与根因**（`Seen 1× (2026-12-17, #396/#397)`）：800×480 的 `+` 菜单浮层稳定宽 320px，禁用项「最近终端输出（尚未接入终端输出快照，请先复制终端内容再粘贴到输入框）」沿固定单行 `menu_row` 渲染，原因在右缘被截断为「请先复制终端内…」，禁用态可见但无法读全。
- **预防动作**：长禁用原因改用 `menu_row_with_reason`：标签与原因各自独占一行（`flex_col`、`min_w_0` + `whitespace_normal()` 自动换行），行高随内容自增，保留完整 `aria_label="标签（原因）"`；回归断言浮层宽仍为 320px、标签底 ≤ 原因顶、原因/行 bounds 不越出浮层、原因行高 > 单行、点击禁用项无选择器副作用。
- **验证方式**：`plus_menu_disabled_reasons_wrap_fully_inside_320px_surface` 通过；实机 `#398`/`#399` 在 800×480 深/浅色与 1280×720 深色下禁用原因完整可读（`18DCBE96…`、`3E68324D…`、`BB16C3CF…`、`77827D48…`），滚动后末项 `/check-all` 可点击插入。**状态**：活跃（`L2 · Seen 1×`）。

---

## 四、已自动化防呆与低频归档区

> 已被仓库脚本或自动化测试完全机器防呆且连续两个波次零复发的规则迁入本区；单次出现、处置口径已固定且长期低频的规则也在此归档，以遵守活跃表 25 条上限并保持主控日常上下文精干。

- `L-003` Pi 子代理模型路由选型以 `pi --list-models` 实测为准并优先自动路由组：已被 `AGENTS.md` 第三章第 4 条的硬规则取代（后续派发**仅用 `pi` agent** + `magpie/group/jev-adaptive`，禁止新派发 `codex`/`claude`/`antigravity`），其「默认 `magpie/auto/deepseek-v4.1-flash-1017`」的结论已过时，历史文字与归档说明保留在第三节。
- `L-023` GitHub `pull_request` 触发丢失时的 dispatch 兜底：`Seen 1×` 且低频，处置口径已固定为「确认 head SHA 零 run → 等队列周期 → workflow dispatch 同树复验」，为给 `L-031` 腾出活跃位而归档，详情保留在第三节。
- `L-021` GitHub Actions 并发块 `queue: max` 与动态取消不可共存：已由 `scripts/verify-ci-gate.ps1` 的静态契约与负向回归机器防呆，详情保留在第三节。
- `L-022` 工具链版本只从 `mise.toml` 读一次并实测比对：已由 `scripts/read-mise-versions.ps1`、`test-read-mise-versions.ps1` 与 `test-ci-gate.ps1` 机器防呆，详情保留在第三节。
- `L-011` `.ps1` UTF-8 防乱码：已由 `scripts/check-all.ps1` 与 `scripts/verify-commits-and-privacy.ps1` 在脚本开头内置 `Console/OutputEncoding = UTF8` 与 `git -c i18n.logOutputEncoding=utf-8 -c core.quotepath=false` 机器防呆，新增门禁脚本沿用同一模板，连续两波无复发，详情保留在第三节。
- `L-012` Pi 项目级隔离 `context-mode` 与 worktree 祖先信任兜底：已由仓库内 `.pi/settings.json`（`autoload: false` + 禁 `context-mode`）、`.gitignore` 的 `/.pi/npm/` 与 `scripts/setup-worktree.ps1` 的 `mise trust` 流程固化，属配置防呆而非人工记忆，连续两波无复发，详情保留在第三节。
- `L-017` 夹具环境隔离（受控版本桩 + PATH 限定 + MSYS 规范化）：已由 `scripts/test-ci-gate.ps1` 的桩机制与「无桩不得出现桩值」负例机器防呆；该条此前只在活跃表登记、第三节无明细，为给 `L-032` 腾出活跃位而按「已自动化防呆」归档。摘要与迁移理由保留在此，不删除历史证据。
- `L-005` AOCI 审查署名：`L2 · Seen 2×`，处置口径已由 `scripts/verify-commits-and-privacy.ps1` 的署名与隐私门禁固化，属低频人工记忆，为给 `L-033` 腾出活跃位而归档，规则正文保留在第三节。
- `L-008` 系统盘与缓存治理：`L3 · Seen 1×`，已升级为 `PROGRESS.md` §6 的固定回收纪律（工作树归档时连同 `target/`、共享 `.cargo-target` 一并删除，执行前确认无 `cargo`/`rustc`/`soxu-*` 进程），不再依赖浮动提醒，为给 `L-034` 腾出活跃位而归档。
- `L-015` 管道退出码：`L3 · Seen 1×`，现已由各验证脚本的 `set -euo pipefail` / `$LASTEXITCODE` 检查与 CI 结构固定，为给 `L-035` 腾出活跃位而归档，正文保留在第三节。
- `L-019` 平台能力夹具：`L2 · Seen 1×`，属一次性平台差异结论，已由 `#311`/`#316` 的跨平台 CI 矩阵覆盖，为给 `L-036` 腾出活跃位而归档，正文保留在第三节。
- `L-009` `.ps1` 测试退出码：`L2 · Seen 1×`，现已由各脚本末尾显式 `exit $LASTEXITCODE` / `exit 0` 与 CI 结构固定，为给 `L-037` 腾出活跃位归档，正文保留在第三节。
- `L-010` PR 关联与防竞态合入：`L3 · Seen 1×`，已固化进 `CODE_STANDARDS.md` §三.2 与合入命令模板（`--match-head-commit <reviewed_sha>`），为给 `L-037` 腾出活跃位归档，正文保留在第三节。
- `L-001` 并行隔离禁止 `mise run`，必须进程内注入环境并使用检出内 `CARGO_TARGET_DIR`：`L3 · Seen 3×`，已由 `mise.toml` 检出内 `target/`、`AGENTS.md` 第三章第 4 条与 `scripts/paseo-run-pi.ps1` 固化且连续多波零复发，为给 `L-039` 腾出活跃位归档，正文保留在第三节。
- `L-007` 子代理遇冻结缺陷或两轮未果须即时上报：`L3 · Seen 3×`，已固化进 `AGENTS.md` 第三章第 4 条、`.agents/skills/paseo-orchestrator/SKILL.md` 与任务书 Fail-Fast 模板，Wave 1 已验证有效闭环，为给 `L-040` 腾出活跃位归档，正文保留在第三节。
- `L-016` 测试内子进程等待与 trace2 观测：`L2 · Seen 1×`，口诀与五态等待模式已固定且多波零复发，为给 `L-041` 腾出活跃位归档，详情保留在第三节。
- `L-018` 测试夹具根与路径校验（Unix 规范化 vs Windows 原始路径）：`L2 · Seen 1×`，处置口径已固定且多波零复发，为给 `L-042` 腾出活跃位归档，详情保留在第三节。
- `L-020` 同因扩围由主控裁决并入同一 PR：`L2 · Seen 1×`，扩白名单与停机上报流程已纳入 `AGENTS.md` 与 `SKILL.md` 常规协议，为给 `L-043` 腾出活跃位归档，详情保留在第三节。
- `L-028` 本地门禁被外层超时终止时先查作用域计划：`L2 · Seen 1×`，`detect-check-scope` 与退出码判据已稳定多波且仅留存低频参考，为给 `L-044` 腾出活跃位归档，详情保留在第三节。
- `L-029` 预览伺服旧产物（`4176`/`4177` `dist-preview/` vs `dist/`）：`L3 · Seen 3× (2026-11-30)`，属历史 Web/PWA 预览双产物伺服口径，当前交付重心已稳态收敛至 GPUI 程序版 `r4` 且连续多波零复发，为给 `L-045` 腾出活跃位归档，详情保留在第三节。
- `L-026` Windows 进程身份与父链：`L3 · Seen 1×`，已由 `crates/soxu-core` `process_job.rs` 纯逻辑回归与 `AGENTS.md` 第一章安全红线（未核实身份绝不终止进程）机器防呆，连续多波零复发，为给 `L-046` 腾出活跃位归档，规则正文保留在第三节。
- `L-027` ConPTY 读泵与取消证据：`L3 · Seen 2×`，`PTY_PUMP_JOIN_GRACE` 与读终态判据已由 `pty/backend.rs` 回归用例与 `L-034` 归因流程固化，`#245` 长期挂起期间不再依赖派发前记忆，为给 `L-047` 腾出活跃位归档，规则正文保留在第三节。
- `L-036` GUI 证据必须脚本化核对：`L2 · Seen 1×`，`scripts/verify-evidence.ps1` 已把「截图落盘 + sidecar + SHA 表生成」完全机器化（`-SelfTest` 覆盖三条退出码路径），作者不再手写 SHA，连续多波零复发，为给 `L-048` 腾出活跃位归档，规则正文保留在第三节。**注意边界**：脚本化只保证「文件与散列一致」，不替代交互内容断言——该补充由新条目 `L-049` 承接，两条不冲突。
- `L-047` `cargo test` 默认目标集不含 `examples/*.rs`：`L2 · Seen 1×`，已由 `scripts/check-all.ps1`（`[6/7]` workspace 分支与命中 `soxu-ui` 的增量分支追加 `cargo test -p soxu-ui --examples --locked`）与 `.github/workflows/ci.yml` 双端机器防呆，示例测试不再是本地与远端双重盲区，为给 `L-049` 腾出活跃位归档，规则正文保留在第三节。
- `L-032` 子代理派发边界：`L2 · Seen 1×`，已由 2026-12-17 合入的 `AGENTS.md` 第三章第 4 条与 `.agents/skills/paseo-orchestrator/SKILL.md` 升格为硬条款（子代理禁止创建、派发或续派下一层 Paseo 代理，需要新代理立即 `[BLOCKED / NEED-DECISION]` 上报），为给 `L-050` 腾出活跃位归档，正文保留在第三节。
- `L-042` 桌面端副握手双轨水位线与跨水位/跨广播待结算保护：`L2 · Seen 1×`，实现细节已由 `daemon/worker.rs`、`ui/session_runtime.rs` 及跨水位/跨广播/两种打断顺序回归用例固化并稳定多波，为给 `L-051` 腾出活跃位归档，详情保留在第三节。
- `L-044` Pi 缓存门禁隔离、孤立进程锁回收与 `clean-targets` 保护：`L2 · Seen 1×`，Pi 派发已随 `#386` 退役（统一改用 Claude 派发），`.pi/agent/.agentrouter-*` 忽略已入库，`scripts/clean-targets.ps1` 的 30 秒判据与 `preview-evidence` 保护由 `scripts/tests/test-clean-targets.ps1` 回归固定，为给 `L-052` 腾出活跃位归档，详情保留在第三节。
- `L-035` 能力断言与「缺口」定性：`L2 · Seen 2×`，已固化入 `docs/ops/REVIEW-TEMPLATE.md` §3 声明核对（否定性/能力性断言必须给依赖源码 `file:line`，「本轮未实现」与「原语缺失」分写），连续多波审核遵循；该条此前只在活跃表登记、第三节无明细，为给 `L-053` 腾出活跃位按「口径已固化且低频」归档，摘要与迁移理由保留在此。
- `L-040` Paseo 快照缓存与派发档位：`L2 · Seen 2×`，派发统一配置已固化进 `ADR-017`、`scripts/paseo-run-claude.ps1` 与 `scripts/paseo-launch-wave.ps1`（强制 `claude` + `auto/deepseek-v4.1-flash-1214[1m]` + `thinking=high`，拒绝降档），旧 `coding-high` 口径已过时，快照缓存清理属低频运维操作，为给 `L-054` 腾出活跃位归档，正文保留在第三节。
- `L-046` Paseo `send` 长文本投递：`L2 · Seen 1×`，已由 `scripts/paseo-dispatch.ps1`（`--prompt-file` UTF-8 文件 + SHA-256 核验）与 `scripts/test-paseo-orchestration.ps1` 回归机器化，投递后回核代理日志协议覆盖，连续多波零复发，为给 `L-055` 腾出活跃位归档，正文保留在第三节。
- 当前活跃表为 `L-002`、`L-004`、`L-006`、`L-013`、`L-014`、`L-024`、`L-025`、`L-030`、`L-031`、`L-033`、`L-034`、`L-037`、`L-038`、`L-039`、`L-041`、`L-043`、`L-045`、`L-048` ~ `L-055`（共 25 条，仍在上限；再加新条目前须先归档一条）
