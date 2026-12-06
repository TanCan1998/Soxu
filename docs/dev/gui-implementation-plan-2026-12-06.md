# Soxu 桌面端 GUI 设计还原与工程防返工完整实施规划（2026-12-06）

> **状态**：已拍板（关联 [`ADR-016`](../ops/DECISIONS.md#adr-016gui-设计还原与工程防返工总重规划2026-12-06) / 父史诗 `#305` / 验收追踪 `#309`）  
> **适用范围**：`crates/soxu-ui`、`crates/soxu-desktop`、`crates/soxu-protocol`、`crates/soxu-daemon`、`design-system/soxu/i18n/`、`scripts/`  
> **唯一设计真相源**：[`design-system/soxu/MASTER.md`](../../design-system/soxu/MASTER.md)、[`tokens.json`](../../design-system/soxu/tokens.json) 与 `design-system/soxu/pages/01`–`07`  
> **基线起点**：`main` = `c6428b5`（已合入 Wave 1–3 与 `r4` 本地预览包）

---

## 一、现状与 UI/UX 设计差距审计（基于 `r4` 实机截图与源码实证）

Wave 1–3（`#338`/`#342`/`#345`/`#340`）已建成零业务依赖的 `crates/soxu-ui` 底座、彻底移除 `gpui-component` 并根治 F1–F6 阻断，但 `r4` 实机截图与源码核查表明当前仍处于「工程骨架跑通」阶段，与 `MASTER.md` / `pages/01–07` 存在以下系统性差距：

| 区域 / 维度 | 设计规范要求 | `r4` 实机与源码实况 | 严重度 |
| :--- | :--- | :--- | :---: |
| **空态引导页** | 居中微点阵 + Soxu 双几何徽标 + 唯一居中真实输入舱 + 最多 3 枚快捷入口；严禁双输入舱（`MASTER.md` §7.1） | `ui/views.rs` 渲染假输入壳及过时文案「`输入舱接线由 #307 完成`」，并与底部真实输入舱上下双框重叠 | **P0** |
| **三态悬浮输入舱** | 左：`[+] \| 权限按钮 @`；右：`<BrandIcon> shortModel·思考 ▾`、`[⚡ ≡ ⊗]`、纯圆发送/停止键；底部 `1px` 分隔遥测脚条（三色弧形 `ContextUsageRing` + 中性读数）；居中变更药丸 + 挂耳队列（`pages/02`） | 缺失一体化 `Agent·模型·思考` 选择器；分段键与发送键全挤在左侧、右侧大片空白；全用字符 `+`/`◑`/`@`/`⚡`/`≡`/`⊗`/`↑`；遥测脚条缺分隔线且 `$0.00 0.0 tok/s` 用刺眼绿；离线告警为裸红字 | **P0** |
| **图标与品牌资产** | 全端 1.75px Lucide 线性 SVG + **7 大 CLI 官方原版品牌矢量 SVG** + Soxu 双几何徽标；严禁 Unicode 字符/Emoji 充当结构图标 | `soxu-ui/src/assets.rs` 仅 16 个图标且目录分裂；0 个 CLI 官方品牌 SVG；时间线、输入舱、页签条大量残留 `▸`/`▾`/`⊶`/`↑`/`⚡`/`×` 字符 | **P0** |
| **国际化（i18n）与字体缩放** | 三语同源（`zh-CN`/`zh-TW`/`en-US`）+ `registerLocalePack`；界面铬层 `sp()`、内容表面 `px()`、31 项偏好单一持久化（`MASTER.md` §3.1、`pages/07`） | `i18n.t()` 全仓仅调用 5 次，硬编码中文高达 716 处（含 `soxu-ui` 11 处）；缺 `zh-TW` 与插值接口；`sp()` 仅 2 处而 `px(typography::*)` 76 处；`ThemeState::new` 默认偏好设成 `System` 违背 Pure Black 默认；无动态强调色、`TypographyConfig` 与 `PreferencesStore` | **P0** |
| **顶栏与底栏** | 顶栏右序 `[HoverExpandDock(5真入口)] [Sun/Moon 旋变] [⚙] [◨]` \| 三键；搜索条 `320px/240px`；底栏两端排布并展示统计计数 | `shell/chrome.rs` 右簇按钮顺序错乱、System 用 `Square`、工具坞仅 1 个未接线「调度」占位、搜索条未撑满宽度；底栏计数误写 `.when(!online)` 导致连上后反而隐藏 | **P1** |
| **左栏项目树与页签** | 收件箱入口 + 已置顶 + 快速对话 + 项目→Worktree 树（`12px` 导引线、状态桶排序、彩色标签、行级 hover-reveal）+ 归档区 + 导入历史；40px 页签条 + 32px 子代理轨 | 通栏大灰按钮 `+ 打开工作区…` 过于突兀；缺收件箱/置顶/导引线/归档恢复/导入入口；`ui/views.rs` 页签 `+` 仍弹「`随 #308 接线`」占位 Toast，子代理轨未挂载 | **P1** |
| **时间线与 Markdown** | `MarkdownView` + 跨段选区引用；Oryn 5 类 `22×22` 图标块工具卡；`LiveSteps`；`Artifact` 卡；四边柔色审批/提问卡 + 200ms 坍缩；贯穿线检查点；`gpui::list` 虚拟化 + 轮次悬停浮窗 | 助手头仅「助手」二字；无 Markdown 与拖选原语；工具卡用高饱和纯蓝/纯黄边框；检查点缺贯穿线与按钮；顶部缺 `16px` 呼吸区导致首卡被裁半 | **P1** |
| **右栏与设置/弹窗** | 5 页签（含 `Artifact`）+ 全宽审阅；真 Split 双栏 Diff + 内联批注；虚拟滚动；7 分区设置全量可调；完整 Magpie/Pairing/Commit/Rewind/Onboarding/Schedules | `right_panel/mod.rs` 用 `text_ghost` 写空态说明（对比度 2.7:1）；过滤框无内凹边框；Split 未并排；设置页仅接 8 项其余空行；Commit/Rewind 只有一行死字；Onboarding/Schedules 未挂载 | **P1** |
| **Popup、动效与维护债** | 14 类 Popup 完整契约与 9 项自动化验收；T1–T4 完整动效；`OverlayScrollbar`；单文件 ≤ 500–600 行 | `with_animation`/`with_spring`/`Cue`/`Leaving` 在桌面端 0 调用；`OverlayScrollbar` 在桌面端 0 直接调用；`popup.rs` 缺触发器豁免/单活互斥/完整 Menu；`shell.rs` 5,571L、`composer/view.rs` 3,213L、`ui/state.rs` 3,021L、`right_panel/mod.rs` 2,978L、`timeline/view.rs` 2,438L；旧 `ui/text_field.rs` 与 `ui/widgets.rs` 仍残留 | **P1** |

---

## 二、参考项目吸收与边界矩阵

| 参考来源 | 真实参考路径 | 精准吸收内容 | 明确边界（不照搬） |
| :--- | :--- | :--- | :--- |
| **同源 Web 原型** | `apps/mobile-web/src/components/AgentIcon.tsx`、`lib/i18n.ts`、`components/*`、`desktop/DesktopWorkbench.tsx` | 1:1 迁出 7 大 CLI 官方原版品牌 SVG 与 Soxu 双几何徽标；复用三语词典结构、输入舱布局、Oryn 工具卡解剖、7 分区设置项 | 不照搬 CSS `backdrop`/`box-shadow` 魔法 |
| **`padu`** | `.refs/padu/apps/desktop/src/ui/{menu,motion,scrollbar}.rs`、`app/settings/*`、`app/right_panel/*`、`md/*` | ① 按分区拆小文件（每文件 200–400L）；② `Menu`/`MenuItem` 触发器左键豁免、`SoxuMenu > TextInput` 键位优先级与 2-frame 取焦；③ `WidthTween` + `PulseClock` 租约停表；④ `md/` Markdown 与 `SelectableText` + 400 行 Diff 截断；⑤ 窗口 bounds 钳制 | 不照搬非 `gpui-pre 0.3.14` 私有 API；坚持 Soxu Pure Black 色阶 |
| **`pideck`** | `.refs/pideck/DESIGN.md` | 「制图台」克制哲学：紧凑四档字号各司其职、绝不堆砌高饱和色框、仅底部输入舱浮起其余表面靠亮度阶差 + `1px` 细线贴合、动效严格服务于空间/状态因果 | 保留 Soxu Pure Black 默认深色体系 |
| **`paseo`** | `.refs/paseo` | 注意力状态桶排序（`needs_input > failed > running > attention > done`）、`lost-controls` 模型切换微提示、Schedules vs Heartbeats 双引擎、扫码配对语义 | 不引入 Paseo Electron/Web 运行时 |
| **`codeg`** | `.refs/codeg` | 会话页签弹性缩窄 + 自隐式横滚条 + 固定 `+`、Diff 多文件过滤与基准切换、未读失败角标归属 | 不照搬 Next.js/Tauri 前端层 |

---

## 三、工程化与防返工优化（E1–E5）

1. **E1 · 门禁闭环与视觉卫生机检**：修正 `scripts/check-all.ps1`，使变更 `crates/soxu-ui` 或 `crates/soxu-desktop` 时必跑 `sync-design-tokens.mjs --check`、`verify-design-system.mjs`、`sync-i18n.mjs --check` 与新建 `scripts/verify-gui-hygiene.ps1`（自动拦截业务文案 `text_ghost`、Unicode 图标占位、`#307/#308` 临时文案、旧 `ui::widgets`/`ui::text_field`、裸 `rgb/rgba`、未登记 `px()`、渲染期裸中文字符串及 >500 行体量预警）。
2. **E2 · 统一波次派发包装器**：新增 `scripts/paseo-launch-wave.ps1`，封装工作树唯一性检查、F 盘目标目录检查、`coding-high` 档位校验（`L-040`）、任务书投递与全文 SHA-256 核验。
3. **E3 · 构建槽位 30 秒死槽回收**：优化 `scripts/cargo-slot.ps1`，当占位 `pid` 与 `slot_pid` 均已退出且年龄 > 30 秒时立即安全回收，保留 40 分钟兜底。
4. **E4 · 低上下文巡检采集器**：新增 `scripts/wave-health-check.ps1`，单次输出活跃代理、CPU/`cargo`/`rustc` 进程数、构建槽位与 F 盘可用空间 JSON，压低 Role B 巡检上下文开销。
5. **E5 · 规范与审核前置化**：新增 `.agents/skills/soxu-gui-visual-spec/SKILL.md` 固化组件像素与浮窗规格速查表；升级 `docs/ops/REVIEW-TEMPLATE.md` 增加单文件体量与「UI 控件 ↔ 协议能力接线账本」核查项，严禁交付点击后弹「尚未接入」的死按钮。

---

## 四、国际化（i18n）与六项横切底座规范

1. **三语同源 i18n（`zh-CN` / `zh-TW` / `en-US`）**：
   - 真相源：`design-system/soxu/i18n/{zh-CN,zh-TW,en-US}.json`；
   - 生成器：`node scripts/sync-i18n.mjs --write|--check` 同步产出 `crates/soxu-desktop/src/i18n_generated.rs`（强类型 `MsgKey` 枚举 + 编译期完备校验）与 `apps/mobile-web/src/lib/i18n.generated.ts`；
   - 桌面入口：`I18n::t(MsgKey)` + `I18n::tf(MsgKey, &[(&str, &str)])` 安全插值 + 保留 `register_locale` 热扩展与旧 `t(&str)` 兼容；
   - 组件库解耦：`crates/soxu-ui` 新增 `UiLabels`（GPUI `Global`），消除组件库内部硬编码中文，宿主切换语言时同步更新 `UiLabels`。
2. **`sp()` 与 `TypographyConfig` 双尺度隔离**：界面铬层统一 `sp()`（随 `window.set_rem_size(px(ui_font_size))` 等比缩放），对话/代码/Diff/终端内容表面统一读取 `TypographyConfig` 的 `px()`（含 `effective_code_family()`、`code_word_wrap`、`show_line_numbers`、`code_ligatures`、`tab_size`）；修复 `font.rs` 中 `LxgwWenkai` 误写为 `"Inter"` 的缺陷。
3. **Pure Black 默认偏好与动态强调色**：新增 `ThemeState::pure_black()` 与 `Palette::with_accent(Hsla)`（动态派生 `semantic_accent` / `accent_soft` / `accent_border` / `interaction_selection` 及 `lerp` 过渡）。
4. **唯一 `PreferencesStore`**：统一托管 31 项 `SoxuPreferences`，单向驱动 `ThemeState`、`TypographyConfig`、`I18n`、`UiLabels`、`window.set_rem_size`，在线走 `UpdatePreferences` RPC、离线落应用数据目录缓存（严禁触碰宿主 CLI 配置）。
5. **零业务 `SelectableText` + `MarkdownView`**：基于最新稳定版 `pulldown-cmark = { version = "0.13.6", default-features = false }`，复用 `CodeView` 14 色高亮与 `ShapedLine` 缓存，支持跨段拖选、复制与文件行号链接回调。
6. **多场景黄金夹具集**：覆盖空态、富内容（多项目/Worktree/子代理/Oryn 5 类工具卡/Markdown/常规与高危审批/提问/检查点/多队列/遥测）与 200 轮压测。

---

## 五、全量 `RpcCommand`（44 项）与 UI 功能映射审计

| 分类 | 范围 | 处置波次与原则 |
| :--- | :--- | :--- |
| **A 类 · 桌面已接（24 项）** | `GetStateSnapshot`、`CatchUpEvents`、`CreateQuickChat`、`CreateSession`、`SubmitTurn`、`PromoteQueuedTurn`、`CancelQueuedTurn`、`StopTurn`、`SwitchSessionCapabilities`、`ResolveApproval`、`SubmitUserInput`、`CreatePairingOffer`、`GetWorkspaceDiff`、`ReadDiffReview`、`ListWorkspaceFiles`、`OpenWorkspace`、`ListScripts`、`RunScript`、`StopScript`、`InspectScript`、`OpenPty`、`WritePty`、`ResizePty`、`ClosePty` | 在 Wave B–E 全部对齐设计视觉、布局边距与反馈动效 |
| **B 类 · Daemon 已有但桌面未接（20 项）** | `ArchiveTarget`、`ForgetWorkspace`、`DetachSubagent`、`UpdatePreferences`、`SaveDraft`、`ClaimPairing`、`RevokePairedDevice`、`ListCheckpoints`、`CompareCheckpoints`、`PreviewRewind`、`PreviewStructuredCommit`、`GetGitOperationStatus`、6 个 `Schedule*`（`List`/`Create`/`Update`/`Disable`/`Delete`/`Trigger`），以及受 M3 写授权门控的 `ExecuteRewind`、`ExecuteStructuredCommit` | Wave B/C/D/E 逐波接通前 18 项真实 RPC；`Execute*` 2 项在 Wave E 展示完整预览交互并在能力位未开放时清晰禁用+中文指引 |
| **C 类 · 只读诊断补充（Wave E0）** | `GetEnvironmentDiagnostics`（Magpie 双态拓扑 + 7 CLI 健康）、`ListNativeHistory`（本机原生会话只读列表） | 单开极小只读协议 PR（`#358`）补通，供 Wave E 诊断中心与导入抽屉消费；写入口（如 `CreateWorktree` / `Clone` / `Fork`）暂不在本轮扩协议 |

---

## 六、14 类 Popup 浮窗实现契约与 9 项硬性验收标准

### 6.1 实现铁律（`crates/soxu-ui/src/popup/`）
1. **触发器左键点击豁免**：触发器通过 `PrepaintMeasure` 缓存矩形，`on_mouse_down_out` 命中触发器矩形时不抢先关闭，交由触发器自身 toggle 闭合，消灭「点触发键关了又闪开」。
2. **全局单活互斥（`ActivePopover`）**：打开新非模态浮窗时自动关闭上一个非模态浮窗（合法父子 Submenu 除外）。
3. **分层 `KeyContext` 注册顺序**：`ModalDialog > CommandPalette > SoxuMenu / SoxuMenu > TextInput > ComposerAutocomplete > InlineAnnotation > ReviewDiff > ComposerInput > WorkbenchGlobal`；`soxu_ui::init` 中菜单键绑定排在 `text_input` 之后，且所有 `Enter`/`Esc` 动作首位校验 `marked_text_range().is_some()` 保护中文 IME。
4. **完整边缘翻转与内部滚动**：`place()` 依据 `trigger_bounds` 与首选方向在四边自动翻转，超限时钳制在 `[8, W-8] × [8, H-8]` 并激活 `OverlayScrollbar`。
5. **高刷入退场 + `Leaving + inert()`**：展开 `160ms ease_out_expo`、退场 `120ms ease_fast` + `inert()` 防穿透，`cx.reduce_motion()` 下 `0ms` 瞬态显隐；弹窗内下拉层使用 `priority = 95`（高于 `Dialog` 的 `70`）。
6. **无障碍完整性**：触发器带 `aria_expanded`/`aria_haspopup`；菜单带 `Role::Menu`/`Role::MenuItem`/`aria_disabled`（禁用项保持占位不消失、键盘上下跳过）；Tooltip 永不抢焦、指针不拦截。

### 6.2 Popup 9 项自动化验收标准（缺一即 `REQUEST-CHANGES`）
1. **穿透阻断**：浮窗内点击与滚轮被 `.occlude()` 100% 拦截，底层增量 `== 0`；
2. **Toggle 幂等**：点击触发器打开 → 再点同一触发器单次关闭；
3. **2-Frame 聚焦与还焦**：第 2 帧焦点稳定落入浮窗，关闭后精准还焦原触发 `FocusHandle`；
4. **键盘隔离与双段 `Esc`**：浮窗开启时按 `Esc` 不触发底层 `StopTurn` 或关父窗；含搜索框时第 1 次 `Esc` 清空、第 2 次关闭；
5. **IME 保护**：`marked_text_range().is_some()` 时按 `Enter`/`Esc` 不确认也不关浮窗；
6. **边缘翻转与极窄视口**：右下角与 `800×480` 视口下 100% 落在可见区，零裁切；
7. **单活互斥与弹窗穿透**：A/B 互斥；Settings 内下拉（`priority = 95`）可在 `Dialog` 上正常点击；
8. **退场 `inert()` 与虚拟时钟**：退场中帧点击/按 `Enter` 不二次触发，`reduce_motion=true` 首帧卸载；
9. **局部重绘**：开关轻量 Popover/Tooltip 时兄弟 `.cached()` 视图渲染增量 `== 0`。

---

## 七、分波次实施路线图（Wave A1 → Wave F）

```text
Wave A1 (#353 工程防呆/三语i18n/门禁) ∥ Wave A2 (#354 soxu-ui 组件/图标/Popup/动效/Markdown)
   ├──► Wave B (#355 壳层与状态拆解 + 顶栏/空态/左栏/页签/子代理轨/底栏还原)
   │       ├──► Wave C (#356 时间线虚拟化/Oryn工具卡/Markdown/审批坍缩/检查点)
   │       └──► Wave D (#357 三态输入舱/一体化模型选择器/挂耳队列/遥测圆环)
   ├──► Wave E0 (#358 只读环境诊断与本地历史协议 PR，可与 B/C/D 正交)
   └──► Wave E (#359 右栏5页签+真Split Diff+7分区设置+全套弹窗/收件箱/调度)
           └──► Wave F (#360 多场景黄金夹具/五视口×双主题×三语言 Anode 验收/AOCI收口/r5交付)
```

| 波次 | Issue | Owned Paths 核心边界 | 核心交付与验收门槛 |
| :--- | :---: | :--- | :--- |
| **Wave A1** | `#353` | `scripts/**`、`design-system/soxu/i18n/**`、`apps/mobile-web/src/lib/i18n*`、`crates/soxu-desktop/src/i18n*`、`.agents/skills/soxu-gui-visual-spec/**`、`docs/ops/REVIEW-TEMPLATE.md` | E1–E5 落地；`sync-i18n.mjs`、`verify-gui-hygiene.ps1`、30 秒死槽回收及各自测全绿 |
| **Wave A2** | `#354` | `crates/soxu-ui/**`、根 `Cargo.toml`/`Cargo.lock`（仅 `pulldown-cmark = 0.13.6`） | 组件拆分；45+ Lucide + 7 CLI 品牌 SVG；动态强调色/`TypographyConfig`/`UiLabels`；Popup 9 项单测；Collapsible/Spring/ProgressRing/MarkdownView；不改 `soxu-desktop` 且双包全绿 |
| **Wave B** | `#355` | `crates/soxu-desktop/src/shell*`、`ui/**`、`main.rs`、`font.rs`、`layout.rs` | 拆 `shell.rs` 与 `ui/state.rs`，清零 `ui/widgets.rs` / `ui/text_field.rs`；空态单输入舱；顶栏/左栏/页签/子代理轨/底栏 1:1 还原；接 `PreferencesStore` 与 4 项已有 RPC |
| **Wave C** | `#356` | `crates/soxu-desktop/src/timeline/**` | 拆 `timeline/view.rs`；接 `MarkdownView`/选区引用、Oryn 工具卡、`LiveSteps`、`Artifact`、四边柔色审批坍缩、检查点、`gpui::list` 与导航轨预览 |
| **Wave D** | `#357` | `crates/soxu-desktop/src/composer/**` | 拆 `composer/view.rs`；一体化模型选择器 + `lost-controls`、SVG 主控行、遥测脚条与圆环、变更药丸、挂耳队列、离线重连条与 `SaveDraft` |
| **Wave E0** | `#358` | `crates/soxu-protocol/**`、`crates/soxu-daemon/**` | 仅增只读 `GetEnvironmentDiagnostics` 与 `ListNativeHistory` 及单测/集成测试 |
| **Wave E** | `#359` | `crates/soxu-desktop/src/{right_panel,settings,modals,onboarding,schedules,search}/**`、`shell/{overlays,panels}.rs` | 清零 `text_ghost`；右栏 5 页签+Split Diff+内联批注+虚拟滚动；7 分区设置全量持久化；全套弹窗/向导/收件箱/调度闭环 |
| **Wave F** | `#360` | `crates/soxu-desktop/tests/**`、`docs/**`、`aoci*.txt`/`.aoci/**`（仅收尾 maintain） | 多场景黄金夹具；`verify-gui-hygiene -Strict`；五视口×双主题×三语言 Anode 验收；`SOXU_FRAME_LOG` + 物理高刷/IME 核验；统一 AOCI 收口与 `r5` 包 |

---

## 八、执行纪律与防返工红线

- **并发与构建**：同波最多并行 **2 路** Rust Worktree，均走 Pi `magpie/group/coding-high`（`thinking=high`），构建缓存留在各自工作树内 `target/`（禁写 D 盘），所有 `cargo` 命令经 `scripts/cargo-slot.ps1` 控制并发，随时用 `scripts/clean-targets.ps1` 清理陈旧构建。
- **代码体量与卫生**：新增/重构渲染文件软上限 **500 行**（超 700 行需说明或拆分）；零 `.unwrap()` / `.expect()` / `unsafe`；零占位 Toast、零字符图标、零 `text_ghost` 业务文案。
- **动效与重绘门禁**：所有 T1/T2 动效必须带虚拟时钟与 `reduce_motion` 单测；所有独立区域必须维持 `.cached()` 与 `redraw` 兄弟零波及断言；一条阻断 = 一个独立可回退提交（`L-037`）。
