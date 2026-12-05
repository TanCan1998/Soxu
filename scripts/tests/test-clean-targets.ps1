# `scripts/clean-targets.ps1` 的离线夹具回归测试。
#
# 全程在 `$env:TEMP` 临时目录验证：
# 1. 30 秒内写入拒删；
# 2. 45 秒前写入（< 30 分钟但 >= 30 秒）允许回收，防止再把秒传成分钟；
# 3. `preview-evidence` 等受保护子目录在 `-Remove` 与 `-RemoveStale` 下绝对保留；
# 4. 仅余受保护目录时不被整目录误删。

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$cleanScript = Join-Path $repoRoot 'scripts/clean-targets.ps1'
if (-not (Test-Path -LiteralPath $cleanScript)) {
  throw '缺少 scripts/clean-targets.ps1'
}

$fixtureRoot = Join-Path ([IO.Path]::GetTempPath()) ("soxu-test-clean-targets-" + [guid]::NewGuid().ToString('N').Substring(0, 8))

try {
  $recentTarget = Join-Path $fixtureRoot 'wt-recent/target'
  $staleSecTarget = Join-Path $fixtureRoot 'wt-45sec/target'
  $protectedTarget = Join-Path $fixtureRoot 'wt-protected/target'
  $onlyProtectedTarget = Join-Path $fixtureRoot 'wt-only-protected/target'

  foreach ($dir in @(
      (Join-Path $recentTarget 'debug'),
      (Join-Path $staleSecTarget 'debug'),
      (Join-Path $protectedTarget 'debug'),
      (Join-Path $protectedTarget 'preview-evidence/package-r4'),
      (Join-Path $onlyProtectedTarget 'preview-evidence/package-r4')
    )) {
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
  }

  $recentFile = Join-Path $recentTarget 'debug/cache.bin'
  $staleSecFile = Join-Path $staleSecTarget 'debug/cache.bin'
  $protectedCacheFile = Join-Path $protectedTarget 'debug/cache.bin'
  $protectedMetaFile = Join-Path $protectedTarget '.rustc_info.json'
  $protectedZip = Join-Path $protectedTarget 'preview-evidence/package-r4/bundle.zip'
  $onlyProtectedZip = Join-Path $onlyProtectedTarget 'preview-evidence/package-r4/bundle.zip'

  [IO.File]::WriteAllText($recentFile, 'recent', [Text.Encoding]::UTF8)
  [IO.File]::WriteAllText($staleSecFile, '45s', [Text.Encoding]::UTF8)
  [IO.File]::WriteAllText($protectedCacheFile, 'old-cache', [Text.Encoding]::UTF8)
  [IO.File]::WriteAllText($protectedMetaFile, '{}', [Text.Encoding]::UTF8)
  [IO.File]::WriteAllText($protectedZip, 'keep-r4-zip', [Text.Encoding]::UTF8)
  [IO.File]::WriteAllText($onlyProtectedZip, 'keep-only-r4', [Text.Encoding]::UTF8)

  $now = Get-Date
  (Get-Item -LiteralPath $recentFile).LastWriteTime = $now.AddSeconds(-5)
  (Get-Item -LiteralPath $staleSecFile).LastWriteTime = $now.AddSeconds(-45)
  (Get-Item -LiteralPath $protectedCacheFile).LastWriteTime = $now.AddHours(-2)
  (Get-Item -LiteralPath $protectedMetaFile).LastWriteTime = $now.AddHours(-2)
  (Get-Item -LiteralPath $protectedZip).LastWriteTime = $now.AddSeconds(-1)
  (Get-Item -LiteralPath $onlyProtectedZip).LastWriteTime = $now.AddHours(-3)

  # 1) 5 秒前写入必须拒删（不抛出异常则失败）
  $rejected = $false
  try {
    $null = & pwsh -NoProfile -File $cleanScript -Remove $recentTarget -ScanRoots @($fixtureRoot) 2>&1
    if ($LASTEXITCODE -ne 0) { $rejected = $true }
  } catch {
    $rejected = $true
  }
  if (-not $rejected) {
    throw '断言失败：最近 5 秒写入的 target 未被拒删'
  }
  if (-not (Test-Path -LiteralPath $recentFile)) {
    throw '断言失败：拒删后文件不应丢失'
  }

  # 2) 45 秒前写入必须允许回收（验证 30 秒而非 30 分钟单位）
  $out45 = & pwsh -NoProfile -File $cleanScript -Remove $staleSecTarget -ScanRoots @($fixtureRoot) 2>&1 | Out-String
  if ($LASTEXITCODE -ne 0) {
    throw "断言失败：45 秒前写入的 target 应允许删除（exit=$LASTEXITCODE）：$out45"
  }
  if (Test-Path -LiteralPath $staleSecTarget) {
    throw '断言失败：无受保护子目录的 45 秒前 target 应已删除'
  }

  # 3) 受保护目录 preview-evidence 即使文件是 1 秒前写入，-RemoveStale 仍应清理过期 debug 且绝不删 preview-evidence
  $outStale = & pwsh -NoProfile -File $cleanScript -RemoveStale -StaleMinutes 60 -ScanRoots @($fixtureRoot) 2>&1 | Out-String
  if ($LASTEXITCODE -ne 0) {
    throw "断言失败：-RemoveStale 失败（exit=$LASTEXITCODE）：$outStale"
  }
  if (Test-Path -LiteralPath $protectedCacheFile) {
    throw '断言失败：2 小时前的 debug 构建缓存应被 -RemoveStale 清理'
  }
  if (Test-Path -LiteralPath $protectedMetaFile) {
    throw '断言失败：2 小时前的 .rustc_info.json 应被 -RemoveStale 清理'
  }
  if (-not (Test-Path -LiteralPath $protectedZip) -or ([IO.File]::ReadAllText($protectedZip) -ne 'keep-r4-zip')) {
    throw '断言失败：preview-evidence 必须完整保留'
  }

  # 4) 仅剩受保护目录时不误删且 -List/-Remove 正常退出 0
  $outOnly = & pwsh -NoProfile -File $cleanScript -Remove $onlyProtectedTarget -ScanRoots @($fixtureRoot) 2>&1 | Out-String
  if ($LASTEXITCODE -ne 0) {
    throw "断言失败：仅含受保护目录执行 -Remove 失败（exit=$LASTEXITCODE）：$outOnly"
  }
  if (-not (Test-Path -LiteralPath $onlyProtectedZip) -or ([IO.File]::ReadAllText($onlyProtectedZip) -ne 'keep-only-r4')) {
    throw '断言失败：仅剩受保护目录的 preview-evidence 必须完整保留'
  }

  Write-Host '✓ clean-targets.ps1 秒级静置检查与 preview-evidence 保护回归全部通过' -ForegroundColor Green
  exit 0
} finally {
  if (Test-Path -LiteralPath $fixtureRoot) {
    Remove-Item -LiteralPath $fixtureRoot -Recurse -Force -ErrorAction SilentlyContinue
  }
}
