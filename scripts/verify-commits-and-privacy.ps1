param(
  [ValidateSet("PreCommit", "CommitMsg", "CiCheck", "LocalCheck", "HistoryAudit")]
  [string]$Mode = "CiCheck",
  [string]$CommitMsgFile = "",
  [string]$BaseRef = "refs/remotes/origin/main"
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

# 允许的 Git Emoji + Conventional Commits 正则（兼容 Unicode FE0F 变体选择符）
$CommitPattern = '^(?:🎉|✨|🐛|♻\uFE0F?|⚡\uFE0F?|💄|🎨|📝|✅|🔧|👷|🔒\uFE0F?) (?:init|feat|fix|refactor|perf|ui|style|docs|test|chore|ci|security)(?:\([a-z0-9_/-]+\))?!?: .{4,72}$'
$DisallowedVague = ':\s*(?:wip|update|fix|test|temp|changes|commit)\s*$'

function Test-CommitSubject([string]$Subject, [string]$ContextLabel) {
  if ([string]::IsNullOrWhiteSpace($Subject)) {
    Write-Host "❌ [$ContextLabel] 提交标题不能为空。" -ForegroundColor Red
    return $false
  }
  if ($Subject -match '^Merge\s+' -or $Subject -match '^Revert\s+') {
    return $true
  }
  if ($Subject -notmatch $CommitPattern -or $Subject -imatch $DisallowedVague) {
    Write-Host "❌ [$ContextLabel] 提交信息不符合 Soxu Git Emoji 规范：$Subject" -ForegroundColor Red
    Write-Host "正确格式：<emoji> <type>(<scope>): <中文简明描述>（描述 4~72 字，禁止 wip/update 等含糊词）" -ForegroundColor Yellow
    Write-Host "示例：" -ForegroundColor Cyan
    Write-Host "  🎉 init: 初始化 Soxu 全栈工作区与工程治理基座"
    Write-Host "  ✨ feat(protocol): 新增增量事件游标与断线追平协议帧"
    Write-Host "  🐛 fix(magpie): 修复未安装 Magpie 时的原生配置目录探测逻辑"
    Write-Host "  💄 ui(desktop): 更新 GPUI 工作台深色主题对比度令牌"
    Write-Host "允许的类型映射：🎉 init | ✨ feat | 🐛 fix | ♻️ refactor | ⚡ perf | 💄 ui | 🎨 style | 📝 docs | ✅ test | 🔧 chore | 👷 ci | 🔒️ security"
    return $false
  }
  return $true
}

function Invoke-EmojiGit([string[]]$Arguments, [string]$FailureMessage) {
  # 原生 Git 非零必须显式处理；不能把失败后的空 stdout 当作合法空范围。
  $PSNativeCommandUseErrorActionPreference = $false
  $output = git --no-replace-objects @Arguments
  if ($LASTEXITCODE -ne 0) {
    Write-Host "❌ $FailureMessage（Git exit $LASTEXITCODE）" -ForegroundColor Red
    exit $LASTEXITCODE
  }
  return $output
}

function Assert-CompleteHistory {
  $shallow = Invoke-EmojiGit @('rev-parse', '--is-shallow-repository') '无法确认 Git 历史完整'
  if ($shallow -cne 'false') { throw '浅克隆不可用于 Git Emoji 门禁或历史审计。' }
}

function Get-EventCommit($Value, [string]$Field) {
  # 事件只接受完整 SHA-1（GitHub Actions 提供的对象身份），不接受 ref 或修订表达式。
  if ($Value -isnot [string] -or $Value -notmatch '\A[0-9a-fA-F]{40}\z' -or $Value -match '\A0{40}\z') {
    throw "事件字段 $Field 缺失或不是有效的非零完整 SHA。"
  }
  $kind = Invoke-EmojiGit @('cat-file', '-t', $Value) "事件字段 $Field 的 Git 对象不存在或不可读"
  if ($kind -cne 'commit') { throw "事件字段 $Field 必须指向 commit 对象。" }
  return $Value.ToLowerInvariant()
}

function Get-LocalBaseCommit {
  if ([string]::IsNullOrWhiteSpace($BaseRef)) { throw '本地 Git Emoji 基线不能为空。' }
  $baseError = '本地 Git Emoji 基线不可用；请提供有效的 -BaseRef 或更新 refs/remotes/origin/main'
  $revision = if ($BaseRef -ceq 'refs/remotes/origin/main') {
    Invoke-EmojiGit @('show-ref', '--verify', '--hash', $BaseRef) $baseError
  } else { $BaseRef }
  return (Invoke-EmojiGit @('rev-parse', '--verify', '--end-of-options', "$revision^{commit}") $baseError)
}

function Get-CheckoutCommit {
  return (Invoke-EmojiGit @('rev-parse', '--verify', 'HEAD^{commit}') '无法解析实际 checkout 的 HEAD')
}

function Get-EventRange {
  $eventName = $env:GITHUB_EVENT_NAME
  if ($eventName -cnotin @('pull_request', 'push', 'workflow_dispatch')) {
    throw '缺失或不支持的 GitHub CI 事件。'
  }
  $expectedCheckout = Get-EventCommit $env:GITHUB_SHA 'GITHUB_SHA'
  $checkout = Get-CheckoutCommit
  if ($checkout -cne $expectedCheckout) { throw '实际 checkout 与事件 GITHUB_SHA 不匹配。' }

  if ($eventName -ceq 'workflow_dispatch') {
    # 手动事件没有 before 或 PR 端点，仍绑定事件 checkout；使用手动增量入口同一基线。
    return @{ Base = Get-LocalBaseCommit; Head = $checkout; Title = $null }
  }

  if ([string]::IsNullOrWhiteSpace($env:GITHUB_EVENT_PATH)) { throw '缺失 GitHub 事件 payload 路径。' }
  $payload = Get-Content -LiteralPath $env:GITHUB_EVENT_PATH -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
  if ($payload -isnot [System.Collections.IDictionary]) { throw 'GitHub 事件 payload 必须是 JSON 对象。' }
  if ($eventName -ceq 'pull_request') {
    $pr = $payload.pull_request
    if ($pr -isnot [System.Collections.IDictionary] -or
        $pr.base -isnot [System.Collections.IDictionary] -or $pr.head -isnot [System.Collections.IDictionary]) {
      throw '事件 payload 缺失 pull_request.base 或 pull_request.head 对象。'
    }
    $base = Get-EventCommit $pr.base.sha 'pull_request.base.sha'
    $head = Get-EventCommit $pr.head.sha 'pull_request.head.sha'
    if ($pr.title -isnot [string] -or [string]::IsNullOrWhiteSpace($pr.title)) {
      throw '事件字段 pull_request.title 缺失或为空。'
    }
    # 原 checkout 保持为 GitHub 合成合并树，仅 Emoji 日志范围改用事件中的真实 PR 端点。
    if ($base -cne $head -or $checkout -cne $head) {
      $parents = Invoke-EmojiGit @('show', '-s', '--format=%P', $checkout, '--') '无法读取 PR 合并提交的父提交'
      if ($parents -cne "$base $head") { throw 'PR checkout 的合并父提交与事件 base/head 不匹配。' }
    }
    return @{ Base = $base; Head = $head; Title = $pr.title }
  }

  if ($payload.ref -isnot [string] -or $payload.ref -cne 'refs/heads/main') {
    throw 'push 事件缺失 ref 或不是本工作流支持的 main 推送。'
  }
  $before = Get-EventCommit $payload.before 'push.before'
  $after = Get-EventCommit $payload.after 'push.after'
  if ($after -cne $checkout) { throw 'push.after 与实际 checkout 不匹配。' }
  Invoke-EmojiGit @('merge-base', '--is-ancestor', $before, $after) '拒绝 main 非快进推送或无法确认拓扑' | Out-Null
  return @{ Base = $before; Head = $after; Title = $null }
}

function Invoke-EmojiLogCheck([string]$Revision, [string]$ContextLabel) {
  # 包含 SHA，空标题也会占一条记录，不会因空行过滤而放行。
  $commits = Invoke-EmojiGit @('-c', 'i18n.logOutputEncoding=utf-8', '-c', 'core.quotepath=false', 'log', '--format=%H %s', $Revision, '--') '无法读取 Git Emoji 提交标题'
  $valid = $true
  foreach ($line in $commits) {
    $sha, $subject = $line -split ' ', 2
    if (-not (Test-CommitSubject -Subject "$subject".Trim() -ContextLabel "$ContextLabel $sha")) { $valid = $false }
  }
  if (-not $valid) { exit 1 }
}

function Invoke-PrivacyAndFileHygieneCheck([bool]$StagedOnly) {
  $files = if ($StagedOnly) {
    git diff --cached --name-only --diff-filter=ACMR
  } else {
    git ls-files
  }
  if ($LASTEXITCODE -ne 0) { throw "无法枚举隐私检查所需文件（Git exit $LASTEXITCODE）。" }

  $forbiddenFileRegex = '(?i)(^|[\\/])(\.env(\..+)?|redact\.key|local-credential|daemon-keypair\.json|caller-keys\.json|logins\.json|push-tokens\.json|id_rsa|id_ed25519|.*\.(pem|key|p12|pfx))$'
  $personalPathRegex = '(?i)([a-z]:[\\/]+users[\\/]+(?!public\b|default\b|runneradmin\b|example\b|<)[a-z0-9._-]{2,}[\\/]+|(?:/Users/|/home/)(?!runner\b|ubuntu\b|root\b|paseo\b|example\b|user\b|<)[a-z0-9._-]{2,}/)'

  foreach ($f in $files) {
    if ([string]::IsNullOrWhiteSpace($f)) { continue }
    if ($f -eq ".env.example") { continue }

    if ($f -match $forbiddenFileRegex) {
      Write-Error "❌ [隐私/安全拦截] 检测到禁止提交的敏感凭据或密钥文件：$f"
      exit 1
    }

    if (Test-Path -LiteralPath $f -PathType Leaf) {
      $item = Get-Item -LiteralPath $f -Force
      if ($item.Length -gt 5MB) {
        Write-Error "❌ [大文件拦截] 文件超过 5MB 上限，请检查是否误提交构建产物或二进制包：$f ($([math]::Round($item.Length / 1MB, 2)) MB)"
        exit 1
      }

      if ($f -notin @(".gitleaks.toml", "scripts/verify-commits-and-privacy.ps1") -and $item.Extension -notin @(".png", ".ico", ".woff2", ".pdf", ".zip", ".7z")) {
        $raw = Get-Content -LiteralPath $f -Raw -Force -ErrorAction SilentlyContinue
        if ($null -ne $raw -and $raw -match $personalPathRegex) {
          Write-Error "❌ [隐私泄露拦截] 文件 '$f' 中检测到硬编码个人用户目录路径（匹配项：$($Matches[0])），请改用相对路径、环境变量或标准占位符！"
          exit 1
        }
      }
    }
  }

  $gitleaksCmd = Get-Command gitleaks -ErrorAction SilentlyContinue
  if ($gitleaksCmd) {
    if ($StagedOnly) {
      & $gitleaksCmd.Source git --staged --redact --config .gitleaks.toml
    } else {
      & $gitleaksCmd.Source git --redact --config .gitleaks.toml
    }
    if ($LASTEXITCODE -ne 0) {
      Write-Error "❌ [Gitleaks 拦截] 检测到潜在密钥或个人隐私泄露，提交已中止！"
      exit 1
    }
  } elseif ($StagedOnly) {
    Write-Warning "本机未在 PATH 找到 gitleaks，已完成内置路径与敏感文件名检查；强烈建议通过 Scoop 安装 gitleaks。"
  }
}

switch ($Mode) {
  "PreCommit" {
    Invoke-PrivacyAndFileHygieneCheck -StagedOnly $true
    Write-Host "✓ [pre-commit] 隐私防泄露与文件卫生检查通过" -ForegroundColor Green
  }
  "CommitMsg" {
    if (-not (Test-Path -LiteralPath $CommitMsgFile)) {
      Write-Error "未找到提交信息文件：$CommitMsgFile"
      exit 1
    }
    $firstLine = (Get-Content -LiteralPath $CommitMsgFile -Encoding UTF8 | Where-Object { $_ -notmatch '^\s*#' } | Select-Object -First 1)
    if (-not (Test-CommitSubject -Subject "$firstLine".Trim() -ContextLabel "commit-msg")) { exit 1 }
    Write-Host "✓ [commit-msg] Git Emoji 提交规范校验通过" -ForegroundColor Green
  }
  "HistoryAudit" {
    Assert-CompleteHistory
    Invoke-EmojiLogCheck '--all' 'Git History Audit'
    Write-Host '✓ [Git History Audit] 所有可达提交标题均通过 Git Emoji 审计。' -ForegroundColor Green
  }
  default {
    # 隐私仍在原 checkout 枚举全体跟踪文件；绝不把 Emoji 范围传给 Gitleaks。
    Invoke-PrivacyAndFileHygieneCheck -StagedOnly $false
    Assert-CompleteHistory
    $range = if ($Mode -eq 'CiCheck') {
      Get-EventRange
    } else {
      @{ Base = Get-LocalBaseCommit; Head = Get-CheckoutCommit; Title = $null }
    }
    Invoke-EmojiGit @('merge-base', $range.Base, $range.Head) 'Emoji 基线与提交头无共同祖先或无法确认拓扑' | Out-Null
    if ($null -ne $range.Title) {
      if (-not (Test-CommitSubject -Subject $range.Title.Trim() -ContextLabel 'PR Title')) { exit 1 }
    }
    $revision = "$($range.Base)..$($range.Head)"
    Invoke-EmojiLogCheck $revision 'Git Added Commit'
    Write-Host "✓ [$Mode] Git Emoji 增量范围 $revision 与全仓隐私检查通过" -ForegroundColor Green
  }
}
