# GPUI 只读 Daemon 连接层实测（Soxu #293）

## 0. 结论速览（表格前置）

| 验收项 | 结果 | 证据位置 |
| --- | --- | --- |
| 真实 WS 握手 + 首屏快照 | 通过（真实 daemon `127.0.0.1:7698`，PID 53692，未重启） | §5.1 |
| 状态栏真实状态（五态） | 通过（在线/连接中/重连中均已实测取证；配对/离线由单测锁定文案） | §5.1、§5.2、§4 |
| 事件游标门控与缺口追平 | 通过（缺口 1 条与 1200 条 3 页两种规模均按序到达） | §4、§3 |
| 断线重连（1s 起 2× 上限 300s，稳定 30s 重置） | 通过（序列与重置有单测；真实断线重连有集成测试） | §3 |
| 有界缓冲（事件 1024 / UI 通道 128） | 通过（溢出改为重连重取快照，不静默丢事件） | §2、§3 |
| 握手绝对截止时间（不按帧续期） | 通过（未知帧持续滴发下仍在预算内失败并重连；修复前会无限握手） | §2、§4 |
| 后台线程可中断退出 | 通过（UI 释放/Shutdown 在握手期也能有界退出，2s 内实测） | §2、§4 |
| `--preview-fixture` 不回归（#290） | 通过（静态夹具渲染，状态栏「Daemon 未连接」，零 WS 连接） | §5.4 |
| 门禁 | 全绿（fmt / clippy `-D warnings` / 313 单测 + 8 集成 + 2 夹具 / check-all） | §4 |
| 10 分钟静置采样 | 60 点完成：工作集 47.6→51.9 MB（峰 52.0，约 300s 阶跃后平台化），私有 28.7 MB 恒定，句柄 375→370，线程 25→24，树工作集 10.6→10.8 MB，TCP 恒 2；短窗未见单调增长，但**不**宣称无泄漏 | §5.3 |
| 截图 | 宿主会话锁屏：`CopyFromScreen` 只能取到锁屏；改用 `PrintWindow(PW_RENDERFULLCONTENT)` 取得真实应用帧 | §5.0 |

## 1. 任务边界（只读连接层）

本 PR 只交付**只读连接层**：WS 握手、首屏快照、事件游标与追平、断线重连、状态栏真实状态。

- **不包含**：提交回合、审批、PTY、脚本、调度、配对持久化、写操作 RPC。
- 只发送两类 RPC：`CatchUpEvents`（追平分页）与 `ClientHello`（握手）。其余 `RpcCommand` 变体在本层没有调用点。
- 不修改协议、不修改 Daemon、不写全局配置；`SOXU_DAEMON_ADDR` 仅作测试/高级用法覆盖。
- 渲染线程零阻塞：UI 侧只有 `try_send` 与 `recv().await`，没有 `block_on` / `blocking_recv` / `join`。

## 2. 本轮审查修正（6 项，含主控审查补充，全部已修 + 回归测试）

| # | 缺陷 | 修正 | 回归测试 |
| --- | --- | --- | --- |
| 1 | UI 通道满后 `pending` 可能永久滞留：`run()` 只在收到 WS 帧或命令时 `flush()`，守护进程静默时没有唤醒源 | `Session::run` 增加 `updates.reserve()` 可唤醒分支（`biased` 优先于读帧），拿到 permit 后 `deliver()`；`pending` 非空或状态脏时该分支即生效 | `ui_backpressure_delivers_every_event_without_further_frames`（200 条事件、UI 先停 400ms、守护进程随后完全静默，仍必须全部按序到达） |
| 2 | `pump()` / `catch_up()` 忽略 `pending.push()` 的溢出返回值：游标已推进但 UI 投影永久缺事件 | 溢出即返回 `Reconnect`，重新握手取全量快照；`inbox` 与 `pending` 行为一致 | `pending_overflow_forces_resync_snapshot`（1500 条事件 + UI 停读 → 必须出现重同步快照，且重同步后不再投递旧流事件） |
| 3 | 首屏快照投递超时后仍进入事件循环，UI 可能永远没有基线 | 超时/通道关闭一律按可重试连接失败处理：重新握手并重新投递，事件永不早于快照 | `snapshot_is_delivered_before_session_events`（通道满 → 连接 2 的快照投递超时 → 该连接事件整体作废，绝不出现在快照之前） |
| 4 | 终态 `NeedsPairing` / `Offline` 用 `try_send`，通道恰好满时会永久丢失 | 终态改走 `send_status_reliable()`：`reserve()` + 命令 `select`，可被 shutdown/显式重连中断；`Connecting`/`Reconnecting` 仍为 best-effort | `terminal_state_is_delivered_after_channel_was_full`（先把通道灌满，再 401，终态仍必须送达） |
| 5（补） | `catch_up()` 连续 64 页 × 500 条全部压进 1024 的 `pending`，缺口 >1024 时第 3 页必然溢出丢事件 | 每页应用前先 `deliver_all()` 排空、应用后立即交回 UI（有界背压），单页水位 ≤500，不靠调大上限 | `large_gap_catch_up_delivers_all_pages_in_order`（1200 条 / 3 页，断言 `11..=1210` 全部按序到达） |
| 6 | 握手读 `ServerHello` 的循环对每个非 Hello 文本帧重新起 5s 超时：守护进程每隔 <5s 滴发一个未知帧即可让后台线程无限握手、永不退出；Hello 发送与快照投递等待同样不可中断，UI 释放后线程会滞留一个 I/O 超时 | 引入 `HandshakeDeadline`（连接 + ClientHello + ServerHello + 首屏快照共用**绝对**截止时间，每次等待只消费剩余预算）；`handshake_step()` 同时 `select` 命令通道：`Shutdown`/通道关闭立即退出，`ReconnectNow` 放弃本次尝试并重置阶梯；修正 `runtime.rs` 中「2s 内结束」的失实注释 | `handshake_deadline_bounds_endless_junk_frames`（每 20ms 滴发未知帧，250ms 预算内必须失败并重连，且观察到第二次 accept）；`ui_release_during_handshake_exits_promptly`（握手预算 30s，UI 释放后 2s 内线程必须结束、updates 通道关闭） |

## 3. 实现要点

模块（`crates/soxu-desktop/src/daemon/`）：

| 文件 | 职责 |
| --- | --- |
| `endpoint.rs` | `DaemonEndpoint`：默认 `127.0.0.1:7698`，`SOXU_DAEMON_ADDR` 覆盖，只接受 `host:port`（不解析域名） |
| `retry.rs` | `RetryPolicy` / `RetryLadder`：1s 起、2×、上限 300s，稳定 ≥30s 重置（确定性序列，不做抖动） |
| `cursor.rs` | `EventCursor` 游标门控（`<=H` 忽略、`H+1` 应用、跳号 `Gap`）与 `EventBuffer`（1024 上限、丢最旧并累计 `dropped`） |
| `projection.rs` | 首屏快照 + 增量事件的只读计数投影（项目/工作区/会话/待审批），标识集合上限 4096 |
| `status.rs` | `ConnectionState` 五态与状态栏文案（模板 `{version}`/`{secs}` 等） |
| `worker.rs` | 唯一所有者线程：握手、快照、事件循环、缺口追平、退避、终态停等 |
| `runtime.rs` | `DaemonConnection` 句柄：有界双向通道、`shutdown()` 只投递不 join |

状态机：

```text
Connecting ──握手+快照──> Online ──缺口/断线/裁剪/溢出──> 退避 ──> Connecting
     │                       │
     └──401/403──> NeedsPairing（停等显式重连，不自行重试）
     └──协议不匹配──> Offline（停等显式重连，避免重试风暴）
```

有界性清单：

| 队列 | 容量 | 满时行为 |
| --- | --- | --- |
| UI 通道（后台 → UI） | 128 | 后台等待 permit（可被 shutdown/重连中断），不丢 |
| 命令通道（UI → 后台） | 8 | UI 只 `try_send`，不阻塞 |
| 握手（连接 + ClientHello + ServerHello + 首屏快照） | 绝对 5s 截止 | 超时即按可重试失败退出并重连；`Shutdown`/UI 释放可在任一 await 中断 |
| 已应用待投递 `pending` | 1024 | 溢出 → 重连重取快照（不静默丢） |
| 未应用 `inbox` | 1024 | 溢出 → 重连重取快照 |
| 快照投影标识集合 | 4096/类 | 停止登记并标记饱和（计数可能少计，内存不随流增长） |

## 4. 门禁与测试

环境（`mise.toml` 锁定，实测）：`mise 2026.11.14`、`rustc 1.99.1`、`cargo 1.99.1`、
`node v26.13.1`、`pnpm 12.21.0`、`python 3.13.17`；`CARGO_TARGET_DIR=<worktree>/target`，
`CARGO_BUILD_JOBS=4`。

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过 |
| `cargo clippy -p soxu-desktop --all-targets --locked -- -D warnings` | 通过 |
| `cargo test -p soxu-desktop --locked` | 313 单测 + 8 集成（`daemon_connect`）+ 2（`preview_fixture`）全通过 |
| `pwsh -NoProfile -File scripts/check-all.ps1` | 通过（workspace clippy + workspace 测试） |
| `cargo build -p soxu-desktop --release --locked` | 通过（首次 5m29s；改动后增量 28.3s） |

新增测试明细：

- 纯逻辑/线程单测 19 条：退避序列/上限/稳定重置（4）、游标门控与缓冲（4）、五态文案（3）、
  快照投影（3）、地址解析（3）、握手绝对截止与 UI 释放退出（2）。
- 集成测试 8 条（本地 stub WS，`127.0.0.1:0`，不访问外网、不依赖真实 daemon）：
  1. `handshake_snapshot_events_then_reconnect`：握手 → 快照 10 → 事件 11/12/13 → 断线 → 重连 → 快照 20 → 事件 21。
  2. `unauthorized_handshake_maps_to_needs_pairing_without_retry_storm`：HTTP 401 → `NeedsPairing` 且 600ms 内无任何自动重连。
  3. `event_gap_triggers_catch_up_paging`：跳号 12 → `CatchUpEvents{after_seq:10,limit:500}` → 11/12 → 13。
  4. `ui_backpressure_delivers_every_event_without_further_frames`（审查项 1）。
  5. `pending_overflow_forces_resync_snapshot`（审查项 2）。
  6. `snapshot_is_delivered_before_session_events`（审查项 3）。
  7. `large_gap_catch_up_delivers_all_pages_in_order`（审查补项）。
  8. `terminal_state_is_delivered_after_channel_was_full`（审查项 4）。
9. `handshake_deadline_bounds_endless_junk_frames`（审查项 6）。
10. `ui_release_during_handshake_exits_promptly`（审查项 6）。

修复前后区分验证（可复现）：临时把 `handshake_step()` 回退为「每步重置 5s、不轮询命令」后，
`handshake_deadline_bounds_endless_junk_frames` 与 `ui_release_during_handshake_exits_promptly`
两条同时失败（`0 passed; 2 failed`）；恢复修复版后两条均通过。第 1 条回归另连续重复执行 10 次
（`10/10 OK`），排除状态投递与重连之间的竞态。

## 5. 实机取证

### 5.0 锁屏边界（重要）

取证期间宿主 Windows 会话处于锁屏状态。`Graphics.CopyFromScreen` 只能取到锁屏界面，
**不作为应用证据**。改用 `PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT=2)` 成功取得真实
应用窗口帧（DWM 合成帧，含状态栏文本），三次场景取证均以该方式完成。

截图与采样原始文件保留在仓库外（遵守本 Issue 的 Owned Paths 白名单，不新增二进制资产）：

```text
%TEMP%\soxu-293\scene1-printwindow.png    # 场景 1 有效应用帧（PrintWindow，53 KB）
%TEMP%\soxu-293\scene2-unreachable.png      # 场景 2「正在连接守护进程…」
%TEMP%\soxu-293\scene2-unreachable-2.png    # 场景 2「守护进程重连中 · 16s」
%TEMP%\soxu-293\scene4-preview-fixture.png  # 场景 4（夹具预览）
%TEMP%\soxu-293\soak2.jsonl                 # 10 分钟采样原始 JSON Lines
```

**不得引用的文件**：`%TEMP%\soxu-293\scene1-online.png`（1.7 MB）是锁屏状态下
`Graphics.CopyFromScreen` 的屏幕捕获，只有壁纸/锁屏界面，**不是应用证据**，仅作「CopyFromScreen
在锁屏会话下失效」的失败对照保留；场景 1 的唯一有效证据是 `scene1-printwindow.png`。

发布二进制按 L-031 复制到 `%TEMP%\soxu-293\soxu-desktop.exe` 后启动；**未**终止 PID 34376/53692，
未另起 target 目录。

### 5.1 场景 1：真实 daemon 在线

- 守护进程：`127.0.0.1:7698`，PID 53692（沿用既有进程，未重启）。
  `/api/health` → `{"status":"ok","daemon_version":"0.1.0","protocol_version":1,"magpie_detected":true}`。
- 桌面进程 PID 46472，`Get-NetTCPConnection -OwningProcess 46472` →
  `127.0.0.1:51160 → 127.0.0.1:7698 Established`（真实 WS 连接，非模拟）。
- 状态栏实测文本（PrintWindow 帧逐字读取）：

  ```text
  守护进程已连接 · v0.1.0 · 项目 0 / 工作区 0 / 会话 1 / 待审批 0
  ```

  其中「会话 1」来自真实守护进程快照，证明首屏快照确实被解析并投影到 UI，而非硬编码占位。

### 5.2 场景 2：守护进程不可达（`SOXU_DAEMON_ADDR=127.0.0.1:1`）

- 进程 PID 30776，启动后 6s 仍存活（`HasExited=False`，30 线程），无 panic、无卡死。
- 到 7698 的连接数 0（确实走的是覆盖地址）。
- 两次采样分别取到两种文案，说明状态机在真实退避中切换：

  ```text
  正在连接守护进程…
  守护进程重连中 · 16s
  ```

  第二次采样落在退避窗口（1s→2s→4s→8s→16s），与 §3 的 2× 序列一致。

### 5.3 场景 3：连接态静置 10 分钟资源采样

采样对象：§5.1 的在线实例 PID 46472（真实 daemon 7698），**未重启**，从应用 uptime 195s
开始采样。采样器：每 10s 一点，共 60 点（`15:15:04 → 15:25:23`，uptime `195s → 814s`），
覆盖主进程 + 子进程树 + TCP。原始数据：`%TEMP%\soxu-293\soak2.jsonl`（JSON Lines）。

| 指标 | 首 | 末 | 峰 | 前 30 点均值 | 后 30 点均值 | 趋势判定 |
| --- | --- | --- | --- | --- | --- | --- |
| 工作集（MB） | 47.6 | 51.9 | 52.0 | 50.63 | 51.92 | uptime≈300s 阶跃到 51.6 后平台化 |
| 私有提交（MB） | 28.7 | 28.7 | 28.8 | 28.75 | 28.70 | 无增长 |
| 句柄 | 375 | 370 | 376 | 372.7 | 370.0 | 无增长 |
| 线程 | 25 | 24 | 26 | 25.10 | 24.17 | 无增长 |
| 进程树工作集（MB） | 10.6 | 10.8 | 10.9 | 10.74 | 10.82 | 平稳（1 个子进程恒定） |
| 到 7698 的 TCP | 2 | 2 | 2 | 2 | 2 | 恒定（Bound + Established） |

10 个代表性采样点（`ws/priv` MB、`h` 句柄、`t` 线程、`tree` 树工作集 MB、`tcp` 连接数）：

| 时刻 | uptime | ws | priv | h | t | tree | tcp |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 15:15:04 | 195s | 47.6 | 28.7 | 375 | 25 | 10.6 | 2 |
| 15:16:07 | 258s | 47.6 | 28.7 | 371 | 25 | 10.6 | 2 |
| 15:17:09 | 321s | 51.9 | 28.8 | 370 | 26 | 10.8 | 2 |
| 15:18:13 | 384s | 52.0 | 28.8 | 376 | 26 | 10.9 | 2 |
| 15:19:16 | 447s | 52.0 | 28.8 | 376 | 25 | 10.8 | 2 |
| 15:20:19 | 510s | 51.9 | 28.7 | 370 | 24 | 10.8 | 2 |
| 15:21:22 | 573s | 51.9 | 28.7 | 370 | 24 | 10.8 | 2 |
| 15:22:24 | 636s | 52.0 | 28.7 | 370 | 25 | 10.9 | 2 |
| 15:23:27 | 698s | 51.9 | 28.7 | 370 | 24 | 10.8 | 2 |
| 15:25:23 | 814s | 51.9 | 28.7 | 370 | 24 | 10.8 | 2 |

结论边界：

- 短窗（10 分钟）**未见**工作集/私有提交/句柄/线程的持续单调线性增长；工作集前 30 点均值
  比后 30 点高 1.29 MB，对应一次阶跃后平台化，更像是首屏/字体/着色缓存的一次性开销。
- 这**不构成**「无泄漏」结论：10 分钟只是短窗观察，不覆盖长时会话、持续事件流、
  重连风暴与多窗口场景。真实会话的长时验收尚未完成。
- 采样期间到 7698 的连接数恒为 2（`Bound` + `Established`），说明只读连接未反复重建。

采样结束后关闭该实例并核验：PID 46472 已不存在；到 7698 的 Established 连接数 0；
7698 监听进程仍为 53692（未受影响）；采样器进程已退出。

### 5.4 场景 4：`--preview-fixture` 不回归（#290）

- 进程 PID 18476：`soxu-desktop.exe --preview-fixture crates/soxu-desktop/tests/fixtures/session-preview.json`。
- 窗口渲染静态夹具（示例回复、工具卡、审批卡、检查点锚点、`正在检查渲染状态 · 2/3`）。
- 状态栏：`Daemon 未连接`；到 7698 的连接数 0；线程 28（无连接线程的额外运行时线程组）。
- 结论：夹具路径不启动连接线程，`#290` 行为保持不变。

## 6. 参考项目实际采用点

| 参考 | 采用点 | 落地位置 | 未采用/差异 |
| --- | --- | --- | --- |
| t3code `docs/internals/09_connection-runtime.md` | ① 传输重试单一所有者；② 鉴权失败/离线停等显式唤醒，不自行重试；③ 传输健康 ≠ 数据新鲜（`last_applied` 与 `latest_seq` 分开暴露） | `retry.rs`（唯一 `RetryLadder`）、`worker.rs`（`NeedsPairing`/`Rejected` 停等 `park()`）、`status.rs` | 未引入其「显式唤醒源」（前后台切换/网络变化）；桌面端本波只做应用内重连 |
| t3code `packages/client-runtime/src/connection/supervisor.ts` | `RETRY_BASE_DELAY_MS=1000`、`RETRY_MAX_DELAY_MS=300000`、`BACKOFF_RESET_AFTER_MS=30000` | `RetryPolicy::default()` | 未采用 `ceiling/2 + ceiling/2*random` 抖动：本机单客户端无惊群，确定性序列才可被单测精确断言 |
| padu `crates/padu-client/src/client.rs` | 握手独立读超时（5s）；未应用事件队列硬上限、溢出丢最旧 | `HANDSHAKE_TIMEOUT`、`EventBuffer`（1024） | 差异：本层溢出不静默继续，而是升级为重连重取快照 |
| padu `apps/desktop/src/app.rs` | 后台线程 → 有界 wake 通道 → `cx.spawn` 排空并 `cx.notify()`，渲染线程不做扫描 | `shell.rs::start_daemon` + `runtime.rs` 有界 mpsc | 用 `tokio::sync::mpsc`（本 crate 已有 tokio）而非 `crossbeam + smol::channel` 双通道 |
| paseo `aoci.txt`（`packages/client/src/connection/*`） | 连接生命周期由客户端单一 owner 管理；句柄释放统一释放订阅 | `DaemonConnection` + `Drop` 发 shutdown | 未实现其多主机/中继路由与订阅 ID 协议（超出只读连接层） |

参考索引使用情况：`paseo`、`padu` 复用其既有 `aoci.txt` / `.codegraph` 只读查询；
`t3code` 无 AOCI，仅按任务书指定的 `docs/internals/09_connection-runtime.md` 与
`packages/client-runtime/src/connection/supervisor.ts` 做定向 `rg`/阅读，**未**做全量索引、
未复制/重建/同步任何参考索引。

## 7. 未闭合项与边界

1. **只读连接**：不含提交、审批、PTY、脚本、调度、配对持久化；401 后只显示「需要配对」，
   配对流程与凭据存储不在本 PR。
2. **不宣称「无泄漏」**：10 分钟采样只是短窗观察，不构成长期内存安全结论。
3. **事件不驱动时间线**：本波只把事件喂给计数投影；对话流渲染仍在 M5 线，后续接 `#294+`。
4. **重连不做 `after_seq` 续传**：每次重连都以新快照为基线（`ClientHello.after_seq = None`），
   旧连接上未投递的已应用事件由新快照覆盖，不做跨连接重放。
5. **协议不匹配**：映射为 `Offline` 并停等显式重连（协议只有五态，未新增第六态）。
6. **AOCI**：本任务不更新 `.aoci/**` 与 `aoci*.txt`；新增的 `crates/soxu-desktop/src/daemon/**`
   条目待 `#281` 统一收口时登记。
