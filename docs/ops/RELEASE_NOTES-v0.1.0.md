# Soxu v0.1.0 发版说明（候选稿 · 未发布）

> **状态：候选、未发布。** 本文是 GitHub Release 正文的候选稿，供授权后直接取用。
> 当前仓库**没有任何 tag、没有任何 GitHub Release**，`v0.1.0` 也**尚未创建**。
> 文中出现的字节数与 SHA-256 全部来自**本地 Windows release dry-run**，不是远端发布事实，
> 也不等于最终发布资产（最终资产是联动仓构建的四平台归档，见 §5）。

---

## 0. 结论表

| 项目 | 当前值 | 依据摘要 |
| :--- | :--- | :--- |
| 发布状态 | **未发布**：0 个 tag、0 个 Release | `git tag` = 0 条；`git ls-remote --tags origin` 空；`gh release list -R TanCan1998/soxu` 空 |
| 建议版本号 | `0.1.0`（tag `v0.1.0`） | 与 `Cargo.toml` `[workspace.package] version`、`apps/mobile-web/package.json`、运行时 `soxu 0.1.0` 一致（§1） |
| 建议首发性质 | 首个公开正式版（非预发布、非草稿） | Issue #295 目标为首次正式发版 |
| 必要授权 ① | 确认语义版本并**明确授权创建/推送 `v0.1.0` tag** | 无 tag 则两条触发路径都不成立（§9.1） |
| 必要授权 ② | 在主仓配置 `SOXU_RELEASES_TOKEN` | 主仓 `gh secret list` 为空；缺失时 dispatch 步骤硬失败（§9.2） |
| 当前阻塞 | 上述两项授权均未完成，故本 PR 只交付文档 | Issue #295 记录 |
| 候选资产来源 | 本地 Windows release dry-run 两个 exe（**非发布资产**） | 主检出 `target/release/`，构建时间 2026-11-30 13:04 (+08:00)，本 PR 复核一致（§5.2） |
| 候选预览证据 | 程序版预览包 r3（见 §5.3） | 仅供界面/资源结论，**不是发布资产** |
| 本轮交付口径 | 程序版 / CLI / daemon；PWA 只列既有能力，不作发版卖点 | Issue #295 交付口径 |

> 本文件不包含任何凭据值、不生成下载直链、不声称任何 CI run、四平台资产或包管理器清单已完成。

---

## 1. 版本号依据

| 事实 | 值 | 来源 |
| :--- | :--- | :--- |
| 工作区版本 | `0.1.0` | `Cargo.toml` → `[workspace.package] version = "0.1.0"` |
| 移动端包版本 | `0.1.0` | `apps/mobile-web/package.json` |
| 运行时自报版本 | `soxu 0.1.0` | 本地 dry-run `soxu.exe --version` 实测 |
| 协议版本 | `1` | `docs/dev/real-preview.md` 记录 `ServerHello` 的 `protocol_version=1` |
| 仓库既有 tag | 0 条 | `git tag` / `git ls-remote --tags origin` |
| 许可标识 | `LicenseRef-Proprietary` | `Cargo.toml` `[workspace.package] license` |

**为什么是 `0.1.0` 而不是 `1.0.0`：**

1. 代码内所有版本常量已经是 `0.1.0`，首发直接对齐无需改版本号，也避免"tag 与源码版本不一致"。
2. 产品仍有明确未闭合边界（M2/M3/M8 剩余项、GPUI 端仅有只读 Daemon 连接，见 §7），
   按 SemVer 惯例在未达成稳定契约前保持 `0.x`。
3. 首次发版不存在"相对上一版本"的兼容承诺，`0.1.0` 同时表达"可用但不保证 API/协议冻结"。

---

## 2. 变更范围（0.1.0）

首发版本没有上一个 tag，范围即 `main` 至基线提交的全部内容（本次基线 `2b795d0`，= `origin/main`）。
按里程碑归类（状态取自 `docs/ops/PROGRESS.md` §1，本文件不重复其明细）：

| 里程碑 | 状态 | 进入 0.1.0 的内容（概述） |
| :--- | :--- | :--- |
| M0 工程治理骨架 | ✅ | Rust 2024 工作区 + 移动端 PWA 骨架；Git Hooks/隐私扫描；三平台 CI |
| M0.5 设计系统 | ✅ | 双端统一设计令牌与分页面规范 |
| M1 协议与 Daemon 主干 | ✅ | 带序号的 RPC/WS 契约、SQLite WAL、`afterSeq` 追平、配对、CLI 闭环 |
| M2 Magpie 与 7 驱动 | 🟡 主体完成 | 双态发现与原生降级；7 类原生 CLI 驱动；Pi Queue/Steer/Stop |
| M3 Worktree 与提交引擎 | 🟡 主体完成 | 只读身份/清单/Diff、Worktree 注册与检出、Checkpoint、Rewind 预览、CompareCheckpoints |
| M4 移动 PWA 与桌面底座 | ✅ | 真实 WS、内嵌静态伺服、配对、多视口验收；GPUI 四栏壳层 |
| M5 GPUI 核心视图 | ✅ | 时间线/输入舱/右栏/设置与模态（视图为内存投影）；`#299` 已合入只读 Daemon 连接 |
| M6 脚本/PTY/检索/调度 | 🟡 收尾 | Daemon 侧脚本、受控 PTY、检索、调度契约齐备；**远端发版即本文件主题** |
| M7 资源生命周期与留存 | ✅ | 采集与门控、追平分页、PTY/脚本生命周期、事件留存双序号、字节预算 |
| M8 内存与进程硬收敛 | 🟡 收尾 | 运行时指标、PTY 泵有界回收、进程树证明层、Windows Job 全覆盖、固定/扩展负载基线 |

---

## 3. 用户可见变化（Release 正文候选）

以下条目可直接作为 GitHub Release 正文的 `Added` 部分骨架；请在授权发版时按 §12 与实际 run 结果校准后使用。

### 3.1 桌面程序版（Windows x64）

- 全新 Rust + GPUI 原生桌面工作台，四栏布局（导航 / 时间线 / 输入舱 / 右栏），单进程启动即可开窗。
- 设备像素比自适应与逻辑视口高度预算：Titlebar 与 Statusbar 不挤压主体区域，窄视口自动切换 Drawer 导航。
- 静态夹具预览入口 `--preview-fixture <path>`：以版本化只读 JSON 装载非空会话，用于界面回归取证。
- 只读 Daemon 连接（`#299`，随 `d18dfa3` 合入）：endpoint 探测与断线重连退避、首屏快照、事件游标、有界 UI 通道，Statusbar 可按连接状态显示五态与计数。
  **边界**：这是**只读**链路——SubmitTurn、审批决策、PTY、脚本、调度与配对持久化均未实现，桌面端当前只能观察连接与已持久事件，不能驱动会话。

### 3.2 CLI（`soxu`）

- `soxu version` / `soxu doctor` / `soxu status`：版本、Magpie 接管状态与本机原生环境诊断、守护进程健康态快照。
- `soxu chat`：无项目快速对话管理；`soxu pair`：移动遥控设备配对码与设备管理；`soxu events`：增量事件流查询。
- 监听地址可用 `--addr` 或 `SOXU_LISTEN` 覆盖，默认 `127.0.0.1:7698`。

### 3.3 守护进程（`soxu-daemon`）

- SQLite WAL 持久化 + 带序号事件流，支持 `afterSeq` 追平与裁剪边界（`earliest_seq` / `truncated`）显式返回。
- 受控 PTY 终端（容量 8）、工作区脚本并发（8）与调度、审批流。
- 七类原生 CLI 驱动接入；未安装 Magpie 时自动降级为原生目录扫描，独立可用。
- Windows 下统一接入独立 Job Object 加守护进程兜底 Job，收口后代进程；
- 事件留存行数/年龄/字节三道闸与 1 GiB 字节预算上限。
- 内嵌响应式 Web/PWA 静态资源伺服（**边界**：本轮不作发版卖点，也不声称已完成长时观测）。

### 3.4 安装与生态

- 公开联动仓 `TanCan1998/soxu-releases` 承载四平台归档、`SHA256SUMS`、SLSA 构建溯源与包管理器清单（Scoop / Homebrew / Winget）。
- 包管理器清单**尚未产出过任何版本**（`bucket/`、`Formula/`、`winget/` 目前只有 `.gitkeep`），首次发布才会生成。

---

## 4. 兼容性

| 维度 | 现状 | 依据 |
| :--- | :--- | :--- |
| 语义版本兼容承诺 | 无。`0.x` 不承诺 API/协议冻结 | §1 |
| daemon ↔ 客户端协议 | `protocol_version = 1` | `docs/dev/real-preview.md` |
| 客户端与 daemon 版本一致性要求 | **未验证**。是否存在"必须同版本"的硬约束尚无发布实例证明 | 无真实发布 run；发布前需验证 |
| 数据目录 | 由 `SOXU_DATA_DIR` 指定，默认走本机应用数据目录 | `soxu --help` / 本地 dry-run |
| 监听端口 | 默认 `127.0.0.1:7698`，可覆盖 | `soxu --help` |
| 配置/数据前向迁移 | 本轮发布不改变 schema；`CHANGELOG` 式的迁移策略尚未建立 | 无迁移代码变更；策略待定 |
| 许可 | `LicenseRef-Proprietary` | `Cargo.toml` |

> **公开分发边界（发布前需确认）**：主仓许可为私有许可引用，而联动仓是公开仓库。
> 首次公开发布前需确认公开分发口径与许可声明是否一致；本文件不代为裁决。

---

## 5. 资产与校验口径

### 5.1 发布资产的权威口径（由联动仓产出）

| 资产名 | 平台 | 状态 |
| :--- | :--- | :--- |
| `soxu-linux-amd64.tar.gz` | Linux x86_64 | 尚未构建（无真实 run） |
| `soxu-windows-amd64.zip` | Windows x86_64 | 尚未构建（无真实 run） |
| `soxu-darwin-arm64.tar.gz` | macOS Apple Silicon | 尚未构建（无真实 run） |
| `soxu-darwin-amd64.tar.gz` | macOS Intel | 尚未构建（无真实 run） |
| `SHA256SUMS` | 上述四项的散列清单 | 尚未生成 |

- 主仓 `mirror-release` 只接受**上述四项 + `SHA256SUMS` 的精确集合**（缺项、额外文件、重复成员、嵌套路径、散列不符一律拒绝镜像）。
- 归档内容为 `soxu`（Windows 为 `soxu.exe`）与 `soxu-daemon`（`soxu-daemon.exe`）两个可执行文件。
- 溯源：联动仓 `publish` 作业对 `dist/*` 生成 SLSA 构建溯源，校验命令见 §6.3。

### 5.2 本地 dry-run 候选（**不是发布资产**）

| 产物 | 字节 | SHA-256 | 说明 |
| :--- | ---: | :--- | :--- |
| `soxu.exe` | 4,753,408 | `CC00D02EA930DD2A9BE9CE8FE585D718764D6ED837D89B4C01BB7F2B23B65BCB` | Windows x64 release 构建，构建时间 2026-11-30 13:04 (+08:00) |
| `soxu-daemon.exe` | 13,716,992 | `6FAF1AB87BBF6D42B051D32BA0C1D334654915D1A5ED3A7C7BB2A898BCB63650` | 同上 |

隔离烟测记录（Issue #295）：独立数据目录 + `127.0.0.1:17698`，`soxu status` / `soxu version` 成功，
0 项目 / 0 工作区 / 0 会话，DB 4,096 B + WAL + SHM；未触碰常驻 daemon。
**这些字节与散列只证明"本机能构建出可跑的 Windows 二进制"，不构成四平台发布证据。**

### 5.3 本轮候选预览证据（**不是发布资产**）

**当前：r3**（源码提交 `b1ca332`，= 交付时 `main`；`b1ca332..2b795d0` 对 `crates/**` 零差异）

| 产物 | 字节 | SHA-256 | 说明 |
| :--- | ---: | :--- | :--- |
| `soxu-gpui-preview-20261130-r3.zip` | 6,315,700 | `140520F5E367418522EBDCBD6ED7F913A4791C95B7EDFCE51D07DB0F0D581251` | 24 个条目；包内 23 个普通文件逐项通过字节与 SHA 校验，维护清单合计 16,422,146 B |
| 包内 `soxu-desktop-preview.exe` | 15,791,104 | `497A366C874D2890C63AF8018728544143444DAB05BC1A362FFF0FE00F576273` | 原生 GPUI；双击 `启动预览.cmd` / `启动空态.cmd` 即起窗，不依赖 Daemon / Web / PWA |
| 包内 `session-preview.json` | 2,192 | `67B742927D1AB0FE614B3128C0B874BFBC30A4EA872D788130B18FBFDF25E648` | 版本化只读夹具 |
| 包内 `README.md` | 9,212 | `1F97B29D672391071E70401BB79AD92C7154EF033F001811AFE3FA75DCC0034D` | 包内说明与边界声明 |

- 证据目录：主检出 `target/preview-evidence/package-20261130-r3/`（24 文件；目录含 `manifest.json` 共 16,426,557 B），一键包 `target/preview-evidence/soxu-gpui-preview-20261130-r3.zip`。构建方式 `cargo build --release -p soxu-desktop --bin soxu-desktop`（exit 0 / 416.1 s / `CARGO_BUILD_JOBS=4`）；`clippy -p soxu-desktop --all-targets -- -D warnings` 0 warning；`preview_fixture` 2 passed、`daemon_connect` 8 passed。
- 界面与只读边界：形状仍为四栏壳层 + 空态 + 静态夹具 + `#299` 只读 Daemon 连接；静态夹具路径 TCP 恒 0，空态 TCP 恒 2（`127.0.0.1:<port> -> 127.0.0.1:7698`），两次均退出码 0、残留 0。**不得把只读连接表述为完整会话能力。**
- 短窗资源结论（release，32 点/组）：静态夹具 318 s 工作集 38.40→38.70 MB（峰 38.70）、私有 36.20→28.58 MB、句柄 367→357、线程 26→25、TCP 0；空态 317.7 s 工作集 41.86→39.69 MB、私有 38.37→28.82 MB、句柄 381→370、线程 28→26、TCP 2。**均为短窗，不宣称无泄漏或已完全回收**；真实非空会话、工具卡展开与长会话裁剪仍未验证。
- 复现性：同场景两次独立启动截图 SHA-256 完全一致；静态夹具默认窗口截图与 r2 同场景逐字节一致（client `53E8C006…`、window `811A45A3…`），r2→r3 渲染零回归。关闭期控制台的 `gpui-pre-windows 0.3.14` 无效句柄日志属上游关闭顺序噪声（exit 0 + 无残留 + 句柄/线程回落），不是泄漏，不升级依赖掩盖。
- **历史：r2**（仅保留入口，不再对应当前主线源码）`soxu-gpui-preview-20261130-r2.zip` 4,957,346 B / `A65F1BFD2A8C1816DD293F63E8E7E7D6836AE806C07E216BE5746265B4906430`，包内二进制 11,517,440 B / `1FB60BE0…7F3`（构建于 `e4d5f68`，`#299` 已改动 `crates/soxu-desktop`）。
- 以上只是**本轮候选预览证据**，用于支撑界面与资源结论；**不是四平台发布资产**，不进入 §5.1 的镜像白名单（`mirror-release` 只接受四项平台归档 + `SHA256SUMS`），也不意味着 `v0.1.0` 已发布：仓库仍为 **0 tag / 0 Release**，`0.1.0` 仍需用户授权（§9）。

---

## 6. 安装 / 升级

### 6.1 本轮之前（无已发布产物）

只能从源码构建，文档见 [`docs/user/getting-started.md`](../user/getting-started.md) 与 [`docs/dev/contributing.md`](../dev/contributing.md)：

```powershell
mise trust
cargo build --release -p soxu-cli -p soxu-daemon
```

### 6.2 首次发布之后（预期，未验证）

以下命令来自联动仓 README 的既定约定；`bucket/`、`Formula/`、`winget/` 目前只有 `.gitkeep`，
即**从未产出过任何版本的清单**，因此在首个 `v0.1.0` run 完成前，这些渠道**不可视为可用**。

```powershell
# Windows（Scoop）
scoop bucket add soxu https://github.com/TanCan1998/soxu-releases
scoop install soxu/soxu
```

```sh
# macOS / Linux（Homebrew）
brew tap TanCan1998/soxu-releases https://github.com/TanCan1998/soxu-releases
brew install soxu
```

Winget：清单约定位于联动仓 `winget/TanCan1998.Soxu/`，随 tag 发布更新。

### 6.3 校验发布产物

```bash
# 校验包哈希清单
sha256sum --strict -c SHA256SUMS

# 校验 SLSA 构建溯源
gh attestation verify soxu-windows-amd64.zip -R TanCan1998/soxu-releases
```

### 6.4 升级

- 本轮**不包含**自更新机制；升级方式为覆盖安装或包管理器升级。
- 不存在降级/回滚通道（见 §10），跨版本降级需手动重装旧归档。

---

## 7. 已知限制

| 限制 | 现状 | 影响 |
| :--- | :--- | :--- |
| GPUI 桌面端仅只读连接 | `#299`（`d18dfa3`）已合入**只读** Daemon 链路：可显示连接状态、首屏快照、事件游标与计数；会话内容仍为夹具或内存投影 | SubmitTurn、审批决策、PTY、脚本、调度与配对持久化均未实现，桌面端不能驱动会话，仅能观察 |
| 真实非空 GPUI 会话长时观测缺失 | 只有 6 分钟静态夹具采样、126.2 s DPI-aware 独立复核、r3 两组 5 分钟采样与 `#299` 只读连接 10 分钟采样；工具卡展开与长会话裁剪未验证 | 短窗结论不得外推为无泄漏或已完全回收 |
| M2 剩余项 | `direct` MCP 挂载、Antigravity 项目入口、非 Windows 真机、七代理全验收未完成 | 部分平台/Provider 组合未验证 |
| M3 写入口未接线 | `ExecuteRewind` / `ExecuteStructuredCommit` 返回 `Unsupported` | 回退与结构化提交只可预览，不可执行 |
| PWA | 具备真实 WS、配对、时间线、追平分页等既有能力，但**未做长时观测** | 本轮不作发版卖点 |
| 数据库容量 | 空闲页与 `VACUUM` 策略待裁决；debug 实测 1.4 GB 文件中约 113 MB 为空闲页 | 长期运行后 DB 文件不会被自动压缩；属容量治理项，不属内存泄漏 |
| 桌面端平台覆盖 | 本地 dry-run 仅 Windows x64；macOS/Linux 桌面端从未在真实发布 run 中构建 | 首发对外提供的四平台资产均为 CLI + daemon 归档，不含桌面安装包 |
| 包管理器清单 | 从未产出（仅 `.gitkeep`） | 首个发布 run 才能证明 Scoop/Homebrew/Winget 通道可用 |
| 许可与公开分发 | `LicenseRef-Proprietary` vs 公开联动仓 | 发布前需确认口径（§4） |

---

## 8. 验证与校验（发布前必跑）

1. **本地门禁**：`pwsh -NoProfile -File scripts/check-all.ps1`（默认按改动域增量执行；需全仓时加 `-Full`）。
2. **基线一致性**：确认待打 tag 的提交在 `main` 且主仓 CI 绿灯（`docs/ops/CODE_STANDARDS.md` 要求 tag 只打绿灯提交）。
3. **版本一致性**：`Cargo.toml` 工作区版本、`apps/mobile-web/package.json` 与拟发布 tag 三者一致。
4. **联动仓前置**：确认被 tag 的提交包含 `scripts/read-mise-versions.ps1`（联动仓 `resolve` 作业缺此脚本会直接失败）。
5. **本地烟测**（可复现，不产生远端副作用）：
   ```powershell
   $env:SOXU_DATA_DIR = "$env:TEMP\soxu-m6-dryrun"
   $env:SOXU_LISTEN  = "127.0.0.1:17698"
   .\target\release\soxu.exe version
   .\target\release\soxu.exe status
   ```
6. **未验证项必须在发布报告中标注**：四平台真实构建、macOS 原生 Runner、daemon 实机 `/api/health` 冒烟、
   SLSA 溯源、包管理器清单更新——以上均**从未在真实发布 run 中执行过**。

---

## 9. 发布步骤（用户授权后执行）

> 以下步骤在授权前**一律不得执行**。任何 `git tag` / `git push origin v0.1.0` / 建 Release 都没有"演练模式"。

### 9.1 硬前提 ①：确认版本并授权 tag

- 确认语义版本为 `0.1.0`（若改号，需同步 `Cargo.toml` 与 `apps/mobile-web/package.json`）。
- 明确授权创建并推送 `v0.1.0` tag。**在授权前，主控/代理不得创建任何 tag。**
- 依据：主仓 `Release` 由 `push: tags: v*` 触发；`workflow_dispatch` 路径同样要求目标 tag 已存在于
  `TanCan1998/Soxu`——联动仓会以 deploy key 检出 `refs/tags/v<version>`，tag 不存在则 `resolve` 作业失败。

### 9.2 硬前提 ②：配置 `SOXU_RELEASES_TOKEN`

- 位置：`TanCan1998/soxu` 仓库 Secrets。
- 类型：细粒度 PAT。
- 权限：仅对 `TanCan1998/soxu-releases` 授予 **`contents: write`**（用于发送 `repository_dispatch`）。
- 现状：主仓 `gh secret list` 为空，因此缺失时 `trigger-release` 会在 dispatch 前以
  `::error::未配置 secrets.SOXU_RELEASES_TOKEN` 失败。
- **只说明权限需求，不在任何文件、Issue、PR 或日志中记录该值。**

### 9.3 推荐执行顺序（授权后）

1. 确认 `main` 提交 CI 绿灯，且该提交包含 `scripts/read-mise-versions.ps1`。
2. 创建并推送 tag：`git tag v0.1.0 <绿灯提交> && git push origin v0.1.0`。
3. 主仓 `Release` 自动运行：解析版本 → 派发联动仓 → 等待四平台资产齐备 → 镜像回本仓并校正 `Latest`。
4. 观察 `TanCan1998/soxu-releases` 的 `Release` run：三个平台构建 + 发布作业 + 清单更新。
5. 按 §11 回填事实后关闭 Issue #295 与 M6。

### 9.4 只想先验证构建、不想对外发布时

`workflow_dispatch` 提供 `publish=false`：联动仓只跑三平台构建与实机冒烟，**`publish` 作业整体跳过**
（不建 Release、不生成 `SHA256SUMS`、不生成溯源、不更新清单），主仓镜像作业同样跳过。
但**该路径依然要求 `v<version>` tag 存在**，因此不能替代 tag 授权。

---

## 10. 回滚 / 撤回

| 场景 | 手段 | 边界 |
| :--- | :--- | :--- |
| tag 推送后派发失败（如缺 Secret） | 修复 Secret 后重新 `workflow_dispatch` 同版本 | `workflow_dispatch` 运行的是**默认分支上的 workflow 文件**，但检出的代码是 tag ref；因此仅能修复 workflow 侧问题，不能替换被构建的源码 |
| 构建产物有缺陷 | **发补丁版本**（`0.1.1`），不移动已有 tag | 无自动降级；已安装用户不会自动回退 |
| 需要撤回公开 Release | 由仓库所有者授权后删除或转草稿对应 Release | 已下载的归档无法收回；**禁止**在本流程中擅自删除 tag 或 Release |
| 明确禁止 | `git push --force` 移动/覆盖 `v*` tag | 会与已发布资产的 `--verify-tag` 语义冲突，且不可审计 |

原则（对标参考项目现行策略）：**不要用"改版本号"来修构建问题**；构建/CI 故障在同一版本内修复，
新版本号只留给真实的产品变更。

---

## 11. 缺口与发布前需验证（workflow 与事实的差异，**仅记录，不修改 workflow**）

| # | 事实 | 后果 | 处置 |
| :--- | :--- | :--- | :--- |
| 1 | 主仓 `trigger-release` 的版本校验为宽松正则 `^[0-9][0-9A-Za-z.+-]*$`；联动仓要求严格 `^[0-9]+\.[0-9]+\.[0-9]+(-…)?(\+…)?$` | `0.1`、`v0.1.0x` 之类输入可通过主仓校验，在联动仓 `resolve` 阶段失败 | 发布时只用严格三段式 `0.1.0`；不改 workflow |
| 2 | 主仓 `workflow_dispatch` 不校验目标 tag 是否存在，仅拼出 `ref=v$VERSION` 后派发 | tag 缺失时主仓 run 表现为"已成功派发"，失败出现在联动仓 | 发布前先确认 `git ls-remote --tags origin` 含目标 tag |
| 3 | 主仓 `push: tags: v*` 对 `vtest` 等非语义 tag 同样触发 | 非语义 tag 会在联动仓被判非法版本 | 只推严格语义 tag |
| 4 | 主仓 `mirror-release` 的 `GH_TOKEN` 取 `secrets.SOXU_RELEASES_TOKEN \|\| secrets.GITHUB_TOKEN` | 未配置 PAT 时镜像走 `GITHUB_TOKEN`；跨仓下载公开归档可行，但私有化后将失效 | 保持联动仓公开，或统一配置 PAT |
| 5 | 联动仓 `publish` 作业仅在 `should_publish == 'true'` 时运行 | `publish=false` 的演练**不会**产出 `SHA256SUMS`/溯源/清单，无法用其检验 §5.1 的资产集合 | 首次真实验证仍需一次正式发布 |
| 6 | 联动仓清单更新需 `steps.latest.outputs.make == 'true'` 且 ref 以 `refs/tags/v` 开头 | 若旧版本语义更高（正常不会发生），首发不会写清单 | 首发后核验 `bucket/`、`Formula/`、`winget/` 是否出现清单 |
| 7 | 联动仓 `resolve` 要求被 tag 提交含 `scripts/read-mise-versions.ps1` | 打在缺该脚本的历史提交上会直接失败 | tag 前确认文件存在（`d18dfa3` 已包含） |
| 8 | 主仓 Release 中 `publish` 的默认值为 `true` | `workflow_dispatch` 若忘记改 `publish`，会走完整发布流程 | 演练时必须显式传 `publish=false` |
| 9 | 联动仓四个平台作业与 `macos-15-intel` 原生 Runner **从未真实执行**（`docs/ops/DECISIONS.md` ADR-011 未验证边界） | 四平台资产是否存在、macOS Intel 冒烟是否通过均无实证 | 首个正式 run 视为首次真机验证 |

---

## 12. 发布后需回填事实

- [ ] 实际发布 tag 与指向的提交 SHA。
- [ ] 主仓 `Release` run URL 与联动仓 `Release` run URL。
- [ ] 四平台归档的最终字节数与 SHA-256（以 `SHA256SUMS` 为准，替换 §5.2 的本地候选表）。
- [ ] SLSA 溯源 attestation 的校验结论（`gh attestation verify …`）。
- [ ] 包管理器清单是否生成：`bucket/`、`Formula/`、`winget/TanCan1998.Soxu/` 的实际文件。
- [ ] 本仓 Release 的 `Latest` 标记是否指向 `v0.1.0`。
- [ ] §11 中 9 项缺口哪些在真实 run 中被证实/推翻。
- [ ] 若 `0.1.0` 与最终发布内容不一致（例如改用补丁版本），同步更新本文与 `docs/ops/PROGRESS.md`。

---

## 13. 事实来源

| 事实 | 采集方式 | 时间 |
| :--- | :--- | :--- |
| 无 tag / 无 Release / 主仓无 Secret | `git tag`、`git ls-remote --tags origin`、`gh release list -R TanCan1998/soxu`、`gh secret list -R TanCan1998/soxu` | 2026-11-30 |
| 联动仓仅 `SOXU_DEPLOY_KEY`、`Formula/`+`bucket/`+`winget/` 仅 `.gitkeep` | `gh secret list -R TanCan1998/soxu-releases`、`gh api repos/TanCan1998/soxu-releases/contents` | 2026-11-30 |
| 联动仓 tag/版本校验、作业图、资产白名单、清单更新条件 | 读取联动仓 `.github/workflows/release.yml` | 2026-11-30 |
| 主仓派发/镜像/`Latest` 校正逻辑 | `.github/workflows/release.yml`（本仓库） | 2026-11-30 |
| `soxu.exe` / `soxu-daemon.exe` 字节与 SHA-256 | 主检出 `target/release/` 本地 `Get-FileHash`，与本文件 §5.2 逐项一致 | 2026-11-30 |
| `soxu 0.1.0` 与 CLI 子命令表 | 本地运行 `soxu.exe --version` / `--help` | 2026-11-30 |
| 里程碑状态与资源基线 | `docs/ops/PROGRESS.md` §1/§2/§3 | 2026-11-30 |
| r3 预览包字节、SHA 与 23 项维护清单 | 主检出 `target/preview-evidence/package-20261130-r3/manifest.json` + `Get-FileHash` 逐项复核（zip 6,315,700 B / `140520F5…`） | 2026-11-30 |
| 联动仓三条安装命令与溯源校验命令 | 联动仓 `README.md` | 2026-11-30 |

**参考项目采用情况**（只读复用其既有索引与源码，未初始化、重建或复制）：

| 参考 | 入口 | 实际采用 | 不适用/回退 |
| :--- | :--- | :--- | :--- |
| `padu`（HEAD `fbe97a3`） | `RELEASING.md`、`CHANGELOG.md` | 「发布说明面向最终用户，不写开发史」；首个 `## [<version>]` 段即发布正文；一次性密钥表 + 校验命令（`sha256sum -c` / `attestation verify`）；「每个发布两个产物、归档名必须稳定」的资产口径 | padu 用 Sparkle/EdDSA/R2 自更新链，Soxu 无自更新且走 GitHub 双仓联动，故只取其文档结构与边界写法 |
| `paseo`（HEAD `7bcd598`） | `docs/release.md`、`CHANGELOG.md` | 状态语义：「tag 推送即 in progress，完成清单全过才算 shipped」；「不要用改版本号修构建失败」；`workflow_dispatch` 检出 tag ref 而 workflow 文件取自默认分支的坑位；发布完成清单形态 | paseo 有 beta/stable 双通道、npm、EAS、rollout 灰度与自更新；Soxu 首发只有单一通道，故简化取舍 |
| `t3code`（部分工作树，非独立 Git 根） | `docs/operations/03_release.md`、`packaging/` | 「Critical release invariants」（发布顺序不可颠倒）；「没有 dry-run tag 路径」的显式警告；撤回/拉回失败发布的处置范式 | t3code 的 nightly/preview 通道、Vercel、EAS、Azure 签名均不适用；其 AOCI 无可用资产、CodeGraph 无法完成仓库身份校验，仅用 `rg`/源码取证 |

---

**授权提示**：使用者只需回复两件事即可解锁发版——① 确认 `0.1.0` 并授权 `v0.1.0` tag；
② 确认已在主仓配置 `SOXU_RELEASES_TOKEN`（或明确选择先在联动仓手动 dispatch 演练，但 tag 仍是前提）。
