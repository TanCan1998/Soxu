#!/usr/bin/env pwsh
<#
.SYNOPSIS
  静态兜底：防止在持有全局事件顺序锁的事务闭包里再去取域锁（ABBA 死锁陷阱）。

.DESCRIPTION
  `#322` R2 发现的真死锁形态：
    - 事务路径：持 `order`（DomainEventBus 的顺序锁）后调用 `active_runs_for_workspace`
      / `live_sessions_for_workspace`，内部再取 `run.lifecycle`；
    - 事件路径：脚本线程持 `lifecycle` 时发事件 → `emit` → 取 `order`。
  两条路径反向取锁 → 永久互等。

  本脚本只做**单条兜底**（不是替代动态超时用例）：扫描 `soxu-daemon` 源码，若
  `registry_transaction` / `DomainEventBus::emit` 闭包体内出现已知的域锁获取点，则失败。

  动态用例仍是主判据（`concurrent_*_completes_within_5s` 形态），此脚本只防回归漏写。

.EXAMPLE
  pwsh -NoProfile -File scripts/check-lock-order.ps1
  pwsh -NoProfile -File scripts/check-lock-order.ps1 -Root crates/soxu-daemon/src
#>
[CmdletBinding()]
param(
  [string]$Root = 'crates/soxu-daemon/src',
  [switch]$Json
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

# 已知会在内部取域锁的调用点（新增同类探针请加到这里，并写明它取哪把锁）。
$domainProbes = @(
  @{ Pattern = 'active_runs_for_workspace'; Lock = 'run.lifecycle' },
  @{ Pattern = 'live_sessions_for_workspace'; Lock = 'session/registry' },
  @{ Pattern = '\.lifecycle\.lock\('; Lock = 'run.lifecycle' }
)

# 事务/顺序锁的入口标记：出现后到函数体结束视为「持锁区间」。
$criticalEntry = @(
  'registry_transaction',
  'DomainEventBus::emit',
  'fn emit\('
)

if (-not (Test-Path -LiteralPath $Root)) {
  throw "扫描根目录不存在：$Root"
}

$files = Get-ChildItem -LiteralPath $Root -Recurse -File -Filter *.rs
$findings = [System.Collections.Generic.List[object]]::new()

foreach ($file in $files) {
  $lines = Get-Content -LiteralPath $file.FullName -Encoding utf8
  # 测试模块不算：它们在隔离库/夹具上跑，不参与生产锁序。
  $testsAt = -1
  for ($k = 0; $k -lt $lines.Count; $k++) {
    if ($lines[$k] -match '^\s*(#\[cfg\(test\)\]\s*)?mod tests\b' ) { $testsAt = $k; break }
  }
  for ($i = 0; $i -lt $lines.Count; $i++) {
    if ($testsAt -ge 0 -and $i -ge $testsAt) { break }
    $line = $lines[$i]
    $entryHit = $null
    foreach ($entry in $criticalEntry) {
      if ($line -match $entry) { $entryHit = $entry; break }
    }
    if (-not $entryHit) { continue }

    # 从入口往后看 60 行（闭包体量级），遇到明显的作用域收缩（连续空行 + 新 fn）为止。
    $limit = [Math]::Min($i + 60, $lines.Count - 1)
    for ($j = $i + 1; $j -le $limit; $j++) {
      if ($testsAt -ge 0 -and $j -ge $testsAt) { break }
      $inner = $lines[$j]
      if ($inner -match '^\s*#\[cfg\(test\)\]') { break }
      foreach ($probe in $domainProbes) {
        if ($inner -match $probe.Pattern) {
          $findings.Add([pscustomobject]@{
              File    = $file.FullName
              Line    = $j + 1
              Entry   = $entryHit
              Probe   = $probe.Pattern
              Lock    = $probe.Lock
              Snippet = $inner.Trim()
            })
        }
      }
    }
  }
}

if ($Json) {
  $findings | ConvertTo-Json -Depth 4
} else {
  if ($findings.Count -eq 0) {
    Write-Host '[lock-order] 未发现「持 order 锁再取域锁」的静态形态' -ForegroundColor Green
  } else {
    Write-Host ("[lock-order] 发现 {0} 处可疑 ABBA 形态（动态用例仍是主判据）：" -f $findings.Count) -ForegroundColor Yellow
    foreach ($f in $findings) {
      Write-Host ("  {0}:{1}  入口={2}  取锁={3}（{4}）" -f $f.File, $f.Line, $f.Entry, $f.Probe, $f.Lock)
      Write-Host ("      {0}" -f $f.Snippet) -ForegroundColor DarkGray
    }
    Write-Host '  修法：把域探针采集移到事务/顺序锁之外，或为两条路径统一锁序并写进注释。' -ForegroundColor Yellow
  }
}

if ($findings.Count -gt 0) { exit 1 }
exit 0
