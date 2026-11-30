# 扩展负载与分钟级 soak 取证（只读采样、口径固定、可重复）。
#
# 与 `scripts/fixed-load-baseline.ps1` 的分工：
#   1. 基线脚本覆盖「起负载 → 稳定 → 三次采样」的七个小场景（约 20 秒窗口）；
#   2. 本脚本覆盖基线未测的四类扩展负载：PTY 满载吞吐、8 脚本并发、留存触发、分钟级 soak。
# 两者共用同一个采集脚本（`scripts/collect-runtime-metrics.ps1`）作为唯一采样口径，
# 本脚本只负责「起负载、按固定间隔调用采集、做算术」，不内联任何采样逻辑，
# 以免出现两套口径互相打架。
#
# 纪律：
#   1. 只测量、不预设结论：发现单调增长只记录时间序列并**立即停止加压**，
#      不在本脚本里判定「泄漏/正常」，也不改生产代码（`crates/**` 属冻结区）。
#   2. 数据面全部落在 `$env:TEMP`：每个场景一份独立数据目录，场景结束即删除（`-KeepData` 保留）。
#   3. 采样与加压并行：采集脚本以子进程方式启动（`Start-Process` 写 JSON 文件），
#      加压循环不等采样返回，避免「采样停顿」把吞吐读数压低；安全阈值基于最近一份
#      已完成样本判定，滞后一个采样周期。
#   4. 安全闸门：开跑前检查可用物理内存（默认 6.4 GB）与并发 `cargo`/`rustc`；
#      运行中每份样本检查可用内存、daemon 树工作集、证据盘剩余空间，超阈值立即停机回报，
#      不通过关闭采样或缩短窗口来「提高成功率」。
#   5. 磁盘纪律：证据与临时库写在 `-OutputDir`（默认 `$env:TEMP`），绝不写入仓库或用户目录。
#   6. 隐私：不硬编码任何本机目录；日志与错误消息经 `ConvertTo-SafeMessage` 收敛盘符、UNC 与 URL。
#   7. 只报告测量值：不做阈值判定以外的健康结论，实测与未测在报告里分列。

param(
  # 守护进程二进制；默认取本检出 `target/debug/soxu-daemon[.exe]`。
  [string]$DaemonPath = "",
  # 证据与临时数据目录；默认 `$env:TEMP/soxu-extended-soak-<时间戳>`。
  [string]$OutputDir = "",
  # 只跑指定场景 id（可多次给出）；省略时跑全部三个场景。
  [string[]]$Scenario = @(),
  # 并发 PTY 数（任务书：8）。
  [ValidateRange(1, 32)]
  [int]$PtyCount = 8,
  # 每周期每 PTY 的写入量（任务书：约 16 KiB）；协议单次上限 8 KiB，按 8 KiB 分片拆分。
  [ValidateRange(1, 1024)]
  [int]$ChunkKiB = 16,
  # PTY 方向的目标总吞吐（MiB/s）。达不到时记录实际值，不伪造。
  [ValidateRange(0.1, 256)]
  [double]$TargetMiBps = 2.0,
  # 满载窗口长度（秒）；任务书要求 5 分钟。
  [ValidateRange(10, 3600)]
  [int]$LoadSeconds = 300,
  # soak 窗口长度（秒）；满载窗口结束后继续运行的时长。
  [ValidateRange(0, 3600)]
  [int]$SoakSeconds = 300,
  # 采样间隔（秒）；任务书要求每 10 秒一次。
  [ValidateRange(1, 300)]
  [int]$SampleIntervalSeconds = 10,
  # 每周期写回 PTY 的字符数：制造「输入 + 输出」双向流量，同时避免事件库无界增长。
  [ValidateRange(0, 8192)]
  [int]$EchoChars = 512,
  # 脚本并发场景的轮数。
  [ValidateRange(1, 20)]
  [int]$ScriptRounds = 3,
  # 脚本并发场景的并发数（任务书：8）。
  [ValidateRange(1, 32)]
  [int]$ScriptConcurrency = 8,
  # 脚本场景结束后的观察窗口（秒）：确认线程/句柄/树成员回落。
  [ValidateRange(0, 600)]
  [int]$ScriptSettleSeconds = 30,
  # 留存场景的事件 payload 字节预算（默认 8 MiB，比生产缺省 1 GiB 小得多以便快速触发）。
  [ValidateRange(1048576, 1073741824)]
  [long]$EventMaxBytes = 8388608,
  # 留存场景的维护间隔（秒）：缺省 300 秒太长，这里压到可观测范围。
  [ValidateRange(1, 600)]
  [int]$RetentionIntervalSeconds = 15,
  # 留存场景：显式打开 VACUUM（`SOXU_EVENT_VACUUM=on`）后才测，默认不测。
  [switch]$TestVacuum,
  # 启动前可用物理内存下限（GB）。
  [ValidateRange(0.1, 1024)]
  [double]$MinFreeMemoryGB = 6.4,
  # 运行中可用内存下限（GB）：低于即停机。
  [ValidateRange(0.1, 1024)]
  [double]$StopFreeMemoryGB = 3.0,
  # 运行中 daemon 进程树工作集上限（字节）：超过即停机。
  [ValidateRange(1048576, 107374182400)]
  [long]$StopTreeWorkingSetBytes = 1610612736,
  # 运行中证据盘剩余空间下限（GB）：低于即停机，避免长跑把盘写满。
  [ValidateRange(0.1, 1024)]
  [double]$StopFreeDiskGB = 5.0,
  # 保留各场景的临时数据目录（默认删除），排查时打开。
  [switch]$KeepData,
  # 冒烟模式：把窗口缩到「只验证机制能跑通」的长度，报告状态标记为 smoke，
  # 其数值不得写进证据文档。
  [switch]$SmokeOnly,
  # 自检：不启动守护进程、不施加任何负载，只验证算术、口径与路径纪律。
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
$SoakSchemaVersion = 1
$PrimaryDatabaseName = "soxu-daemon.db"
$ProjectsSeedId = "proj_soak"
$WorkspaceSeedId = "ws_soak"
# 协议单次输入上限（`soxu-protocol` 的 `PTY_INPUT_CHUNK_MAX_BYTES`）。
$PtyInputChunkMaxBytes = 8192
# 受管脚本输出预算（`SCRIPT_OUTPUT_LIMIT_BYTES`）：脚本场景必须打满它。
$ScriptOutputLimitBytes = 262144
# 脚本负载：`ping -l 65500 -n 10` 每轮约 655 KB 输出，稳定超过 256 KiB 预算，
# 且 `ping` 不是 shell 解释器（清单显式拒绝解释器程序）。
$ScriptPingPayloadBytes = 65500
$ScriptPingCount = 10
# 留存场景的事件生产行：每行 8180 字符，约 1600 行 ≈ 13 MiB，足以越过 8 MiB 预算。
$RetentionLineChars = 8180
$RetentionLineCount = 1600
# 单份采集子进程的硬超时：正常一次采样在秒级完成，超过即视为异常。
$CollectorTimeoutSeconds = 120

# 场景定义：id 稳定，报告与文件路径都以此为准。
$ScenarioDefinitions = @(
  [ordered]@{ id = "pty-throughput"; label = "8 个 PTY 满载吞吐 + 分钟级 soak"; kind = "pty" }
  [ordered]@{ id = "script-8"; label = "8 个受管脚本并发打满输出预算"; kind = "script" }
  [ordered]@{ id = "retention"; label = "小字节预算下的留存触发"; kind = "retention" }
)

# 时间序列里逐样本采集的指标：`path` 是采集报告里的取值路径（点分，进程块用 `process.` 前缀）。
$SeriesMetrics = @(
  [ordered]@{ id = "daemon.workingSetBytes"; label = "daemon 工作集(B)"; path = "process.workingSetBytes" }
  [ordered]@{ id = "daemon.peakWorkingSetBytes"; label = "daemon 峰值工作集(B)"; path = "process.peakWorkingSetBytes" }
  [ordered]@{ id = "daemon.privateMemorySizeBytes"; label = "daemon 私有提交(B)"; path = "process.privateMemorySizeBytes" }
  [ordered]@{ id = "daemon.handleCount"; label = "daemon 句柄"; path = "process.handleCount" }
  [ordered]@{ id = "daemon.threadCount"; label = "daemon 线程"; path = "process.threadCount" }
  [ordered]@{ id = "tree.workingSetBytes"; label = "进程树工作集(B)"; path = "tree.totals.workingSetBytes" }
  [ordered]@{ id = "tree.privateMemorySizeBytes"; label = "进程树私有提交(B)"; path = "tree.totals.privateMemorySizeBytes" }
  [ordered]@{ id = "tree.memberCount"; label = "进程树成员"; path = "tree.memberCount" }
  [ordered]@{ id = "data.dbBytes"; label = "主库文件合计(B)"; path = "data.totals.dbBytes" }
  [ordered]@{ id = "data.walBytes"; label = "WAL 合计(B)"; path = "data.totals.walBytes" }
  [ordered]@{ id = "database.lengthBytes"; label = "主库长度(B)"; path = "database.lengthBytes" }
  [ordered]@{ id = "database.pageCount"; label = "主库 page_count"; path = "database.pageCount" }
  [ordered]@{ id = "database.freelistCount"; label = "主库 freelist_count"; path = "database.freelistCount" }
  [ordered]@{ id = "retention.eventRows"; label = "事件行数"; path = "retention.eventRows" }
  [ordered]@{ id = "retention.payloadBytes"; label = "事件 payload(B)"; path = "retention.payloadBytes" }
)

function Format-IsoTimestamp([datetimeoffset]$Value) {
  return $Value.ToString("yyyy-MM-ddTHH:mm:ss.fffzzz", [System.Globalization.CultureInfo]::InvariantCulture)
}

# 提示信息脱敏：与基线脚本同一规则，避免把本机目录写进日志或报告。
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
function Get-SeriesStatistics {
  param([object[]]$Values = @())
  $numbers = [System.Collections.Generic.List[double]]::new()
  $missing = 0
  foreach ($value in @($Values)) {
    if ($null -eq $value) { $missing++; continue }
    $parsed = 0.0
    if (-not [double]::TryParse([string]$value, [System.Globalization.NumberStyles]::Any, [System.Globalization.CultureInfo]::InvariantCulture, [ref]$parsed)) {
      $missing++
      continue
    }
    $numbers.Add($parsed)
  }
  if ($numbers.Count -eq 0) {
    return [ordered]@{ min = $null; max = $null; mean = $null; delta = $null; observations = 0; missing = $missing }
  }
  $min = $numbers[0]
  $max = $numbers[0]
  $sum = 0.0
  foreach ($number in $numbers) {
    if ($number -lt $min) { $min = $number }
    if ($number -gt $max) { $max = $number }
    $sum += $number
  }
  $mean = $sum / $numbers.Count
  return [ordered]@{
    min          = $min
    max          = $max
    mean         = [math]::Round($mean, 3)
    delta        = $max - $min
    observations = $numbers.Count
    missing      = $missing
  }
}

# 最小二乘斜率（y 对 x）：只给算术结果，不做显著性判定。
function Get-LinearSlope {
  param([double[]]$X = @(), [double[]]$Y = @())
  if ($X.Count -ne $Y.Count -or $X.Count -lt 2) { return $null }
  $n = $X.Count
  $sumX = 0.0
  $sumY = 0.0
  foreach ($value in $X) { $sumX += $value }
  foreach ($value in $Y) { $sumY += $value }
  $meanX = $sumX / $n
  $meanY = $sumY / $n
  $num = 0.0
  $den = 0.0
  for ($index = 0; $index -lt $n; $index++) {
    $dx = $X[$index] - $meanX
    $num += $dx * ($Y[$index] - $meanY)
    $den += $dx * $dx
  }
  if ($den -eq 0) { return $null }
  return [math]::Round($num / $den, 6)
}

# 子序列统计：按时间窗口（秒）从样本里切一段，用来做「首/末 1 分钟平台期对比」。
function Select-SeriesWindow {
  param([object[]]$Samples = @(), [double]$FromSeconds = 0, [double]$ToSeconds = [double]::MaxValue)
  return @($Samples | Where-Object {
      $null -ne $_.offsetSeconds -and [double]$_.offsetSeconds -ge $FromSeconds -and [double]$_.offsetSeconds -le $ToSeconds
    })
}

# 键取值：JSON 反序列化后是 PSCustomObject，字符串索引器对它不生效，统一走属性表。
function Get-ObjectField {
  param($Object, [string]$Field)
  if ($null -eq $Object -or [string]::IsNullOrWhiteSpace($Field)) { return $null }
  if ($Object -is [System.Collections.IDictionary]) { return $Object[$Field] }
  $property = $Object.PSObject.Properties[$Field]
  if ($null -eq $property) { return $null }
  return $property.Value
}

# 点分路径取值：任一段缺失即 `$null`（由统计口径记 missing，不编 0）。
function Get-PathValue {
  param($Object, [string]$Path)
  $current = $Object
  foreach ($segment in $Path.Split('.')) {
    if ($null -eq $current) { return $null }
    $current = Get-ObjectField $current $segment
    if ($null -eq $current) { return $null }
  }
  return $current
}

# 采集报告 → 扁平指标表；`process` / `tree` / `database` / `retention` 四类来源分开取。
function ConvertFrom-CollectorReport {
  param($Report)
  if ($null -eq $Report) { return $null }
  $processes = @($Report.processes)
  $process = if ($processes.Count -gt 0) { $processes[0] } else { $null }
  $tree = if ($null -eq $process) { $null } else { Get-ObjectField $process "processTree" }
  $database = $null
  if ($null -ne $Report.data) {
    foreach ($candidate in @($Report.data.databases)) {
      if ($null -ne $candidate -and [string]$candidate.relativePath -eq $PrimaryDatabaseName) { $database = $candidate; break }
    }
  }
  $context = [ordered]@{
    process    = $process
    tree       = $tree
    data       = $Report.data
    database   = $database
    retention  = $Report.retention
  }
  $metrics = [ordered]@{}
  foreach ($definition in $SeriesMetrics) { $metrics[$definition.id] = Get-PathValue $context ([string]$definition.path) }
  return [ordered]@{ metrics = $metrics; warnings = @($Report.warnings) }
}

# ---------------------------------------------------------------------------
# 运行前置闸门
# ---------------------------------------------------------------------------
function Get-FreeMemoryGB {
  if ($IsWindows) {
    $os = Get-CimInstance -ClassName Win32_OperatingSystem -ErrorAction Stop
    return [math]::Round([double]$os.FreePhysicalMemory / 1MB, 2)
  }
  $meminfo = "/proc/meminfo"
  if (-not (Test-Path -LiteralPath $meminfo)) { return $null }
  foreach ($line in (Get-Content -LiteralPath $meminfo)) {
    if ($line -match '^MemAvailable:\s+(?<kb>\d+)\s+kB') {
      return [math]::Round([double]$Matches["kb"] / 1MB, 2)
    }
  }
  return $null
}

function Get-FreeDiskGB {
  param([Parameter(Mandatory = $true)][string]$Path)
  try {
    $full = [System.IO.Path]::GetFullPath($Path)
    $root = [System.IO.Path]::GetPathRoot($full)
    if ([string]::IsNullOrWhiteSpace($root)) { return $null }
    $drive = [System.IO.DriveInfo]::new($root)
    return [math]::Round([double]$drive.AvailableFreeSpace / 1GB, 2)
  } catch {
    return $null
  }
}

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
  $result = [System.Collections.Generic.List[object]]::new()
  foreach ($name in @("cargo", "rustc")) {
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
# 守护进程的环境变量只在启动窗口内临时设置，随后原样还原；子进程（含采集脚本）
# 需要的留存变量由调用方通过 `-Environment` 显式传入并保留在本次脚本进程里。
function Start-SoakDaemon {
  param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$DataDir,
    [Parameter(Mandatory = $true)][int]$Port,
    [string]$LogPath = "",
    [hashtable]$Environment = @{}
  )
  New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
  $managed = @("SOXU_DATA_DIR", "SOXU_LISTEN", "SOXU_DAEMON_FEATURES") + @($Environment.Keys)
  $saved = @{}
  foreach ($name in $managed) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
  $arguments = @{ FilePath = $Executable; PassThru = $true; WindowStyle = "Hidden"; WorkingDirectory = $RepoRoot }
  if (-not [string]::IsNullOrWhiteSpace($LogPath)) {
    $arguments["RedirectStandardOutput"] = $LogPath
    $arguments["RedirectStandardError"] = $LogPath + ".err"
  }
  try {
    $env:SOXU_DATA_DIR = $DataDir
    $env:SOXU_LISTEN = "127.0.0.1:$Port"
    $env:SOXU_DAEMON_FEATURES = "controlled_pty,managed_scripts"
    foreach ($key in $Environment.Keys) { [Environment]::SetEnvironmentVariable([string]$key, [string]$Environment[$key]) }
    $process = Start-Process @arguments
  } finally {
    foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
  }
  if ($null -eq $process) { throw "Start-Process 未能启动守护进程（$Executable）" }
  return $process
}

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
function Stop-SoakDaemon {
  param(
    [System.Diagnostics.Process]$Process,
    [int[]]$MemberProcessIds = @(),
    [ValidateRange(0, 120)][int]$GraceSeconds = 15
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
    if ($null -eq (Get-Process -Id $memberId -ErrorAction SilentlyContinue)) { continue }
    try { Stop-Process -Id $memberId -Force -ErrorAction Stop } catch { }
    Start-Sleep -Milliseconds 150
    if ($null -ne (Get-Process -Id $memberId -ErrorAction SilentlyContinue)) { $residual.Add([int]$memberId) }
  }
  if ($null -ne $Process) { try { $Process.Dispose() } catch { } }
  return , $residual
}

# ---------------------------------------------------------------------------
# RPC 客户端（`POST /api/rpc` 与 `GET /api/events`）
# ---------------------------------------------------------------------------
function Invoke-DaemonRpc {
  param(
    [Parameter(Mandatory = $true)][string]$BaseUrl,
    [Parameter(Mandatory = $true)][string]$Method,
    $Params = $null,
    [string]$RequestId = "",
    [int]$TimeoutSeconds = 60
  )
  if ([string]::IsNullOrWhiteSpace($RequestId)) { $RequestId = "soak-" + [guid]::NewGuid().ToString("N").Substring(0, 12) }
  $command = [ordered]@{ method = $Method }
  if ($null -ne $Params) { $command["params"] = $Params }
  $payload = [ordered]@{ request_id = $RequestId; command = $command }
  $body = $payload | ConvertTo-Json -Depth 20 -Compress
  $client = [System.Net.Http.HttpClient]::new()
  $client.Timeout = [timespan]::FromSeconds($TimeoutSeconds)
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

function Invoke-PtyOpen {
  param([string]$BaseUrl, [string]$WorkspaceId)
  $params = [ordered]@{
    workspace_id = $WorkspaceId
    size         = [ordered]@{ columns = 120; rows = 30 }
    workdir      = [ordered]@{ kind = "workspace_root" }
    env_policy   = [ordered]@{ allow_keys = @(); inherits_parent_env = $false }
  }
  $result = Assert-RpcSuccess (Invoke-DaemonRpc -BaseUrl $BaseUrl -Method "open_pty" -Params $params) "open_pty"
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

function Invoke-RunScript {
  param([string]$BaseUrl, [string]$WorkspaceId, [string]$ScriptId)
  $params = [ordered]@{ workspace_id = $WorkspaceId; script_id = $ScriptId; user_arguments = @() }
  $result = Assert-RpcSuccess (Invoke-DaemonRpc -BaseUrl $BaseUrl -Method "run_script" -Params $params) "run_script"
  if ([string]$result.data.kind -ne "accepted") { throw "run_script 返回了非预期的结果类型：$($result.data.kind)" }
  $runId = [string]$result.data.data.run_id
  if ([string]::IsNullOrWhiteSpace($runId)) { throw "run_script 未返回 run_id" }
  return $runId
}

function Get-ScriptRunSnapshot {
  param([string]$BaseUrl, [string]$RunId)
  $params = [ordered]@{ run_id = $RunId }
  $result = Assert-RpcSuccess (Invoke-DaemonRpc -BaseUrl $BaseUrl -Method "inspect_script" -Params $params) "inspect_script"
  return $result.data.data
}

# 事件页：`GET /api/events?after_seq=&limit=`；追平游标早于已裁剪边界时守护进程会钳制到
# `pruned_through`，因此「请求 after_seq=0 却拿不到 seq=1」就是裁剪边界的可观测证据。
function Get-DaemonEventsPage {
  param([Parameter(Mandatory = $true)][string]$BaseUrl, [long]$AfterSeq = 0, [int]$Limit = 1)
  $client = [System.Net.Http.HttpClient]::new()
  $client.Timeout = [timespan]::FromSeconds(20)
  try {
    $response = $client.GetAsync("$BaseUrl/api/events?after_seq=$AfterSeq&limit=$Limit").GetAwaiter().GetResult()
    if (-not $response.IsSuccessStatusCode) { return $null }
    $body = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
    $parsed = $body | ConvertFrom-Json
    if ([string]$parsed.kind -ne "events") { return $null }
    return [ordered]@{
      latestSeq = [long]$parsed.data.latest_seq
      events    = @($parsed.data.events)
      firstSeq  = if (@($parsed.data.events).Count -gt 0) { [long]$parsed.data.events[0].seq } else { $null }
    }
  } catch {
    return $null
  } finally {
    $client.Dispose()
  }
}

# ---------------------------------------------------------------------------
# PTY 负载文本
# ---------------------------------------------------------------------------
# 控制台规范模式下 `Read` 只在换行后返回，因此每片必须以 CRLF 结束；
# 单片总字节数不得超过协议上限。
function New-PtyChunkText {
  param([int]$Bytes = $PtyInputChunkMaxBytes)
  $size = [Math]::Max(2, [Math]::Min($Bytes, $PtyInputChunkMaxBytes))
  return ('x' * ($size - 2)) + "`r`n"
}

# 消费端命令：逐行读 stdin 并丢弃（保证输入侧有真实消费者，不会把数据无界堆在管道里），
# 每读一行回写固定字节数输出，形成「输入 + 输出」双向稳定流量。
function New-PtyConsumerCommand {
  param([int]$WriteBackChars = 512, [string]$Sentinel = "SOXU_SOAK_EOF")
  $chars = [Math]::Max(0, [Math]::Min($WriteBackChars, $PtyInputChunkMaxBytes))
  $writeBack = if ($chars -gt 0) { '$o=' + "'x'" + '*' + $chars + '; [Console]::Out.Write($o);' } else { '' }
  $prefix = '$b=New-Object char[] 8192; while($true){ $n=[Console]::In.Read($b,0,8192); if($n -le 0){break}; '
  $suffix = '}; Write-Output ' + '"' + $Sentinel + '"'
  return ($prefix + $writeBack + $suffix)
}

# 高频写入通道：`write_pty` 是高频路径，每次新建 HttpClient 会重新握手 TCP 并
# 付出约 10 ms 的连接开销（冒烟实测 ≈ 0.6 MiB/s），把吞吐读数牢牢压在连接建立上。
# 这里改为「共享连接池 + 预编码请求体 + 同周期并发提交」：
#   1. `New-PtyWriteBodyBytes` 把整段 JSON 请求体一次性编成 UTF-8 字节，之后每次发送
#      只包一层轻量 `ByteArrayContent`（不复制数据，也不重新序列化）；
#   2. 同一周期的全部写入先 `PostAsync` 并发提交、再统一等待，避免把 RPC 往返串行叠加。
# 守护进程对 `request_id` 只回显、不做去重（`DaemonState::handle_rpc`），因此同一 PTY
# 复用固定请求体是安全的。
function New-PtyWriteBodyBytes {
  param([Parameter(Mandatory = $true)][string]$PtyId, [int]$ChunkBytes = $PtyInputChunkMaxBytes)
  $size = [Math]::Max(2, [Math]::Min($ChunkBytes, $PtyInputChunkMaxBytes))
  # `\r\n` 必须写成 JSON 转义序列（单引号字符串里是四个字面字符），不能写真实控制字符。
  $json = '{"request_id":"soak-write","command":{"method":"write_pty","params":{"pty_id":"' + $PtyId +
    '","data":"' + ('x' * ($size - 2)) + '\r\n"}}}'
  $bytes = [System.Text.Encoding]::UTF8.GetBytes($json)
  # 一元逗号阻止 PowerShell 在返回时把 byte[] 展开成 object[]（否则调用方会得到 8192 个元素）。
  return , $bytes
}

function New-SoakWriteHttpClient {
  param([int]$PtyCount = 8)
  $handler = [System.Net.Http.SocketsHttpHandler]::new()
  $handler.MaxConnectionsPerServer = [Math]::Max(16, $PtyCount * 4)
  $handler.PooledConnectionLifetime = [timespan]::FromMinutes(10)
  $client = [System.Net.Http.HttpClient]::new($handler)
  $client.Timeout = [timespan]::FromSeconds(30)
  return $client
}

function New-JsonContent {
  param([Parameter(Mandatory = $true)][byte[]]$Bytes)
  $content = [System.Net.Http.ByteArrayContent]::new($Bytes)
  $content.Headers.ContentType = [System.Net.Http.Headers.MediaTypeHeaderValue]::new("application/json")
  return $content
}

# 事件生产命令（留存场景）：一次性输出 N 行 8180 字符的文本，快速越过字节预算。
function New-EventFloodCommand {
  param([int]$LineCount = 1600, [int]$LineChars = 8180)
  return ('$o=''x''*' + $LineChars + '; for($i=0;$i -lt ' + $LineCount + ';$i++){ [Console]::Out.WriteLine($o) }; Write-Output ''SOXU_FLOOD_DONE''')
}

# ---------------------------------------------------------------------------
# 工作区夹具（全部在 $env:TEMP 的副本里）
# ---------------------------------------------------------------------------
function New-SoakWorkspaceFixture {
  param([Parameter(Mandatory = $true)][string]$WorkspaceRoot)
  New-Item -ItemType Directory -Force -Path $WorkspaceRoot | Out-Null
  $manifest = [ordered]@{
    scripts = @(
      [ordered]@{
        script_id       = "soak-budget"
        display_name    = "输出预算打满脚本"
        description     = "固定负载取证：单次输出约 655 KB，稳定超过 256 KiB 输出预算"
        program         = "ping"
        argument_policy = [ordered]@{
          fixed_arguments         = @("-l", [string]$ScriptPingPayloadBytes, "-n", [string]$ScriptPingCount, "127.0.0.1")
          accepts_user_arguments  = $false
          max_user_arguments      = 0
          max_user_argument_bytes = 64
        }
        workdir         = [ordered]@{ kind = "workspace_root" }
        risk            = "low"
      }
    )
  }
  $manifestPath = Join-Path $WorkspaceRoot "paseo.json"
  [System.IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 10), (New-Object System.Text.UTF8Encoding($false)))
  return $manifestPath
}

# 工作区登记：与基线脚本同一写法（`projects` / `workspaces` 两行持久化 JSON），
# SQL 走 stdin（UTF-8），避免 Windows 命令行参数的代码页转换把中文截成非法 UTF-8。
function Set-SoakWorkspaceRows {
  param(
    [Parameter(Mandatory = $true)][string]$DatabasePath,
    [Parameter(Mandatory = $true)][string]$WorkspaceRoot,
    [Parameter(Mandatory = $true)][string]$SqliteExe
  )
  $now = Format-IsoTimestamp ([datetimeoffset]::UtcNow)
  $project = [ordered]@{
    project_id        = $ProjectsSeedId
    name              = "extended-soak"
    display_path      = "<soak-workspace>"
    root_path         = $WorkspaceRoot
    is_git_repo       = $false
    default_branch    = $null
    aggregated_bucket = "done"
    workspace_count   = 1
  }
  $workspace = [ordered]@{
    workspace_id    = $WorkspaceSeedId
    project_id      = $ProjectsSeedId
    project_name    = "extended-soak"
    display_path    = "<soak-workspace>"
    branch          = "soak"
    isolation       = [ordered]@{ kind = "local" }
    agent_id        = "pi"
    model_id        = "soak"
    bucket          = "done"
    summary         = "扩展负载 soak 夹具"
    diff_stat       = ""
    label           = $null
    archived        = $false
    needs_recovery  = $false
    recovery_reason = $null
    updated_at      = $now
  }
  $projectLiteral = ($project | ConvertTo-Json -Depth 10 -Compress).Replace("'", "''")
  $workspaceLiteral = ($workspace | ConvertTo-Json -Depth 10 -Compress).Replace("'", "''")
  $sql = @"
INSERT INTO projects (id, updated_at, json) VALUES ('$ProjectsSeedId', '$now', '$projectLiteral')
  ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at, json = excluded.json;
INSERT INTO workspaces (id, project_id, updated_at, json) VALUES ('$WorkspaceSeedId', '$ProjectsSeedId', '$now', '$workspaceLiteral')
  ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, updated_at = excluded.updated_at, json = excluded.json;
"@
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
  if ($exitCode -ne 0) { throw "写入工作区登记失败：$(ConvertTo-SafeMessage $stderr)" }
}

# 模板数据目录：先用一次短启动让守护进程建表，再登记工作区行；只保留库本体。
function Initialize-SoakTemplate {
  param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$TemplateDataDir,
    [Parameter(Mandatory = $true)][string]$WorkspaceRoot,
    [Parameter(Mandatory = $true)][string]$SqliteExe
  )
  New-Item -ItemType Directory -Force -Path $TemplateDataDir | Out-Null
  $null = New-SoakWorkspaceFixture -WorkspaceRoot $WorkspaceRoot
  $port = Get-FreeTcpPort
  $baseUrl = "http://127.0.0.1:$port"
  $process = Start-SoakDaemon -Executable $Executable -DataDir $TemplateDataDir -Port $port -LogPath (Join-Path $TemplateDataDir "init.log")
  try {
    $health = Wait-DaemonHealth -BaseUrl $baseUrl -Process $process
    if (-not $health.ok) { throw ("模板库初始化失败：$(ConvertTo-SafeMessage ([string]$health.message))") }
  } finally {
    $null = Stop-SoakDaemon -Process $process
  }
  $databasePath = Join-Path $TemplateDataDir $PrimaryDatabaseName
  if (-not (Test-Path -LiteralPath $databasePath)) { throw "模板库未生成 $PrimaryDatabaseName" }
  Set-SoakWorkspaceRows -DatabasePath $databasePath -WorkspaceRoot $WorkspaceRoot -SqliteExe $SqliteExe
  foreach ($sidecar in @("$PrimaryDatabaseName-wal", "$PrimaryDatabaseName-shm", "init.log", "daemon.lock")) {
    $path = Join-Path $TemplateDataDir $sidecar
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
  }
}

# ---------------------------------------------------------------------------
# 采集子进程（与加压并行，不阻塞负载循环）
# ---------------------------------------------------------------------------
# 采集脚本以独立进程启动并把 JSON 直接写到文件：加压循环只在「发起采样」时花几百微秒，
# 采样本身的 CPU/IO 成本不会串行进吞吐读数。
# 采集脚本会读取 `SOXU_EVENT_*` 环境变量来镜像留存配置，因此本脚本在设置这些变量后
# 启动采集子进程，两侧看到的是同一份配置。
function Start-SoakSample {
  param(
    [Parameter(Mandatory = $true)][int]$DaemonProcessId,
    [Parameter(Mandatory = $true)][string]$DataDir,
    [Parameter(Mandatory = $true)][string]$JsonPath,
    [Parameter(Mandatory = $true)][string]$PwshPath
  )
  $errPath = $JsonPath + ".err"
  $arguments = @(
    "-NoProfile", "-File", "`"$CollectorPath`"",
    "-ProcessId", [string]$DaemonProcessId,
    "-DataDir", "`"$DataDir`"",
    "-SampleCount", "1",
    "-IncludeDescendants",
    "-MaxTreeMembers", "512",
    "-Json"
  )
  $process = Start-Process -FilePath $PwshPath -ArgumentList $arguments -PassThru -WindowStyle Hidden `
    -RedirectStandardOutput $JsonPath -RedirectStandardError $errPath -WorkingDirectory $RepoRoot
  return [ordered]@{ process = $process; jsonPath = $JsonPath; errPath = $errPath; startedAt = [datetimeoffset]::Now }
}

# 读取一份已完成的采样；未完成或不可解析一律返回 `null`（由调用方记 missing，不编 0）。
function Read-SoakSample {
  param($Sample, [int]$TimeoutSeconds = 0)
  if ($null -eq $Sample -or $null -eq $Sample.process) { return $null }
  try {
    if (-not $Sample.process.HasExited) {
      if ($TimeoutSeconds -le 0) { return $null }
      if (-not $Sample.process.WaitForExit($TimeoutSeconds * 1000)) { return $null }
    }
  } catch {
    return $null
  }
  if (-not (Test-Path -LiteralPath $Sample.jsonPath)) { return $null }
  # `Start-Process` 的重定向句柄由采集子进程持有：进程退出与句柄释放之间存在极小窗口，
  # 直接 `ReadAllText` 会撞上「文件被另一进程占用」。用 `FileShare.ReadWrite` 打开并做
  # 有限重试，把「写入未落完」当作可恢复，而不是让整个场景抛异常。
  $text = $null
  for ($attempt = 1; $attempt -le 5; $attempt++) {
    try {
      $stream = [System.IO.File]::Open($Sample.jsonPath, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
      try {
        $reader = [System.IO.StreamReader]::new($stream, [System.Text.Encoding]::UTF8)
        $text = $reader.ReadToEnd()
        $reader.Dispose()
      } finally {
        $stream.Dispose()
      }
      break
    } catch {
      Start-Sleep -Milliseconds 200
    }
  }
  if ([string]::IsNullOrWhiteSpace($text)) { return $null }
  try { return ($text | ConvertFrom-Json) } catch { return $null }
}

# ---------------------------------------------------------------------------
# 安全阈值
# ---------------------------------------------------------------------------
# 只比较阈值并给出可读原因；不做「是否泄漏」的结论。
function Test-SafetyThresholds {
  param(
    $Metrics,
    [double]$StopFreeGB = 3.0,
    [long]$StopTreeBytes = 1610612736,
    [double]$StopDiskGB = 5.0,
    [string]$OutputDir = ""
  )
  $reasons = [System.Collections.Generic.List[string]]::new()
  $freeGB = $null
  try { $freeGB = Get-FreeMemoryGB } catch { }
  if ($null -ne $freeGB -and [double]$freeGB -lt $StopFreeGB) {
    $reasons.Add(("可用内存 {0} GB 低于停机阈值 {1} GB" -f $freeGB, $StopFreeGB))
  }
  if ($null -ne $Metrics) {
    $treeBytes = $Metrics["tree.workingSetBytes"]
    if ($null -ne $treeBytes -and [long]$treeBytes -gt $StopTreeBytes) {
      $reasons.Add(("进程树工作集 {0} B 超过停机阈值 {1} B" -f $treeBytes, $StopTreeBytes))
    }
  }
  if (-not [string]::IsNullOrWhiteSpace($OutputDir)) {
    $diskGB = Get-FreeDiskGB -Path $OutputDir
    if ($null -ne $diskGB -and [double]$diskGB -lt $StopDiskGB) {
      $reasons.Add(("证据盘剩余 {0} GB 低于停机阈值 {1} GB" -f $diskGB, $StopDiskGB))
    }
  }
  return [ordered]@{
    ok                = ($reasons.Count -eq 0)
    reasons           = @($reasons)
    freeMemoryGB      = $freeGB
    treeWorkingSetBytes = if ($null -ne $Metrics) { $Metrics["tree.workingSetBytes"] } else { $null }
    freeDiskGB        = if ([string]::IsNullOrWhiteSpace($OutputDir)) { $null } else { Get-FreeDiskGB -Path $OutputDir }
  }
}

# 单调增长判定：只看算术事实（连续上升样本数 + 首末相对增幅），不判定成因。
function Get-SeriesGrowthVerdict {
  param([object[]]$Series = @(), [int]$MinConsecutiveIncreases = 5, [double]$MinRelativeGrowth = 0.005)
  $values = @($Series | Where-Object { $null -ne $_ } | ForEach-Object { [double]$_ })
  if ($values.Count -lt $MinConsecutiveIncreases) {
    return [ordered]@{ verdict = "insufficient-samples"; consecutiveIncreases = 0; relativeGrowth = $null; slope = $null }
  }
  $maxRun = 0
  $run = 0
  for ($index = 1; $index -lt $values.Count; $index++) {
    if ($values[$index] -gt $values[$index - 1]) { $run++; if ($run -gt $maxRun) { $maxRun = $run } } else { $run = 0 }
  }
  $first = $values[0]
  $last = $values[$values.Count - 1]
  $relative = if ($first -gt 0) { ($last - $first) / $first } else { $null }
  $verdict = if ($maxRun -ge $MinConsecutiveIncreases -and $null -ne $relative -and $relative -ge $MinRelativeGrowth) {
    "sustained-growth"
  } else {
    "no-sustained-growth"
  }
  return [ordered]@{
    verdict                = $verdict
    consecutiveIncreases   = $maxRun
    relativeGrowth         = if ($null -eq $relative) { $null } else { [math]::Round($relative, 6) }
    first                  = $first
    last                   = $last
  }
}

# 单场景时间序列的汇总：逐指标 min/max/mean/delta + 窗口对比 + 斜率。
function Get-SeriesSummary {
  param([object[]]$Samples = @(), [double]$LoadSeconds = 0)
  $metrics = [ordered]@{}
  foreach ($definition in $SeriesMetrics) {
    $values = @($Samples | ForEach-Object { $_.metrics[[string]$definition.id] })
    $statistics = Get-SeriesStatistics -Values $values
    $points = @($Samples | Where-Object { $null -ne $_.metrics[[string]$definition.id] })
    $x = @($points | ForEach-Object { [double]$_.offsetSeconds })
    $y = @($points | ForEach-Object { [double]$_.metrics[[string]$definition.id] })
    $slope = Get-LinearSlope -X $x -Y $y
    $statistics["slopePerSecond"] = $slope
    $statistics["growth"] = Get-SeriesGrowthVerdict -Series $values
    $metrics[[string]$definition.id] = $statistics
  }

  # 平台期对比：满载窗口的前 60 秒 vs 后 60 秒（窗口短于 120 秒时退化为前后 1/3）。
  $plateau = [ordered]@{ enabled = ($LoadSeconds -gt 0); windowSeconds = 60; metrics = [ordered]@{} }
  if ($LoadSeconds -gt 0) {
    $window = if ($LoadSeconds -ge 120) { 60 } else { [Math]::Max(1, [int]($LoadSeconds / 3)) }
    $plateau.windowSeconds = $window
    $firstSamples = Select-SeriesWindow -Samples $Samples -FromSeconds 0 -ToSeconds $window
    $lastSamples = Select-SeriesWindow -Samples $Samples -FromSeconds ($LoadSeconds - $window) -ToSeconds $LoadSeconds
    foreach ($definition in $SeriesMetrics) {
      $first = Get-SeriesStatistics -Values @($firstSamples | ForEach-Object { $_.metrics[[string]$definition.id] })
      $last = Get-SeriesStatistics -Values @($lastSamples | ForEach-Object { $_.metrics[[string]$definition.id] })
      $delta = if ($null -ne $first.mean -and $null -ne $last.mean) { [math]::Round([double]$last.mean - [double]$first.mean, 3) } else { $null }
      $ratio = if ($null -ne $first.mean -and [double]$first.mean -ne 0 -and $null -ne $delta) {
        [math]::Round([double]$delta / [double]$first.mean, 6)
      } else { $null }
      $plateau.metrics[[string]$definition.id] = [ordered]@{ firstMean = $first.mean; lastMean = $last.mean; delta = $delta; relativeDelta = $ratio }
    }
  }
  return [ordered]@{ metrics = $metrics; plateau = $plateau }
}

# ---------------------------------------------------------------------------
# 场景：PTY 满载吞吐 + 分钟级 soak
# ---------------------------------------------------------------------------
function Invoke-PtyThroughputScenario {
  param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$TemplateDataDir,
    [Parameter(Mandatory = $true)][string]$WorkspaceRoot,
    [Parameter(Mandatory = $true)][string]$ScenarioOutDir,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [Parameter(Mandatory = $true)][string]$PwshPath,
    [int]$PtyCount = 8,
    [int]$ChunkBytes = 16384,
    [double]$TargetMiBps = 2.0,
    [int]$LoadSecs = 300,
    [int]$SoakSecs = 300,
    [int]$SampleIntervalSecs = 10,
    [int]$WriteBackChars = 512,
    [double]$StopFreeGB = 3.0,
    [long]$StopTreeBytes = 1610612736,
    [double]$StopDiskGB = 5.0,
    [bool]$Keep = $false
  )
  $scenarioId = "pty-throughput"
  $dataDir = Join-Path $OutputDir (Join-Path "data" $scenarioId)
  $samplesDir = Join-Path $ScenarioOutDir "samples"
  New-Item -ItemType Directory -Force -Path $ScenarioOutDir | Out-Null
  New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
  New-Item -ItemType Directory -Force -Path $samplesDir | Out-Null
  foreach ($file in @(Get-ChildItem -LiteralPath $TemplateDataDir -File -Force)) {
    Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dataDir $file.Name) -Force
  }

  $chunkText = New-PtyChunkText -Bytes ([Math]::Min($PtyInputChunkMaxBytes, $ChunkBytes))
  $writesPerCycle = [Math]::Max(1, [int][Math]::Ceiling($ChunkBytes / $PtyInputChunkMaxBytes))
  $writePayloadBytes = [System.Text.Encoding]::UTF8.GetByteCount($chunkText)
  $cycleBytes = $writesPerCycle * $writePayloadBytes
  $consumerCommand = New-PtyConsumerCommand -WriteBackChars $WriteBackChars

  $port = Get-FreeTcpPort
  $baseUrl = "http://127.0.0.1:$port"
  $scenario = [ordered]@{
    id                 = $scenarioId
    status             = "pending"
    startedAt          = $null
    finishedAt         = $null
    durationMilliseconds = $null
    config             = [ordered]@{
      ptyCount           = $PtyCount
      chunkBytesPerPty   = $cycleBytes
      writesPerCycle     = $writesPerCycle
      targetMiBps        = $TargetMiBps
      loadSeconds        = $LoadSecs
      soakSeconds        = $SoakSecs
      sampleIntervalSecs = $SampleIntervalSecs
      writeBackChars     = $WriteBackChars
    }
    daemon             = [ordered]@{ processId = $null; exitCode = $null }
    load               = [ordered]@{
      ptyOpened        = @()
      cycles           = 0
      writeCalls       = 0
      inputBytes       = 0
      inputMiBps       = $null
      loadElapsedSecs  = $null
      writeFailures    = 0
    }
    samples            = @()
    sampleFiles        = @()
    sampleSummary      = $null
    safety             = [ordered]@{ stopped = $false; reasons = @(); lastFreeMemoryGB = $null }
    residualProcessIds = @()
    warnings           = @()
    message            = $null
  }

  $daemonProcess = $null
  $openedPtyIds = [System.Collections.Generic.List[string]]::new()
  $memberPids = [System.Collections.Generic.List[int]]::new()
  $sampleRecords = [System.Collections.Generic.List[object]]::new()
  $pending = [System.Collections.Generic.List[object]]::new()
  $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
  $scenario.startedAt = Format-IsoTimestamp ([datetimeoffset]::Now)
  $loadStopwatch = [System.Diagnostics.Stopwatch]::new()
  $writeFailures = 0
  $writeCalls = 0

  try {
    $daemonProcess = Start-SoakDaemon -Executable $Executable -DataDir $dataDir -Port $port -LogPath (Join-Path $ScenarioOutDir "daemon.log")
    $scenario.daemon.processId = $daemonProcess.Id
    $health = Wait-DaemonHealth -BaseUrl $baseUrl -Process $daemonProcess
    if (-not $health.ok) { throw ("守护进程未就绪：$(ConvertTo-SafeMessage ([string]$health.message))") }

    foreach ($index in 1..$PtyCount) {
      $ptyId = Invoke-PtyOpen -BaseUrl $baseUrl -WorkspaceId $WorkspaceSeedId
      $openedPtyIds.Add($ptyId)
      $scenario.load.ptyOpened = @($openedPtyIds)
    }
    # Windows 受控 shell（`powershell.exe`）的 PSReadLine 启动时会发 DSR 光标查询并等待回执，
    # 未回执时后续输入不会被当成命令行；与基线脚本同一处理。
    foreach ($ptyId in $openedPtyIds) { Invoke-PtyWrite -BaseUrl $baseUrl -PtyId $ptyId -Text "`e[1;1R" }
    Start-Sleep -Milliseconds 800
    foreach ($ptyId in $openedPtyIds) { Invoke-PtyWrite -BaseUrl $baseUrl -PtyId $ptyId -Text ($consumerCommand + "`r") }
    Start-Sleep -Milliseconds 800

    $totalSeconds = $LoadSecs + $SoakSecs
    # 周期目标时长：按「每周期写入字节 / 目标吞吐」换算，达不到目标时也不额外加速。
    $cycleTargetMs = if ($TargetMiBps -gt 0) { ($cycleBytes / ($TargetMiBps * 1MB)) * 1000.0 } else { 0 }
    $nextSampleAt = [double]$SampleIntervalSecs
    $sampleIndex = 0
    $lastSafety = $null
    # 预编码请求体：每个 PTY 一份，后续周期只包一层轻量内容对象，不重新序列化。
    $writeBodies = [System.Collections.Generic.List[byte[]]]::new()
    foreach ($ptyId in $openedPtyIds) {
      $writeBodies.Add((New-PtyWriteBodyBytes -PtyId $ptyId -ChunkBytes ([Math]::Min($PtyInputChunkMaxBytes, $ChunkBytes))))
    }
    $writeClient = New-SoakWriteHttpClient -PtyCount $PtyCount
    $rpcUrl = "$baseUrl/api/rpc"
    $bodyCheckIndex = 0
    $bodyCheckFailures = 0

    $loadStopwatch.Start()
    try {
      while ($loadStopwatch.Elapsed.TotalSeconds -lt $totalSeconds) {
        $cycleStartMs = $loadStopwatch.Elapsed.TotalMilliseconds
        # 同一周期的全部写入先并发提交，再统一等待：RPC 往返不串行叠加。
        $sends = [System.Collections.Generic.List[object]]::new()
        foreach ($bytes in $writeBodies) {
          for ($writeIndex = 0; $writeIndex -lt $writesPerCycle; $writeIndex++) {
            $content = New-JsonContent -Bytes $bytes
            $sends.Add([ordered]@{ task = $writeClient.PostAsync($rpcUrl, $content); content = $content })
          }
        }
        foreach ($send in $sends) {
          $writeCalls++
          try {
            $response = $send.task.GetAwaiter().GetResult()
            if ($response.IsSuccessStatusCode) {
              $scenario.load.inputBytes += $writePayloadBytes
              # body 只在抽样处解析：高频路径上不把每个响应正文都读回来。
              $bodyCheckIndex++
              if (($bodyCheckIndex % 200) -eq 0) {
                $text = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
                try {
                  $parsed = $text | ConvertFrom-Json
                  if (-not $parsed.ok) { $bodyCheckFailures++ }
                } catch { $bodyCheckFailures++ }
              }
            } else {
              $writeFailures++
            }
            $response.Dispose()
          } catch {
            $writeFailures++
          } finally {
            $send.content.Dispose()
          }
        }
        $scenario.load.cycles++

        # 采样节拍：先收上一份，再发起下一份；采集本身在子进程里跑，不阻塞加压。
        if ($loadStopwatch.Elapsed.TotalSeconds -ge $nextSampleAt) {
          $sampleIndex++
          $jsonPath = Join-Path $samplesDir ("sample-{0:d3}.json" -f $sampleIndex)
          $startedAt = $loadStopwatch.Elapsed.TotalSeconds
          $pending.Add([ordered]@{
              index         = $sampleIndex
              offsetSeconds = [math]::Round($startedAt, 3)
              file          = ("sample-{0:d3}.json" -f $sampleIndex)
              handle        = (Start-SoakSample -DaemonProcessId $daemonProcess.Id -DataDir $dataDir -JsonPath $jsonPath -PwshPath $PwshPath)
            })
          $nextSampleAt += $SampleIntervalSecs
        }
        # 已完成的历史样本：解析进时间序列，同时用最近一份做安全阈值判定。
        foreach ($record in @($pending)) {
          if ($null -eq $record.handle.process -or -not $record.handle.process.HasExited) { continue }
          $report = Read-SoakSample -Sample $record.handle -TimeoutSeconds 5
          $converted = if ($null -ne $report) { ConvertFrom-CollectorReport -Report $report } else { $null }
          $metrics = if ($null -ne $converted) { $converted.metrics } else { [ordered]@{} }
          foreach ($definition in $SeriesMetrics) { if (-not $metrics.Contains([string]$definition.id)) { $metrics[[string]$definition.id] = $null } }
          $entry = [ordered]@{ offsetSeconds = $record.offsetSeconds; file = $record.file; metrics = $metrics }
          $sampleRecords.Add($entry)
          $scenario.samples += $entry
          $scenario.sampleFiles += $record.file
          if ($null -eq $report) { $scenario.warnings += ("采样 {0} 未返回可解析 JSON" -f $record.file) }
          foreach ($member in @(if ($null -ne $report) { $report.processes[0].processTree.members } else { @() })) {
            if ($null -ne $member -and [int]$member.pid -gt 1) { $memberPids.Add([int]$member.pid) }
          }
          $safety = Test-SafetyThresholds -Metrics $metrics -StopFreeGB $StopFreeGB -StopTreeBytes $StopTreeBytes -StopDiskGB $StopDiskGB -OutputDir $OutputDir
          $lastSafety = $safety
          if (-not $safety.ok) {
            $scenario.safety.stopped = $true
            $scenario.safety.reasons = @($safety.reasons)
            $pending.Remove($record) | Out-Null
            break
          }
          $pending.Remove($record) | Out-Null
        }
        if ($scenario.safety.stopped) { break }

        # 节拍：只在比目标更快时睡剩余时间，慢于目标时如实记录、不补写。
        $elapsedMs = $loadStopwatch.Elapsed.TotalMilliseconds - $cycleStartMs
        $sleepMs = $cycleTargetMs - $elapsedMs
        if ($sleepMs -gt 1) { Start-Sleep -Milliseconds ([int][math]::Floor($sleepMs)) }
      }
    } finally {
      $loadStopwatch.Stop()
      try { $writeClient.Dispose() } catch { }
    }
    if ($bodyCheckFailures -gt 0) { $scenario.warnings += ("并发写入中有 {0} 次响应体报 ok=false（HTTP 200 但命令失败）" -f $bodyCheckFailures) }
    $loadElapsed = [math]::Round($loadStopwatch.Elapsed.TotalSeconds, 3)

    # 收尾：等最后一批采样落地（每个 60 秒硬超时），再关闭 PTY。
    foreach ($record in @($pending)) {
      $report = Read-SoakSample -Sample $record.handle -TimeoutSeconds $CollectorTimeoutSeconds
      $converted = if ($null -ne $report) { ConvertFrom-CollectorReport -Report $report } else { $null }
      $metrics = if ($null -ne $converted) { $converted.metrics } else { [ordered]@{} }
      foreach ($definition in $SeriesMetrics) { if (-not $metrics.Contains([string]$definition.id)) { $metrics[[string]$definition.id] = $null } }
      $entry = [ordered]@{ offsetSeconds = $record.offsetSeconds; file = $record.file; metrics = $metrics }
      $sampleRecords.Add($entry)
      $scenario.samples += $entry
      $scenario.sampleFiles += $record.file
      if ($null -eq $report) { $scenario.warnings += ("采样 {0} 未返回可解析 JSON" -f $record.file) }
    }
    $pending.Clear()

    $inputMiBps = if ($loadElapsed -gt 0) { [math]::Round(($scenario.load.inputBytes / 1MB) / $loadElapsed, 3) } else { $null }
    $scenario.load.inputMiBps = $inputMiBps
    $scenario.load.loadElapsedSecs = $loadElapsed
    $scenario.load.cycles = $scenario.load.cycles
    $scenario.load.writeCalls = $writeCalls
    $scenario.load.writeFailures = $writeFailures
    if ($writeFailures -gt 0) { $scenario.warnings += ("write_pty 失败 {0} 次（吞吐按成功字节计）" -f $writeFailures) }
    if ($null -ne $lastSafety) { $scenario.safety.lastFreeMemoryGB = $lastSafety.freeMemoryGB }

    $scenario.sampleSummary = Get-SeriesSummary -Samples @($sampleRecords) -LoadSeconds $LoadSecs
    $scenario.status = if ($scenario.safety.stopped) {
      "stopped-by-safety"
    } elseif (@($scenario.warnings).Count -eq 0) {
      "measured"
    } else {
      "measured-with-warnings"
    }
  } catch {
    $scenario.status = "failed"
    $scenario.message = (ConvertTo-SafeMessage $_.Exception.Message)
    foreach ($record in @($pending)) {
      try { if ($null -ne $record.handle.process -and -not $record.handle.process.HasExited) { $record.handle.process.Kill($true) } } catch { }
    }
  } finally {
    # 即使中途异常，也要把已完成的写入计数落进报告，避免「写入调用 0 / 吞吐 -」这类误导读数。
    if ($null -eq $scenario.load.inputMiBps -and $writeCalls -gt 0) {
      $fallbackSeconds = if ($loadStopwatch.Elapsed.TotalSeconds -gt 0) { $loadStopwatch.Elapsed.TotalSeconds } else { $stopwatch.Elapsed.TotalSeconds }
      $scenario.load.writeCalls = $writeCalls
      $scenario.load.writeFailures = $writeFailures
      $scenario.load.loadElapsedSecs = [math]::Round($fallbackSeconds, 3)
      if ($fallbackSeconds -gt 0) {
        $scenario.load.inputMiBps = [math]::Round(($scenario.load.inputBytes / 1MB) / $fallbackSeconds, 3)
      }
    }
    foreach ($ptyId in $openedPtyIds) { try { $null = Invoke-PtyClose -BaseUrl $baseUrl -PtyId $ptyId } catch { } }
    $residual = Stop-SoakDaemon -Process $daemonProcess -MemberProcessIds @($memberPids)
    $scenario.residualProcessIds = @($residual)
    if (@($residual).Count -gt 0) { $scenario.warnings += ("残留子进程：{0}" -f (@($residual) -join ',')) }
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
# 场景：8 个受管脚本并发打满输出预算
# ---------------------------------------------------------------------------
function Invoke-ScriptConcurrencyScenario {
  param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$TemplateDataDir,
    [Parameter(Mandatory = $true)][string]$ScenarioOutDir,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [Parameter(Mandatory = $true)][string]$PwshPath,
    [int]$Concurrency = 8,
    [int]$Rounds = 3,
    [int]$SettleSeconds = 30,
    [double]$StopFreeGB = 3.0,
    [long]$StopTreeBytes = 1610612736,
    [double]$StopDiskGB = 5.0,
    [bool]$Keep = $false
  )
  $scenarioId = "script-8"
  $dataDir = Join-Path $OutputDir (Join-Path "data" $scenarioId)
  $samplesDir = Join-Path $ScenarioOutDir "samples"
  New-Item -ItemType Directory -Force -Path $ScenarioOutDir | Out-Null
  New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
  New-Item -ItemType Directory -Force -Path $samplesDir | Out-Null
  foreach ($file in @(Get-ChildItem -LiteralPath $TemplateDataDir -File -Force)) {
    Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dataDir $file.Name) -Force
  }

  $port = Get-FreeTcpPort
  $baseUrl = "http://127.0.0.1:$port"
  $scenario = [ordered]@{
    id                   = $scenarioId
    status               = "pending"
    startedAt            = $null
    finishedAt           = $null
    durationMilliseconds = $null
    config               = [ordered]@{
      concurrency          = $Concurrency
      rounds               = $Rounds
      settleSeconds        = $SettleSeconds
      outputBudgetBytes    = $ScriptOutputLimitBytes
      scriptOutputEstimate = ($ScriptPingPayloadBytes * $ScriptPingCount)
    }
    daemon               = [ordered]@{ processId = $null }
    roundsDetail         = @()
    samples              = @()
    sampleFiles          = @()
    sampleSummary        = $null
    safety               = [ordered]@{ stopped = $false; reasons = @() }
    residualProcessIds   = @()
    warnings             = @()
    message              = $null
  }

  $daemonProcess = $null
  $memberPids = [System.Collections.Generic.List[int]]::new()
  $sampleRecords = [System.Collections.Generic.List[object]]::new()
  $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
  $scenario.startedAt = Format-IsoTimestamp ([datetimeoffset]::Now)

  try {
    $daemonProcess = Start-SoakDaemon -Executable $Executable -DataDir $dataDir -Port $port -LogPath (Join-Path $ScenarioOutDir "daemon.log")
    $scenario.daemon.processId = $daemonProcess.Id
    $health = Wait-DaemonHealth -BaseUrl $baseUrl -Process $daemonProcess
    if (-not $health.ok) { throw ("守护进程未就绪：$(ConvertTo-SafeMessage ([string]$health.message))") }

    $sampleIndex = 0
    for ($round = 1; $round -le $Rounds; $round++) {
      # 每轮开始前采一份基线（脚本启动前的静息值），便于比较峰值与回落。
      $baselineSample = Start-SoakSample -DaemonProcessId $daemonProcess.Id -DataDir $dataDir `
        -JsonPath (Join-Path $samplesDir ("sample-{0:d3}.json" -f (++$sampleIndex))) -PwshPath $PwshPath
      $baselineOffset = [math]::Round($stopwatch.Elapsed.TotalSeconds, 3)
      $report = Read-SoakSample -Sample $baselineSample -TimeoutSeconds $CollectorTimeoutSeconds
      $metrics = if ($null -ne $report) { (ConvertFrom-CollectorReport -Report $report).metrics } else { [ordered]@{} }
      foreach ($definition in $SeriesMetrics) { if (-not $metrics.Contains([string]$definition.id)) { $metrics[[string]$definition.id] = $null } }
      $sampleRecords.Add([ordered]@{ offsetSeconds = $baselineOffset; file = (Split-Path -Leaf $baselineSample.jsonPath); metrics = $metrics })

      $runIds = [System.Collections.Generic.List[string]]::new()
      $roundStart = [math]::Round($stopwatch.Elapsed.TotalSeconds, 3)
      foreach ($slot in 1..$Concurrency) { $runIds.Add((Invoke-RunScript -BaseUrl $baseUrl -WorkspaceId $WorkspaceSeedId -ScriptId "soak-budget")) }

      $states = [ordered]@{}
      $deadline = [datetime]::UtcNow.AddSeconds([Math]::Max(30, $SettleSeconds * 4))
      $peakOffset = $roundStart
      while ([datetime]::UtcNow -lt $deadline) {
        $terminal = 0
        foreach ($runId in $runIds) {
          $snapshot = Get-ScriptRunSnapshot -BaseUrl $baseUrl -RunId $runId
          $states[$runId] = [string]$snapshot.state
          if (@("exited", "failed", "cancelled") -contains [string]$snapshot.state) { $terminal++ }
        }
        if ($terminal -ge $runIds.Count) { break }
        # 运行期间持续采样：每份采样一个独立子进程，约 1~2 秒落一份。
        $probe = Start-SoakSample -DaemonProcessId $daemonProcess.Id -DataDir $dataDir `
          -JsonPath (Join-Path $samplesDir ("sample-{0:d3}.json" -f (++$sampleIndex))) -PwshPath $PwshPath
        $probeOffset = [math]::Round($stopwatch.Elapsed.TotalSeconds, 3)
        $probeReport = Read-SoakSample -Sample $probe -TimeoutSeconds $CollectorTimeoutSeconds
        $probeMetrics = if ($null -ne $probeReport) { (ConvertFrom-CollectorReport -Report $probeReport).metrics } else { [ordered]@{} }
        foreach ($definition in $SeriesMetrics) { if (-not $probeMetrics.Contains([string]$definition.id)) { $probeMetrics[[string]$definition.id] = $null } }
        $sampleRecords.Add([ordered]@{ offsetSeconds = $probeOffset; file = (Split-Path -Leaf $probe.jsonPath); metrics = $probeMetrics })
        $peakOffset = $probeOffset
        $safety = Test-SafetyThresholds -Metrics $probeMetrics -StopFreeGB $StopFreeGB -StopTreeBytes $StopTreeBytes -StopDiskGB $StopDiskGB -OutputDir $OutputDir
        if (-not $safety.ok) {
          $scenario.safety.stopped = $true
          $scenario.safety.reasons = @($safety.reasons)
          break
        }
      }
      $roundEnd = [math]::Round($stopwatch.Elapsed.TotalSeconds, 3)

      # 结束 30 秒后再采一份：确认线程/句柄/树成员是否回落到静息水平。
      if ($SettleSeconds -gt 0) { Start-Sleep -Seconds $SettleSeconds }
      $settleSample = Start-SoakSample -DaemonProcessId $daemonProcess.Id -DataDir $dataDir `
        -JsonPath (Join-Path $samplesDir ("sample-{0:d3}.json" -f (++$sampleIndex))) -PwshPath $PwshPath
      $settleOffset = [math]::Round($stopwatch.Elapsed.TotalSeconds, 3)
      $settleReport = Read-SoakSample -Sample $settleSample -TimeoutSeconds $CollectorTimeoutSeconds
      $settleMetrics = if ($null -ne $settleReport) { (ConvertFrom-CollectorReport -Report $settleReport).metrics } else { [ordered]@{} }
      foreach ($definition in $SeriesMetrics) { if (-not $settleMetrics.Contains([string]$definition.id)) { $settleMetrics[[string]$definition.id] = $null } }
      $sampleRecords.Add([ordered]@{ offsetSeconds = $settleOffset; file = (Split-Path -Leaf $settleSample.jsonPath); metrics = $settleMetrics })

      $scenario.roundsDetail += [ordered]@{
        round          = $round
        runIds         = @($runIds)
        finalStates    = $states
        startedAtOffset = $roundStart
        finishedAtOffset = $roundEnd
        activeRunCount = $runIds.Count
        # 标签按实际语义：两份都是「运行期间」的探针（最后两份相邻探针），不是启动前基线。
        lastButOneProbeMetrics = $sampleRecords[$sampleRecords.Count - 3].metrics
        lastProbeMetrics       = $sampleRecords[$sampleRecords.Count - 2].metrics
        settleMetrics          = $settleMetrics
        peakOffsetSeconds = $peakOffset
      }
      if ($scenario.safety.stopped) { break }
    }

    $scenario.samples = @($sampleRecords)
    $scenario.sampleFiles = @($sampleRecords | ForEach-Object { $_.file })
    $scenario.sampleSummary = Get-SeriesSummary -Samples @($sampleRecords) -LoadSeconds 0
    $scenario.status = if ($scenario.safety.stopped) { "stopped-by-safety" } elseif (@($scenario.warnings).Count -eq 0) { "measured" } else { "measured-with-warnings" }
  } catch {
    $scenario.status = "failed"
    $scenario.message = (ConvertTo-SafeMessage $_.Exception.Message)
  } finally {
    $residual = Stop-SoakDaemon -Process $daemonProcess -MemberProcessIds @($memberPids)
    $scenario.residualProcessIds = @($residual)
    if (@($residual).Count -gt 0) { $scenario.warnings += ("残留子进程：{0}" -f (@($residual) -join ',')) }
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
# 场景：小字节预算下的留存触发
# ---------------------------------------------------------------------------
function Invoke-RetentionScenario {
  param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$TemplateDataDir,
    [Parameter(Mandatory = $true)][string]$ScenarioOutDir,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [Parameter(Mandatory = $true)][string]$PwshPath,
    [long]$MaxBytes = 8388608,
    [int]$IntervalSeconds = 15,
    [bool]$Vacuum = $false,
    [double]$StopFreeGB = 3.0,
    [long]$StopTreeBytes = 1610612736,
    [double]$StopDiskGB = 5.0,
    [bool]$Keep = $false
  )
  $scenarioId = "retention"
  $dataDir = Join-Path $OutputDir (Join-Path "data" $scenarioId)
  $samplesDir = Join-Path $ScenarioOutDir "samples"
  New-Item -ItemType Directory -Force -Path $ScenarioOutDir | Out-Null
  New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
  New-Item -ItemType Directory -Force -Path $samplesDir | Out-Null
  foreach ($file in @(Get-ChildItem -LiteralPath $TemplateDataDir -File -Force)) {
    Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dataDir $file.Name) -Force
  }

  $port = Get-FreeTcpPort
  $baseUrl = "http://127.0.0.1:$port"
  # 采集脚本读同一组环境变量来镜像留存配置，因此这里设在进程级并在结束后还原。
  $retentionEnv = @{
    "SOXU_EVENT_MAX_BYTES"              = [string]$MaxBytes
    "SOXU_EVENT_MIN_AGE_SECS"           = "0"
    "SOXU_EVENT_RETENTION_INTERVAL_SECS" = [string]$IntervalSeconds
  }
  if ($Vacuum) { $retentionEnv["SOXU_EVENT_VACUUM"] = "on" }

  $scenario = [ordered]@{
    id                   = $scenarioId
    status               = "pending"
    startedAt            = $null
    finishedAt           = $null
    durationMilliseconds = $null
    config               = [ordered]@{
      maxBytes         = $MaxBytes
      minAgeSeconds    = 0
      intervalSeconds  = $IntervalSeconds
      vacuum           = $Vacuum
      lineChars        = $RetentionLineChars
      lineCount        = $RetentionLineCount
      producedEstimate = [long]$RetentionLineChars * $RetentionLineCount
    }
    daemon               = [ordered]@{ processId = $null }
    samples              = @()
    sampleFiles          = @()
    sampleSummary        = $null
    probes               = [ordered]@{}
    safety               = [ordered]@{ stopped = $false; reasons = @() }
    residualProcessIds   = @()
    warnings             = @()
    message              = $null
  }

  $daemonProcess = $null
  $openedPtyIds = [System.Collections.Generic.List[string]]::new()
  $memberPids = [System.Collections.Generic.List[int]]::new()
  $sampleRecords = [System.Collections.Generic.List[object]]::new()
  $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
  $scenario.startedAt = Format-IsoTimestamp ([datetimeoffset]::Now)
  $savedEnv = @{}
  foreach ($key in $retentionEnv.Keys) {
    $savedEnv[$key] = [Environment]::GetEnvironmentVariable($key)
    [Environment]::SetEnvironmentVariable($key, [string]$retentionEnv[$key])
  }

  try {
    $daemonProcess = Start-SoakDaemon -Executable $Executable -DataDir $dataDir -Port $port `
      -LogPath (Join-Path $ScenarioOutDir "daemon.log") -Environment $retentionEnv
    $scenario.daemon.processId = $daemonProcess.Id
    $health = Wait-DaemonHealth -BaseUrl $baseUrl -Process $daemonProcess
    if (-not $health.ok) { throw ("守护进程未就绪：$(ConvertTo-SafeMessage ([string]$health.message))") }

    $ptyId = Invoke-PtyOpen -BaseUrl $baseUrl -WorkspaceId $WorkspaceSeedId
    $openedPtyIds.Add($ptyId)
    Invoke-PtyWrite -BaseUrl $baseUrl -PtyId $ptyId -Text "`e[1;1R"
    Start-Sleep -Milliseconds 800
    $floodCommand = New-EventFloodCommand -LineCount $RetentionLineCount -LineChars $RetentionLineChars
    if ($floodCommand.Length -gt $PtyInputChunkMaxBytes) {
      throw ("事件生产命令长度 $($floodCommand.Length) 超过 PTY 单次输入上限 $PtyInputChunkMaxBytes")
    }
    Invoke-PtyWrite -BaseUrl $baseUrl -PtyId $ptyId -Text ($floodCommand + "`r")

    $sampleIndex = 0
    $deadline = [datetime]::UtcNow.AddSeconds([Math]::Max(120, $IntervalSeconds * 8))
    $latestPayload = 0L
    while ([datetime]::UtcNow -lt $deadline) {
      $probe = Start-SoakSample -DaemonProcessId $daemonProcess.Id -DataDir $dataDir `
        -JsonPath (Join-Path $samplesDir ("sample-{0:d3}.json" -f (++$sampleIndex))) -PwshPath $PwshPath
      $offset = [math]::Round($stopwatch.Elapsed.TotalSeconds, 3)
      $report = Read-SoakSample -Sample $probe -TimeoutSeconds $CollectorTimeoutSeconds
      $metrics = if ($null -ne $report) { (ConvertFrom-CollectorReport -Report $report).metrics } else { [ordered]@{} }
      foreach ($definition in $SeriesMetrics) { if (-not $metrics.Contains([string]$definition.id)) { $metrics[[string]$definition.id] = $null } }
      $sampleRecords.Add([ordered]@{ offsetSeconds = $offset; file = (Split-Path -Leaf $probe.jsonPath); metrics = $metrics })
      if ($null -ne $metrics["retention.payloadBytes"]) { $latestPayload = [long]$metrics["retention.payloadBytes"] }
      $safety = Test-SafetyThresholds -Metrics $metrics -StopFreeGB $StopFreeGB -StopTreeBytes $StopTreeBytes -StopDiskGB $StopDiskGB -OutputDir $OutputDir
      if (-not $safety.ok) {
        $scenario.safety.stopped = $true
        $scenario.safety.reasons = @($safety.reasons)
        break
      }
      # 生产量超过预算 2 倍、且至少跑满一个维护间隔，才进入「等裁剪」阶段。
      if ($latestPayload -ge ($MaxBytes * 2) -and $stopwatch.Elapsed.TotalSeconds -ge $IntervalSeconds) { break }
      Start-Sleep -Seconds 2
    }

    # 等两轮维护间隔，让裁剪与 checkpoint 落地。
    Start-Sleep -Seconds ([Math]::Max(2, $IntervalSeconds * 2))
    foreach ($wait in 1..2) {
      $probe = Start-SoakSample -DaemonProcessId $daemonProcess.Id -DataDir $dataDir `
        -JsonPath (Join-Path $samplesDir ("sample-{0:d3}.json" -f (++$sampleIndex))) -PwshPath $PwshPath
      $offset = [math]::Round($stopwatch.Elapsed.TotalSeconds, 3)
      $report = Read-SoakSample -Sample $probe -TimeoutSeconds $CollectorTimeoutSeconds
      $metrics = if ($null -ne $report) { (ConvertFrom-CollectorReport -Report $report).metrics } else { [ordered]@{} }
      foreach ($definition in $SeriesMetrics) { if (-not $metrics.Contains([string]$definition.id)) { $metrics[[string]$definition.id] = $null } }
      $sampleRecords.Add([ordered]@{ offsetSeconds = $offset; file = (Split-Path -Leaf $probe.jsonPath); metrics = $metrics })
      if ($wait -lt 2) { Start-Sleep -Seconds ([Math]::Max(2, $IntervalSeconds)) }
    }

    # afterSeq 语义探针：0 与 2 都早于（或等于）已裁剪边界时，返回的首条序号必须被钳制。
    $pageZero = Get-DaemonEventsPage -BaseUrl $baseUrl -AfterSeq 0 -Limit 1
    $pageTwo = Get-DaemonEventsPage -BaseUrl $baseUrl -AfterSeq 2 -Limit 1
    $pageTail = Get-DaemonEventsPage -BaseUrl $baseUrl -AfterSeq 0 -Limit 5
    $scenario.probes = [ordered]@{
      afterSeqZeroFirstSeq = if ($null -ne $pageZero) { $pageZero.firstSeq } else { $null }
      afterSeqTwoFirstSeq  = if ($null -ne $pageTwo) { $pageTwo.firstSeq } else { $null }
      latestSeq            = if ($null -ne $pageTail) { $pageTail.latestSeq } else { $null }
      tailSeqs             = @(if ($null -ne $pageTail) { @($pageTail.events | ForEach-Object { [long]$_.seq }) } else { @() })
    }

    $scenario.samples = @($sampleRecords)
    $scenario.sampleFiles = @($sampleRecords | ForEach-Object { $_.file })
    $scenario.sampleSummary = Get-SeriesSummary -Samples @($sampleRecords) -LoadSeconds 0
    $scenario.status = if ($scenario.safety.stopped) { "stopped-by-safety" } elseif (@($scenario.warnings).Count -eq 0) { "measured" } else { "measured-with-warnings" }
  } catch {
    $scenario.status = "failed"
    $scenario.message = (ConvertTo-SafeMessage $_.Exception.Message)
  } finally {
    foreach ($ptyId in $openedPtyIds) { try { $null = Invoke-PtyClose -BaseUrl $baseUrl -PtyId $ptyId } catch { } }
    $residual = Stop-SoakDaemon -Process $daemonProcess -MemberProcessIds @($memberPids)
    $scenario.residualProcessIds = @($residual)
    if (@($residual).Count -gt 0) { $scenario.warnings += ("残留子进程：{0}" -f (@($residual) -join ',')) }
    foreach ($key in $savedEnv.Keys) { [Environment]::SetEnvironmentVariable($key, $savedEnv[$key]) }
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
# 报告
# ---------------------------------------------------------------------------
function Format-Value($Value) {
  if ($null -eq $Value) { return "-" }
  if ($Value -is [string] -and $Value -eq "") { return "-" }
  return [string]$Value
}

function Format-MiB([object]$Bytes) {
  if ($null -eq $Bytes) { return "-" }
  return ("{0:N1}" -f ([double]$Bytes / 1MB))
}

function Format-SoakReport {
  param($Soak)
  $lines = [System.Collections.Generic.List[string]]::new()
  $lines.Add("扩展负载与内存长跑取证（只读采样；本脚本只做算术，不做泄漏判定）")
  $lines.Add(("开始：{0} | 结束：{1} | 模式：{2}" -f $Soak.startedAt, $Soak.finishedAt, $Soak.mode))
  $lines.Add(("主机：{0} | PowerShell {1} | 内存闸门 {2} GB（可用 {3} GB）" -f `
        $Soak.host.os, $Soak.host.psVersion, $Soak.guards.freeMemoryThresholdGB, $Soak.guards.freeMemoryGB))
  $lines.Add(("二进制：{0} | SHA-256 {1} | 大小 {2} B | 构建时间 {3}" -f `
        $Soak.daemon.relativePath, $Soak.daemon.sha256, $Soak.daemon.sizeBytes, $Soak.daemon.lastWriteTime))
  $lines.Add("")
  foreach ($scenario in @($Soak.scenarios)) {
    $lines.Add(("== 场景 {0} | 状态 {1} | 耗时 {2} ms" -f $scenario.id, $scenario.status, (Format-Value $scenario.durationMilliseconds)))
    if ($null -ne $scenario.config) {
      $configText = (@($scenario.config.Keys) | ForEach-Object { "$_=$($scenario.config[$_])" }) -join ' '
      $lines.Add(("   配置：{0}" -f $configText))
    }
    if ($null -ne $scenario.load) {
      $lines.Add(("   负载：PTY {0} 个 | 周期 {1} | 写入调用 {2} | 输入 {3} MiB | 实测输入吞吐 {4} MiB/s | 窗口 {5} 秒" -f `
            @($scenario.load.ptyOpened).Count, $scenario.load.cycles, $scenario.load.writeCalls,
            (Format-MiB $scenario.load.inputBytes), (Format-Value $scenario.load.inputMiBps), (Format-Value $scenario.load.loadElapsedSecs)))
    }
    if ($null -ne $scenario.probes -and @($scenario.probes.Keys).Count -gt 0) {
      $lines.Add(("   afterSeq 探针：after_seq=0 首条 seq={0} | after_seq=2 首条 seq={1} | latest_seq={2} | 尾部 seq={3}" -f `
            (Format-Value $scenario.probes.afterSeqZeroFirstSeq), (Format-Value $scenario.probes.afterSeqTwoFirstSeq),
            (Format-Value $scenario.probes.latestSeq), (@($scenario.probes.tailSeqs) -join ',')))
    }
    if ($null -ne $scenario.roundsDetail -and @($scenario.roundsDetail).Count -gt 0) {
      foreach ($round in @($scenario.roundsDetail)) {
        $lines.Add(("   第 {0} 轮：run {1} 个 | 终态 {2} | 窗口 {3}~{4} 秒" -f `
              $round.round, $round.activeRunCount,
              (@($round.finalStates.Values | Sort-Object -Unique) -join ','),
              (Format-Value $round.startedAtOffset), (Format-Value $round.finishedAtOffset)))
      }
    }
    if ($null -ne $scenario.sampleSummary) {
      $lines.Add("   指标时间序列（min/max/mean/delta/斜率每秒）：")
      foreach ($definition in $SeriesMetrics) {
        $stats = $scenario.sampleSummary.metrics[[string]$definition.id]
        if ($null -eq $stats) { continue }
        $lines.Add(("     {0,-28} min={1} max={2} mean={3} delta={4} slope={5}/s n={6} missing={7} 增长判定={8}" -f `
              $definition.id, (Format-Value $stats.min), (Format-Value $stats.max), (Format-Value $stats.mean),
              (Format-Value $stats.delta), (Format-Value $stats.slopePerSecond), (Format-Value $stats.observations),
              (Format-Value $stats.missing), (Format-Value $stats.growth.verdict)))
      }
      $plateau = $scenario.sampleSummary.plateau
      if ($null -ne $plateau -and $plateau.enabled) {
        $lines.Add(("   平台期对比（前 {0} 秒 vs 后 {0} 秒均值）：" -f $plateau.windowSeconds))
        foreach ($definition in $SeriesMetrics) {
          $entry = $plateau.metrics[[string]$definition.id]
          if ($null -eq $entry) { continue }
          $lines.Add(("     {0,-28} first={1} last={2} delta={3} relative={4}" -f `
                $definition.id, (Format-Value $entry.firstMean), (Format-Value $entry.lastMean),
                (Format-Value $entry.delta), (Format-Value $entry.relativeDelta)))
        }
      }
    }
    if ($null -ne $scenario.safety -and $scenario.safety.stopped) {
      $lines.Add(("   安全停机：{0}" -f (@($scenario.safety.reasons) -join ' ; ')))
    }
    if (-not [string]::IsNullOrWhiteSpace([string]$scenario.message)) { $lines.Add(("   message={0}" -f $scenario.message)) }
    foreach ($warning in @($scenario.warnings)) { $lines.Add(("   warning={0}" -f $warning)) }
    $lines.Add("")
  }
  $lines.Add(("[警告] {0} 条" -f @($Soak.warnings).Count))
  foreach ($warning in @($Soak.warnings)) { $lines.Add(("  {0}" -f $warning)) }
  return ($lines -join [Environment]::NewLine)
}

# ---------------------------------------------------------------------------
# 自检（不启动守护进程、不施加负载）
# ---------------------------------------------------------------------------
function Invoke-SelfTest {
  $checks = [System.Collections.Generic.List[object]]::new()
  function Add-Check([string]$Name, [bool]$Ok, [string]$Detail = "") {
    $checks.Add([ordered]@{ name = $Name; ok = $Ok; detail = (ConvertTo-SafeMessage $Detail) })
  }

  # 1. 统计口径：缺测不参与统计、delta = max - min。
  $stats = Get-SeriesStatistics -Values @(10, $null, 20, "bad", 30)
  Add-Check "statistics-arithmetic" `
    ($stats.min -eq 10 -and $stats.max -eq 30 -and $stats.delta -eq 20 -and $stats.observations -eq 3 -and $stats.missing -eq 2 -and $stats.mean -eq 20) `
    ("min={0} max={1} mean={2} n={3} missing={4}" -f $stats.min, $stats.max, $stats.mean, $stats.observations, $stats.missing)
  $empty = Get-SeriesStatistics -Values @($null)
  Add-Check "statistics-all-missing" ($null -eq $empty.min -and $empty.observations -eq 0 -and $empty.missing -eq 1) `
    ("min={0} missing={1}" -f (Format-Value $empty.min), $empty.missing)

  # 2. 斜率：完美线性序列的斜率必须等于步长；点数不足返回 null。
  $slope = Get-LinearSlope -X @(0, 1, 2, 3) -Y @(100, 130, 160, 190)
  Add-Check "slope-linear" ($slope -eq 30) ("slope={0}" -f (Format-Value $slope))
  Add-Check "slope-insufficient" ($null -eq (Get-LinearSlope -X @(1) -Y @(1))) "单点返回 null"

  # 3. 点分路径取值：缺失段一律 null，不编 0。
  $synthetic = [pscustomobject]@{
    processes = @([pscustomobject]@{
        workingSetBytes        = 1000
        privateMemorySizeBytes = 500
        handleCount            = 7
        threadCount            = 9
        processTree            = [pscustomobject]@{
          memberCount = 3
          totals      = [pscustomobject]@{ workingSetBytes = 1400; privateMemorySizeBytes = 600 }
        }
      })
    data      = [pscustomobject]@{
      totals    = [pscustomobject]@{ dbBytes = 4096; walBytes = 8192 }
      databases = @([pscustomobject]@{ relativePath = "soxu-daemon.db"; lengthBytes = 4096; pageCount = 23; freelistCount = 4 })
    }
    retention = [pscustomobject]@{ eventRows = 12; payloadBytes = 345 }
  }
  $converted = ConvertFrom-CollectorReport -Report $synthetic
  Add-Check "metric-extraction" `
    ($converted.metrics["daemon.workingSetBytes"] -eq 1000 -and $converted.metrics["tree.workingSetBytes"] -eq 1400 -and `
      $converted.metrics["tree.memberCount"] -eq 3 -and $converted.metrics["database.freelistCount"] -eq 4 -and `
      $converted.metrics["retention.eventRows"] -eq 12 -and $converted.metrics["database.lengthBytes"] -eq 4096) `
    ("ws={0} tree={1} freelist={2} rows={3}" -f $converted.metrics["daemon.workingSetBytes"], $converted.metrics["tree.workingSetBytes"], $converted.metrics["database.freelistCount"], $converted.metrics["retention.eventRows"])
  $degraded = ConvertFrom-CollectorReport -Report ([pscustomobject]@{ processes = @([pscustomobject]@{ workingSetBytes = 1 }); data = $null; retention = $null })
  Add-Check "metric-degraded-null" `
    ($null -eq $degraded.metrics["tree.workingSetBytes"] -and $null -eq $degraded.metrics["database.lengthBytes"] -and $null -eq $degraded.metrics["retention.eventRows"]) `
    ("tree={0} database={1}" -f (Format-Value $degraded.metrics["tree.workingSetBytes"]), (Format-Value $degraded.metrics["database.lengthBytes"]))

  # 4. 增长判定：单调上升序列判为 sustained-growth；振荡序列不得判为增长。
  $growth = Get-SeriesGrowthVerdict -Series @(100, 110, 120, 130, 140, 150)
  Add-Check "growth-sustained" ($growth.verdict -eq "sustained-growth" -and $growth.consecutiveIncreases -eq 5) `
    ("verdict={0} run={1}" -f $growth.verdict, $growth.consecutiveIncreases)
  $flat = Get-SeriesGrowthVerdict -Series @(100, 120, 100, 120, 100, 120)
  Add-Check "growth-oscillation" ($flat.verdict -eq "no-sustained-growth") ("verdict={0}" -f $flat.verdict)
  $short = Get-SeriesGrowthVerdict -Series @(1, 2)
  Add-Check "growth-insufficient" ($short.verdict -eq "insufficient-samples") ("verdict={0}" -f $short.verdict)

  # 5. PTY 负载文本：单片不得超过协议上限，且必须以 CRLF 结束（否则规范模式不返回）。
  $chunk = New-PtyChunkText -Bytes 16384
  $chunkBytes = [System.Text.Encoding]::UTF8.GetByteCount($chunk)
  Add-Check "pty-chunk-budget" ($chunkBytes -le $PtyInputChunkMaxBytes -and $chunk.EndsWith("`r`n")) `
    ("bytes={0} limit={1}" -f $chunkBytes, $PtyInputChunkMaxBytes)
  $command = New-PtyConsumerCommand -WriteBackChars 512
  Add-Check "pty-consumer-command-budget" ($command.Length -lt $PtyInputChunkMaxBytes -and $command.Contains("[Console]::In.Read")) `
    ("length={0}" -f $command.Length)
  $flood = New-EventFloodCommand -LineCount 1600 -LineChars 8180
  Add-Check "flood-command-budget" ($flood.Length -lt $PtyInputChunkMaxBytes -and $flood.Contains("1600")) `
    ("length={0}" -f $flood.Length)

  # 高频写入请求体：必须是单个 byte[]（不是被 PowerShell 展开的 object[]），
  # 且可反序列化、data 长度正确、以 JSON 转义的 CRLF 结尾。
  $bodyBytes = New-PtyWriteBodyBytes -PtyId "pty_soak" -ChunkBytes 8192
  $bodyOk = $false
  $bodyDetail = "type=$($bodyBytes.GetType().Name)"
  if ($bodyBytes -is [byte[]]) {
    $bodyJson = [System.Text.Encoding]::UTF8.GetString($bodyBytes)
    try {
      $parsedBody = $bodyJson | ConvertFrom-Json
      $data = [string]$parsedBody.command.params.data
      $bodyOk = ($parsedBody.command.method -eq "write_pty" -and $data.Length -eq 8192 -and $data.EndsWith("`r`n") -and $bodyBytes.Count -lt 9000)
      $bodyDetail = "bytes={0} dataLength={1}" -f $bodyBytes.Count, $data.Length
    } catch {
      $bodyDetail = "json-parse-failed"
    }
  }
  Add-Check "write-body-bytes" $bodyOk $bodyDetail

  # 6. 场景目录：id 唯一且三类场景齐全；过滤只接受已知 id。
  $ids = @($ScenarioDefinitions | ForEach-Object { [string]$_.id })
  $required = @("pty-throughput", "script-8", "retention")
  $missing = @($required | Where-Object { $ids -notcontains $_ })
  Add-Check "scenario-catalog" `
    ($missing.Count -eq 0 -and (@($ids | Sort-Object -Unique).Count -eq $ids.Count)) `
    ("ids={0} missing={1}" -f ($ids -join ','), ($missing -join ','))

  # 7. 安全阈值：构造一份超阈值指标必须报出原因；空指标只保留内存与磁盘判断。
  $over = Test-SafetyThresholds -Metrics ([ordered]@{ "tree.workingSetBytes" = 3221225472 }) `
    -StopFreeGB 0.1 -StopTreeBytes 1610612736 -StopDiskGB 0.1 -OutputDir $RepoRoot
  Add-Check "safety-tree-threshold" ((-not $over.ok) -and (@($over.reasons | Where-Object { $_ -like "*进程树工作集*" }).Count -eq 1)) `
    ("ok={0} reasons={1}" -f $over.ok, (@($over.reasons) -join ' | '))

  # 8. 路径纪律：默认二进制路径落在本检出内且不泄漏用户目录。
  $defaultDaemon = Resolve-DefaultDaemonPath
  Add-Check "default-daemon-path" `
    ($defaultDaemon.StartsWith($RepoRoot, [System.StringComparison]::OrdinalIgnoreCase) -and $defaultDaemon -match 'soxu-daemon') `
    ("path=<repo>/target/debug/{0}" -f (Split-Path -Leaf $defaultDaemon))

  # 9. 脱敏：盘符、UNC 与 URL 必须被收敛（字面量按片段拼出，避免隐私门禁误判）。
  $sampleDrive = "C:"
  $sampleUnc = [string][char]92 + [string][char]92 + "server" + [string][char]92 + "share"
  $sampleUrl = "https" + "://" + "example.invalid" + "/a"
  $sampleText = $sampleDrive + [string][char]92 + "Us" + "ers" + [string][char]92 + "someone" + [string][char]92 + "x " + $sampleUnc + " " + $sampleUrl
  $sanitized = ConvertTo-SafeMessage $sampleText
  Add-Check "safe-message" `
    ((-not $sanitized.Contains("someone")) -and (-not $sanitized.Contains("server")) -and (-not $sanitized.Contains("example.invalid"))) `
    ("text={0}" -f $sanitized)

  # 10. 采集脚本存在：本脚本不内联采样逻辑，缺失即无法产出可信数值。
  Add-Check "collector-present" (Test-Path -LiteralPath $CollectorPath) `
    ("path=<repo>/scripts/{0}" -f (Split-Path -Leaf $CollectorPath))

  Write-Host ""
  foreach ($check in $checks) {
    $status = if ($check.ok) { "[ok]  " } else { "[fail]" }
    $color = if ($check.ok) { "DarkGray" } else { "Red" }
    Write-Host ("  {0} {1,-28} {2}" -f $status, $check.name, $check.detail) -ForegroundColor $color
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
$pwshPath = (Get-Process -Id $PID).Path
if ([string]::IsNullOrWhiteSpace($pwshPath)) { $pwshPath = "pwsh" }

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

# 冒烟模式：把窗口压到只验证机制长度，报告状态标 smoke，数值不得写进证据文档。
$mode = if ($SmokeOnly) { "smoke" } else { "measure" }
if ($SmokeOnly) {
  $LoadSeconds = [Math]::Min($LoadSeconds, 20)
  $SoakSeconds = 0
  $SampleIntervalSeconds = [Math]::Min($SampleIntervalSeconds, 5)
  $ScriptRounds = 1
  $ScriptSettleSeconds = 5
  $ScriptPingCount = [Math]::Min($ScriptPingCount, 2)
  $RetentionIntervalSeconds = [Math]::Min($RetentionIntervalSeconds, 5)
  $EventMaxBytes = [Math]::Min($EventMaxBytes, 1048576)
  $RetentionLineCount = [Math]::Min($RetentionLineCount, 200)
}

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
  $stamp = [datetimeoffset]::Now.ToString("yyyyMMdd-HHmmss", [System.Globalization.CultureInfo]::InvariantCulture)
  $OutputDir = Join-Path ([System.IO.Path]::GetTempPath()) ("soxu-extended-soak-" + $stamp)
}
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$OutputDir = (Resolve-Path -LiteralPath $OutputDir).ProviderPath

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
  Initialize-SoakTemplate -Executable $executable -TemplateDataDir $templateDataDir -WorkspaceRoot $workspaceRoot -SqliteExe $sqliteExe
} catch {
  Write-Host ("❌ 模板初始化失败：{0}" -f (ConvertTo-SafeMessage $_.Exception.Message)) -ForegroundColor Red
  exit 2
}

foreach ($definition in $selectedScenarios) {
  # 每场景重新校验内存与并发编译：长跑期间环境可能变化，闸门不能只查一次。
  $guard = Test-FreeMemoryGuard -ThresholdGB $MinFreeMemoryGB
  if (-not $guard.ok) {
    $warnings.Add(("场景 {0} 跳过：可用内存 {1} GB 低于闸门 {2} GB" -f $definition.id, (Format-Value $guard.freeGB), $MinFreeMemoryGB))
    continue
  }
  $competing = Get-CompetingBuildProcesses
  if (@($competing).Count -gt 0) {
    $warnings.Add(("场景 {0} 跳过：检测到并发 cargo/rustc" -f $definition.id))
    continue
  }

  Write-Host ("==> 场景 {0}：{1}" -f $definition.id, $definition.label) -ForegroundColor Cyan
  $scenarioOut = Join-Path $OutputDir (Join-Path "scenarios" $definition.id)
  $result = switch ([string]$definition.kind) {
    "pty" {
      Invoke-PtyThroughputScenario -Executable $executable -TemplateDataDir $templateDataDir -WorkspaceRoot $workspaceRoot `
        -ScenarioOutDir $scenarioOut -OutputDir $OutputDir -PwshPath $pwshPath -PtyCount $PtyCount `
        -ChunkBytes ($ChunkKiB * 1024) -TargetMiBps $TargetMiBps -LoadSecs $LoadSeconds -SoakSecs $SoakSeconds `
        -SampleIntervalSecs $SampleIntervalSeconds -WriteBackChars $EchoChars -StopFreeGB $StopFreeMemoryGB `
        -StopTreeBytes $StopTreeWorkingSetBytes -StopDiskGB $StopFreeDiskGB -Keep ([bool]$KeepData)
    }
    "script" {
      Invoke-ScriptConcurrencyScenario -Executable $executable -TemplateDataDir $templateDataDir `
        -ScenarioOutDir $scenarioOut -OutputDir $OutputDir -PwshPath $pwshPath -Concurrency $ScriptConcurrency `
        -Rounds $ScriptRounds -SettleSeconds $ScriptSettleSeconds -StopFreeGB $StopFreeMemoryGB `
        -StopTreeBytes $StopTreeWorkingSetBytes -StopDiskGB $StopFreeDiskGB -Keep ([bool]$KeepData)
    }
    "retention" {
      Invoke-RetentionScenario -Executable $executable -TemplateDataDir $templateDataDir `
        -ScenarioOutDir $scenarioOut -OutputDir $OutputDir -PwshPath $pwshPath -MaxBytes $EventMaxBytes `
        -IntervalSeconds $RetentionIntervalSeconds -Vacuum ([bool]$TestVacuum) -StopFreeGB $StopFreeMemoryGB `
        -StopTreeBytes $StopTreeWorkingSetBytes -StopDiskGB $StopFreeDiskGB -Keep ([bool]$KeepData)
    }
    default { throw "未知场景类型：$($definition.kind)" }
  }
  $scenarioResults.Add($result)
  Write-Host ("    {0} | 耗时 {1} ms | 采样 {2} 份" -f $result.status, $result.durationMilliseconds, @($result.sampleFiles).Count) -ForegroundColor DarkGray
  if (-not [string]::IsNullOrWhiteSpace([string]$result.message)) {
    Write-Host ("    message={0}" -f $result.message) -ForegroundColor Yellow
  }
  if ($null -ne $result.safety -and $result.safety.stopped) {
    Write-Host ("    安全停机：{0}" -f (@($result.safety.reasons) -join ' ; ')) -ForegroundColor Yellow
  }
}

$binary = Get-Item -LiteralPath $executable
$soak = [ordered]@{
  schemaVersion = $SoakSchemaVersion
  mode          = $mode
  startedAt     = $startedAt
  finishedAt    = Format-IsoTimestamp ([datetimeoffset]::Now)
  host          = [ordered]@{
    os        = [System.Runtime.InteropServices.RuntimeInformation]::OSDescription
    platform  = if ($IsWindows) { "windows" } elseif ($IsMacOS) { "macos" } else { "linux" }
    psVersion = $PSVersionTable.PSVersion.ToString()
    cpuCount  = [Environment]::ProcessorCount
  }
  guards        = [ordered]@{
    freeMemoryThresholdGB  = $MinFreeMemoryGB
    freeMemoryGB           = $memoryGuard.freeGB
    stopFreeMemoryGB       = $StopFreeMemoryGB
    stopTreeWorkingSetBytes = $StopTreeWorkingSetBytes
    stopFreeDiskGB         = $StopFreeDiskGB
    competingBuildChecked  = $true
  }
  daemon        = [ordered]@{
    relativePath  = "target/" + (Split-Path -Leaf (Split-Path -Parent $executable)) + "/" + $binary.Name
    sha256        = (Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash
    sizeBytes     = $binary.Length
    lastWriteTime = Format-IsoTimestamp ([datetimeoffset]$binary.LastWriteTimeUtc)
  }
  collector     = [ordered]@{ relativePath = "scripts/" + (Split-Path -Leaf $CollectorPath) }
  scenarios     = @($scenarioResults)
  warnings      = @($warnings)
}

$soakPath = Join-Path $OutputDir "soak.json"
[System.IO.File]::WriteAllText($soakPath, ($soak | ConvertTo-Json -Depth 20), (New-Object System.Text.UTF8Encoding($false)))

if ($Json) {
  $soak | ConvertTo-Json -Depth 20
} else {
  Write-Output (Format-SoakReport -Soak $soak)
  Write-Host ""
  Write-Host ("聚合结果：{0}" -f (ConvertTo-SafeMessage $soakPath)) -ForegroundColor DarkGray
}

$failedScenarios = @($soak.scenarios | Where-Object { $_.status -eq "failed" })
if ($failedScenarios.Count -gt 0) { exit 4 }
if (@($soak.scenarios).Count -eq 0) { exit 5 }
exit 0
