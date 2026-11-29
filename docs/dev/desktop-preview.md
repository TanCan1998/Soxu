# 桌面工作台静态预览

桌面工作台（`apps/mobile-web/src/desktop/DesktopWorkbench.tsx`）的单文件静态预览，
用于在没有 Daemon、没有真实代理 CLI 的环境下审阅桌面端布局、令牌与交互骨架。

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
