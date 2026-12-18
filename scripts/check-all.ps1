param(
  [ValidateSet("Auto", "Full")]
  [string]$Scope = "Auto",
  [switch]$Full,
  [string]$BaseRef = "refs/remotes/origin/main"
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

# 并发上限：默认 4 个编译任务 + 4 个测试线程，避免把 16 核打满导致桌面卡死。
# `.cargo/config.toml` 已声明 `build.jobs = 4`，这里再显式化一层：既让日志可见，
# 也让被 `--config` 或外部环境覆盖时仍然保有兜底（显式环境变量优先）。
if ([string]::IsNullOrWhiteSpace($env:CARGO_BUILD_JOBS)) { $env:CARGO_BUILD_JOBS = "4" }
if ([string]::IsNullOrWhiteSpace($env:RUST_TEST_THREADS)) { $env:RUST_TEST_THREADS = "4" }
Write-Host "==> 并发上限：CARGO_BUILD_JOBS=$env:CARGO_BUILD_JOBS / RUST_TEST_THREADS=$env:RUST_TEST_THREADS" -ForegroundColor DarkGray

function Invoke-Step([string]$Title, [scriptblock]$Block) {
  Write-Host "==> $Title" -ForegroundColor Cyan
  & $Block
  if ($LASTEXITCODE -ne 0) {
    Write-Error "❌ 步骤失败 (exit $LASTEXITCODE): $Title"
    exit $LASTEXITCODE
  }
}

# 将本地基线解析一次；范围检测和 Emoji 门禁必须使用同一个实际提交，不能退回 HEAD~1。
if ([string]::IsNullOrWhiteSpace($BaseRef)) { throw '本地 Git Emoji 基线不能为空。' }
$baseError = '本地 Git Emoji 基线不可用；请提供有效的 -BaseRef 或更新 refs/remotes/origin/main。'
if ($BaseRef -ceq 'refs/remotes/origin/main') {
  # --verify 按精确 ref 查询，不接受与远端跟踪 ref 同名的本地分支或 tag。
  $BaseRef = git show-ref --verify --hash $BaseRef
  if ($LASTEXITCODE -ne 0) { throw $baseError }
}
$baseSha = git --no-replace-objects rev-parse --verify --end-of-options "$BaseRef^{commit}"
if ($LASTEXITCODE -ne 0) { throw $baseError }
$detectArgs = @("-NoProfile", "-File", (Join-Path $PSScriptRoot "detect-check-scope.ps1"), "-IncludeWorkingTree", "-Json", "-BaseRef", $baseSha)
if ($Full -or $Scope -eq "Full") {
  $detectArgs += "-Full"
}

$scopeRaw = (& pwsh @detectArgs | Out-String)
if ($LASTEXITCODE -ne 0) {
  Write-Error "❌ 变更范围分析失败，退出码 $LASTEXITCODE"
  exit $LASTEXITCODE
}
$plan = $scopeRaw | ConvertFrom-Json -ErrorAction Stop

$rustSummary = if ($plan.rust) {
  if ($plan.rustScope -eq "workspace") { "workspace" } else { "$($plan.rustPackages -join ',')" }
} else {
  "跳过"
}
$planMode = if ($plan.PSObject.Properties["mode"]) { $plan.mode } else { "legacy" }
# GUI 门禁触发面：rustPackages 命中 soxu-ui / soxu-desktop，或全量 / 前端变更。
# 只改 Rust GUI 时不得因为误触发前端构建而重写 design-system/soxu/preview.html。
$guiTouched = $plan.full -or $plan.mobileWeb -or @($plan.rustPackages) -contains 'soxu-ui' -or @($plan.rustPackages) -contains 'soxu-desktop'
$planPlatforms = if ($plan.PSObject.Properties["requiredPlatforms"]) { @($plan.requiredPlatforms) -join ',' } else { "" }
Write-Host ("==> 门禁范围：full={0} | mode={1} | files={2} | rust={3} | mobileWeb={4} | paseo={5} | platforms={6}" -f $plan.full, $planMode, $plan.changedFiles.Count, $rustSummary, $plan.mobileWeb, $plan.paseoOrchestration, $planPlatforms) -ForegroundColor DarkCyan
# 变更路径只用于追溯；无法归因或回退时把原因全部打出来，避免“跳过了但没人知道为什么”。
if ($plan.PSObject.Properties["fallbackReasons"] -and @($plan.fallbackReasons).Count -gt 0) {
  Write-Host ("==> 保守回退原因：{0}" -f (@($plan.fallbackReasons) -join ' ; ')) -ForegroundColor Yellow
}

Invoke-Step "[1/7] 校验新增提交 Git Emoji 标题与全仓隐私安全..." {
  pwsh -NoProfile -File scripts/verify-commits-and-privacy.ps1 -Mode LocalCheck -BaseRef $baseSha
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  if ($plan.checkScopeSelfTest) {
    pwsh -NoProfile -File scripts/test-check-scope.ps1
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  }
  # 检测器将相关工作流和脚本（含专项本身）归入基础设施全量范围。
  # 本地只跑不依赖 Bash 或英文诊断的 Emoji 专项；完整 CI Gate 矩阵仍由远端运行。
  if ($plan.full) {
    pwsh -NoProfile -File scripts/test-git-emoji-scope.ps1
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  }
  # CI-D：工具链版本的唯一真相源是 mise.toml。读取脚本或工作流变更时必须跑它的回归矩阵，
  # 否则 CI 可能悄悄退回已安装版本或硬编码常量，而本地门禁看不出来。
  $toolchainPlan = if ($plan.PSObject.Properties["changedFiles"]) { @($plan.changedFiles) } else { @() }
  $toolchainTouched = @($toolchainPlan | Where-Object {
      $_ -eq "mise.toml" -or
      $_ -eq "scripts/read-mise-versions.ps1" -or
      $_ -eq "scripts/test-read-mise-versions.ps1" -or
      $_ -eq ".github/workflows/ci.yml"
    }).Count -gt 0
  if ($plan.full -or $toolchainTouched) {
    pwsh -NoProfile -File scripts/test-read-mise-versions.ps1
  }
}

if ($plan.mobileWeb -or $guiTouched) {
  Invoke-Step "[2/7] 校验双端设计令牌同源无漂移 (tokens.json -> CSS)..." {
    node scripts/sync-design-tokens.mjs --check
  }
} else {
  Write-Host "==> [2/7] 跳过设计令牌同源校验（未触及前端或设计系统）" -ForegroundColor DarkGray
}

# GUI 卫生与 i18n 防呆脚本的自测：只改门禁脚本时不跑等于让规则静默失效。
$changedForSelfTest = @($plan.changedFiles)
$selfTestMap = @(
  @{ Script = 'scripts/verify-gui-hygiene.ps1'; Label = '[2.1/7] GUI 视觉卫生门禁自测...'; Run = { pwsh -NoProfile -File scripts/tests/test-verify-gui-hygiene.ps1; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } } },
  @{ Script = 'scripts/cargo-slot.ps1'; Label = '[2.2/7] 构建槽位僵尸回收回归...'; Run = { pwsh -NoProfile -File scripts/tests/test-cargo-slot.ps1; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } } },
  @{ Script = 'scripts/sync-i18n.mjs'; Label = '[2.3/7] 三语同源生成器自检...'; Run = { node scripts/sync-i18n.mjs --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } } }
)
foreach ($selfTest in $selfTestMap) {
  if ($plan.full -or $changedForSelfTest -contains $selfTest.Script) {
    Invoke-Step $selfTest.Label $selfTest.Run
  }
}

if ($guiTouched -or $plan.paseoOrchestration) {
  Invoke-Step "[3/7] 校验设计规范完整性 / 三语同源 / GUI 视觉卫生 / Paseo 编排回归..." {
    if ($guiTouched) {
      node scripts/verify-design-system.mjs
      if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
      node scripts/sync-i18n.mjs --check
      if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
      pwsh -NoProfile -File scripts/verify-gui-hygiene.ps1
      if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
    if ($plan.paseoOrchestration) {
      pwsh -NoProfile -File scripts/test-paseo-orchestration.ps1
    }
  }
} else {
  Write-Host "==> [3/7] 跳过设计规范、三语同源、GUI 卫生与 Paseo 编排回归（均未触及）" -ForegroundColor DarkGray
}

if ($plan.rust) {
  Invoke-Step "[4/7] 检查 Rust 代码格式 (cargo fmt)..." {
    cargo fmt --all -- --check
  }

  # 包列表以结构化参数数组传递，不再把字符串再拆回令牌；统一加 --locked 保锁文件纪律。
  $pkgArgs = [System.Collections.Generic.List[string]]::new()
  foreach ($pkg in @($plan.rustPackages)) {
    if ([string]::IsNullOrWhiteSpace($pkg)) { continue }
    $pkgArgs.Add("-p")
    $pkgArgs.Add([string]$pkg)
  }

  # 构建槽位：check-all 会把 clippy/test 串行跑，但需要与其它代理的构建互斥，
  # 因此统一向 scripts/cargo-slot.ps1 申请 1 个槽（2 槽 × jobs=2 = 总并发不变）。
  $slotScript = Join-Path $PSScriptRoot 'cargo-slot.ps1'
  $slotPath = $null
  if (Test-Path -LiteralPath $slotScript) {
    # 显式传递本脚本 PID：`-Acquire` 是子进程，子进程写完就退出，若让子进程自记 PID，
    # 40 分钟后会被当成僵尸槽而释放**在用**槽位（监督已在 22:41 实测到该现象）。
    $slotPath = (pwsh -NoProfile -File $slotScript -Acquire -Quiet -OwnerPid $PID | Select-Object -Last 1)
    Write-Host "==> 构建槽位：$slotPath（--jobs 2，owner=$PID）" -ForegroundColor DarkGray
  }
  $rustJobs = if ($slotPath) { '2' } else { $env:CARGO_BUILD_JOBS }

  try {
  if ($plan.rustScope -eq "workspace") {
    Invoke-Step "[5/7] 运行全工作区 Clippy 静态检查..." {
      cargo clippy --workspace --all-targets --locked --jobs $rustJobs -- -D warnings
    }
    Invoke-Step "[6/7] 运行全工作区 Rust 测试..." {
      cargo test --workspace --locked --jobs $rustJobs -- --test-threads=$env:RUST_TEST_THREADS
      if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
      # `cargo test` 默认目标集不含 examples/*.rs：不显式加 `--examples` 时，
      # gallery.rs 里的 #[gpui::test] 在本地与远端 CI 都会静默隐身（L-047）。
      cargo test -p soxu-ui --examples --locked --jobs $rustJobs -- --test-threads=$env:RUST_TEST_THREADS
    }
  } elseif ($pkgArgs.Count -gt 0) {
    Invoke-Step "[5/7] 运行增量 Clippy 检查 ($($plan.rustPackages -join ', '))..." {
      cargo clippy @pkgArgs --all-targets --locked --jobs $rustJobs -- -D warnings
    }
    Invoke-Step "[6/7] 运行增量 Rust 测试 ($($plan.rustPackages -join ', '))..." {
      cargo test @pkgArgs --locked --jobs $rustJobs -- --test-threads=$env:RUST_TEST_THREADS
      if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
      # 命中 soxu-ui 时必须再跑 examples 目标，否则从库侧改动的示例回归不会被本地门禁拦住。
      if (@($plan.rustPackages) -contains 'soxu-ui') {
        cargo test -p soxu-ui --examples --locked --jobs $rustJobs -- --test-threads=$env:RUST_TEST_THREADS
      }
    }
  } else {
    Write-Error "❌ 检测器给出 crates 范围但包列表为空，拒绝误跳过 Clippy 与测试"
    exit 1
  }
  } finally {
    if ($slotPath) { pwsh -NoProfile -File $slotScript -Release $slotPath -Quiet }
  }
} else {
  Write-Host "==> [4/7]-[6/7] 跳过 Rust 格式、Clippy 与测试（未触及 Cargo/Crate 源码）" -ForegroundColor DarkGray
}

if ($plan.mobileWeb -and (Test-Path "apps/mobile-web/package.json")) {
  Push-Location "apps/mobile-web"
  try {
    Invoke-Step "[7/7] 检查并构建移动端 Web/PWA 与单文件桌面预览..." {
      pnpm run build
      if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
      pnpm run build:preview
    }
  } finally {
    Pop-Location
  }
} else {
  Write-Host "==> [7/7] 跳过移动端 Web/PWA 构建（未触及前端或设计系统）" -ForegroundColor DarkGray
}

Write-Host "✓ 所选范围门禁检查全部通过！" -ForegroundColor Green
