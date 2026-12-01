# PTY 输出泵「只转发首片 4 字节、终端无回显」根因与修复（#323）

- 分支：`fix/pty-output-pump`，基线 `main`（`d3bd09e`）
- 修复日期：2026-12-02
- 关联：Issue #323（#308 实机取证暴露）、`#225` 有界 join、`#245` / `L-027` 未收敛口径

## 1. 结论（一句话）

输出泵没有缺陷：**它把读端给出的每一个字节都如实转发并分片**。真正的缺陷是 daemon 作为
宿主终端**从不回答 ConPTY 发出的光标位置查询 `ESC[6n`**，于是 conhost 的输出引擎停在
「等待位置回报」的状态，子进程（交互式 PowerShell）的横幅、提示符与回显一个字节都排不出来。
调用方能看到的唯一分片，就是这个查询自身的 4 字节。

修复：把 CPR 应答放进输出泵——识别 `ESC[6n` 并就地回写 `ESC[<row>;<col>R`（`session.rs`）。

## 2. 复现（修前，纯 HTTP，隔离 daemon）

自起隔离 daemon（`SOXU_LISTEN=127.0.0.1:18703`、独立 `SOXU_DATA_DIR`、
`SOXU_DAEMON_FEATURES=controlled_pty`、`SOXU_PTY_REAP=off`），全程不写任何 DSR 回报，
不触碰用户 daemon `127.0.0.1:7698`：

```text
== 1) open_pty ==
session: pty_00000001 state=running
== 2) 等 3 秒后读取 open 之后的输出 ==
open 后: chunks=0 total_bytes=0
== 3) write_pty "echo soxu-308\r" ==
accepted_bytes=14
write 后: chunks=0 total_bytes=0
```

修复前同一脚本（含事件原样 dump，可看到唯一那条分片的内容）：

```text
seq=1 {"event": "pty_activity", "data": {"kind": "output", "data": {
  "pty_id": "pty_00000001", "sequence": 0, "data": "\u001b[6n", "end_of_stream": false}}}
```

`\u001b[6n` 就是 CPR 查询本身：4 字节、`sequence=0`、`end_of_stream=false`，与 Issue 里
「6 个会话每会话只有 1 条 4 字节分片」的记录完全一致。

### 2.1 判定实验：由客户端代答 DSR 即可解除阻塞

在**未修复**的 daemon 上，只是把 `ESC[1;1R` 写回同一个 pty，同一个泵立刻转出横幅与提示符：

```text
新会话 open 后: chunks=1 total_bytes=4
  seq=0 eos=False bytes=4 repr='\x1b[6n'
DSR 回报后: chunks=7 total_bytes=319
  seq=1 eos=False bytes=16  repr='\x1b[?9001h\x1b[?1004h'
  seq=2 eos=False bytes=71  repr='\x1b[m\x1b]0;C:\\WINDOWS\\...\\powershell.exe\x07\x1b[?25h'
  seq=3 eos=False bytes=62  repr='Windows PowerShell 5.1\r\n版权所有 (C) Microsoft Corporation。保留所有权利。'
  seq=4 eos=False bytes=18  repr='\x1b[?25l\x1b[4;1H\x1b[?25h'
  seq=5 eos=False bytes=91  repr='\x1b[38;5;10m[npm-mirrors] session mirrors set ...'
  seq=6 eos=False bytes=5   repr='\x1b[m\r\n'
  seq=7 eos=False bytes=56  repr='PS C:\\...\\workspace> '
命令后: chunks=3 total_bytes=106
  seq=8  eos=False repr='\x1b[?25l'
  seq=9  eos=False repr='\x1b[93mecho \x1b[37msoxu-308\r\n\x1b[?25h'
  seq=10 eos=False repr='\x1b[msoxu-308\r\nPS C:\\...\\workspace> '
```

同一二进制、同一个泵、同一份 `write_pty` 路径：唯一变化的输入是「有没有回答 CPR」。
这排除了 Issue 排查方向里「首次 read 后提前 break / 把 Ok(0) 当成数据 / 只有首片被 emit /
需要特定订阅」等假设——`run_pump` 的循环在首片之后本来就阻塞在第二次 `read`，而管道里
确实再没有第二个字节。

### 2.2 查询只在会话建立时出现一次

同一会话内连续 5 条命令、`ResizePty 100x30`、`cls` 全程自动应答，应答次数恒为 **1**：

```text
[启动轮 0] 检测到 ESC[6n -> 应答 ESC[1;1R
...
== 总应答次数 1 ==
```

即：CPR 是会话握手的一部分（ConPTY 需要在开始渲染前校准宿主光标），启动时光标就在
`1;1`，因此应答值与真实位置一致；resize 之后 ConPTY 自己用绝对定位重绘
（`\x1b[?25l\x1b[8;30;100t\x1b[HWindows PowerShell 5.1...`），不会再次索要位置。

## 3. 根因定位

| 位置 | 事实 |
|---|---|
| `crates/soxu-daemon/src/pty/session.rs` `run_pump` | 循环为「读到数据 → 解码 → 分片下发」，`Ok(0)`/错误才退出；首片之后阻塞在第二次 `read`，属正常等待，不是提前返回。 |
| `crates/soxu-daemon/src/pty/backend.rs` `PortablePtyBackend::spawn` | `master.try_clone_reader()` 克隆输出读端、`take_writer()` 取走输入写端；`portable-pty 0.9.0` 的 ConPTY 实现在 `src/win/conpty.rs` 用 `DuplicateHandle` 复制同一匿名管道，读写通路本身没有问题。 |
| `crates/soxu-daemon/src/pty/session.rs` `emit_output` | 每批输出整体按 `PTY_OUTPUT_CHUNK_MAX_BYTES` 切片，`sequence` 由原子量从 0 起递增；首片不是被截断的产物，而是「本批只有 4 字节」。 |
| `crates/soxu-daemon/src/pty/**` 全模块 | 修复前没有任何代码识别或应答 `ESC[6n`：daemon 只当输出中继，从不扮演「宿主终端」。 |

关键判据：`ESC[6n`（Device Status Report / Cursor Position Report）在 ConPTY 语义里是
**宿主终端**的责任，不是子进程的输出内容；纯 HTTP 客户端与 GPUI/PWA 渲染器都不回应它
（本仓 `crates/soxu-desktop`、`apps/mobile-web` 均无 CPR 实现），因此应答只能落在 daemon。

## 4. 修复方式（最小改动）

只改 `crates/soxu-daemon/src/pty/session.rs`：

1. 新增 `CursorTracker`（`session.rs:607`）：跨读窗口的有状态机，识别 `ESC[6n`（含 `ESC[?6n`）
   并维护 1-based `(row, col)`。跟踪范围限定为这些输出里真实出现的序列：可打印字符、
   `CR`/`LF`/`BS`/`TAB`、CSI `H`/`f`、CSI `A`~`D`、CSI `2J`/`3J`。CSI 参数有 16 字节上限，
   异常流不会让它无界增长。
2. `run_pump`（`session.rs:509`）：每批解码后的文本先过一遍跟踪器，识别到查询就立刻应答，
   然后照旧下发**同一批原始文本**。顺序固定为「先按已到达输出更新位置、识别到查询即回报、
   再转发」。
3. 新增 `PtySession::reply_cursor_position`（`session.rs:387`）：把 `ESC[{row};{col}R` 写回输入
   写端，位置按会话当前栅格钳制（行号只增不减，钳到高度等价于终端滚动后贴底）。
   写失败只记 `debug`：应答是宿主职责，但一次写失败不得打断输出泵，也不得把已成立的
   会话语义改写成失败。

### 4.1 明确不做的事

- 不改协议：`PtyEvent` / `PtyOutputChunk` / RPC 形状零变化，`soxu-protocol` 未触碰。
- 不改桌面端与 PWA：客户端不需要（也不应该）再代答 DSR。
- 不改输出内容：`ESC[6n` 仍原样出现在分片流里，客户端渲染行为不变（渲染器会忽略未知 CSI）。
- 不改 `PTY_PUMP_JOIN_GRACE`（仍 5s）、`PTY_PUMP_REAP_GRACE`（仍 2s）、
  `PTY_IDLE_TIMEOUT`（仍 900s）、`PTY_TOMBSTONE_TTL`（仍 300s）、容量上限（仍 8）。
- 不动读端的阻塞语义：**没有**引入可取消读、detach 或「等不到 EOF 就当成功」。

## 5. 不变量（修复前后一致）

- 空闲回收、终态墓碑、终态即拒写、容量原子预留：代码路径未变。
- 有界 join：`shutdown(grace)` 仍按 `PTY_PUMP_JOIN_GRACE` 汇总 `confirmed` / `unconfirmed`，
  未收敛的会话仍进 `unconfirmed`（`#245`）；回收器仍在 `PTY_PUMP_REAP_GRACE` 内逐个
  `join`，超时只记 `timed_out` 并 detach（`L-027`）。本次未放宽任何窗口。
- 输出分片契约：`sequence` 仍从 0 起严格递增、只在流结束时补一个 `end_of_stream` 终结片。
- 泵线程仍不在自己身上 `join`：应答只写输入侧，不触碰句柄所有权。

## 6. 验证证据（修后）

### 6.1 纯 HTTP 复现（修后，客户端零 DSR 写入）

```text
== 2) 等 3 秒后读取 open 之后的输出 ==
open 后: chunks=7 total_bytes=323        # 含 shell 横幅与提示符
  seq=0 eos=False bytes=4   repr='\x1b[6n'                     # 查询本身仍转发
  seq=1 eos=False bytes=87  repr='\x1b[?9001h\x1b[?1004h\x1b[m\x1b]0;...\x1b[?25h'
  seq=2 eos=False bytes=62  repr='Windows PowerShell 5.1\r\n版权所有 (C) Microsoft Corporation。保留所有权利。'
  seq=3 eos=False bytes=18  repr='\x1b[?25l\x1b[4;1H\x1b[?25h'
  seq=4 eos=False bytes=91  repr='\x1b[38;5;10m[npm-mirrors] session mirrors set ...'
  seq=5 eos=False bytes=5   repr='\x1b[m\r\n'
  seq=6 eos=False bytes=56  repr='PS C:\\...\\workspace> '
== 3) write_pty "echo soxu-308\r" -> accepted_bytes=14 ==
write 后: chunks=4 total_bytes=106
  seq=7  eos=False bytes=6  repr='\x1b[?25l'
  seq=8  eos=False bytes=29 repr='\x1b[93mecho \x1b[37msoxu-308\x1b[?25h'   # 回显
  seq=9  eos=False bytes=15 repr='\x1b[m\r\nsoxu-308\r\n'                   # 输出
  seq=10 eos=False bytes=56 repr='PS C:\\...\\workspace> '                 # 新提示符
```

验收对照：`open_pty` 后收到提示符类分片（≥1）；`write_pty` 后收到回显与输出且分片数 4（≥2）、
`sequence` 0→10 严格递增；关闭会话后 shell 进程消失（见 6.3）。

### 6.2 旧测试里的「客户端代答 DSR」必须移除（实测）

修复前，`tests/pty_lifecycle.rs` / `tests/daemon_job.rs` 都在敲命令前先写一次 `ESC[1;1R`。
修复后再这么写会变成脏输入：PSReadLine 正在正常读行，被这 6 字节吞掉了命令首字母：

```text
[命令后] ['\x1b[?25l', '\x1b[6;55H> \x1b[93mrite-Output ...',   # 首字母 W 被吃掉
          '\x1b[m\x1b[38;5;9mrite-Output : 无法将“rite-Output”项识别为 cmdlet ...']
```

因此两个用例改为**等提示符自动到达**，把「泵自己应答了 CPR」变成断言的一部分。

### 6.3 测试

- 新增单元测试（`crates/soxu-daemon/src/pty/session.rs::tests`，4 条）：
  `cursor_query_is_recognised_with_current_position`、
  `cursor_query_split_across_batches_is_not_lost`（`ESC` / `[6` / `n` 分三批到达）、
  `cursor_tracker_follows_common_moves`、`cursor_tracker_counts_backspace_and_tab`。
- 新增集成测试（`crates/soxu-daemon/tests/pty_lifecycle.rs`）：
  `windows_pump_answers_conpty_cursor_query_without_client_reply` —— 真实 ConPTY，
  客户端一个字节都不写，主判据是**结构性证据**（分片数 ≥2 且总字节数大于单条 `ESC[6n`），
  不绑定任何 shell 的提示符文本；键入后只要出现**回显或输出任一**即通过。
- **CI 慢机实测（run 46761504290，Windows runner）**：shell = `powershell.exe`，提示符
  已在第 5 片到达（`PS C:\Users\runneradmin\...>`），但键入后 10s 内只收到逐字重绘的
  回显（seq 6..10，共 11 片 / 503 字节），命令输出尚未落地；而本机同一条断言 0.88s 完成。
  因此：①写入序列不是原因（本机 `\r` 在 PowerShell 与 cmd 上都能执行）；
  ②计数「回显+输出」会受行编辑器上色影响；③CI 慢机是实测事实。
  结论：命令阶段上限 20s、整条用例硬预算 45s（各阶段仍严格有界，close/shutdown 仍在自己窗口内收尾）。
  标记用纯字母数字 `SOXUECHO323`，避免按 token 上色时被切开；「命令真的被执行」由
  `windows_shutdown_leaves_no_pty_child_process` 用真实 pid 强断言（同一文件、CI 已绿）。
- **诊断内建**：失败时 panic 信息里带受控 shell 绝对路径、`size`（列×行）、
  全部分片的 `(sequence, bytes, eos)` 与首 80 字符可打印预览（控制字符转义），
  这套诊断已在 CI 日志里实际用上，直接定位到「回显已到、输出未到」。
- **按实际 shell 分流**：首版把 `PS ` 当硬断言，在 Windows CI runner 上因 shell 解析差异
  误报；现在提示符语义仅在 `shell_is_powershell()` 为真时追加；
  `windows_shutdown_leaves_no_pty_child_process` 需要 `$PID` 自报，非 PowerShell 时
  打印原因并提前返回（不 `#[ignore]`、不放宽 grace）。本地已用
  `SOXU_PTY_SHELL=C:\Windows\System32\cmd.exe` 实跑非 PowerShell 分支，用例通过并打印
  `受控 shell = C:\Windows\System32\cmd.exe（powershell=false）`。
- 加固既有真机用例：`windows_shutdown_leaves_no_pty_child_process`（移除客户端 DSR 代答）、
  `tests/daemon_job.rs::hard_killed_daemon_leaves_no_observable_pty_descendant`（改为等提示符）。

## 7. 未覆盖边界

- **CPR 位置是近似值**：跟踪器不实现完整 VT（宽字符按一列计、`ESC ( B` 之类会让位置滞后）。
  实测 ConPTY 只在会话建立时问一次、且那时位置就是 `1;1`，因此影响面被限定在「应用程序
  自己主动查询光标位置」的场景。
- **Unix 未真机验证**：本次只在 Windows 真机运行。`CursorTracker` 与应答逻辑是平台无关的
  纯 Rust（不新增 `cfg` 分支，也不触碰 `#[cfg(unix)]` 路径），但本机无法完成交叉编译验证：
  `cargo check -p soxu-daemon --all-targets --target x86_64-unknown-linux-gnu --locked`
  在依赖的 C 构建脚本（`libsqlite3-sys` / `ring`）处失败，原始报错：
  `error occurred in cc-rs: failed to find tool "x86_64-linux-gnu-gcc": program not found`——
  这是本机缺 Linux 交叉 C 工具链，与本次改动无关。Linux 编译与行为验证留给 PR 的 CI。
- **读端仍不可取消**：`docs/dev/conpty-read-cancellation-plan.md` 的取消方案未落地，本次也没有
  触碰；Windows ConPTY 在子进程退出后不保证 EOF 的既有边界仍然存在（`unconfirmed` /
  `timed_out` 口径不变）。
- **渲染层未改**：GPUI 桌面端与 PWA 的终端渲染本次未改动，故「桌面端截图取证」需在合入后
  由实机复核（Issue #323 验收第 2 条）。
