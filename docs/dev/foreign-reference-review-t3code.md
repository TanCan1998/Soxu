# 外来参考盘点：t3code 可借鉴优势与采纳裁决（#238）

> 日期：2026-11-29
> 证据基线：Soxu `main` = `06a34a92dc289076726678c92f8c314a79b39560`（本次全部 Soxu 行号以此提交的工作树为准，工作树内未做任何代码改动）。
> t3code 形态：`.refs/t3code` 是**源码快照**，无 `.git`、无 `aoci.txt`/`.aoci`，无法核对提交身份与分支；本文所有 t3code 证据均为该快照的 `file:line` 源码事实，**不声称任何 AOCI 校验通过**。
> 索引形态：`.refs/t3code/.codegraph/codegraph.db` 约 2.2 GB，仅做窄查询；`.refs/paseo`、`.refs/padu` 复用各自既有 `aoci.txt`/`.aoci` 与 `.codegraph`，未重建、未复制、未同步。
> 环境：`mise` 按项目 `mise.toml` 注入（Rust 1.99.1 / Node 26.13.1 / pnpm 12.21.0）。本轮为只读调研，未编译 Rust、未执行 `pnpm install`、未运行门禁。
> 范围：逐维度列出**尚未被既有文档覆盖**的增量结论。已由 [`process-tree-convergence-plan.md`](process-tree-convergence-plan.md) 与 [`resource-lifecycle-and-retention.md`](resource-lifecycle-and-retention.md) 处置过的同一议题，本文只做交叉引用，不重复论证、不推翻其结论。

## 1. 裁决总表（先行）

裁决口径：**采纳** = 本轮新增、值得独立拆 Issue；**部分采纳** = 只取其中可在本仓落地的一半，另一半与既有约束冲突；**不采纳** = 记录理由后放弃。

| 编号 | 能力 | t3code 做法（摘要） | Soxu 现状 | 裁决 | 优先级 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| A1 | 双游标（按事件族分离序号） | `applicationSequence`（全局 shell）与 `agentSequence`（每线程）分开推进、分别取头部 | `event_log.seq` 一条全序承载全部事件；无按线程游标 | 部分采纳（只补线程维度头部，不换主键） | P1 |
| A2 | 订阅先于读持久日志 | 先订阅再读库，客户端按序号去重重叠段 | 已具备：握手先 `subscribe_events()` 再取快照与头部 | 不采纳（已具备） | — |
| A3 | 空洞/裁剪/超预算 → 同一连接内换发快照 | `snapshotThenLive()` 就地替换回放，不中断订阅 | 空洞即中止并依赖重连；握手不查裁剪边界 | **采纳** | **P0** |
| A4 | 恢复判定谓词单一来源 | WS resume 与 HTTP `resumeFrom` 共用 `canResumeShellFrom` | 判定分散在服务端与客户端两处，无共享谓词 | 采纳 | P1 |
| B1 | 出站信用窗口（ACK 回流） | 8 片 / 64 KiB 窗口，按流类型选字节窗或计数窗 | 无任何回压窗口，写成功即发下一条 | **采纳** | **P1** |
| B2 | 输出合批与溢出重同步 | 2 ms 合批窗口；队列超 8 MiB 时重订阅快照而非丢帧 | 每个 PTY `read` 立即 `emit` 一片，无合批、无溢出策略 | 采纳 | P1 |
| B3 | 应用层大消息分块（paseo 参考） | paseo 用 `0x31` 分块帧 + 逐片排空 | 无分块；PTY 已按 16 KiB 业务分片 | 不采纳（当前阶段） | — |
| B4 | 连接级能力协商 | 协议版本精确匹配 + 客户端 capability CSV，未知令牌忽略 | `ClientHello` 无能力字段；能力位由守护进程环境变量决定 | 采纳 | P1 |
| B5 | 服务端主动心跳 | 每 20 s 写心跳帧，对抗 60 s 代理空闲断连 | 只被动回 `Pong`，不主动 `Ping` | **采纳** | **P0** |
| C1 | Linux cgroup v2 自带租约（E3 证据） | 子组租约 + execve 归属校验 + `cgroup.kill` + `populated` 轮询 | 无 cgroup；证据链止于 E0，E3 明确未产出 | 采纳 | P2 |
| C2 | systemd user scope 资源上限 | `CPUWeight/IOWeight/TasksMax/MemoryHigh/MemoryMax/OOMPolicy` | 无资源上限、无 OOM 归因 | 部分采纳（只取与平台无关的部分） | P2 |
| C3 | OOM 偏好 | `oom_score_adj=800`，代理先于服务端被杀 | 无 `oom_score_adj` | 采纳 | P1 |
| C4 | 重启后清扫上一实例遗留代理 | 按 `populated` 与所有权守卫停止遗留 slice | 无遗留进程清扫（无长驻代理进程，风险低） | 采纳（低优先，随 C1 落地） | P2 |
| C5 | Windows 终止语义边界 + spawn 阻塞隔离 | `taskkill /T /F` 失败仍杀直接子进程；`CreateProcess` 移入 worker 线程 | 降级语义一致；但树终止只对 1/7 驱动启用；spawn 在异步任务线程上同步调用 | 部分采纳 | **P0** |
| D1 | 快照为有界窗口 + 历史游标回填 | 快照带 `hasMoreHistory`/`historyCursor`，历史按游标分页 | 快照不含回合正文，回合只来自可裁剪事件日志；`messages` 表无客户端读路径 | 采纳 | P1 |
| D2 | 陈旧分页响应按游标丢弃 | `state.historyCursor !== cursor` 直接返回原状态 | 无回填路径，故无此竞态；须与 D1 同批落地 | 采纳（与 D1 绑定） | P1 |
| D3 | 事件应用按序号幂等 | `item.sequence <= state.sequence` 原样返回并保持引用稳定 | 已具备：游标只前进，`seq <= lastAppliedSeq` 直接返回 | 不采纳（已具备） | — |
| D4 | 会话级 UI 状态注册表释放 | overlay 模块自注册，路由切换统一回放释放 | 切会话处手写枚举 3 个状态切片 | 采纳 | P2 |
| E1 | 审批能力矩阵 | 7 个布尔区分命令/读文件/改文件/applyPatch/原生请求 ID/仅存活期回调/子代理发起 | 只有权限档位文案 + `supports_thinking`/`supports_live_steer` | 采纳 | P1 |
| E2 | 可扩展决策与选项 | `accept/acceptForSession/acceptAlways/decline/cancel` + 选项带 `warning` | 固定 3 值枚举，无「永久放行」与「取消」 | 部分采纳 | P1 |
| E3 | 「全权仍询问」的原因字段 | `fullAccessOverride: ask_rule \| provider_check` | 有 `high_risk` 与 `allow_session_permitted` 红线，但无「为何全权模式仍询问」 | 采纳 | P2 |
| E4 | 审批审计字段 | 决策 + 选项 + 推送钩子明细 | 已有 `resolution`/`resolved_by`/`guidance_note`/`resolved_at`，比参考更全 | 不采纳（本仓更严） | — |

合计：**采纳 14 条、部分采纳 4 条、不采纳 4 条**（其中 2 条属「已具备」）。

---

## 2. 维度 A · 控制平面与事件流

### A1 双游标：按事件族分离序号

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/orchestration-v2/EventStore.ts:71`（`latestApplicationSequence` 全局）、`:79-85`（`latestSequence({ threadId })` 每线程）；`.refs/t3code/apps/server/src/ws.ts:1059` 按线程取 `latestAgentSequence`；`.refs/t3code/apps/server/src/orchestration-v2/ShellStream.ts:65-70` shell 侧另用 `latestApplicationSequence` 与 `prunedThroughSequence` |
| Soxu 证据 | `crates/soxu-daemon/src/store.rs:305-310` `event_log(seq INTEGER PRIMARY KEY AUTOINCREMENT)` 一条全序；`crates/soxu-daemon/src/state.rs:774-778` `snapshot_with_head` 只产出单一 `head_seq`；`crates/soxu-protocol/src/rpc.rs:67-82` `ServerHello` 只有 `snapshot_seq`/`latest_seq` |
| 差异后果 | 单会话长历史会把全局序号推高，任一慢客户端都要从全序上追平，无法只关心自己订阅的会话（源码事实）；按线程裁剪边界无法表达（推断：当前留存按全局前缀裁剪，因此无法逐会话保留） |
| 采纳点 | 保留 `seq` 主键不变，仅新增「每线程最后序号」投影（`messages`/`event_log` 增加 `session_id` 维度索引 + `latest_seq_by_session` 查询），并在 `ServerHello` 追加**可选**字段；老客户端忽略即可 |
| 预估 Owned Paths | `crates/soxu-daemon/src/store.rs`、`crates/soxu-daemon/src/state.rs`、`crates/soxu-protocol/src/rpc.rs`、`crates/soxu-daemon/src/server.rs` |
| 风险与回滚 | 风险：迁移期双写不一致、索引膨胀。回滚：新字段全部 `#[serde(default)]`，服务端返回 `None` 时客户端回落到全局序号，行为与当前一致 |

### A2 订阅先于读持久日志（已具备，不采纳）

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/ws.ts:1057` 注释「Subscribe before reading persisted events to retain concurrent publishes; clients dedupe overlap by sequence」 |
| Soxu 证据 | `crates/soxu-daemon/src/server.rs:362` `let mut rx = state.subscribe_events();` 位于 `snapshot_with_head()` 之前；`apps/mobile-web/src/lib/daemon-client.ts:311-313` 只在 `env.seq > lastAppliedSeq` 时推进 |
| 裁决 | **不采纳**。语义已一致，无需改动；本文记录以避免后续重复提案 |

### A3 空洞 / 裁剪 / 超预算 → 同一连接内换发快照

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/ws.ts:1080-1085`（`afterSequence > highWater` 或 `afterSequence < prunedThrough` 直接 `snapshotThenLive()`）；`:1105-1115`（事件数或原始载荷字节超预算亦换快照）；`:1014-1053`（`snapshotThenLive` 先发快照项，再从 `snapshotSequence` 接实时流）；`.refs/t3code/apps/server/src/orchestration-v2/ThreadStream.ts:18-23,100-116`（128 事件 / 1 MiB 双预算） |
| Soxu 证据 | `crates/soxu-daemon/src/server.rs:258-266` 文档注释明示「与本仓差异：页读取失败或出现空洞时发出可诊断错误并中止，而不是像参考实现那样由上层重取快照」；`:300-311` 空洞即 `page_gap` 中止；`:399` 游标超前时 `replay_from = 0` 从头重放而非重取快照；`:394-412` 握手路径全流程**不读取** `pruned_through`；`apps/mobile-web/src/lib/catch-up.ts:71-73` 客户端空页同样抛错；`apps/mobile-web/src/lib/daemon-client.ts:301-306` 收到 `catch_up_failed` 只切离线，靠重连恢复 |
| 差异后果 | 事件被留存裁剪后，`after_seq` 落在 `[0, pruned_through)` 区间：服务端从 `after_seq` 逐页取，首屏就取不到数据 → 必然 `page_gap` → 连接中止 → 客户端重连 → 重连后 `after_seq` 仍是旧值（`persistCursor` 只在应用事件后推进）→ 再次中止。若客户端游标恒小于裁剪边界，会形成**重连死循环**（推断，未实测；触发前提是离线时间长于留存窗口） |
| 采纳点 | ① 握手与 `CatchUpEvents` 共享一个 `can_resume(after, head, pruned_through, budget)` 判定；② 判定不可续时，**先发快照**再把 `last_sent_seq` 设为快照头，绝不中止；③ `after_seq > head_seq` 走同一路径（不再从 0 重放）；④ 补一个独立的错误码之外的「已替换为快照」可诊断事件，供客户端区分「断网」与「无缺口但需重建」 |
| 预估 Owned Paths | `crates/soxu-daemon/src/server.rs`、`crates/soxu-daemon/src/state.rs`、`crates/soxu-protocol/src/rpc.rs`、`apps/mobile-web/src/lib/daemon-client.ts`、`apps/mobile-web/src/lib/catch-up.ts` |
| 风险与回滚 | 风险：快照体积大于分页回放，弱网下更慢；须同时给出「快照上限 + 超限分页」的二段策略。回滚：以服务端开关（默认关）控制新路径，关闭后回到当前中止语义 |

### A4 恢复判定谓词单一来源

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/orchestration-v2/ShellStream.ts:49-79`（`canResumeShellFrom`：`after == head` 即便已越界裁剪也算可续；`replayGap` 超 `SHELL_RESUME_MAX_GAP=1000` 不可续；`after < prunedThroughSequence` 不可续；原始载荷超 `8 MiB` 不可续）；`:81-100`（`loadShellUnlessResumable` 让 socket resume 与 HTTP `resumeFrom` 走同一判定） |
| Soxu 证据 | 判定只有一处（`crates/soxu-daemon/src/server.rs:394-412`），但语义是「一律从 `after_seq` 或 0 重放」，没有预算与边界的概念；客户端另有独立判定 `apps/mobile-web/src/lib/catch-up.ts:49-58`（`maxPages=64`）。两处各自定义「追平是否可能」 |
| 采纳点 | 抽出纯函数并单测覆盖 5 个边界（`after == head`、`after == head+1`、`after == pruned_through-1`、`after == pruned_through`、载荷超预算）；`after == head` 必须优先判为可续，避免「已被裁剪但客户端正好在头部」时误触发快照 |
| 预估 Owned Paths | `crates/soxu-daemon/src/server.rs`、`crates/soxu-daemon/src/state.rs` |
| 风险与回滚 | 纯函数改造，无协议变更；风险仅为阈值取值，可用常量集中定义便于回滚调整 |

**交叉引用**：`prunedThroughSequence` 与「先发布边界再删行」已由 [`resource-lifecycle-and-retention.md`](resource-lifecycle-and-retention.md) §4 记录并处置，本文不重复论证，只补齐「判定不可续之后应当做什么」（A3）。

---

## 3. 维度 B · 传输与分块

### B1 出站信用窗口（ACK 回流）

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/terminal/OutputProtocol.ts:16-19`（`MAX_PENDING_CHUNKS=8`、`MAX_PENDING_BYTES=64*1024`、`EVENT_OVERHEAD=128`）；`:25-37`（终端流按**字节**开窗，快照流按**计数**开窗，理由「给多 MB 线程快照算字节会序列化两次」）；`:112-136`（未满窗时每片回一个 `Ack`，满窗即停发） |
| Soxu 证据 | `crates/soxu-daemon/src/pty/mod.rs:3-5` 有界分片 + 单调序号；`crates/soxu-protocol/src/pty.rs:15` `PTY_OUTPUT_CHUNK_MAX_BYTES = 16 KiB`；`crates/soxu-daemon/src/pty/session.rs:374-382` 每个 `read` 产生分片后立即 `sink.emit`，无任何在途额度概念；`crates/soxu-protocol/src/rpc.rs:269-271` 只有 `Ack` 应答变体，无出站信用语义 |
| 差异后果 | 慢终端读者（移动网络）不会让服务端减速，只会在广播环处 `Lagged` 后整段重取（`crates/soxu-daemon/src/server.rs:466-500`）。分片本身有界，但在途分片数量无界（源码事实） |
| 采纳点 | 为 `controlled_pty` 事件族加窗口：在途片数 + 在途字节双上限，客户端回 `Ack` 才放行下一片；窗口未开启（旧客户端）时保持当前逐片直发，保证协议向前兼容 |
| 预估 Owned Paths | `crates/soxu-daemon/src/server.rs`、`crates/soxu-protocol/src/pty.rs`、`crates/soxu-protocol/src/rpc.rs`、`apps/mobile-web/src/lib/daemon-client.ts` |
| 风险与回滚 | 风险：`Ack` 丢失导致会话停滞，必须配超时释放（超时后按 `Lagged` 路径重取）；回滚：窗口默认关闭，由能力协商开启 |

### B2 输出合批与溢出重同步

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/terminal/OutputProtocol.ts:143-147`（`MAX_QUEUED_OUTPUT=8 MiB`，`OUTPUT_WINDOW_NANOS=2 ms`，注释「一个回调一行的 PTY（ConPTY）不该一行一帧」）；`:195-206`（队列溢出时 `release()` 并置 `overflowed`）；`:238-242`（`overflowed` 时改走 `resync` 重新订阅，而非丢弃） |
| Soxu 证据 | `crates/soxu-daemon/src/pty/session.rs:374-382` 无合批、无溢出分支；`crates/soxu-daemon/src/pty/mod.rs:549` 只有泵线程统计（queued/reaped/timed_out/dropped），统计口径是**回收线程句柄**，不是出站字节 |
| 采纳点 | 2–4 ms 合批窗口（可配置，缺省 2 ms）；非 `output` 类型事件（退出/尺寸/关闭）立即冲刷窗口，避免生命周期事件被延迟；溢出时用「重新订阅 + 快照」替代静默丢弃 |
| 预估 Owned Paths | `crates/soxu-daemon/src/pty/session.rs`、`crates/soxu-daemon/src/pty/mod.rs`、`crates/soxu-protocol/src/pty.rs` |
| 风险与回滚 | 风险：合批会引入固定时延，可能被误认为卡顿；须把窗口做成可关闭项并在诊断面板暴露实测值。回滚：窗口置 0 即等价当前行为 |

### B3 应用层大消息分块（不采纳，当前阶段）

| 项 | 内容 |
| :--- | :--- |
| 参考证据 | `.refs/paseo/packages/protocol/src/chunked-transport.ts:8-24`（`OPCODE=0x31`、4 字节头、连接级有序分帧）；`:32-40`（仅当启用、底层支持排空、且超过帧预算才分块）；`:86-104`（逐片 `waitForDrain=true`，同一消息的分片不得与其他帧交错）；`:108-122`（逻辑消息上限 `MAX_WEBSOCKET_MESSAGE_BYTES`，排队字节超限即失败关连接）；`:186-218`（入站重组，`start/end` 标志与 kind 一致性校验，畸形帧关闭连接） |
| Soxu 现状 | `crates/soxu-daemon/src/server.rs:176,202` 使用 `WebSocketUpgrade`，全仓无 `WebSocketConfig`/`max_message_size` 设置（`rg` 空结果），即沿用 axum 缺省；PTY 正文已在业务层 16 KiB 分片（`crates/soxu-protocol/src/pty.rs:15`） |
| 不采纳理由 | ① 当前无「单条消息必须超过帧预算」的载体：回合正文经 `TurnMessageUpserted` 增量下发，PTY 已分片，快照是列表而非大文本；② 引入分块要改线缆（新增帧类型 + 与 JSON envelope 的边界），成本高于当前收益；③ 与 `unsafe_code = "forbid"` 无关，纯属产品时序不匹配，不是安全冲突；④ 待出现「大 diff / 附件内联」时重评，届时优先复用 paseo 的 `0x31` 帧设计而不是自创 |
| 保留备选前提 | 若将来必须一次性下发 >16 MiB 单条载荷，则直接采用 paseo 的「启用 + 支持排空 + 超预算」三条件分块，并保留「未启用仍能接收入站分片」的兼容性 |

### B4 连接级能力协商

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/packages/client-runtime/src/connection/compatibility.ts:11-30`（协议版本不等即阻塞，并区分「客户端太旧」与「服务端太旧」两种可执行提示）；`:48-54`（`clientCapabilities` 以 CSV 放查询串，未知令牌被忽略）；`.refs/t3code/apps/server/src/ws.ts:930-940`（`acceptBoundedSnapshot`/`acceptDeferredWork`/`acceptCompactTurnItems`/`acceptDedupedBodies`/`acceptCompactIds` 逐项降级开关）；`:831-833`（`shouldUseBoundedThreadSnapshot`） |
| Soxu 证据 | `crates/soxu-protocol/src/rpc.rs:57-66` `ClientHello` 只有 `client_kind`/`client_version`/`protocol_version`/`after_seq`/`device_id`，**无能力字段**；`crates/soxu-protocol/src/capabilities.rs:80-120` `DaemonFeature` 四令牌由 `FeatureGate` 从守护进程环境变量解析（`crates/soxu-daemon/src/state.rs:211-226`）；`crates/soxu-daemon/src/server.rs:339-352` 版本不等即拒绝 |
| 差异后果 | 新客户端无法向旧服务端表达「我能处理压缩载荷」，只能等守护进程整体升级；`DaemonFeature` 表达的是**部署开关**，不是**连接能力**（源码事实） |
| 采纳点 | `ClientHello` 增可选 `capabilities: Vec<String>`，未知令牌原样保留（与 `DaemonFeatureSet` 同策略）；服务端按连接降级而非全局降级；把 `snapshotSeq` 已实现的兼容路径作为模板 |
| 预估 Owned Paths | `crates/soxu-protocol/src/rpc.rs`、`crates/soxu-protocol/src/capabilities.rs`、`crates/soxu-daemon/src/server.rs` |
| 风险与回滚 | 新增可选字段，`serde(default)` 后旧客户端不受影响；回滚只需服务端忽略该字段 |

### B5 服务端主动心跳

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/socketHeartbeat.ts:6-9`（注释：反向代理 60 s 无上行字节即断连，挂起的客户端不会自己发 ping）；`:20-24`（每 20 s 写一次心跳帧，`Effect.forever`） |
| Soxu 证据 | `crates/soxu-daemon/src/server.rs:446-450` 只在收到 `Ping` 时回 `Pong`；无任何定时写出（`rg -i 'ping\|heartbeat'` 仅此一处命中） |
| 差异后果 | 移动端切后台或经反向代理长连时，服务端长时间无上行字节，连接可能被中间设备单方切断；Soxu 侧无主动探测，只能等客户端自行发现（推断，未做长连实测） |
| 采纳点 | 每 20 s 写一个既有 `DaemonEvent` 心跳载荷（或复用协议已有的 `Pong` 文本帧），不新增事件枚举；与 `CatchUpCompleted` 等业务事件共用同一写出路径，写失败即视为断开 |
| 预估 Owned Paths | `crates/soxu-daemon/src/server.rs`、`crates/soxu-protocol/src/events.rs`（仅当需要新载荷） |
| 风险与回滚 | 风险：心跳会推进或干扰 `seq` 语义 —— 若走 `EventEnvelope` 必须**不占用 `seq`** 或使用独立帧类型，否则会把服务端噪声写进日志。回滚：定时器可关闭 |

---

## 4. 维度 C · Provider 进程生命周期

> 本节与 [`process-tree-convergence-plan.md`](process-tree-convergence-plan.md) 同一议题。该计划已完成三项目对照并给出 P1/P2/P3 分期，本文**不复述其对照表**，只补三处未被其记录的 t3code 实现细节（C1 的包装脚本归属校验、C3、C4）。

### C1 Linux cgroup v2 自带租约（E3 证据）

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/packages/provider-acp/src/server/AcpSessionRuntime.ts:222-231`（`AcpLinuxCgroupLease` 接口：`contains`/`exists`/`populated`/`kill`/`remove`）；`:277-303`（`wrapCommandForLinuxCgroup`：`/bin/sh -c` 里先写 `$$` 到 `cgroup.procs`，再回读 `/proc/self/cgroup` 断言落在预期相对路径，不符即 `exit 126`，最后 `exec "$@"`）；`:366-390`（`sweepStaleLinuxCgroupSiblings`：仅回收「属主 pid 已死 + `populated 0`」的兄弟目录）；`:392-444`（创建前校验挂载根/相对路径安全、`cgroup.type == domain`、三个控制文件可读写）；`:495-556`（终止循环：`cgroup.kill` → 轮询 `populated` → `rmdir`，200 次 × 10 ms，容忍 `EBUSY/ENOTEMPTY/ENOENT`）；`:556-570`（`signalLinuxCgroupRootTerm`：先用 `/proc/<pid>/stat` 的 `starttime` 与 cgroup 成员关系双重校验，再发 `SIGTERM`，防 PID 复用） |
| Soxu 证据 | `crates/soxu-core/src/process_tree.rs:83-99` `TerminationEvidence` 定义 E0–E3，注释明确「E3：内核容器不再持有成员（Job / cgroup）。P1 未产出」；`crates/soxu-core/src/process_tree.rs:215-221` `is_success()` 只反映 E0；全仓 `rg -i 'cgroup'` 在 Rust 源码仅命中该注释，无实现 |
| 采纳点 | ① 采纳「`execve` 前写入 + 回读断言」的归属校验，这是防止租约指向错误进程组的关键一步，成本是几行 sh；② 采纳「`cgroup.kill` → 轮询 `populated` → 删除」作为 E3 证据产出；③ **不采纳** t3code 的 `process.execve` 依赖（Rust 侧等价物是 `Command::pre_exec`，属 `unsafe`，与 `unsafe_code = "forbid"` 冲突）—— 改为「父进程写 `cgroup.procs` 后由子进程自身 `exec`」，即在 `Command::new("/bin/sh")` 包装脚本内完成，全程无 `unsafe` |
| 预估 Owned Paths | `crates/soxu-core/src/process_tree.rs`、`crates/soxu-drivers/src/process.rs`、`crates/soxu-daemon/src/pty/backend.rs`、`docs/dev/process-tree-convergence-plan.md`（§更新证据等级） |
| 风险与回滚 | 风险：普通用户默认无 cgroup 委派，多数桌面发行版拿不到可写子组；必须「拿不到就降级到现有 taskkill 路径」并记录 `degraded_reason`，不得因缺 cgroup 而拒绝启动。回滚：能力探测失败即整体跳过，运行时开关可关 |

### C2 systemd user scope 资源上限（部分采纳）

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/process/agentScope.ts:23-30`（`app-t3code-agents.slice`、父 slice `CPUWeight=10/IOWeight=10/TasksMax=25%`）；`:43-52`（`MemoryHigh` 留 6 GiB、`MemoryMax` 留 4 GiB，无 swap 时 high 置 `infinity`）；`:96-103`（`TimeoutStopSec=10s`、`Delegate=yes`）；`:198-215`（探测 `OOMPolicy=stop` 支持，不支持则退化为普通 scope）；`.refs/t3code/apps/server/src/process/agentScope.ts:390-425`（终止优先写 `cgroup.kill`，systemd `kill` 仅作兜底） |
| Soxu 证据 | 无任何资源上限；`crates/soxu-daemon/src/pty/mod.rs:53` 只有会话**数量**上限 `PTY_MAX_SESSIONS=8`；`crates/soxu-daemon/src/scripts/runner.rs` 只有并发数与输出预算 |
| 部分采纳理由 | 取「按会话数量 + 内存上限双限」的思路，但**不采纳** `systemd-run --user --scope` 作为实现载体：Soxu 目标含 Windows，且容器内常无 systemd 用户管理器。等价物是「Linux 上写 cgroup v2 的 `memory.max`/`pids.max`」（随 C1 顺带），Windows 走 Job Object（已由 process-tree 计划 M2 覆盖） |
| 预估 Owned Paths | 随 C1；不新增依赖 |
| 风险与回滚 | 与 C1 同源，同一能力探测与降级开关 |

### C3 OOM 偏好

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/packages/shared/src/AgentScope.ts:61-63`（`AGENT_OOM_SCORE_ADJ = 800`，`RAISE_OOM_SCORE_LINE` 把该值写入 `/proc/self/oom_score_adj`）；`:65-74`（该行同时进入普通启动脚本与 systemd scoped 启动脚本，保证两条路径都生效） |
| Soxu 证据 | 全仓无 `oom_score_adj`（`rg -i 'oom_score'` 空结果） |
| 采纳点 | 在原生 CLI 与 PTY 子进程的包装脚本里加一行 `oom_score_adj` 抬升，使守护进程与其 shell 在内存压力下优先存活。这是**成本最低、收益最直接**的一条：无需 cgroup 委派，普通用户可写自己的 `/proc/self/oom_score_adj` |
| 预估 Owned Paths | `crates/soxu-drivers/src/process.rs`、`crates/soxu-daemon/src/pty/backend.rs` |
| 风险与回滚 | 风险：Windows 无此机制（跳过即可）；过高的分值会让用户其他进程先死。取值应低于 t3code 的 800，并以「守护进程明显更低、子进程明显更高」为原则，用常量集中定义 |

### C4 重启后清扫上一实例遗留代理

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/process/agentScope.ts:133-162`（`stopLeftoverAgents`：先看 `hasOtherLiveOwner` 避免误杀，再读 slice 的 `ControlGroup` 与 `cgroup.events`，`populated != 0` 才 `systemctl --user stop`）；`:259-262`（注释：**Layer 获取即启动屏障**——恢复流程不得在上个实例仍能执行时终态化旧运行） |
| Soxu 证据 | `crates/soxu-daemon/src/state/native.rs:243-253` 只把「被中断的原生会话」标为 `Failed` 并排版到失败桶，不检查是否存在仍在运行的遗留子进程；`crates/soxu-daemon/src/scripts/runner.rs` 无跨进程遗留清扫 |
| 采纳点 | 「启动屏障」这一顺序约束值得照抄：先证明无遗留执行者，再处理被中断的会话。当前 Soxu 在 daemon 被强杀后存在「旧 CLI 仍在跑、新 daemon 已把同一会话标失败」的窗口（推断，未实测） |
| 预估 Owned Paths | `crates/soxu-daemon/src/state/native.rs`、`crates/soxu-daemon/src/main.rs`（启动顺序） |
| 风险与回滚 | 风险：误判「有遗留」会阻塞启动。回滚：清扫失败只记录 `degraded_reason` 并继续启动，不阻断 |

### C5 Windows 终止语义边界与 spawn 阻塞隔离（部分采纳）

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/process/SpawnWorker.ts:490-521`（`killTree`：win32 走 `taskkill /pid <pid> /T /F`，`taskkill` 失败时 `finish(false)` 仍 `process.kill(pid,"SIGKILL")` 兜底直接子进程）；`:552-553`（注释「Windows has no process groups: ending only the CLI leaves its background shells running」，因此 piped spawn 一律 `killsTree = true`）；`:8-16`（注释：Windows 的 `CreateProcess` 在调用线程同步执行，杀软或繁忙磁盘可卡数秒，故用 worker 线程池 `MAX_WORKERS=4` 承载）；`:64-67,74-80`（`SharedArrayBuffer` 自旋锁，避免两个 worker 同时 `CreateProcess` 时子进程互相继承 stdio 句柄） |
| Soxu 证据 | 已对齐部分：`crates/soxu-drivers/src/process.rs:261-300` `taskkill /PID /T /F` + `Duration::from_secs(5)` 超时，失败后仍 `child.start_kill()`（`:203-208`），降级语义与参考一致；`crates/soxu-daemon/src/pty/backend.rs:204` 注释同样承认 `taskkill /T` 的系统枚举语义边界 |
| 未对齐部分 | ① `crates/soxu-drivers/src/process.rs:141-145` 树终止器**只在 `NativeCliKind::Antigravity` 时装配**，其余 6 个驱动（claude/codex/pi/opencode/copilot/qwen）取消时只有 `kill_on_drop` + `start_kill`，直接子进程的孙进程不受管；② `crates/soxu-daemon/src/scripts/runner.rs:1061-1090` 的组终止装配条件与驱动侧不同，三处 reaper 口径不统一；③ `crates/soxu-drivers/src/process.rs:181-182` 的 `command.spawn()` 在异步任务线程上同步调用 |
| 采纳点 | ① 把树终止装配从「按驱动特判」改为「按平台统一装配」，这是当前**最该先修的一处**（与 process-tree 计划 M1 同源，本文的价值是指出装配条件不统一，而非再次论证证据等级）；② 采纳「阻塞 spawn 移出 reactor」的**意图**，但不采纳 4 线程池：Rust/tokio 下等价物是 `spawn_blocking` 或一次性专用线程，无需池化与自旋锁（自旋锁解决的是 Node 子进程句柄继承竞态，Rust `Command` 无此语义） |
| 预估 Owned Paths | `crates/soxu-drivers/src/process.rs`、`crates/soxu-daemon/src/scripts/runner.rs`、`crates/soxu-daemon/src/pty/backend.rs` |
| 风险与回滚 | 风险：统一装配会改变 6 个驱动现有的取消时延（多一次 `taskkill` 往返）。回滚：装配改为受开关控制，或先只对 Windows 生效 |

---

## 5. 维度 D · 客户端状态模型

### D1 快照为有界窗口 + 历史游标回填

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/server/src/orchestration-v2/ThreadStream.ts:53-70`（`boundedSnapshotResponseFields` 输出 `historyCursor`/`hasMoreHistory`/`latestLocalTurnOrdinal`）；`.refs/t3code/apps/server/src/orchestration-v2/threadHistoryPaging.ts:16-21`（`maxUserTurns: 10`、`maxItems: 75`、`maxTurnItems: 500`、`maxEncodedBytes: 1 MiB`）；`:32-34`（快照行上限 = 策略上限 + 2，留出「还有更多」的判定位）；`.refs/t3code/packages/client-runtime/src/state/threadStream.ts:40-77`（客户端先接快照再按序应用增量） |
| Soxu 证据 | `crates/soxu-protocol/src/rpc.rs:87-99` `StateSnapshot` 只含项目/工作区/快聊/会话摘要/待审批/待输入/子代理/代理/模型/偏好/设备，**不含回合正文**；回合正文只经 `DaemonEvent::TurnMessageUpserted`（`crates/soxu-protocol/src/events.rs:62`）下发；`crates/soxu-daemon/src/store.rs:269-275` 已有 `messages(id, session_id, turn_index, created_at, json)` 持久表；`crates/soxu-daemon/src/store.rs:537-541` `list_session_messages` 存在，但客户端无任何 RPC 可达（`crates/soxu-protocol/src/rpc.rs:105-199` 全命令列表无历史读取类）；生产代码唯一读取点是 `crates/soxu-daemon/src/state/native.rs:245` 的启动恢复分支 |
| 差异后果 | 回合正文的可达性完全依附于可裁剪的 `event_log`：一旦被留存裁剪，界面既拿不到也**无从得知「上面还有」**（无 `hasMoreHistory` 等价物）。同时 `messages` 表只写不读，成为只增不减的冷数据（`crates/soxu-daemon/src/store.rs:975` 的唯一 `DELETE FROM` 只针对 `event_log`）（源码事实；`messages` 实际行数未实测） |
| 采纳点 | ① 复用既有 `messages` 表提供分页读 RPC（按 `session_id` + `turn_index` 游标），不新建存储；② 快照增加 `turns` 的**有界窗口** + `has_more_history`/`history_cursor`；③ 裁剪只作用于 `event_log`，`messages` 另按「条数 + 字节」双上限治理（与 PWA 端 `TURN_RETENTION_MAX_TURNS=500`/`8 MiB` 同口径，见 `apps/mobile-web/src/lib/daemon-store.ts:331-333`） |
| 预估 Owned Paths | `crates/soxu-protocol/src/rpc.rs`、`crates/soxu-daemon/src/store.rs`、`crates/soxu-daemon/src/state.rs`、`apps/mobile-web/src/lib/daemon-store.ts`、`apps/mobile-web/src/main.tsx` |
| 风险与回滚 | 风险：新增 RPC 会扩大协议面，必须走可选字段 + 能力协商（B4）。回滚：新命令默认不注册，客户端按握手能力位决定是否调用 |

### D2 陈旧分页响应按游标丢弃

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/packages/client-runtime/src/state/threadStream.ts:79-88`（`applyThreadHistoryPage`：`if (state.historyCursor !== cursor) return state`，注释「A snapshot since the request replaced the thread and its cursor」）；`:90-105`（`prependThreadHistory` 合并旧行与旧子代理记录） |
| Soxu 证据 | 无历史回填路径（见 D1），因此当前**不存在**该竞态；`apps/mobile-web/src/lib/catch-up.ts` 是向前追平，方向相反 |
| 采纳点 | 与 D1 同批落地：翻页请求返回时必须比对请求携带的游标与当前游标，不等则整包丢弃，不做「尽力合并」 |
| 预估 Owned Paths | `apps/mobile-web/src/lib/daemon-store.ts`、`apps/mobile-web/src/lib/catch-up.ts`（新增历史回填纯函数并单测） |
| 风险与回滚 | 纯客户端逻辑，无协议变更；单测覆盖「翻页在途时收到快照」即可 |

### D3 事件应用按序号幂等（已具备，不采纳）

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/packages/client-runtime/src/state/threadStream.ts:55`（`if (item.kind === "synchronized" \|\| item.sequence <= state.sequence) return state`，返回原对象保持引用稳定） |
| Soxu 证据 | `apps/mobile-web/src/lib/daemon-client.ts:381-383`（`if (!Number.isFinite(seq) \|\| seq <= this.lastAppliedSeq) return;`）；`apps/mobile-web/src/lib/catch-up.ts:68-70`（页内 `seq <= lastSeq` 跳过）；`apps/mobile-web/src/lib/daemon-store.ts:399-425` 未触发裁剪时原样返回入参（引用稳定） |
| 裁决 | **不采纳**。三条性质已同时具备，记录以防重复提案 |

### D4 会话级 UI 状态注册表释放

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/apps/web/src/components/chat/threadOverlayRetention.ts:1-15`（模块加载时 `registerThreadOverlay` 自注册，`retainThreadOverlaysForThread(threadKey)` 统一回放；注释「route listener can drop them without importing the overlays themselves」） |
| Soxu 证据 | `apps/mobile-web/src/main.tsx:394-409`（切会话时手写 `setTurns([])`、`setOpenTools({})`、`setDiffExpanded({})` 三项）；`apps/mobile-web/src/lib/daemon-store.ts:436-441` 已有 `sessionModelKey` 归属键 |
| 采纳点 | 把「切会话要清什么」从调用点搬到各状态模块自注册，`sessionModelKey` 作为唯一参数；新增会话级状态时不会再忘记登记。注意 Soxu 已引用该文件（`apps/mobile-web/src/lib/daemon-store.ts:434-435` 注释），但只借了「键」没借「注册表」 |
| 预估 Owned Paths | `apps/mobile-web/src/main.tsx`、`apps/mobile-web/src/lib/daemon-store.ts`、新增 `apps/mobile-web/src/lib/session-scope.ts` |
| 风险与回滚 | 纯前端重构，无协议变更；须保证注册表遍历是幂等的（同一 key 重复释放不得抛错） |

---

## 6. 维度 E · 权限与审批

### E1 审批能力矩阵

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/packages/contracts/src/orchestrationV2.ts:366-374`（`supportsCommandApproval`、`supportsFileReadApproval`、`supportsFileChangeApproval`、`supportsApplyPatchApproval`、`approvalsHaveNativeRequestIds`、`approvalCallbacksAreLiveOnly`、`approvalsCanOriginateFromSubagents` 七项布尔）；`:438`（随能力描述一起下发） |
| Soxu 证据 | `crates/soxu-protocol/src/capabilities.rs:53-63` `AgentCapabilityDescriptor` 只有 `permissions: Vec<PermissionOptionMeta>`（档位文案）、`supports_thinking`、`supports_live_steer`；`crates/soxu-core/src/capabilities.rs` 的 `reconcile_capabilities` 处理模型/思考维度，不涉及审批种类 |
| 差异后果 | 客户端无法预判「这个代理会不会弹审批卡」：只能在收到 `ApprovalRequested` 后才知道。也无法区分「审批回调只在连接存活期有效」（断线后卡片永不复现）与「有原生请求 ID 可重放」 |
| 采纳点 | 至少采纳三项语义最强的：`native_request_ids`（决定断线后能否重放）、`live_only_callbacks`（决定 UI 是否必须提示「错过即失效」）、`subagent_can_request`（决定子代理卡片归属）。命令/读/改/applyPatch 四类可先合并为一个 `approval_kinds` 位图 |
| 预估 Owned Paths | `crates/soxu-protocol/src/capabilities.rs`、`crates/soxu-core/src/capabilities.rs`、`crates/soxu-daemon/src/state.rs`、`apps/mobile-web/src/lib/agent-capabilities.ts` |
| 风险与回滚 | 新增字段用 `#[serde(default)]`；旧客户端忽略即可。回滚只需服务端不下发 |

### E2 可扩展决策与选项（部分采纳）

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/packages/contracts/src/providerPolicy.ts:58-64`（`accept`/`acceptForSession`/`acceptAlways`/`decline`/`cancel` 五值）；`:72-78`（`ProviderApprovalOption`：`decision` + `label` + 可选 `warning`）；`:83-90`（`ProviderApprovalPushHooks`：分支、钩子文件、钩子命令明细作为卡片详情） |
| Soxu 证据 | `crates/soxu-protocol/src/domain.rs:288-292` `ApprovalResolutionKind` 固定三值（`ApproveOnce`/`AllowSession`/`RejectWithGuidance`）；`crates/soxu-core/src/redline.rs:110-125` 对 `AllowSession` 做红线拦截（高危不得会话级放行）；`crates/soxu-protocol/src/rpc.rs:158-163` `ResolveApproval` 只接受该枚举 |
| 部分采纳理由 | 采纳「选项自带文案与警告」与「新增 `cancel`（等价于拒绝但不写指导）」；**不采纳** `acceptAlways`（永久放行）——它与 Soxu 红线模型直接冲突（红线要求高危永不放行，且 `AllowSession` 已被限制），引入永久放行会扩大攻击面。`acceptForSession` 与既有 `AllowSession` 语义重合，无需新增 |
| 预估 Owned Paths | `crates/soxu-protocol/src/domain.rs`、`crates/soxu-core/src/redline.rs`、`crates/soxu-daemon/src/state.rs`、`apps/mobile-web/src/main.tsx` |
| 风险与回滚 | 枚举扩展会改变线缆判别；必须新增变体而不改既有变体名（`#[serde(rename_all="snake_case")]` 已固定）。回滚：新增变体只在协商到对应能力位后下发 |

### E3 「全权仍询问」的原因字段

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | `.refs/t3code/packages/contracts/src/providerPolicy.ts:67-70`（`ProviderApprovalFullAccessOverride = "ask_rule" \| "provider_check"`，注释「the user's own ask rule, or a check the provider enforces even when bypassed」）；`.refs/t3code/packages/contracts/src/orchestrationV2.ts:2018-2027`（`type: "approval_request"` 携带 `fullAccessOverride`、`pushHooks`、`options`） |
| Soxu 证据 | `crates/soxu-protocol/src/domain.rs:305-320` `ApprovalItemSnapshot` 有 `high_risk`、`allow_session_permitted`、`risk_note`，但**没有**「当前会话已是全权档位却仍需询问」的原因表达；`crates/soxu-core/src/redline.rs:21` 的 `assess_command_safety` 只产出高危判定 |
| 采纳点 | 增加一个可选 `override_reason`（如「用户自定义总是询问」「代理强制校验」）。它的价值是把「我都给了全权为什么还弹窗」的困惑变成可解释文案，而不是靠 `risk_note` 自由文本 |
| 预估 Owned Paths | `crates/soxu-protocol/src/domain.rs`、`crates/soxu-core/src/redline.rs` |
| 风险与回滚 | 纯新增可选字段，回滚即不下发 |

### E4 审批审计字段（不采纳，本仓更严）

| 项 | 内容 |
| :--- | :--- |
| t3code 证据 | 审批决策随事件流下发，审计性主要体现在 `pushHooks` 明细与决策枚举（`.refs/t3code/packages/contracts/src/providerPolicy.ts:58-90`） |
| Soxu 证据 | `crates/soxu-protocol/src/domain.rs:294-301` `ApprovalAuditRecord{resolution, resolved_by, guidance_note, resolved_at}`，并经 `DaemonEvent::ApprovalResolved`（`crates/soxu-protocol/src/events.rs:79-83`）单独广播 |
| 裁决 | **不采纳**。Soxu 的审计记录已含「谁、何时、以何决策、附何指导」，维度多于参考实现；本文不引入参考的审计模型，避免降级 |

---

## 7. 不采纳清单（逐条理由）

| 编号 | 被否方案 | 理由分类 | 具体说明 |
| :--- | :--- | :--- | :--- |
| N1 | paseo 式应用层分块帧（`0x31`） | 产品语义 / 依赖成本 | 当前无 >帧预算 的单条消息载体；PTY 已在业务层 16 KiB 分片；引入需改线缆并新增帧类型，收益低于成本。见 B3 |
| N2 | `systemd-run --user --scope` 作为进程容器唯一载体 | 运行时不同 | 依赖 `XDG_RUNTIME_DIR` 与 systemd 用户管理器；Windows/macOS 与容器内不可用。改取「Linux cgroup v2 文件 I/O + Windows Job Object」双路径。见 C2 |
| N3 | `OOMPolicy=stop` 的逐会话 OOM 精确归因 | 产品语义不匹配 | 需要 systemd ≥ 253；且 Soxu 是「每轮派生一个原生 CLI 进程」，没有参考实现那种长驻 provider 进程，归因价值低 |
| N4 | Node 式 worker 线程池 + `SharedArrayBuffer` 自旋锁承载 spawn | 运行时不同 | 自旋锁解决的是 Node 子进程 stdio 句柄继承竞态，Rust `Command` 无此语义；只需把阻塞 spawn 移出 reactor（`spawn_blocking`），不引入池化。见 C5 |
| N5 | 全量迁移到 `applicationSequence`/`agentSequence` 双族主键 | 代价高于收益 | 需重写 `event_log` 主键与全部游标语义，客户端持久游标一律失效；改为「单 `seq` + 每线程头部投影」的部分采纳。见 A1 |
| N6 | 迁移到 `OrchestrationV2ThreadProjection` 式事件溯源投影 | 代价高于收益 | Soxu 已有 `TurnMessageSnapshot` 快照式模型 + `messages` 持久表；迁移是大重构，且会同时牵动 UI 与留存策略 |
| N7 | `process.execve` 式归属校验 | 与 `unsafe_code = "forbid"` 冲突 | Rust 等价物是 `Command::pre_exec`，属 `unsafe`；改为 shell 包装脚本内 `echo $$ > cgroup.procs` + 回读断言，全程无 `unsafe`。见 C1 |
| N8 | `acceptAlways`（永久放行） | 产品语义 / 安全 | 与 `crates/soxu-core/src/redline.rs:110-125` 的红线模型冲突：高危不得会话级放行，永久放行会进一步扩大面。见 E2 |
| N9 | 借鉴参考实现的审批审计模型 | 无收益（本仓更严） | `ApprovalAuditRecord` 已含决策人、时间、指导说明。见 E4 |

---

## 8. 后续 Issue 建议（不直接创建）

### P0（建议本轮后立即拆）

**P0-1 · 追平不可续时在同一连接内换发快照**
- 目标：消除「裁剪边界之后的重连死循环」，让 `after_seq` 落在 `[0, pruned_through)` 或 `> head_seq` 时都能自行恢复。
- 验收口径：① `after = pruned_through - 1` 时收到快照 + 后续增量，界面回合连续且无重复；② `after = head_seq + 1` 时同路径恢复，不再从 0 重放；③ 分页中途发生裁剪仍能恢复；④ 恢复判定为纯函数，5 个边界各一条单测；⑤ 旧客户端（无新字段）行为不变。
- 建议 Owned Paths：`crates/soxu-daemon/src/server.rs`、`crates/soxu-daemon/src/state.rs`、`crates/soxu-protocol/src/rpc.rs`、`apps/mobile-web/src/lib/daemon-client.ts`、`apps/mobile-web/src/lib/catch-up.ts`

**P0-2 · 服务端主动心跳帧**
- 目标：长连在无业务事件时也保持上行字节，避免被中间设备单方断开。
- 验收口径：① 空闲连接每 ≤20 s 有一个服务端写出；② 心跳**不占用** `seq`，不写入 `event_log`；③ 写失败即视为断开并走既有清理；④ 与移动端现有重连/退避阈值不冲突（给出实测断连与恢复时间）。
- 建议 Owned Paths：`crates/soxu-daemon/src/server.rs`、`crates/soxu-protocol/src/events.rs`

**P0-3 · 统一三处进程树 reaper 的装配条件**（并入 [`process-tree-convergence-plan.md`](process-tree-convergence-plan.md)，不新开设计）
- 目标：消除「树终止只对 1/7 驱动生效」的装配不一致；阻塞 spawn 移出 reactor。
- 验收口径：① 7 个驱动取消时都装配树终止；② 三处 reaper（PTY / 脚本 / 驱动）使用同一装配函数；③ 取消时延不退化（给出前后对比）；④ 装配可开关，关闭即等价当前行为。
- 建议 Owned Paths：`crates/soxu-drivers/src/process.rs`、`crates/soxu-daemon/src/scripts/runner.rs`、`crates/soxu-daemon/src/pty/backend.rs`

### P1

| Issue | 目标 | 验收口径 | 建议 Owned Paths |
| :--- | :--- | :--- | :--- |
| P1-1 · 回合历史读路径 | 让被裁剪的回合正文仍可回看，并让 `messages` 表从只写变可读 | 分页 RPC 可翻完整历史；快照带 `has_more_history`/`history_cursor`；陈旧页按游标丢弃；`messages` 有双上限治理 | `crates/soxu-protocol/src/rpc.rs`、`crates/soxu-daemon/src/store.rs`、`crates/soxu-daemon/src/state.rs`、`apps/mobile-web/src/lib/daemon-store.ts` |
| P1-2 · PTY 出站信用窗口 + 合批 | 慢读者不再靠广播 `Lagged` 兜底；ConPTY 一行一帧不再成立 | 在途片数/字节双上限；`Ack` 丢失有超时释放；生命周期事件立即冲刷；窗口关闭等价当前行为 | `crates/soxu-daemon/src/server.rs`、`crates/soxu-daemon/src/pty/session.rs`、`crates/soxu-protocol/src/pty.rs` |
| P1-3 · 连接级能力协商 | 新客户端可在旧服务端上按连接降级，而非等整体升级 | `ClientHello.capabilities` 可选；未知令牌保留；`DaemonFeature` 语义不变 | `crates/soxu-protocol/src/rpc.rs`、`crates/soxu-protocol/src/capabilities.rs`、`crates/soxu-daemon/src/server.rs` |
| P1-4 · 审批能力矩阵 | 客户端可预判代理是否弹审批、断线后是否可重放 | 至少下发 `native_request_ids`/`live_only_callbacks`/`subagent_can_request`；旧客户端忽略 | `crates/soxu-protocol/src/capabilities.rs`、`crates/soxu-core/src/capabilities.rs`、`apps/mobile-web/src/lib/agent-capabilities.ts` |
| P1-5 · OOM 偏好 | 内存压力下守护进程优先存活 | Linux 上子进程 `oom_score_adj` 抬升且守护进程更低；Windows 跳过；常量集中定义 | `crates/soxu-drivers/src/process.rs`、`crates/soxu-daemon/src/pty/backend.rs` |

### P2

| Issue | 目标 | 验收口径 | 建议 Owned Paths |
| :--- | :--- | :--- | :--- |
| P2-1 · Linux cgroup v2 租约（E3 证据） | 把树终止证据从 E0 提升到 E3 | 能拿到委派时产出 `populated 0` 证明；拿不到时降级并记 `degraded_reason`；包装脚本归属校验失败即拒绝启动该会话 | `crates/soxu-core/src/process_tree.rs`、`crates/soxu-drivers/src/process.rs`、`docs/dev/process-tree-convergence-plan.md` |
| P2-2 · 启动屏障与遗留清扫 | daemon 强杀重启后不出现「旧 CLI 在跑、新 daemon 标失败」 | 启动阶段先证明无遗留执行者再终态化旧会话；清扫失败不阻塞启动 | `crates/soxu-daemon/src/state/native.rs`、`crates/soxu-daemon/src/main.rs` |
| P2-3 · 会话级 UI 状态注册表 | 新增会话级状态不再需要改切会话代码 | 各状态模块自注册；重复释放幂等；新增一个状态时切会话自动释放 | `apps/mobile-web/src/main.tsx`、`apps/mobile-web/src/lib/daemon-store.ts`、新增 `apps/mobile-web/src/lib/session-scope.ts` |

---

## 9. 索引使用与回退记录

### 9.1 实际执行的 CodeGraph 查询

| # | 命令（相对 `.refs` 所在仓库根） | 结果 | 命中文件 |
| :--- | :--- | :--- | :--- |
| 1 | `codegraph explore "AcpLinuxCgroupLease cgroup kill populated" --path .refs/t3code --max-files 5` | 52 symbols / 3 files | `.refs/t3code/packages/provider-acp/src/server/AcpSessionRuntime.ts:222`、`apps/server/src/provider/acp/AcpSessionRuntime.processTree.test.ts` |
| 2 | `codegraph explore "terminateWithTreeKill terminal worker reaper" --path .refs/paseo --max-files 5` | 84 symbols / 5 files | `.refs/paseo/packages/server/src/terminal/terminal-worker-reaper.ts:182`、`.refs/paseo/packages/server/src/terminal/terminal.ts:112,1297` |
| 3 | `codegraph explore "session_is_reapable process group kill tree" --path .refs/padu --max-files 5` | 79 symbols / 5 files | `.refs/padu/apps/desktop/src/app.rs:469` |

三条查询均在 `--max-files 5` 内返回，无超限、无空结果，未触发回退。

### 9.2 主动回退到 `rg` + 定点读的位置

| 目标 | 回退原因 |
| :--- | :--- |
| `.refs/t3code/apps/server/src/ws.ts`（183 KB） | 单文件 2791 行，CodeGraph 摘要无法给出「订阅先于读库」「空洞换快照」这类顺序语义；直接 `rg` 定位关键词后按行号定向读 |
| `.refs/t3code/apps/server/src/terminal/OutputProtocol.ts` | 常量与窗口语义集中在 20 行内，`rg` 比展开调用图更快且不丢上下文 |
| `.refs/t3code/apps/server/src/process/SpawnWorker.ts` | 同上；`killTree`/`taskkill` 语义必须看到注释原文才有判断价值 |
| `.refs/t3code/packages/client-runtime/src/state/threadStream.ts` | 120 行纯函数文件，直接全文读取即可 |
| `.refs/t3code/packages/contracts/src/providerPolicy.ts` | 常量枚举区，`rg -n -A14` 一次取全 |

### 9.3 索引身份与边界声明

- `.refs/t3code`：`Test-Path .git` 为 `False`；顶层无 `aoci.txt`、无 `.aoci`；`.codegraph/codegraph.db` 为 2,214,531,072 字节（实测）。**本文不声称 t3code 存在 AOCI 索引或校验通过。**
- `.refs/paseo`：存在 `aoci.txt` 与 `.aoci`。仅以 `rg` 只读引用其 `chunked-transport.ts[IF8M]`（`aoci.txt:125`）与 `chunked-transport.test.ts[TF5L]`（`aoci.txt:124`）两条既有条目；未重建、未同步、未复制到目标工作树。
- `.refs/padu`：存在 `aoci.txt` 与 `aoci.code.txt`。本轮只用到 CodeGraph 定位 `session_is_reapable`，未引用其 AOCI 条目。
- 参考索引根均绑定各自参考仓库根（以 `--path .refs/<name>` 指定），未对目标工作树初始化任何索引，未执行 `codegraph init` / `aoci scan`。
- 本次未对 Soxu 仓库自身发起任何 AOCI 调用（按主控裁决豁免）。

---

## 10. 未实测项清单

| # | 未实测项 | 原因 | 影响 |
| :--- | :--- | :--- | :--- |
| 1 | axum 0.8.9 的 `WebSocket` 缺省 `max_message_size`/`max_frame_size` 实际值 | 全仓无 `WebSocketConfig`，未启动服务进程测量 | B3「是否有单条消息会超帧预算」的判断依赖官方缺省值，本文按「未配置即缺省」表述，未给数值 |
| 2 | A3 的「重连死循环」是否可实际复现 | 需构造「离线时间长于留存窗口」的端到端夹具，本轮为只读调研 | 该结论标为**推断**，作为 P0 的理由是「当前路径必然中止」，而非「已观测到循环」 |
| 3 | cgroup v2 委派在目标 Linux 发行版上的可用性 | 本机为 Windows，无 Linux 环境 | C1/P2-1 的降级分支必定被触发；「能拿到租约」的路径未验证 |
| 4 | systemd ≥ 253 的 `OOMPolicy` 支持面 | 同上 | C2/N3 的取舍基于源码注释，未做能力探测实测 |
| 5 | 2 ms 合批窗口对 PTY 交互时延的影响 | 未实现、未压测 | B2/P1-2 的窗口取值须由实测定档，本文只建议区间 |
| 6 | 20 s 心跳与移动端现有重连/退避阈值是否冲突 | 未做长连与代理实测 | P0-2 的验收要求给出实测断连与恢复时间 |
| 7 | `messages` 表在生产数据目录中的实际行数与增长速率 | 只读调研，未连生产库 | D1 的「只增不减」是**结构事实**（唯一 `DELETE` 只针对 `event_log`），规模未量化 |
| 8 | t3code 的提交身份与分支 | 快照无 `.git` | 全部 t3code 证据只能表述为「该快照的第 N 行」，不能表述为「某 commit 的行为」 |
| 9 | Windows 上「旧 CLI 仍在跑、新 daemon 已标失败」的窗口 | 需强杀 daemon 后观测进程表 | C4/P2-2 标为**推断** |

---

## 11. 事实 / 推断 / 参考 三分声明

- **源码事实**：本文所有带 `file:line` 的陈述。Soxu 侧行号基于 `main = 06a34a92dc289076726678c92f8c314a79b39560` 工作树，未做任何修改；t3code 侧行号基于 `.refs/t3code` 快照。
- **推断（未验证）**：A1「按线程裁剪无法表达」、A3「重连死循环」、B5「长连被中间设备切断」、C4/P2-2「遗留执行者窗口」。
- **参考（非本仓结论）**：C1/C2/C3/C5 的机制描述属 t3code 实现事实；其在本仓的收益与可行性为待验证推断。
- 本文未运行任何构建、测试或门禁，**不构成「已修复」声明**；§8 的 Issue 均为建议，未创建。
