# Soxu #360 Wave F3 桌面端 r5 真机验收

2026-12-07 在 Windows 11 Pro 26H2（build 26300）、Anode 0.11.4 后台 Session 4 完成。产物源码基线为 `359e0c35da5cf7209db2835058ab86c0bfa8ae3a`，即 PR `#377`、`#378`、`#379` 依次合入后的 `origin/main`。

本轮共采集 **64** 张客户区截图，每张均有同名 sidecar，`scripts/verify-evidence.ps1 -FailOnMissingSidecar -RequireInteractionChain` 退出 0。逐张 SHA-256 与交互说明见[验收矩阵](desktop-preview-qa-matrix-2026-12-07.md)，预览包与冷启动核对见 [r5 交付记录](desktop-preview-r5-release-2026-12-07.md)。

## 环境与方法

- `scripts/mise-doctor.ps1` 实测 rustc、cargo 1.99.1，rustfmt 1.10.0-stable，Clippy 0.1.99，Node 26.13.1，pnpm 12.21.0，Python 3.13.17。宿主 PowerShell 7 进程载入 `mise env --json`，`CARGO_TARGET_DIR` 固定为本工作树内 `target`。
- `cargo build --release --locked --jobs 2 -p soxu-desktop -p soxu-daemon` 经 `scripts/cargo-slot.ps1` 执行，耗时 1 分 42 秒。运行副本取自 `bin/`：`soxu-desktop-preview.exe` SHA-256 `8FC34B03A49DA270FCC9E268173C8864CCA93D95DAF35A40329DDBE7D899056F`，`soxu-daemon.exe` `FE857FD9A29DCC08E247F97D20F71ADDD0EE0C0B7FD08A0BA99F58C7F46B3C43`。
- 桌面程序一律由 `anode exec → cmd.exe` 在后台 Session 4 启动，`viewerVisible=false`、`viewOnly=true`，全程未执行 `anode show`，未向主桌面发送输入。子进程显式覆写 `LOCALAPPDATA`、`APPDATA`、`HOME`、`SOXU_DAEMON_ADDR=127.0.0.1:18699`，隔离 daemon 使用临时数据目录并声明所需能力位。
- 取图以窗口尺寸 `PrintWindow(PW_RENDERFULLCONTENT)` 建图，再按 `ClientToScreen` 实测偏移裁剪客户区；取证线程为 Per-Monitor V2，96 DPI 下 PNG 同时是物理与逻辑尺寸。sidecar 首行含 `method`／`request_id`／`behavior`／`result`，第二行记录客户区、窗口、偏移、DPI、座席、PID、时刻与源码提交。
- 视口通过 `SetWindowPos` 精确校准到目标客户区并在写盘前复核实际尺寸，再缩窗截图。所有截图在同一座席 1920×1080 临时分辨率下完成，结束恢复 `1280×720 @ 100%`。

## 三项 P1 的发现与复验闭环

本轮前序基线在实机捕获中暴露三项真实 P1，均由独立修复 PR 合入 `main` 后在本轮统一复验。

| 编号 | 缺陷与根因 | 修复 | 本轮复验证据 |
| --- | --- | --- | --- |
| P1-1 | 首次引导可见时 `Ctrl+,` 仍在后方叠开设置并夺焦；设置分段控件按整条总宽等分单格宽，11 处调用互相压字 | PR `#377`（`8174b97`） | `p1` 组已归档于旧基线；本轮 `c-onboarding-step1`、`c-settings-*` 七分区与 `b-settings-*` 六组合实测主题分段宽 75／76／75 px、UIA 相邻控件零横向重叠，全部分区按钮完整 |
| P1-2 | 输入舱左控制行 ARIA 文本与 28 px 图标按钮叠撞；Dark→Light 后已挂载 Markdown 正文残留近白字 | PR `#378`（`05d4bcf`） | `a-rich-dark-1280x720` 与同 PID、同客户区的 `a-rich-light-1280x720` 对照，正文即时转为深色；`800×480` 与 `1280×720` 下 `+`、权限、`@移交` 三项分离且零叠字 |
| P1-3 | 长 Toast 越过客户区右边界并推出关闭按钮 | PR `#379`（`359e0c3`） | `p3-toast-theme-settled-1280x720`：UIA 提示范围 `x=912`、宽 324，右缘 1236 < 客户区 1288；点击关闭后提示消失（`p3-toast-dismissed`）；`p3-toast-800x480` 窄窗红色描边最右像素 747，右留白 52 px |

P1-3 的对照来自归档的 `05d4bcf` 基线同一场景：红色描边最右像素触及 1279（图像右缘 0 留白），UIA 提示框右侧 1310 超出客户区 22 px。

## 矩阵 A：五视口 × 双主题与多场景夹具（14 张）

`rich.json` 在同一 PID 内先深色后浅色，各采集 5 个视口；`empty.json` 与 `stress-200-turns.json` 各采集 `1280×720`、`1120×720`。

| 视口 | 深色 | 浅色 | 断点行为实测 |
| --- | --- | --- | --- |
| 1280×720 | `a-rich-dark-1280x720` | `a-rich-light-1280x720` | 四栏并排，左 264 px、右 380 px，阅读列上限 760 px 内居中 |
| 1120×720 | `a-rich-dark-1120x720` | `a-rich-light-1120x720` | 右栏以 1120 px 阈值边界呈并排态 |
| 960×640 | `a-rich-dark-960x640` | `a-rich-light-960x640` | 左栏并排、右栏降级为抽屉入口 |
| 800×600 | `a-rich-dark-800x600` | `a-rich-light-800x600` | 左右栏均为抽屉，输入舱三态键位完整 |
| 800×480 | `a-rich-dark-800x480` | `a-rich-light-800x480` | 矮视口压缩，输入舱控制行不叠字、无横向溢出 |

16 次出帧全部通过；`empty` 与 `stress-200-turns` 在两种宽度的首帧均正常渲染，200 轮夹具的导航轨刻度与虚拟滚动可见。

## 矩阵 B：三语言 × 双主题（12 张）

`1280×720` 下经设置中心真实切换 `zh-CN`／`zh-TW`／`en-US`，每种语言各采集设置页与主窗口的深、浅两态。

| 语言 | 深色 | 浅色 | 分区与文案核对 |
| --- | --- | --- | --- |
| `zh-CN` | `b-settings-zh-CN-dark`、`b-main-zh-CN-dark` | `b-settings-zh-CN-light`、`b-main-zh-CN-light` | 7 个分区按钮齐全，主题/行距/时间戳分段零重叠 |
| `zh-TW` | `b-settings-zh-TW-dark`、`b-main-zh-TW-dark` | `b-settings-zh-TW-light`、`b-main-zh-TW-light` | 标题「閒置工作台」、搜索「搜尋工作階段、檔案或系統指令…」等顶栏文案即时切换 |
| `en-US` | `b-settings-en-US-dark`、`b-main-en-US-dark` | `b-settings-en-US-light`、`b-main-en-US-light` | 「Idle Workbench」「Search sessions, files, or commands...」即时切换，无乱码、无溢出截断 |

三种语言下 `Segmented` 与分区标题均未出现挤压或截断；UIA 每次切换后仍能唯一解析到语言按钮与主题 `RadioButton`。侧栏与右栏的局部中文见「观察项」第 1 条。

## 矩阵 C：Popup / Modal 与关键交互（31 张）

| 项 | 实测 | 证据 |
| --- | --- | --- |
| 首次引导 | 首启即出现遮罩与三步步进，引导可见时 `Ctrl+,`、`Ctrl+K` 均被阻断（设置未打开、命令面板输入框 0 个） | `c-onboarding-step1` |
| 命令面板 | `Ctrl+K` 打开，输入 `set` 后结果收窄；`Esc` 关闭并把焦点还给标题栏搜索触发器（UIA 焦点落在「搜索会话 / 文件 / 命令...」） | `c-palette-open`、`c-palette-filter`、`c-palette-closed` |
| 7 分区设置 | 外观与主题、字体与排版、代理与路由器、工作区与 Git、安全与审批红线、移动遥控与配对、快捷键与关于逐一切换，分区标题与控件完整 | `c-settings-appearance`、`c-settings-fonts`、`c-settings-agents`、`c-settings-workspace`、`c-settings-security`、`c-settings-remote`、`c-settings-shortcuts` |
| 窄屏左抽屉 | `800×600` 与 `800×480` 由 `Ctrl+B` 打开，`Esc` 关闭；关闭后焦点回到标题栏搜索触发器 | `c-drawer-left-800x600`、`c-drawer-closed-800x600`、`c-drawer-left-800x480` |
| 右栏 5 页签 | 连接隔离 daemon 后依次切换 变更对比／产物／工作区文件／脚本／终端，各页签空态与能力降级提示正常 | `c-daemon-connected`、`c-rightpanel-diff`、`c-rightpanel-artifacts`、`c-rightpanel-files`、`c-rightpanel-scripts`、`c-rightpanel-terminal` |
| 输入舱权限胶囊 | 点击「执行权限：询问确认（Alt+P 循环）」6 次，标签保持「询问确认」；golden 夹具代理未声明权限能力集，桌面按能力子集回退，未出现越权档位 | `c-permission-1` 至 `c-permission-6` |
| 收件箱 | 左栏「收件箱」打开分诊抽屉，空态与分组可见，`Esc` 关闭 | `c-modal-inbox` |
| 手机配对 | 设置「移动遥控与配对」点击「打开配对弹窗」打开 `手机遥控配对`，扫码配对／局域网直连／加密中继三页与设备列表完整 | `c-modal-pairing` |
| 工具坞 | 悬停标题栏工具坞展开 `Magpie 诊断`、`定时任务`、`扫码配对`、`导入本机历史`、`提交变更` | `c-tool-dock` |
| 环境诊断 | 设置「代理与路由器」点击「重新探测」，得到「当前守护进程未提供环境诊断能力」的可执行降级提示，未把未协商能力当作可用 | `c-diagnostics-probe` |

## 矩阵 D：原生 UI Automation

`anode inspect <windowId> --max-elements 500 --max-depth 20 --json`，44 份快照保存于取证目录 `logs/uia-*.json`，均未截断（`truncated=false`）。主窗口静态夹具样本 44 节点，设置外观样本 92 节点，配对弹窗 51 节点，终端页签 35 节点。

| 控件 | 可访问名称 | 实测 role |
| --- | --- | --- |
| 主窗口与系统标题栏 | `Soxu` | `Window`、`TitleBar` |
| 工作台根与菜单 | `Soxu 工作台`、`系统菜单栏` | `Group`、`MenuBar` |
| 左右栏开关 | `折叠或展开左侧栏`、`折叠或展开右侧审阅栏` | `Button` |
| 搜索触发器 | `搜索会话、文件或系统指令...` | `Button` |
| 工具坞与主题、设置 | `更多工作台工具（悬停自动展开）`、`切换明暗主题`、`系统设置` | `Button` |
| 侧栏入口 | `收件箱`、`打开工作区…`、`导入本地历史`、`新建快速对话` | `Button` |
| 分栏热区 | `调整左栏宽度`、`调整右栏宽度` | `Separator` |
| 右栏与页签 | `工作区检视器`、`检视器页签`、`变更对比`、`产物`、`工作区文件`、`脚本`、`终端` | `Group`、`Tab`、`TabItem` |
| Diff 工具条 | `Diff 基准选择`、`单栏`、`未提交改动`、`过滤变更文件路径`、`刷新`、`提交` | `Group`、`Button`、`ComboBox`、`Edit` |
| 输入舱 | `输入指令`、`添加上下文`、`执行权限：询问确认（Alt+P 循环）`、`选择移交代理` | `Edit`、`Button` |
| 设置分区 | `外观与主题` … `快捷键与关于`（7 个） | `Button` |
| 设置控件 | `纯黑深色`、`纯净浅色`、`跟随系统`、`减弱动效`、`zh-CN` | `RadioButton`、`Button` |
| 弹窗 | `手机遥控配对`、`打开配对弹窗`、`关闭设置`、`关闭提示` | `Group`、`Button` |
| 状态栏 | `守护进程已连接 · v0.1.0`、`项目 0/工作区 0/会话 0/待审批 0` | `Text`、`Button` |

## 矩阵 E：帧探针

`SOXU_FRAME_LOG` 指向取证目录 `frames/<夹具>-<动效>.tsv`，`rich` 与 `stress-200-turns` 各跑正常与减弱动效。每段先记起点样本数，动作结束后 250–400 ms 再记终点，末段静置 3 秒。

| 运行 | 阶段 | 样本 | 间隔样本 | P50（ms） | P95（ms） | UI 渲染均值（ms） |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| rich 正常 | 侧栏 | 19 | 18 | 31.31 | 311.48 | 2.16 |
| rich 正常 | 抽屉 | 17 | 16 | 31.36 | 405.48 | 0.80 |
| rich 正常 | 命令面板 | 9 | 8 | 31.33 | 373.05 | 1.61 |
| rich 正常 | 连续输入 | 45 | 44 | 31.27 | 33.49 | 1.21 |
| rich 正常 | 长列表滚动 | 3 | 2 | 32.82 | 593.34 | 2.10 |
| rich 减弱 | 侧栏 | 6 | 5 | 32.11 | 467.76 | 2.47 |
| rich 减弱 | 抽屉 | 3 | 2 | 32.55 | 624.88 | 1.51 |
| rich 减弱 | 命令面板 | 3 | 2 | 62.00 | 531.16 | 1.76 |
| rich 减弱 | 连续输入 | 37 | 36 | 31.29 | 124.41 | 1.09 |
| rich 减弱 | 长列表滚动 | 3 | 2 | 31.91 | 1125.31 | 2.01 |
| 200 轮 正常 | 侧栏 | 19 | 18 | 31.33 | 312.30 | 4.31 |
| 200 轮 正常 | 抽屉 | 17 | 16 | 31.28 | 405.22 | 1.24 |
| 200 轮 正常 | 命令面板 | 10 | 9 | 31.54 | 373.05 | 2.57 |
| 200 轮 正常 | 连续输入 | 44 | 43 | 31.31 | 32.84 | 1.40 |
| 200 轮 正常 | 长列表滚动 | 3 | 2 | 32.35 | 999.02 | 4.35 |
| 200 轮 减弱 | 侧栏 | 6 | 5 | 31.63 | 467.94 | 5.30 |
| 200 轮 减弱 | 抽屉 | 3 | 2 | 22.43 | 594.33 | 2.89 |
| 200 轮 减弱 | 命令面板 | 3 | 2 | 62.70 | 593.57 | 3.90 |
| 200 轮 减弱 | 连续输入 | 37 | 36 | 31.16 | 62.17 | 1.38 |
| 200 轮 减弱 | 长列表滚动 | 3 | 2 | 40.15 | 959.66 | 4.26 |

分位数用最近秩法，每段剔除承接上一段的第一个间隔。`cpu_ms` 是 UI 线程从根视图开始到绘制标记的经过时间。

- **单帧 UI 渲染**：20 个动作窗口的均值集中在 0.80–2.57 ms，共 4 段超过 4 ms（200 轮侧栏 4.31、200 轮正常滚动 4.35、200 轮减弱侧栏 5.30、200 轮减弱滚动 4.26）。如实记录为「多数窗口低于 4 ms，四段略高」，不作全面达标声明。
- **空闲 0 重绘**：四个运行在静置 3 秒窗口内均新增 **0** 帧（起点与终点样本数相同），符合空闲零重绘目标。
- **TSV 与跨度文件 SHA-256**：`rich-normal.tsv` `4725FEFC91A7070B50279E492B17FA473F67E485267689D92818616202249BD1`，`rich-reduced.tsv` `E8399E98224573A84D885199DF89293074FEBB26E31B3E0654574338F2175215`，`stress-200-turns-normal.tsv` `6FE7A55C54BBFE2C74A4C7C838D8AEC035AC805BBA3F3A3C95DEF8FD09C7DA6D`，`stress-200-turns-reduced.tsv` `B5488ED07965A18A52A282124CB30C8C9086D99F22B7C06DAF1DF111348A18B6`。

**硬件边界**：Anode doctor 将该座席标注为软件渲染适配器并报告 `DWMFRAMEINTERVAL` 未设置、30 fps 上限，因此帧间隔 P95 受动作停顿与 30 fps 节拍共同影响，不能换算成持续刷新率。物理 90Hz+ 显示器、物理键盘原生中文 IME 候选窗、真实读屏播报均未实测，本轮不作冒充。

## 矩阵 F：共享预览包

`target/preview-evidence/package-20261207-r5/` 共 17 个成员，`soxu-gpui-preview-20261207-r5.zip` 8,466,295 字节、SHA-256 `2202B55360D0F9D476F4293FABE10A4D5F74E6C996508755A9CFFB8F542CB80A`。包内二进制与本轮取证运行副本同哈希 `8FC34B03…`；`启动预览.cmd` 与 `启动空态.cmd` 各两次独立冷启动（PID 41828／31644 与 5952／14228），同场景两次 PNG 逐字节一致。清单、CRC 与逐文件哈希见 [r5 交付记录](desktop-preview-r5-release-2026-12-07.md)。

## 观察项（记录，不阻塞本次交付）

1. **局部文案未跟随语言切换**：`en-US` 与 `zh-TW` 下顶栏、标题与状态栏已切换，侧栏（`快速对话与项目树`、`收件箱`、`打开工作区…`、`导入本地历史`）与右栏页签仍为简体中文。i18n 当前处于冻结期，这些文案由模块内常量提供，属已知覆盖缺口。
2. **命令面板两条建议命令未接通**：执行 `手机扫码配对` 或 `打开自动化调度中心` 得到「命令 [sug.pair-mobile] / [sug.schedules] 尚未实现。可从命令面板选择当前可用的操作」。提示本身可执行，未崩溃；实际入口分别位于设置「移动遥控与配对」与标题栏工具坞。
3. **工具坞「定时任务」无可见响应**：离线夹具状态下点击与 UIA `invoke` 均未打开任何面板，也未给出降级提示；调度中心在离线态的可达性待后续接线。
4. **权限胶囊循环停留在单档**：golden 夹具代理未声明权限能力集，桌面按能力子集回退到「询问确认」，6 次点击均保持该档，未出现越权档位。
5. **模型选择器不可用**：夹具代理未声明模型，输入舱显示「该代理未声明可用模型」，模型浮层无法打开，属能力降级而非缺陷。
6. **偏好未落盘**：隔离 `LOCALAPPDATA` 下切换主题后出现「保存偏好失败：偏好未保存到本机」，目录中 `onboarding.json` 正常写入而 `preferences.json` 缺失。该现象在 `8174b97`、`05d4bcf`、`359e0c3` 三个基线一致复现，非本轮修复引入，根因待查。
7. **窄窗辅助功能节点偏少**：`800×480` 等窄视口下 AccessKit 偶发只暴露 10–18 个节点，重取快照后恢复；不影响本轮的坐标取图与键盘交互。

## 门禁与收尾

- `pwsh -NoProfile -File scripts/verify-evidence.ps1 -EvidenceDir <取证目录> -Manifest docs/dev/desktop-preview-qa-matrix-2026-12-07.md -FailOnMissingSidecar`、`verify-gui-hygiene.ps1`、`check-all.ps1` 全部退出 0（详见 PR 说明）。
- 取证结束后关闭本次启动的全部桌面与 daemon 进程，`127.0.0.1:18699` 与 `7698` 监听均为 0，Session 4 恢复 `1280×720 @ 100%`，查看器保持隐藏与仅查看，Anode 租约已释放。
- 证据只落在仓库外临时目录与 `target/preview-evidence/`，本文件与矩阵、交付记录不含个人用户目录路径。

## 未覆盖边界

物理高刷显示器与真实 VSync 节拍、物理键盘原生中文 IME 候选窗、读屏软件实际播报、macOS 与 Linux 真机、真实远端多设备配对链路、以及调度中心在具备 `schedules` 能力位的在线守护进程下的完整交互，均未在本轮实测。
