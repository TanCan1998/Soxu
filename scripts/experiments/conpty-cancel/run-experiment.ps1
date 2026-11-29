<#
.SYNOPSIS
  Soxu #252 · Windows ConPTY 可取消读隔离实验驱动。

.DESCRIPTION
  这不是产品代码，不进入 crates/**，不改变 workspace 依赖或 unsafe_code=forbid。
  实验分两阶段：
    pipe   —— 匿名同步管道的两类取消时序与对照（不用 ConPTY，先证明读原语）
    conpty —— 真实 ConPTY 最小三组对照（旧同步读 / 只释放端点 / 显式取消）

  每一步都记录 OS build、ConPTY DLL、PowerShell 版本、线程进入/返回、OS 错误码、
  reader/句柄关闭、join、输出尾片与累计线程/句柄。

.EXAMPLE
  pwsh -NoProfile -File scripts/experiments/conpty-cancel/run-experiment.ps1 -Phase pipe

.EXAMPLE
  pwsh -NoProfile -File scripts/experiments/conpty-cancel/run-experiment.ps1 -Phase all
#>
[CmdletBinding()]
param(
  [ValidateSet('pipe', 'conpty', 'all')]
  [string]$Phase = 'all',
  [string]$OutputDir,
  [int]$JoinTimeoutMs = 5000,
  [int]$Repeat = 5
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Resolve-Path (Join-Path $here '..\..\..')
if (-not $OutputDir) {
  $OutputDir = Join-Path $here ("results\run-" + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
}
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

# ---------------------------------------------------------------- 环境采集
function Get-EnvironmentFacts {
  $build = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
  $pwshPath = Join-Path $PSHOME 'pwsh.exe'
  $pwshVersion = if (Test-Path $pwshPath) { (Get-Item $pwshPath).VersionInfo.FileVersion } else { $PSVersionTable.PSVersion.ToString() }
  $kernel = Get-Item (Join-Path $env:SystemRoot 'System32\kernel32.dll')
  $openConsole = Join-Path $env:SystemRoot 'System32\OpenConsole.exe'
  $openConsoleVersion = if (Test-Path $openConsole) { (Get-Item $openConsole).VersionInfo.FileVersion } else { $null }
  [ordered]@{
    capturedAtLocal       = (Get-Date).ToString('o')
    osName                = if ([int]$build.CurrentBuild -ge 22000) { 'Windows 11' } else { 'Windows 10' }
    osEdition             = $build.EditionID
    osDisplayVersion      = $build.DisplayVersion
    osBuild               = $build.CurrentBuild
    osUbr                 = $build.UBR
    osBuildFull           = "$($build.CurrentBuild).$($build.UBR)"
    architecture          = $env:PROCESSOR_ARCHITECTURE
    powershellVersion     = $PSVersionTable.PSVersion.ToString()
    powershellFileVersion = $pwshVersion
    powershellEdition     = $PSVersionTable.PSEdition
    runtime               = [System.Runtime.InteropServices.RuntimeInformation]::FrameworkDescription
    kernel32FileVersion   = $kernel.VersionInfo.FileVersion
    openConsoleVersion    = $openConsoleVersion
    conptySource          = '系统提供的 CreatePseudoConsole/ClosePseudoConsole API（Kernel32/ConDrv）'
    conptyDllSideBySide   = $false
    conptyDllNote         = '未检测到 conpty.dll 旁加载文件；不代表没有系统内核 ConPTY。'
  }
}

# ---------------------------------------------------------------- 编译夹具
function Import-Fixture {
  param([string[]]$Sources)
  if (-not ('Soxu252.PipeCancelLab' -as [type])) {
    foreach ($src in $Sources) {
      if (-not (Test-Path $src)) { throw "缺少实验源文件: $src" }
    }
    Add-Type -Path $Sources
  }
}

# ---------------------------------------------------------------- human 摘要
function Format-CaseSummary {
  param($Cases)
  $lines = foreach ($c in $Cases) {
    $joined = if (-not $c.ReaderThreadCreated) { 'join=N/A (no reader)' } elseif ($c.ThreadJoined) { "join=OK $([math]::Round($c.JoinReturnMs - $c.JoinEnterMs,1))ms" } else { "join=FAILED alive=$($c.ThreadStillAlive)" }
    "  [{0,-28}] outcome={1,-16} verdict={2,-16} read={3} cancelOk={4} readAborted={5} {6} handles Δgc={7} Δrecheck={8} threads Δ={9}" -f `
      $c.Case, $c.Outcome, $c.ReadAbortVerdict, $c.LastErrorName,
      $c.CancelSucceededCount, $c.ReadAborted, $joined,
      $c.HandleDeltaAfterGc, $c.HandleDeltaRecheck, $c.ThreadDeltaAfterGc
  }
  $lines
}

# ---------------------------------------------------------------- 主流程
Write-Host '=== Soxu #252 ConPTY 可取消读隔离实验 ===' -ForegroundColor Cyan
$env_facts = Get-EnvironmentFacts
Write-Host ("OS      : {0} build {1}" -f $env_facts.osName, $env_facts.osBuildFull)
Write-Host ("PowerShel: {0} ({1})" -f $env_facts.powershellVersion, $env_facts.powershellEdition)
Write-Host ("Runtime : {0}" -f $env_facts.runtime)
Write-Host ("ConPTY  : {0}" -f $env_facts.conptyDllNote)

$artifactPath = Join-Path $OutputDir 'environment.json'
$env_facts | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 $artifactPath
Write-Host "环境事实已写入 $artifactPath"

$summary = [ordered]@{
  experiment = 'soxu-252-conpty-cancel'
  startedAt  = (Get-Date).ToString('o')
  phase      = $Phase
  environment = $env_facts
  results    = [ordered]@{}
  notes      = @()
}

if ($Phase -in @('pipe', 'all')) {
  Write-Host "`n--- 阶段 1：匿名同步管道 (两类时序 + 对照) ---" -ForegroundColor Yellow
  Import-Fixture @(
    (Join-Path $here 'src\PipeCancelLab.cs')
  )
  $pipeCases = [Soxu252.PipeCancelLab]::RunAll()
  $summary.results.pipe = $pipeCases
  Format-CaseSummary $pipeCases | ForEach-Object { Write-Host $_ }
  $pipePath = Join-Path $OutputDir 'pipe-cancel.json'
  @{ environment = $env_facts; joinTimeoutMs = $JoinTimeoutMs; cases = $pipeCases } |
    ConvertTo-Json -Depth 8 | Set-Content -Encoding utf8 $pipePath
  Write-Host "管道结果已写入 $pipePath"
}

if ($Phase -in @('conpty', 'all')) {
  Write-Host "`n--- 阶段 2：真实 ConPTY 最小对照 ---" -ForegroundColor Yellow
  $conptySrc = Join-Path $here 'src\ConPtyCancelLab.cs'
  if (Test-Path $conptySrc) {
    $runner = Join-Path $here 'run-conpty-worker.ps1'
    $allCases = @()
    foreach ($group in @('legacy-sync-read', 'release-endpoints-only', 'explicit-cancel')) {
      $casePath = Join-Path $OutputDir "conpty-$group.json"

      Write-Host "  -> 运行 $group（独立进程 + 90s 外部超时）" -ForegroundColor DarkGray
      $workerExe = Join-Path $PSHOME 'pwsh.exe'
      $p = Start-Process -FilePath $workerExe -ArgumentList @(
        '-NoProfile', '-File', $runner, '-Group', $group, '-OutputPath', $casePath, '-WaitMs', $JoinTimeoutMs, '-Repeat', $Repeat
      ) -NoNewWindow -PassThru
      $completed = $p.WaitForExit(180000)
      if (-not $completed) {
        try { $p.Kill($true) } catch { }
        Write-Host "  !! $group 超时 90s，已终止 worker pid=$($p.Id)" -ForegroundColor Red
        $summary.notes += "$group 外部超时：worker 被强制终止，视为未确认挂起。"
      }
      else {
        Write-Host "  <- $group 退出码 $($p.ExitCode)" -ForegroundColor DarkGray
      }
      if (Test-Path $casePath) {
        $caseData = Get-Content $casePath -Raw | ConvertFrom-Json
        $allCases += $caseData.cases
      }
      else {
        $allCases += [pscustomobject]@{
          Case = $group; Outcome = 'no-result-file'; Joined = $false; Alive = $true
          HarnessTimedOut = (-not $completed); Notes = 'worker 未产出结果文件'
        }
        $summary.notes += "$group 未产出结果文件。"
      }
    }
    $conptyPath = Join-Path $OutputDir 'conpty-cancel.json'
    @{ joinTimeoutMs = $JoinTimeoutMs; cases = $allCases } |
      ConvertTo-Json -Depth 8 | Set-Content -Encoding utf8 $conptyPath
    $summary.results.conpty = $allCases
    $allCases | ForEach-Object {
      Write-Host ("  [{0,-22}] outcome={1,-26} marker={2} joined={3} readAborted={4} cancelOk={5} handles {6}->{7}->{8}->{9}" -f `
        $_.Group, $_.Outcome, $_.MarkerSeen, $_.Joined, $_.ReadAborted, $_.CancelSucceededCount,
        $_.HandleCountBefore, $_.HandleCountAfterGc, $_.HandleCountRecheck2, $_.HandleCountRecheck3)
    }
    Write-Host "ConPTY 结果已写入 $conptyPath"
  }
  else {
    $summary.notes += '未提供 ConPtyCancelLab.cs，ConPTY 组缺测。'
    Write-Host '未提供 ConPtyCancelLab.cs，ConPTY 组缺测。' -ForegroundColor Red
  }
}

$summary.finishedAt = (Get-Date).ToString('o')
$summaryPath = Join-Path $OutputDir 'summary.json'
$summary | ConvertTo-Json -Depth 10 | Set-Content -Encoding utf8 $summaryPath
Write-Host "`n汇总已写入 $summaryPath" -ForegroundColor Green
