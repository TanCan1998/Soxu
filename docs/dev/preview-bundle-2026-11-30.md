# 可预览构建与三视口验收包（#269，2026-11-30）

本文件记录 `feat/269-preview-bundle` 交付的**可重复验收包**：用当前分支真实构建的 PWA 产物，
对接真实 `soxu-daemon`，跑通配对 → WS 握手 → 快照 → 真实增量事件 → 三视口截图 → 资源采样 →
停栈复核的完整链路，并固化其中发现的真实 UI 缺陷与修复。

与既有文档的关系：

| 文档 | 覆盖 |
| :--- | :--- |
| [`real-preview.md`](real-preview.md) | `#264` 真实预览的使用说明、架构（同源代理）、失败行为、负向回归 |
| 本文 | `#269` 验收包：构建产物口径、独立端口、真实会话数据准备、三视口与资源数值、遥测伪造缺陷修复 |
| [`desktop-preview.md`](desktop-preview.md) | `#242` 单文件静态设计稿预览（Mock 数据，**不是**真实预览） |

> 证据（`evidence.json` + 6 张 PNG）只写仓库外临时目录，**不入库**。本文用 `%TEMP%` 指代系统临时目录
> （本机为 `C:\Users\<用户名>\AppData\Local\Temp`），不提交个人目录路径。

## 1. 结论摘要

| 项 | 结果 |
| :--- | :--- |
| 前端构建 | `pnpm --dir apps/mobile-web run build` 通过（`tsc --noEmit` + `vite build`） |
| 产物 | `apps/mobile-web/dist`，合计 `756,975 B`（4 个文件，见 §2） |
| 真实链路 | 配对 `200 pairing_claimed`、WS 握手 `101`、`ServerHello` 快照、真实增量事件 `preferences_changed` |
| 真实会话 | 临时 Daemon 上真实创建 1 条快速对话，三视口均可见（`regionMode=session`） |
| 三视口溢出 | `1440x900` / `1024x768` / `390x844` 全部 `overflowX=0` |
| 资源采样 | daemon `13.8–13.9 MiB`、node `72.6 MiB`、msedge `208.6–222.6 MiB`（工作集） |
| 停栈 | 4181 / 7699 / 9234 全部释放，无残留进程 |
| 前端缺陷修复 | 清理 `$31.49` / `94.4 tok/s` / `86.4%` / demo 文件 chip 的硬编码伪造数据 |
| 门禁 | `pnpm … run check` = 0、`build` = 0、`real-preview-verify` = 0、`test:real-preview` 18/18 |

## 2. 构建

```powershell
pwsh -NoProfile -File scripts/setup-worktree.ps1          # 信任 mise / 启用 hooks
pnpm --dir apps/mobile-web install --frozen-lockfile
pnpm --dir apps/mobile-web run build                      # tsc --noEmit && vite build
```

实测产物（`apps/mobile-web/dist`）：

| 文件 | 字节 | gzip |
| :--- | ---: | ---: |
| `index.html` | 1,112 | 0.52 kB |
| `assets/index-mfv0N7LZ.css` | 78,288 | 14.12 kB |
| `assets/index-fnjI8B6R.js` | 677,338 | 194.26 kB |
| `manifest.webmanifest` | 237 | — |

- `dist/` 已被 `.gitignore` 忽略，`git status` 干净。
- 构建只跑前端（`vite build`），**不触发 Rust 编译**；`dist/**` 资源哈希随源码变化，因此必须
  由预览服务伺服本工作树的 `dist/`（守护进程内嵌的是编译期旧 bundle，见 `real-preview.md` §3）。

## 3. 启动 / 健康检查 / 停止

本验收使用**独立端口**，避免干扰本机常驻的 `4177`（预览）与 `7698`（守护进程）：

| 用途 | 端口 |
| :--- | ---: |
| 预览（静态 `dist/` + `/api`、`/ws` 同源代理） | `4181` |
| 真实 `soxu-daemon` | `7699` |
| CDP（Edge 调试） | `9234` |

启动（默认 URL 为 <http://127.0.0.1:4181/>）：

```powershell
pnpm --dir apps/mobile-web run preview:real -- `
  --daemon <soxu-daemon 可执行文件> `
  --root apps/mobile-web/dist `
  --port 4181 --daemon-port 7699
```

健康检查：

```powershell
Invoke-RestMethod http://127.0.0.1:7699/api/health          # 守护进程自身
Invoke-RestMethod http://127.0.0.1:4181/__preview/status     # 预览栈 + /api/health 结果
Invoke-RestMethod http://127.0.0.1:4181/__preview/pairing    # 现取一个 6 位配对码（JSON）
```

> 本任务用 `real-preview-verify.mjs` 自行启停守护进程与预览栈，等价链路为
> `startStack()` → `/api/health` 就绪 → `mintPairingCode` → 验收 → `stack.close()`。
> 手动启动时请以终端打印的 6 位配对码完成配对，`Ctrl+C` 停止（脚本会关监听、终止守护进程并复核端口）。

配对流程（真实点击，不允许 Mock）：

1. 打开 <http://127.0.0.1:4181/>，页面是 PWA 配对引导页；
2. 「守护服务地址」默认同源 `http://127.0.0.1:4181`（**不要**改成 7699，跨源会被
   `local_origin_allowed` 拒绝且无 CORS）；
3. 输入 6 位配对码 → 点「验证指纹并上线」；
4. 成功后进入工作台，页头显示真实事件游标（`游标 #N`）。

## 4. 真实会话数据准备（本次补充要求的核心）

`sessions` 不在 `#264` 的默认验收范围：全新临时数据目录的快照里没有项目/工作树/会话，页面只能
呈现零会话引导态（`regionMode=empty`）。`#269` 要求「至少一条会话在列表/时间线可见」，因此先用
主检出只读 CLI 在临时 Daemon 上创建一条**真实快速对话**，再用同一数据目录跑验收。

```powershell
# 1. 固定数据目录（仓库外），让会话在多次启动之间保留
$dataDir = Join-Path $env:TEMP "soxu-269-preview-data"

# 2. 起一个只用于建数据的临时 Daemon（端口 7699）
$env:SOXU_LISTEN = "127.0.0.1:7699"
$env:SOXU_DATA_DIR = $dataDir
Start-Process -FilePath <soxu-daemon 可执行文件> -WorkingDirectory <主检出> -PassThru

# 3. 用主检出只读 CLI 创建真实快速对话
<主检出>\target\debug\soxu.exe chat new `
  --addr 127.0.0.1:7699 --agent pi --model group/gpt-6.2-sol `
  --title "Soxu #269 预览验收快速对话"
# 实测输出：已创建快速对话 qc_35e1dcc5dd15493d837616b81b4e2be9「Soxu #269 预览验收快速对话」

# 4. 停掉临时 Daemon，交给验收脚本用 --data-dir 复用同一目录
```

实测快照计数（`ServerHello.snapshot`）：`quick_chats=1`、`sessions=1`、`agents=7`、`models=7`、
`paired_devices=7`（历史配对累计）、`projects/workspaces=0`。

## 5. 真实验收命令与结果

```powershell
node apps/mobile-web/scripts/real-preview-verify.mjs `
  --daemon <soxu-daemon 可执行文件> `
  --root apps/mobile-web/dist `
  --out "$env:TEMP\soxu-269-preview-evidence" `
  --port 4181 --daemon-port 7699 --cdp-port 9234 `
  --data-dir "$env:TEMP\soxu-269-preview-data" `
  --expect-sessions 1
```

退出码 `0`，`verdict.pass=true`、`failures` 为空。关键证据：

| 环节 | 实测 |
| :--- | :--- |
| 配对 | `POST /api/rpc` → `200`、`ok=true`、`kind=pairing_claimed`、`protocol_version=1`、6 位码全程真实输入 + 真实点击（按钮在空值期禁用、键入后启用）；Bearer 只落 `localStorage`，证据里仅长度 `73` |
| WS | `ws://127.0.0.1:4181/ws?token=<redacted>`，握手 `101`，`reconnectCount=5`（≥ 视口数，证明确实重连而非静态页） |
| 快照帧 | `ServerHello`：`daemon_version=0.1.0`、`protocol_version=1`、`snapshot_seq=14`、`latest_seq=14`、`magpie_detected=true` |
| 真实增量事件 | Node 侧带 Bearer 调 `update_preferences`（`timestampFormat` relative→absolute）→ `200 preferences_updated`，浏览器 WS 收到 `preferences_changed`（`seq=15`），注入到收帧 `4 ms` |
| 无 Mock | 页面不含 `~/projects/Soxu`、`gemini-4-carbon`、`主工作目录：纯黑设计系统` |
| 无伪造遥测 | 页面不含 `$31.49`、`94.4 tok/s`、`86.4%`、`crates/soxu-drivers/src/lib.rs:22-27`（见 §8） |

## 6. 三视口截图与关键区域

证据目录：`%TEMP%\soxu-269-preview-evidence`（6 张 PNG + `evidence.json`，均不入库）。

| 视口 | 截图（绝对路径） | overflowX | 关键区域（真实会话标题） |
| :--- | :--- | ---: | :--- |
| 1440×900 | `%TEMP%\soxu-269-preview-evidence\viewport-1440x900-real.png`（55,967 B） | `0` | `x=125, y=29, w=150, h=17`，`visible=true`、`inViewport=true` |
| 1024×768 | `%TEMP%\soxu-269-preview-evidence\viewport-1024x768-real.png`（58,266 B） | `0` | `x=57, y=29, w=161, h=17`，`visible=true`、`inViewport=true` |
| 390×844 | `%TEMP%\soxu-269-preview-evidence\viewport-390x844-real.png`（32,444 B） | `0` | `x=65, y=125, w=141, h=14`，`visible=true`、`inViewport=true` |

配对页三视口（同一目录 `viewport-<w>x<h>-pairing.png`，36,683 / 34,505 / 31,296 B）同为 `overflowX=0`，
6 位码输入框与「验证指纹并上线」按钮均在视口内。

关键区域判定随真实快照形态切换（本次为 `regionMode=session`）：

- 有会话 → 断言快照下发的会话标题在视口内可见（列表/时间线所属目标）；
- 无会话 → 断言零会话引导态「守护服务已连接，暂无会话」在视口内可见（`regionMode=empty`）。

## 7. 资源采样

采样在视口验收结束后连续三次，命令（脚本内置，`evidence.memory.samples[*].command`）：

```powershell
Get-Process -Id <daemonPid>,<nodePid>,<browserPid> -ErrorAction SilentlyContinue |
  Select-Object Id,ProcessName,WorkingSet64,PrivateMemorySize64 | ConvertTo-Json -Compress
```

| 采样 | soxu-daemon | node（预览代理 + 验收同进程） | msedge |
| :--- | ---: | ---: | ---: |
| #1（`23:06:58Z`） | 13.8 MiB | 72.6 MiB | 208.6 MiB |
| #2（`23:07:01Z`） | 13.9 MiB | 72.6 MiB | 209.5 MiB |
| #3（`23:07:03Z`） | 13.9 MiB | 72.6 MiB | 222.6 MiB |

（私有内存：daemon 3.6 MiB、node 68.8 MiB、msedge 76.2–85.5 MiB。）

## 8. 本次发现并修复的真实 UI 缺陷：伪造遥测与假文件标签

旧构建的真实预览页面上稳定出现 `$31.49`、`94.4 tok/s`、`86.4%` 以及
`crates/soxu-drivers/src/lib.rs:22-27` 文件 chip。它们**不是 Daemon 数据**，而是 `main.tsx`
的硬编码初始 state（以及发送时的本地自增），属于「看起来像真实数据」的伪造。

修复（仅 `apps/mobile-web/src/main.tsx`，未触碰 `crates/**`）：

| 位置 | 旧行为 | 新行为 |
| :--- | :--- | :--- |
| `composerChips` 初始值 | 预置 demo 文件 chip | `[]`，只由真实文件/引用入口添加 |
| `contextTokens` | `172800` 常量（≈`86.4%`） | `number \| null`，初始 `null`；缺失时圆环位置显示 `—` |
| `sessionStats` | 24 回合 / `$31.49` / `94.4 tok/s` 等常量 | `null`；`SessionStatsPopover` 位置显示 `—` |
| 回合发送回调 | 本地自增 token/费用/速率（伪造增长） | 不再自增，避免乐观计数冒充真实遥测 |
| `context` / `stats` Sheet | 直接渲染常量面板 | 无数据时渲染说明文案（显式 `—`），不伪造数值 |

依据：`protocol_version=1` 的 `ServerHello.snapshot` 与事件流**不包含** usage/费用/速率字段
（`SessionSummary` 无 token 字段，`ModelDescriptor` 只有 `context_window_limit`），因此「缺失即显示
`—`」，等协议下发真实 usage 再接。`context_window_limit` 是真实值，但已用 token 无来源，同样不猜。

新增断言（`real-preview-verify.mjs`）：`FABRICATED_TELEMETRY_MARKERS`
= `["$31.49", "94.4 tok/s", "86.4%", "crates/soxu-drivers/src/lib.rs:22-27"]`，任一出现在已认证页面
即 `fail`（`页面无伪造遥测/编辑器标签常量`）。修复后实测 `fabricatedMarkers=[]`。

> `DesktopWorkbench.tsx` / `preview-data.ts` 的 demo 常量属于 `#242` 单文件静态设计稿
> （`desktop.html`），只由 `preview:desktop` 在 `127.0.0.1:4176` 提供，**不参与**真实预览渲染；
> 本次不改动该设计稿，以免破坏其「按设计规范展示满数据形态」的用途。

## 9. 验收脚本改动（`--data-dir` 与真实会话）

旧脚本把「配对后进入已认证界面」的判据写成空态文案 `守护服务已连接，暂无会话`，并在
`regionOk` 里硬要求空态元素可见。一旦用 `--data-dir` 复用有会话的数据目录，页面渲染的是工作台，
必然 20 s 超时（实测复现），因此做了最小改造：

| 改动 | 原因 |
| :--- | :--- |
| 新增 `authenticatedReadyExpr(titles)` | 有快照目标时等到目标标题真实出现；无目标时回到零会话引导态。避免只等 `#N` 把「重载后先渲染空态」的竞态当通过 |
| 配对后等待改为 `PAIRING_FORM_GONE_EXPR` | 配对表单消失即完成切换，不再依赖空态文案 |
| 已认证取证固定在默认（首个）视口 | 窄视口浮动页头只显示 `#N`（无「游标」前缀），固定视口后 `游标 #N` 口径一致 |
| `regionMode`（`empty` / `session`） | 关键区域断言随真实快照形态切换，两者都真实可见才通过 |
| 新增 `--expect-sessions <n>` | 断言快照至少含 n 个可预览目标（工作区 + 快速对话），并验证标题在界面可见 |

默认（不加 `--data-dir` / `--expect-sessions`）行为保持不变，零会话路径复测通过
（`regionMode=empty`、`overflowX=0`、`pass=true`）。

## 10. 停栈与端口释放

`evidence.teardown`：

| 项 | 结果 |
| :--- | :--- |
| 预览端口 4181 | 释放（可再绑定） |
| 守护端口 7699 | 释放（可再绑定） |
| CDP 9234 | 停止后 `fetch` 失败，`browserAlive=false` |
| 守护进程 | `daemonTerminated=true`（`SIGTERM`） |
| 停后请求 | `postStopFetchFailed=true` |

复核命令：

```powershell
foreach ($port in 4181, 7699, 9234) {
  $c = Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue
  if ($c) { "残留: $port pid=$($c.OwningProcess)" } else { "$port free" }
}
```

## 11. 门禁与回归

| 检查 | 退出码 / 结果 |
| :--- | :--- |
| `pnpm --dir apps/mobile-web run check` | `0` |
| `pnpm --dir apps/mobile-web run build` | `0` |
| `real-preview-verify`（有会话，`--expect-sessions 1`） | `0`，`pass=true` |
| `real-preview-verify`（默认零会话） | `0`，`pass=true` |
| `test:real-preview` 负向回归 | `18/18` 通过（配对失败 / 监听 `EADDRINUSE` / CDP 不可用三条路径均无端口与进程残留） |
| `scripts/check-all.ps1` | 见 PR 描述（本分支只改前端与文档，不触发 Rust 编译） |

## 12. 已知限制与未覆盖范围

1. **Daemon 二进制来自主检出预构建产物**（16,029,696 B，构建于 2026-11-28 23:57），落后 `main` 若干
   守护进程侧提交；`PROTOCOL_VERSION = 1` 未变，配对/握手/快照/增量事件链路实测可用。按任务书
   本分支**不触发 Rust 编译**。
2. **遥测显示 `—`**：`protocol_version=1` 不提供 usage/费用/速率；接入真实 usage 前不显示任何数值。
3. **会话内容来自真实 Daemon，但不是完整回合链路**：本次创建的快速对话由只读 CLI 建立，用于证明
   「真实会话在列表/时间线可见」；真实原生回合（模型凭据、工具调用、审批）不在本验收范围。
4. **GPUI 桌面端未构建、未验收**：本包只覆盖 `apps/mobile-web` PWA + 真实 Daemon。
5. **`#242` 静态设计稿 `DesktopWorkbench.tsx` 仍使用 demo 数据**（`preview:desktop` / 4176），
   属设计规范展示形态，不是真实预览，本次未改。
6. **Windows 控制台信号**：人工 `Ctrl+C` 未在自动化中单独投递，验收以「端口释放 + 无残留进程」为准。
7. **证据不入库**：`evidence.json` 与 PNG 只在 `%TEMP%`，`git status` 不含二进制证据。

## 13. 参考采用点与回退

参考项目（只读复用既有 AOCI / CodeGraph，未在任何参考根执行 init/scan/sync，也未复制索引）：

| 参考 | 采用点 | 未采用 / 回退原因 |
| :--- | :--- | :--- |
| paseo（`F:\workplace\Paseo\work\Soxu\.refs\paseo`，HEAD `7bcd598`） | `docs/ad-hoc-daemon-testing.md` 的临时 home + 回环 + 显式 teardown + 端口释放复核 → 本包「固定数据目录 + 独立端口 + 停栈复核」；`SECURITY.md` 默认只监听回环 → 恒绑 `127.0.0.1` | 其 `listen: 127.0.0.1:0`（系统选端口）只适合自动化测试，不适合需要稳定 URL 的人工预览 |
| codeg（`.refs\codeg`，HEAD `028d30e`） | 桌面/会话预览中「连接状态、错误态、空态」的表达取舍 → 本包把「零会话引导态」与「有会话工作台」都作为一等验收态，并区分 `regionMode` | 其类型体系与布局组件未引入：`apps/mobile-web` 设计令牌由 `design-system/soxu` 单源约束 |
| t3code（`.refs\t3code`，无 `.git`） | 仅选择性源码阅读，吸收「预览页信息密度与空态/错误态」的可迁移做法 | 按任务书不做全量 AOCI/CodeGraph 初始化或重建；无 `aoci.txt`/`.aoci`，检索回退 `rg` + 直接读文件 |

索引可用性说明：paseo / codeg 的 `aoci.txt`、`.aoci/`、`.codegraph/` 均存在并可只读查询（AOCI 经
`aoci.exe --repo <参考根> mcp` 的 stdio 会话，先 `aoci_rules` 再分块 `aoci_overview`；CodeGraph 经
`codegraph explore --path <参考根> <查询>`）。读取参考索引文件不等于完成其完整认知校验，本包不声称
「参考索引已校验通过」。
