param([string]$Guard = (Join-Path $PSScriptRoot 'verify-commits-and-privacy.ps1'))

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
$Guard = (Resolve-Path -LiteralPath $Guard).Path
$git = (Get-Command git -CommandType Application | Select-Object -First 1).Source
$temp = [IO.Directory]::CreateTempSubdirectory('soxu-emoji-scope-').FullName
$repo = Join-Path $temp 'repo # % 夹具'
$eventFile = Join-Path $temp 'event.json'
$scanLog = Join-Path $temp 'scan.jsonl'
$runner = Join-Path $temp 'invoke-guard.ps1'
$envNames = @((Get-ChildItem Env:GIT_*).Name) + @(
  'GIT_CONFIG_NOSYSTEM', 'GIT_CONFIG_GLOBAL', 'GITHUB_EVENT_NAME', 'GITHUB_EVENT_PATH', 'GITHUB_SHA',
  'SOXU_FIXTURE_GIT', 'SOXU_FIXTURE_SCAN_LOG', 'SOXU_FIXTURE_SCAN_EXIT', 'SOXU_FIXTURE_FAIL_LOG'
)
$previous = @{}
foreach ($name in $envNames) { if ($name) { $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') } }
$goodTitle = '👷 ci(gate): 验证事件固定范围'
$legacyTitle = 'Legacy subject without an emoji'
$earlyBadTitle = 'Earlier introduced invalid title'
$checks = 0

function Invoke-Git([string[]]$Arguments) {
  $out = & $git @Arguments
  if ($LASTEXITCODE -ne 0) { throw "夹具 Git 失败 (exit $LASTEXITCODE)：$($Arguments[0])" }
  return $out
}

function New-FixtureCommit([string]$Tree, [string]$Title, [string[]]$Parents = @()) {
  $arguments = @('commit-tree', $Tree, '-m', $Title)
  foreach ($parent in $Parents) { $arguments += @('-p', $parent) }
  return (Invoke-Git $arguments)
}

function New-Pr([string]$Base, [string]$Head, [string]$Title = $goodTitle) {
  return @{ pull_request = @{ base = @{ sha = $Base }; head = @{ sha = $Head }; title = $Title } }
}

function New-Push([string]$Before, [string]$After) {
  return @{ before = $Before; after = $After; ref = 'refs/heads/main' }
}

function Assert-LocalCheckAllPropagatesSelfTestFailure([string]$Base) {
  # 在夹具内运行真实入口；桩在第 1 步明确失败，绝不会启动 Rust/PWA 构建。
  $fixtureScripts = Join-Path $repo 'scripts'
  New-Item -ItemType Directory -Path $fixtureScripts | Out-Null
  $entry = Join-Path $fixtureScripts 'check-all.ps1'
  Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'check-all.ps1') -Destination $entry
  Set-Content -LiteralPath (Join-Path $fixtureScripts 'detect-check-scope.ps1') -Value @'
'{"full":true,"changedFiles":["scripts/test-git-emoji-scope.ps1"]}'
'@ -Encoding utf8
  Set-Content -LiteralPath (Join-Path $fixtureScripts 'verify-commits-and-privacy.ps1') -Value 'exit 0' -Encoding utf8
  Set-Content -LiteralPath (Join-Path $fixtureScripts 'test-ci-gate.ps1') -Value 'exit 79' -Encoding utf8
  Set-Content -LiteralPath (Join-Path $fixtureScripts 'test-git-emoji-scope.ps1') -Value @'
Write-Host 'emoji-selftest-exit-47'
exit 47
'@ -Encoding utf8
  $text = & pwsh -NoProfile -File $entry -Full -BaseRef $Base 2>&1 | Out-String
  $code = $LASTEXITCODE
  if ($code -ne 47 -or -not $text.Contains('emoji-selftest-exit-47')) {
    throw "本地 check-all 必须只运行 Emoji 专项并透传 exit 47，实得 exit ${code}：`n$text"
  }
  $script:checks++
  Write-Host '✓ 本地 check-all 运行 Emoji 专项并原样传播非零退出 (exit 47)'
}

function Test-Case {
  param(
    [string]$Name,
    [string]$Event = 'pull_request',
    [string]$Checkout,
    [string]$EventSha = $Checkout,
    [hashtable]$Payload = @{},
    [string]$Mode = 'CiCheck',
    [string]$BaseRef,
    [int]$Code = 0,
    [string]$Marker,
    [int]$ScannerExit = 0,
    [switch]$NoScan,
    [switch]$FailLog
  )
  Invoke-Git @('checkout', '-q', '--detach', $Checkout) | Out-Null
  ConvertTo-Json -InputObject $Payload -Depth 8 | Set-Content -LiteralPath $eventFile -Encoding utf8
  [IO.File]::WriteAllText($scanLog, '')
  $env:GITHUB_EVENT_NAME = $Event
  $env:GITHUB_SHA = $EventSha
  $env:SOXU_FIXTURE_SCAN_EXIT = "$ScannerExit"
  $env:SOXU_FIXTURE_FAIL_LOG = if ($FailLog) { '1' } else { '0' }
  $arguments = @('-Guard', $Guard, '-Mode', $Mode)
  if ($BaseRef) { $arguments += @('-BaseRef', $BaseRef) }
  $text = & pwsh -NoProfile -File $runner @arguments 2>&1 | Out-String
  $actual = $LASTEXITCODE
  if ($actual -ne $Code -or ($Marker -and -not $text.Contains($Marker))) {
    throw "$Name：期望 exit $Code / '$Marker'，实际 exit ${actual}：`n$text"
  }
  $records = @(Get-Content -LiteralPath $scanLog)
  if ($NoScan) {
    if ($records.Count -ne 0) { throw "$Name：不应调用扫描器。" }
  } else {
    if ($records.Count -ne 1) { throw "$Name：应实际调用扫描器一次，实测 $($records.Count)。" }
    $record = $records[0] | ConvertFrom-Json
    if (($record.argv -join ' ') -cne 'git --redact --config .gitleaks.toml' -or $record.head -cne $Checkout) {
      throw "$Name：Gitleaks 扫描参数或原检出树发生变化。"
    }
  }
  $script:checks++
  Write-Host "✓ $Name (exit $actual)"
}

try {
  foreach ($name in $previous.Keys) {
    if ($name -clike 'GIT_*') { [Environment]::SetEnvironmentVariable($name, $null, 'Process') }
  }
  # 测试仓库不继承用户的配置、钩子、模板或 Git 工作树覆盖变量。
  $env:GIT_CONFIG_NOSYSTEM = '1'
  $env:GIT_CONFIG_GLOBAL = Join-Path $temp 'no-global-config'
  $env:GITHUB_EVENT_PATH = $eventFile
  $env:SOXU_FIXTURE_GIT = $git
  $env:SOXU_FIXTURE_SCAN_LOG = $scanLog

  # 真实 Git 仓库与提交图；仅替换扫描器以精确观测调用，并提供可控 Git 读失败。
  @'
$head = & $env:SOXU_FIXTURE_GIT rev-parse HEAD
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
@{ argv = $args; head = $head } | ConvertTo-Json -Compress | Add-Content -LiteralPath $env:SOXU_FIXTURE_SCAN_LOG
exit ([int]$env:SOXU_FIXTURE_SCAN_EXIT)
'@ | Set-Content -LiteralPath (Join-Path $temp 'gitleaks.ps1') -Encoding utf8
  @'
param([string]$Guard, [string]$Mode, [string]$BaseRef)
# 从已知夹具路径加载扫描桩，避免主机已安装的可执行文件优先级影响用例。
function Get-Command {
  if ($args[0] -ceq 'gitleaks') { return [pscustomobject]@{ Source = (Join-Path $PSScriptRoot 'gitleaks.ps1') } }
  Microsoft.PowerShell.Core\Get-Command @args
}
function git {
  if ($env:SOXU_FIXTURE_FAIL_LOG -eq '1' -and $args -ccontains 'log') {
    $global:LASTEXITCODE = 37
    return
  }
  & $env:SOXU_FIXTURE_GIT @args
}
$parameters = @{ Mode = $Mode }
if ($PSBoundParameters.ContainsKey('BaseRef')) { $parameters.BaseRef = $BaseRef }
& $Guard @parameters
exit $LASTEXITCODE
'@ | Set-Content -LiteralPath $runner -Encoding utf8

  Invoke-Git @('init', '-q', '--template=', '--object-format=sha1', '--initial-branch=main', $repo) | Out-Null
  Push-Location -LiteralPath $repo
  try {
    Invoke-Git @('config', '--local', 'user.name', 'CI Fixture') | Out-Null
    Invoke-Git @('config', '--local', 'user.email', 'fixture@example.invalid') | Out-Null
    Set-Content -LiteralPath 'note.txt' -Value 'synthetic fixture only'
    Invoke-Git @('add', 'note.txt') | Out-Null
    $tree = Invoke-Git @('write-tree')
    $fork = New-FixtureCommit $tree $legacyTitle
    Invoke-Git @('update-ref', 'refs/heads/main', $fork) | Out-Null
    $base = New-FixtureCommit $tree 'Baseline-only invalid title' @($fork)
    $goodFirst = New-FixtureCommit $tree $goodTitle @($fork)
    $goodHead = New-FixtureCommit $tree 'Revert synthetic test change' @($goodFirst)
    $merge = New-FixtureCommit $tree 'Synthetic checkout is not an added commit' @($base, $goodHead)
    $badFirst = New-FixtureCommit $tree $earlyBadTitle @($fork)
    $badHead = $badFirst
    # 让坏提交落在最新 20 条之外，验证没有截断。
    for ($i = 0; $i -lt 21; $i++) {
      $badHead = New-FixtureCommit $tree "👷 ci(gate): 验证连续提交编号 $i" @($badHead)
    }
    $badMerge = New-FixtureCommit $tree 'Merge synthetic failing branch' @($base, $badHead)

    Test-Case 'PR 分叉：排除旧历史、基线独有提交和合成提交，保留旧 Revert 语义' -Checkout $merge -Payload (New-Pr $base $goodHead) -Marker "$base..$goodHead"
    Test-Case 'PR 第 22 条新增提交仍被校验' -Checkout $badMerge -Payload (New-Pr $base $badHead) -Code 1 -Marker "$badFirst] 提交信息不符合"
    Test-Case 'PR 同端点：合法空范围，仍扫原 checkout' -Checkout $base -Payload (New-Pr $base $base) -Marker "$base..$base"
    Test-Case 'PR 空范围仍拒绝非法标题' -Checkout $base -Payload (New-Pr $base $base 'Invalid PR subject') -Code 1 -Marker '[PR Title]'
    $missingTitle = New-Pr $base $base
    $missingTitle.pull_request.Remove('title')
    Test-Case 'PR 空范围缺 title 失败' -Checkout $base -Payload $missingTitle -Code 1 -Marker 'pull_request.title'
    Test-Case 'PR 空范围扫描器非零仍阻断' -Checkout $base -Payload (New-Pr $base $base) -ScannerExit 9 -Code 1 -Marker '[Gitleaks 拦截]'
    Test-Case 'PR 全零基线失败' -Checkout $merge -Payload (New-Pr ('0' * 40) $goodHead) -Code 1 -Marker '非零完整 SHA'
    Test-Case 'PR 非完整 SHA 失败' -Checkout $merge -Payload (New-Pr $base 'HEAD~1') -Code 1 -Marker '非零完整 SHA'
    Test-Case 'PR 对象缺失失败' -Checkout $merge -Payload (New-Pr $base ('f' * 40)) -Code 128 -Marker 'Git 对象不存在'
    Test-Case 'PR 非 commit 失败' -Checkout $merge -Payload (New-Pr $base $tree) -Code 1 -Marker '必须指向 commit'
    Test-Case 'PR 实际 checkout 与 GITHUB_SHA 不符' -Checkout $merge -EventSha $goodHead -Payload (New-Pr $base $goodHead) -Code 1 -Marker 'GITHUB_SHA 不匹配'
    Test-Case 'PR 合成父提交与事件不符' -Checkout $merge -Payload (New-Pr $fork $goodHead) -Code 1 -Marker '合并父提交'
    Test-Case 'PR payload 缺端点对象失败' -Checkout $merge -Payload @{ pull_request = @{ title = $goodTitle } } -Code 1 -Marker '缺失 pull_request.base 或 pull_request.head'
    Test-Case '不支持的事件失败' -Event 'pull_request_target' -Checkout $merge -Code 1 -Marker '不支持的 GitHub CI 事件'
    Test-Case 'Git log 无输出且退出非零不得误放' -Checkout $base -Payload (New-Pr $base $base) -FailLog -Code 37 -Marker 'Git exit 37'

    $disjoint = New-FixtureCommit $tree $goodTitle
    $disjointMerge = New-FixtureCommit $tree $goodTitle @($base, $disjoint)
    Test-Case '无共同祖先失败' -Checkout $disjointMerge -Payload (New-Pr $base $disjoint) -Code 1 -Marker '无共同祖先'
    Test-Case 'push 固定端点：多个合规提交，保留旧历史' -Event push -Checkout $goodHead -Payload (New-Push $fork $goodHead) -Marker "$fork..$goodHead"
    Test-Case 'push 多提交中较早坏标题仍拦截' -Event push -Checkout $badHead -Payload (New-Push $fork $badHead) -Code 1 -Marker $earlyBadTitle
    Test-Case 'main 非快进（存在共同祖先）失败' -Event push -Checkout $goodHead -Payload (New-Push $base $goodHead) -Code 1 -Marker '非快进'
    Test-Case 'push after 与 checkout 不一致' -Event push -Checkout $goodHead -Payload (New-Push $fork $goodFirst) -Code 1 -Marker 'push.after 与实际 checkout 不匹配'
    Test-Case 'push 缺 before 失败' -Event push -Checkout $goodHead -Payload (New-Push '' $goodHead) -Code 1 -Marker 'push.before'
    Test-Case 'push 合法空范围不审计旧标题' -Event push -Checkout $base -Payload (New-Push $base $base) -Marker "$base..$base"
    $emptySubject = New-FixtureCommit $tree '' @($fork)
    Test-Case 'push 空提交标题不会被过滤' -Event push -Checkout $emptySubject -Payload (New-Push $fork $emptySubject) -Code 1 -Marker '提交标题不能为空'

    Invoke-Git @('update-ref', 'refs/heads/refs/remotes/origin/main', $base) | Out-Null
    Test-Case '本地缺精确 origin/main 不接受别名、main 或父提交' -Mode LocalCheck -Checkout $goodHead -Code 128 -Marker '基线不可用'
    Test-Case '本地显式分叉基线仅查增量' -Mode LocalCheck -Checkout $goodHead -BaseRef $base -Marker "$base..$goodHead"
    Invoke-Git @('update-ref', 'refs/remotes/origin/main', $base) | Out-Null
    Test-Case '本地用固定 origin/main 与实际 HEAD' -Mode LocalCheck -Checkout $goodHead -Marker "$base..$goodHead"
    Test-Case '手动 CI 验证 checkout 并保持增量基线' -Event workflow_dispatch -Checkout $goodHead -Marker "$base..$goodHead"
    Test-Case '全历史审计仍报告旧坏标题' -Mode HistoryAudit -Checkout $goodHead -Code 1 -Marker $legacyTitle -NoScan

    # 此无秘密夹具文件只在合并树/基线，不在真实 PR head；全跟踪文件检查仍必须拦截。
    Invoke-Git @('checkout', '-q', '--detach', $base) | Out-Null
    Set-Content -LiteralPath '.env.fixture' -Value 'fixture file with no secret'
    Invoke-Git @('add', '-f', '.env.fixture') | Out-Null
    $blockedTree = Invoke-Git @('write-tree')
    $blockedBase = New-FixtureCommit $blockedTree $goodTitle @($base)
    $blockedMerge = New-FixtureCommit $blockedTree 'Merge synthetic privacy fixture' @($blockedBase, $goodHead)
    Test-Case '检出合并树上基线独有的禁用文件仍拦截' -Checkout $blockedMerge -Payload (New-Pr $blockedBase $goodHead) -Code 1 -Marker '敏感凭据或密钥文件' -NoScan
    Test-Case '合法空范围仍对全部跟踪文件执行卫生门禁' -Checkout $blockedBase -Payload (New-Pr $blockedBase $blockedBase) -Code 1 -Marker '敏感凭据或密钥文件' -NoScan
    Assert-LocalCheckAllPropagatesSelfTestFailure $base
  } finally {
    Pop-Location
  }

  # 让源分支至少有两条提交，以便实际验证深度截断。
  Invoke-Git @('-C', $repo, 'update-ref', 'refs/heads/main', $base) | Out-Null
  $shallow = Join-Path $temp 'shallow # % 夹具'
  # 不把 Unix 路径强转成 URI；--no-local 强制使用 Git 传输协议，使本地路径也遵守 --depth。
  Invoke-Git @('clone', '-q', '--depth=1', '--branch=main', '--no-local', '--', $repo, $shallow) | Out-Null
  Push-Location -LiteralPath $shallow
  try {
    if ((Invoke-Git @('rev-parse', '--is-shallow-repository')) -cne 'true' -or
        (Invoke-Git @('rev-list', '--count', 'HEAD')) -cne '1') {
      throw 'Git 未生成深度为 1 的真实浅克隆。'
    }
    Test-Case '浅历史即使端点相同仍失败' -Checkout $base -Payload (New-Pr $base $base) -Code 1 -Marker '浅克隆'
  } finally {
    Pop-Location
  }
  Write-Host "✓ Git Emoji 范围与隐私回归全部通过（$checks 项）" -ForegroundColor Green
} finally {
  foreach ($name in $previous.Keys) { [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process') }
  # Git 在 Windows 将 loose objects 标为只读；仅清理本进程建立的唯一夹具目录。
  Remove-Item -LiteralPath $temp -Recurse -Force -Confirm:$false
}
exit 0
