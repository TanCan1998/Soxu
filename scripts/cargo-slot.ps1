#!/usr/bin/env pwsh
<#
.SYNOPSIS
  Soxu 跨代理 cargo 构建槽位（2 槽 × jobs=2，总编译并发仍 <= 4）。

.DESCRIPTION
  并行代理共享本机时，简单互斥锁会让一路全程空等。本脚本提供两个槽位：
  任一路最多占用 1 个槽，并在槽内用 `--jobs 2`；两路同时构建时总 rustc 仍是 4，
  CPU 上限不变，但两路都能推进。

  槽位用「目录创建」做原子占位（文件占位有竞态）。占位目录名内含 PID 与时间：
  当 `pid` 与 `slot_pid` 均记录且两进程都已退出、目录稳定超过 30 秒时立即回收；
  仅在无法读到任何 PID 时才沿用 40 分钟兑底。

.EXAMPLE
  # 方案 A：包住单条命令
  pwsh -NoProfile -File scripts/cargo-slot.ps1 -Command "cargo clippy -p soxu-desktop --all-targets --locked -- -D warnings"

  # 方案 B：在脚本里手动获取/释放
  $slot = pwsh -NoProfile -File scripts/cargo-slot.ps1 -Acquire
  try { cargo test -p soxu-desktop --locked --jobs 2 } finally { pwsh -NoProfile -File scripts/cargo-slot.ps1 -Release $slot }
#>
[CmdletBinding(DefaultParameterSetName = 'Run')]
param(
  [Parameter(ParameterSetName = 'Run', Mandatory = $true)]
  [string]$Command,
  [Parameter(ParameterSetName = 'Acquire')]
  [switch]$Acquire,
  # 属主进程 PID：槽位归属的真实持有者（如 check-all.ps1 自身）。
  # 缺省用当前进程 PID；`-Acquire` 由父脚本调用时必须显式传入，否则记录的是瞬时子进程 PID，
  # 子进程退出后会被误判为僵尸槽而释放**在用**槽位。
  [int]$OwnerPid = 0,
  [Parameter(ParameterSetName = 'Release', Mandatory = $true)]
  [string]$Release,
  [Parameter(ParameterSetName = 'Status')]
  [switch]$Status,
  [switch]$Quiet,
  [int]$MaxWaitSeconds = 1800,
  [int]$PollSeconds = 10,
  # 双 PID 均已退出时，占位目录超过该秒数即可安全回收（任务书 #353 E3）。
  [int]$DeadSlotSeconds = 30,
  # 无法读到任何 PID 时的保守兑底（旧槽位 / 手工创建目录）。
  [int]$StaleMinutes = 40,
  [string]$Root = (Join-Path $env:TEMP 'soxu-build-slots')
)

$ErrorActionPreference = 'Stop'

function Read-PidFile([string]$Path) {
  if (-not (Test-Path -LiteralPath $Path)) { return $null }
  $raw = Get-Content -LiteralPath $Path -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($raw -and ($raw -as [int])) { return [int]$raw }
  return $null
}

function Test-ProcessAlive($ProcessId) {
  if ($null -eq $ProcessId) { return $false }
  return [bool](Get-Process -Id ([int]$ProcessId) -ErrorAction SilentlyContinue)
}

function Clear-ZombieSlots {
  if (-not (Test-Path -LiteralPath $Root)) { return }
  foreach ($dir in Get-ChildItem -LiteralPath $Root -Directory -ErrorAction SilentlyContinue) {
    $age = (Get-Date) - $dir.LastWriteTime
    # `pid` 记录属主（如 check-all.ps1），`slot_pid` 记录占位脚本自身。
    $ownerPid = Read-PidFile (Join-Path $dir.FullName 'pid')
    $slotPid = Read-PidFile (Join-Path $dir.FullName 'slot_pid')
    $ownerAlive = Test-ProcessAlive $ownerPid
    $slotAlive = Test-ProcessAlive $slotPid
    $bothDead = ($null -ne $ownerPid) -and ($null -ne $slotPid) -and (-not $ownerAlive) -and (-not $slotAlive)
    # 快路径：两个 PID 均可读且都已退出，目录已稳定 30 秒以上——立即回收，不再白等 40 分钟。
    $fastReclaim = $bothDead -and $age.TotalSeconds -gt $DeadSlotSeconds
    # 慢路径：读不到任何 PID（旧槽位 / 手工目录）或单个 PID 已退出时，仍按 40 分钟兑底。
    $slowReclaim = (-not $ownerAlive) -and (-not $slotAlive) -and $age.TotalMinutes -gt $StaleMinutes
    if ($fastReclaim -or $slowReclaim) {
      Remove-Item -LiteralPath $dir.FullName -Recurse -Force -ErrorAction SilentlyContinue
      Write-Host "[cargo-slot] 回收僵尸槽 $($dir.Name)" -ForegroundColor DarkYellow
    }
  }
}

function Show-Slots {
  if (-not (Test-Path -LiteralPath $Root)) { Write-Host '[cargo-slot] 无槽位目录（空闲）'; return }
  $held = @(Get-ChildItem -LiteralPath $Root -Directory -ErrorAction SilentlyContinue)
  Write-Host ("[cargo-slot] 已占用 {0}/2：{1}" -f $held.Count, (($held | ForEach-Object { $_.Name }) -join ', '))
}

function Acquire-Slot {
  if (-not (Test-Path -LiteralPath $Root)) { New-Item -ItemType Directory -Path $Root -Force | Out-Null }
  $deadline = (Get-Date).AddSeconds($MaxWaitSeconds)
  while ($true) {
    Clear-ZombieSlots
    foreach ($n in 1..2) {
      $path = Join-Path $Root "slot$n"
      try {
        New-Item -ItemType Directory -Path $path -ErrorAction Stop | Out-Null
        $owner = if ($OwnerPid -gt 0) { $OwnerPid } else { $PID }
        Set-Content -LiteralPath (Join-Path $path 'pid') -Value $owner -Encoding ascii
        Set-Content -LiteralPath (Join-Path $path 'slot_pid') -Value $PID -Encoding ascii
        Set-Content -LiteralPath (Join-Path $path 'since') -Value (Get-Date).ToString('o') -Encoding ascii
        if (-not $Quiet) { Write-Host "[cargo-slot] 获得 slot$n（jobs=2）" -ForegroundColor DarkGray }
        return $path
      } catch { }
    }
    if ((Get-Date) -gt $deadline) { throw "[cargo-slot] 等待槽位超时（${MaxWaitSeconds}s）；请确认没有僵尸构建，或报主控" }
    Start-Sleep -Seconds $PollSeconds
  }
}

function Release-Slot([string]$Path) {
  if ([string]::IsNullOrWhiteSpace($Path)) { return }
  # 允许把 `-Acquire` 的整段输出（可能含横幅）直接传回来：取最后一行非空内容作为路径。
  $candidate = ($Path -split "`n" | ForEach-Object { $_.Trim() } | Where-Object { $_ } | Select-Object -Last 1)
  if ($candidate -and (Test-Path -LiteralPath $candidate)) { $Path = $candidate }
  if (Test-Path -LiteralPath $Path) {
    Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
    if (-not $Quiet) { Write-Host "[cargo-slot] 释放 $(Split-Path -Leaf $Path)" -ForegroundColor DarkGray }
  }
}

$setName = $PSCmdlet.ParameterSetName

if ($setName -eq 'Status') { Show-Slots; exit 0 }
if ($setName -eq 'Acquire') { Acquire-Slot | Write-Output | Select-Object -Last 1; exit 0 }
if ($setName -eq 'Release') { Release-Slot $Release; exit 0 }

$slotPath = Acquire-Slot
try {
  Write-Host "[cargo-slot] 执行：$Command" -ForegroundColor DarkGray
  & pwsh -NoProfile -Command $Command
  exit $LASTEXITCODE
} finally {
  Release-Slot $slotPath
}
