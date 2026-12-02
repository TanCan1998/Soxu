# 工作区注册入口 · 实现与验收证据（#322，2026-12-02）

> 范围：`crates/soxu-protocol`、`crates/soxu-daemon`、`crates/soxu-desktop`。
> 本文件记录「打开 / 移除工作区」两个最小写入口的协议加法、幂等与错误语义、
> 门禁与实机证据，以及**明确不做**的边界。
> 背景证据见 [Issue #322](https://github.com/TanCan1998/Soxu/issues/322)。

## 一、问题与解法

在 #322 之前，`RpcCommand` 共 70 个变体，**没有任何 project / workspace 注册命令**：

- `DaemonState::upsert_project` / `upsert_workspace` 只被归档切换与重命名调用；
- `WorkspaceSummary` 的生产构造点只存在于 `#[cfg(test)]`；
- 结果：空 `SOXU_DATA_DIR` 启动的 daemon，`projects` / `workspaces` 恒为空，
  右栏四页签与 #309 端到端只能显示「无工作区」。

本 Issue 补齐**唯一生产写入口**：daemon 侧两个 v1 加法 RPC + 桌面端左栏「打开工作区…」入口。

## 二、协议加法（v1，`PROTOCOL_VERSION` 保持 1）

| 项 | 内容 | 线缆形状 |
| :--- | :--- | :--- |
| 能力位 | `DaemonFeature::WorkspaceRegistry` | 令牌 `workspace_registry`，`ALL: [Self; 7]`（6 → 7） |
| 打开命令 | `RpcCommand::OpenWorkspace { path: String, label: Option<String> }` | `{"method":"open_workspace","params":{"path":"F:/repo","label":null}}` |
| 打开结果 | `RpcResultData::WorkspaceOpened(WorkspaceSummary)` | `{"kind":"workspace_opened","data":{…}}` |
| 移除命令 | `RpcCommand::ForgetWorkspace { workspace_id: String }` | `{"method":"forget_workspace","params":{"workspace_id":"workspace:…"}}` |
| 移除结果 | `RpcResultData::Ack` | `{"kind":"ack"}`（单元变体不带 `data`） |

**无新增事件。** `ForgetWorkspace` 删除行后复用既有 `DaemonEvent::SnapshotSynced(StateSnapshot)`
（桌面 `daemon/projection.rs` 与 `ui/session_runtime.rs` 早已实现该事件），
因此**没有第二处线缆枚举扩容**。

### 2.1 硬编码长度与快照的更新点

`DaemonFeature::ALL` 从 6 增到 7 会让既有断言失败，这是预期内的一次性同步：

| 位置 | 更新前 | 更新后 |
| :--- | :--- | :--- |
| `crates/soxu-protocol/src/capabilities.rs` | `pub const ALL: [Self; 6]`，6 个变体 | `[Self; 7]`，追加 `WorkspaceRegistry` |
| `crates/soxu-daemon/src/scripts/gate.rs::feature_label` | 穷尽 `match` 6 分支 | 追加 `WorkspaceRegistry => "工作区注册"`（不加即编译失败） |
| `crates/soxu-protocol/tests/m6_contracts.rs` | 期望数组 `["managed_scripts","schedules","heartbeats","controlled_pty","workspace_diff","workspace_file_tree"]` | 同上 + `"workspace_registry"`（**前 6 项顺序与内容一字未改**） |
| `crates/soxu-protocol/tests/workspace_wire.rs` | #311 只断言 2 个新令牌 | 新增 `workspace_registry_commands_are_additive_v1` / `open_and_forget_workspace_wire_shapes` |

### 2.2 旧客户端兼容性论证

三层独立证据，全部可执行：

1. **令牌层**：`from_token("workspace_registry")` 返回 `Some(..)`，未知令牌仍返回 `None`；
   `DaemonFeatureSet.declared` 对未识别令牌**原样保留**（`unknown_tokens()` 只诊断不丢弃）。
2. **版本层**：`PROTOCOL_VERSION` 不变；没有新事件、`ClientHello` / `ServerHello` /
   `StateSnapshot` 字段逐字节不变。旧客户端不会声明该能力位 → daemon 不主动下发任何新东西；
   新客户端连旧 daemon 时能力位缺席 → 客户端侧门控不发送 `open_workspace`，
   旧 daemon 不会遇到未知 `method` 的反序列化失败。
3. **快照层**：stub WS 用例
   `capability_gate_is_fail_closed_and_legacy_clients_ignore_the_new_bit` 断言
   ① 只声明既有四项时新能力位仍关闭且 `unknown_tokens()` 为空；
   ② 读到含 `workspace_registry` 的声明不报错、未知令牌原文保留；
   ③ 含新工作区的 `StateSnapshot` 逐字段往返一致（形状不因新能力位增加任何字段）。

服务端沿用既有 fail-closed 范式：`feature_gate.require(DaemonFeature::WorkspaceRegistry)?`，
未声明即回 `Unsupported`（`declared=[…]` 诊断不泄漏任何路径）。

## 三、幂等与身份派生

幂等键**写死并有单测**：

```text
规范化路径  = 统一 "/"、去尾部斜杠、Windows 折叠大小写
project_id  = "project:"   + hex16(SHA-256(规范化项目根路径))[..32]
workspace_id = "workspace:" + hex16(SHA-256(project_id + "\0" + 规范化路径))[..32]
```

- `label` **不参与**派生：同一路径换 `label` 重开命中同一行；
- `F:\Repo`、`f:/repo/`、`F:\Repo\` 视为同一工作区；
- 重复打开只刷新 `updated_at`（与请求携带的 `label`），
  **不重置** `bucket` / `agent_id` / `model_id` / `summary` / `diff_stat`；
- 已归档的同路径工作区视为「重新打开」：`archived = false`，`updated_at` 刷新，**id 不变**。

单测（`crates/soxu-daemon/src/state/registry.rs`）：
`identity_key_normalizes_separators_and_trailing_slashes`、
`workspace_id_is_stable_and_label_independent`、`project_id_is_derived_from_the_canonical_root_only`。

新行默认值：`isolation = Local`、`bucket = Done`、`summary` / `diff_stat` 空串、
`agent_id` / `model_id` 走与 `CreateSession` 相同的 `reconcile` 兜底（不硬编码模型号）。

## 四、路径校验与错误语义

复用 `soxu_magpie::WorktreeDirectory::open` 的**安全检查语义**（逐级 `symlink_metadata`
+ `is_plain_directory`，Windows 判 `FILE_ATTRIBUTE_REPARSE_POINT`；打开后保留目录句柄并
`recheck()` 复核同一目录身份），**不调用** `prepare_worktree_context`，
因此不要求 `.soxu-worktree-mcp.json` 存在——普通仓库可直接打开。

| 场景 | 判定源 | `ErrorCode` | `summary_zh` |
| :--- | :--- | :--- | :--- |
| 相对路径 / 含符号链接或重解析点祖先 / 含 `..` 的非规范路径 / 裸卷根 | `WorktreeContextError::UnsafeDirectory` | `validation_failed` | 工作区路径无法通过安全校验 |
| 非 Git 仓库（无 `.git` 目录也无 `.git` 文件） | `.git` 双形态探测 | `validation_failed` | 所选目录不是 Git 仓库 |
| 路径不存在 / 无读取权限 | `WorktreeContextError::Io(kind)` | `validation_failed` | 工作区目录当前不可读取 |
| `ForgetWorkspace` 目标不存在 | 行查空 | `not_found` | 要移除的工作区不存在 |
| 受控 Worktree 工作区试图经此移除 | `worktree:` 前缀 / `Worktree` 隔离 | `safety_redline_blocked` | 受控 Worktree 工作区不能在此移除 |

四种拒绝都带 `summary_zh` + `impact_scope_zh`（「本次未登记任何项目或工作区，也没有下发事件」）
+ `remediation_zh`，并**不 panic**。诊断字段只写 `io_kind` / `untrusted_path`，不写真实路径之外的信息。

> 注：任务书草案写的是 `ErrorCode::InvalidRequest`，本仓库 `ErrorCode` 实际 16 个变体中并无该值。
> 按「语义不得变」用语义等价的 `ValidationFailed`，**未新增错误码**（避免所有端穷尽 `match` 与线缆枚举扩容）。

### 4.1 分支读取的降级（不 panic）

分支读取**不派生 git 子进程**（因此不存在超时挂起面），改为纯文件读取：

- 支持普通仓库（`.git` 目录）、worktree / submodule（`.git` 文件 + `gitdir:` 指针）、detached HEAD；
- 全部经 `WorktreeDirectory::anchored_path()` 定位，先查元数据长度（≤ 4 KiB）再读，防 TOCTOU 与超大文件；
- `ref: refs/heads/x` → `x`；40 位十六进制 → `detached@<短 OID>`；
- **任何一步失败**（`.git` 缺失、指针不可解析、HEAD 无法识别、非 UTF-8）：`branch = ""`、
  `needs_recovery = true`、`recovery_reason = "无法读取当前分支：<原因>"`，登记照常成功。

这一降级是有意的：把「目录可用但分支读不到」与「目录不可用」区分开，
后者在打开阶段就以四种可执行错误拒绝，前者让工作区可见并可后续恢复。

## 五、桌面端入口

| 项 | 落点 |
| :--- | :--- |
| 入口控件 | `src/ui/views.rs::render_open_workspace_entry`（常驻于左栏标题行与树之间，空快照同样可点） |
| 动作 | `WorkbenchAction::OpenWorkspace` → `Effect::PickWorkspaceDirectory` |
| 选择器 | `shell.rs::prompt_workspace_directory` 调用 `cx.prompt_for_paths(PathPromptOptions{ directories:true, files:false, multiple:false })`，**与输入舱 `+` → 「选择目录」同源**，不引入第二套选择器 |
| 请求 | `RpcCommand::OpenWorkspace`，`PendingRequestKind::OpenWorkspace` + `RequestContext::OpenWorkspace{ path }` |
| 成功 | 走 `WorkbenchAction::ActivateWorkspace` 选中该工作区（**复用 #308 唯一的 `WorkbenchState.active_workspace` 持有者**），再用既有 `RefreshSnapshot` 通道收敛左栏；不重建面板、不新建第二份状态 |
| 失败 | `report_resolutions` 统一出 Danger Toast：标题 `打开工作区失败` + `summary_zh` + `remediation_zh` |
| 离线 | reducer 直接给 Danger Toast（含「重连」可执行建议），不发请求 |

单测：`ui::state::tests::open_workspace_requires_connection_then_requests_the_directory_picker`
（离线出 Toast 且无副作用；在线仅产出 `Effect::PickWorkspaceDirectory`，不预先选中）。

## 六、门禁与测试证据

命令均在规定环境（mise 锁定 Rust 1.99.1 / Node 26.13.1 / pnpm 12.21.0，`CARGO_TARGET_DIR=<worktree>/target`）
下、经 `scripts/cargo-slot.ps1`（2 槽 × `--jobs 2`）串行执行，未使用 `--workspace` 裸跑。

| 目标 | 结果 |
| :--- | :--- |
| `cargo fmt --all -- --check` | 通过（无 diff） |
| `cargo clippy -p soxu-protocol -p soxu-daemon -p soxu-cli --all-targets --locked --jobs 2 -- -D warnings` | 0 warning |
| `cargo clippy -p soxu-desktop --all-targets --locked --jobs 2 -- -D warnings` | 0 warning |
| `cargo test -p soxu-protocol --locked --jobs 2` | 13 单元 + 7 `git_ops_wire` + 9 `m6_contracts` + 7 `m6_transport` + 9 `workspace_wire`，0 failed |
| `cargo test -p soxu-daemon --locked --jobs 2` | 73 单元 + `workspace_registry` 8 + `workspace_diff` 6 + `rpc_ws_e2e` 21 + `domain_wiring` 14 + `pty_lifecycle` 21 + `retention` 16 + `schedules` 22 + `scripts_pty` 24 + `worktree_lifecycle` 3 + `daemon_job` 2 + `native_assets` 6，0 failed（仅既有 ignored 项） |
| `cargo test -p soxu-desktop --locked --jobs 2` | 480 单元 + `daemon_connect` 8 + `daemon_requests` 6 + `inspector_data` 6 + `preview_fixture` 2 + `scripts_pty` 6 + `window_chrome` 12，0 failed |
| `pwsh -NoProfile -File scripts/check-all.ps1` | 见 PR「提交前自审表」 |

### 6.1 新增 stub WS 用例（`crates/soxu-daemon/tests/workspace_registry.rs`）

| 用例 | 断言要点 |
| :--- | :--- |
| `open_workspace_registers_project_and_workspace` | 空快照 → `(1,1)`；`branch` 来自磁盘真实 HEAD；`display_path` 折叠主目录且不含真实用户名；项目行 `workspace_count = 1` |
| `reopening_the_same_path_is_idempotent` | 换分隔符写法 + 换 `label` 重开：行数不变、id 不变、`bucket`/`agent_id`/`model_id` 不被重置 |
| `non_git_and_relative_paths_are_rejected` | 非 Git 目录 / 相对路径 / 含 `..` 路径三种 `validation_failed`，且不写入任何行 |
| `unreadable_paths_are_rejected` | 不存在路径 `validation_failed`；Unix 追加 `0o000` 目录用例 |
| `symlink_ancestor_is_rejected_when_supported` | 链接祖先被拒（宿主不允许创建符号链接时显式跳过子断言，不伪造通过） |
| `reopening_archived_workspace_revives_it_without_new_id` | `archived → false`、id 不变、`bucket` 保持 `Attention` |
| `forget_workspace_removes_rows_and_reports_not_found` | 删行 → `(0,0)`（项目一并清理）；重复移除 `not_found` |
| `capability_gate_is_fail_closed_and_legacy_clients_ignore_the_new_bit` | 未声明能力位 → `Unsupported` 且零写入；旧客户端视图与新令牌解析；快照往返一致 |

## 七、实机证据（隔离 daemon，端口 18698）

以 `SOXU_LISTEN=127.0.0.1:18698`、空 `SOXU_DATA_DIR`、`SOXU_DAEMON_FEATURES=workspace_registry`
自起隔离实例（**未触碰用户 daemon `127.0.0.1:7698`**），桌面端以 `SOXU_DAEMON_ADDR=127.0.0.1:18698`
连到该实例，再用真实 `soxu` CLI 读快照：

```text
$ soxu --addr 127.0.0.1:18698 status
Soxu Daemon v0.1.0 (protocol v1, magpie=true)
项目: 1 | 工作区: 1 | 快速对话: 0 | 活跃会话: 0 | 待审批: 0 | 已配对设备: 0
```

完整命令序列（实测输出，逐条与验收项对应；经 `POST /api/rpc` 驱动）：

| # | 动作 | 结果 |
| :--- | :--- | :--- |
| 1 | `open_workspace` 首次 | `workspace_id = workspace:8bd4a42e…`、`project_id = project:6e435b70…`、`branch = main`、`isolation = {"kind":"local"}`、计数 `(1,1)` |
| 2 | 换分隔符 + `label="我的仓库"` 重开 | id / project_id 完全相同，`label` 生效，计数仍 `(1,1)` |
| 3 | 相对路径 / 非 Git 目录 / 含 `..` / 不存在 | 四次 `validation_failed`，三要素齐全，计数仍 `(1,1)` |
| 4 | `forget_workspace` | `ok=true`、`kind=ack`、计数 `(0,0)`（项目一并清理） |
| 5 | 重复 `forget_workspace` | `not_found` +「要移除的工作区不存在」 |
| 6 | 再次 `open_workspace` | id 与首次一致（幂等键跨删除稳定） |

### 7.1 桌面实机截图（`scripts/verify-evidence.ps1` 生成的 SHA 表）

| 截图 | 字节 | SHA-256 |
| :--- | ---: | :--- |
| `01-empty-open-workspace-entry.png` | 29059 | `9D32886CE734454D1FB0D24C13166105A3CFC3E48BCEBF206DF528A80168283D` |
| `02-workspace-opened-project-row.png` | 33795 | `D8EF3CCA565618CCCB655EB17CD89B59982FBEB89F1A80AAFBC845D1668763AD` |

每张图配 `method / request_id / behavior / result` 单行 sidecar（已过 `-FailOnMissingSidecar` 校验）。

**取证环境限制（如实说明）**：取证时当前 Windows 会话处于锁屏状态，屏幕合成不可用
（`CopyFromScreen` 只能取到锁屏画面），因此改用 `PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)`
直取窗口表面；锁屏会话下窗口无法获得前台激活，合成鼠标点击不会被命中判定接收，
所以**「点击入口 → 目录选择器 → 选中行」的交互路径不在截图里**，由以下机器可查证据覆盖：

| 声称 | 覆盖证据 |
| :--- | :--- |
| 点击入口只请求选择器、离线给可执行错误 | `ui::state::tests::open_workspace_requires_connection_then_requests_the_directory_picker` |
| 成功后展开所属项目并选中工作区 | `ui::state::tests::reveal_workspace_expands_project_and_selects_the_row` |
| 选择器为既有 `cx.prompt_for_paths`（与输入舱 `+` → 「选择目录」同源） | `shell.rs::prompt_workspace_directory`（唯一调用点，无第二套选择器） |
| 打开 / 幂等 / 四种拒绝 / 移除 / 旧客户端忽略新能力位 | `crates/soxu-daemon/tests/workspace_registry.rs` 8 个 stub WS 用例 |

## 八、明确不做（未覆盖边界）

1. **不做启动扫描**：不在 daemon 启动时自动发现磁盘上的仓库；只接受显式 `open_workspace`。
2. **不做 `Execute*` 写操作**：`ExecuteRewind` / `ExecuteStructuredCommit` / `GetGitOperationStatus`
   仍显式回 `Unsupported`，本 Issue 未改动其语义。
3. **不级联删除会话**：`ForgetWorkspace` 只删 `workspaces` 行（必要时删空项目行），
   已绑定该 `workspace_id` 的 `sessions` 行不级联清理；恢复/清理属后续清理任务。
4. **不接受裸仓库**（bare repo）：契约要求目录内存在 `.git` 目录或 `.git` 文件。
5. **不做路径持久化配置文件**：没有额外的「最近打开」索引文件，最近打开依赖 SQLite 行本身。
6. **不做 Worktree 创建**：受控 Worktree 仍只能经宿主接入入口登记；`ForgetWorkspace`
   对这类行显式 `SafetyRedlineBlocked`。
7. **不新增依赖、不新增错误码、不提升协议版本。**
