# Soxu 进度看板历史归档 (PROGRESS-ARCHIVE)

> 按日期保存的交付证据。旧任务、路径、工具和命令只描述当时环境。


---

## 1. 当前总体状态

- `M0`、`M0.5`（PR `#4`）与 **`M1: Protocol v1, Domain Core & Daemon Spine`（`#5` / `#6` / `#7`）已全部完成并合入 `main`**。**`M2: Magpie Discovery & 7 Native CLI Drivers`** 已交付双态发现（`#11`）、原生驱动（`#12`）、Codex、Pi、Claude Code、Qwen Code 本机只读对话（PR `#16`、`#18`、`#20`、`#22`）及 Copilot、OpenCode 本机只读快聊（PR `#24`、`#27`）。**Antigravity（`#26`）在 PR `#55` 接入 Daemon 托管的本机隔离只读 `QuickChat`，项目目录入口继续关闭。M2 仍有未交付范围。**
- **Pi / Git 波次已收口**（`#34` → `#32` → `#33`）。M2j 的 Pi 原生纠偏和 M3a 的 Git 仓库身份与状态只读探测均已合入 `main`。M3b（`#39` / PR `#41`）已合入 `main`（`7cea1c4`），交付 `GitProbe::open_local_project` 本地项目只读接入：区分普通目录与 `GitWorktree`，拒绝 bare、损坏仓库、Git 元数据目录及权限错误；`soxu-git` 25 项专项测试通过。
- **M3e 注册与安全检出已合入 `main`。** `#49` / PR `#53` 提供受控注册和只读诊断，`#51` / PR `#54` 提供固定 OID 的受控检出和失败禁用。
- **M3e 第三阶段（`#56` / PR `#61`）已合入 `main`，交付宿主接入控制面。** `DaemonState` 核验 `CheckoutStatus::Verified` 后，重核注册与目录身份、index 和固定提交树。路由失败单独记录，重验通过后可重试。`soxu-magpie` 在 `MagpieManaged` 为工作区准备 `direct` MCP 目录级上下文，`StandaloneNative` 可直接使用通过复核的工作区。`crates/soxu-daemon/src/state/native.rs` 与 `soxu-protocol` 保持冻结，真实 Agent 启动与 Worktree 会话联调已由 `#69` 接续（只读原生会话），运行时挂载仍待后续接入 PR。Linux 真实注册和检出链路待非 Windows 宿主补测。
- **本轮复验已收口。** `#26` / PR `#55`、`#56` / PR `#61` 与 Diff 夹具修复 PR `#62` 均已完成主控复验、通过远端 CI 并合入 `main`，对应 Worktree 已归档。PR `#62` 合入提交为 `810b670`，当前基线为 `0b0317b`。
- **`wave-m3-next-20261126` 三路已全部合入 `main`。** `#63` / PR `#66`（`02daacf`，子代理遇阻上报与隔离构建规范）、`#64` / PR `#67`（`5225eca`，M3 Git 操作公共契约）、`#65` / PR `#68`（`21cf871`，轮次 Checkpoint 私有索引与覆盖清单）均通过远端 CI 并合入，三路工作区已归档、本地与远端分支已回收，当前基线为 `21cf871`。
- **`wave-m3-next2-20261126` 三路已合入 `main` 并归档。** `#69` / PR `#73`（`88417b3`）、`#70` / PR `#72`（`d3afda4`）、`#71` / PR `#84`（`2f47c82`）均通过远端 CI 合入，三个工作区已归档、本地与远端分支已回收。`#69` 交付 `soxu-daemon` 已复核 Worktree 的只读原生会话联调、启动前目录与清单身份重核及看板刷新；`#70` 交付固定端点 Diff；`#71` 交付显式受控 Init/Clone。
- **`main` 已再合入 `#74` / PR `#75`（`22f94af`）。** 升级主控提示词，建立主控自主经验收集与流程自优化闭环（`docs/ops/LESSONS.md` 的 Seen 复现计数晋升机制）。
- **`main` 已合入 `#76` / PR `#77`（`ea9f345`）。** 完成按改动域与 Cargo 反向依赖分级的抗压 CI、`scripts/detect-check-scope.ps1` 门禁分流、`.github/workflows/release.yml` 与公开联动发版仓库 `TanCan1998/soxu-releases`。
- **`main` 已合入 `#78` / PR `#79`（`481ed70`）与 PR `#81`（`0e969b6`）。** 项目级 `.pi/settings.json` 以 `autoload: false` 关闭 `context-mode`，同时修复 `detect-check-scope.ps1` 双括号 `[[bin]]` 误解析导致 `soxu-cli` 包名漏检的缺陷。
- **`main` 已合入 `#80` / PR `#82`（`e9504d6`）。** 收窄 Linux 真机已检出 Worktree 诊断的 `pending` 放行条件，为 `project.rs` 补跨挂载点 stderr 严格白名单，并修复两处历史 Linux Clippy 告警。
- **CI 抗压波次：`#83`（CI-A）、`#86`（CI-B）、`#90`（原生矩阵热修复）、`#94`（Darwin Daemon 测试导入热修复）、`#96`（Magpie 测试导入热修复）、`#98`（原生资产集测临时根）、`#100`（非法字节路径夹具）、`#103`（仓库创建夹具后台维护）、`#105`（夹具 Git 构造点同源守卫）已合入 `main`，`#88`（CI-C）已合入 `50fb201f`。** `#83` / PR `#85`（`a86024e`）交付 `ci-gate-plan/v1` 固定 job 契约、`Plan` / `Verify` 同源推导对账与发布资产白名单，已通过远端 CI 合入 `main` 并归档工作区。审核候选提交 `2216417` 的 run `45906220407` 是审核快照，合入后主线 run `45906614204` 核验的正是 CI-B 的派发基线 `a86024e`，两者是分开记录的两条证据。`#86`（CI-B）已锁候选 `62c346f` 由 PR `#87` 合入 `main`（`8c01a533`），工作区 已归档 已归档；PR run `45909853439` 在 Ubuntu 26.04 实测 56 项检测器回归、202 项门禁断言与 POSIX 字面反斜杠用例，Windows Rust 门禁 156 通过、5 忽略。
- **原生矩阵冻结源码热修复（`#90` / PR `#91`）已 squash 合入 `main`（`354fbd7b`）。** 修复 run `45914578287`（attempt 1，合并候选 `260333d6d397d61f57d8a11e0084489dcbf3ae94`）的两处真实失败：Darwin 上 `crates/soxu-git/src/repository_create/platform.rs` 的 `open_handle` 未使用参数与 `needless_return`（保留 `UnsupportedPlatform` 零写入语义，未加 `allow`、未把 Linux 原语放宽到 Darwin）；Linux 上 `crates/soxu-git/tests/diff.rs` 的整树快照与夹具自身派生的后台 `git maintenance` 竞态（夹具提交改为与生产只读入口同源的 `-c maintenance.auto=false -c gc.auto=0` 守卫，新增 trace2 `child_start`/`child_exit` 确定性回归）。主线 run `45926704994` attempt 1 completed/success，CI Gate success。
- **`#90` 第二轮（有界修订）：加固回归用例里可独立证实的无界等待风险。** PR `#91` 原 head `b0fc54b6` 的 GitHub run `45917865092` / Windows `rust-check`（job `140241392408`）在 `Run scoped unit & integration tests` 触到 30 分钟 job 级上限后 cancelled，job 与 run 日志均报 `log not found`（`BlobNotFound`），远端无法定位到具体二进制。同范围本地运行（`-p soxu-daemon -p soxu-git`）**未复现**该超时：原候选 `b0fc54b6` 与最终源码 `93b5125` 分别耗时 `111s` 与 `94s`，因此原 30 分钟超时**仍属未定因**。可独立证实的是对照用例自身的无界等待风险：旧实现的阳性对照刻意重新打开后台维护，并用 `Command::output()` 无界收集 stdout/stderr，只要继承写端的子/孙进程存活就会永久阻塞——该风险在旧候选上已独立确认。修订后对照仍真实走同一条 `commit_command` 提交路径，参数为 `maintenance.auto=true` + `gc.auto=0` + 显式 `*autoDetach=false`，改为 `stdin`/`stdout`/`stderr` 全部 `Stdio::null()` 的有界直接进程等待（`spawn` + `try_wait` + `60s` 截止 + `kill` + `10s` 回收窗口），五态（成功 / 非零退出 / 超时 / 观察异常 / 回收未确认）可区分，`try_wait` 自身失败也要走 kill + 有界回收，超时只承诺回收直接子进程；失败证据仅输出布尔摘要，不转储原始 trace2。三项源证据（子进程启动、无 detach、同 `sid` + 同 `child_id` 的 `child_exit`）全部保留：`child_id` 只是发出进程内的序号，必须与该进程 `sid` 一起绑定，并已用“同号不同 `sid`”的负例回归钉住。原远端超时仍按未定因记录，本修订不声称已定位。
- **Magpie 测试导入热修复（`#96` / PR `#97`）已合入 `main`（`e6ea5ba8`）。** 仅按同平台条件门控 `crates/soxu-magpie/tests/worktree_context.rs` 两项导入（源码 SHA-256 `90e51cba…`），未加 `allow`、未删用例、未改断言。锁候选 `04c6283` 经 PR `#97` 合入，审核 run `45937478475` 通过、Runner 实际检出 `39aac98a`，受审/CI 检出/合入三棵树均为 `c71a74f9`；Issue 已关闭、远端修复分支已删，主线 run `45937841659` success。归档后 已归档 不在活跃列表、代理 closed、Git Worktree 注册与目录均已移除；squash 后本地分支非祖先，`git branch -d` 拒绝并保留原候选。主控独立复核：Windows 范围门禁 `62.63s`、Rust `41/0/3`、专项 5；WSL `20.94s`、专项 6；Darwin 以同范围非 Daemon 交叉 Clippy 复现并验证（修复前 `exit 101` 15.58s → 修复后 `exit 0` 8.80s），全仓 Darwin 原生仍待新矩阵。
- **`#88` / PR `#89` 已合入 `main`（squash `50fb201f`；PR run `46001187539` success）。** 合流前由 `#107` / PR `#108`（`4173853`）热修复 Darwin 夹具误期望。工作区 已归档 / 分支 `feat/88-ci-c-platform-matrix`。已依次合入 `#90`（`354fbd7b`）、`#94`（`32e0109`）、`#96`（`e6ea5ba8`）、`#98`（`7cccd0d6`）、`#100`（`83388ec3`）、`#103`（`0950c342`）与 `#105`（`061c4f25`）各轮新 `main`，候选冻结后的三平台矩阵与独立 Intel 入口按既定裁决执行。首轮 run `45914578287`（attempt 1）失败于 `macos-15` ARM64 的 Clippy 与 `ubuntu-24.04` 的 `soxu-git` Diff 集测，两处根因已由 `#90` 热修复分派并合入。`#88` 随后按主控裁决修复矩阵接线：Gate 改为从原始 jobs 派生逐实例证据、内部脚本调用改哈希表 splatting、PR head 与 `checkoutSha` 分离、artifact 名与下载 pattern 带 attempt；并多轮补审采集器计数语义。【嵌套计数】`native-90-control-linux-final.log`（WSL 真机 `cargo test -p soxu-git --locked` 成功日志，SHA-256 `23cc23f2…`）暴露采集器缺陷：日志含 12 个套件边界（11 个测试二进制 + `Doc-tests soxu_git`），顶层汇总合计 138 项，但 `worktree_lifecycle` 夹具派生的 `coordinator_process_worker` 子进程额外输出 9 条 `1 passed; 16 filtered out`，旧采集器会把子进程汇总一并累加而高估顶层数量。已按裁决 A 改为：仅在 Cargo 套件边界内可靠归属时计数；嵌套、交错、边界外、不完整或无足够边界的多行一律 `countsKnown=false` + `counts=null` + 稳定脱敏原因（`nested_test_result_lines` / `unattributed_test_result_lines` / `result_outside_suite_boundary` / `incomplete_suite_summary` / `result_count_mismatch`），并新增 `countsReason` / `testResultLines` / `suiteCount` / `nestedResultLines` 审计字段。汇总行必须行首独立（普通文字中嵌入的 `test result:` 不算）；单一开始与单条汇总还须满足 `running N` == `passed + failed + ignored`（`filtered`/`measured` 不参与）。未知计数不掩盖 `failed` / `build_failed` 分型。 【治理夹具环境】run `45929401718` attempt 1 暴露真实缺陷：Ubuntu governance job 未安装 pnpm，而真实 run 块往返夹具在隔离子进程里执行 `$(pnpm --version)` 与 `$(node --version)`，导致 `Finalize sanitized mobile web evidence` 失败；该块另有 4 条产出断言因失败被跳过，因此远端为 2/426 而非本地 430，二者不矛盾。修复：夹具在子进程内提供 rustc/cargo/node/pnpm 的受控版本桩，并把子进程 PATH 限制为「桩目录 + pwsh 目录 + 平台必需系统目录」；POSIX 桩的 PATH 项经 `cygpath -u` 做 MSYS 规范化（Windows 的 `C:/…` 会被 bash 的 PATH 冒号拆成两项而定位不到桩），无 cygpath 时回退 `/c/…` 变换；桩每次被调用都写日志并可断言，证据里的 toolchain 必须等于桩声明值；另以「无桩目录时不得出现桩值」的负向断言证明桩值只来自桩目录。桩仅用于回归夹具——生产 `collect-ci-evidence.ps1 -Mode Finalize` 仍调用真实工具链，工具缺失时保持失败闭合。修复理由记录于本看板，源码内不保留新增解释性注释。【本轮原生结果】run `45934505956`（attempt 1，merge checkout `fc5d9034`，树 `50a9fbe`）：Detect、Ubuntu 治理、格式、PWA、Windows（`cargo test` `147.960s`，`158/0/5`）与 Linux（`38.130s`，exit 0，`40` 汇总 / `31` 套件 / `9` 子进程汇总，计数保持未知）**实际通过**；Darwin job `140294571285` 仅在 `soxu-magpie` 集成测试两项平台导入处报错（Clippy `101`），后续测试**按失败跳过**，CI Gate 拒绝。PWA 实际 `pnpm 12.17.0` 对齐留给 `#92`。【本轮矩阵失败面】run `45976349619`（attempt 1）：Windows `158/0/5`、Linux 与 `macos-15` ARM64 Clippy 均通过；但 `probe` 两项完整快照各**仅差 `.git/objects/maintenance.lock`**，测试 `exit 101`，CI Gate 正确失败。这是 **Darwin 平台、该 run** 的独立观察，与 `#103` / PR `#104` 处理过的**历史 Linux 快照**是两次不同观察，不得合并叙述；历史锁差不等于已追踪派生链，**禁止过滤锁文件、缩断言、跳平台、`sleep` 或重试掩盖**。
- **夹具 Git 构造点同源守卫（`#105` / PR `#106`）已合入 `main`（`061c4f25`）。** 锁候选 `96b127ae`，合入树 `d68758d6` 与审查树一致；Issue `#105` CLOSED，PR run `45983235804` success，主线 run `45983857661` success（主控独立核实）。生产实现、工作流、依赖与协议**未改**；测试四处（`probe` / `fixed_diff` / `project` / `worktrees`）把唯一的夹具 Git 构造点集中并加与生产只读入口同源的 `-c maintenance.auto=false -c gc.auto=0` 守卫，`probe` 另加有界 trace2 受测/阳性同构与 `sid` + `child_id` 退出配对回归。回退实验：重建守卫后 `exit 101`、恢复后重建通过；**Windows 回退未再现原 Darwin 快照差异，不据此推断竞态不存在**。主控独立 Windows `117.88s`、WSL 全仓 `45.46s`、Darwin 排 Daemon 交叉 `6.69s` 均 `exit 0`，184 项执行摘要稳定，最终仅文档/AOCI 修订后摘要全同。
- **CI 波次后续顺序**：`#90`、`#94` 与 `#96` 已合入并构成本分支基线；CI-C 承接三平台动态矩阵的实际 job 执行与证据聚合；后续正式任务 `#92`（CI-D）与 `#93`（CI-E/F）均已合入。未经核验的原生测试与正式发布仍列为待办。
- **`#93` / PR `#112` 已合入 `main`（squash `bb10aca`）。** 交付四层 GPUI 测试路线与 Desktop 发布蓝图（`docs/dev/ci-and-testing-architecture.md`），并同步本分支 AOCI 认知。
- **`#92`（CI-D）已合入 `main`（squash `bdb500d6`，PR `#113`，主线 run `46031412971` 8/8 success）。** 联动发布仓 PR `#1` 已 squash 合入 `a610fcdf`。工作区 `feat-92-ci-d-toolchain-cache-concurrency`、分支 `feat/92-ci-d-toolchain-cache-concurrency`、PR [\#113](https://github.com/TanCan1998/Soxu/pull/113)，已普通 merge `origin/main`（`bb10aca`）。联动仓分支 `ci/92-toolchain-source`（HEAD `e664221`）与 PR [\#1](https://github.com/TanCan1998/soxu-releases/pull/1)。候选内容：`mise.toml` 作为工具链唯一真相源（`scripts/read-mise-versions.ps1` + 81 项断言）、缓存键七维绑定、并发按事件分组、`-Mode Summary` 脱敏摘要、双仓版本来源统一与 darwin-amd64 原生 Intel Runner。**实测证据（全部见 ADR-011）**：同一 SHA `cd32db4` 冷/热对照 run `46024301919`（attempt 1/2，均 success），三平台实测 `rustc/cargo 1.99.1`、PWA 实测 `node v26.13.1` / `pnpm 12.21.0`，缓存包 linux `209,487,214 B` / macos-arm64 `178,139,667 B` / windows `187,068,052 B`；PR 取消：`46026390870` 被 `46026504778` 取消（已完作业保留 success，矩阵实例 cancelled，`CI Gate` 正确 failure）；dispatch 独立分组：`46026504778` 与 `46026938724` 同时 in_progress；非取消排队：`46026961283` 未取消在途 run，排在约 `302s` 后 FIFO 执行。首选版 `queue: max` + 动态 `cancel-in-progress` 被 GitHub 运行时判非法（run `46023242089` 零作业失败），已按主控裁决改用 `queue: single` 并写入静态契约。
- **M4 Wave 4.1 设计令牌编译器（`#115`，分支 `feat/115-gpui-theme-tokens`）已合入 `main`（squash `01fcdaf`）。** `scripts/sync-design-tokens.mjs` 从唯一真相源 `tokens.json` 同批编译三份产物（`design-system/soxu/tokens.css`、`apps/mobile-web/src/tokens.generated.css`、`crates/soxu-desktop/src/theme/tokens.rs`）；`--check` 对三者逐字节比对，漂移时点名文件并非零退出。`scripts/verify-design-system.mjs` 把 `tokens.rs` 列为必需文件并校验三产物与 `--check` 接线（只做存在性与接线，不用正则重算语义）。新增 `crates/soxu-desktop/src/lib.rs` 与 `theme/{mod.rs,tokens.rs}`，通过库目标公开常量消除 `dead_code`（未用 `allow` 压制）；本单**未引入** gpui/gpui-component 或任何第三方依赖，未改根 `Cargo.toml`、未实现桌面视图、未动移动端。
- **`wave-20261128` 双路已合入 `main` 并收口。** `#118` / PR `#120`（`0d1165e`，M4-W1b gpui 依赖接入与令牌消费层，主线 run `46058243076` 三平台全绿）与 `#119` / PR `#121`（`1cc9c3f`，M3 `#57-2` Worktree 只读恢复预览契约，PR run `46065749309` 全绿）两路 Worktree 已归档、本地与远端分支已回收。
- **M3 两份设计已合入 `main`。** `#57` 的显式 Init/Clone 与损坏恢复二次授权见 [仓库初始化、克隆与工作树恢复](../dev/git-init-clone-and-recovery.md)。`#58` 的轮次 Checkpoint 快照、先建 Safety Snapshot 再 Rewind 和文件级结构化提交见 [检查点、回退与结构化提交](../dev/git-checkpoint-rewind-commit.md)。
- **M6 前置契约（`#136` / `wave-m6-contract-20261128`）已交付契约 PR（分支 `feat/136-m6-contract`，基线 `13e784d`）。** `crates/soxu-protocol` 新增三组域契约：受管脚本（`scripts.rs`：`ManagedScriptEntry` 清单、`ScriptProgram`/`ScriptArgument` 受控程序与参数、`ScriptArgumentPolicy`、`ScriptWorkdirPolicy`、`ScriptEnvPolicy`、`ScriptCommand`/`ScriptCommandResult` 与 `ScriptLifecycleEvent`）、Schedules & Heartbeats（`schedules.rs`：cron/interval/heartbeat 节奏、有效期窗口、重试上限、幂等键、停用/恢复/删除/列出/立即触发，`ScheduleCommand` 与触发/结果事件）、受控 PTY（`pty.rs`：尺寸/工作目录/环境白名单策略，输出有界 16 KiB 分片 + 从 0 起严格递增序号 + `end_of_stream`，`PtyEvent`）；新增 `DaemonFeature::{ManagedScripts,Schedules,Heartbeats,ControlledPty}` 与缺省全关、未知令牌原样保留的 `DaemonFeatureSet`。**兼容边界**：`PROTOCOL_VERSION` 保持 `1`，只新增模块/类型/枚举变体；`soxu-daemon::dispatch_command` 对 `RpcCommand` 穷尽匹配且本单冻结该 crate，故全局 `RpcCommand` 与握手结构体不新增字段或变体，三组契约先以 `ScriptCommand`/`ScheduleCommand`/`PtyCommand` 域命令枚举成型，由后续三路实现 PR 1:1 转发到 `RpcCommand` 并接上能力协商入口。**验证**：`cargo test -p soxu-protocol --locked` 全绿（13 内联单测 + 7 Git 线缆 + 9 M6 契约）、`cargo clippy -p soxu-protocol --all-targets --locked -- -D warnings` 零告警、`cargo check --workspace --all-targets --locked` 通过（5m00s，含 gpui 依赖树）、增量 `scripts/check-all.ps1` 全绿。
- **`wave-m4-w2b-20261128` 轨道 B 已合入 `main`。** `#124` / PR `#125`（`365201b`）交付 GPUI 应用壳层底座；`#130` / PR `#131`（`1684e66`）交付 M5-B 760px 同步宽输入舱与权限/移交/统计圆环。
- **M5 Wave 进行中：`#129`（M5-A 时间线核心视图）已在独立 Worktree 落地（分支 `feat/129-m5-timeline`，基线 `80a9185`）。** 新增 `crates/soxu-desktop/src/timeline/**`（10 个子模块）：`<=8.3Hz` 合批节拍（120ms 量化、`StreamCadence`）、虚拟窗口/行高数学（`RowMetrics` 前缀和 + 上下占位 + 滚动锚定）、5 类工具卡（含 `400` 行 Diff 截断与「构建一次」快照）、审批卡（高危红线禁用「本会话允许」+ 默认焦点在拒绝 + 跨设备幂等消解）、提问卡（1-9 数字快选/多选/`44px` 热区）、检查点锚点与回退三选一、`LiveSteps` 默认折叠单行、`20px` 轮次导航轨（含刻度优先级与命中边界）、卡片内焦点不逃逸（复用冻结 `focus.rs` 的 `FocusLayer`/`FocusStack`）。`shell.rs` 仅新增 1 个字段、1 行构造与 1 行挂载（与 M5-B 共享，合流冲突由主控解决），`lib.rs` 仅新增模块声明。`cargo clippy -p soxu-desktop --all-targets --locked -- -D warnings` 与 `cargo test -p soxu-desktop --locked`（**112 项**）通过，`scripts/check-all.ps1` 增量门禁全绿。合流 M5-B（`#131`，`1684e663`）后中栏为「时间线在上、输入舱在下」，`lib.rs` 同时声明 `timeline` 与 `composer`，合流后测试增至 **177 项** 全绿。
- **`wave-m5c-20261128` 执行中。** `#133`（M5-C）在 `feat/133-m5-rightpanel` 落地右栏 Diff/Files、7 分区设置弹窗与提交/配对/回退/透视四模态（纯内存视图模型，渲染零 I/O）。已普通 merge `origin/main`（`dd26757`，M5-A 合入后的当前基线），与 `#129` 共用 `shell.rs` / `lib.rs` / 本看板的合流冲突已由本分支解析。
- 仓库已启用合并自动删支（`delete_branch_on_merge = true`）与 Worktree 回收。
- **参考项目与索引进度（已全部完成）**：
  - [x] 拉取参考项目至 `.refs/`：`codeg`（3,324 文件）、`padu`（1,157 文件）、`t3code`（上游 `pingdotgg/t3code`，快照 `f3e36337`，经 `gh-proxy.org` 镜像 FluxDown 下载）
  - [x] **t3code 认知边界（2026-11-28 用户决策）**：仓库过大，**不做全量 AOCI**；仅建 CodeGraph 本地图（541,919 节点 / 1,596,159 边，`--local-only`）+ 源码级参考，任务书按「无 AOCI、非 Git 根」声明，索引缺失时回退 `rg` + 源码阅读
  - [x] **AOCI 认知索引已全部原子入库**：`padu`（方案 A 全量 **1,086** 条）、`codeg`（方案 B 宏观核心 **177** 条）、`Soxu` 主仓（全量对齐）
  - [x] **CodeGraph 符号图已全部构建（`--local-only`）**：`padu`（17,171 节点 / 61,175 边）、`codeg`（84,541 节点 / 336,448 边）、`Soxu`（87 节点 / 129 边）

---


### 2.1 分阶段串并行开发顺序（Worktree 编排主线）

1. **M1 — 全量契约与守护进程底座**：
   - **Wave 1.1（单流契约 PR）**：冻结 `Cargo.toml` + `soxu-protocol`（覆盖 `SessionTarget` 无项目 `QuickChat` 与项目二级树、5 级状态桶、6 档权限与高危红线审批、`PendingUserInput`、`HandoffSelection`、11 项遥测 `SessionTelemetryStats`、跨端 `SoxuPreferences`、`afterSeq` 游标信封）。
   - **Wave 1.2（双路 Worktree 并行）**：Worktree A（`soxu-core`）实现状态桶聚合、7 代理能力协商与 `lost-controls` 回退、高危红线判定、草稿代次与队列提级；Worktree B（`soxu-daemon` + `soxu-cli`）实现本地持久化、WS 双向 RPC 与 `afterSeq` 增量追平、`#offer=` 与 6 位码配对鉴权。
2. **M2 — Magpie 感知与 7 大原生 CLI 流式驱动（率先跑通真实对话）**：
   - **双路 Worktree 并行**：Worktree A（`soxu-magpie`）实现双态只读拓扑、原生降级扫描与启动环境脱敏透视；Worktree B（`soxu-drivers`）实现 7 大 CLI 流式驱动、`Queue`/`Steer`/`Interrupt`、11 项遥测采集与本地历史 Resume/Fork 导入。
   - **合流接入**：将 `soxu-magpie` 与 `soxu-drivers` 挂入 `soxu-daemon` 与 `soxu doctor`，打通无项目/本地目录真实对话。
   - **Pi 原生控制（`#32`，已合入）**：通过原生 RPC 实现 Queue、Steer 和 Stop，并保持本机只读对话权限。Antigravity（`#26`）隔离只读 `QuickChat` 已提交 PR `#55` 审查。
3. **M3 — Git 隔离池、轮次检查点与结构化提交**：
   - **M3a（`#33`，已合入）**：通过本机 Git 只读获取工作树根、独立与共享 Git 目录、HEAD/分支及 `status --porcelain=v2 -z`。
   - **M3b（`#39` / PR `#41`，已合入 `7cea1c4`）**：只读项目身份已交付。
   - **M3c（`#42` / PR `#45`，已合入 `4c5d706`）**：提供 Worktree 只读注册清单，保留原始路径、locked/prunable 原因及 `Unavailable` HEAD 状态。
   - **M3d（`#46` / PR `#50`，已合入 `0d0b4d9`）**：交付 `soxu-git` 内四基准只读 Diff、精确已跟踪路径授权、有界元数据及单文件审阅。
   - **M3e（`#49` → `#51` → `#52`，设计见 `#47` / PR `#48`）**：`#49` / PR `#53` 已合入，终态为「已注册，待检出」。`#51` 在同一协调域核验固定提交，受控检出并保留失败禁用记录，已由 PR `#54` 合入。第三阶段由 `#56` / PR `#61` 实现宿主登记与 `direct` MCP 上下文准备；Worktree 只读原生会话联调已由 `#69` / PR `#73` 合入，显式受控 Init/Clone 已由 `#71` / PR `#84` 合入；`direct` MCP 运行时挂载待后续交付。详见 [Worktree 生命周期设计](../dev/git-worktree-lifecycle.md)。
   - **后续依赖**：受控创建和诊断恢复承接 Worktree 清单及身份模型。Checkpoint 基准 Diff 依赖快照模型，回退必须先留可恢复快照，提交执行必须经过结构化预检。公共契约单独排期，先冻结再接入跨模块实现。
   - **合流联动**：新建 Worktree 时联动 `soxu-magpie` 自动补齐 `direct` MCP（AOCI / CodeGraph）工作区上下文。
4. **M4 — 移动遥控 PWA 真机闭环 + GPUI 桌面底座（双轨 100% 正交并行）**：
   - **Wave 4.1（单流准备 PR，`#118` 进行中）**：在根 `Cargo.toml` 引入 `gpui` / `gpui-component` 并配置开发编译优化，扩展 `scripts/sync-design-tokens.mjs` 生成零漂移 Rust 主题常量并接入 `--check`。版本裁决：crates.io `gpui` 最新稳定版为 0.2.2，而 `gpui-component` 0.11.0 硬绑定 Zed gpui 0.3.x 线（以 `gpui-pre` 之名发行），经主控裁决采用 `gpui = { package = "gpui-pre", version = "=0.3.14" } + gpui-component 0.11.0`，避免同树双实现；`theme/gpui_colors.rs` 把 `tokens.rs` 颜色常量映射为 GPUI `rgb`/`rgba`/`Hsla` 并配 6 项单元测试（含负向漂移验证）。
   - **Wave 4.2（双轨正交并行）**：轨道 A（`apps/mobile-web` + `soxu-daemon` Web 伺服）去 Mock 接通真实 Daemon WS/`rust-embed`/扫码配对并完成 13 组视口验收；轨道 B（`soxu-desktop`，`#124` 进行中）搭建 GPUI 应用壳层底座：`main.rs` 经 `gpui-pre-platform =0.3.14`（同 ADR-012 快照线）挂载真实 GPUI App 与主窗口（标题/尺寸/最小尺寸按 MASTER，GUI 冒烟实测窗口标题 `Soxu`）、全局主题状态 `ThemeState`（明暗切换/跟随系统 + `observe_window_appearance`）、双开源字体预设与 `effective_code_family()`、key→文案 i18n 骨架（zh-CN 默认/热注册回落）、7 层焦点栈纯逻辑与四栏自适应断点策略（400/640/1024）及 `WorkbenchShell` 占位骨架，40 项单元测试全绿。
5. **M5 — GPUI 桌面核心视图 3 路并行**：
   - 按 `crates/soxu-desktop/src/` 独立子目录 3 路并行：A 路（虚拟对话流 `<=8.3Hz` 合批 + 5 类工具卡/审批卡/提问卡 + 20px 轮次导航轨）、B 路（760px 同步宽输入舱 + 纯图标权限与投递 + 可配模型移交 + 三色圆环与 11 项统计）、C 路（右栏 Diff/Files + 7 分区设置弹窗 + 提交/配对/回退/透视等核心模态框）。
6. **M6 — 受管脚本、受控 PTY、全局检索与自动化收口 3 路并行**：
   - 单流补充 PTY/Scripts/Schedules 小契约后 3 路并行：A 路（受管脚本 + `#050505` 多窗格受控 PTY 终端）、B 路（`Cmd+K` 五分区检索 + CodeGraph 符号补全 + 按需三步 Onboarding）、C 路（Schedules & Heartbeats 定时调度中心 + 50,000 行 Diff 压测与跨平台打包）。

---


## 3. 活跃工作区与智能调度策略

<a name="31-当前-pi--git-并行波次2026-11-25-北京时间盘点"></a>

### 3.1 Pi / Git 波次收口与工作区盘点

| Issue / 交付 | 已合入 PR | 主线提交 / CI | 工作区 |
| :--- | :--- | :--- | :--- |
| [#34](https://github.com/TanCan1998/Soxu/issues/34) 并行治理与 AGY 延期 | [#35](https://github.com/TanCan1998/Soxu/pull/35) | [`01f1b99`](https://github.com/TanCan1998/Soxu/actions/runs/45610093472) | 已归档 |
| [#32](https://github.com/TanCan1998/Soxu/issues/32) M2j Pi 原生纠偏 | [#37](https://github.com/TanCan1998/Soxu/pull/37) | [`a1ab5e4`](https://github.com/TanCan1998/Soxu/actions/runs/45611231881) | 已归档 |
| [#33](https://github.com/TanCan1998/Soxu/issues/33) M3a Git 只读探测 | [#36](https://github.com/TanCan1998/Soxu/pull/36) | [`404c307`](https://github.com/TanCan1998/Soxu/actions/runs/45613472814) | 已归档 |

三项 Issue 均已关闭，表中三个工作区均已归档，对应的本地和远端分支均已回收，三次合入后的 `main` CI 均通过。

`#38` 交接已由 PR `#40` 合入。`#42` 的 Worktree 清单已由 PR `#45` 合入 `main`（`4c5d706`）。`#43` 的只读 Diff 设计已由 PR `#44` 合入（`63acf15`）。`#47` 的 Worktree 受控创建与只读诊断设计已由 PR `#48` 合入（`12ea672`）。

| Issue | 工作区 / Agent | 写入范围与合入顺序 |
| :--- | :--- | :--- |
| [#51](https://github.com/TanCan1998/Soxu/issues/51) M3e 已注册 Worktree 的安全检出 | `feat/51-worktree-checkout` | `soxu-git` 检出接口与测试、crate README、本看板及 AOCI。Windows 保留目录身份拒绝，Linux 负责受控发布。已由 PR `#54` 合入 `main`。 |
| [#26](https://github.com/TanCan1998/Soxu/issues/26) Antigravity 隔离只读快聊 | `feat/26-agy-quickchat` | [PR #55](https://github.com/TanCan1998/Soxu/pull/55) 复验与远端 CI 通过，合入 `63882d1`，工作区已归档。 |
| [#56](https://github.com/TanCan1998/Soxu/issues/56) M3e 宿主 Worktree 接入 | `feat/56-m3e-host-worktree-wiring` | [PR #61](https://github.com/TanCan1998/Soxu/pull/61) 基于先前合入的 PR `#62` Diff 测试修复，复验与远端 CI 通过，合入 `0b0317b`，工作区已归档。 |
| Diff 同秒 OID 夹具修复 | `fix/diff-same-second-oid` | [PR #62](https://github.com/TanCan1998/Soxu/pull/62) 复验与远端 CI 通过，合入 `810b670`，工作区已归档。 |

以下为历史工作树分工与合入记录。

#### M5 Wave（进行中）

| Issue / 任务 | 分支 / 工作区 | Owned Paths |
| :--- | :--- | :--- |
| `#129` M5-A 虚拟时间线、工具/审批卡与轮次导航轨 | `feat/129-m5-timeline` / `feat-129-m5-timeline` | `crates/soxu-desktop/src/timeline/**`（新增）、`shell.rs`（仅 import + 单行挂载）、`lib.rs`（仅 module 声明）、`docs/ops/PROGRESS.md`、本分支 AOCI |

与 `#130`（M5-B 输入舱）并行：两路共用 `shell.rs` 挂载点，冲突由主控在合流时解决；各自使用检出内 `target/` 与 `CARGO_BUILD_JOBS=4`，不共用构建目录。

**参考与索引边界**：本轮复用 Padu（`.refs/padu`，`fbe97a3`）既有 AOCI（`aoci.code.txt` 直读 `transcript_view.rs` / `cadence-invariants.md` / `scrollbar.rs` 条目）与 CodeGraph（`codegraph explore --path <Padu 根>`），实际采用「虚拟列表 + 导航轨 + 120ms 提交节拍 + 尾行重测」结构；**未**移植 `bezel-gpui` 依赖、未用 `#[allow(dead_code)]`，导航轨宽度/刻度几何全部改由本仓令牌推导。参考索引未复制、未 init/scan/重建/维护；目标工作树无 `.codegraph`，按任务书回退到完整源码阅读。

#### M6-B Wave（进行中）：`#140` 命令面板、符号补全与三步 Onboarding

| Issue / 任务 | 分支 / 工作区 | Owned Paths |
| :--- | :--- | :--- |
| `#140` M6-B `Cmd+K` 五分区检索、符号补全与三步 Onboarding | `feat/140-m6-desktop-search` / `feat-140-m6-desktop-search` | `crates/soxu-desktop/src/search/**`、`crates/soxu-desktop/src/onboarding/**`（新增）、`shell.rs`（仅 import + 单行挂载）、`lib.rs`（仅 module 声明）、`docs/ops/PROGRESS.md`、本分支 AOCI |

**实现要点**：新增 `search/`（`model` 五分区与纯内存目录、`rank` 命中层级与排序、`cache` 90ms 防抖 + 24 条 LRU、`symbols` 内存符号目录与前缀补全、`keymap` 键位语义、`view` 薄渲染）与 `onboarding/`（三步状态机 + 卡片渲染）。全部为纯内存视图模型，渲染零 I/O，不调用 CodeGraph 或 daemon，也不新增协议类型。

**06 页条款对照**：五分区固定顺序 `Suggested → Sessions → Files → History → Commands`（`SearchSection::ALL` 与 `rank()` 双保险，分区不参与打分比较）；`90ms` 防抖与 `24` 条 LRU（`DEBOUNCE_MS` / `QUERY_CACHE_CAPACITY`）；前缀优先（完全相等 → 前缀 → 词首 → 子串，再比位置、标题长度、声明序）；每区最多 `8` 行；`Cmd/Ctrl+K` 打开幂等且模态锁定时拒绝夺焦；双段 `Esc`（有文字只清空并留焦，为空才关闭并还原打开前焦点层）；`↑↓`/`⇥` 只移动选中、不重算结果；分区头 `26px`、行高 `40 / 54 / 48`、输入区 `52px`、键位栏 `36px`、空态 `160px`、面板 `640 × ≤440`、`rounded(16)`；Onboarding `560px`（`92vw` 自适应）/ `p(20)` / `rounded(18)`，三步可跳过可完成，完成与跳过后均不再自动弹出。

**参考与索引边界**：本轮聚焦桌面检索与跨工作区导航。

**验证证据**：`cargo test -p soxu-desktop --all-targets --locked` **277 项全绿**（新增 24 项：分区顺序与排序、防抖窗口与 LRU 淘汰、双段 Esc、上下键不重算、分区跳转回绕、符号前缀过滤与选中回调、Onboarding 状态机与触发条件、几何常量对照）；`cargo clippy -p soxu-desktop --all-targets --locked -- -D warnings` 零告警；`cargo fmt --all -- --check` 干净；增量 `scripts/check-all.ps1` 7/7 全绿（未触前端，`design-system/soxu/preview.html` 未重新生成，L-024）。工具链实测 `rustc 1.99.1` / `node v26.13.1` / `pnpm 12.21.0`，`CARGO_TARGET_DIR` 为工作树内 `target/`。

#### M6-A Wave（审查中）：`#139` 受管脚本执行器与受控 PTY 宿主

| Issue / 任务 | 分支 / 工作区 | Owned Paths |
| :--- | :--- | :--- |
| `#139` M6-A daemon 受管脚本执行器 + 受控 PTY 宿主 | `feat/139-m6-daemon-scripts-pty` / `feat-139-m6-daemon-scripts-pty`（[PR #142](https://github.com/TanCan1998/Soxu/pull/142)） | `crates/soxu-daemon/src/{scripts,pty}/**`、`crates/soxu-daemon/tests/**`、`lib.rs`（仅 module 与导出）、`crates/soxu-daemon/Cargo.toml`（必要依赖）、`crates/soxu-daemon/README.md`、`docs/ops/PROGRESS.md`、本分支 AOCI |

**实现要点**：`scripts/`（`gate` 能力门控、`manifest` 对工作区脚本清单做只读校验、`runner` 直传参数派生 + 输出预算 + 进程树有界回收、`service` 1:1 命令入口）与 `pty/`（`mod` 会话上限/空闲回收/幂等关闭、`session` 输出泵与分片序号、`backend` 经 `portable-pty` 的 ConPTY/openpty 后端）。基线为 `142cc22`，已合流 M6-B（`edbe47b`）。

**传输层缺口（已如实登记）**：`soxu-protocol` 冻结范围内的 `RpcCommand` 无脚本/PTY 请求变体，`ClientHello` 也无能力声明字段，故本单不改协议、不在 `server.rs` 另起请求类型（§4.14 红线①），交付命令处理入口 `ScriptService::handle` / `PtyHost::handle`。接线所需最小加法契约（`RpcCommand::{Script,ControlledPty}` + `ClientHello.declared_features`）待独立契约 PR 补齐后直接调用既有入口。

**验证证据**：Windows `cargo test -p soxu-daemon --all-targets --locked` **65 项全绿**（新增 `tests/scripts_pty.rs` 15 项）、`cargo clippy -p soxu-daemon --all-targets --locked -- -D warnings` 零告警、`cargo fmt` 干净、增量 `check-all` 7/7 通过；合流后同两命令复跑仍全绿。WSL `Ubuntu-26.04`（实体 rust 1.99.1 / node 26.13.1，独立 `/root/.cache/soxu-139-m6a`）`clippy -D warnings` 与 `scripts_pty` **15 passed** 均通过，并真机暴露并修掉一处 Linux 独有 `unused_mut`（L-006/L-013）。工具链 `CARGO_TARGET_DIR` 为工作树内 `target/`，全程 `CARGO_BUILD_JOBS=4`。

**参考与索引边界**：t3code（`.refs/t3code`，`f3e36337`，无 AOCI）仅以 CodeGraph + 源码对照终端会话/分片的「有界缓冲 + 单调序号 + 终结片」组织。**未移植** TypeScript 实现，未复制/初始化/重建参考索引，目标工作树无 `.codegraph`。

#### 已收口波次 `wave-m3-next-20261126`（三路已全部合入 `main` 并归档）

| Issue / 任务 | 分支 / 工作区 | Owned Paths |
| :--- | :--- | :--- |
| 治理 | 独立工作树 | 指令、进度与本分支认知资产 |
| `#64` M3 公共契约前置 PR | `feat/64-m3-git-ops-protocol` / 已归档 | `soxu-protocol` 新增 `git_ops.rs`、错误处理、RPC、Event 与测试，`soxu-daemon/src/state.rs` 的 `Unsupported` 占位、AOCI |
| `#65` M3 轮次 Checkpoint 私有索引快照与覆盖清单底座 | `feat/65-git-checkpoint-foundation` / 已归档 | `soxu-git/src/checkpoint*`、`soxu-git/src/lib.rs` 仅新增导出、`soxu-git/tests/checkpoint.rs`、`soxu-git/README.md`、AOCI |

三路已按 **`#63` → `#64` → `#65`** 顺序合入：`#63` / PR `#66`（`02daacf`）、`#64` / PR `#67`（`5225eca`）、`#65` / PR `#68`（`21cf871`），三次合入的远端 CI 均通过，三个工作区均已归档、本地与远端分支已回收。三路业务写入范围正交，AOCI 按分支维护并由主控在合流后重新对齐。

#### 已收口波次 `wave-m3-next2-20261126`（三路已全部合入 `main` 并归档）

| Issue / 任务 | 分支 / 工作区 | 合入 PR / 提交 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#69` Worktree 原生只读会话联调与看板刷新 | `feat/69-worktree-native-session-wiring` / 已归档 | PR `#73` / `88417b3` | `soxu-daemon/src/state/native.rs`、`soxu-daemon/src/state/worktrees.rs`、`soxu-daemon/tests/worktree_lifecycle.rs`、本看板、AOCI |
| `#70` M3 固定端点 Diff | `feat/70-git-fixed-endpoint-diff` / 已归档 | PR `#72` / `d3afda4` | `soxu-git` 固定端点 Diff 实现与测试、crate README、AOCI |
| `#71` M3 显式仓库创建 | `feat/71-git-repository-create` / 已归档 | PR `#84` / `2f47c82` | `soxu-git` 受控 Init/Clone 与测试、crate README、AOCI |

三路均通过远端 CI 合入 `main`，工作区已归档、本地与远端分支已回收。`#69` 的 WSL `Ubuntu-26.04` 真机收尾验证（Rust `1.99.1`、独立 `CARGO_TARGET_DIR`）记录在 3.2 节；其原生二进制与相关原生测试未在本轮门禁中复跑，仍列为待办。

#### 已收口波次：CI 抗压（`#83` / PR `#85`、`#86` / PR `#87`、`#90` / PR `#91`、`#94` / PR `#95` 已合入，`#88` 已合入 `50fb201f`）

| Issue / 任务 | 分支 / 工作区 | 状态 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#83` / PR `#85` CI-A 变更范围门禁与发布契约 | `feat/83-ci-a-strict-gate` / 已归档 | 已合入 `a86024e`，工作区已归档 | `.github/workflows/ci.yml`、`scripts/verify-ci-gate.ps1`、`scripts/test-ci-gate.ps1`、AOCI |
| `#86` / PR `#87` CI-B 范围检测、Cargo Metadata 与测试计划 | `feat/86-ci-b-change-scope` / 已归档 | 已锁候选 `62c346f` 合入 `8c01a533`，工作区已归档 | `scripts/detect-check-scope.ps1`、`scripts/test-check-scope.ps1`、`scripts/check-all.ps1`、`scripts/verify-ci-gate.ps1`、`scripts/test-ci-gate.ps1`、`ci.yml` 检测器接线、本看板、AOCI |
| `#88` / PR `#89` CI-C 三平台动态矩阵与逐平台验收证据 | `feat/88-ci-c-platform-matrix` / 已归档 | 多轮补审完成，已依次合入 `#90`/`#94`/`#96`/`#98`/`#100`/`#103`/`#105` 各轮新 `main`（至 `061c4f25`）；本地固定候选待主控独立验收，三平台与独立 Intel run 待推送后补齐（run `45914578287`、治理 run `45929401718`、run `45934505956`、run `45976349619` 失败证据均保留） | `.github/workflows/ci.yml` 矩阵与证据接线、`scripts/detect-check-scope.ps1` 平台/Intel 判据、`scripts/verify-ci-gate.ps1` 计划契约与证据对账、`scripts/collect-ci-evidence.ps1`、`scripts/test-check-scope.ps1`、`scripts/test-ci-gate.ps1`、`scripts/check-all.ps1` 接线、本看板、AOCI |

#### 已合入热修复：原生平台矩阵冻结源码（`#90`）

| Issue / 任务 | 分支 / 工作区 | 状态 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#90` / PR `#91` 原生矩阵冻结源码热修复 | `fix/native-matrix-blockers` / 已归档 | 已 squash 合入 `main`（`354fbd7b`），主线 run `45926704994` attempt 1 completed/success；工作区已 archive，本地分支因 squash 后非祖先而保留（未强删），残余目录保留 | `soxu-git/src/repository_create/platform.rs`（最小条件编译/告警修正）、`soxu-git/tests/diff.rs`（夹具隔离、有界维护回归）、本看板、`LESSONS.md`、本分支 AOCI |

#### 已合入热修复：Darwin Daemon 测试导入（`#94`）

| Issue / 任务 | 分支 / 工作区 | 状态 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#94` / PR `#95` Darwin Daemon 测试导入热修复 | `fix/94-daemon-darwin-test-imports` / 已归档 | 已锁 `fb0da0fb` 由 PR `#95` 合入 `main`（`32e01097`），合入树 `4a21ba34` 与受审树一致；PR run `45932340468` success，main run `45932680368` 为放行依据；Darwin 原生回退证据仍待 `#88` 合流后的真实 `macos-15` Runner 补齐 | `crates/soxu-daemon/tests/worktree_lifecycle.rs`（最小平台导入）、本看板、`LESSONS.md` 的 `L-013`、本分支 AOCI |

`#89` head `3db8969` 的 run `45929401718`（attempt 1，Darwin job `140278345298`）在 `Run Clippy` 报 `crates/soxu-daemon/tests/worktree_lifecycle.rs` 三处 `unused import`：`state::WorktreeAdmissionRequest`、`soxu_git::GitProbe`、`WORKTREE_CONTEXT_FILE`，测试步骤 skipped（证据记录为 `build_failed`，并非测试失败或原生通过）。三个符号的**全部**使用点只落在 `#[cfg(windows)]` 的系统拒绝用例与 `#[cfg(target_os = "linux")]` 的 `linux` 模块内，macOS 编译面一处也没有。修复保持最小：把三者从顶层无条件 `use` 移出，改为与用例同口径的 `#[cfg(any(windows, target_os = "linux"))]` 单条导入，测试体、断言、`Unsupported`/`UnsupportedFilesystem` 与权限边界一字未改，未加 `#[allow]`、未删用例、未屏蔽任何测试目标。主控独立复核：Windows 范围门禁 `62.63s`、Rust `41/0/3`、专项 5；WSL `20.94s`、专项 6；Darwin 以同范围非 Daemon 交叉 Clippy 复现并验证（修复前 `exit 101` 15.58s → 修复后 `exit 0` 8.80s），全仓 Darwin 原生待新矩阵。主控独立复核：Windows 范围门禁 `75.57s`、`worktree_lifecycle` `27/0/3`（工作树专项 `3` 通过）；WSL 全 `workspace --all-targets` Clippy + 专项 `8` 通过 `67.78s`；测试源码 SHA-256 `47e4235afb4c34269794b734c5e33951feb2416b4996017ea61c61c32dbcf9c1`；覆盖口径为**两个无条件 + 六个 Linux 用例**（不是三 + 五）。

#### 已合入热修复：Magpie 测试导入（`#96`）

| Issue / 任务 | 分支 / 工作区 | 状态 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#96` / PR `#97` Magpie 测试导入热修复 | 已归档（已归档） | 已锁 `04c6283` 由 PR `#97` 合入 `main`（`e6ea5ba8`），受审/CI 检出/合入三棵树均为 `c71a74f9`；审核 run `45937478475` 通过，main run `45937841659` success；归档后不在活跃列表、代理 closed、Git Worktree 注册与目录已移除，本地 squash 分支保留 | `crates/soxu-magpie/tests/worktree_context.rs`（最小平台导入）、本看板、`LESSONS.md`、本分支 AOCI |

`#89` head `df2849aa` 的 run `45934505956`（attempt 1，检出 `fc5d9034`，Darwin job `140294571285`）在 `macos-15` ARM64 的 `Run Clippy` 报 `crates/soxu-magpie/tests/worktree_context.rs` 两项 `unused import`：`WORKTREE_CONTEXT_FILE` 与 `WorktreeContextServer`，测试步骤 skipped（证据为构建失败，既不计为测试失败，也不构成 Darwin 原生通过）。两者使用点全部落在 `#[cfg(any(windows, target_os = "linux"))]` 的三个用例内（`WORKTREE_CONTEXT_FILE` 三处、`WorktreeContextServer` 三处），macOS 编译面零使用点。修复保持最小：从顶层无条件 `use` 移出，改为同口径 `#[cfg(any(windows, target_os = "linux"))]` 单条导入，测试体与断言一字未改，可在 Darwin 编译的 `native_and_shared_routes_do_not_create_assets` 与 `rejects_a_link_in_the_authorized_directory_chain` 保持无条件，未加 `#[allow]`、未删用例、未屏蔽任何测试目标。

#### 已合入热修复：Darwin 原生资产集测临时根（`#98`）

| Issue / 任务 | 分支 / 工作区 | 状态 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#98` 原生资产集测临时根修正 | `fix/98-native-asset-fixture-root` / 已归档 | 已合入 `main`（`7cccd0d6`），main run `45948364426` success；不改生产 Guard、CI 与公共契约 | 测试自建夹具根：`soxu-daemon/tests/{native_assets,rpc_ws_e2e}.rs` 与新增 `soxu-daemon/tests/common/mod.rs`、`soxu-daemon/src/state/worktrees.rs` 的 `#[cfg(test)]` 用例、`soxu-drivers/tests/native.rs::Scratch`、`soxu-git/tests/repository_create.rs::Fixture`、`soxu-git/src/repository_create/{checkout,publish}.rs` 的 `#[cfg(test)]` 子模块、`soxu-magpie/tests/worktree_context.rs::Fixture`、本看板、`LESSONS.md` 的 `L-018`、本分支 AOCI |

`#89` run `45940068623`（attempt 1，`macos-15` ARM64，job `140312147432`）在 `soxu-daemon --test native_assets` 出现 1 通过 / 5 失败，测试退出码 `101`，失败点全在 `NativeAssetGuard::new` → `checked_directory` 报「目录或祖先不是普通目录」。根因为**测试自建夹具根取自未规范化的系统临时目录**：守卫按设计拒绝任何含符号链接的祖先，于是正向构造先被拒绝，负向断言根本没有到达被测分支（同套件唯一“通过”的 `rejects_relative_escape_duplicate_empty_and_oversized_declarations` 属此类未到分支的伪通过）。修复只把测试自己创建的夹具根、以及 `src/*/#[cfg(test)]` 内的临时根改为取自规范化真实路径，再由同一真实根派生资产、启动目录与每次重验目标；有意构造的资产链接、祖先链接、junction、目录替换、路径逃逸一律原样交给被测函数。

同一根因在 `TMPDIR` 指向受控 symlink 时于 Linux 全量复现，落到 7 个测试目标：`soxu-daemon --lib`（1 失败）、`soxu-daemon --test native_assets`（5 失败）、`soxu-daemon --test rpc_ws_e2e`（2 失败）、`soxu-drivers --test native`（1 失败）、`soxu-git --lib`（5 失败）、`soxu-git --test repository_create`（27 失败）、`soxu-magpie --test worktree_context`（5 失败）。`soxu-daemon --test rpc_ws_e2e` 的两项只是 Codex 守卫用例（`spawn_guarded_daemon` 与两个 `native_asset_guard_rechecks_*`）：AGY 用例在别名条件下本来就通过，因为私有 guard 分支经 `antigravity::quick_chat_directory(guard, chat_id)` 直接取 guard 根下的 `quick-chats`，不经过 `runtime.quick_chat_root`，故 `spawn_antigravity_daemon` 保持原样零改动。

#### 已收口热修复：Darwin 非法字节路径夹具（`#100`，同因三处合并处理）

| Issue / 任务 | 分支 / 工作区 | 状态 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#100` Darwin 非法字节路径夹具门控 | `fix/100-darwin-raw-path-test` / 已归档 | 已按锁 SHA `8565fb8` 合入 `main` `83388ec3a85efc6cd06b18831276ceaad923aaef`（PR `#102`，run `45961069623` `success`），Issue `#100` 已 CLOSED；主控最终独立复验 Windows `106.14s`、Darwin 交叉排除 `soxu-daemon` `0.73s`、WSL 全仓 `22.38s` 均 `exit 0` 且复验前后哈希稳定 | `crates/soxu-git/tests/{diff,probe,worktrees}.rs`（仅最小平台门控与用例改名）、本看板、`LESSONS.md` 的 `L-019`/`L-020`、本分支 AOCI |

`#89` head `b8ca5fcd` 的 run `45951887087`（`macos-15` ARM64）在 `crates/soxu-git/tests/diff.rs::unix_preserves_raw_linebreak_name_and_refuses_a_replaced_symlink` 的 `fs::write` 报 `EILSEQ`（Illegal byte sequence）：夹具文件名 `line\nbyte\xff` 含非法 UTF-8 字节。已证明的只是**当前 `macos-15` Runner 所用文件系统对该夹具返回 `EILSEQ`**，不推断 Darwin 或其他文件系统的整体能力；Linux 是**本项目明确验证支持**原始字节路径语义的运行面。原 `#[cfg(unix)]` 把 Darwin 误纳入编译面。

修复保持最小：三处用例统一改为 `#[cfg(target_os = "linux")]`，沿用仓库具体目标门控惯例（`checkpoint.rs::linux_rejects_links_fifos_nested_repositories_and_preserves_raw_path_bytes`、`repository_create.rs` 的 `#[cfg(target_os = "linux")]`），并同步改名以免误称 Unix 通用：`diff.rs::linux_preserves_raw_linebreak_name_and_refuses_a_replaced_symlink`、`probe.rs::linux_preserves_non_utf8_and_newline_repository_paths`、`worktrees.rs::native_linux_newline_and_non_utf8_worktree_paths_remain_lossless`。测试体、断言、`Fixture` 夹具与生产实现一字未改，未加 `#[allow]`、未删用例、未屏蔽文件或测试目标；Linux 仍真实执行三处原始字节断言，Windows 仍不编译这三处。

**同因定向扫描（仅报告未越权修改）**：全仓 Rust 测试内 `from_bytes`/`from_vec` 与非法字节名命中分两类。① 建盘夹具：三处已纳入本 PR；另 `tests/checkpoint.rs::linux_rejects_links_fifos_nested_repositories_and_preserves_raw_path_bytes`（`fs::write` 写 `raw-\xff`）本就在 `#[cfg(target_os = "linux")]` 内，无需改动。② 纯内存字节解析、不创建非法字节文件名：`tests/status.rs` 的状态输出解析、`tests/worktrees.rs` 的 worktree 清单解析、`tests/diff.rs` 的 `old\xff` 文件**内容**与 `#[cfg(windows)]` 用例的 `b"invalid\xff"` 内存路径入参，均保持跨平台编译与执行。`crates/**` 内再无其他建盘非法字节夹具。

**CI 影响与后续**：`cargo test --workspace --locked` 不带 `--no-fail-fast`，目标顺序为 `checkpoint` → `diff` → `fixed_diff` → `probe` → … → `worktrees`（本机 Linux 全量日志实测），故 `diff` 先行失败会掩盖后两处。三处建盘夹具已一并改为 Linux 白名单；其中 `probe.rs` / `worktrees.rs` 在 Darwin 上的 `EILSEQ` 属**同因推断**（同一非法字节文件名建盘前提），本轮未在 macOS 原生复现，真实结论待 `#88` 原生重跑。`#100` 已按锁 SHA 合入 `main` `83388ec`（run `45961069623` `success`）。同次 Linux 快照的 `maintenance.lock` 线索由主控拆为独立 `#103`，并已用 trace2 正负对照取得实际派生证据（见下节），已随 PR `#104` 合入 `main` `0950c34`（run `45970384111` `success`）；`#100` / PR `#102` 与 `#103` / PR `#104` 均已合入，由 `#88` 在合流后重跑三平台及 Intel 入口，仍不把该快照当成可被忽略的抖动。

#### 已合入热修复：仓库创建夹具后台维护（`#103`）

| Issue / 任务 | 分支 / 工作区 | 状态 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#103` / PR `#104` 仓库创建夹具后台维护 | `fix/repository-fixture-maintenance` / 已归档 | 已锁 `eb39be3` 由 PR `#104` 合入 `main` `0950c342`，合入树与已审树同为 `0d444d92`；PR run `45967378514` 通过，main run `45970384111` success | `crates/soxu-git/tests/repository_create.rs`（仅夹具命令构造与直接回归）、本看板、`LESSONS.md` 的 `L-014`、本分支 AOCI（禁 `.aoci/config.json`） |

`#89` head `b8ca5fcd` 的 run `45951887087`（Linux job `140349512352`）在 `crates/soxu-git/tests/repository_create.rs::clone_records_authorized_source_without_temporary_path` 失败，主控解析日志得 left/after 与 right/before 唯一差异为 `.git/objects/maintenance.lock`（before 有、after 无）。该差异只是已观察证据；本轮改用 trace2 正负对照取实际派生链，不凭锁文件名宣称完整定因，也不把该文件当成可过滤的快照噪音。

**缺口与修法**：该文件的 `git()` / `git_stdout()` 原先只经一个命令构造点，但没有生产只读入口（`probe.rs`、`repository_create/sandbox.rs`、`checkpoint/git.rs`）已有的维护守卫。现把构造点收敛为 `git_command(directory, extra_args)`，在用户配置之后追加 `-c maintenance.auto=false -c gc.auto=0`；`git()` 与全部辅助调用都经它，所有调用点一并受保护，`extra_args` 追加在守卫之后只供回归显式反向启用。生产源码、CI、公共依赖、协议与其它测试文件零改动；现有测试体、源快照断言与安全断言一字未改，不新增过滤/忽略或 `#[allow]`。

**回归**：`fixture_commits_never_start_background_maintenance` 用 `GIT_TRACE2_EVENT` 直接断言行为——受测提交必须写出 trace2 且 `child_start` 中无维护子进程；正向对照只把 `maintenance.auto` 翻成 `true`（`gc.auto` 仍为 `0`）并显式 `maintenance.autoDetach=false` / `gc.autoDetach=false`，必须同时观察到子进程启动、无 `--detach`、以及同 `sid` + 同 `child_id` 的 `child_exit`。观察路径 `stdin`/`stdout`/`stderr` 全 `Stdio::null()`，等待为 `spawn` + `try_wait` + `60s` 截止 + `kill` + `10s` 回收窗口，成功/非零退出/超时/观察异常/回收未确认五态可区分，失败信息只输出脱敏布尔摘要，不转储原始 trace2，超时只承诺回收直接子进程。trace 文件写在夹具自建的真实根内，不复用系统临时目录的裸文件；另有同号不同 `sid` 的合成负例钉住绑定判据。

#### 已收口热修复：只读探测夹具后台维护（`#105` / PR `#106`，已合入 `061c4f25`）

| Issue / 任务 | 分支 / 工作区 | 状态 | Owned Paths |
| :--- | :--- | :--- | :--- |
| `#105` 只读探测夹具后台维护 | `fix/105-probe-fixture-maintenance` / 工作树 `19r49pwc` | 本地冻结候选待主控独立验收（基线 `0950c34`，即 `0950c342c6c773efaf5a5937945b895e89a3794d`，对应 run `45970384111` `success`）；不 push、不建 PR、不合入，`#88` 保持冻结 | `crates/soxu-git/tests/{probe,fixed_diff,project,worktrees}.rs`（仅夹具 Git 构造点守卫 + `probe.rs` 有界 trace2 回归）、本看板、`LESSONS.md` 的 `L-014`、本分支 AOCI（禁 `.aoci/config.json`） |

`PR #89` run `45976349619` attempt 1（head `32969a0`、实际检出 `b724235`、`macos-15` ARM64 job `140429021160`、实际 Git `2.56.1`）`cargo test --workspace --locked` `exit 101`，`soxu-git --test probe` 为 `6/2/0`，失败为 `accepts_sha256_repositories`（`probe.rs:444`）与 `detects_unborn_attached_and_detached_without_writing`（`probe.rs:163`）。两份快照分别 28 比 27 个文件，`left_only` 均为 `.git/objects/maintenance.lock`，`right_only` 与共同文件内容差异为空。`probe.rs` 的 `file_bytes` 只比较**文件集合与字节**、不含目录 mtime，所以该快照只能证明文件集合差异；派生链改用本轮 trace2 对照取证，**不把该历史 run 说成已追踪到后台进程**。

**缺口与修法**：`probe.rs::Fixture::run` 只有配置隔离，缺生产只读入口的 `-c maintenance.auto=false -c gc.auto=0`。现收敛为唯一构造点 `Fixture::command(directory, guard_overrides)`：守卫追加在既有 `-c` 之后，`guard_overrides` 再追加于守卫之后，`run` 与提交流程 `commit_command` 都经它，`commit` 与回归共用同一提交命令形状。同因扩围经主控裁决限于「自身先提交、又对整根（含 `.git`）做零写入断言、构造点确实缺守卫」的四处（含本文件）：`fixed_diff.rs::command`、`project.rs::Fixture::run`、`worktrees.rs::Fixture::run` 各只加两行守卫，不改夹具体、断言与用例名。盘查未改：`checkpoint.rs` 仅定点观测 `.git/HEAD`、`index`、`logs/*`、`note.txt`（非全树），`worktree_checkout.rs`、`worktree_lifecycle.rs`、`status.rs` 无整树零写入断言，`diff.rs`（`#103`）与 `repository_create.rs`（`#104`）已有同源守卫；`worktrees.rs::branch_validation_matches_native_git_check_ref_format` 的直连 `check-ref-format` 只校验 ref 字符串、不打开仓库不写对象，登记不改。生产实现、CI、依赖、`AGENTS.md`、`.aoci/config.json` 与其它测试文件零改动。

**回归**：`probe.rs::fixture_commits_never_start_background_maintenance` 用 `GIT_TRACE2_EVENT` 直接断言受测提交写出 trace2 且不派生维护子进程；正向对照走同一条提交路径，只把 `maintenance.auto` 翻成 `true`（`gc.auto` 仍为 `0`）并加 `maintenance.autoDetach=false` / `gc.autoDetach=false`，必须同时看到子进程启动、无 `--detach`、同 `sid` + 同 `child_id` 的 `child_exit`。观察进程三流全 `Stdio::null()`，等待为 `spawn` + `try_wait` + `60s` 截止 + `kill` + `10s` 回收窗口，五态可区分，失败只输出脱敏布尔摘要；trace 写在夹具自建真实根内（名字独占唯一，不预删），另有同号不同 `sid` 的合成负例钉住绑定判据。本轮实测坑：Windows 上 `Fixture::new` 的 `canonicalize` 根带 `\\?\` 前缀，Git 的 trace2 目标会静默不写该路径（表现为 `written=false`），若读成“未派生”就是空断言；去掉前缀时保留绝对路径（UNC 降为 `\\server\share`）后取证成功，并写入 `LESSONS.md` 的 `L-014`。

**参考复用与边界**：Padu `.refs/padu`（固定 `fbe97a38e0a1fea8a9a386bda5f969f1f0bc6d02`）；AOCI 走 `aoci.exe --repo <Padu 根> mcp` 的 UTF-8 stdio（首包 `initialize` id 1、`notifications/initialized`、按实际 `tools/list` 调 `aoci_get_entries`），取到 `command_env.rs` 条目（`A:command, child_search_path, ensure_job_object_for_process_tree, capture_shell_environment`）；CodeGraph 用 `codegraph explore --path <Padu 根> "command_env output spawn"` 定位 `command`/`plain_command`/`spawn`/`output` 及依赖面。采用：子进程构造点集中（`plain_command` → `command` 分层、调用方覆盖追加在后）与 I/O 归属集中；不移植产品特定的 Windows Job Object、`CREATE_NO_WINDOW` 与登录/交互式 shell 环境探测。参考索引未复制、未 init/scan/重建/维护。

#### 已收口波次 `wave-m4-w1a-20261128`（M4 Wave 4.1 令牌编译器）

| Issue / 任务 | 分支 / 工作区 | Owned Paths |
| :--- | :--- | :--- |
| `#115` 设计令牌编译为 Rust 主题常量并纳入零漂移校验 | `feat/115-gpui-theme-tokens` / 已归档 | `scripts/sync-design-tokens.mjs`、`scripts/verify-design-system.mjs`、`crates/soxu-desktop/src/{lib.rs,theme/**}`（必要时 `main.rs`、crate `Cargo.toml`，不得新增依赖）、本看板、AOCI |

参考 Padu（`fbe97a38`）的 `scripts/generate-themes.ts` 三产物 `targets` + `--check` 逐文件比对组织方式；因其 `theme_palette.rs` 依赖 `bezel-gpui` 0.3.21 且用 `#[allow(dead_code)]`，本单不照搬 API/版本，改为零依赖常量 + 库目标公开导出。验收边界：`tokens.rs` 只是常量底座，GPUI 主题结构与 7 层焦点栈待 Wave 4.2 接入。

#### 进行中波次 `wave-m4-w2b-20261128`（M4 Wave 4.2 轨道 B：GPUI 应用壳层底座，`#124`）

| Issue / 任务 | 分支 / 工作区 | Owned Paths |
| :--- | :--- | :--- |
| `#124` GPUI 应用壳层与主题/字体/i18n/焦点栈底座 | `feat/124-desktop-shell` / 工作树 `19r49pwc` | `crates/soxu-desktop/**`（含其 `Cargo.toml`）、`docs/ops/PROGRESS.md`、本分支 AOCI；同因扩围（主控已裁决）：根 `Cargo.toml` 的 `[workspace.dependencies]` 追加 `gpui-pre-platform = "=0.3.14"` 单行 + `Cargo.lock` 同步 |

实现切片：`main.rs` 经 `gpui_platform::application()` 挂载真实 GPUI App（窗口 `Soxu` / `1120×720` / 最小 `360×480`，几何常量由编译期 `const` 断言锚定令牌断点）；`theme/theme_state.rs` 全局主题状态（Dark/Light/System + `observe_window_appearance` 跟随系统）；`font.rs` 双 OFL 字体预设 + `effective_code_family()` 联动契约；`i18n.rs` key→文案骨架（zh-CN 默认、热注册、zh-CN 不可覆盖、缺失回落）；`focus.rs` 7 层焦点栈纯逻辑（单一激活层/模态锁定/Esc 消费）；`layout.rs` 400/640/1024 断点与四栏策略；`shell.rs` `WorkbenchShell` 四栏占位骨架（零 I/O 渲染）。40 项单测全绿；依赖边界：新增 `gpui-pre-platform =0.3.14` 为 gpui-pre 快照线官方入口 crate（`Cargo.lock` 净新增其传递依赖闭包，`cargo verify-project` 与 `--locked` 全链验证通过）。

#### 进行中波次 `wave-m5b-20261128`（M5-B：760px 同步宽输入舱、权限/移交与统计圆环，`#130`）

| Issue / 任务 | 分支 / 工作树 | Owned Paths |
| :--- | :--- | :--- |
| `#130` M5-B 同步宽输入舱、纯图标权限与 `@agent` 移交、三色圆环与 11 项遥测 | `feat/130-m5-composer` / `19r49pwc` | `crates/soxu-desktop/src/composer/**`（新增）、`shell.rs`（仅 import + 单行组件挂载）、`lib.rs`（仅 module 声明与导出）、`docs/ops/PROGRESS.md`、本分支 AOCI（禁改 `.aoci/config.json`） |

设计权威为 `design-system/soxu/pages/02-composer-and-handoff.md` 与 `pages/07-settings-fonts-and-motion.md`；本单一字未改设计文件，未重新生成 `preview.html`（L-024）。

实现切片（`crates/soxu-desktop/src/composer/`，全部为纯内存视图模型，渲染零 I/O、零子进程）：

- `metrics.rs`：760px 同步宽几何。`synchronized_content_width` 是对话流与输入舱的**唯一取值入口**（`canvas_column_width − 2×16px` 后钳制到 `COMPOSER_MAX_WIDTH_PX`），只消费 `LayoutPlan` 的 `Docked/Drawer/Hidden` 形态与真实栏宽，不重算断点；编译期断言 `composerMaxWidth == transcriptMaxWidth == 760`。
- `permission.rs`：6 档纯图标权限状态机（`plan / read-only / ask / auto-edit / full-access / turbo`），按 Agent 能力子集循环（`Alt+P`）、不支持档位回退到 `ask` 并报告 `Fallback`，非 Emoji 几何占位图标 + 中文 `aria`/`hint` 文案。
- `handoff.rs`：`@agent` 移交胶囊与三枚范围微开关（3 轮摘要 / 未提交 Diff 路径计数 / 新建 Worktree），选型复用 `HandoffSelection` 与 `HandoffScopeOptions` 默认契约，产出 `ComposerChip{kind: Handoff}`。
- `keys.rs`：Enter / Shift+Enter / `Ctrl+Enter` / `Ctrl+Shift+Enter` / `Alt+Enter` 与 IME 组合门控。裁决顺序固定为「IME → 非 Enter → Shift+Enter → Preparing 拦截 → 修饰键 → 裸 Enter」，IME 组合期任何 Enter 都不提交也不换行。
- `stats.rs`：三色圆环（绿 `<65%` / 琥珀 `65–88%` / 绯红 `>=88%`，12 点钟顺时针弧线几何可单测）+ 11 项遥测（8 行主表 + 3 行「更多统计」）+ 零值空态；所有遥测文本禁止 `·` 分隔符。
- `chips.rs`：上下文芯片集合（同类型同引用去重、按 id 移除）、`+` 菜单 8 项（5 上下文引用 + 3 快捷指令）、`/` 命令纯内存过滤（前缀优先、最多 8 行、无 I/O）。
- `changes.rs`：变更摘要浮药丸 `[N 个文件已更改 +A -D]` 与进程内动作槽 `ActionSink`；点击映射到 `FocusLayer::ReviewDiff`。
- `mod.rs`：`ComposerState` 组合模型 + `render`/`render_for_window` 落图（`surface.composer` `#212121`、`22px` 圆角、`1px` 常态描边、`44px` 最小输入高度、页脚 `1px` hairline + 圆环/费用/速率读数）。

验证证据：`scripts/mise-doctor.ps1` 实测 rust `1.99.1` / node `26.13.1` / pnpm `12.21.0`、`CARGO_TARGET_DIR` 为工作树内 `target/`；`cargo check/clippy -p soxu-desktop --all-targets --locked`（`-D warnings`）通过；`cargo test -p soxu-desktop --all-targets --locked` `104 passed / 0 failed`（其中新增输入舱单测 33 项）；`cargo fmt --all -- --check` 通过；`pwsh -NoProfile -File scripts/check-all.ps1`（增量）7 步全部通过或按计划跳过。AOCI 完整认知链在本轮被宿主截断（chunk 1/6），按 `L-004` 停链后仅做 source-bound 工程与收尾维护。参考边界：本工作树未检出 `.refs/`，参考仅读取主检出可读根 `.refs/padu`（`fbe97a38`）的输入舱/统计结构，未复制、未 `init`/`scan`/重建参考索引，也未照搬其依赖或 lint 压制。

#### 进行中波次 `wave-m5c-20261128`（M5-C：右栏 Diff/Files、7 分区设置与核心模态，`#133`）

| Issue / 任务 | 分支 / 工作树 | Owned Paths |
| :--- | :--- | :--- |
| `#133` M5-C 右栏 Diff/Files、7 分区设置与提交/配对/回退/透视模态 | `feat/133-m5-rightpanel` / `19r49pwc` | `crates/soxu-desktop/src/right_panel/**`、`settings/**`、`modals/**`（新增）、`shell.rs`（仅 import + 单行组件挂载）、`lib.rs`（仅 module 声明与导出）、本看板、本分支 AOCI（禁改 `.aoci/config.json`） |

设计权威为 `design-system/soxu/pages/01-desktop-workbench.md` §4/§6、`pages/04-magpie-and-cli-inspector.md` §5.2、`pages/06-modals-onboarding-and-automation.md` §3/§5、`pages/07-settings-fonts-and-motion.md` §二/§三/§七；本单一字未改设计文件，未重新生成 `preview.html`（L-024）。

实现切片（全部纯内存视图模型，渲染零 I/O、零子进程）：

- `right_panel/diff.rs`：归一化 unified diff 解析。文件头剔除、`@@ -a,b +c,d @@` 重置双侧游标、`+`/`-`/上下文分别只占新侧/旧侧/双侧行号；**行号槽右对齐**（`format_gutter`：`{:>4}` 定宽数字，空号位同宽空格）；**400 行截断**（`MAX_DIFF_LINES = 400`，超限置 `truncated` 并给「差异过长，仅显示前 400 行」提示）；结尾空上下文行回收。
- `right_panel/files.rs`：文件清单快照（归一化→去重→升序）与 `/` 大小写不敏感过滤；`path:line[:col]` 位置后缀剥离、反斜杠统一、`..` 越界一律拒绝（纯词法，不探测文件系统）。
- `right_panel/mod.rs`：四页签（变更对比/文件树/脚本/终端，页签头 `44px` 取 `TOUCH_HIT_MIN_PX`）、Diff 工具栏（基准 `未提交改动`/`对比 <baseRef>`/`对比检查点 <id>`、单栏/双栏且 `panel_width < 480px` 强制单栏、`/` 过滤、提交入口）、行号槽 + 增删行底色 + 截断提示、加载/错误/无变更/过滤无结果四种空态（`160px` 定高卡，错误态绯红描边）、Files 空快照态与过滤态。提交入口只产出 `ModalKind::Commit` 请求（`request_commit` → `commit_pending`），**不执行任何写入**。
- `settings/mod.rs`：7 分区（名称/序号/Lucide 图标名/细化配置项与 07 页表一致）、`820×580` + `200px` 导航轨几何、`< 640px` 降级抽屉且行高 `≥ 44px`、焦点捕获（打开压 `ModalDialog`、低层入栈 `RejectedModalLock`）与 Esc 关闭还原（回到打开前所在层，无先前层则回落 `WorkbenchGlobal`）、分区循环导航与 `/` 搜索、字号钳制（UI `12~17`、代码 `11~17`）、`2↔4` 制表符、`codeFollowsUi` 联动禁用下拉并切到界面字体族、偏好越界自检。
- `modals/mod.rs`：四模态几何（提交 `540px`+`max-h 80vh`、配对 `580px`、回退 `480px`，统一 `p(20)`/`rounded(18)`）、`ModalHost` 焦点锁定/还原与**互斥**打开。
- `modals/commit.rs`：`✨ feat` 等 8 类类型映射与仓库规范一致；范围预设 8 项 + 自定义校验（空或 `[a-z0-9_/-]` 且首尾为字母数字）；简述 `4~72` 字符且单行；首行合成 `<emoji> <type>(<scope>): <简述>`；门禁栏三态（首行格式/无个人路径/密钥扫描）任一失败或零勾选即禁用提交。
- `modals/pairing.rs`：`#offer=` 令牌与 6 位码互斥解析（允许 `123 456`/`123-456` 分隔）、`http://<ip>:7698/#offer=<token>` 词法解析、倒计时环（`300s` TTL、进度落 `0..=1`）、局域网不可达时提示切中继、设备在线计数与单台吊销；产出 `PairingRequest`（映射协议 `PairingCredentialInput`），不触网。
- `modals/rewind.rs`：三选一（仅分叉对话/对话与工作树/取消）单值互斥；初始**未决**、焦点在安全项；破坏性项 `apply` 先返 `NeedsConfirmation`，切换选项重置确认；冲突文件阻止工作树回退并给 `git status` 指引；Safety Stash 无删除入口，失败/取消后仍保留。
- `modals/inspector.rs`：启动环境透视。含 `KEY/TOKEN/SECRET/COOKIE/PASSWORD` 的键值强制掩码 `••••••••`、主目录折叠 `~`（偏好可关）、`CARGO_TARGET_DIR`/`SOXU_MCP_DIRECT` 徽标、降级态网关文案「未启用，使用 CLI 原生凭据」、`NoopExtensionHost · 预留扩展点未激活`。
- `shell.rs` / `lib.rs`：右栏挂载替换为 `right_panel::render_default(&palette)`（单行 + import），`lib.rs` 仅增 `modals`/`right_panel`/`settings` 声明与文档条目。

验证证据：`cargo check/clippy -p soxu-desktop --all-targets --locked`（`-D warnings`）通过；`cargo test -p soxu-desktop --locked` `169 passed / 0 failed`（本单新增 65 项：Diff 解析/行号/截断 9、文件清单与路径 5、右栏页签/空态/过滤/提交入口 9、设置 7 分区与焦点 11、模态几何与宿主 4、提交 6、配对 7、回退 7、透视 7）；`cargo fmt --all -- --check` 通过；`pwsh -NoProfile -File scripts/check-all.ps1`（增量）通过。工具链：rust `1.99.1`（`rustfmt 1.10.0`、`clippy 0.1.99`）/ node `26.13.1` / pnpm `12.21.0`，`CARGO_TARGET_DIR` 为工作树内 `target/`，`CARGO_BUILD_JOBS=4`。

本轮参考 Padu 的转录文件链接词法路由。

### 3.2 已合入交付与验收证据边界

- `#105` 只读探测夹具后台维护的本地验收边界（基线 `0950c34`；仅改 `soxu-git` 四个测试文件的夹具构造点 + `probe.rs` 回归，生产实现 / CI / 公共契约零改动）：
  - **回退即失败（Windows，Git `2.56.0.windows.4`）**：仅删 `probe.rs::Fixture::command` 的两行守卫后重建（源 `B6138AC4…`、`probe` 二进制 `3BA45668…`），`fixture_commits_never_start_background_maintenance` 在 `0.33s` 内 `exit 101`，trace 为 `MaintenanceTrace { written: true, started: true, detached: true, exited: true }`；恢复后源回 `023F3878…`、重建二进制 `2C67A662…`，`10 passed / 0 failed`。恢复源码时曾因 `Copy-Item` 保留旧 mtime 而复用回退二进制造成一次假失败，已按 `L-015` 触达 mtime 后重建并留档。同一回退态下 `accepts_sha256_repositories` 与 `detects_unborn_attached_and_detached_without_writing` 本次在 Windows 仍 `ok`，**只说明本次 Windows 回退未再现历史快照差异**，不得据此说该竞态“在 Windows 不复现”；守卫依据是 trace2 派生事实。
  - **Windows 目标与门禁**（Rust/Cargo `1.99.1`，独立 `CARGO_TARGET_DIR=<历史构建目录>`）：`cargo test -p soxu-git --test probe` 全绿（含新增 `fixture_commits_never_start_background_maintenance`、`maintenance_exit_must_come_from_the_same_parent_sid`）；`soxu-git` 其余 9 个目标全绿；`pwsh -NoProfile -File scripts/check-all.ps1 -BaseRef origin/main` `exit 0`（范围 `soxu-daemon`、`soxu-git`；`[1/7]` 提交历史与隐私、`[4/7]` fmt、`[5/7]` 增量 Clippy、`[6/7]` 增量测试实跑，`[2/7]`、`[3/7]`、`[7/7]` 按计划跳过）。
  - **WSL `Ubuntu 26.04`（x86_64，Git `2.53.0`，仅在头部记录版本，未在 WSL 内对宿主工作树执行 `git`）**（实体 rust `1.99.1` 与实体 node `26.13.1` 前置于 `PATH`，独立 `/root/.cache/soxu-105-probe-fixture`）：`cargo clippy --workspace --all-targets --locked -- -D warnings` 与 `cargo test --workspace --locked --no-fail-fast` 均 `exit 0`，全日志 `40` 条 `test result:` 行、`0 failed`（其中若干行来自测试内嵌套子进程汇总，不据此宣称独立测试总数）；`tests/probe.rs` 与 `tests/worktrees.rs` 均 `11 passed`（含 Linux 专属用例与新增 2 项）、`tests/fixed_diff.rs` `7 passed`、`tests/project.rs` `5 passed`。
  - **Darwin 交叉（编译面）**：`cargo clippy --target aarch64-apple-darwin --workspace --exclude soxu-daemon --all-targets --locked -- -D warnings` `exit 0`。排除 `soxu-daemon` 的唯一原因是本机缺 Darwin C 编译器/SDK（`libsqlite3-sys` 停在 `cc-rs: failed to find tool "cc"`）；该证据**不覆盖** `soxu-daemon`，也不等于 Darwin 原生运行，原生 Darwin 留待 `#88` 新矩阵。
  - **参考与索引边界**：本轮仅复用 Padu 既有 AOCI 与 CodeGraph（真实可读根 `.refs/padu`，固定 `fbe97a38…`），查询入口与采用点见「已收口热修复：只读探测夹具后台维护」末段；未复制、初始化、scan、重建或维护参考索引，目标 Worktree 无 `.codegraph`，按任务书回退到完整源码阅读。
- `#103` 仓库创建夹具后台维护的本地验收边界（基线 `7cccd0d`，已随 PR `#104` 合入 `main` `0950c34`，run `45970384111` `success`；仅改 `soxu-git` 的一个测试文件，生产实现 / CI / 公共契约 / 其它测试文件零改动）：
  - **回退即失败（Linux，WSL `Ubuntu 26.04`）**：仅删除 `git_command` 的两行守卫后重建，`fixture_commits_never_start_background_maintenance` 确定性失败 `exit 101`，`MaintenanceTrace { written: true, started: true, detached: true, exited: true }`；恢复守卫后源文件 SHA-256 回到删除前同一值（`9d1ebb3d…`），重建后受测二进制 SHA-256（`7a9ba0dc…`、mtime 随重建更新）与删除前同一值，避免旧二进制充当当前证据。
  - **Linux 目标与全仓**（实体 rust `1.99.1` 与实体 node `26.13.1` 前置于 `PATH`，独立 `/root/.cache/soxu-103-repository-fixture`，未执行 `mise trust`；正式构建/测试命令不调用 `git`，前置只读 `rev-parse` 探测曾 `exit 128`，未写入，后续未重复）：`cargo test -p soxu-git --test repository_create` `30 passed / 0 failed`（含新增 2 项 `fixture_commits_never_start_background_maintenance`、`maintenance_exit_must_come_from_the_same_parent_sid`，以及原失败用例）；`cargo clippy --workspace --all-targets --locked --offline -- -D warnings` `exit 0`；`cargo test --workspace --locked --no-fail-fast --offline` `exit 0`，`40` 条 `test result:` 行全部 `0 failed`，`repository_create` 单列 `30 passed`；其中部分 `test result:` 行来自测试内嵌套子进程汇总，不求和为独立测试总数。
  - **Windows**（Rust `1.99.1`，独立 `CARGO_TARGET_DIR=<历史构建目录>`）：`pwsh -NoProfile -File scripts/check-all.ps1 -BaseRef origin/main` `exit 0`（`100.32s`，范围 `soxu-daemon`、`soxu-git`；`[1/7]` 提交历史与隐私、`[4/7]` fmt、`[5/7]` 增量 Clippy、`[6/7]` 增量测试实跑，`[2/7]`、`[3/7]`、`[7/7]` 按计划跳过）；`repository_create` 在 Windows 编译面为 `2 passed`（新增 2 项为 `#[cfg(target_os = "linux")]`，不在 Windows 编译面）。
  - **主控独立复验（冻结 `e08c78b`）**：Windows `147.35s`、Darwin 交叉排除 `soxu-daemon` `19.81s`、Linux 全仓 `71.65s` 均 `exit 0`，复验前后全部执行字节哈希稳定且工作树干净；`30` 个 `repository_create` 目标（含原失败用例与新增 2 项回归）全部通过；主控另从执行代理原始 `tool_call` 输出取回回退/恢复捕获（`truncated=false`），与本文记录一致。
  - **Darwin 交叉（编译面）**：`cargo clippy --workspace --exclude soxu-daemon --all-targets --target aarch64-apple-darwin --locked --offline -- -D warnings` `exit 0`。排除 `soxu-daemon` 的唯一原因是本机缺 Darwin C 编译器/SDK；新增代码与用例全部落在 `#[cfg(target_os = "linux")]`，该证据**不覆盖** `soxu-daemon`，也不等于 Darwin 原生运行。
  - **参考与索引边界**：本轮仅复用 Padu 既有 AOCI 与 CodeGraph（真实可读根 `.refs/padu`，HEAD `fbe97a3`），未复制、初始化、scan、重建或维护参考索引；目标 Worktree 无 `.codegraph`，按任务书回退到完整源码阅读，未借主仓索引冒充。
- `#100` Darwin 非法字节路径夹具门控（同因三处）的本地验收边界（基线 `7cccd0d`，与 `#88` 并行；仅改三处测试用例的 `cfg` 与用例名，生产实现 / Fixture / CI / 公共契约零改动）：
  - **Windows**（Rust `1.99.1`，独立 `CARGO_TARGET_DIR`）：`cargo fmt --all -- --check` `exit 0`；`cargo test -p soxu-git --test diff/probe/worktrees --locked`（逐个目标执行）分别 `15 / 8 / 10 passed`、`0 failed`、`exit 0`（三处 `#[cfg(target_os = "linux")]` 用例不在 Windows 编译面）；`pwsh -NoProfile -File scripts/check-all.ps1 -BaseRef origin/main` `exit 0`（`100s`，范围 `soxu-daemon`、`soxu-git`；`[1/7]` 提交历史与隐私、`[4/7]` fmt、`[5/7]` 增量 Clippy、`[6/7]` 增量测试实跑，`[2/7]`、`[3/7]`、`[7/7]` 按计划跳过）。
  - **WSL `Ubuntu 26.04`（x86_64）**（实体 rust `1.99.1` 与实体 node `26.13.1` 前置于 `PATH`，独立 `/root/.cache/soxu-100-darwin-raw-path-test`，未执行 `mise trust`，未在 WSL 内对宿主 `.git` 跑 `git`）：`cargo clippy --workspace --all-targets --locked --offline -- -D warnings` `exit 0`（`14.35s`，`0` 条 warning/error）；`cargo test --workspace --locked --no-fail-fast --offline` `exit 0`（仅记退出码，不称套件数）；逐目标计数：`tests/diff.rs` `14 passed`、`tests/probe.rs` `9 passed`、`tests/worktrees.rs` `11 passed`。三处原始字节用例在 Linux **实际执行并 ok**：`linux_preserves_raw_linebreak_name_and_refuses_a_replaced_symlink`、`linux_preserves_non_utf8_and_newline_repository_paths`、`native_linux_newline_and_non_utf8_worktree_paths_remain_lossless`。全仓日志共 `40` 条 `test result:` 行，其中 `9` 条来自测试内嵌套子进程汇总，实际目标套件为 `31` 个；未逐目标去重前不宣称全仓独立测试总数。
  - **Darwin 交叉（编译面）**：`cargo clippy --workspace --exclude soxu-daemon --all-targets --target aarch64-apple-darwin --locked --offline -- -D warnings` `exit 0`（`5s`）。排除 `soxu-daemon` 的唯一原因是本机缺 Darwin C 编译器/SDK（其 `libsqlite3-sys` 会停在 `cc-rs: failed to find tool "cc"`），该证据**不覆盖** `soxu-daemon`，也不构成全仓或原生通过；本机无 Darwin 链接器，无法交叉链接或运行 Darwin 测试二进制。
  - **同因推断边界**：`diff.rs` 的 `EILSEQ` 有 `macos-15` Runner 原生日志实测；`probe.rs` / `worktrees.rs` 在 Darwin 上的 `EILSEQ` 是同因**推断**（同一非法字节文件名建盘前提），本轮**未**在 macOS 原生复现，不作已复现结论。
  - **三处证据互不等价**：Windows `15 / 8 / 10 passed` 与 Linux `14 / 9 / 11 passed` 只证明各自编译面与运行面；Darwin 交叉 `exit 0` 只证明排除 `soxu-daemon` 后的 `aarch64-apple-darwin` 编译面干净。三者都不等于 macOS ARM64 原生已运行这些集成测试。
- `#98` Darwin 原生资产集测临时根修正的本地验收边界（基线 `e6ea5ba8b79ca9a7ad40223bdeb1ac043c2e4141`，与 `#88` 并行，只动测试夹具根与 `#[cfg(test)]` 内的临时根，生产 Guard / 路径检查 / CI / 公共契约零改动）：
  - **Linux 对照口径**（WSL `Ubuntu 26.04`，实体 `/root/.rustup/toolchains/1.99.1-x86_64-unknown-linux-gnu/bin` 与实体 `node 26.13.1` `bin`，未执行 `mise trust`，未在 WSL 内对宿主 `.git` 跑 `git`）：唯一变量是隔离子进程 `TMPDIR`，`/tmp/<x>/alias` 为指向同一普通目录 `/tmp/<x>/real` 的受控 symlink；命令固定为 `cargo test --workspace --locked --no-fail-fast`。基线 `e6ea5ba`：普通目录 `27.41s` `exit 0`，别名 `45.42s` `exit 101`（7 目标失败）；修复后：普通目录 `25s` `exit 0`、40 条 `test result` 汇总全部通过，别名 `24s` `exit 0`、同样 40 条 `test result` 汇总全部通过、0 条失败汇总（重复一轮为 `27s` / `25s`，结论一致）。这批 40 条汇总含夹具派生子进程的输出，**不能据此称 40 个独立套件**；本段不据这 40 条汇总反推套件数。
  - **逐目标计数（别名条件，基线 → 修复后）**：`soxu-daemon --lib` `1 passed / 1 failed` → `2 passed / 0 failed`；`--test native_assets` `1 passed / 5 failed` → `6 passed / 0 failed`；`--test rpc_ws_e2e` `14 passed / 2 failed / 3 ignored` → `16 passed / 0 failed / 3 ignored`；`soxu-drivers --test native` `8 passed / 1 failed / 2 ignored` → `9 passed / 0 failed / 2 ignored`（Linux 编译面；Windows 为 `10 passed`，多一个 `#[cfg(windows)]` 用例）；`soxu-git --lib` `22 passed / 5 failed`（共 27 项） → `27 passed / 0 failed`；`soxu-git --test repository_create` `1 passed / 27 failed`（共 28 项） → `28 passed / 0 failed`；`soxu-magpie --test worktree_context` `1 passed / 5 failed`（共 6 项） → `6 passed / 0 failed`。
  - **Windows 专项计数**：`native_assets` `6 passed`（含 `#[cfg(windows)]` 的 junction 用例）、`rpc_ws_e2e` `16 passed / 3 ignored`、`soxu-daemon --lib` `2 passed`、`soxu-git --lib` `22 passed`、`soxu-git --test repository_create` `2 passed`（其余用例为 Linux 门控）、`soxu-magpie --test worktree_context` `5 passed`、`soxu-drivers --test native` `10 passed / 2 ignored`。
  - **Windows**（Rust `1.99.1`，Node `26.13.1`，独立 `CARGO_TARGET_DIR=<历史构建目录>`）：`cargo fmt --all -- --check` `exit 0`；专项测试计数见下条；`pwsh -NoProfile -File scripts/check-all.ps1 -BaseRef origin/main` `exit 0`，范围 `soxu-cli,soxu-daemon,soxu-drivers,soxu-git,soxu-magpie`，`[1/7]`、`[4/7]` fmt、`[5/7]` Clippy、`[6/7]` 测试实跑，`[2/7]`、`[3/7]`、`[7/7]` 按计划跳过（未触及前端与设计系统）。
  - **Windows 平台约束（实测）**：`canonicalize` 在 Windows 附加 `\\?\` 扩展路径前缀，实测会让 `soxu-drivers --test native` 由 `10 passed` 退化为 `4 passed / 6 failed`（Node 夹具 `process.cwd()` 的物理路径与 `SOXU_FIXTURE_CWD` 字符串不再相等，子进程断言退出）。因此规范化只在 Unix 生效，Windows 一律保留 `TempDir`/临时目录的既有路径，`cmd mklink /J` 的 junction 用例与 Node cwd 契约均按原样运行。
  - **Darwin 证据边界**：`macos-15` ARM64 的失败侧有远端原生日志与工件（失败集合、`checked_directory` 拒绝原因、退出码 `101`），但 Runner 上系统临时目录的具体别名形态**没有直接留证**（日志只记录拒绝原因，不含被抓取路径）。本修正的可泛化结论仅为「守卫要求夹具根取自真实路径」；真实 Darwin 修复后完整验证仍归主控合流 `#88` 后的原生 Runner，不以 Linux 别名复现替代。

- `#94` Darwin Daemon 测试导入热修复的本地验收边界（基线 `354fbd7`，已含 `#90` 的原生矩阵热修复；与 `#88` 并行，仅动测试文件导入面）：
  - **Windows**（Rust `1.99.1`，独立 `CARGO_TARGET_DIR=<历史构建目录>`）：`cargo fmt --all -- --check` 与 `cargo clippy -p soxu-daemon --all-targets --locked -- -D warnings` 均 `exit 0`；`cargo test -p soxu-daemon --test worktree_lifecycle --locked` `3 passed`（`2` 无条件 + `1` 个 `#[cfg(windows)]` 用例）；`pwsh -NoProfile -File scripts/check-all.ps1 -BaseRef origin/main` `exit 0`，按所选范围各步均通过：`[1/7]` 提交历史与隐私、`[4/7]` fmt、`[5/7]` 增量 Clippy、`[6/7]` 增量测试实际执行，`[2/7]` 设计令牌同源、`[3/7]` 设计规范检查、`[7/7]` 移动端 Web/PWA 构建均**按计划跳过**（未触及对应前端、设计系统与脚本）。
  - **WSL `Ubuntu 26.04.1`**（x86_64，独立 `CARGO_TARGET_DIR=/root/.cache/soxu-94-daemon-darwin`）：因 WSL 侧 `mise.toml` 未 trust，改用实体工具链 `/root/.rustup/toolchains/1.99.1-x86_64-unknown-linux-gnu/bin` 与实体 `node 26.13.1` `bin`（`rustc`/`cargo` 均为 `1.99.1`），未执行 `mise trust`；`cargo clippy -p soxu-daemon --all-targets --locked -- -D warnings` `exit 0`（`19s`），`worktree_lifecycle` `8 passed`（`2` 无条件 + `6` 个 `linux` 模块用例），均以 `${PIPESTATUS[0]}` 取真实退出码；未在 WSL 内对 Windows `.git` 工作树执行 `git`。该轮范围为主控指定的 `soxu-daemon` 包，主控的全 workspace 验证另记。
  - **Darwin：交叉未完成，真机未验。** `cargo clippy --target aarch64-apple-darwin -p soxu-daemon --all-targets --locked -- -D warnings` `exit 101`，停在 `libsqlite3-sys` 的 `cc-rs`：`failed to find tool "cc": program not found`。这是 C 工具链/SDK 边界，**不是**测试目标 Clippy 已通过的证据；本轮未装 SDK 或交叉编译器、未改依赖，亦不描述为原生通过。真实 Darwin 回退证据（原错误 + 修复后同一目标 Clippy）待 `#88` 合流后的 `macos-15` ARM64 Runner 补齐。
  - **双平台通过不等于 Darwin 通过**：macOS 编译面保留的是无条件顶层代码，不含 `#[cfg(windows)]` 用例与 `#[cfg(target_os = "linux")]` 模块。Windows 与 Linux 的 `--all-targets` Clippy 全绿只证明各自编译面干净，**不**是 Darwin lint 证据；对三符号逐处比对使用点（确认其使用点只落在已门控的用例与模块内）只是定位手段，不能替代 Darwin 原生验证。

- `#96` Darwin Magpie 测试导入热修复的本地验收边界（基线 `32e0109`，已含 `#90` / PR `#91` 与 `#94` / PR `#95` 两次合入；与 `#88` 并行，仅动测试文件导入面）：
  - **Windows**（Rust `1.99.1`，独立 `CARGO_TARGET_DIR=<历史构建目录>`）：`cargo fmt --all --check` `exit 0`；`cargo test -p soxu-magpie --test worktree_context --locked` `5 passed`（`1` 个无条件用例 + `3` 个 `#[cfg(any(windows, target_os = "linux"))]` 用例 + `1` 个 `#[cfg(any(unix, windows))]` 用例；`#[cfg(target_os = "linux")]` 的 `a_replaced_root_cannot_receive_a_manifest` 不在 Windows 编译面）；`pwsh -NoProfile -File scripts/check-all.ps1 -BaseRef origin/main` `exit 0`（执行代理本轮 `20.66s`；主控独立复跑 `62.63s` `exit 0`，覆盖 `soxu-cli`、`soxu-daemon`、`soxu-magpie`，`41 passed / 0 failed / 3 ignored`，`worktree_context` `5` 项），门禁步骤 `[1/7]`、`[4/7]`、`[5/7]`、`[6/7]` 实跑，`[2/7]`、`[3/7]`、`[7/7]` 按计划跳过（未触及前端与设计系统）。
  - **Darwin 交叉**（复用本机已装 `aarch64-apple-darwin` target，未装 SDK、未改依赖）：修复前 `cargo clippy --workspace --exclude soxu-daemon --all-targets --target aarch64-apple-darwin --locked -- -D warnings` `exit 101`（`15.47s`；一条 `unused imports` 诊断覆盖 `WORKTREE_CONTEXT_FILE` 与 `WorktreeContextServer` 两个符号，位于 `worktree_context.rs:2:22`，随后 `cargo` 报编译失败摘要）；修复后同命令 `exit 0`（`0.86s`，`0` error / `0` warning）。排除 `soxu-daemon` 的原因是本机缺 Darwin C 编译器/SDK，其 `libsqlite3-sys` 会停在 `cc-rs: failed to find tool "cc"`（`#94` 已实测），本次交叉因此**不覆盖** `soxu-daemon`；全仓原生 Clippy 与 Darwin 冒烟仍归 `#88` 真机 Runner。
  - **WSL `Ubuntu 26.04`（x86_64）**（独立 `CARGO_TARGET_DIR=/root/.cache/soxu-96-magpie-darwin`，实体 `/root/.cargo/bin` 工具链，未执行 `mise trust`）：`cargo clippy -p soxu-magpie --all-targets --locked -- -D warnings` `exit 0`（`8s`）；`cargo test -p soxu-magpie --test worktree_context --locked` `6 passed`（含 `#[cfg(target_os = "linux")]` 用例），均以 `${PIPESTATUS[0]}` 取真实退出码；未在 WSL 内对 Windows `.git` 工作树执行 `git`。
  - **三处证据互不等价**：Windows `5 passed` 与 Linux `6 passed` 只证明各自编译面与运行面，Darwin 交叉 `exit 0` 只证明 `--workspace --exclude soxu-daemon --all-targets` 在 `aarch64-apple-darwin` 编译面零告警；三者都**不**等于 `macos-15` ARM64 原生 Runner 已运行该集成测试。

- M3b（`#39` / PR `#41`）已合入 `7cea1c4`，交付 `GitProbe::open_local_project`，规范化显式绝对目录，返回 `LocalProject::Directory` 或 `LocalProject::GitWorktree(WorktreeIdentity)`。根与子目录归于同一工作树；linked worktree 保留独立工作树根、Git 目录及共享 common dir。bare、损坏仓库、Git 元数据目录和权限错误不得降级普通目录。打开仅查身份，不扫描完整 status，不初始化、克隆、创建工作树或写入。`cargo test -p soxu-git` 25 项专项通过（其中本地项目夹具 5 项），根依赖、协议和 M3a 公开契约保持不变。

- M3c（`#42` / PR `#45`，已合入 `4c5d706`）清单全批解析 NUL 分隔记录，校验 ref 和路径，保留注解原始字节。缺失 HEAD 时返回零 OID 与 `Unavailable`。Git 自身检查注册路径以判断 prunable。该波 Git 专项 35 项及执行端、主控各自的七项门禁均通过。

- M3d（`#46`）在 Windows Git `2.56.0.windows.4` 上专项 `cargo test -p soxu-git --locked` 通过 49 项，含 13 项 Diff 集成夹具，主控独立复跑结果一致。独立 `target/soxu-46-independent` 的七项门禁通过，冻结预览 SHA-256 一致。配置发现对照、linked 独立 index、基准树独有删除、未授权文件独占锁和 50,000 行输出限额均有夹具证据。配置、index、对象及夹具文件字节和 mtime 复核无变化。Unix 专属真实路径与链接用例由跨平台门禁验证。

- M3e（`#49`，`pi-takeover-20261126-01`）：已吸收 PR `#52`（main `de65f12`），闭合冻结范围内的启动前 `Started` 留痕、spawn 失败分型、`SOXUWT3` 身份持久化与旧状态待复核控制流；采用宿主唯一持久协调域。Windows 专项与隔离 target 七项门禁通过；另有原生测试二进制验证 spawn/退出码/输出限额/超时回收，不依赖 Windows 目录后端。Windows 注册仍为 `UnsupportedFilesystem`，原生句柄身份和持续 DACL 授权需独立决策。Unix 专项本轮未运行：WSL 启动返回 `Wsl/Service/CreateInstance/CreateVm/HCS/ERROR_BAD_EXE_FORMAT`，不以源码覆盖代替实测。AOCI 收尾与 PR 交主控审查，执行代理不合并或回收；`#51` 继续等待 `#49` 合入。

- M2c 已通过 PR `#16` 合入 `main`，隔离工作区已归档。夹具覆盖 HTTP/WS 增量、SQLite 回读、FIFO、取消、原生失败、重启恢复，以及只读和浏览器来源门禁。
- `#11` 的七项测试及 Windows 只读烟测通过。`#12` 的七种流式格式通过夹具验证，Codex 无项目和本地目录的真实对话通过登录烟测，原生 Resume/Fork 通过回环测试。各驱动的验证范围见 [`soxu-drivers/README.md`](../../crates/soxu-drivers/README.md)。
- `#15` 使用真实 Codex `0.172.0`、隔离 `CODEX_HOME` 和本机 Responses 夹具，验证两类目录均能经 Daemon 收到固定回复并落盘。在线登录推理沿用 `#12` 的验证记录。
- `#17` 已经由 PR `#18` 合入 `main`。真实 Pi `1.5.2` 经 Daemon 连接本机模型夹具，两轮流式回复沿用同一原生 UUID，第二轮带回首轮上下文。HTTP/WS 夹具覆盖无效标识、失败、取消、FIFO 与 SQLite 恢复。Pi 启动参数及数据目录见[驱动说明](../../crates/soxu-drivers/README.md#daemon-本机-pi-只读对话)。
- `#19` 已由 PR `#20` 合入 `main`，隔离工作区已归档。真实 Claude Code `2.1.331` 经 Daemon 连接本机模型夹具，两轮回复沿用同一 UUID，模型请求未携带工具，会话 JSONL 落在 Daemon 的 `claude` 目录。
- `#21` 已由 PR `#22` 合入 `main`，隔离工作区已归档。真实 Qwen Code `0.28.0` 经 Daemon 完成两轮回环续接，模型请求未携带工具，额外返回的工具调用触发失败且未执行。配置、运行数据与历史落在 Daemon 的 `qwen` 目录。
- `#23` 已由 PR `#24` 合入 `main`，隔离工作区已归档。真实 Copilot `1.0.114` 经 Daemon 完成两轮回环续接，两个请求均无工具，第二轮带回首轮提示与回复。两轮复用同一 UUID，历史与缓存分别写入隔离状态和缓存目录。本地及云端门禁通过。
- Copilot 项目钩子夹具中，默认启动跳过 `sessionStart`，启用目录信任后触发。可信项目把 `disableAllHooks` 设为 `false` 可以覆盖用户级 `true`，项目绑定继续关闭。
- `#25` 已由 PR `#27` 合入 `main`（`043fc66`），工作区已归档、特性分支已回收。真实 OpenCode `1.19.6` 经 Daemon 两轮同一 `ses_` ID、上下文续接、零工具及停止后模型连接断开通过；数据库与缓存隔离。本地七项及云端三项门禁通过。版本门禁暂不放开派生独立服务的新版。
- `#26` 的严格权限防护与基础探针已经由 PR `#28` 合入 `main`（`ab96da7`），原工作区已归档。该探针使用 Antigravity `1.5.17`，探针只复制 EXE 并使用临时用户目录。两轮同一 UUID、前轮上下文及取消断开模型连接通过；有效文件写入被 deny 规则拦截，未生成目标文件，但回合返回成功。
- `#26` 的工具过滤及项目覆盖探针已由 PR `#29` 合入 `main`（`ba90fc4`），原工作区已归档。空工具自定义代理将实际模型声明从 15 项降至仅 `manage_task`，未声明写入被注册层拒绝；全匹配全局钩子能够在执行前拒绝残留工具。
- 项目同名代理可重新声明写入工具，关闭斜杠展开也没有阻止真实项目 `SessionStart` 钩子执行；项目同名禁用和自动批准钩子未削弱全局工具拒绝。Daemon 路由保持关闭，后续探针补充了启动前的可信资产校验。可复跑探针与完整限制见[驱动文档](../../crates/soxu-drivers/README.md#空工具代理与钩子实测)。
- `#26` 的钩子故障与资产缺失回归已由 PR `#30` 合入（`e19a523`），工作区已归档。钩子非零退出、非法 JSON、超时和脚本缺失均阻断残留工具；但配置为空、配置缺失或自动批准篡改可使任务列表工具真实执行。
- `#26` 的可信资产与实际回合启动门禁已由 PR `#31` 合入（`160e009`），工作区已归档、特性分支已回收，本地七项与云端三项门禁全部通过。Daemon 库新增 `NativeAssetGuard`：以调用方可信内容验证大小、SHA-256、普通文件和祖先目录，拒绝链接/reparse 替换和根内 `.agents`，启动目录不得越界。宿主可绑定已配置驱动，首轮、续接和自动 FIFO 在实际启动前重验；拒绝不写新回合消息、不消费队列，恢复后可继续。Windows 路径表示差异已处理。尚未挂入 Antigravity 路由，校验与启动竞态、其他配置来源和运行期保护仍待验证；该项延期，已合入的防护作为恢复验收的基础。
- `#26` / PR `#55` 接入 Daemon 托管的 `agy` / `antigravity`。入口仅接受未归档的本机只读 `QuickChat`，以私有 home、配置、临时目录和工作目录启动，项目目录入口继续关闭。真实 Windows `1.5.18` 的 HTTP/WS 回环验证同一 UUID 两轮续聊、`manage_task` 被钩子拒绝及等待模型时停止。首轮、续聊和 FIFO 出队前复核可信资产，拒绝缺失、篡改、链接及项目覆盖。Windows 运行期夹具验证资产可读且拒绝外部写入和删除，取消及丢弃均覆盖钩子进程树回收。超时钩子夹具在 1.5 秒自行退出。
- `#26` 当前依赖进程配置、可信资产校验和工具钩子实现隔离，尚无操作系统沙箱。项目自定义代理可重新声明工具，项目 `SessionStart` 钩子可执行，因此项目入口仍关闭。同权限进程、管理员及原生 CLI 重开路径仍受系统权限与上游实现约束。Windows 进程树快照存在父进程提前退出或并发派生的竞态，Unix 主动脱离进程组的后代超出回收范围。历史扫描和 Fork 尚不可用。
- `#32`（PR `#37`）使用真实 Pi `1.5.2` 和 localhost 模型夹具验证原生 RPC。续接保持同一原生 UUID，活跃回合中的 `Steer` 只进入模型上下文一次，普通 `Queue` 保持 FIFO，`Stop` 结束活跃回合。模型请求携带的工具数为零。PiDeck 参考提交为 [`b9a095e063845c80574c5517994c6fcf2be60f25`](https://github.com/ayuayue/PiDeck/commit/b9a095e063845c80574c5517994c6fcf2be60f25)，仅参考其原生 RPC。
- `#33`（PR `#36`）的 M3a Git 专项 20 项全通过，覆盖真实目录后缀、linked worktree、detached/unborn HEAD 和特殊路径。交付范围限于只读仓库身份与结构化状态。
- 本机使用 `soxu doctor --json` 查看脱敏发现结果，通过 `soxu chat new --read-only` 创建快聊，再用 `soxu chat send <对话或会话 ID> <文本>` 发送，`soxu events` 查看增量，`soxu chat stop <对话或会话 ID>` 停止。Windows 的 Scoop 包装器需用 `SOXU_CODEX_EXE` 指定真实 EXE 的绝对路径。失败或停止后暂停剩余队列，下一次投递从队首继续。队列驻留内存。

- `#69`（PR `#73`）在 `#56` 宿主接入之上打通已复核 Worktree 的原生只读会话：首轮、续接与 FIFO 出队前统一经 `resolve_ready_worktree_dir` 复核目录身份与 `.soxu-worktree-mcp.json` 清单（符号链接/重解析点拒绝），复核失败以 `WorkspaceDamaged` 上报并保留队首待撤回。WSL 真机专项 8 项全通过；同轮修正在测试桩驱动 `turn.completed` 缺少 `usage` 被 `soxu-drivers` 判为 `MalformedOutput` 导致的回合失败，以及用例在 `CreateSession` 之前订阅事件、被会话创建 `Idle` 事件提前满足首轮等待的竞态。GitHub CI 的 Rust 门禁仅跑 `windows-latest`，Linux 专属用例由本轮 WSL 真机补测。

- **并发规则**：各阶段公共契约先串行冻结，正交模块按独立 Owned Paths 采用 `2~3` 路 Worktree 并行；AOCI 托管资产由各分支独立维护，合流后重新对齐。

---


## 4. 下一步紧接行动队列（Next Actions）

1. **CI-C（`#88` / PR `#89`）已合入 `main` `50fb201`（run `46001187539`，三平台 success）。** 合流前由 `#107` / PR `#108`（`4173853`）热修复 Darwin 夹具误期望，最终三平台矩阵与证据聚合全部通过。CI-C 已把 CI-B 的结构化计划（`platforms` / `platformMatrix` / `requiredPlatforms` / `requiredJobs` / `testProfiles` 与 `baseSha` / `headSha` / `checkoutSha`）接到真实三平台动态矩阵执行与逐平台证据聚合；`CI Gate` 检查名、必跑只认 `success` 的严格证据与失败闭合保持不变。**CI-D 以此为共同前置并在 `bdb500d6` 完成收口。**
2. 后续正式任务已建立：`#92`（CI-D）与 `#93`（CI-E/F）。两者**写入面正交、可并行排期**，只共同依赖 CI-C 合入后的主线绿灯；**CI-D 与 CI-E/F 之间没有先后依赖**，不必等其一完成再开另一个；并行时不得共用同一工作树，各自严守 Issue 声明的 Owned Paths，涉及公共契约的变更仍先走独立契约 PR。**进展：`#93` / PR `#112` 已合入 `main`（`bb10aca`）；`#92` / PR `#113` 已合入 `main`（`bdb500d6`，主线 run `46031412971` 全绿），联动发布仓 PR `#1` 已合入 `a610fcdf`。CI-C 与 CI-D 均已收口，下一步转入 M4/M5。**
3. UI 精修 PR `#101`（`089a3e8`）已合入 `main`。M4/M5 的 GitHub 里程碑描述与本看板设计基准已同步 PR `#101` 交付的多形态全自适应布局、`SinkLayout`、`ToolCallCard`、`Artifact` 审批卡、`LiveSteps` 折叠焦点与零页签引导页。
4. Git 后续候选继续按契约与共享写入范围排序：`#57-2` 只读恢复预览已由 PR `#121` 合入 `main`（`1cc9c3f`）；恢复执行及重启复核（`execute.rs` / `journal.rs`）、`#58-D` 先建 Safety Snapshot 再执行 Rewind、`#58-E` 文件级结构化提交的预检与执行按设计文档工作包顺序续排；`direct` MCP 运行时挂载与 Worktree 内写权限另排期，涉及 `soxu-protocol` 的变更先走独立契约 PR。
5. 未经核验的跨平台原生测试与正式发版仍列为待办。Intel 只保留两条入口：显式 `full-with-intel` 手动入口与正式发版（tag）入口；普通 `-Full` 不含 Intel，也不从文件路径或 `release.yml` 修改推导。`repository_create` 的 `/proc/self/fd`、Windows reparse 加固与 Darwin 写入拒绝属 OS 契约，由常规 Windows/Linux/macOS ARM64 三平台覆盖。
6. 首轮 `run 45914578287`（attempt 1）暴露的两处冻结源码缺陷均属 `#90` / PR `#91`，已修复并合入 `354fbd7b`：Linux `crates/soxu-git/tests/diff.rs:483` 的整树快照与夹具后台 `git maintenance` 竞态（夹具提交改为与生产只读入口同源的 `-c maintenance.auto=false -c gc.auto=0` 守卫，并加 trace2 `child_start`/`child_exit` 回归）；Darwin `crates/soxu-git/src/repository_create/platform.rs:336` 未使用参数与 `:353` `needless_return`。两者均未以删除断言、放宽元数据比对或 `allow` 压告警处理。另，`run 45934505956` 在 `macos-15` 报的 `soxu-magpie` 两项导入是一条**独立诊断**，由 `#96` / PR `#97` 处理并合入 `e6ea5ba8`，不属首轮同一缺陷链。首轮 `run 45914578287`（attempt 1）失败仍作为真实证据保留，不以刷新覆盖。
7. 在非 Windows 宿主补测 `#49`、`#51`、`#56`、`#69` 的真实注册、固定提交检出、宿主接入、路由重试与 Worktree 原生会话。`#69` 的 Linux 专属 `mod linux` 用例未在真实 Linux 宿主编译或运行（本机 WSL 启动返回 ERROR_BAD_EXE_FORMAT 且缺少 x86_64-linux-gnu-gcc），需留待 Linux 宿主补测。Windows 原生目录身份与 DACL 持续授权另行决策。
8. `#26` 隔离只读快聊已合入。Daemon 托管快聊的项目目录入口继续关闭，后续另行验收项目配置来源、启动竞态和运行期隔离。Copilot 项目钩子安全、遥测、历史导入、附件、移交、更高权限及移动端投递另排验收。M2 和 M3 均仍有未交付范围。
9. **M4 Wave 4.1 令牌底座（`#115`）已合入 `main`（`01fcdaf`，主线 run `46038032799` 全绿）。** 已交付 `tokens.json → {tokens.css, tokens.generated.css, theme/tokens.rs}` 三产物编译与逐字节零漂移门禁，并做真实负向漂移实验（篡改 `theme/tokens.rs` 的 `z_index::BASE` 与 `tokens.css` 的 `--soxu-space-2` 均 `exit 1` 且点名文件，恢复后 `exit 0`）。Wave 4.1 剩余部分（根 `Cargo.toml` 引入 `gpui`/`gpui-component` 与构建优化配置、GPUI 侧消费层）已由 `#118` / PR `#120`（`0d1165e`）完成，Wave 4.1 全部收口。
10. **M4 Wave 4.2 双轨已全部合入 `main` 并收口（2026-11-28）。** 轨道 A `#123` / PR `#126`（`80a9185`）：`apps/mobile-web` 去 Mock 接真实 Daemon WS（`afterSeq` 追平 + 指数退避重连 + Bearer/query 双通道）、`#offer=` 扫码与 6 位码双路配对、`soxu-daemon` 经 `rust-embed` 伺服 PWA（未知带扩展资产 404、`/api` JSON 404、dist 缺失 500 不 panic）、真实 daemon 端到端冒烟 12 项、Edge CDP 13 组视口真实渲染断言 13/13（并抓到并修复空快照白屏与 JSON 请求被 SPA 吞没两处真实缺陷）。轨道 B `#124` / PR `#125`（`365201b`）：`gpui-pre-platform =0.3.14` 挂载真实 GPUI App、主题状态（Dark/Light/System）、双字体与 `effective_code_family()`、i18n 骨架、7 层焦点栈、400/640/1024 断点四栏壳层，39 项单测 + 真实窗口冒烟通过。两路工作树已归档、本地与远端分支已回收。
12. **M5（GPUI 核心视图）三路已全部合入 `main`（2026-11-28）。** M5-B `#130` / PR `#131`（`1684e66`，760px 同步宽输入舱、6 档纯图标权限、`@agent` 移交与范围开关、三色圆环 + 11 项遥测、IME 门控）；M5-A `#129` / PR `#132`（`dd26757`，`<=8.3Hz` 合批虚拟时间线、5 类工具卡/审批卡/提问卡、400 行 Diff 截断、20px 轮次导航轨、检查点锚点与 `LiveSteps`）；M5-C `#133` / PR `#134`（`13e784d`，右栏 Diff/Files 四页签、7 分区设置、提交/配对/回退/透视模态）。三路各自独立 Worktree 与工作树内 `target/`，并发控制在同时最多两路编译、`CARGO_BUILD_JOBS=4`，全程可用内存未低于 8.9 GB；工作树均已归档、分支已回收。
13. **M6 前置契约已合入 `main`（`#136` / PR `#137`，`2debe53`）。** `soxu-protocol` 新增三组域契约与 `DaemonFeature` 能力位（缺省关闭、未知令牌前向兼容）：受管脚本（工作区脚本清单 + 生命周期，无裸 shell 透传，参数按不透明单实参、程序拒绝 shell 与元字符）、Schedules & Heartbeats（cron/interval/heartbeat、幂等键、重试上限）、受控 PTY（有界分片 + 序号 + 打开/输入/尺寸/关闭与输出/退出事件）；`tests/m6_contracts.rs` 覆盖 serde 往返、未知字段容错、非法参数拒绝、分片序号与能力默认关闭。其他 crate、根清单、workflow 与设计系统零改动。
14. **M6-A 与 M6-B 已合入 `main`。** M6-B `#140` / PR `#141`（`edbe47b`，`Cmd+K` 五分区检索、90ms 防抖 + 24 条 LRU、双段 Esc、内存符号补全、三步 Onboarding）；M6-A `#139` / PR `#142`（`8097f12`，受管脚本执行器：工作区脚本清单只读校验、`program + 参数数组` 直传不过 shell、输出 256 KiB 预算、超时/停止有界回收、高风险审批门；受控 PTY：会话上限 8、空闲 15 分钟回收、16 KiB 分片 + 单调序号、`portable-pty 0.9.0` 真实后端、能力缺省关闭）。CI 依次暴露并修复：Darwin `unused import`（L-013 门控）、Windows 测试依赖宿主 Node（改为受控自执行桩，L-017）、macOS 平台注入环境变量（断言改为「所有者敏感键零出现 + 白名单增量恰 1」）。两路工作树已归档。
15. **M6-C 待放行（单路）**：Schedules & Heartbeats 调度中心（daemon 执行器 + desktop 视图）与 50,000 行 Diff 压测、跨平台打包核验；写入面与已合入的 scripts/pty/search 子模块正交。
11. **构建目录策略调整（2026-11-28）**：原缓存目录的回收记录见本期历史。
13. **M5-A（`#129` / PR `#132`）已与 M5-B（`#131`，`1684e663`）完成合流**：本分支 `git merge origin/main` 后 `shell.rs` 中栏结构为「时间线在上（`flex_1`）、输入舱在下（`composer::render_for_window`）」，两侧组件均未删除；`lib.rs` 同时声明 `timeline` 与 `composer`；合流后 `cargo check/clippy/test -p soxu-desktop`（**177 项**）与增量 `check-all` 全绿，AOCI 重新对齐。
14. **M6 三路实现的前置契约已由 `#136` 契约 PR 冻结（见上）。** 后续 `scripts` / `schedules` / `pty` 三路实现 PR 必须遵守两条衔接红线：①在 `RpcCommand` 中 1:1 转发 `ScriptCommand`/`ScheduleCommand`/`PtyCommand` 并补齐 `dispatch_command` 分支，禁止另起一套请求类型；②客户端未声明 `DaemonFeature` 对应能力前，不得下发 `RpcResultData::{ManagedScript,Schedule,ControlledPty}` 与 `DaemonEvent::{ScriptLifecycleChanged,ScheduleActivity,PtyActivity}`。移动端 `apps/mobile-web/src/lib/daemon-protocol.ts` 与桌面端消费层随实现 PR 同步接入，本契约 PR 未触碰前端。

## 2026-12-22

本期快照中的“当前”以采集日为准，下一步与授权按实时看板核对。

## 2. 当前阶段（2026-12-22）

### 2.1 主线与交付口径

- **主线基线**：`main` 在 `#405`（`9572453274563a221250f081300dc9e829b876f0`）后依次 squash 合入 `#403`（`d30c446e166c9fecefcdbcf7478fd4b238adfcc0`）、`#404`（`f328e423cc19971501ec5a779d5af24a7bbb0e2d`）；G2-A `#402` 已随 `3baade08fd19b25d0ee64433208c0284cbed7dcf` 合入并关闭 `#400`。旧 G2 台账 `#406`（`41bf132`）已合入；随后合入 G2-B 时间线卡片代码字体 `#407`（`8ef89051dbd3a8220cf39061bf045fd605aaaa85`）与离线类型化夹具 `#408`（`c9fc366c0e8a1e0d60e90b5c6fbda28701767154`，本轮主线与实机取证基线），并依次 squash 合入 `#409`（`d4f4425`）、`#410`（`762dc0f`）、`#411`（`cb86d41`）、`#412`（`65a66ba`），随后依次 squash 合入 G2-B 台账 `#413`（`f98b093`）与 Wave G3-A `#414`（`8cfc905`）；当前最新 `main = 8cfc905a7003e0b7d25916843ac9a48ff2de1c1c`。已合入的 `#410`/`#411`/`#412`/`#413`/`#414` 实施与独立审查工作树均已回收，`qa-g2b-timeline-fonts-20261219`（`c9fc366`）受保护取证树保留。G1-A+B 合并实机回归与 P2-1/P2-2 观察项已闭环，G1 台账由 `#401`（`3098edc`）收口。`#305` / `#307` / `#308` / `#309` 仍为 `OPEN`；Wave G3-A 已随 `#414` 合入，后续可选工作见 §2.6。
- **已合入工作区已回收 / 候选证据另存**：G2-A 独立修复 `#403`（`fix/g2a-composer-20261218`）和 G2-B 字体设置首批 `#404`（`fix/g2b-font-settings-20261218`）已 `MERGED`；两业务工作树与本地分支已回收、远端分支已随合入删除，工作区清单已无对应业务树。候选与预览证据另存为只读备份，目录按候选 SHA 前缀（`786bdca` / `171cf00` / `a725aee`）保留，旧证据仍按对应候选与 SHA 归属，不改挂合入版名下。本轮 G2-B 的 A 轮与输入诊断证据保留在原 QA 工作区，未重打包、归档或清理。
- **G1-A 交付事实（`#384` / PR `#388` / `7e70992`）**：修复弹窗/抽屉/分隔条画序与命中序（Dialog/Sheet 退场 `inert()`、reduced motion 首帧收束、关闭后还焦并恢复分隔条可拖）、调度中心工具坞与命令面板入口（专用 `Effect::OpenSchedules`，离线/无工作区/无 `schedules` 能力显示降级原因，只发既有只读 `ListSchedules`，不写调度）、命令面板定位/滚动/中英文别名（`set/settings/设置` 等收敛到唯一命令）、工具坞宽窄屏展开与键盘可达、`800×480` 搜索裁切与底栏重复计数、空态单输入舱、首次引导计数/平台快捷键、隔离预览偏好保存与脱敏失败提示；独立审核 R2 对 head `0537bac` APPROVE（`P0=0/P1=0/P2=4`）。macOS CI 失败后返工修复红绿灯左内边距导致工具坞锚点错位（新增 `dock_anchor_right_edge(titlebar, inset)` 与跨 `inset=0/78` 纯逻辑回归）；Windows/Linux/macOS Rust、Format、Greptile、PWA 通过。
- **G1-B 交付事实（`#385` / PR `#390` / `28b7884`）**：输入舱 `+` 菜单单一来源 `PlusMenuAction` 与真实接线、运行中 `Enter` 遵从所选投递模式且空草稿组合键不触发 `StopTurn`、时间线远端消解审批/提问卡收敛审计行并停止重绘、高危审批默认焦点落「拒绝并指导修改」且 `Enter` 不批准、检查点胶囊整体只读 `PreviewCheckpoint`、受控终端 Esc 只向 PTY 发送一次 `\x1b` 且模态/面板/设置/分诊/引导优先、终端背景改主题令牌 `surface_terminal`、新增 4 个三语键；主导者两次范围裁决 `G1B-385-SCOPE-terminal-esc-tests-v1` 与 `G1B-385-SCOPE-focus-guard-v1`（见 ADR-018）；独立审核 R1/R2 REQUEST_CHANGES 后 R3 对 head `5c0581c` APPROVE（`P0=0/P1=0/P2=4`），修订含左右抽屉焦点守卫、浅色终端 ANSI 配色令牌化与对比度断言、斜杠命令焦点归还；CI 三平台 Rust 与 PWA 通过。
- **G1-A/B 合并实机复验与观察项修复（`#392`–`#399`）**：`#395`（`7904094`）合入 G1-A+B 合并后报告 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`（150 行，68 张 PNG+sidecar，`verify-evidence.ps1` 退出 0）；复验在 `5740e93` 首轮阻塞上报 P1 `#393`（输入舱 `+`/权限/移交浮层无背景/描边/圆角，800×480 顶入标题栏），`#394`（`c490ff7`）以统一 `anchored_panel` 表面外壳（`surface_floating`/`border_strong` 1px/`RADIUS_MD_PX`/`ScrollArea`）与纯函数 `place_overlay`（安全顶边 `TITLEBAR_HEIGHT_PX + 8`、底边锚输入舱上沿、宽 `min(320, W−16)`）修复后复验通过。`#397`（`f084994`）修复 `#396` 两项观察：P2-1 根因为绘制期 `flush_runtime_bindings` 调 `TimelineView::apply_snapshot` 时 GPUI draw-phase 吞掉 `cx.notify()` 且 `.cached()` 复用旧帧，拆为 `flush_render_bindings`（render 只同步绑定、不提交快照）与 `flush_timeline_if_due`（`tick` 与 `apply_daemon_update` 非绘制期提交）并新增真实事件路径回归 `shell/tests/remote_repaint.rs`；P2-2 以 `menu_row_with_reason` 标签与原因分行换行并补 320px 回归。`#399`（`bae5514`）追加修复后实机快速复验（70 行、33 张 PNG+sidecar，新二进制 desktop `F9FEFAD2…`/daemon `24BB03B5…`）：P2-1 无输入静置在 reject `+2.023s`、approve `+2.010s` 自动出现审计行并至 t5/15/18s 同哈希（`4FC257FE…`/`B0EB7E35…`），P2-2 禁用原因完整换行（`18DCBE96…`、`3E68324D…`、`BB16C3CF…`、`77827D48…`）；既有审批默认焦点/Enter 不批准/鼠标允许回归通过。**P2-3 未修复**：`deferred` 浮层 UIA 树仍未暴露菜单项节点，列为后续无障碍专项；物理 IME/读屏/90Hz+ 真屏/macOS/Linux 真机等未验证边界保留。
- **治理门禁历史与现状**：G1 台账曾记录 `main` 上 `d230d68` 与 `8e9a62d` 缺少 Git Emoji 前缀。`#402` 合入后的 `main` push 与 `#403`/`#404` 的旧远端运行均被滚动历史标题检查阻断（失败标题 `Refine GitHub language statistics` 属主干祖先 `d230d68`），独立 Gitleaks 因前序失败为 `skipped`；这些是旧治理红灯，不是 G2 新业务失败或密钥命中。`#405` 已修正增量标题范围且未缩减扫描，后续 PR/主线运行与旧失败分别留证于 §2.5，不能互代。
- **本轮交付口径**：只交付 **GPUI 程序版预览**；Web/PWA 预览保留既有验收记录，不作为本轮交付物或完成判据。
- **可交付程序版 r5（当前）**：`target/preview-evidence/package-20261207-r5/`，17 成员（清单 16 项 + `manifest.json` 2,805 B / `0F90F5B5B006B6C937C7FFA13AAAFEE2DFF141027F99264267ED0C46A160CC33`）。一键包 `target/preview-evidence/soxu-gpui-preview-20261207-r5.zip`，8,466,295 B，SHA-256 `2202B55360D0F9D476F4293FABE10A4D5F74E6C996508755A9CFFB8F542CB80A`，17/17 成员 CRC 与目录集合一致。包内 `soxu-desktop-preview.exe` 24,496,128 B / `8FC34B03A49DA270FCC9E268173C8864CCA93D95DAF35A40329DDBE7D899056F`，构建自 `359e0c35da5cf7209db2835058ab86c0bfa8ae3a`（与合入 `main` 的 `359e0c3` 同源）。4 次独立 PID 冷启动（静态夹具 41828/31644 → `39A781EC…` 52,852 B；空态 5952/14228 → `B69EA0E0…` 43,711 B）同场景逐字节一致；64 张带 sidecar PNG 经 `verify-evidence.ps1 -FailOnMissingSidecar -RequireInteractionChain` 退出 0（0 未登记 / 0 散列不符）；`SOXU_FRAME_LOG` 四段静置 3 秒 0 重绘。三个启动入口均把应用数据隔离到 `%TEMP%/soxu-preview-r5/appdata`（可用 `SOXU_PREVIEW_APPDATA` 覆写），静态与压测夹具不依赖 Daemon，空态入口尝试连接隔离端口 `127.0.0.1:18699`（无 daemon 时提示未连接）。
- **历史预览包 r4 / r3 / r2 / r1（仅保留入口）**：r4 `package-20261205-r4/` / `soxu-gpui-preview-20261205-r4.zip`（7,523,386 B / `BD5F0687…CC2E`，二进制 `B9B78AE0…E67F` 构建于 `56935eb`，已由 r5 替代）；r3 `package-20261130-r3/` / `soxu-gpui-preview-20261130-r3.zip`（6,315,700 B / `140520F5…251`，构建于 `b1ca332`）；r2 `soxu-gpui-preview-20261130-r2.zip` 4,957,346 B / `A65F1BFD…430`；r1 `soxu-gpui-preview-20261130-r1.zip` 4,666,060 B。四者只作历史入口，不再是当前交付。
- **边界**：r5 与 r1–r4 都是**本地预览证据，不是发布资产**，不进入 `mirror-release` 的四平台归档白名单，也不代表 `v0.1.0` 已发布（§2.4）。`#309` 与 `#305` 保持 **OPEN**。**硬件边界（Wave F3 实测）**：Anode doctor 将座席标注为软件渲染适配器并报告 `DWMFRAMEINTERVAL` 未设置、30 fps 上限，帧间隔 P95 受动作停顿与 30 fps 节拍共同影响，**不能换算成持续刷新率**；物理 90Hz+ 显示器、真实读屏软件播报与物理键盘原生中文 IME 候选窗均未实测，本轮不作冒充。**Wave F3 非阻断观察项**：① `en-US`/`zh-TW` 下仅顶栏、标题栏、状态栏与少量语义角色标签跟随语言，设置中心整页、侧栏与右栏页签仍为简体中文（三语 UIA 各 42 条名称按位置对齐后仅 5 条不同，i18n 处冻结期）；② 命令面板输入 `set` 匹配数归零，未命中中文「设置」命令；③ 工具坞「定时任务」离线态点击与 UIA `invoke` 均无面板、无降级提示；④ 命令面板存在过滤词时需二次 `Esc` 才关闭，关闭后焦点落在窗口与系统菜单栏而非标题栏搜索触发器；⑤ 隔离 `LOCALAPPDATA` 下切主题报「保存偏好失败」，`onboarding.json` 正常而 `preferences.json` 缺失（`8174b97`/`05d4bcf`/`359e0c3` 三个基线一致复现，非本轮引入，根因待查）；⑥ 窄视口 AccessKit 偶发只暴露 10–18 节点，重取快照后恢复；⑦ `800×480` 瞬时 Toast 局部覆盖输入舱右下区。（2026-12-17 G1 合并实机复验已确认命令面板英文别名 `set`/`theme`/`pair`/`schedule` 与中文「设置」、调度中心离线降级、双段 `Esc` 还焦及隔离偏好落盘/重启恢复通过，见 §2.1 与 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`；设置中心等三语动态切换随后由 `#402` 合入，合入后发现的繁中命令分组漏译与双侧栏输入舱叠字随后由 `#403` 修复并合入。）
- **进程盘点（2026-12-07 复核）**：Wave F3 验收全程使用隔离端口 `127.0.0.1:18699` 与隔离 `%TEMP%/soxu-preview-r5/`，收口后 `18699` / `7698` 均零活动监听，零残留 `soxu-*` 进程，Anode Session 4 恢复 `1280×720@100%` 且租约已归还，F 盘可用约 **73.4 GiB**（`target/preview-evidence/` 按保护规则保留）。
- **旁路预览入口（非本轮交付物）**：静态 Mock <http://127.0.0.1:4176/desktop.html>（`dist-preview/desktop.html`，750,562 B，Mock 数据、不接 Daemon）；真实 PWA <http://127.0.0.1:4177/>（同源代理 `/api`、`/ws`，真实 daemon `127.0.0.1:7698`，配对码 `/__preview/pairing`）。
- **门禁**：Windows/Linux/macOS ARM64 Rust + PWA + 格式 + 隐私 + `CI Gate`；合入统一 `gh pr merge --squash --delete-branch --match-head-commit <reviewed_sha>`。

### 2.2 GPUI 程序版取证现状（证据：[`desktop-preview-fixture-2026-11-30.md`](../dev/desktop-preview-fixture-2026-11-30.md)，window 尺寸建图 + `ClientToScreen` 客户区裁剪）

| 场景 | 逻辑 / 物理客户区 | DPI | PNG 字节 / SHA-256 | 结论 |
| :--- | :--- | :--- | :--- | :--- |
| 夹具 `1023×640` | 1023×640 / 1534×960 | 144 / 1.5 | 42,702 / `079DD29E…` | Regular 断点，导航轨无裁切 |
| 夹具 `800×600` | 800×600 / 1200×900 | 144 / 1.5 | 37,312 / `E92A769C…` | Drawer 下五类行可见，导航轨无裁切 |
| 夹具 `800×480` | 800×480 / 1200×720 | 144 / 1.5 | 32,677 / `A79CFDE4…` | 横向无裁切；矮视口由输入舱遮挡下方内容，属纵向空间不足 |
| 夹具 `1138×640` | 1138×640 / 1707×960 | 144 / 1.5 | 55,778 / `F7C26FC4…` | Wide 右栏 Docked，正文与导航轨均无横向裁切 |

- 四个尺寸的活跃/普通刻度等效宽度均为 23.84 / 14.82 物理 px（设计 24 / 15），右缘余量 0.08 物理 px；旧 `screenshots/` 四张按 client 尺寸建图，右侧少 11 px，只保留作历史对照，**不得用于裁切判定**。
- **6 分钟静态夹具采样**（37 × 10 s，PID 46988）：工作集 53.26 → 53.51 MB（峰 53.51），私有提交 45.06 → 36.95 MB（峰在首样本），句柄 512 → 495（峰 515），线程 38 → 35（峰 40），TCP 37 点全为 0；`WM_CLOSE` 退出码 0，关闭 29–37 ms，无残留。**只覆盖 6 分钟静态夹具短窗，不宣称无泄漏或已完全回收。**
- **2026-11-30 独立复核（DPI-aware V2，150% DPI）**：原生窗口类 `Zed::Window`、标题 `Soxu`，默认真实客户区 1680×1080；四栏、时间线、工具卡、审批卡、输入舱、右栏、状态栏、导航轨全部可见。5 次启动（4 次夹具 + 1 次空态）均正常，`WM_CLOSE` 退出码 0、关闭 27–42 ms、无残留预览进程、TCP 全程 0；126.2 s / 25 点采样工作集 37.92→37.91 MB（峰 38.00）、私有 35.68→28.37 MB、句柄 362→356、线程 26→24。首轮 `fixture-wide*.png` 报出的「输入舱/右栏缺失」属 DPI-unaware 取证伪影，**已作废**，不作为产品缺陷。
- **r3 复现性与 r2→r3 零回归（2026-11-30）**：同一 r3 二进制两次独立启动（`fixture-default-run1/run2`、`empty-default-run1/run2`）截图 SHA-256 完全一致（fixture client `53E8C006…` / window `811A45A3…`；empty client `FFB56EFE…` / window `D3C77C05…`），取证可复现；静态夹具默认窗口截图与 r2 同场景逐字节一致（client `53E8C006…`、window `811A45A3…`），即 r2→r3 **渲染零回归**。Wide 用例客户区 1707×960 物理 / 1138×640 逻辑，主图 `F7C26FC4…`（55,778 B）与 r2 同场景一致。5 次原生启动 + 1 次 `.cmd` 启动均通过：静态夹具 3 次 TCP=0，空态 2 次 TCP=2，DPI 144，关闭 26–39 ms，总残留 0。关闭期控制台日志边界见 §3.4。
- **独立 Anode 复核（2026-11-30，seat 会话 4，150% DPI）**：由独立 `pi` 子代理在后台 Anode seat 完成，主桌面截图已作废、未计入证据。r3 zip 6,315,700 B / `140520F5…251`，按 manifest 对普通文件逐项核验 **23/23** 通过；静态夹具起窗 661 ms，客户区 1680×1080 物理 = 1120×720 逻辑，TCP=0，关闭 27 ms / 退出码 0 / 残留 0；真实 Daemon 空态起窗 807 ms，TCP 为 2 条（其中 7698 一条 Established），状态栏显示「守护进程已连接 · v0.1.0 · 项目 0 / 工作区 0 / 会话 1 / 待审批 0」；60 点 × 10 s / 590 s 采样工作集 74,043,392 → 47,697,920 B（峰 74,043,392）、私有 38,825,984 → 38,584,320 B、句柄 600 → 575、线程 43 → 36、TCP 恒 2/1，关闭 65 ms / 退出码 0 / 残留 0。**这是短/中窗只读证据，不宣称无泄漏。**
- **工具卡交互与证据 SHA**：`PostMessage` 合成鼠标消息两轮无变化；改用 Anode seat 真实输入，按像素边界取卡头中心 `seat(1174,541)`，完成展开 → 折叠 → 展开三态往返。折叠态 client `222CE09B…4582C`（60,156 B），恢复展开态回到 `53E8C006…98DDB`（60,378 B）；静态夹具与真实连接 client/window 截图分别与 r3 包内证据逐字节一致。**不得把合成消息失败写成产品不可交互。**
- **窗口边界候选缺陷**：`crates/soxu-desktop/src/main.rs:84-89` 使用固定 `Bounds::centered(None, size(1120,720), cx)`，没有按显示器可见区钳制；在座位 `1280×720 @150%` 下外框 1702×1091 物理 px，纵向溢出。参考 padu 的 `apps/desktop/src/app.rs:527 default_window_bounds` → `compute_default_window_bounds(display.visible_bounds())`（可见区 90%/88% + MIN 下限）可作为后续修复参照；本轮未改业务源码，单列候选，不与内存泄漏混同。

### 2.3 最近合入（`#286`–`#414`）

| PR / Issue | 合入 | 内容 |
| :--- | :--- | :--- |
| `#414` / `#305`、`#307`、`#308` | `8cfc905` | Wave G3-A 真实守护进程业务写链路端到端闭环：`soxu-desktop` `[dev-dependencies]` 接入工作区既有 `soxu-daemon`/`axum`/`tempfile`（零新增外部 crate），新增 `tests/real_daemon_write_e2e.rs` 及 `{support,proxy,shell}.rs` 覆盖 5 条真实进程内 `soxu-daemon`（真实 Axum WS + SQLite WAL + 真实跨平台脚本子进程/PTY + 子进程隔离 `#[gpui::test]` 挂载 `WorkbenchShell`）业务写链路；R1 切换至生产唯一 `shell::snapshot_events::apply` 时捕获并真修生产缺陷 `DaemonEvent::PairingDeviceUpdated` 漏折叠至 `StateSnapshot.paired_devices`（补齐 `CreatePairingOffer → ClaimPairing → RevokePairedDevice` 闭环），同步清零 Greptile 全部 3 条评论（独占 `TempDir`、生产折叠复用、PTY 拼接命令防回显假通过）；R2 对 `ce5e2ff` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=4`），Greptile `APPROVED`，三平台 PR CI `50842716244` 全通过 |
| `#413` / `#305`、`#309` | `f98b093` | G2-B 台账收口（同步 `#409`–`#412` 合入、CI 与未闭合边界）；R1 对 `8376330` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=3`），Greptile `APPROVED`，docs-only PR CI `50812873773` 与 `main` push CI `50813881512` 通过 |
| `#412` / `#305`、`#309` | `65a66ba` | G2-B 5 项排版与阅读设置真接线（`ui_line_height` 正文与列表 marker 行高、`code_size_px` 覆盖 CodeView/Diff/Terminal（含 PTY `size_for_area_with_font` 与统一 `16/13` 行高比例及 `ResizePty` 重发）/工具卡/审批卡、`tab_size` 覆盖 CodeView 与 Diff、`show_line_numbers` 含 CodeView 粘性不透明左槽与动态槽宽及 Diff 动态槽宽、`code_word_wrap` 真折行与整块底部唯一横滚条、Timeline/RightPanel 精确观察签名、5 项三语 hint 键；`code_ligatures`/`timestamp_format` 保持 `PERSISTENCE_ONLY`）；R1/R2 拦截并清零 Greptile 2 条 P1 及 1 处假通过测试，R3 对 `660ade8` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=4`），Greptile `APPROVED`（9/9），PR CI `50809934842` 8/8 通过，`main` push CI `50812104848` 通过 |
| `#411` / `#305`、`#309` | `cb86d41` | G2-B 剩余字体消费者收口（`CodeView`/`Terminal`/`RightPanelView` 观察者/`Button`/`Popover`/`Composer`/`Commit`/`input_refresh`/`TextEditor Layout` 换字体保光标可见/`TextField ShapedLine`）；吸收 Greptile P2 并经变异反证防假通过；R3 对 `f6350ae` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=0`），Greptile `APPROVED`，PR CI `50750790294` 与 `main` push CI `50752541037` 通过 |
| `#410` / `#305`、`#309` | `762dc0f` | 修复 `Collapsible` 折叠面板展开正文裁切与初始态/淡出反向缺陷，拆分测试至 `collapsible_tests.rs` 并改确定性虚拟时钟、清零 `.expect()`；R3 对 `dfddeb8` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=2`），Greptile `APPROVED`，PR CI `50737101558` 与 `main` push CI `50738373367` 通过 |
| `#409` / `#309` | `d4f4425` | 交接 G2-B 时间线字体实机取证与输入诊断报告（`docs/dev/desktop-preview-qa-g2b-fonts-2026-12-20.md`）；PR CI `50559828747` 与 `main` push CI `50560583418` 通过 |
| `#408` / `#309` | `c9fc366` | 类型化离线预览夹具覆盖工具卡、审批卡渲染入口；实机字体矩阵未验 |
| `#407` / `#309` | `8ef8905` | 工具卡伪命令、展开输出与审批卡命令接通代码字体族 |
| `#406` / — | `41bf132` | 旧 G2 合入与 CI 台账收口 |
| `#404` / — | `f328e42` | G2-B 字体首批：即时应用、持久化/重启恢复与缺失字体回退、窄窗字体下拉键盘交互；不是设置全量接线 |
| `#403` / — | `d30c446` | G2-A 修复繁中命令面板分组漏译、双侧栏并排时输入舱控制行叠字；非阻断 P2 留待后续复核 |
| `#405` / — | `9572453` | 修正 Git Emoji 增量标题校验范围，隔离每次 `main` push 的 CI 并发组；保留显式历史审计、扫描与 hooks，业务修复由 `#403` / `#404` 各自合入 |
| `#402` / `#400` | `3baade0` | G2-A：桌面三语动态切换覆盖设置中心等界面；合入后实机发现的两项缺陷已由 `#403` 修复并合入 |
| `#401` / — | `3098edc` | 收口 G1 实机复验、观察项与 AOCI 台账 |
| `#399` / `#398` | `bae5514` | `#396` 修复后 Anode 快速实机复验：追加报告 70 行（33 张 PNG+sidecar；新二进制 desktop `F9FEFAD2…`、daemon `24BB03B5…`）；P2-1 无输入自动重绘在 reject `+2.023s`/approve `+2.010s` 出现审计行且 t5/15/18s 同哈希（`4FC257FE…`/`B0EB7E35…`），P2-2 禁用原因完整换行，既有审批焦点/键盘/鼠标回归通过；未验证边界保留，P2-3 不在本轮范围 |
| `#397` / `#396` | `f084994` | 修复 P2-1 远端消解静置不重绘（绘制期 `cx.notify` 被吞 + `.cached()` 旧帧：拆 `flush_render_bindings`/`flush_timeline_if_due` 于 `tick`/`apply_daemon_update` 提交，新增 `shell/tests/remote_repaint.rs` 真实事件通道回归）与 P2-2 320px `+` 菜单禁用原因换行（`menu_row_with_reason` 分行换行 + 320px 回归）；未改协议/Daemon/依赖 |
| `#395` / `#392` | `7904094` | 新增 G1-A+B 合并后 Anode 隔离实机复验报告 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`（150 行，68 张 PNG+sidecar，`verify-evidence.ps1` 退出 0）；记录 `#393` 浮层阻塞、`c490ff7` 复验通过、P2-1/P2-2/P2-3 观察项与未验证边界 |
| `#394` / `#393` | `c490ff7` | 输入舱 `+`/权限/移交浮层统一 `anchored_panel` 表面（`surface_floating`/`border_strong` 1px/`RADIUS_MD_PX`/内部 `ScrollArea`）与 `place_overlay` 800×480/1280×720 安全定位、320px 宽度、滚轮与键盘可达；新增纯几何/真实宿主/滚动/键盘回归 |
| `#390` / `#385` | `28b7884` | G1-B 交付：输入舱 `+` 菜单单一来源与真实接线、运行中投递模式按键契约、时间线远端消解收敛不重绘、高危审批默认焦点拒绝且 `Enter` 不批准、检查点胶囊只读预览、终端 Esc 只发 PTY 且模态优先、终端主题令牌与浅色 ANSI 令牌化；主导者两次范围裁决（Esc 测试与 `shell/runtime_frame.rs` 焦点守卫）；R3 对 head `5c0581c` APPROVE（`P0=0/P1=0/P2=4`），抽屉焦点守卫/浅色终端对比度/斜杠命令还焦闭环，三平台 Rust 与 PWA 通过，`#385` 关单 |
| `#388` / `#384` | `7e70992` | G1-A 交付：弹窗/抽屉/分隔条画序与命中序、调度中心只读入口与降级、命令面板定位/滚动/中英文别名、工具坞宽窄屏与键盘可达、`800×480` 搜索裁切与底栏计数、空态单输入舱、引导计数/平台快捷键、隔离预览偏好保存与脱敏失败提示；macOS CI 后修复红绿灯 `inset` 工具坞锚点偏移；R2 对 head `0537bac` APPROVE（`P0=0/P1=0/P2=4`），三平台 Rust、Format、Greptile、PWA 通过，`#384` 关单 |
| `#386` / — | `2b85959` | 协作治理与台账维护 |
| `#383` / — | `0179252` | 修正代码索引 25 处悬空 R 源码引用（100% 可解析） |
| `#382` / — | `6cca06f` | 全仓 AOCI 认知索引收口（725/725 条目、当时 findings 清零） |
| `#381` / — | `ae32862` | 收口 Wave F4-A 台账，同步 F1–F3 与 `r5` 交付并更新经验库 |
| `#380` / `#360` | `4a17630` | Wave F3 交付：Anode Session 4 真机验收 + `r5` 本地预览包（`package-20261207-r5/` 17 成员 / `soxu-gpui-preview-20261207-r5.zip` 8,466,295 B / `2202B55360D0F9D476F4293FABE10A4D5F74E6C996508755A9CFFB8F542CB80A`）；矩阵 A 五视口×双主题 14 张、矩阵 B 三语言×双主题 12 张、矩阵 C Popup/Modal 31 张、矩阵 D UIA 44 份快照（均 `truncated=false`）、矩阵 E 帧探针 20 段、矩阵 F 共享包冷启动；64 张带 sidecar PNG 过 `verify-evidence.ps1`，`SOXU_FRAME_LOG` 四段静置 3 秒 0 重绘；三项 P1 复验闭环，`#309`/`#305` 保持 OPEN |
| `#379` / `#360` | `359e0c3` | 长提示 Toast 越界修复：Toast 宽度按客户区右边界钳制并保留关闭按钮可点区；UIA 提示范围右缘 1236 < 客户区 1288，`800×480` 最右像素 747 / 右留白 52 px（对照 `05d4bcf` 基线右缘触边 1279、UIA 溢出 22 px） |
| `#378` / `#360` | `05d4bcf` | 输入舱左控制行 ARIA 文本与 28 px 图标按钮叠撞修复；Dark→Light 切换后已挂载 Markdown 正文即时转深色，`800×480` 与 `1280×720` 下 `+`/权限/`@移交` 三项分离零叠字 |
| `#377` / `#360` | `8174b97` | 首次引导可见时 `Ctrl+,` 叠开设置并夺焦修复（引导期拦截设置与命令面板快捷键）；设置分段控件改为按单格宽而非整条总宽等分，11 处调用零压字，实测主题分段 75/76/75 px |
| `#376` / `#360` | `6d5f939` | Wave F1：全仓 `-Strict` 视觉卫生与 `>750` 行阻塞体量清零，超限文件按职责拆分 |
| `#375` / `#360` | `6b2a7ca` | Wave F2：多场景版本化黄金夹具集（`rich`/`empty`/`stress-200-turns`）与保留策略压测 |
| `#374` / `#359` | `4a4eb9e` | `docs/ops/PROGRESS.md` 收口 Wave E1/E2 合并基线并切换至 Wave F（`#360`）看板 |
| `#372` / `#359` | `6b86fa1` | Wave E2 交付：7 分区设置中心（`ResetAll` 复位、自定义强调色 `#RRGGBB`、字体降淡与实时样张、第 6 区切层进配对、第 7 区可折叠 7 级色彩令牌含 `surface_terminal` + 分类快捷键表）、提交/回退预演闭环、配对选项 A（`Icon::QrCode` + `ClaimPairing` + 1s 自持倒计时）、诊断四宫格/CLI 矩阵/环境脱敏、原生历史与首启闭环、调度 `UpdateSchedule` 与双能力门控、Inbox 分组批量已读及 Search `12vh` 对齐；R2 `[APPROVE]`（`P0=0/P1=0/P2=2`），`666 passed`，CI 7/7 绿，`#359` 关单 |
| `#373` / `#359` | `8af097a` | Wave E1 交付：右栏五页签、真 Split 双栏 Diff 补丁点击与批注写回输入舱、Checks 跨工作区/同工作区换会话作用域失效与同步失败可重试闭环、Artifact 空态剪贴板禁用及全宽审阅门控、原生单行 `typography::current` 对齐 `18px` 虚拟行；R3 `[APPROVE]`（`P0=0/P1=0/P2=3`），`640 passed`，CI 7/7 绿 |
| `#371` / — | `be22fb7` | `.gitattributes` 语言统计排除：`linguist-detectable=false` 排除 `.ps1`/`.sh`/`.py`/`.cs` 与 `scripts/**`/`.githooks/**`/`.github/**`/`.aoci/**`/`.pi/**`/`fixtures/**` 等非 Soxu 代码统计 |
| `#370` / — | `de88513` | `docs/ops/PROGRESS.md` 同步 Wave E0/B/D/C 基线与 Wave E1/E2 看板 |
| `#368` / `#356` | `f4d9ace` | Wave C 交付：时间线 `timeline/{cards,gate,view}` 拆分、`gpui::list`（`list_sync.rs`）真实虚拟化、五类 Oryn 工具卡生产限流投影（`project_tool_target`）、审批/提问卡柔和边框与 200ms 坍缩、贯穿线检查点与选区引用写入输入舱（`QuoteSelection -> ComposerView::append_quote`）；R2 `[APPROVE]`（`P0=0/P1=0/P2=6`），`lib 561` + 集成全绿，CI 全绿，`#356` 关单 |
| `#369` / `#357` | `3b44a7a` | Wave D 交付：`composer/{view,stats,mod}` 拆分、三态悬浮输入舱（760px/#212121/22px）、一体化 `Agent·模型·思考` 选择器与 `lost-controls` 微提示、三色 `ProgressRing`、`SessionStatsPopover`、变更药丸与挂耳队列、`250ms` 防抖 `SaveDraft`、`#` 空态防吞 Enter 与 5 条既有回归用例恢复；R2 `[APPROVE]`（`P0=0/P1=0/P2=6`），`590 passed`，CI 全绿，`#357` 关单 |
| `#367` / `#355` | `4668c2b` | Wave B 交付：`shell` / `ui` 拆解与 `ui/{widgets,text_field}.rs` 清零、`PreferencesStore` 托管偏好、空态单输入舱、顶栏 HoverExpandDock、左栏项目/Worktree 树与归档区、会话页签与子代理轨、底栏五态与计数修复；R2 `[APPROVE]`（`P0=0/P1=0/P2=8`），CI 全绿，`#355` 关单 |
| `#366` / — | `f40e7b7` | `.gitattributes` 工程优化：脚本/Hooks LF 强制、Rust/TS/Markdown diff driver、二进制标记与 `linguist-generated` / `export-ignore` 归一化 |
| `#365` / `#358` | `0974336` | Wave E0 交付：只读协议/Daemon `GetEnvironmentDiagnostics`（Magpie 双态拓扑 + 7 CLI）与 `ListNativeHistory`（本机原生会话只读列表）；R1 `[APPROVE]`，`1150 passed`（`17 ignored`），CI 全绿，`#358` 关单 |
| `#364` / — | `b3336b4` | Wave A1 跟进治理：`check-all.ps1` 与 `ci.yml` 补齐 `--examples` 测试覆盖及台账收口 |
| `#363` / `#354` | `e059847` | Wave A2 交付：`crates/soxu-ui` 组件拆分（`components/mod.rs` 收敛）、45+ Lucide 图标与 7 CLI 品牌 SVG 入库 `src/assets`、完整 Popup（ContextMenu / Menu / Popover 与焦点管理）、`TypographyConfig` / `UiLabels` / `motion.rs`、`MarkdownView` 与跨段拖选/代码高亮；主控 R1 六条阻断（B1–B6）在 PR 内返工后合入，**B6 跨段拖选在 `crates/soxu-ui` 内实现、未降级为整段选择** |
| `#362` / `#353` | `d18db41` | Wave A1 交付：三语同源 i18n 生成器 `scripts/sync-i18n.mjs`（`zh-CN`/`zh-TW`/`en-US` 320 键，移动端 TS 与桌面端 Rust 生成物同源）与 `scripts/verify-gui-hygiene.ps1` 视觉卫生防呆门禁 + 回归自测入库，同步补齐 `check-all.ps1` 自测接线、`soxu-gui-visual-spec` 与 `REVIEW-TEMPLATE` 体量口径；共 17 文件，远端三平台 CI `8/8` 全绿，`#353` 关单；主控审核遗留 P2-1/4/5/6/11 由本波 `#353-FOLLOWUP` 跟进修复 |
| `#351` / `#340` | `3cb9890` | `crates/soxu-ui` 独立交互式 Gallery 示例页（`cargo run -p soxu-ui --example gallery`，涵盖 3 组 20+ 控件、Light/Dark、320px 窄宽尾部省略、GPUI 减弱动效标志及模拟开关、`SOXU_FRAME_LOG` 采样）；`Cargo.toml`/`Cargo.lock` 仅 `[dev-dependencies]` 最小同步同源 `gpui-pre-platform = "=0.3.14"`；同步移除 `AGENTS.md` 与 `gpui-component-workflow/SKILL.md` `[待确认]` 标注；独立审核 R1–R2（`P0=0/P1=0/P2=0`，库 62 + Gallery 12 全绿），三平台 CI 8/8 全绿，`#340` 关单 |
| `#350` / — | `1b0464d` | `#309` 运维台账收口：同步 `PROGRESS` 主线基线至 `32c71a2` 与 `r4` 本地预览包（降级 `r3`），在 `LESSONS` 归档 `L-029` 并新增 `L-045`（活跃表维持 25 条） |
| `#349` / `#309` | `32c71a2` | `#309` Anode Session 4 四视口真机验收与 `r4` 本地预览包交付（`package-20261205-r4/` / `soxu-gpui-preview-20261205-r4.zip`，95 组带 sidecar 截图、`verify-evidence.ps1` 过检、双次冷启动一致）；原子提交闭合 6 项缺陷（`<900px` 左抽屉、ConPTY 点击与键盘实窗回归、左右抽屉双向 Tab 环绕、`<1120px` 右抽屉与分隔条预算、220ms 滑动/减弱降级、退场键入隔离与还焦）；独立审核 R1–R4（`P0=0/P1=0/P2=0`），桌面 560 测试与三平台 CI 7/7 全绿；`#309` 仍保留物理 90Hz+/读屏/原生中文 IME/写链路待办保持 OPEN |
| `#348` / — | `e7f850c` | Wave 3 运维台账收口与 `.gitignore` 精确放行 Pi `.agentrouter-*` 运行期缓存（`LESSONS` 归档 `L-020`/`L-028` 并新增 `L-043`/`L-044`，活跃表维持 25 条） |
| `#347` / `#345` | `80a4499` | Wave 3 落地：中右栏独立 `.cached()` 实体化与双向零重绘回归、`Splitter`/`TextInput`/`CodeView`/`OverlayScrollbar`/`ShortcutRecorder`/`SOXU_FRAME_LOG` 深接、F2/F4/F5 根治（实测正文首字与抽屉居中、三过滤框真实 `FocusHandle` `/` 与 `Escape` 统一、选中有效工作区终端门控与 `Tab`/`Esc`/卸载集中还焦）及全窗无障碍收口；独立审核 R1–R3（`P0=0/P1=0/P2=0`），本地双包 614 项与远端三平台 CI 全绿 |
| `#346` / — | `ab61151` | Wave 2 运维台账收口：刷新 `PROGRESS` 主线基线与队列，在 `LESSONS` 归档 `L-016`/`L-018` 并新增 `L-041`/`L-042`（活跃表维持 25 条） |
| `#344` / `#342` | `ed81eeb` | Wave 2 落地：拆出 `TitlebarView`/`SidebarView`/`StatusbarView`/`OverlayHost` 独立 `.cached()` 实体、同帧共享过渡色板与原生场景 `Pulse`，核心 Chrome 迁移至 `soxu-ui`，根治 F1/F3/F6（含只读副连接 `ServerHello` 握手与主 `EventCursor` / `snapshot_floor_seq` 双轨水位线同步及跨水位/跨广播待结算历史保留、macOS 终端快捷键放行与命令面板 Tab 分区跳转）；独立审核 R1–R9（`P0=0/P1=0/P2=0`），角色 C 独立复跑 596 项、全仓 1,173 项与远端三平台 CI 全绿 |
| `#343` / — | `831f926` | Wave 1 运维台账收口：刷新 `PROGRESS` 主线基线与队列，在 `LESSONS` 归档 `L-001`/`L-007` 并新增 `L-039`/`L-040`（活跃表维持 25 条） |
| `#341` / `#338` | `1e0b966` | Wave 1 底座落地：新建零业务依赖 `crates/soxu-ui`（`theme`/`assets`/`a11y`/`keynav`/`press`/`motion`/`frame_probe`/`redraw`/`measure`/`scrollbar`/`splitter`/`popup`/`text_input`/`text_editor`/`components`），彻底移除 `gpui-component` 与 `theme/bridge.rs`，迁移桌面端至原生 `TextEditor`/`PrepaintMeasure`/`OverlayScrollbar`；独立审核 R1–R3（`P0=0/P1=0/P2=0`），本地双包 573 测试与远端三平台 CI 8/8 全绿 |
| `#339` / `#337` | `f67623c` | GUI 重设计方案（`ADR-015`）与 GPUI 工程规范落地：基于本地 `gpui-pre-0.3.14` 源码实证创建 5 个 GPUI Skill、增量更新 `AGENTS.md` 与编排技能、F 盘构建清理、调整 `.aoci/config.json` 分块至 `4000` tokens；全仓门禁与三平台 CI 8/8 全绿 |
| `#324` / `#308` | `3642861` | 右栏四页签真实数据与交互：`RightPanelState` 单一持有、Diff/Files 走 `GetWorkspaceDiff`/`ReadDiffReview`/`ListWorkspaceFiles`（`skip_reason` 四态、三元组陈旧丢弃、`directory_prefix` 惰性展开）、Scripts/PTY 接线、滚动容器与 `ScrollHandle` 保位、窄屏抽屉；R1→R5 五轮审核，实机修掉 6 个缺陷（pressed 类同源、resize 陈旧/软失败、InspectScript 令牌、滚动 id 改错函数、终端 VT 累积重复） |
| `#326` / `#305` | `114b394` | 开发流程工具入库：`scripts/cargo-slot.ps1`（2 槽 × `jobs=2`）、`scripts/verify-evidence.ps1`（证据 SHA 核对）、`docs/ops/REVIEW-TEMPLATE.md`（六段审核模板 + 声明核对） |
| `#325` / `#323` | `976e854` | PTY 输出泵只转发首片（终端无回显）修复：读泵 `session.rs` 修最小路径，`PTY_PUMP_JOIN_GRACE` 未放宽，新增 Windows 真实 PTY 用例 |
| `#319` / `#316` | `bef0c5f` | 窗口 chrome 实施：自绘三键 46×48（`WindowControlArea` 命中、关闭红底、0ms 状态）、三段拖拽槽、标题栏两态居中 + 渐进收缩、`compute_default_window_bounds` 90%/88% 钳制。首轮审核 1 阻断（pressed 粘滞）→ 返工补 `on_mouse_up_out` + 回归用例 → 二审 APPROVE；CI 三平台全绿 |
| `#318` / `#307` | `7687517` | 输入舱与时间线 MS1：真实编辑与 IME 组合护栏、发送/停止三态投递、权限 6 档、`@` 移交、工具卡、审批/提问卡、`request_id` 关联与回滚、主题桥接单一入口；审核 APPROVE 0 阻断；14 条证据 + 21 条请求帧 |
| `#312` / `#305` | `b6386dc` | 刷新 UI 产品化依赖顺序与进度看板，登记 `#310`/`#311` |
| `#310` / `#305` | `ae92d78` | 登记 UI 产品化波次、依赖顺序与“壳层可渲染但交互未闭环”边界 |
| `#304` / `#210` | `0c19d50` | 收口 Anode 预览复核、真实只读连接采样、资源边界与工作树纪律 |
| `#303` / `#210`/`#281` | `1aec66a` | 刷新合入后看板并登记 Anode seat、工作树唯一性与清理纪律；main push CI `46400090946` success |
| `#302` / `#210` | `6755ce5` | r3 程序预览、M6 发版边界与 AOCI 看板收口；PR CI `46394494554` 与 main push CI `46394805891` 均成功，docs-only 跳过 Rust/PWA |
| `#301` / `#281` | `2b795d0` | AOCI 跨 PR 认知欠账与机器基线收口：`aoci.code.txt` 47 个对象 Entry + 基线指纹；`code_source=335`/`code_entry=335`、`missing/stale/unbaselined/orphan=0`、`findings=0`、`governance_aligned=true`；**完整 Overview/Attestation 仍受 `L-004` 阻塞** |
| `#300` / `#210` | `b1ca332` | `#299` 合入、独立 DPI-aware 预览复核与资源边界收口；§3.1 只读边界、§3.2 短窗实测与 §3.4 风险拆分 |
| `#299` / `#293` | `d18dfa3` | GPUI 只读 Daemon 连接：endpoint 探测与重连退避、首屏快照、事件游标、状态栏五态与计数、有界 UI 通道；`Part of #293`，Issue `#293` 已关闭 |
| `#296` / `#294` | `aac1cc6` | 更正 `PrintWindow` 裁边伪影：旧图按 client 尺寸建图，画面右移 11 物理 px；UI 实际无裁切，`#294` 关闭 |
| `#292` / `#210` | `ff00d9a` | 程序预览、M6 发版 dry-run 与资源治理现状收口 |
| `#291` / `#210` | `8990a73` | 修复后程序版预览证据：四张 DPI 感知截图、裁切逐项目视复核、5 分钟夹具采样与边界声明 |
| `#290` / `#210` | `5046d36` | `--preview-fixture <path>` 只读夹具入口（版本化 JSON + 保留策略）；`canvas_content_width(reserved_width)` 钳制阅读列修复 Docked 裁切；`soxu-desktop` 296 测试通过 |
| `#289` / `#286` | `a006039` | 程序版预览与资源基线收口：release 程序版、10 分钟空态采样、`L-031` 登记 |
| `#288` / `#286` | `11555d9` | `WorkbenchGeometry` 固化逻辑视口高度预算，Titlebar/主体/Statusbar 禁止挤压；DPI 感知实机截图与逻辑断点测试 |


### 2.4 M6-D 发版 dry-run

**本地（已完成）**

| 产物 | 字节 | SHA-256 |
| :--- | ---: | :--- |
| `target/release/soxu.exe` | 4,753,408 | `CC00D02EA930DD2A9BE9CE8FE585D718764D6ED837D89B4C01BB7F2B23B65BCB` |
| `target/release/soxu-daemon.exe` | 13,716,992 | `6FAF1AB87BBF6D42B051D32BA0C1D334654915D1A5ED3A7C7BB2A898BCB63650` |

隔离数据目录 `%TEMP%\soxu-m6-dryrun`、端口 17698；`soxu status` / `soxu version` 均成功，0 项目/工作区/会话；DB 4,096 B + WAL 144,232 B + SHM 32,768 B。全程未建 tag、未建 Release。

**远端（M6 仅剩 `#295` 两项外部授权，均待用户裁决）**

1. **0 tag / 0 Release**：`git tag` 与 `git ls-remote --tags origin` 均为 0 条，`gh release list` 为空。主仓 `Release` 由 `push: tags: v*` 触发，`workflow_dispatch` 也必须给 `version` 且要求对应 `v<version>` 已存在。
2. **主仓未配置 `SOXU_RELEASES_TOKEN`**（`gh secret list -R TanCan1998/soxu` 为空），主仓 `Release` 会在 dispatch 阶段以 `::error::未配置 secrets.SOXU_RELEASES_TOKEN` 失败；联动仓 `TanCan1998/soxu-releases` 仅有 `SOXU_DEPLOY_KEY`，其 `Release` workflow 要求 `TanCan1998/Soxu` 的官方 `v<version>` tag（`v<version>` 或 `refs/tags/v<version>`）。

> 结论：M6 状态是**收尾/外部授权阻塞**，不是已完成。需用户侧动作：确认语义版本 `0.1.0` 并明确授权创建/推送 `v0.1.0` tag、在主仓配置 PAT。**禁止自行创建或推送 tag，禁止在本文、Issue 或 PR 中写「已发布」。**

### 2.5 进行中与未闭合

- **G2-B 剩余字体与 5 项排版设置前端闭环（`#410`–`#412` 已合入，实机与剩余边界保留）**：`#410` 从 `dfddeb8` squash 为 `762dc0f`（PR CI `50737101558`、`main` push CI `50738373367` 通过），`#411` 从 `f6350ae` squash 为 `cb86d41`（PR CI `50750790294`、`main` push CI `50752541037` 通过），`#412` 从 `660ade834964a97e637e629ca7f7e3beb5ea54a4` 经 R3 独审 `[APPROVE]`（`P0=0/P1=0/P2=0/P3=4`）后 squash 为 `65a66ba8f5fd55bf41a6a87c5cfedb692358a6dc`（PR CI `50809934842` 8/8 通过；`main` push CI `50812104848` 已实查为 `completed/success`）。本轮把 G2-B 剩余前端字体消费者与 5 项核心排版/阅读设置接入真渲染；虚拟/无头单测与逻辑审查不能等同于跨平台 GUI 真机验收或物理字形渲染验收。**诚实边界**：`code_ligatures` 仍留在 `PERSISTENCE_ONLY`（需另行核实底层字形/HarfBuzz 能力）；`timestamp_format` 同样留在 `PERSISTENCE_ONLY`（尚无时间线时间戳 UI 设计，不虚构控件）；G2-B 隔离实机字体矩阵仍受阻（见下条与 `#409`）。本轮未触碰 `aoci*.txt`/`.aoci/**`，AOCI 跨 PR 历史欠账仍保持未补齐。
- **Wave G3-A 真实 Daemon 业务写链路端到端闭环（`#414` 已合入，实机与写授权边界保留）**：`#414` 从 `ce5e2ff9880cbbebb5d1184e25ce6ba075e3f2f6` squash 为 `8cfc905a7003e0b7d25916843ac9a48ff2de1c1c`（PR CI `50842716244` 三平台 Rust + Format + Emoji + `CI Gate` 通过、PWA 范围外跳过；`main` push CI `50845587721` 在 2026-12-22 本次核查时为 `in_progress`，如实记录、不臆测后续结果）。本轮以进程内真实 `soxu-daemon`（真实 Axum WS + SQLite WAL + 真实跨平台脚本子进程/PTY + 子进程隔离 `#[gpui::test]` 挂载 `WorkbenchShell`）跑通 5 条业务写链路，并在切换至生产唯一 `shell::snapshot_events::apply` 时修复 `DaemonEvent::PairingDeviceUpdated` 漏折叠至 `StateSnapshot.paired_devices`。**诚实边界**：不依赖真实外网 LLM API 或外部驱动长会话（`native_turns: None` 隔离编排器状态机）；脚本 stdout 不经协议 v1（以子进程标记文件 + `ScriptsState` 退出码双证）；PTY OS 级进程树回收由既有 `soxu-daemon/tests/pty_lifecycle.rs` 覆盖；M3 写入口（`ExecuteRewind`/`ExecuteStructuredCommit`）仍待写授权裁决；跨平台物理真机/读屏/90Hz+/原生中文 IME 及 AOCI 跨 PR 历史欠账仍未闭合。本轮未触碰 `aoci*.txt`/`.aoci/**`。
- **G2-B 时间线卡片字体 `#407` / `#408`（已合入，实机矩阵受阻）**：#408 的 [PR CI `50516186354`](https://github.com/TanCan1998/Soxu/actions/runs/50516186354) 与 [`main` push CI `50517393559`](https://github.com/TanCan1998/Soxu/actions/runs/50517393559) 均成功，PWA 跳过；与实施测试及实机证据分列。固定 `c9fc366` 的实机 A 轮仅确认默认字体下审批命令可见，工具卡两处无实机文字证据，三表面字体矩阵仍未测。02 独立探针鼠标未投递、UIA Invoke 成功；03 仅确认自然显示、未获前景且未发输入。证据与恢复条件见 [G2-B QA 交接](../dev/desktop-preview-qa-g2b-fonts-2026-12-20.md)。
- **G2-A 三语切换 `#402`（`MERGED`，`#400` 已关闭）**：最终已审 head `8760fdde0b259abc15484087adff2e811a061304` squash 为 `3baade08fd19b25d0ee64433208c0284cbed7dcf`，两棵树同为 `749a5bf6d54cd3ebe8bdcfab2d79b1381326f27f`。PR CI run `50082642258`（`pull_request`，head `8760fdde`）为 `completed/success`（8/8）；治理 Gitleaks 实际全历史扫描 273 个提交、`no leaks found`，范围检测自测、编排回归、CI 门禁回归矩阵与发布工作流契约四个条件专项 `skipped`（不计通过）。合入后 `main` push run `50084596391`（`push`，head/checkout `3baade0`）为 `completed/failure`：范围检测、格式、PWA 与三平台 Rust 通过，治理作业在旧 `[Git History]` 步骤被 `main` 祖先 `d230d68` 的 `Refine GitHub language statistics` 阻断，Gitleaks 与四个条件专项均 `skipped`，`CI Gate` 随治理失败；属旧治理历史红灯而非 G2-A 新业务失败，`#405` 修复后另证。
- **G2-A 合入后修复 `#403`（`MERGED`）**：从 `786bdcaf3d7bb18e9ac4e0e48e1189a219c406bc` squash 为 `d30c446e166c9fecefcdbcf7478fd4b238adfcc0`，两棵树同为 `630b6411ae7e5a3f7f990f06b75ab2d3c5f35738`。独立 PR CI run `50315116448`（`pull_request`，head `786bdca`）和该合入提交的 `main` push CI run `50317986165`（`push`，head `d30c446`）均为 `completed/success`（8/8）；两处治理 Gitleaks 实际全历史扫描分别 270 / 269 个提交、`no leaks found`，四个条件专项均 `skipped`（不计通过）。修复繁中命令分组漏译，并按中栏可用宽度收起控制标签。旧候选 `345f938f79ab6165c588f16e8a50811fa2f5d43d` 的 Windows Anode 证据覆盖 `1120×591` 双侧栏三语不叠字、`800×480` 抽屉态恢复标签、繁中分组与键盘焦点，不代表合入后重测、在线发送或跨平台实机通过。独立 UI 审核 `APPROVE`（`P0=0/P1=0`）；非阻断 P2 线程仍未解决、未过期，只有原评论，未人工处理：输入舱脚条测试未覆盖 `420px` 费用收起边界两侧的非空遥测布局。
- **G2-B 字体设置首批 `#404`（`MERGED`）**：从 republish 候选 `171cf00bb687d6cf46520a0658b23fcc077de26b` squash 为 `f328e423cc19971501ec5a779d5af24a7bbb0e2d`；合并树与已审候选同为 `e5f0ce877f2beb017116a667136643f9070baf71`。首批只覆盖已接线的字体消费者、即时生效、持久化/重启恢复与缺失字体回退、窄窗字体下拉交互；不覆盖全部设置消费者。真实 Diff、真实 Daemon 持久化/业务写链路及跨平台 GUI 未全面复验。
  - **R5 与同源集成**：R4 移除新增的 7 处 `.expect()`；R5 `e02fb01` 将更早回归里的 3 处 `.expect()` 改为带上下文的显式失败，保留裁切、键盘、滚轮和点击断言，不改生产下拉代码。集成 `#403` 后，简中、繁中、英文各 1488 键，保留命令分组、输入舱短标签和字体说明，桌面 Rust 与 PWA TypeScript 生成物同源。
  - **republish PR CI `50326766981`**（`pull_request`，head `171cf00`）：`completed/success`（8/8）。范围检测、格式、三平台 Rust Clippy/测试、PWA 类型检查与构建（含三语同源校验）、Emoji/隐私及 `CI Gate` 通过；Gitleaks 日志显示实际扫描 270 个提交、无泄漏发现。范围检测自测、编排回归、CI 门禁回归矩阵、发布工作流契约这四个条件专项 `skipped`，不计通过。截至本次只读核对，该 PR 的两条既有 P2 线程（短窗键盘高亮滚动、`.expect()`）均为 `resolved/outdated`，不等同于本次人工处理或 `#403` 的线程状态。
  - **合入后 `main` push CI `50330776572`**（`push`，head `f328e423cc19971501ec5a779d5af24a7bbb0e2d`）：`2026-12-18T15:54:33Z` 回读仍 `in_progress`（范围/PWA/格式与治理已完成，三平台 Rust 的单测与集成测试仍在运行）；`2026-12-18T15:59:48Z` 回读为 `completed/success`（8/8，run 更新于 `15:59:27Z`）。实际步骤：范围检测、格式、三平台 Rust Clippy/测试、PWA（含 i18n 三语同源校验与桌面预览构建）和 `CI Gate` 均 `success`；治理作业 Emoji 校验与 Gitleaks `success`（日志实扫 266 个提交 / `no leaks found`），四个条件专项仍 `skipped`，不计通过。
  - **历史候选证据（不移作合入版证据）**：R4 `9a5f915e06233715c2223263a37c699baaa43906` 的 run `50290968537` 因旧 Emoji 历史步骤失败，Gitleaks `SKIPPED`、`CI Gate` 失败；当时 `.expect()` P2 线程虽过期仍未解决。R3 `fbb65b877ad4ef76c9ecd2892e793fc0ea54e01d` 独审 `APPROVE`（`P0=0/P1=0`），当时 Greptile 与 GitHub 均为 `APPROVED`、未解决线程 0；`320×160` 回归覆盖高亮项跟随滚动、Home/End、上下键跨可视区与循环、Enter 确认可见项及重开定位。`800×480` Anode 实机证据（18 帧）仅对应更早的 `a86991a9bc1dc61d02e1458bb47d600bee1c90e7`，未在 republish 候选上重测。
- **历史两轮 CI 归因（同一基线，非新提交题名违规）**：`#403` 的 run `50127302100` 检出临时合并 `f34bb74`，`#404` 的 run `50223322623` 检出 `c1160af`；临时合并、上面列出的 PR head 与 `main` 基线不是同一个 SHA。两条 PR 的标题和各自新增提交标题符合规范；临时合并进入滚动历史窗口，但失败标题 `Refine GitHub language statistics` 属于 `main` 基线祖先 `d230d687da3574fbff770e1e3374a978e82c83e0`，并非 PR 新增。范围检测、格式、PWA、Windows/Linux/macOS ARM64 Rust 和 Greptile 检查均通过；两次 `CI Gate` 唯一失败项均为 `governance-and-privacy`，其中标题步骤报 `[Git History]`，随后独立 Gitleaks 步骤为 `SKIPPED`。标题失败不是密钥扫描命中，`SKIPPED` 不是 `PASS`；不挪用其他候选的本地扫描结果。
- **`#405` 治理修复与 PR CI（已合入）**：R2 `ff4a39791ea88fc418529e4d83d515199e4757fa` 的 PR run `50302461282`（`pull_request`，head `ff4a397`）实际执行并通过 Emoji 与 Gitleaks 全历史扫描（273 个提交 / `no leaks found`），但 Linux 浅克隆夹具丢失源参数，矩阵仅 `524/525`，总门禁失败。R3 只修复夹具。精确已审 head `a725aeedf0f0a5076a21b39e0beb79e0ea8dd789` 获独立复审 `APPROVE`（`P0=0/P1=0/P2=0`），PR run `50307090686`（`pull_request`，head `a725aee`）为 `completed/success`（8/8），治理作业、实际 Gitleaks 全历史扫描（274 个提交 / `no leaks found`）、范围检测自测、编排回归、CI 门禁回归矩阵（`525/525`）与发布工作流契约均实际执行通过，随后正常 squash 为 `9572453274563a221250f081300dc9e829b876f0`。扫描范围和 hooks 未缩减；R2 的本地完整门禁、R2 远端失败与 R3 远端通过是不同证据。
- **`#405` 合入后的 `main` push CI**：run `50311286536`（`push`，head `9572453274563a221250f081300dc9e829b876f0`）绑定 squash 提交 `9572453274563a221250f081300dc9e829b876f0`。`2026-12-18T14:12:59Z` 首读仍在运行；`2026-12-18T15:54:28Z` 回读为 `completed/success`（8/8），治理步骤中的实际 Gitleaks（270 个提交 / `no leaks found`）、范围检测自测、编排回归、CI 门禁回归矩阵及发布工作流契约均确实执行并通过。PR CI 和各次 `main` push CI 按事件与 SHA 立证，不能互代。
- **【2026-12-17 G1 合并实机复验与观察项闭环】**：G1-A（`#384`/PR `#388`/`7e70992`）与 G1-B（`#385`/PR `#390`/`28b7884`）已合入 `main` 并关单；`#392` 合并后实机复验（PR `#395`/`7904094`，68 张 PNG+sidecar）经 `#394`（`c490ff7`）修复 `#393` 输入舱浮层后通过；`#396` 观察项由 `#397`（`f084994`）修复并于 `#398` 修复后快速实机复验（PR `#399`/`bae5514`，33 张 PNG+sidecar）确认 **P2-1/P2-2 闭环**（无输入自动重绘 +2.0s 收敛、320px 禁用原因完整换行）。主导者裁定 G1-A+B 合并实机回归及两项观察闭环，**ADR-018 G2 门禁满足**；G1 复验台账与 AOCI 认知由 `#401` 收口。`#305`/`#309` 保持 `OPEN`；**P2-3（`deferred` 浮层 UIA 树未暴露菜单项）单列为后续无障碍专项**；物理 IME/读屏/90Hz+ 真屏/macOS/Linux 真机与真实 Daemon 写链路仍未验证。
- **【2026-12-07 Wave A1–F3 已全部闭环】**：`#353`（`d18db41`）、`#354`（`e059847`）、`#358`（`0974336`）、`#355`（`4668c2b`）、`#357`（`3b44a7a`）、`#356`（`f4d9ace`）、Wave E1（`#373`/`8af097a`）、Wave E2（`#372`/`6b86fa1`）、Wave F1（`#376`/`6d5f939`）、Wave F2（`#375`/`6b2a7ca`）与 Wave F3（`#380`/`4a17630`）均已锁 SHA 合入 `main` 并关单，三项 P1 修复（`8174b97`/`05d4bcf`/`359e0c3`）同批复验闭环；F 盘当前可用约 **73.4 GiB**（`target/preview-evidence/` 完整保留）。
- **Wave C / Wave D / Wave E0 非阻断 P2 后续追踪项（集中至 Wave E / F 收口）**：
  - Wave E0 P2-11：`crates/soxu-daemon/src/state/discovery.rs` AOCI 维护随 Wave F 统一 `aoci_maintain` 收口；
  - Wave D P2（`#369`）：`R2-a`（提交后清 `autocomplete`）、`R2-b`（补回 3 处子断言含 `composer-disconnected` 渲染断言）、`P2-3`（`lost-controls` 3.5s 到期重绘定时器）、`P2-5`（队列 28×28 外扩 44px 热区与常量去重）；
  - Wave C P2（`#368`）：`P2-3`（`pseudo_lines` 协议扩展）、`P2-5`（`parse_diff_tally` 改协议字段）、Daemon 实盘 `tools: Vec::new()` 与 `steer_badge` 占位、`Artifact` 右栏联动（随 Wave E `#359`）、`timeline_text`/`composer_text` 三语迁入 `design-system/soxu/i18n/*.json` 与全量四视口视觉截图（随 Wave E/F `#360`）。
- **【2026-12-05 `#309` 真机验收与 `r4` 预览包交付】PR `#349` 已合入 `32c71a2`**：Wave 1–3（`#337`/`#338`/`#342`/`#345`）与 `r4` 真机基线验证已闭环，完整报告、95 组证据矩阵与交付哈希见 [`desktop-preview-qa-r4-2026-12-05.md`](../dev/desktop-preview-qa-r4-2026-12-05.md)、[`desktop-preview-qa-matrix-2026-12-05.md`](../dev/desktop-preview-qa-matrix-2026-12-05.md) 与 [`desktop-preview-r4-release-2026-12-05.md`](../dev/desktop-preview-r4-release-2026-12-05.md)。`#309` 保持 **OPEN**，剩余仅物理 90Hz+ 真屏帧率、真实读屏播报、系统原生中文 IME 候选窗以及业务提交/审批写链路待后续专项验收。
- **`#305` UI 产品化史诗（OPEN，当前主线）**：`#306`（`#313`/`9bf0d91`）、`#311`（`#314`/`7afa94c`）、`#307` MS1（`#318`/`7687517`）、`#316`（`#319`/`bef0c5f`）、`#308` 右栏（`#324`/`3642861`）、`#322`（`#328`/`cd1492a`）、Wave 1（`#338`/`#341`/`1e0b966`）、Wave 2（`#342`/`#344`/`ed81eeb`）、Wave 3（`#345`/`#347`/`80a4499`）、`#309` r4 实机验收（`#349`/`32c71a2`）、`#340` Gallery（`#351`/`3cb9890`）、Wave A1（`#353`/`#362`/`d18db41`）与 **Wave A2（`#354`/`#363`/`e059847`）** 均已合入。
- **本波收口状态（2026-12-05）**：`main = 3cb9890`，`git worktree list` 主检出之外仅保留本治理小 PR 工作树，主检出 `target/debug`、`target/tmp`、`target-review-340` 与已合入分支/工作树（`qa/309-r4-acceptance`、`docs-qa309-closeout`、`feat-340-ui-gallery`）均已回收，保留 `target/preview-evidence/package-20261205-r4/` 与 `soxu-gpui-preview-20261205-r4.zip` 完好，F 盘可用约 **`88.42 GiB`**；`#340` 心跳 `35505b51` 已删除，Anode Session 4 维持 `1280×720@100%` 且租约已归还。
- **`#308` 遗留缺口（如实）**：终端 VT 仅最小子集（`ESC[J` 只消费不清屏、滚动区/制表位/全屏 TUI 不支持）；`Split` 只切形态未并排渲染；Checkpoint 基准候选未接会话检查点列表；滚动保位已实现但缺 Anode 实机证据（`seat_scroll` 报 `screen did not change`）；列表无虚拟滚动。
- **`#319`/`#324` 遗留非阻断项与治理收口**：① `daemon_connect::pending_overflow_forces_resync_snapshot`（`sleep(700ms)` → 服务端首连接溢出断连确定性信号）、`scripts/clean-targets.ps1`（30 秒单位修复 + `target/preview-evidence/` 保护 + 夹具回归）及 `pty_lifecycle::process_tree_termination_reaps_grandchild`（兼容 `RUST_TEST_THREADS=1` 下 `libtest` 单行拼接输出）已纳入本治理稳健性 PR 闭环；② 窗口自绘三键在 UIA 快照中未单独暴露节点、物理读屏播报/90Hz+ 真屏/原生中文 IME 候选窗仍待 `#309` 物理真机专项复核。
- **`#210` 内存治理（OPEN，伞形）**：debug 三场景（`#278`）、release daemon 三场景（`#285`）、GPUI release 空态 10 分钟（`#286`）、非空夹具入口 + Docked 裁切修复（`#290`）、6 分钟夹具采样与 r2 预览包（`#210` 评论）、`#299` 合入后真实只读连接 10 分钟采样、r3 程序预览包（`b1ca332`，§2.1）与两组 5 分钟采样（§3.2）已完成；独立 Anode 复核已交付评论 [issuecomment-7275693986](https://github.com/TanCan1998/Soxu/issues/210#issuecomment-7275693986)，r3 包 23/23、工具卡三态交互、真实只读连接 10 分钟采样均完成。**剩余**真实非空长会话与长会话裁剪、PWA 长时观测、DB 空闲页/`VACUUM` 容量治理（`#155` 的 VACUUM 策略待裁决）；窗口显示区未钳制的候选缺陷单列记录，不混入内存结论。
- **`#281` AOCI 跨 PR 欠账（2026-12-17，`#401` 历史收口）**：`#382`（`6cca06f`）曾把全仓收口到 725/725 条目与当时 findings 清零，`#383`（`0179252`）修正 25 处悬空 R 引用。在 `main = bae5514`（合入 `#394`/`#395`/`#397`/`#399` 后）复测：**`aoci check --repo . --json` 实测 `code_source_count = 731`、`code_entry_count = 730`、`findings = 9`、`governance_aligned = false`**（`code_missing = 1`、`code_unbaselined = 1` 均为新增 QA 报告 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`；`code_stale = 6` 为 `menus.rs`/`overlays.rs`/`composer/view/tests.rs`/`daemon_events.rs`/`shell/render.rs`/`runtime_frame.rs`；`observed_pending = 1` 为 `shell/tests/remote_repaint.rs` 新增与 `shell/tests/mod.rs` 变更；另 E 规模 1/730：`overlays.rs` 标注 M 应按 421 行归 L）。已合入的 `#401` 在 `docs/ops/*` 稳定后完成 `observe` 证据复核（`aoci scope acknowledge --reviewed-by soxu-agent-281`），按正式治理流程经 `aoci_maintain` + `aoci_update_entry` 增量维护受影响条目（含新增 QA 报告与本次文档条目，保留 `source_sha256`/`candidate_id`/批次身份，不重建全仓索引、不手改索引文件与 `.aoci/config.json`）；收口目标与最终结果以 `aoci check --json` / `aoci verify --json` 实测为准（**收口后 `findings = 0`、`governance_aligned = true`、`structure_valid = true`、`code_entry_count = code_source_count`、E 规模 0 错配**）。完整 Overview/Attestation 仍受宿主单条工具结果上限约束（`L-004`），不属 `#401` 的交付，也不把机器对齐写成完整认知验证通过。
- **本轮参考来源、回退与证据（2026-12-19）**：参考仅为 Soxu 主线只读根的既有资产（`origin/main` = `f328e423cc19971501ec5a779d5af24a7bbb0e2d`，与快进后的目标台账树同基线），无外部项目或产品代码移植。AOCI：既有 Root 为 `cognition-volumes/v1`，meta/code 卷存在、索引 731 条；通过安装的 `aoci 0.1.1` stdio MCP 显式绑定参考根，`tools/list` 后按现行合同调用 `aoci_rules` 与 `aoci_overview` `check_only`；结果 `cognition_state=invalid`、`governance_aligned=false`、`refresh_deferred_until_stable`，语义变化 163（stale 161、actionable_missing 2、unbaselined 2），`scope_object_count=731`、`whole_index_tokens=152585`、预算健康。另以 `aoci_search` 定位 `scripts/check-all.ps1` 等既有条目（索引未反映 `#402`–`#405`，仅作定位）；普通完整 `aoci_overview` 在 60 秒探针窗口内未返回，未取得完整认知/Attestation，不把 `check_only` 或检索条目当作完整索引校验；未初始化、迁移、改配置或重建参考索引。CodeGraph：既有 `.codegraph` 索引早于当前引擎（v1.6.4/extraction 29 vs 运行 v1.6.7/extraction 30），显式 `projectPath` 指向参考根查询 `scripts/check-all.ps1`、`scripts/verify-commits-and-privacy.ps1`、`scripts/detect-check-scope.ps1` 与 `.github/workflows/ci.yml` 无命中，故回退读取同基底 `f328e42` 的版本化官方源码、`CODE_STANDARDS.md` 第四节与 `git show`/`rg` 证据；该回退不是索引验证通过，也未建图或同步索引。
- **G2 台账 AOCI 状态（目标工作树，2026-12-19 实测；未对齐）**：`aoci check --repo . --json` 退出 1：`structure_valid=true`、`governance_aligned=false`、findings 169（`code_missing=2` 为 `crates/soxu-desktop/src/ui/input_refresh.rs` 与 `scripts/test-git-emoji-scope.ps1`；`code_stale=164` 含 `docs/ops/PROGRESS.md`、`DECISIONS.md`、`LESSONS.md`；`code_unbaselined=2`；`observed_pending=1`），`code_source_count=733` / `code_entry_count=731`，E 规模 16 项错配；`aoci verify --repo . --json` 同为 `structure_valid=true`、`governance_aligned=false`、`read_only_candidate=true`。三份台账条目仍指向 `main=bae5514`/G1 收口/G2-A `#400` 进行中等旧状态，另有业务与治理 PR 未维护的历史欠账；本轮不沿用 `#401` 的对齐结论。本轮未改 `aoci*.txt` 或 `.aoci/**`：现行 `volumes-v1` 维护入口无法只限三份文档且会带入既有业务欠账，超出本任务「不补以前欠账」边界；不手改索引、不改 `.aoci/config.json`、不迁移布局、不重建全仓索引。待主导者裁决并另派授权后，再按正式流程增量维护三份台账与受影响 CI/治理/界面条目，并以新的 `check`/`verify` 实测结果为准。
- **M6-D 发版仍被 `#295` 阻塞**：本地 dry-run 已完成（§2.4）；远端 0 tag、0 Release，主仓 `SOXU_RELEASES_TOKEN` 未配置。需用户确认语义版本 `0.1.0` 并明确授权 `v0.1.0` tag / PAT。在此之前不建 tag、不写「已发布」，M6 不算完成。
- **`#155` / `#245` 两项挂起**：`#155` 事件留存的行数/年龄/字节三道闸与追平边界语义已到位，VACUUM 容量策略待裁决；`#245` ConPTY 可取消读保持 `unconfirmed`/`timed_out` 可见、不放宽 `PTY_PUMP_JOIN_GRACE`，安全可取消 reader 提案见 [`wezterm/wezterm#8418`](https://github.com/wezterm/wezterm/issues/8418)，仅在上游明确拒绝、维护者确认 overlapped 不可行或等待期结束决定并行推进时拆 helper Issue。
- **M3 写入口未接线**：`ExecuteRewind` / `ExecuteStructuredCommit` 为 `Unsupported`，等待写入口授权模型三项裁决（开关、hooks 适配、`prune` 立项）；`ClientHello` 无能力字段，M6 门控是守护进程级；调度节拍需宿主驱动。
- **`#240` 残留已清理**：`.cargo-target`（25,668 文件 / 14.51 GiB）、`spec-316-window-chrome`、`306-desktop-shell-interaction`、`feat-237-snapshot-script-job` 已删除；仅剩 `feat-240-driver-job` 与 `307-composer` 两个 0 文件空目录被进程句柄占用未删净（无内容、不影响构建，下次复用位置可覆盖）。

### 2.6 下一步队列（按可执行性排序）

1. **G2 → G3（`#305`，见 `DECISIONS.md` ADR-018）**：
   - **已闭环波次**：Wave A1–F3（`#353`–`#360`）、Wave F4-A 台账（`#381` `ae32862`）、全仓 AOCI 收口基线（`#382` `6cca06f`、`#383` `0179252`）、**G1-A（`#384`/`#388`/`7e70992`）**、**G1-B（`#385`/`#390`/`28b7884`）**、**G1 合并实机复验与观察项修复（`#392`–`#399`：`#394`/`c490ff7`、`#395`/`7904094`、`#397`/`f084994`、`#399`/`bae5514`）**、**G2 与 G2-B 前端（`#402`–`#412`：G2-A `#402`/`#403`、字体首批与时间线卡片 `#404`/`#407`/`#408`、取证交接 `#409`、折叠面板修复 `#410`、剩余字体消费者 `#411`、5 项排版与阅读设置 `#412`）**、**G2-B 台账 `#413`（`f98b093`）与 Wave G3-A `#414`（`8cfc905`）**；
   - **当前边界**：`#402`–`#414` 已合入（各次 CI 与参考证据见 §2.5、治理见 ADR-019）。G2-B 剩余前端字体消费者与 5 项排版/阅读设置真接线已闭合；Wave G3-A 已打通进程内真实 Daemon 5 条业务写链路并修复生产配对折叠。`code_ligatures`/`timestamp_format` 仍为 `PERSISTENCE_ONLY`，G2-B 隔离实机字体矩阵受阻，`#403` 的非阻断 P2 覆盖缺口、真实外网 LLM 驱动长对话与跨平台真机人工点击、物理专项未验、M3 写入口授权与 P2-3 无障碍专项及 AOCI 跨 PR 历史欠账保留。`#305` / `#307` / `#308` / `#309` 保持 `OPEN`；
   - **可选下一步（待主导者/用户裁决顺序）**：
     ① **集中收口 AOCI 跨 PR 历史认知欠账（恢复 `governance_aligned = true`）**：按正式流程增量维护受影响台账与业务/治理条目（须另行授权，不手改索引、不重建全仓索引），并以新的 `aoci check` / `aoci verify` 实测结果为准；
     ② **P2-3 无障碍专项或 G2-B 隔离实机字体矩阵复验**：专项修复 `deferred` 浮层 UIA 菜单项暴露，或在独立探针取得前景并证实鼠标实际投递后复用已校验二进制继续 G2-B 实机字体矩阵（须另行授权）；
     ③ **剩余受控设置项 / M3 写入口授权模型裁决与落地**：对 `code_ligatures`/`timestamp_format` 等剩余受控设置项与 `ExecuteRewind`/`ExecuteStructuredCommit` 写入口授权模型（开关、hooks 适配、`prune` 立项）作裁决并落地。
   - **未完成边界**：物理 90Hz+/读屏/原生中文 IME、跨平台 GUI 真机、`code_ligatures` 底层字形能力、`timestamp_format` 时间线 UI 设计、真实外网 LLM 长会话与写入口授权仍待后续专项；Wave F3 既有观察项（命令面板英文别名、调度离线降级、二次 `Esc` 还焦、`preferences.json` 落盘）已随 G1 复验确认或保留在后续设置/无障碍治理。
2. **内存与容量治理（`#210`/`#155`）**：PWA 长时观测；DB 空闲页（debug 1.4 GB 文件中约 113 MB）与 `VACUUM` 策略单独立项（`#155` 待裁决），不混入「内存泄漏」结论；`DaemonProjection` 的完整 `StateSnapshot` 持有另列内存结构风险。
3. **M6-D 远端发版（`#295`）**：等用户确认 `0.1.0` 并授权 `v0.1.0` tag，以及主仓 `SOXU_RELEASES_TOKEN` 配置；在此之前不建 tag。
4. **M3 写入口**：hooks/签名适配与崩溃恢复执行；`Execute*` 仍需用户授权模型。
5. **`#245` ConPTY 上游**：保持 OPEN 等待上游，禁止调大 grace。
6. **M2 收尾**：`direct` MCP 挂载、非 Windows 真机补测、Antigravity 项目入口与七代理全验收。

> 缓存与空目录清理仍待用户同意（命令见 §6），不属本队列阻塞项；执行前必须确认无活动 `cargo`/`rustc` 与残留预览进程（`L-031`）。

---

## 3. 产品面与资源基线

### 3.1 已实现界面与能力（按真实接线状态分列）

- **GPUI 桌面端（当前形态：Wave B–F 已接线的四栏壳层 + 只读 Daemon 链路 + G3-A 进程内真实 Daemon 业务写链路测试闭环）**：四栏工作台、时间线（虚拟化卡片、五类 Oryn 工具卡、审批/提问卡、选区引用）、输入舱（三态悬浮、一体化代理·模型·思考选择器、权限胶囊、挂耳队列、遥测圆环）、右栏五页签（变更对比真 Split 双栏 Diff 与行级批注、产物、工作区文件、脚本、ConPTY 终端）、7 分区设置中心（主题/字体排版/代理与路由器/工作区与 Git/安全与审批/移动遥控与配对/快捷键与关于）、搜索与命令面板、配对/提交/回退/引导/调度/Inbox 模态均已接线，状态栏按连接状态分五态并显示计数，`zh-CN`/`zh-TW`/`en-US` 三语基底已入库。**已接入项**：G2-B 前端字体消费者与 5 项核心排版/阅读设置已接入真渲染（G2-A `#402` 与修复 `#403`、字体首批 `#404`、时间线卡片字体 `#407`/`#408`、剩余字体消费者 `#411`、5 项排版与阅读设置 `#412`）；G3-A（`#414`）已打通进程内真实 Daemon 5 条业务写链路并修复生产 `PairingDeviceUpdated` 漏折叠；命令面板中英文别名检索、调度中心离线降级、双段 `Esc` 还焦与隔离偏好重启恢复已在 2026-12-17 G1 合并实机复验通过（`docs/dev/desktop-preview-qa-g1-2026-12-17.md`）。**未闭合边界**：`code_ligatures`/`timestamp_format` 仍为 `PERSISTENCE_ONLY`；G3-A 为进程内隔离真实 `soxu-daemon` + 跨平台自动化闭环，不等同于真实外网 LLM 驱动长对话、跨平台真机人工点击、物理 90Hz+/读屏/原生中文 IME、M3 写入口（`ExecuteRewind`/`ExecuteStructuredCommit`）或 P2-3 无障碍专项（`deferred` 浮层菜单项未暴露于 UIA 树）。**不得把静态截图或只读连接表述为完整会话能力与交互完成；跨平台 GUI 真机与物理字形渲染未验。**
- **Daemon 与 PWA（真实能力所在侧）**：脚本、受控 PTY 终端、检索、调度、审批、追平分页、事件留存等真实能力由 daemon 提供，经 CLI 与移动 PWA 消费。PWA 具备真实 WS、6 位码配对、会话时间线、追平分页、审批与终端只读/受控操作，13 组窄宽视口渲染验收。
- **Daemon 后端与驱动层**：SQLite WAL、`afterSeq` 追平（含 `earliest_seq`/`truncated` 边界）、PTY 容量 8、脚本并发 8、事件留存三道闸、幂等关闭与墓碑；驱动覆盖 Codex、Pi、Claude、Qwen、Copilot、OpenCode、Antigravity 七类原生 CLI，Magpie 未安装时降级原生目录扫描，Windows 下统一接入独立 Job + daemon 兜底 Job。
- **静态桌面预览**：单文件 `desktop.html`（750,562 B），三视口 + 主题、设置、Diff、输入舱交互验收；始终为 Mock，不得表述为真实 Daemon。

### 3.2 资源基线（实测）

**固定负载七场景（debug，`#255`/`#259`）**

| 场景（每场景三次采样） | daemon 工作集 | 私有提交 | 句柄 / 线程 | 树工作集 / 成员 | 主库 |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `idle` 空载 | 14,548,992 B | 3,543,040 B | 158 / 21 | 25,403,392 B / 2 | 94,208 B |
| `pty-1` | 17,059,840 B | 3,870,720 B | 174 / 22 | 39,706,624 B / 4 | 94,208 B |
| `pty-8` | 18,079,744 B | 5,328,896 B | 237 / 29 | 123,351,040 B / 18 | 94,208 B |
| `script-1` | 17,321,984 B | 4,182,016 B | 168 / 23 | 33,759,232 B / 3 | 94,208 B |
| `script-2`（mean） | 17,717,930.667 B | 4,587,520 B | 178.3 / 26.3 | 39,789,909.333 B / 4 | 94,208 B |
| `events-1k`（1,039 行） | 20,574,208 B | 6,819,840 B | 163 / 21 | 31,436,800 B / 2 | 5,849,088 B |
| `events-10k`（10,051 行） | 20,738,048 B | 7,196,672 B | 165 / 18 | 31,571,968 B / 2 | 62,414,848 B |

> 口径：`target/debug/soxu-daemon.exe`，`-IncludeDescendants -MaxTreeMembers 256 -Json`，间隔 1,000 ms，负载经真实 RPC 驱动。**debug 数值不得外推 release**。详见 [`runtime-baseline-2026-11-30.md`](../dev/runtime-baseline-2026-11-30.md)。

**扩展负载三场景（debug `#278` / release `#285`，同参数）**

| 场景 | debug → release 末值工作集 | 峰值 | 回收与判定 |
| :--- | :--- | :--- | :--- |
| `pty-throughput`（8 PTY × 16 KiB，300 s + soak 300 s） | 31.19 → **24.51 MB（−21.4%）**；私有 18.34 → 14.93 MB | 树 873–881 MB（恒 18 成员） | debug soak +2.3 KB/s（较峰值减速 1.7×）；release 句柄 277→266、线程 29→27、`write_pty` 失败 0 |
| `script-8`（8 并发 × 3 轮，单次 > 256 KiB 预算） | 19.31 → **15.03 MB（−22.2%）**；私有 5.85 → 4.81 MB | 树 69.6 MB | 线程/句柄/树成员全部回落至 18 / 169–173 / 2 |
| `retention`（8 MiB 预算 + 15 s 维护 + 真实 PTY 输出） | 19.94 → **16.50 MB（−17.2%）**；私有 6.49 → 6.09 MB | payload 18,825,515 B（2.24× 预算） | 末次 payload 8,388,545 B = 预算 **−0.001%**；`freelist` 2,992 页待 VACUUM |

- release 二进制：`target/release/soxu-daemon.exe`（`#285` 时 12,957,696 B / `094EB9BB…`）。1 GiB 预算在 8 PTY 满载下把 payload 精确压在 1 GiB 上界（debug 偏差 +0.01%），文件比 payload 多约 113 MB 已删行空闲页 → 磁盘侧属**容量治理，不是内存泄漏**。详见 [`memory-soak-2026-11-30.md`](../dev/memory-soak-2026-11-30.md)、[`release-soak-2026-11-30.md`](../dev/release-soak-2026-11-30.md)。

**进程级与桌面端实测**

- 预览链路：静态预览服务（4176，Node）70.6 MiB / 66.0 MiB 私有；真实预览代理（4177，Node）72.7 / 68.6 MiB；守护进程（7698，debug）13.9 / 3.5 MiB；验收用 Edge headless 209.4–211.4 MiB。
- 8 PTY 满载 10 分钟：debug daemon 29.6→31.2 MB（树 830–881 MB）；release 22.9→24.5 MB（树 824–872 MB）。
- GPUI 程序版：空态静置 60 秒（debug，6 次采样）70.3 MiB / 37.9 MiB 私有 / 500 句柄 / 33 线程；release 空态 10 分钟（`#286`，61 次采样）工作集 40.82→41.21 MiB（均值 41.02）、私有 29.83→29.68、句柄 375→364、线程 28→24、树 51.92→52.58 MiB / 2 成员；release 非空静态夹具 5 分钟（`#291`，31 次采样）工作集 39.5–39.8 MiB；6 分钟 r2 采样（37 次）工作集 53.26→53.51 MB、私有 45.06→36.95 MB、句柄 512→495、线程 38→35、TCP 0。两组夹具短窗均未单调增长（见 §2.2）。
- `#299` 真实 Daemon 只读连接 10 分钟采样（60 点）：工作集 47.6→51.9 MB（峰 52.0），私有 28.7 MB 恒定，句柄 375→370，线程 25→24，TCP 恒 2；短窗未见线性增长，**不宣称无泄漏**。
- **Anode seat 真实 Daemon 只读连接 10 分钟采样（60 点 / 590 s，r3 release）**：工作集 74,043,392 → 47,697,920 B（峰 74,043,392 / 均值 56,183,467）、私有 38,825,984 → 38,584,320 B（−241,664 B）、句柄 600 → 575、线程 43 → 36、TCP 恒 2 条（其中到 7698 一条 Established）；关闭 65 ms / 退出码 0 / 残留 0。该点同时用仓库 `collect-runtime-metrics.ps1` 交叉校验，60/60 点 `running`、`missing=0`、`warnings=[]`。
- 独立 DPI-aware 预览复核（2026-11-30，150% DPI，5 次启动）：126.2 s / 25 点采样工作集 37.92→37.91 MB（峰 38.00），私有 35.68→28.37 MB，句柄 362→356，线程 26→24，TCP 全 0；同样只是短窗。
- **r3 程序预览两组 5 分钟采样（release，`b1ca332`，32 点/组）**：静态夹具 318 s，工作集 38.40→38.70 MB（峰 38.70）、私有 36.20→28.58 MB（−7.62）、句柄 367→357（峰 370）、线程 26→25（峰 28）、TCP 恒 0、退出码 0、关闭 26 ms；空态 317.7 s，工作集 41.86→39.69 MB（峰 41.86）、私有 38.37→28.82 MB（−9.55）、句柄 381→370（峰 384）、线程 28→26（峰 30）、TCP 恒 2、退出码 0、关闭 26 ms。两组均为**短窗**，私有内存回落、句柄/线程从峰值回落，**不构成无泄漏结论**。
- 容量与宿主：事件库字节上限 1 GiB（`SOXU_EVENT_MAX_BYTES`，`0` 关闭，`#213`）实测命中。

### 3.3 使用场景内存估算（均为**预估**，不作验收证据）

| 场景 | 预估常驻增量 | 依据 / 边界 |
| :--- | ---: | :--- |
| 仅 Daemon 空载 | ≈ 14–25 MiB | 上界取自 `idle` 实测 |
| Daemon + 1 PTY | ≈ 40 MiB 树合计 | `pty-1` 实测外推 |
| Daemon + 8 PTY | ≈ 123 MiB 树合计 | `pty-8` 实测外推；满载吞吐见 `pty-throughput` |
| Daemon + 2 并发脚本 | ≈ 40 MiB 树合计 | `script-2` 实测外推 |
| Daemon + 8 并发脚本 | ≈ 45 MiB 树合计 | `script-8` 仅取证进程/线程回落 |
| Daemon + 1 万事件 | ≈ 32 MiB 树合计 / 62 MiB 主库 | `events-10k` 实测外推 |
| 真实预览（Node + Daemon + 1 标签） | ≈ 295–310 MiB | §3.2 进程级实测相加 |
| PWA 单标签页（已配对） | ≈ 60–150 MiB | 浏览器口径 |
| GPUI 桌面端常驻 | 40–150 MiB | release 空态 10 分钟、5/6 分钟夹具、r3 两组 5 分钟实测 38.4–53.5 MiB；Anode 只读连接 10 分钟实测 45.5–74.0 MiB；加载真实长会话后的上界仍为**预估** |

> 预估值不作为验收证据；精确数字用 `scripts/collect-runtime-metrics.ps1`、`scripts/fixed-load-baseline.ps1` 与 `scripts/extended-load-soak.ps1` 复测。

### 3.4 回收与泄漏风险

- **已自动回收**：PTY 空闲会话 60 秒回收、终态墓碑 64 条/300 秒、脚本终态保留 64 条、事件留存每 5 分钟一轮、广播慢消费者背压后从持久日志补读、桌面/PWA 各 500 轮且 8 MB 上限。**已修复**：PTY 维护任务可停止（`#212`）、脚本 drain 句柄纳管（`#219`）、PTY 泵线程非阻塞交接 + 2 秒有界 join（`#225`）、Unix 成员枚举补齐（`#265`）、追平事件 `earliest_seq`/`truncated` 缺口（`#277`）。
- **上游关闭期日志边界（不是泄漏）**：r3 程序预览关闭时控制台会打印 `gpui-pre-windows 0.3.14` 的「无效的窗口句柄」日志（`0x80070578` / `0x80040102`）。源码位置：`gpui-pre-windows-0.3.14/src/window.rs` 的 `impl Drop for WindowsWindow` 先 `ShowWindowAsync(hwnd, SW_HIDE)`，再在异步任务里 `RevokeDragDrop` + `DestroyWindow`；而 `WM_CLOSE` 的默认处理已把窗口销毁，这两个调用遂落在已销毁句柄上。**判据**：只有退出码 0、无残留进程、句柄/线程从峰值回落三者同时成立，才可写成「关闭期噪声」，**不得据此宣称无泄漏**，也**不得靠升级依赖掩盖**。crates.io 最新为 `0.3.15`，升级另立任务评估，不在本 PR 内。
- **剩余风险**：Windows `taskkill /T` 成功不等于成员级退出；Unix 非组长只能证明直接子进程，孙进程自行 `setsid`/breakaway 可逃逸；**真实非空 GPUI 长会话、长会话裁剪与 PWA 长时观测仍缺**——`#299` 只读连接 10 分钟、Anode 590 s 采样与独立 DPI 复核 126.2 s 都是短/中窗，不能外推为全场景零泄漏。
- **窗口边界候选风险（不是泄漏结论）**：默认窗口固定 1120×720 逻辑尺寸且未按显示器可见区钳制，`1280×720 @150%` 下会纵向溢出；参考 padu 的 `compute_default_window_bounds` 加 90%/88% 上限与 MIN 下限。该项应作为独立 UI 修复任务立项，不与资源回收混同。
- **内存结构风险（不是泄漏结论）**：`DaemonProjection` 仍长期持有完整 `StateSnapshot`，`MAX_TRACKED_IDS` 只限制 ID 集合、不限制快照体量；长会话下内存随快照规模增长是已知结构风险，当前没有实测上界。
- **容量风险（不是泄漏结论）**：事件库删除行后空闲页不自动归还，debug 实测 1.4 GB 文件中约 113 MB 为空闲页（`freelist` 待 `VACUUM`）；属磁盘容量治理项，不与内存增长混为一谈。
- **GPUI 版本约束（不是缺陷）**：`gpui-pre 0.3.14` 与 `gpui-component 0.11.0` 均为 crates.io 最新，且后者对前者是**精确 pin**（`=0.3.14`）；升级需上游同时发版，不能单升。`gpui-pre-windows` 关闭期「无效窗口句柄」日志属上游噪声。
- **终端 VT 覆盖边界（不是缺陷）**：`#308` 只实现最小 VT 子集（`\r`/`\b`/`ESC[K`/`G`/`H`/`A-D`），`ESC[J`/滚动区/制表位/全屏 TUI 不支持，已在 `docs/dev` 声明。
- **既有 flaky（不是本波引入）**：`crates/soxu-desktop/tests/daemon_connect.rs::pending_overflow_forces_resync_snapshot` 依赖 `sleep(700ms)` 假设，慢 runner 上会命中 `TEST_BUDGET(20s)` 超时（CI windows 实测 21.01s）。判据：`git diff` 该文件零改动 + 本机重复 10 次全过 → 归因为测试稳健性，不改业务代码。
- **结论**：8 PTY 10 分钟与 8 脚本并发均未发现 daemon 本体无界增长（工作集缓慢上移 + 增速衰减 + 句柄/线程/成员持平）；主要增长来自 PowerShell 子进程（每约 86.8 MB）与 conhost（每约 12 MB）；磁盘侧 payload 由 1 GiB 预算钉住，DB 文件因空闲页可达 1.4 GB；GPUI r3 两组 5 分钟采样同样只见短窗波动（私有内存回落、句柄/线程从峰值回落），不宣称无泄漏。

---

## 5. 参考项目与索引

| 参考 | 版本 / 形态 | AOCI | CodeGraph | 说明 |
| :--- | :--- | :--- | :--- | :--- |

| `padu` | Git `fbe97a3` | 有（多卷） | 有 | GPUI 结构、内容宽度契约、Windows Job Object、Unix 进程组 |
| `t3code` | 源码快照（无 `.git`） | **无** | 有（约 2.2 GB） | 控制平面/contracts/client-runtime；进程组、Linux cgroup、taskkill 语义；**不做全量索引** |
| `codeg` | Git `028d30e` | 有 | 有 | 会话标签页/文件夹命令 |

> `.refs/` 不随仓库版本化；复用既有索引，禁止复制/重建/同步到目标工作树。参考索引不可用时回退源码 `rg`，不得把回退称作索引校验成功。

---

## 6. 缓存与空目录清理（2026-12-01 已执行）

> 用户已明确授权「缓存与工作树随回收一起清理，不用告知」。执行前均先确认无活动 `cargo`/`rustc` 与残留 `soxu-*` 进程。

**常规工具（2026-12-03 起）**：用 `scripts/clean-targets.ps1` 盘点/回收，不再手写删除命令。

```powershell
pwsh -NoProfile -File scripts/clean-targets.ps1                       # 盘点：路径 / 大小 / 最近写入距今
pwsh -NoProfile -File scripts/clean-targets.ps1 -Remove <path>        # 删单个（三道检查）
pwsh -NoProfile -File scripts/clean-targets.ps1 -RemoveStale -StaleMinutes 60
```

三道检查缺一不可：无任何 `cargo`/`rustc` 进程、路径在允许根内（`D:/soxu-build/**`、`<worktree>/target`、主检出 `target`）、目标 30 秒内无写入。**不做归属推断**（哪个 target 属哪个代理容易误判），只接受显式路径或“长时间未写入”两个判据。

**纪律**：构建缓存统一放在 **F 盘各自工作树内 `target/`**（不再使用 D 盘 `D:/soxu-build`）；波次进行期间由监督清理官在无 `cargo`/`rustc` 进程时通过 `scripts/clean-targets.ps1 -RemoveStale` 随时清理闲置缓存，PR 合入 / 工作树归档后当批删除该树 `target/`。2026-12-07 Wave E1/E2 归档收口后，F 盘可用 **73.5 GiB**（主控 `target/preview-evidence/` 按保护规则保留）。

**已完成**

| 对象 | 处置 | 回收量 |
| :--- | :--- | :--- |

| `spec-316-window-chrome`、`306-desktop-shell-interaction`、`feat-237-snapshot-script-job` | 删除（0 文件空壳） | — |
| `307-composer`、`review-318-composer`、`feat-316-window-chrome`、`review-316-window-chrome` 工作树 | `git worktree remove` + 删本地分支 | 合计 ≈ 15 GiB target 缓存 |
| `#307` 遗留隔离 daemon（`17698`/`17699`）与帧透传代理 | 停止进程（**未触碰用户 daemon `7698`**） | — |

结果：`git worktree list` 仅主检出；F 盘可用 40.8 → 62.1 GiB。

**仍占用**：`feat-240-driver-job`、`307-composer` 两个 0 文件空目录被进程句柄占用，`Remove-Item` 报 `Access denied`；无内容、不影响构建，下次同路径复用即可覆盖。

## 2026-12-26

PR `#419`–`#422` 按下列顺序合入 `main`。四项均有本地独立只读复审 `APPROVE`（GitHub PR 无平台 Review 记录）；PR CI 状态均为 `completed/success`。

| PR | 合入 SHA | 锁定 SHA | PR CI run | main push CI run | 交付 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `#421` | `5bb59ee6472920a72949e73ac039cce794ef4e90` | `21359fd8fdf5d642b49f086fae8e2d476cf6b4ea` | `51943027095` | `51943572631`，`completed/success` | 受控 PTY 真壳往返先等提示符再回显，修复 Windows `windows-2025-vs2026` 竞态与 PowerShell 5.1 cmdlet 冷加载超时 |
| `#419` | `aeae20c4caeca94c765406374671170e0bce78e3` | `d67fb3327489b38364fab6a171175b4c81be6230` | `51943616749` | `51944323986`，`completed/success` | `#307`：五类菜单与自动补全使用 `ComposerOverlay` 键位上下文，Esc 关闭后还焦；11 项回归 |
| `#420` | `490f6042518da0f2084b4e84e1cde765677d3729` | `ac5c9ad702735a8ce9466ae5c1c32215d40cf011` | `51943628641` | `51944332801`，`completed/success` | `#308`：`ESC[J` 覆盖 `0J`/`1J`/`2J`/`3J`，补 8 列制表位，CSI 数值参数仅接受 ASCII 数字；12 项新回归 |
| `#422` | `b8ebf16b825f594b609345210ce4bf849c85b275` | `56ce77fe5c5624d785fa3f08feabefc70535e9c8` | `51943636083` | `51944890970`，`completed/success`（2026-12-26 20:08:26 UTC+8） | `#305` G2-B：`TypographyConfig::code_font_features()` 接入 CodeView、Markdown、Diff、终端、时间线工具/审批卡与设置字体预览，纳入相关缓存签名；`code_ligatures` 移出 `PERSISTENCE_ONLY` |

`#417` 已于当日合入 `76d9168`，收口 `#416` 的认知欠账。本波未完成全仓 Overview/Attestation（[L-004](LESSONS-DETAILS.md#l-004) 宿主截断），收口仅限 AOCI 机器治理与正式增量条目维护，不作为完整系统认知认证。

`#305`、`#307`、`#308`、`#309` 仍开放。CI 和自动回归不替代 Windows 原生 UIA、物理 90Hz+、读屏、原生中文 IME、物理字形连字或跨平台人工实机；终端滚动区/全屏 TUI、背景色/下划线与滚动保位实机证据仍缺。仅 `timestamp_format` 仍为持久化占位；本波不含发版或 M3 写入口授权。

## 2026-12-27

PR `#424`–`#426` 按下列顺序合入 `main`。三项均有本地独立只读复审 R3 `APPROVE`（GitHub PR 无平台 Review 记录）；PR CI 状态均为 `completed/success`（7/7）。

| PR | 合入 SHA | 锁定 SHA | PR CI run | main push CI run | 交付 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `#424` | `a70fbc5dced2dab8a9578d878eba66446c0a0b50` | `08042b977e658a806d726534533427d3884a8a59` | `52098533418`（7/7 success） | `52099102420`，`completed/success` | `#307`：输入舱 `lost-controls` 3.5s 到期自动重绘定时器与代次取消守卫、提交/迟到回执补全状态同步（查询不变时保留方向键高亮与 Esc 关闭态）、快速对话宿主受理后清补全、`#` 不可选提示不吞 Enter 与离线横幅渲染回归；独立审查 R3 `[APPROVE]`（`P0=0/P1=0/P2=0`） |
| `#425` | `85efbe25646618c5832dc5b34fb347f2d819f230` | `35ecd06972041d38bda82aa017de511429d2f2b1` | `52098650545`（7/7 success） | `52099380568`，`completed/success` | `#308`：终端 VT 补齐 SGR 背景色（40–47/100–107/49）与下划线（4/24）、`0` 全重置、复合 SGR 空槽按 `0`、`1K` 擦行补齐空列、2,000 行截断窗口前缀 SGR 回放与 OSC `BEL`/`ST`（含连续 ESC）兼容、深浅主题 ANSI 令牌渲染与默认前景对比度保护，拆出 `view_tests.rs` 与 `vt_tests.rs`；独立审查 R3 `[APPROVE]`（`P0=0/P1=0/P2=0/P3=0`） |
| `#426` | `46201f1d3f5602e8e030f14776b3ddf2b7c9cbcc` | `77535627ff234ee69406d1d0795c6537baabc4f9` | `52104694691`（7/7 success） | `52105423962`，`completed/success`（2026-12-27 20:06:25 UTC+8） | `#155` / `#210`：`SessionRuntime` 长会话内存上限收敛（默认 500 轮 / 8 MiB、已结算审批/提问上限 256、检查点上限 512、保护未决审批/提问与最新轮次）、动态审计归属与折叠同步清理、`AwaitingLookup::Discarded`、`MAX_FOLDED_RANGES = 128` + `folded_floor` 有界元数据、远端 `QuickChatUpdated`/`WorkspaceUpdated` 归档清理同步释放壳层旧时间线、`TimelineSnapshot` 前置折叠摘要零重复合并及不可见行 `targets` 释放；独立审查 R3 `[APPROVE]` |

本波未执行全仓 43 块 Overview/Attestation（按 [L-004](LESSONS-DETAILS.md#l-004) 规避宿主截断），收口仅限 AOCI 机器治理与正式增量条目维护，不作为完整系统认知认证。

`#305`、`#307`、`#308`、`#309`、`#155`、`#210` 保持开放。自动化与三平台 CI 不替代物理 90Hz+、读屏、原生中文 IME、Windows 原生 UIA、物理字形连字、真机 PTY 滚动保位与跨平台人工实机；终端滚动区/全屏 TUI、256 色与真彩色仍未支持；`timestamp_format` 仍为持久化占位；PWA 长时观测与 SQLite `VACUUM` 策略仍待后续专项与用户裁决；`#295` 发版授权、M3 `Execute*` 写授权与 `#245` 上游 ConPTY 接口均不在本波范围。

## 2026-12-29

Wave U1–U4 六个 PR 已按顺序合入 `main`，Wave U5（任务单 `#440`）由本波收口。以下六项均有 PR CI `completed/success`（含三平台 Rust、Format、Emoji/Privacy、Detect Scope 与 `CI Gate`；PWA 仅在范围跳过）。

| PR | 合入 SHA | 锁定 SHA（head） | PR CI | 交付 |
| :--- | :--- | :--- | :--- | :--- |
| `#429` | `3fdde24981144064dc6f3ef8ecd6b87442a848bb` | `269bf9e7a212bb0f1db1b39ed82b76b8442781f0` | 7 success + 1 skipped | Wave U1 / `#428`：`soxu-ui` Button 三档尺寸与交互色、Palette 柔底柔边、Badge 柔底、Dialog flush、Collapsible 箭头旋转、PopupSurface 圆角档；桌面审批卡色值、ToolCard 两段式结构、时间线与输入舱 760px 同轴、40px 按钮裁切清零、Settings 双框消除、主题过渡断连修复 |
| `#431` | `c1f5a35c6aeb48d86d3da4d223f57fe4b9423de2` | `8aed30f0dda12e19ffac93d8a2a568d04cf1baaf` | 8/8 success | Wave U2 / `#430`：协议 `SurfaceMaterial` 四档（默认 `MicaAlt`）与 material 令牌；`soxu-ui` 材质合成、WCAG AA 对比度补偿与双层光影；Windows Mica/MicaAlt 映射、非 Windows 降级 `Blurred`；Framed Paper 纸面浮岛（6px / `<640px` 2px、右栏描边扣除）与设置材质卡片持久化 |
| `#434` | `baa565d42ce7a55855c2f8e83831dc354ee3d199` | `e042eeb07dff714d686ccf5a8096ea9c98d86d21` | 7 success + 1 skipped | Wave U3-B / `#433`：四栏比例与 4/8 间距精致化；TreeRow 稳定焦点/Enter-Space/密度行高；TabStrip 材质感知；路径脱敏混合斜杠与盘符统一；设置与 Diff 工具栏长函数拆分 |
| `#435` | `80adb63f57cd577e46a64b1fd2720de660b0706f` | `0b5713970c03edb48d2208ca04c8a3dfc0d4c976` | 7 success + 1 skipped | Wave U3-A / `#432`：动效微交互体系（缓动、主题过渡、脉冲/折叠/图标旋变、Toast 与 Tooltip）、`Skeleton` 骨架屏原语、Wave U1/U2 审查 P2 项与控件视觉润色 |
| `#439` | `c421636f57e439344e5edc5872d3c272f0eb3a9a` | `6f2dd262055bafc9bb6d00154675bdfd7360a978` | 7 success + 1 skipped | Wave U4-B / `#437`：万行级虚拟化 Diff（50,000 行上限、视口切片/折叠、共享横向滚动与粘性行号槽）、Skeleton 加载态、左栏/页签条/Diff 上下文菜单、Pinned 分区与恢复卡、Statusbar 设备/路由/seq 交互；`PopupSurface` 取焦重试与 `begin_close` 还焦、`#[path]` 测试真实挂载 |
| `#438` | `fe1ccf7d5b643e3e01a4ca6187341569d01de295` | `7fd20c9917a00dd35095b90202b038cc6ec8927f` | 8/8 success | Wave U4-A / `#436`：Markdown 代码块语言头/复制/文件链接定位；时间线品牌图标、悬停操作簇、ContextMenu 与时间戳格式切换；选区复制/引用拆分；输入舱补全与全局快捷键 `Ctrl/Cmd+N/B/J/K`、`Ctrl/Cmd+Shift+A/M` 焦点守卫 |

**Wave U5（`#440`）交付与验证证据**：

- **矩阵回归**（`crates/soxu-desktop/src/shell/tests/wave_u5_matrix.rs`，挂入 `shell/tests/mod.rs`）：6 个 `#[gpui::test]` 覆盖 4 视口（`1280×720`/`1120×720`/`800×600`/`800×480`）× 4 材质（`Solid`/`Mica`/`MicaAlt`/`Acrylic`）× 双主题（Dark/Light）× 双动效（`reduce_motion=false/true`）共 64 组合的 Titlebar/Statusbar/Sidebar/LeftDrawer/中栏纸面浮岛（Solid 零间隙、毛玻璃 6px 与 `<640px` 2px）/RightPanel/RightDrawer 落位、不重叠与不越界；连续多帧 `simulate_next_frame == 0` 与 `redraw::renders` 静止；输入舱局部编辑与运行态侧栏更新不击穿静态兄弟 `.cached()` 视图；Tab 焦点环绕、`Ctrl/Cmd+K` 开关与还焦、设置模态 Tab 不逃逸与 Esc 还焦、窄视口左抽屉焦点守卫。`cargo test -p soxu-desktop --lib --locked --jobs 2 shell::tests::wave_u5_matrix`：6 passed。
- **Gallery `Skeleton` 覆盖**：`crates/soxu-ui/examples/gallery/wave_a2.rs` 在高刷原语分组展示 `Skeleton` 主条/次条/圆头像样例，`gallery/tests.rs` 验证尺寸、落位与减弱动效下保留占位；`cargo test -p soxu-ui --examples --locked --jobs 2`：14 passed。
- **Windows 11 隔离实机冒烟**：使用 `cargo build -p soxu-desktop --bin soxu-desktop --locked --jobs 2` 构建的 debug 可执行文件，在 `%TEMP%/soxu-u5-smoke-<随机>` 隔离目录中以 `SOXU_PREVIEW_APPDATA=<隔离目录>/appdata`、`--preview-fixture crates/soxu-desktop/tests/fixtures/session-preview.json` 与 `SOXU_FRAME_LOG=<隔离目录>/frames.tsv` 启动两次。真实窗口 `Zed::Window` 标题 `Soxu` 分别于 `583 ms` / `623 ms` 创建；`SOXU_FRAME_LOG` 首帧 `t_ms=262.84` / `262.99`、渲染 `cpu_ms=12.54` / `12.04`；首屏 3 帧在 `t_ms=527.79` / `548.24` 内收敛（平均帧间隔 `132.47` / `142.62 ms`，最大 `251.63` / `259.44 ms`，平均渲染耗时 `6.40` / `6.21 ms`）；`t+3s` 与 `t+7s` 采样数均为 3，即约 7 秒空闲窗口内新增帧采样为 0（空闲期重绘 0 fps）。经 `WM_CLOSE` 优雅关闭，进程退出码 `0`、无 panic、无残留进程；隔离偏好目录写入文件数为 0，临时目录与脚本均已删除，未提交二进制/日志/截图。
- **决策与经验**：`docs/ops/DECISIONS.md` 与 `docs/ops/decisions/architecture.md` 新增 ADR-020（四档表面材质、Windows 11 默认 `MicaAlt`、跨平台 `Blurred` 降级、Framed Paper 几何、WCAG AA 对比度守恒与双层光影防黑描边）；`docs/ops/LESSONS.md`/`LESSONS-DETAILS.md` 沉淀 `L-056`–`L-059`（`#[path]` 测试挂载、`.opacity(0)` 可聚焦按钮、`PopupSurface` `restore`+`begin_close`、跨平台原生依赖源码白盒核查）并归档 4 条低活跃旧条目维持活跃表 25 条上限。

**边界（诚实保留）**：上述自动化与 Windows 隔离实机冒烟不替代物理原生中文 IME 候选窗、读屏与 Windows 原生 UIA、物理 90Hz+ 与物理字形连字、macOS/Linux `Blurred` 真实叠层及非 Windows 毛玻璃人工视觉验收；`#305`、`#307`、`#308`、`#309` 保持开放；物理与跨平台人工真机验证项继续作为未闭合边界保留，不虚标为已验收。本波严格按 Owned Paths 未修改 `Cargo.toml`、`Cargo.lock`、`design-system/soxu/preview.html`、`aoci*`、`.aoci/**`，AOCI 增量维护待稳定后单独收口。

**合并与 CI 补记**：Wave U5 PR `#441` 已合入 `main`，合入 SHA `788ae7b`（head `f4c26f05`），PR CI run `52535470106` 为 `completed/success`。收尾项（左抽屉焦点守卫断言增强、台账表述校准与全仓 AOCI 认知增量维护）由 `#442` 单独收口。
