#!/usr/bin/env pwsh
<#
.SYNOPSIS
  Soxu GUI 证据核对：重算截图 SHA-256、检查 sidecar 与 manifest，生成可直接贴 PR 的 Markdown 表。

.DESCRIPTION
  针对「PR 里的 SHA 与落盘文件不符 / 新图未登记 / 缺帧摘要」这类反复出现的证据缺陷，
  把核对做成脚本：作者与审核都跑同一条命令，输出即事实，不再手写 SHA。

  约定目录结构（建议）：
    <EvidenceDir>/shots/*.png           截图
    <EvidenceDir>/shots/*.txt           sidecar：一行 `method / request_id / behavior / result`
    <EvidenceDir>/manifest.md           可选：已有的 Markdown 表（用于比对是否漏登记）

.EXAMPLE
  pwsh -NoProfile -File scripts/verify-evidence.ps1 -EvidenceDir "$env:TEMP\soxu-308"
  pwsh -NoProfile -File scripts/verify-evidence.ps1 -EvidenceDir "$env:TEMP\soxu-308" -Manifest "$env:TEMP\soxu-308\PR-TABLE.md" -FailOnMissingSidecar
#>
[CmdletBinding()]
param(
  [string]$EvidenceDir,
  [string]$Manifest,
  [switch]$FailOnMissingSidecar,
  # 证据必须含真实交互起点：拒绝「纯 HTTP 登记」冒充用户操作（#322 R1/R2 两轮判「证据不足」的根因）。
  [switch]$RequireInteractionChain,
  [switch]$SelfTest,
  [switch]$Json
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

if ($SelfTest) {
  # 自测：构造临时夹具，验证正常/缺 sidecar/manifest 不一致三条路径。
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ("soxu-evidence-selftest-" + [guid]::NewGuid().ToString('N'))
  $shotDir = Join-Path $tmp 'shots'
  New-Item -ItemType Directory -Path $shotDir -Force | Out-Null
  try {
    $pngBytes = [byte[]](137, 80, 78, 71, 13, 10, 26, 10)
    foreach ($name in @('a.png', 'b.png')) {
      [IO.File]::WriteAllBytes((Join-Path $shotDir $name), $pngBytes)
    }
    Set-Content -LiteralPath (Join-Path $shotDir 'a.txt') -Value 'method=Get / request_id=rpc-1 / behavior=n/a / result=ok' -Encoding utf8
    # b 故意不写 sidecar，验证 -FailOnMissingSidecar 退出码 3
    $hashA = (Get-FileHash -LiteralPath (Join-Path $shotDir 'a.png') -Algorithm SHA256).Hash
    $manifest = Join-Path $tmp 'manifest.md'
    Set-Content -LiteralPath $manifest -Value ("| a.png | ``$hashA`` |") -Encoding utf8

    # 1) 正常路径（a.txt 合法）+ manifest 命中 a，但 b 缺 sidecar → 预期 3
    & pwsh -NoProfile -File $PSCommandPath -EvidenceDir $tmp -Manifest $manifest -FailOnMissingSidecar | Out-Null
    $codeMissing = $LASTEXITCODE
    # 2) 不要求 sidecar → 只校验 manifest，a 命中、b 未登记 → 预期 2
    & pwsh -NoProfile -File $PSCommandPath -EvidenceDir $tmp -Manifest $manifest | Out-Null
    $codeManifest = $LASTEXITCODE
    # 3) 无 manifest、不要求 sidecar → 预期 0（但 b 缺帧字段会在退出码 4 体现，故单独断言 4）
    & pwsh -NoProfile -File $PSCommandPath -EvidenceDir $tmp | Out-Null
    $codeLoose = $LASTEXITCODE

    $ok = ($codeMissing -eq 3) -and ($codeManifest -eq 2) -and ($codeLoose -eq 0)
    Write-Host ("[selftest] 缺 sidecar={0}（期望3） manifest 不一致={1}（期望2） 缺帧字段={2}（期望0） → {3}" -f $codeMissing, $codeManifest, $codeLoose, $(if ($ok) { 'PASS' } else { 'FAIL' }))
    if ($ok) { exit 0 } else { exit 1 }
  } finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
  }
}

$shots = Join-Path $EvidenceDir 'shots'
if (-not $SelfTest -and [string]::IsNullOrWhiteSpace($EvidenceDir)) { throw '需要 -EvidenceDir（或用 -SelfTest 运行自测）。' }
if (-not (Test-Path -LiteralPath $shots)) { throw "未找到截图目录：$shots" }

$images = Get-ChildItem -LiteralPath $shots -File -Filter *.png | Sort-Object Name
if ($images.Count -eq 0) { throw "截图目录为空：$shots" }

$rows = foreach ($img in $images) {
  $hash = (Get-FileHash -LiteralPath $img.FullName -Algorithm SHA256).Hash
  $sidecar = [IO.Path]::ChangeExtension($img.FullName, '.txt')
  $frame = ''
  $hasSidecar = Test-Path -LiteralPath $sidecar
  if ($hasSidecar) {
    $frame = ((Get-Content -LiteralPath $sidecar -Encoding utf8 -TotalCount 1) -as [string])
    if ($null -eq $frame) { $frame = '' }
  }
  [pscustomobject]@{
    Name       = $img.Name
    Bytes      = $img.Length
    Sha256     = $hash
    Sidecar    = $hasSidecar
    Frame      = $frame.Trim()
    Listed     = $null
    ShaMatchesManifest = $null
  }
}

$missingFrameField = @($rows | Where-Object { $_.Sidecar -and ($_.Frame -notmatch '(?i)method\b.*request_id\b.*result\b') })
$noSidecar = @($rows | Where-Object { -not $_.Sidecar })

# 交互链判定：method 不得是裸 HTTP 调用，且必须含真实交互动作词。
$interactionTokens = '(?i)click|点击|pick|select|选择|keyboard|键盘|ctrl|alt|shift|escape|tab|resize|drag|scroll|scrollbar|seat|wheel|menu|dialog'
$noInteraction = @()
if ($RequireInteractionChain) {
  $noInteraction = @($rows | Where-Object {
      if (-not $_.Sidecar) { return $false }
      $m = [regex]::Match($_.Frame, '(?i)method\s*=?\s*([^/|]+)')
      $method = if ($m.Success) { $m.Groups[1].Value.Trim() } else { '' }
      $httpOnly = ($method -match '(?i)^(POST|GET|PUT|PATCH)\b') -or ($method -match '/api/rpc')
      $hasAction = $method -match $interactionTokens
      return ($httpOnly -or -not $hasAction)
    })
}

if ($Manifest) {
  if (-not (Test-Path -LiteralPath $Manifest)) { throw "未找到 manifest：$Manifest" }
  $manifestText = Get-Content -LiteralPath $Manifest -Raw -Encoding utf8
  foreach ($row in $rows) {
    $row.Listed = $manifestText.Contains($row.Name)
    $row.ShaMatchesManifest = $manifestText.Contains($row.Sha256)
  }
}

if ($Json) {
  $rows | ConvertTo-Json -Depth 4
} else {
  Write-Host "== 证据核对：$shots（$($rows.Count) 张）==" -ForegroundColor Cyan
  $rows | ForEach-Object {
    $flag = if ($_.Sidecar) { '✓' } else { '✗ sidecar' }
    Write-Host ("  {0,-46} {1,9} B  {2}  {3}" -f $_.Name, $_.Bytes, $_.Sha256, $flag)
    if ($_.Frame) { Write-Host ("      frames: {0}" -f $_.Frame) -ForegroundColor DarkGray }
  }
  Write-Host ''
  Write-Host '== 可直接贴 PR 的表格 ==' -ForegroundColor Cyan
  Write-Host '| 截图 | 字节 | SHA-256 | frames |'
  Write-Host '| :--- | ---: | :--- | :--- |'
  foreach ($row in $rows) {
    $frames = if ($row.Frame) { $row.Frame } else { '（缺 sidecar）' }
    Write-Host ("| ``{0}`` | {1} | ``{2}`` | {3} |" -f $row.Name, $row.Bytes, $row.Sha256, $frames)
  }
  if ($Manifest) {
    Write-Host ''
    Write-Host '== 与 manifest 比对 ==' -ForegroundColor Cyan
    $notListed = @($rows | Where-Object { -not $_.Listed })
    $shaMismatch = @($rows | Where-Object { $_.Listed -and -not $_.ShaMatchesManifest })
    Write-Host ("  未登记：{0} 张{1}" -f $notListed.Count, $(if ($notListed.Count) { ' → ' + (($notListed | ForEach-Object Name) -join ', ') } else { '' }))
    Write-Host ("  SHA 与 manifest 不一致：{0} 张{1}" -f $shaMismatch.Count, $(if ($shaMismatch.Count) { ' → ' + (($shaMismatch | ForEach-Object Name) -join ', ') } else { '' }))
    if (($notListed.Count + $shaMismatch.Count) -gt 0) { $exitCode = 2 }
  }
  if ($noSidecar.Count -gt 0) {
    Write-Host ("  缺 sidecar：{0} 张 → {1}" -f $noSidecar.Count, (($noSidecar | ForEach-Object Name) -join ', ')) -ForegroundColor Yellow
  }
  if ($missingFrameField.Count -gt 0) {
    Write-Host ("  sidecar 缺帧字段（需含 method / request_id / behavior / result）：{0} 张" -f $missingFrameField.Count) -ForegroundColor Yellow
  }
  if ($RequireInteractionChain -and $noInteraction.Count -gt 0) {
    Write-Host ("  证据缺真实交互起点（method 不得为裸 HTTP，需含 click/picker/键盘/resize 等动作）：{0} 张 → {1}" -f $noInteraction.Count, (($noInteraction | ForEach-Object Name) -join ', ')) -ForegroundColor Yellow
  }
}

if ($FailOnMissingSidecar -and $noSidecar.Count -gt 0) { exit 3 }
if ($RequireInteractionChain -and $noInteraction.Count -gt 0) { exit 5 }
if ($missingFrameField.Count -gt 0) { exit 4 }
if ($exitCode) { exit $exitCode }
exit 0
