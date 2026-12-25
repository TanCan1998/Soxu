# 工程与交付决策

下列状态与版本以决策日为准。当前适用范围由决策索引维护。

## ADR-006

**全线采用最新稳定版工具链与 Git Emoji + 隐私拦截双重门禁**

- **状态**：已采纳（2026-11-24）
- **决策**：默认采用 Rust `1.99+`（`edition = "2024"`, `resolver = "3"`）、Node `26`、`pnpm 12`、`gpui-component v0.11+` 与 `actions/checkout@v7` 等最新稳定版；所有提交强制执行 Git Emoji 规范与 `gitleaks` + 个人路径隐私扫描（本地 `.githooks` + 云端 Actions 双重拦截）。`#405` 对日常 Emoji 校验范围与显式历史审计的细化见 ADR-019。

## ADR-007

**主控只编排审查、Antigravity 延期与 Pi/Git 正交并行**

- **状态**：已采纳（2026-11-25，治理 Issue `#34`）
- **背景**：用户明确要求主控只分配、监督和审查，编码通过 独立 Worktree 完成；Antigravity（`#26`）只读边界尚未闭合，用户同意暂缓该线，不再阻塞其他阶段，同时参考 PiDeck 优化 Pi（`#32`）并启动 M3 只读底座（`#33`）。
- **角色与隔离**：执行代理在自己的隔离工作树中完成实现、测试、提交推送与创建 PR，严格遵守 Issue Owned Paths；不得改主检出、其他分支或真实用户全局配置，不自行合并 PR、回收工作区。主控分配和监督任务、独立审查证据并负责批准后的串行合入，不直接编码。
- **本轮边界**：
  - `#32` 仅接通 Pi 原生 RPC 的 `Queue` / `Steer` / `Stop`，正确验证 active/settled 状态和控制应答，纠偏成功不重复排队。PiDeck 只参考原生 Pi 控制、事件和队列设计，继续遵守 ADR-002：不引入 ACP、不扩大权限、不复制凭据或用户配置。
  - `#33` 仅通过本机 Git 提供仓库身份、分支/HEAD 与结构化 `status --porcelain=v2 -z` 只读探测，不自动 stash/reset/clean，不一次实现 Worktree 池、Diff、Checkpoint 或提交引擎；保持 `CheckpointSummary` 兼容，公共依赖或协议变更先报主控。
  - `#34` 仅维护当时的进度、决策与本分支认知资产，三线分工见[历史波次](../PROGRESS-ARCHIVE.md#31-pi--git-波次收口与工作区盘点)。
- **延期不等于验收**：`#26` 保持开放，保留已有驱动、防护和探针，Antigravity Daemon 路由继续关闭。恢复该线时必须另行闭合真实入口、配置来源、校验到启动竞态、运行期保护及取消边界；不得把七种流式格式或六类已接线 CLI 写成 M2 七代理全验收，也不得把 M3a 派发或只读底座写成 M3 全完成。
- **收口顺序与证据**：治理 Issue `#34` 对应的 PR `#35` 先合流，再按 Issue `#32` → Issue `#33` 的业务 PR 串行审查合入，业务开发本身可并行。每个执行代理须提供 Owned Paths 审计、完整 `scripts/check-all.ps1`、AOCI 对齐及剩余风险；模拟夹具和真实原生 CLI 证据分别报告。后一个 PR 由其执行代理吸收最新 `main`，处理测试及 AOCI 冲突后复跑门禁，不得用整卷覆盖丢弃前一 PR 的认知。公共契约若必须调整，先派独立契约 PR 合入，再继续受影响分支。主控在每次合入收口时安排更新看板；本决策不授权执行代理合并或回收。

## ADR-008

**主控自主经验收集与流程自优化闭环（Self-Evolving Orchestration）**

- **状态**：已采纳（2026-11-27，治理 Issue `#74`）
- **背景**：多波次多 Worktree 并行研发与双平台真机验证持续暴露跨工具链、环境隔离、AOCI 协议及缓存容量等高频陷阱；仅靠人工回顾容易重复踩坑，且单靠上下文总结无法跨 AGY/Codex 会话无损传承。
- **决策**：分开保存活跃规则和原始证据，按事件触发复盘，晋升后用规范或自动化承接。
- **约束与边界**：任何流程自主晋升均不得削弱根指令的安全红线，不得改写 `AGENTS.md` 中 `<!-- aoci:begin -->`~`<!-- aoci:end -->` 托管区块，不得修改本机用户全局配置，也不得将真实用户名路径或凭据写入版本化文件；已被脚本或自动化测试完全机器防呆的条目须及时归档剪枝。

## ADR-009

**双仓解耦联动发版（soxu-releases）与分级抗压 CI 架构**

- **状态**：已采纳（2026-11-27，治理 Issue `#76` / 对标 `yetone/magpie`）
- **背景**：私有主仓无法直接向公网分发公开包管理器（Scoop / Homebrew / Winget）与下载直链，且单仓 CI 此前缺乏修改域分级、`main` 并发保护与超时护栏。
- **决策**：
  1. 主仓 CI（`.github/workflows/ci.yml` + `scripts/detect-check-scope.ps1`）实行按路径域与 Cargo 反向依赖闭包的精确分级检查，同时对齐 Magpie 抗压规则：`main` 永不因新推送取消在途 run、全 Job 显式 `timeout-minutes`、`CARGO_INCREMENTAL=0`、设置汇总门禁 `ci-gate` 兼容 skipped job；
  2. 新建公开联动发版仓库 `TanCan1998/soxu-releases` 与主仓 `.github/workflows/release.yml`：主仓以只读 Deploy Key（配于联动仓 `SOXU_DEPLOY_KEY`）配合限流退避 `repository_dispatch` 触发联动仓执行多平台 release 编译、实机 `--version`/`--help` 冒烟验证、`SHA256SUMS` + SLSA 构建溯源及包管理器清单自动更新，随后主仓镜像产物并用双重 `sort -V` 保护最高语义版本 `Latest` 标记；
  3. 新增 `docs/ops/CODE_STANDARDS.md` 并在 `docs/ops/LESSONS.md` 引入 `Seen N×` 复现自动晋升规则与 `--match-head-commit` 锁 SHA 合入纪律。

## ADR-010

**Soxu 项目级关闭 `context-mode` 并采用语义索引 + 作用域节流治理上下文**

- **状态**：已采纳（2026-11-27，治理 Issue `#78`）
- **背景**：实测全局 `npm:context-mode@2.2.1` 会对超过 16 KB 且未传分段的 `read` 直接拒读、将 >4 KB 输出截断入本地 FTS5 索引，并在 `before_agent_start` 拼接动态状态破坏 Prompt Cache 命中率；在中大型 Rust/TypeScript 跨模块改造中易诱发残缺上下文与返工死循环。同时，若本机 Pi `trust.json` 未将主仓与 worktrees 父目录加入信任列表，非交互派发会跳过项目级 `.pi/settings.json` 与 `aoci` MCP。
- **决策**：
  1. 在仓库根目录配置 `.pi/settings.json`，在项目作用域内将 `npm:context-mode` 的 `extensions` 与 `skills` 置空，保障长链路编码时完整 `read` 源码与 API Prompt Cache 稳定性；不修改全局面向外部重 I/O 场景的通用设置。
  2. 以 **AOCI 认知索引 + CodeGraph 符号关系图 + Git 版本化 `docs/ops/` 事实文档**替代 FTS5 压缩记忆；命令输出侧通过 `scripts/detect-check-scope.ps1` 精准收敛范围与日志摘要替代黑盒过滤；重型编译日志排障与外部网页调研交由独立探索会话完成。
  3. 本机使用前须确保 Pi `trust.json` 覆盖主仓与对应的 worktrees 祖先目录，以激活项目级 `.pi/settings.json` 与自动 AOCI MCP 挂载。

## ADR-011

**双仓工具链单一真相源、可区分缓存边界与按事件分组的并发治理（CI-D）**

- **状态**：已采纳（2026-11-27，Issue `#92`，对标 `padu`）
- **背景**：`mise.toml` 已锁定 Rust `1.99.1`、Node `26.13.1`、pnpm `12.21.0`，但工作流里仍有三类硬编码：`toolchain: 1.99.1`（格式与矩阵各一处）、`version: 12`、`node-version: '26'`；联动发布仓另用 `toolchain: stable` + `version: 12` + `node-version: '26'`。CI-C 的审核 run 已实测 PWA 作业装到 `pnpm 12.17.0`，与锁定的 `12.21.0` 不一致——即"声明一套、实跑一套"，且不会报错，逐平台证据因此失真。缓存键 `key: ${{ matrix.platform.id }}` 也没有工具链、锁文件、profile 与 feature 维度。
- **决策**：
  1. **版本单一真相源**：新增 `scripts/read-mise-versions.ps1`，从受信任来源（工作树或 `-Ref` 提交）严格提取三个精确版本。缺项、范围/浮动/复合/标签版本、重复声明、未知工具或字段、畸形 TOML 一律非零退出，**不回退内置默认值**；输出只含版本、`mise.toml` 摘要与 ref 名，不含绝对路径或令牌。
  2. **只读一次、按输出传递**：版本只在 `detect-changes` 解析并写成 `rust_version` / `node_version` / `pnpm_version` / `mise_toml_sha256`，其余作业一律消费输出；安装后各跑一次 `-AssertInstalled` 把实测 `rustc` / `node` / `pnpm` 与声明比对，让"参数写对但没真装上"也失败闭合。
  3. **缓存键七维绑定**：`platform.id` / `runner.os` / `runner.arch` / `rust_version` / `profile-dev` / `features-default` / `hashFiles('Cargo.lock')`。实测缓存键由 `v0-rust-rust-check-<os>-<arch>-<hash>` 变为 `v0-rust-<platform>-<os>-<arch>-rust-<version>-profile-dev-features-default-lock-<sha>-…`，新旧键不交叉，不会跨工具链或跨依赖图复用。
  4. **并发按事件分组（原决策；`main` push 后由 `#405` 调整，见 ADR-019）**：组名 `ci-<event>-<ref>`，`cancel-in-progress` 仅对 `pull_request` 为真。**实测约束**：GitHub 在**运行时**求值 `concurrency`，`queue: max` 与解析为 `true` 的 `cancel-in-progress`（动态表达式同样算）共存会让整个 workflow 判非法并**零作业**失败。因此在"同一 workflow 必须同时服务 PR 取消与 main 排队"的前提下只能使用 `queue: single`，并把该组合写进静态契约（`concurrency_queue_max_with_dynamic_cancel`）拦住后续回退。
  5. **发布链路同源且不缓存**：发布仓从已核验 `commit_sha` 的 `mise.toml` 读版本（复用源仓解析器，不复制实现、不写常量），三作业消费输出并实测比对；发布链**不挂任何持久依赖缓存**，并把 `rust-cache` / `actions/cache` / `sccache` / pnpm cache 纳入禁止清单——主仓 CI 与发布仓共用 Actions 缓存服务，同键构建可能命中不同源码树的指纹产物。
  6. **darwin-amd64 原生 Intel**：正式发布的 amd64 改由 `macos-15-intel` 原生构建并执行二进制 + daemon 冒烟，不再以 arm64 宿主交叉编译后标注"未原生验证"；四平台资产名、SHA256SUMS 严格校验、SLSA、逐作业 SHA 校验与只读权限保持不变。
- **实测证据**（同一 SHA `cd32db4`、同一 Runner 标签与工具链、`Cargo.lock` 未变，run `46024301919` 的 attempt 1 冷 / attempt 2 热）：

  | 平台 | 阶段耗时 冷→热（ms） | 缓存包 | 实测工具链 |
  | :--- | :--- | :--- | :--- |
  | linux | fetch 818→402 · clippy 32407→4842 · test 49883→36192 | 209,487,214 B | rustc/cargo `1.99.1` |
  | macos-arm64 | fetch 2027→4004 · clippy 24540→13005 · test 51732→77171 | 178,139,667 B | rustc/cargo `1.99.1` |
  | windows | fetch 13409→16758 · clippy 31951→9485 · test 130850→126677 | 187,068,052 B | rustc/cargo `1.99.1` |
  | PWA 作业 | — | — | node `v26.13.1` / pnpm `12.21.0` |

  **不宣称整体提速**：热缓存主要改善 Clippy（linux 32.4s→4.8s、windows 31.9s→9.5s、macos 24.5s→13.0s），而 `cargo-test` 在 macos 与 windows 上并未变快（macos 51.7s→77.2s，windows 130.9s→126.7s），`cargo-fetch` 在 macos/windows 上反而变慢。这些是真实观测值，受 Runner 方差影响，不构成"缓存使整体构建更快"的结论。

- **并发实测**（真实 run，禁止 push `main`，故 main 自身 ref 未直接实测）：
  - **PR 取消**：run `46026390870`（`ee8d54c`，创建 15:36:21，已 in_progress）被随后创建的 run `46026504778`（`686b405`，创建 15:37:08）取消；已完成的 `Detect` / `Rust Format` / `PWA` 保留 success，`Governance` 与三个 `Rust` 矩阵实例为 cancelled，`CI Gate` 按契约判 failure——取消不计为通过。
  - **手动触发独立分组**：run `46026504778`（pull_request，首个 job 15:37:47 起）与 run `46026938724`（workflow_dispatch，首个 job 15:40:10 起）**同时 in_progress**（重叠 15:40:10–15:43:08），证明 dispatch 组与 PR 组互不占位。
  - **非取消语义排队**：run `46026961283`（dispatch，创建 15:40:16）**未取消**在途的 `46026938724`，其首个 job 直到 15:45:18 才开始（对方 15:45:15 结束），排队约 302s 后 FIFO 执行。这与 `main` push 的配置路径完全同一（`cancel-in-progress` 解析为 false）。
  - **口径纪律**：`run_started_at` 在排队 run 上等于创建时间，排队等待只能从**首个 job 的 `started_at`** 读出；墙钟只能用 job 起止计算，不能用 run 的 API 时间戳凑。
- **校验与契约**：`verify-ci-gate.ps1` 新增硬编码版本、版本来源接线、缓存键维度、并发组/取消/queue 合法组合、摘要接线断言；`test-ci-gate.ps1` 扩到 514 项断言（含 8 个负向变体与 Summary 脱敏用例）；`test-read-mise-versions.ps1` 81 项断言；`check-all.ps1` 在 `mise.toml`/读取脚本/`ci.yml` 变更时自动跑版本自测。
- **未验证边界**（不得当作已完成）：① 联动仓未实际运行 `release.yml`（无 `v*` 正式 tag 授权，也未确认 `SOXU_RELEASES_TOKEN`/`SOXU_DEPLOY_KEY`），`macos-15-intel` 原生 Runner 与 daemon 冒烟**未在真实发布 run 中执行**，只做了 workflow 语法与安全自检；② `main` 自身 ref 的排队未直接实测（禁止 push `main`），以同配置的非取消分组实测替代；③ `queue: max` 的多 pending 能力在本仓不可用（见决策 4），本 PR 不声称取得 `queue: max` 通过证据。

## ADR-017

**主导者监督与任务分工**

- **状态**：已采纳（2026-12-17，用户指令）
- **背景**：并行开发要求统一责任和交付证据，避免主导者与执行者同时修改业务源码。
- **决策**：
  1. 将任务协调与业务实施分离，避免同一工作树同时写入。
  2. 按风险安排独立审核、资源巡检与台账收口。

- **影响**：保留独立工作树和审查职责。旧宿主专属调度条款已撤销。

## ADR-018

**G1→G2→G3 推进序列与受控设置边界（2026-12-17）**

- **状态**：已采纳并收口（2026-12-09 主控裁决，2026-12-17 记录并补充 G1-A/G1-B 合入事实、G1 实机复验收口与 G2 启动）
- **背景**：`#384`（G1-A）与 `#385`（G1-B）只属于路线 A 的 G1；父项 `#305` 与实机验收 `#309` 保持 `OPEN`，单个子单 PR 只关闭自身，不得代替父项或硬件验收结论。
- **决策**：
  1. **推进顺序固定为 G1 → G2 → G3**：G1-A（`#384`）先行、G1-B（`#385`）随后；两个 G1 子单均合入且对合并结果完成实机回归后才进入 G2；G3 等待 G2。
  2. **受控设置边界**：依赖 Daemon 写授权或 M3 写能力的设置项保持可见但受控只读，必须说明真实原因与本机能力/授权状态，不开放写入、不以占位成功绕过；设置真接线归 G2，不在 G1 越权。
  3. **调度中心只读边界**：工具坞与命令面板只打开既有只读调度清单面板，不构成创建、触发或执行调度的授权；离线、无工作区或未协商 `schedules` 能力时显示对应降级原因，只走既有只读列表查询。
  4. **AOCI 边界**：`aoci*.txt` 与 `.aoci/**` 由主导者另行派发治理单统一维护，业务分支不随单改动。
- **影响**：G1-A 的 PR 正文只写 `Closes #384`；`#305`、`#309` 由主导者待 G1-B 与实机回归后另行核验，不能在本单被误关。
- **G1 收口补充（2026-12-17）**：
  1. **G1-A 合入事实**：PR `#388`（`7e70992`，合入时间 2026-12-16T23:21Z）已合入 `main` 并自动关闭 `#384`；独立审核 R2 对 head `0537bac` APPROVE（`P0=0/P1=0/P2=4`）。macOS CI 暴露标题栏红绿灯 `inset=78px` 未计入工具坞锚点导致触发键左偏，返工新增 `dock_anchor_right_edge(titlebar, inset)` 并补 `inset=0/78` 纯逻辑回归后，Windows/Linux/macOS Rust、Format、Greptile、PWA 通过；仅治理门禁因主干既有提交 `d230d68`/`8e9a62d` 缺 Emoji 前缀失败（非本波引入，未绕过 hooks）。
  2. **G1-B 合入事实与两次范围裁决**：PR `#390`（`28b7884`，合入时间 2026-12-17T01:28Z）已合入 `main` 并自动关闭 `#385`；独立审核 R1/R2 REQUEST_CHANGES 后 R3 对 head `5c0581c` APPROVE（`P0=0/P1=0/P2=4`）。主导者在 Issue `#385` 评论中作出两次范围裁决：
     - `G1B-385-SCOPE-terminal-esc-tests-v1`：允许最小更新 `crates/soxu-desktop/src/shell/panels_tests/terminal_tests.rs` 与（同源失败时）`focus_tests.rs` 的旧 Esc 契约断言，改为只向 PTY 发送一次 `\x1b`、不触发全局 `StopTurn`，并补退出终端焦点方式与模态优先级回归，不得削弱其他断言；
     - `G1B-385-SCOPE-focus-guard-v1`：允许在 `crates/soxu-desktop/src/shell/runtime_frame.rs` 的 `flush_runtime_bindings` 末尾将壳层权威上下文（模态/设置/命令面板/inbox/引导/调度面板、输入舱 IME 组合态、终端持焦等）计算并同步到 `TimelineFocusGuard`，并补 `focus_tests.rs` 真实宿主回归；合法场景外不得抢焦，确实聚焦后才标记已尝试/可重试，不新增重复权威状态。
     - 返工修订纳入左右抽屉焦点守卫、浅色终端 ANSI 令牌化与对比度断言（Default ≥ 7:1、非灰阶 ANSI ≥ 4.5:1）、斜杠命令焦点归还编辑器；CI 三平台 Rust 与 PWA 通过，治理门禁同上受既有 Emoji 历史影响。
  3. **G2 门禁事实**：虽然 G1-A 与 G1-B 均已合入 `main`，但二者合并结果在 Anode 独立座席 `800×480`/`1280×720` 及实机点击/键盘序列的**实机复验尚未完成**（尝试 `seat_lease action=acquire` 失败：Windows 无法登录座席，`disconnect reason 2055`，未采集任何截图/SHA/视口证据）。按本条决策 1，**G2 不得在合并实机回归通过前启动**；`#305`/`#309` 由主导者待后续核验，保持 `OPEN`，不得冒称已实测。
  4. **收口维护**：G1 业务 PR 未改 `aoci*.txt` / `.aoci/**`；G1 交付收口由 `docs/g1-closeout-20261217`（PR `#391`）完成，本轮 G1 实机复验与观察项修复收口由 `docs/g1-qa-closeout-20261217` 在文档稳定后按正式治理流程增量维护受影响认知条目，不重建全仓索引、不手改索引文件与 `.aoci/config.json`。
  5. **G1 实机复验收口与 G2 启动（2026-12-17）**：
     - **复验与修复事实**：`#392` 合并后隔离实机复验（PR `#395`，`7904094`，报告 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`，68 张 PNG+sidecar，`verify-evidence.ps1` 退出 0）首轮在 `5740e93` 阻塞上报 `#393`（输入舱 `+`/权限/移交浮层无背景/描边/圆角，800×480 顶入标题栏），`#394`（`c490ff7`）以统一 `anchored_panel` 表面外壳 + `place_overlay` 安全定位与滚动修复并在 `c490ff7` 复验通过。`#396` 两项 P2 观察由 `#397`（`f084994`）修复并经 `#398` 修复后实机快速复验（PR `#399`，`bae5514`，追加报告 70 行、33 张 PNG+sidecar，新二进制 desktop `F9FEFAD2…`/daemon `24BB03B5…`）确认：P2-1 根因为绘制期 `flush_runtime_bindings` 调 `TimelineView::apply_snapshot` 时 GPUI draw-phase 吞掉 `cx.notify()` 且 `.cached()` 复用旧帧，拆为 `flush_render_bindings`（render 不提交快照）与 `flush_timeline_if_due`（`tick` 与 `apply_daemon_update` 非绘制期提交）并补真实事件路径 `shell/tests/remote_repaint.rs` 回归，实机无输入静置在 reject `+2.023s`/approve `+2.010s` 自动出现审计行且 t5/15/18s 同哈希（`4FC257FE…`/`B0EB7E35…`）；P2-2 以 `menu_row_with_reason` 标签与原因分行换行并补 320px 回归，实机禁用原因完整换行无截断（`18DCBE96…`、`3E68324D…`、`BB16C3CF…`、`77827D48…`）；既有审批默认焦点/Enter 不批准/鼠标允许路径回归通过。
     - **门禁结论**：主导者裁定 G1-A+B 合并实机回归及 P2-1/P2-2 观察项闭环，本 ADR 第 3 条 G2 门禁满足。**P2-3 不随本轮关闭**：`deferred` 浮层内菜单项未出现在 UIA 树，仍为后续无障碍专项；物理键盘原生中文 IME 候选窗、真实读屏软件播报、物理 90Hz+ 真屏帧率、macOS/Linux 真机、真实 Daemon 业务写链路仍未验证，不得写成已通过。
     - **G2 拆分与顺序**：G2 拆为 **G2-A `#400` 三语动态切换覆盖全界面**（独立分支 `feat/400-g2a-i18n` 进行中，不在本收口分支内）→ **G2-B 设置真接线**（排队）→ **G3 等待 G2**；`#305`/`#309` 保持 `OPEN`，不随 G1 收口 PR 关闭。

- **G2 合入补充（2026-12-18）**：`#402` 完成 G2-A 三语切换，`#403` 修复合入后发现的繁中命令分组和输入舱叠字；`#404` 只交付 G2-B 字体首批，不将其认定为设置全量接线。真实 Daemon 业务写链路、跨平台 GUI 和物理专项验收不由 PR / CI 代替；未获授权的写入口继续按本 ADR 第 2 条保持受控。`#305` / `#309` 仍开放，G3 不启动。精确 SHA、验证范围及未闭合事项见 `PROGRESS.md` §2.5。

## ADR-019

**Git Emoji 增量校验与 main push 逐次留证**

- **状态**：已授权并合入（2026-12-18，`#405` / `9572453274563a221250f081300dc9e829b876f0`）。本条追记已合入决策，不新增授权。
- **背景**：`#402` 合入后的 `main` push 与 `#403` / `#404` 的旧治理运行把主干祖先标题 `d230d68` 误算进强制滚动标题检查，独立扫描因前序失败而跳过。不能通过重写历史、跳过 hooks 或借用其他运行的证据来解除阻塞。
- **决策**：
  1. **标题校验与历史审计分离（细化 ADR-006）**：日常门禁对固定基线检查新增标题，PR 仍检查 PR 标题；范围或历史无法核验时失败，不静默退回滚动窗口。全部可达标题历史改由显式 `HistoryAudit` 审计。各事件和本地的参数与范围见 `#405` 合入后的 [`CODE_STANDARDS.md`](../CODE_STANDARDS.md) 第四节。
  2. **避免后续 push 替换待运行的增量检查（调整 ADR-011 第 4 条）**：`main` 每次 push 按 `run_id` 独立分组，PR 仍按 ref 分组并取消同组旧 run，手动触发与两者隔离。保留 `queue: single` 与禁止 `queue: max` 搭配 PR 动态取消的约束。多 push 并发调度只有工作流契约和夹具证据，未在 GitHub 实测。
  3. **扫描与 hooks 不变**：只调整 Emoji 标题范围，保留原合成合并树检出、完整历史、全跟踪文件卫生、远端实际 Gitleaks 全历史扫描与本地既有扫描行为；未执行的扫描不计通过。`.githooks`、隐私规则、受保护分支与 `CI Gate` 证据契约不变。
- **决策链与证据**：旧 CI 归因 → 单独授权 `#405` → R2 独审批准并留下非阻断 P2（在本日志补记 push 并发分组）→ R3 修复 Linux 夹具，独审对精确 head `a725aeedf0f0a5076a21b39e0beb79e0ea8dd789` 批准 → PR run `50307090686` 通过后正常 squash → 本地台账追记 R2 的 P2，不把文档收尾算作 `#405` 的代码改动。主线 push 与业务 PR 的后续证据分别登记于 `PROGRESS.md`，本决策不替代任何业务审核、线程处理或实机验收。
- **后续合入口径**：`#403` / `#404` 分别按各自精确已审 head、PR CI 与 squash 后独立 `main` push 留证。候选树与合并树一致只证明内容一致，不能以 PR CI 代替 `main` push，更不能把条件跳过标为通过；旧失败与新成功均保留在各自的运行记录。
- **G2 收口留证（2026-12-18 合入与 CI 回读；2026-12-19 台账复核）**：`#402` 的 PR run `50082642258`（`pull_request`，head `8760fdde`）`completed/success`（8/8），Gitleaks 实扫 273 个提交、无泄漏，四个条件专项 `skipped`（不计通过）；合入后 `main` push run `50084596391`（`push`，head `3baade0`）在旧 `[Git History]` 步骤被祖先 `d230d68` 标题阻断，Gitleaks 与条件专项均 `skipped`，属旧治理红灯而非 G2-A 业务失败。`#405` 合入后的主线 push run `50311286536`（`push`，head `9572453`）已回读为 `completed/success`（8/8），Gitleaks 实扫 270 个提交、无泄漏，治理专项实际执行通过；其 PR run `50307090686`（`pull_request`，head `a725aee`）8/8 通过，Gitleaks 实扫 274 个提交、无泄漏。`#403` 的 PR run `50315116448`（`pull_request`，head `786bdca`）和主线 run `50317986165`（`push`，head `d30c446`）均 `completed/success`（8/8），Gitleaks 实扫 270 / 269 个提交、无泄漏，四个条件专项 `skipped`（不计通过）。`#404` 的 PR run `50326766981`（`pull_request`，head `171cf00`）和主线 run `50330776572`（`push`，head `f328e42`）均 `completed/success`（8/8），Gitleaks 实扫 270 / 266 个提交、无泄漏，四个条件专项 `skipped`（不计通过）。运行状态、步骤、未覆盖实机项与目标工作树 AOCI 实测见 `PROGRESS.md` §2.5；CI 绿不代替真实设备、完整认知校验或 AOCI 对齐，本独立文档 PR 也不写成已合入。
