# 真实 Daemon 连接的桌面工作台预览

本文件描述 `#264` 交付的**真实预览**：一条命令同时拉起真实 `soxu-daemon` 与真实 PWA
产物（`apps/mobile-web/dist`），页面里的一切连接状态、事件游标、会话与增量事件都来自
守护进程。

它与 [`desktop-preview.md`](desktop-preview.md) 的静态预览是**两件事**，不可互相冒名：

| | `preview:desktop`（#242 静态预览） | `preview:real`（#264 真实预览） |
| :--- | :--- | :--- |
| 页面 | 单文件 `desktop.html`（`DesktopWorkbench` 设计稿） | 真实 PWA（`src/main.tsx`） |
| 数据 | `src/desktop/preview-data.ts` 的 Mock | 真实 daemon 快照 + WS 增量事件 |
| 连接 | 无 HTTP、无 WebSocket | 真实配对 + `ws://…/ws` 握手 |
| 端口 | `127.0.0.1:4176` | `127.0.0.1:4177`（代理）+ `127.0.0.1:7698`（守护进程） |
| 用途 | 审阅桌面布局/令牌/交互骨架 | 验证真实链路与真实渲染 |

## 1. 前置条件

| 项 | 要求 | 说明 |
| :--- | :--- | :--- |
| Node / pnpm | `26.13.1` / `12.21.0`（`mise.toml` 锁定） | 脚本零新增依赖，只用 Node 内置模块 |
| 前端产物 | `apps/mobile-web/dist/index.html` | `pnpm --dir apps/mobile-web run build`（只构建前端，**不触发 Rust 编译**） |
| 守护进程产物 | `soxu-daemon` 可执行文件 | 默认探测 `$CARGO_TARGET_DIR/{debug,release}` 与 `<repo>/target/{debug,release}`；也可 `--daemon` 显式指定。**本脚本不代为编译** |
| 浏览器（仅验收） | Edge 或 Chromium | `verify:real-preview` 使用；可 `--edge` 指定 |

首次在本工作树准备：

```powershell
pwsh -NoProfile -File scripts/setup-worktree.ps1          # 信任 mise / 启用 hooks
pnpm --dir apps/mobile-web install --frozen-lockfile
pnpm --dir apps/mobile-web run build                      # 产出 dist/
```

## 2. 启动与停止

```powershell
# 复用已有 daemon 产物（本机实测路径示例，按实际产物替换）
pnpm --dir apps/mobile-web run preview:real -- --daemon <soxu-daemon 可执行文件>
# 产物已在默认探测路径时，可省略 --daemon：
pnpm --dir apps/mobile-web run preview:real
```

启动后终端会打印预览地址、守护进程地址与 PID、产物与二进制信息，以及一个 **6 位配对码**：

```text
✓ Soxu 真实守护进程预览已启动
  预览地址:   http://127.0.0.1:4177/
  守护进程:   http://127.0.0.1:7698（PID …）
  ➜ 6 位配对码: 123456（300s 后过期）
```

- **默认回环 URL**：<http://127.0.0.1:4177/>
- **停止**：`Ctrl+C`。脚本关闭预览监听、终止守护进程并复核两个端口都已释放。
- **配对码过期**：刷新 <http://127.0.0.1:4177/__preview/pairing> 取新码（JSON）。

### 常用选项

```text
-p, --port <端口>           预览端口，默认 4177
    --daemon-port <端口>    守护进程端口，默认 7698
    --daemon <可执行文件>   指定 soxu-daemon
    --root <目录>           PWA 产物目录，默认 apps/mobile-web/dist
    --work-dir <目录>       数据与日志父目录，默认系统临时目录（仓库外）
    --data-dir <目录>       复用指定数据目录（保留已配对设备与会话）
```

环境变量：`SOXU_PREVIEW_PORT`、`SOXU_PREVIEW_HOST`、`SOXU_PREVIEW_ROOT`、
`SOXU_PREVIEW_DAEMON_PORT`、`SOXU_DAEMON_BIN`、`SOXU_PREVIEW_WORK_DIR`、`SOXU_PREVIEW_DATA_DIR`。

## 3. 配对步骤（真实配对）

1. 打开 <http://127.0.0.1:4177/>，页面是 PWA 的配对引导页；
2. 「守护服务地址」已默认填成 `http://127.0.0.1:4177`（同源代理入口，**不要**改成 7698）；
3. 输入终端打印的 6 位配对码，点「验证指纹并上线」；
4. 按钮变为「守护服务已连接」引导态后，页面显示真实事件游标（`游标 #N`）。

配对成功后凭据只写在浏览器 `localStorage`；本预览的日志与证据**不记录 Bearer 令牌**。

**为什么不能直接打开 `127.0.0.1:7698`**：守护进程会用 `rust-embed` 伺服它**编译期内嵌**的
PWA 产物；本工作树的 `dist/` 是刚构建的，二者资源哈希不同。要预览**本工作树**的界面，
就必须由预览服务伺服 `dist/` 并把协议请求转发给守护进程。

## 4. 架构：同源代理（为什么需要它）

```text
浏览器 ──http──> 127.0.0.1:4177（静态 dist/ + /api、/ws 反向代理）──> 127.0.0.1:7698（真实 soxu-daemon）
        └––ws––––––––––––––––––––––––––––––––––––––––––––––––––––––┘
```

- 守护进程的 `local_origin_allowed`（`crates/soxu-daemon/src/server.rs`）要求
  `Host` 与 `Origin` 一致且是回环；`/api/rpc` 也不返回任何 CORS 响应头。跨源直连必被拒，
  因此必须同源转发。
- 代理**原样保留** `Host` 与 `Origin`，剔除 `connection` 等逐跳头，然后纯字节转发：
  不解析、不注入、不改写任何协议报文；令牌与 Bearer 凭据只在浏览器与守护进程之间。
- 预览服务自身提供两个只读辅助端点（不进入守护进程、不返回长期凭据）：
  - `GET /__preview/pairing`：现取一个 6 位配对码；
  - `GET /__preview/status`：预览地址、守护进程地址/产物、`/api/health` 结果。

参考取舍（复用参考项目既有认知，未重建其索引）：

- paseo `docs/ad-hoc-daemon-testing.md`：临时 home + 回环监听 + 显式 close/清理的 ad-hoc
  守护进程实验形态 → 本实现采「临时数据目录 + 回环 + 显式 teardown + 端口释放复核」；
  其 `listen: 127.0.0.1:0`（系统选端口）适用于自动化测试，**不适用**于给人反复打开的
  预览入口（需要稳定 URL），故改为固定端口 + 启动前探测 + 占用即失败。
- paseo `SECURITY.md` / `docs/architecture.md`：默认只监听回环、本机可达进程即可控 →
  本实现不提供任何对外暴露开关，恒绑 `127.0.0.1`。
- 参考项目 codeg（桌面/会话预览）与 padu（GPUI 预览与窗口结构）的界面层认知本次**未套用**：
  `apps/mobile-web/src/**` 在本任务中冻结，界面不受影响，故不引入其类型体系或布局做法。

## 5. 失败行为（刻意设计）

| 情形 | 行为 | 退出码 |
| :--- | :--- | :--- |
| `dist/index.html` 不存在 | 打印 `pnpm … run build` 指引后退出，**不静默构建** | 1 |
| 找不到 `soxu-daemon` 产物 | 列出已查找路径 + 编译命令（需批准）+ `--daemon` 用法后退出 | 1 |
| 预览端口 / 守护端口被占用 | 打印被占地址与显式换端口示例后退出，**不自动换端口** | 1 |
| 端口取值非法 / 未知参数 / 缺取值 | 打印用法后退出 | 2 |
| `--host` 非回环 | 拒绝启动（只允许 `127.0.0.1` / `localhost` / `::1`） | 1 |
| 守护进程 20s 内未就绪 | 打印 `daemon.stderr.log` / `daemon.stdout.log` 尾部后退出；**先终止已起的守护进程** | 1 |
| 启动后任一步失败（配对码申请 / 监听 `EADDRINUSE` / 其他异常） | 统一收敛：关监听 → 终止守护进程 → 复核两个端口，再把收敛结果与原始错误一起抛出 | 1 |
| 验收时 CDP 不可用 | 抛降级错误并**先走 finally**（关浏览器、CDP、预览栈与守护进程），再以退出码 2 结束 | 2 |
| `Ctrl+C` / `SIGINT` / `SIGTERM` / `SIGBREAK` | 关监听、终止守护进程、复核端口释放后退出 | 0 |
| 验收脚本无浏览器 / 浏览器路径非法 | 明确降级说明后退出（不伪装通过） | 2 |

## 6. 可复现验收

```powershell
pnpm --dir apps/mobile-web run verify:real-preview -- `
  --daemon <soxu-daemon 可执行文件> `
  --out <仓库外目录>/soxu-264-evidence
```

脚本自行启停守护进程与预览栈，一次运行完成：

1. **真实配对**：在配对页面真实点击输入框、键入 6 位码、真实点击按钮；从 CDP 网络层取回
   `/api/rpc` 的 `claim_pairing` 响应体，断言 `pairing_claimed` 与 `device_id`；
2. **WS 握手**：断言 `Network.webSocketCreated` 为 `ws://127.0.0.1:4177/ws?token=…`（令牌脱敏）、
   握手响应 `101`、首帧 `ServerHello`（`protocol_version` / `daemon_fingerprint` / 快照计数）；
3. **真实增量事件**：用已配对设备的 Bearer 从 Node 侧调用 `update_preferences`（改
   `timestampFormat`，无视觉副作用），断言浏览器 WS 真的收到 `preferences_changed` 帧；
4. **三视口**：`1440×900` / `1024×768` / `390×844`，**配对页与已认证页各一张截图**，
   记录 `overflowX` 与关键区域可见性；
5. **无 Mock 断言**：页面文本不得出现 `preview-data.ts` 的演示标记（`~/projects/Soxu`、
   `gemini-4-carbon` 等）；
6. **工作集采样**：daemon / node / 浏览器三个 PID 各三次（附采样命令与时间点）；
7. **停栈复核**：两个端口均释放、停后 `fetch` 失败、守护进程退出情况。

证据只写 `--out`（默认系统临时目录）：`evidence.json` + 6 张 PNG，**不进入仓库**。

#### 有真实会话的数据目录（`#269` 补充）

默认验收跑在全新临时数据目录上，快照里没有项目/工作树/会话，页面只能呈现零会话引导态。要验收
「至少一条会话在列表/时间线可见」，先用只读 CLI 在临时守护进程上建一条真实快速对话，再用
`--data-dir` 复用同一目录：

```powershell
# 临时守护进程（独立端口）+ 真实快速对话
$env:SOXU_LISTEN = "127.0.0.1:7699"
$env:SOXU_DATA_DIR = Join-Path $env:TEMP "soxu-269-preview-data"
<soxu-daemon 可执行文件> &
<主检出>\target\debug\soxu.exe chat new --addr 127.0.0.1:7699 `
  --agent pi --model group/gpt-6.2-sol --title "Soxu #269 预览验收快速对话"

# 用同一数据目录验收，并断言至少 1 个可预览目标（工作区 + 快速对话）
pnpm --dir apps/mobile-web run verify:real-preview -- `
  --daemon <soxu-daemon 可执行文件> --data-dir "$env:TEMP\soxu-269-preview-data" `
  --expect-sessions 1 --port 4181 --daemon-port 7699 --cdp-port 9234 `
  --out "$env:TEMP\soxu-269-preview-evidence"
```

- `--data-dir`：复用指定守护进程数据目录（保留已配对设备、项目、工作区与快速对话）；
- `--expect-sessions <n>`：断言快照至少含 `n` 个可预览目标，且其标题在界面可见。

关键区域判定随真实快照形态切换（`evidence.viewports[*].checks.regionMode`）：

| `regionMode` | 触发条件 | 断言 |
| :--- | :--- | :--- |
| `empty` | 快照无工作区且无快速对话 | 零会话引导态「守护服务已连接，暂无会话」在视口内可见 |
| `session` | 快照有工作区或快速对话 | 快照下发的会话/工作区标题在视口内可见 |

### 遥测口径：缺失即 `—`，不伪造

`protocol_version=1` 的快照与事件**不包含** usage/费用/速率字段（`SessionSummary` 无 token 字段，
`ModelDescriptor` 只有 `context_window_limit`）。因此页面上的上下文用量与会话遥测在拿到真实数据
前显示 `—`，不再使用 `$31.49` / `94.4 tok/s` / `86.4%` 之类硬编码常量；验收脚本以
`FABRICATED_TELEMETRY_MARKERS` 断言这些常量不得出现。详见
[`preview-bundle-2026-11-30.md`](preview-bundle-2026-11-30.md) §8。

### 负向回归（失败路径不残留）

```powershell
pnpm --dir apps/mobile-web run test:real-preview -- --daemon <soxu-daemon 可执行文件>
# 退出码 0 = 全部通过；1 = 有断言失败并保留证据目录；2 = 前置不足（缺产物/缺浏览器）降级
```

覆盖三条失败路径，每条都断言「端口/进程无残留」（实测 18/18 通过）：

| 用例 | 构造 | 断言 |
| :--- | :--- | :--- |
| 1. 配对码申请失败 | 守护进程已起，注入 `mintPairing` 抛错 | 抛出注入错误；`cleanup.daemonTerminated=true`；守护端口与预览端口均可再绑定 |
| 2. 预览监听失败 | 在 `beforeListen` 钩子里抢占总监听端口 ↓ 触发真实 `EADDRINUSE` | 报端口占用；守护进程已终止、守护端口已释放；抢占者仍持有端口（未误伤外部监听），其释放后端口可再用 |
| 3. 验收 CDP 不可用 | 用非 CDP 服务占用 `--cdp-port` | 退出码 2 且原因指向 CDP；**仍写出** `evidence.json`（`environmentFailure` + `pass=false`）；浏览器已退出、守护 PID 不存在、两个端口均已释放 |

用例 2 是回归的重点：预探测通过、「守护进程已启动」后 `listen` 才因 `EADDRINUSE` 失败，
是最容易遗留守护进程的时序；钩子 `beforeListen` 仅用于该回归，生产路径不传。

### 本次实测（2026-11-30，工作树 `feat/264-real-preview`）

命令（`--out` 为仓库外路径）：

```powershell
pnpm --dir apps/mobile-web run verify:real-preview -- `
  --daemon <预构建 soxu-daemon.exe> `
  --out <仓库外目录>/soxu-264-evidence
```

| 项目 | 实测 |
| :--- | :--- |
| 配对响应 | `200`，`ok=true`，`kind=pairing_claimed`，`protocol_version=1`，回执 `device_id` 落 `localStorage` |
| WS | `/ws?token=…`（已脱敏）握手 `101`；`ServerHello`：`daemon_version=0.1.0`、`protocol_version=1`、`snapshot_seq=1`、`agents=7`、`models=7`、`paired_devices=1`、`projects/workspaces/sessions=0` |
| 真实事件 | `update_preferences` → `preferences_updated`（`200`），浏览器 WS 收到 `preferences_changed`（`seq=2`），注入到收帧约 12 ms |
| 三视口（配对页） | `overflowX=0`；6 位码输入框与提交按钮均在视口内 |
| 三视口（已认证页） | `overflowX=0`；零会话引导态与「游标 #N」可见 |
| 复核 | 每次导航都重新握手（`reconnectCount` = 1 + 视口数），不是静态页 |
| 工作集（三次采样） | daemon `13.3 MiB`；node（预览代理+验收同进程）`73.2–77.7 MiB`；msedge `212.3–224.5 MiB` |
| 停栈 | 预览端口与守护端口均释放；`daemonTerminated=true`；浏览器 `browserAlive=false`；停后请求失败 |
| 负向回归（`test:real-preview`） | 18/18 通过：配对失败、监听失败、CDP 失败三条路径均无端口/进程残留 |

## 7. 已知边界（如实声明）

1. **守护进程二进制来自预构建产物**，本次实测使用的 `soxu-daemon.exe` 构建于
   `2026-11-28 23:57`（16,029,696 B），落后 `main` HEAD 若干**守护进程侧**提交
   （`#164` 之后的 `#168`/`#171`/`#182`/`#185`/`#189`/`#201`/`#208`/`#226`/`#236`/`#248`/`#251` …）。
   本任务按任务书要求**未触发 Rust 全量编译**；协议面 `PROTOCOL_VERSION = 1` 未变，
   配对、握手、快照、增量事件链路实测可用。需要与源码完全对齐时，应由主控授权后执行
   `cargo build -p soxu-daemon --bin soxu-daemon`。
2. **预览伺服的是本工作树的 `dist/`**，与守护进程内嵌的旧 bundle 无关；这正是用代理而非
   直接打开 7698 的原因（两者资源哈希不同）。因此「真实预览」证明的是**当前前端产物 + 真实
   守护进程**，不是「二进制内嵌的前端」。
3. **零会话与有会话两种形态都已覆盖**：全新临时数据目录 ⇒ 快照里没有项目/工作树/会话，页面呈
   零会话引导态（真实快照，不是 Mock）；用 `--data-dir` 复用已有会话的数据目录并以
   `--expect-sessions` 断言其可见性时，关键区域判定会切到真实会话标题（`regionMode=session`）。
4. **`#offer=` 一键扫码链接**指向守护进程自身源（`http://127.0.0.1:7698/#offer=…`），
   跨源认领会被拒绝（无 CORS）；预览端口请用 6 位码，或直接在守护进程源打开该链接。
5. **未覆盖**：真实会话/回合（需要真实原生 CLI 与模型凭据）、审批与工具调用链路、真实
   Diff/工作树计算、真实 token/成本统计、LAN/中继模式、桌面端 GPUI。
6. **Windows 控制台信号**：人工 `Ctrl+C` 未在自动化中单独投递（与 `#242` 结论一致）；
   自动化覆盖的是同一 `shutdown()` 路径（`stack.close()`）与 `CTRL_BREAK`/`SIGTERM` 注册，
   验收以「端口释放 + 无残留进程」为准。
7. **守护进程以进程终止方式停止**（Windows 下难以向子进程投递 `Ctrl+Break`），
   因此守护进程不会走优雅关停日志；临时数据目录可随时删除，不影响仓库与用户真实数据。

## 8. 回退到静态预览

真实链路不可用（缺守护进程产物、端口冲突、只需审阅布局）时，回退到 `#242` 静态预览：

```powershell
pnpm --dir apps/mobile-web run build:preview      # 注意 L-024：会重写 design-system/soxu/preview.html
git restore -- design-system/soxu/preview.html    # 构建后立即还原，避免带入提交
pnpm --dir apps/mobile-web run preview:desktop    # http://127.0.0.1:4176/desktop.html
```

两者可同时运行（4176 / 4177 互不影响）。静态预览的证据口径、L-024 与可用性巡检结论见
[`desktop-preview.md`](desktop-preview.md)。
