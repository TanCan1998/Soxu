# Git 写入口授权模型（M3 Execute*）

> 范围：`ExecuteRewind` / `ExecuteStructuredCommit` 与后续 `prune` / `repair` 写入口。
> 现状：只读预览已接线（`#201`），写入口在 daemon 侧固定返回 `Unsupported`（`#201` 断言）。
> 本文只做授权模型与分期，不改变当前行为。

## 1. 已有底座

| 能力 | 位置 | 状态 |
| :--- | :--- | :--- |
| Rewind 应用（先 Safety、逐路径原子替换、部分失败记录） | `soxu-git/src/checkpoint/apply.rs`（`#189`） | 已实现、有夹具 |
| 结构化提交（预检 → 私有树 → CAS 发布 + index 同步） | `soxu-git/src/commit.rs`（`#191`/`#194`/`#197`） | 已实现、有夹具 |
| 计划摘要与票据校验 | `preview_rewind` / `verify_rewind_approval`、`preview_commit` / `verify_commit_plan` | 已实现 |
| 单写者锁 | `safety-<digest>.lock`、`index.lock` | 已实现 |
| hooks/签名 | `HooksUnsupported` / `SigningUnsupported`（fail-closed） | 有意未实现 |

缺口只在「谁能触发、如何审计、失败后谁来裁决」，不在底层写入原语。

## 2. 决策点与建议

### D1 能力开关（必须）

- **建议**：守护进程级环境变量 `SOXU_GIT_WRITE=on` 才启用写入口，缺省关闭；开启后 `Execute*` 仍逐次校验票据。
- 理由：`ClientHello` 目前没有能力字段，无法做连接级门控；沿用 M6 的守护进程级门控先例，避免为了写入口单独改协议。
- 关闭时行为：`Execute*` 返回 `Unsupported`（与今天一致），日志不记录敏感内容。

### D2 票据持久化与一次性消费（必须）

- 票据绑定：`plan_digest`、`operation_id`、`idempotency_key`、`expires_at`（≤15 分钟）、动作集合。
- 消费记录：在数据目录 `git/write/` 下持久化 `Prepared → Started → Finished/Failed/Unknown`，重放同 `idempotency_key` 返回 `AlreadyAttempted`。
- 崩溃恢复：重启只做只读诊断，不自动重放；`Unknown` 结论必须阻止同仓新写入，直到人工裁决。

### D3 高风险二次确认（必须）

- 触发条件：删除路径、模式变更、`prune`/`repair`、恢复 index。
- 形式：请求显式携带 `risk_acknowledged: true`，并在票据摘要中参与绑定；缺失即拒绝且零写入。

### D4 hooks 与签名（必须，先 fail-closed）

- 现状正确：检测到任一适用 hook 或 `commit.gpgSign=true` 即拒绝。
- 后续适配器的最低要求：在私有 index 环境下按顺序执行 `pre-commit → prepare-commit-msg → commit-msg`；hook 修改计划内容即作废原授权；签名器不可用不得降级为无签名。
- 明确不允许：空 `core.hooksPath`、`--no-verify`、改全局签名配置。

### D5 审计与隐私（必须）

- 追加式操作日志：阶段、时间、`plan_digest`、结果分类、逐路径结果计数；不写文件内容、不写凭据。
- 日志与票据目录必须在应用数据目录内，随 `SOXU_DATA_DIR` 走。

## 3. 分期与验收

### W1：Rewind 写入口（`ExecuteRewind`）

- 接线 `apply_rewind`，强制自动 Safety；`After=<P>` 语义与预览一致。
- 验收：成功恢复三类路径、HEAD/index 不变；CAS 类冲突零写入；竞态注入留下 `PartialNeedsRecovery` + Intent；并发第二个请求 `Busy`。
- 回滚：关闭 `SOXU_GIT_WRITE` 即回到只读。

### W2：结构化提交写入口（`ExecuteStructuredCommit`）

- 接线 `build_commit_tree` + `publish_commit`；hooks/签名仍 fail-closed。
- 验收：分支 CAS 成功且父/树正确；未选中暂存保留；CAS 冲突零写入；index 安装失败返回部分结果且不回滚 ref。

### W3：hooks/签名适配器

- 先做只读探测与「拒绝原因可操作化」，再接执行。
- 验收：hook 拒绝时零发布；hook 改动内容使授权失效；签名缺失不降级。

### W4：`prune` / `repair`

- 仅在 W1–W3 稳定后评估；必须逐候选绑定管理目录身份、未推送 ref/reflog/备份证据，单候选 ≠ 可安全删除。
- 这是唯一会删除工作树的入口，默认永久关闭，需独立审批与显式 confirm 短语。

## 4. 建议的最终答复格式

需要用户裁决的只有三条：

1. 是否允许开启 `SOXU_GIT_WRITE`（W1/W2）；
2. hooks/签名适配器是否进入 W3，还是长期保持 fail-closed；
3. `prune`/`repair` 是否立项（默认不立项）。

其余实现细节已在 `soxu-git` 层由夹具覆盖，不需要额外产品决策。

## 5. 非目标

- 不改变协议字段；`Execute*` 语义沿用既有契约。
- 不做 provider 对话历史回退，不做 hunk 级选择。
- 不引入新依赖。
