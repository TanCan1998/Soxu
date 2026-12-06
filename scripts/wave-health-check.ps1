#!/usr/bin/env pwsh
<#
.SYNOPSIS
  Soxu 低上下文巡检采集器（#353 E4）：单次输出机读 JSON。

.DESCRIPTION
  只读汇总以下事实，供主控巡检直接消费，避免多轮命令把上下文灌满：
    - Paseo 活跃代理列表与数量（`paseo-ctl.ps1 ls --json`，失败时降级为 ok=false）；
    - 本机 cargo / rustc 进程数量（CPU 受控巡检用）；
    - 构建槽位占用（目录占位统计，2 槽制）；
    - 指定盘符（默认 F:）可用容量与使用率。
  不启动/停止任何进程，不写任何文件，不修改槽位目录。

.PARAMETER SlotsRoot
  构建槽位根目录，默认与 `scripts/cargo-slot.ps1` 一致（`$env:TEMP\soxu-build-slots`）。

.PARAMETER DriveLetter
  磁盘巡检盘符，默认 F（Soxu 构建缓存盘）。

.PARAMETER SkipPaseo
  跳过 Paseo 查询（离线 / 非编排场景）。

.EXAMPLE
  pwsh -NoProfile -File scripts/wave-health-check.ps1
#>
[CmdletBinding()]
param(
  [string]$SlotsRoot = (Join-Path $env:TEMP "soxu-build-slots"),
  [string]$DriveLetter = "F",
  [string]$ControlScript = (Join-Path $PSScriptRoot "paseo-ctl.ps1"),
  [switch]$SkipPaseo,
  # 默认只列活跃代理（running/busy/waiting/starting），避免巡检 JSON 淹没上下文。
  [switch]$IncludeAgents
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

function Get-PaseoAgents([string]$Control) {
  if ($SkipPaseo) { return [ordered]@{ ok = $true; skipped = $true; totalCount = 0; activeCount = 0; statusCounts = [ordered]@{}; agents = @(); error = $null } }
  try {
    if (-not (Test-Path -LiteralPath $Control -PathType Leaf)) {
      return [ordered]@{ ok = $false; skipped = $false; totalCount = 0; activeCount = 0; statusCounts = [ordered]@{}; agents = @(); error = "缺少 paseo-ctl.ps1" }
    }
    $raw = & pwsh -NoProfile -File $Control ls --json 2>&1
    if ($LASTEXITCODE -ne 0) {
      return [ordered]@{ ok = $false; skipped = $false; totalCount = 0; activeCount = 0; statusCounts = [ordered]@{}; agents = @(); error = "paseo ls 退出码 $LASTEXITCODE" }
    }
    $json = (($raw | Where-Object { $_ -isnot [System.Management.Automation.ErrorRecord] }) | Out-String).Trim()
    if ([string]::IsNullOrWhiteSpace($json)) {
      return [ordered]@{ ok = $false; skipped = $false; totalCount = 0; activeCount = 0; statusCounts = [ordered]@{}; agents = @(); error = "paseo ls 无输出" }
    }
    $parsed = $json | ConvertFrom-Json -ErrorAction Stop
    $items = if ($parsed -is [array]) { $parsed } elseif ($parsed.agents) { @($parsed.agents) } elseif ($parsed.items) { @($parsed.items) } else { @() }
    $agents = foreach ($item in $items) {
      $state = $item.status
      if (-not $state) { $state = $item.state }
      if (-not $state -and $item.agent) { $state = $item.agent.status }
      [pscustomobject][ordered]@{
        id = if ($item.agentId) { [string]$item.agentId } else { [string]$item.id }
        title = [string]$item.title
        status = [string]$state
        workspaceId = [string]$item.workspaceId
      }
    }
    $activeStatuses = @("running", "busy", "waiting", "starting")
    $active = @($agents | Where-Object { $_.status -in $activeStatuses })
    $counts = [ordered]@{}
    foreach ($group in ($agents | Group-Object -Property status)) {
      $counts[$group.Name] = $group.Count
    }
    $listed = if ($IncludeAgents) { @($agents) } else { @($active) }
    return [ordered]@{
      ok = $true
      skipped = $false
      totalCount = @($agents).Count
      activeCount = $active.Count
      statusCounts = $counts
      agents = @($listed)
      error = $null
    }
  } catch {
    return [ordered]@{ ok = $false; skipped = $false; totalCount = 0; activeCount = 0; statusCounts = [ordered]@{}; agents = @(); error = $_.Exception.Message }
  }
}

function Get-ProcessCount([string]$Name) {
  $procs = @(Get-Process -Name $Name -ErrorAction SilentlyContinue)
  return [ordered]@{
    count = $procs.Count
    cpuSeconds = [math]::Round((($procs | Measure-Object -Property CPU -Sum).Sum), 1)
    workingSetMb = [math]::Round((($procs | Measure-Object -Property WorkingSet64 -Sum).Sum / 1MB), 1)
  }
}

function Get-SlotStatus([string]$Root) {
  $slots = @()
  if (Test-Path -LiteralPath $Root) {
    $slots = @(Get-ChildItem -LiteralPath $Root -Directory -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Name | Sort-Object)
  }
  return [ordered]@{
    root = $Root
    used = $slots.Count
    total = 2
    names = $slots
  }
}

function Get-DiskStatus([string]$Letter) {
  $name = $Letter.TrimEnd(':', '\')
  try {
    $drive = Get-PSDrive -Name $name -ErrorAction Stop
    $total = [double]($drive.Used + $drive.Free)
    return [ordered]@{
      drive = "${name}:"
      freeGb = [math]::Round(($drive.Free / 1GB), 2)
      totalGb = [math]::Round(($total / 1GB), 2)
      freePercent = if ($total -gt 0) { [math]::Round(($drive.Free / $total) * 100, 1) } else { 0 }
      ok = $true
    }
  } catch {
    return [ordered]@{ drive = "${name}:"; freeGb = $null; totalGb = $null; freePercent = $null; ok = $false }
  }
}

$cargo = Get-ProcessCount "cargo"
$rustc = Get-ProcessCount "rustc"

[ordered]@{
  generatedAt = (Get-Date).ToString("o")
  paseo = Get-PaseoAgents $ControlScript
  processes = [ordered]@{
    cargo = $cargo
    rustc = $rustc
    total = $cargo.count + $rustc.count
  }
  slots = Get-SlotStatus $SlotsRoot
  disk = Get-DiskStatus $DriveLetter
} | ConvertTo-Json -Depth 6
exit 0
