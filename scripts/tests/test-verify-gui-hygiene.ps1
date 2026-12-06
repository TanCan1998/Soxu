#!/usr/bin/env pwsh
<#
.SYNOPSIS
  `scripts/verify-gui-hygiene.ps1` 正负例回归（#353 E1）。

.DESCRIPTION
  使用临时夹具目录验证：
    - 合规渲染文件放行（正向）；
    - text_ghost / Unicode 图标 / #307·#308 临时文案 / 旧 ui::widgets /
      裸 rgb·hsla / 魔术 px / 裸中文字面量 七类违例均被拦截；
    - 超 750 行渲染文件在 -Strict 下标记阻塞；
    - -EmitBaseline 输出可直接回填的基线片段。
  夹具只落在系统临时目录，绝不触碰真实仓库源码。
#>
$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$scriptPath = Join-Path (Split-Path -Parent $PSScriptRoot) "verify-gui-hygiene.ps1"
if (-not (Test-Path -LiteralPath $scriptPath)) {
  Write-Error "缺少被测脚本: $scriptPath"
  exit 1
}

$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("soxu-gui-hygiene-" + [guid]::NewGuid().ToString("N"))
$failures = [System.Collections.Generic.List[string]]::new()

function New-Fixture([string]$relativePath, [string[]]$lines) {
  $full = Join-Path $tempRoot $relativePath
  $dir = Split-Path -Parent $full
  if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
  Set-Content -LiteralPath $full -Value $lines -Encoding utf8
}

function Invoke-Hygiene([string[]]$extraArgs) {
  $output = & pwsh -NoProfile -File $scriptPath -RepoRoot $tempRoot @extraArgs 2>&1
  return [pscustomobject]@{ ExitCode = $LASTEXITCODE; Output = ($output | Out-String) }
}

function Assert-Contains([string]$name, [string]$text, [string]$needle) {
  if (-not $text.Contains($needle)) {
    $failures.Add("$name：输出未包含 '$needle'")
  }
}

function Assert-Exit([string]$name, [int]$actual, [int]$expected) {
  if ($actual -ne $expected) {
    $failures.Add("$name：退出码 $actual != 期望 $expected")
  }
}

try {
  New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null
  $renderDir = "crates/soxu-desktop/src"

  # 正向：完全合规的渲染文件必须放行。
  New-Fixture "$renderDir/clean.rs" @(
    "use crate::i18n::I18n;",
    "fn clean(i18n: &I18n) -> String {",
    "    let _w = px(8);",
    "    let _h = px(24);",
    "    i18n.t(\`"app.name\`").to_string()",
    "}"
  )
  $positive = Invoke-Hygiene @("-Strict")
  Assert-Exit "正向合规文件" $positive.ExitCode 0

  $cases = @(
    @{ Name = "text_ghost 业务文案"; File = "ghost.rs"; Lines = @("fn a() { let _c = text_ghost(); }"); Needle = "text-ghost" },
    @{ Name = "Unicode 图标占位"; File = "glyph.rs"; Lines = @("fn b() { let _icon = `"▸`"; }"); Needle = "unicode-icon" },
    @{ Name = "#307 临时文案"; File = "temp.rs"; Lines = @("fn c() { let _hint = `"#307 待接线`"; }"); Needle = "temporary-copy" },
    @{ Name = "旧 ui::widgets 引用"; File = "widgets.rs"; Lines = @("use crate::ui::widgets::Button;"); Needle = "legacy-widget" },
    @{ Name = "旧 ui::text_field 引用"; File = "textfield.rs"; Lines = @("use crate::ui::text_field::TextInput;"); Needle = "legacy-widget" },
    @{ Name = "裸 rgb 颜色"; File = "color.rs"; Lines = @("fn d() { let _c = rgb(1, 2, 3); }"); Needle = "raw-color" },
    @{ Name = "裸 hsla 颜色"; File = "alpha.rs"; Lines = @("fn e() { let _c = hsla(0.1, 0.2, 0.3, 0.4); }"); Needle = "raw-color" },
    @{ Name = "魔术 px 数值"; File = "magic.rs"; Lines = @("fn f() { let _w = px(13); }"); Needle = "magic-px" },
    @{ Name = "裸中文字符串"; File = "cjk.rs"; Lines = @("fn g() { let _label = `"保存`"; }"); Needle = "raw-cjk" }
  )

  foreach ($case in $cases) {
    New-Fixture "$renderDir/$($case.File)" $case.Lines
    $result = Invoke-Hygiene @("-Strict")
    Assert-Exit $case.Name $result.ExitCode 1
    Assert-Contains $case.Name $result.Output $case.Needle
    Remove-Item -LiteralPath (Join-Path $tempRoot "$renderDir/$($case.File)") -Force
  }

  # 负向：超 750 行渲染文件在 -Strict 下按阻塞处理。
  $bigLines = @(1..760 | ForEach-Object { "// filler line $_" })
  New-Fixture "$renderDir/huge.rs" $bigLines
  $huge = Invoke-Hygiene @("-Strict")
  Assert-Exit "超 750 行阻塞" $huge.ExitCode 1
  Assert-Contains "超 750 行阻塞" $huge.Output "750"
  Remove-Item -LiteralPath (Join-Path $tempRoot "$renderDir/huge.rs") -Force

  # 基线输出：可回填为 `"path" = count`。
  $baseline = Invoke-Hygiene @("-EmitBaseline")
  Assert-Exit "基线输出" $baseline.ExitCode 0
} finally {
  if (Test-Path -LiteralPath $tempRoot) {
    Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
  }
}

if ($failures.Count -gt 0) {
  Write-Host "[gui-hygiene-test] FAIL：$($failures.Count) 项断言未通过" -ForegroundColor Red
  foreach ($failure in $failures) { Write-Host "  - $failure" -ForegroundColor Red }
  exit 1
}

Write-Host "[gui-hygiene-test] PASS：正向放行 1 项 + 负向拦截 9 项 + 体量阻塞 1 项 + 基线输出 1 项" -ForegroundColor Green
exit 0
