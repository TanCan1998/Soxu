# 历史兼容脚本：旧版 Pi 派发包装。按 AGENTS.md 第三章第 4 条，新派发统一改用
# scripts/paseo-run-claude.ps1（--provider claude + auto/deepseek-v4.1-flash-1214[1m] + high）。
param(
  [Parameter(Mandatory)][string]$WorkspaceId,
  [Parameter(Mandatory)][string]$WorkspacePath,
  [Parameter(Mandatory)][string]$Prompt,
  [string]$Model = "magpie/group/coding-high",
  [string]$Thinking = "high",
  [string]$Title,
  [string]$TargetDir,
  [string[]]$ExtraEnv = @(),
  [string]$ControlScript = (Join-Path $PSScriptRoot "paseo-ctl.ps1")
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $WorkspacePath -PathType Container)) {
  throw "目标工作区目录不存在：$WorkspacePath"
}

$resolvedWorkspace = (Resolve-Path -LiteralPath $WorkspacePath).Path
$miseCmd = Get-Command mise -ErrorAction Stop

# 1. 确保目标工作树已信任 mise.toml，避免 mise exec / shim 拒绝加载或回退全局配置
& $miseCmd.Source trust $resolvedWorkspace | Out-Null
if ($LASTEXITCODE -ne 0) {
  throw "对目标工作区执行 mise trust 失败：$resolvedWorkspace"
}

# 2. 按项目 mise.toml 导出干净环境（仅隔离 java/maven，保留 mise python 供子代理使用）
$env:MISE_DISABLE_TOOLS = "java,maven"
$miseOutput = (& $miseCmd.Source -C $resolvedWorkspace env --json 2>&1)
if ($LASTEXITCODE -ne 0) {
  throw "读取目标工作区 mise env --json 失败：$($miseOutput | Out-String)"
}
# 仅提取标准输出文本，防止 `mise WARN` 等 stderr 行污染 JSON
$miseStdout = (($miseOutput | Where-Object { $_ -isnot [System.Management.Automation.ErrorRecord] }) | Out-String)
$miseEnv = $miseStdout | ConvertFrom-Json -ErrorAction Stop

$envPairs = [System.Collections.Generic.List[string]]::new()
$envPairs.Add("MISE_DISABLE_TOOLS=java,maven")
$envPairs.Add("PNPM_CONFIG_MANAGE_PACKAGE_MANAGER_VERSIONS=false")
$envPairs.Add("PYTHONUTF8=1")
$envPairs.Add("PYTHONIOENCODING=utf-8")

function Resolve-InstalledNodeDir {
  param(
    [Parameter(Mandatory)][string]$WorkspaceRoot,
    [Parameter(Mandatory)][object]$MiseEnv
  )
  $readScript = Join-Path $PSScriptRoot "read-mise-versions.ps1"
  if (-not (Test-Path -LiteralPath $readScript -PathType Leaf)) {
    return $null
  }
  $verRaw = & pwsh -NoProfile -File $readScript -RepoRoot $WorkspaceRoot -Json 2>$null
  if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace(($verRaw | Out-String))) {
    return $null
  }
  $nodeVersion = [string]((($verRaw | Out-String) | ConvertFrom-Json).node.version)
  if ([string]::IsNullOrWhiteSpace($nodeVersion)) {
    return $null
  }

  $installRoots = [System.Collections.Generic.List[string]]::new()
  if (-not [string]::IsNullOrWhiteSpace($env:MISE_INSTALLS_DIR)) {
    $installRoots.Add($env:MISE_INSTALLS_DIR)
  }
  if (-not [string]::IsNullOrWhiteSpace($env:MISE_DATA_DIR)) {
    $installRoots.Add((Join-Path $env:MISE_DATA_DIR "installs"))
  }
  $pnpmProp = $MiseEnv.PSObject.Properties["PNPM_HOME"]
  if ($pnpmProp -and -not [string]::IsNullOrWhiteSpace([string]$pnpmProp.Value)) {
    $dataDir = Split-Path -Parent (Split-Path -Parent ([string]$pnpmProp.Value))
    if (-not [string]::IsNullOrWhiteSpace($dataDir)) {
      $installRoots.Add((Join-Path $dataDir "installs"))
    }
  }
  $cargoProp = $MiseEnv.PSObject.Properties["CARGO_HOME"]
  if ($cargoProp -and -not [string]::IsNullOrWhiteSpace([string]$cargoProp.Value)) {
    $dataDir = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent ([string]$cargoProp.Value)))
    if (-not [string]::IsNullOrWhiteSpace($dataDir)) {
      $installRoots.Add((Join-Path $dataDir "installs"))
    }
  }

  $isWin = [System.IO.Path]::DirectorySeparatorChar -eq '\'
  foreach ($root in ($installRoots | Select-Object -Unique)) {
    $verDir = Join-Path (Join-Path $root "node") $nodeVersion
    $candidates = if ($isWin) { @($verDir, (Join-Path $verDir "bin")) } else { @((Join-Path $verDir "bin"), $verDir) }
    foreach ($dir in $candidates) {
      $exe = Join-Path $dir $(if ($isWin) { "node.exe" } else { "node" })
      if (Test-Path -LiteralPath $exe -PathType Leaf) {
        return $dir
      }
    }
  }
  return $null
}

$installedNodeDir = Resolve-InstalledNodeDir -WorkspaceRoot $resolvedWorkspace -MiseEnv $miseEnv

$allowedKeys = @(
  "CARGO_HOME",
  "RUSTUP_HOME",
  "RUSTUP_TOOLCHAIN",
  "RUSTUP_DIST_SERVER",
  "RUSTUP_UPDATE_ROOT",
  "CARGO_TARGET_DIR",
  "PNPM_HOME",
  "GOPROXY",
  "Path"
)

foreach ($key in $allowedKeys) {
  $prop = $miseEnv.PSObject.Properties[$key]
  if ($prop -and -not [string]::IsNullOrWhiteSpace([string]$prop.Value)) {
    $value = [string]$prop.Value
    $outKey = $key
    if ($key -eq "CARGO_TARGET_DIR" -and -not [string]::IsNullOrWhiteSpace($TargetDir)) {
      $value = $TargetDir
    }
    if ($key -eq "Path") {
      $isWin = [System.IO.Path]::DirectorySeparatorChar -eq '\'
      # Paseo 服务端使用大小写敏感的 Object.assign({}, process.env, overlay)；
      # Windows 上守护进程 baseEnv 键名通常为 Path，必须输出 Path 才能精确覆写。
      $outKey = if ($isWin) { "Path" } else { "PATH" }
      if (-not [string]::IsNullOrWhiteSpace($installedNodeDir)) {
        $sep = [System.IO.Path]::PathSeparator
        $parts = @($value.Split($sep) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
        $normNode = $installedNodeDir.Replace('\', '/').TrimEnd('/')
        $alreadyHas = $parts | Where-Object { $_.Replace('\', '/').TrimEnd('/') -ieq $normNode } | Select-Object -First 1
        if (-not $alreadyHas) {
          $value = "$installedNodeDir$sep$value"
        }
      }
    }
    $envPairs.Add("$outKey=$value")
  }
}

if (-not [string]::IsNullOrWhiteSpace($TargetDir) -and -not ($miseEnv.PSObject.Properties["CARGO_TARGET_DIR"])) {
  $envPairs.Add("CARGO_TARGET_DIR=$TargetDir")
}

foreach ($item in $ExtraEnv) {
  if (-not [string]::IsNullOrWhiteSpace($item)) {
    $envPairs.Add($item)
  }
}

$runArgs = @(
  "run",
  "--no-wait",
  "--json",
  "--workspace", $WorkspaceId,
  "--provider", "pi",
  "--model", $Model,
  "--thinking", $Thinking
)

if (-not [string]::IsNullOrWhiteSpace($Title)) {
  $runArgs += @("--title", $Title)
}

foreach ($pair in $envPairs) {
  $runArgs += @("--env", $pair)
}

$runArgs += $Prompt

& pwsh -NoProfile -File $ControlScript @runArgs
exit $LASTEXITCODE
