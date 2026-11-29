<#
.SYNOPSIS
  Soxu #252 · 真实 ConPTY 单组实验 worker（独立进程，每组一次）。

.DESCRIPTION
  单独运行一个关闭分组，避免上一组的 HPCON 析构或未回收读线程污染下一组。
  结果写入 -OutputPath；进程可能在读线程或 ClosePseudoConsole 上挂起，
  因此驱动侧必须用外部超时（run-experiment.ps1 已实现）。
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)]
  [ValidateSet('legacy-sync-read', 'release-endpoints-only', 'explicit-cancel')]
  [string]$Group,
  [Parameter(Mandatory)]
  [string]$OutputPath,
  [int]$WaitMs = 5000,
  [int]$Repeat = 1
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$env:SOXU252_PWSH_EXE = Join-Path $PSHOME 'pwsh.exe'
if (-not (Test-Path $env:SOXU252_PWSH_EXE)) {
  throw '当前 PowerShell 安装中未找到 pwsh.exe，真实 ConPTY 组缺测。'
}

if (-not ('Soxu252.ConPtyCancelLab' -as [type])) {
  Add-Type -Path @(
    (Join-Path $here 'src\PipeCancelLab.cs'),
    (Join-Path $here 'src\ConPtyCancelLab.cs')
  )
}

Write-Host "[worker] group=$Group waitMs=$WaitMs repeat=$Repeat pid=$PID" -ForegroundColor Cyan
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$cases = if ($Repeat -gt 1) {
  [Soxu252.ConPtyCancelLab]::RunRepeated($Group, $Repeat, $WaitMs)
}
else {
  @([Soxu252.ConPtyCancelLab]::RunCase($Group, $WaitMs, 30000))
}
$sw.Stop()

$payload = [ordered]@{
  group          = $Group
  workerPid      = $PID
  wallMs         = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
  capturedAt     = (Get-Date).ToString('o')
  cases          = @($cases)
}

$payload | ConvertTo-Json -Depth 8 | Set-Content -Encoding utf8 $OutputPath
for ($i = 0; $i -lt $cases.Count; $i++) {
  $case = $cases[$i]
  Write-Host "[worker] #$($i + 1) outcome=$($case.Outcome) joined=$($case.Joined) alive=$($case.Alive) marker=$($case.MarkerSeen) handles=$($case.HandleCountAfterGc)->$($case.HandleCountRecheck3)" -ForegroundColor $(if ($case.Joined) { 'Green' } else { 'Yellow' })
}
Write-Host "[worker] written $OutputPath"

# 强退：读线程或 HPCON 析构可能仍在内核中，正常退出会再次挂起。
[System.Environment]::Exit(0)
