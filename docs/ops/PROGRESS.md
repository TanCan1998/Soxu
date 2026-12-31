# Soxu 进度与接续

## 当前阶段

2026-12-31 盘点。主线已完成 **Phase 0 → Phase 3-A** 全链路工程落地与独立审查合入（本地 `main` 已覆盖本地 Agent 检测与桌面自启、Magpie 动态模型同步、驱动分级权限与 Worktree `direct` MCP、桌面偏好与引导真实配对、协议 v1 增量契约、M3 受控 Git 写引擎、原生历史 Resume/Fork 与单代理容错、`#` 符号索引、快捷键持久化、终端扩展色/DECSTBM/备用屏、SQLite 阈值 VACUUM 治理及存量 `preview.rs` 拆分；全仓严格模式视觉卫生 `verify-gui-hygiene.ps1 -Strict` 345 文件 0 违例）。当前剩物理真机/跨平台验收与发版授权。历史 Wave U1–U5 证据见[波次证据](PROGRESS-ARCHIVE.md#2026-12-29)，阶段快照见[阶段快照](PROGRESS-ARCHIVE.md#2026-12-22)。

## 1. 里程碑总览

| 里程碑 | 状态 | 关键交付 / 未闭合点 |
| :--- | :--- | :--- |
| **M0** 工程治理骨架 | ✅ | Rust 2024 + PWA 双端骨架；`.githooks`/`gitleaks`；三平台 Actions；工作树完工/过期清理纪律 |
| **M0.5** 设计系统 | ✅ | 纯黑 7 级海拔令牌；`MASTER.md` + 分页面规范；双端原型（`#4`）；全仓严格视觉卫生 0 违例 |
| **M1** 协议与 Daemon 主干 | ✅ | RPC/WS `seq` 契约（含 12 项加法能力位、`NativeHistoryEntryId`、符号与快捷键契约）；SQLite WAL + `afterSeq`；6 位码配对 |
| **M2** Magpie 与 7 驱动 | 🟡 待跨平台补验 | 双态发现、Windows `.shim`/`.cmd` 静解析、Magpie `/v1/models` 动态同步、驱动分级权限与遥测、`direct` MCP 复核门禁、原生历史 Resume/Fork 与单代理容错已落地；剩 Antigravity 项目入口、非 Windows 真机与七代理付费推理全验收 |
| **M3** Worktree 与提交引擎 | 🟡 待跨平台补验 | 只读 Diff/Checkpoint、`ExecuteStructuredCommit`/`ExecuteRewind`/`GetGitOperationStatus`（写前原子 Intent、SafetyId、完整观察值防漂移、hooks fail-closed）与桌面能力解锁已落地；剩 `prune`/`repair` 写入口与 Linux/macOS CI 补证 |
| **M4** 移动 PWA 与桌面底座 | ✅ | PWA 真实 WS、`rust-embed`、配对、快捷键偏好规范化；GPUI 四栏壳层、桌面自动拉起守护进程与环境诊断闭环 |
| **M5** GPUI 核心视图 | 🟡 待物理真机验收 | 桌面设置偏好真实生效、Onboarding Step 3 真实配对与可达性校验、Diff Checkpoint 切换、`#` 符号弹窗、快捷键持久化分发、终端 256 色/真彩色/DECSTBM/备用屏及 `preview.rs` 拆分均已落地；仍待物理真机补验 |
| **M6** 脚本/PTY/检索/调度 | 🟡 待发版授权 | Daemon 侧契约与实现齐备（含共享 Cargo Target 与命令超时偏好生效），[本地发版演练](PROGRESS-ARCHIVE.md#24-m6-d-发版-dry-run)已完成。不得标记为已发布。 |
| **M7** 资源生命周期与留存 | ✅ | 追平分页、PTY/脚本生命周期、事件留存双序号、1 GiB 字节预算（`#213`）；空闲页阈值 + 冷却自动 SQLite `VACUUM` 治理已落地 |
| **M8** 内存与进程硬收敛 | 🟡 收尾 | 进程树与 PTY 回收、端侧 `SessionRuntime` 长会话内存收敛（`#426`）与 SQLite 自动 VACUUM 已就绪；剩非空长会话与 PWA 长时实机观测 |

## 进行中与未闭合

- 自动化门禁与 Windows 隔离实机已覆盖：本地 `main` 全仓 `check-all.ps1 -Full` 79 套件 1965 passed / 0 failed、移动端偏好单测 9/9、`verify-gui-hygiene.ps1 -Strict` 345 文件 0 违例，以及 12 项能力真实 `soxu-daemon` 端到端探活（Magpie 动态 28 模型、原生历史单代理容错与 `nh_` 句柄、`#` 符号索引）。
- #305、#307、#308、#309 仍待人工/跨平台真机补验：Windows 11 原生中文 IME 候选窗、读屏与原生 UIA、物理 90Hz+ 高刷与物理字形连字、物理手机局域网扫码认领、macOS/Linux `Blurred` 叠层及 Linux 专属 Worktree/目录替换 CI 补证，不虚标为已验收。
- #295 仍需用户确认版本、授权标签和配置发版凭据。保持暂停，禁止自行创建或推送标签。
- #210 / #155 仍需非空长会话实机内存采样与 PWA 长时观测；#245 等待上游取消接口，禁止调大 grace。

## 下一步队列

1. 按授权补验 Windows 11 原生中文 IME、UIA/读屏、物理 90Hz+ 与代码连字、物理手机局域网扫码及 Linux/macOS 跨平台 CI。
2. 跟踪 #295 发版授权、#245 上游取消接口与 M3 `prune`/`repair` 写入口规划。
3. 补齐非空长会话与 PWA 长时内存实机观测记录。
