Soxu / REVIEW TEMPLATE / 2026-12-02

本模板用于所有实施类 PR 的独立审核任务书。任务书必须**在 PR 出现前**写好，且六段齐全；缺任一段的审核结论不得作为合入门禁。

## 0. 目标与对象

- 工作树（checkout PR head、只读）：
- PR / Issue / 父史诗：
- 合入基线 `main`：
- **审核对象 SHA 必须在报告头部写死**；若跑完发现远端头已变，一律标注「对 X 有效、对 Y 未覆盖」，禁止跨 SHA 结论。

## 1. 范围与契约

- Owned Paths 白名单（逐条列出），禁改清单（协议 / Daemon / PWA / 设计系统 / 令牌 / 根 Cargo.toml / `.cargo/config.toml`）；
- 越界判定以 `git diff --stat <base>...<head>` 为准，不看自述；
- 依赖/锁文件变更必须说明来源（是否 dev-only、是否新增）；
- 提交规范、隐私（本机路径 / 凭据 / token）、`--no-verify`。

## 2. 行为正确性（按 Issue 条目逐条）

- 每条给「文件:行 + 判定 + 证据」三件套；不接受「已实现」「看起来正常」；
- 纯逻辑必须有单测名与 `test result`；
- 状态机类改动必须核「陈旧响应丢弃 / 失败降级 / 幂等」三件套；
- 跨模块接线必须核调用点唯一性与签名一致性。

### 2.4 不变量表（用例下限，缺行即 REQUEST-CHANGES）

先看作者交的「不变量 × 用例全名 × 平台」三列表，至少要覆盖：

1. **原子性**，以及事务闭包内**允许/禁止**取哪些锁（锁序要写出来）；
2. 工作区/资源级请求的**唯一权威写入点**（穷举全部写入入口，逐个说明是否收敛到同一处）；
3. **路径身份矩阵**：每平台至少一条「期望同」+ 一条「期望异」；
4. **新代码连旧端**的具体行为（缺失字段、未知命令、能力未声明）；
5. 每个「拒绝」语义必须配一条**「允许路径可达」**用例（证明拒绝之外真能做到）。

该表缺失任一行即判 REQUEST-CHANGES；表外发现的新问题回填本表，**不另立流程**。
修复轮要求：每关一条阻断至少留一个可回退提交，禁止把所有阻断压进一个巨提交（否则下轮无法分条归因）。

### 2.5 单文件体量（软上限 500 行）

- 新增或重构的渲染文件软上限 **500 行**；审核需在对照表逐文件给出 `wc -l` 实测值。
- 超过 500 行必须说明拆分计划；超过 **750 行**在 `pwsh -NoProfile -File scripts/verify-gui-hygiene.ps1 -Strict` 下计阻塞，不得合入。增量模式下只有**本轮新增**的 >750 行文件使退出码非零，基准提交前既存的存量文件仅输出 `[WARN-SIZE]` 告警。
- 只拆「按分区 / 按职责」的小文件（200–400 行为宜），禁止为压行数把逻辑塞进超长 `match` 或宏；拆分后必须保持原有测试全绿。
- 引用依据：`docs/dev/gui-implementation-plan-2026-12-06.md` §八（软上限 500 行，超 700 行需说明或拆分）与 `.agents/skills/soxu-gui-visual-spec/SKILL.md` §8（`>500` WARN、`>750` 在 `verify-gui-hygiene -Strict` 计阻塞）。**既有存量文件受增量基线豁免，仅新增/重构渲染文件适用上述体量门禁。**

### 2.6 UI 控件 ↔ 协议能力接线核查（严禁占位 Toast 死按钮）

- 审核必须核对每个可交互控件对应的真实能力：`RpcCommand` / 前端 `on*` 回调 / 本地状态机。逐项给出「控件 → 处理函数 → RPC 或状态变更 → 失败降级」四元组。
- **严禁**点击后只弹「尚未接入」「随 #307 / #308 接线」占位 Toast 或空实现按钮；能力未开放时必须显式禁用（`disabled` + 中文原因 Tooltip），不得伪装为可用。
- 写操作（`ExecuteRewind` / `ExecuteStructuredCommit` 等受能力位门控的命令）必须在能力位未声明时禁用并给出中文指引；只读预览不得越权写盘。
- 提交前需贴 `node scripts/sync-i18n.mjs --check`、`node scripts/verify-design-system.mjs`、`pwsh -NoProfile -File scripts/verify-gui-hygiene.ps1` 的原始输出；任一失败即 `REQUEST-CHANGES`。

## 3. 声明核对（本段专门防「凭印象断言」）

对 PR/文档中所有**否定性或能力性断言**逐条核对，必须给出可指认的源码位置：

- 「X API 不存在 / 框架不支持」→ 给出依赖源码 file:line（例：`gpui-pre-0.3.14/src/elements/animation.rs:15` 证明存在 `Animation`）；
- 「只能部分交付 / 协议不支持」→ 给出协议或服务端位置；
- 「已实测通过」→ 给出截图 + 完整 SHA-256 + 帧摘要；
- 任何「缺口」都要区分 **原语缺失** 与 **本轮范围决策**，二者不得混写。

## 4. 证据完整性

- 截图必须落盘，PR 表内 SHA-256 **由脚本重算**：`pwsh -NoProfile -File scripts/verify-evidence.ps1 -EvidenceDir <dir> -Manifest <表文件>`；
- 每张图要有 sidecar：`method / request_id / behavior / result`；
- 四视口 / 四模式矩阵缺项须显式标注「未覆盖」；
- 隔离 daemon 端口与用户 daemon（`127.0.0.1:7698`）前后对照必须有记录；
- Anode 退出码、残留进程数。

## 5. 回归不回退

- 前置 PR 的关键接线逐项点名核对（例：`#307` composer/requests/theme bridge、`#316` window_controls/layout、`#321` `.cargo/config.toml`）；
- 前几轮已修缺陷是否被改坏（陈旧丢弃、软失败、id 命名、还焦栈语义）；
- 门禁测试是否被削弱（放宽超时、`#[ignore]`、删断言、假 ID）。

## 6. 门禁（贴原始输出）

```powershell
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo fmt --all -- --check"
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo clippy -p <pkg> --all-targets --locked --jobs 2 -- -D warnings"
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo test -p <pkg> --locked --jobs 2"
pwsh -NoProfile -File scripts/check-all.ps1
git diff --check
```

## 输出格式

```text
[REVIEW / #<issue>-R<n>] verdict: APPROVE | REQUEST-CHANGES | BLOCKED
- 审核对象 SHA：
- 范围与契约：PASS/FAIL + 证据
- 行为正确性：逐条 …
- 声明核对：逐条 …
- 证据完整性：PASS/FAIL + 脚本输出摘要
- 回归不回退：PASS/FAIL
- 门禁：原始输出摘要
- 阻断项：≤6 条 + 文件:行 + 修复建议
- 非阻断建议：
- 可否合入：是/否
```
