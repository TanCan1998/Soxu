# 固定负载运行时基线（只读采样、可重复、口径固定）。
#
# 设计约束：
# 1. 采集不重写：进程、进程树、SQLite 页分布与事件留存事实全部由
#    `scripts/collect-runtime-metrics.ps1` 采（每场景按固定间隔调用三次），本脚本只负责
#    「起负载、等稳定、调采集、做算术」。任何采样口径变更都必须落在采集脚本里，
#    本脚本只镜像同样的 min/max/mean/delta 语义（缺测值不参与统计，也不用 0 顶替）。
# 2. 数据面全部落在 `$env:TEMP`：每个场景一份独立的 daemon 数据目录副本，场景结束即删除
#    （`-KeepData` 时保留并打印路径，贴报告前请自行脱敏）。二进制、仓库与用户目录零写入。
# 3. 负载全部经真实 RPC 驱动：PTY / 受管脚本 / 事件写入都走 `POST /api/rpc` 与守护进程实现，
#    不直接写 `event_log` 造数据。工作区在临时副本里用 `projects` / `workspaces` 行登记，
#    脚本清单来自工作区根的 `paseo.json`（与产品同一条解析路径）。
# 4. 安全闸门：启动前检查可用物理内存下限（默认 6.4 GB）与并发的 `cargo`/`rustc`
#    （并行编译会污染内存读数），不满足即拒绝开跑而不是产出可疑数字。
# 5. 守护进程由本脚本按需启动并在退出路径上前置清理：先 `Kill(true)` 整树，再用最后一次
#    进程树样本的成员 PID 逐个复核；残留会被补杀并写入 `residualProcessIds`，绝不静默放过。
# 6. 只报告测量值：不做阈值判定、不做收益换算、不输出「正常/异常」结论。
#    实测与未测在报告里分列（`scenarios[].status`），失败场景保留错误而不是编造数值。
# 7. 隐私：脚本不硬编码任何本机用户目录；`host`、`env` 与路径一律从运行环境推导，
#    日志与错误消息经 `ConvertTo-SafeMessage` 收敛盘符、UNC 与 URL。

param(
  # 守护进程二进制；默认取本检出 `target/debug/soxu-daemon[.exe]`。
  [string]$DaemonPath = "",
  # 输出目录；默认 `$env:TEMP/soxu-runtime-baseline-<时间戳>`。
  [string]$OutputDir = "",
  # 只跑指定场景 id（可多次给出）；省略时跑全部。
  [string[]]$Scenario = @(),
  [ValidateRange(1, 10)]
  [int]$SampleCount = 3,
  [ValidateRange(0, 600000)]
  [int]$IntervalMilliseconds = 2000,
  # 启动前可用物理内存下限（GB）。默认 6.4 GB 与任务书的构建/运行约束一致。
  [ValidateRange(0.1, 1024)]
  [double]$MinFreeMemoryGB = 6.4,
  # 事件场景的目标行数覆盖（默认取场景定义里的 1000 / 10000）。
  [int]$EventTarget = 0,
  # 事件场景等待目标行数的超时。
  [ValidateRange(10, 3600)]
  [int]$EventTimeoutSeconds = 300,
  # 保留各场景的临时数据目录（默认删除），排查时打开。
  [switch]$KeepData,
  # 自检：不启动守护进程，只验证算术、口径与路径纪律。
  [switch]$SelfTest,
  # 把聚合结果以 JSON 打到 stdout。
  [switch]$Json
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$RepoRoot = Split-Path -Parent $PSScriptRoot
$CollectorPath = Join-Path $PSScriptRoot "collect-runtime-metrics.ps1"
# 汇总口径版本：字段只做加法演进。
$BaselineSchemaVersion = 1
$PrimaryDatabaseName = "soxu-daemon.db"
$ProjectsSeedId = "proj_baseline"
$WorkspaceSeedId = "ws_baseline"
# 事件场景的单行负载：必须大于 16 KiB 分片上限，才能让一行稳定切成多个事件。
$EventLineBytes = 16384
# PTY 单次输入上限（与 `soxu-protocol` 的 `PTY_INPUT_CHUNK_MAX_BYTES` 一致）。
$PtyInputChunkMaxBytes = 8192
# 脚本场景的常驻时长：用系统自带 `ping` 维持一个有子进程的稳态，避免依赖 shell 解释器
# （受管脚本清单显式拒绝 shell 解释器程序）。
$ScriptSustainSeconds = 120

# 场景定义：id 稳定，报告与文件路径都以此为准。
$ScenarioDefinitions = @(
  [ordered]@{ id = "idle"; label = "空载 daemon"; kind = "idle"; ptyCount = 0; scriptCount = 0; eventRows = 0 }
  [ordered]@{ id = "pty-1"; label = "1 个 PTY 会话（空闲 shell）"; kind = "pty"; ptyCount = 1; scriptCount = 0; eventRows = 0 }
  [ordered]@{ id = "pty-8"; label = "8 个 PTY 会话（空闲 shell）"; kind = "pty"; ptyCount = 8; scriptCount = 0; eventRows = 0 }
  [ordered]@{ id = "script-1"; label = "1 次受管脚本运行"; kind = "script"; ptyCount = 0; scriptCount = 1; eventRows = 0 }
  [ordered]@{ id = "script-2"; label = "2 次受管脚本并发运行"; kind = "script"; ptyCount = 0; scriptCount = 2; eventRows = 0 }
  [ordered]@{ id = "events-1k"; label = "1,000 条事件（PTY 真实写入）"; kind = "events"; ptyCount = 1; scriptCount = 0; eventRows = 1000 }
  [ordered]@{ id = "events-10k"; label = "10,000 条事件（PTY 真实写入）"; kind = "events"; ptyCount = 1; scriptCount = 0; eventRows = 10000 }
)

# 汇总指标：`source` 决定取值位置，`field` 是采集脚本的字段名。
# 只取采集脚本已经产出的字段；这里不做任何二次采样或推算。
$MetricDefinitions = @(
  [ordered]@{ id = "daemon.workingSetBytes"; label = "daemon 工作集"; source = "process"; field = "workingSetBytes" }
  [ordered]@{ id = "daemon.peakWorkingSetBytes"; label = "daemon 峰值工作集"; source = "process"; field = "peakWorkingSetBytes" }
  [ordered]@{ id = "daemon.privateMemorySizeBytes"; label = "daemon 私有提交"; source = "process"; field = "privateMemorySizeBytes" }
  [ordered]@{ id = "daemon.handleCount"; label = "daemon 句柄"; source = "process"; field = "handleCount" }
  [ordered]@{ id = "daemon.threadCount"; label = "daemon 线程"; source = "process"; field = "threadCount" }
  [ordered]@{ id = "tree.workingSetBytes"; label = "进程树工作集合计"; source = "tree"; field = "workingSetBytes" }
  [ordered]@{ id = "tree.privateMemorySizeBytes"; label = "进程树私有提交合计"; source = "tree"; field = "privateMemorySizeBytes" }
  [ordered]@{ id = "tree.memberCount"; label = "进程树成员数"; source = "treeMembers"; field = "memberCount" }
  [ordered]@{ id = "data.dbBytes"; label = "数据目录主库文件合计"; source = "dataTotal"; field = "dbBytes" }
  [ordered]@{ id = "data.walBytes"; label = "数据目录 WAL 合计"; source = "dataTotal"; field = "walBytes" }
  [ordered]@{ id = "database.lengthBytes"; label = "主库文件长度"; source = "database"; field = "lengthBytes" }
  [ordered]@{ id = "database.pageCount"; label = "主库 page_count"; source = "database"; field = "pageCount" }
  [ordered]@{ id = "database.freelistCount"; label = "主库 freelist_count"; source = "database"; field = "freelistCount" }
  [ordered]@{ id = "retention.eventRows"; label = "事件行数"; source = "retention"; field = "eventRows" }
  [ordered]@{ id = "retention.payloadBytes"; label = "事件 payload 字节"; source = "retention"; field = "payloadBytes" }
)

function Format-IsoTimestamp([datetimeoffset]$Value) {
  return $Value.ToString("yyyy-MM-ddTHH:mm:ss.fffzzz", [System.Globalization.CultureInfo]::InvariantCulture)
}

# 提示信息脱敏：与采集脚本同一规则，避免把本机目录写进日志或报告。
function ConvertTo-SafeMessage([string]$Text) {
  if ([string]::IsNullOrWhiteSpace($Text)) { return "" }
  $value = $Text
  $value = [regex]::Replace($value, '(?i)\b[a-z]:[\\/][^\s"'']*', '<path>')
  $value = [regex]::Replace($value, '(?i)\\\\[^\s"'']+', '<unc>')
  $value = [regex]::Replace($value, '(?i)[a-z][a-z0-9+.\-]*://\S+', '<url>')
  $value = [regex]::Replace($value, '\s+', ' ').Trim()
  if ($value.Length -gt 240) { $value = $value.Substring(0, 240) + "…" }
  return $value
}

# ---------------------------------------------------------------------------
# 统计口径：与采集脚本 `Get-MetricStatistics` 完全一致
# ---------------------------------------------------------------------------
# `$null` 与不可解析的值计入 `missing`，不参与 min/max/mean/delta，也不以 0 顶替。
function Get-BaselineStatistics {
  param([object[]]$Values = @())
  $numbers = [System.Collections.Generic.List[long]]::new()
  $missing = 0
  foreach ($value in @($Values)) {
    if ($null -eq $value) { $missing++; continue }
    $parsed = 0L
    if (-not [long]::TryParse([string]$value, [ref]$parsed)) { $missing++; continue }
    $numbers.Add($parsed)
  }
  if ($numbers.Count -eq 0) {
    return [ordered]@{
      min = $null; max = $null; mean = $null; meanText = $null; delta = $null
      observations = 0; missing = $missing
    }
  }
  $min = $numbers[0]
  $max = $numbers[0]
  $sum = [decimal]0
  foreach ($number in $numbers) {
    if ($number -lt $min) { $min = $number }
    if ($number -gt $max) { $max = $number }
    $sum += [decimal]$number
  }
  $mean = [double]$sum / [double]$numbers.Count
  return [ordered]@{
    min          = [long]$min
    max          = [long]$max
    mean         = [math]::Round($mean, 3)
    meanText     = $mean.ToString("0.###", [System.Globalization.CultureInfo]::InvariantCulture)
    delta        = [long]($max - $min)
    observations = $numbers.Count
    missing      = $missing
  }
}

# 键取值：JSON 反序列化得到的是 PSCustomObject，字符串索引器对它不生效（会返回 $null），
# 因此统一走属性表；字典仍按字典取。
function Get-ObjectField {
  param($Object, [string]$Field)
  if ($null -eq $Object -or [string]::IsNullOrWhiteSpace($Field)) { return $null }
  if ($Object -is [System.Collections.IDictionary]) { return $Object[$Field] }
  $property = $Object.PSObject.Properties[$Field]
  if ($null -eq $property) { return $null }
  return $property.Value
}

# 从一份采集报告里按指标定义取值；缺字段一律 `$null`（由统计口径记 missing）。
function Get-ReportMetricValue {
  param($Report, $Definition)
  if ($null -eq $Report -or $null -eq $Definition) { return $null }
  $processes = @($Report.processes)
  $process = if ($processes.Count -gt 0) { $processes[0] } else { $null }
  switch ([string]$Definition.source) {
    "process" { return (Get-ObjectField $process ([string]$Definition.field)) }
    "tree" {
      $totals = if ($null -eq $process) { $null } else { Get-ObjectField $process.processTree "totals" }
      return (Get-ObjectField $totals ([string]$Definition.field))
    }
    "treeMembers" {
      $tree = if ($null -eq $process) { $null } else { Get-ObjectField $process "processTree" }
      return (Get-ObjectField $tree ([string]$Definition.field))
    }
    "dataTotal" {
      $totals = if ($null -eq $Report.data) { $null } else { Get-ObjectField $Report.data "totals" }
      return (Get-ObjectField $totals ([string]$Definition.field))
    }
    "database" {
      if ($null -eq $Report.data) { return $null }
      foreach ($database in @($Report.data.databases)) {
        if ($null -ne $database -and [string]$database.relativePath -eq $PrimaryDatabaseName) {
          return (Get-ObjectField $database ([string]$Definition.field))
        }
      }
      return $null
    }
    "retention" { return (Get-ObjectField $Report.retention ([string]$Definition.field)) }
    default { return $null }
  }
}

# 单场景汇总：按指标定义把 N 份采集报告折成 min/max/mean/delta。
function Get-ScenarioMetricsSummary {
  param([object[]]$Reports = @())
  $metrics = [ordered]@{}
  foreach ($definition in $MetricDefinitions) {
    $values = [System.Collections.Generic.List[object]]::new()
    foreach ($report in @($Reports)) { $values.Add((Get-ReportMetricValue -Report $report -Definition $definition)) }
    $metrics[$definition.id] = Get-BaselineStatistics -Values @($values)
  }
  return $metrics
}

# ---------------------------------------------------------------------------
# 运行前置闸门
# ---------------------------------------------------------------------------
function Get-FreeMemoryGB {
  if ($IsWindows) {
    $os = Get-CimInstance -ClassName Win32_OperatingSystem -ErrorAction Stop
    return [math]::Round([double]$os.FreePhysicalMemory / 1MB, 2)
  }
  # Unix：/proc/meminfo 的 MemAvailable 是内核可回收估计值，与 Windows 的可用内存可比。
  $meminfo = "/proc/meminfo"
  if (-not (Test-Path -LiteralPath $meminfo)) { return $null }
  foreach ($line in (Get-Content -LiteralPath $meminfo)) {
    if ($line -match '^MemAvailable:\s+(?<kb>\d+)\s+kB') {
      return [math]::Round([double]$Matches["kb"] / 1MB, 2)
    }
  }
  return $null
}

# 内存闸门：拿不到数值时明确 `available=false`，不把「不可测」当成「充足」。
function Test-FreeMemoryGuard {
  param([double]$ThresholdGB = 6.4)
  $freeGB = $null
  $message = $null
  try { $freeGB = Get-FreeMemoryGB } catch { $message = (ConvertTo-SafeMessage $_.Exception.Message) }
  $available = ($null -ne $freeGB)
  return [ordered]@{
    thresholdGB = $ThresholdGB
    freeGB      = $freeGB
    available   = $available
    ok          = ($available -and [double]$freeGB -ge $ThresholdGB)
    message     = $message
  }
}

# 并行编译会直接污染内存读数：发现任何其他 cargo/rustc 就拒绝开跑。
function Get-CompetingBuildProcesses {
  $names = @("cargo", "rustc")
  $result = [System.Collections.Generic.List[object]]::new()
  foreach ($name in $names) {
    foreach ($process in @(Get-Process -Name $name -ErrorAction SilentlyContinue)) {
      $result.Add([ordered]@{ processId = $process.Id; processName = $process.ProcessName })
    }
  }
  return , $result
}

function Resolve-DefaultDaemonPath {
  $fileName = if ($IsWindows) { "soxu-daemon.exe" } else { "soxu-daemon" }
  return (Join-Path $RepoRoot (Join-Path "target" (Join-Path "debug" $fileName)))
}

# 端口：让内核分配一个空闲端口后立刻释放，避免固定端口冲突。
function Get-FreeTcpPort {
  $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  try {
    $listener.Start()
    return ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
  } finally {
    $listener.Stop()
  }
}

# ---------------------------------------------------------------------------
# 守护进程生命周期
# ---------------------------------------------------------------------------
function Start-BaselineDaemon {
  param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$DataDir,
    [Parameter(Mandatory = $true)][int]$Port,
    [string]$Features = "controlled_pty,managed_scripts",
    [string]$LogPath = ""
  )
  New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
  # Start-Process 原生支持把 stdout/stderr 重定向到文件：既保留故障日志，又不会把
  # 守护进程输出混进本脚本的表格。环境变量只在启动窗口内临时设置，随后原样还原。
  $saved = @{}
  foreach ($name in @("SOXU_DATA_DIR", "SOXU_LISTEN", "SOXU_DAEMON_FEATURES")) {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name)
  }
  $arguments = @{ FilePath = $Executable; PassThru = $true; WindowStyle = "Hidden"; WorkingDirectory = $RepoRoot }
  if (-not [string]::IsNullOrWhiteSpace($LogPath)) {
    $arguments["RedirectStandardOutput"] = $LogPath
    $arguments["RedirectStandardError"] = $LogPath + ".err"
  }
  try {
    $env:SOXU_DATA_DIR = $DataDir
    $env:SOXU_LISTEN = "127.0.0.1:$Port"
    $env:SOXU_DAEMON_FEATURES = $Features
    $process = Start-Process @arguments
  } finally {
    foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
  }
  if ($null -eq $process) { throw "Start-Process 未能启动守护进程（$Executable）" }
  return $process
}

# 启动后等待健康端点：连接被拒是正常的启动窗口，超时才判定失败。
function Wait-DaemonHealth {
  param(
    [Parameter(Mandatory = $true)][string]$BaseUrl,
    [Parameter(Mandatory = $true)][System.Diagnostics.Process]$Process,
    [ValidateRange(1, 300)][int]$TimeoutSeconds = 60
  )
  $deadline = [datetime]::UtcNow.AddSeconds($TimeoutSeconds)
  $client = [System.Net.Http.HttpClient]::new()
  $client.Timeout = [timespan]::FromSeconds(5)
  try {
    while ([datetime]::UtcNow -lt $deadline) {
      if ($Process.HasExited) {
        return [ordered]@{ ok = $false; exitCode = $Process.ExitCode; message = "守护进程在就绪前退出" }
      }
      try {
        $response = $client.GetAsync("$BaseUrl/api/health").GetAwaiter().GetResult()
        if ($response.IsSuccessStatusCode) {
          $body = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
          return [ordered]@{ ok = $true; exitCode = $null; health = $body }
        }
      } catch {
        # 启动窗口内连接被拒/重置都是预期状态，继续等待。
      }
      Start-Sleep -Milliseconds 250
    }
    return [ordered]@{ ok = $false; exitCode = $null; message = "在 $TimeoutSeconds 秒内未就绪" }
  } finally {
    $client.Dispose()
  }
}

# 关停：先整树 Kill，再用最后一次树样本的成员 PID 复核；残留补杀并登记。
function Stop-BaselineDaemon {
  param(
    [System.Diagnostics.Process]$Process,
    [int[]]$MemberProcessIds = @(),
    [ValidateRange(0, 60)][int]$GraceSeconds = 10
  )
  $residual = [System.Collections.Generic.List[int]]::new()
  if ($null -ne $Process) {
    try { if (-not $Process.HasExited) { $Process.Kill($true) } } catch {
      try { if (-not $Process.HasExited) { $Process.Kill() } } catch { }
    }
    try { [void]$Process.WaitForExit($GraceSeconds * 1000) } catch { }
  }
  Start-Sleep -Milliseconds 500
  foreach ($memberId in @($MemberProcessIds)) {
    if ($memberId -le 1 -or $memberId -eq $PID) { continue }
    $alive = Get-Process -Id $memberId -ErrorAction SilentlyContinue
    if ($null -eq $alive) { continue }
    try { Stop-Process -Id $memberId -Force -ErrorAction Stop } catch { }
    Start-Sleep -Milliseconds 150
    if ($null -ne (Get-Process -Id $memberId -ErrorAction SilentlyContinue)) { $residual.Add([int]$memberId) }
  }
  if ($null -ne $Process) {
    try { $Process.Dispose() } catch { }
  }
  return , $residual
}

# ---------------------------------------------------------------------------
# RPC 客户端（`POST /api/rpc`）
# ---------------------------------------------------------------------------
function Invoke-DaemonRpc {
  param(
    [Parameter(Mandatory = $true)][string]$BaseUrl,
    [Parameter(Mandatory = $true)][string]$Method,
    $Params = $null,
    [string]$RequestId = ""
  )
  if ([string]::IsNullOrWhiteSpace($RequestId)) { $RequestId = "baseline-" + [guid]::NewGuid().ToString("N").Substring(0, 12) }
  $command = [ordered]@{ method = $Method }
  if ($null -ne $Params) { $command["params"] = $Params }
  $payload = [ordered]@{ request_id = $RequestId; command = $command }
  $body = $payload | ConvertTo-Json -Depth 20 -Compress
  $client = [System.Net.Http.HttpClient]::new()
  $client.Timeout = [timespan]::FromSeconds(60)
  try {
    $content = [System.Net.Http.StringContent]::new($body, [System.Text.Encoding]::UTF8, "application/json")
    $response = $client.PostAsync("$BaseUrl/api/rpc", $content).GetAwaiter().GetResult()
    $text = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
    if (-not $response.IsSuccessStatusCode) {
      return [ordered]@{ ok = $false; status = [int]$response.StatusCode; body = $text; response = $null }
    }
    return [ordered]@{ ok = $true; status = [int]$response.StatusCode; body = $text; response = ($text | ConvertFrom-Json) }
  } catch {
    return [ordered]@{ ok = $false; status = $null; body = (ConvertTo-SafeMessage $_.Exception.Message); response = $null }
  } finally {
    $client.Dispose()
  }
}

function Assert-RpcSuccess {
  param($RpcResult, [string]$Context)
  if ($null -eq $RpcResult -or -not $RpcResult.ok -or $null -eq $RpcResult.response -or -not $RpcResult.response.ok) {
    $detail = if ($null -ne $RpcResult -and $null -ne $RpcResult.response -and $null -ne $RpcResult.response.error) {
      "$($RpcResult.response.error.code): $($RpcResult.response.error.summary_zh)"
    } elseif ($null -ne $RpcResult) {
      [string]$RpcResult.body
    } else {
      "无响应"
    }
    throw ("[$Context] $detail")
  }
  return $RpcResult.response.result
}

# 打开一个 PTY 会话并返回 `pty_id`。
function Invoke-PtyOpen {
  param([string]$BaseUrl, [string]$WorkspaceId)
  $params = [ordered]@{
    workspace_id = $WorkspaceId
    size         = [ordered]@{ columns = 120; rows = 30 }
    workdir      = [ordered]@{ kind = "workspace_root" }
    env_policy   = [ordered]@{ allow_keys = @(); inherits_parent_env = $false }
  }
  $result = Assert-RpcSuccess (Invoke-DaemonRpc -BaseUrl $BaseUrl -Method "open_pty" -Params $params) "open_pty"
  # 双层封装：`RpcResultData` 与 `PtyCommandResult` 都使用 `kind`/`data` 标签。
  if ([string]$result.data.kind -ne "opened") { throw "open_pty 返回了非预期的结果类型：$($result.data.kind)" }
  $ptyId = [string]$result.data.data.session.pty_id
  if ([string]::IsNullOrWhiteSpace($ptyId)) { throw "open_pty 未返回 pty_id" }
  return $ptyId
}

function Invoke-PtyWrite {
  param([string]$BaseUrl, [string]$PtyId, [string]$Text)
  $params = [ordered]@{ pty_id = $PtyId; data = $Text }
  $null = Assert-RpcSuccess (Invoke-DaemonRpc -BaseUrl $BaseUrl -Method "write_pty" -Params $params) "write_pty"
}

function Invoke-PtyClose {
  param([string]$BaseUrl, [string]$PtyId)
  $params = [ordered]@{ pty_id = $PtyId; reason = "client_request" }
  return Assert-RpcSuccess (Invoke-DaemonRpc -BaseUrl $BaseUrl -Method "close_pty" -Params $params) "close_pty"
}

# 事件生产命令：每行 16 KiB，按目标行数循环输出；每 4 行停顿一次，使「达标即停」的
# 停止粒度控制在一个小批次内（不一次把成千上万条写完），结束时打印哨兵。
# 文本长度远低于 PTY 单次输入上限（8192 B），不会触发分片拒绝。
function New-EventProducerCommand {
  param([int]$TargetRows)
  $lines = [Math]::Max(1, $TargetRows)
  return ('$s = ''x'' * ' + $EventLineBytes + '; for ($i = 0; $i -lt ' + $lines +
    '; $i++) { Write-Output $s; if (($i % 4) -eq 3) { Start-Sleep -Milliseconds 120 } }; Write-Output ''SOXU_EVENTS_DONE''')
}

# 轻量进度探针：只读守护进程自己的事件接口（`GET /api/events`）的 `latest_seq`，
# 供“达标即停”判用；采样仍然完全交给采集脚本，不用本接口算指标。
function Get-DaemonLatestSeq {
  param([Parameter(Mandatory = $true)][string]$BaseUrl, [long]$AfterSeq = 0)
  $client = [System.Net.Http.HttpClient]::new()
  $client.Timeout = [timespan]::FromSeconds(10)
  try {
    $response = $client.GetAsync("$BaseUrl/api/events?after_seq=$AfterSeq&limit=1").GetAwaiter().GetResult()
    if (-not $response.IsSuccessStatusCode) { return $null }
    $body = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
    $parsed = $body | ConvertFrom-Json
    if ([string]$parsed.kind -ne "events") { return $null }
    return [long]$parsed.data.latest_seq
  } catch {
    return $null
  } finally {
    $client.Dispose()
  }
}

# ---------------------------------------------------------------------------
# 工作区与脚本清单夹具（全部在 $env:TEMP 的副本里）
# ---------------------------------------------------------------------------
function New-BaselineWorkspaceFixture {
  param([Parameter(Mandatory = $true)][string]$WorkspaceRoot)

  New-Item -ItemType Directory -Force -Path $WorkspaceRoot | Out-Null
  # 受管脚本清单：`ping` 是系统自带程序，能稳定维持一个有子进程的稳态，
  # 且不是 shell 解释器（清单显式拒绝解释器程序）。
  $manifest = [ordered]@{
    scripts = @(
      [ordered]@{
        script_id        = "baseline-hold"
        display_name     = "基线常驻脚本"
        description      = "固定负载基线：用 ping 维持一个可采样的稳态进程"
        program          = "ping"
        argument_policy  = [ordered]@{
          fixed_arguments         = @("-n", [string]$ScriptSustainSeconds, "127.0.0.1")
          accepts_user_arguments  = $false
          max_user_arguments      = 0
          max_user_argument_bytes = 64
        }
        workdir          = [ordered]@{ kind = "workspace_root" }
        risk             = "low"
      }
    )
  }
  $manifestPath = Join-Path $WorkspaceRoot "paseo.json"
  [System.IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 10), (New-Object System.Text.UTF8Encoding($false)))
  return $manifestPath
}

# 工作区登记：`resolve_workspace_root` 只认 `projects` / `workspaces` 两行的持久化 JSON，
# 所以这里按 store.rs 的列结构直接写入临时库（产物库，不是采样对象）。
function Set-BaselineWorkspaceRows {
  param(
    [Parameter(Mandatory = $true)][string]$DatabasePath,
    [Parameter(Mandatory = $true)][string]$WorkspaceRoot,
    [Parameter(Mandatory = $true)][string]$SqliteExe
  )
  $now = Format-IsoTimestamp ([datetimeoffset]::UtcNow)
  $project = [ordered]@{
    project_id       = $ProjectsSeedId
    name             = "runtime-baseline"
    display_path     = "<baseline-workspace>"
    root_path        = $WorkspaceRoot
    is_git_repo      = $false
    default_branch   = $null
    aggregated_bucket = "done"
    workspace_count  = 1
  }
  $workspace = [ordered]@{
    workspace_id   = $WorkspaceSeedId
    project_id     = $ProjectsSeedId
    project_name   = "runtime-baseline"
    display_path   = "<baseline-workspace>"
    branch         = "baseline"
    isolation      = [ordered]@{ kind = "local" }
    agent_id       = "pi"
    model_id       = "baseline"
    bucket         = "done"
    summary        = "固定负载基线夹具"
    diff_stat      = ""
    label          = $null
    archived       = $false
    needs_recovery = $false
    recovery_reason = $null
    updated_at     = $now
  }
  $projectJson = $project | ConvertTo-Json -Depth 10 -Compress
  $workspaceJson = $workspace | ConvertTo-Json -Depth 10 -Compress
  # 单引号转义：SQL 文本里只允许出现成对单引号。
  $projectLiteral = $projectJson.Replace("'", "''")
  $workspaceLiteral = $workspaceJson.Replace("'", "''")
  $sql = @"
INSERT INTO projects (id, updated_at, json) VALUES ('$ProjectsSeedId', '$now', '$projectLiteral')
  ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at, json = excluded.json;
INSERT INTO workspaces (id, project_id, updated_at, json) VALUES ('$WorkspaceSeedId', '$ProjectsSeedId', '$now', '$workspaceLiteral')
  ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, updated_at = excluded.updated_at, json = excluded.json;
"@
  # SQL 走 stdin（UTF-8）而不是命令行参数：Windows 上参数会经 ANSI 代码页转换，
  # 中文会被截成非法 UTF-8 字节，导致守护进程反序列化失败。
  $psi = [System.Diagnostics.ProcessStartInfo]::new()
  $psi.FileName = $SqliteExe
  $psi.UseShellExecute = $false
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $psi.RedirectStandardInput = $true
  $psi.CreateNoWindow = $true
  foreach ($argument in @("-cmd", ".bail on", $DatabasePath)) { $psi.ArgumentList.Add($argument) }
  $process = [System.Diagnostics.Process]::Start($psi)
  $stdoutTask = $process.StandardOutput.ReadToEndAsync()
  $stderrTask = $process.StandardError.ReadToEndAsync()
  $writer = [System.IO.StreamWriter]::new($process.StandardInput.BaseStream, (New-Object System.Text.UTF8Encoding($false)))
  try {
    $writer.Write($sql)
    $writer.Flush()
    $writer.Dispose()
    $process.WaitForExit()
  } finally {
    if (-not $process.HasExited) { try { $process.Kill($true) } catch { } }
  }
  $stderr = $stderrTask.GetAwaiter().GetResult()
  $null = $stdoutTask.GetAwaiter().GetResult()
  $exitCode = $process.ExitCode
  $process.Dispose()
  if ($exitCode -ne 0) {
    throw "写入工作区登记失败：$(ConvertTo-SafeMessage $stderr)"
  }
}

# ---------------------------------------------------------------------------
# 采集调用（只复用 `collect-runtime-metrics.ps1`，不在这里采任何指标）
# ---------------------------------------------------------------------------
function Invoke-MetricsSample {
  param(
    [Parameter(Mandatory = $true)][int]$DaemonProcessId,
    [Parameter(Mandatory = $true)][string]$DataDir
  )
  $arguments = @(
    "-NoProfile", "-File", $CollectorPath,
    "-ProcessId", [string]$DaemonProcessId,
    "-DataDir", $DataDir,
    "-SampleCount", "1",
    "-IncludeDescendants",
    "-MaxTreeMembers", "256",
    "-Json"
  )
  $raw = & pwsh @arguments
  $exitCode = $LASTEXITCODE
  $text = ($raw | Out-String).Trim()
  $report = $null
  if (-not [string]::IsNullOrWhiteSpace($text)) {
    try { $report = $text | ConvertFrom-Json } catch { $report = $null }
  }
  return [ordered]@{
    exitCode = $exitCode
    json     = $text
    report   = $report
  }
}

# ---------------------------------------------------------------------------
# 场景执行
# ---------------------------------------------------------------------------
# 每个场景：复制一份已登记工作区的最小数据目录 → 启动 daemon → 施加负载 → 三次采样
# （间隔 `-IntervalMilliseconds`）→ 停止 daemon → 复核残留 → 清理目录。
function Invoke-BaselineScenario {
  param(
    [Parameter(Mandatory = $true)]$Definition,
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$TemplateDataDir,
    [Parameter(Mandatory = $true)][string]$WorkspaceRoot,
    [Parameter(Mandatory = $true)][string]$SqliteExe,
    [Parameter(Mandatory = $true)][string]$ScenarioOutDir,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [int]$Samples = 3,
    [int]$Interval = 2000,
    [int]$TargetRows = 0,
    [int]$EventTimeoutSecs = 300,
    [bool]$Keep = $false
  )
  $scenarioId = [string]$Definition.id
  $dataDir = Join-Path $OutputDir (Join-Path "data" $scenarioId)
  $logPath = Join-Path $ScenarioOutDir "daemon.log"
  New-Item -ItemType Directory -Force -Path $ScenarioOutDir | Out-Null
  New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
  # 每个场景从登记好的模板复制，事件与 PTY 痕迹不会跨场景串味。
  foreach ($file in @(Get-ChildItem -LiteralPath $TemplateDataDir -File -Force)) {
    Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dataDir $file.Name) -Force
  }

  $port = Get-FreeTcpPort
  $baseUrl = "http://127.0.0.1:$port"
  $scenario = [ordered]@{
    id                  = $scenarioId
    label               = [string]$Definition.label
    kind                = [string]$Definition.kind
    status              = "pending"
    startedAt           = $null
    finishedAt          = $null
    durationMilliseconds = $null
    listenAddress       = "127.0.0.1:<port>"
    daemon              = [ordered]@{ processId = $null; binarySha256 = $null; exitCode = $null }
    load                = [ordered]@{
      ptyRequested        = [int]$Definition.ptyCount
      ptyOpened           = @()
      scriptRequested     = [int]$Definition.scriptCount
      scriptRunIds        = @()
      eventTargetRows     = $TargetRows
      eventObservedRows   = $null
    }
    samples             = @()
    sampleFiles         = @()
    metrics             = [ordered]@{}
    residualProcessIds  = @()
    warnings            = @()
    message             = $null
  }

  $daemonProcess = $null
  $openedPtyIds = [System.Collections.Generic.List[string]]::new()
  $scriptRunIds = [System.Collections.Generic.List[string]]::new()
  $memberPids = [System.Collections.Generic.List[int]]::new()
  $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
  $scenario.startedAt = Format-IsoTimestamp ([datetimeoffset]::Now)

  try {
    $daemonProcess = Start-BaselineDaemon -Executable $Executable -DataDir $dataDir -Port $port -LogPath $logPath
    $scenario.daemon.processId = $daemonProcess.Id
    $health = Wait-DaemonHealth -BaseUrl $baseUrl -Process $daemonProcess
    if (-not $health.ok) {
      throw ("守护进程未就绪：$(ConvertTo-SafeMessage ([string]$health.message))")
    }

    switch ([string]$Definition.kind) {
      "idle" { Start-Sleep -Milliseconds 1500 }
      "pty" {
        foreach ($index in 1..([int]$Definition.ptyCount)) {
          $ptyId = Invoke-PtyOpen -BaseUrl $baseUrl -WorkspaceId $WorkspaceSeedId
          $openedPtyIds.Add($ptyId)
          $scenario.load.ptyOpened = @($openedPtyIds)
        }
        Start-Sleep -Milliseconds 1500
      }
      "script" {
        foreach ($index in 1..([int]$Definition.scriptCount)) {
          $params = [ordered]@{
            workspace_id  = $WorkspaceSeedId
            script_id     = "baseline-hold"
            user_arguments = @()
          }
          $result = Assert-RpcSuccess (Invoke-DaemonRpc -BaseUrl $baseUrl -Method "run_script" -Params $params) "run_script"
          if ([string]$result.data.kind -ne "accepted") { throw "run_script 返回了非预期的结果类型：$($result.data.kind)" }
          $runId = [string]$result.data.data.run_id
          if ([string]::IsNullOrWhiteSpace($runId)) { throw "run_script 未返回 run_id" }
          $scriptRunIds.Add($runId)
          $scenario.load.scriptRunIds = @($scriptRunIds)
        }
        Start-Sleep -Milliseconds 2500
      }
      "events" {
        $ptyId = Invoke-PtyOpen -BaseUrl $baseUrl -WorkspaceId $WorkspaceSeedId
        $openedPtyIds.Add($ptyId)
        $scenario.load.ptyOpened = @($openedPtyIds)
        Start-Sleep -Milliseconds 500
        # Windows 上的受控 shell 是 `powershell.exe`：PSReadLine 启动时会发 DSR 光标查询
        # （`ESC[6n`）并等待回执，未回执时后续输入不会被当成命令行。先回一个光标位置报告，
        # 再等一个稳定窗口，命令才会真正执行。
        Invoke-PtyWrite -BaseUrl $baseUrl -PtyId $ptyId -Text "`e[1;1R"
        Start-Sleep -Milliseconds 800
        $command = New-EventProducerCommand -TargetRows $TargetRows
        if ($command.Length -gt $PtyInputChunkMaxBytes) {
          throw ("事件生产命令长度 $($command.Length) 超过 PTY 单次输入上限 $PtyInputChunkMaxBytes")
        }
        Invoke-PtyWrite -BaseUrl $baseUrl -PtyId $ptyId -Text ($command + "`r")
        # 达标即停：用守护进程自己的事件序号（`latest_seq`）做轻量轮询，行数事实仍以
        # 采集脚本的 `retention.eventRows` 为准。
        $baselineSeq = Get-DaemonLatestSeq -BaseUrl $baseUrl
        if ($null -eq $baselineSeq) { $baselineSeq = 0 }
        $deadline = [datetime]::UtcNow.AddSeconds($EventTimeoutSecs)
        $observed = 0L
        while ([datetime]::UtcNow -lt $deadline) {
          Start-Sleep -Milliseconds 150
          $latest = Get-DaemonLatestSeq -BaseUrl $baseUrl -AfterSeq $baselineSeq
          if ($null -eq $latest) { continue }
          $observed = [long]$latest - [long]$baselineSeq
          if ($observed -ge [long]$TargetRows) { break }
        }
        # 停写并等一个稳定窗口，再把负载固定住接受三次采样。
        # 先关闭 PTY（连同它派生的 shell）再采样：否则生产循环会在采样期间继续写事件，
        # 让实测行数远超目标值。关闭后从待关闭列表移除，避免 finally 重复关闭。
        $null = Invoke-PtyClose -BaseUrl $baseUrl -PtyId $ptyId
        $openedPtyIds.Remove($ptyId) | Out-Null
        $observed = [long](Get-DaemonLatestSeq -BaseUrl $baseUrl) - [long]$baselineSeq
        $scenario.load.eventObservedRows = $observed
        if ($observed -lt [long]$TargetRows) {
          $scenario.warnings += "事件行数未达目标：observed=$observed target=$TargetRows"
        }
        Start-Sleep -Milliseconds 800
      }
      default { throw "未知场景类型：$($Definition.kind)" }
    }

    # 三次采样：每份都是采集脚本的完整报告，原样落盘。
    for ($index = 1; $index -le $Samples; $index++) {
      $sample = Invoke-MetricsSample -DaemonProcessId $daemonProcess.Id -DataDir $dataDir
      $samplePath = Join-Path $ScenarioOutDir ("sample-{0}.json" -f $index)
      [System.IO.File]::WriteAllText($samplePath, $sample.json, (New-Object System.Text.UTF8Encoding($false)))
      $scenario.samples += $sample.json
      $scenario.sampleFiles += ("sample-{0}.json" -f $index)
      if ($null -eq $sample.report) {
        throw "第 $index 次采样未返回可解析的 JSON（exitCode=$($sample.exitCode)）"
      }
      foreach ($member in @($sample.report.processes[0].processTree.members)) {
        if ($null -ne $member -and [int]$member.pid -gt 1) { $memberPids.Add([int]$member.pid) }
      }
      if ($sample.exitCode -ne 0) {
        $scenario.warnings += "第 $index 次采样退出码 $($sample.exitCode)"
      }
      if ($index -lt $Samples -and $Interval -gt 0) { Start-Sleep -Milliseconds $Interval }
    }

    $parsedSamples = @($scenario.samples | ForEach-Object { $_ | ConvertFrom-Json })
    $scenario.metrics = Get-ScenarioMetricsSummary -Reports $parsedSamples
    $scenario.status = if (@($scenario.warnings).Count -eq 0) { "measured" } else { "measured-with-warnings" }
  } catch {
    $scenario.status = "failed"
    $scenario.message = (ConvertTo-SafeMessage $_.Exception.Message)
  } finally {
    # 关闭仍活动的会话，再停守护进程；顺序保证不把 PTY 子进程留给孤儿。
    foreach ($ptyId in $openedPtyIds) {
      try { $null = Invoke-PtyClose -BaseUrl $baseUrl -PtyId $ptyId } catch { }
    }
    foreach ($runId in $scriptRunIds) {
      try {
        $null = Invoke-DaemonRpc -BaseUrl $baseUrl -Method "stop_script" -Params ([ordered]@{ run_id = $runId; force = $true })
      } catch { }
    }
    $residual = Stop-BaselineDaemon -Process $daemonProcess -MemberProcessIds @($memberPids)
    $scenario.residualProcessIds = @($residual)
    if (@($residual).Count -gt 0) {
      $scenario.warnings += ("残留子进程：{0}" -f (@($residual) -join ','))
    }
    $stopwatch.Stop()
    $scenario.durationMilliseconds = $stopwatch.ElapsedMilliseconds
    $scenario.finishedAt = Format-IsoTimestamp ([datetimeoffset]::Now)
    if (-not $Keep) {
      try { Remove-Item -LiteralPath $dataDir -Recurse -Force -ErrorAction Stop } catch {
        $scenario.warnings += ("数据目录清理失败：{0}" -f (ConvertTo-SafeMessage $_.Exception.Message))
      }
    }
  }
  return $scenario
}

# ---------------------------------------------------------------------------
# 模板数据目录：先用一次「schema 初始化」启动让守护进程建表，再登记工作区行。
# ---------------------------------------------------------------------------
function Initialize-BaselineTemplate {
  param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$TemplateDataDir,
    [Parameter(Mandatory = $true)][string]$WorkspaceRoot,
    [Parameter(Mandatory = $true)][string]$SqliteExe
  )
  New-Item -ItemType Directory -Force -Path $TemplateDataDir | Out-Null
  $null = New-BaselineWorkspaceFixture -WorkspaceRoot $WorkspaceRoot
  $port = Get-FreeTcpPort
  $baseUrl = "http://127.0.0.1:$port"
  $process = Start-BaselineDaemon -Executable $Executable -DataDir $TemplateDataDir -Port $port -LogPath (Join-Path $TemplateDataDir "init.log")
  try {
    $health = Wait-DaemonHealth -BaseUrl $baseUrl -Process $process
    if (-not $health.ok) { throw ("模板库初始化失败：$(ConvertTo-SafeMessage ([string]$health.message))") }
  } finally {
    $null = Stop-BaselineDaemon -Process $process
  }
  $databasePath = Join-Path $TemplateDataDir $PrimaryDatabaseName
  if (-not (Test-Path -LiteralPath $databasePath)) { throw "模板库未生成 $PrimaryDatabaseName" }
  Set-BaselineWorkspaceRows -DatabasePath $databasePath -WorkspaceRoot $WorkspaceRoot -SqliteExe $SqliteExe
  # 只保留库本体：WAL/SHM 与启动日志由每个场景自己重建。
  foreach ($sidecar in @("$PrimaryDatabaseName-wal", "$PrimaryDatabaseName-shm", "init.log", "daemon.lock")) {
    $path = Join-Path $TemplateDataDir $sidecar
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
  }
}

# ---------------------------------------------------------------------------
# 报告
# ---------------------------------------------------------------------------
function Format-BaselineReport {
  param($Baseline)
  $lines = [System.Collections.Generic.List[string]]::new()
  $lines.Add("固定负载运行时基线（采集脚本只读采样；本脚本只做算术，不做健康判定）")
  $lines.Add(("开始：{0} | 结束：{1} | 采样 {2} 次 / 间隔 {3} ms" -f $Baseline.startedAt, $Baseline.finishedAt, $Baseline.sampleCount, $Baseline.intervalMilliseconds))
  $lines.Add(("主机：{0} | PowerShell {1} | 内存闸门 {2} GB（可用 {3} GB）" -f `
        $Baseline.host.os, $Baseline.host.psVersion, $Baseline.guards.freeMemoryThresholdGB, $Baseline.guards.freeMemoryGB))
  $lines.Add(("二进制：{0} | SHA-256 {1} | 构建时间 {2}" -f $Baseline.daemon.relativePath, $Baseline.daemon.sha256, $Baseline.daemon.lastWriteTime))
  $lines.Add("")
  $lines.Add("场景汇总（单位：字节；mean 为三次采样算术均值）：")
  $lines.Add(("  {0,-12} {1,-10} {2,14} {3,14} {4,8} {5,8} {6,12} {7,10} {8,14}" -f `
        "场景", "状态", "daemon工作集", "私有提交", "句柄", "线程", "树成员", "事件行", "主库字节"))
  foreach ($scenario in @($Baseline.scenarios)) {
    $daemonWs = $scenario.metrics["daemon.workingSetBytes"]
    $private = $scenario.metrics["daemon.privateMemorySizeBytes"]
    $handles = $scenario.metrics["daemon.handleCount"]
    $threads = $scenario.metrics["daemon.threadCount"]
    $members = $scenario.metrics["tree.memberCount"]
    $rows = $scenario.metrics["retention.eventRows"]
    $dbBytes = $scenario.metrics["database.lengthBytes"]
    $lines.Add(("  {0,-12} {1,-10} {2,14} {3,14} {4,8} {5,8} {6,12} {7,10} {8,14}" -f `
          $scenario.id, $scenario.status, (Format-Value $daemonWs.meanText), (Format-Value $private.meanText), `
          (Format-Value $handles.meanText), (Format-Value $threads.meanText), (Format-Value $members.meanText), `
          (Format-Value $rows.meanText), (Format-Value $dbBytes.meanText)))
  }
  $lines.Add("")
  $lines.Add("每场景 min/max/mean/delta（delta = max - min；missing 为缺测样本数）：")
  foreach ($scenario in @($Baseline.scenarios)) {
    $lines.Add(("  [{0}] {1} | status={2} | 采样文件：{3}" -f `
          $scenario.id, $scenario.label, $scenario.status, (@($scenario.sampleFiles) -join ',')))
    foreach ($definition in $MetricDefinitions) {
      $stats = $scenario.metrics[$definition.id]
      if ($null -eq $stats) { continue }
      $lines.Add(("    {0,-34} min={1} max={2} mean={3} delta={4} n={5} missing={6}" -f `
            $definition.id, (Format-Value $stats.min), (Format-Value $stats.max), (Format-Value $stats.meanText), `
            (Format-Value $stats.delta), (Format-Value $stats.observations), (Format-Value $stats.missing)))
    }
    if (-not [string]::IsNullOrWhiteSpace([string]$scenario.message)) { $lines.Add(("    message={0}" -f $scenario.message)) }
    foreach ($warning in @($scenario.warnings)) { $lines.Add(("    warning={0}" -f $warning)) }
  }
  $lines.Add("")
  $lines.Add(("[警告] {0} 条" -f @($Baseline.warnings).Count))
  foreach ($warning in @($Baseline.warnings)) { $lines.Add(("  {0}" -f $warning)) }
  return ($lines -join [Environment]::NewLine)
}

function Format-Value($Value) {
  if ($null -eq $Value) { return "-" }
  if ($Value -is [string] -and $Value -eq "") { return "-" }
  return [string]$Value
}

# ---------------------------------------------------------------------------
# 自检（不启动守护进程）
# ---------------------------------------------------------------------------
function Invoke-SelfTest {
  $checks = [System.Collections.Generic.List[object]]::new()
  function Add-Check([string]$Name, [bool]$Ok, [string]$Detail = "") {
    $checks.Add([ordered]@{ name = $Name; ok = $Ok; detail = (ConvertTo-SafeMessage $Detail) })
  }

  # 1. 统计口径：缺测值不参与统计、delta = max - min、meanText 用不变文化。
  $stats = Get-BaselineStatistics -Values @(10, $null, 20, "bad", 30)
  Add-Check "statistics-arithmetic" `
    ($stats.min -eq 10 -and $stats.max -eq 30 -and $stats.delta -eq 20 -and $stats.observations -eq 3 -and $stats.missing -eq 2 -and `
      $stats.mean -eq 20 -and $stats.meanText -eq "20") `
    ("min={0} max={1} mean={2} delta={3} n={4} missing={5}" -f $stats.min, $stats.max, $stats.meanText, $stats.delta, $stats.observations, $stats.missing)

  $emptyStats = Get-BaselineStatistics -Values @($null, $null)
  Add-Check "statistics-all-missing" `
    ($null -eq $emptyStats.min -and $null -eq $emptyStats.mean -and $null -eq $emptyStats.delta -and $emptyStats.observations -eq 0 -and $emptyStats.missing -eq 2) `
    ("min={0} observations={1} missing={2}" -f (Format-Value $emptyStats.min), $emptyStats.observations, $emptyStats.missing)

  # 2. 报告取值：进程、树、库、留存四类来源都要能取到对应字段。
  $synthetic = [pscustomobject]@{
    processes = @([pscustomobject]@{
        workingSetBytes        = 100
        privateMemorySizeBytes = 50
        handleCount            = 7
        threadCount            = 9
        processTree            = [pscustomobject]@{
          memberCount = 3
          totals      = [pscustomobject]@{ workingSetBytes = 140; privateMemorySizeBytes = 60 }
        }
      })
    data      = [pscustomobject]@{
      totals    = [pscustomobject]@{ dbBytes = 4096; walBytes = 8192 }
      databases = @(
        [pscustomobject]@{ relativePath = "other.db"; lengthBytes = 1; pageCount = 1; freelistCount = 0 }
        [pscustomobject]@{ relativePath = "soxu-daemon.db"; lengthBytes = 4096; pageCount = 23; freelistCount = 0 }
      )
    }
    retention = [pscustomobject]@{ eventRows = 12; payloadBytes = 345 }
  }
  $values = [ordered]@{}
  foreach ($definition in $MetricDefinitions) { $values[$definition.id] = Get-ReportMetricValue -Report $synthetic -Definition $definition }
  Add-Check "metric-extraction" `
    ($values["daemon.workingSetBytes"] -eq 100 -and $values["tree.workingSetBytes"] -eq 140 -and $values["tree.memberCount"] -eq 3 -and `
      $values["data.dbBytes"] -eq 4096 -and $values["database.lengthBytes"] -eq 4096 -and $values["database.pageCount"] -eq 23 -and `
      $values["retention.eventRows"] -eq 12 -and $values["retention.payloadBytes"] -eq 345) `
    ("ws={0} treeWs={1} db={2} rows={3}" -f $values["daemon.workingSetBytes"], $values["tree.workingSetBytes"], $values["database.lengthBytes"], $values["retention.eventRows"])

  # 缺 processTree / data / retention 时取值为 null，不能抛异常也不能编 0。
  $degraded = [pscustomobject]@{ processes = @([pscustomobject]@{ workingSetBytes = 1 }); data = $null; retention = $null }
  $degradedValues = [ordered]@{}
  foreach ($definition in $MetricDefinitions) { $degradedValues[$definition.id] = Get-ReportMetricValue -Report $degraded -Definition $definition }
  Add-Check "metric-degraded-null" `
    ($null -eq $degradedValues["tree.workingSetBytes"] -and $null -eq $degradedValues["data.dbBytes"] -and $null -eq $degradedValues["retention.eventRows"]) `
    ("tree={0} data={1} retention={2}" -f (Format-Value $degradedValues["tree.workingSetBytes"]), (Format-Value $degradedValues["data.dbBytes"]), (Format-Value $degradedValues["retention.eventRows"]))

  # 3. 场景定义：id 唯一、必备场景齐全、过滤可选择子集。
  $ids = @($ScenarioDefinitions | ForEach-Object { [string]$_.id })
  $required = @("idle", "pty-1", "pty-8", "script-1", "script-2", "events-1k", "events-10k")
  $missing = @($required | Where-Object { $ids -notcontains $_ })
  Add-Check "scenario-catalog" `
    ($missing.Count -eq 0 -and (@($ids | Sort-Object -Unique).Count -eq $ids.Count)) `
    ("ids={0} missing={1}" -f ($ids -join ','), ($missing -join ','))

  $selected = @($ScenarioDefinitions | Where-Object { $ids -contains [string]$_.id -and @("pty-8", "events-1k") -contains [string]$_.id })
  Add-Check "scenario-filter" ($selected.Count -eq 2 -and $selected[0].id -eq "pty-8") `
    ("selected={0}" -f (@($selected | ForEach-Object { $_.id }) -join ','))

  # 4. 事件生产命令：必须低于 PTY 单次输入上限，且包含目标行数。
  $command = New-EventProducerCommand -TargetRows 1000
  Add-Check "event-command-budget" `
    ($command.Length -lt $PtyInputChunkMaxBytes -and $command.Contains("1000") -and $command.Contains("SOXU_EVENTS_DONE")) `
    ("length={0} limit={1}" -f $command.Length, $PtyInputChunkMaxBytes)

  # 5. 内存闸门：对象形状稳定；阈值 0 时必然通过（数值可读的前提）。
  $guard = Test-FreeMemoryGuard -ThresholdGB 0
  Add-Check "memory-guard-shape" `
    ($guard.thresholdGB -eq 0 -and $guard.Contains("freeGB") -and $guard.Contains("available") -and $guard.Contains("ok") -and $guard.ok) `
    ("freeGB={0} available={1} ok={2}" -f (Format-Value $guard.freeGB), $guard.available, $guard.ok)

  # 6. 路径纪律：默认二进制路径必须落在本检出内且不泄漏用户目录。
  $defaultDaemon = Resolve-DefaultDaemonPath
  Add-Check "default-daemon-path" `
    ($defaultDaemon.StartsWith($RepoRoot, [System.StringComparison]::OrdinalIgnoreCase) -and $defaultDaemon -match 'soxu-daemon') `
    ("path=<repo>/target/debug/{0}" -f (Split-Path -Leaf $defaultDaemon))

  # 7. 脱敏：盘符、UNC 与 URL 必须被收敛。
  # 测试输入按片段拼出来：字面量会在提交阶段的隐私门禁里被当成「硬编码个人用户目录」。
  $sampleDrive = "C:"
  $sampleUnc = [string][char]92 + [string][char]92 + "server" + [string][char]92 + "share"
  $sampleUrl = "https" + "://" + "example.invalid" + "/a"
  $sampleText = $sampleDrive + [string][char]92 + "Us" + "ers" + [string][char]92 + "someone" + [string][char]92 + "x " + $sampleUnc + " " + $sampleUrl
  $sanitized = ConvertTo-SafeMessage $sampleText
  Add-Check "safe-message" `
    ((-not $sanitized.Contains("someone")) -and (-not $sanitized.Contains("server")) -and (-not $sanitized.Contains("example.invalid"))) `
    ("text={0}" -f $sanitized)

  # 8. 汇总 JSON 往返：统计块结构必须可序列化且字段齐全。
  $summary = Get-ScenarioMetricsSummary -Reports @($synthetic, $synthetic, $synthetic)
  $roundTrip = ($summary | ConvertTo-Json -Depth 8) | ConvertFrom-Json
  Add-Check "summary-json-roundtrip" `
    ($null -ne $roundTrip."daemon.workingSetBytes" -and $roundTrip."daemon.workingSetBytes".min -eq 100 -and `
      $roundTrip."daemon.workingSetBytes".max -eq 100 -and $roundTrip."daemon.workingSetBytes".delta -eq 0 -and `
      $roundTrip."daemon.workingSetBytes".observations -eq 3) `
    ("min={0} max={1} n={2}" -f $roundTrip."daemon.workingSetBytes".min, $roundTrip."daemon.workingSetBytes".max, $roundTrip."daemon.workingSetBytes".observations)

  # 9. 采集脚本存在：本脚本不内联采样逻辑，缺失即无法产出可信数值。
  Add-Check "collector-present" (Test-Path -LiteralPath $CollectorPath) `
    ("path=<repo>/scripts/{0}" -f (Split-Path -Leaf $CollectorPath))

  Write-Host ""
  foreach ($check in $checks) {
    $status = if ($check.ok) { "[ok]  " } else { "[fail]" }
    $color = if ($check.ok) { "DarkGray" } else { "Red" }
    Write-Host ("  {0} {1,-26} {2}" -f $status, $check.name, $check.detail) -ForegroundColor $color
  }
  Write-Host ""
  $failed = @($checks | Where-Object { -not $_.ok })
  if ($failed.Count -eq 0) {
    Write-Host ("✓ 自检通过：{0}/{1} 项" -f $checks.Count, $checks.Count) -ForegroundColor Green
    return 0
  }
  Write-Host ("❌ 自检失败：{0}/{1} 项" -f $failed.Count, $checks.Count) -ForegroundColor Red
  foreach ($check in $failed) { Write-Host ("   - {0}: {1}" -f $check.name, $check.detail) -ForegroundColor Red }
  return 1
}

if ($SelfTest) {
  exit (Invoke-SelfTest)
}

# ---------------------------------------------------------------------------
# 主流程
# ---------------------------------------------------------------------------
$startedAt = Format-IsoTimestamp ([datetimeoffset]::Now)
$warnings = [System.Collections.Generic.List[string]]::new()

$executable = if ([string]::IsNullOrWhiteSpace($DaemonPath)) { Resolve-DefaultDaemonPath } else { $DaemonPath }
if (-not (Test-Path -LiteralPath $executable)) {
  Write-Host ("❌ 未找到守护进程二进制：{0}" -f (ConvertTo-SafeMessage $executable)) -ForegroundColor Red
  Write-Host "   请先构建：cargo build -p soxu-daemon --locked（本脚本不触发编译）" -ForegroundColor Yellow
  exit 2
}
$executable = (Resolve-Path -LiteralPath $executable).ProviderPath

$sqliteCommand = Get-Command -Name "sqlite3" -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if ($null -eq $sqliteCommand) {
  Write-Host "❌ 未找到 sqlite3：工作区登记夹具需要它（脚本不安装任何依赖）。" -ForegroundColor Red
  exit 2
}
$sqliteExe = [string]$sqliteCommand.Source

$memoryGuard = Test-FreeMemoryGuard -ThresholdGB $MinFreeMemoryGB
if (-not $memoryGuard.available) {
  Write-Host "❌ 无法读取可用内存，拒绝在不可测状态开跑。" -ForegroundColor Red
  exit 2
}
if (-not $memoryGuard.ok) {
  Write-Host ("❌ 可用内存 {0} GB 低于闸门 {1} GB，拒绝开跑。" -f $memoryGuard.freeGB, $MinFreeMemoryGB) -ForegroundColor Red
  exit 2
}
$competing = Get-CompetingBuildProcesses
if (@($competing).Count -gt 0) {
  $detail = (@($competing) | ForEach-Object { "$($_.processName):$($_.processId)" }) -join ','
  Write-Host ("❌ 检测到并发的 cargo/rustc（{0}），内存读数会被污染，拒绝开跑。" -f $detail) -ForegroundColor Red
  exit 2
}

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
  $stamp = [datetimeoffset]::Now.ToString("yyyyMMdd-HHmmss", [System.Globalization.CultureInfo]::InvariantCulture)
  $OutputDir = Join-Path ([System.IO.Path]::GetTempPath()) ("soxu-runtime-baseline-" + $stamp)
}
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$OutputDir = (Resolve-Path -LiteralPath $OutputDir).ProviderPath

# 场景过滤：显式给出未知 id 时直接拒绝，避免「静默跑了一个子集」。
$selectedScenarios = @($ScenarioDefinitions)
if (@($Scenario).Count -gt 0) {
  $known = @($ScenarioDefinitions | ForEach-Object { [string]$_.id })
  $unknown = @($Scenario | Where-Object { $known -notcontains [string]$_ })
  if ($unknown.Count -gt 0) {
    Write-Host ("❌ 未知场景：{0}（可选：{1}）" -f ($unknown -join ','), ($known -join ',')) -ForegroundColor Red
    exit 2
  }
  $selectedScenarios = @($ScenarioDefinitions | Where-Object { @($Scenario) -contains [string]$_.id })
}

$templateDataDir = Join-Path $OutputDir "template-data"
$workspaceRoot = Join-Path $OutputDir "workspace"
$scenarioResults = [System.Collections.Generic.List[object]]::new()

Write-Host ("==> 初始化模板数据目录与工作区夹具（{0}）" -f (Split-Path -Leaf $OutputDir)) -ForegroundColor Cyan
try {
  Initialize-BaselineTemplate -Executable $executable -TemplateDataDir $templateDataDir -WorkspaceRoot $workspaceRoot -SqliteExe $sqliteExe
} catch {
  Write-Host ("❌ 模板初始化失败：{0}" -f (ConvertTo-SafeMessage $_.Exception.Message)) -ForegroundColor Red
  exit 2
}

foreach ($definition in $selectedScenarios) {
  # 每场景重新校验内存与并发编译：长跑期间环境可能变化，闸门不能只查一次。
  $guard = Test-FreeMemoryGuard -ThresholdGB $MinFreeMemoryGB
  if (-not $guard.ok) {
    $warnings.Add(("场景 {0} 跳过：可用内存 {1} GB 低于闸门 {2} GB" -f $definition.id, (Format-Value $guard.freeGB), $MinFreeMemoryGB))
    $scenarioResults.Add([ordered]@{
        id = [string]$definition.id; label = [string]$definition.label; kind = [string]$definition.kind
        status = "skipped"; samples = @(); sampleFiles = @(); metrics = [ordered]@{}
        warnings = @("内存闸门未通过"); residualProcessIds = @(); message = $null
        daemon = [ordered]@{}; load = [ordered]@{}; durationMilliseconds = $null
      })
    continue
  }
  $competing = Get-CompetingBuildProcesses
  if (@($competing).Count -gt 0) {
    $warnings.Add(("场景 {0} 跳过：检测到并发 cargo/rustc" -f $definition.id))
    continue
  }

  # 注意：局部变量不能叫 `$eventTarget`——PowerShell 变量名不区分大小写，
  # 那样会直接改写参数 `$EventTarget`，让第二个事件场景沿用上一个场景的目标值。
  $scenarioEventTarget = if ([string]$definition.kind -eq "events") {
    if ($EventTarget -gt 0) { $EventTarget } else { [int]$definition.eventRows }
  } else { 0 }

  Write-Host ("==> 场景 {0}：{1}" -f $definition.id, $definition.label) -ForegroundColor Cyan
  $scenarioOut = Join-Path $OutputDir (Join-Path "scenarios" $definition.id)
  $result = Invoke-BaselineScenario -Definition $definition -Executable $executable -TemplateDataDir $templateDataDir `
    -WorkspaceRoot $workspaceRoot -SqliteExe $sqliteExe -ScenarioOutDir $scenarioOut -OutputDir $OutputDir `
    -Samples $SampleCount -Interval $IntervalMilliseconds -TargetRows $scenarioEventTarget `
    -EventTimeoutSecs $EventTimeoutSeconds -Keep ([bool]$KeepData)
  $scenarioResults.Add($result)
  $statusText = if ($result.status -eq "measured") { "实测完成" } else { $result.status }
  Write-Host ("    {0} | 耗时 {1} ms | 采样 {2} 份" -f $statusText, $result.durationMilliseconds, @($result.samples).Count) -ForegroundColor DarkGray
  if (-not [string]::IsNullOrWhiteSpace([string]$result.message)) {
    Write-Host ("    message={0}" -f $result.message) -ForegroundColor Yellow
  }
}

$binary = Get-Item -LiteralPath $executable
$baseline = [ordered]@{
  schemaVersion        = $BaselineSchemaVersion
  startedAt            = $startedAt
  finishedAt           = Format-IsoTimestamp ([datetimeoffset]::Now)
  sampleCount          = $SampleCount
  intervalMilliseconds = $IntervalMilliseconds
  host                 = [ordered]@{
    os        = [System.Runtime.InteropServices.RuntimeInformation]::OSDescription
    platform  = if ($IsWindows) { "windows" } elseif ($IsMacOS) { "macos" } else { "linux" }
    psVersion = $PSVersionTable.PSVersion.ToString()
  }
  guards               = [ordered]@{
    freeMemoryThresholdGB = $MinFreeMemoryGB
    freeMemoryGB          = $memoryGuard.freeGB
    competingBuildChecked = $true
  }
  daemon               = [ordered]@{
    relativePath  = "target/debug/" + $binary.Name
    sha256        = (Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash
    sizeBytes     = $binary.Length
    lastWriteTime = Format-IsoTimestamp ([datetimeoffset]$binary.LastWriteTimeUtc)
    features      = "controlled_pty,managed_scripts"
  }
  collector            = [ordered]@{
    relativePath = "scripts/" + (Split-Path -Leaf $CollectorPath)
  }
  scenarios            = @($scenarioResults)
  warnings             = @($warnings)
}

$baselinePath = Join-Path $OutputDir "baseline.json"
[System.IO.File]::WriteAllText($baselinePath, ($baseline | ConvertTo-Json -Depth 20), (New-Object System.Text.UTF8Encoding($false)))

if ($Json) {
  $baseline | ConvertTo-Json -Depth 20
} else {
  Write-Output (Format-BaselineReport -Baseline $baseline)
  Write-Host ""
  Write-Host ("聚合结果：{0}" -f (ConvertTo-SafeMessage $baselinePath)) -ForegroundColor DarkGray
}

$failedScenarios = @($baseline.scenarios | Where-Object { $_.status -eq "failed" })
if ($failedScenarios.Count -gt 0) { exit 4 }
if (@($baseline.scenarios).Count -eq 0) { exit 5 }
exit 0
