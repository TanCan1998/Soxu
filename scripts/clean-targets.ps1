#!/usr/bin/env pwsh
<#
.SYNOPSIS
  盘点并安全回收 Cargo `target` 缓存（本机磁盘紧张，尤其 F 盘）。

.DESCRIPTION
  按「哪些 target 还有人在用」给出清单，再逐个安全删除：

  - 默认 `-List`：只盘点，不删；
  - `-Remove <path>`：删除指定 target，删除前做三道检查：
    1. 当前没有任何 `cargo` / `rustc` 进程（保守：宁可让你等，也不误删他人构建）；
    2. 目标路径在允许根内（`D:/soxu-build/**`、`<worktree>/target`、主检出 `target`）；
    3. 目标 30 秒内没有文件写入（防「刚启动的构建还没来得及起 rustc」）。
  - `-RemoveStale`：删除所有「不在最近 N 分钟内写入」且满足上述检查的 target（默认 N=60）。

  设计取舍：**不做智能归属推断**（哪个 target 属于哪个代理容易误判），改为「只要有可能在用就拒绝」，
  让主控显式指定路径。

.EXAMPLE
  pwsh -NoProfile -File scripts/clean-targets.ps1
  pwsh -NoProfile -File scripts/clean-targets.ps1 -Remove D:/soxu-build/322-diff-contract-e3af5b8
  pwsh -NoProfile -File scripts/clean-targets.ps1 -RemoveStale -StaleMinutes 60
#>
[CmdletBinding(DefaultParameterSetName = 'List')]
param(
  [Parameter(ParameterSetName = 'Remove', Mandatory = $true)]
  [string]$Remove,
  [Parameter(ParameterSetName = 'Stale')]
  [switch]$RemoveStale,
  [int]$StaleMinutes = 60,
  [string[]]$ScanRoots = @('D:/soxu-build', 'F:/AI/paseo/worktrees', 'F:/workplace/Paseo/work/Soxu'),
  [switch]$Json
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

function Get-TargetDirs {
  $found = [System.Collections.Generic.List[object]]::new()
  foreach ($root in $ScanRoots) {
    if (-not (Test-Path -LiteralPath $root)) { continue }
    # 根目录本身可能是 target（主检出）
    if ((Split-Path -Leaf $root) -eq 'target') {
      $found.Add((Get-Item -LiteralPath $root)); continue
    }
    # `D:/soxu-build/**` 下每个子目录就是一个独立构建缓存（不叫 target）
    if ($root -like '*soxu-build*') {
      foreach ($dir in Get-ChildItem -LiteralPath $root -Directory -ErrorAction SilentlyContinue) { $found.Add($dir) }
      continue
    }
    foreach ($dir in Get-ChildItem -LiteralPath $root -Directory -Recurse -Depth 2 -ErrorAction SilentlyContinue) {
      if ($dir.Name -ne 'target') { continue }
      $found.Add($dir)
    }
  }
  return $found
}

function Get-DirSize([string]$Path) {
  $sum = (Get-ChildItem -LiteralPath $Path -Recurse -File -Force -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum)
  return [pscustomobject]@{ Bytes = [int64]($sum.Sum); GiB = [math]::Round($sum.Sum / 1GB, 1) }
}

function Test-NoBuildRunning {
  $cargo = @(Get-Process -Name cargo, rustc -ErrorAction SilentlyContinue)
  return ($cargo.Count -eq 0)
}

function Test-AllowedPath([string]$Path) {
  $full = [IO.Path]::GetFullPath($Path).Replace('\', '/').TrimEnd('/')
  foreach ($root in $ScanRoots) {
    $r = [IO.Path]::GetFullPath($root).Replace('\', '/').TrimEnd('/')
    if ($full -eq $r -or $full.StartsWith("$r/")) {
      if ((Split-Path -Leaf $full) -eq 'target' -or $full -like '*/soxu-build/*') { return $true }
    }
  }
  return $false
}

function Test-Idle([string]$Path, [int]$Minutes) {
  $latest = Get-ChildItem -LiteralPath $Path -Recurse -File -Force -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $latest) { return $true }
  return (((Get-Date) - $latest.LastWriteTime).TotalMinutes -ge $Minutes)
}

function Remove-Target([string]$Path) {
  $size = Get-DirSize $Path
  if (-not (Test-AllowedPath $Path)) { throw "拒绝删除：路径不在允许根内（$Path）" }
  if (-not (Test-NoBuildRunning)) { throw '拒绝删除：当前有 cargo/rustc 进程，稍后再试' }
  if (-not (Test-Idle $Path 30)) { throw "拒绝删除：$Path 在最近 30 秒内仍有写入" }
  Remove-Item -LiteralPath $Path -Recurse -Force
  return $size
}

$targets = @(Get-TargetDirs)
$rows = foreach ($t in $targets) {
  $size = Get-DirSize $t.FullName
  $latest = Get-ChildItem -LiteralPath $t.FullName -Recurse -File -Force -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  [pscustomobject]@{
    Path     = $t.FullName
    GiB      = $size.GiB
    LastWrite = if ($latest) { $latest.LastWriteTime } else { $null }
    IdleMin  = if ($latest) { [math]::Round(((Get-Date) - $latest.LastWriteTime).TotalMinutes, 0) } else { $null }
  }
}

if ($PSCmdlet.ParameterSetName -eq 'List' -or $Json) {
  if ($Json) { $rows | ConvertTo-Json -Depth 4; exit 0 }
  Write-Host ("== Cargo target 盘点（{0} 个，合计 {1:N1} GiB）==" -f $rows.Count, (($rows | Measure-Object GiB -Sum).Sum)) -ForegroundColor Cyan
  $rows | Sort-Object GiB -Descending | ForEach-Object {
    Write-Host ("  {0,-70} {1,6:N1} GiB  最近写入 {2} 分钟前" -f $_.Path, $_.GiB, $_.IdleMin)
  }
  Write-Host ''
  Write-Host '删除示例：pwsh -NoProfile -File scripts/clean-targets.ps1 -Remove <path>' -ForegroundColor DarkGray
  exit 0
}

if ($PSCmdlet.ParameterSetName -eq 'Remove') {
  $freed = Remove-Target $Remove
  Write-Host ("已删除 {0}（释放 {1:N1} GiB）" -f $Remove, $freed.GiB) -ForegroundColor Green
  exit 0
}

if ($PSCmdlet.ParameterSetName -eq 'Stale') {
  $stale = @($rows | Where-Object { $_.IdleMin -ge $StaleMinutes })
  if ($stale.Count -eq 0) { Write-Host "没有超过 $StaleMinutes 分钟未写入的 target" -ForegroundColor Green; exit 0 }
  if (-not (Test-NoBuildRunning)) { Write-Host '当前有 cargo/rustc 进程，拒绝批量删除' -ForegroundColor Yellow; exit 2 }
  $total = 0
  foreach ($s in $stale) {
    try {
      $freed = Remove-Target $s.Path
      $total += $freed.GiB
      Write-Host ("已删除 {0}（{1:N1} GiB）" -f $s.Path, $freed.GiB) -ForegroundColor Green
    } catch {
      Write-Host ("跳过 {0}：{1}" -f $s.Path, $_.Exception.Message) -ForegroundColor Yellow
    }
  }
  Write-Host ("合计释放 {0:N1} GiB" -f $total) -ForegroundColor Cyan
  exit 0
}
