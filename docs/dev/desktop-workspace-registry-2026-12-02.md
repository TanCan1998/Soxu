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
`identity_key_follows_native_path_semantics`、
`workspace_id_is_stable_and_label_independent`、`project_id_is_derived_from_the_canonical_root_only`、
`redact_home_never_folds_a_sibling_prefix`。

身份口径（R1 修正，仍是本 Issue 的权威定义）：按**原生组件**重建、去尾部分隔符；
Unix 上 `\` 是合法文件名字符（不折叠大小写），Windows（NTFS）与 macOS（APFS）默认
大小写不敏感，逐组件折叠。8.3 短名、verbatim 前缀这类「同一文件对象的别名」不靠键串合并，
而由文件身份比较（Unix `dev+ino`；Windows 长形式去 verbatim）兜底，因此别名共用同一行。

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

分支读取以 **Git 为准**，逐级降级，每级都有界：

1. `git symbolic-ref --short HEAD` —— **未出生分支**（`git init` 后零提交）也能拿到
   `main` / `master`，这是 CI Windows 暴露的真实边界；
2. `git rev-parse --abbrev-ref HEAD` —— 阶段分支名；detached 时它返回 `HEAD`，
   此时再用 `git rev-parse --short=12 HEAD` 得到 `detached@<短 OID>`；
3. 纯文件读取 `.git/HEAD`（兜底）：支持普通仓库（`.git` 目录）、worktree / submodule
   （`.git` 文件 + `gitdir:` 指针）、detached HEAD；与 Git 口径一致，`ref:` 行去掉
   `refs/heads/` 前缀即分支名。

子进程边界（`state/registry.rs::run_bounded_git`，R1 修正）：仓库真实性探测与分支读取
**共享同一个 3 s 总预算**（`GIT_PROBE_BUDGET`），不再出现「多条子命令各自 2 s 串行累加」；
预算耗尽时**在 spawn 之前**就降级（不留游离子进程），一旦 spawn 过则任何提前返回路径都
`kill` + `wait` 回收。不经 shell、`current_dir` 显式传入（Linux 用 `/proc/self/fd` 锚路径，
与「拒绝链接祖先」校验同口径）、`stdin=null` / `stderr=null`，并剔除宿主环境里的 `GIT_*`
（`GIT_DIR` / `GIT_WORK_TREE` 会把查询指向别处），另置 `GIT_OPTIONAL_LOCKS=0`、
`GIT_TERMINAL_PROMPT=0`。任何异常（找不到 Git、非 0 退出、超预算、非 UTF-8）对**分支读取**
返回 `None` 并降级；对**仓库真实性探测**按 fail-closed 回可执行错误（不写行、不发事件）。

三级全失败才落 `branch = ""` + `needs_recovery = true` +
`recovery_reason = "无法读取当前分支：<原因>"`，登记照常成功、**不 panic**。

### 4.2 `display_path` 的脱敏（长形式比较）

折叠在**长形式**上做（`redact_home`）：`canonicalize` 会把 Windows 8.3 短名
（如 CI 的 `C:/Users/RUNNER~1/…`）解析回长名（`C:/Users/<登录名>/…`），
再去掉 `\\?\` / `UNC/` verbatim 前缀后与主目录比较，输出同样取长形式。
只按字面前缀比较会漏折叠，把登录名变形（`RUNNER~1`）泄到 `display_path` 里——
这正是 CI Windows 的第二个失败点。主目录同时尝试「长形式」与「原始形式」两个候选，
避免目标目录不存在时两侧形式不统一而漏折叠。

> 这个折叠是**条件性**的：工作区在主目录下才折叠为 `~/…`；Linux `/tmp`、macOS
> `/var/folders` 下的临时仓保持绝对路径。两者共同的红线是
> **`display_path` 不得包含真实主目录字符串**。

## 五、桌面端入口

| 项 | 落点 |
| :--- | :--- |
| 入口控件 | `src/ui/views.rs::render_open_workspace_entry`（常驻于左栏标题行与树之间，空快照同样可点） |
| 动作 | `WorkbenchAction::OpenWorkspace` → `Effect::PickWorkspaceDirectory` |
| 选择器 | `shell.rs::prompt_workspace_directory` 调用 `cx.prompt_for_paths(PathPromptOptions{ directories:true, files:false, multiple:false })`，**与输入舱 `+` → 「选择目录」同源**，不引入第二套选择器 |
| 请求 | `RpcCommand::OpenWorkspace`，`PendingRequestKind::OpenWorkspace` + `RequestContext::OpenWorkspace{ path }` |
| 成功 | 走 `WorkbenchAction::RevealWorkspace` 选中该工作区（**复用 #308 唯一的 `WorkbenchState.active_workspace` 持有者**），再用既有 `RefreshSnapshot` 通道收敛左栏；不重建面板、不新建第二份状态 |
| 失败 | `report_resolutions` 统一出 Danger Toast：标题 `打开工作区失败` + `summary_zh` + `remediation_zh` |
| 离线 | reducer 直接给 Danger Toast（含「重连」可执行建议），不发请求 |

单测：`ui::state::tests::open_workspace_requires_connection_then_requests_the_directory_picker`
（离线出 Toast 且无副作用；在线仅产出 `Effect::PickWorkspaceDirectory`，不预先选中）。

## 六、门禁与测试证据

### 6.0 跨平台夹具口径（CI 三平台红后的修正）

`WorktreeDirectory::open` 拒绝含链接/重解析点的祖先，而 **macOS 的 `/var`、`/tmp` 本身就是符号链接**，
Linux 上 `/tmp` 也可能是。因此集成测试夹具根在 Unix 上一律取
`canonicalize` 后的真实路径（`fixture_root`，与 `state/worktrees.rs` 既有夹具同口径），
否则 macOS 会把「夹具路径不可信」误当成产品缺陷。

对应的产品侧修正两项（均为真实边界，不只是改测试）：

1. **分支读取优先问 Git**（`symbolic-ref --short HEAD` → `rev-parse --abbrev-ref HEAD` → 文件兜底），
   空仓库（`git init` 后零提交）也能报出未出生分支名；
2. **`display_path` 折叠改在长形式上比较**，修复 Windows 8.3 短名（`RUNNER~1`）漏折叠导致的登录名泄漏。


命令均在规定环境（mise 锁定 Rust 1.99.1 / Node 26.13.1 / pnpm 12.21.0，`CARGO_TARGET_DIR=<worktree>/target`）
下、经 `scripts/cargo-slot.ps1`（2 槽 × `--jobs 2`）串行执行，未使用 `--workspace` 裸跑。

| 目标 | 结果 |
| :--- | :--- |
| `cargo fmt --all -- --check` | 通过（无 diff） |
| `cargo clippy -p soxu-protocol -p soxu-daemon -p soxu-cli --all-targets --locked --jobs 2 -- -D warnings` | 0 warning |
| `cargo clippy -p soxu-desktop --all-targets --locked --jobs 2 -- -D warnings` | 0 warning |
| `cargo test -p soxu-protocol --test workspace_wire --locked --jobs 2` | 11/11 通过（含字段缺席的 `ServerHello` 解码用例） |
| `cargo test -p soxu-daemon --lib --locked --jobs 2` | 88/88 通过；含锁序、Git 预算、Git fail-closed 与事务口径用例 |
| `cargo test -p soxu-daemon --test workspace_registry --locked --jobs 2` | 22 通过 + 1 个明确 ignored 子进程桩；包含路径矩阵、归档会话允许面、并发锁序和无会话三页签契约 |
| `cargo test -p soxu-desktop --lib --locked --jobs 2` | 488/488 通过；包含跨工作区会话激活和已消失工作区对账用例 |
| `pwsh -NoProfile -File scripts/check-lock-order.ps1` | exit 0 |
| `pwsh -NoProfile -File scripts/verify-evidence.ps1 -EvidenceDir <临时证据目录> -Manifest <manifest.md> -FailOnMissingSidecar -RequireInteractionChain` | exit 0；4 张截图 / 4 个 sidecar / SHA 全部一致 |

### 6.1 新增 stub WS 用例（`crates/soxu-daemon/tests/workspace_registry.rs`）

| 用例 | 断言要点 |
| :--- | :--- |
| `open_workspace_registers_project_and_workspace` | 空快照 → `(1,1)`；`branch` 来自磁盘真实 HEAD；`display_path` 折叠主目录且不含真实用户名；项目行 `workspace_count = 1` |
| `reopening_the_same_path_is_idempotent` | 换分隔符写法 + 换 `label` 重开：行数不变、id 不变、`bucket`/`agent_id`/`model_id` 不被重置 |
| `non_git_and_relative_paths_are_rejected` | 非 Git 目录 / 相对路径 / 含 `..` 路径三种 `validation_failed`，且不写入任何行 |
| `unreadable_paths_are_rejected` | 不存在路径 `validation_failed`；Unix 追加 `0o000` 目录用例 |
| `symlink_ancestor_is_rejected_when_supported` | 链接祖先被拒（宿主不允许创建符号链接时显式跳过子断言，不伪造通过） |
| `reopening_archived_workspace_revives_it_without_new_id` | `archived → false`、id 不变、`bucket` 保持 `Attention` |
| `opening_an_unborn_repository_reports_the_head_branch` | 空仓库（零提交）打开后 `branch` 非空、等于 `.git/HEAD` 指向的分支名、不标记待恢复 |
| `forget_workspace_removes_rows_and_reports_not_found` | 删行 → `(0,0)`（项目一并清理）；重复移除 `not_found` |
| `capability_gate_is_fail_closed_and_legacy_clients_ignore_the_new_bit` | 未声明能力位 → `Unsupported` 且零写入；旧客户端视图与新令牌解析；快照往返一致 |
| `path_identity_alias_matrix_holds_per_platform` | 表驱动长名/尾分隔符/大小写/不同目录；Windows 追加 verbatim 与 8.3 运行时探测 |
| `forget_is_refused_while_a_session_is_running` | 未归档且非终态会话阻断移除，零行变更、零事件 |
| `forget_after_archived_session_succeeds` | 已归档会话不再阻断，工作区行可移除，会话审计记录保留 |
| `concurrent_open_and_forget_with_running_script_completes_within_5s` | Barrier 混合并发，5 秒 `recv`/任务超时失败即报疑似锁序死锁 |
| `workspace_without_sessions_can_read_diff_files_and_scripts` | 新登记无会话工作区可读 Diff、Files、Scripts；空 `session_id` 仅用于 Uncommitted/BaseRef |

## 七、实机证据（隔离 daemon，端口 18698）

以 `SOXU_LISTEN=127.0.0.1:18698`、空 `SOXU_DATA_DIR`、`SOXU_DAEMON_FEATURES=workspace_registry`
自起隔离实例（**未触碰用户 daemon `127.0.0.1:7698`**），桌面端以 `SOXU_DAEMON_ADDR=127.0.0.1:18698`
连到该实例，再用真实 `soxu` CLI 读快照：

```text
$ soxu --addr 127.0.0.1:18698 status
Soxu Daemon v0.1.0 (protocol v1, magpie=true)
项目: 1 | 工作区: 1 | 快速对话: 0 | 活跃会话: 0 | 待审批: 0 | 已配对设备: 0
```

真实交互链与只读结果核对分开记录：先由 Anode seat 点击入口、通过原生文件夹选择器选中目录，再依次点击右栏四页签；daemon RPC 仅用于客户端结果核对，不作为交互起点。

| # | 真实动作 | 结果 |
| :--- | :--- | :--- |
| 1 | `seat_click` 点击「打开工作区…」 | 原生「选择文件夹」对话框出现 |
| 2 | picker 文本框键盘输入并点击「选择工作区目录」 | 左栏出现 `registry-demo-repo` 项目/工作区，计数 project=1、workspace=1 |
| 3 | 点击 Diff | 显示 `README.md` 变更 |
| 4 | 点击 Files | 显示 `README.md` 文件树 |
| 5 | 点击 Scripts | 显示 `paseo.json` 且提示未声明受管脚本 |
| 6 | 点击 Terminal | 显示未连接并提示先选择会话 |

### 7.1 桌面实机截图（`scripts/verify-evidence.ps1 -FailOnMissingSidecar -RequireInteractionChain`）

| 截图 | 字节 | SHA-256 |
| :--- | ---: | :--- |
| `01-diff-after-picker.png` | 262886 | `067B4F08D5A1F6F656CA5FC98C019E8248EC1D93D0DF2C4FC8740F87370B1628` |
| `02-files-after-picker.png` | 258548 | `3E30172262F61A514BF6740458297C02E6E20ABDE6A3B25AFCFED185080D0F90` |
| `03-scripts-after-picker.png` | 263443 | `6245AEB1A2F79CB1BC42DE6D58E5454320869D88BE8BFCF2140C4D5DDFBAC493` |
| `04-terminal-after-picker.png` | 262519 | `4E9DD993421F93D8AE25B1F71729EDCC8B329991FE483A7CA38410DC22575294` |

4 张截图、4 个同名 sidecar、manifest 三方一致；脚本现场重算 SHA，且 `-RequireInteractionChain` exit 0。sidecar 首行均含真实 `click` / `picker` / `keyboard` 方法，未使用裸 `POST /api/rpc` 作为交互起点。

| 端口 / 进程 | 取证前 | 启动后 | 收尾后 |
| :--- | ---: | ---: | ---: |
| `127.0.0.1:7698` 监听数 | 0 | 0 | 0 |
| `127.0.0.1:18698` 监听数 | 0 | 1 | 0 |
| Anode 桌面 job | — | — | 退出码 0 |
| 隔离 daemon job | — | — | Anode cancel；取消接口未回传退出码 |
| `soxu-*` 残留进程 | — | 2 | 0 |

| 声称 | 覆盖证据 |
| :--- | :--- |
| 点击入口 → 原生目录选择器 → 选中工作区 | Anode `seat_click` / picker / keyboard 实际动作；四张截图与四个真实交互 sidecar |
| 成功后展开所属项目并选中工作区 | `ui::state::tests::reveal_workspace_expands_project_and_selects_the_row` + Anode 实测 |
| 选择器为既有 `cx.prompt_for_paths` | `shell.rs::prompt_workspace_directory`（唯一调用点） |
| 死锁与锁序 | `state::registry_lock_order_tests::*`、`concurrent_open_and_forget_with_running_script_completes_within_5s` |
| 8.3 / verbatim / 大小写别名归并 | `path_identity_alias_matrix_holds_per_platform`（Windows 运行时探测） |
| 无会话工作区可读 Diff / Files / Scripts | `workspace_without_sessions_can_read_diff_files_and_scripts` |
| `ServerHello.capabilities` 字段缺席仍可解码 | `soxu-protocol/tests/workspace_wire.rs::server_hello_without_capabilities_field_decodes_as_unavailable` |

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
7. **不级联删除会话记录**（保留审计）：`ForgetWorkspace` 只把注册行移除，会话行原样保留；
   因此重新打开同路径会恢复该行，而历史会话仍归属原来的 `workspace_id`。
   阻断口径只统计**未归档且未到终态**的会话，已结束/已归档的会话不再阻止移除。
8. **Issue #322 备选方案 2（CLI `soxu workspace add/ls`）未交付**：本 PR 只提供 daemon RPC +
   桌面入口，CLI 侧工作区子命令属独立工作面。
9. **不新增依赖、不新增错误码、不提升协议版本。**

## 九、PR 正文不变量 × 用例全名 × 平台表（`REVIEW-TEMPLATE.md §2.4`）

| 不变量 | 用例全名 / 证据 | 平台 |
| :--- | :--- | :--- |
| 原子性 + 锁序：事务闭包内只读判断/写入；活动脚本与 PTY 必须在 `order` 之外采集，锁序为 `workspace_lifecycle → domain snapshot → order + SQLite` | `state::registry_lock_order_tests::script_activity_snapshot_must_not_run_inside_the_event_order_lock`；`concurrent_open_and_forget_with_running_script_completes_within_5s`；`scripts/check-lock-order.ps1` exit 0 | Windows / Linux CI |
| 工作区级唯一权威写入点：打开与移除统一进入 daemon registry handler；桌面选中统一经 `WorkbenchState::select_workspace`，会话激活跨工作区复用该入口 | `ui::state::tests::activating_a_session_from_another_workspace_rebinds_the_panel`；`ui::state::tests::switching_workspace_invalidates_panels_and_inflight_tokens` | Windows / Linux CI |
| 路径身份矩阵：同一对象别名归并、真实不同目录新行；Windows verbatim/8.3 运行时探测，短名不可用时 stderr 说明 | `path_identity_alias_matrix_holds_per_platform`；`case_alias_spelling_reuses_rows_only_on_insensitive_volumes` | Windows / macOS / Linux |
| 新代码接回旧端：`ServerHello.capabilities` 缺席解码为不可用；未知/未声明能力保持旧行为；`Uncommitted`/`BaseRef` 可空会话，Checkpoint 仍需会话 | `server_hello_without_capabilities_field_decodes_as_unavailable`；`capability_gate_is_fail_closed_and_legacy_clients_ignore_the_new_bit`；`workspace_without_sessions_can_read_diff_files_and_scripts` | Windows / Linux CI |
| 每个拒绝都有允许路径：进行中会话/活动终端/脚本阻断移除，但归档会话可移除且记录不级联删除；Git 不可用 fail-closed，正常 Git 可登记 | `forget_is_refused_while_a_session_is_running`；`forget_is_refused_while_a_terminal_is_live`；`forget_after_archived_session_succeeds`；`unexecutable_git_program_fails_closed_with_actionable_error`；`open_workspace_registers_project_and_workspace` | Windows / Linux CI |
| GUI 证据链：原生目录选择器真实选中后，右栏 Diff/Files/Scripts/Terminal 均可达；4 张截图、4 个 sidecar、SHA 与 manifest 一致 | `soxu-322-r2-evidence/manifest.md`；`verify-evidence.ps1 -FailOnMissingSidecar -RequireInteractionChain` exit 0 | Anode seat 4 / Windows |
