# 右栏检查器数据契约（桌面端 Diff / Files 数据面）

- **Issue**：#311（父史诗 #305；下游消费方 `#308`）
- **状态**：已实现，v1 加法扩展（`PROTOCOL_VERSION` 仍为 `1`）
- **范围**：`soxu-protocol` 契约 + `soxu-git` 只读能力 + `soxu-daemon` 三个 handler
- **不在范围**：桌面端渲染与交互（`#308`）、Diff 分页/流式 patch、文件内容读取、全文搜索、
  行级批注写回、提交/回退等写操作

---

## 1. 为什么需要这三项 RPC

调研结论（主检出 `target/research/ui-data-contract-2026-11-30.md`，46,806 B，
SHA-256 `BED53D92C65C1A03139DB6991B8800DE22DA1E36173C341FE62A8A2B0B1CEB50`）指出三个数据缺口：

| 缺口 | 事实 | 本 Issue 的处理 |
| :--- | :--- | :--- |
| **G1 无行文本** | 协议只搬运文件统计与 hunk 行范围；`soxu-git` 早已能生成单文件 unified patch，Daemon 从未请求 | `ReadDiffReview` 搬运真实 patch |
| **G2 基准不完整** | 既有 `CheckpointBaseline` 只表达「服务端已发布的固定端点」，不能表达未提交与 baseRef | 新增独立 `WorkspaceDiffBase` + `GetWorkspaceDiff`，**不改** `CheckpointBaseline` |
| **G3 无文件清单** | Daemon 对工作区文件枚举能力为零；UI 又禁止遍历文件系统 | Daemon 经 Git 索引枚举（`ls-files`），新增 `ListWorkspaceFiles` |

---

## 2. 三个命令（线缆形状）

| `RpcCommand` | 线缆 `method` | 结果 `kind` | 能力位 |
| :--- | :--- | :--- | :--- |
| `GetWorkspaceDiff(WorkspaceDiffRequest)` | `get_workspace_diff` | `workspace_diff` | `workspace_diff` |
| `ReadDiffReview(ReadDiffReviewRequest)` | `read_diff_review` | `diff_review` | `workspace_diff` |
| `ListWorkspaceFiles(WorkspaceFileTreeRequest)` | `list_workspace_files` | `workspace_file_tree` | `workspace_file_tree` |

未声明能力位时 fail-closed：`ActionableError { code: Unsupported }`，`result` 为 `null`，
`diagnostic_detail` 只暴露 `declared=[...]` 令牌列表，不泄漏任何路径。

### 2.1 `WorkspaceDiffBase`（判别联合）

```json
{"kind": "uncommitted"}
{"kind": "base_ref", "reference": "refs/remotes/origin/main"}
{"kind": "checkpoint", "checkpoint_id": "cp-01"}
```

- `uncommitted`：`HEAD` 提交 → 工作树（含已暂存内容）；unborn 仓库显式拒绝。
- `base_ref`：只接受 `HEAD`、完整 40/64 位 OID，或 `refs/heads/`、`refs/tags/`、
  `refs/remotes/` 前缀的**完整** ref；缩写、`refs/soxu/*` 私有 ref、含控制字符的串一律拒绝。
  校验在 Git 层用 `check-ref-format` + `rev-parse --verify` 完成，客户端不得自行拼规则。
- `checkpoint`：必须是该工作区 + 会话下已发布的 Checkpoint 记录（复用既有记录核验）。

三种基准都是「一端固定、一端是当前工作树」，因此 `GetWorkspaceDiff` 与 `ReadDiffReview`
共享同一基准枚举，不引入第二套端点表达。

### 2.2 `GetWorkspaceDiff` 结果

```
WorkspaceDiffResult {
  workspace_id, session_id,
  base: WorkspaceDiffBase,          // 原样回显，供客户端做响应匹配
  from: WorkspaceDiffEndpoint,      // 基准端
  to:   WorkspaceDiffEndpoint,      // 工作树端
  coverage: CheckpointCoverageSummary,
  omissions: [CheckpointOmissionRecord],
  incomplete_reason: endpoint_coverage | diff_budget | endpoint_coverage_and_diff_budget | null,
  files: [CheckpointDiffFileSummary] // 与既有 CompareCheckpoints **同形**
}
```

`WorkspaceDiffEndpoint`：

| 字段 | 基准端 | 工作树端 |
| :--- | :--- | :--- |
| `baseline` | `checkpoint{...}` 或 `null`（`HEAD`/ref 基准） | **恒为 `null`** |
| `commit_oid` / `tree_oid` | 已解析的固定身份 | **恒为 `null`**（不得伪造历史身份） |
| `coverage` | Checkpoint 的覆盖清单计数，`HEAD`/ref 基准为 `null` | **恒为 `null`**（可变端没有捕获清单） |
| `omissions` | 清单内的遗漏记录 | 空（未跟踪路径用 `untracked_paths` 计数表达） |
| `state` | `complete` / `incomplete` | **恒为 `unavailable`** |
| `untracked_paths` | 0 | 未纳入比较的未跟踪 + 被忽略路径**数量** |

设计取舍：**不复用** `CheckpointDiffCompareResult` 的端点类型。既有 `FixedDiffEndpoint`
要求 `tree_oid`、`CheckpointBaseline` 与覆盖清单齐备，把可变工作树强行塞进去必然要编造
其中至少一项（这是 `soxu-git` 明确的既有不变式："工作树端没有固定提交，不得伪造历史身份"）。
因此结果只在**文件清单、覆盖引用、遗漏原因**上复用既有形状，端点身份改用本类型，
并显式声明「工作树端无固定身份、无清单」。

`coverage.tracked_paths` 严格等于本次参与比较的路径数（与 `files` 的选择集一致），
`untracked_paths` 取工作树端未纳入比较的路径数，`omitted_paths` = 清单遗漏 + 未跟踪数；
`manifest_digest` 恒为 `null`（合成结果没有单一清单，不编造摘要）。

### 2.3 `ReadDiffReview` 结果

```
DiffReviewPayload {
  workspace_id, session_id, base,
  path, previous_path, kind,        // kind ∈ added|deleted|modified|renamed|unchanged
  binary: bool,
  patch: String|null,               // 真实 unified patch，unified=3
  patch_bytes: u64,                 // 实际返回字节数；patch 为 null 时为 0
  truncated: bool,
  skip_reason: review_budget|binary_content|unchanged|unsupported_encoding|null,
  base_commit_oid, base_tree_oid,
  head_commit_oid: null, head_tree_oid: null,   // 工作树端无固定身份
  observed_at: RFC3339
}
```

`skip_reason` 与 `truncated` 的一致性由契约固定：

| `skip_reason` | 触发条件 | `truncated` |
| :--- | :--- | :--- |
| `review_budget` | 补丁超过 **1 MiB** 硬上限（整体不返回，绝不返回半份） | `true` |
| `unsupported_encoding` | 补丁含非 UTF-8 字节，无法作为行文本安全搬运 | `true` |
| `binary_content` | Git `--numstat` 判定为二进制（`-`/`-`） | `false` |
| `unchanged` | 该路径在两端之间无差异 | `false` |
| `null` | 正常返回完整 `patch` | `false` |

即 `truncated == skip_reason 属于「服务端持有内容但未完整返回」`。
**绝不用统计、空串或占位符冒充行文本。**

未授权路径不走 `skip_reason`，而是显式错误（见 §4）：`ValidationFailed`。

### 2.4 `ListWorkspaceFiles` 请求与结果

```
WorkspaceFileTreeRequest {
  workspace_id,
  directory_prefix: String|null,   // null/"" = 根；非空必须以 "/" 结尾
  max_entries: u32|null,           // 只能收紧 20 000
  max_depth: u32|null,             // 只能收紧 32（顶层文件深度为 1）
  include_ignored: bool,           // 默认 false
  include_untracked: bool          // 默认 true
}

WorkspaceFileTreeResult {
  workspace_id,
  entries: [WorkspaceFileEntry { path, kind, tracked, ignored, depth }],
  total_tracked, total_untracked, total_ignored,  // 前缀过滤后、预算裁剪前的计数
  truncated: bool,                                // 严格等于 incomplete_reason 非空
  incomplete_reason: [entry_budget|depth_budget|byte_budget|path_not_representable],
  observed_at: RFC3339
}
```

- **只返回仓库相对路径**：不返回绝对路径、`.git/**`、`..`、反斜杠或盘符冒号；
- `kind ∈ file|symlink|submodule`：符号链接与子模块只**标记**，不跟随、不递归、不展开；
  未跟踪的符号链接因 Git 索引里还没有模式位，按 `file` 报告（不额外 stat 文件系统）；
- **不返回文件内容、不返回 size/mtime**：本命令只回答「有哪些文件」；
- 目录是客户端按 `/` 派生的结果，因此**刻意不提供** `has_children`：本协议枚举的单位是
  Git 索引中的文件，逐条 `has_children` 对文件恒为 `false`，属无信息字段。
  惰性展开由 `directory_prefix` 承担（请求 `"src/"` 只返回该前缀下的条目）。
- `include_ignored = true` 时被忽略项仍标记 `ignored: true`，UI 应置灰而非隐藏；
  **被忽略项可能包含密钥（如 `.env.local`），因此默认关闭**。
- 超预算不失败：显式登记 `incomplete_reason` 并置 `truncated = true`。

### 2.5 硬预算一览

| 维度 | 硬上限 | 命中后的行为 |
| :--- | :--- | :--- |
| 单文件补丁 | 1 MiB | `patch = null` + `skip_reason = review_budget` + `truncated = true` |
| 授权路径数 | 128 | 请求阶段 `ValidationFailed`（不是静默截断） |
| 授权路径总字节 | 8 KiB | 同上 |
| 文件清单条目 | 20 000 | `incomplete_reason = [entry_budget]`，不失败 |
| 文件清单路径总字节 | 2 MiB | `[byte_budget]`（服务端恒按硬上限执行） |
| 文件清单深度 | 32 | `[depth_budget]` 并跳过更深条目 |
| 单条文件清单路径 | 8 KiB | 跳过并登记 `[path_not_representable]` |
| 单命令时间 / 输出 | 15 s / 16 MiB | `InternalError`（已阻断，不返回半份结果） |
| 请求级时间 / 累计输出 | 45 s / 64 MiB | 同上 |

---

## 3. Git 层实现（`soxu-git`）

| 入口 | 用途 |
| :--- | :--- |
| `GitProbe::readonly_worktree_fixed_diff(root, base, paths, output)` | 新增：把原本私有的「固定提交 → 工作树」能力显式开放 |
| `GitProbe::readonly_checkpoint_diff(...)` | 既有：Checkpoint → 工作树 |
| `GitProbe::readonly_workspace_tree(root, request)` | 新增（`tree.rs`）：基于 Git 索引的有界枚举 |
| `FixedDiffEndpoint::{Head, AuthorizedBaseRef}` | 新增端点变体；两种入口各自拒绝对方的形态 |

安全防线**全部复用**，没有为文件清单另建一套：

- 仓库布局快照（`.git`、`commondir`、`objects`、`HEAD`、`index` 字节 + mtime）读取后二次核验，
  观察期间变化即 `DiffError::Changed` → 协议层 `Conflict`；
- 配置白名单 fail-closed：拒绝 `include.path` / `includeIf`、`filter.*.clean|process`、
  非 SHA-1 对象格式、`core.sparsecheckout` / `index.sparse` / `core.splitindex`、
  `core.worktree`、`diff.orderfile`、`core.alternaterefscommand`、partial-clone promisor；
- 对象库：拒绝 promisor 包，包目录项 ≤4096；
- 符号链接 / reparse：Git 元数据与待授权路径命中即 `Unsupported`（不跟随）；
- 路径归一化：拒绝 NUL、`\`、`:`、空段、`.`、`..`、`.git` 段，Windows 另拒控制字符、
  `<>"|?*`、尾随空格/点、`CON/PRN/AUX/NUL/COM1-9/LPT1-9`；
- Git 进程：清空 `GIT_*`、`GIT_CONFIG_NOSYSTEM=1`、`GIT_CONFIG_GLOBAL=NUL`、
  `GIT_OPTIONAL_LOCKS=0`、`GIT_NO_LAZY_FETCH=1`、`GIT_TERMINAL_PROMPT=0`、
  `core.hooksPath=`、`gc.auto=0`、`maintenance.auto=false`、`core.fsmonitor=false`、
  `--literal-pathspecs`、`--no-ext-diff`、`--no-textconv`、`--ignore-submodules=all`、
  `--no-replace-objects`；
- `run_git_plane` 仍是唯一 Git 执行面（私有线程 + current-thread 运行时 + 一次性通道）。

**文件清单不使用 `read_dir`/walkdir**：`ls-files` 输出的是 Git 已归一化的仓库相对路径，
天然不含绝对路径与 `.git/**`，也不会随文件系统遍历引入 TOCTOU 与 reparse 风险。

### 3.1 已知阻塞边界（必须记住）

`run_git_plane` 用 `mpsc::Receiver::recv()` **同步阻塞**调用线程，而调用链是
`handle_ws_socket` 的 `tokio::select!` → `handle_transport_rpc` → `dispatch_command`。
因此**一次最多 45 s 的 Git 只读查询会推迟该 WS 连接上的事件下发**（不阻塞其它连接）。
这就是本 Issue 坚持「单次、单文件、有界」的原因：
**不要**引入「一次请求取全仓库 patch」或长驻订阅。

---

## 4. 错误码映射

| 场景 | `ErrorCode` | 说明 |
| :--- | :--- | :--- |
| 能力位未声明 | `Unsupported` | 诊断只含 `declared=[...]` |
| 路径越界 / 非法 NFT 形态 / 空路径 / 超过 128 条 | `ValidationFailed` | 在派生 Git 之前拒绝 |
| 路径不在可比较集合（未跟踪、未授权审阅） | `ValidationFailed` | 摘要点明"可比较集合" |
| `base_ref` 形态非法（缩写、私有 ref、`HEAD~1`） | `ValidationFailed` | 由 Git 层 `check-ref-format` 判定 |
| unborn `HEAD` | `ValidationFailed` | 明确说明需先创建首次提交 |
| `base_ref` 形态合法但解析不到 | `NotFound` | 不伪造成空基准 |
| 未知 / 跨作用域 Checkpoint | `NotFound` | 不泄漏另一端是否存在 |
| 未知工作区 | `NotFound` | 先于任何 Git 工作 |
| 观察期间仓库漂移（布局/记录变化） | `Conflict` | 客户端应重新请求 |
| 预算耗尽、Git 命令失败、记录损坏 | `InternalError` / `WorkspaceDamaged` | 不返回半份结果 |
| 仓库含子模块 diff、符号链接条目、冲突索引 | `Unsupported` | 诊断带稳定原因 |

---

## 5. 陈旧响应与客户端责任

服务端为每次响应提供可核对的观测身份：

- `GetWorkspaceDiff`：`from.commit_oid` / `from.tree_oid`（`HEAD`/ref/Checkpoint 端）；
- `ReadDiffReview`：`base_commit_oid` / `base_tree_oid` / `observed_at`；
- `ListWorkspaceFiles`：`observed_at` + 条目集合本身。

工作树端不提供提交身份（它本来就不存在），因此**客户端必须按
`request_id` + (workspace, base, path) 四元组丢弃过期响应**，不能只靠 `observed_at` 排序。
本 Issue 只保证身份字段齐备，丢弃策略属 `#308`。

---

## 6. 明确不做的事

| 能力 | 理由 |
| :--- | :--- |
| Diff 订阅 / 退订与二进制帧（paseo 路线） | 需要 slot 生命周期、断线重放与限流；与 Soxu「单次 RPC + 事件游标」模型不同源，且会放大 §3.1 的同步阻塞 |
| 桌面进程内遍历工作树（padu 路线） | 远程工作区不可行，且需在客户端复制符号链接/保留名防线，与 Daemon 的 index 快照不一致 |
| 绝对路径 / 跟随符号链接 / 无预算枚举（codeg 路线） | 违反只返回仓库相对路径与有界输出红线 |
| 第二套 Diff 解析器 | 客户端继续使用既有 `right_panel/diff.rs`（`#308`） |
| Diff 分页 / 流式 patch、文件内容读取、全文搜索、行级批注写回 | 需独立 Issue 评估预算与协议形状 |

---

## 7. 参考实现映射（padu / paseo / codeg）

| 参考 | 文件 / 符号 | Soxu 采用点 | 不采用边界 |
| :--- | :--- | :--- | :--- |
| padu | `apps/desktop/src/review_diff.rs`（daemon 返回 Git 输出、桌面只解析；`MAX_RENDERED_DIFF_LINES = 50_000` + `truncated`） | 两层预算分离：服务端 1 MiB **字节**上限、客户端 50 000 **行**渲染上限 | 不采用其 `Snapshot`/`expand_gap` 折叠算法；Soxu 已有 `parse_unified_diff`，不引入第二套解析器 |
| padu | `apps/desktop/src/app/right_panel/files.rs`（`is_ignored` 置 `opacity(0.55)`、`8 + depth*16` 缩进） | "被忽略项可显示但置灰" 的语义 → 协议里 `ignored: true` 而非隐藏 | 不采用「桌面进程内刷新工作树」，枚举必须在 Daemon 侧经 Git 索引完成 |
| paseo | `packages/protocol/src/messages.ts`（`DiffEndpoint` 判别联合与 `REF_NOT_FOUND` / `INVALID_COMPARE` 错误分类） | 判别联合的端点表达 → `WorkspaceDiffBase`；错误分类 → `MissingBaseRef = NotFound`、非法 ref/比较 = `ValidationFailed` | 不采用订阅生命周期，因此不需要 `TOO_MANY_SUBSCRIPTIONS` |
| codeg | `src-tauri/src/commands/folders.rs`（`DirectoryItem` 的单层 + 惰性展开） | 惰性展开的**交互形状** → `directory_prefix` 参数；单次请求只覆盖一个层级/前缀 | 不采用 `has_children`（见 §2.4：对文件恒为 false）与绝对路径 `path`、跟随符号链接、无预算枚举 |

索引使用与回退记录见 PR 正文；参考仓索引缺失或漂移时按源码直读回退，不声称为索引校验成功。

---

## 8. 测试证据

| 层 | 文件 | 覆盖 |
| :--- | :--- | :--- |
| `soxu-protocol` | `tests/workspace_wire.rs` | 三命令线缆形状、基准判别联合、`skip_reason`↔`truncated` 一致性、能力位与版本 |
| `soxu-git` | `tests/workspace_diff.rs` | `HEAD`/ref → 工作树清单与真实 patch、1 MiB 预算、ref 白名单、unborn、未跟踪遗漏、路径越界、端点形态不混用、零写入 |
| `soxu-git` | `tests/tree.rs` | tracked/untracked/ignored 三态、符号链接与子模块标记、前缀过滤、条目/深度/字节预算、身份与仓库相对路径 |
| `soxu-daemon` | `tests/workspace_diff.rs` | 真实 WS 请求形状、成功/`Unsupported`/`ValidationFailed`/`NotFound`、陈旧响应身份字段、零写入 |
| `soxu-daemon` | `src/state.rs` 内联单测 | `Conflict`/`InternalError`/`ValidationFailed` 分类稳定性、请求前预检边界 |
