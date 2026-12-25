# Soxu 工程编码、测试、审查与发版标准 (CODE STANDARDS)

实施、测试、审查与合入按相应章节核验。

---

## 一、变更范围与工程质量（What a Change Contains）

1. **单目标变更边界**：一个提交/PR 只解决一个 Issue 目标，禁止在功能修复中夹带无关重构或阈值放宽。
2. **治一类病，不止改一个样本**：发现模式性 bug 时，顺藤摸瓜搜索全部兄弟平台分支（Windows/Linux）、同类驱动和调用方，在同一次修复中一并覆盖。
3. **修改基准必重算下游不变量**：一旦修改公式、状态机流转、路径解析或分支命名约定，必须顺着调用链核验所有上下游测试与状态守卫。
4. **失败一律闭合（Fail Closed）**：文件读取、解析、哈希或目录句柄校验失败表示「未知」，绝不降级为空列表、默认放行或跳过授权。
5. **不覆写用户显式配置**：读取本机工具/Magpie/宿主配置时，凡用户显式设置的值一律优先保留，严禁擅自覆盖全局配置。
6. **守住预算与隔离边界**：严守 `Cargo.toml`（禁 `unsafe`、禁盲目加依赖）、AOCI Cognition Budget 与目录大小边界，不得为图省事放宽门禁或添加 `#[allow(...)]` 掩盖静态检查告警。

---

## 二、测试与双平台验证纪律（Tests & Verification）

1. **修复必带「回退即 FAIL」回归测试**：新修复在还原旧代码后必须能稳定复现失败 `FAIL`（不能靠跳过或仅编译测试充数）。
2. 使用 `tempfile` 或本地夹具，遵守根指令的测试隔离规则。
3. **测试启动的资源结束必回收**：测试内派生的子进程、守护线程或监听句柄必须在返回前等待退出并释放文件锁，防止污染下个用例或触发 Windows 文件占用锁。
4. **拒绝脆弱墙钟等待**：并发或超时验证应通过明确状态信号、同步屏障或显式条件轮询实现，留足高负载 Runner 的时间余量。
5. **主线红灯即当前 P0 缺陷**：严禁以「`main` 上原本就这样」或「只在全量运行才失败」为由绕过红灯继续合入；遇到冻结模块历史缺陷立即走 `[BLOCKED / NEED-DECISION]` 并拆独立热修复 PR 先行治本。
6. 按[贡献指南](../dev/contributing.md)执行并行构建隔离。

---

涉及条件编译、文件系统、工作树或进程语义时，合入前以 WSL 全工作区 Clippy 和目标集成测试复验。平台代码与测试辅助项使用同一 cfg，交叉检查须单列排除范围和剩余真机验证。

## 三、审查、合入与联动发版铁律（Review, Merge & Release）

1. **合并最新 `main` 实测后再审查收口**：主控或下游 PR 审查不能只看静态 Diff，必须基于最新 `main` 合并结果在目标平台独立复跑门禁。
2. **合入强制锁定已审 SHA**：主控合并 PR 必须使用 `gh pr merge <pr> --squash --delete-branch --match-head-commit <reviewed_sha>`，防止审查后突发新提交混入主线；且 PR 正文中 `Closes #<issue>` 必须裸写（不得套反引号）。
3. **如实记录精确验证事实**：PR 说明与收口报告必须写明已跑命令、通过计数及尚未验证的平台/入口，严禁把单一平台通过或 `cargo test --no-run` 包装成全平台真机验收。
4. **Worktree 单一归属**：严禁跨分支交叉操作或提前回收仍在运行的 Worktree，提交后必核 `git status -sb` 与 `git show --stat HEAD`。
5. **Tag 不等于发版完成**：主仓仅在 `main` CI 绿灯提交上打 `v*` tag；仅当公开联动发版仓 `TanCan1998/soxu-releases` 完成全平台实机冒烟校验、`SHA256SUMS` + SLSA 构建溯源、全部预期资产发布且语义最高版本成功标注 `Latest` 并镜像回本仓后，才视为一次正式发版完成。

---

## 四、提交与 PR 标题

1. **Commit Message 与 PR 标题格式**：
   ```text
   <emoji> <type>(<scope>): <中文简明描述（4~72 字）>
   ```
   标准映射表：
   - `🎉 init`: 仓库初始化
   - `✨ feat`: 新增功能
   - `🐛 fix`: 修复缺陷
   - `♻️ refactor`: 代码重构（外部行为不变）
   - `⚡ perf`: 性能优化
   - `💄 ui`: UI 布局、交互或设计令牌调整
   - `🎨 style`: 代码格式化或纯样式清理
   - `📝 docs`: 文档与运维记录更新
   - `✅ test`: 新增或完善测试
   - `🔧 chore`: 构建脚本、依赖升级、`.gitignore` 维护
   - `👷 ci`: GitHub Actions 与 Git Hooks 调整
   - `🔒️ security`: 安全加固与防隐私泄露规则

标题语义、中文与类型配对逐项审查。自动检查能力见[提交校验脚本](../../scripts/verify-commits-and-privacy.ps1)。追加提交后按最终 diff 更新 PR 范围、证据与已知边界，合入前用 `gh pr diff --name-only` 核对。

## 五、标题范围与隐私检查

- PR：必须校验 PR 标题及事件 `base.sha..head.sha` 中每个新增提交的标题。即使 base 与 head 在共同祖先处分叉，也不把基线独有历史或 GitHub 合成合并提交算作 PR 新增提交。
- `main` push：只校验事件 `before..after` 中的全部新增标题，拒绝非快进。手动 CI 校验固定事件 checkout，以当次检出的 `refs/remotes/origin/main` 为增量基线。
- 本地：`pwsh -NoProfile -File scripts/check-all.ps1 [-BaseRef <ref>]` 将基准固定为提交 SHA（默认 `refs/remotes/origin/main`），对照实际 `HEAD`。缺少基准或历史不完整时失败，不回退到前一提交。`-Full` 只扩大构建与测试范围。主动审计全部可达 Emoji 历史使用 `pwsh -NoProfile -File scripts/verify-commits-and-privacy.ps1 -Mode HistoryAudit`。
- 范围只影响 Emoji 标题检查。合法空范围仍执行当次适用的 PR 标题检查与全跟踪文件卫生。远端治理必须实际执行并通过原有 Gitleaks 全历史扫描；本地保留既有行为：扫描器可用时按原模式扫描，未找到扫描器时仍做原有文件卫生检查，但未执行的扫描不能作为密钥检查通过的证据。`.githooks`、隐私规则、受保护分支与 `CI Gate` 真实证据契约不变。
- 治理修复须走正常 PR 检查。待修复合入并更新台账后，受影响的旧 PR 须正常同步最新 `main`，由新合并树触发 CI 并收集本次证据；不可复用旧 CI 结论。
