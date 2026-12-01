# 右栏四页签数据面实现记录（Issue #308，2026-12-02）

本文记录右栏从静态渲染升级为真实数据后的**契约映射、陈旧响应策略、降级语义与验证证据**。
协议本身不属于本 Issue（`#311` 已合入），本文只说明客户端如何消费它。

## 1. 文件与职责

| 文件 | 职责 |
| --- | --- |
| `src/daemon/inspector.rs` | 视图选择 ↔ 协议请求/结果的 1:1 适配；错误 → 视图状态映射；零 I/O |
| `src/right_panel/mod.rs` | 唯一状态持有者 `RightPanelState`；Diff/Files 状态机；渲染 |
| `src/right_panel/diff.rs` | unified diff 解析 + `PatchState` / `DiffListToken` / `DiffReviewToken` |
| `src/right_panel/files.rs` | `FileTree`：按目录前缀懒加载 + 纯 UI 展开/过滤 |
| `src/right_panel/scripts.rs` | 脚本清单 + 运行态 + 高风险确认 + 温和/强制停止 |
| `src/right_panel/terminal.rs` | 单窗格 PTY 状态、本地缓冲、ANSI 基础色解析、按键序列 |
| `src/ui/state.rs` | 动作与副作用（Load*/RunScript/StopScript/WritePty 等） |
| `src/ui/requests.rs` | `PendingRequestKind` 与 `RequestContext`（携带回校验三元组） |
| `src/shell.rs` | 工作区/会话解析、在途登记、结果回填与陈旧丢弃、事件路由 |

## 2. 基准映射（不改协议）

`DiffBase` → `WorkspaceDiffBase` 为 1:1 适配：

| 右栏 | 协议 |
| --- | --- |
| `DiffBase::Uncommitted` | `WorkspaceDiffBase::Uncommitted` |
| `DiffBase::BaseRef(reference)` | `WorkspaceDiffBase::BaseRef { reference }` |
| `DiffBase::Checkpoint(id)` | `WorkspaceDiffBase::Checkpoint { checkpoint_id }` |

`BaseRef` 的引用名**原样透传**：`check-ref-format`、白名单与可达性全部由服务端裁决，
失败时直接把 `ActionableError` 的 `summary_zh` / `remediation_zh` 渲染进错误卡片，
客户端不预判、不改写，避免两边判定漂移。

## 3. 陈旧响应：三元组判定

两套在途请求各自携带代号，**任一不匹配即丢弃，不回退当前选择**：

- 列表：`DiffListToken { request_id, base }`
- 单文件：`DiffReviewToken { request_id, base, path }`

判定点：

| 场景 | 处理 |
| --- | --- |
| 旧列表响应晚到（换基准/重复刷新） | `apply_list` 返回 `false`，清单与选择保持新值 |
| 旧文件补丁晚到（换了选中文件） | `apply_review` 返回 `false`，补丁区保持新值 |
| 失败结局晚到 | `fail_list` 只在「同基准且仍为加载态」时生效；`fail_review` 同样比三元组 |
| 发送阶段即失败（无 `request_id`） | `fail_review_unbound`：只校验基准 + 路径 + 加载态 |
| 脚本清单 | `ScriptsState::list_token` 比对 `request_id`，旧清单不得清空新清单 |
| 脚本动作 | `ScriptAction { script_id }` + 运行态由事件覆盖，响应只做第一次对齐 |

## 4. 单文件补丁：`patch = null` 四类原因

`patch` 与 `skip_reason` 严格互斥；`truncated` 只由 `withholds_content()` 推导
（仅 `review_budget` / `unsupported_encoding`），界面永不从 `truncated` 反推文案。

| `skip_reason` | 用户文案 | 含义 |
| --- | --- | --- |
| `review_budget` | 补丁超出单文件预算 | 服务端持有内容但整体不返回（不给半份补丁） |
| `binary_content` | 二进制文件 | 行文本无意义 |
| `unchanged` | 该文件没有差异 | 两端一致 |
| `unsupported_encoding` | 补丁含非 UTF-8 字节 | 无法作为行文本搬运 |

`patch = null` 且 `skip_reason = null` 属服务端违约：判 `PatchState::Failed`，
**不**默认成「无变化」。

## 5. 文件清单：目录派生与惰性加载

协议刻意不提供 `has_children`（对文件恒为 false），且 `depth` 是**仓库相对**深度。
因此客户端：

1. 目录一律由路径 `/` 派生（`FileTree::derive_nodes`），不猜子节点存在性；
2. 首屏请求根清单，并把 `max_entries` 收紧到 2000（协议允许收紧，不允许放宽）；
3. **不使用 `max_depth = 父深度 + 1` 做展开**：只含子目录的目录会因此变成空目录；
4. `directory_prefix` 用于两种真实场景：展开一个「祖先清单被截断」的目录时按前缀补取、
   以及目录级刷新；补取结果写回该前缀的清单并合并进同一棵树；
5. 预算截断（`entry_budget` / `depth_budget` / `byte_budget` / `path_not_representable`）
   以顶部提示条展示「已截断」+ 服务端上限（20 000 条 / 2 MiB / 深度 32）+ 修复建议；
6. 被忽略项默认不请求；未跟踪项默认包含（设计稿要求可见）。

过滤是纯 UI 状态：命中文件的祖先目录自动展开并保留，渲染帧零 I/O。

## 6. 脚本页签（第 5 步）

- **字段全部来自协议**：`ManagedScriptEntry.risk` / `workdir` / `argument_policy` 直接渲染；
  退出码与耗时只从 `ScriptRunSnapshot` 取，运行中显示「等待服务端确认」而不是编造数值；
- **高风险逐次确认**：`ScriptRiskLevel::requires_approval()` 为真时先进入确认态
  （脚本名 + 风险等级 + 工作目录 + 实际命令），确认前**不落乐观态、不发请求**；
- **停止两档**：温和停止直接发 `force = false`；强制停止先确认，文案明确
  「立即终止整个进程树、可能丢失未落盘输出」后再发 `force = true`；
- **事件覆盖乐观态**：`ScriptLifecycleChanged` 到达即写回 `ScriptRunSnapshot`，
  并清掉该脚本的动作代号；`Started`/`Exited`/`Failed`/`Stopped` 相位与运行态一一对应；
- **四种空态**：无工作区（提示在左栏选工作区）、无脚本（说明在 `paseo.json` 的 scripts 声明）、
  离线（错误卡片 + 「重连」入口，`WorkbenchAction::ReconnectDaemon`）、权限不足
  （`PolicyDenied` / `Unauthorized` → `Denied` 态，说明需要的权限档位）。

## 7. 终端页签（第 6 步）

- **单窗格**：只做一窗格；不画分屏按钮，分屏留给后续 Issue（本节即是声明）；
- **等宽黑底 + ANSI 基础色**：`terminal::parse_spans` 保留 SGR 30–37 / 90–97 / 1，
  映射到固定前景色；背景固定深色以保证可读性，不跟随浅色主题；
- **追加不清屏重建**：输出按 `sequence` 追加到本地缓冲，重复序号丢弃、跳号插「输出缺口」标记，
  超出 256 KiB 从头部按字符边界丢弃并标记截断；
- **输入**：`Ctrl+C` → `\x03`（SIGINT），复制走 `Ctrl+Shift+C`，`Ctrl+V` 粘贴系统剪贴板
  （按协议 8 KiB 切片），`Ctrl+L` 本地清屏；方向键/Home 与 End/Delete 映射为 ANSI 序列；
- **IME**：组合期一律不发送按键（不误发）；本阶段未实现 `EntityInputHandler`，
  中文组合上屏不会逐字进入 PTY，请用粘贴送入（已知限制）；
- **会话隔离**：`TerminalState` 按会话键保存 `PtySessionView`（含缓冲），
  切走保留、切回恢复，不重开也不串台；输出事件按 `pty_id` 定位会话；
- **重连**：保留本地缓冲并插入「服务端不提供历史回放」分界线，序号从头开始，
  不凭空补历史；断线/退出/主动关闭/权限不足/截断均有可见状态与「重连」下一步。

## 8. 降级语义（能力位缺失）

桌面端无法在握手阶段预读能力位（`ClientHello` / `ServerHello` 无 features 字段），
因此以**响应**为准：`ErrorCode::Unsupported` → 可执行降级态（`Unavailable`，
非错误描边 + 原因 + 修复建议），其余错误 → `Failed`（绯红描边 + 重试）。
降级态永远不伪造条目、不补 0、不显示「暂无变更」。

## 9. 状态与空态矩阵

| 页签 | 状态 | 呈现 |
| --- | --- | --- |
| Diff | `Idle` | 尚未读取变更 + 刷新按钮 |
| Diff | `Loading` | 加载骨架（界面仍可交互） |
| Diff | `Failed` | 错误卡片 + `summary_zh` / `remediation_zh` + 重试 |
| Diff | `Unavailable` | 降级卡片 + 能力说明 + 重试 |
| Diff | `Ready` + 无文件 | 暂无变更 |
| Diff | 选中文件 `Idle/Loading/Ready/Skipped/Failed/Unavailable` | 六态各自成卡，`Ready` 才渲染行 |
| Files | 无根清单 | 尚未载入 + 重试（切页签会自动请求） |
| Files | `Loading` | 加载骨架 |
| Files | `Failed` / `Unavailable` | 错误/降级卡片 + 重试 |
| Files | `Ready` + 空 | 工作区没有可枚举文件（说明被忽略项不列出） |
| Scripts | `Idle` / `Loading` | 提示 / 骨架 |
| Scripts | `Failed` / `Unavailable` / `Denied` | 错误 / 降级 / 权限不足（各自文案） |
| Scripts | `Ready` + 空 | 无受管脚本 + 配置位置 |
| Terminal | `Idle`/`Opening` | 未连接 / 正在打开 |
| Terminal | `Running` | 可输入、可清屏/复制/粘贴/关闭 |
| Terminal | `Exited`/`Closed`/`Failed`/`Unavailable`/`Denied` | 状态说明 + 「重连」 |

## 10. 验证

- 单元测试（`cargo test -p soxu-desktop --lib`）：状态机、三元组、四类跳过原因、
  目录派生/过滤/展开、脚本风险与停止分档、ANSI 解析/缺口/截断/会话隔离、键位映射。
- stub WS 集成测试（真实协议形状，不起 GUI、不启动真实 PTY）：
  - `tests/inspector_data.rs`：清单↔补丁闭环、旧列表/旧补丁丢弃、四类 `skip_reason`、
    能力缺失降级、断线失败收口；
  - `tests/scripts_pty.rs`：脚本启动→成功（退出码/耗时来自事件）、启动→失败、
    温和/强制停止的 `force` 线缆差异、事件覆盖乐观态、权限/能力错误映射、
    PTY 打开→写入→输出→退出→关闭闭环与两会话缓冲隔离。

## 12. 测试环境与产品缺口（#308 实机取证）

### 12.1 产品缺口：daemon 没有 project / workspace 注册入口

`soxu-daemon` 里 `Store::upsert_project` / `Store::upsert_workspace` 只有定义，**没有任何生产调用点**
（既无 RPC、也无启动扫描、也无 CLI 参数）。`RpcCommand` 全部 70 个变体里没有 project/workspace
创建命令，`WorkspaceSummary` 的生产构造点也只存在于测试模块。

结论：空数据目录起的守护进程**永远没有工作区**，而右栏四个页签的全部数据都要求已存在的
`workspace_id`（`resolve_workspace_root`）。因此「右栏真实数据」目前只能在**预置环境**里验证，
这不是本 Issue 引入的问题，需要单独跟踪 Issue 补「工作区注册/发现」能力。

### 12.2 取证用 Seed 说明（非产品功能，仅 `%TEMP%`）

- 位置：`%TEMP%\soxu-308\repo`（临时 git 仓库）与 `%TEMP%\soxu-308\data`（隔离 SQLite）；
- 仓库内容：`src/lib.rs`（已跟踪改动 +4）、`src/main.rs`、`docs/guide.md`、`assets/logo.bin`
  （二进制改动，用于 `binary_content` 分支）、`src/untracked.rs`（未跟踪，用于「未纳入比较」提示）；
- SQLite 表结构照 `store.rs` 的 `CREATE TABLE`（`projects(id, updated_at, json)`、
  `workspaces(id, project_id, updated_at, json)`），JSON 形状照协议 serde 定义，关键字段：

```json
{"project_id":"seed-project-308","name":"seed-308","display_path":"~/soxu-308/repo",
 "root_path":"<TEMP>/soxu-308/repo","is_git_repo":true,"default_branch":"main",
 "aggregated_bucket":"done","workspace_count":1}

{"workspace_id":"seed-workspace-308","project_id":"seed-project-308","project_name":"seed-308",
 "display_path":"~/soxu-308/repo","branch":"main","isolation":{"kind":"local"},
 "agent_id":"claude","model_id":"sonnet","bucket":"done","summary":"seed workspace",
 "diff_stat":"+6 -0","label":null,"archived":false,"needs_recovery":false,
 "recovery_reason":null,"updated_at":"2026-12-02T00:00:00Z"}
```

- Seed 后用 daemon 自己的读路径校验：`soxu --addr 127.0.0.1:18698 status` →
  `项目: 1 | 工作区: 1`；
- 会话由真实产品 RPC `CreateSession{target:{kind:"workspace",…}}` 创建（`sess_b99c…`），
  不用伪造的 session_id；
- 之后 Diff / Files / Scripts / PTY 的数据全部由真实 daemon 经真实 WS/HTTP 产生；
  seed 脚本只留在 `%TEMP%`，未提交仓库。

### 12.3 实机发现并修复的两个真实缺陷

1. **首屏竞态后不重试**：首屏快照晚于右栏渲染时，`GetWorkspaceDiff` 因「还没有工作区会话」
   落 `Unavailable`，之后永不重试 → 右栏一直停在降级空态。修复：`ensure_inspector_data`
   在「上次降级 + 现在有工作区会话」时自动重试一次。实机复验：Diff 真实清单出现。
2. **结果分派漏 kind**：`on_request_ok` / `on_request_failed` 的白名单只有
   `WorkspaceDiff | DiffReview | WorkspaceFiles`，脚本与 PTY 的结果被当成普通请求吞掉
   （只弹 Toast，状态不更新）→ 脚本页签永久停在「正在读取」。修复：把
   `ScriptsList | ScriptRun | ScriptStop | PtyOpen | PtyWrite` 纳入同一分派。实机复验：
   脚本页签正确显示「该工作区没有受管脚本」。

### 12.4 终端输出链：根因在 daemon 侧（冻结区），已停手上报

客户端侧已逐项排除：`PtyActivity` 事件确实到达（临时计数日志留下 `event-output` 记录）、
键盘焦点与右栏键位路由正常（方向键可切页签、单键press 每次产生一条 `write-send`）、
渲染读的是同一份缓冲（无第二份 `TerminalState`）。

**最小复现（不依赖桌面端，纯 HTTP RPC + 事件查询）**：

```python
open_pty(workspace=seed-workspace-308, size=120x40)   # -> ok, state=running
write_pty(pty_id, "echo soxu-308\r")                  # -> ok, accepted_bytes=14
catch_up_events(after_seq)                            # -> 只看到一条分片
```

实测输出（`%TEMP%\soxu-308\repro_pty_output.py`）：

```text
open_pty -> pty_id=pty_00000006 state=running
events before write (pty only, last 5): [(5,'pty_00000001',0,4,False), (6,'pty_00000002',0,4,False),
                                        (7,'pty_00000003',0,4,False), (8,'pty_00000004',0,4,False),
                                        (9,'pty_00000005',0,4,False)]
write_pty ok= True accepted= 14
new pty events after write: [(10,'pty_00000006',0,4,False)]
chunks for pty_00000006: 1
total bytes: 4
```

结论：每个 PTY 会话只下发**一条 4 字节、`sequence=0`、`end_of_stream=false`** 的输出分片，
写入被服务端接受（14 字节）却没有后续输出/回显，连 shell 的启动横幅与提示符都没有。
所有会话（`pty_00000001..06`）表现一致，因此根因在 `crates/soxu-daemon/src/pty/**`
（输出读取/转发链路），属本 Issue 的**冻结区**，按派发规则停手上报，未越界修改。

当前终端只能作为「PTY 打开 + 状态 + 工具栏 + 按键路由」的部分证据；
「键入命令有回显」的验收项因此**未完成**。

### 12.5 窄屏抽屉（已修复并实机验证）

- `narrow` 判定与 `layout` 断点同源（`PanelVisibility::Drawer|Hidden`），不另建断点；
- 窄屏下 `ToggleInspector` 走 `OverlayHost` 的右抽屉，不再改并排可见性；
- 抽屉渲染在壳层：右侧覆盖 + 遮罩点击关闭，宽度取 `min(默认宽度, 视口-380)` 且不低于最小宽度，
  保证**中栏 ≥ 380px**；
- 焦点与 Esc 复用既有覆盖层单一裁决：`EscOutcome::ClosedDrawer` 现在携带 `focus`，
  `focus_effect` 产出 `RestoreFocus`；每个抽屉各自记住触发控件（不再用 LIFO 栈，
  否则左右抽屉同时开时会还错焦点）。
- 800×480 实机验证：`Ctrl+J` 打开抽屉（中栏仍 ≥380px）→ `Esc` 关闭且标题栏开关获得焦点环。
- **元素级动效**：`gpui-pre 0.3.14` 无元素级动画 API（只有 app 级 `animations_enabled`
  与 `spring.rs`），180–220ms 颜色/透明度转场无法实现；主题过渡（340ms）与
  「减弱动效直达」是唯一生效路径。
- **行级 focus-visible**：逐行 `FocusHandle` 未建，当前是面板级焦点环。
- **时间线文件链接**：`ToolTarget` 按协议只携带 summary/preview，不含路径；
  `timeline::TimelineEvent` 也没有文件链接变体，因此第 7 步的「时间线文件链接 → 右栏」
  没有入口可接。`RevealDiff { path }` 已就绪，供后续协议增加文件链接后直接复用。
- **输入舱变更摘要**：pill 只携带聚合计数（无逐文件载荷），因此联动为「打开 Diff +
  保留选择 + 给焦点」；「按文件选中」由 Files 行点击与 `RevealDiff{path}` 承担。

### 12.6 实机证据（隔离 daemon `127.0.0.1:18698`，seed 环境）

| 场景 | 视口 | 截图（`%TEMP%\soxu-308\shots\`） | SHA-256 |
| --- | --- | --- | --- |
| Diff 二进制跳过原因（真实清单 + `binary_content`） | 1280×720 | `diff-binary-1280x720.png` | `3C32A2C28916D17673AE3F4827B736DDCD8AE091B34584CBA99CAFC56FD07016` |
| Diff 单文件真实补丁（`+4 -0`，行号槽） | 1280×720 | `diff-text-1280x720.png` | `B5693D18CBD62E2293E8FA53D334D6C46A847B62C6DD10A91F2A29BAD9495F0F` |
| Files 真实清单（5 项，含未跟踪） | 1280×720 | `files-tree-1280x720.png` | `24DCB2AC932F86ED5FC1F110272FEB3B266267440E09BB6634B0E7ABED38E309` |
| Files 展开 src/（lib.rs / main.rs / untracked.rs） | 1280×720 | `files-expanded-1280x720.png` | `D74CA4F3AC5B0C341C806288FFB1C9E637254CBE26E0A15229A0AF5D92610FBB` |
| Files 点文件 → 切 Diff 并选中（步 7 联动） | 1280×720 | `files-jump-diff-1280x720.png` | `131F323A5717E358463D9538D0DF14DF82DC89D04A352011E76B4CEDCAFE8781` |
| Scripts 无脚本空态（真实 daemon 返回 `listed: []`） | 1280×720 | `scripts-empty-1280x720.png` | `5E446B2E1E6F3AFB6270A7CD67D36C1D9FA9BFD28062B29FD416868458BA9811` |
| Terminal PTY 已打开（状态「运行中」+ 工具栏）**部分证据** | 1280×720 | `terminal-realpty-1280x720.png` | `31B9439BA7AB0AFB3E59032173092EBCB17FFB34071EDEEF9E47E57AED691357` |

- 端口对照：取证前后 `Get-NetTCPConnection -LocalPort 7698` 均为 **0 条监听**；
  仅存在自起的 `18698`，取证结束已停止并回收。
- 800×480 实测：右栏按设计折叠（`PanelVisibility::Drawer`），中栏仍可用；
  因 12.4 的抽屉缺口，未产出抽屉内截图。

## 11. 未覆盖边界

- 列表未做虚拟滚动（当前一次性渲染，靠服务端 20 000 条上限兜底）；
- `Split` 双栏视图只切换形态与标签，分栏渲染留给后续步骤；
- 检查点基准（`DiffBase::Checkpoint`）的候选来源尚未接入会话检查点列表；
- 终端为单窗格，不做分屏；不实现 `EntityInputHandler`（IME 逐字上屏），
  全屏 TUI（`vim`/`top`）的光标定位序列被丢弃（只保证线性输出可读）。
