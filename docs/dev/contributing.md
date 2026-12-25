# 开发与并行贡献

## 环境

工具和版本取 [mise.toml](../../mise.toml)，Rust 组件含 rustfmt、clippy。新工作树先执行 `pwsh -NoProfile -File scripts/setup-worktree.ps1`，核对 hooks 与 mise 信任状态。工具链信任也可用 `mise trust`。保留本机 Python，禁止改全局 mise 配置。

并行或 GUI 开发在工作树根按以下顺序注入当前进程，再直接运行检查脚本和 Cargo。子进程沿用此环境，禁止用 `mise run` 重新加载并覆盖独立 target。

```powershell
$env:MISE_DISABLE_TOOLS = "java,maven"
$env:PNPM_CONFIG_MANAGE_PACKAGE_MANAGER_VERSIONS = "false"
$env:PYTHONUTF8 = "1"
$env:PYTHONIOENCODING = "utf-8"
$projectEnv = mise env --json
if ($LASTEXITCODE -ne 0) { throw "读取项目环境失败" }
foreach ($entry in (($projectEnv | Out-String | ConvertFrom-Json).PSObject.Properties)) {
    [Environment]::SetEnvironmentVariable($entry.Name, [string]$entry.Value, "Process")
}
$env:CARGO_TARGET_DIR = Join-Path $PWD.Path "target"
pwsh -NoProfile -File scripts/mise-doctor.ps1
if ($LASTEXITCODE -ne 0) { throw "工具链检查失败" }
```

确认 PATH 前置真实 Rust、Node、pnpm 与 `RUSTUP_TOOLCHAIN` 匹配配置，回报 doctor 实测版本。WSL 直接前置真实工具链 bin，绕开 shims，禁止在 WSL 对 Windows 检出执行 Git。移动依赖与产物见[移动端规则](../../apps/mobile-web/AGENTS.md)。

## 并行与资源

- 单 Issue 聚焦一个目标，建议 10–25 分钟。契约先合入，按 `feat/<issue>-<slug>` 等独立分支分配 2–3 路正交任务。共享接线限单行挂载。
- F 盘每个工作树单独使用 `target/`，禁止共享或写到 D 盘。并行前确认可用内存至少 6.4 GB。
- 默认并发以 [.cargo/config.toml](../../.cargo/config.toml) 为准。每路 Rust 检查、构建和测试通过 [cargo-slot.ps1](../../scripts/cargo-slot.ps1) 占一槽，最多同时两路，Cargo 在 `-Command` 内指定 `--jobs 2`。仓库检查脚本自行申请槽位。
- 新工具或临时产物按根指令维护忽略项并同步进度。

## 新增依赖

优先最新稳定版。Rust 通过 `cargo info -q --registry crates-io <crate>` 或 `cargo add <crate>` 实时解析。前端在 `apps/mobile-web` 用 `pnpm add <pkg>`，Actions 用 `gh release view -R <owner/repo>` 核对大版本标签。

仅在实测编译错误、平台缺陷或 GPUI 传递依赖冲突时回退到最新兼容次版本。在清单旁或 PR 中记录原因。
