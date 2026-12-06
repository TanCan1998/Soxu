#!/usr/bin/env pwsh
<#
.SYNOPSIS
  Soxu GUI 视觉卫生防呆门禁（#353 E1）。

.DESCRIPTION
  拦截 Wave B–F 期间最容易回潮的六类视觉/工程违例：
    1. 业务文案使用 text_ghost（对比度不足，仅允许 placeholder / disabled）；
    2. Unicode 字符或 Emoji 冒充结构图标（▸ ▾ ● ⚙ ✕ ↑ …）；
    3. #307 / #308 开发期临时占位文案；
    4. 旧 ui::widgets / ui::text_field 引用；
    5. 非 tokens.rs / palette.rs 中的裸 rgb( / rgba( / hsla(，以及未登记于 tokens 的魔术 px(...)；
    6. 渲染代码中的裸中文字符串字面量（tracing::* 日志除外）。
  另对新增/重构渲染文件输出体量预警：> 500 行 warning；> 750 行时只有「新增文件」
  与 -Strict 模式标记 BLOCK，基准提交前既存的存量文件标 WARN-SIZE 且不阻塞退出。

.PARAMETER Strict
  全仓无豁免检查 crates/soxu-ui/src 与 crates/soxu-desktop/src（Wave F 收口用）。

.PARAMETER BaseRef
  增量模式对比基准，默认自动探测 origin/main → main；两者均无法解析时不再静默回退
  HEAD（那会让门禁变成永远无可比对、永远 PASS），而是显式报错并以退出码 2 结束。

.PARAMETER EmitBaseline
  输出当前全仓违例基线片段（每个渲染文件一行），供维护 $LegacyBaseline。

.EXAMPLE
  pwsh -NoProfile -File scripts/verify-gui-hygiene.ps1
  pwsh -NoProfile -File scripts/verify-gui-hygiene.ps1 -Strict
  pwsh -NoProfile -File scripts/verify-gui-hygiene.ps1 -EmitBaseline
#>
[CmdletBinding()]
param(
  [switch]$Strict,
  [string]$BaseRef = "",
  [switch]$EmitBaseline,
  [switch]$Quiet,
  # 仓库根覆盖：仅夹具测试使用，默认脚本所在仓库。
  [string]$RepoRoot = ""
)

$ErrorActionPreference = "Stop"
# L-011：Windows 无终端 / CP936 管道下必须显式 UTF-8，否则中文字面量判定会乱码。
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$repoRoot = if ([string]::IsNullOrWhiteSpace($RepoRoot)) {
  (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
} else {
  (Resolve-Path -LiteralPath $RepoRoot).Path
}
$scanRoots = @(
  (Join-Path $repoRoot "crates/soxu-ui/src"),
  (Join-Path $repoRoot "crates/soxu-desktop/src")
)
# 精确仓库相对路径白名单：只有「集中词典 / 令牌源 / 生成物」允许承载裸中文与颜色常量。
# 早期版本按叶子名豁免，任何同名文件（如 `crates/soxu-ui/src/theme/i18n.rs`）都会被整文件跳过。
$skipFilePaths = @(
  "crates/soxu-ui/src/labels.rs",
  "crates/soxu-ui/src/theme/tokens.rs",
  "crates/soxu-ui/src/theme/palette.rs",
  "crates/soxu-desktop/src/i18n.rs",
  "crates/soxu-desktop/src/i18n_generated.rs"
)
$skipFileSet = [System.Collections.Generic.HashSet[string]]::new(
  [string[]]$skipFilePaths,
  [System.StringComparer]::OrdinalIgnoreCase
)

# 历史旧文件基线：Wave A1 之前主线既存的违例计数上限。
# 增量模式下这些文件允许保持既有数量，但绝不允许新增；Strict 模式忽略本表。
$LegacyBaseline = [ordered]@{
  "crates/soxu-desktop/src/composer/changes.rs" = 2
  "crates/soxu-desktop/src/composer/chips.rs" = 16
  "crates/soxu-desktop/src/composer/handoff.rs" = 10
  "crates/soxu-desktop/src/composer/metrics.rs" = 1
  "crates/soxu-desktop/src/composer/mod.rs" = 16
  "crates/soxu-desktop/src/composer/permission.rs" = 17
  "crates/soxu-desktop/src/composer/stats.rs" = 14
  "crates/soxu-desktop/src/composer/view.rs" = 2
  "crates/soxu-desktop/src/daemon/endpoint.rs" = 1
  "crates/soxu-desktop/src/daemon/inspector.rs" = 14
  "crates/soxu-desktop/src/daemon/requests.rs" = 16
  "crates/soxu-desktop/src/daemon/worker.rs" = 52
  "crates/soxu-desktop/src/main.rs" = 4
  "crates/soxu-desktop/src/modals/commit.rs" = 2
  "crates/soxu-desktop/src/modals/inspector.rs" = 8
  "crates/soxu-desktop/src/modals/mod.rs" = 4
  "crates/soxu-desktop/src/modals/pairing.rs" = 8
  "crates/soxu-desktop/src/modals/rewind.rs" = 8
  "crates/soxu-desktop/src/onboarding/mod.rs" = 20
  "crates/soxu-desktop/src/onboarding/view.rs" = 4
  "crates/soxu-desktop/src/preview.rs" = 14
  "crates/soxu-desktop/src/right_panel/diff.rs" = 9
  "crates/soxu-desktop/src/right_panel/files.rs" = 10
  "crates/soxu-desktop/src/right_panel/mod.rs" = 105
  "crates/soxu-desktop/src/right_panel/scripts.rs" = 34
  "crates/soxu-desktop/src/right_panel/terminal.rs" = 27
  "crates/soxu-desktop/src/schedules/view.rs" = 2
  "crates/soxu-desktop/src/search/keymap.rs" = 14
  "crates/soxu-desktop/src/search/model.rs" = 24
  "crates/soxu-desktop/src/search/view.rs" = 5
  "crates/soxu-desktop/src/settings/mod.rs" = 75
  "crates/soxu-desktop/src/settings/view.rs" = 20
  "crates/soxu-desktop/src/shell.rs" = 2
  "crates/soxu-desktop/src/shell/chrome.rs" = 1
  "crates/soxu-desktop/src/shell/overlays.rs" = 1
  "crates/soxu-desktop/src/shell/panels.rs" = 3
  "crates/soxu-desktop/src/timeline/cards.rs" = 11
  "crates/soxu-desktop/src/timeline/checkpoint.rs" = 3
  "crates/soxu-desktop/src/timeline/gate.rs" = 4
  "crates/soxu-desktop/src/timeline/model.rs" = 2
  "crates/soxu-desktop/src/timeline/text.rs" = 37
  "crates/soxu-desktop/src/timeline/view.rs" = 1
  "crates/soxu-desktop/src/ui/keyboard.rs" = 4
  "crates/soxu-desktop/src/ui/requests.rs" = 46
  "crates/soxu-desktop/src/ui/session_runtime.rs" = 8
  "crates/soxu-desktop/src/ui/state.rs" = 68
  "crates/soxu-desktop/src/ui/tabs.rs" = 6
  "crates/soxu-desktop/src/ui/text_field.rs" = 4
  "crates/soxu-desktop/src/ui/tree.rs" = 4
  "crates/soxu-desktop/src/ui/views.rs" = 14
  "crates/soxu-desktop/src/ui/widgets.rs" = 23
  "crates/soxu-desktop/src/ui/window_controls.rs" = 6
  "crates/soxu-ui/src/components/mod.rs" = 7
  "crates/soxu-ui/src/frame_probe.rs" = 1
  "crates/soxu-ui/src/scrollbar.rs" = 4
  "crates/soxu-ui/src/text_editor.rs" = 8
  "crates/soxu-ui/src/text_input.rs" = 3
}

# 结构图标禁用字符（任务书 #353 与 MASTER.md §3.3 明列集合）。
$ForbiddenGlyphs = @(
  "▸", "▾", "●", "○", "⏳", "⚡", "🛡", "🔍", "✏", "❯", "🔌", "🤖",
  "⊶", "↺", "✕", "□", "—", "◧", "◨", "⊞", "◐", "⚙", "↳", "↵", "↑",
  "■", "⏹", "⋯"
)
$TemporaryCopyMarkers = @("#307", "#308")

# 4/8px 刻度 + 几何结构常量；其余 px(N) 必须走 tokens。
$AllowedPx = [System.Collections.Generic.HashSet[double]]::new()
foreach ($n in @(0, 1, 2, 4, 6, 8, 12, 16, 20, 24, 32, 40, 48)) { [void]$AllowedPx.Add([double]$n) }
$tokensPath = Join-Path $repoRoot "design-system/soxu/tokens.json"
if (Test-Path -LiteralPath $tokensPath) {
  # 自动登记 tokens.json 中声明的全部 px 维度（sizing / layout / radius / spacing / typography…）。
  $tokensText = Get-Content -LiteralPath $tokensPath -Raw -Encoding UTF8
  foreach ($m in [regex]::Matches($tokensText, '"(\d+(?:\.\d+)?)px"')) {
    [void]$AllowedPx.Add([double]$m.Groups[1].Value)
  }
}

function Get-ChangedRustFiles([string]$Base) {
  $set = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
  $gitArgs = @("-C", $repoRoot, "-c", "core.quotepath=false", "-c", "i18n.logOutputEncoding=utf-8")
  $diff = & git @gitArgs diff --name-only --diff-filter=ACMR $Base 2>$null
  foreach ($line in @($diff)) {
    if (-not [string]::IsNullOrWhiteSpace($line)) { [void]$set.Add(([string]$line).Trim()) }
  }
  $others = & git @gitArgs ls-files -m -o --exclude-standard 2>$null
  foreach ($line in @($others)) {
    if (-not [string]::IsNullOrWhiteSpace($line)) { [void]$set.Add(([string]$line).Trim()) }
  }
  return @($set)
}

# 基准提交里已存在的受管文件集合：用于区分「存量超长文件」与「本轮新增超长文件」。
function Get-BaseFileSet([string]$Base) {
  $set = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
  if ([string]::IsNullOrWhiteSpace($Base)) { return ,$set }
  $gitArgs = @("-C", $repoRoot, "-c", "core.quotepath=false", "-c", "i18n.logOutputEncoding=utf-8")
  $trees = & git @gitArgs ls-tree -r --name-only $Base 2>$null
  foreach ($line in @($trees)) {
    if (-not [string]::IsNullOrWhiteSpace($line)) { [void]$set.Add(([string]$line).Trim()) }
  }
  return ,$set
}

# 解析失败必须 fail-loud：静默回退 HEAD 会让「增量门禁」永远无可比对内容而恒 PASS。
function Resolve-BaseRef([string]$Requested) {
  if (-not [string]::IsNullOrWhiteSpace($Requested)) { return $Requested }
  foreach ($candidate in @("origin/main", "main")) {
    & git -C $repoRoot rev-parse --verify --quiet "$candidate" *> $null
    if ($LASTEXITCODE -eq 0) { return $candidate }
  }
  return ""
}

# 只裁掉真正的行注释：字面量内的 `//`（如 `"https://..."`）不能被当成注释起点，
# 否则该行字面量被截断成未闭合引号，raw-cjk / unicode-icon 等规则会静默漏检。
function Split-CodeAndComment([string]$line) {
  $inString = $false
  $index = 0
  while ($index -lt $line.Length) {
    $ch = $line[$index]
    if ($inString) {
      if ($ch -eq [char]0x5C) { $index += 2; continue }
      if ($ch -eq [char]0x22) { $inString = $false }
      $index++
      continue
    }
    if ($ch -eq [char]0x22) { $inString = $true; $index++; continue }
    if ($ch -eq [char]0x2F -and $index + 1 -lt $line.Length -and $line[$index + 1] -eq [char]0x2F) {
      return $line.Substring(0, $index)
    }
    $index++
  }
  return $line
}

# 透明黑兜底（rgba(0,0,0,0) / rgb(0,0,0)，含任意合理空格）不构成视觉违例：
# 它表达的是「无颜色」，与硬编码品牌色 / 魔术色是两类东西。hsla 不享受该豁免。
function Test-TransparentBlack($ColorMatch) {
  if ($ColorMatch.Groups[1].Value -eq "hsla") { return $false }
  $args = @($ColorMatch.Groups[2].Value -split ',' | ForEach-Object { $_.Trim() })
  if ($args.Count -lt 3) { return $false }
  foreach ($arg in $args) {
    if ($arg -notmatch '^\d+(?:\.\d+)?$') { return $false }
    if ([double]$arg -ne 0) { return $false }
  }
  return $true
}

function Test-RenderFile([string]$relativePath) {
  $normalized = $relativePath.Replace('\', '/')
  if (-not $normalized.EndsWith(".rs")) { return $false }
  if (-not ($normalized.StartsWith("crates/soxu-ui/src/") -or $normalized.StartsWith("crates/soxu-desktop/src/"))) { return $false }
  if ($normalized -match '/tests/' -or $normalized -match '^crates/[^/]+/tests/') { return $false }
  $leaf = Split-Path -Leaf $normalized
  if ($skipFileSet.Contains($normalized)) { return $false }
  # 测试模块拆分文件（*_tests.rs / tests.rs）不参与视觉卫生门禁。
  if ($leaf -match '_tests\.rs$' -or $leaf -eq 'tests.rs') { return $false }
  return $true
}

function Get-StringLiterals([string]$code) {
  foreach ($m in [regex]::Matches($code, '"((?:[^"\\]|\\.)*)"')) { $m.Groups[1].Value }
}

function Get-FileViolations([string]$relativePath) {
  $absolute = Join-Path $repoRoot $relativePath
  if (-not (Test-Path -LiteralPath $absolute)) { return @() }
  $lines = @(Get-Content -LiteralPath $absolute -Encoding UTF8)
  $violations = [System.Collections.Generic.List[object]]::new()

  for ($index = 0; $index -lt $lines.Count; $index++) {
    $raw = $lines[$index]
    if ($raw -match '^\s*#\[cfg\(test\)\]') { break }
    $code = Split-CodeAndComment $raw
    if ([string]::IsNullOrWhiteSpace($code)) { continue }
    $lineNumber = $index + 1
    $literals = @(Get-StringLiterals $code)

    if ($code -match 'text_ghost' -and $code -notmatch 'placeholder|disabled') {
      $violations.Add([pscustomobject]@{ File = $relativePath; Line = $lineNumber; Rule = "text-ghost"; Detail = $code.Trim() })
    }

    foreach ($literal in $literals) {
      foreach ($glyph in $ForbiddenGlyphs) {
        if ($literal.Contains($glyph)) {
          $violations.Add([pscustomobject]@{ File = $relativePath; Line = $lineNumber; Rule = "unicode-icon"; Detail = $literal })
          break
        }
      }
      foreach ($marker in $TemporaryCopyMarkers) {
        if ($literal.Contains($marker)) {
          $violations.Add([pscustomobject]@{ File = $relativePath; Line = $lineNumber; Rule = "temporary-copy"; Detail = $literal })
        }
      }
      if ($code -notmatch 'tracing::' -and $literal -match '[\u4e00-\u9fff]') {
        $violations.Add([pscustomobject]@{ File = $relativePath; Line = $lineNumber; Rule = "raw-cjk"; Detail = $literal })
      }
    }

    if ($code -match 'ui::widgets|ui::text_field') {
      $violations.Add([pscustomobject]@{ File = $relativePath; Line = $lineNumber; Rule = "legacy-widget"; Detail = $code.Trim() })
    }

    if ($code -match '\b(rgba?|hsla)\(') {
      $colorMatches = [regex]::Matches($code, '\b(rgba?|hsla)\(([^()]*)\)')
      # 出现开括号但本行无闭合（跨行写法）时保守报违例，不做透明判定。
      $rawColor = $colorMatches.Count -eq 0
      foreach ($colorMatch in $colorMatches) {
        if (Test-TransparentBlack $colorMatch) { continue }
        $rawColor = $true
      }
      if ($rawColor) {
        $violations.Add([pscustomobject]@{ File = $relativePath; Line = $lineNumber; Rule = "raw-color"; Detail = $code.Trim() })
      }
    }

    foreach ($m in [regex]::Matches($code, 'px\(\s*(\d+(?:\.\d+)?)\s*\)')) {
      $value = [double]$m.Groups[1].Value
      if (-not $AllowedPx.Contains($value)) {
        $violations.Add([pscustomobject]@{ File = $relativePath; Line = $lineNumber; Rule = "magic-px"; Detail = "px($($m.Groups[1].Value)) 未登记于 tokens" })
      }
    }
  }
  return @($violations)
}

function Get-LineCount([string]$relativePath) {
  $absolute = Join-Path $repoRoot $relativePath
  if (-not (Test-Path -LiteralPath $absolute)) { return 0 }
  return @(Get-Content -LiteralPath $absolute -Encoding UTF8).Count
}

# ---- 目标文件集合 ----
$mode = if ($Strict) { "strict" } elseif ($EmitBaseline) { "baseline" } else { "incremental" }
$targets = [System.Collections.Generic.List[string]]::new()
$baseFileSet = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)

if ($Strict -or $EmitBaseline) {
  foreach ($root in $scanRoots) {
    if (-not (Test-Path -LiteralPath $root)) { continue }
    foreach ($file in Get-ChildItem -LiteralPath $root -Recurse -Filter *.rs -File) {
      $relative = [System.IO.Path]::GetRelativePath($repoRoot, $file.FullName).Replace('\', '/')
      if (Test-RenderFile $relative) { $targets.Add($relative) }
    }
  }
  $targets = @($targets | Sort-Object -Unique)
} else {
  $base = Resolve-BaseRef $BaseRef
  if ([string]::IsNullOrWhiteSpace($base)) {
    # fail-loud：静默回退 HEAD 会让「增量门禁」永远无可比对内容而恒 PASS。
    Write-Host "[gui-hygiene][ERROR] 无法解析基准引用（origin/main 与 main 均不可用），请显式传 -BaseRef <ref>" -ForegroundColor Red
    exit 2
  }
  $baseFileSet = Get-BaseFileSet $base
  foreach ($changed in Get-ChangedRustFiles $base) {
    if (Test-RenderFile $changed) { $targets.Add($changed) }
  }
  $targets = @($targets | Sort-Object -Unique)
}

if ($targets.Count -eq 0) {
  if (-not $Quiet) { Write-Host "[gui-hygiene] 模式=$mode：无 GUI 渲染源文件变更，跳过（PASS）" -ForegroundColor DarkGray }
  exit 0
}

# ---- 收集违例与体量 ----
$allViolations = [System.Collections.Generic.List[object]]::new()
$sizeWarnings = [System.Collections.Generic.List[string]]::new()
$sizeExisting = [System.Collections.Generic.List[string]]::new()
$sizeBlocks = [System.Collections.Generic.List[string]]::new()
foreach ($file in $targets) {
  foreach ($v in (Get-FileViolations $file)) { $allViolations.Add($v) }
  $count = Get-LineCount $file
  if ($count -le 500) { continue }
  if ($count -le 750) {
    $sizeWarnings.Add("$file ($count 行 > 500)")
    continue
  }
  # 体量语义：基准提交前已存在（或在 LegacyBaseline 中）的超长文件只告警，
  # 只有「本轮新增」或 -Strict 收口时才按 750 行阻塞。
  $isExisting = -not $Strict -and ($LegacyBaseline.Contains($file) -or $baseFileSet.Contains($file))
  if ($isExisting) {
    $sizeExisting.Add("$file ($count 行 > 750)")
  } else {
    $sizeBlocks.Add("$file ($count 行 > 750)")
  }
}

if ($EmitBaseline) {
  $grouped = $allViolations | Group-Object -Property File | Sort-Object -Property Name
  Write-Output "  # 由 scripts/verify-gui-hygiene.ps1 -EmitBaseline 生成"
  foreach ($group in $grouped) {
    Write-Output ("  `"{0}`" = {1}" -f $group.Name, $group.Count)
  }
  if ($grouped.Count -eq 0) { Write-Output "  # 当前全仓无违例" }
  exit 0
}

$byFile = @{}
foreach ($v in $allViolations) {
  if (-not $byFile.ContainsKey($v.File)) { $byFile[$v.File] = 0 }
  $byFile[$v.File] = $byFile[$v.File] + 1
}

# ---- 与基线比较 ----
$regressions = [System.Collections.Generic.List[string]]::new()
foreach ($file in ($byFile.Keys | Sort-Object)) {
  $allowed = 0
  if (-not $Strict -and $LegacyBaseline.Contains($file)) { $allowed = [int]$LegacyBaseline[$file] }
  if ($byFile[$file] -gt $allowed) {
    $regressions.Add("$file：违例 $($byFile[$file]) 条 > 允许 $allowed 条（新增 $($byFile[$file] - $allowed)）")
  }
}

foreach ($warning in $sizeWarnings) { Write-Host "[gui-hygiene][WARN] 渲染文件体量超 500 行：$warning" -ForegroundColor DarkYellow }
foreach ($existing in $sizeExisting) { Write-Host "[gui-hygiene][WARN-SIZE] 存量渲染文件超 750 行（增量基线豁免，不阻塞退出）：$existing" -ForegroundColor DarkYellow }
foreach ($block in $sizeBlocks) { Write-Host "[gui-hygiene][BLOCK] 渲染文件体量超 750 行：$block" -ForegroundColor Yellow }

if ($regressions.Count -gt 0) {
  Write-Host "[gui-hygiene] 模式=$mode：检查 $($targets.Count) 个文件，发现 $($regressions.Count) 个文件存在新增视觉卫生违例" -ForegroundColor Red
  foreach ($regression in $regressions) { Write-Host "  - $regression" -ForegroundColor Red }
  $limit = 60
  $shown = 0
  foreach ($v in $allViolations) {
    if ($shown -ge $limit) {
      Write-Host "  ...（仅展示前 $limit 条，完整列表请用 -Strict 或修复后重跑）" -ForegroundColor DarkGray
      break
    }
    Write-Host ("  {0}:{1} [{2}] {3}" -f $v.File, $v.Line, $v.Rule, $v.Detail) -ForegroundColor DarkGray
    $shown++
  }
  if ($sizeBlocks.Count -gt 0) {
    Write-Host "[gui-hygiene] 超 750 行新增渲染文件（或 -Strict 收口）按阻塞处理" -ForegroundColor Red
  }
  exit 1
}

if ($sizeBlocks.Count -gt 0) {
  Write-Host "[gui-hygiene] 体量阻塞：$($sizeBlocks.Count) 个新增渲染文件（或 -Strict 收口）超过 750 行" -ForegroundColor Red
  exit 1
}

$glyphCount = @($allViolations | Where-Object { $_.Rule -eq "unicode-icon" }).Count
if (-not $Quiet) {
  Write-Host ("[gui-hygiene] 模式={0}：检查 {1} 个渲染文件，无新增违例（PASS）｜既有基线文件 {2} 个｜存量超长（>750 行）{3} 个仅告警｜Unicode 图标残留 {4} 处待 Wave B+ 清零" -f $mode, $targets.Count, $byFile.Count, $sizeExisting.Count, $glyphCount) -ForegroundColor Green
}
exit 0
