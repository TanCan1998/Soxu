# 追平响应显式裁剪边界设计（#277）

## 背景

`#210` 的 8 MiB 留存实测暴露出一个语义缺口：`after_seq=0` 与 `after_seq=2` 都返回首条
`seq=4362`，`latest_seq=8831`，而 `RpcResultData::Events` 只有 `events` 与 `latest_seq`。
客户端无法区分「正常连续续读」与「游标早于裁剪边界后被钳制」，第三方客户端与断线重连
只能靠猜测决定是否需要重取全量快照。

现状实现（`crates/soxu-daemon/src/store.rs::query_events_after`）在 `after_seq < pruned_through`
时把游标钳制到 `pruned_through` 续读。钳制本身是正确的：握手固定顺序为「先读全量快照、
后取头部 `H`」，`seq <= H` 的写入要么已在快照里、要么会被 `[after, H]` 的追平重放覆盖，
所以从 `P` 续读不会丢状态；改成报错反而会让客户端拿着同一个旧游标反复重连，形成不可收敛
的补读循环。本设计**保留钳制语义**，只把「是否发生了钳制」和「最早可用 seq」显式下发。

## 字段契约

`RpcResultData::Events` 新增三个字段，全部带 `#[serde(default)]`：

| 字段 | 类型 | 语义 |
| --- | --- | --- |
| `earliest_seq` | `u64` | 当前可返回的最早 `seq`。空日志为 `latest_seq + 1`；有留存行时等于当前最早保留 `seq`；旧守护进程不下发时为 `0`（哨兵值「未知」，合法值恒 `>= 1`）。 |
| `clamped_from` | `Option<u64>` | 仅当请求游标被真实钳制时返回**原请求值**；未钳制为 `null`。 |
| `truncated` | `bool` | 便捷布尔，**严格等于** `clamped_from.is_some()`，由同一处派生，避免双源漂移。 |

字段命名沿用本枚举既有风格：`RpcResultData` 只对变体名做 `rename_all = "snake_case"`，
变体字段本身即蛇形（`latest_seq`），故新增字段保持 `snake_case`，线缆形态为
`{"kind":"events","data":{"events":[...],"latest_seq":N,"earliest_seq":N,"clamped_from":null|N,"truncated":bool}}`。

## 边界定义（定死，不依赖未定义行为）

设 `P = pruned_through`（已裁剪到的前缀末序号，只增不减，永不越过 `H`），
`H = latest_seq`（持久化日志头）。

1. `earliest_seq = max(oldest_seq, P + 1)`；无留存行时取 `H + 1`。
   实现上等价 `MIN(seq)`（`None` 时用 `H + 1`）再与 `P + 1` 取大，从而覆盖
   「`P` 已发布但删行中途崩溃、残留 `seq <= P` 的行」这一中间态。
2. **空日志**（`H = 0`，无行）：`earliest_seq = 1`，任何 `after_seq >= 0` 都不钳制，
   `clamped_from = null`，`truncated = false`，返回空事件页。
3. **钳制条件**：唯一条件是 `after_seq < P`（等价于非空库的 `after_seq < earliest_seq - 1`）。
   命中时 `clamped_from = Some(after_seq)`，`truncated = true`，从 `P` 之后续读。
4. **边界不误报**：`after_seq == P`（即 `earliest_seq - 1`）与 `after_seq == earliest_seq`
   都**不钳制**，`clamped_from = null`、`truncated = false`。前者请求的下一行正好是最早保留行，
   完全连续；后者是正常续读。
5. **全裁剪 / 仅剩被裁剪历史**：所有留存行都被裁掉时 `oldest_seq = None`，
   `earliest_seq = H + 1`（此时 `H = P`），`after_seq <= H - 1` 视为真实断档并钳制到 `P`，
   `after_seq >= H` 返回空页且不钳制。
6. **游标超前**（`after_seq > H`）：不钳制、返回空页；`earliest_seq` 仍按规则给出。

五类用例与上述编号的对应关系：空日志（2）、`after_seq = 0` 且已有裁剪（3）、
`after_seq ∈ [1, earliest_seq - 2]`（3）、`after_seq ∈ {earliest_seq - 1, earliest_seq}`（4）、
正常连续游标（4/6）。

## 与「快照先行」顺序的关系

本改动只增加响应中的**事实字段**，不改变握手顺序、不改变钳制行为、不改变分页收敛路径：

- 命中钳制时，客户端拿到的正是「被快照覆盖的陈旧区间」之后的现存行，追平仍能逐页推进到 `H`；
- 新客户端只在 `clamped_from != null` 时提示「需重取快照」，而不是把它当错误处理；
- 未命中钳制时行为与旧版逐字节一致，既有客户端零感知。

## 实现落点

- `crates/soxu-daemon/src/store.rs`：新增 `EventsPage { events, earliest_seq, clamped_from }`
  与 `impl EventsPage::truncated()`；新增 `query_events_page`（一次加锁同时给出事件与边界事实），
  原 `query_events_after` 保留签名并复用手写取页逻辑，追平分页路径的查询次数不变。
- `crates/soxu-daemon/src/state.rs`：新增 `catch_up_events` 作为**唯一**协议构造点，
    由 `RpcCommand::CatchUpEvents` 分支与 HTTP `/api/events` 处理器共同调用。
- `crates/soxu-daemon/src/server.rs`：`events_handler` 改为转调 `state.catch_up_events`（仅机械替换）。
- `crates/soxu-protocol/tests/m6_transport.rs`：补齐新字段的编译修复与线缆断言。

## 向后兼容矩阵

| 客户端 / 守护进程 | 线缆 | 行为 |
| --- | --- | --- |
| 旧客户端 / 新守护进程 | 多出三个字段 | 旧客户端忽略未知字段，行为不变 |
| 新客户端 / 旧守护进程 | 缺三个字段 | `serde(default)` 补齐：`earliest_seq=0`（未知）、`clamped_from=null`、`truncated=false`，客户端按「无边界信息」降级 |
| 新客户端 / 新守护进程 | 全字段 | 可区分真实断档与连续续读 |

`earliest_seq` 的 `0` 哨兵之所以安全：任何真实取值都 `>= 1`（空日志取 `H + 1 >= 1`），
因此 `0` 在语义上不可能与真实值冲突。既有 `StateSnapshot::snapshot_seq` 采用同一套
「可选字段 + `serde(default)`」降级模式。

## 未覆盖与已知限制

- 不改动 `apps/mobile-web` 前端：它当前用 `snapshot_seq` 基线 + 分页追平，忽略新字段即可工作；
  接入「提示重取快照」属后续 UI 任务。
- `earliest_seq` 是**瞬时**事实：留存维护窗口可能在两页之间推进 `P`，此时第二页的
  `earliest_seq` 可能大于第一页；这是留存语义本身的边界，不由本字段承诺跨页恒定。
- 钳制判定只看 `after_seq < P`，不做空洞探测：日志不产生中间空洞（前缀删除），
  因此不需要额外的 `seq` 连续性检查。
