# 运行时资源采集（只读、可重复、口径固定）。
#
# 设计约束：
# 1. 只读纪律：SQLite 一律以 `-readonly` 打开并先执行 `PRAGMA query_only=1`；
#    绝不执行写入语句、`wal_checkpoint`、`VACUUM`、`ANALYZE`。连接被锁时带 `.timeout 2000`，
#    超时后只标记 `status = "busy"`，继续采集文件长度与其余库。
# 2. 脚本只报告测量值，不做判定、不做平滑、不把差值换算成收益；结论留给使用方。
# 3. 字节口径：所有字节字段以 `Bytes` 结尾。`pageBytes = pageSize * pageCount`（该库已分配的
#    页空间），`freelistBytes = freelistCount * pageSize`（其中空闲可回收部分，是 `pageBytes`
#    的子集，不是额外占用）。`-wal`/`-shm` 长度与主库长度分开报告，不合并进 `lengthBytes`。
# 4. 退化不抛异常：PID 不存在 / 目录不存在 / sqlite3 缺失 / 库被锁 都以结构化状态与
#    `warnings` 表达。退出码契约：0 = 至少采到一个有效目标；3 = 请求的目标全部退化；
#    自检失败 = 1；参数非法由 PowerShell 参数校验拦截。脚本末尾显式 `exit`，
#    避免 sqlite3 的残留 `$LASTEXITCODE` 污染调用方。
# 5. 隐私：不读取凭据，不硬编码任何本机用户目录；提示信息中的绝对路径统一收敛为 `<path>`。
#    脚本会回显 `-DataDir` 指定的被观测目录（这是测量对象），贴出报告前请自行判断是否脱敏。
# 6. 留存口径（v2 新增 `retention` 块）：把「环境变量推断出的配置」与「库里的存留事实」放在一起，
#    字段名对齐 `crates/soxu-daemon/src/store.rs` 的 `RetentionState`；payload 字节口径与 Rust 侧
#    共用同一条 SQL 表达式 `LENGTH(CAST(payload_json AS BLOB))`——`LENGTH(text)` 返回字符数，
#    多字节 UTF-8 会少算。配置缺省值同样由 store.rs 单方面定义，本脚本只做镜像、不做裁剪判定，
#    也不复刻裁剪算法：只报告事实，结论留给使用方。
# 7. 夹具纪律（`-Fixture`）：源库只做文件复制，一切写入发生在 `$env:TEMP` 下的副本，结束后删除副本；
#    失败时保留副本目录并把路径写进 `fixture.tempDir` 便于排查（该字段是绝对路径，贴报告前请脱敏）。
# 8. 进程树（v3，`-IncludeDescendants`，默认关闭）：先一次性取 CIM/`ps` 全表
#    （`pid -> (ppid, name, startTime)`），再从根 PID 做 BFS 收后代，**禁止逐 PID 查询**。
#    成员身份一律绑定 `startTime`：取不到就 `identityVerified = false`，绝不把复用后的 PID
#    当成同一进程；父链断裂、成员不可读或规模截断一律 `status = partial`，不伪造成员。
#    CIM/`ps` 不可用时 `status = degraded` + `warnings`，不抛异常。
# 9. 采样摘要（v3，仅 `-SampleCount > 1` 才有 `summary`）：只给 min/max/mean/delta 的算术结果，
#    缺测值不参与统计、也不用 0 顶替；不做阈值判断，不输出「正常/异常」结论。

param(
  [int[]]$ProcessId = @(),
  [string]$DataDir = "",
  [switch]$Json,
  [ValidateRange(1, 600)]
  [int]$SampleCount = 1,
  [ValidateRange(0, 600000)]
  [int]$IntervalMilliseconds = 0,
  [ValidateRange(0, 8)]
  [int]$MaxDepth = 3,
# v3：进程树观测。默认关闭，关闭时每个进程样本的字段与 v2 一致（不含 `processTree`）；schemaVersion 升为 3。
  [switch]$IncludeDescendants,
  # 树成员上限：命中后按 BFS 顺序停止下降并置 `truncated = true`（`status = partial`）。
  [ValidateRange(1, 4096)]
  [int]$MaxTreeMembers = 512,
  [switch]$SelfTest,
  # 夹具开关：只在 $env:TEMP 下的副本上写入，源库保持只读、不被改动。
  [switch]$Fixture,
  # 夹具插入行数：默认 10 000 条 × 16 KiB ≈ 160 MB payload，与基线表里的同量级场景对齐。
  [ValidateRange(1, 200000)]
  [int]$FixtureRows = 10000
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

# 报告契约版本：字段只做加法演进，既有字段语义不变。
# v2 追加 `retention`（环境变量配置 + `RetentionState` 同口径事实）与 `fixture`（夹具实测）两个块。
# v3 追加 `processTree`（`-IncludeDescendants`，挂在每个进程样本上）与 `summary`（`-SampleCount > 1`
#    时的顶层算术摘要）；不打开开关、只采一次时，除 schemaVersion 外输出键集合与 v2 一致。
$MetricsSchemaVersion = 3
# 只认这些数据面文件；`-wal`/`-shm` 必须与同名主库成对出现才属于同一库。
$DataFilePattern = '(?i)\.(db|sqlite|sqlite3)(-wal|-shm)?$'
# SQLite `auto_vacuum` 整数值到名称的稳定映射，报告里两者都给出，避免读者二次查表。
$AutoVacuumModes = @{ 0 = "none"; 1 = "full"; 2 = "incremental" }
# 单次 sqlite3 调用的硬上限：`.timeout` 只覆盖锁等待，这里防止异常挂起。
$SqliteHardTimeoutMilliseconds = 30000

# payload 真实字节口径：与 store.rs 的 `PAYLOAD_BYTES_SQL` 逐字一致，诊断与 Rust 裁剪同一口径。
$PayloadBytesSql = "LENGTH(CAST(payload_json AS BLOB))"

# 留存环境变量名与缺省值：镜像 store.rs 的 `EVENT_*_ENV` / `DEFAULT_EVENT_*` 常量。
# 这里只复制「同样的缺省值」用于报告，任何口径变更都必须以 Rust 侧为准。
$EventRetentionEnv = "SOXU_EVENT_RETENTION"
$EventMaxRowsEnv = "SOXU_EVENT_MAX_ROWS"
$EventMinAgeEnv = "SOXU_EVENT_MIN_AGE_SECS"
$EventMaxBytesEnv = "SOXU_EVENT_MAX_BYTES"
$EventVacuumEnv = "SOXU_EVENT_VACUUM"
$DefaultEventMaxRows = 50000
$DefaultEventMinAgeSecs = 604800
$DefaultEventMaxBytes = 1073741824
$EventHeadSeqKey = "event_head_seq"
$EventPrunedThroughKey = "event_pruned_through"
# 留存事实的来源库：优先根级同名库，避免把 `phone/...` 之类的副本当成主库。
$PrimaryDatabaseName = "soxu-daemon.db"

# 夹具固定负载：16 KiB 的**合法 JSON 文本**（前缀 31 + 十六进制填充 16 350 + 后缀 3 = 16 384）。
# 用 `substr(hex(zeroblob(9000)), 1, N)` 生成填充，SQL 文本本身不随行数增长。
$FixturePayloadBytes = 16384
$FixturePayloadPrefix = '{"kind":"fixture","v":0,"pad":"'
$FixturePayloadSuffix = '"} '
$FixturePaddingChars = 16350
# 夹具行时间戳固定为 2000-01-01：便于在临时副本里一眼认出夹具行，格式与写入侧 RFC3339 定长前缀一致。
$FixtureTimestamp = "2000-01-01T00:00:00.000000000+00:00"
# 只在临时副本缺表时用于建表：DDL 与 store.rs 的 `event_log` 定义一致（源库永不被写入）。
$EventLogDdl = "CREATE TABLE IF NOT EXISTS event_log (seq INTEGER PRIMARY KEY AUTOINCREMENT, protocol_version INTEGER NOT NULL, timestamp TEXT NOT NULL, payload_json TEXT NOT NULL);"

function Format-IsoTimestamp([datetimeoffset]$Value) {
  return $Value.ToString("yyyy-MM-ddTHH:mm:ss.fffzzz", [System.Globalization.CultureInfo]::InvariantCulture)
}

# 提示信息脱敏：绝对路径、UNC 一律收敛为占位符，避免报告与日志带出本机目录。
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

function New-Warnings {
  # 逗号包裹：PowerShell 会展开空集合为 $null，单元素逗号保证调用方拿到可写列表。
  return , ([System.Collections.Generic.List[object]]::new())
}

# 同一 (code, target) 只登记一次：多次采样时不会把同一条退化刷成 N 条噪音。
function Add-Warning($Warnings, [string]$Code, [string]$Message, [string]$Target = "") {
  if ($null -eq $Warnings) { return }
  foreach ($existing in $Warnings) {
    if ($existing.code -eq $Code -and $existing.target -eq $Target) { return }
  }
  $Warnings.Add([ordered]@{
      code    = $Code
      target  = $Target
      message = (ConvertTo-SafeMessage $Message)
    })
}

function Format-Value($Value) {
  if ($null -eq $Value) { return "-" }
  if ($Value -is [string] -and $Value -eq "") { return "-" }
  return [string]$Value
}

function Resolve-SqliteCommand {
  $command = Get-Command -Name "sqlite3" -CommandType Application -ErrorAction SilentlyContinue |
    Select-Object -First 1
  if ($null -eq $command) { return $null }
  return [string]$command.Source
}

# 结构化进程调用：stdout/stderr 分开读取，保留退出码，避免 PowerShell 把 stderr
# 混进值解析，也避免 sqlite3 的错误文本被当成数据。
function Invoke-CapturedTool {
  param(
    [Parameter(Mandatory = $true)][string]$FilePath,
    [string[]]$Arguments = @(),
    # 默认沿用全局硬上限；夹具插入 1 万条 16 KiB 负载需要更宽的预算。
    [int]$TimeoutMilliseconds = $SqliteHardTimeoutMilliseconds
  )
  $psi = [System.Diagnostics.ProcessStartInfo]::new()
  $psi.FileName = $FilePath
  $psi.UseShellExecute = $false
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $psi.CreateNoWindow = $true
  foreach ($argument in $Arguments) { $psi.ArgumentList.Add($argument) }

  $process = $null
  try {
    $process = [System.Diagnostics.Process]::Start($psi)
  } catch {
    return [pscustomobject]@{ started = $false; exitCode = -1; stdout = ""; stderr = (ConvertTo-SafeMessage $_.Exception.Message) }
  }
  try {
    $stdoutTask = $process.StandardOutput.ReadToEndAsync()
    $stderrTask = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit($TimeoutMilliseconds)) {
      try { $process.Kill($true) } catch { }
      return [pscustomobject]@{ started = $true; exitCode = -2; stdout = ""; stderr = "工具调用超时" }
    }
    $stdout = $stdoutTask.GetAwaiter().GetResult()
    $stderr = $stderrTask.GetAwaiter().GetResult()
    return [pscustomobject]@{ started = $true; exitCode = $process.ExitCode; stdout = $stdout; stderr = $stderr }
  } finally {
    $process.Dispose()
  }
}

# 启动一个“不占前台”的子进程并拿到 `Process` 句柄（自检夹具用：需要父/子关系，且不能抢焦点）。
# 用 `ProcessStartInfo.ArgumentList` 而不是 `Start-Process -ArgumentList`，避免带空格的路径被拼成坏参数。
function Start-DetachedProcess {
  param(
    [Parameter(Mandatory = $true)][string]$FilePath,
    [string[]]$Arguments = @()
  )
  $psi = [System.Diagnostics.ProcessStartInfo]::new()
  $psi.FileName = $FilePath
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  foreach ($argument in $Arguments) { $psi.ArgumentList.Add($argument) }
  return [System.Diagnostics.Process]::Start($psi)
}

function Get-SqliteVersion([string]$SqliteExe) {
  if ([string]::IsNullOrWhiteSpace($SqliteExe)) { return $null }
  $result = Invoke-CapturedTool -FilePath $SqliteExe -Arguments @("--version")
  if ($result.exitCode -ne 0 -or [string]::IsNullOrWhiteSpace($result.stdout)) { return $null }
  $first = @(($result.stdout -split "\s+") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -First 1
  if ([string]::IsNullOrWhiteSpace($first)) { return $null }
  return $first
}

# 只读 URI：用 `mode=ro` 让 SQLite 自己拒绝写入（连打开都不允许写），与 CLI 的 `-readonly`
# 叠加为双保险；`PRAGMA query_only=1` 是第三层。三者任一命中就只会得到 prepare 阶段失败。
# 路径里的 `%`/`?`/`#` 会被 SQLite 当成 URI 语法，必须先百分号转义。
function ConvertTo-SqliteReadOnlyUri([string]$DatabasePath) {
  $escaped = $DatabasePath.Replace("%", "%25").Replace("#", "%23").Replace("?", "%3F")
  $normalized = $escaped.Replace("\", "/")
  return ("file:" + $normalized + "?mode=ro")
}

# 只读会话：`mode=ro` + `-readonly` + `PRAGMA query_only=1` 三重保险；
# `.timeout 2000` 只等待锁，不写库。
function Invoke-SqliteReadOnlyQuery {
  param(
    [Parameter(Mandatory = $true)][string]$SqliteExe,
    [Parameter(Mandatory = $true)][string]$DatabasePath,
    [Parameter(Mandatory = $true)][string]$Sql,
    $Warnings = $null
  )
  $arguments = @(
    "-readonly",
    "-cmd", ".timeout 2000",
    "-cmd", ".bail on",
    (ConvertTo-SqliteReadOnlyUri $DatabasePath),
    $Sql
  )
  $result = Invoke-CapturedTool -FilePath $SqliteExe -Arguments $arguments
  if ($result.exitCode -eq 0) { return $result }

  # 少数包含 URI 保留字符或不常见命名的库可能拒绝 `file:` 形式：退回裸路径（仍然 `-readonly`）。
  if ("$($result.stderr) $($result.stdout)" -notmatch '(?i)unable to open') { return $result }
  $fallback = Invoke-CapturedTool -FilePath $SqliteExe -Arguments @(
    "-readonly", "-cmd", ".timeout 2000", "-cmd", ".bail on", $DatabasePath, $Sql
  )
  if ($fallback.exitCode -ne 0) { return $result }
  Add-Warning $Warnings "sqlite_uri_fallback" "以 file: URI 只读打开失败，已退回裸路径（仍为只读）。" ""
  return $fallback
}

# 把 `key=value` 行解析成哈希表；非匹配行（含提示噪音）直接忽略。
function ConvertFrom-KeyValueLines([string]$Text) {
  $map = @{}
  foreach ($line in ($Text -split "`n")) {
    $trimmed = $line.Trim().TrimEnd("`r")
    if ([string]::IsNullOrWhiteSpace($trimmed)) { continue }
    $match = [regex]::Match($trimmed, '^(?<key>[a-z_]+)=(?<value>.*)$')
    if (-not $match.Success) { continue }
    $map[$match.Groups["key"].Value] = $match.Groups["value"].Value
  }
  return $map
}

function ConvertTo-LongOrNull([string]$Value) {
  if ([string]::IsNullOrWhiteSpace($Value)) { return $null }
  $parsed = 0L
  if ([long]::TryParse($Value.Trim(), [ref]$parsed)) { return [long]$parsed }
  return $null
}

# 逐个指标单独取用：某项在当前平台不支持时只退化该项，不连坐整条进程记录。
function Get-ProcessValue {
  param(
    [scriptblock]$Getter,
    $Warnings,
    [string]$Target
  )
  try {
    return & $Getter
  } catch {
    Add-Warning $Warnings "process_metric_unavailable" "该进程指标在当前平台或当前状态下不可读。" $Target
    return $null
  }
}

function Get-ProcessMetrics {
  param(
    [int]$Id,
    $Warnings
  )
  $entry = [ordered]@{
    processId              = $Id
    status                 = "exited"
    processName            = $null
    workingSetBytes        = $null
    peakWorkingSetBytes    = $null
    privateMemorySizeBytes = $null
    handleCount            = $null
    threadCount            = $null
    startTime              = $null
    message                = $null
  }

  $process = $null
  try {
    $process = [System.Diagnostics.Process]::GetProcessById($Id)
  } catch {
    $process = $null
  }

  if ($null -eq $process) {
    $entry.message = "进程不存在或已退出，未获取任何数值。"
    Add-Warning $Warnings "process_not_found" "PID 不存在或已退出：按 exited 记录。" "pid:$Id"
    return $entry
  }

  try {
    $exited = $true
    try { $exited = [bool]$process.HasExited } catch { $exited = $false }
    if ($exited) {
      $entry.message = "进程已退出，未取到数值。"
      Add-Warning $Warnings "process_exited" "PID 存在但已退出：按 exited 记录。" "pid:$Id"
      return $entry
    }

    $entry.status = "running"
    $entry.processName = Get-ProcessValue { $process.ProcessName } $Warnings "pid:$Id/processName"
    $entry.workingSetBytes = Get-ProcessValue { [long]$process.WorkingSet64 } $Warnings "pid:$Id/workingSetBytes"
    $entry.peakWorkingSetBytes = Get-ProcessValue { [long]$process.PeakWorkingSet64 } $Warnings "pid:$Id/peakWorkingSetBytes"
    $entry.privateMemorySizeBytes = Get-ProcessValue { [long]$process.PrivateMemorySize64 } $Warnings "pid:$Id/privateMemorySizeBytes"
    $entry.handleCount = Get-ProcessValue { [int]$process.HandleCount } $Warnings "pid:$Id/handleCount"
    $entry.threadCount = Get-ProcessValue { [int]$process.Threads.Count } $Warnings "pid:$Id/threadCount"
    $entry.startTime = Get-ProcessValue { Format-IsoTimestamp ([datetimeoffset]::new($process.StartTime)) } $Warnings "pid:$Id/startTime"
    return $entry
  } catch {
    $entry.status = "error"
    $entry.message = (ConvertTo-SafeMessage $_.Exception.Message)
    Add-Warning $Warnings "process_read_failed" "读取进程指标失败：$($_.Exception.Message)" "pid:$Id"
    return $entry
  } finally {
    try { $process.Dispose() } catch { }
  }
}

# ---------------------------------------------------------------------------
# v3 进程树观测（`-IncludeDescendants`）
# ---------------------------------------------------------------------------
# 一次 CIM/`ps` 全表 → `pid -> (ppid, name, startTime)` 快照 → 从根 PID 按 BFS 收后代。
# 全表快照只取一次：逐 PID 查询会变成 N 次系统扫描，在数百成员时直接失去可用性。
$ProcessTreeProviderTimeoutSeconds = 10
# startTime 比对容差：CIM/`ps` 与 `Process.StartTime` 的取整差异在 1 s 内。
$ProcessTreeStartTimeToleranceSeconds = 2
# 直接进程字段与 `processTree.totals` 同名，摘要对两边共用同一份指标清单。
$SummaryMetrics = @("workingSetBytes", "privateMemorySizeBytes", "handleCount", "threadCount")

# 单个进程的四个聚合数值：**仅供树成员使用**。
# 与 `Get-ProcessMetrics` 分开，是为了不把成员级退化刷成 N 条 warnings（树内统一记一次）。
# 返回 `$null` 表示进程已退出或不可打开；返回对象内字段为 `$null` 表示该指标单独不可读。
function Get-ProcessNumericFacts {
  param([int]$Id)
  $facts = [ordered]@{
    workingSetBytes        = $null
    privateMemorySizeBytes = $null
    handleCount            = $null
    threadCount            = $null
  }
  $process = $null
  try { $process = [System.Diagnostics.Process]::GetProcessById($Id) } catch { return $null }
  try {
    $exited = $true
    try { $exited = [bool]$process.HasExited } catch { $exited = $false }
    if ($exited) { return $null }
    try { $facts.workingSetBytes = [long]$process.WorkingSet64 } catch { }
    try { $facts.privateMemorySizeBytes = [long]$process.PrivateMemorySize64 } catch { }
    try { $facts.handleCount = [int]$process.HandleCount } catch { }
    try { $facts.threadCount = [int]$process.Threads.Count } catch { }
    return $facts
  } catch {
    return $null
  } finally {
    try { $process.Dispose() } catch { }
  }
}

# Unix `ps` 输出解析：`pid ppid [lstart] comm`。`lstart` 是 5 个 token（星期 月 日 时:分:秒 年），
# 最后剩下的整段是 `comm`（可能带空格）。解析不出启动时间时保留 null，由调用方标 `identityVerified=false`。
function ConvertFrom-PsProcessTable {
  param([string]$Text)
  $entries = @{}
  $withStartTime = 0
  foreach ($line in ($Text -split "`n")) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    $row = [regex]::Match($line, '^\s*(?<pid>\d+)\s+(?<ppid>\d+)\s+(?<rest>.+?)\s*$')
    if (-not $row.Success) { continue }
    $processId = [int]$row.Groups["pid"].Value
    if ($processId -le 0) { continue }
    $rest = $row.Groups["rest"].Value
    $entry = [ordered]@{
      parentPid    = [int]$row.Groups["ppid"].Value
      name         = $rest
      startTime    = $null
      startInstant = $null
    }
    $start = [regex]::Match($rest, '^(?<w1>\S+)\s+(?<w2>\S+)\s+(?<day>\d{1,2})\s+(?<clock>\d{1,2}:\d{2}:\d{2})\s+(?<year>\d{4})\s+(?<comm>.+)$')
    if ($start.Success) {
      $startText = "{0} {1} {2} {3} {4}" -f $start.Groups["w1"].Value, $start.Groups["w2"].Value,
        $start.Groups["day"].Value, $start.Groups["clock"].Value, $start.Groups["year"].Value
      # `lstart` 用 LC_TIME 的本地化词表（如 `周六`）：先试不变文化，再退回当前文化。
      foreach ($culture in @([System.Globalization.CultureInfo]::InvariantCulture, [System.Globalization.CultureInfo]::CurrentCulture)) {
        $parsed = [datetime]::MinValue
        if (-not [datetime]::TryParse($startText, $culture, [System.Globalization.DateTimeStyles]::AssumeLocal, [ref]$parsed)) { continue }
        $entry.startInstant = $parsed
        $entry.startTime = Format-IsoTimestamp ([datetimeoffset]::new($parsed))
        $withStartTime++
        break
      }
      $entry.name = $start.Groups["comm"].Value
    }
    $entries[$processId] = $entry
  }
  return [pscustomobject]@{ entries = $entries; withStartTime = $withStartTime }
}

# 进程全表快照：Windows 走 `Win32_Process`（一次查询拿 ppid/name/CreationDate），
# Unix 走 `ps`（优先带 `lstart`，不可用时退回只有 `pid,ppid,comm` 的形态并把启动时间置 null）。
function Get-ProcessTreeSnapshot {
  param([int]$TimeoutSeconds = $ProcessTreeProviderTimeoutSeconds)
  $snapshot = [ordered]@{
    status   = "unavailable"
    provider = $null
    entries  = @{}
    message  = $null
  }

  if ($IsWindows) {
    try {
      $rows = @(Get-CimInstance -ClassName Win32_Process `
          -Property ProcessId, ParentProcessId, Name, CreationDate `
          -OperationTimeoutSec $TimeoutSeconds -ErrorAction Stop)
    } catch {
      $snapshot.message = "Win32_Process 全表查询失败：$($_.Exception.Message)"
      return $snapshot
    }
    $entries = @{}
    foreach ($row in $rows) {
      if ($null -eq $row) { continue }
      $processId = 0
      if (-not [int]::TryParse([string]$row.ProcessId, [ref]$processId)) { continue }
      if ($processId -le 0) { continue }
      $created = $null
      try { if ($null -ne $row.CreationDate) { $created = [datetime]$row.CreationDate } } catch { $created = $null }
      $entries[$processId] = [ordered]@{
        parentPid    = [int]$row.ParentProcessId
        name         = [string]$row.Name
        startTime    = $(if ($null -eq $created) { $null } else { Format-IsoTimestamp ([datetimeoffset]::new($created)) })
        startInstant = $created
      }
    }
    $snapshot.entries = $entries
    $snapshot.provider = "cim"
    if ($entries.Count -gt 0) { $snapshot.status = "ok" } else { $snapshot.message = "Win32_Process 未返回任何进程条目。" }
    return $snapshot
  }

  $psCommand = Get-Command -Name "ps" -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($null -eq $psCommand) {
    $snapshot.message = "未找到 ps 命令。"
    return $snapshot
  }
  $psExe = [string]$psCommand.Source
  $argumentSets = @(
    @("-eo", "pid=,ppid=,lstart=,comm="),
    @("-axo", "pid=,ppid=,lstart=,comm="),
    @("-eo", "pid=,ppid=,comm="),
    @("-axo", "pid=,ppid=,comm=")
  )
  foreach ($arguments in $argumentSets) {
    $attempt = Invoke-CapturedTool -FilePath $psExe -Arguments $arguments -TimeoutMilliseconds ([Math]::Max(1000, $TimeoutSeconds * 1000))
    if ($attempt.exitCode -ne 0 -or [string]::IsNullOrWhiteSpace($attempt.stdout)) { continue }
    $parsed = ConvertFrom-PsProcessTable $attempt.stdout
    if ($parsed.entries.Count -eq 0) { continue }
    $snapshot.entries = $parsed.entries
    $snapshot.provider = if ($arguments[1] -match 'lstart') { "ps" } else { "ps-no-starttime" }
    $snapshot.status = "ok"
    $snapshot.message = if ($parsed.withStartTime -eq 0) { "ps 未提供可解析的 lstart，成员身份将标记为未校验。" } else { $null }
    return $snapshot
  }
  $snapshot.message = "ps 的 -eo/-axo 多种参数风格均未返回可解析的进程表。"
  return $snapshot
}

# 进程树块。只读：仅用 `GetProcessById` 读数值，不写任何进程属性，不发信号。
function New-ProcessTreeBlock {
  param(
    [int]$RootId,
    $RootEntry = $null,
    [int]$MaxMembers = 512,
    $Warnings,
    # 同一次采样内的多个根共用一份全表快照（不重复扫 WMI/ps）。
    $Snapshot = $null
  )
  $tree = [ordered]@{
    rootProcessId   = $RootId
    rootProcessName = $(if ($null -ne $RootEntry) { $RootEntry.processName } else { $null })
    rootStartTime   = $(if ($null -ne $RootEntry) { $RootEntry.startTime } else { $null })
    members         = @()
    memberCount     = 0
    maxDepth        = $null
    truncated       = $false
    totals          = [ordered]@{ workingSetBytes = $null; privateMemorySizeBytes = $null; handleCount = $null; threadCount = $null }
    status          = "degraded"
    degradedReason  = $null
    provider        = $null
  }

  # 0/1/负数不是可观测的根（内核或复用的低位 PID），直接退化而不是编造一棵树。
  if ($RootId -le 1) {
    $tree.degradedReason = "invalid_root_pid"
    Add-Warning $Warnings "process_tree_root_invalid" "根 PID 必须大于 1（不把 0/1/负数当根）。" "pid:$RootId"
    return $tree
  }

  # 直接进程已退出：全表里可能已经有同名 PID 的新进程，绝不能把它的树报成原根的树。
  if ($null -ne $RootEntry -and @("exited", "error") -contains [string]$RootEntry.status) {
    $tree.status = "root-exited"
    $tree.degradedReason = "root_sample_status_" + [string]$RootEntry.status
    Add-Warning $Warnings "process_tree_root_exited" "根进程已退出，进程树按 root-exited 记录（成员为空）。" "pid:$RootId"
    return $tree
  }

  $snapshot = if ($null -ne $Snapshot) { $Snapshot } else { Get-ProcessTreeSnapshot }
  $tree.provider = $snapshot.provider
  if ($snapshot.status -ne "ok") {
    $tree.degradedReason = "provider_unavailable"
    Add-Warning $Warnings "process_tree_provider_unavailable" "CIM/ps 全表不可用，进程树退化为空：$($snapshot.message)" "pid:$RootId"
    return $tree
  }

  $entries = $snapshot.entries
  if (-not $entries.ContainsKey($RootId)) {
    $tree.status = "root-exited"
    $tree.degradedReason = "root_not_in_snapshot"
    Add-Warning $Warnings "process_tree_root_exited" "根进程不在 CIM/ps 快照中（已退出），成员为空。" "pid:$RootId"
    return $tree
  }

  $rootNode = $entries[$RootId]
  $rootStartInstant = $rootNode.startInstant
  $reasons = [System.Collections.Generic.List[string]]::new()

  # 根身份校验：样本侧 startTime 与全表快照必须指向同一进程；否则按 PID 复用处理（原根已退出）。
  $sampleStartInstant = $null
  if ($null -ne $RootEntry -and -not [string]::IsNullOrWhiteSpace([string]$RootEntry.startTime)) {
    try {
      $sampleStartInstant = [datetime]::Parse([string]$RootEntry.startTime, [System.Globalization.CultureInfo]::InvariantCulture, [System.Globalization.DateTimeStyles]::RoundtripKind)
    } catch { $sampleStartInstant = $null }
  }
  if ($null -eq $rootStartInstant) {
    $reasons.Add("root_start_time_unreadable")
  } elseif ($null -ne $sampleStartInstant) {
    $skewSeconds = [math]::Abs((([datetime]$sampleStartInstant).ToUniversalTime() - ([datetime]$rootStartInstant).ToUniversalTime()).TotalSeconds)
    if ($skewSeconds -gt $ProcessTreeStartTimeToleranceSeconds) {
      $tree.status = "root-exited"
      $tree.degradedReason = "root_start_time_mismatch"
      Add-Warning $Warnings "process_tree_root_identity_mismatch" "根的 startTime 与全表快照不一致，按 PID 复用处理（原根已退出）。" "pid:$RootId"
      return $tree
    }
  }
  if ([string]::IsNullOrWhiteSpace([string]$tree.rootStartTime)) { $tree.rootStartTime = $rootNode.startTime }

  # 父子索引：一次扫全表，之后每次下降都是 O(1) 取子节点。
  $children = @{}
  foreach ($key in $entries.Keys) {
    $parentId = [int]$entries[$key].parentPid
    if ($parentId -le 0 -or $parentId -eq $key) { continue }
    if (-not $children.ContainsKey($parentId)) { $children[$parentId] = [System.Collections.Generic.List[int]]::new() }
    $children[$parentId].Add([int]$key)
  }
  foreach ($parentKey in @($children.Keys)) { $children[$parentKey].Sort() }

  $members = [System.Collections.Generic.List[object]]::new()
  $visited = [System.Collections.Generic.HashSet[int]]::new()
  $queue = [System.Collections.Generic.Queue[object]]::new()
  $queue.Enqueue([pscustomobject]@{ Id = $RootId; Depth = 0 })
  $maxDepth = 0
  $unreadable = 0
  $unverified = 0
  $truncated = $false
  $sums = @{}
  $hasSum = @{}
  foreach ($metric in $SummaryMetrics) { $sums[$metric] = [long]0; $hasSum[$metric] = $false }

  while ($queue.Count -gt 0) {
    $current = $queue.Dequeue()
    $currentId = [int]$current.Id
    if (-not $visited.Add($currentId)) { continue }
    # 上限用来防止异常树把报告撑爆：命中即停止继续下降，已收集的成员如实保留。
    if ($members.Count -ge $MaxMembers) { $truncated = $true; break }
    $node = $entries[$currentId]
    if ($null -eq $node) { continue }
    $facts = Get-ProcessNumericFacts -Id $currentId

    $identityVerified = ($null -ne $node.startTime)
    if ($identityVerified -and $null -ne $rootStartInstant -and $null -ne $node.startInstant -and [int]$current.Depth -gt 0) {
      # 后代不可能早于根创建：早于根的时间戳说明这条父链是被复用的 PID 拼起来的。
      if (([datetime]$node.startInstant).ToUniversalTime() -lt ([datetime]$rootStartInstant).ToUniversalTime().AddSeconds(-$ProcessTreeStartTimeToleranceSeconds)) {
        $identityVerified = $false
      }
    }
    if (-not $identityVerified) { $unverified++ }

    $member = [ordered]@{
      pid                    = $currentId
      parentPid              = [int]$node.parentPid
      name                   = $node.name
      startTime              = $node.startTime
      depth                  = [int]$current.Depth
      identityVerified       = $identityVerified
      workingSetBytes        = $null
      privateMemorySizeBytes = $null
      handleCount            = $null
      threadCount            = $null
    }
    $readable = $false
    if ($null -ne $facts) {
      foreach ($metric in $SummaryMetrics) {
        $value = $facts[$metric]
        $member[$metric] = $value
        if ($null -ne $value) {
          $sums[$metric] += [long]$value
          $hasSum[$metric] = $true
          $readable = $true
        }
      }
    }
    if (-not $readable) { $unreadable++ }
    $members.Add($member)
    if ([int]$current.Depth -gt $maxDepth) { $maxDepth = [int]$current.Depth }

    $childIds = $children[$currentId]
    if ($null -ne $childIds) {
      foreach ($childId in $childIds) {
        $queue.Enqueue([pscustomobject]@{ Id = [int]$childId; Depth = [int]$current.Depth + 1 })
      }
    }
  }

  $tree.members = @($members)
  $tree.memberCount = $members.Count
  $tree.maxDepth = $maxDepth
  $tree.truncated = $truncated
  foreach ($metric in $SummaryMetrics) {
    # 没有任何可读成员时保持 null：不用 0 冒充“合计为 0”。
    if ($hasSum[$metric]) { $tree.totals[$metric] = [long]$sums[$metric] }
  }

  if ($truncated) { $reasons.Add("truncated_at_$MaxMembers") }
  if ($unreadable -gt 0) { $reasons.Add("unreadable_members_$unreadable") }
  if ($unverified -gt 0) { $reasons.Add("identity_unverified_$unverified") }
  if ($truncated) {
    Add-Warning $Warnings "process_tree_truncated" "进程树成员超过 -MaxTreeMembers=$MaxMembers，已截断。" "pid:$RootId"
  }
  if ($unreadable -gt 0) {
    Add-Warning $Warnings "process_tree_member_unreadable" "有 $unreadable 个成员的数值不可读（保留 pid/depth，数值为 null）。" "pid:$RootId"
  }
  if ($unverified -gt 0) {
    Add-Warning $Warnings "process_tree_identity_unverified" "有 $unverified 个成员缺少可信 startTime，identityVerified=false。" "pid:$RootId"
  }
  if ($reasons.Count -gt 0) {
    $tree.status = "partial"
    $tree.degradedReason = ($reasons -join ";")
  } else {
    $tree.status = "ok"
  }
  return $tree
}

function Get-ProcessSample {
  param(
    [int[]]$Ids = @(),
    $Warnings,
    [int]$Index = 1,
    [switch]$IncludeTree,
    [int]$MaxTreeMembers = 512
  )
  $list = [System.Collections.Generic.List[object]]::new()
  # 多个 PID 共用同一次全表快照：全表只取一次，避免 N 个根变成 N 次扫描。
  $treeSnapshot = if ($IncludeTree -and @($Ids).Count -gt 0) { Get-ProcessTreeSnapshot } else { $null }
  foreach ($id in $Ids) {
    $entry = Get-ProcessMetrics -Id $id -Warnings $Warnings
    # 树块总是追加在末尾：既有字段的名称与顺序不变，关闭开关时形状与 v2 一致。
    if ($IncludeTree) {
      $entry.processTree = New-ProcessTreeBlock -RootId $id -RootEntry $entry -MaxMembers $MaxTreeMembers -Warnings $Warnings -Snapshot $treeSnapshot
    }
    $list.Add($entry)
  }
  return [ordered]@{
    index       = $Index
    collectedAt = (Format-IsoTimestamp ([datetimeoffset]::Now))
    processes   = @($list)
  }
}

# ---------------------------------------------------------------------------
# v3 多次采样摘要（只做算术，不做健康判定）
# ---------------------------------------------------------------------------
# 统计口径：`$null` 与不可解析的值都计入 `missing`，**不参于** min/max/mean/delta，也不以 0 顶替。
function Get-MetricStatistics {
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
      min          = $null
      max          = $null
      mean         = $null
      meanText     = $null
      delta        = $null
      observations = 0
      missing      = $missing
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
    # 同一均值的不变文化文本：JSON 数字本身与区域设置无关，文本字段供人直接阅读且不受小数分隔符影响。
    meanText     = $mean.ToString("0.###", [System.Globalization.CultureInfo]::InvariantCulture)
    delta        = [long]($max - $min)
    observations = $numbers.Count
    missing      = $missing
  }
}

# 顶层 `summary`：按请求的 PID 逐个聚合直接进程指标，`-IncludeDescendants` 时额外聚合 `processTree.totals`。
function Get-SamplesSummary {
  param(
    [object[]]$Samples = @(),
    [int[]]$Ids = @(),
    [int]$Interval = 0
  )
  $processes = [System.Collections.Generic.List[object]]::new()
  foreach ($id in $Ids) {
    $entries = [System.Collections.Generic.List[object]]::new()
    foreach ($sample in @($Samples)) {
      $match = $null
      foreach ($item in @($sample.processes)) {
        if ($null -ne $item -and [int]$item.processId -eq [int]$id) { $match = $item; break }
      }
      $entries.Add($match)
    }

    $hasTree = $false
    foreach ($entry in $entries) {
      if ($null -ne $entry -and ($entry.Keys -contains "processTree") -and $null -ne $entry.processTree) { $hasTree = $true; break }
    }

    $metrics = [ordered]@{}
    $treeMetrics = [ordered]@{}
    foreach ($metric in $SummaryMetrics) {
      $values = [System.Collections.Generic.List[object]]::new()
      $treeValues = [System.Collections.Generic.List[object]]::new()
      foreach ($entry in $entries) {
        if ($null -eq $entry) {
          $values.Add($null)
          if ($hasTree) { $treeValues.Add($null) }
          continue
        }
        $values.Add($entry[$metric])
        if ($hasTree) {
          $treeBlock = $entry.processTree
          $treeValues.Add($(if ($null -eq $treeBlock -or $null -eq $treeBlock.totals) { $null } else { $treeBlock.totals[$metric] }))
        }
      }
      $metrics[$metric] = Get-MetricStatistics -Values @($values)
      if ($hasTree) { $treeMetrics[$metric] = Get-MetricStatistics -Values @($treeValues) }
    }

    $processTreeTotals = $null
    if ($hasTree) {
      $memberCounts = [System.Collections.Generic.List[object]]::new()
      $statuses = [System.Collections.Generic.List[object]]::new()
      foreach ($entry in $entries) {
        if ($null -eq $entry -or $null -eq $entry.processTree) {
          $memberCounts.Add($null)
          continue
        }
        $memberCounts.Add($entry.processTree.memberCount)
        $statuses.Add($entry.processTree.status)
      }
      $processTreeTotals = [ordered]@{
        memberCount = Get-MetricStatistics -Values @($memberCounts)
        statuses    = @($statuses)
        metrics     = $treeMetrics
      }
    }

    $statuses = [System.Collections.Generic.List[object]]::new()
    foreach ($entry in $entries) {
      $statuses.Add($(if ($null -eq $entry) { "missing" } else { $entry.status }))
    }

    $processes.Add([ordered]@{
        processId         = [int]$id
        sampleStatuses    = @($statuses)
        metrics           = $metrics
        processTreeTotals = $processTreeTotals
      })
  }
  return [ordered]@{
    sampleCount          = @($Samples).Count
    intervalMilliseconds = $Interval
    # 显式声明：summary 只是算术，不包含任何阀值语义。
    arithmeticOnly       = $true
    processes            = @($processes)
  }
}

# 单个库的只读元数据。任何失败都收敛为 status + message，不向上抛。
function Read-SqliteDatabaseMetrics {
  param(
    [string]$SqliteExe,
    [string]$DatabasePath,
    [string]$RelativePath,
    $LengthBytes,
    $WalBytes,
    $ShmBytes,
    $Warnings
  )
  $entry = [ordered]@{
    relativePath  = $RelativePath
    status        = "ok"
    lengthBytes   = $LengthBytes
    walBytes      = $WalBytes
    shmBytes      = $ShmBytes
    pageSize      = $null
    pageCount     = $null
    pageBytes     = $null
    freelistCount = $null
    freelistBytes = $null
    journalMode   = $null
    autoVacuum    = $null
    autoVacuumMode = $null
    # `meta` 只是双序号（`H`/`P`）的存放位置，与 `event_log` 是否存在无关，因此单独成块。
    meta          = [ordered]@{ status = "unknown"; headSeq = $null; prunedThrough = $null }
    eventLog      = $null
    message       = $null
  }

  # 一条语句取全部结构事实；`pragma_*` 表函数把 PRAGMA 结果变成可并行的单行查询。
  $probeSql = @'
PRAGMA query_only = 1;
SELECT 'page_size=' || (SELECT * FROM pragma_page_size());
SELECT 'page_count=' || (SELECT * FROM pragma_page_count());
SELECT 'freelist_count=' || (SELECT * FROM pragma_freelist_count());
SELECT 'journal_mode=' || (SELECT * FROM pragma_journal_mode());
SELECT 'auto_vacuum=' || (SELECT * FROM pragma_auto_vacuum());
SELECT 'event_log=' || (SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'event_log');
SELECT 'meta_table=' || (SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'meta');
'@

  $probe = Invoke-SqliteReadOnlyQuery -SqliteExe $SqliteExe -DatabasePath $DatabasePath -Sql $probeSql -Warnings $Warnings
  if ($probe.exitCode -ne 0) {
    $detail = if (-not [string]::IsNullOrWhiteSpace($probe.stderr)) { $probe.stderr } else { $probe.stdout }
    $firstLine = @(($detail -split "`n") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -First 1
    $entry.message = (ConvertTo-SafeMessage $firstLine)
    if ($entry.message -match '(?i)locked|busy') {
      $entry.status = "busy"
      Add-Warning $Warnings "sqlite_busy" "只读会话在规定等待时间内仍被锁，仅保留文件长度。" $RelativePath
    } else {
      $entry.status = "error"
      Add-Warning $Warnings "sqlite_read_failed" "只读元数据查询失败：$($entry.message)" $RelativePath
    }
    return $entry
  }

  $map = ConvertFrom-KeyValueLines $probe.stdout
  $entry.pageSize = ConvertTo-LongOrNull $map["page_size"]
  $entry.pageCount = ConvertTo-LongOrNull $map["page_count"]
  $entry.freelistCount = ConvertTo-LongOrNull $map["freelist_count"]
  $entry.journalMode = if ($map.ContainsKey("journal_mode")) { $map["journal_mode"] } else { $null }
  $entry.autoVacuum = ConvertTo-LongOrNull $map["auto_vacuum"]
  if ($null -ne $entry.autoVacuum) {
    $entry.autoVacuumMode = if ($AutoVacuumModes.ContainsKey([int]$entry.autoVacuum)) {
      $AutoVacuumModes[[int]$entry.autoVacuum]
    } else {
      "unknown"
    }
  }
  if ($null -ne $entry.pageSize -and $null -ne $entry.pageCount) {
    $entry.pageBytes = [long]($entry.pageSize * $entry.pageCount)
  }
  if ($null -ne $entry.pageSize -and $null -ne $entry.freelistCount) {
    $entry.freelistBytes = [long]($entry.pageSize * $entry.freelistCount)
  }

  # 双序号：缺表 = 旧库/未启用形态（absent），缺键 = 从未回填（键值为 null），两者都不算失败。
  if ((ConvertTo-LongOrNull $map["meta_table"]) -ne 1) {
    $entry.meta.status = "absent"
  } else {
    $metaSql = @"
PRAGMA query_only = 1;
SELECT 'head_seq=' || COALESCE((SELECT CAST(value AS TEXT) FROM meta WHERE key = '$EventHeadSeqKey' LIMIT 1), '');
SELECT 'pruned_through=' || COALESCE((SELECT CAST(value AS TEXT) FROM meta WHERE key = '$EventPrunedThroughKey' LIMIT 1), '');
"@
    $metaProbe = Invoke-SqliteReadOnlyQuery -SqliteExe $SqliteExe -DatabasePath $DatabasePath -Sql $metaSql -Warnings $Warnings
    if ($metaProbe.exitCode -ne 0) {
      $detail = if (-not [string]::IsNullOrWhiteSpace($metaProbe.stderr)) { $metaProbe.stderr } else { $metaProbe.stdout }
      $firstLine = @(($detail -split "`n") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -First 1
      $entry.meta.status = "error"
      Add-Warning $Warnings "meta_read_failed" "meta 双序号读取失败（保留 null）：$(ConvertTo-SafeMessage $firstLine)" $RelativePath
    } else {
      $metaMap = ConvertFrom-KeyValueLines $metaProbe.stdout
      $entry.meta.status = "present"
      $entry.meta.headSeq = ConvertTo-LongOrNull $metaMap["head_seq"]
      $entry.meta.prunedThrough = ConvertTo-LongOrNull $metaMap["pruned_through"]
    }
  }

  $hasEventLog = (ConvertTo-LongOrNull $map["event_log"]) -eq 1
  if (-not $hasEventLog) {
    # 缺表是正常形态（未启用事件日志的库），不是失败。
    $entry.eventLog = "absent"
    return $entry
  }

  $eventSql = @"
PRAGMA query_only = 1;
SELECT 'row_count=' || COUNT(*) FROM event_log;
SELECT 'oldest_seq=' || COALESCE(MIN(seq), '') FROM event_log;
SELECT 'max_seq=' || COALESCE(MAX(seq), 0) FROM event_log;
SELECT 'payload_bytes=' || COALESCE(SUM($PayloadBytesSql), 0) FROM event_log;
"@
  $eventProbe = Invoke-SqliteReadOnlyQuery -SqliteExe $SqliteExe -DatabasePath $DatabasePath -Sql $eventSql -Warnings $Warnings
  if ($eventProbe.exitCode -ne 0) {
    $detail = if (-not [string]::IsNullOrWhiteSpace($eventProbe.stderr)) { $eventProbe.stderr } else { $eventProbe.stdout }
    $firstLine = @(($detail -split "`n") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -First 1
    $entry.eventLog = [ordered]@{ status = "error"; rowCount = $null; oldestSeq = $null; maxSeq = $null; payloadBytes = $null }
    Add-Warning $Warnings "event_log_read_failed" "event_log 存在但读取失败：$(ConvertTo-SafeMessage $firstLine)" $RelativePath
    return $entry
  }

  $eventMap = ConvertFrom-KeyValueLines $eventProbe.stdout
  $entry.eventLog = [ordered]@{
    status       = "present"
    rowCount     = (ConvertTo-LongOrNull $eventMap["row_count"])
    oldestSeq    = (ConvertTo-LongOrNull $eventMap["oldest_seq"])
    maxSeq       = (ConvertTo-LongOrNull $eventMap["max_seq"])
    payloadBytes = (ConvertTo-LongOrNull $eventMap["payload_bytes"])
  }
  return $entry
}

function Get-DataMetrics {
  param(
    [string]$Dir,
    [int]$MaxDepth = 3,
    $Warnings
  )

  $result = [ordered]@{
    requested   = -not [string]::IsNullOrWhiteSpace($Dir)
    dir         = $Dir
    resolvedDir = $null
    exists      = $false
    maxDepth    = $MaxDepth
    sqlite      = "unavailable"
    sqliteVersion = $null
    totals      = [ordered]@{ fileCount = 0; dbBytes = [long]0; walBytes = [long]0; shmBytes = [long]0 }
    files       = @()
    databases   = @()
  }

  $sqliteExe = Resolve-SqliteCommand
  if ($null -ne $sqliteExe) {
    $result.sqlite = "available"
    $result.sqliteVersion = Get-SqliteVersion $sqliteExe
  } elseif ($result.requested) {
    Add-Warning $Warnings "sqlite_unavailable" "未找到 sqlite3，仅采集数据面文件长度；脚本不安装任何依赖。" "sqlite3"
  }

  if (-not $result.requested) { return $result }

  $resolvedDir = $null
  try {
    $resolvedDir = (Resolve-Path -LiteralPath $Dir -ErrorAction Stop).ProviderPath
  } catch {
    $resolvedDir = $null
  }
  if ($null -eq $resolvedDir -or -not (Test-Path -LiteralPath $resolvedDir -PathType Container)) {
    Add-Warning $Warnings "data_dir_missing" "数据目录不存在或不是目录，未采集任何文件。" "data.dir"
    return $result
  }
  $result.resolvedDir = $resolvedDir
  $result.exists = $true

  $items = @()
  try {
    $items = @(Get-ChildItem -LiteralPath $resolvedDir -File -Recurse -Depth $MaxDepth -Force -ErrorAction Stop)
  } catch {
    Add-Warning $Warnings "data_dir_unreadable" "目录枚举中断，已采集部分可能不完整：$($_.Exception.Message)" "data.dir"
  }

  $files = [System.Collections.Generic.List[object]]::new()
  $sidecars = @{}
  foreach ($item in $items) {
    if ($null -eq $item) { continue }
    if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) { continue }
    if ($item.Name -notmatch $DataFilePattern) { continue }

    $relativePath = [System.IO.Path]::GetRelativePath($resolvedDir, $item.FullName).Replace("\", "/")
    $lowerName = $item.Name.ToLowerInvariant()
    $kind = if ($lowerName.EndsWith("-wal")) { "wal" } elseif ($lowerName.EndsWith("-shm")) { "shm" } else { "db" }

    $lengthBytes = $null
    try { $lengthBytes = [long]$item.Length } catch { $lengthBytes = $null }
    $lastWriteTime = $null
    try { $lastWriteTime = Format-IsoTimestamp ([datetimeoffset]$item.LastWriteTime) } catch { $lastWriteTime = $null }

    $files.Add([ordered]@{
        relativePath  = $relativePath
        kind          = $kind
        lengthBytes   = $lengthBytes
        lastWriteTime = $lastWriteTime
      })

    $result.totals.fileCount += 1
    $safeLength = if ($null -eq $lengthBytes) { 0 } else { [long]$lengthBytes }
    switch ($kind) {
      "db" { $result.totals.dbBytes += $safeLength }
      "wal" {
        $result.totals.walBytes += $safeLength
        $sidecars[$relativePath.Substring(0, $relativePath.Length - 4)] = $relativePath
      }
      "shm" {
        $result.totals.shmBytes += $safeLength
        $sidecars[$relativePath.Substring(0, $relativePath.Length - 4)] = $relativePath
      }
    }
  }

  $fileList = @($files | Sort-Object { $_.relativePath })
  $result.files = $fileList
  $dbFiles = @($fileList | Where-Object { $_.kind -eq "db" })
  $dbRelativePaths = @($dbFiles | ForEach-Object { $_.relativePath })

  # `-wal`/`-shm` 找不到同名主库：只登记文件长度并提示，不当成数据库。
  foreach ($sidecarBase in @($sidecars.Keys)) {
    if ($dbRelativePaths -contains $sidecarBase) { continue }
    Add-Warning $Warnings "orphan_sidecar" "发现没有同名主库的 -wal/-shm 侧文件，仅登记长度。" $sidecarBase
  }

  $databases = [System.Collections.Generic.List[object]]::new()
  foreach ($dbFile in $dbFiles) {
    $baseRelativePath = $dbFile.relativePath
    $walBytes = $null
    $shmBytes = $null
    foreach ($file in $fileList) {
      if ($file.kind -eq "wal" -and $file.relativePath -eq "$baseRelativePath-wal") { $walBytes = $file.lengthBytes }
      if ($file.kind -eq "shm" -and $file.relativePath -eq "$baseRelativePath-shm") { $shmBytes = $file.lengthBytes }
    }

    if ($null -eq $sqliteExe) {
      # 无 sqlite3 时保留库条目骨架：长度可用，元数据显式声明不可用。
      $databases.Add([ordered]@{
          relativePath   = $baseRelativePath
          status         = "unavailable"
          lengthBytes    = $dbFile.lengthBytes
          walBytes       = $walBytes
          shmBytes       = $shmBytes
          pageSize       = $null
          pageCount      = $null
          pageBytes      = $null
          freelistCount  = $null
          freelistBytes  = $null
          journalMode    = $null
          autoVacuum     = $null
          autoVacuumMode = $null
          meta           = [ordered]@{ status = "unavailable"; headSeq = $null; prunedThrough = $null }
          eventLog       = $null
          message        = "sqlite3 不可用，仅采集文件长度。"
        })
      continue
    }

    $absolutePath = Join-Path $resolvedDir ($baseRelativePath.Replace("/", [System.IO.Path]::DirectorySeparatorChar))
    $databases.Add((Read-SqliteDatabaseMetrics -SqliteExe $sqliteExe -DatabasePath $absolutePath `
          -RelativePath $baseRelativePath -LengthBytes $dbFile.lengthBytes `
          -WalBytes $walBytes -ShmBytes $shmBytes -Warnings $Warnings))
  }
  $result.databases = @($databases)
  return $result
}

function Get-EnvToken([string]$Name) {
  $raw = [Environment]::GetEnvironmentVariable($Name)
  if ([string]::IsNullOrWhiteSpace($raw)) { return $null }
  return $raw
}

# 以下两个词表必须与 store.rs 的 `is_disabled_token` / `is_enabled_token` 完全一致：
# 留存开关只认关断词，磁盘回收只认启开词，两者不对称。
function Test-DisabledToken([string]$Raw) {
  return @("off", "0", "false", "no", "disabled") -contains $Raw.Trim().ToLowerInvariant()
}

function Test-EnabledToken([string]$Raw) {
  return @("on", "1", "true", "yes", "enabled") -contains $Raw.Trim().ToLowerInvariant()
}

function ConvertTo-NonNegativeOrNull([string]$Value) {
  if ([string]::IsNullOrWhiteSpace($Value)) { return $null }
  $parsed = 0L
  if (-not [long]::TryParse($Value.Trim(), [ref]$parsed)) { return $null }
  if ($parsed -lt 0) { return $null }
  return [long]$parsed
}

# 把 `SOXU_EVENT_*` 环境变量翻译成与 Rust `RetentionConfig::from_env` 相同的配置快照。
# 判定规则逐条对齐 store.rs：非法/负数数字静默回落缺省，空值等同未设置。
# 与 Rust 的唯一差异：超出 Int64 的极端数字在这里回落缺省（u64 在真实部署中不可达）。
function Get-RetentionConfig {
  $config = [ordered]@{
    enabled      = $true
    maxRows      = [long]$DefaultEventMaxRows
    maxBytes     = [long]$DefaultEventMaxBytes
    minAgeSecs   = [long]$DefaultEventMinAgeSecs
    vacuum       = $false
    envOverrides = @()
  }
  $overrides = [System.Collections.Generic.List[string]]::new()

  $token = Get-EnvToken $EventRetentionEnv
  if ($null -ne $token) {
    $config.enabled = -not (Test-DisabledToken $token)
    $overrides.Add($EventRetentionEnv)
  }
  $token = Get-EnvToken $EventMaxRowsEnv
  if ($null -ne $token) {
    $parsed = ConvertTo-NonNegativeOrNull $token
    if ($null -ne $parsed) { $config.maxRows = $parsed; $overrides.Add($EventMaxRowsEnv) }
  }
  $token = Get-EnvToken $EventMinAgeEnv
  if ($null -ne $token) {
    $parsed = ConvertTo-NonNegativeOrNull $token
    if ($null -ne $parsed) { $config.minAgeSecs = $parsed; $overrides.Add($EventMinAgeEnv) }
  }
  $token = Get-EnvToken $EventMaxBytesEnv
  if ($null -ne $token) {
    $parsed = ConvertTo-NonNegativeOrNull $token
    if ($null -ne $parsed) { $config.maxBytes = $parsed; $overrides.Add($EventMaxBytesEnv) }
  }
  $token = Get-EnvToken $EventVacuumEnv
  if ($null -ne $token) {
    $config.vacuum = Test-EnabledToken $token
    $overrides.Add($EventVacuumEnv)
  }

  $config.envOverrides = @($overrides)
  return $config
}

# 留存事实的来源库：优先根级 `soxu-daemon.db`（最短路径），其次唯一的库；多库且无同名库时不猜。
function Select-RetentionDatabase($Databases) {
  $list = @($Databases)
  $named = @($list | Where-Object {
      [System.IO.Path]::GetFileName([string]$_.relativePath) -eq $PrimaryDatabaseName
    } | Sort-Object { ([string]$_.relativePath).Length })
  if ($named.Count -ge 1) { return $named[0] }
  if ($list.Count -eq 1) { return $list[0] }
  return $null
}

# `retention` 块 = 配置（环境变量 + 缺省值） + 事实（库里的 `H`/`P`/现存范围/行数/payload 字节）。
# 事实退化一律用 `0`（数量）或 `null`（序号）表达，不抛异常；原因看 `warnings`。
function Get-RetentionMetrics {
  param(
    $Data,
    $Config,
    $Warnings
  )
  $entry = [ordered]@{
    enabled       = [bool]$Config.enabled
    maxRows       = $Config.maxRows
    maxBytes      = $Config.maxBytes
    minAgeSecs    = $Config.minAgeSecs
    vacuum        = [bool]$Config.vacuum
    headSeq       = $null
    prunedThrough = $null
    payloadBytes  = [long]0
    eventRows     = [long]0
    oldestSeq     = $null
    newestSeq     = $null
    source        = $null
    envOverrides  = @($Config.envOverrides)
  }
  if (-not $Data.requested -or -not $Data.exists) { return $entry }

  $database = Select-RetentionDatabase $Data.databases
  if ($null -eq $database) {
    if (@($Data.databases).Count -gt 1) {
      Add-Warning $Warnings "retention_db_ambiguous" "数据目录含多个库且没有 soxu-daemon.db，留存事实保持 null；可用 -DataDir 直接指向目标库目录。" "retention"
    }
    return $entry
  }

  $entry.source = [string]$database.relativePath
  if ($null -ne $database.meta -and $database.meta -isnot [string]) {
    $entry.headSeq = $database.meta.headSeq
    $entry.prunedThrough = $database.meta.prunedThrough
  }
  $eventLog = $database.eventLog
  if ($null -ne $eventLog -and $eventLog -isnot [string]) {
    if ($null -ne $eventLog.payloadBytes) { $entry.payloadBytes = [long]$eventLog.payloadBytes }
    if ($null -ne $eventLog.rowCount) {
      $entry.eventRows = [long]$eventLog.rowCount
      $entry.oldestSeq = $eventLog.oldestSeq
      # 空日志没有“最新序号”，这里用 null 而不是 0，避免与真实 seq=0 混淆。
      if ($entry.eventRows -gt 0) { $entry.newestSeq = $eventLog.maxSeq }
    }
  }
  return $entry
}

# 副本上的读写事实（**仅用于 `$env:TEMP` 下的临时副本**）：允许写，并先 `wal_checkpoint(TRUNCATE)`
# 把 WAL 折叠进主库，让 pageCount/freelistCount 反映真实分配而不是旧头。
# 源库始终只以只读方式打开（夹具页只做文件复制，不连源库）。
function Read-SqliteWritableFacts {
  param(
    [Parameter(Mandatory = $true)][string]$SqliteExe,
    [Parameter(Mandatory = $true)][string]$DatabasePath
  )
  $entry = [ordered]@{
    status        = "ok"
    pageSize      = $null
    pageCount     = $null
    freelistCount = $null
    eventRows     = $null
    payloadBytes  = $null
    hasEventLog   = $false
    message       = $null
  }
  $storageSql = @'
PRAGMA wal_checkpoint(TRUNCATE);
SELECT 'page_size=' || (SELECT * FROM pragma_page_size());
SELECT 'page_count=' || (SELECT * FROM pragma_page_count());
SELECT 'freelist_count=' || (SELECT * FROM pragma_freelist_count());
SELECT 'event_log=' || (SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'event_log');
'@
  $storage = Invoke-CapturedTool -FilePath $SqliteExe -Arguments @("-cmd", ".timeout 2000", "-cmd", ".bail on", $DatabasePath, $storageSql)
  if ($storage.exitCode -ne 0) {
    $detail = if (-not [string]::IsNullOrWhiteSpace($storage.stderr)) { $storage.stderr } else { $storage.stdout }
    $firstLine = @(($detail -split "`n") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -First 1
    $entry.status = "error"
    $entry.message = (ConvertTo-SafeMessage $firstLine)
    return $entry
  }
  $map = ConvertFrom-KeyValueLines $storage.stdout
  $entry.pageSize = ConvertTo-LongOrNull $map["page_size"]
  $entry.pageCount = ConvertTo-LongOrNull $map["page_count"]
  $entry.freelistCount = ConvertTo-LongOrNull $map["freelist_count"]
  $entry.hasEventLog = (ConvertTo-LongOrNull $map["event_log"]) -eq 1
  if (-not $entry.hasEventLog) {
    $entry.eventRows = [long]0
    $entry.payloadBytes = [long]0
    return $entry
  }

  $eventSql = @"
SELECT 'event_rows=' || COUNT(*) FROM event_log;
SELECT 'payload_bytes=' || COALESCE(SUM($PayloadBytesSql), 0) FROM event_log;
"@
  $facts = Invoke-CapturedTool -FilePath $SqliteExe -Arguments @("-cmd", ".timeout 2000", "-cmd", ".bail on", $DatabasePath, $eventSql)
  if ($facts.exitCode -ne 0) {
    $detail = if (-not [string]::IsNullOrWhiteSpace($facts.stderr)) { $facts.stderr } else { $facts.stdout }
    $firstLine = @(($detail -split "`n") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -First 1
    $entry.status = "error"
    $entry.message = (ConvertTo-SafeMessage $firstLine)
    return $entry
  }
  $eventMap = ConvertFrom-KeyValueLines $facts.stdout
  $entry.eventRows = ConvertTo-LongOrNull $eventMap["event_rows"]
  $entry.payloadBytes = ConvertTo-LongOrNull $eventMap["payload_bytes"]
  return $entry
}

# 夹具：在 `$env:TEMP` 下的副本上插入固定行数的 16 KiB 负载，报告插入前后的页级事实。
# 不复刻 Rust 裁剪算法（计划/删行/checkpoint 的策略在 store.rs），只提供可对照的实测值：
# 源库零写入，副本成败与路径全部结构化回报，结束时删除副本，失败时保留路径便于排查。
function Invoke-FixtureRun {
  param(
    $Data,
    [int]$Rows = 10000,
    $Warnings
  )
  $fixture = [ordered]@{
    enabled              = $true
    status               = "skipped"
    sourceRelativePath   = $null
    tempDir              = $null
    rowsRequested        = $Rows
    rowsInserted         = $null
    payloadBytesPerRow   = $FixturePayloadBytes
    transaction          = "single"
    createdEventLog      = $false
    before               = $null
    after                = $null
    delta                = $null
    verification         = $null
    durationMilliseconds = $null
    message              = $null
  }

  $sqliteExe = Resolve-SqliteCommand
  if ($null -eq $sqliteExe) {
    $fixture.message = "sqlite3 不可用，夹具未执行。"
    Add-Warning $Warnings "fixture_sqlite_unavailable" "sqlite3 不可用，夹具未执行。" "fixture"
    return $fixture
  }

  $sourceRelativePath = $null
  $sourcePath = $null
  if ($Data.requested -and $Data.exists) {
    $database = Select-RetentionDatabase $Data.databases
    if ($null -ne $database) {
      $sourceRelativePath = [string]$database.relativePath
      $sourcePath = Join-Path ([string]$Data.resolvedDir) ($sourceRelativePath.Replace("/", [System.IO.Path]::DirectorySeparatorChar))
    }
  }
  if ([string]::IsNullOrWhiteSpace($sourceRelativePath)) {
    $fixture.message = "没有可复制的库：请用 -DataDir 指向含 soxu-daemon.db 的目录。"
    Add-Warning $Warnings "fixture_source_missing" "没有可复制的库，夹具未执行。" "fixture"
    return $fixture
  }
  $fixture.sourceRelativePath = $sourceRelativePath
  if (-not (Test-Path -LiteralPath $sourcePath -PathType Leaf)) {
    $fixture.message = "源库不存在或不是文件，夹具未执行。"
    Add-Warning $Warnings "fixture_source_missing" "源库不存在或不是文件，夹具未执行。" $sourceRelativePath
    return $fixture
  }

  $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
  $keepTempDir = $false
  try {
    $tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("soxu-metrics-fixture-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $tempDir -Force -ErrorAction Stop | Out-Null
    $fixture.tempDir = $tempDir
    $copyPath = Join-Path $tempDir ([System.IO.Path]::GetFileName($sourcePath))

    # 只复制：源库不做任何写入。`-wal`/`-shm` 一并复制，让副本自带同一份已提交状态。
    $sidecars = [System.Collections.Generic.List[string]]::new()
    [System.IO.File]::Copy($sourcePath, $copyPath, $true)
    foreach ($suffix in @("-wal", "-shm")) {
      $sidecarPath = "$sourcePath$suffix"
      if (-not (Test-Path -LiteralPath $sidecarPath -PathType Leaf)) { continue }
      [System.IO.File]::Copy($sidecarPath, "$copyPath$suffix", $true)
      $sidecars.Add($suffix)
    }

    $before = Read-SqliteWritableFacts -SqliteExe $sqliteExe -DatabasePath $copyPath
    if ($before.status -ne "ok" -and $sidecars.Count -gt 0) {
      # 复制期间源库可能正在写，副本的 -wal/-shm 可能是撕裂快照：丢掉侧文件按仅主库重试一次。
      foreach ($suffix in $sidecars) {
        Remove-Item -LiteralPath "$copyPath$suffix" -Force -ErrorAction SilentlyContinue
      }
      $fixture.message = "副本的 -wal/-shm 未能沿用（源库未被改动）：已按仅主库副本重试。"
      Add-Warning $Warnings "fixture_sidecar_discarded" "副本连带的 -wal/-shm 无法直接打开，已丢弃侧文件后重试。" $sourceRelativePath
      $before = Read-SqliteWritableFacts -SqliteExe $sqliteExe -DatabasePath $copyPath
    }
    if ($before.status -ne "ok") { throw "副本无法打开：$($before.message)" }

    $fixture.before = [ordered]@{
      pageSize      = $before.pageSize
      pageCount     = $before.pageCount
      freelistCount = $before.freelistCount
      payloadBytes  = $before.payloadBytes
      eventRows     = $before.eventRows
      hasEventLog   = $before.hasEventLog
    }
    $fixture.createdEventLog = -not $before.hasEventLog

    # 单事务插入：一条 recursive CTE 生成行，payload 由 SQL 侧拼出，PowerShell 不承载 160 MB 文本。
    $insertSql = @"
$EventLogDdl
BEGIN IMMEDIATE;
WITH RECURSIVE batch(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM batch WHERE i < $Rows)
INSERT INTO event_log (protocol_version, timestamp, payload_json)
SELECT 1, '$FixtureTimestamp', '$FixturePayloadPrefix' || substr(hex(zeroblob(9000)), 1, $FixturePaddingChars) || '$FixturePayloadSuffix'
FROM batch;
COMMIT;
"@
    $insertTimeout = [Math]::Max($SqliteHardTimeoutMilliseconds, 300000)
    $insert = Invoke-CapturedTool -FilePath $sqliteExe -TimeoutMilliseconds $insertTimeout -Arguments @(
      "-cmd", ".timeout 30000", "-cmd", ".bail on", $copyPath, $insertSql
    )
    if ($insert.exitCode -ne 0) {
      $detail = if (-not [string]::IsNullOrWhiteSpace($insert.stderr)) { $insert.stderr } else { $insert.stdout }
      $firstLine = @(($detail -split "`n") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -First 1
      throw "插入失败：$(ConvertTo-SafeMessage $firstLine)"
    }

    $after = Read-SqliteWritableFacts -SqliteExe $sqliteExe -DatabasePath $copyPath
    if ($after.status -ne "ok") { throw "插入后读数失败：$($after.message)" }
    $fixture.after = [ordered]@{
      pageSize      = $after.pageSize
      pageCount     = $after.pageCount
      freelistCount = $after.freelistCount
      payloadBytes  = $after.payloadBytes
      eventRows     = $after.eventRows
      hasEventLog   = $after.hasEventLog
    }
    $fixture.delta = [ordered]@{
      pageCount     = $(if ($null -ne $after.pageCount -and $null -ne $before.pageCount) { [long]$after.pageCount - [long]$before.pageCount } else { $null })
      freelistCount = $(if ($null -ne $after.freelistCount -and $null -ne $before.freelistCount) { [long]$after.freelistCount - [long]$before.freelistCount } else { $null })
      payloadBytes  = $(if ($null -ne $after.payloadBytes -and $null -ne $before.payloadBytes) { [long]$after.payloadBytes - [long]$before.payloadBytes } else { $null })
      eventRows     = $(if ($null -ne $after.eventRows -and $null -ne $before.eventRows) { [long]$after.eventRows - [long]$before.eventRows } else { $null })
    }

    # 直查夹具行对账（验收要求与 `delta.payloadBytes` 误差 0）；LIKE 前缀即固定负载前缀。
    $verifySql = @"
SELECT 'fixture_rows=' || COUNT(*) FROM event_log WHERE payload_json LIKE '$FixturePayloadPrefix%';
SELECT 'fixture_payload_bytes=' || COALESCE(SUM($PayloadBytesSql), 0) FROM event_log WHERE payload_json LIKE '$FixturePayloadPrefix%';
"@
    $verify = Invoke-CapturedTool -FilePath $sqliteExe -Arguments @("-cmd", ".timeout 2000", "-cmd", ".bail on", $copyPath, $verifySql)
    if ($verify.exitCode -ne 0) {
      $detail = if (-not [string]::IsNullOrWhiteSpace($verify.stderr)) { $verify.stderr } else { $verify.stdout }
      $firstLine = @(($detail -split "`n") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) | Select-Object -First 1
      throw "夹具行对账失败：$(ConvertTo-SafeMessage $firstLine)"
    }
    $verifyMap = ConvertFrom-KeyValueLines $verify.stdout
    $fixtureRows = ConvertTo-LongOrNull $verifyMap["fixture_rows"]
    $fixtureBytes = ConvertTo-LongOrNull $verifyMap["fixture_payload_bytes"]
    $expectedBytes = [long]$Rows * $FixturePayloadBytes
    $deltaBytes = $fixture.delta.payloadBytes

    $fixture.rowsInserted = $fixtureRows
    $fixture.verification = [ordered]@{
      expectedPayloadBytes = $expectedBytes
      sqlRowCount          = $fixtureRows
      sqlPayloadBytes      = $fixtureBytes
      deltaPayloadBytes    = $deltaBytes
      rowBytes             = $(if ($null -ne $fixtureBytes -and $null -ne $fixtureRows -and $fixtureRows -gt 0) { [long]($fixtureBytes / $fixtureRows) } else { $null })
      rowsMatch            = ($fixtureRows -eq [long]$Rows)
      bytesMatch           = ($fixtureBytes -eq $expectedBytes)
      # 报告的 `delta.payloadBytes` 必须与 SQL 直查完全一致（误差 0）。
      deltaMatch           = ($null -ne $deltaBytes -and [long]$deltaBytes -eq $expectedBytes)
    }
    if (-not ($fixture.verification.rowsMatch -and $fixture.verification.bytesMatch -and $fixture.verification.deltaMatch)) {
      Add-Warning $Warnings "fixture_verification_mismatch" "夹具行数或 payload 字节与预期不一致，请对照 verification 块排查。" $sourceRelativePath
    }
    $fixture.status = "ok"
  } catch {
    $fixture.status = "error"
    $fixture.message = (ConvertTo-SafeMessage $_.Exception.Message)
    $keepTempDir = $true
    Add-Warning $Warnings "fixture_failed" "夹具执行失败，已保留临时副本：$($_.Exception.Message)" $sourceRelativePath
  } finally {
    $stopwatch.Stop()
    $fixture.durationMilliseconds = $stopwatch.ElapsedMilliseconds
    if (-not $keepTempDir -and -not [string]::IsNullOrWhiteSpace([string]$fixture.tempDir)) {
      try {
        Remove-Item -LiteralPath $fixture.tempDir -Recurse -Force -ErrorAction Stop
        $fixture.tempDir = $null
      } catch {
        Add-Warning $Warnings "fixture_cleanup_failed" "临时副本清理失败，已保留路径：$($_.Exception.Message)" "fixture"
        $fixture.message = "临时副本清理失败，已保留路径以便排查。"
      }
    }
  }
  return $fixture
}

function New-RuntimeMetricsReport {
  param(
    [int[]]$Ids = @(),
    [string]$Dir = "",
    [int]$Samples = 1,
    [int]$Interval = 0,
    [int]$Depth = 3,
    [bool]$RunFixture = $false,
    [int]$FixtureRowCount = 10000,
    [bool]$IncludeTree = $false,
    [int]$MaxTreeMembers = 512
  )
  $warnings = New-Warnings
  $sampleList = [System.Collections.Generic.List[object]]::new()
  for ($index = 1; $index -le $Samples; $index++) {
    $sampleList.Add((Get-ProcessSample -Ids $Ids -Warnings $warnings -Index $index -IncludeTree:$IncludeTree -MaxTreeMembers $MaxTreeMembers))
    if ($index -lt $Samples -and $Interval -gt 0) { Start-Sleep -Milliseconds $Interval }
  }
# 单次采样不输出 summary：`-SampleCount 1` 的报告除 schemaVersion 外与 v2 键集合一致。
  $summary = if ($Samples -gt 1) { Get-SamplesSummary -Samples @($sampleList) -Ids $Ids -Interval $Interval } else { $null }
  $data = Get-DataMetrics -Dir $Dir -MaxDepth $Depth -Warnings $warnings
  # 配置先于事实：环境变量快照与库内事实分开取，避免把未启用的留存配置当成库属性。
  $retentionConfig = Get-RetentionConfig
  $retention = Get-RetentionMetrics -Data $data -Config $retentionConfig -Warnings $warnings
  # 夹具在临时副本上跑，不影响上面的真实测量值；未请求时显式输出 null，保持报告形状稳定。
  $fixture = if ($RunFixture) {
    Invoke-FixtureRun -Data $data -Rows $FixtureRowCount -Warnings $warnings
  } else {
    $null
  }

  $lastSample = if ($sampleList.Count -gt 0) { $sampleList[$sampleList.Count - 1] } else { $null }
  # 先落到变量：直接写 `processes = if (...) { @(...) }` 会被管道展开成单个对象。
  $processSnapshot = @(if ($null -ne $lastSample) { $lastSample.processes } else { @() })
  $report = [ordered]@{
    schemaVersion        = $MetricsSchemaVersion
    collectedAt          = (Format-IsoTimestamp ([datetimeoffset]::Now))
    host                 = [ordered]@{
      os             = [System.Runtime.InteropServices.RuntimeInformation]::OSDescription
      platform       = if ($IsWindows) { "windows" } elseif ($IsMacOS) { "macos" } else { "linux" }
      osArchitecture = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
      psVersion      = $PSVersionTable.PSVersion.ToString()
      psEdition      = [string]$PSVersionTable.PSEdition
    }
    sampleCount          = $Samples
    intervalMilliseconds = $Interval
    samples              = @($sampleList)
    # `processes` 恒等于最后一次采样，便于单次读取；观察波动请读 `samples`。
    processes            = $processSnapshot
    # v3：仅 `-SampleCount > 1` 时非 null；只是算术摘要，不是健康判定。
    summary              = $summary
    data                 = $data
    retention            = $retention
    fixture              = $fixture
    warnings             = @($warnings)
  }
  # 单次采样必须真正“不输出” summary（而不是输出 null）：v2 兼容靠键的缺席，不靠值为 null。
  if ($null -eq $summary) { $report.Remove("summary") }
  return $report
}

function Format-MetricsReport($Report) {
  $lines = [System.Collections.Generic.List[string]]::new()
  $lines.Add("运行时资源指标（只读采集；脚本不做判定、不做平滑）")
  $lines.Add(("采集时间：{0} | 采样 {1} 次 / 间隔 {2} ms" -f $Report.collectedAt, $Report.sampleCount, $Report.intervalMilliseconds))
  $lines.Add(("主机：{0} | PowerShell {1} ({2}) | {3}" -f `
        (Format-Value $Report.host.os), (Format-Value $Report.host.psVersion), `
        (Format-Value $Report.host.psEdition), (Format-Value $Report.host.osArchitecture)))
  $lines.Add("")

  $lines.Add("[进程]")
  if (@($Report.samples).Count -eq 0 -or @($Report.samples[0].processes).Count -eq 0) {
    $lines.Add("  （未指定 -ProcessId）")
  } else {
    $lines.Add(("  {0} {1,8} {2,-10} {3,-16} {4,10} {5,14} {6,14} {7,6} {8,6}  {9}" -f `
          "样本", "PID", "状态", "进程名", "工作集(B)", "峰值工作集(B)", "私有提交(B)", "句柄", "线程", "启动时间"))
    foreach ($sample in @($Report.samples)) {
      foreach ($process in @($sample.processes)) {
        $lines.Add(("  {0} {1,8} {2,-10} {3,-16} {4,10} {5,14} {6,14} {7,6} {8,6}  {9}" -f `
              (Format-Value $sample.index), (Format-Value $process.processId), (Format-Value $process.status), `
              (Format-Value $process.processName), (Format-Value $process.workingSetBytes), `
              (Format-Value $process.peakWorkingSetBytes), (Format-Value $process.privateMemorySizeBytes), `
              (Format-Value $process.handleCount), (Format-Value $process.threadCount), (Format-Value $process.startTime)))
      }
    }
  }
  $lines.Add("")

  # 进程树（v3）：只在 `-IncludeDescendants` 打开时出现；文本模式只列前 32 项，完整数据看 -Json。
  $treeBlocks = [System.Collections.Generic.List[object]]::new()
  foreach ($sample in @($Report.samples)) {
    foreach ($process in @($sample.processes)) {
      if ($null -eq $process -or -not ($process.Keys -contains "processTree")) { continue }
      if ($null -eq $process.processTree) { continue }
      $treeBlocks.Add([pscustomobject]@{ sample = $sample.index; tree = $process.processTree })
    }
  }
  if ($treeBlocks.Count -gt 0) {
    $lines.Add("[进程树]")
    $memberLimit = 32
    foreach ($block in $treeBlocks) {
      $tree = $block.tree
      $lines.Add(("  样本 {0} | 根 {1} {2} | 状态 {3} | 成员 {4} | maxDepth {5} | truncated {6} | provider {7}" -f `
            (Format-Value $block.sample), (Format-Value $tree.rootProcessId), (Format-Value $tree.rootProcessName), `
            (Format-Value $tree.status), (Format-Value $tree.memberCount), (Format-Value $tree.maxDepth), `
            (Format-Value $tree.truncated), (Format-Value $tree.provider)))
      $lines.Add(("    合计（仅可读成员）：workingSetBytes={0} privateMemorySizeBytes={1} handleCount={2} threadCount={3}" -f `
            (Format-Value $tree.totals.workingSetBytes), (Format-Value $tree.totals.privateMemorySizeBytes), `
            (Format-Value $tree.totals.handleCount), (Format-Value $tree.totals.threadCount)))
      if (-not [string]::IsNullOrWhiteSpace([string]$tree.degradedReason)) {
        $lines.Add(("    原因：{0}" -f $tree.degradedReason))
      }
      $allMembers = @($tree.members)
      foreach ($member in @($allMembers | Select-Object -First $memberLimit)) {
        $lines.Add(("    深度{0} PID {1} 父 {2} {3} 工作集={4} 私有={5} 句柄={6} 线程={7} 身份校验={8}" -f `
              (Format-Value $member.depth), (Format-Value $member.pid), (Format-Value $member.parentPid), `
              (Format-Value $member.name), (Format-Value $member.workingSetBytes), (Format-Value $member.privateMemorySizeBytes), `
              (Format-Value $member.handleCount), (Format-Value $member.threadCount), (Format-Value $member.identityVerified)))
      }
      if ($allMembers.Count -gt $memberLimit) {
        $lines.Add(("    （成员 {0} 项，仅列出前 {1} 项；完整数据请用 -Json）" -f $allMembers.Count, $memberLimit))
      }
    }
    $lines.Add("")
  }

  # 采样摘要（v3）：只是算术，不是健康判定；缺测值不参与统计。
  $summary = $Report.summary
  if ($null -ne $summary) {
    $lines.Add("[采样摘要]（同名指标跨采样的 min/max/mean/delta；只做算术，不做健康判定）")
    $lines.Add(("  采样 {0} 次 / 间隔 {1} ms | arithmeticOnly={2}" -f `
          (Format-Value $summary.sampleCount), (Format-Value $summary.intervalMilliseconds), (Format-Value $summary.arithmeticOnly)))
    foreach ($processSummary in @($summary.processes)) {
      $lines.Add(("  PID {0} | 样本状态：{1}" -f (Format-Value $processSummary.processId),
          (@($processSummary.sampleStatuses) -join ',')))
      foreach ($metric in $SummaryMetrics) {
        $stats = $processSummary.metrics[$metric]
        $lines.Add(("    {0}: min={1} max={2} mean={3} delta={4} n={5} missing={6}" -f $metric, `
              (Format-Value $stats.min), (Format-Value $stats.max), (Format-Value $stats.meanText), `
              (Format-Value $stats.delta), (Format-Value $stats.observations), (Format-Value $stats.missing)))
      }
      $treeTotals = $processSummary.processTreeTotals
      if ($null -ne $treeTotals) {
        foreach ($metric in $SummaryMetrics) {
          $stats = $treeTotals.metrics[$metric]
          $lines.Add(("    processTree.totals.{0}: min={1} max={2} mean={3} delta={4} n={5} missing={6}" -f $metric, `
                (Format-Value $stats.min), (Format-Value $stats.max), (Format-Value $stats.meanText), `
                (Format-Value $stats.delta), (Format-Value $stats.observations), (Format-Value $stats.missing)))
        }
        $lines.Add(("    进程树成员数：min={0} max={1} mean={2} | 状态：{3}" -f `
              (Format-Value $treeTotals.memberCount.min), (Format-Value $treeTotals.memberCount.max), `
              (Format-Value $treeTotals.memberCount.meanText), (@($treeTotals.statuses) -join ',')))
      }
    }
    $lines.Add("")
  }

  $data = $Report.data
  $lines.Add("[数据目录]")
  if (-not $data.requested) {
    $lines.Add("  （未指定 -DataDir）")
  } elseif (-not $data.exists) {
    $lines.Add(("  {0} -> 不存在或不可访问" -f (Format-Value $data.dir)))
  } else {
    $lines.Add(("  {0}" -f (Format-Value $data.resolvedDir)))
    $lines.Add(("  sqlite3：{0} {1} | 文件 {2} 个（db={3} B, wal={4} B, shm={5} B）" -f `
          (Format-Value $data.sqlite), (Format-Value $data.sqliteVersion), `
          (Format-Value $data.totals.fileCount), (Format-Value $data.totals.dbBytes), `
          (Format-Value $data.totals.walBytes), (Format-Value $data.totals.shmBytes)))
    $lines.Add("")
    $lines.Add("  文件（kind | lengthBytes | relativePath）：")
    if (@($data.files).Count -eq 0) {
      $lines.Add("    （无匹配文件）")
    } else {
      foreach ($file in @($data.files)) {
        $lines.Add(("    {0,-4} {1,14}  {2}" -f $file.kind, (Format-Value $file.lengthBytes), $file.relativePath))
      }
    }
    $lines.Add("")
    $lines.Add("  数据库（pageBytes = pageSize*pageCount；freelistBytes 是其中可回收部分）：")
    if (@($data.databases).Count -eq 0) {
      $lines.Add("    （无 *.db / *.sqlite / *.sqlite3）")
    } else {
      foreach ($database in @($data.databases)) {
        $eventLogText = if ($database.eventLog -is [string]) {
          $database.eventLog
        } elseif ($null -eq $database.eventLog) {
          "-"
        } else {
          "status=$(Format-Value $database.eventLog.status) rowCount=$(Format-Value $database.eventLog.rowCount) oldestSeq=$(Format-Value $database.eventLog.oldestSeq) maxSeq=$(Format-Value $database.eventLog.maxSeq) payloadBytes=$(Format-Value $database.eventLog.payloadBytes)"
        }
        $metaText = if ($null -ne $database.meta -and $database.meta -isnot [string]) {
          "status=$(Format-Value $database.meta.status) headSeq=$(Format-Value $database.meta.headSeq) prunedThrough=$(Format-Value $database.meta.prunedThrough)"
        } else {
          "-"
        }
        $lines.Add(("    {0}" -f $database.relativePath))
        $lines.Add(("      status={0} lengthBytes={1} walBytes={2} shmBytes={3}" -f `
              (Format-Value $database.status), (Format-Value $database.lengthBytes), `
              (Format-Value $database.walBytes), (Format-Value $database.shmBytes)))
        $lines.Add(("      pageSize={0} pageCount={1} pageBytes={2} freelistCount={3} freelistBytes={4}" -f `
              (Format-Value $database.pageSize), (Format-Value $database.pageCount), (Format-Value $database.pageBytes), `
              (Format-Value $database.freelistCount), (Format-Value $database.freelistBytes)))
        $lines.Add(("      journalMode={0} autoVacuum={1} ({2}) eventLog={3}" -f `
              (Format-Value $database.journalMode), (Format-Value $database.autoVacuum), `
              (Format-Value $database.autoVacuumMode), $eventLogText))
        $lines.Add(("      meta: {0}" -f $metaText))
        if (-not [string]::IsNullOrWhiteSpace([string]$database.message)) {
          $lines.Add(("      message={0}" -f $database.message))
        }
      }
    }
  }
  $lines.Add("")

  # 事件留存：配置（环境变量/缺省）与事实（库内双序号 + 现存范围 + payload 字节）同行展示，
  # 便于把“预算”和“当前占用”直接对齐；脚本不做任何判定。
  $retention = $Report.retention
  $lines.Add("[事件留存]")
  if ($null -eq $retention) {
    $lines.Add("  （报告未包含 retention 块）")
  } else {
    $retentionSource = if ([string]::IsNullOrWhiteSpace([string]$retention.source)) {
      "（未找到 $PrimaryDatabaseName；事实保持 0/null）"
    } else {
      [string]$retention.source
    }
    $envOverrides = @($retention.envOverrides)
    $lines.Add(("  来源：{0} | 环境覆盖：{1}" -f $retentionSource, $(if ($envOverrides.Count -eq 0) { "无（全部为 store.rs 缺省值）" } else { $envOverrides -join ', ' })))
    $lines.Add(("  enabled={0} maxRows={1} maxBytes={2} minAgeSecs={3} vacuum={4}" -f `
          (Format-Value $retention.enabled), (Format-Value $retention.maxRows), `
          (Format-Value $retention.maxBytes), (Format-Value $retention.minAgeSecs), `
          (Format-Value $retention.vacuum)))
    $lines.Add(("  headSeq={0} prunedThrough={1} eventRows={2} payloadBytes={3} oldestSeq={4} newestSeq={5}" -f `
          (Format-Value $retention.headSeq), (Format-Value $retention.prunedThrough), `
          (Format-Value $retention.eventRows), (Format-Value $retention.payloadBytes), `
          (Format-Value $retention.oldestSeq), (Format-Value $retention.newestSeq)))
  }
  $lines.Add("")

  # 夹具：固定负载实测，不复刻 Rust 裁剪算法；只在临时副本上写入。
  $fixture = $Report.fixture
  $lines.Add("[夹具]")
  if ($null -eq $fixture) {
    $lines.Add("  （未指定 -Fixture）")
  } else {
    $fixtureSource = if ([string]::IsNullOrWhiteSpace([string]$fixture.sourceRelativePath)) { "-" } else { [string]$fixture.sourceRelativePath }
    $lines.Add(("  状态={0} 来源={1} 行数={2}/{3} 负载={4} B/行 事务={5} 新建event_log={6} 耗时={7} ms" -f `
          (Format-Value $fixture.status), $fixtureSource, (Format-Value $fixture.rowsInserted), `
          (Format-Value $fixture.rowsRequested), (Format-Value $fixture.payloadBytesPerRow), `
          (Format-Value $fixture.transaction), (Format-Value $fixture.createdEventLog), `
          (Format-Value $fixture.durationMilliseconds)))
    if ($null -ne $fixture.before) {
      $lines.Add(("  插入前：pageCount={0} freelistCount={1} payloadBytes={2} eventRows={3}" -f `
            (Format-Value $fixture.before.pageCount), (Format-Value $fixture.before.freelistCount), `
            (Format-Value $fixture.before.payloadBytes), (Format-Value $fixture.before.eventRows)))
    }
    if ($null -ne $fixture.after) {
      $lines.Add(("  插入后：pageCount={0} freelistCount={1} payloadBytes={2} eventRows={3}" -f `
            (Format-Value $fixture.after.pageCount), (Format-Value $fixture.after.freelistCount), `
            (Format-Value $fixture.after.payloadBytes), (Format-Value $fixture.after.eventRows)))
    }
    if ($null -ne $fixture.delta) {
      $lines.Add(("  差值：pageCount={0} freelistCount={1} payloadBytes={2} eventRows={3}" -f `
            (Format-Value $fixture.delta.pageCount), (Format-Value $fixture.delta.freelistCount), `
            (Format-Value $fixture.delta.payloadBytes), (Format-Value $fixture.delta.eventRows)))
    }
    if ($null -ne $fixture.verification) {
      $lines.Add(("  对账：expected={0} sql={1} delta={2} 单行字节={3} rowsMatch={4} bytesMatch={5} deltaMatch={6}" -f `
            (Format-Value $fixture.verification.expectedPayloadBytes), (Format-Value $fixture.verification.sqlPayloadBytes), `
            (Format-Value $fixture.verification.deltaPayloadBytes), (Format-Value $fixture.verification.rowBytes), `
            (Format-Value $fixture.verification.rowsMatch), (Format-Value $fixture.verification.bytesMatch), `
            (Format-Value $fixture.verification.deltaMatch)))
    }
    if (-not [string]::IsNullOrWhiteSpace([string]$fixture.message)) {
      $lines.Add(("  message={0}" -f $fixture.message))
    }
    if (-not [string]::IsNullOrWhiteSpace([string]$fixture.tempDir)) {
      $lines.Add(("  保留副本（排查用，贴报告前请脱敏）：{0}" -f $fixture.tempDir))
    }
  }
  $lines.Add("")

  $lines.Add(("[警告] {0} 条" -f @($Report.warnings).Count))
  foreach ($warning in @($Report.warnings)) {
    $lines.Add(("  {0} | {1} | {2}" -f (Format-Value $warning.code), (Format-Value $warning.target), (Format-Value $warning.message)))
  }
  return ($lines -join [Environment]::NewLine)
}

function Add-SelfTestCheck {
  param(
    $Checks,
    [string]$Name,
    [bool]$Ok,
    [string]$Detail = ""
  )
  $Checks.Add([ordered]@{ name = $Name; ok = $Ok; detail = (ConvertTo-SafeMessage $Detail) })
}

# 自检只写系统临时目录，并在 finally 中清理；断言覆盖空目录、仅 -wal 目录、
# 含 event_log 的小库、缺 event_log 分支、进程侧、JSON 往返与相对路径纪律。
function Invoke-SelfTest {
  $checks = [System.Collections.Generic.List[object]]::new()
  $tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("soxu-runtime-metrics-selftest-" + [guid]::NewGuid().ToString("N"))
  $sqliteExe = Resolve-SqliteCommand
  Write-Host "==> 自检：sqlite3 = $(if ($null -eq $sqliteExe) { 'unavailable' } else { Get-SqliteVersion $sqliteExe })" -ForegroundColor Cyan

  try {
    $emptyDir = Join-Path $tempRoot "empty"
    $walOnlyDir = Join-Path $tempRoot "wal-only"
    $eventsDir = Join-Path $tempRoot "with-events"
    $plainDir = Join-Path $tempRoot "without-events"
    foreach ($directory in @($emptyDir, $walOnlyDir, $eventsDir, $plainDir)) {
      New-Item -ItemType Directory -Path $directory -Force | Out-Null
    }
    # 仅 -wal：没有同名主库，用于验证侧文件枚举与 orphan 提示。
    [System.IO.File]::WriteAllText((Join-Path $walOnlyDir "app.db-wal"), ("WAL-FIXTURE-" * 8))

    $sqliteFixturesOk = $true
    if ($null -ne $sqliteExe) {
      $eventsSql = "CREATE TABLE event_log (seq INTEGER PRIMARY KEY AUTOINCREMENT, protocol_version INTEGER NOT NULL, timestamp TEXT NOT NULL, payload_json TEXT NOT NULL);" +
      "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);" +
      "INSERT INTO meta (key, value) VALUES ('event_head_seq', '2');" +
      "INSERT INTO event_log (protocol_version, timestamp, payload_json) VALUES (1, '2026-01-01T00:00:00Z', '{}'), (1, '2026-01-02T00:00:00Z', '{}');"
      $createEvents = Invoke-CapturedTool -FilePath $sqliteExe -Arguments @((Join-Path $eventsDir "app.db"), $eventsSql)
      $plainSql = "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL); INSERT INTO meta (key, value) VALUES ('schema_version', '1');"
      $createPlain = Invoke-CapturedTool -FilePath $sqliteExe -Arguments @((Join-Path $plainDir "app.db"), $plainSql)
      if ($createEvents.exitCode -ne 0 -or $createPlain.exitCode -ne 0) {
        $sqliteFixturesOk = $false
        Add-Warning (New-Warnings) "selftest_fixture_failed" "无法创建 SQLite 自检夹具。" "selftest"
      }
    } else {
      # 无 sqlite3：只验证文件枚举路径，元数据相关断言分派到 degraded 分支。
      [System.IO.File]::WriteAllText((Join-Path $plainDir "app.db"), "not-a-sqlite-database")
    }

    $warnings = New-Warnings
    $emptyMetrics = Get-DataMetrics -Dir $emptyDir -MaxDepth 3 -Warnings $warnings
    $walMetrics = Get-DataMetrics -Dir $walOnlyDir -MaxDepth 3 -Warnings $warnings
    $eventsMetrics = Get-DataMetrics -Dir $eventsDir -MaxDepth 3 -Warnings $warnings
    $plainMetrics = Get-DataMetrics -Dir $plainDir -MaxDepth 3 -Warnings $warnings

    Add-SelfTestCheck $checks "empty-dir" `
      ($emptyMetrics.exists -and @($emptyMetrics.files).Count -eq 0 -and @($emptyMetrics.databases).Count -eq 0) `
      ("files={0} databases={1}" -f @($emptyMetrics.files).Count, @($emptyMetrics.databases).Count)

    $walFilePath = (Join-Path $walOnlyDir "app.db-wal").Replace($tempRoot, "<temp>")
    Add-SelfTestCheck $checks "wal-only-enumerated" `
      (@($walMetrics.files).Count -eq 1 -and @($walMetrics.files)[0].kind -eq "wal" -and @($walMetrics.databases).Count -eq 0) `
      ("files={0} kind={1} databases={2} path={3}" -f @($walMetrics.files).Count, `
        $(if (@($walMetrics.files).Count -gt 0) { @($walMetrics.files)[0].kind } else { "-" }), `
        @($walMetrics.databases).Count, $walFilePath)
    $orphanWarning = @($warnings | Where-Object { $_.code -eq "orphan_sidecar" })
    Add-SelfTestCheck $checks "wal-only-orphan-warning" ($orphanWarning.Count -ge 1) `
      ("orphan_sidecar={0}" -f $orphanWarning.Count)

    if ($null -ne $sqliteExe -and $sqliteFixturesOk) {
      $eventsDb = @($eventsMetrics.databases)[0]
      $eventLog = $eventsDb.eventLog
      Add-SelfTestCheck $checks "event-log-rowcount" `
        ($eventsDb.status -eq "ok" -and $null -ne $eventLog -and $eventLog -isnot [string] -and $eventLog.rowCount -eq 2) `
        ("status={0} rowCount={1}" -f $eventsDb.status, $(if ($eventLog -is [string]) { $eventLog } else { $eventLog.rowCount }))
      Add-SelfTestCheck $checks "event-log-maxseq" `
        ($null -ne $eventLog -and $eventLog -isnot [string] -and $eventLog.maxSeq -eq 2) `
        ("maxSeq={0}" -f $(if ($eventLog -is [string]) { $eventLog } else { $eventLog.maxSeq }))
      Add-SelfTestCheck $checks "pragma-metadata" `
        ($eventsDb.pageSize -gt 0 -and $eventsDb.pageCount -gt 0 -and $eventsDb.journalMode -ne $null -and $null -ne $eventsDb.autoVacuum -and $null -ne $eventsDb.autoVacuumMode) `
        ("pageSize={0} pageCount={1} journalMode={2} autoVacuum={3}" -f `
          $eventsDb.pageSize, $eventsDb.pageCount, $eventsDb.journalMode, $eventsDb.autoVacuumMode)
      Add-SelfTestCheck $checks "page-bytes-consistent" `
        ($eventsDb.pageBytes -eq ($eventsDb.pageSize * $eventsDb.pageCount) -and `
          $eventsDb.freelistBytes -eq ($eventsDb.pageSize * $eventsDb.freelistCount)) `
        ("pageBytes={0} freelistBytes={1}" -f $eventsDb.pageBytes, $eventsDb.freelistBytes)

      $plainDb = @($plainMetrics.databases)[0]
      Add-SelfTestCheck $checks "event-log-absent" `
        ($plainDb.status -eq "ok" -and $plainDb.eventLog -is [string] -and $plainDb.eventLog -eq "absent") `
        ("status={0} eventLog={1}" -f $plainDb.status, $(if ($plainDb.eventLog -is [string]) { $plainDb.eventLog } else { "object" }))

      # 双序号：键存在取原值，缺键返回 null（旧库形态），不能报错也不能编 0。
      Add-SelfTestCheck $checks "meta-head-present" `
        ($eventsDb.meta.status -eq "present" -and $eventsDb.meta.headSeq -eq 2) `
        ("status={0} headSeq={1}" -f $eventsDb.meta.status, (Format-Value $eventsDb.meta.headSeq))
      Add-SelfTestCheck $checks "meta-pruned-missing-null" `
        ($eventsDb.meta.status -eq "present" -and $null -eq $eventsDb.meta.prunedThrough) `
        ("prunedThrough={0}" -f $(if ($null -eq $eventsDb.meta.prunedThrough) { "null" } else { $eventsDb.meta.prunedThrough }))
      Add-SelfTestCheck $checks "meta-keys-absent-null" `
        ($plainDb.meta.status -eq "present" -and $null -eq $plainDb.meta.headSeq -and $null -eq $plainDb.meta.prunedThrough) `
        ("status={0} headSeq={1}" -f $plainDb.meta.status, $(if ($null -eq $plainDb.meta.headSeq) { "null" } else { $plainDb.meta.headSeq }))

      # payload 字节 = CAST(... AS BLOB) 后的真实 UTF-8 字节，不是字符数。
      Add-SelfTestCheck $checks "event-log-bytes" `
        ($eventLog -isnot [string] -and $eventLog.payloadBytes -eq 4 -and $eventLog.oldestSeq -eq 1) `
        ("payloadBytes={0} oldestSeq={1}" -f $(if ($eventLog -is [string]) { "-" } else { $eventLog.payloadBytes }), `
          $(if ($eventLog -is [string]) { "-" } else { $eventLog.oldestSeq }))

      $defaultConfig = Get-RetentionConfig
      $retentionEvents = Get-RetentionMetrics -Data $eventsMetrics -Config $defaultConfig -Warnings (New-Warnings)
      Add-SelfTestCheck $checks "retention-events" `
        ($retentionEvents.source -eq "app.db" -and $retentionEvents.eventRows -eq 2 -and $retentionEvents.payloadBytes -eq 4 -and
          $retentionEvents.oldestSeq -eq 1 -and $retentionEvents.newestSeq -eq 2 -and $retentionEvents.headSeq -eq 2 -and
          $null -eq $retentionEvents.prunedThrough) `
        ("source={0} rows={1} payloadBytes={2} oldest={3} newest={4} head={5} pruned={6}" -f `
          (Format-Value $retentionEvents.source), $retentionEvents.eventRows, $retentionEvents.payloadBytes, `
          $retentionEvents.oldestSeq, $retentionEvents.newestSeq, (Format-Value $retentionEvents.headSeq), `
          $(if ($null -eq $retentionEvents.prunedThrough) { "null" } else { $retentionEvents.prunedThrough }))

      # 夹具：源库字节必须零变化，副本对账误差必须为 0，临时目录必须被清理。
      $sourceDbPath = Join-Path $eventsDir "app.db"
      $sourceHashBefore = (Get-FileHash -LiteralPath $sourceDbPath -Algorithm SHA256).Hash
      $fixtureRun = Invoke-FixtureRun -Data $eventsMetrics -Rows 200 -Warnings (New-Warnings)
      $sourceHashAfter = (Get-FileHash -LiteralPath $sourceDbPath -Algorithm SHA256).Hash
      $fixtureVerify = $fixtureRun.verification
      Add-SelfTestCheck $checks "fixture-copy-run" `
        ($fixtureRun.status -eq "ok" -and $fixtureRun.rowsInserted -eq 200 -and $null -ne $fixtureVerify -and
          $fixtureVerify.rowsMatch -and $fixtureVerify.bytesMatch -and $fixtureVerify.deltaMatch -and
          [long]$fixtureVerify.rowBytes -eq $FixturePayloadBytes -and [string]::IsNullOrWhiteSpace([string]$fixtureRun.tempDir)) `
        ("status={0} rows={1} sqlBytes={2} deltaBytes={3} rowBytes={4} tempDirCleaned={5}" -f `
          (Format-Value $fixtureRun.status), (Format-Value $fixtureRun.rowsInserted), `
          (Format-Value $fixtureVerify.sqlPayloadBytes), (Format-Value $fixtureVerify.deltaPayloadBytes), `
          (Format-Value $fixtureVerify.rowBytes), [string]::IsNullOrWhiteSpace([string]$fixtureRun.tempDir))
      Add-SelfTestCheck $checks "fixture-source-untouched" ($sourceHashBefore -eq $sourceHashAfter) `
        ("sha256={0}" -f $sourceHashAfter.Substring(0, 12))
    } else {
      Add-SelfTestCheck $checks "sqlite-unavailable" ($plainMetrics.sqlite -eq "unavailable" -and @($plainMetrics.files).Count -eq 1) `
        ("sqlite={0} files={1}" -f $plainMetrics.sqlite, @($plainMetrics.files).Count)
    }

    $defaultConfig = Get-RetentionConfig
    $retentionEmpty = Get-RetentionMetrics -Data $emptyMetrics -Config $defaultConfig -Warnings (New-Warnings)
    Add-SelfTestCheck $checks "retention-empty-dir" `
      ($null -eq $retentionEmpty.source -and $retentionEmpty.eventRows -eq 0 -and $retentionEmpty.payloadBytes -eq 0 -and
        $null -eq $retentionEmpty.oldestSeq -and $null -eq $retentionEmpty.newestSeq -and
        $null -eq $retentionEmpty.headSeq -and $null -eq $retentionEmpty.prunedThrough) `
      ("source={0} rows={1} payloadBytes={2} head={3}" -f (Format-Value $retentionEmpty.source), `
        $retentionEmpty.eventRows, $retentionEmpty.payloadBytes, (Format-Value $retentionEmpty.headSeq))

    # 环境变量推断：只在本进程临时设值，finally 里原样还原（无值 = 删除变量）。
    $envNames = @($EventRetentionEnv, $EventMaxRowsEnv, $EventMinAgeEnv, $EventMaxBytesEnv, $EventVacuumEnv)
    $envBackup = @{}
    foreach ($name in $envNames) { $envBackup[$name] = [Environment]::GetEnvironmentVariable($name) }
    try {
      $env:SOXU_EVENT_RETENTION = "off"
      $env:SOXU_EVENT_MAX_ROWS = "7"
      $env:SOXU_EVENT_MIN_AGE_SECS = "not-a-number"
      $env:SOXU_EVENT_MAX_BYTES = "0"
      $env:SOXU_EVENT_VACUUM = "on"
      $overridden = Get-RetentionConfig
      Add-SelfTestCheck $checks "retention-env-overrides" `
        ((-not $overridden.enabled) -and $overridden.maxRows -eq 7 -and $overridden.maxBytes -eq 0 -and
          $overridden.minAgeSecs -eq $DefaultEventMinAgeSecs -and $overridden.vacuum -and
          @($overridden.envOverrides).Count -eq 4) `
        ("enabled={0} maxRows={1} maxBytes={2} minAgeSecs={3} vacuum={4} overrides={5}" -f `
          $overridden.enabled, $overridden.maxRows, $overridden.maxBytes, $overridden.minAgeSecs,
          $overridden.vacuum, (@($overridden.envOverrides) -join ','))
    } finally {
      foreach ($name in $envNames) {
        [Environment]::SetEnvironmentVariable($name, $envBackup[$name])
      }
    }

    $selfSample = Get-ProcessSample -Ids @($PID) -Warnings (New-Warnings) -Index 1
    $selfEntry = @($selfSample.processes)[0]
    Add-SelfTestCheck $checks "process-current" `
      ($selfEntry.status -eq "running" -and $selfEntry.workingSetBytes -gt 0 -and $selfEntry.threadCount -gt 0) `
      ("status={0} workingSetBytes={1} threads={2}" -f $selfEntry.status, $selfEntry.workingSetBytes, $selfEntry.threadCount)

    $missingWarnings = New-Warnings
    $missingSample = Get-ProcessSample -Ids @(999999) -Warnings $missingWarnings -Index 1
    $missingMetrics = Get-DataMetrics -Dir (Join-Path $tempRoot "does-not-exist") -MaxDepth 3 -Warnings $missingWarnings
    Add-SelfTestCheck $checks "missing-targets-structured" `
      (@($missingSample.processes)[0].status -eq "exited" -and -not $missingMetrics.exists -and @($missingWarnings).Count -ge 2) `
      ("processStatus={0} dirExists={1} warnings={2}" -f @($missingSample.processes)[0].status, $missingMetrics.exists, @($missingWarnings).Count)

    # ---- v3：进程树与采样摘要 ----
    # v2 兼容：不传 -IncludeDescendants 时不得出现 processTree / summary，原有字段必须仍在且非空。
    $compatSample = Get-ProcessSample -Ids @($PID) -Warnings (New-Warnings) -Index 1
    $compatEntry = @($compatSample.processes)[0]
    $compatKeys = @($compatEntry.Keys)
    Add-SelfTestCheck $checks "tree-off-v2-compatible" `
      ((-not ($compatKeys -contains "processTree")) -and $compatEntry.status -eq "running" -and
        $null -ne $compatEntry.workingSetBytes -and $null -ne $compatEntry.peakWorkingSetBytes -and
        $null -ne $compatEntry.privateMemorySizeBytes -and $null -ne $compatEntry.handleCount -and
        $null -ne $compatEntry.threadCount -and $null -ne $compatEntry.startTime) `
      ("keys={0}" -f ($compatKeys -join ','))

    $singleReport = New-RuntimeMetricsReport -Ids @($PID) -Dir "" -Samples 1 -Interval 0 -Depth 3
    Add-SelfTestCheck $checks "summary-absent-on-single-sample" `
      ((-not ($singleReport.Keys -contains "summary")) -and ($singleReport.Keys -contains "processes")) `
      ("keys={0}" -f (@($singleReport.Keys) -join ','))

    $multiReport = New-RuntimeMetricsReport -Ids @($PID) -Dir "" -Samples 3 -Interval 0 -Depth 3
    $multiSummary = $multiReport.summary
    $multiStats = $null
    if ($null -ne $multiSummary -and @($multiSummary.processes).Count -eq 1) {
      $multiStats = @($multiSummary.processes)[0].metrics["workingSetBytes"]
    }
    Add-SelfTestCheck $checks "summary-arithmetic" `
      ($null -ne $multiSummary -and $null -ne $multiStats -and $multiStats.observations -eq 3 -and
        $multiStats.min -le $multiStats.max -and $multiStats.delta -eq ($multiStats.max - $multiStats.min) -and
        $multiStats.mean -ge $multiStats.min -and $multiStats.mean -le $multiStats.max -and
        [string]$multiStats.meanText -match '^\d+(\.\d{1,3})?$' -and
        $null -eq @($multiSummary.processes)[0].processTreeTotals) `
      ("summaries={0} min={1} max={2} mean={3} delta={4} missing={5}" -f `
        $(if ($null -eq $multiSummary) { "0" } else { @($multiSummary.processes).Count }), `
        (Format-Value $multiStats.min), (Format-Value $multiStats.max), (Format-Value $multiStats.meanText), `
        (Format-Value $multiStats.delta), (Format-Value $multiStats.missing))

    # PID 0/1 不得被当成树根：必须结构化退化，而不是编造一棵树。
    $invalidRoot = Get-ProcessSample -Ids @(1) -Warnings (New-Warnings) -Index 1 -IncludeTree
    $invalidTree = @($invalidRoot.processes)[0].processTree
    Add-SelfTestCheck $checks "tree-invalid-root" `
      ($null -ne $invalidTree -and $invalidTree.status -eq "degraded" -and $invalidTree.degradedReason -eq "invalid_root_pid" -and
        [int]$invalidTree.memberCount -eq 0) `
      ("status={0} reason={1} members={2}" -f (Format-Value $invalidTree.status), `
        (Format-Value $invalidTree.degradedReason), (Format-Value $invalidTree.memberCount))

    # 夹具：父进程 + 2 个子进程的短生命周期树。脚本只写 $env:TEMP，finally 里整树杀掉并逐个复核。
    $pwshExe = $null
    try { $pwshExe = (Get-Process -Id $PID).Path } catch { $pwshExe = $null }
    $treeScript = Join-Path $tempRoot "tree-fixture.ps1"
    $treeFixtureText = @'
param([string]$PwshPath, [string]$Mode = "parent")
if ($Mode -eq "sleep") { Start-Sleep -Seconds 60; exit 0 }
$children = @()
foreach ($index in 1..2) {
  $psi = [System.Diagnostics.ProcessStartInfo]::new()
  $psi.FileName = $PwshPath
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  [void]$psi.ArgumentList.Add("-NoProfile")
  [void]$psi.ArgumentList.Add("-File")
  [void]$psi.ArgumentList.Add($PSCommandPath)
  [void]$psi.ArgumentList.Add($PwshPath)
  [void]$psi.ArgumentList.Add("sleep")
  $children += [System.Diagnostics.Process]::Start($psi)
}
Start-Sleep -Seconds 60
foreach ($child in $children) { try { $child.Dispose() } catch { } }
'@
    $fixtureRoot = $null
    $treeBlock = $null
    $memberPids = @()
    $treeWarnings = New-Warnings
    try {
      if ([string]::IsNullOrWhiteSpace([string]$pwshExe)) {
        Add-SelfTestCheck $checks "tree-fixture-discovery" $false "无法解析当前 pwsh 可执行路径，进程树夹具未执行。"
      } else {
        [System.IO.File]::WriteAllText($treeScript, $treeFixtureText, (New-Object System.Text.UTF8Encoding($false)))
        $fixtureRoot = Start-DetachedProcess -FilePath $pwshExe -Arguments @("-NoProfile", "-File", $treeScript, $pwshExe, "parent")
        $deadline = [datetime]::UtcNow.AddSeconds(20)
        while ([datetime]::UtcNow -lt $deadline) {
          Start-Sleep -Milliseconds 250
          $treeProbe = Get-ProcessSample -Ids @($fixtureRoot.Id) -Warnings $treeWarnings -Index 1 -IncludeTree -MaxTreeMembers 64
          $probeTree = @($treeProbe.processes)[0].processTree
          if ($null -eq $probeTree) { continue }
          if ([int]$probeTree.memberCount -ge 3) { $treeBlock = $probeTree; break }
          if (@("degraded", "root-exited") -contains [string]$probeTree.status) { $treeBlock = $probeTree; break }
        }
        if ($null -ne $treeBlock) { $memberPids = @(@($treeBlock.members) | ForEach-Object { [int]$_.pid }) }
        $rootMember = if ($null -ne $treeBlock -and @($treeBlock.members).Count -gt 0) { @($treeBlock.members)[0] } else { $null }
        Add-SelfTestCheck $checks "tree-fixture-discovery" `
          ($null -ne $treeBlock -and [int]$treeBlock.memberCount -ge 3 -and [int]$treeBlock.maxDepth -ge 1 -and
            $null -ne $treeBlock.totals.workingSetBytes -and [long]$treeBlock.totals.workingSetBytes -gt 0 -and
            $null -ne $treeBlock.totals.threadCount -and $null -ne $rootMember -and [int]$rootMember.depth -eq 0 -and
            [bool]$rootMember.identityVerified) `
          ("status={0} members={1} maxDepth={2} totals.workingSetBytes={3} totals.threadCount={4} warnings={5}" -f `
            (Format-Value $treeBlock.status), (Format-Value $treeBlock.memberCount), (Format-Value $treeBlock.maxDepth), `
            (Format-Value $treeBlock.totals.workingSetBytes), (Format-Value $treeBlock.totals.threadCount), @($treeWarnings).Count)
      }
    } finally {
      # 整树杀掉，再逐个复核：自检不允许留下任何夹具进程。
      if ($null -ne $fixtureRoot) {
        try { if (-not $fixtureRoot.HasExited) { $fixtureRoot.Kill($true) } } catch {
          try { if (-not $fixtureRoot.HasExited) { $fixtureRoot.Kill() } } catch { }
        }
        try { [void]$fixtureRoot.WaitForExit(5000) } catch { }
        try { $fixtureRoot.Dispose() } catch { }
      }
      $lingering = [System.Collections.Generic.List[int]]::new()
      foreach ($memberPidValue in @($memberPids)) {
        if ($null -ne (Get-Process -Id $memberPidValue -ErrorAction SilentlyContinue)) {
          # 树杀未覆盖时逐个兵处理；PID 在该毫秒级窗口内被复用的情况可忽略。
          try { Stop-Process -Id $memberPidValue -Force -ErrorAction Stop } catch { }
          Start-Sleep -Milliseconds 200
        }
        if ($null -ne (Get-Process -Id $memberPidValue -ErrorAction SilentlyContinue)) { $lingering.Add($memberPidValue) }
      }
      Add-SelfTestCheck $checks "tree-fixture-cleanup" ($lingering.Count -eq 0) `
        ("成员={0} 残留={1}" -f @($memberPids).Count, (@($lingering) -join ','))
    }

    # 隐私纪律：所有文件条目必须是相对路径，不得带盘符、UNC 或前导分隔符。
    $absoluteLeaks = @(@($eventsMetrics.files) + @($walMetrics.files) | Where-Object {
        $_.relativePath -match '^(?:[a-zA-Z]:|/|\\\\)' -or $_.relativePath.Contains($tempRoot)
      })
    Add-SelfTestCheck $checks "relative-paths" ($absoluteLeaks.Count -eq 0) `
      ("offenders={0}" -f $absoluteLeaks.Count)

    $probeFixture = ($null -ne $sqliteExe -and $sqliteFixturesOk)
    $probeReport = New-RuntimeMetricsReport -Ids @($PID) -Dir $eventsDir -Samples 1 -Interval 0 -Depth 3 -RunFixture $probeFixture -FixtureRowCount 50 -IncludeTree $true -MaxTreeMembers 64
    $jsonText = $probeReport | ConvertTo-Json -Depth 10
    $parsed = $jsonText | ConvertFrom-Json
    $roundTripOk = $parsed.schemaVersion -eq $MetricsSchemaVersion -and
    @($parsed.processes).Count -eq 1 -and
    @($parsed.samples).Count -eq 1 -and
    $parsed.data.exists -and
    $parsed.PSObject.Properties.Name -contains "warnings" -and
    $parsed.PSObject.Properties.Name -contains "retention" -and
    $parsed.PSObject.Properties.Name -contains "fixture" -and
    (-not ($parsed.PSObject.Properties.Name -contains "summary")) -and
    (@($parsed.processes)[0].PSObject.Properties.Name -contains "processTree") -and
    [int](@($parsed.processes)[0].processTree.memberCount) -ge 1 -and
    $parsed.retention.eventRows -eq 2 -and
    $parsed.retention.payloadBytes -eq 4 -and
    (-not $probeFixture -or ($parsed.fixture.status -eq "ok" -and $parsed.fixture.rowsInserted -eq 50))
    Add-SelfTestCheck $checks "json-roundtrip" $roundTripOk `
      ("bytes={0} processes={1} samples={2} retentionRows={3} fixture={4} treeMembers={5}" -f `
        $jsonText.Length, @($parsed.processes).Count, @($parsed.samples).Count, `
        $parsed.retention.eventRows, (Format-Value $parsed.fixture.status), `
        (Format-Value @($parsed.processes)[0].processTree.memberCount))

    # 树 + 摘要的 JSON 往返：两次采样打开树，必须同时出现 processTree 和 summary.processTreeTotals。
    $treeSummaryReport = New-RuntimeMetricsReport -Ids @($PID) -Dir "" -Samples 2 -Interval 0 -Depth 3 -IncludeTree $true -MaxTreeMembers 64
    $treeSummaryParsed = ($treeSummaryReport | ConvertTo-Json -Depth 10) | ConvertFrom-Json
    $treeSummaryProcess = @($treeSummaryParsed.summary.processes)[0]
    $treeSummaryTotals = $treeSummaryProcess.processTreeTotals
    Add-SelfTestCheck $checks "tree-summary-json-roundtrip" `
      ($null -ne $treeSummaryParsed.summary -and $treeSummaryParsed.summary.sampleCount -eq 2 -and
        $treeSummaryParsed.summary.arithmeticOnly -and $null -ne $treeSummaryTotals -and
        $null -ne $treeSummaryTotals.metrics.workingSetBytes -and $null -ne $treeSummaryTotals.memberCount.max -and
        [int]$treeSummaryTotals.memberCount.max -ge 1 -and $null -ne $treeSummaryProcess.metrics.workingSetBytes.mean) `
      ("samples={0} treeMemberMax={1} treeStatuses={2}" -f `
        (Format-Value $treeSummaryParsed.summary.sampleCount), (Format-Value $treeSummaryTotals.memberCount.max), `
        (@($treeSummaryTotals.statuses) -join ','))
  } finally {
    if (Test-Path -LiteralPath $tempRoot) {
      try { Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction Stop } catch {
        Write-Warning "临时目录清理失败：$(ConvertTo-SafeMessage $_.Exception.Message)"
      }
    }
  }

  $failed = @($checks | Where-Object { -not $_.ok })
  Write-Host ""
  foreach ($check in $checks) {
    $status = if ($check.ok) { "[ok]  " } else { "[fail]" }
    $color = if ($check.ok) { "DarkGray" } else { "Red" }
    Write-Host ("  {0} {1,-30} {2}" -f $status, $check.name, $check.detail) -ForegroundColor $color
  }
  Write-Host ""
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

$report = New-RuntimeMetricsReport -Ids $ProcessId -Dir $DataDir -Samples $SampleCount -Interval $IntervalMilliseconds -Depth $MaxDepth -RunFixture ([bool]$Fixture) -FixtureRowCount $FixtureRows -IncludeTree ([bool]$IncludeDescendants) -MaxTreeMembers $MaxTreeMembers

if ($Json) {
  # 深度 10：summary → processes → metrics → min/max/mean，以及 processTree → members → 字段都能完整序列化。
  $report | ConvertTo-Json -Depth 10
} else {
  Write-Output (Format-MetricsReport $report)
}

# 退出码只表达「有没有采到可用测量值」，退化细节一律走 warnings，避免调用方把
# 「进程已退出」误判成脚本故障。
$resolvedProcesses = @(@($report.processes) | Where-Object { $_.status -eq "running" })
$requestedTargets = (@($ProcessId).Count -gt 0) -or $report.data.requested
$dataUsable = $report.data.exists
if ($requestedTargets -and $resolvedProcesses.Count -eq 0 -and -not $dataUsable) {
  exit 3
}
exit 0
