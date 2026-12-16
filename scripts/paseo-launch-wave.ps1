#!/usr/bin/env pwsh
<#
.SYNOPSIS
  Soxu 波次派发一键包装器（#353 E2）：启动 → 等回执 → 投递完整任务书 → 全文核验。

.DESCRIPTION
  在调用 `scripts/paseo-run-claude.ps1` 前强制三项防呆：
    1. `git worktree list` 唯一性：同一工作树路径或同一分支不得被重复登记；
    2. 禁 D 盘构建目录：环境变量 / mise.toml 的 CARGO_TARGET_DIR 不得落在 D 盘；
    3. `auto/deepseek-v4.1-flash-1214[1m]` 统一只允许 `thinking=high`（主导者派发规范），禁传其他档位。
  随后：
    - 用简短 kickoff 首条消息启动 Claude 代理（--provider claude）；
    - 轮询 `paseo logs --json` 直到出现首个非 kickoff 新条目（开工回执）；
    - 调用 `scripts/paseo-dispatch.ps1` 投递 UTF-8 任务书并核验全文 SHA-256 与消息 ID；
    - 输出机读 JSON 汇总，供主导者记录代理 ID / 消息 ID / 正文摘要。

.PARAMETER ConfirmStart
  启动前在交互终端要求输入 `yes`；非交互（CI/管道）环境下直接失败，避免误派发。

.PARAMETER DryRun
  只执行前置检查并打印计划，不启动代理、不投递任务书。

.EXAMPLE
  pwsh -NoProfile -File scripts/paseo-launch-wave.ps1 `
    -WorkspaceId ws_xxx -WorkspacePath F:\AI\paseo\worktrees\xxx `
    -TaskFile .agents\tasks\353-wave-a1.md -Title "#353 Wave A1" -ConfirmStart
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)][string]$WorkspaceId,
  [Parameter(Mandatory)][string]$WorkspacePath,
  [Parameter(Mandatory)][string]$TaskFile,
  [string]$Model = "auto/deepseek-v4.1-flash-1214[1m]",
  [ValidateSet("off", "minimal", "low", "medium", "high", "max")][string]$Thinking = "high",
  [string]$Title = "",
  [string]$KickoffPrompt = "Wave 派发前置自检：请立即确认当前工作目录、分支与 mise 规定工具链版本，回复「已收到完整任务书并完成环境/参考自检，等待开工指令」后保持等待；在收到完整任务书前不得修改任何文件或创建 PR。",
  [switch]$ConfirmStart,
  [switch]$DryRun,
  [int]$ReceiptTimeoutSeconds = 300,
  [int]$PollSeconds = 10,
  [string]$ControlScript = (Join-Path $PSScriptRoot "paseo-ctl.ps1"),
  [string]$RunScript = (Join-Path $PSScriptRoot "paseo-run-claude.ps1"),
  [string]$DispatchScript = (Join-Path $PSScriptRoot "paseo-dispatch.ps1")
)

$ErrorActionPreference = "Stop"
# L-011：派发路径与中文任务书在无终端环境下必须 UTF-8。
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

function Throw-Guard([string]$Message) {
  throw "[paseo-launch-wave] $Message"
}

# ---- 0. 前置参数与文件 ----
if (-not (Test-Path -LiteralPath $WorkspacePath -PathType Container)) {
  Throw-Guard "工作区目录不存在：$WorkspacePath"
}
$resolvedWorkspace = (Resolve-Path -LiteralPath $WorkspacePath).Path
if (-not (Test-Path -LiteralPath $TaskFile -PathType Leaf)) {
  Throw-Guard "任务书文件不存在：$TaskFile"
}
$resolvedTask = (Resolve-Path -LiteralPath $TaskFile).Path
$taskText = (Get-Content -Raw -Encoding utf8 -LiteralPath $resolvedTask).Replace("`r`n", "`n")
if ([string]::IsNullOrWhiteSpace($taskText)) {
  Throw-Guard "任务书为空：$resolvedTask"
}
$taskSha256 = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($taskText.TrimEnd([char]10)))).ToLowerInvariant()

foreach ($required in @($RunScript, $DispatchScript)) {
  if (-not (Test-Path -LiteralPath $required -PathType Leaf)) { Throw-Guard "缺少依赖脚本：$required" }
}

# ---- 1. 主导者派发规范：DeepSeek V4.1 Flash routing group 仅允许 high ----
$defaultModel = "auto/deepseek-v4.1-flash-1214[1m]"
if (($Model -eq $defaultModel) -and ($Thinking -ne "high")) {
  Throw-Guard "主导者派发规范：$defaultModel 仅允许 thinking=high，禁止传入 thinking=$Thinking"
}

# ---- 2. 禁 D 盘构建目录 ----
function Test-DDrivePath([string]$PathValue) {
  if ([string]::IsNullOrWhiteSpace($PathValue)) { return $false }
  return $PathValue -match '^[Dd]:[\\/]'
}

$targetDir = Join-Path $resolvedWorkspace "target"
if (Test-DDrivePath $env:CARGO_TARGET_DIR) {
  Throw-Guard "禁止 D 盘构建缓存（CARGO_TARGET_DIR=$env:CARGO_TARGET_DIR），必须留在本工作树 target/ 内"
}
$miseToml = Join-Path $resolvedWorkspace "mise.toml"
if (Test-Path -LiteralPath $miseToml) {
  $miseText = Get-Content -Raw -Encoding utf8 -LiteralPath $miseToml
  foreach ($m in [regex]::Matches($miseText, 'CARGO_TARGET_DIR\s*=\s*"([^"]+)"')) {
    if (Test-DDrivePath $m.Groups[1].Value) {
      Throw-Guard "mise.toml 声明的 CARGO_TARGET_DIR 落在 D 盘：$($m.Groups[1].Value)"
    }
  }
}
if (Test-DDrivePath $targetDir) {
  Throw-Guard "解析出的工作树 target 落在 D 盘：$targetDir"
}

# ---- 3. git worktree 唯一性 ----
function Get-WorktreeEntries([string]$Root) {
  $raw = & git -C $Root worktree list --porcelain 2>$null
  if ($LASTEXITCODE -ne 0) { Throw-Guard "git worktree list 失败：$Root" }
  $entries = [System.Collections.Generic.List[object]]::new()
  $current = $null
  foreach ($line in @($raw)) {
    $text = [string]$line
    if ($text -match '^worktree\s+(.+)$') {
      if ($current) { $entries.Add($current) }
      $current = [pscustomobject]@{ Path = $Matches[1].Trim(); Branch = "" }
    } elseif ($text -match '^branch\s+refs/heads/(.+)$' -and $current) {
      $current.Branch = $Matches[1].Trim()
    }
  }
  if ($current) { $entries.Add($current) }
  return @($entries)
}

$worktrees = Get-WorktreeEntries $resolvedWorkspace
$normalizedWorkspace = $resolvedWorkspace.Replace('\', '/').TrimEnd('/').ToLowerInvariant()
$samePath = @($worktrees | Where-Object { $_.Path.Replace('\', '/').TrimEnd('/').ToLowerInvariant() -eq $normalizedWorkspace })
if ($samePath.Count -eq 0) {
  Throw-Guard "目标路径未登记在 git worktree list 中：$resolvedWorkspace"
}
$currentBranch = @($worktrees | Where-Object { $_.Path.Replace('\', '/').TrimEnd('/').ToLowerInvariant() -eq $normalizedWorkspace })[0].Branch
if (-not [string]::IsNullOrWhiteSpace($currentBranch)) {
  $duplicates = @($worktrees | Where-Object {
      $_.Branch -eq $currentBranch -and $_.Path.Replace('\', '/').TrimEnd('/').ToLowerInvariant() -ne $normalizedWorkspace
    })
  if ($duplicates.Count -gt 0) {
    Throw-Guard "分支 $currentBranch 同时登记在多个工作树：$($duplicates.Path -join ', ')"
  }
}

$plan = [ordered]@{
  workspaceId = $WorkspaceId
  workspacePath = $resolvedWorkspace
  branch = $currentBranch
  provider = "claude"
  model = $Model
  thinking = $Thinking
  targetDir = $targetDir
  taskFile = $resolvedTask
  taskSha256 = $taskSha256
  taskCharacters = $taskText.Length
  dryRun = [bool]$DryRun
}

if ($DryRun) {
  Write-Host "[paseo-launch-wave] DryRun 前置检查通过，未启动代理：" -ForegroundColor Cyan
  $plan | ConvertTo-Json -Depth 4
  exit 0
}

# ---- 4. 人工确认 ----
if ($ConfirmStart) {
  if ([Console]::IsInputRedirected) {
    Throw-Guard "非交互环境无法确认 -ConfirmStart；请由主控在交互终端确认后重跑"
  }
  $answer = Read-Host "将向工作树 $resolvedWorkspace 以 $Model (thinking=$Thinking) 派发任务，输入 yes 继续"
  if ($answer -ne "yes") { Throw-Guard "主控未确认，已取消派发" }
}

# ---- 5. 启动 kickoff ----
Write-Host "[paseo-launch-wave] 启动 Claude 代理：$Model / thinking=$Thinking" -ForegroundColor Cyan
$runOutput = & pwsh -NoProfile -File $RunScript -WorkspaceId $WorkspaceId -WorkspacePath $resolvedWorkspace `
  -Prompt $KickoffPrompt -Model $Model -Thinking $Thinking -Title $Title -TargetDir $targetDir 2>&1
$runExit = $LASTEXITCODE
$runText = ($runOutput | ForEach-Object { [string]$_ }) -join "`n"
if ($runExit -ne 0) {
  Throw-Guard "paseo-run-claude 启动失败（exit $runExit）：$runText"
}

$agentId = $null
foreach ($line in @($runText -split "`n")) {
  $trimmed = $line.Trim()
  if (-not $trimmed.StartsWith("{")) { continue }
  try {
    $parsed = $trimmed | ConvertFrom-Json -ErrorAction Stop
    if ($parsed.agentId) { $agentId = [string]$parsed.agentId; break }
  } catch { }
}
if ([string]::IsNullOrWhiteSpace($agentId)) {
  Throw-Guard "无法从 paseo run 输出解析 agentId：$runText"
}
Write-Host "[paseo-launch-wave] 代理已启动：$agentId" -ForegroundColor DarkGray

function Get-Timeline([string]$Id) {
  $raw = & pwsh -NoProfile -File $ControlScript logs $Id --json 2>&1
  if ($LASTEXITCODE -ne 0) { throw "[paseo-launch-wave] paseo logs 失败：$(($raw | Out-String))" }
  $json = (($raw | Where-Object { $_ -isnot [System.Management.Automation.ErrorRecord] }) | Out-String).Trim()
  $json | ConvertFrom-Json -ErrorAction Stop
}

function Get-ItemKey($Item) {
  if ($Item.messageId) { return [string]$Item.messageId }
  if ($Item.callId) { return [string]$Item.callId }
  if ($Item.id) { return [string]$Item.id }
  return ""
}

function Get-ItemText($Item) {
  if ($Item.text) { return [string]$Item.text }
  if ($Item.agentMessage -and $Item.agentMessage.text) { return [string]$Item.agentMessage.text }
  if ($Item.content -is [string]) { return [string]$Item.content }
  return ""
}

# ---- 6. 等 kickoff 投递记录，再等首个新条目作为回执 ----
$kickoffKey = ""
$receiptKey = ""
$receiptPreview = ""
$deadline = (Get-Date).AddSeconds($ReceiptTimeoutSeconds)
$snapshot = Get-Timeline $agentId
$known = [System.Collections.Generic.HashSet[string]]::new()
foreach ($item in @($snapshot.items)) {
  $key = Get-ItemKey $item
  if (-not [string]::IsNullOrWhiteSpace($key)) { [void]$known.Add($key) }
}

while ((Get-Date) -lt $deadline) {
  Start-Sleep -Seconds $PollSeconds
  $timeline = Get-Timeline $agentId
  $items = @($timeline.items)
  foreach ($item in $items) {
    $key = Get-ItemKey $item
    if ([string]::IsNullOrWhiteSpace($key) -or $known.Contains($key)) { continue }
    [void]$known.Add($key)
    $text = Get-ItemText $item
    if ([string]::IsNullOrWhiteSpace($kickoffKey) -and $text.Contains($KickoffPrompt.Substring(0, [Math]::Min(24, $KickoffPrompt.Length)))) {
      $kickoffKey = $key
      continue
    }
    if ([string]::IsNullOrWhiteSpace($receiptKey) -and -not [string]::IsNullOrWhiteSpace($text)) {
      $receiptKey = $key
      $receiptPreview = $text.Substring(0, [Math]::Min(200, $text.Length))
    }
  }
  if (-not [string]::IsNullOrWhiteSpace($receiptKey)) { break }
}

if ([string]::IsNullOrWhiteSpace($receiptKey)) {
  Throw-Guard "等待开工回执超时（${ReceiptTimeoutSeconds}s）：代理 $agentId 未产生新消息，未投递完整任务书"
}
Write-Host "[paseo-launch-wave] 收到开工回执 $receiptKey，开始投递完整任务书" -ForegroundColor DarkGray

# ---- 7. 投递完整任务书并核验全文 ----
$dispatchRaw = & pwsh -NoProfile -File $DispatchScript -AgentId $agentId -PromptFile $resolvedTask 2>&1
$dispatchExit = $LASTEXITCODE
$dispatchText = ($dispatchRaw | ForEach-Object { [string]$_ }) -join "`n"
if ($dispatchExit -ne 0) {
  Throw-Guard "任务书投递或全文核验失败（exit $dispatchExit）：$dispatchText"
}
$dispatchResult = $null
foreach ($line in @($dispatchText -split "`n")) {
  $trimmed = $line.Trim()
  if (-not $trimmed.StartsWith("{")) { continue }
  try {
    $dispatchResult = $trimmed | ConvertFrom-Json -ErrorAction Stop
    break
  } catch { }
}
if (-not $dispatchResult -or $dispatchResult.exactMatch -ne $true) {
  Throw-Guard "投递结果缺少 exactMatch=true：$dispatchText"
}

[ordered]@{
  agentId = $agentId
  workspacePath = $resolvedWorkspace
  branch = $currentBranch
  provider = "claude"
  model = $Model
  thinking = $Thinking
  targetDir = $targetDir
  kickoffMessageId = $kickoffKey
  receiptMessageId = $receiptKey
  receiptPreview = $receiptPreview
  deliveryMessageId = [string]$dispatchResult.messageId
  taskFile = $resolvedTask
  taskSha256 = $taskSha256
  taskCharacters = $taskText.Length
  exactMatch = [bool]$dispatchResult.exactMatch
  startConfirmed = $false
} | ConvertTo-Json -Depth 4
exit 0
