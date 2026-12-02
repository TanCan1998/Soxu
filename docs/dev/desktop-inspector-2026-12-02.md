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

## 11. 未覆盖边界

1. **列表未做虚拟滚动**：Diff 清单 / Files 树 / 脚本列表均一次性渲染，靠服务端与本地上限兜底；
2. **`Split` 双栏只切换形态与标签**：并排渲染尚未实现（形态与宽度收敛已生效）；
3. **检查点基准候选未接会话检查点列表**：`DiffBase::Checkpoint` 只用链接给出的 ID；
4. **时间线无文件链接入口**：`ToolTarget` 只携带 summary/preview，`timeline::TimelineEvent` 无文件变体；
   `RevealDiff { path }` 已就绪，待协议补文件链接后直接复用；
5. **滚动位置跨页签保留：已实现，实机证据缺失**：每个容器都由壳层持有持久
   `ScrollHandle` 并 `track_scroll`（`gpui-pre 0.3.14/src/elements/div.rs:1596 track_scroll`、
   `:4362 offset`、`:4498 set_offset`），句柄跨帧复用，因此切页签后偏移自然保留；
   但本轮未能产出「切走再切回位置不变」的实机截图（长补丁上滚动时 `seat_scroll`
   报 `screen did not change`），故该项记为「实现完成、证据待补」；
6. **终端 `exit` 退出态无实机截图**：回显与 `dir` 执行已实机验证（#323 已修），退出事件与状态由 `scripts_pty` 集成测试覆盖；
7. **元素级动效未采用（范围决策，非原语缺失）**：`gpui-pre 0.3.14` **提供**元素级动画 API ——
   `elements/animation.rs:15 pub struct Animation`、`:82 pub trait AnimationExt`
   （`:84 with_animation` / `:102 with_animations`），`Animation::new(Duration)`
   支持 `:60 with_easing`、`:69 with_max_fps`、`:50 repeat_synced`，`ease_out_quint` 在 `:510`；
   `app.rs:1411 reduce_motion()` 在减弱动效时直接渲染终态、不排帧。
   本轮未接入 180–220ms 转场是**范围决策**（动效归 #309），不是缺少原语；
8. **行级 focus-visible 未做**：逐行 `FocusHandle` 未建立，当前是面板级焦点环；
9. **尺寸同步为软失败**：`ResizePty` 失败只提示并回滚去抖，不改变会话状态；
   若持续失败，终端仍可用但换行宽度可能与视觉不一致。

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

### 12.4 终端输出链：#323 已修复（976e854）后的复测与残留问题

客户端侧已逐项排除：`PtyActivity` 事件确实到达（临时计数日志留下 `event-output` 记录，取证后已删除）、
键盘焦点与右栏键位路由正常（方向键可切页签、单键 press 每次产生一条写请求）、
渲染读的是同一份缓冲（无第二份 `TerminalState`）、`pty_id` 绑定先于后续事件、`seq=0` 不去重误判。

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

每个会话（`pty_00000001..06`）都只有**一条 4 字节、`sequence=0`、`end_of_stream=false`** 分片，
写入被接受却无任何后续输出或回显。

**根因精确定位（本轮真实 WS 帧补充）**：那 4 字节是 `ESC[6n`（DSR 光标位置查询）。帧日志
（`%TEMP%\soxu-308\ws-frames.jsonl`）中的原始事件：

```text
{"dir": "event", "seq": 34, "event": "pty_activity",
 "detail": "{\"kind\": \"output\", \"data\": {\"pty_id\": \"pty_00000001\", \"sequence\": 0,
             \"data\": \"\\u001b[6n\", \"end_of_stream\": false}}"}
```

PowerShell 启动时发 `ESC[6n` 询问光标位置，终端侧必须回 `ESC[<row>;<col>R`；daemon 不回应 DSR，
shell 于是阻塞等待，既不打印提示符也不处理后续输入——这解释了「写入 accepted 却无回显」。
根因在 `crates/soxu-daemon/src/pty/**`（终端仿真能力缺口），属冻结区，已停手上报并单开 Issue #323。

**#323 复测（合并 `976e854` 后，隔离 daemon 18698 + 同一 seed）**：

- 首屏即可见 `Windows PowerShell 5.1` 版权行与提示符；键入字符被 shell 回显；
  `Ctrl+C` 产生 `^C` 并回到新提示符（SIGINT 生效）——**回显已验证**；
- 依次按 `d`/`i`/`r` 再回车，可正确执行 `dir` 并输出目录列表
  （`terminal-typed-dir-1280x720.png` / `terminal-dir-output-1280x720.png`）。

**发现并修复的客户端缺陷：VT 行模型缺失导致「输入累积重复」**

修复前逐键重绘时屏幕显示 `d` → `ddi` → `ddidir`。根因在 `terminal::parse_spans`：
只保留 SGR、把 `\r` 与其余 CSI 全部丢弃，PSReadLine 的「回光标 + 擦到行尾 + 重写整行」
因此退化为**纯追加**。修复为最小 VT 行模型（`parse_document`）：

| 支持 | 说明 |
| --- | --- |
| 行模型 | 每行按列存放单元，写入在光标处**覆写**并推进（不再无条件追加） |
| 控制符 | `\r` 回列首、`\n` 换行、`\b`/DEL 回退一列 |
| 擦除 | `ESC[K`（到行尾）、`ESC[1K`（行首到光标）、`ESC[2K`（整行） |
| 定位 | `ESC[<n>G` 定列、`ESC[<n>;<m>H`/`f` 定行列、`ESC[<n>d` 定行（均夹紧） |
| 移动 | `ESC[<n>A`/`B`/`C`/`D` 上/下/右/左 |
| 样式 | SGR 颜色/加粗（30–37、90–97、1、22、0、39） |

**仍未支持**（如实声明）：清屏 `ESC[J` 只消费不清屏、滚动区 `ESC[r`、制表位、
全屏程序（`vim`/`top`）的绝对重绘、背景色与下划线；私有序列（`?25l`/`?9001h` 等）只消费，
不会吞掉同批普通文本。

单测（纯函数，不依赖 GUI）：`type_does_not_duplicate_on_repaint`、
`carriage_return_overwrites_line`、`backspace_moves_cursor`、`erase_to_end_of_line`、
`cursor_goto_clamps`。

**终端证据口径**：打开（banner + 提示符）/ 回显 / `dir` 执行与输出 / `Ctrl+C` / 关闭 = **已验证**；
`exit` 退出态未单独截图，退出与状态由 `scripts_pty` 的
`pty_open_write_output_and_exit_close_the_loop` 覆盖，记为「单测覆盖、无实机截图」。

### 12.5 尺寸、详情与滚动（本轮补齐）

- **`ResizePty`**：终端渲染区通过 `on_prepaint` 测量像素，`terminal::size_for_area` 按
  代码字号换算「列 × 行」（372px 宽抽屉 ≈ 47–49 列，不再按 80×24 换行）；
  `begin_resize` 对同一尺寸去抖（±1 列/行死区）且只接受连续两帧一致的尺寸；
  请求发出后登记 `request_id`，回填时比对、不一致丢弃。**失败是软失败**：保持 `Running`
  与可输入，清掉 `last_sent_size` 便于重试，只留一条轻微提示。
  **可复算的实机帧只有两组**：`open_pty` 的 `120×40` 与 `resize_pty` 的 `49×30`
  （均在 `%TEMP%\soxu-308\ws-frames.jsonl`）；桌面端 `on_prepaint` 推导值由单测
  `size_for_area_derives_columns_from_width` 锁定（390px ≈ 47 列），不另行宣称实机尺寸。

### 12.6 实机证据（隔离 daemon `127.0.0.1:18698` + seed 环境）

四视口全景各 1 张，关键交互若干（完整 64 位 SHA-256）：

| 视口 | 场景 | 截图（`%TEMP%\soxu-308\shots\`） | SHA-256 |
| --- | --- | --- | --- |
| 1280×720 | 全景（Diff 真实清单） | `pano-1280x720.png` | `3AA72C841F9CB34DC8837CA1B592D738DCFA96AB5EFB487CEA47CEA6D06A3D86` |
| 1280×720 | Diff 二进制 skip_reason | `diff-binary-1280x720.png` | `3C32A2C28916D17673AE3F4827B736DDCD8AE091B34584CBA99CAFC56FD07016` |
| 1280×720 | Diff 单文件真实补丁 | `diff-text-1280x720.png` | `9D3CF219B721517C32786C13442BFA6226428E345C6B307630CA211D8D224CA5` |
| 1280×720 | Files 真实清单 | `files-tree-1280x720.png` | `3EC1C19A38CBADD3C7AC14704CED9E452EED1484453EF16C00FA42914C34270B` |
| 1280×720 | Files 展开 src/ | `files-expanded-1280x720.png` | `D74CA4F3AC5B0C341C806288FFB1C9E637254CBE26E0A15229A0AF5D92610FBB` |
| 1280×720 | Files 点文件 → 切 Diff 选中 | `files-jump-diff-1280x720.png` | `131F323A5717E358463D9538D0DF14DF82DC89D04A352011E76B4CEDCAFE8781` |
| 1280×720 | Scripts 真实清单（2 条，含高风险） | `scripts-list-1280x720.png` | `F364BE4D90EE125F6A79D3DCD53EA44621A15A3F8AF96183EBD2BA3EDBCFB6E9` |
| 1280×720 | 脚本真实运行成功（退出码 0、耗时 82 ms） | `scripts-run-success-1280x720.png` | `2A06E3B21D4350B49482055F082F33F5304687DE8810EE69790908D433B8D4F4` |
| 1280×720 | 脚本详情（只读面板） | `scripts-detail-1280x720.png` | `6273460242B46E926DBE9DF87D88D125C1007965B3EF45F1D75414F82E5E0539` |
| 1280×720 | **脚本详情成功回填（运行后：Exited / 退出码 0 / 87 ms）** | `scripts-detail-filled-1280x720.png` | `B13B956417207C098BCA97BAC00F7698EA01EBEC623E256644EFA5137E834FE0` |
| 1280×720 | 无脚本空态 | `scripts-empty-1280x720.png` | `72C5E6DA5ABBB49CBEA0D9319DDCFD918F304AC73C3CF3EEA7E6648273186598` |
| 1280×720 | 失败态（守护进程离线 + 重试入口） | `diff-failed-offline-1280x720.png` | `2B63757E4DA03124109CC0164CB0450F640CC8F79DD35F67B4425298AB62665A` |
| 1280×720 | 重启客户端后恢复 | `diff-recovered-1280x720.png` | `0E25EE46E92916497FBC128CD6809C254B93214E62BEFF6CBE79525AF19FF2B7` |
| 1280×720 | Terminal 打开与状态（#323 修复前采集，保留作对照） | `terminal-realpty-1280x720.png` | `31B9439BA7AB0AFB3E59032173092EBCB17FFB34071EDEEF9E47E57AED691357` |
| 1120×720 | 全景（Scripts 适配） | `pano-1120x720.png` | `15E181EF06FEF9C130A1134959773791751B49570F76CAE38B3EA299B6A1C7DA` |
| 1120×720 | 脚本详情（该视口交互） | `scripts-detail-1120x720.png` | `5191E4D0BB78E4B4D740D9C370D5BF67CA722A1B03FF30CC6541C9EF0BBB1B1A` |
| 800×600 | 全景（右栏折叠为抽屉） | `pano-800x600.png` | `59F4DBD6CC8BE7EC906DDA25194E60D2486C3D91F854B3300DE289D60AA078ED` |
| 800×600 | 抽屉打开（Ctrl+J） | `drawer-open-800x600.png` | `33D2B32AF14246FFF6BEABC1BFF882A79FBF834C3DCB477A839E4934B3BC8348` |
| 800×480 | 全景 | `pano-800x480.png` | `690D3563F8B85F253AF452872D3976CE0258C01F9D0FBC7ED632305400AAA3EA` |
| 800×480 | 抽屉打开（中栏 ≥380px） | `drawer-open-800x480.png` | `3384CB690CE77E0FD003E9ACC810BB38F6AD21B75A3E14408E27C4B24ACF2577` |
| 800×480 | Esc 关闭 + 还焦标题栏开关 | `drawer-closed-esc-800x480.png` | `A0C16A30DC593B5FCA08B19A406937918D84709F556618590433DE55BE848D7F` |
| 1280×720 | 终端提示符（#325 后） | `terminal-prompt-1280x720.png` | `D58B69171FCA9B8E0B88935D3186E1542DE9FE8CC6BCD3F03DF80EE78EB4FF0B` |
| 1280×720 | 回显（#325 后） | `terminal-echo-after-325-1280x720.png` | `20531A6FA186C3035D7B48C4C38D06CB9D62281495CB6ADCACA9013BCE4E0E7D` |
| 1280×720 | **`dir` 只出现一次（VT 行模型修复后）** | `terminal-typed-dir-1280x720.png` | `2EF1662B7327B608B855B54BBC2FAB32F3535F78675963BDDE7174EDA2AF1AE5` |
| 1280×720 | `dir` 真实输出 | `terminal-dir-output-1280x720.png` | `162EDEE0C98EA04A613C88B2963856131D47E19FDCA2246D747460457DA28D37` |
| 1280×720 | 修复前对照：输入累积重复 | `terminal-input-duplication-1280x720.png` | `24CFED38476DFAFD53266A271D96110F00907740B3A2E8EB0B083A384C2D2CEA` |

**未取证（如实标注）**：
- 「终端键入 `echo` 有回显」与「终端退出后状态」——由 #323 的 daemon 输出/输入链路阻塞；
- 高风险启动的**二次确认条**：确认逻辑由单测 `high_risk_start_requires_confirmation_first`
  与 `confirm_copy` 覆盖，实机点击未命中该小徽标（行级点击已改为打开详情），故不作「已验证」声明。

### 12.7 运行环境与收尾计数

- seed 环境：`%TEMP%\soxu-308\repo`（含 `paseo.json` 两条脚本：`git status --short` 低风险、
  `git clean -fd` 高风险仅用于验证确认）+ `%TEMP%\soxu-308\data`（1 project / 1 workspace）；
  校验 `soxu --addr 127.0.0.1:18698 status` → `项目: 1 | 工作区: 1 | 活跃会话: 1`；
- **7698 监听数**：取证前 **0**、取证后 **0**（仅自起 18698，取证结束已停止）；
- 退出计数（实测）：
  - **自起 daemon**：`Start-Process -PassThru` 启动后强制终止，`$proc.ExitCode = -1`，
    停止后 `Get-Process soxu-daemon` = **0**（`exit_code=-1（强制终止）residual=0`）；
  - **桌面 App**：Anode `seat_run` 返回 pid（`run-desktop.cmd` 用 `start` 拉起），
    跨会话无法读取其退出码，记录 **`exit_code=n/a`**；停止后 `Get-Process soxu-desktop` = **0**
    （`residual=0`）；
  - 桌面租约随会话释放；
- 构建锁：所有 `cargo` 调用都在 `%TEMP%\soxu-build.lock` 互斥锁内执行（`-p soxu-desktop`），
  避免与并行 PR #325 的门禁互相踩踏。
