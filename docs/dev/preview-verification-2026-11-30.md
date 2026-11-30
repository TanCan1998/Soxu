# Soxu 预览验收取证（2026-11-30）

本文记录波次收口当日对本机常驻预览的真实浏览器验收：入口、产物指纹、三视口渲染、交互与零错误观测、资源占用、产物一致性核验与已知限制。**证据（截图与 `evidence.json`）只落系统临时目录，不入库**；本文只保存可复现命令与结论。

结论摘要：

| 入口 | 类型 | 三视口 | 横向溢出 | 错误计数 | 判定 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| <http://127.0.0.1:4176/desktop.html> | 桌面静态 Mock（`dist-preview/desktop.html`） | 1440×900 / 1024×768 / 390×844 | 全部 `overflowX = 0` | HTTP/资源/控制台/异常均 0 | ✅ 可预览，Mock 标识在位 |
| <http://127.0.0.1:4177/>（daemon `127.0.0.1:7698`） | 真实 PWA（`dist/`，同源代理 `/api`、`/ws`） | 同上 | 全部 `overflowX = 0` | HTTP/资源/控制台/异常均 0 | ✅ 可预览（常驻实例为未配对引导态） |
| 独立端口复验（4183 / daemon 7702） | 同一 PWA 产物 + 真实 daemon 全链路 | 同上 | 全部 `overflowX = 0` | HTTP/资源/控制台/异常均 0 | ✅ 配对、空态、真实事件全部通过 |

两处**产物漂移**已定位并在 §7 单列：4177 常驻实例伺服的是 `07:31` 构建的 `dist`（不含 `f7311fc` 之后新增的两个 Tailwind 工具类），`design-system/soxu/preview.html` 的**提交版本**是 `#279` 之前的旧产物。两者都不影响本轮「可预览」结论，但需要后续重建，不在本 PR 范围内。

## 1. 环境与基线

| 项目 | 值 |
| :--- | :--- |
| 工作树 / 分支 | `docs-wave-20261130-closeout-4` / `docs/wave-20261130-closeout-4` |
| 基线 HEAD | `9de11d3`（`#277` 经 PR `#280` 合入后的 `main`；本轮验收开始时为 `f7311fc`） |
| 工具链 | Node `v26.13.1`、pnpm `12.21.0`（`mise.toml` 锁定，`mise trust` 与 `.githooks` 已确认） |
| 浏览器 | Microsoft Edge `Edg/158.0.4370.45`（headless=new） |
| 本任务范围 | 文档与只读验收；不修改产品源码、测试、Cargo 与前端源码 |

注入锁定环境（后续所有前端命令都在该环境内执行）：

```powershell
$env:MISE_DISABLE_TOOLS = "java,maven"
$env:PNPM_CONFIG_MANAGE_PACKAGE_MANAGER_VERSIONS = "false"
$env:PYTHONUTF8 = "1"
$env:PYTHONIOENCODING = "utf-8"
$miseEnvJson = mise env --json
if ($LASTEXITCODE -ne 0) { throw "mise env --json 执行失败" }
foreach ($entry in (($miseEnvJson | Out-String) | ConvertFrom-Json).PSObject.Properties) {
  [Environment]::SetEnvironmentVariable($entry.Name, [string]$entry.Value, "Process")
}
node --version; pnpm --version
```

## 2. 常驻入口与进程实况

`Get-NetTCPConnection -State Listen -LocalPort 4176,4177,7698` 实测三个端口均在监听，全程未终止、未重启：

| 端口 | 进程 | 启动命令 | 工作集 / 私有提交 |
| ---: | :--- | :--- | ---: |
| 4176 | `node` pid 43272 | `node scripts/preview-desktop.mjs`（伺服 `dist-preview/`） | 70.6 MiB / 66.0 MiB |
| 4177 | `node` pid 30788 | `node apps/mobile-web/scripts/preview-real.mjs --daemon …\target\debug\soxu-daemon.exe --work-dir %TEMP%\soxu-real-preview-live-20261130` | 72.7 MiB / 68.6 MiB |
| 7698 | `soxu-daemon` pid 53692 | 上述 `preview-real.mjs` 拉起的真实守护进程 | 13.9 MiB / 3.5 MiB |

两个入口均返回 200：`/desktop.html` = 750,562 B，PWA 入口 `/` = 1,233 B。

## 3. 产物指纹

| 产物 | 字节 | SHA-256 | 状态 |
| :--- | ---: | :--- | :--- |
| `apps/mobile-web/dist-preview/desktop.html`（4176 实际伺服） | 750,562 | `1ce253e7ae0dbce5e7e2a9e2cac4f90e08113cff2f79cba0a0af5b8f536e4e39` | 与本工作树在 `f7311fc` 重新构建的结果**逐字节一致**（可复现） |
| `design-system/soxu/preview.html`（提交版本） | 759,834 | `68fb04e1b94a44e70d8fa7221a0c08c297b750a6d4ba6322fbf3b25cd9b9c376` | **落后一个提交**：缺 `f7311fc` 引入的 `<link rel="icon" … href="./favicon.svg">`，见 §7 |
| `apps/mobile-web/dist/index.html`（本工作树重建） | 1,233 | `49bc600c4ce65506dfbf003fdb1e0eabd6a53115ad48ae6c1762689f065ca762` | 引用 `assets/index-rG0eslNa.js` / `assets/index-DESzVZ4-.css` |
| `apps/mobile-web/dist/assets/index-rG0eslNa.js` | 677,338 | `43131896e0ef43875da75ff9963321a2b83fe8d1faee65ef5bd13f1486d8f3ae` | 与 4177 常驻伺服的主 JS **字节相同**（仅文件名 hash 不同） |
| `apps/mobile-web/dist/assets/index-DESzVZ4-.css` | 78,442 | `7daa0e71bf3d49ca2267f38b1319e6021be08817671fde9ad26fd567662dd989` | 比常驻 CSS 多 `.leading-4`、`.py-px` 两个工具类 |
| `apps/mobile-web/dist/favicon.svg` | 271 | `a3b890e623d71fcce1c75ffa6b9385a9b865d13f49e039b96b82209f6388b4ba` | `/favicon.svg` 实测 200，`/favicon.ico` 请求数 0 |
| `apps/mobile-web/dist/manifest.webmanifest` | 372 | `d1d6845ca1a31ecc6dc977ff95f0916bc963312d2332424305dc7b52f9046d78` | 实测 200 |

## 4. 验收 A：4176 桌面静态 Mock

用仓库既有脚本对**已启动**的预览做真实渲染与交互验收（脚本不自动启服）：

```powershell
node apps/mobile-web/scripts/desktop-preview-verify.mjs `
  --url http://127.0.0.1:4176/desktop.html `
  --cdp-port 9241 `
  --out "$env:TEMP\soxu-preview-4176-20261130"
```

结果（`2026-11-30T01:13:55Z` → `01:14:10Z`，退出码 `0`）：`verdict.pass = true`，`viewportsPass / interactionsPass / networkPass` 全 `true`，截图 8 张。

| 视口 | 横向溢出 | 关键区域 | Mock 身份 | 结论 |
| :--- | ---: | :--- | :--- | :--- |
| 1440×900 | `overflowX = 0`（`scrollWidth = clientWidth = 1440`） | 左栏 / 时间线 / 输入舱 / 右栏全部可见且在视口内 | 顶部 `Mock 设计预览 · 非真实 Daemon` 常驻，遥测为中性占位 | 通过 |
| 1024×768 | `overflowX = 0` | 右栏按断点收起（`rightExpected = false` 为预期），其余区域在位 | 同上 | 通过 |
| 390×844 | `overflowX = 0` | 单栏时间线 + 输入舱在位，左栏按预期收起 | 同上 | 通过 |

交互 5 项全部通过：主题切换（`dark → light`，按钮 aria-label 同步翻转）、主题切回纯黑、设置弹窗打开/Esc 关闭（`dialogsBefore = 0`、打开后 1、Esc 后 0）、Diff 页签往返（变更对比 54 行 → 产物页 → 变更对比 54 行）、输入舱发送（24 字回显，发送后按钮消失、输入框清空）。

网络与运行时：78 条响应，`failedResponses = 0`、`loadFailures = 0`、`consoleErrors = 0`、`uncaughtExceptions = 0`、WebSocket 连接 0（符合静态 Mock 定义）。`/favicon.svg` 200，无 `/favicon.ico` 请求。

## 5. 验收 B：4177 常驻真实 PWA（直连现有页面）

`real-preview-verify.mjs` 只能自启整套栈，无法指向已在运行的实例；为不改动常驻进程，本轮用一次性只读 CDP 夹具直连现有页面，复用仓库 `apps/mobile-web/scripts/cdp-client.mjs`（浏览器探测 + 最小 WebSocket CDP 客户端），不新增依赖、不写入仓库：

```powershell
node "$env:TEMP\soxu-4177-cdp-verify.mjs" `
  --url http://127.0.0.1:4177/ `
  --cdp-port 9243 `
  --out "$env:TEMP\soxu-preview-4177-20261130"
```

结果（`01:16:17Z` → `01:16:22Z`，退出码 `0`）：41 条响应，`failedResponses / loadFailures / consoleErrors / uncaughtExceptions / logErrors` 全 0；三视口（1440×900、1024×768、390×844）`overflowX = 0`，页面挂载成功。

页面处于**未配对引导态**（headless 全新 profile 无本地凭据，属预期真实状态）：文案「Soxu 移动遥控尚未与守护服务配对」，含「守护服务地址」「输入 6 位一次性配对码」两个输入与「验证指纹并上线」按钮，无任何 Mock 标识。`manifest.webmanifest` 与 `/favicon.svg` 均 200。

> 说明：为保证常驻实例的设备配对状态不被污染，本轮**没有**在 4177 上完成配对；已配对/空态与真实事件改由 §6 的独立端口全链路覆盖。4177 常驻实例的验收口径只到「真实 PWA 产物 + 未配对引导态 + 零错误」。

## 6. 验收 C：独立端口全链路（4183 / daemon 7702）

用同产物在本工作树重建的 `dist/` 起一套独立栈，脚本自启自停，全程不占用 4176 / 4177 / 7698：

```powershell
pnpm --dir apps/mobile-web run build          # 只构建前端，不触发 Rust 编译
node apps/mobile-web/scripts/real-preview-verify.mjs `
  --out "$env:TEMP\soxu-preview-4183-20261130" `
  --cdp-port 9242 -p 4183 --daemon-port 7702 `
  --root apps/mobile-web/dist `
  --daemon "F:\workplace\Paseo\work\Soxu\target\debug\soxu-daemon.exe" `
  --viewports 1440x900,1024x768,390x844
```

结果（`01:17:17Z` → `01:17:30Z`，退出码 `0`）：`verdict.pass = true`，`checks` 中 `pairing / wsHandshake / realEvent / noMock / viewports / pairingViewports` 全 `true`，截图 6 张（3 张配对页 + 3 张已配对页）。

- **配对链路**：6 位码在 `01:17:20.103Z` 签发、`01:17:20.489Z` 观察到认领；按钮空值时禁用、输入后启用；`POST /api/rpc` `claim_pairing` 返回成功。
- **WebSocket**：`ws://127.0.0.1:4183/ws` 握手 101，收到 `ServerHello`（`protocol_version = 1`、`magpie_detected = true`、`snapshot_seq = 1`、`latest_seq = 1`）。
- **真实事件**：注入 `update_preferences`（`timestampFormat: relative → absolute`），RPC `200 / preferences_updated`，随后收到 `preferences_changed`（`seq = 2`）。
- **已配对空态**：三视口 `regionMode = empty`、`overflowX = 0`；页面文案「守护服务已连接，暂无会话 … 游标 #2」，`fabricatedMarkers` 与 `mockMarkers` 均为空（无伪造计费/吞吐/进度数字）。
- **收尾**：`previewPortReleased = true`、`daemonPortReleased = true`、daemon 收到 SIGTERM 终止、浏览器进程已退出、停服后请求失败（端口确已释放）。
- 网络：54 条响应，错误计数全 0。

> daemon 二进制复用主检出 `target/debug/soxu-daemon.exe`（16,029,696 B，mtime `2026-11-28T15:57:48Z`）；本任务不运行 Rust 构建，因此该二进制不是在本分支新编译的，属「未随本分支重建」的既有边界。

## 7. 产物一致性核验与重建动作（单列）

**重建动作**：为判定 4176 所伺服产物是否与 `f7311fc` 一致，在本工作树执行了一次 `pnpm --dir apps/mobile-web run build:preview`（不涉及 Rust）。产物与主检出的 `dist-preview/desktop.html` **逐字节相同**（750,562 B / `1ce253e7…`），说明 4176 伺服的静态稿确为当前基线的可复现构建。该构建按 `vite.preview.config.ts` 的 `closeBundle` 钩子重写受版本控制的 `design-system/soxu/preview.html`，已按 `L-024` 立即执行 `git restore -- design-system/soxu/preview.html`，`git status` 回到只含白名单文件。

由此确认两处漂移（**均不由本 PR 修复**，因为都不在本任务 Owned Paths 内）：

1. **`design-system/soxu/preview.html` 提交版本落后一个提交**：提交版 759,834 B，是 `#279` 之前源码的产物；`f7311fc` 的构建结果是 750,562 B，且首个差异点即 `f7311fc` 新加的 `favicon` 链接。除 favicon 外整体 minify 标识也不同（旧产物 JS 体积更大，与 `#279` 精简 `DesktopWorkbench.tsx` 的方向一致）。→ 已由 `#282` 单开重建 PR 跟进（子代理 `fix-282-refresh-design-preview`），本 PR 不携带该生成物。
2. **4177 常驻 `dist` 早于 `f7311fc`**：主检出 `dist` 构建时间为 `2026-11-30 07:31`，早于 `f7311fc`（`08:57`）合入。核验结论：主 JS **字节相同**（677,338 B、同一 SHA-256），CSS 相差 `.leading-4`、`.py-px` 两个工具类，而这两个类在源码中只出现于 `apps/mobile-web/src/desktop/DesktopWorkbench.tsx`（桌面静态稿专用，不进移动端运行时）。→ 对移动 PWA 无可见影响，但严格意义上伺服产物不等于当前基线；合并前端改动后重建 `dist` 即可消除（`L-024`/`L-029`）。

## 8. 资源占用

| 进程 | 工作集 | 私有提交 | 性质 |
| :--- | ---: | ---: | :--- |
| 4176 静态预览服务（Node） | 70.6 MiB | 66.0 MiB | 常驻实测 |
| 4177 真实预览代理（Node） | 72.7 MiB | 68.6 MiB | 常驻实测 |
| 7698 守护进程（debug） | 13.9 MiB | 3.5 MiB | 常驻实测 |
| 独立栈 Node 预览代理 | 79.5–79.6 MiB | 74.5–74.7 MiB | 临时栈实测（4183） |
| 独立栈守护进程（debug） | 13.9 MiB | 3.7 MiB | 临时栈实测（7702） |
| headless Edge（验收用） | 209.4–211.4 MiB | 76.0–77.3 MiB | 临时栈实测，验收结束即退出 |

> 与 `PROGRESS.md` §3.2 的口径一致：这些是**进程级实测**，不是 PWA 单标签页估算值；浏览器侧数值属验收工具开销，用户真实使用随历史长度波动，仍为预估。

## 9. 已知限制

1. **4176 永远是 Mock**：消费 `src/desktop/preview-data.ts`，不连 daemon、不建 WebSocket，任何会话/统计数字都是演示态，不得表述为真实数据。
2. **4177 依赖 7698**：常驻实例由 `preview-real.mjs` 同时拉起预览代理与真实 daemon；daemon 停止后页面转为断开态，验收前先确认两个端口都在监听。
3. **4177 未在本轮完成配对**：常驻实例保留给人工打开，验收只覆盖未配对引导态；已配对/空态/真实事件由独立端口栈（§6）覆盖，两者证据不可互相代称。
4. **常驻实例的 `dist` 早于当前基线**（§7 第 2 条），需要重建才与服务端基线严格一致。
5. **本机缺少 Rust 重建**：临时栈复用主检出的 debug `soxu-daemon.exe`（2026-11-28），不等于在本分支重新编译的 daemon。
6. **CDP 验收是 headless 单标签**：不覆盖真实移动设备、软键盘、Safe Area 真机表现与长时可交互稳定性。

## 10. 复现与回退

- 重跑静态稿验收：§4 命令（需 4176 已在运行；`--cdp-port` 可换任意空闲端口）。
- 重跑常驻 PWA 验收：§5 命令（临时夹具不入库，需按 §5 语义重建；`--url` 可指向其他已在运行的实例）。
- 重跑全链路验收：§6 命令（自启自停；改 `-p` / `--daemon-port` / `--cdp-port` 避免端口冲突）。
- 重建产物：

```powershell
pnpm --dir apps/mobile-web run build:preview            # 静态稿 → dist-preview/desktop.html
git restore -- design-system/soxu/preview.html          # 必做：撤销该构建的受控副作用（L-024）
pnpm --dir apps/mobile-web run build                    # 真实 PWA → dist/
```

- 回退：本轮所有验收均为只读动作，未修改产品源码；唯一写操作是上述 `build:preview`（已 `git restore` 撤销受控副作用）与 `build`（输出到已忽略的 `dist/`）。如需彻底回到干净状态：`git restore -- design-system/soxu/preview.html` 后 `git status -sb` 只应剩本 PR 白名单文件；`dist/`、`dist-preview/` 均已被 `.gitignore` 忽略，可直接删除后重建。

## 11. 证据位置

| 内容 | 路径（仓库外临时目录） |
| :--- | :--- |
| 4176 静态 Mock `evidence.json` + 8 张截图 | `%TEMP%\soxu-preview-4176-20261130\` |
| 4177 常驻 PWA `evidence.json` + 3 张截图 | `%TEMP%\soxu-preview-4177-20261130\` |
| 4183 全链路 `evidence.json` + 6 张截图 | `%TEMP%\soxu-preview-4183-20261130\` |

截图与 `evidence.json` **不入库**；如需复核请按 §10 重跑并自行保留。
