#!/usr/bin/env pwsh
<#
.SYNOPSIS
  `scripts/verify-gui-hygiene.ps1` 正负例回归（#353 E1）。

.DESCRIPTION
  使用临时夹具目录验证：
    - 合规渲染文件放行（正向）；
    - text_ghost / Unicode 图标 / #307·#308 临时文案 / 旧 ui::widgets /
      裸 rgb·hsla / 魔术 px / 裸中文字面量 七类违例均被拦截；
    - 精确路径白名单：`labels.rs` 等集中词典豁免，`theme/i18n.rs` 不再因叶子名豁免；
    - 透明黑兜底 `rgba(0,0,0,0)` / `rgb(0,0,0)` 放行，`hsla` 不享受该豁免；
    - 字符串内 `//`（如 `"https://..."`）不再被当成行注释而漏检；
    - 基准引用无法解析时必须 fail-loud（退出码 2）；
    - 存量 >750 行渲染文件只告警，本轮新增 >750 行才阻塞，-Strict 下一律阻塞；
    - 超 750 行渲染文件在 -Strict 下标记阻塞；
    - -EmitBaseline 输出可直接回填的基线片段；
    - 已提交的历史基线必须为空，使用 PowerShell AST 校验。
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

function Invoke-Hygiene([string[]]$extraArgs, [string]$root = $tempRoot) {
  $output = & pwsh -NoProfile -File $scriptPath -RepoRoot $root @extraArgs 2>&1
  return [pscustomobject]@{ ExitCode = $LASTEXITCODE; Output = ($output | Out-String) }
}

# 夹具仓 Git 调用统一入口：不依赖夹具宿主的全局 user/邮箱配置。
function Invoke-FixtureGit([string]$root, [string[]]$gitArgs) {
  & git -C $root -c user.name=soxu-fixture -c user.email=fixture@example.invalid -c maintenance.auto=false -c gc.auto=0 @gitArgs 2>&1 | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "夹具 git 失败（exit $LASTEXITCODE）：git $($gitArgs -join ' ')" }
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

function Test-LegacyBaselineEmpty([string]$ScriptContent) {
  $tokens = $null
  $errors = $null
  $ast = [System.Management.Automation.Language.Parser]::ParseInput($ScriptContent, [ref]$tokens, [ref]$errors)
  if ($errors.Count -ne 0) { return $false }

  $assignments = @($ast.FindAll({
    param($node)
    $node -is [System.Management.Automation.Language.AssignmentStatementAst] -and
      $node.Left -is [System.Management.Automation.Language.VariableExpressionAst] -and
      $node.Left.VariablePath.UserPath -eq 'LegacyBaseline'
  }, $true))
  if ($assignments.Count -ne 1) { return $false }

  $assignment = $assignments[0]
  if ($assignment.Operator -ne [System.Management.Automation.Language.TokenKind]::Equals -or
      $assignment.Right -isnot [System.Management.Automation.Language.CommandExpressionAst]) {
    return $false
  }

  $hashtableAst = $assignment.Right.Expression
  if ($hashtableAst -is [System.Management.Automation.Language.ConvertExpressionAst] -and
      $hashtableAst.Type.TypeName.FullName -eq 'ordered') {
    $hashtableAst = $hashtableAst.Child
  }
  return ($hashtableAst -is [System.Management.Automation.Language.HashtableAst] -and
    $hashtableAst.KeyValuePairs.Count -eq 0)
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

  # 精确路径白名单：集中词典 `labels.rs` 可以承载裸中文与颜色常量。
  $labelsDir = "crates/soxu-ui/src"
  New-Fixture "$labelsDir/labels.rs" @(
    "pub fn label() -> &'static str {",
    "    `"保存`"",
    "}",
    "fn overlay() -> u32 { rgba(0, 0, 0, 0.5) }"
  )
  $exempt = Invoke-Hygiene @("-Strict")
  Assert-Exit "集中词典 labels.rs 豁免" $exempt.ExitCode 0
  if ($exempt.Output.Contains("raw-cjk") -or $exempt.Output.Contains("raw-color")) {
    $failures.Add("集中词典 labels.rs 豁免：输出仍包含 raw-cjk / raw-color")
  }
  Remove-Item -LiteralPath (Join-Path $tempRoot "$labelsDir/labels.rs") -Force

  # 同名叶子文件不再搭便车：`theme/i18n.rs` 必须照常被检查。
  New-Fixture "$labelsDir/theme/i18n.rs" @("fn t() -> &'static str { `"保存`" }")
  $leafOnly = Invoke-Hygiene @("-Strict")
  Assert-Exit "theme/i18n.rs 不再因叶子名豁免" $leafOnly.ExitCode 1
  Assert-Contains "theme/i18n.rs 不再因叶子名豁免" $leafOnly.Output "raw-cjk"
  Remove-Item -LiteralPath (Join-Path $tempRoot "$labelsDir/theme/i18n.rs") -Force

  # 透明黑兜底放行；hsla 不属于透明黑，仍应报违例。
  New-Fixture "$renderDir/transparent.rs" @(
    "fn backdrop() {",
    "    let _a = rgba(0, 0, 0, 0.0);",
    "    let _b = rgb(0, 0, 0);",
    "    let _c = rgba(0,0,0,0);",
    "}"
  )
  $transparent = Invoke-Hygiene @("-Strict")
  Assert-Exit "透明黑兜底放行" $transparent.ExitCode 0
  Remove-Item -LiteralPath (Join-Path $tempRoot "$renderDir/transparent.rs") -Force

  # 字符串内 `//` 不得被当成注释起点：否则 `"https://保存"` 会被截成未闭合引号而漏检。
  New-Fixture "$renderDir/url.rs" @("fn link() -> &'static str { `"https://保存`" }")
  $urlLiteral = Invoke-Hygiene @("-Strict")
  Assert-Exit "字面量内 // 不截断" $urlLiteral.ExitCode 1
  Assert-Contains "字面量内 // 不截断" $urlLiteral.Output "raw-cjk"
  Remove-Item -LiteralPath (Join-Path $tempRoot "$renderDir/url.rs") -Force

  # 基准解析失败必须 fail-loud：禁止静默回退 HEAD 把门禁变成永远 PASS。
  $noRepo = Join-Path $tempRoot "no-git-repo"
  New-Item -ItemType Directory -Path $noRepo -Force | Out-Null
  $noRef = Invoke-Hygiene @() $noRepo
  Assert-Exit "基准解析失败 fail-loud" $noRef.ExitCode 2
  Assert-Contains "基准解析失败 fail-loud" $noRef.Output "-BaseRef"

  # 体量语义：存量 >750 行只告警，本轮新增 >750 行才阻塞。
  $gitRepo = Join-Path $tempRoot "git-fixture"
  New-Item -ItemType Directory -Path $gitRepo -Force | Out-Null
  Invoke-FixtureGit $gitRepo @("init", "-q", "--initial-branch=main")
  $legacyLines = @(1..760 | ForEach-Object { "// legacy filler $_" })
  New-Fixture "git-fixture/crates/soxu-ui/src/legacy_view.rs" $legacyLines
  Invoke-FixtureGit $gitRepo @("add", "-A")
  Invoke-FixtureGit $gitRepo @("commit", "-q", "-m", "fixture: 存量超长文件")
  Add-Content -LiteralPath (Join-Path $gitRepo "crates/soxu-ui/src/legacy_view.rs") -Value "// touched" -Encoding utf8
  $existingBig = Invoke-Hygiene @("-BaseRef", "HEAD") $gitRepo
  Assert-Exit "存量超 750 行不阻塞" $existingBig.ExitCode 0
  Assert-Contains "存量超 750 行不阻塞" $existingBig.Output "WARN-SIZE"

  $freshLines = @(1..760 | ForEach-Object { "// fresh filler $_" })
  New-Fixture "git-fixture/crates/soxu-ui/src/fresh_view.rs" $freshLines
  $newBig = Invoke-Hygiene @("-BaseRef", "HEAD") $gitRepo
  Assert-Exit "新增超 750 行阻塞" $newBig.ExitCode 1
  Assert-Contains "新增超 750 行阻塞" $newBig.Output "[BLOCK]"

  # Wave F1 收口：历史基线必须保持为空，防止重新引入文件级违例豁免。
  $scriptText = Get-Content -LiteralPath $scriptPath -Raw -Encoding utf8
  if (-not (Test-LegacyBaselineEmpty $scriptText)) {
    $failures.Add("历史基线必须为空：不得重新引入渲染文件级豁免")
  }

  $commentedNonEmpty = @'
$LegacyBaseline = [ordered]@{
  # 前导注释
  "crates/soxu-desktop/src/foo.rs" = 1
}
'@
  $nonEmptyBaselineCases = @(
    @{ Name = "含前导注释的非空基线"; Source = $commentedNonEmpty },
    @{ Name = "含单引号键的非空基线"; Source = '$LegacyBaseline = [ordered]@{ ''crates/soxu-desktop/src/foo.rs'' = 1 }' },
    @{ Name = "缺少基线赋值"; Source = '# $LegacyBaseline = [ordered]@{}' },
    @{ Name = "含语法错误的基线脚本"; Source = '$LegacyBaseline = [ordered]@{}; if (' }
  )
  foreach ($case in $nonEmptyBaselineCases) {
    if (Test-LegacyBaselineEmpty $case.Source) {
      $failures.Add("$($case.Name)：不应通过空基线校验")
    }
  }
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

Write-Host "[gui-hygiene-test] PASS：正向放行 1 项 + 负向拦截 9 项 + 体量阻塞 1 项 + 基线输出 1 项 + 白名单/透明黑///字面量/基准 fail-loud/存量体量 7 项 + 空基线 AST 正向 1 项和负向 4 项" -ForegroundColor Green
exit 0
