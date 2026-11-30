# Soxu #286 桌面空态预览与 DPI 取证

日期：2026-11-30
工作树：`fix/286-desktop-preview`
范围：仅 GPUI 桌面壳层布局和回归约束；未扩展 M6 功能。

## 结论与根因

本机复核没有复现 GPUI 将 144 DPI 窗口按物理像素布局的缺陷。gpui-pre-windows 0.3.14 的 `handle_size_change` 把 Win32 `DevicePixels` 通过 `to_pixels(scale_factor)` 换为逻辑 `Pixels`，并将换算后的尺寸传给窗口 resize 回调。主窗口同帧诊断显示 `scale_factor=1.5`，`viewport_size` 与 `bounds().size` 一致；在 per-monitor-aware 的 Win32 客户区读数下，三者也都与物理客户区除以 DPI 比例后的逻辑尺寸一致。

先前“输入舱与 Statusbar 被顶出视口、右栏缺失”的截图来自 DPI unaware 的取证进程。该进程线程的 Win32 几何接口受到 DPI 虚拟化；脚本又把换算后的值作为物理客户区尺寸传给 `SetWindowPos` 和 `PrintWindow`，造成请求尺寸、GPUI 收到的尺寸和截图位图不在同一口径。该轮截图已作废，不作为产品缺陷证据。修正取证进程为 `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` 后，GPUI 尺寸转换正常，空态输入舱、Statusbar 和断点行为均符合布局预期。

代码增加了 `WorkbenchGeometry`，把已是逻辑像素的窗口尺寸统一换算成 Titlebar、主体与 Statusbar 的精确高度预算；壳层给三段显式高度并禁止它们 shrink，避免后续视图内容改变时挤压外层区域。未对视口再除 DPI，也未修改右栏宽度或断点。

## DPI、客户区与截图证据

Win32 取证进程显式设为 per-monitor-aware V2；DPI=`144`，scale=`1.5`。脚本以物理外框增量推导目标客户区，并调用 `PrintWindow(PW_RENDERFULLCONTENT)`。尺寸栏将物理像素与逻辑像素分开记录。

| 请求逻辑客户区 | 实测物理客户区 | 实测逻辑客户区 | 截图（仅本机临时目录） | 结果 |
|---|---:|---:|---|---|
| 1138×640 | 1707×960 | 1138×640 | `%TEMP%\soxu-286\final-1138x640.png` | Wide；左栏、中栏、右栏、输入舱和 Statusbar 全部可见 |
| 1023×640 | 1534×960 | 1022.7×640 | `%TEMP%\soxu-286\final-1023x640.png` | 宽度受物理像素取整；落在 1024 断点以下，右栏收起；中栏、输入舱和 Statusbar 可见 |
| 800×600 | 1200×900 | 800×600 | `%TEMP%\soxu-286\final-800x600.png` | 输入舱和 Statusbar 完整可见 |
| 800×480 | 1200×720 | 800×480 | `%TEMP%\soxu-286\final-800x480.png` | 最小窗口高度下 Titlebar、画布、输入舱和 Statusbar 均在位 |

显示器可用显示面积约为 1707×960 物理像素（DPI 144，对应约 1138×640 逻辑像素），因此 1280×720 与 1023×720 逻辑客户区无法实机打开。本机没有更改分辨率或系统缩放。1280×720、1023×720 的断点和高度预算由纯逻辑测试覆盖；实机以可达的 1138×640、1023×640、800×600 和 800×480 补证。

截图中 Composer placeholder 文案及控件属于空态壳层占位内容；启动壳没有载入真实会话或非空时间线。本次没有伪造模型对话数据。纯逻辑不变量覆盖不同窗口尺寸，不依赖时间线行数。

## 资源与退出

每次均启动本工作树新构建的 `soxu-desktop.exe`，取样时进程存活；脚本向该窗口发送 `WM_CLOSE`，正常退出均在 15 秒内确认。下列数值是单次 debug 空态采样，不代表 release 资源基线。

| 实测逻辑客户区 | 工作集 MB | 峰值工作集 MB | 私有提交 MB | 线程 |
|---|---:|---:|---:|---:|
| 1138×640 | 62.8 | 75.1 | 36.7 | 27 |
| 1022.7×640 | 62.9 | 73.7 | 36.6 | 27 |
| 800×600 | 68.3 | 77.9 | 42.0 | 27 |
| 800×480 | 58.8 | 67.4 | 40.3 | 27 |

debug 二进制：14,467,072 bytes；SHA-256 `398f03578ae0180a5ce8cc2cd4a4288afd38948e7b765f55a864f66c99c73e98`。

所有截图和 stderr 临时日志留在 `%TEMP%\soxu-286\`，不加入仓库。

## Release 程序版交付

`cargo build -p soxu-desktop --release --locked --offline` 在 `main = 11555d9` 上完成：415 个 crate，耗时 4 分 59 秒，Rust 1.99.1。

| 产物 | 字节 | SHA-256 | 相对 debug |
| :--- | ---: | :--- | :--- |
| `target/release/soxu-desktop.exe` | 11,443,200 | `80C6BAD3E09C0C924D7352156A4C9555722F1909AC2A435034107F3C291E69B1` | −20.9% |

启动方式：

```powershell
.\target\release\soxu-desktop.exe
```

release 在 DPI 144 / scale 1.5、`1138×640` 逻辑客户区下重新取证：`PrintWindow` 成功，四栏、输入舱与 Statusbar 全部可见；截图保存在 `%TEMP%\soxu-286\release-1138x640.png`，不提交仓库。该次尺寸调整与截图完成后的工作集为 61.6 MiB、私有提交 45.3 MiB、26 线程。

另起默认窗口做空闲长时采样：61 次、间隔 10 秒（约 10 分钟）。根进程工作集 40.82 → 41.21 MiB（均值 41.02，最大样本 41.21，区间 +384 KiB）；私有提交 29.83 → 29.68 MiB（区间 29.63–29.83）；句柄 375 → 364（峰值 375）；线程 28 → 24（峰值 28）。进程树恒为 2 个成员（`soxu-desktop.exe` + `conhost.exe`），树工作集 51.92 → 52.58 MiB（+648 KiB）。样本没有单调增长或按时间累积的会话/连接数据，末值已回落，符合空闲自动回收而非泄漏；`WM_CLOSE` 后进程在 15 秒内退出，句柄与 conhost 一并消失。证据：`%TEMP%\soxu-286\release-ui-idle-10m.json`（132,927 B，SHA-256 `311BC39A1C62F6283BD2DBD4024F38ABEC4C9E89341798897361530A86F611D2`），不提交仓库。

## 回归约束与验证边界

`WorkbenchGeometry` 的纯逻辑测试覆盖 1280×720、1023×720、800×600、800×480 与最小宽高 360×480，并断言：

- Titlebar + 主体 + Statusbar 高度等于逻辑客户区高度；
- 并排面板和中栏宽度之和等于逻辑客户区宽度；
- 1280 宽右栏 Docked，1023 宽右栏按断点收起；
- 480 高扣除固定栏后仍有主体与 Composer 占位空间。

纯逻辑测试不能证明 Win32 实际裁切；因此结合上表真实窗口截图。测试边界是当前启动壳没有公开的非空会话装载入口，实机截图只覆盖空态画布和 Composer placeholder；未声称验证了真实模型回复或完整非空时间线的 UI 内容。

执行结果：

- `cargo fmt --all --check`：通过。
- `cargo clippy -p soxu-desktop --all-targets --locked -- -D warnings`：通过。
- `cargo test -p soxu-desktop --locked`：289 passed，0 failed。
- `cargo build -p soxu-desktop --locked --offline`：通过。

## 参考索引与采用范围

- **padu**（HEAD `fbe97a38e0a1fea8a9a386bda5f969f1f0bc6d02`）：显式绑定根读取 AOCI Meta 与布局/最小宽度条目；AOCI 状态为 1086 Entries。CodeGraph 显式绑定该根查询 GPUI desktop panel allocation，发现侧栏、右栏在可见时保留各自最小宽度并优先从右栏回收超额宽度，再保护主栏最小宽度。参考采用点是先定义可用几何预算、保护主工作区，再布局固定面板；其具体 panel 类型与拖拽状态没有移植到 Soxu。
- **paseo**（HEAD `7bcd598f09315334b8ae72a7da927b43ba70d809`）：显式绑定根读取 Legacy AOCI Header（202 Entries）。CodeGraph 显式绑定根查询 workspace pane、terminal resize 与 flex 布局；索引报告解析缺口，查询结果以 React Native/TypeScript 终端和侧栏实现为主。对本任务的 GPUI 空态根因没有直接实现可复用；按仓库源码 `rg` 回退核对 `flex:1`、`minHeight:0`、`flexShrink:0` 约束，仅采用“内容区可 shrink、固定壳层不 shrink”的概念，并按 GPUI/Rust 自己的布局树实现。
- 参考仓库索引只读复用；没有复制、重建、同步或维护参考索引。目标 Soxu AOCI 收尾另行执行。

目标 Soxu 本次完整 AOCI 正文交付 309/309 条，Challenge 为 8/10，Attestation `partial`；本记录不声称完整系统认知可靠。布局判断绑定于本 Issue 源码、gpui-pre-windows 0.3.14 的尺寸转换源码、上述运行时同帧读数及实机截图。

## #210 非空夹具预览（2026-11-30）

本节记录 `feat/210-gpui-session-fixture` 新增的只读夹具入口。**这是夹具预览，不替代真实 Daemon 会话**：启动时仅读取用户指定的 JSON 文件，不连接 Daemon、不访问网络、SQLite 或 Git；文件读取、反序列化和保留裁剪都在 GPUI 启动前完成，渲染只消费内存快照。

启动方式（从仓库根目录执行）：

```powershell
.\target\release\soxu-desktop.exe --preview-fixture .\crates\soxu-desktop\tests\fixtures\session-preview.json
```

夹具 schema 版本为 1，包含 `turns`、`rows`、可选 `live_steps` 和 `pins`。行类别覆盖用户消息、助手消息、工具卡、审批卡、提问卡、检查点与实时步骤；示例内容为中性中文。装载器校验版本、行/轮次 ID、行序和钉住轮次引用，然后通过既有 `TimelineSnapshot::new_with_retention` 应用默认 500 轮 / 8 MiB 保留策略。600 轮回归覆盖活跃、待审批和选中轮次的钉住语义。

程序版证据：release 构建命令为 `cargo build -p soxu-desktop --release --locked --offline`，使用 Rust 1.99.1、Node 26.13.1 与 pnpm 12.21.0。二进制留在 `target/release/soxu-desktop.exe`，大小 11,517,440 bytes，SHA-256 `1fb60be0e9c0473db7aec885dce5d8edb69e9a0fd06b6ac8f9873d350a0ae7f3`。单元与集成测试共 296 项通过（294 单元 + 2 集成），clippy、格式检查与增量 `check-all` 均通过。

布局缺陷与修复：非空夹具在逻辑 `1138×640`（DPI 144 / scale 1.5、右栏并排）时，时间线以整窗宽度取 760px 阅读列，超过实际中栏（498px）后两侧溢出并被裁切。修复在 `crates/soxu-desktop/src/layout.rs` 新增 `WorkbenchGeometry::canvas_content_width(reserved_width)`，对「760px 阅读上限」「实际中栏宽度」「导航轨保留宽度」三者取小；`timeline/view.rs::render` 改用该值，并扣除导航轨实际占宽（20px）。`1023×720` 与 `800×600` 右栏收起时仍为 760px，无行为回退，新增纯逻辑单测覆盖 1280×720、1138×640、1023×720、800×600、360×480 与零宽/超大保留宽度。

修复后实机取证（不经 Anode，直接启动 release 二进制）：DPI 144 / scale 1.5，逻辑 `1138×640`，`PrintWindow` 成功，截图为 1707×960 物理像素、55,857 B、SHA-256 `0dc07579c459ae006a1f215bdfaccd28a8543595c5cc99b4845c5159f5ee94eb`，仅存 `%TEMP%`，不提交仓库。像素复核：内容区为物理 401–1118，导航轨占 1118–1148 并在内容区右侧独立占位；助手标题「助手」、正文首字「这」、工具卡左右描边与用户气泡右侧圆角均完整，左右无裁切（修复前同一夹具下助手首字与左侧描边被切）。

仍未闭合：`800×600` 修复后夹具截图与至少 5 分钟非空会话资源采样未取得（Anode 独立桌面启动仍因 Windows 登录 `disconnect reason 2055` 失败）。上述数值与截图只属于当前 release 二进制，不得用旧二进制（`E129DCA5…`）的截图或采样冒充。测试证明的是夹具解析、保留模型与布局纯逻辑，不代表 800×600 真实窗口或长时资源结论。后续采集使用 `scripts/collect-runtime-metrics.ps1 -ProcessId <PID> -SampleCount 31 -IntervalMilliseconds 10000 -IncludeDescendants -Json` 采样约 5 分钟；截图与日志仅保存在系统临时目录或 `target/`。

AOCI 状态：目标 Soxu 完整 Overview 首块被宿主截断，已按任务书停止认知链；未读取溢出内容或以旁路补答。收尾 Maintain 发现仓库既有全局漂移并签发 15 个候选，响应同样被宿主截断，未提交候选、未声称治理对齐。当前 AOCI 认知未验证，维护批次待输出链可完整传输后由主控续办。参考索引状态只证明 padu 与 paseo 的索引资产可用；padu CodeGraph 查询支持“活跃轮次/后台工作阻止回收”这一参考原则，t3code CodeGraph 查询限定在 contracts/client-runtime；没有把参考索引状态表述为完整认知校验。
