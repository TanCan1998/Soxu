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
  [Parameter(Mandatory = $true)][string]$EvidenceDir,
  [string]$Manifest,
  [switch]$FailOnMissingSidecar,
  [switch]$Json
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$shots = Join-Path $EvidenceDir 'shots'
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
  }
}

$missingFrameField = @($rows | Where-Object { $_.Sidecar -and ($_.Frame -notmatch 'method\s*[=/]\s*request_id') })
$noSidecar = @($rows | Where-Object { -not $_.Sidecar })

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
}

if ($FailOnMissingSidecar -and $noSidecar.Count -gt 0) { exit 3 }
if ($missingFrameField.Count -gt 0) { exit 4 }
if ($exitCode) { exit $exitCode }
exit 0
