# 扩展负载 soak 脚本（`scripts/extended-load-soak.ps1`）的轻量回归。
#
# 只跑 `-SelfTest`：不启动守护进程、不写任何数据目录，因此可以在 CI 与本地随时执行。
# 目标是防止「统计口径、斜率算术、增长判定、PTY 负载文本预算、安全阈值、路径纪律」
# 被无声改坏；真正的分钟级长跑由人工在 `docs/dev/memory-soak-*.md` 里留证。

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$soakScript = Join-Path $repoRoot "scripts/extended-load-soak.ps1"
$collectorScript = Join-Path $repoRoot "scripts/collect-runtime-metrics.ps1"

$failures = [System.Collections.Generic.List[string]]::new()

if (-not (Test-Path -LiteralPath $soakScript)) {
  $failures.Add("缺少 scripts/extended-load-soak.ps1")
}
if (-not (Test-Path -LiteralPath $collectorScript)) {
  $failures.Add("缺少 scripts/collect-runtime-metrics.ps1（soak 脚本要求复用采集脚本，不得内联采样）")
}

if ($failures.Count -eq 0) {
  $output = & pwsh -NoProfile -File $soakScript -SelfTest 2>&1 | Out-String
  $exitCode = $LASTEXITCODE
  if ($exitCode -ne 0) {
    $failures.Add("扩展负载 soak 自检失败（exit=$exitCode）：$($output.Trim())")
  }
  if ($output -notmatch '自检通过：(\d+)/(\d+) 项') {
    $failures.Add("自检输出缺少通过计数：$($output.Trim())")
  } elseif ($Matches[1] -ne $Matches[2]) {
    $failures.Add("自检通过项数不一致：$($Matches[1])/$($Matches[2])")
  }
  if ($output -match '\[fail\]') {
    $failures.Add("自检输出包含失败项：$($output.Trim())")
  }
}

if ($failures.Count -eq 0) {
  Write-Host "✓ 扩展负载 soak 脚本自检回归通过" -ForegroundColor Green
  exit 0
}

Write-Host "❌ 扩展负载 soak 脚本自检回归失败" -ForegroundColor Red
foreach ($failure in $failures) { Write-Host ("   - {0}" -f $failure) -ForegroundColor Red }
exit 1
