# soxu-daemon 命令行参数与端口安全默认（Soxu #329）

## 0. 结论速览

| 验收项 | 结果 | 证据位置 |
| --- | --- | --- |
| `--listen <addr>` / `--data-dir <path>` / `--help` / `--version` | 通过（手写 std 解析，零新增依赖） | §2、§6 |
| 未知参数 → 打印用法并非零退出（`2`） | 通过（`--bogus`、裸位置参数、`--listenx=1` 全部拒绝） | §2、§7.2 |
| 优先级：命令行 > 环境变量 > 内建默认 | 通过（`--listen` 压过 `SOXU_LISTEN`；`--data-dir` 压过 `SOXU_DATA_DIR`） | §3、§7.3 |
| `--listen 127.0.0.1:0` 随机端口 + 打印实际地址 | 通过（`soxu-daemon listening on http://127.0.0.1:50711`，单行可解析） | §4、§7.3 |
| `--help` 退出 0 且**不绑定任何端口** | 通过（存活期间逐轮探测 + 退出后再探测，均无监听） | §7.1 |
| 端口冲突给可执行提示 | 通过（退出码 1 + 三段式文案；**修复了默认配置下的静默退出**） | §5、§7.4 |
| 不传参 = 旧行为；`SOXU_LISTEN`/`SOXU_DATA_DIR` 用法回归 | 通过（纯函数断言默认 `127.0.0.1:7698` + 端到端跑通环境变量路径） | §3、§7.5 |
| 门禁 | `fmt` / `clippy -D warnings` / `cargo test -p soxu-daemon`（全量）/ `check-all` 全绿 | §7.7 |

## 1. 事故与根因（两处，第二处是本任务实测发现）

`#309` 取证时执行 `soxu-daemon.exe --help`，二进制忽略该参数、按默认地址启动，占用了用户生产端口
`127.0.0.1:7698`（实测 PID 49356）。

**根因一（已知）**：`crates/soxu-daemon/src/main.rs` 的 `main()` 完全没有参数解析，`--listen` /
`--help` 等任何输入都被丢弃，随后 `SOXU_LISTEN` 或内建默认 `127.0.0.1:7698` 直接进入 bind。

**根因二（本次实测发现，且必须先修掉）**：兜底 Job 带 `KILL_ON_JOB_CLOSE`，句柄作为 `main` 的局部变量
存活；一旦 `main` 提前返回（`?` 传播任何启动错误），句柄在返回运行时**之前**被 drop，内核立刻终止本进程。
实测结果：端口冲突时退出码 `0`、stderr 为空、stdout 只剩「兜底 Job 已就绪」，进程静默消失。

也就是说：**只补参数和错误文案是不够的**——在默认配置（`SOXU_TREE_DAEMON_JOB` 未关闭）下，端口冲突
提示根本到不了用户面前，退出码还会骗过任何 `if errorlevel` 检查。修法见 §6：句柄必须活到进程真正终止
（进程退出时内核自会关闭句柄并触发同一弱杀语义，因此刻意不在进程内 drop），并在集成测试里用
「退出码必须为 1」把它钉住。

## 2. 参数矩阵

| 形态 | 取值 | 行为 | 退出码 |
| --- | --- | --- | --- |
| （无参数） | — | 沿用 `SOXU_LISTEN` / `SOXU_DATA_DIR`，都没有则 `127.0.0.1:7698` + `~/.soxu` | 常驻 |
| `--listen <addr>` | 非空字符串（`host:port`，端口 `0` = 系统随机） | 覆盖 `SOXU_LISTEN` | 常驻 |
| `--listen=<addr>` | 同上 | 等价内联写法 | 常驻 |
| `--data-dir <path>` | 非空路径 | 覆盖 `SOXU_DATA_DIR` | 常驻 |
| `--data-dir=<path>` | 同上 | 等价内联写法 | 常驻 |
| `-h` / `--help` | — | 打印用法到 stdout，**不读环境变量、不 bind、不初始化任何服务** | `0` |
| `-V` / `--version` | — | 打印 `soxu-daemon <CARGO_PKG_VERSION>` 单行 | `0` |
| 未知开关（`--bogus`） | — | 打印「未知参数 + 影响范围 + 建议处理」与用法到 stderr | `2` |
| 裸位置参数（`127.0.0.1:18700`） | — | 同上（**不允许**「猜用户想传地址」） | `2` |
| 变形开关（`--listenx=1`） | — | 同上（只有已知开关的内联形式才被识别） | `2` |
| 漏取值（`--listen` 结尾，或后面紧跟 `--xxx`） | — | 报「缺少取值」+ 用法（不会把 `--help` 吞成监听地址） | `2` |
| 空取值（`--listen=` / `--data-dir "  "`） | — | 报「取值不能为空」+ 用法 | `2` |
| 重复声明 | — | 最后一次显式声明生效 | 常驻 |

实现约束：只用 `std` 手写解析，**不新增依赖**，不动根 `Cargo.toml`、不改协议/桌面端/PWA。

## 3. 取值优先级

```text
监听地址：--listen      > SOXU_LISTEN > 127.0.0.1:7698（内建默认）
数据目录：--data-dir    > SOXU_DATA_DIR > ~/.soxu（USERPROFILE/HOME 兜底）
```

- 空白串与空串一律视为「未设置」（否则会 bind 一个空地址）；`--help` 与文档都写明该优先级。
- 纯函数内核 `resolve_listen_in` / `resolve_data_dir_in` 接受注入的「环境值」与「家目录」，因此优先级可以
  在单测里断言，不必修改进程全局环境（避免并行用例互相串扰）。
- 数据目录默认语义**未被改动**：仍是 `~/.soxu`，仍由 `lock_data_dir` 生成 `daemon.lock` 做目录级独占。

## 4. 随机端口与「实际地址」报告契约

- `--listen 127.0.0.1:0` 交给系统分配端口；配置里的 `0` 启动后已无意义，因此实际地址由启动方**上报**。
- 契约：**单行、固定前缀、写在 stdout**（不依赖日志级别，不被 `RUST_LOG` 过滤）：

  ```text
  soxu-daemon listening on http://127.0.0.1:50711
  ```

- 同一事实另有一条结构化 tracing 记录：`Soxu daemon started address=... endpoint=... magpie_detected=... fingerprint=...`。
- 解析规则（脚本/测试共用）：取以 `soxu-daemon listening on ` 开头的行，去掉前缀与 `http://` 后用标准
  `SocketAddr` 解析。`--help` 正文里虽然以示例形式引用了该格式，但那种行不以该前缀开头，不会被误解析
  （集成测试用「必须没有任何一行构成有效报告」而不是「字串不出现」来断言，正是为此）。
- 绑定失败时**不会**输出该行，因此「有报告行」等价于「服务确实开始监听」。

## 5. 端口冲突提示

沿用项目 `ActionableError` 的「摘要（影响范围；建议处理）」三段式，只记一条 `anyhow` 错误：

```text
Error: 无法在 `127.0.0.1:18700` 上监听：地址已被占用（影响范围：守护进程未启动，桌面端与移动端都连不上；
建议处理：用 `soxu-daemon --listen 127.0.0.1:0` 让系统分配空闲端口或换一个端口，或先停掉占用 18700 的旧实例
——Windows 可先 `Get-NetTCPConnection -LocalPort 18700 -State Listen` 查 PID，再 `Stop-Process -Id <PID>`）
```

- 只对 `ErrorKind::AddrInUse` 用该文案；其它 bind 错误（地址格式错误等）走另一条带地址的上下文错误，
  同样给出 `--listen 127.0.0.1:0` 的兜底建议。
- **不做「自动换端口」降级**：静默改端口同样会让用户以为服务在自己指定的地址上，属于本 Issue 要消灭的
  同一类失败。
- 退出码 `1`（运行时错误），与用法错误的 `2` 区分，且两种情况都不再被兜底 Job 吞掉。

## 6. 实现与测试落点

| 文件 | 变更 |
| --- | --- |
| `crates/soxu-daemon/src/main.rs` | 新增 `USAGE` / `CliOptions` / `Invocation` / `CliError` / `parse_args` / `resolve_listen(_in)` / `resolve_data_dir(_in)` / `bind_listener`；`--help`/`--version` 在任何副作用之前返回；实际地址单行上报；兜底 Job 句柄改为「进程内不关闭」；6 个纯函数单测 |
| `crates/soxu-daemon/tests/cli_args.rs` | 新建 6 个真实二进制端到端用例（`--help` 不监听、未知参数非零退出、随机端口+`--data-dir`、端口冲突、环境变量回归、`--version`） |
| `docs/dev/daemon-cli-2026-12-02.md` | 本文档 |

测试设计要点（可复现性）：

- 所有用例都给被测进程显式 `SOXU_LISTEN`，即使二进制忽略参数也只会落到**用例自己的临时端口**，绝不碰 7698；
  「没有监听」的断言同样只探测用例自己选的端口；数据目录一律 `TempDir`，进程退出后回收。
- 兜底 Job 显式设为生产默认值 `on`：正是它带 `KILL_ON_JOB_CLOSE`，把启动失败变成静默退出的路径必须被覆盖，
  否则回归会漏。
- 端口冲突用例由用例自己占住端口（`std::net::TcpListener` + 其它平台等价物），不连接、不依赖任何用户实例。

## 7. 验收原始命令与输出

环境：mise 锁定 Rust `1.99.1` / Node `26.13.1` / pnpm `12.21.0` / Python `3.13.17`；
`CARGO_TARGET_DIR=D:/soxu-build/329-daemon-cli`；构建走 `scripts/cargo-slot.ps1` + `--jobs 2`。
被测二进制：`D:/soxu-build/329-daemon-cli/debug/soxu-daemon.exe`。

### 7.1 `--help`：用法 + 退出 0 + 不绑定端口

```powershell
Start-Process -FilePath $exe -ArgumentList '--help' -Wait -PassThru -NoNewWindow `
  -Environment @{ SOXU_LISTEN = '127.0.0.1:18799'; SOXU_DATA_DIR = "$root\help-data" } `
  -RedirectStandardOutput $root\help.out -RedirectStandardError $root\help.err
Get-NetTCPConnection -LocalPort 18799 -State Listen   # 应为空
Get-NetTCPConnection -LocalPort 7698  -State Listen   # 应为空
```

输出：

```text
exit=0 stdout_lines=27 stderr_bytes=0
用法:
  soxu-daemon [--listen <地址>] [--data-dir <目录>]
  soxu-daemon --help | --version
18799 监听数 = 0
7698  监听数 = 0
```

（显式把 `SOXU_LISTEN` 指向探针端口 18799：旧行为下 `--help` 被忽略会真的去监听它，此处为 0。）

### 7.2 `--bogus`：用法 + 非零退出

```powershell
Start-Process -FilePath $exe -ArgumentList '--bogus' -Wait -PassThru -NoNewWindow `
  -RedirectStandardOutput $root\bogus.out -RedirectStandardError $root\bogus.err
```

输出：

```text
exit=2
soxu-daemon: 未知参数 `--bogus`（影响范围：守护进程未启动，桌面端与移动端都连不上；建议处理：用 `soxu-daemon --help` 查看支持的参数，端口冲突请显式传 `--listen <地址>`）

stderr 含「用法:」行数 = 1
18799 监听数 = 0
```

### 7.3 `--listen 127.0.0.1:0` + 独立 `--data-dir`

```powershell
Start-Process -FilePath $exe -ArgumentList @('--listen','127.0.0.1:0','--data-dir',$data3) -PassThru -NoNewWindow `
  -Environment @{ SOXU_LISTEN = '127.0.0.1:18799'; SOXU_DATA_DIR = "$root\env3-data" } `
  -RedirectStandardOutput $root\rand.out -RedirectStandardError $root\rand.err
```

输出：

```text
报告行：soxu-daemon listening on http://127.0.0.1:50711
解析端口：50711
TCP 可连接：True
数据目录内容：git, daemon.lock, soxu-daemon.db, soxu-daemon.db-shm, soxu-daemon.db-wal
环境变量数据目录内容数（必须 0）：0
7698 监听数（必须 0）：0
```

（命令行地址压过 `SOXU_LISTEN=127.0.0.1:18799`，命令行目录压过 `SOXU_DATA_DIR`。）

### 7.4 端口冲突：可执行错误 + 退出码 1

```powershell
$squat = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 18700); $squat.Start()
Start-Process -FilePath $exe -ArgumentList @('--listen','127.0.0.1:18700','--data-dir',$data4) -Wait -PassThru -NoNewWindow `
  -RedirectStandardOutput $root\conflict.out -RedirectStandardError $root\conflict.err
```

输出：

```text
exit=1
Error: 无法在 `127.0.0.1:18700` 上监听：地址已被占用（影响范围：守护进程未启动，桌面端与移动端都连不上；
建议处理：用 `soxu-daemon --listen 127.0.0.1:0` 让系统分配空闲端口或换一个端口，或先停掉占用 18700 的旧实例
——Windows 可先 `Get-NetTCPConnection -LocalPort 18700 -State Listen` 查 PID，再 `Stop-Process -Id <PID>`）
```

修复前同一场景（兜底 Job 默认开启）：`exit=0`、stderr 为空——该差异是本 PR 的次生缺陷修复证据。

### 7.5 不传参数 + 仅环境变量（旧行为回归）

```powershell
$env:SOXU_LISTEN = '127.0.0.1:18700'; $env:SOXU_DATA_DIR = $data5
Start-Process -FilePath $exe -PassThru -NoNewWindow -RedirectStandardOutput $root\env.out
```

输出：

```text
报告行：soxu-daemon listening on http://127.0.0.1:18700
data5 内容：git, daemon.lock, soxu-daemon.db, soxu-daemon.db-shm, soxu-daemon.db-wal
7698 监听数（必须 0）：0
```

（用 18700 代替 7698 做人工验证：既不占用用户生产端口，也不连接任何用户实例。）

### 7.6 自动化用例（覆盖上述全部条目）

```powershell
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo test -p soxu-daemon --locked --jobs 2 --test cli_args"
```

```text
running 6 tests
test environment_variables_still_configure_listen_and_data_dir ... ok
test occupied_port_reports_actionable_error ... ok
test random_port_reports_actual_address_and_cli_data_dir_wins ... ok
test help_prints_usage_exits_zero_and_never_listens ... ok
test unknown_argument_prints_usage_and_exits_nonzero ... ok
test version_prints_single_line_and_exits_zero ... ok
test result: ok. 6 passed; 0 failed; 0 ignored
```

### 7.7 门禁

```powershell
cargo fmt --all -- --check
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo clippy -p soxu-daemon --all-targets --locked --jobs 2 -- -D warnings"
pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo test -p soxu-daemon --locked --jobs 2"
pwsh -NoProfile -File scripts/check-all.ps1
```

```text
cargo test -p soxu-daemon（全量）：
  lib 67 passed / main 6 passed / cli_args 6 / compare_checkpoints 8 / daemon_job 2 /
  domain_wiring 14（1 ignored）/ native_assets 6 / pty_lifecycle 21（1 ignored）/ retention 16 /
  rpc_ws_e2e 21（3 ignored）/ schedules 22 / scripts_pty 24（7 ignored）/ workspace_diff 6 /
  worktree_lifecycle 3 —— 0 failed
```

## 8. 未覆盖边界（如实声明）

- **`0` 端口与「真随机」**：只保证把 `0` 交给系统并如实上报结果，不保证「每次不同」，也不做端口预留。
- **默认 `127.0.0.1:7698` 的人工验活**：为避免再次占用用户生产端口，人工验证一律用 `18700` / `:0`；
  默认值本身由纯函数单测断言，未做真启动取证。
- **非回环地址的鉴权行为**：`require_auth_for_all` 语义未改动，本 PR 未新增该路径的端到端用例（`--help`
  中已写明「绑定非回环地址时全部请求必须携带 Bearer 令牌」）。
- **域名形式地址**：`--listen localhost:7698` 仍交给 `bind` 的 `ToSocketAddrs` 解析（与改动前一致），
  本 PR 不收紧为仅接受字面 `SocketAddr`，以免破坏既有环境变量用法。
- **Windows 之外的兜底 Job 语义**：非 Windows 无 Job Object，`main` 里对应的分支保持空操作，行为不变。
- **桌面端/CLI 调用方**：本 PR 不改 `soxu-desktop` 与 `soxu-cli`；新增的 stdout 报告行只做追加，不改变
  既有 `address=...` 日志字段。
- **AOCI 认知收尾**：`aoci.txt` / `.aoci/**` 不在本 Issue 的 Owned Paths 内，未做索引维护。
