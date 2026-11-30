# Soxu #276 可复现界面预览交付（2026-11-30）

本文记录本工作树中真实 PWA 与静态 Mock 设计稿的构建、端口、验收证据和运行边界。两种预览用途不同，不能互相代称。

| 入口 | 类型 | 地址 | 数据与连接 |
|---|---|---|---|
| 真实 PWA | `apps/mobile-web/dist` + 本工作树构建的真实 `soxu-daemon` | `http://127.0.0.1:4182/` | 临时数据目录；真实 6 位码配对、HTTP RPC、WebSocket 和 Daemon 事件 |
| 桌面静态设计稿 | `apps/mobile-web/dist-preview/desktop.html` | `http://127.0.0.1:4183/desktop.html` | `preview-data.ts` Mock；不连接 Daemon、无 WebSocket，展示内容为演示数据 |

## 环境与干净工作树构建

已按仓库 `mise.toml` 实测：Rust 1.99.1、Node 26.13.1、pnpm 12.21.0、Python 3.13.17。初始可用内存 8.22 GB；daemon 首次构建使用一路 `cargo build -p soxu-daemon --bin soxu-daemon`，耗时约 5 分 06 秒，生成 `target/debug/soxu-daemon.exe`（19,439,104 字节）。构建过程中可用内存曾降至约 2.26 GB，之后恢复；根据并发内存保护要求，本次没有再运行 Rust 构建或全量 `check-all`。

在新的干净工作树中按仓库要求先注入 mise 锁定环境，再构建需要的资产：

```powershell
$env:MISE_DISABLE_TOOLS = "java,maven"
$env:PNPM_CONFIG_MANAGE_PACKAGE_MANAGER_VERSIONS = "false"
$env:PYTHONUTF8 = "1"
$env:PYTHONIOENCODING = "utf-8"
$miseEnvJson = mise env --json
if ($LASTEXITCODE -ne 0) { throw "mise env --json 执行失败" }
$miseEnv = ($miseEnvJson | Out-String) | ConvertFrom-Json
foreach ($entry in $miseEnv.PSObject.Properties) { [Environment]::SetEnvironmentVariable($entry.Name, [string]$entry.Value, "Process") }
$env:CARGO_TARGET_DIR = Join-Path $PWD.Path "target"
pwsh -NoProfile -File scripts/mise-doctor.ps1
pnpm --dir apps/mobile-web install --frozen-lockfile
pnpm --dir apps/mobile-web build
cargo build -p soxu-daemon --bin soxu-daemon
```

前端构建使用 `tsc --noEmit && vite build`，不触发 Rust 构建。若需静态稿，再执行：

```powershell
pnpm --dir apps/mobile-web build:preview
# 若该构建重写受版本控制的副作用文件，立刻恢复：
git restore -- design-system/soxu/preview.html
```

本次前端 PWA `dist/` 共 5 个文件、757,502 字节（约 0.72 MiB）：

| 文件 | 字节 | SHA-256 |
|---|---:|---|
| `index.html` | 1,233 | `5873a9b8a0337d3ec512e1b4a968a054efd4c7cd4254ce6c3811892399e3dd63` |
| `assets/index-mfv0N7LZ.css` | 78,288 | `a830e6ae408f47e3f3c87bee639b29404c4c81d449c93cac0d8af35303e250b5` |
| `assets/index-fnjI8B6R.js` | 677,338 | `43131896e0ef43875da75ff9963321a2b83fe8d1faee65ef5bd13f1486d8f3ae` |
| `favicon.svg` | 271 | `a3b890e623d71fcce1c75ffa6b9385a9b865d13f49e039b96b82209f6388b4ba` |
| `manifest.webmanifest` | 372 | `d1d6845ca1a31ecc6dc977ff95f0916bc963312d2332424305dc7b52f9046d78` |

本次 Vite 构建有既有提示：配置使用的 `__dirname` 将来不属于 native config loader 支持项；主 JS 压缩后大于 500 kB chunk 提示。构建成功；本任务没有改构建拆分策略。

## 真实 PWA：启动、配对与停止

从仓库根目录运行。确认对应端口空闲；脚本端口被占用时明确失败，不自动改端口：

```powershell
pnpm --dir apps/mobile-web run preview:real -- `
  --daemon (Join-Path $PWD.Path 'target/debug/soxu-daemon.exe') `
  --port 4182 --daemon-port 7701
```

浏览器打开 `http://127.0.0.1:4182/`，在终端取得新打印的 6 位配对码并输入页面。配对码有效期为 5 分钟；过期时请求 `http://127.0.0.1:4182/__preview/pairing` 获取新码。不要把代理 URL 改成 daemon 端口；页面通过 4182 同源代理访问 daemon。

按 `Ctrl+C` 停止。脚本会关闭预览代理并终止 daemon，确认 4182、7701 端口释放。数据与日志位于系统临时目录；未指定 `--data-dir` 时每次运行新建，不复用已有设备或会话。

真实浏览器全链路验收（脚本自动启动和停止服务、浏览器，证据落临时目录）：

```powershell
pnpm --dir apps/mobile-web run verify:real-preview -- `
  --daemon (Join-Path $PWD.Path 'target/debug/soxu-daemon.exe') `
  --port 4182 --daemon-port 7701 --cdp-port 9235 `
  --out (Join-Path $env:TEMP 'soxu-276-real-evidence')
```

## 静态 Mock 设计稿：启动与停止

静态稿需先构建 `dist-preview/desktop.html`。它只服务 Mock 页面，不连接 daemon：

```powershell
pnpm --dir apps/mobile-web run preview:desktop -- --port 4183
# 打开 http://127.0.0.1:4183/desktop.html
# Ctrl+C 停止
```

浏览器验收需先单独启动静态服务：

```powershell
node apps/mobile-web/scripts/desktop-preview-verify.mjs `
  --url http://127.0.0.1:4183/desktop.html `
  --cdp-port 9236 `
  --out (Join-Path $env:TEMP 'soxu-276-static-evidence')
```

静态稿中的会话、审批、工具轨迹、Diff、Agent、费用等均是演示数据；它不能证明真实 daemon 行为。

## 实测验收摘要

浏览器为 Microsoft Edge Headless `158.0.4370.45`。原始证据、JSON 与 PNG 截图均在 `%TEMP%`，没有提交仓库：

- 真实链路：`%TEMP%\soxu-276-real-evidence\evidence.json` 与 6 张视口截图。
- 静态稿：`%TEMP%\soxu-276-static-evidence\evidence.json` 与 8 张视口/交互截图。

真实 PWA 证据：

- 配对页面实际输入 6 位码并点击提交，`claim_pairing` HTTP 200，结果 `pairing_claimed`，协议版本 1。
- WebSocket `/ws` 握手 HTTP 101；真实 Daemon 下发 `ServerHello`，快照序号 1。
- 使用配对设备通过真实 RPC 更新偏好，HTTP 200；浏览器 WebSocket 收到 `preferences_changed`，seq 2，注入到收帧实测 7–12 ms。
- 真实页面没有 Mock 标记或伪造费用、tok/s、百分比和文件标签；无项目与会话的临时快照显示真实零会话空态。
- 三个视口的配对页及认证页都通过，关键区域可见，`overflowX=0`：

| 视口 | 配对首屏/输入控件 | 认证首屏关键区 | overflowX |
|---|---|---|---:|
| 1440×900 | 配对码输入框、按钮可见 | 真实 daemon 零会话空态、游标可见 | 0 |
| 1024×768 | 配对码输入框、按钮可见 | 真实 daemon 零会话空态、游标可见 | 0 |
| 390×844 | 配对码输入框、按钮可见 | 真实 daemon 零会话空态、游标可见 | 0 |

资源、错误和协议计数（计数随导航次数与字体缓存变化，下表为最终一轮实测）：

| 链路 | HTTP/资源响应 | HTTP >=400 | 资源加载失败 | 控制台 error | 未捕获异常 | WebSocket |
|---|---:|---:|---:|---:|---:|---|
| 真实 PWA | 105 | 0 | 0 | 0 | 0 | 1 次连接，握手 101，ServerHello 和真实事件均收到 |
| 静态 Mock | 78 | 0 | 0 | 0 | 0 | 0 次（预期不连接） |

真实 PWA 加载的本机资源包括 HTML、CSS、JS、favicon SVG 与 manifest；本机字体 CSS 和实际 WOFF2 资源均返回 200。字体来自 Google Fonts，因此离线可用性未在本次联网验收中验证。静态稿首轮发现 `/favicon.ico` 404；已在 `desktop.html` 指向仓库现有 `/favicon.svg`，重验后错误计数归零。

两个 verifier 同类缺口已一并补齐：首轮成功 verdict 只覆盖布局与交互，未把 HTTP/资源/控制台错误计入证据。现在二者都订阅 `Network` 与 `Runtime` 事件，把 `evidence.network.counts`（响应数、HTTP >=400、资源加载失败、WebSocket 帧错误、控制台 error、未捕获异常）写入证据，任一非零即判失败。`desktop-preview-verify.mjs` 新增 `verdict.networkPass`，`real-preview-verify.mjs` 新增同名 `check` 条目进入 `verdict.failures`。

静态页面三视口同样全部 `overflowX=0`，布局与交互检查通过；验收还实际切换主题、打开/关闭设置、往返切换 Diff 页签并发送本地演示指令。

实测运行时工作集（真实 PWA 验收期间各采样三次）：

| 进程 | Working Set 范围 | Private Memory 范围 |
|---|---:|---:|
| Debug daemon | 17.3 MiB | 4.1 MiB |
| Node 预览代理/验收 | 73.9–74.0 MiB | 69.3–69.4 MiB |
| Edge Headless | 210.5–221.9 MiB | 76.2–84.0 MiB |

验收自动停栈：daemon 与浏览器均退出；4182、7701 均释放；停止后的预览请求失败（预期）。

## 回归命令、检查范围与边界

```powershell
node --check apps/mobile-web/scripts/real-preview-verify.mjs
node --check apps/mobile-web/scripts/desktop-preview-verify.mjs
pnpm --dir apps/mobile-web run test:real-preview -- `
  --daemon (Join-Path $PWD.Path 'target/debug/soxu-daemon.exe')
pnpm --dir apps/mobile-web build
```

`test:real-preview` 的负向回归 18/18 通过，覆盖配对初始化失败、监听端口竞态、CDP 不可用时的清理与端口释放。`apps/mobile-web/package.json` 没有通用 `test` 脚本；`pnpm --dir apps/mobile-web test` 在本机返回 0 但没有执行内容，因此以现有的 `test:real-preview` 和两种浏览器验收作为可执行回归证据。

本次没有修改 AOCI 托管文件。`aoci_maintain` 返回的机器批次同时包含 `docs/ops/PROGRESS.md` 等非本 PR Owned Path，并叠加了既有 `unbaselined` 欠账；按主控指令，不在本预览 PR 中为其他 PR 文件作者化 Entry，也不提交 `.aoci/baseline.json` 机器差异。因此 `aoci check` 仍会报告 `apps/mobile-web/desktop.html`、`apps/mobile-web/scripts/*-verify.mjs`、新增 `favicon.svg` 与本文档的认知漂移，需另立治理 PR 统一收口。

全量 `scripts/check-all.ps1 -Full` 延后到合并后由主控统一运行，避免与 #210 的 `cargo test --workspace` 并发造成内存压力。本任务继续执行了前端 build、Node 语法检查、真实/Mock 浏览器验收及负向回归。尚未覆盖：有真实项目/会话数据时的页面列表形态、模型 CLI 会话、审批与工具调用、LAN/中继、浏览器离线字体、Firefox/Safari 与 GPUI 桌面端。

设计系统遵循依据：Soxu `MASTER.md`、`tokens.json` 与移动 PWA 页面定义的 Pure Black、实时视口响应和零水平溢出目标。paseo 的既有 AOCI/CodeGraph 用于参考工作台层级与面板交互；CodeGraph 结果受解析漂移/缺口限制。t3code 目录不是独立 Git/AOCI 仓库且 CodeGraph 未就绪，因此只窄读其具体侧栏源码，借鉴会话/任务分组的层级呈现，没有把它标成索引校验结果。

## 回退

只审阅静态设计稿时，跳过 daemon 配对，按“静态 Mock 设计稿”启动入口运行即可。静态产物缺失时先执行 `pnpm --dir apps/mobile-web build:preview`，然后按 L-024 检查并恢复 `design-system/soxu/preview.html`。真实 PWA 缺 daemon 二进制时，先构建 `soxu-daemon` 或把已有可执行文件路径传给 `--daemon`；脚本不会静默退回 Mock。
