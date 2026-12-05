#!/usr/bin/env pwsh
<#
.SYNOPSIS
  盘点并安全回收 Cargo `target` 缓存（本机磁盘紧张，尤其 F 盘）。

.DESCRIPTION
  按「哪些 target 还有人在用」给出清单，再逐个安全删除：

  - 默认 `-List`：只盘点，不删；
  - `-Remove <path>`：删除指定 target 的可清理构建缓存，删除前做三道检查：
    1. 当前没有任何 `cargo` / `rustc` 进程（保守：宁可让你等，也不误删他人构建）；
    2. 目标路径在允许根内（`D:/soxu-build/**`、`<worktree>/target`、主检出 `target`）；
    3. 目标（非受保护子项）30 秒内没有文件写入（防「刚启动的构建还没来得及起 rustc」）。
  - `-RemoveStale`：删除所有「可清理内容不在最近 N 分钟内写入」且满足上述检查的 target（默认 N=60）。

  受保护目录规约：默认保护 `<target>/preview-evidence` 等目录，若目标下存在受保护子目录，
  仅清理其余非受保护子项，绝不整目录递归误删受保护目录。

  设计取舍：**不做智能归属推断**（哪个 target 属于哪个代理容易误判），改为「只要有可能在用就拒绝」，
  让主控显式指定路径。

.EXAMPLE
  pwsh -NoProfile -File scripts/clean-targets.ps1
  pwsh -NoProfile -File scripts/clean-targets.ps1 -Remove F:/AI/paseo/worktrees/19r49pwc/feat-1/target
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
  [string[]]$ProtectedSubdirs = @('preview-evidence'),
  [switch]$Json
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

function Test-IsProtectedName([string]$Name) {
  return ($ProtectedSubdirs -contains $Name)
}

function Get-ProtectedChildren([string]$Path) {
  $entries = @(Get-ChildItem -LiteralPath $Path -Directory -Force -ErrorAction SilentlyContinue)
  return @($entries | Where-Object { Test-IsProtectedName $_.Name })
}

function Get-CleanableTopEntries([string]$Path) {
  $entries = @(Get-ChildItem -LiteralPath $Path -Force -ErrorAction SilentlyContinue)
  return @($entries | Where-Object { -not ($_.PSIsContainer -and (Test-IsProtectedName $_.Name)) })
}

function Get-CleanableFiles([string]$Path) {
  $files = [System.Collections.Generic.List[object]]::new()
  foreach ($entry in Get-CleanableTopEntries $Path) {
    if ($entry.PSIsContainer) {
      foreach ($f in Get-ChildItem -LiteralPath $entry.FullName -Recurse -File -Force -ErrorAction SilentlyContinue) {
        $files.Add($f)
      }
    } else {
      $files.Add($entry)
    }
  }
  return $files
}

function Get-TargetDirs {
  $found = [System.Collections.Generic.List[object]]::new()
  foreach ($root in $ScanRoots) {
    if (-not (Test-Path -LiteralPath $root)) { continue }
    # 根目录本身可能是 target（主检出或单路径夹具）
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
  $files = @(Get-CleanableFiles $Path)
  $bytes = [int64]0
  if ($files.Count -gt 0) {
    $sum = ($files | Measure-Object -Property Length -Sum).Sum
    if ($null -ne $sum) { $bytes = [int64]$sum }
  }
  return [pscustomobject]@{ Bytes = $bytes; GiB = [math]::Round($bytes / 1GB, 1) }
}

function Test-NoBuildRunning {
  $cargo = @(Get-Process -Name cargo, rustc -ErrorAction SilentlyContinue)
  return ($cargo.Count -eq 0)
}

function Test-AllowedPath([string]$Path) {
  $full = [IO.Path]::GetFullPath($Path).Replace('\', '/').TrimEnd('/')
  foreach ($root in $ScanRoots) {
    if ([string]::IsNullOrWhiteSpace($root)) { continue }
    $r = [IO.Path]::GetFullPath($root).Replace('\', '/').TrimEnd('/')
    if ($full -eq $r -or $full.StartsWith("$r/")) {
      if ((Split-Path -Leaf $full) -eq 'target' -or $full -like '*/soxu-build/*') { return $true }
    }
  }
  return $false
}

function Test-IdleSeconds([string]$Path, [int]$Seconds) {
  $latest = Get-CleanableFiles $Path |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $latest) { return $true }
  return (((Get-Date) - $latest.LastWriteTime).TotalSeconds -ge $Seconds)
}

function Remove-Target([string]$Path) {
  $size = Get-DirSize $Path
  if (-not (Test-AllowedPath $Path)) { throw "拒绝删除：路径不在允许根内（$Path）" }
  if (-not (Test-NoBuildRunning)) { throw '拒绝删除：当前有 cargo/rustc 进程，稍后再试' }
  if (-not (Test-IdleSeconds $Path 30)) { throw "拒绝删除：$Path 在最近 30 秒内仍有写入" }

  $protected = @(Get-ProtectedChildren $Path)
  if ($protected.Count -gt 0) {
    $cleanables = @(Get-CleanableTopEntries $Path)
    foreach ($item in $cleanables) {
      Remove-Item -LiteralPath $item.FullName -Recurse -Force
    }
    return [pscustomobject]@{
      Bytes     = $size.Bytes
      GiB       = $size.GiB
      Preserved = @($protected | ForEach-Object { $_.Name })
    }
  }

  Remove-Item -LiteralPath $Path -Recurse -Force
  return [pscustomobject]@{
    Bytes     = $size.Bytes
    GiB       = $size.GiB
    Preserved = @()
  }
}

$targets = @(Get-TargetDirs)
$rows = foreach ($t in $targets) {
  $size = Get-DirSize $t.FullName
  $cleanables = @(Get-CleanableTopEntries $t.FullName)
  $protected = @(Get-ProtectedChildren $t.FullName)
  $latest = Get-CleanableFiles $t.FullName |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  [pscustomobject]@{
    Path         = $t.FullName
    GiB          = $size.GiB
    Bytes        = $size.Bytes
    LastWrite    = if ($latest) { $latest.LastWriteTime } else { $null }
    IdleMin      = if ($latest) { [math]::Round(((Get-Date) - $latest.LastWriteTime).TotalMinutes, 0) } else { 0 }
    HasCleanable = ($cleanables.Count -gt 0)
    Protected    = @($protected | ForEach-Object { $_.Name })
  }
}

if ($PSCmdlet.ParameterSetName -eq 'List' -or $Json) {
  if ($Json) { $rows | ConvertTo-Json -Depth 4; exit 0 }
  Write-Host ("== Cargo target 盘点（{0} 个，可清理 {1:N1} GiB）==" -f $rows.Count, (($rows | Measure-Object GiB -Sum).Sum)) -ForegroundColor Cyan
  $rows | Sort-Object GiB -Descending | ForEach-Object {
    $note = if ($_.Protected.Count -gt 0) { " [保护: $($_.Protected -join ', ')]" } else { '' }
    Write-Host ("  {0,-70} {1,6:N1} GiB  最近写入 {2} 分钟前{3}" -f $_.Path, $_.GiB, $_.IdleMin, $note)
  }
  Write-Host ''
  Write-Host '删除示例：pwsh -NoProfile -File scripts/clean-targets.ps1 -Remove <path>' -ForegroundColor DarkGray
  exit 0
}

if ($PSCmdlet.ParameterSetName -eq 'Remove') {
  $freed = Remove-Target $Remove
  if ($freed.Preserved.Count -gt 0) {
    Write-Host ("已清理 {0} 的构建缓存（释放 {1:N1} GiB，已保留受保护目录：{2}）" -f $Remove, $freed.GiB, ($freed.Preserved -join ', ')) -ForegroundColor Green
  } else {
    Write-Host ("已删除 {0}（释放 {1:N1} GiB）" -f $Remove, $freed.GiB) -ForegroundColor Green
  }
  exit 0
}

if ($PSCmdlet.ParameterSetName -eq 'Stale') {
  $stale = @($rows | Where-Object { $_.HasCleanable -and ($null -eq $_.LastWrite -or $_.IdleMin -ge $StaleMinutes) })
  if ($stale.Count -eq 0) { Write-Host "没有超过 $StaleMinutes 分钟未写入的可清理 target" -ForegroundColor Green; exit 0 }
  if (-not (Test-NoBuildRunning)) { Write-Host '当前有 cargo/rustc 进程，拒绝批量删除' -ForegroundColor Yellow; exit 2 }
  $total = 0
  foreach ($s in $stale) {
    try {
      $freed = Remove-Target $s.Path
      $total += $freed.GiB
      if ($freed.Preserved.Count -gt 0) {
        Write-Host ("已清理 {0} 构建缓存（{1:N1} GiB，已保留：{2}）" -f $s.Path, $freed.GiB, ($freed.Preserved -join ', ')) -ForegroundColor Green
      } else {
        Write-Host ("已删除 {0}（{1:N1} GiB）" -f $s.Path, $freed.GiB) -ForegroundColor Green
      }
    } catch {
      Write-Host ("跳过 {0}：{1}" -f $s.Path, $_.Exception.Message) -ForegroundColor Yellow
    }
  }
  Write-Host ("合计释放 {0:N1} GiB" -f $total) -ForegroundColor Cyan
  exit 0
}
