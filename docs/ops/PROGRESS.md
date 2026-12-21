# Soxu 研发进度与跨会话交接看板（PROGRESS）

> **30 秒接手**：读 [`AGENTS.md`](../../AGENTS.md) → 本文件 §1 里程碑表与 §2 当前阶段 → 跑 `pwsh -NoProfile -File scripts/paseo-ctl.ps1 workspace ls --json`、`pwsh -NoProfile -File scripts/paseo-ctl.ps1 ls --json` 核对实况；历史明细已归档到 [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md)，本文件只保留当前状态、资源基线、风险与下一步。

---

## 1. 里程碑总览

| 里程碑 | 状态 | 关键交付 / 未闭合点 |
| :--- | :--- | :--- |
| **M0** 工程治理骨架 | ✅ | Rust 2024 + PWA 双端骨架；`.githooks`/`gitleaks`；三平台 Actions；Paseo 绑定 |
| **M0.5** 设计系统 | ✅ | 纯黑 7 级海拔令牌；`MASTER.md` + 分页面规范；双端原型（`#4`） |
| **M1** 协议与 Daemon 主干 | ✅ | RPC/WS `seq` 契约；SQLite WAL + `afterSeq` 追平；6 位码配对；CLI 闭环（`#5`–`#7`） |
| **M2** Magpie 与 7 驱动 | 🟡 主体完成 | 双态发现；7 驱动；6 家只读对话；Pi Queue/Steer/Stop；剩 `direct` MCP、Antigravity 项目入口、非 Windows 真机、七代理全验收 |
| **M3** Worktree 与提交引擎 | 🟡 主体完成 | 只读身份/清单/Diff、受控注册/检出、Checkpoint、Rewind 预览、结构化提交 C1–C3、`CompareCheckpoints`（`#226`）；剩 hooks/签名适配、`prune`/`repair` 写入口、`Execute*` 授权 |
| **M4** 移动 PWA 与桌面底座 | ✅ | PWA 真实 WS、`rust-embed`、配对、13 组视口（`#126`）；GPUI 四栏壳层（`#125`）；静态/真实预览入口（`#241`/`#242`/`#264`/`#269`/`#276`） |
| **M5** GPUI 核心视图 | 🟡 Wave F 已交付，待物理专项验收 | 时间线、输入舱、工具/审批卡、窗口 chrome、右栏五页签与 Split Diff、7 分区设置中心、提交/回退/配对/首启/诊断/原生历史、调度/Inbox/Search 已随 `#306`/`#307`/`#316`/`#353`–`#359` 合入；Wave A1/A2/E0/B/D/C/E1/E2 与 **Wave F1/F2/F3（`#353`–`#360`，`main` = `4a17630`）及 `r5` 本地程序预览交付均已合入 `main`**（`6b2a7ca`/`6d5f939`/`4a17630`）。G2-A 三语动态切换 `#402`、两项缺陷的修复 `#403`、G2-B 字体首批 `#404`、时间线卡片字体接线 `#407`、离线夹具 `#408`，以及 G2-B 剩余字体消费者 `#411`（`cb86d41`）、折叠面板裁切修复 `#410`（`762dc0f`）、5 项前端排版/阅读设置真接线 `#412`（`65a66ba`）与取证交接 `#409`（`d4f4425`）已合入 `main`；**Wave G3-A（PR `#414` / `8cfc905`）真实进程内 `soxu-daemon` 业务写链路端到端闭环已合入 `main`**（5 条链路含真实 SQLite WAL、真实脚本/PTY、真实 `#[gpui::test]` 壳层消费及生产 `PairingDeviceUpdated` 漏折叠修复）。**仍未闭合**：`code_ligatures` 与 `timestamp_format` 仍为诚实持久化占位；G2-B 隔离实机字体矩阵、G3-A 实际走查范围为进程内隔离真实 `soxu-daemon` + 跨平台自动化闭环（不等同于真实外网 LLM 驱动长对话或跨平台真机人工点击）、物理 90Hz+ 真屏帧率、真实读屏软件播报、物理键盘原生中文 IME 候选窗位置、跨平台 GUI 真机、M3 写入口（`ExecuteRewind`/`ExecuteStructuredCommit`）与 P2-3 无障碍专项，以及 Wave F3 非阻断观察项（`#305` / `#307` / `#308` / `#309` 仍保持 `OPEN`） |
| **M6** 脚本/PTY/检索/调度 | 🟡 收尾/外部授权阻塞 | Daemon 侧契约与实现齐备（`#137`/`#142`/`#141`/`#146`/`#149`/`#152`）；本地发版 dry-run 已完成（§2.4）；**远端 0 tag / 0 Release、主仓 Secret 未配置，仍被 `#295` 的版本号/tag 与 `SOXU_RELEASES_TOKEN` 外部授权阻塞，不得写成已发布** |
| **M7** 资源生命周期与留存 | ✅ | 采集/门禁、追平分页、PTY/脚本生命周期、事件留存双序号、端侧上限、1 GiB 字节预算（`#213`）；追平裁剪边界显式化（`#277`） |
| **M8** 内存与进程硬收敛 | 🟡 收尾 | 运行时指标 v2/v3、PTY 泵有界回收、进程树证明层 E0–E3、Windows Job 全覆盖、Unix 成员枚举（`#265`）、固定负载七场景、debug/release 扩展负载三场景、GPUI 空态 10 分钟与夹具 5/6 分钟采样、`#299` 真实只读连接 10 分钟采样、r3 程序预览两组 5 分钟采样、Anode seat 内 10 分钟真实只读连接与工具卡折叠/展开实测；**剩真实非空长会话、长会话裁剪与 PWA 长时观测** |

---

## 2. 当前阶段（2026-12-22）

### 2.1 主线与交付口径

- **主线基线**：`main` 在 `#405`（`9572453274563a221250f081300dc9e829b876f0`）后依次 squash 合入 `#403`（`d30c446e166c9fecefcdbcf7478fd4b238adfcc0`）、`#404`（`f328e423cc19971501ec5a779d5af24a7bbb0e2d`）；G2-A `#402` 已随 `3baade08fd19b25d0ee64433208c0284cbed7dcf` 合入并关闭 `#400`。旧 G2 台账 `#406`（`41bf132`）已合入；随后合入 G2-B 时间线卡片代码字体 `#407`（`8ef89051dbd3a8220cf39061bf045fd605aaaa85`）与离线类型化夹具 `#408`（`c9fc366c0e8a1e0d60e90b5c6fbda28701767154`，本轮主线与实机取证基线），并依次 squash 合入 `#409`（`d4f4425`）、`#410`（`762dc0f`）、`#411`（`cb86d41`）、`#412`（`65a66ba`），随后依次 squash 合入 G2-B 台账 `#413`（`f98b093`）与 Wave G3-A `#414`（`8cfc905`）；当前最新 `main = 8cfc905a7003e0b7d25916843ac9a48ff2de1c1c`。已合入的 `#410`/`#411`/`#412`/`#413`/`#414` 实施与独立审查工作树均已回收，`qa-g2b-timeline-fonts-20261219`（`c9fc366`）受保护取证树保留。G1-A+B 合并实机回归与 P2-1/P2-2 观察项已闭环，G1 台账由 `#401`（`3098edc`）收口。`#305` / `#307` / `#308` / `#309` 仍为 `OPEN`；Wave G3-A 已随 `#414` 合入，后续可选工作见 §2.6。
- **已合入工作区已回收 / 候选证据另存**：G2-A 独立修复 `#403`（`fix/g2a-composer-20261218`）和 G2-B 字体设置首批 `#404`（`fix/g2b-font-settings-20261218`）已 `MERGED`；两业务工作树与本地分支已回收、远端分支已随合入删除，Paseo 工作区清单已无对应业务树。候选与预览证据另存为只读备份，目录按候选 SHA 前缀（`786bdca` / `171cf00` / `a725aee`）保留，旧证据仍按对应候选与 SHA 归属，不改挂合入版名下。本轮 G2-B 的 A 轮与输入诊断证据保留在原 QA 工作区，未重打包、归档或清理。
- **G1-A 交付事实（`#384` / PR `#388` / `7e70992`）**：修复弹窗/抽屉/分隔条画序与命中序（Dialog/Sheet 退场 `inert()`、reduced motion 首帧收束、关闭后还焦并恢复分隔条可拖）、调度中心工具坞与命令面板入口（专用 `Effect::OpenSchedules`，离线/无工作区/无 `schedules` 能力显示降级原因，只发既有只读 `ListSchedules`，不写调度）、命令面板定位/滚动/中英文别名（`set/settings/设置` 等收敛到唯一命令）、工具坞宽窄屏展开与键盘可达、`800×480` 搜索裁切与底栏重复计数、空态单输入舱、首次引导计数/平台快捷键、隔离预览偏好保存与脱敏失败提示；独立审核 R2 对 head `0537bac` APPROVE（`P0=0/P1=0/P2=4`）。macOS CI 失败后返工修复红绿灯左内边距导致工具坞锚点错位（新增 `dock_anchor_right_edge(titlebar, inset)` 与跨 `inset=0/78` 纯逻辑回归）；Windows/Linux/macOS Rust、Format、Greptile、PWA 通过。
- **G1-B 交付事实（`#385` / PR `#390` / `28b7884`）**：输入舱 `+` 菜单单一来源 `PlusMenuAction` 与真实接线、运行中 `Enter` 遵从所选投递模式且空草稿组合键不触发 `StopTurn`、时间线远端消解审批/提问卡收敛审计行并停止重绘、高危审批默认焦点落「拒绝并指导修改」且 `Enter` 不批准、检查点胶囊整体只读 `PreviewCheckpoint`、受控终端 Esc 只向 PTY 发送一次 `\x1b` 且模态/面板/设置/分诊/引导优先、终端背景改主题令牌 `surface_terminal`、新增 4 个三语键；主导者两次范围裁决 `G1B-385-SCOPE-terminal-esc-tests-v1` 与 `G1B-385-SCOPE-focus-guard-v1`（见 ADR-018）；独立审核 R1/R2 REQUEST_CHANGES 后 R3 对 head `5c0581c` APPROVE（`P0=0/P1=0/P2=4`），修订含左右抽屉焦点守卫、浅色终端 ANSI 配色令牌化与对比度断言、斜杠命令焦点归还；CI 三平台 Rust 与 PWA 通过。
- **G1-A/B 合并实机复验与观察项修复（`#392`–`#399`）**：`#395`（`7904094`）合入 G1-A+B 合并后报告 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`（150 行，68 张 PNG+sidecar，`verify-evidence.ps1` 退出 0）；复验在 `5740e93` 首轮阻塞上报 P1 `#393`（输入舱 `+`/权限/移交浮层无背景/描边/圆角，800×480 顶入标题栏），`#394`（`c490ff7`）以统一 `anchored_panel` 表面外壳（`surface_floating`/`border_strong` 1px/`RADIUS_MD_PX`/`ScrollArea`）与纯函数 `place_overlay`（安全顶边 `TITLEBAR_HEIGHT_PX + 8`、底边锚输入舱上沿、宽 `min(320, W−16)`）修复后复验通过。`#397`（`f084994`）修复 `#396` 两项观察：P2-1 根因为绘制期 `flush_runtime_bindings` 调 `TimelineView::apply_snapshot` 时 GPUI draw-phase 吞掉 `cx.notify()` 且 `.cached()` 复用旧帧，拆为 `flush_render_bindings`（render 只同步绑定、不提交快照）与 `flush_timeline_if_due`（`tick` 与 `apply_daemon_update` 非绘制期提交）并新增真实事件路径回归 `shell/tests/remote_repaint.rs`；P2-2 以 `menu_row_with_reason` 标签与原因分行换行并补 320px 回归。`#399`（`bae5514`）追加修复后实机快速复验（70 行、33 张 PNG+sidecar，新二进制 desktop `F9FEFAD2…`/daemon `24BB03B5…`）：P2-1 无输入静置在 reject `+2.023s`、approve `+2.010s` 自动出现审计行并至 t5/15/18s 同哈希（`4FC257FE…`/`B0EB7E35…`），P2-2 禁用原因完整换行（`18DCBE96…`、`3E68324D…`、`BB16C3CF…`、`77827D48…`）；既有审批默认焦点/Enter 不批准/鼠标允许回归通过。**P2-3 未修复**：`deferred` 浮层 UIA 树仍未暴露菜单项节点，列为后续无障碍专项；物理 IME/读屏/90Hz+ 真屏/macOS/Linux 真机等未验证边界保留。
- **治理门禁历史与现状**：G1 台账曾记录 `main` 上 `d230d68` 与 `8e9a62d` 缺少 Git Emoji 前缀。`#402` 合入后的 `main` push 与 `#403`/`#404` 的旧远端运行均被滚动历史标题检查阻断（失败标题 `Refine GitHub language statistics` 属主干祖先 `d230d68`），独立 Gitleaks 因前序失败为 `skipped`；这些是旧治理红灯，不是 G2 新业务失败或密钥命中。`#405` 已修正增量标题范围且未缩减扫描，后续 PR/主线运行与旧失败分别留证于 §2.5，不能互代。
- **本轮交付口径**：只交付 **GPUI 程序版预览**；Web/PWA 预览保留既有验收记录，不作为本轮交付物或完成判据。
- **可交付程序版 r5（当前）**：`target/preview-evidence/package-20261207-r5/`，17 成员（清单 16 项 + `manifest.json` 2,805 B / `0F90F5B5B006B6C937C7FFA13AAAFEE2DFF141027F99264267ED0C46A160CC33`）。一键包 `target/preview-evidence/soxu-gpui-preview-20261207-r5.zip`，8,466,295 B，SHA-256 `2202B55360D0F9D476F4293FABE10A4D5F74E6C996508755A9CFFB8F542CB80A`，17/17 成员 CRC 与目录集合一致。包内 `soxu-desktop-preview.exe` 24,496,128 B / `8FC34B03A49DA270FCC9E268173C8864CCA93D95DAF35A40329DDBE7D899056F`，构建自 `359e0c35da5cf7209db2835058ab86c0bfa8ae3a`（与合入 `main` 的 `359e0c3` 同源）。4 次独立 PID 冷启动（静态夹具 41828/31644 → `39A781EC…` 52,852 B；空态 5952/14228 → `B69EA0E0…` 43,711 B）同场景逐字节一致；64 张带 sidecar PNG 经 `verify-evidence.ps1 -FailOnMissingSidecar -RequireInteractionChain` 退出 0（0 未登记 / 0 散列不符）；`SOXU_FRAME_LOG` 四段静置 3 秒 0 重绘。三个启动入口均把应用数据隔离到 `%TEMP%/soxu-preview-r5/appdata`（可用 `SOXU_PREVIEW_APPDATA` 覆写），静态与压测夹具不依赖 Daemon，空态入口尝试连接隔离端口 `127.0.0.1:18699`（无 daemon 时提示未连接）。
- **历史预览包 r4 / r3 / r2 / r1（仅保留入口）**：r4 `package-20261205-r4/` / `soxu-gpui-preview-20261205-r4.zip`（7,523,386 B / `BD5F0687…CC2E`，二进制 `B9B78AE0…E67F` 构建于 `56935eb`，已由 r5 替代）；r3 `package-20261130-r3/` / `soxu-gpui-preview-20261130-r3.zip`（6,315,700 B / `140520F5…251`，构建于 `b1ca332`）；r2 `soxu-gpui-preview-20261130-r2.zip` 4,957,346 B / `A65F1BFD…430`；r1 `soxu-gpui-preview-20261130-r1.zip` 4,666,060 B。四者只作历史入口，不再是当前交付。
- **边界**：r5 与 r1–r4 都是**本地预览证据，不是发布资产**，不进入 `mirror-release` 的四平台归档白名单，也不代表 `v0.1.0` 已发布（§2.4）。`#309` 与 `#305` 保持 **OPEN**。**硬件边界（Wave F3 实测）**：Anode doctor 将座席标注为软件渲染适配器并报告 `DWMFRAMEINTERVAL` 未设置、30 fps 上限，帧间隔 P95 受动作停顿与 30 fps 节拍共同影响，**不能换算成持续刷新率**；物理 90Hz+ 显示器、真实读屏软件播报与物理键盘原生中文 IME 候选窗均未实测，本轮不作冒充。**Wave F3 非阻断观察项**：① `en-US`/`zh-TW` 下仅顶栏、标题栏、状态栏与少量语义角色标签跟随语言，设置中心整页、侧栏与右栏页签仍为简体中文（三语 UIA 各 42 条名称按位置对齐后仅 5 条不同，i18n 处冻结期）；② 命令面板输入 `set` 匹配数归零，未命中中文「设置」命令；③ 工具坞「定时任务」离线态点击与 UIA `invoke` 均无面板、无降级提示；④ 命令面板存在过滤词时需二次 `Esc` 才关闭，关闭后焦点落在窗口与系统菜单栏而非标题栏搜索触发器；⑤ 隔离 `LOCALAPPDATA` 下切主题报「保存偏好失败」，`onboarding.json` 正常而 `preferences.json` 缺失（`8174b97`/`05d4bcf`/`359e0c3` 三个基线一致复现，非本轮引入，根因待查）；⑥ 窄视口 AccessKit 偶发只暴露 10–18 节点，重取快照后恢复；⑦ `800×480` 瞬时 Toast 局部覆盖输入舱右下区。（2026-12-17 G1 合并实机复验已确认命令面板英文别名 `set`/`theme`/`pair`/`schedule` 与中文「设置」、调度中心离线降级、双段 `Esc` 还焦及隔离偏好落盘/重启恢复通过，见 §2.1 与 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`；设置中心等三语动态切换随后由 `#402` 合入，合入后发现的繁中命令分组漏译与双侧栏输入舱叠字随后由 `#403` 修复并合入。）
- **进程盘点（2026-12-07 复核）**：Wave F3 验收全程使用隔离端口 `127.0.0.1:18699` 与隔离 `%TEMP%/soxu-preview-r5/`，收口后 `18699` / `7698` 均零活动监听，零残留 `soxu-*` 进程，Anode Session 4 恢复 `1280×720@100%` 且租约已归还，F 盘可用约 **73.4 GiB**（`target/preview-evidence/` 按保护规则保留）。
- **旁路预览入口（非本轮交付物）**：静态 Mock <http://127.0.0.1:4176/desktop.html>（`dist-preview/desktop.html`，750,562 B，Mock 数据、不接 Daemon）；真实 PWA <http://127.0.0.1:4177/>（同源代理 `/api`、`/ws`，真实 daemon `127.0.0.1:7698`，配对码 `/__preview/pairing`）。
- **门禁**：Windows/Linux/macOS ARM64 Rust + PWA + 格式 + 隐私 + `CI Gate`；合入统一 `gh pr merge --squash --delete-branch --match-head-commit <reviewed_sha>`。

### 2.2 GPUI 程序版取证现状（证据：[`desktop-preview-fixture-2026-11-30.md`](../dev/desktop-preview-fixture-2026-11-30.md)，window 尺寸建图 + `ClientToScreen` 客户区裁剪）

| 场景 | 逻辑 / 物理客户区 | DPI | PNG 字节 / SHA-256 | 结论 |
| :--- | :--- | :--- | :--- | :--- |
| 夹具 `1023×640` | 1023×640 / 1534×960 | 144 / 1.5 | 42,702 / `079DD29E…` | Regular 断点，导航轨无裁切 |
| 夹具 `800×600` | 800×600 / 1200×900 | 144 / 1.5 | 37,312 / `E92A769C…` | Drawer 下五类行可见，导航轨无裁切 |
| 夹具 `800×480` | 800×480 / 1200×720 | 144 / 1.5 | 32,677 / `A79CFDE4…` | 横向无裁切；矮视口由输入舱遮挡下方内容，属纵向空间不足 |
| 夹具 `1138×640` | 1138×640 / 1707×960 | 144 / 1.5 | 55,778 / `F7C26FC4…` | Wide 右栏 Docked，正文与导航轨均无横向裁切 |

- 四个尺寸的活跃/普通刻度等效宽度均为 23.84 / 14.82 物理 px（设计 24 / 15），右缘余量 0.08 物理 px；旧 `screenshots/` 四张按 client 尺寸建图，右侧少 11 px，只保留作历史对照，**不得用于裁切判定**。
- **6 分钟静态夹具采样**（37 × 10 s，PID 46988）：工作集 53.26 → 53.51 MB（峰 53.51），私有提交 45.06 → 36.95 MB（峰在首样本），句柄 512 → 495（峰 515），线程 38 → 35（峰 40），TCP 37 点全为 0；`WM_CLOSE` 退出码 0，关闭 29–37 ms，无残留。**只覆盖 6 分钟静态夹具短窗，不宣称无泄漏或已完全回收。**
- **2026-11-30 独立复核（DPI-aware V2，150% DPI）**：原生窗口类 `Zed::Window`、标题 `Soxu`，默认真实客户区 1680×1080；四栏、时间线、工具卡、审批卡、输入舱、右栏、状态栏、导航轨全部可见。5 次启动（4 次夹具 + 1 次空态）均正常，`WM_CLOSE` 退出码 0、关闭 27–42 ms、无残留预览进程、TCP 全程 0；126.2 s / 25 点采样工作集 37.92→37.91 MB（峰 38.00）、私有 35.68→28.37 MB、句柄 362→356、线程 26→24。首轮 `fixture-wide*.png` 报出的「输入舱/右栏缺失」属 DPI-unaware 取证伪影，**已作废**，不作为产品缺陷。
- **r3 复现性与 r2→r3 零回归（2026-11-30）**：同一 r3 二进制两次独立启动（`fixture-default-run1/run2`、`empty-default-run1/run2`）截图 SHA-256 完全一致（fixture client `53E8C006…` / window `811A45A3…`；empty client `FFB56EFE…` / window `D3C77C05…`），取证可复现；静态夹具默认窗口截图与 r2 同场景逐字节一致（client `53E8C006…`、window `811A45A3…`），即 r2→r3 **渲染零回归**。Wide 用例客户区 1707×960 物理 / 1138×640 逻辑，主图 `F7C26FC4…`（55,778 B）与 r2 同场景一致。5 次原生启动 + 1 次 `.cmd` 启动均通过：静态夹具 3 次 TCP=0，空态 2 次 TCP=2，DPI 144，关闭 26–39 ms，总残留 0。关闭期控制台日志边界见 §3.4。
- **独立 Anode 复核（2026-11-30，seat 会话 4，150% DPI）**：由独立 `pi` 子代理在后台 Anode seat 完成，主桌面截图已作废、未计入证据。r3 zip 6,315,700 B / `140520F5…251`，按 manifest 对普通文件逐项核验 **23/23** 通过；静态夹具起窗 661 ms，客户区 1680×1080 物理 = 1120×720 逻辑，TCP=0，关闭 27 ms / 退出码 0 / 残留 0；真实 Daemon 空态起窗 807 ms，TCP 为 2 条（其中 7698 一条 Established），状态栏显示「守护进程已连接 · v0.1.0 · 项目 0 / 工作区 0 / 会话 1 / 待审批 0」；60 点 × 10 s / 590 s 采样工作集 74,043,392 → 47,697,920 B（峰 74,043,392）、私有 38,825,984 → 38,584,320 B、句柄 600 → 575、线程 43 → 36、TCP 恒 2/1，关闭 65 ms / 退出码 0 / 残留 0。**这是短/中窗只读证据，不宣称无泄漏。**
- **工具卡交互与证据 SHA**：`PostMessage` 合成鼠标消息两轮无变化；改用 Anode seat 真实输入，按像素边界取卡头中心 `seat(1174,541)`，完成展开 → 折叠 → 展开三态往返。折叠态 client `222CE09B…4582C`（60,156 B），恢复展开态回到 `53E8C006…98DDB`（60,378 B）；静态夹具与真实连接 client/window 截图分别与 r3 包内证据逐字节一致。**不得把合成消息失败写成产品不可交互。**
- **窗口边界候选缺陷**：`crates/soxu-desktop/src/main.rs:84-89` 使用固定 `Bounds::centered(None, size(1120,720), cx)`，没有按显示器可见区钳制；在座位 `1280×720 @150%` 下外框 1702×1091 物理 px，纵向溢出。参考 padu 的 `apps/desktop/src/app.rs:527 default_window_bounds` → `compute_default_window_bounds(display.visible_bounds())`（可见区 90%/88% + MIN 下限）可作为后续修复参照；本轮未改业务源码，单列候选，不与内存泄漏混同。

### 2.3 最近合入（`#286`–`#414`）

| PR / Issue | 合入 | 内容 |
| :--- | :--- | :--- |
| `#414` / `#305`、`#307`、`#308` | `8cfc905` | Wave G3-A 真实守护进程业务写链路端到端闭环：`soxu-desktop` `[dev-dependencies]` 接入工作区既有 `soxu-daemon`/`axum`/`tempfile`（零新增外部 crate），新增 `tests/real_daemon_write_e2e.rs` 及 `{support,proxy,shell}.rs` 覆盖 5 条真实进程内 `soxu-daemon`（真实 Axum WS + SQLite WAL + 真实跨平台脚本子进程/PTY + 子进程隔离 `#[gpui::test]` 挂载 `WorkbenchShell`）业务写链路；R1 切换至生产唯一 `shell::snapshot_events::apply` 时捕获并真修生产缺陷 `DaemonEvent::PairingDeviceUpdated` 漏折叠至 `StateSnapshot.paired_devices`（补齐 `CreatePairingOffer → ClaimPairing → RevokePairedDevice` 闭环），同步清零 Greptile 全部 3 条评论（独占 `TempDir`、生产折叠复用、PTY 拼接命令防回显假通过）；R2 对 `ce5e2ff` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=4`），Greptile `APPROVED`，三平台 PR CI `50842716244` 全通过 |
| `#413` / `#305`、`#309` | `f98b093` | G2-B 台账收口（同步 `#409`–`#412` 合入、CI 与未闭合边界）；R1 对 `8376330` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=3`），Greptile `APPROVED`，docs-only PR CI `50812873773` 与 `main` push CI `50813881512` 通过 |
| `#412` / `#305`、`#309` | `65a66ba` | G2-B 5 项排版与阅读设置真接线（`ui_line_height` 正文与列表 marker 行高、`code_size_px` 覆盖 CodeView/Diff/Terminal（含 PTY `size_for_area_with_font` 与统一 `16/13` 行高比例及 `ResizePty` 重发）/工具卡/审批卡、`tab_size` 覆盖 CodeView 与 Diff、`show_line_numbers` 含 CodeView 粘性不透明左槽与动态槽宽及 Diff 动态槽宽、`code_word_wrap` 真折行与整块底部唯一横滚条、Timeline/RightPanel 精确观察签名、5 项三语 hint 键；`code_ligatures`/`timestamp_format` 保持 `PERSISTENCE_ONLY`）；R1/R2 拦截并清零 Greptile 2 条 P1 及 1 处假通过测试，R3 对 `660ade8` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=4`），Greptile `APPROVED`（9/9），PR CI `50809934842` 8/8 通过，`main` push CI `50812104848` 通过 |
| `#411` / `#305`、`#309` | `cb86d41` | G2-B 剩余字体消费者收口（`CodeView`/`Terminal`/`RightPanelView` 观察者/`Button`/`Popover`/`Composer`/`Commit`/`input_refresh`/`TextEditor Layout` 换字体保光标可见/`TextField ShapedLine`）；吸收 Greptile P2 并经变异反证防假通过；R3 对 `f6350ae` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=0`），Greptile `APPROVED`，PR CI `50750790294` 与 `main` push CI `50752541037` 通过 |
| `#410` / `#305`、`#309` | `762dc0f` | 修复 `Collapsible` 折叠面板展开正文裁切与初始态/淡出反向缺陷，拆分测试至 `collapsible_tests.rs` 并改确定性虚拟时钟、清零 `.expect()`；R3 对 `dfddeb8` `[APPROVE]`（`P0=0/P1=0/P2=0/P3=2`），Greptile `APPROVED`，PR CI `50737101558` 与 `main` push CI `50738373367` 通过 |
| `#409` / `#309` | `d4f4425` | 交接 G2-B 时间线字体实机取证与输入诊断报告（`docs/dev/desktop-preview-qa-g2b-fonts-2026-12-20.md`）；PR CI `50559828747` 与 `main` push CI `50560583418` 通过 |
| `#408` / `#309` | `c9fc366` | 类型化离线预览夹具覆盖工具卡、审批卡渲染入口；实机字体矩阵未验 |
| `#407` / `#309` | `8ef8905` | 工具卡伪命令、展开输出与审批卡命令接通代码字体族 |
| `#406` / — | `41bf132` | 旧 G2 合入与 CI 台账收口 |
| `#404` / — | `f328e42` | G2-B 字体首批：即时应用、持久化/重启恢复与缺失字体回退、窄窗字体下拉键盘交互；不是设置全量接线 |
| `#403` / — | `d30c446` | G2-A 修复繁中命令面板分组漏译、双侧栏并排时输入舱控制行叠字；非阻断 P2 留待后续复核 |
| `#405` / — | `9572453` | 修正 Git Emoji 增量标题校验范围，隔离每次 `main` push 的 CI 并发组；保留显式历史审计、扫描与 hooks，业务修复由 `#403` / `#404` 各自合入 |
| `#402` / `#400` | `3baade0` | G2-A：桌面三语动态切换覆盖设置中心等界面；合入后实机发现的两项缺陷已由 `#403` 修复并合入 |
| `#401` / — | `3098edc` | 收口 G1 实机复验、观察项与 AOCI 台账 |
| `#399` / `#398` | `bae5514` | `#396` 修复后 Anode 快速实机复验：追加报告 70 行（33 张 PNG+sidecar；新二进制 desktop `F9FEFAD2…`、daemon `24BB03B5…`）；P2-1 无输入自动重绘在 reject `+2.023s`/approve `+2.010s` 出现审计行且 t5/15/18s 同哈希（`4FC257FE…`/`B0EB7E35…`），P2-2 禁用原因完整换行，既有审批焦点/键盘/鼠标回归通过；未验证边界保留，P2-3 不在本轮范围 |
| `#397` / `#396` | `f084994` | 修复 P2-1 远端消解静置不重绘（绘制期 `cx.notify` 被吞 + `.cached()` 旧帧：拆 `flush_render_bindings`/`flush_timeline_if_due` 于 `tick`/`apply_daemon_update` 提交，新增 `shell/tests/remote_repaint.rs` 真实事件通道回归）与 P2-2 320px `+` 菜单禁用原因换行（`menu_row_with_reason` 分行换行 + 320px 回归）；未改协议/Daemon/依赖 |
| `#395` / `#392` | `7904094` | 新增 G1-A+B 合并后 Anode 隔离实机复验报告 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`（150 行，68 张 PNG+sidecar，`verify-evidence.ps1` 退出 0）；记录 `#393` 浮层阻塞、`c490ff7` 复验通过、P2-1/P2-2/P2-3 观察项与未验证边界 |
| `#394` / `#393` | `c490ff7` | 输入舱 `+`/权限/移交浮层统一 `anchored_panel` 表面（`surface_floating`/`border_strong` 1px/`RADIUS_MD_PX`/内部 `ScrollArea`）与 `place_overlay` 800×480/1280×720 安全定位、320px 宽度、滚轮与键盘可达；新增纯几何/真实宿主/滚动/键盘回归 |
| `#390` / `#385` | `28b7884` | G1-B 交付：输入舱 `+` 菜单单一来源与真实接线、运行中投递模式按键契约、时间线远端消解收敛不重绘、高危审批默认焦点拒绝且 `Enter` 不批准、检查点胶囊只读预览、终端 Esc 只发 PTY 且模态优先、终端主题令牌与浅色 ANSI 令牌化；主导者两次范围裁决（Esc 测试与 `shell/runtime_frame.rs` 焦点守卫）；R3 对 head `5c0581c` APPROVE（`P0=0/P1=0/P2=4`），抽屉焦点守卫/浅色终端对比度/斜杠命令还焦闭环，三平台 Rust 与 PWA 通过，`#385` 关单 |
| `#388` / `#384` | `7e70992` | G1-A 交付：弹窗/抽屉/分隔条画序与命中序、调度中心只读入口与降级、命令面板定位/滚动/中英文别名、工具坞宽窄屏与键盘可达、`800×480` 搜索裁切与底栏计数、空态单输入舱、引导计数/平台快捷键、隔离预览偏好保存与脱敏失败提示；macOS CI 后修复红绿灯 `inset` 工具坞锚点偏移；R2 对 head `0537bac` APPROVE（`P0=0/P1=0/P2=4`），三平台 Rust、Format、Greptile、PWA 通过，`#384` 关单 |
| `#389` / — | `c4f494d` | 修复波次派发多行投递结果解析 |
| `#387` / — | `bf0dfc5` | Claude 派发免询问模式与多行 JSON 解析修复 |
| `#386` / — | `2b85959` | 切换主导者监督与 Claude/DeepSeek V4.1 Flash 统一派发体制；新增 `scripts/paseo-run-claude.ps1`，更新 `AGENTS.md`、编排技能与台账 |
| `#383` / — | `0179252` | 修正代码索引 25 处悬空 R 源码引用（100% 可解析） |
| `#382` / — | `6cca06f` | 全仓 AOCI 认知索引收口（725/725 条目、当时 findings 清零） |
| `#381` / — | `ae32862` | 收口 Wave F4-A 台账，同步 F1–F3 与 `r5` 交付并更新经验库 |
| `#380` / `#360` | `4a17630` | Wave F3 交付：Anode Session 4 真机验收 + `r5` 本地预览包（`package-20261207-r5/` 17 成员 / `soxu-gpui-preview-20261207-r5.zip` 8,466,295 B / `2202B55360D0F9D476F4293FABE10A4D5F74E6C996508755A9CFFB8F542CB80A`）；矩阵 A 五视口×双主题 14 张、矩阵 B 三语言×双主题 12 张、矩阵 C Popup/Modal 31 张、矩阵 D UIA 44 份快照（均 `truncated=false`）、矩阵 E 帧探针 20 段、矩阵 F 共享包冷启动；64 张带 sidecar PNG 过 `verify-evidence.ps1`，`SOXU_FRAME_LOG` 四段静置 3 秒 0 重绘；三项 P1 复验闭环，`#309`/`#305` 保持 OPEN |
| `#379` / `#360` | `359e0c3` | 长提示 Toast 越界修复：Toast 宽度按客户区右边界钳制并保留关闭按钮可点区；UIA 提示范围右缘 1236 < 客户区 1288，`800×480` 最右像素 747 / 右留白 52 px（对照 `05d4bcf` 基线右缘触边 1279、UIA 溢出 22 px） |
| `#378` / `#360` | `05d4bcf` | 输入舱左控制行 ARIA 文本与 28 px 图标按钮叠撞修复；Dark→Light 切换后已挂载 Markdown 正文即时转深色，`800×480` 与 `1280×720` 下 `+`/权限/`@移交` 三项分离零叠字 |
| `#377` / `#360` | `8174b97` | 首次引导可见时 `Ctrl+,` 叠开设置并夺焦修复（引导期拦截设置与命令面板快捷键）；设置分段控件改为按单格宽而非整条总宽等分，11 处调用零压字，实测主题分段 75/76/75 px |
| `#376` / `#360` | `6d5f939` | Wave F1：全仓 `-Strict` 视觉卫生与 `>750` 行阻塞体量清零，超限文件按职责拆分 |
| `#375` / `#360` | `6b2a7ca` | Wave F2：多场景版本化黄金夹具集（`rich`/`empty`/`stress-200-turns`）与保留策略压测 |
| `#374` / `#359` | `4a4eb9e` | `docs/ops/PROGRESS.md` 收口 Wave E1/E2 合并基线并切换至 Wave F（`#360`）看板 |
| `#372` / `#359` | `6b86fa1` | Wave E2 交付：7 分区设置中心（`ResetAll` 复位、自定义强调色 `#RRGGBB`、字体降淡与实时样张、第 6 区切层进配对、第 7 区可折叠 7 级色彩令牌含 `surface_terminal` + 分类快捷键表）、提交/回退预演闭环、配对选项 A（`Icon::QrCode` + `ClaimPairing` + 1s 自持倒计时）、诊断四宫格/CLI 矩阵/环境脱敏、原生历史与首启闭环、调度 `UpdateSchedule` 与双能力门控、Inbox 分组批量已读及 Search `12vh` 对齐；R2 `[APPROVE]`（`P0=0/P1=0/P2=2`），`666 passed`，CI 7/7 绿，`#359` 关单 |
| `#373` / `#359` | `8af097a` | Wave E1 交付：右栏五页签、真 Split 双栏 Diff 补丁点击与批注写回输入舱、Checks 跨工作区/同工作区换会话作用域失效与同步失败可重试闭环、Artifact 空态剪贴板禁用及全宽审阅门控、原生单行 `typography::current` 对齐 `18px` 虚拟行；R3 `[APPROVE]`（`P0=0/P1=0/P2=3`），`640 passed`，CI 7/7 绿 |
| `#371` / — | `be22fb7` | `.gitattributes` 语言统计排除：`linguist-detectable=false` 排除 `.ps1`/`.sh`/`.py`/`.cs` 与 `scripts/**`/`.githooks/**`/`.github/**`/`.aoci/**`/`.pi/**`/`fixtures/**` 等非 Soxu 代码统计 |
| `#370` / — | `de88513` | `docs/ops/PROGRESS.md` 同步 Wave E0/B/D/C 基线与 Wave E1/E2 看板 |
| `#368` / `#356` | `f4d9ace` | Wave C 交付：时间线 `timeline/{cards,gate,view}` 拆分、`gpui::list`（`list_sync.rs`）真实虚拟化、五类 Oryn 工具卡生产限流投影（`project_tool_target`）、审批/提问卡柔和边框与 200ms 坍缩、贯穿线检查点与选区引用写入输入舱（`QuoteSelection -> ComposerView::append_quote`）；R2 `[APPROVE]`（`P0=0/P1=0/P2=6`），`lib 561` + 集成全绿，CI 全绿，`#356` 关单 |
| `#369` / `#357` | `3b44a7a` | Wave D 交付：`composer/{view,stats,mod}` 拆分、三态悬浮输入舱（760px/#212121/22px）、一体化 `Agent·模型·思考` 选择器与 `lost-controls` 微提示、三色 `ProgressRing`、`SessionStatsPopover`、变更药丸与挂耳队列、`250ms` 防抖 `SaveDraft`、`#` 空态防吞 Enter 与 5 条既有回归用例恢复；R2 `[APPROVE]`（`P0=0/P1=0/P2=6`），`590 passed`，CI 全绿，`#357` 关单 |
| `#367` / `#355` | `4668c2b` | Wave B 交付：`shell` / `ui` 拆解与 `ui/{widgets,text_field}.rs` 清零、`PreferencesStore` 托管偏好、空态单输入舱、顶栏 HoverExpandDock、左栏项目/Worktree 树与归档区、会话页签与子代理轨、底栏五态与计数修复；R2 `[APPROVE]`（`P0=0/P1=0/P2=8`），CI 全绿，`#355` 关单 |
| `#366` / — | `f40e7b7` | `.gitattributes` 工程优化：脚本/Hooks LF 强制、Rust/TS/Markdown diff driver、二进制标记与 `linguist-generated` / `export-ignore` 归一化 |
| `#365` / `#358` | `0974336` | Wave E0 交付：只读协议/Daemon `GetEnvironmentDiagnostics`（Magpie 双态拓扑 + 7 CLI）与 `ListNativeHistory`（本机原生会话只读列表）；R1 `[APPROVE]`，`1150 passed`（`17 ignored`），CI 全绿，`#358` 关单 |
| `#364` / — | `b3336b4` | Wave A1 跟进治理：`check-all.ps1` 与 `ci.yml` 补齐 `--examples` 测试覆盖及台账收口 |
| `#363` / `#354` | `e059847` | Wave A2 交付：`crates/soxu-ui` 组件拆分（`components/mod.rs` 收敛）、45+ Lucide 图标与 7 CLI 品牌 SVG 入库 `src/assets`、完整 Popup（ContextMenu / Menu / Popover 与焦点管理）、`TypographyConfig` / `UiLabels` / `motion.rs`、`MarkdownView` 与跨段拖选/代码高亮；主控 R1 六条阻断（B1–B6）在 PR 内返工后合入，**B6 跨段拖选在 `crates/soxu-ui` 内实现、未降级为整段选择** |
| `#362` / `#353` | `d18db41` | Wave A1 交付：三语同源 i18n 生成器 `scripts/sync-i18n.mjs`（`zh-CN`/`zh-TW`/`en-US` 320 键，移动端 TS 与桌面端 Rust 生成物同源）与 `scripts/verify-gui-hygiene.ps1` 视觉卫生防呆门禁 + 回归自测入库，同步补齐 `check-all.ps1` 自测接线、`soxu-gui-visual-spec` 与 `REVIEW-TEMPLATE` 体量口径；共 17 文件，远端三平台 CI `8/8` 全绿，`#353` 关单；主控审核遗留 P2-1/4/5/6/11 由本波 `#353-FOLLOWUP` 跟进修复 |
| `#351` / `#340` | `3cb9890` | `crates/soxu-ui` 独立交互式 Gallery 示例页（`cargo run -p soxu-ui --example gallery`，涵盖 3 组 20+ 控件、Light/Dark、320px 窄宽尾部省略、GPUI 减弱动效标志及模拟开关、`SOXU_FRAME_LOG` 采样）；`Cargo.toml`/`Cargo.lock` 仅 `[dev-dependencies]` 最小同步同源 `gpui-pre-platform = "=0.3.14"`；同步移除 `AGENTS.md` 与 `gpui-component-workflow/SKILL.md` `[待确认]` 标注；独立审核 R1–R2（`P0=0/P1=0/P2=0`，库 62 + Gallery 12 全绿），三平台 CI 8/8 全绿，`#340` 关单 |
| `#350` / — | `1b0464d` | `#309` 运维台账收口：同步 `PROGRESS` 主线基线至 `32c71a2` 与 `r4` 本地预览包（降级 `r3`），在 `LESSONS` 归档 `L-029` 并新增 `L-045`（活跃表维持 25 条） |
| `#349` / `#309` | `32c71a2` | `#309` Anode Session 4 四视口真机验收与 `r4` 本地预览包交付（`package-20261205-r4/` / `soxu-gpui-preview-20261205-r4.zip`，95 组带 sidecar 截图、`verify-evidence.ps1` 过检、双次冷启动一致）；原子提交闭合 6 项缺陷（`<900px` 左抽屉、ConPTY 点击与键盘实窗回归、左右抽屉双向 Tab 环绕、`<1120px` 右抽屉与分隔条预算、220ms 滑动/减弱降级、退场键入隔离与还焦）；独立审核 R1–R4（`P0=0/P1=0/P2=0`），桌面 560 测试与三平台 CI 7/7 全绿；`#309` 仍保留物理 90Hz+/读屏/原生中文 IME/写链路待办保持 OPEN |
| `#348` / — | `e7f850c` | Wave 3 运维台账收口与 `.gitignore` 精确放行 Pi `.agentrouter-*` 运行期缓存（`LESSONS` 归档 `L-020`/`L-028` 并新增 `L-043`/`L-044`，活跃表维持 25 条） |
| `#347` / `#345` | `80a4499` | Wave 3 落地：中右栏独立 `.cached()` 实体化与双向零重绘回归、`Splitter`/`TextInput`/`CodeView`/`OverlayScrollbar`/`ShortcutRecorder`/`SOXU_FRAME_LOG` 深接、F2/F4/F5 根治（实测正文首字与抽屉居中、三过滤框真实 `FocusHandle` `/` 与 `Escape` 统一、选中有效工作区终端门控与 `Tab`/`Esc`/卸载集中还焦）及全窗无障碍收口；独立审核 R1–R3（`P0=0/P1=0/P2=0`），本地双包 614 项与远端三平台 CI 全绿 |
| `#346` / — | `ab61151` | Wave 2 运维台账收口：刷新 `PROGRESS` 主线基线与队列，在 `LESSONS` 归档 `L-016`/`L-018` 并新增 `L-041`/`L-042`（活跃表维持 25 条） |
| `#344` / `#342` | `ed81eeb` | Wave 2 落地：拆出 `TitlebarView`/`SidebarView`/`StatusbarView`/`OverlayHost` 独立 `.cached()` 实体、同帧共享过渡色板与原生场景 `Pulse`，核心 Chrome 迁移至 `soxu-ui`，根治 F1/F3/F6（含只读副连接 `ServerHello` 握手与主 `EventCursor` / `snapshot_floor_seq` 双轨水位线同步及跨水位/跨广播待结算历史保留、macOS 终端快捷键放行与命令面板 Tab 分区跳转）；独立审核 R1–R9（`P0=0/P1=0/P2=0`），角色 C 独立复跑 596 项、全仓 1,173 项与远端三平台 CI 全绿 |
| `#343` / — | `831f926` | Wave 1 运维台账收口：刷新 `PROGRESS` 主线基线与队列，在 `LESSONS` 归档 `L-001`/`L-007` 并新增 `L-039`/`L-040`（活跃表维持 25 条） |
| `#341` / `#338` | `1e0b966` | Wave 1 底座落地：新建零业务依赖 `crates/soxu-ui`（`theme`/`assets`/`a11y`/`keynav`/`press`/`motion`/`frame_probe`/`redraw`/`measure`/`scrollbar`/`splitter`/`popup`/`text_input`/`text_editor`/`components`），彻底移除 `gpui-component` 与 `theme/bridge.rs`，迁移桌面端至原生 `TextEditor`/`PrepaintMeasure`/`OverlayScrollbar`；独立审核 R1–R3（`P0=0/P1=0/P2=0`），本地双包 573 测试与远端三平台 CI 8/8 全绿 |
| `#339` / `#337` | `f67623c` | GUI 重设计方案（`ADR-015`）与 GPUI 工程规范落地：基于本地 `gpui-pre-0.3.14` 源码实证创建 5 个 GPUI Skill、增量更新 `AGENTS.md` 与编排技能、脚本切至 `magpie/group/coding-high` + F 盘构建清理、调整 `.aoci/config.json` 分块至 `4000` tokens；全仓门禁与三平台 CI 8/8 全绿 |
| `#324` / `#308` | `3642861` | 右栏四页签真实数据与交互：`RightPanelState` 单一持有、Diff/Files 走 `GetWorkspaceDiff`/`ReadDiffReview`/`ListWorkspaceFiles`（`skip_reason` 四态、三元组陈旧丢弃、`directory_prefix` 惰性展开）、Scripts/PTY 接线、滚动容器与 `ScrollHandle` 保位、窄屏抽屉；R1→R5 五轮审核，实机修掉 6 个缺陷（pressed 类同源、resize 陈旧/软失败、InspectScript 令牌、滚动 id 改错函数、终端 VT 累积重复） |
| `#326` / `#305` | `114b394` | 开发流程工具入库：`scripts/cargo-slot.ps1`（2 槽 × `jobs=2`）、`scripts/verify-evidence.ps1`（证据 SHA 核对）、`docs/ops/REVIEW-TEMPLATE.md`（六段审核模板 + 声明核对） |
| `#325` / `#323` | `976e854` | PTY 输出泵只转发首片（终端无回显）修复：读泵 `session.rs` 修最小路径，`PTY_PUMP_JOIN_GRACE` 未放宽，新增 Windows 真实 PTY 用例 |
| `#319` / `#316` | `bef0c5f` | 窗口 chrome 实施：自绘三键 46×48（`WindowControlArea` 命中、关闭红底、0ms 状态）、三段拖拽槽、标题栏两态居中 + 渐进收缩、`compute_default_window_bounds` 90%/88% 钳制。首轮审核 1 阻断（pressed 粘滞）→ 返工补 `on_mouse_up_out` + 回归用例 → 二审 APPROVE；CI 三平台全绿 |
| `#318` / `#307` | `7687517` | 输入舱与时间线 MS1：真实编辑与 IME 组合护栏、发送/停止三态投递、权限 6 档、`@` 移交、工具卡、审批/提问卡、`request_id` 关联与回滚、主题桥接单一入口；审核 APPROVE 0 阻断；14 条证据 + 21 条请求帧 |
| `#312` / `#305` | `b6386dc` | 刷新 UI 产品化依赖顺序与进度看板，登记 `#310`/`#311` |
| `#310` / `#305` | `ae92d78` | 登记 UI 产品化波次、依赖顺序与“壳层可渲染但交互未闭环”边界 |
| `#304` / `#210` | `0c19d50` | 收口 Anode 预览复核、真实只读连接采样、资源边界与工作树纪律 |
| `#303` / `#210`/`#281` | `1aec66a` | 刷新合入后看板并登记 Anode seat、工作树唯一性与清理纪律；main push CI `46400090946` success |
| `#302` / `#210` | `6755ce5` | r3 程序预览、M6 发版边界与 AOCI 看板收口；PR CI `46394494554` 与 main push CI `46394805891` 均成功，docs-only 跳过 Rust/PWA |
| `#301` / `#281` | `2b795d0` | AOCI 跨 PR 认知欠账与机器基线收口：`aoci.code.txt` 47 个对象 Entry + 基线指纹；`code_source=335`/`code_entry=335`、`missing/stale/unbaselined/orphan=0`、`findings=0`、`governance_aligned=true`；**完整 Overview/Attestation 仍受 `L-004` 阻塞** |
| `#300` / `#210` | `b1ca332` | `#299` 合入、独立 DPI-aware 预览复核与资源边界收口；§3.1 只读边界、§3.2 短窗实测与 §3.4 风险拆分 |
| `#299` / `#293` | `d18dfa3` | GPUI 只读 Daemon 连接：endpoint 探测与重连退避、首屏快照、事件游标、状态栏五态与计数、有界 UI 通道；`Part of #293`，Issue `#293` 已关闭 |
| `#296` / `#294` | `aac1cc6` | 更正 `PrintWindow` 裁边伪影：旧图按 client 尺寸建图，画面右移 11 物理 px；UI 实际无裁切，`#294` 关闭 |
| `#292` / `#210` | `ff00d9a` | 程序预览、M6 发版 dry-run 与资源治理现状收口 |
| `#291` / `#210` | `8990a73` | 修复后程序版预览证据：四张 DPI 感知截图、裁切逐项目视复核、5 分钟夹具采样与边界声明 |
| `#290` / `#210` | `5046d36` | `--preview-fixture <path>` 只读夹具入口（版本化 JSON + 保留策略）；`canvas_content_width(reserved_width)` 钳制阅读列修复 Docked 裁切；`soxu-desktop` 296 测试通过 |
| `#289` / `#286` | `a006039` | 程序版预览与资源基线收口：release 程序版、10 分钟空态采样、`L-031` 登记 |
| `#288` / `#286` | `11555d9` | `WorkbenchGeometry` 固化逻辑视口高度预算，Titlebar/主体/Statusbar 禁止挤压；DPI 感知实机截图与逻辑断点测试 |
| `#287` / `#285` | `48f2d2b` | release 扩展负载三场景：8 PTY 满载、8 脚本并发、留存触发；daemon 工作集较 debug 下降 17.2%–22.2%；更早明细见 [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md) 与 `docs/dev/*-2026-11-30.md` |

### 2.4 M6-D 发版 dry-run

**本地（已完成）**

| 产物 | 字节 | SHA-256 |
| :--- | ---: | :--- |
| `target/release/soxu.exe` | 4,753,408 | `CC00D02EA930DD2A9BE9CE8FE585D718764D6ED837D89B4C01BB7F2B23B65BCB` |
| `target/release/soxu-daemon.exe` | 13,716,992 | `6FAF1AB87BBF6D42B051D32BA0C1D334654915D1A5ED3A7C7BB2A898BCB63650` |

隔离数据目录 `%TEMP%\soxu-m6-dryrun`、端口 17698；`soxu status` / `soxu version` 均成功，0 项目/工作区/会话；DB 4,096 B + WAL 144,232 B + SHM 32,768 B。全程未建 tag、未建 Release。

**远端（M6 仅剩 `#295` 两项外部授权，均待用户裁决）**

1. **0 tag / 0 Release**：`git tag` 与 `git ls-remote --tags origin` 均为 0 条，`gh release list` 为空。主仓 `Release` 由 `push: tags: v*` 触发，`workflow_dispatch` 也必须给 `version` 且要求对应 `v<version>` 已存在。
2. **主仓未配置 `SOXU_RELEASES_TOKEN`**（`gh secret list -R TanCan1998/soxu` 为空），主仓 `Release` 会在 dispatch 阶段以 `::error::未配置 secrets.SOXU_RELEASES_TOKEN` 失败；联动仓 `TanCan1998/soxu-releases` 仅有 `SOXU_DEPLOY_KEY`，其 `Release` workflow 要求 `TanCan1998/Soxu` 的官方 `v<version>` tag（`v<version>` 或 `refs/tags/v<version>`）。

> 结论：M6 状态是**收尾/外部授权阻塞**，不是已完成。需用户侧动作：确认语义版本 `0.1.0` 并明确授权创建/推送 `v0.1.0` tag、在主仓配置 PAT。**禁止自行创建或推送 tag，禁止在本文、Issue 或 PR 中写「已发布」。**

### 2.5 进行中与未闭合

- **G2-B 剩余字体与 5 项排版设置前端闭环（`#410`–`#412` 已合入，实机与剩余边界保留）**：`#410` 从 `dfddeb8` squash 为 `762dc0f`（PR CI `50737101558`、`main` push CI `50738373367` 通过），`#411` 从 `f6350ae` squash 为 `cb86d41`（PR CI `50750790294`、`main` push CI `50752541037` 通过），`#412` 从 `660ade834964a97e637e629ca7f7e3beb5ea54a4` 经 R3 独审 `[APPROVE]`（`P0=0/P1=0/P2=0/P3=4`）后 squash 为 `65a66ba8f5fd55bf41a6a87c5cfedb692358a6dc`（PR CI `50809934842` 8/8 通过；`main` push CI `50812104848` 已实查为 `completed/success`）。本轮把 G2-B 剩余前端字体消费者与 5 项核心排版/阅读设置接入真渲染；虚拟/无头单测与逻辑审查不能等同于跨平台 GUI 真机验收或物理字形渲染验收。**诚实边界**：`code_ligatures` 仍留在 `PERSISTENCE_ONLY`（需另行核实底层字形/HarfBuzz 能力）；`timestamp_format` 同样留在 `PERSISTENCE_ONLY`（尚无时间线时间戳 UI 设计，不虚构控件）；G2-B 隔离实机字体矩阵仍受阻（见下条与 `#409`）。本轮未触碰 `aoci*.txt`/`.aoci/**`，AOCI 跨 PR 历史欠账仍保持未补齐。
- **Wave G3-A 真实 Daemon 业务写链路端到端闭环（`#414` 已合入，实机与写授权边界保留）**：`#414` 从 `ce5e2ff9880cbbebb5d1184e25ce6ba075e3f2f6` squash 为 `8cfc905a7003e0b7d25916843ac9a48ff2de1c1c`（PR CI `50842716244` 三平台 Rust + Format + Emoji + `CI Gate` 通过、PWA 范围外跳过；`main` push CI `50845587721` 在 2026-12-22 本次核查时为 `in_progress`，如实记录、不臆测后续结果）。本轮以进程内真实 `soxu-daemon`（真实 Axum WS + SQLite WAL + 真实跨平台脚本子进程/PTY + 子进程隔离 `#[gpui::test]` 挂载 `WorkbenchShell`）跑通 5 条业务写链路，并在切换至生产唯一 `shell::snapshot_events::apply` 时修复 `DaemonEvent::PairingDeviceUpdated` 漏折叠至 `StateSnapshot.paired_devices`。**诚实边界**：不依赖真实外网 LLM API 或外部驱动长会话（`native_turns: None` 隔离编排器状态机）；脚本 stdout 不经协议 v1（以子进程标记文件 + `ScriptsState` 退出码双证）；PTY OS 级进程树回收由既有 `soxu-daemon/tests/pty_lifecycle.rs` 覆盖；M3 写入口（`ExecuteRewind`/`ExecuteStructuredCommit`）仍待写授权裁决；跨平台物理真机/读屏/90Hz+/原生中文 IME 及 AOCI 跨 PR 历史欠账仍未闭合。本轮未触碰 `aoci*.txt`/`.aoci/**`。
- **G2-B 时间线卡片字体 `#407` / `#408`（已合入，实机矩阵受阻）**：#408 的 [PR CI `50516186354`](https://github.com/TanCan1998/Soxu/actions/runs/50516186354) 与 [`main` push CI `50517393559`](https://github.com/TanCan1998/Soxu/actions/runs/50517393559) 均成功，PWA 跳过；与实施测试及实机证据分列。固定 `c9fc366` 的实机 A 轮仅确认默认字体下审批命令可见，工具卡两处无实机文字证据，三表面字体矩阵仍未测。02 独立探针鼠标未投递、UIA Invoke 成功；03 仅确认自然显示、未获前景且未发输入。证据与恢复条件见 [G2-B QA 交接](../dev/desktop-preview-qa-g2b-fonts-2026-12-20.md)。
- **G2-A 三语切换 `#402`（`MERGED`，`#400` 已关闭）**：最终已审 head `8760fdde0b259abc15484087adff2e811a061304` squash 为 `3baade08fd19b25d0ee64433208c0284cbed7dcf`，两棵树同为 `749a5bf6d54cd3ebe8bdcfab2d79b1381326f27f`。PR CI run `50082642258`（`pull_request`，head `8760fdde`）为 `completed/success`（8/8）；治理 Gitleaks 实际全历史扫描 273 个提交、`no leaks found`，范围检测自测、Paseo 编排回归、CI 门禁回归矩阵与发布工作流契约四个条件专项 `skipped`（不计通过）。合入后 `main` push run `50084596391`（`push`，head/checkout `3baade0`）为 `completed/failure`：范围检测、格式、PWA 与三平台 Rust 通过，治理作业在旧 `[Git History]` 步骤被 `main` 祖先 `d230d68` 的 `Refine GitHub language statistics` 阻断，Gitleaks 与四个条件专项均 `skipped`，`CI Gate` 随治理失败；属旧治理历史红灯而非 G2-A 新业务失败，`#405` 修复后另证。
- **G2-A 合入后修复 `#403`（`MERGED`）**：从 `786bdcaf3d7bb18e9ac4e0e48e1189a219c406bc` squash 为 `d30c446e166c9fecefcdbcf7478fd4b238adfcc0`，两棵树同为 `630b6411ae7e5a3f7f990f06b75ab2d3c5f35738`。独立 PR CI run `50315116448`（`pull_request`，head `786bdca`）和该合入提交的 `main` push CI run `50317986165`（`push`，head `d30c446`）均为 `completed/success`（8/8）；两处治理 Gitleaks 实际全历史扫描分别 270 / 269 个提交、`no leaks found`，四个条件专项均 `skipped`（不计通过）。修复繁中命令分组漏译，并按中栏可用宽度收起控制标签。旧候选 `345f938f79ab6165c588f16e8a50811fa2f5d43d` 的 Windows Anode 证据覆盖 `1120×591` 双侧栏三语不叠字、`800×480` 抽屉态恢复标签、繁中分组与键盘焦点，不代表合入后重测、在线发送或跨平台实机通过。独立 UI 审核 `APPROVE`（`P0=0/P1=0`）；非阻断 P2 线程仍未解决、未过期，只有原评论，未人工处理：输入舱脚条测试未覆盖 `420px` 费用收起边界两侧的非空遥测布局。
- **G2-B 字体设置首批 `#404`（`MERGED`）**：从 republish 候选 `171cf00bb687d6cf46520a0658b23fcc077de26b` squash 为 `f328e423cc19971501ec5a779d5af24a7bbb0e2d`；合并树与已审候选同为 `e5f0ce877f2beb017116a667136643f9070baf71`。首批只覆盖已接线的字体消费者、即时生效、持久化/重启恢复与缺失字体回退、窄窗字体下拉交互；不覆盖全部设置消费者。真实 Diff、真实 Daemon 持久化/业务写链路及跨平台 GUI 未全面复验。
  - **R5 与同源集成**：R4 移除新增的 7 处 `.expect()`；R5 `e02fb01` 将更早回归里的 3 处 `.expect()` 改为带上下文的显式失败，保留裁切、键盘、滚轮和点击断言，不改生产下拉代码。集成 `#403` 后，简中、繁中、英文各 1488 键，保留命令分组、输入舱短标签和字体说明，桌面 Rust 与 PWA TypeScript 生成物同源。
  - **republish PR CI `50326766981`**（`pull_request`，head `171cf00`）：`completed/success`（8/8）。范围检测、格式、三平台 Rust Clippy/测试、PWA 类型检查与构建（含三语同源校验）、Emoji/隐私及 `CI Gate` 通过；Gitleaks 日志显示实际扫描 270 个提交、无泄漏发现。范围检测自测、Paseo 编排回归、CI 门禁回归矩阵、发布工作流契约这四个条件专项 `skipped`，不计通过。截至本次只读核对，该 PR 的两条既有 P2 线程（短窗键盘高亮滚动、`.expect()`）均为 `resolved/outdated`，不等同于本次人工处理或 `#403` 的线程状态。
  - **合入后 `main` push CI `50330776572`**（`push`，head `f328e423cc19971501ec5a779d5af24a7bbb0e2d`）：`2026-12-18T15:54:33Z` 回读仍 `in_progress`（范围/PWA/格式与治理已完成，三平台 Rust 的单测与集成测试仍在运行）；`2026-12-18T15:59:48Z` 回读为 `completed/success`（8/8，run 更新于 `15:59:27Z`）。实际步骤：范围检测、格式、三平台 Rust Clippy/测试、PWA（含 i18n 三语同源校验与桌面预览构建）和 `CI Gate` 均 `success`；治理作业 Emoji 校验与 Gitleaks `success`（日志实扫 266 个提交 / `no leaks found`），四个条件专项仍 `skipped`，不计通过。
  - **历史候选证据（不移作合入版证据）**：R4 `9a5f915e06233715c2223263a37c699baaa43906` 的 run `50290968537` 因旧 Emoji 历史步骤失败，Gitleaks `SKIPPED`、`CI Gate` 失败；当时 `.expect()` P2 线程虽过期仍未解决。R3 `fbb65b877ad4ef76c9ecd2892e793fc0ea54e01d` 独审 `APPROVE`（`P0=0/P1=0`），当时 Greptile 与 GitHub 均为 `APPROVED`、未解决线程 0；`320×160` 回归覆盖高亮项跟随滚动、Home/End、上下键跨可视区与循环、Enter 确认可见项及重开定位。`800×480` Anode 实机证据（18 帧）仅对应更早的 `a86991a9bc1dc61d02e1458bb47d600bee1c90e7`，未在 republish 候选上重测。
- **历史两轮 CI 归因（同一基线，非新提交题名违规）**：`#403` 的 run `50127302100` 检出临时合并 `f34bb74`，`#404` 的 run `50223322623` 检出 `c1160af`；临时合并、上面列出的 PR head 与 `main` 基线不是同一个 SHA。两条 PR 的标题和各自新增提交标题符合规范；临时合并进入滚动历史窗口，但失败标题 `Refine GitHub language statistics` 属于 `main` 基线祖先 `d230d687da3574fbff770e1e3374a978e82c83e0`，并非 PR 新增。范围检测、格式、PWA、Windows/Linux/macOS ARM64 Rust 和 Greptile 检查均通过；两次 `CI Gate` 唯一失败项均为 `governance-and-privacy`，其中标题步骤报 `[Git History]`，随后独立 Gitleaks 步骤为 `SKIPPED`。标题失败不是密钥扫描命中，`SKIPPED` 不是 `PASS`；不挪用其他候选的本地扫描结果。
- **`#405` 治理修复与 PR CI（已合入）**：R2 `ff4a39791ea88fc418529e4d83d515199e4757fa` 的 PR run `50302461282`（`pull_request`，head `ff4a397`）实际执行并通过 Emoji 与 Gitleaks 全历史扫描（273 个提交 / `no leaks found`），但 Linux 浅克隆夹具丢失源参数，矩阵仅 `524/525`，总门禁失败。R3 只修复夹具。精确已审 head `a725aeedf0f0a5076a21b39e0beb79e0ea8dd789` 获独立复审 `APPROVE`（`P0=0/P1=0/P2=0`），PR run `50307090686`（`pull_request`，head `a725aee`）为 `completed/success`（8/8），治理作业、实际 Gitleaks 全历史扫描（274 个提交 / `no leaks found`）、范围检测自测、Paseo 编排回归、CI 门禁回归矩阵（`525/525`）与发布工作流契约均实际执行通过，随后正常 squash 为 `9572453274563a221250f081300dc9e829b876f0`。扫描范围和 hooks 未缩减；R2 的本地完整门禁、R2 远端失败与 R3 远端通过是不同证据。
- **`#405` 合入后的 `main` push CI**：run `50311286536`（`push`，head `9572453274563a221250f081300dc9e829b876f0`）绑定 squash 提交 `9572453274563a221250f081300dc9e829b876f0`。`2026-12-18T14:12:59Z` 首读仍在运行；`2026-12-18T15:54:28Z` 回读为 `completed/success`（8/8），治理步骤中的实际 Gitleaks（270 个提交 / `no leaks found`）、范围检测自测、Paseo 编排回归、CI 门禁回归矩阵及发布工作流契约均确实执行并通过。PR CI 和各次 `main` push CI 按事件与 SHA 立证，不能互代。
- **【2026-12-17 G1 合并实机复验与观察项闭环】**：G1-A（`#384`/PR `#388`/`7e70992`）与 G1-B（`#385`/PR `#390`/`28b7884`）已合入 `main` 并关单；`#392` 合并后实机复验（PR `#395`/`7904094`，68 张 PNG+sidecar）经 `#394`（`c490ff7`）修复 `#393` 输入舱浮层后通过；`#396` 观察项由 `#397`（`f084994`）修复并于 `#398` 修复后快速实机复验（PR `#399`/`bae5514`，33 张 PNG+sidecar）确认 **P2-1/P2-2 闭环**（无输入自动重绘 +2.0s 收敛、320px 禁用原因完整换行）。主导者裁定 G1-A+B 合并实机回归及两项观察闭环，**ADR-018 G2 门禁满足**；G1 复验台账与 AOCI 认知由 `#401` 收口。`#305`/`#309` 保持 `OPEN`；**P2-3（`deferred` 浮层 UIA 树未暴露菜单项）单列为后续无障碍专项**；物理 IME/读屏/90Hz+ 真屏/macOS/Linux 真机与真实 Daemon 写链路仍未验证。
- **【2026-12-07 Wave A1–F3 已全部闭环】**：`#353`（`d18db41`）、`#354`（`e059847`）、`#358`（`0974336`）、`#355`（`4668c2b`）、`#357`（`3b44a7a`）、`#356`（`f4d9ace`）、Wave E1（`#373`/`8af097a`）、Wave E2（`#372`/`6b86fa1`）、Wave F1（`#376`/`6d5f939`）、Wave F2（`#375`/`6b2a7ca`）与 Wave F3（`#380`/`4a17630`）均已锁 SHA 合入 `main` 并关单，三项 P1 修复（`8174b97`/`05d4bcf`/`359e0c3`）同批复验闭环；F 盘当前可用约 **73.4 GiB**（`target/preview-evidence/` 完整保留）。
- **Wave C / Wave D / Wave E0 非阻断 P2 后续追踪项（集中至 Wave E / F 收口）**：
  - Wave E0 P2-11：`crates/soxu-daemon/src/state/discovery.rs` AOCI 维护随 Wave F 统一 `aoci_maintain` 收口；
  - Wave D P2（`#369`）：`R2-a`（提交后清 `autocomplete`）、`R2-b`（补回 3 处子断言含 `composer-disconnected` 渲染断言）、`P2-3`（`lost-controls` 3.5s 到期重绘定时器）、`P2-5`（队列 28×28 外扩 44px 热区与常量去重）；
  - Wave C P2（`#368`）：`P2-3`（`pseudo_lines` 协议扩展）、`P2-5`（`parse_diff_tally` 改协议字段）、Daemon 实盘 `tools: Vec::new()` 与 `steer_badge` 占位、`Artifact` 右栏联动（随 Wave E `#359`）、`timeline_text`/`composer_text` 三语迁入 `design-system/soxu/i18n/*.json` 与全量四视口视觉截图（随 Wave E/F `#360`）。
- **【2026-12-05 `#309` 真机验收与 `r4` 预览包交付】PR `#349` 已合入 `32c71a2`**：Wave 1–3（`#337`/`#338`/`#342`/`#345`）与 `r4` 真机基线验证已闭环，完整报告、95 组证据矩阵与交付哈希见 [`desktop-preview-qa-r4-2026-12-05.md`](../dev/desktop-preview-qa-r4-2026-12-05.md)、[`desktop-preview-qa-matrix-2026-12-05.md`](../dev/desktop-preview-qa-matrix-2026-12-05.md) 与 [`desktop-preview-r4-release-2026-12-05.md`](../dev/desktop-preview-r4-release-2026-12-05.md)。`#309` 保持 **OPEN**，剩余仅物理 90Hz+ 真屏帧率、真实读屏播报、系统原生中文 IME 候选窗以及业务提交/审批写链路待后续专项验收。
- **`#305` UI 产品化史诗（OPEN，当前主线）**：`#306`（`#313`/`9bf0d91`）、`#311`（`#314`/`7afa94c`）、`#307` MS1（`#318`/`7687517`）、`#316`（`#319`/`bef0c5f`）、`#308` 右栏（`#324`/`3642861`）、`#322`（`#328`/`cd1492a`）、Wave 1（`#338`/`#341`/`1e0b966`）、Wave 2（`#342`/`#344`/`ed81eeb`）、Wave 3（`#345`/`#347`/`80a4499`）、`#309` r4 实机验收（`#349`/`32c71a2`）、`#340` Gallery（`#351`/`3cb9890`）、Wave A1（`#353`/`#362`/`d18db41`）与 **Wave A2（`#354`/`#363`/`e059847`）** 均已合入。
- **本波收口状态（2026-12-05）**：`main = 3cb9890`，`git worktree list` 主检出之外仅保留本治理小 PR 工作树，主检出 `target/debug`、`target/tmp`、`target-review-340` 与已合入分支/工作树（`qa/309-r4-acceptance`、`docs-qa309-closeout`、`feat-340-ui-gallery`）均已回收，保留 `target/preview-evidence/package-20261205-r4/` 与 `soxu-gpui-preview-20261205-r4.zip` 完好，F 盘可用约 **`88.42 GiB`**；`#340` 心跳 `35505b51` 已删除，Anode Session 4 维持 `1280×720@100%` 且租约已归还。
- **`#308` 遗留缺口（如实）**：终端 VT 仅最小子集（`ESC[J` 只消费不清屏、滚动区/制表位/全屏 TUI 不支持）；`Split` 只切形态未并排渲染；Checkpoint 基准候选未接会话检查点列表；滚动保位已实现但缺 Anode 实机证据（`seat_scroll` 报 `screen did not change`）；列表无虚拟滚动。
- **`#319`/`#324` 遗留非阻断项与治理收口**：① `daemon_connect::pending_overflow_forces_resync_snapshot`（`sleep(700ms)` → 服务端首连接溢出断连确定性信号）、`scripts/clean-targets.ps1`（30 秒单位修复 + `target/preview-evidence/` 保护 + 夹具回归）及 `pty_lifecycle::process_tree_termination_reaps_grandchild`（兼容 `RUST_TEST_THREADS=1` 下 `libtest` 单行拼接输出）已纳入本治理稳健性 PR 闭环；② 窗口自绘三键在 UIA 快照中未单独暴露节点、物理读屏播报/90Hz+ 真屏/原生中文 IME 候选窗仍待 `#309` 物理真机专项复核。
- **`#210` 内存治理（OPEN，伞形）**：debug 三场景（`#278`）、release daemon 三场景（`#285`）、GPUI release 空态 10 分钟（`#286`）、非空夹具入口 + Docked 裁切修复（`#290`）、6 分钟夹具采样与 r2 预览包（`#210` 评论）、`#299` 合入后真实只读连接 10 分钟采样、r3 程序预览包（`b1ca332`，§2.1）与两组 5 分钟采样（§3.2）已完成；独立 Anode 复核已交付评论 [issuecomment-7275693986](https://github.com/TanCan1998/Soxu/issues/210#issuecomment-7275693986)，r3 包 23/23、工具卡三态交互、真实只读连接 10 分钟采样均完成。**剩余**真实非空长会话与长会话裁剪、PWA 长时观测、DB 空闲页/`VACUUM` 容量治理（`#155` 的 VACUUM 策略待裁决）；窗口显示区未钳制的候选缺陷单列记录，不混入内存结论。
- **`#281` AOCI 跨 PR 欠账（2026-12-17，`#401` 历史收口）**：`#382`（`6cca06f`）曾把全仓收口到 725/725 条目与当时 findings 清零，`#383`（`0179252`）修正 25 处悬空 R 引用。在 `main = bae5514`（合入 `#394`/`#395`/`#397`/`#399` 后）复测：**`aoci check --repo . --json` 实测 `code_source_count = 731`、`code_entry_count = 730`、`findings = 9`、`governance_aligned = false`**（`code_missing = 1`、`code_unbaselined = 1` 均为新增 QA 报告 `docs/dev/desktop-preview-qa-g1-2026-12-17.md`；`code_stale = 6` 为 `menus.rs`/`overlays.rs`/`composer/view/tests.rs`/`daemon_events.rs`/`shell/render.rs`/`runtime_frame.rs`；`observed_pending = 1` 为 `shell/tests/remote_repaint.rs` 新增与 `shell/tests/mod.rs` 变更；另 E 规模 1/730：`overlays.rs` 标注 M 应按 421 行归 L）。已合入的 `#401` 在 `docs/ops/*` 稳定后完成 `observe` 证据复核（`aoci scope acknowledge --reviewed-by soxu-agent-281`），按正式治理流程经 `aoci_maintain` + `aoci_update_entry` 增量维护受影响条目（含新增 QA 报告与本次文档条目，保留 `source_sha256`/`candidate_id`/批次身份，不重建全仓索引、不手改索引文件与 `.aoci/config.json`）；收口目标与最终结果以 `aoci check --json` / `aoci verify --json` 实测为准（**收口后 `findings = 0`、`governance_aligned = true`、`structure_valid = true`、`code_entry_count = code_source_count`、E 规模 0 错配**）。完整 Overview/Attestation 仍受宿主单条工具结果上限约束（`L-004`），不属 `#401` 的交付，也不把机器对齐写成完整认知验证通过。
- **本轮参考来源、回退与证据（2026-12-19）**：参考仅为 Soxu 主线只读根的既有资产（`origin/main` = `f328e423cc19971501ec5a779d5af24a7bbb0e2d`，与快进后的目标台账树同基线），无外部项目或产品代码移植。AOCI：既有 Root 为 `cognition-volumes/v1`，meta/code 卷存在、索引 731 条；通过安装的 `aoci 0.1.1` stdio MCP 显式绑定参考根，`tools/list` 后按现行合同调用 `aoci_rules` 与 `aoci_overview` `check_only`；结果 `cognition_state=invalid`、`governance_aligned=false`、`refresh_deferred_until_stable`，语义变化 163（stale 161、actionable_missing 2、unbaselined 2），`scope_object_count=731`、`whole_index_tokens=152585`、预算健康。另以 `aoci_search` 定位 `scripts/check-all.ps1` 等既有条目（索引未反映 `#402`–`#405`，仅作定位）；普通完整 `aoci_overview` 在 60 秒探针窗口内未返回，未取得完整认知/Attestation，不把 `check_only` 或检索条目当作完整索引校验；未初始化、迁移、改配置或重建参考索引。CodeGraph：既有 `.codegraph` 索引早于当前引擎（v1.6.4/extraction 29 vs 运行 v1.6.7/extraction 30），显式 `projectPath` 指向参考根查询 `scripts/check-all.ps1`、`scripts/verify-commits-and-privacy.ps1`、`scripts/detect-check-scope.ps1` 与 `.github/workflows/ci.yml` 无命中，故回退读取同基底 `f328e42` 的版本化官方源码、`CODE_STANDARDS.md` 第四节与 `git show`/`rg` 证据；该回退不是索引验证通过，也未建图或同步索引。
- **G2 台账 AOCI 状态（目标工作树，2026-12-19 实测；未对齐）**：`aoci check --repo . --json` 退出 1：`structure_valid=true`、`governance_aligned=false`、findings 169（`code_missing=2` 为 `crates/soxu-desktop/src/ui/input_refresh.rs` 与 `scripts/test-git-emoji-scope.ps1`；`code_stale=164` 含 `docs/ops/PROGRESS.md`、`DECISIONS.md`、`LESSONS.md`；`code_unbaselined=2`；`observed_pending=1`），`code_source_count=733` / `code_entry_count=731`，E 规模 16 项错配；`aoci verify --repo . --json` 同为 `structure_valid=true`、`governance_aligned=false`、`read_only_candidate=true`。三份台账条目仍指向 `main=bae5514`/G1 收口/G2-A `#400` 进行中等旧状态，另有业务与治理 PR 未维护的历史欠账；本轮不沿用 `#401` 的对齐结论。本轮未改 `aoci*.txt` 或 `.aoci/**`：现行 `volumes-v1` 维护入口无法只限三份文档且会带入既有业务欠账，超出本任务「不补以前欠账」边界；不手改索引、不改 `.aoci/config.json`、不迁移布局、不重建全仓索引。待主导者裁决并另派授权后，再按正式流程增量维护三份台账与受影响 CI/治理/界面条目，并以新的 `check`/`verify` 实测结果为准。
- **M6-D 发版仍被 `#295` 阻塞**：本地 dry-run 已完成（§2.4）；远端 0 tag、0 Release，主仓 `SOXU_RELEASES_TOKEN` 未配置。需用户确认语义版本 `0.1.0` 并明确授权 `v0.1.0` tag / PAT。在此之前不建 tag、不写「已发布」，M6 不算完成。
- **`#155` / `#245` 两项挂起**：`#155` 事件留存的行数/年龄/字节三道闸与追平边界语义已到位，VACUUM 容量策略待裁决；`#245` ConPTY 可取消读保持 `unconfirmed`/`timed_out` 可见、不放宽 `PTY_PUMP_JOIN_GRACE`，安全可取消 reader 提案见 [`wezterm/wezterm#8418`](https://github.com/wezterm/wezterm/issues/8418)，仅在上游明确拒绝、维护者确认 overlapped 不可行或等待期结束决定并行推进时拆 helper Issue。
- **M3 写入口未接线**：`ExecuteRewind` / `ExecuteStructuredCommit` 为 `Unsupported`，等待写入口授权模型三项裁决（开关、hooks 适配、`prune` 立项）；`ClientHello` 无能力字段，M6 门控是守护进程级；调度节拍需宿主驱动。
- **`#240` 残留已清理**：`.cargo-target`（25,668 文件 / 14.51 GiB）、`spec-316-window-chrome`、`306-desktop-shell-interaction`、`feat-237-snapshot-script-job` 已删除；仅剩 `feat-240-driver-job` 与 `307-composer` 两个 0 文件空目录被进程句柄占用未删净（无内容、不影响构建，下次复用位置可覆盖）。

### 2.6 下一步队列（按可执行性排序）

1. **G2 → G3（`#305`，见 `DECISIONS.md` ADR-018）**：
   - **已闭环波次**：Wave A1–F3（`#353`–`#360`）、Wave F4-A 台账（`#381` `ae32862`）、全仓 AOCI 收口基线（`#382` `6cca06f`、`#383` `0179252`）、派发体制切换（`#386` `2b85959`、`#387` `bf0dfc5`、`#389` `c4f494d`）、**G1-A（`#384`/`#388`/`7e70992`）**、**G1-B（`#385`/`#390`/`28b7884`）**、**G1 合并实机复验与观察项修复（`#392`–`#399`：`#394`/`c490ff7`、`#395`/`7904094`、`#397`/`f084994`、`#399`/`bae5514`）**、**G2 与 G2-B 前端（`#402`–`#412`：G2-A `#402`/`#403`、字体首批与时间线卡片 `#404`/`#407`/`#408`、取证交接 `#409`、折叠面板修复 `#410`、剩余字体消费者 `#411`、5 项排版与阅读设置 `#412`）**、**G2-B 台账 `#413`（`f98b093`）与 Wave G3-A `#414`（`8cfc905`）**；
   - **当前边界**：`#402`–`#414` 已合入（各次 CI 与参考证据见 §2.5、治理见 ADR-019）。G2-B 剩余前端字体消费者与 5 项排版/阅读设置真接线已闭合；Wave G3-A 已打通进程内真实 Daemon 5 条业务写链路并修复生产配对折叠。`code_ligatures`/`timestamp_format` 仍为 `PERSISTENCE_ONLY`，G2-B 隔离实机字体矩阵受阻，`#403` 的非阻断 P2 覆盖缺口、真实外网 LLM 驱动长对话与跨平台真机人工点击、物理专项未验、M3 写入口授权与 P2-3 无障碍专项及 AOCI 跨 PR 历史欠账保留。`#305` / `#307` / `#308` / `#309` 保持 `OPEN`；
   - **可选下一步（待主导者/用户裁决顺序）**：
     ① **集中收口 AOCI 跨 PR 历史认知欠账（恢复 `governance_aligned = true`）**：按正式流程增量维护受影响台账与业务/治理条目（须另行授权，不手改索引、不重建全仓索引），并以新的 `aoci check` / `aoci verify` 实测结果为准；
     ② **P2-3 无障碍专项或 G2-B 隔离实机字体矩阵复验**：专项修复 `deferred` 浮层 UIA 菜单项暴露，或在独立探针取得前景并证实鼠标实际投递后复用已校验二进制继续 G2-B 实机字体矩阵（须另行授权）；
     ③ **剩余受控设置项 / M3 写入口授权模型裁决与落地**：对 `code_ligatures`/`timestamp_format` 等剩余受控设置项与 `ExecuteRewind`/`ExecuteStructuredCommit` 写入口授权模型（开关、hooks 适配、`prune` 立项）作裁决并落地。
   - **未完成边界**：物理 90Hz+/读屏/原生中文 IME、跨平台 GUI 真机、`code_ligatures` 底层字形能力、`timestamp_format` 时间线 UI 设计、真实外网 LLM 长会话与写入口授权仍待后续专项；Wave F3 既有观察项（命令面板英文别名、调度离线降级、二次 `Esc` 还焦、`preferences.json` 落盘）已随 G1 复验确认或保留在后续设置/无障碍治理。
2. **内存与容量治理（`#210`/`#155`）**：PWA 长时观测；DB 空闲页（debug 1.4 GB 文件中约 113 MB）与 `VACUUM` 策略单独立项（`#155` 待裁决），不混入「内存泄漏」结论；`DaemonProjection` 的完整 `StateSnapshot` 持有另列内存结构风险。
3. **M6-D 远端发版（`#295`）**：等用户确认 `0.1.0` 并授权 `v0.1.0` tag，以及主仓 `SOXU_RELEASES_TOKEN` 配置；在此之前不建 tag。
4. **M3 写入口**：hooks/签名适配与崩溃恢复执行；`Execute*` 仍需用户授权模型。
5. **`#245` ConPTY 上游**：保持 OPEN 等待上游，禁止调大 grace。
6. **M2 收尾**：`direct` MCP 挂载、非 Windows 真机补测、Antigravity 项目入口与七代理全验收。

> 缓存与空目录清理仍待用户同意（命令见 §6），不属本队列阻塞项；执行前必须确认无活动 `cargo`/`rustc` 与残留预览进程（`L-031`）。

---

## 3. 产品面与资源基线

### 3.1 已实现界面与能力（按真实接线状态分列）

- **GPUI 桌面端（当前形态：Wave B–F 已接线的四栏壳层 + 只读 Daemon 链路 + G3-A 进程内真实 Daemon 业务写链路测试闭环）**：四栏工作台、时间线（虚拟化卡片、五类 Oryn 工具卡、审批/提问卡、选区引用）、输入舱（三态悬浮、一体化代理·模型·思考选择器、权限胶囊、挂耳队列、遥测圆环）、右栏五页签（变更对比真 Split 双栏 Diff 与行级批注、产物、工作区文件、脚本、ConPTY 终端）、7 分区设置中心（主题/字体排版/代理与路由器/工作区与 Git/安全与审批/移动遥控与配对/快捷键与关于）、搜索与命令面板、配对/提交/回退/引导/调度/Inbox 模态均已接线，状态栏按连接状态分五态并显示计数，`zh-CN`/`zh-TW`/`en-US` 三语基底已入库。**已接入项**：G2-B 前端字体消费者与 5 项核心排版/阅读设置已接入真渲染（G2-A `#402` 与修复 `#403`、字体首批 `#404`、时间线卡片字体 `#407`/`#408`、剩余字体消费者 `#411`、5 项排版与阅读设置 `#412`）；G3-A（`#414`）已打通进程内真实 Daemon 5 条业务写链路并修复生产 `PairingDeviceUpdated` 漏折叠；命令面板中英文别名检索、调度中心离线降级、双段 `Esc` 还焦与隔离偏好重启恢复已在 2026-12-17 G1 合并实机复验通过（`docs/dev/desktop-preview-qa-g1-2026-12-17.md`）。**未闭合边界**：`code_ligatures`/`timestamp_format` 仍为 `PERSISTENCE_ONLY`；G3-A 为进程内隔离真实 `soxu-daemon` + 跨平台自动化闭环，不等同于真实外网 LLM 驱动长对话、跨平台真机人工点击、物理 90Hz+/读屏/原生中文 IME、M3 写入口（`ExecuteRewind`/`ExecuteStructuredCommit`）或 P2-3 无障碍专项（`deferred` 浮层菜单项未暴露于 UIA 树）。**不得把静态截图或只读连接表述为完整会话能力与交互完成；跨平台 GUI 真机与物理字形渲染未验。**
- **Daemon 与 PWA（真实能力所在侧）**：脚本、受控 PTY 终端、检索、调度、审批、追平分页、事件留存等真实能力由 daemon 提供，经 CLI 与移动 PWA 消费。PWA 具备真实 WS、6 位码配对、会话时间线、追平分页、审批与终端只读/受控操作，13 组窄宽视口渲染验收。
- **Daemon 后端与驱动层**：SQLite WAL、`afterSeq` 追平（含 `earliest_seq`/`truncated` 边界）、PTY 容量 8、脚本并发 8、事件留存三道闸、幂等关闭与墓碑；驱动覆盖 Codex、Pi、Claude、Qwen、Copilot、OpenCode、Antigravity 七类原生 CLI，Magpie 未安装时降级原生目录扫描，Windows 下统一接入独立 Job + daemon 兜底 Job。
- **静态桌面预览**：单文件 `desktop.html`（750,562 B），三视口 + 主题、设置、Diff、输入舱交互验收；始终为 Mock，不得表述为真实 Daemon。

### 3.2 资源基线（实测）

**固定负载七场景（debug，`#255`/`#259`）**

| 场景（每场景三次采样） | daemon 工作集 | 私有提交 | 句柄 / 线程 | 树工作集 / 成员 | 主库 |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `idle` 空载 | 14,548,992 B | 3,543,040 B | 158 / 21 | 25,403,392 B / 2 | 94,208 B |
| `pty-1` | 17,059,840 B | 3,870,720 B | 174 / 22 | 39,706,624 B / 4 | 94,208 B |
| `pty-8` | 18,079,744 B | 5,328,896 B | 237 / 29 | 123,351,040 B / 18 | 94,208 B |
| `script-1` | 17,321,984 B | 4,182,016 B | 168 / 23 | 33,759,232 B / 3 | 94,208 B |
| `script-2`（mean） | 17,717,930.667 B | 4,587,520 B | 178.3 / 26.3 | 39,789,909.333 B / 4 | 94,208 B |
| `events-1k`（1,039 行） | 20,574,208 B | 6,819,840 B | 163 / 21 | 31,436,800 B / 2 | 5,849,088 B |
| `events-10k`（10,051 行） | 20,738,048 B | 7,196,672 B | 165 / 18 | 31,571,968 B / 2 | 62,414,848 B |

> 口径：`target/debug/soxu-daemon.exe`，`-IncludeDescendants -MaxTreeMembers 256 -Json`，间隔 1,000 ms，负载经真实 RPC 驱动。**debug 数值不得外推 release**。详见 [`runtime-baseline-2026-11-30.md`](../dev/runtime-baseline-2026-11-30.md)。

**扩展负载三场景（debug `#278` / release `#285`，同参数）**

| 场景 | debug → release 末值工作集 | 峰值 | 回收与判定 |
| :--- | :--- | :--- | :--- |
| `pty-throughput`（8 PTY × 16 KiB，300 s + soak 300 s） | 31.19 → **24.51 MB（−21.4%）**；私有 18.34 → 14.93 MB | 树 873–881 MB（恒 18 成员） | debug soak +2.3 KB/s（较峰值减速 1.7×）；release 句柄 277→266、线程 29→27、`write_pty` 失败 0 |
| `script-8`（8 并发 × 3 轮，单次 > 256 KiB 预算） | 19.31 → **15.03 MB（−22.2%）**；私有 5.85 → 4.81 MB | 树 69.6 MB | 线程/句柄/树成员全部回落至 18 / 169–173 / 2 |
| `retention`（8 MiB 预算 + 15 s 维护 + 真实 PTY 输出） | 19.94 → **16.50 MB（−17.2%）**；私有 6.49 → 6.09 MB | payload 18,825,515 B（2.24× 预算） | 末次 payload 8,388,545 B = 预算 **−0.001%**；`freelist` 2,992 页待 VACUUM |

- release 二进制：`target/release/soxu-daemon.exe`（`#285` 时 12,957,696 B / `094EB9BB…`）。1 GiB 预算在 8 PTY 满载下把 payload 精确压在 1 GiB 上界（debug 偏差 +0.01%），文件比 payload 多约 113 MB 已删行空闲页 → 磁盘侧属**容量治理，不是内存泄漏**。详见 [`memory-soak-2026-11-30.md`](../dev/memory-soak-2026-11-30.md)、[`release-soak-2026-11-30.md`](../dev/release-soak-2026-11-30.md)。

**进程级与桌面端实测**

- 预览链路：静态预览服务（4176，Node）70.6 MiB / 66.0 MiB 私有；真实预览代理（4177，Node）72.7 / 68.6 MiB；守护进程（7698，debug）13.9 / 3.5 MiB；验收用 Edge headless 209.4–211.4 MiB。
- 8 PTY 满载 10 分钟：debug daemon 29.6→31.2 MB（树 830–881 MB）；release 22.9→24.5 MB（树 824–872 MB）。
- GPUI 程序版：空态静置 60 秒（debug，6 次采样）70.3 MiB / 37.9 MiB 私有 / 500 句柄 / 33 线程；release 空态 10 分钟（`#286`，61 次采样）工作集 40.82→41.21 MiB（均值 41.02）、私有 29.83→29.68、句柄 375→364、线程 28→24、树 51.92→52.58 MiB / 2 成员；release 非空静态夹具 5 分钟（`#291`，31 次采样）工作集 39.5–39.8 MiB；6 分钟 r2 采样（37 次）工作集 53.26→53.51 MB、私有 45.06→36.95 MB、句柄 512→495、线程 38→35、TCP 0。两组夹具短窗均未单调增长（见 §2.2）。
- `#299` 真实 Daemon 只读连接 10 分钟采样（60 点）：工作集 47.6→51.9 MB（峰 52.0），私有 28.7 MB 恒定，句柄 375→370，线程 25→24，TCP 恒 2；短窗未见线性增长，**不宣称无泄漏**。
- **Anode seat 真实 Daemon 只读连接 10 分钟采样（60 点 / 590 s，r3 release）**：工作集 74,043,392 → 47,697,920 B（峰 74,043,392 / 均值 56,183,467）、私有 38,825,984 → 38,584,320 B（−241,664 B）、句柄 600 → 575、线程 43 → 36、TCP 恒 2 条（其中到 7698 一条 Established）；关闭 65 ms / 退出码 0 / 残留 0。该点同时用仓库 `collect-runtime-metrics.ps1` 交叉校验，60/60 点 `running`、`missing=0`、`warnings=[]`。
- 独立 DPI-aware 预览复核（2026-11-30，150% DPI，5 次启动）：126.2 s / 25 点采样工作集 37.92→37.91 MB（峰 38.00），私有 35.68→28.37 MB，句柄 362→356，线程 26→24，TCP 全 0；同样只是短窗。
- **r3 程序预览两组 5 分钟采样（release，`b1ca332`，32 点/组）**：静态夹具 318 s，工作集 38.40→38.70 MB（峰 38.70）、私有 36.20→28.58 MB（−7.62）、句柄 367→357（峰 370）、线程 26→25（峰 28）、TCP 恒 0、退出码 0、关闭 26 ms；空态 317.7 s，工作集 41.86→39.69 MB（峰 41.86）、私有 38.37→28.82 MB（−9.55）、句柄 381→370（峰 384）、线程 28→26（峰 30）、TCP 恒 2、退出码 0、关闭 26 ms。两组均为**短窗**，私有内存回落、句柄/线程从峰值回落，**不构成无泄漏结论**。
- 容量与宿主：事件库字节上限 1 GiB（`SOXU_EVENT_MAX_BYTES`，`0` 关闭，`#213`）实测命中；本机 Paseo 调度面（非产品进程）daemon RSS 约 345 MB、17 个 idle agent 约 2.5 GB；两路 Rust 并行编译实测可用内存下限约 6.4 GB（`CARGO_BUILD_JOBS=4`）。

### 3.3 使用场景内存估算（均为**预估**，不作验收证据）

| 场景 | 预估常驻增量 | 依据 / 边界 |
| :--- | ---: | :--- |
| 仅 Daemon 空载 | ≈ 14–25 MiB | 上界取自 `idle` 实测 |
| Daemon + 1 PTY | ≈ 40 MiB 树合计 | `pty-1` 实测外推 |
| Daemon + 8 PTY | ≈ 123 MiB 树合计 | `pty-8` 实测外推；满载吞吐见 `pty-throughput` |
| Daemon + 2 并发脚本 | ≈ 40 MiB 树合计 | `script-2` 实测外推 |
| Daemon + 8 并发脚本 | ≈ 45 MiB 树合计 | `script-8` 仅取证进程/线程回落 |
| Daemon + 1 万事件 | ≈ 32 MiB 树合计 / 62 MiB 主库 | `events-10k` 实测外推 |
| 真实预览（Node + Daemon + 1 标签） | ≈ 295–310 MiB | §3.2 进程级实测相加 |
| PWA 单标签页（已配对） | ≈ 60–150 MiB | 浏览器口径 |
| GPUI 桌面端常驻 | 40–150 MiB | release 空态 10 分钟、5/6 分钟夹具、r3 两组 5 分钟实测 38.4–53.5 MiB；Anode 只读连接 10 分钟实测 45.5–74.0 MiB；加载真实长会话后的上界仍为**预估** |

> 预估值不作为验收证据；精确数字用 `scripts/collect-runtime-metrics.ps1`、`scripts/fixed-load-baseline.ps1` 与 `scripts/extended-load-soak.ps1` 复测。

### 3.4 回收与泄漏风险

- **已自动回收**：PTY 空闲会话 60 秒回收、终态墓碑 64 条/300 秒、脚本终态保留 64 条、事件留存每 5 分钟一轮、广播慢消费者背压后从持久日志补读、桌面/PWA 各 500 轮且 8 MB 上限。**已修复**：PTY 维护任务可停止（`#212`）、脚本 drain 句柄纳管（`#219`）、PTY 泵线程非阻塞交接 + 2 秒有界 join（`#225`）、Unix 成员枚举补齐（`#265`）、追平事件 `earliest_seq`/`truncated` 缺口（`#277`）。
- **上游关闭期日志边界（不是泄漏）**：r3 程序预览关闭时控制台会打印 `gpui-pre-windows 0.3.14` 的「无效的窗口句柄」日志（`0x80070578` / `0x80040102`）。源码位置：`gpui-pre-windows-0.3.14/src/window.rs` 的 `impl Drop for WindowsWindow` 先 `ShowWindowAsync(hwnd, SW_HIDE)`，再在异步任务里 `RevokeDragDrop` + `DestroyWindow`；而 `WM_CLOSE` 的默认处理已把窗口销毁，这两个调用遂落在已销毁句柄上。**判据**：只有退出码 0、无残留进程、句柄/线程从峰值回落三者同时成立，才可写成「关闭期噪声」，**不得据此宣称无泄漏**，也**不得靠升级依赖掩盖**。crates.io 最新为 `0.3.15`，升级另立任务评估，不在本 PR 内。
- **剩余风险**：Windows `taskkill /T` 成功不等于成员级退出；Unix 非组长只能证明直接子进程，孙进程自行 `setsid`/breakaway 可逃逸；**真实非空 GPUI 长会话、长会话裁剪与 PWA 长时观测仍缺**——`#299` 只读连接 10 分钟、Anode 590 s 采样与独立 DPI 复核 126.2 s 都是短/中窗，不能外推为全场景零泄漏。
- **窗口边界候选风险（不是泄漏结论）**：默认窗口固定 1120×720 逻辑尺寸且未按显示器可见区钳制，`1280×720 @150%` 下会纵向溢出；参考 padu 的 `compute_default_window_bounds` 加 90%/88% 上限与 MIN 下限。该项应作为独立 UI 修复任务立项，不与资源回收混同。
- **内存结构风险（不是泄漏结论）**：`DaemonProjection` 仍长期持有完整 `StateSnapshot`，`MAX_TRACKED_IDS` 只限制 ID 集合、不限制快照体量；长会话下内存随快照规模增长是已知结构风险，当前没有实测上界。
- **容量风险（不是泄漏结论）**：事件库删除行后空闲页不自动归还，debug 实测 1.4 GB 文件中约 113 MB 为空闲页（`freelist` 待 `VACUUM`）；属磁盘容量治理项，不与内存增长混为一谈。
- **GPUI 版本约束（不是缺陷）**：`gpui-pre 0.3.14` 与 `gpui-component 0.11.0` 均为 crates.io 最新，且后者对前者是**精确 pin**（`=0.3.14`）；升级需上游同时发版，不能单升。`gpui-pre-windows` 关闭期「无效窗口句柄」日志属上游噪声。
- **终端 VT 覆盖边界（不是缺陷）**：`#308` 只实现最小 VT 子集（`\r`/`\b`/`ESC[K`/`G`/`H`/`A-D`），`ESC[J`/滚动区/制表位/全屏 TUI 不支持，已在 `docs/dev` 声明。
- **既有 flaky（不是本波引入）**：`crates/soxu-desktop/tests/daemon_connect.rs::pending_overflow_forces_resync_snapshot` 依赖 `sleep(700ms)` 假设，慢 runner 上会命中 `TEST_BUDGET(20s)` 超时（CI windows 实测 21.01s）。判据：`git diff` 该文件零改动 + 本机重复 10 次全过 → 归因为测试稳健性，不改业务代码。
- **结论**：8 PTY 10 分钟与 8 脚本并发均未发现 daemon 本体无界增长（工作集缓慢上移 + 增速衰减 + 句柄/线程/成员持平）；主要增长来自 PowerShell 子进程（每约 86.8 MB）与 conhost（每约 12 MB）；磁盘侧 payload 由 1 GiB 预算钉住，DB 文件因空闲页可达 1.4 GB；GPUI r3 两组 5 分钟采样同样只见短窗波动（私有内存回落、句柄/线程从峰值回落），不宣称无泄漏。

---

## 4. 并发与构建策略

- **主导者与派发**：主会话主导者只负责接收用户命令、监督、角色分工与子代理派发/裁决，不直接编写业务代码或运行构建。所有子代理统一经 `scripts/paseo-run-claude.ps1` / `scripts/paseo-launch-wave.ps1` 以 `claude` agent + `auto/deepseek-v4.1-flash-1214[1m]`（`DeepSeek V4.1 Flash · routing group`）+ `thinking=high` 派发，禁止新派发或续派 `codex`/`pi`/`antigravity`；同波最多两路 Rust 编译（第三路待其一合入后放行），`CARGO_BUILD_JOBS=4`，并行前确认可用内存 ≥ 6.4 GB。
- **构建缓存**：`CARGO_TARGET_DIR` 固定指向 **F 盘各自工作树内 `target/`**（已登记 `.gitignore`），**禁止写入 D 盘（`D:/soxu-build` 已停用并清零）**；并随时用 `scripts/clean-targets.ps1` 清理闲置/已完成工作树的构建缓存（`L-001`）。
- **工作树纪律**：独立 Worktree + 分支 + Owned Paths；`workspace create` 必须显式传 `--path` 并以 `git worktree list` 核对唯一性；共享接线点只允许单行挂载；合入后 `workspace archive`、删本地分支、关闭 Issue（`L-025`）。
- **前端产物**：`build` 与 `build:preview` 是两条产物线（`dist/` 与 `dist-preview/`），改完前端必须重建被伺服的那一条；`build:preview` 会重写受版本控制的 `design-system/soxu/preview.html`，跑完必须 `git restore`（`L-024`/`L-029`）。
- **GUI 进程取证**：Windows 下采样/截图会锁住 `target\release\*.exe`，先复制到 `%TEMP%` 再从副本启动，禁止为解锁杀对端进程或另起 target 重编（`L-031`）。预览与 GUI 调试统一使用 Anode 后台 seat；不得抢占用户前台、移动现有窗口或回退到主桌面输入，调试后关闭自有窗口并释放 lease。

---

## 5. 参考项目与索引

| 参考 | 版本 / 形态 | AOCI | CodeGraph | 说明 |
| :--- | :--- | :--- | :--- | :--- |
| `paseo` | Git `7bcd598` | 有 | 有（较大，存在漂移提示） | 工作区/Worktree/远控边界、tree-kill |
| `padu` | Git `fbe97a3` | 有（多卷） | 有 | GPUI 结构、内容宽度契约、Windows Job Object、Unix 进程组 |
| `t3code` | 源码快照（无 `.git`） | **无** | 有（约 2.2 GB） | 控制平面/contracts/client-runtime；进程组、Linux cgroup、taskkill 语义；**不做全量索引** |
| `codeg` | Git `028d30e` | 有 | 有 | 会话标签页/文件夹命令 |

> `.refs/` 不随仓库版本化；复用既有索引，禁止复制/重建/同步到目标工作树。参考索引不可用时回退源码 `rg`，不得把回退称作索引校验成功。

---

## 6. 缓存与空目录清理（2026-12-01 已执行）

> 用户已明确授权「缓存与工作树随回收一起清理，不用告知」。执行前均先确认无活动 `cargo`/`rustc` 与残留 `soxu-*` 进程。

**常规工具（2026-12-03 起）**：用 `scripts/clean-targets.ps1` 盘点/回收，不再手写删除命令。

```powershell
pwsh -NoProfile -File scripts/clean-targets.ps1                       # 盘点：路径 / 大小 / 最近写入距今
pwsh -NoProfile -File scripts/clean-targets.ps1 -Remove <path>        # 删单个（三道检查）
pwsh -NoProfile -File scripts/clean-targets.ps1 -RemoveStale -StaleMinutes 60
```

三道检查缺一不可：无任何 `cargo`/`rustc` 进程、路径在允许根内（`D:/soxu-build/**`、`<worktree>/target`、主检出 `target`）、目标 30 秒内无写入。**不做归属推断**（哪个 target 属哪个代理容易误判），只接受显式路径或“长时间未写入”两个判据。

**纪律**：构建缓存统一放在 **F 盘各自工作树内 `target/`**（不再使用 D 盘 `D:/soxu-build`）；波次进行期间由监督清理官在无 `cargo`/`rustc` 进程时通过 `scripts/clean-targets.ps1 -RemoveStale` 随时清理闲置缓存，PR 合入 / 工作树归档后当批删除该树 `target/`。2026-12-07 Wave E1/E2 归档收口后，F 盘可用 **73.5 GiB**（主控 `target/preview-evidence/` 按保护规则保留）。

**已完成**

| 对象 | 处置 | 回收量 |
| :--- | :--- | :--- |
| `F:\AI\paseo\worktrees\19r49pwc\.cargo-target` | 删除 | 25,668 文件 / 14.51 GiB |
| `spec-316-window-chrome`、`306-desktop-shell-interaction`、`feat-237-snapshot-script-job` | 删除（0 文件空壳） | — |
| `307-composer`、`review-318-composer`、`feat-316-window-chrome`、`review-316-window-chrome` 工作树 | `workspace archive` + `git worktree remove` + 删本地分支 | 合计 ≈ 15 GiB target 缓存 |
| `#307` 遗留隔离 daemon（`17698`/`17699`）与帧透传代理 | 停止进程（**未触碰用户 daemon `7698`**） | — |

结果：`git worktree list` 仅主检出；F 盘可用 40.8 → 62.1 GiB。

**仍占用**：`feat-240-driver-job`、`307-composer` 两个 0 文件空目录被进程句柄占用，`Remove-Item` 报 `Access denied`；无内容、不影响构建，下次同路径复用即可覆盖。

**回收纪律（下波沿用）**

1. PR 合入后立即：`paseo archive <agentId>` → `paseo workspace archive <workspaceId>` → `git worktree remove <path>` → `git branch -D <branch>`；
2. 归档前必须确认代理 idle、工作树 `git status` 干净、分支内容已被 squash 合入吸收；
3. 工作树的 `target/` 与共享 `.cargo-target` 随目录一并删除，不再单列「待用户同意」；
4. 停止隔离 daemon/代理进程前先核对端口与可执行文件路径，确认不是用户 `127.0.0.1:7698`。

---

## 7. 历史归档

- [`PROGRESS-ARCHIVE.md`](PROGRESS-ARCHIVE.md)：2026-11-28 前的波次记录、验收证据与旧行动队列。
- [`LESSONS.md`](LESSONS.md)：活跃规则速查表（25 条上限）与已自动化防呆归档区；[`DECISIONS.md`](DECISIONS.md)：ADR-001…ADR-019。
