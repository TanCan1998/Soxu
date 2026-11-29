# 桌面工作台静态预览

桌面工作台（`apps/mobile-web/src/desktop/DesktopWorkbench.tsx`）的单文件静态预览，
用于在没有 Daemon、没有真实代理 CLI 的环境下审阅桌面端布局、令牌与交互骨架。

> **本文只描述静态预览（Mock 数据）。** 需要「真实 Daemon 连接」的预览请用
> [`real-preview.md`](real-preview.md) 的 `preview:real`（默认 `127.0.0.1:4177`，真实配对 +
> WS + 真实事件）。两者可同时运行、互不影响；静态预览不得表述为真实 Daemon 预览。

## 快速开始

```powershell
# 1. 构建单文件预览（产出 apps/mobile-web/dist-preview/desktop.html）
pnpm --dir apps/mobile-web run build:preview

# 2. 一行启动静态预览服务（默认 127.0.0.1:4176）
pnpm --dir apps/mobile-web run preview:desktop
```

打开 <http://127.0.0.1:4176/desktop.html>。`Ctrl+C` 退出并释放端口。

## ⚠️ 构建会重写受版本控制的生成物（L-024）

`build:preview` 的 Vite 插件（`emitStandalonePreviewPlugin`）会把
`dist-preview/desktop.html` 复制到 **`design-system/soxu/preview.html`**，
而后者是**随 Git 版本化**的生成物。构建后必须还原，绝不可带入提交：

```powershell
git restore -- design-system/soxu/preview.html
git status -s   # 应为空
```

`preview:desktop` 本身**只读取** `dist-preview/`，不构建、不改写 `design-system/soxu/preview.html`。

## 数据来源与限制（务必先读）

- 页面消费 `apps/mobile-web/src/desktop/preview-data.ts` 中的**全量 Mock 数据**：
  `DesktopWorkbench` 不建立任何 WebSocket / HTTP 连接，不依赖 `soxu-daemon`。
- 因此以下内容一律为**演示态**，不代表真实运行结果：工作树列表、diff 文件与行、
  审批项、待确认问题、会话统计（token / 成本 / 缓存命中）、状态栏里的
  「本地守护服务 127.0.0.1:7698」「协同网关 127.0.0.1:3425」、子代理耗时；
  在输入舱发送指令后出现的「助手回复」也是前端本地模拟文本，**不是模型真实输出**。
- 真实 Daemon 配对后的已认证 shell、真实流式增量、真实工具调用与权限审批链路
  **不在本预览覆盖范围内**，需真实 Daemon 环境验证。

## 命令选项

```text
node scripts/preview-desktop.mjs [选项]

  -p, --port <端口>    监听端口，默认 4176
      --host <主机>    监听地址，默认 127.0.0.1
      --root <目录>    预览产物目录，默认 apps/mobile-web/dist-preview
  -h, --help           显示帮助
```

环境变量（优先级低于命令行参数）：
`SOXU_DESKTOP_PREVIEW_PORT`、`SOXU_DESKTOP_PREVIEW_HOST`、`SOXU_DESKTOP_PREVIEW_ROOT`。

通过 pnpm 透传参数：

```powershell
pnpm --dir apps/mobile-web run preview:desktop -- --port 4177
```

### 错误行为（刻意设计）

| 情形 | 行为 | 退出码 |
|---|---|---|
| `dist-preview/desktop.html` 不存在 | 打印构建指引（含 L-024 还原提醒）后退出，**不静默构建** | 1 |
| 端口已被占用 | 打印占用地址与显式换端口示例后退出，**不自动换端口**（避免误开旧页面） | 1 |
| 参数非法（端口越界、未知参数、缺少取值） | 打印用法后退出 | 2 |
| `Ctrl+C` / `SIGINT` / `SIGTERM` | 关闭监听、断开残留连接后退出 | 0 |

服务对同一份产物始终返回 `Cache-Control: no-store`，避免浏览器缓存让你看到旧页面。

## 真实浏览器验收（可选）

`verify:desktop` 对已启动的预览做真实浏览器（系统 Edge / Chromium）渲染与交互验收：
三个视口（1440×900 / 1024×768 / 390×844）无水平溢出、左栏 / 时间线 / 输入舱 / 右栏
Inspector 关键区域可见，并真实点击主题切换、设置弹窗、Diff 页签与输入舱发送。

```powershell
# 终端 A
pnpm --dir apps/mobile-web run preview:desktop

# 终端 B
pnpm --dir apps/mobile-web run verify:desktop
# 自定义：--url / --out / --edge <浏览器路径> / --cdp-port / --viewports 1440x900,1024x768
```

- 脚本**只使用 Node 内置模块**（手写最小 CDP WebSocket 客户端），零新增依赖。
- 不预设本机绝对路径：浏览器自动探测 Edge/Chromium，可用 `--edge` 或
  `SOXU_BROWSER_PATH` 覆盖；截图与 `evidence.json` 默认写入系统临时目录
  `soxu-desktop-preview-evidence/`，可用 `--out` 覆盖，**不会写入仓库**。
- 它**不是** `preview:desktop` 的依赖：没有浏览器或没有桌面环境时，预览仍可正常使用。
- 找不到浏览器时以退出码 2 明确降级并提示如何指定路径，不会伪装成通过。
- 证据里的 `servedHtmlBytes` 是**真实 UTF-8 字节数**（`Buffer.byteLength`）。中文页面下
  `String#length` 是 UTF-16 码元数、会低报（实测 743,023 码元 vs 759,931 字节），
  该值另记为 `servedHtmlChars`，不可互相冒充。

## 可用性巡检结论（`#246`）

在独立工作树 `docs/246-preview-audit`（基线 `f7ca52a`）内复核，工具链取 `mise.toml` 锁定值
（Rust 1.99.1 / Node 26.13.1 / pnpm 12.21.0）。使用 4177 端口巡检，避免与主控常驻的 4176 冲突。

| 验收项 | 实测结果 |
|---|---|
| `build:preview` | 成功，`dist-preview/desktop.html` = 759,931 字节（gzip 209.26 kB） |
| `preview:desktop -- --port 4177` | HTTP 200，759,931 字节，`content-type: text/html; charset=utf-8`，`cache-control: no-store`，`<title>Soxu</title>` |
| 回环绑定 | 仅监听 `127.0.0.1:4177`；经本机非回环地址访问被拒绝 |
| `verify:desktop` 三视口 | 1440×900 / 1024×768 / 390×844 全部通过，`overflowX = 0`；1440 展示左栏 + 时间线 + 输入舱 + 右栏，1024 收起右栏，390 只留时间线 + 输入舱 |
| 交互验收 | 主题切换（dark↔light）、设置弹窗点击打开 / Esc 关闭、Diff 页签「变更对比 → 产物 → 变更对比」往返、输入舱真实键入并发送回显清空，5 项全部通过；截图 8 张 |
| 错误路径 | 缺产物 → 退出码 1；端口占用 → 退出码 1；端口越界 / 未知参数 / 缺取值 → 退出码 2；预览未启动时 `verify:desktop` → 退出码 2 并给出启服指引；目录穿越 → 403；缺失资源 → 404；非 GET/HEAD → 405 |
| 中断退出（`CTRL_BREAK_EVENT`） | 优雅关闭监听、连接被拒绝、端口释放，退出码 0 |

证据（`evidence.json` 与 8 张 PNG）**写在仓库外**，例如：

```powershell
pnpm --dir apps/mobile-web run verify:desktop -- `
  --url http://127.0.0.1:4177/desktop.html `
  --out <仓库外目录>/soxu-246/evidence
```

任何 `dist-preview/`、截图、`evidence.json` 都不得进入提交。

### Windows 下自动化投递中断信号的本机实测限制

本机该自动化子进程场景（helper `AllocConsole` 后于同一控制台启动 node）实测：
`GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0)` 返回成功，但目标子进程未收到，连调用方自身的控制台
处理器也未触发。因此自动化回归改用可可靠投递的 `CTRL_BREAK_EVENT` 验证**同一 `shutdown()`**
路径——脚本同时注册了 `SIGINT` / `SIGTERM` / `SIGBREAK`，三者共用同一个 `shutdown()`。

这不等于「`CTRL_C_EVENT` 在任何环境都无法投递」，也**不构成人工 `Ctrl+C` 的验证证据**：
人工键盘 `Ctrl+C` 仍未自动验证，仅由同路径的 `CTRL_BREAK_EVENT` 间接覆盖。

### 本次巡检明确未覆盖

- 真实 Daemon 配对后的已认证 shell、真实流式增量、工具调用与权限审批链路；
- 真实模型回复（输入舱回显是前端本地模拟文本）；
- 真实工作树扫描、真实 Diff 计算、真实 token / 成本统计。

上述内容均为演示态，不能作为 Daemon 功能可用性证据。

## 2026-11-30 复测（`#256` 收口）

在常驻预览服务（`127.0.0.1:4176`）上复测，未重新构建、未修改仓库：

| 项目 | 实测 |
| :--- | :--- |
| HTTP | `200`，`759,931` 字节，`text/html; charset=utf-8`，`Cache-Control: no-store` |
| 视口 | 1440×900 / 1024×768 / 390×844 全部通过，`overflowX = 0` |
| 交互 | 主题切换与切回、设置弹窗打开及 Esc 关闭、Diff/产物页签往返、输入发送回显：全部通过 |
| 资源 | 预览 Node 进程约 `70.2 MiB` 工作集 |
| 证据 | 8 张截图与 `evidence.json` 写入系统临时目录，未入库 |

未覆盖范围与上文一致：静态 Mock，不接 Daemon/WS；真实配对、认证 shell、模型回复、流式输出、工具调用、审批、真实工作树/Diff/token 统计均未验证。

## 真实预览入口（`#264`）

`#264` 补齐了与本文并列的**真实预览**入口，边界如下：

| 维度 | 静态预览（本文） | 真实预览（[`real-preview.md`](real-preview.md)） |
| :--- | :--- | :--- |
| 命令 | `preview:desktop` | `preview:real` |
| URL | `http://127.0.0.1:4176/desktop.html` | `http://127.0.0.1:4177/` |
| 页面 | `desktop.html`（`DesktopWorkbench` 设计稿） | 真实 PWA（`src/main.tsx`） |
| 数据 | `preview-data.ts` Mock | 真实 daemon 快照 + WS 增量事件 |
| 前置 | `build:preview` | `pnpm run build` + 已有 `soxu-daemon` 产物 |
| 验收 | `verify:desktop` | `verify:real-preview`（另有无残留负向回归 `test:real-preview`） |

真实预览的证据口径（配对响应、WS `101` 与 `ServerHello`、真实 `preferences_changed` 事件、
三视口 `overflowX`、工作集采样、端口释放）见 `real-preview.md` 第 6 节。静态预览的
`build:preview` 仍会重写受版本控制的 `design-system/soxu/preview.html`（L-024），真实预览
不构建前端、也不改写该文件。
