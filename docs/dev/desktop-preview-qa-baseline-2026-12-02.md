# Soxu 桌面预览改前基线取证（2026-12-02 · `e3af5b8`）

> 目的：为「桌面预览体验回归」提供**改前**可复核基线。所有结论都绑定 `%TEMP%/soxu-qa-309/shots/` 下的截图 SHA-256；
> 未采集到的项一律标「未覆盖」，不以推测替代证据。

## 0. 摘要

| 项 | 结果 |
| --- | --- |
| 采集张数 | 33 张 PNG，33 个 sidecar |
| 矩阵覆盖 | 4 视口 × 4 模式全部出帧（含 3 张补充帧） |
| 证据核对 | `verify-evidence.ps1 -FailOnMissingSidecar` 退出码 **0** |
| 观察项（现象记录，未定性） | F1–F6，见 §6 |
| 缺项 | 依赖「已注册工作区」的交互 → 缺项（等 #322）；输入舱提交 → 等 #307；见 §7 |
| 进程/端口收尾 | 无残留 `soxu-*` 进程；`7698`=0、`18699`=0；Anode 显示复原、租约已释放 |

## 1. 环境与产物

| 项 | 值 |
| --- | --- |
| 工作树 | `F:/AI/paseo/worktrees/19r49pwc/qa-309` |
| 分支 / HEAD | `qa/309-evidence` / `e3af5b8d0e7860d93aca51fc7c6f64f68fc944f1`（工作区干净） |
| 工具链 | mise 锁定：rust 1.99.1、node 26.13.1、pnpm 12.21.0；`MISE_DISABLE_TOOLS=java,maven` |
| 构建缓存 | `D:/soxu-build/qa-309-e3af5b8`（2.24 GiB，复用既有产物，未写回 F 盘） |
| 构建命令 | `cargo build --release --jobs 2 -p soxu-desktop -p soxu-daemon`（`scripts/cargo-slot.ps1` 单 profile） |
| 构建退出码 / 耗时 | **0** / `cargo` 1.95 s（整条命令含槽位 2.94 s，无重编、无上游拉取） |
| 原代理构建 | 日志 `%TEMP%/soxu-qa-309/build-D-20261202-192214/`：`BUILD_EXIT=0`、`852.49 s`（非中断） |
| D 盘余量 | 126.87 GiB（构建前后一致，构建槽 `0/2` 已释放） |
| 二进制副本 | `%TEMP%/soxu-qa-309/bin/`（SHA 与构建产物逐一相同，避免锁 target） |

| 产物 | 字节 | SHA-256 |
| --- | ---: | :--- |
| `soxu-desktop.exe` | 34,102,272 | `D666C6431CFD27FA2D014193BA97077204A34FC93400C7F0AC5305A297A05AB8` |
| `soxu-daemon.exe` | 13,838,848 | `3E6D89788C10C58C45FF49DEAA2A25C88A2479DA813070A5E65B586122A66DFF` |

## 2. 隔离 daemon 与端口纪律

源码事实（采集前逐条核对）：

- `crates/soxu-daemon/src/main.rs:305` —— 只读环境变量 `SOXU_LISTEN`，**缺省回退 `127.0.0.1:7698`**；
- daemon 不解析 `--help` / `--port`，任何多余参数被忽略后照常启动（本轮早期曾因此误触默认端口，已由主控终止，此后改用读源码）；
- 桌面端端点来自 `crates/soxu-desktop/src/daemon/endpoint.rs`（`SOXU_DAEMON_ADDR`，缺省 `127.0.0.1:7698`）。

采集用的隔离参数（`%TEMP%/soxu-qa-309/daemon-guard.ps1`，显式端口 + 启动后复核，7698 一出现监听立即杀停并退出 9）：

```powershell
$env:SOXU_LISTEN  = '127.0.0.1:18699'
$env:SOXU_DATA_DIR = "$env:TEMP/soxu-qa-309/data"
```

握手证据：`GET http://127.0.0.1:18699/api/health` →
`{"status":"ok","daemon_version":"0.1.0","protocol_version":1,"magpie_detected":true}`；
daemon 日志 `Soxu daemon started address=127.0.0.1:18699`。

| 时间（2026-12-02） | 事件 | `7698` 监听数 | `18699` 监听数 |
| --- | --- | ---: | ---: |
| 20:36:40 | 首轮 guard | 0 | 1 |
| 20:38:18 | 启动桌面端前 | 0 | 1 |
| 20:42:18 | 人为停止隔离 daemon（断线实验） | **0** | **0** |
| 20:42:45 → 20:42:49 | 重启隔离 daemon（PID 4796） | 0 | 1 |
| 20:45:10 | 停止（切「无 Daemon」模式） | 0 | 0 |
| 20:56:24 | 收尾停止 | 0 | 0 |
| 20:56:26 | 收尾 guard（终态） | **0** | **0** |

> 全程 `7698` 监听数恒为 0，未连接、未启停用户生产 daemon。

## 3. 采集方法

- **GUI 全部在 Anode 后台 seat（session 4，Anode 0.11.4）**，全程未抢用户前台；`seat_status` 起始显示 `1280×720@100%`，为容纳 1280 客户区临时切换 `1920×1080@100%`，收尾 `reset=true` 复原。
- **客户区精确尺寸**：`capture.ps1` 用 `SetWindowPos` 迭代校正非客户区（实测 frame `16×8`），把客户区精确置为目标逻辑尺寸，再 `BitBlt` 客户区落盘；元数据记 `clientRect / windowRect / clientOriginScreen / dpi / bitbltMs`。
- **瞬态帧**：`fastshot.ps1`（仅 `BitBlt`，不 resize）用于捕捉点击后 ≤0.3 s 的状态。
- **sidecar 规范**：首行 `method / request_id / behavior / result`，后续行补坐标、控件、耗时、退出码、geometry。
- **`request_id` 全为 `n/a`** 的原因：UI 不展示 `request_id`，daemon 仅在 info 级记录启动行，本轮无对外请求日志。连通性事实改用 `/api/health` 探针 + 状态栏自述（在途请求计数）支撑。

## 4. 4 视口 × 4 模式矩阵

| 客户区逻辑尺寸 | 无 Daemon | 空项目（隔离 daemon，空数据） | 非空夹具（`--preview-fixture`） | 真实连接（18699 握手/重连） |
| --- | --- | --- | --- | --- |
| 1280×720 | `r4-nodaemon-1280x720` 状态栏「正在连接守护进程…」+重试连接；右栏空态 | `r1-daemon-empty-1280x720` 四栏并排；「还没有项目」；状态栏已连接 v0.1.0 项目 0 | `r3-fixture-1280x720` 8 轮时间线、工具卡/审批卡/提问卡/检查点、轮次轨 | `r2-reconnect-down` → `r2-reconnect-up-1280x720` 断线重连链路（见 F1） |
| 1120×720 | `r4-nodaemon-1120x720` | `r1-daemon-empty-1120x720` 四栏并排、右栏收窄 | `r3-fixture-1120x720`（含 F2） | `r2-reconnect-up-1120x720` |
| 800×600 | `r4-nodaemon-800x600` | `r1-daemon-empty-800x600` 左右栏收起为抽屉 | `r3-fixture-800x600` 时间线左缘正常 | `r2-reconnect-up-800x600` |
| 800×480 | `r4-nodaemon-800x480`（高度下限 480） | `r1-daemon-empty-800x480` 无重叠 | `r3-fixture-800x480` 信息密度上限已到 | `r2-reconnect-up-800x480` |

补帧：`r5-*`（交互基线、命令面板开/关、Ctrl+B、Ctrl+J）、`r6-*`（设置弹窗、减弱动效、四页签、Ctrl+PgDn）、`r7-*`（刷新瞬态对）。

## 5. 证据表（`verify-evidence.ps1` 原始输出）

```text
pwsh -NoProfile -File F:/workplace/Paseo/work/Soxu/scripts/verify-evidence.ps1 `
  -EvidenceDir "$env:TEMP/soxu-qa-309" -FailOnMissingSidecar
→ EXIT=0，33 张全部有 sidecar，SHA 现场重算
```

| 截图 | 字节 | SHA-256 | frames |
| :--- | ---: | :--- | :--- |
| `r1-daemon-empty-1120x720.png` | 42320 | `63FCC210DC4477CADC1B46E57C190A0BDCF9909D77E482AB45811B332685D3A5` | method=window-resize+BitBlt-client / request_id=n/a（同上） / behavior=1120x720 wide 断点仍四栏并排，右栏收窄到 380；布局未折叠 / result=pass |
| `r1-daemon-empty-1280x720.png` | 42817 | `D9113D5618943A415CE3263A3D5AA443810A8D9817E6269FD2F605A5D970C255` | method=window-resize+BitBlt-client / request_id=n/a（本轮 UI 未发起请求，状态栏「在途请求 0」；连通性事实来自 /api/health 探针） / behavior=1280x720 四栏并排全展；左栏「快速对话/还没有项目/已归档」+ 中栏引导「要做点什么？」+ 右栏「变更对比」空态「守护进程未开启变更读取」+ 状态栏「守护进程已连接 · v0.1.0 · 项目 0」 / result=pass |
| `r1-daemon-empty-800x480.png` | 24143 | `BF46D7392BC170D9F57FF3ABEF9C0C9053F0B97B54D37D6323289D0F45956B7A` | method=window-resize+BitBlt-client / request_id=n/a（同上） / behavior=800x480 最小高度下限（MIN_WINDOW_HEIGHT=480）无重叠：引导标题+副标题+输入舱三行+状态栏全部可见 / result=pass |
| `r1-daemon-empty-800x600.png` | 25022 | `639158475A781C5C5EC90D361A6917B5FFA5CD0347716B8F87A522A3C2823642` | method=window-resize+BitBlt-client / request_id=n/a（同上） / behavior=800x600 左右栏均收起为抽屉，仅剩标题栏+中栏引导+输入舱+状态栏；标题栏左右栏开关为唯一入口 / result=pass |
| `r2-reconnect-down-1280x720.png` | 43637 | `27A6D33A3B0958951256EB8C8733E543829CC03C2E9B59C9BE8699B260E61228` | method=Stop-Process(隔离 daemon 18699)+BitBlt-client / request_id=n/a（daemon 已停止，无在途请求；断线事实由 18699 监听=0 与状态栏自述支撑） / behavior=杀掉隔离 daemon 后 4s：状态栏红点「守护进程重连中 · 4s」+「重试连接」按钮；输入舱上方红字「守护进程未连接；草稿保留，恢复连接后可重试」；左栏「尚未连接守护进程」 / result=pass |
| `r2-reconnect-up-1120x720.png` | 43705 | `8C22B6E21DB5AB3EC711BDC9AC2F9C9CFC013F011E5AA0717A9C875F53A48905` | method=重连后 BitBlt-client / request_id=n/a / behavior=1120x720 四栏并排，右栏收窄；断连告警同样滞留 / result=pass-with-finding |
| `r2-reconnect-up-1280x720.png` | 44249 | `F3DAE012D8132E4B9F51A49DD4A4AE54327BAA8721E5C3C465BF22DACF034115` | method=重启隔离 daemon+自动重连+BitBlt-client / request_id=n/a（WS 握手与快照不产出对外 request_id；daemon 仅 info 级记录启动行） / behavior=重连成功：状态栏绿点「守护进程已连接 · v0.1.0 · 项目 0 / 工作区 0 / 会话 0 / 待审批 0」；但输入舱上方红色「守护进程未连接」提示未清除（findings F1） / result=pass-with-finding |
| `r2-reconnect-up-800x480.png` | 25499 | `C59086E5702338B24FF4B00D2264C1EC5B9120CB0654C21215310C897296777B` | method=重连后 BitBlt-client / request_id=n/a / behavior=800x480 最小高度，状态栏与输入舱不重叠 / result=pass |
| `r2-reconnect-up-800x600.png` | 26386 | `89AC031EF4AAAA61007D3414B4B1A1BF5B72C758F6014789C6C3D828BF43B023` | method=重连后 BitBlt-client / request_id=n/a / behavior=800x600 左右栏收起，仅中栏+输入舱+状态栏 / result=pass |
| `r2-reconnect-up-late-1280x720.png` | 44249 | `F3DAE012D8132E4B9F51A49DD4A4AE54327BAA8721E5C3C465BF22DACF034115` | method=延时 8s 重采+BitBlt-client / request_id=n/a（同上） / behavior=与 r2-reconnect-up-1280x720 逐字节相同（SHA256 F3DAE012…F3DAE012），证明 F1 不是过渡瞬时帧 / result=pass |
| `r3-fixture-1120x720.png` | 44972 | `D123F71CC9522004FF489F5ADE377E9974D935FE112CE7F71FB975659FA3A54F` | method=BitBlt-client / request_id=n/a / behavior=1120x720 同样出现左缘裁切（F2），右栏收窄、轮次轨贴右 / result=pass-with-finding |
| `r3-fixture-1280x720-recheck.png` | 45600 | `BBEB112AE34F942ACAF448DB90CBFA6F0F644B7181BEA7315763A8AC9E59D114` | method=先切 800x480 再切回 1280x720 后 BitBlt-client / request_id=n/a / behavior=与首次 1280x720 逐字节相同（SHA BBEB112A…），证明 F2 是确定性布局结果而非拉伸瞬态 / result=pass |
| `r3-fixture-1280x720.png` | 45600 | `BBEB112AE34F942ACAF448DB90CBFA6F0F644B7181BEA7315763A8AC9E59D114` | method=--preview-fixture 启动+BitBlt-client / request_id=n/a（夹具模式按设计关闭网络路径，无请求） / behavior=时间线 8 轮：工具卡「读取示例配置·已完成」、审批卡「等待确认」、提问卡「选择下一步预览内容」、检查点胶囊；右栏轮次轨；顶部 live_steps「正在检查渲染状态 · 2/3」；状态栏「Daemon 未连接」；**行文本左缘被左栏边界裁切（findings F2）** / result=pass-with-finding |
| `r3-fixture-800x480.png` | 24127 | `BA41D51708774A193AE570B7D518A8C27C1362578F95A7105BD54E399F030C84` | method=BitBlt-client / request_id=n/a / behavior=800x480 仅显示到工具卡下沿；审批/提问/检查点需滚动；输入舱三行完整 / result=pass |
| `r3-fixture-800x600.png` | 27125 | `B1760816D565C919DC882F26A2AEBC24FCAF48D4B6B4A3884C9CF2A11EB0C445` | method=BitBlt-client / request_id=n/a / behavior=800x600 左右栏收起后时间线左缘正常（16px），无裁切；审批卡与提问卡部分被输入舱遮挡（需滚动查看） / result=pass |
| `r4-nodaemon-1120x720.png` | 39547 | `EA0E885C5C1F4F07560318141F65F385EB1ED278892284D9B7BA4CECBC9E05FF` | method=BitBlt-client / request_id=n/a / behavior=1120x720 四栏并排下的未连接态 / result=pass |
| `r4-nodaemon-1280x720.png` | 39950 | `18A8E1D1233EBD5A5FE477532982AEEDEF94E09C92FE2AD59948D8D77679FE70` | method=18699 无监听下启动+BitBlt-client / request_id=n/a（无可用 daemon） / behavior=状态栏红点「正在连接守护进程…」+「重试连接」；右栏「守护进程未开启变更读取」空态；左栏「尚未连接守护进程」；无错误 Toast / result=pass |
| `r4-nodaemon-800x480.png` | 23584 | `D29B6A2B534E166EC8CC714F08862DD80FBDB5D7F65FEA14C81FEE38A11CA675` | method=BitBlt-client / request_id=n/a / behavior=800x480 未连接态；状态栏红点与重试连接完整可见 / result=pass |
| `r4-nodaemon-800x600.png` | 24439 | `D262FE38856815DEFFCABAC816BBDB3451338F74B8541A6C37BF9093C6F426A3` | method=BitBlt-client / request_id=n/a / behavior=800x600 未连接态，左右栏收起 / result=pass |
| `r5-base-1280x720.png` | 39952 | `074ECD0A0156E812B1EBA1F7D79D41F1D0AFF91E4E91D88C17BF0F3DCAC1A8B8` | method=交互基线 BitBlt-client / request_id=n/a / behavior=1280x720 未连接基线（命令面板入口/右栏开关/设置均在标题栏） / result=pass |
| `r5-cmdk-esc-closed-1280x720.png` | 41115 | `44DD3DDF97CB1E6B846D995237BCE5F4A66ABD8A9EE1BB586ACD01A7B7169084` | method=seat 键盘 escape+BitBlt-client / request_id=n/a / behavior=Esc 关闭命令面板，覆盖层回到 WorkbenchGlobal，焦点回工作台 / result=pass |
| `r5-cmdk-open-1280x720.png` | 48307 | `D9E34909723FB7FC1029E4ADBD17AA4D86C3A19F7AB52A27FDA20142EBE1EACD` | method=seat 键盘 ctrl+k+BitBlt-client / request_id=n/a（命令面板为纯本地覆盖层，未发请求） / behavior=命令面板打开：SUGGESTED（审阅当前变更/手机扫码配对/打开自动化调度中心）+ COMMANDS（新建会话/打开或克隆项目/打开设置/切换明暗主题/新建隔离 Worktree）；页脚「↑↓ 选择 · → 执行 · → 分区跳转 · Esc 清空/关闭」；状态栏覆盖层=CommandPalette / result=pass |
| `r5-ctrlb-sidebar-off-1280x720.png` | 38450 | `7B8526B92E24386780CE041153A2BCBF552A4C7D8E1F04773DAD73FC9DD3189A` | method=seat 键盘 ctrl+b+BitBlt-client / request_id=n/a / behavior=左栏收起，中栏与右栏保留；标题栏搜索框出现焦点环（焦点转移） / result=pass |
| `r5-ctrlj-inspector-off-1280x720.png` | 32268 | `7DB5AAEBFEE7274F28304886F70674120638C43301BC90498759B70634355732` | method=seat 键盘 ctrl+j+BitBlt-client / request_id=n/a / behavior=右栏收起，中栏拓宽；左栏保持展开 / result=pass |
| `r6-drawer-reduce-on-1280x720.png` | 28285 | `56E6698D17DA846F8DB9248EFFDAACCBE4CD6886C25F84680DCEB65FB9314780` | method=Esc 关设置+ctrl+b 收左栏（右栏此前已收）+BitBlt-client / request_id=n/a / behavior=减弱动效开启后，左右栏均收起的工作台；设置按钮获得焦点环，输入舱居中加宽 / result=pass |
| `r6-settings-open-1280x720.png` | 42107 | `0D4EA90575693E5B773A10EE3A7EDFBAA44467983D682CF16FF5C7FB6E6E9833` | method=seat 键盘 ctrl+comma+BitBlt-client / request_id=n/a / behavior=设置弹窗打开：左侧 7 分区（外观与主题/字体与排版/代理与路由器/工作区与 Git/安全与审批红线/移动遥控与配对/快捷键与关于），右侧「外观与主题」；**键值行标签堆叠在左列、控件错行且与「时间戳显示风格」「侧栏宽度重置」重叠（findings F3）** / result=pass-with-finding |
| `r6-settings-reduce-on-1280x720.png` | 41993 | `D91C9462F3096409B68B6364E1BA3F7515B180E96670A74C1412D71CA1E35115` | method=seat 点击「减弱动效」胶囊(screen 746,440)+BitBlt-client / request_id=n/a / behavior=减弱动效 由「已关闭」变为「已开启」，同帧其余控件不变 / result=pass |
| `r6-tab-cycle-ctrlpgdn-1280x720.png` | 39160 | `998B50EE7917CDE0BF545EFF87AF83FC78B669248B91B3969A12B988EC83114B` | method=seat 键盘 ctrl+pagedown+BitBlt-client / request_id=n/a / behavior=Ctrl+PageDown 未切换右栏页签，右栏整体获得焦点环（焦点进入检查栏） / result=pass |
| `r6-tab-filestree-1280x720.png` | 39153 | `473C1630A1F9ADEEF03630B0063BBF93E8D303A35CB1816DDD7D998A015CE4C6` | method=seat 点击「文件树」页签(screen 1031,67)+BitBlt-client / request_id=n/a / behavior=切到文件树：工具栏「0 项 / 过滤路径」+刷新；空态「守护进程未开启文件清单 / 尚未选中工作区 / 在左栏选中一个工作区后重试；快速对话没有工作区」 / result=pass |
| `r6-tab-scripts-1280x720.png` | 38709 | `AEF0391FE6291594602C228AF80FD78BAF6DA5560E1977200EB8D88A5982B428` | method=seat 点击右栏「脚本」页签(screen 1087,67)+BitBlt-client / request_id=n/a / behavior=切到脚本页签：工具栏过滤框显示 paseo.json、右侧「刷新」；空态「守护进程未开启脚本能力 / 尚未选中工作区 / 在左栏选中工作区后重试；脚本按工作区隔离」+「重试」 / result=pass |
| `r6-tab-terminal-1280x720.png` | 39127 | `28DE5A415B3C13228E2165BD8E270B41559F35F6EE7FE2C8BEF70F37B5F2D09D` | method=seat 点击「终端」页签两次(screen 1158,69 与 1150,69)+BitBlt-client / request_id=n/a / behavior=两次点击均未切换页签（仍停在文件树），两帧逐字节相同（SHA 28DE5A41…） → 无 Daemon/未选中工作区时终端页签点击无响应且无禁用态提示（findings F5） / result=pass-with-finding |
| `r7-refresh-t0-1280x720.png` | 39331 | `F742D8452097040592A7B57C136AC960A8592C8A0B8B3F612443992BF137B72B` | method=seat 点击右栏「刷新」(screen 1253,110)+fastshot 立即采集 / request_id=n/a（未连 daemon，请求不发出） / behavior=点击后 ≈0.2s：无 loading 指示、无 Toast、状态栏计数不变 / result=pass-baseline |
| `r7-refresh-t1-1280x720.png` | 39331 | `F742D8452097040592A7B57C136AC960A8592C8A0B8B3F612443992BF137B72B` | method=同一点击后 ≈1.1s 再采 / request_id=n/a / behavior=与 t0 逐字节相同（SHA F742D845…） → 刷新在未连接状态无可见反馈（findings F6） / result=pass-with-finding |

## 6. 观察项（F1–F6，均为现象记录，未定性为缺陷）

| 编号 | 现象 | 复现 | 证据 |
| --- | --- | --- | --- |
| F1 | 守护进程恢复连接后，输入舱上方红色「守护进程未连接」提示**未清除**，状态栏已显示已连接 | 停 daemon → 4 s 后截 `r2-reconnect-down` → 重启 daemon → 3 s 后截 `r2-reconnect-up-1280x720`；再等 8 s 重采 `r2-reconnect-up-late` 与前者**逐字节相同**（`F3DAE012…`），排除瞬时帧 | `27A6D33A3B09` / `F3DAE012D813` |
| F2 | 宽断点（1280/1120）时间线行文本左缘被左栏边界裁切，字形从中间截断；800 断点无此现象 | `r3-fixture-1280x720`；切到 800×480 再切回 1280 重采 `r3-fixture-1280x720-recheck` 与首帧**逐字节相同**（`BBEB112A…`），确认为确定性布局结果而非拉伸瞬态 | `BBEB112AE34F` / `D123F71CC952` |
| F3 | 设置弹窗「外观与主题」键值行错行：标签堆叠在左侧窄列，控件行与「时间戳显示风格」「侧栏宽度重置」重叠 | `r6-settings-open-1280x720`（Ctrl+,） | `0D4EA9057569` |
| F4 | 「脚本」页签工具栏过滤框内出现 `paseo.json`（未选中工作区、未连接 daemon） | 点击右栏「脚本」页签 | `AEF0391FE629` |
| F5 | 「终端」页签点击无响应：两次点击（screen 1158,69 与 1150,69）后仍停在文件树，两帧逐字节相同，且无禁用态提示 | `r6-tab-terminal-1280x720`（`28DE5A415B3C`） | `28DE5A415B3C` |
| F6 | 未连接状态下点击右栏「刷新」无任何可见反馈（无 loading、无 Toast、状态栏计数不变） | 点击 screen 1253,110 后 0.2 s / 1.1 s 两帧逐字节相同（`F742D845…`） | `F742D8452097` |

## 7. 未覆盖与缺项

**缺项（等上游接线，不用夹具冒充）**

1. **依赖已注册工作区的一切交互** → 缺项（等 #322）。`e3af5b8` 无项目/工作区注册入口：左栏仅「快速对话 / 还没有项目 / 已归档」，右栏空态文案统一为「在左栏选中一个工作区后重试」，因此下列内容本轮无法取证：工作区列表与选中态、变更对比真实数据、文件树真实列表、脚本按工作区列表、终端 PTY 会话、审批/提问的真实提交、轮次轨与折叠在真实数据下的行为。
2. **输入舱提交** → 等 #307。UI 明确标注「输入框将在 #307 接线后可直接输入」，本轮只能验证聚焦/占位/模式按钮外观。
3. **真实连接下的 request_id 追溯** → UI 不展示、daemon info 级无请求日志，全部记 `n/a`。

**未覆盖（本轮未采到，需后续补）**

| 项 | 原因 |
| --- | --- |
| Toast 视觉 | 代码存在 `toasts_push`（`shell.rs:426/504/589/793/821`），但本轮「刷新」「重试连接」均未触发可见 Toast，无证据可用 |
| 动效过渡**时长** | 单帧截图只能证明端态；配对帧为 `r5-ctrlb-sidebar-off`（减弱动效关闭）与 `r6-drawer-reduce-on`（减弱动效开启），未做连续帧摘要 |
| 双抽屉同开、抽屉遮罩点击关闭、Esc 关闭抽屉 | 800×600/800×480 下左栏抽屉未展开（需先点标题栏开关） |
| 模态遮挡与 Toast 遮挡（800×480） | 未构造该组合 |
| 明暗主题切换、字体与排版、其余 5 个设置分区 | 超出本轮基线必需范围 |
| Tab 焦点环完整遍历顺序 | 仅观察到三处焦点环：标题栏搜索框、设置按钮、右栏整体 |
| 手机扫码配对、自动化调度中心、移动 PWA | 不在本 Issue 取证范围 |
| `Ctrl+PageUp/Down` 页签循环 | `r6-tab-cycle-ctrlpgdn` 显示未切换页签，仅右栏获得焦点环（与 F5 同源，需在设计侧确认预期） |

## 8. Anode 与进程收尾

| 项 | 结果 |
| --- | --- |
| seat 显示 | 采集期 `1920×1080@100%` → 收尾 `reset=true` 复原 `1280×720@100%` |
| 桌面租约 | 已 `release`，`seat_status` 返回「The desktop is available」 |
| seat 内残留 | `seat_processes` 列表无 `soxu-desktop` / `soxu-daemon`（仅系统进程与 Anode 自身） |
| 主会话残留 | 无进程名匹配 `soxu*` |
| 端口终态 | `7698`=0、`18699`=0 |
| 采集脚本退出码 | `capture.ps1` / `shoot.ps1` 每次 `EXIT=0`；`verify-evidence.ps1` `EXIT=0`；构建 `EXIT=0` |
| 隔离数据目录 | `%TEMP%/soxu-qa-309/data`（`daemon.lock` 0 B、`soxu-daemon.db` 94,208 B、`-shm` 32,768 B、`-wal` 160,712 B） |

## 9. 复现步骤

```powershell
# 1) 环境 + 构建（D 盘缓存，单 profile）
$env:MISE_DISABLE_TOOLS='java,maven'; $env:PYTHONUTF8='1'; $env:PYTHONIOENCODING='utf-8'
$miseEnv = (mise -C F:/AI/paseo/worktrees/19r49pwc/qa-309 env --json | Out-String) | ConvertFrom-Json
foreach ($e in $miseEnv.PSObject.Properties) { [Environment]::SetEnvironmentVariable($e.Name, [string]$e.Value, 'Process') }
$env:CARGO_TARGET_DIR='D:/soxu-build/qa-309-e3af5b8'
pwsh -NoProfile -File F:/AI/paseo/worktrees/19r49pwc/qa-309/scripts/cargo-slot.ps1 -Command "cargo build --release --jobs 2 -p soxu-desktop -p soxu-daemon"

# 2) 隔离 daemon（显式端口 + 启动后复核；7698 出现监听即停手）
pwsh -NoProfile -File "$env:TEMP/soxu-qa-309/daemon-guard.ps1"

# 3) seat 内在客户区精确尺寸下采帧（launcher 内 set SOXU_DAEMON_ADDR=127.0.0.1:18699）
#    见 %TEMP%/soxu-qa-309/{launch-daemon.cmd,launch-fixture.cmd,capture.ps1,shoot.ps1,fastshot.ps1}

# 4) 证据核对（主检出脚本，绝对路径）
pwsh -NoProfile -File F:/workplace/Paseo/work/Soxu/scripts/verify-evidence.ps1 `
  -EvidenceDir "$env:TEMP/soxu-qa-309" -FailOnMissingSidecar

# 5) 收尾
pwsh -NoProfile -File "$env:TEMP/soxu-qa-309/daemon-guard.ps1" -Stop
```

证据目录结构：

```text
%TEMP%/soxu-qa-309/
├─ bin/            soxu-desktop.exe, soxu-daemon.exe（SHA 同构建产物）
├─ data/           隔离 daemon 数据目录（独立，不触碰用户数据）
├─ fixtures/       session-preview.json（2192 B，SHA 67B74292…E648）
├─ logs/           daemon-18699.{out,err}、daemon-guard.log、daemon-step2.log
├─ shots/          33 PNG + 33 sidecar
├─ verify-evidence.out.md
└─ {capture,shoot,fastshot,daemon-guard}.ps1、launch-*.cmd
```
