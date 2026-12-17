# Soxu #392 G1-A+B 合并后 Anode 隔离实机复验（2026-12-17）

> 范围：`#392`（父项 `#305`，关联 `#384`/`#385`）。在独立 Anode 后台座席内，对 G1-A（PR `#388` / `7e70992`）与 G1-B（PR `#390` / `28b7884`）合并后的桌面程序做隔离实机复验；`#394`（`c490ff7`）修复了本轮阻塞上报的输入舱菜单浮层缺陷后恢复复验。  
> 证据根：`target/preview-evidence/g1-qa-20261217/`（本地忽略目录，已同步复制到主检出 `target/preview-evidence/g1-qa-20261217/`）。

## 1. 环境、基线与构建

| 角色 | 源码提交 | 可执行文件 | SHA-256 |
| --- | --- | --- | --- |
| 「前」r5 基线（只读复制） | `359e0c35da5cf7209db2835058ab86c0bfa8ae3a` | `soxu-desktop-preview.exe`（`package-20261207-r5`） | `8FC34B03A49DA270FCC9E268173C8864CCA93D95DAF35A40329DDBE7D899056F` |
| 首次合并后构建（发现 `#393`） | `5740e93c08f64c16627c012dc0adb1cf6564f918` | `soxu-desktop.exe` | `8576E9BC8926F8F31EDA27CBF0BE0D4D4CA5AC6F93020F84698CE5BA124EEBEE` |
| 最终「后」构建 | `c490ff7b9578f98ed211519ffe2cc49db62b90fe` | `soxu-desktop.exe` | `3CCD00ACE0D29B755E31F9AF7D7771CF963B51EE211CE573E6DC3AC6DBD884A0` |
| 守护进程（两轮共用，源未变） | `c490ff7`==`5740e93` 的 `soxu-daemon` | `soxu-daemon.exe` | `61D04A3F84396DD73FF8F695E953D9F991F7831CE41241F15A48EA2CBF109F63` |

- 工作树：`392-g1-anode-qa`，分支 `test/392-g1-anode-qa`，已 `git merge --ff-only origin/main` 到 `c490ff7`，构建前后 `git status` 干净。
- `scripts/mise-doctor.ps1` 实测：rustc 1.99.1、cargo 1.99.1、rustfmt 1.10.0-stable、clippy 0.1.99、Node v26.13.1、pnpm 12.21.0、Python 3.13.17；`CARGO_TARGET_DIR` 固定为当前工作树 `target`。
- 构建命令（进程内注入 `mise env --json`，经 `scripts/cargo-slot.ps1`，未使用 `mise run`）：
  - 首轮：`cargo build --release --locked --jobs 2 -p soxu-desktop -p soxu-daemon`（13m51s，从空 target 开始）。
  - `c490ff7`：`cargo build --release --locked --jobs 2 -p soxu-desktop`（5m28s，增量）。
- Anode：后台座席 session 2，`viewerVisible=false`、`viewOnly=true`，显示 `1280×720@100%`；全程未 `anode show`、未切主桌面。通过 MCP `seat_lease` 获取/释放租约；通过 `seat_run` 启动隔离应用，`seat_click`/`seat_move`/`seat_key`/`seat_type`/`seat_scroll`/`seat_drag` 做真实输入；截图用 `PrintWindow(PW_RENDERFULLCONTENT)` 后按 `ClientToScreen`/`GetClientRect` 裁剪客户区，每张 PNG 配同名 sidecar（`method / request_id / behavior / result` + 视口/主题/PID/commit/输入序列）。UIA 树由 `anode inspect <windowId> --json` 落盘到 `logs/`。
- 隔离：所有桌面与守护进程实例均使用 `%TEMP%` 下独立 `LOCALAPPDATA`/`APPDATA`/`HOME`/`SOXU_PREVIEW_APPDATA`（夹具模式）或独立守护数据目录（`--data-dir`），未触碰用户真实配置目录；未修改任何业务源码/测试/脚本/AOCI。
- 证据自检：`pwsh -NoProfile -File scripts/verify-evidence.ps1 -EvidenceDir target/preview-evidence/g1-qa-20261217 -FailOnMissingSidecar -RequireInteractionChain` 退出 0（`shots/` 68 张 PNG，全部有 sidecar 且含交互起点）。

## 2. 前序阻塞与 `#393` 修复复验（最终构建 `c490ff7`）

首轮在 `5740e93` 上执行矩阵 6（输入舱 `+` 菜单）时发现 P1：`composer/view/overlays.rs` 的 `anchored_panel`/`menu_shell` 未设置浮层背景/描边/圆角，`+` 菜单、权限菜单直接在时间线上透明叠字；800×480 下 `overlay_anchor` 只把纵坐标钳到 `8px`，菜单顶入标题栏区域被遮挡。已按任务书 `[BLOCKED / NEED-DECISION]` 停手上报 `#393`（阻塞阶段截图归档于 `blocked-5740/`）。

`#394`（`c490ff7`）合入后复验结果：`anchored_panel` 为全部输入舱浮层统一加 `surface_floating` 底色、`border_strong` 1px 描边、`RADIUS_MD_PX` 圆角、`ScrollArea` 滚动和 `place_overlay`（安全顶边 `TITLEBAR_HEIGHT_PX + 8`、底边锚在输入舱上方、宽度 `min(320, W-16)` 居中）。

| 场景 | 结果 | 证据 |
| --- | --- | --- |
| `+` 菜单 1280×720 深色 | 通过：卡片可见背景/描边/圆角/稳定宽度；8 项完整可见；禁用项灰显并显示中文原因（终端快照/图片上传）；不盖窗口控制簇 | `post-c490-plus-menu-1280x720-dark.png` |
| `+` 菜单 800×480 深色 | 通过：浮层顶边在 56px（48px 标题栏 + 8px 边距）以下；表面像素实测 x=240..560、y=56..220，底色 RGB(38,38,38) `#262626`、1px `#383838` 描边；未遮挡标题栏与窗口控制簇 | `post-c490-plus-menu-800x480-dark.png` |
| `+` 菜单 800×480 深色滚动 | 通过：指针在浮层内滚轮可滚动，末项 `/plan` `/review` `/check-all` 完整进入可视区；点击 `/check-all` 后菜单关闭并向编辑器插入 `/check-all `（随后真实弹出 `/` 补全） | `post-c490-plus-menu-scrolled-800x480-dark.png`、`post-c490-plus-checkall-inserted-800x480-dark.png` |
| `+` 菜单 800×480 浅色 | 通过：浅色表面/描边/文字对比可读，无叠字 | `post-c490-plus-menu-800x480-light.png` |
| 权限菜单 1280×720 | 通过：有表面/描边/圆角，6 档权限文案完整，当前项高亮 | `post-c490-permission-menu-1280x720-dark.png` |
| 移交菜单 1280×720 | 通过：有表面/描边/圆角，`没有检测到可用的原生代理` 原因可见 | `post-c490-handoff-menu-1280x720-dark.png` |
| `+` 菜单真实目录选择 | 通过：点击目录打开原生「选择文件夹」对话框（UIA `logs/uia-native-folder-picker.json`），输入隔离夹具目录后选择，输入舱新增 `fixtures` 文件夹芯片并提示「已加入 1 个上下文标签」 | `post-c490-plus-folder-chip-1280x720-dark.png` |
| `+` 菜单真实文件选择 | 通过：点击「源码片段」打开原生「打开」文件对话框（UIA `logs/uia-native-file-picker.json`），选择 `rich.json` 后新增文件芯片 `rich.json` | `post-c490-plus-file-chip-1280x720-dark.png` |
| `/` 补全浮层 | 通过：补全面板在输入舱上方具备同一背景/描边/圆角；下方向键选到 `/check-all` 回车后插入命令文本 | `post-c490-autocomplete-1280x720-dark.png`、`post-c490-autocomplete-checkall-1280x720-dark.png` |
| 键盘可达 | 通过：点击聚焦输入舱 `+` 后移走指针按 `Enter` 展开菜单，`Esc` 收起；滚动后鼠标点击末项生效 | `post-c490-plus-menu-tab-800x480-dark.png`、`post-c490-plus-menu-tab-enter-800x480-dark.png` |

## 3. 矩阵 A：G1-A（`#384`）关键项

| 项 | 结果与实测 | 证据（前 / 后） |
| --- | --- | --- |
| 首次引导步骤计数 | 通过：r5 基线 1280×720 第 1 步出现 `第 1 / 3 步` 旁重复 `1 / 3 3`（截图可见）；`5740e93` 与 `c490ff7` 均只显示单一 `1 / 3`，标题/说明/按钮完整，平台快捷键文案按 `Ctrl+Enter` 显示 | `pre-r5-onboarding-step1-1280x720.png`；`post-new-onboarding-step1-1280x720-dark.png`；`post-c490-onboarding-step1-1280x720-dark.png` |
| 空态唯一输入舱 | 通过：r5 空态「要做点什么？」位于中栏左上、无居中输入舱（输入舱在底部）；`c490ff7` 空态居中显示品牌几何徽标 +「要做点什么？」+ 唯一居中输入舱 + 两个辅助入口；800×480 与 1280×720 均无第二个输入舱 | `pre-r5-empty-1280x720-dark.png`、`pre-r5-empty-800x480-dark.png`；`post-c490-empty-1280x720-dark.png`、`post-c490-empty-800x480-dark.png` |
| 工具坞宽屏横展 | 通过：`c490ff7` 1280×720 悬停工具坞向左展开 5 项胶囊（`Magpie 诊断`/`定时任务`/`扫码配对`/`导入本机历史`/`提交变更`），窗口控制簇完整可见；r5 基线悬停未展开 | `pre-r5-tool-dock-1280x720-light.png`；`post-new-tool-dock-1280x720-dark.png` |
| 工具坞窄屏与键盘 | 通过：800×480 悬停展开为下拉列表面板；焦点落工具坞按钮后 `Enter` 展开、`Esc` 收起，未遮挡右侧控制簇 | `post-new-tool-dock-pill-800x480-dark.png`、`post-new-tool-dock-keyboard-enter-1280x720-dark.png`、`post-new-tool-dock-keyboard-esc-1280x720-dark.png` |
| 800×480 搜索条 | 通过：`c490ff7` 800×480 顶栏搜索触发条完整显示（含 `Ctrl+K`），未出现 r5 基线的左缘硬裁切 | `pre-r5-main-rich-800x480-dark.png`；`post-c490-main-rich-800x480-dark.png` |
| 底栏计数不重复 | 通过：`c490ff7` 在线态底栏唯一显示 `项目 0 / 工作区 0 / 会话 1 / 待审批 3`（审批夹具态）与 `待审批 0`（空态），未见重复计数 | `post-c490-approvals-initial-1280x720-dark.png`、`post-c490-empty-1280x720-dark.png` |
| 命令面板中英文别名 | 通过：`set`→「打开设置」、`theme`→「切换明暗主题」、`pair`→「手机扫码配对」、`schedule`→「打开自动化调度中心」；中文 `设置` 在 800×480 也命中「打开设置」；r5 基线 `set` 匹配数归零（面板显示「没有匹配结果」/无结果） | 前：`pre-r5-palette-set-800x480-dark.png`；后：`post-new-palette-alias-{set,theme,pair,schedule}-1280x720-dark.png`、`post-new-palette-alias-zh-settings-800x480-dark.png`、`post-c490-palette-set-800x480-dark.png` |
| 命令面板双段 Esc | 通过：有过滤词时首次 `Esc` 清空查询并保留面板，第二次 `Esc` 关闭面板，关闭后画面与打开前主画面 SHA 完全一致（`3A09922A…`） | `post-new-palette-esc1-cleared-1280x720-dark.png`、`post-new-palette-esc2-closed-1280x720-dark.png` |
| 调度中心入口与离线降级 | 通过：命令面板 `schedule` 回车与工具坞点击「定时任务」均打开同一「定时任务」面板（两图 SHA 相同 `6C0D1E58…`）；离线显示「旧端未声明调度能力，新建与提交已禁用」「守护进程未连接：恢复连接后重试，本次未产生任何改动」，仅展示模板与取消，不写调度；`Esc` 关闭后 `Ctrl+K` 可再次打开面板，不吞后续快捷键 | `post-new-schedules-offline-keyboard-1280x720-dark.png`、`post-new-schedules-offline-dock-1280x720-dark.png`、`post-new-after-schedules-ctrlk-1280x720-dark.png`；800：`post-c490-schedules-offline-keyboard-800x480-dark.png`、`post-c490-schedules-closed-palette-open-800x480-dark.png` |
| 设置弹窗期间分隔条阻断 | 通过：1280×720 打开设置后尝试把左分隔条从 x=268 拖到 340，关闭设置后 UIA 分隔条仍在 `x=263`（未位移），画面恢复为打开前主画面 SHA（`3A09922A…`）；关闭后再次真实拖动分隔条，UIA `x=263 → x=335` 并保留新宽度 | `post-new-settings-1280x720-dark.png`、`post-new-settings-closed-after-blocked-drag-1280x720-dark.png`、`post-new-splitter-dragged-1280x720-dark.png`、`logs/uia-new-splitter-dragged.json` |
| 隔离预览偏好保存/重启恢复 | 通过：`c490ff7` 在隔离 `SOXU_PREVIEW_APPDATA` 下切到浅色后，`preview/Soxu/preferences.json` 落盘 `themeMode: light`；终止进程后同数据目录重启并跳过引导，主画面直接以浅色恢复 | `post-c490-main-rich-800x480-light.png`、`post-c490-preferences-restored-light-1280x720.png` |
| 无显式隔离路径不污染宿主 | 通过：不设 `SOXU_PREVIEW_APPDATA`、`LOCALAPPDATA` 指向隔离临时目录启动静态夹具，运行后该目录只出现系统 `Microsoft\Windows\Caches`，无 `Soxu`/偏好文件写入 | 运行记录见 `logs/environment-and-cleanup.md` |

## 4. 矩阵 B：G1-B（`#385`）关键项

### 4.1 输入舱与真实文件/目录选择

- `+` 菜单能力项来自 `PLUS_MENU_ITEMS` 单一来源：源码片段、目录、Git Diff 为真实可执行项；最近终端输出、图片或本地文件为禁用项并显示中文原因；`/plan` `/review` `/check-all` 为快捷指令。`post-c490-plus-menu-1280x720-dark.png`、`post-c490-plus-menu-800x480-dark.png`、`post-c490-plus-menu-scrolled-800x480-dark.png`。
- 真实目录选择与真实文件选择见第 2 节：`post-c490-plus-folder-chip-1280x720-dark.png`、`post-c490-plus-file-chip-1280x720-dark.png`；两个原生对话框 UIA 已归档。
- 空草稿快捷键不误停：空态输入舱聚焦后依次按 `Ctrl+Enter`、`Alt+Enter`，画面保持空态、未创建会话、未出现停止/发送状态，也无崩溃 | `post-c490-empty-draft-ctrl-alt-enter-noop-800x480-dark.png`。
- 输入舱左右窄屏布局：`c490ff7` 800×480 主画面与 1280×720 主画面均无控件叠撞或横向溢出（`post-c490-main-rich-800x480-dark.png`、`post-c490-main-rich-1280x720-dark.png`）。

### 4.2 审批 / 提问卡（隔离守护 + 种子夹具）

为避开真实 CLI/外部副作用，在 `%TEMP%` 独立守护数据目录用一次性夹具脚本向 SQLite 写入 1 个 QuickChat 会话与 3 条待审批快照（高危 `qa-high-1`/`qa-high-2`，`allow_session_permitted=false`；常规 `qa-routine-1`，`allow_session_permitted=true`），以真实 `c490ff7` 桌面程序连接 `127.0.0.1:18699` 守护进程。守护启动参数与事件可用 `logs/` 记录复现。

| 项 | 实测结果 | 证据 |
| --- | --- | --- |
| 三卡渲染与状态栏 | 通过：在线连接后时间线渲染 3 张审批卡，状态栏 `会话 1 / 待审批 3`，收件箱徽标 3 | `post-c490-daemon-connected-onboarding-1280x720-dark.png`、`post-c490-approvals-initial-1280x720-dark.png` |
| 高危默认焦点 / Enter 不批准 / 本会话允许禁用 | 通过：UIA 显示焦点在第三张高危卡的「拒绝并指导修改」（`focused=True`），同卡「本会话允许同类只读/测试」为 `enabled=False`；常规卡该按钮 `enabled=True`。按 `Enter` 后仍为待审批状态（未产生审计行、未批准），仅按钮获得焦点环 | `post-c490-approvals-initial-1280x720-dark.png`、`post-c490-approval-high-risk-enter-guidance-1280x720-dark.png`、`logs/uia-c490-approvals-initial.json`、`logs/uia-c490-approval-after-enter.json` |
| 远端消解（拒绝并指导） | 通过（状态收敛）：从外部设备身份 `iphone-qa-remote` 经 `POST /api/rpc` 发 `resolve_approval`（`reject_with_guidance`），守护事件 `seq=3` 为 `approval_resolved`；桌面端待审批计数 3→2；时间线收敛为单行审计记录「需要人工授权 · shell · 已拒绝并提交指引 · iphone-qa-remote · 时间戳」。收敛时机问题见观察项 P2-1 | `post-c490-approval-remote-reject-audit-1200x700-dark.png`、`logs/uia-c490-approvals-initial.json` |
| 远端消解（允许一次） | 通过（状态收敛）：对 `qa-high-1` 远端 `approve_once`，守护 `seq=6 approval_resolved`；时间线出现「已允许一次 · iphone-qa-remote · 时间戳」审计行，待审批计数归零 | `post-c490-approval-remote-audit-after-pointer-1280x720-dark.png`、`post-c490-approval-local-allow-audit-1280x720-dark.png` |
| 本地鼠标允许路径 | 通过：真实鼠标点击常规卡「允许一次 (Enter)」，守护 `pending_approvals=0`，三张卡全部变为绿色审计行；本地操作审计 `resolved_by=soxu-desktop` | `post-c490-approval-local-allow-audit-1280x720-dark.png` |

**未在实机验证**：`PendingUserInput` 结构化提问卡的远端/本地消解（守护快照未持久化 `pending_inputs`，夹具行无真实 target；不伪造入口）；高危卡本地键盘「拒绝并指导」提交路径（本轮只验证默认焦点、Enter 不批准、远端拒绝并指导与鼠标允许；自动化用例 `timeline/view/tests.rs::approval_reject_with_guidance_uses_real_mouse_and_keyboard_path` 覆盖鼠标+键盘路径）。这些不作为已通过声明。

### 4.3 检查点、终端与 IME 边界（如实标注未验证）

- **检查点胶囊只读预览**：未在实机验证。静态夹具的 `checkpoint` 行只产生无 target 的兜底卡，种子守护快照不携带真实消息/检查点事件；没有可合法触发的只读预览入口，故不冒称实机通过。对应自动化覆盖：`timeline/view/tests.rs::checkpoint_icon_and_text_both_open_read_only_preview`、`checkpoint_pill_is_keyboard_activatable`。
- **终端持焦 Esc / Shift+Tab / 模态优先 / 深浅主题终端可读性**：未在实机验证。当前隔离夹具无工作区与 PTY 能力协商，本轮种子守护也未创建受控终端；对应自动化覆盖：`shell/panels_tests/terminal_tests.rs::terminal_escape_yields_to_modal_priority` 等终端测试。未冒充物理 PTY 实机通过。
- **中文 IME 护栏**：未在实机使用物理键盘原生中文输入法验证；本轮输入为座席键盘/文本注入与鼠标，未产生真实 IME composition；对应自动化覆盖：`composer/view/tests.rs::composition_*` 与 IME 护栏单测。未冒称物理 IME 通过。

## 5. 观察项与缺陷分级

- **已修复 P1（`#393` / `#394`）**：输入舱 `+`/权限/移交菜单透明无背景、800×480 顶入标题栏；`c490ff7` 复验通过，见第 2 节。阻塞阶段证据保留在 `blocked-5740/`。
- **P2-1（待产品确认是否升格）远端消解后时间线重绘依赖下一次输入/尺寸事件**：在 `c490ff7` 守护夹具中，外部 RPC 消解后收件箱与底栏待审批计数即时更新，但时间线审计行在静置下未自动重绘（事件后 12s 与 49s 两张截图与消解前/首帧哈希相同：`55F197DA…`、`8A113E20…`）；一旦发生指针移动或窗口尺寸变化，审计行立即出现（`48EDB94C…`、`F39FAE4B…`）。自动化虚拟时钟用例通过且数据无丢失；疑似 `tick`/重绘调度在无输入时未推进，需后续专项确认级别并决定是否另立修复单。
- **P2-2**：320px 宽 `+` 菜单中「最近终端输出」的禁用原因较长，单行右缘被截断（800×480 截图可见 `请先复制终端内…` 截断）；禁用态与原因仍可见但无法读取完整说明，建议后续允许换行或提供 tooltip。
- **P2-3（无障碍观测）**：`+` 菜单等 `deferred` 浮层打开时，`anode inspect` 的 UIA 树未列出浮层内菜单项节点（鼠标/键盘可操作；工具坞浮层节点正常暴露）；属可访问性树覆盖缺口，记录待确认。
- 其它已观察但不阻断：偏好保存成功但 800×480 下切换主题的短提示未在本轮截到（与既有 r5 Toast 观察不同，不影响偏好落盘与重启恢复）。

## 6. 关键证据清单

完整 68 张截图与 sidecar 见 `target/preview-evidence/g1-qa-20261217/shots/`，UIA 与运行日志见 `logs/`；下表列关键截图（同名 `.txt` 为 sidecar）：

| 截图 | 字节 | SHA-256 |
| --- | ---: | --- |
| `pre-r5-onboarding-step1-1280x720.png` | 65978 | `5AD97590BD359CACAA581DF95BC5C9C31B1968717C3C44F096A235964A81518C` |
| `post-c490-onboarding-step1-1280x720-dark.png` | 66223 | `D88E86D048D01D57044A871A3DF12E4732101081FE21CCF413A37AC482177C72` |
| `pre-r5-empty-1280x720-dark.png` | 46780 | `92982C3319067DD3C53DE343C636E7E4606E919985A5341FF523F8DA7B5A8E87` |
| `post-c490-empty-1280x720-dark.png` | 56476 | `1EB43AC488ED149A38A6D2BB570C66092E0FBCFA4FAAE8883EEF18FBDD8D471F` |
| `post-c490-empty-800x480-dark.png` | 27288 | `8A72115ACEBF592C18A9B9C76FC26D865ED06B48C31F8AB36DE57FCE5CB696CE` |
| `pre-r5-main-rich-800x480-dark.png` | 37254 | `F655437DDC5748E5E79DFA0DD333578577A0918E952C3F3439B7DC2C43CF2DA5` |
| `post-c490-main-rich-1280x720-dark.png` | 69433 | `3A09922A39B70F2698B30877D9D43839D8D01A6E62F4AAB1DA6285B13D58A81E` |
| `post-c490-main-rich-800x480-dark.png` | 32959 | `3CEE5716D632BD78307AE37558F39ADE291E23163FD8D57C843B52FEBB7724FC` |
| `post-c490-main-rich-800x480-light.png` | 34289 | `73334C4325F8562E154CB7AEAA6E3DC553607B1618526B09544B67E88972A425` |
| `post-c490-plus-menu-1280x720-dark.png` | 73921 | `4430D20A459486D13EAD956165A18D3C22CF576CFC66A85714E990C0112FA792` |
| `post-c490-plus-menu-800x480-dark.png` | 32463 | `8D74185715D016C150431D5869A1F5FF96E256DE852A5D9C7F8A15BD63071E09` |
| `post-c490-plus-menu-800x480-light.png` | 32935 | `DF0E8932517A2E58521553D41DEB0D182919B41A68ACFE0C7EB92904EAB8E314` |
| `post-c490-plus-menu-scrolled-800x480-dark.png` | 33331 | `1011994172A15E07D1CAB17A331D1EA1897247556AD1B46C4D882F5E4D51ECF1` |
| `post-c490-plus-checkall-inserted-800x480-dark.png` | 30799 | `CE679DB8263F97A575D533A960B981D4833291F75B5AC93A5F1CFE394EBAD433` |
| `post-c490-plus-folder-chip-1280x720-dark.png` | 69882 | `BC8D65E76E9EF6207FDFCA555AC5E05D35920C8065A958B40056C68B39AC1934` |
| `post-c490-plus-file-chip-1280x720-dark.png` | 70542 | `3F347A1364EB88CDABEA74834008059E90D35FCD9FF51F198400FB0B7CA4B4AB` |
| `post-c490-permission-menu-1280x720-dark.png` | 72714 | `00AE12D0BCF7061808757DBD5AFCC1363AFD07AE14E4C634ED43D0F088B6DA1C` |
| `post-c490-handoff-menu-1280x720-dark.png` | 73900 | `EFD5709A1E6EFC330C2BEF916A7D8BB03C9DDCC9EB26679C7E672A26D7F4484A` |
| `post-c490-autocomplete-1280x720-dark.png` | 77191 | `6B6C634C4A4C28CE68A5418F4C1C475214A8E1D34E7EEA058D17742586A83311` |
| `post-c490-preferences-restored-light-1280x720.png` | 69804 | `CC9402F92E75F401755411A16BEA4180CFAB9E77FB5BE24C9F3D7DE442BB1556` |
| `post-new-palette-alias-set-1280x720-dark.png` | 60759 | `E7D03BA2AE3FD0CDDB8BB31500AA7DCF5999112C97C8476747442EA9E92BBF4F` |
| `post-new-palette-alias-zh-settings-800x480-dark.png` | 31647 | `84C8514BF88F2DC696E4587149ACC15A60104B09DBC701D6E0F746BA5EA3ADED` |
| `post-new-schedules-offline-keyboard-1280x720-dark.png` | 68549 | `6C0D1E58776D12BBC1BC0AD8DF99684665A078671DF4160420131748153ED64A` |
| `post-new-splitter-dragged-1280x720-dark.png` | 67089 | `B8D88C9BC238A4B930328C04B1EFD162AE1C71A71E7E185711E60B8F87698415` |
| `post-c490-approvals-initial-1280x720-dark.png` | 67022 | `DA3C2203F1193B8ECDB544A0ECF1464B99060B65F2F76FBF13E24C8A454F7DC6` |
| `post-c490-approval-high-risk-enter-guidance-1280x720-dark.png` | 67150 | `B6D1ECE9AA8E509A4A4C5CE3CC002713DB60C35446E0603FA0ED25CC0DBBC170` |
| `post-c490-approval-remote-reject-audit-1200x700-dark.png` | 65130 | `F39FAE4BABCBBFE6F14FD48AE3A9A8F303252EBA9407424EF6FE3428ED314ADE` |
| `post-c490-approval-remote-audit-after-pointer-1280x720-dark.png` | 60405 | `48EDB94C7A71360C30CA5C0D60EDBFBD411987D41075401A2146948F1976526A` |
| `post-c490-approval-local-allow-audit-1280x720-dark.png` | 54328 | `E1C6771856274F6C164D7F0915943CB457C12F08CBC363510A1A403B25BBB0D6` |
| `obs-c490-approval-remote-stale-before-pointer-1280x720-dark.png` | 69344 | `55F197DAAB2D3B9743142054232BA0C3CE2BA0C5D3B19170A9709EFF01838FEA` |
| `obs-c490-approval-remote-stale-49s-1280x720-dark.png` | 67175 | `8A113E20ECF0AABB2C166B901833A2CD21932AA6F1FBD48DF12D458442856C25` |

其余 5740 与 c490 证据保存在 `shots/`，可通过 `verify-evidence.ps1` 重新计算哈希。

## 7. 未验证与边界（不冒称通过）

- 物理键盘原生中文 IME 候选窗与真实 composition 事件（本轮只验证文本注入/键盘按键路径）。
- 真实驱动 CLI 的完整回合、真实 `PendingUserInput` 提问卡远端/本地消解、检查点胶囊实机点击只读预览（无真实消息/检查点事件来源）。
- 受控 PTY 终端持焦 `Esc` 仅发送一次、`Shift+Tab` 退出焦点、模态优先与深浅主题终端可读性（未创建真实受控终端会话；自动化测试覆盖）。
- 在线 `schedules` 能力之下的新建/更新/触发/暂停调度写链路（本轮只验证离线降级与只读入口，未进行写操作）。
- 物理 90Hz+ 真屏帧率、真实读屏软件播报、macOS/Linux 真机、真实多设备手机端配对链路。

## 8. 清理与交付记录

- 复验结束已终止本轮启动的全部 `soxu-desktop.exe`/`soxu-daemon.exe` 进程；`127.0.0.1:18699` 无监听；Anode 租约已释放，座席保持 `viewerVisible=false`、`viewOnly=true`、`1280×720@100%`。
- 工作树仅新增本文件（及忽略目录 `target/preview-evidence/g1-qa-20261217/**`）；未修改业务源码、测试、脚本、`docs/ops` 或 AOCI 托管资产。
- 证据已同步复制到主检出 `F:\workplace\Paseo\work\Soxu\target\preview-evidence\g1-qa-20261217\`（忽略目录）。
- 交付分支：`test/392-g1-anode-qa`，PR base `main`，`Closes #392`、`Part of #305`；不关闭 `#305`/`#309`。
