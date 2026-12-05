# Soxu #309 桌面端 r4 真机验收

2026-12-05 在 Windows 11 Pro 26H2、Anode 0.11.4 后台 Session 4 复验。起点为 Wave 1–3 合入后的 `e7f850c77f`。`e52da29066` 修复窄屏左抽屉，`3d8c80cd34d0447295133b48ee7f187e0e457cab` 增补真实点击与键盘回归，并作为全部最终截图和 r4 二进制绑定的源码提交。改前对照使用 [#330 基线](desktop-preview-qa-baseline-2026-12-02.md)。

四视口 × 四模式实际出帧 16/16，79 张 PNG 与同名 sidecar 通过 `verify-evidence.ps1 -FailOnMissingSidecar`。完整 SHA 表及截图索引见 [验收矩阵](desktop-preview-qa-matrix-2026-12-05.md)，预览目录、ZIP 和冷启动结果见 [r4 交付记录](desktop-preview-r4-release-2026-12-05.md)。

## 环境与方法

- `mise-doctor.ps1` 实测 Rust 与 Cargo 1.99.1、rustfmt 1.10.0-stable、Clippy 0.1.99、Node 26.13.1、pnpm 12.21.0、Python 3.13.17。PowerShell 7 进程载入 `mise env --json` 并固定 `CARGO_TARGET_DIR` 到 F 盘本工作树内的 `target`。
- `cargo build --release --locked --jobs 1 -p soxu-desktop -p soxu-daemon` 经 `scripts/cargo-slot.ps1` 执行。从 `%TEMP%/soxu-qa-309-r4/bin/` 的已验哈希副本运行。daemon 与桌面显式使用 `127.0.0.1:18699`，数据目录为 `%TEMP%/soxu-qa-309-r4/data/`。启用本次所需的工作区登记、Diff、文件树、脚本与受控终端能力位。
- Anode viewer 保持隐藏。座席临时切至 1920×1080、100% 缩放。按窗口尺寸为 `PrintWindow(PW_RENDERFULLCONTENT)` 建图，再按 `ClientToScreen` 实测偏移 `8,0` 裁剪客户区；取证线程使用 Per-Monitor V2。PNG 在 96 DPI 下同时是物理和逻辑尺寸，sidecar 带窗口尺寸、座席、PID、时刻与源码提交。未采集可归因的 RPC request ID，sidecar 以 `n/a` 表示；F6 用界面在途计数和受控状态见证。
- AOCI 全量交付在宿主输出截断，依 `L-004` 停止完整认知链并回退到绑定当前提交的源码。验收以设计规范、实际源码、仓库基线和真机交互为依据，参考仓库既有索引为可选入口，本次未调用。

## F1–F6 改后复核

| 项 | 实际操作及结果 | 证据 |
| --- | --- | --- |
| F1 断线告警 | 对已连接的同一客户端停止并重启隔离 daemon。断线帧显示输入舱红色告警；重连帧恢复绿点与 `守护进程已连接`，告警自动消失。 | `f1-down`、`f1-up` |
| F2 左缘与左抽屉 | 1280×720、1120×720 的中栏左边界为客户区 x=260，助手文本和工具卡从 x=276 起，保留 16px；抽屉切换后回宽屏复核。800×600、800×480 分别实测 `Ctrl+B` 和左栏按钮打开，`Esc` 或点击遮罩关闭；宽度回到 1120px 时成为并排栏。1000px 左栏并排、右栏为抽屉由 GPUI 窗口测试覆盖。 | `matrix-fixture-*`、`f2-left-*`、`f2-escape-*`、`f2-scrim-*`、`f2-widen-*` |
| F3 设置 | `Ctrl+,` 打开设置，外观标签与控件分列。设置「快捷键与关于」中触发 `ShortcutRecorder`，键入 `Ctrl+Shift+K` 后显示 `ctrl-shift-k`，启用「恢复默认」；点击恢复后显示 `Ctrl+K`。录制保存范围为当前进程。 | `f3-appearance`、`f3-settings-shortcuts-*`、`f3-shortcut-recording-*`、`f3-shortcut-recorded-*`、`f3-shortcut-reset-*` |
| F4 过滤 | 变更对比、文件树和脚本页签首次进入时均为空值，淡色提示可见，脚本框无 `paseo.json` 预填。三框均实输 `src/中文`。第一次 `Esc` 清空并保留输入焦点，第二次 `Esc` 把焦点送回「工作区检视器」。使用 Anode 的 Unicode 文本注入，未覆盖中文 IME 候选窗。 | `f4-{diff,files,scripts}-{default,typing,clear,focus-return}` 与 `logs/uia-filter-*.json` |
| F5 受控终端 | 无工作区选择时终端展示「请在左栏选中工作区」。经原生选择器登记隔离 Git 工作区，选中 `main` 后进入终端页签，启动产品自选的 Windows PowerShell 5.1 ConPTY。按校准后的 UIA 正文中心坐标 `seat(1098,420)` 点击，用 Anode 逐键扫描码键入 `echo r4` 并按回车，看到 `r4` 和新提示符。`get-chi` + `Tab` 补全 `Get-ChildItem`，`Ctrl+L` 清空本地缓冲，`Esc` 还焦右栏。 | `live-picker-result`、`f5-guide`、`f5-open`、`f5-command`、`f5-tab`、`f5-clear`、`f5-escape` |
| F6 刷新 | 无 daemon 时点击右栏刷新，出现带重连指引的警告 Toast。在线时短暂暂停本次隔离 daemon 共 1161 ms，为待处理的真实请求保留取帧窗口。点击刷新后显示「正在读取变更」，状态栏在途 1；恢复守护进程后真实 Diff 返回，在途回 0。 | `f6-offline-after`、`f6-online-before`、`f6-online-loading`、`f6-online-settled` |

左抽屉的原 P1 是实际产品缺陷，修复在 `e52da29066`。终端的初次 P1 判定已更正。早期测试混用了校准前的绝对坐标与 Unicode 注入。使用当前客户区和扫描码重测后，原生产实现即能执行命令、补全、清屏与还焦。`3d8c80cd34` 单独补强实窗回归，从鼠标点击和 Tab 导航走到真实 `WritePty` 请求，不以编程聚焦代替输入链。既有六类卸载还焦用例继续通过。

## 原生 UI Automation

使用 `anode inspect <windowId> --json --max-elements 500 --max-depth 20`。静态夹具主窗口样本 42 节点，终端态样本 48 节点，均未截断。

| 控件 | 实际可访问名称 | 实测 UIA role |
| --- | --- | --- |
| 主窗口 / 系统标题栏 | `Soxu` | `Window` / `TitleBar` |
| 自绘最小化、最大化、关闭 | 画面中可见，所采快照仅返回标题栏、系统菜单节点 | 未单独暴露三键 |
| 左右侧栏开关 | `切换左侧栏`、`切换右侧栏` | `Button` |
| 设置入口 | `设置` | `Button` |
| 输入舱 | `输入指令` | `Edit` |
| 右栏 | `工作区检视器`、`检视器页签` | `Group`、`Tab` |
| 四个页签 | `变更对比`、`文件树`、`脚本`、`终端` | `TabItem` |
| 三个过滤框 | `过滤变更文件路径`、`过滤工作区文件路径`、`过滤脚本名称或标识` | `Edit` |
| 终端正文 | `受控终端。Tab 补全，Esc 返回检视器` | `Group`，可聚焦，输出行作为文本；应用代码使用 AccessKit `Role::Log` |

UIA 首次和重绘后的可见节点数偶有差异。表内角色取实际出现的节点，三个窗口键保持实际暴露限制。物理键盘上的读屏播报、真屏 90Hz+、以及整个 Issue 的 Agent 提交、审批、PWA 链路仍待专项验收。

## 帧探针

`SOXU_FRAME_LOG` 分别输出 `frames/normal.tsv` 与 `frames/reduced.tsv`。两组复用同一夹具与动作，先切换并排左栏，再缩窗操作左右抽屉、开关命令面板并连续输入。减弱动效通过设置开关启用，状态见 `frames-reduced-confirmed`。

| 动效 | 动作 | 探针样本数 | 帧间隔样本数 | P50（ms） | P95（ms） | UI 渲染均值（ms） |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 正常 | 侧栏／抽屉 | 25 | 24 | 31.33 | 481.67 | 1.94 |
| 正常 | 命令面板 | 6 | 5 | 187.63 | 249.00 | 2.49 |
| 正常 | 连续输入 | 38 | 37 | 31.41 | 62.78 | 1.15 |
| 减弱 | 侧栏／抽屉 | 10 | 9 | 218.57 | 2686.00 | 1.81 |
| 减弱 | 命令面板 | 6 | 5 | 187.37 | 250.34 | 1.62 |
| 减弱 | 连续输入 | 37 | 36 | 31.23 | 62.45 | 0.96 |

分位数按最近秩法计算，每段剔除承接上个阶段的第一个间隔。这里的 `cpu_ms` 是 UI 线程从根视图开始到绘制标记的经过时间。帧间隔包括动作之间的停顿和无新增根绘制的空档，尤其是减弱动效的侧栏样本，不能换算成持续显示器刷新率。Anode doctor 将该会话标注为软件渲染环境，并报告 `DWMFRAMEINTERVAL` 未设置、30 fps 上限；物理 90Hz+ 未实测。

## 门禁与收尾

`cargo fmt --all -- --check`、单作业桌面 Clippy、单作业桌面全套测试均通过。全套测试包含 512 项库测试，合计 555 项通过。`scripts/check-all.ps1` 按 `soxu-desktop` 增量范围、Cargo `--jobs 2` 和 `RUST_TEST_THREADS=1` 执行，退出 0。`verify-evidence.ps1 -FailOnMissingSidecar` 退出 0。GUI 取证结束后关闭本次启动的 Soxu 进程，恢复 Session 4 为 `1280×720 @ 100%` 并释放租约。两个端口终态监听与 Soxu 进程残留均为 0。
