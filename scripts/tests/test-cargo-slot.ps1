#!/usr/bin/env pwsh
<#
.SYNOPSIS
  `scripts/cargo-slot.ps1` 30 秒死槽快速回收回归（#353 E3）。

.DESCRIPTION
  用临时槽位根验证四种场景：
    A. 双 PID 均可读且都已退出、目录稳定 > 30s —— 立即回收（不等 40 分钟）；
    B. 双 PID 指向存活进程 —— 绝不被回收；
    C. 死槽但目录年龄 < 30s —— 保持 40 分钟兜底，不提前回收；
    D. 完全读不到 PID 的 41 分钟旧目录 —— 仍由 40 分钟兜底回收。
  夹具仅落在系统临时目录，绝不污染真实构建槽位。
#>
$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$slotScript = Join-Path (Split-Path -Parent $PSScriptRoot) "cargo-slot.ps1"
if (-not (Test-Path -LiteralPath $slotScript)) {
  Write-Error "缺少被测脚本: $slotScript"
  exit 1
}

$failures = [System.Collections.Generic.List[string]]::new()
$fixtureRoots = [System.Collections.Generic.List[string]]::new()

function New-FixtureRoot {
  $root = Join-Path ([System.IO.Path]::GetTempPath()) ("soxu-slots-" + [guid]::NewGuid().ToString("N"))
  New-Item -ItemType Directory -Path $root -Force | Out-Null
  $fixtureRoots.Add($root)
  return $root
}

function New-SlotDir([string]$root, [string]$name, [int]$ageSeconds, $ownerPid, $slotPid) {
  $dir = Join-Path $root $name
  New-Item -ItemType Directory -Path $dir -Force | Out-Null
  if ($null -ne $ownerPid) { Set-Content -LiteralPath (Join-Path $dir 'pid') -Value $ownerPid -Encoding ascii }
  if ($null -ne $slotPid) { Set-Content -LiteralPath (Join-Path $dir 'slot_pid') -Value $slotPid -Encoding ascii }
  Set-Content -LiteralPath (Join-Path $dir 'since') -Value (Get-Date).ToString('o') -Encoding ascii
  (Get-Item -LiteralPath $dir).LastWriteTime = (Get-Date).AddSeconds(-$ageSeconds)
  return $dir
}

function Invoke-Acquire([string]$root) {
  $cliArgs = @("-NoProfile", "-File", $slotScript, "-Acquire", "-Quiet", "-OwnerPid", $PID, "-Root", $root, "-DeadSlotSeconds", "30", "-PollSeconds", "1", "-MaxWaitSeconds", "15")
  $output = & pwsh @cliArgs 2>&1
  $lines = @($output | ForEach-Object { ([string]$_).Trim() } | Where-Object { $_ })
  $path = if ($lines.Count -gt 0) { $lines[-1] } else { "" }
  return [pscustomobject]@{ Text = ($output | Out-String); Path = $path; Leaf = (Split-Path -Leaf $path) }
}

function Invoke-Release([string]$root, [string]$path) {
  if ([string]::IsNullOrWhiteSpace($path)) { return }
  & pwsh -NoProfile -File $slotScript -Release $path -Quiet -Root $root *> $null
}

function Assert-True([string]$name, [bool]$condition, [string]$detail) {
  if (-not $condition) { $failures.Add("$name：$detail") }
}

try {
  # 存活进程与确定不存在的 PID（避开系统可能复用的低号段）。
  $deadPid = 999999
  $deadPid2 = 999998

  # A. 双 PID 已退出 + 45s → 立即回收。
  $rootA = New-FixtureRoot
  New-SlotDir $rootA "slot1" 45 $deadPid $deadPid2 | Out-Null
  $a = Invoke-Acquire $rootA
  Assert-True "A 快速回收" ($a.Text.Contains("回收僵尸槽")) "应输出回收提示，实际：$($a.Text)"
  Assert-True "A 槽位复用" ($a.Leaf -eq "slot1") "应复用 slot1，实际：$($a.Leaf)"
  Invoke-Release $rootA $a.Path

  # B. 双 PID 均存活 → 不得回收，必须改用 slot2。
  $rootB = New-FixtureRoot
  New-SlotDir $rootB "slot1" 45 $PID $PID | Out-Null
  $b = Invoke-Acquire $rootB
  Assert-True "B 存活槽保留" (-not $b.Text.Contains("回收僵尸槽")) "存活槽被误回收：$($b.Text)"
  Assert-True "B 改用 slot2" ($b.Leaf -eq "slot2") "应占用 slot2，实际：$($b.Leaf)"
  Invoke-Release $rootB $b.Path

  # C. 双 PID 已退出但目录仅 10s → 不提前回收，必须改用 slot2。
  $rootC = New-FixtureRoot
  New-SlotDir $rootC "slot1" 10 $deadPid $deadPid2 | Out-Null
  $c = Invoke-Acquire $rootC
  Assert-True "C 年轻死槽不回收" (-not $c.Text.Contains("回收僵尸槽")) "30s 内死槽被提前回收：$($c.Text)"
  Assert-True "C 改用 slot2" ($c.Leaf -eq "slot2") "应占用 slot2，实际：$($c.Leaf)"
  Invoke-Release $rootC $c.Path

  # D. 无任何 PID 的 41 分钟旧目录 → 40 分钟兜底回收。
  $rootD = New-FixtureRoot
  New-SlotDir $rootD "slot1" 2460 $null $null | Out-Null
  $d = Invoke-Acquire $rootD
  Assert-True "D 兜底回收" ($d.Text.Contains("回收僵尸槽")) "41 分钟无 PID 旧目录应被兜底回收：$($d.Text)"
  Assert-True "D 槽位复用" ($d.Leaf -eq "slot1") "应复用 slot1，实际：$($d.Leaf)"
  Invoke-Release $rootD $d.Path
} finally {
  foreach ($root in $fixtureRoots) {
    if (Test-Path -LiteralPath $root) {
      Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
    }
  }
}

if ($failures.Count -gt 0) {
  Write-Host "[cargo-slot-test] FAIL：$($failures.Count) 项断言未通过" -ForegroundColor Red
  foreach ($failure in $failures) { Write-Host "  - $failure" -ForegroundColor Red }
  exit 1
}

Write-Host "[cargo-slot-test] PASS：快速回收 / 存活保留 / 30s 保护窗 / 40 分钟兜底 四项场景全绿" -ForegroundColor Green
exit 0
