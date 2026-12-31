//! 基于 SQLite WAL 模式的守护进程本地持久化存储与单调游标事件日志。

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use soxu_core::{DraftSaveOutcome, sort_quick_chats_by_attention, sort_workspaces_by_attention};
use soxu_protocol::{
    ApprovalItemSnapshot, DaemonEvent, DraftSnapshot, EventEnvelope, PROTOCOL_VERSION,
    PairedDeviceSummary, ProjectSummary, QuickChatSummary, SessionSummary, SoxuPreferences,
    StateSnapshot, TurnLifecycleState, TurnMessageSnapshot, WorkspaceSummary,
};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[cfg(test)]
mod registry_tx_tests;

/// 事件日志「日志头」持久键：写入时单调推进，**永不因删行回退**（即 `H`）。
pub const EVENT_HEAD_SEQ_KEY: &str = "event_head_seq";
/// 事件日志「已裁剪到」持久键（即 `P`）：该序号及之前的行已被（或正被）删除。
pub const EVENT_PRUNED_THROUGH_KEY: &str = "event_pruned_through";

/// payload 真实 UTF-8 字节数的 SQL 表达式。
///
/// SQLite 的 `LENGTH(text)` 返回的是**字符数**：多字节 UTF-8 会被少算（中文差 3 倍），
/// 而字节预算必须按真实字节计，否则实际占用可达预算的数倍。因此统一先
/// `CAST(... AS BLOB)` 再取 `LENGTH`，诊断与裁剪两侧共用本表达式，口径不会漂移。
const PAYLOAD_BYTES_SQL: &str = "LENGTH(CAST(payload_json AS BLOB))";

/// 留存开关：`off`/`0`/`false`/`no`/`disabled` 关闭，缺省开启。
pub const EVENT_RETENTION_ENV: &str = "SOXU_EVENT_RETENTION";
/// 行数上限覆盖（缺省 [`DEFAULT_EVENT_MAX_ROWS`]；`0` 表示不保留任何行）。
pub const EVENT_MAX_ROWS_ENV: &str = "SOXU_EVENT_MAX_ROWS";
/// 最短保留时长覆盖，单位秒（缺省 [`DEFAULT_EVENT_MIN_AGE_SECS`]）。
pub const EVENT_MIN_AGE_ENV: &str = "SOXU_EVENT_MIN_AGE_SECS";
/// payload 字节预算覆盖，单位字节（缺省 [`DEFAULT_EVENT_MAX_BYTES`]；`0` 表示关闭字节上限）。
pub const EVENT_MAX_BYTES_ENV: &str = "SOXU_EVENT_MAX_BYTES";
/// 磁盘回收开关：`on`/`1`/`true`/`yes`/`enabled` 显式开启强制回收（每次删行后执行），
/// `off`/`0`/`false`/`no`/`disabled` 显式关闭（含自动阈值回收）；缺省按阈值自动受控回收。
pub const EVENT_VACUUM_ENV: &str = "SOXU_EVENT_VACUUM";
/// 周期维护间隔覆盖，单位秒（缺省 [`DEFAULT_EVENT_RETENTION_INTERVAL_SECS`]）。
pub const EVENT_RETENTION_INTERVAL_ENV: &str = "SOXU_EVENT_RETENTION_INTERVAL_SECS";

/// 默认行数上限：约 5 万行，配合 16 KiB 的 PTY 输出行仍可控。
pub const DEFAULT_EVENT_MAX_ROWS: u64 = 50_000;
/// 默认最短保留时长：7 天。
pub const DEFAULT_EVENT_MIN_AGE_SECS: u64 = 7 * 24 * 60 * 60;
/// 默认 payload 字节预算：1 GiB。
///
/// 行数上限与最短保留时长都是「先拥堵、后治理」的松约束：一条 1 MiB/s 的刷屏 PTY 在
/// 7 天保留期内就能把库推高到数百 GB，而 50 000 行的行数上限要等 7 天后才会生效。
/// 字节预算才是磁盘增长的**硬上限**。
pub const DEFAULT_EVENT_MAX_BYTES: u64 = 1024 * 1024 * 1024;
/// 默认维护间隔：5 分钟。
pub const DEFAULT_EVENT_RETENTION_INTERVAL_SECS: u64 = 300;
/// 单批删除行数上限：批间让出运行时与连接锁，避免一次裁剪长时间挡住事件追加。
pub const DEFAULT_EVENT_PRUNE_BATCH_ROWS: u32 = 5_000;
/// 自动 `VACUUM` 缺省阈值：空闲页占全部页数的百分比（≥ 25% 才考虑回收）。
pub const DEFAULT_EVENT_VACUUM_MIN_FREELIST_PERCENT: u64 = 25;
/// 自动 `VACUUM` 缺省阈值：可回收空闲页字节（≥ 4 MiB 才考虑回收）。
pub const DEFAULT_EVENT_VACUUM_MIN_RECLAIMABLE_BYTES: u64 = 4 * 1024 * 1024;
/// 自动 `VACUUM` 缺省冷却时长：两次成功回收之间至少间隔 30 分钟。
pub const DEFAULT_EVENT_VACUUM_COOLDOWN_SECS: u64 = 30 * 60;

/// 事件日志留存配置。
///
/// 全部字段显式可注入（[`RetentionConfig::from_env`] 只负责把环境变量翻译成它），
/// 因此集成测试无需改动进程级环境变量即可覆盖关闭/激进裁剪等场景。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionConfig {
    /// 是否启用留存（关闭后不删历史、不回填双序号、不自动 `VACUUM`）。
    pub enabled: bool,
    /// 行数上限；`0` 表示不保留任何行（仅在同时满足最短保留时长时才真正删空）。
    pub max_rows: u64,
    /// payload 字节预算；`0` 表示关闭字节上限。
    ///
    /// 它与 [`Self::max_rows`] / [`Self::min_age`] 的「交集」语义不同：字节预算是
    /// **独立**上界，允许突破最短保留时长去删年轻行（见
    /// [`SqliteStore::plan_retention`]）。
    pub max_bytes: u64,
    /// 最短保留时长：早于该时长的行才允许被**行数上限**裁剪，年轻行不会被行数挤掉。
    ///
    /// 它不是绝对硬下限：`max_bytes` 预算允许突破它（见 [`SqliteStore::plan_retention`]）。
    pub min_age: Duration,
    /// 单批删除行数。
    pub batch_rows: u32,
    /// 显式强制磁盘回收开关（`SOXU_EVENT_VACUUM=on`）：维护窗口本轮删除过行就执行
    /// `VACUUM` + `wal_checkpoint(TRUNCATE)`，忽略空闲页阈值与冷却。
    pub vacuum: bool,
    /// 自动阈值磁盘回收开关：缺省开启，`SOXU_EVENT_VACUUM=off` 显式关闭。
    ///
    /// 仅当空闲页占比达到 [`Self::vacuum_min_freelist_percent`]、可回收字节达到
    /// [`Self::vacuum_min_reclaimable_bytes`]，且距上次成功回收超过
    /// [`Self::vacuum_cooldown`] 时才在维护窗口执行一次受控回收。
    pub auto_vacuum: bool,
    /// 自动回收所需的最低空闲页占比（百分比；`0` 表示只按字节阈值判定）。
    pub vacuum_min_freelist_percent: u64,
    /// 自动回收所需的最低可回收空闲页字节数。
    pub vacuum_min_reclaimable_bytes: u64,
    /// 两次自动回收之间的最小冷却时长。
    pub vacuum_cooldown: Duration,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_rows: DEFAULT_EVENT_MAX_ROWS,
            max_bytes: DEFAULT_EVENT_MAX_BYTES,
            min_age: Duration::from_secs(DEFAULT_EVENT_MIN_AGE_SECS),
            batch_rows: DEFAULT_EVENT_PRUNE_BATCH_ROWS,
            vacuum: false,
            auto_vacuum: true,
            vacuum_min_freelist_percent: DEFAULT_EVENT_VACUUM_MIN_FREELIST_PERCENT,
            vacuum_min_reclaimable_bytes: DEFAULT_EVENT_VACUUM_MIN_RECLAIMABLE_BYTES,
            vacuum_cooldown: Duration::from_secs(DEFAULT_EVENT_VACUUM_COOLDOWN_SECS),
        }
    }
}

impl RetentionConfig {
    /// 从进程环境变量构造配置。
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// 从任意键值来源构造配置：`from_env` 与解析测试共用同一套判定，避免为测试
    /// 改写进程级环境变量而污染并发用例。
    #[must_use]
    pub fn from_lookup(read: impl Fn(&str) -> Option<String>) -> Self {
        let mut config = Self::default();
        if let Some(raw) = read(EVENT_RETENTION_ENV) {
            config.enabled = !is_disabled_token(&raw);
        }
        if let Some(rows) = read(EVENT_MAX_ROWS_ENV).and_then(|raw| raw.trim().parse::<u64>().ok())
        {
            config.max_rows = rows;
        }
        if let Some(secs) = read(EVENT_MIN_AGE_ENV).and_then(|raw| raw.trim().parse::<u64>().ok()) {
            config.min_age = Duration::from_secs(secs);
        }
        if let Some(bytes) =
            read(EVENT_MAX_BYTES_ENV).and_then(|raw| raw.trim().parse::<u64>().ok())
        {
            config.max_bytes = bytes;
        }
        if let Some(raw) = read(EVENT_VACUUM_ENV) {
            if is_enabled_token(&raw) {
                config.vacuum = true;
                config.auto_vacuum = true;
            } else if is_disabled_token(&raw) {
                config.vacuum = false;
                config.auto_vacuum = false;
            }
        }
        config
    }
}

fn is_disabled_token(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "off" | "0" | "false" | "no" | "disabled"
    )
}

fn is_enabled_token(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "on" | "1" | "true" | "yes" | "enabled"
    )
}

/// 事件日志留存诊断快照（只读、无副作用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionState {
    /// 留存是否启用。
    pub enabled: bool,
    /// 行数上限。
    pub max_rows: u64,
    /// payload 字节预算（`0` 表示关闭字节上限）。
    pub max_bytes: u64,
    /// 最短保留时长（秒）。
    pub min_age_secs: u64,
    /// 磁盘回收开关。
    pub vacuum: bool,
    /// 日志头 `H`：单调递增，不因删行回退。
    pub head_seq: u64,
    /// 已裁剪到 `P`。
    pub pruned_through: u64,
    /// 当前最小现存序号；空日志为 `None`。
    pub oldest_seq: Option<u64>,
    /// 当前事件行数。
    pub row_count: u64,
    /// 当前 payload 总字节（真实 UTF-8 字节数，与字节预算同一口径）。
    pub payload_bytes: u64,
}

/// 单页追平读取结果：事件与裁剪边界事实。
///
/// `earliest_seq` 与 `clamped_from` 由同一次加锁查询给出，避免调用方二次猜测。
#[derive(Debug, Clone, PartialEq)]
pub struct EventsPage {
    /// 本次返回的事件（按 `seq` 升序）。
    pub events: Vec<EventEnvelope<DaemonEvent>>,
    /// 当前可返回的最早序号；空日志为 `head_seq + 1`。
    pub earliest_seq: u64,
    /// 请求游标被钳制时返回原请求值；未钳制为 `None`。
    pub clamped_from: Option<u64>,
}

impl EventsPage {
    /// 便捷布尔，**严格等价** `clamped_from.is_some()`。
    pub fn truncated(&self) -> bool {
        self.clamped_from.is_some()
    }
}

/// SQLite 页级存储统计，用于区分「行已删」与「磁盘已归还」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageStats {
    /// `PRAGMA page_count`。
    pub page_count: u64,
    /// `PRAGMA freelist_count`。
    pub freelist_count: u64,
    /// `PRAGMA page_size`。
    pub page_size: u64,
}

impl StorageStats {
    /// 主库文件当前分配字节（`page_count * page_size`）。
    #[must_use]
    pub fn allocated_bytes(&self) -> u64 {
        self.page_count.saturating_mul(self.page_size)
    }

    /// 空闲页可复用字节（`freelist_count * page_size`）：删行后仍在文件内。
    #[must_use]
    pub fn reclaimable_bytes(&self) -> u64 {
        self.freelist_count.saturating_mul(self.page_size)
    }
}

/// 自动回收阈值判定：空闲页占比与可回收字节必须同时达到配置下限。
fn auto_vacuum_threshold_met(stats: &StorageStats, config: &RetentionConfig) -> bool {
    if stats.freelist_count == 0 {
        return false;
    }
    if stats.reclaimable_bytes() < config.vacuum_min_reclaimable_bytes {
        return false;
    }
    if config.vacuum_min_freelist_percent == 0 {
        return true;
    }
    // 整数交叉相乘避免浮点误差：freelist / page_count >= percent / 100。
    stats.freelist_count.saturating_mul(100)
        >= stats
            .page_count
            .saturating_mul(config.vacuum_min_freelist_percent)
}

/// 线程安全的 SQLite 本地持久化层。
pub struct SqliteStore {
    conn: Mutex<Connection>,
    retention: RetentionConfig,
    /// 最近一次成功执行 `VACUUM` 的时刻（进程内单调时钟），用于自动回收的冷却节流。
    last_vacuum: Mutex<Option<Instant>>,
}

impl SqliteStore {
    /// 打开指定路径的持久化数据库文件（自动创建父目录并开启 WAL）。
    pub fn open(db_path: &Path) -> Result<Self> {
        Self::open_with_retention(db_path, RetentionConfig::from_env())
    }

    /// 按显式留存配置打开数据库文件（集成测试与嵌入式宿主专用）。
    pub fn open_with_retention(db_path: &Path, retention: RetentionConfig) -> Result<Self> {
        if let Some(parent) = db_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("创建数据库目录失败: {}", parent.display()))?;
        }
        let conn = Connection::open(db_path)
            .with_context(|| format!("打开 SQLite 数据库失败: {}", db_path.display()))?;
        Self::init_with_conn(conn, retention)
    }

    /// 打开内存数据库（用于隔离单元与集成测试）。
    pub fn open_in_memory() -> Result<Self> {
        Self::open_in_memory_with_retention(RetentionConfig::from_env())
    }

    /// 按显式留存配置打开内存数据库。
    pub fn open_in_memory_with_retention(retention: RetentionConfig) -> Result<Self> {
        let conn = Connection::open_in_memory().context("打开内存 SQLite 失败")?;
        Self::init_with_conn(conn, retention)
    }

    fn init_with_conn(conn: Connection, retention: RetentionConfig) -> Result<Self> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            -- 并发写入（多客户端同时打开/移除工作区）不得直接报 SQLITE_BUSY：
            -- 写事务用 IMMEDIATE 抢锁，抢不到时按此处超时排队。
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS projects (
                id TEXT PRIMARY KEY,
                updated_at TEXT NOT NULL,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS workspaces (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS quick_chats (
                id TEXT PRIMARY KEY,
                updated_at TEXT NOT NULL,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                target_kind TEXT NOT NULL,
                target_id TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                turn_index INTEGER NOT NULL,
                created_at TEXT NOT NULL,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS drafts (
                session_id TEXT PRIMARY KEY,
                generation INTEGER NOT NULL,
                updated_at TEXT NOT NULL,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS approvals (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                created_at TEXT NOT NULL,
                resolved INTEGER NOT NULL,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS preferences (
                singleton_id INTEGER PRIMARY KEY CHECK (singleton_id = 1),
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS paired_devices (
                device_id TEXT PRIMARY KEY,
                token_sha256 TEXT NOT NULL UNIQUE,
                last_seen_at TEXT NOT NULL,
                revoked INTEGER NOT NULL,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS event_log (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                protocol_version INTEGER NOT NULL,
                timestamp TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );

            -- 原生历史恢复/分叉的内部绑定；只存 SQLite，绝不进入协议快照或事件。
            CREATE TABLE IF NOT EXISTS native_bindings (
                session_id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );
            ",
        )
        .context("初始化 SQLite 表结构失败")?;

        // 老库升级：首次启用留存时把 `head_seq` 回填为 `MAX(seq)`，使 `latest_seq`
        // 与升级前完全一致（不跳变）。关闭留存时不做任何回填与写入。
        ensure_event_sequence_state(&conn, &retention)?;

        Ok(Self {
            conn: Mutex::new(conn),
            retention,
            last_vacuum: Mutex::new(None),
        })
    }

    /// 当前生效的留存配置。
    #[must_use]
    pub fn retention_config(&self) -> RetentionConfig {
        self.retention
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| anyhow::anyhow!("SQLite 连接锁已被污染"))
    }

    /// 读取或初始化并持久化当前守护进程的稳定指纹。
    pub fn get_or_create_daemon_fingerprint(&self) -> Result<String> {
        let conn = self.lock_conn()?;
        if let Some(existing) = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'daemon_fingerprint'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(existing);
        }

        let created = format!("soxu-fp-{}", Uuid::new_v4().simple());
        conn.execute(
            "INSERT INTO meta (key, value) VALUES ('daemon_fingerprint', ?1)",
            params![created],
        )?;
        Ok(created)
    }

    /// 给注册表操作提供一个串行写事务。业务拒绝与 SQLite 错误均回滚。
    pub(crate) fn registry_transaction<T, E>(
        &self,
        operation: impl FnOnce(&Connection) -> std::result::Result<T, E>,
        map_error: impl Fn(anyhow::Error) -> E,
    ) -> std::result::Result<T, E> {
        let mut conn = self.lock_conn().map_err(&map_error)?;
        let transaction = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| map_error(error.into()))?;
        let value = operation(&transaction)?;
        transaction
            .commit()
            .map_err(|error| map_error(error.into()))?;
        Ok(value)
    }

    pub fn upsert_project(&self, project: &ProjectSummary) -> Result<()> {
        Self::write_project(&*self.lock_conn()?, project)
    }

    pub(crate) fn write_project(conn: &Connection, project: &ProjectSummary) -> Result<()> {
        let json = serde_json::to_string(project)?;
        conn.execute(
            "INSERT INTO projects (id, updated_at, json) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at, json = excluded.json",
            params![project.project_id, Utc::now().to_rfc3339(), json],
        )?;
        Ok(())
    }

    pub fn get_project(&self, project_id: &str) -> Result<Option<ProjectSummary>> {
        Self::read_project(&*self.lock_conn()?, project_id)
    }

    pub(crate) fn read_project(
        conn: &Connection,
        project_id: &str,
    ) -> Result<Option<ProjectSummary>> {
        let raw = conn
            .query_row(
                "SELECT json FROM projects WHERE id = ?1",
                params![project_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        raw.map(|json| serde_json::from_str(&json).map_err(anyhow::Error::from))
            .transpose()
    }

    pub fn upsert_workspace(&self, workspace: &WorkspaceSummary) -> Result<()> {
        Self::write_workspace(&*self.lock_conn()?, workspace)
    }

    pub(crate) fn write_workspace(conn: &Connection, workspace: &WorkspaceSummary) -> Result<()> {
        let json = serde_json::to_string(workspace)?;
        conn.execute(
            "INSERT INTO workspaces (id, project_id, updated_at, json) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, updated_at = excluded.updated_at, json = excluded.json",
            params![
                workspace.workspace_id,
                workspace.project_id,
                workspace.updated_at.to_rfc3339(),
                json
            ],
        )?;
        Ok(())
    }

    pub fn get_workspace(&self, workspace_id: &str) -> Result<Option<WorkspaceSummary>> {
        Self::read_workspace(&*self.lock_conn()?, workspace_id)
    }

    pub(crate) fn read_workspace(
        conn: &Connection,
        workspace_id: &str,
    ) -> Result<Option<WorkspaceSummary>> {
        let raw = conn
            .query_row(
                "SELECT json FROM workspaces WHERE id = ?1",
                params![workspace_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub(crate) fn registry_projects(conn: &Connection) -> Result<Vec<ProjectSummary>> {
        load_table_json(
            conn,
            "SELECT json FROM projects WHERE id LIKE 'project:%' ORDER BY id",
        )
    }

    pub(crate) fn workspaces_for_project(
        conn: &Connection,
        project_id: &str,
    ) -> Result<Vec<WorkspaceSummary>> {
        let mut statement = conn.prepare("SELECT json FROM workspaces WHERE project_id = ?1")?;
        let rows = statement.query_map(params![project_id], |row| row.get::<_, String>(0))?;
        let mut workspaces = Vec::new();
        for row in rows {
            workspaces.push(serde_json::from_str(&row?)?);
        }
        Ok(workspaces)
    }

    /// 删除工作区行；返回是否真的删掉了一行（`false` 即不存在）。
    pub(crate) fn delete_workspace(conn: &Connection, workspace_id: &str) -> Result<bool> {
        let affected = conn.execute(
            "DELETE FROM workspaces WHERE id = ?1",
            params![workspace_id],
        )?;
        Ok(affected > 0)
    }

    /// 仅在同一事务内确认没有剩余工作区后删除项目。
    pub(crate) fn delete_empty_project(conn: &Connection, project_id: &str) -> Result<()> {
        conn.execute(
            "DELETE FROM projects WHERE id = ?1
             AND NOT EXISTS (SELECT 1 FROM workspaces WHERE project_id = ?1)",
            params![project_id],
        )?;
        Ok(())
    }

    /// 工作区是否还有**进行中**的会话。
    ///
    /// 只统计未归档且未到终态（`Idle`）的会话：会话记录本身不删除（保留审计），
    /// 若把已归档 / 已结束的会话也算成阻断，则建过会话的工作区就会永久无法移除。
    pub(crate) fn workspace_has_sessions(conn: &Connection, workspace_id: &str) -> Result<bool> {
        let mut statement = conn.prepare(
            "SELECT json FROM sessions WHERE target_kind = 'workspace' AND target_id = ?1",
        )?;
        let rows = statement.query_map(params![workspace_id], |row| row.get::<_, String>(0))?;
        for raw in rows {
            let session: SessionSummary = serde_json::from_str(&raw?)?;
            if session.archived || session.lifecycle == TurnLifecycleState::Idle {
                continue;
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub fn upsert_quick_chat(&self, chat: &QuickChatSummary) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(chat)?;
        conn.execute(
            "INSERT INTO quick_chats (id, updated_at, json) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at, json = excluded.json",
            params![chat.chat_id, chat.updated_at.to_rfc3339(), json],
        )?;
        Ok(())
    }

    pub fn get_quick_chat(&self, chat_id: &str) -> Result<Option<QuickChatSummary>> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT json FROM quick_chats WHERE id = ?1",
                params![chat_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn upsert_session(&self, session: &SessionSummary) -> Result<()> {
        let conn = self.lock_conn()?;
        Self::write_session(&conn, session)
    }

    fn write_session(conn: &Connection, session: &SessionSummary) -> Result<()> {
        let (target_kind, target_id) = match &session.target {
            soxu_protocol::SessionTarget::Workspace { workspace_id } => {
                ("workspace", workspace_id.as_str())
            }
            soxu_protocol::SessionTarget::QuickChat { chat_id } => ("quick_chat", chat_id.as_str()),
        };
        let json = serde_json::to_string(session)?;
        conn.execute(
            "INSERT INTO sessions (id, target_kind, target_id, updated_at, json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
               target_kind = excluded.target_kind,
               target_id = excluded.target_id,
               updated_at = excluded.updated_at,
               json = excluded.json",
            params![
                session.session_id,
                target_kind,
                target_id,
                session.updated_at.to_rfc3339(),
                json
            ],
        )?;
        Ok(())
    }

    pub fn get_session(&self, session_id: &str) -> Result<Option<SessionSummary>> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT json FROM sessions WHERE id = ?1",
                params![session_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn upsert_message(&self, msg: &TurnMessageSnapshot) -> Result<()> {
        let conn = self.lock_conn()?;
        Self::write_message(&conn, msg)
    }

    fn write_message(conn: &Connection, msg: &TurnMessageSnapshot) -> Result<()> {
        let json = serde_json::to_string(msg)?;
        conn.execute(
            "INSERT INTO messages (id, session_id, turn_index, created_at, json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
               turn_index = excluded.turn_index,
               json = excluded.json",
            params![
                msg.message_id,
                msg.session_id,
                i64::from(msg.turn_index),
                msg.created_at.to_rfc3339(),
                json
            ],
        )?;
        Ok(())
    }

    pub(crate) fn begin_native_turn(
        &self,
        session: &SessionSummary,
        user: &TurnMessageSnapshot,
        assistant: &TurnMessageSnapshot,
    ) -> Result<()> {
        let mut conn = self.lock_conn()?;
        let transaction = conn.transaction()?;
        Self::write_session(&transaction, session)?;
        Self::write_message(&transaction, user)?;
        Self::write_message(&transaction, assistant)?;
        transaction.commit()?;
        Ok(())
    }

    /// 在同一事务内写入原生历史动作产生的会话、可选快速对话与内部绑定。
    pub(crate) fn create_native_history_session(
        &self,
        session: &SessionSummary,
        binding_json: &str,
        quick_chat: Option<&QuickChatSummary>,
    ) -> Result<()> {
        let mut conn = self.lock_conn()?;
        let transaction = conn.transaction()?;
        if let Some(chat) = quick_chat {
            let json = serde_json::to_string(chat)?;
            transaction.execute(
                "INSERT INTO quick_chats (id, updated_at, json) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at, json = excluded.json",
                params![chat.chat_id, chat.updated_at.to_rfc3339(), json],
            )?;
        }
        Self::write_session(&transaction, session)?;
        transaction.execute(
            "INSERT INTO native_bindings (session_id, json) VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET json = excluded.json",
            params![session.session_id, binding_json],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// 读写内部原生续接/分叉绑定（仅 SQLite 内部使用，绝不投影到线缆）。
    pub(crate) fn write_native_binding(&self, session_id: &str, binding_json: &str) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO native_bindings (session_id, json) VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET json = excluded.json",
            params![session_id, binding_json],
        )?;
        Ok(())
    }

    pub(crate) fn read_native_binding(&self, session_id: &str) -> Result<Option<String>> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT json FROM native_bindings WHERE session_id = ?1",
            params![session_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(Into::into)
    }

    pub(crate) fn interrupted_native_sessions(&self) -> Result<Vec<SessionSummary>> {
        let conn = self.lock_conn()?;
        load_table_json(
            &conn,
            "SELECT json FROM sessions
             WHERE json_extract(json, '$.agent_id') IN
                ('codex', 'pi', 'claude', 'qwen', 'copilot', 'opencode', 'agy', 'antigravity')
               AND (
                   json_extract(json, '$.permission') = 'read-only'
                   OR (json_extract(json, '$.agent_id') IN ('codex', 'claude')
                       AND json_extract(json, '$.permission') = 'auto-edit')
                   OR (json_extract(json, '$.agent_id') = 'claude'
                       AND json_extract(json, '$.permission') = 'plan')
               )
               AND json_extract(json, '$.lifecycle') = 'running'",
        )
    }

    pub fn list_session_messages(&self, session_id: &str) -> Result<Vec<TurnMessageSnapshot>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT json FROM messages WHERE session_id = ?1 ORDER BY turn_index ASC, created_at ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for item in rows {
            out.push(serde_json::from_str(&item?)?);
        }
        Ok(out)
    }

    pub fn next_turn_index(&self, session_id: &str) -> Result<u32> {
        let conn = self.lock_conn()?;
        let max_turn: Option<i64> = conn.query_row(
            "SELECT MAX(turn_index) FROM messages WHERE session_id = ?1",
            params![session_id],
            |row| row.get(0),
        )?;
        Ok(max_turn.map_or(1, |v| u32::try_from(v.saturating_add(1)).unwrap_or(1)))
    }

    /// 持久化校验并写入草稿，防止过期代次覆盖磁盘记录。
    pub fn save_draft_if_newer(&self, draft: &DraftSnapshot) -> Result<DraftSaveOutcome> {
        let conn = self.lock_conn()?;
        let existing_gen: Option<i64> = conn
            .query_row(
                "SELECT generation FROM drafts WHERE session_id = ?1",
                params![draft.session_id],
                |row| row.get(0),
            )
            .optional()?;

        if let Some(prev) = existing_gen {
            let prev_u64 = u64::try_from(prev).unwrap_or(0);
            if draft.generation <= prev_u64 {
                return Ok(DraftSaveOutcome::RejectedStale {
                    current_generation: prev_u64,
                });
            }
        }

        let json = serde_json::to_string(draft)?;
        let gen_i64 = i64::try_from(draft.generation).unwrap_or(i64::MAX);
        conn.execute(
            "INSERT INTO drafts (session_id, generation, updated_at, json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(session_id) DO UPDATE SET
               generation = excluded.generation,
               updated_at = excluded.updated_at,
               json = excluded.json",
            params![
                draft.session_id,
                gen_i64,
                draft.updated_at.to_rfc3339(),
                json
            ],
        )?;
        Ok(DraftSaveOutcome::Accepted(draft.clone()))
    }

    pub fn get_draft(&self, session_id: &str) -> Result<Option<DraftSnapshot>> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT json FROM drafts WHERE session_id = ?1",
                params![session_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn upsert_approval(&self, approval: &ApprovalItemSnapshot) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(approval)?;
        let resolved = i32::from(approval.audit.is_some());
        conn.execute(
            "INSERT INTO approvals (id, session_id, created_at, resolved, json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
               resolved = excluded.resolved,
               json = excluded.json",
            params![
                approval.approval_id,
                approval.session_id,
                approval.created_at.to_rfc3339(),
                resolved,
                json
            ],
        )?;
        Ok(())
    }

    pub fn get_approval(&self, approval_id: &str) -> Result<Option<ApprovalItemSnapshot>> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT json FROM approvals WHERE id = ?1",
                params![approval_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    /// 在调用方持有的写事务内合并并持久化偏好，防止旧客户端漏字段清空快捷键。
    pub(crate) fn write_preferences(
        conn: &Connection,
        mut prefs: SoxuPreferences,
    ) -> Result<SoxuPreferences> {
        if prefs.keybindings.is_none() {
            prefs.keybindings = Self::read_preferences(conn)?.keybindings;
        }
        let json = serde_json::to_string(&prefs)?;
        conn.execute(
            "INSERT INTO preferences (singleton_id, json) VALUES (1, ?1)
             ON CONFLICT(singleton_id) DO UPDATE SET json = excluded.json",
            params![json],
        )?;
        Ok(prefs)
    }

    pub fn load_preferences(&self) -> Result<SoxuPreferences> {
        Self::read_preferences(&*self.lock_conn()?)
    }

    fn read_preferences(conn: &Connection) -> Result<SoxuPreferences> {
        let raw = conn
            .query_row(
                "SELECT json FROM preferences WHERE singleton_id = 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(serde_json::from_str(&s)?),
            None => Ok(SoxuPreferences::default()),
        }
    }

    pub fn save_paired_device(
        &self,
        device: &PairedDeviceSummary,
        token_sha256: &str,
    ) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(device)?;
        let revoked = i32::from(device.revoked);
        conn.execute(
            "INSERT INTO paired_devices (device_id, token_sha256, last_seen_at, revoked, json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(device_id) DO UPDATE SET
               token_sha256 = excluded.token_sha256,
               last_seen_at = excluded.last_seen_at,
               revoked = excluded.revoked,
               json = excluded.json",
            params![
                device.device_id,
                token_sha256,
                device.last_seen_at.to_rfc3339(),
                revoked,
                json
            ],
        )?;
        Ok(())
    }

    pub fn find_device_by_token_hash(
        &self,
        token_sha256: &str,
    ) -> Result<Option<PairedDeviceSummary>> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT json FROM paired_devices WHERE token_sha256 = ?1",
                params![token_sha256],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn get_device(&self, device_id: &str) -> Result<Option<PairedDeviceSummary>> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT json FROM paired_devices WHERE device_id = ?1",
                params![device_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn touch_device_seen(
        &self,
        device_id: &str,
        seen_at: DateTime<Utc>,
        online: bool,
    ) -> Result<Option<PairedDeviceSummary>> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT json FROM paired_devices WHERE device_id = ?1",
                params![device_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(s) = raw else {
            return Ok(None);
        };
        let mut device: PairedDeviceSummary = serde_json::from_str(&s)?;
        device.last_seen_at = seen_at;
        device.online = online;
        let updated_json = serde_json::to_string(&device)?;
        conn.execute(
            "UPDATE paired_devices SET last_seen_at = ?2, json = ?3 WHERE device_id = ?1",
            params![device_id, seen_at.to_rfc3339(), updated_json],
        )?;
        Ok(Some(device))
    }

    pub fn revoke_device(&self, device_id: &str) -> Result<Option<PairedDeviceSummary>> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT json FROM paired_devices WHERE device_id = ?1",
                params![device_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(s) = raw else {
            return Ok(None);
        };
        let mut device: PairedDeviceSummary = serde_json::from_str(&s)?;
        device.revoked = true;
        device.online = false;
        let updated_json = serde_json::to_string(&device)?;
        conn.execute(
            "UPDATE paired_devices SET revoked = 1, json = ?2 WHERE device_id = ?1",
            params![device_id, updated_json],
        )?;
        Ok(Some(device))
    }

    /// 原子追加事件日志并分配严格单调递增 `seq`。
    pub fn append_event(&self, event: &DaemonEvent) -> Result<EventEnvelope<DaemonEvent>> {
        let mut conn = self.lock_conn()?;
        let transaction = conn.transaction()?;
        let envelope = Self::write_event(&transaction, event)?;
        transaction.commit()?;
        Ok(envelope)
    }

    pub(crate) fn write_event(
        conn: &Connection,
        event: &DaemonEvent,
    ) -> Result<EventEnvelope<DaemonEvent>> {
        let timestamp = Utc::now();
        let payload_json = serde_json::to_string(event)?;
        conn.execute(
            "INSERT INTO event_log (protocol_version, timestamp, payload_json) VALUES (?1, ?2, ?3)",
            params![
                i64::from(PROTOCOL_VERSION),
                timestamp.to_rfc3339(),
                payload_json
            ],
        )?;
        let seq_i64 = conn.last_insert_rowid();
        // 日志头随插入单调推进；键不存在（留存关闭或尚未回填）时绝不创建，
        // 使关闭状态下的库与升级前逐字节等价。
        conn.execute(
            "UPDATE meta SET value = ?1 WHERE key = ?2 AND CAST(value AS INTEGER) < ?1",
            params![seq_i64, EVENT_HEAD_SEQ_KEY],
        )?;
        let seq = u64::try_from(seq_i64).unwrap_or(0);
        Ok(EventEnvelope {
            protocol_version: PROTOCOL_VERSION,
            seq,
            timestamp,
            payload: event.clone(),
        })
    }

    /// 当前日志头 `H`：来自持久化的 `head_seq`，因此删行不会让它回退到 0。
    ///
    /// 留存关闭（或旧库尚未回填）时退化为旧行为 `MAX(seq)`，与升级前一致。
    pub fn latest_seq(&self) -> Result<u64> {
        let conn = self.lock_conn()?;
        read_head_seq(&conn)
    }

    /// 只读留存诊断（`H` / `P` / 现存范围 / 行数 / payload 字节），供日志与测试判定。
    pub fn retention_state(&self) -> Result<RetentionState> {
        let conn = self.lock_conn()?;
        let head_seq = read_head_seq(&conn)?;
        let pruned_through = read_pruned_through(&conn)?;
        let row_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM event_log", [], |row| row.get(0))?;
        let oldest: Option<i64> =
            conn.query_row("SELECT MIN(seq) FROM event_log", [], |row| row.get(0))?;
        let payload_bytes = read_payload_bytes(&conn)?;
        Ok(RetentionState {
            enabled: self.retention.enabled,
            max_rows: self.retention.max_rows,
            max_bytes: self.retention.max_bytes,
            min_age_secs: self.retention.min_age.as_secs(),
            vacuum: self.retention.enabled && (self.retention.vacuum || self.retention.auto_vacuum),
            head_seq,
            pruned_through,
            oldest_seq: oldest.and_then(|seq| u64::try_from(seq).ok()),
            row_count: u64::try_from(row_count).unwrap_or(0),
            payload_bytes,
        })
    }

    /// 计算本轮裁剪边界并**先持久化推进 `P`**，返回新的 `P`（无需推进时为 `None`）。
    ///
    /// 顺序刻意如此：`P` 一落盘就声明「`<= P` 的行可以消失」，客户端下次握手会以全量
    /// 快照重建；随后才分批删行。若在删行中途崩溃，`P` 与残留行会一起保留到重启，
    /// 下一轮按 `<= P` 幂等续删即可收敛（见 [`SqliteStore::delete_events_through`]）。
    ///
    /// 边界取「行数上限 ∩ 最短保留时长」与「payload 字节预算」的**并集**：
    ///
    /// - 行数上限与最短保留时长取交集——只有既超过行数上限、又早于最短保留时长的行
    ///   才会被删，最短保留时长因此是行数上限的硬下限，任何年轻行都不会被行数上限挤掉；
    /// - 字节预算是**独立**上界，允许突破最短保留时长——它是磁盘增长的硬上限，不能等
    ///   7 天保护期过后才生效（那一轮刷屏 PTY 输出就能写出数百 GB）。
    ///
    /// 两条边界都是前缀末尾，并集因此等价于「更靠后的那一条」；`pruned_through` 只增不减，
    /// 且永不越过 `H`；**最新一行永远不因字节预算被删**（单行超预算时保留它并允许暂时
    /// 超限，否则会把日志删空、逼客户端无意义地全量重取）。
    pub fn plan_retention(&self, now: DateTime<Utc>) -> Result<Option<u64>> {
        if !self.retention.enabled {
            return Ok(None);
        }
        let conn = self.lock_conn()?;
        let head = read_head_seq(&conn)?;
        let pruned = read_pruned_through(&conn)?;

        // 上一轮已发布 `P` 但仍有残留行（崩在删行中途）：本轮不再推进，先续删。
        let pending: i64 = conn.query_row(
            "SELECT COUNT(*) FROM event_log WHERE seq <= ?1",
            params![i64::try_from(pruned).unwrap_or(i64::MAX)],
            |row| row.get(0),
        )?;
        if pending > 0 {
            return Ok(Some(pruned));
        }

        let row_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM event_log", [], |row| row.get(0))?;
        let rows = u64::try_from(row_count).unwrap_or(0);
        if rows == 0 {
            return Ok(None);
        }

        // 条件一：行数上限。取「删完恰好剩 `max_rows` 行」的前缀末序号。
        let row_cap = if rows > self.retention.max_rows {
            let excess = i64::try_from(rows - self.retention.max_rows).unwrap_or(i64::MAX);
            conn.query_row(
                "SELECT seq FROM event_log ORDER BY seq ASC LIMIT 1 OFFSET ?1",
                params![excess.saturating_sub(1)],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .map_or(0, |seq| u64::try_from(seq).unwrap_or(0))
        } else {
            0
        };

        // 条件二：最短保留时长。`timestamp` 与写入侧同为 `to_rfc3339()` 的 UTC 定长
        // 前缀格式，同偏移下字典序与时间序一致，故直接做字符串比较（避免 SQLite 日期
        // 解析对纳秒小数位的差异）。
        let age_secs = i64::try_from(self.retention.min_age.as_secs()).unwrap_or(i64::MAX);
        let cutoff =
            now - chrono::TimeDelta::try_seconds(age_secs).unwrap_or(chrono::TimeDelta::MAX);
        let age_cap: i64 = conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM event_log WHERE timestamp < ?1",
            params![cutoff.to_rfc3339()],
            |row| row.get(0),
        )?;

        // 条件一与条件二取**交集**（既有语义）：只有既超过行数上限、又早于最短保留时长的行才会被删，
        // 最短保留时长因此是行数上限的硬下限。两者都用 `0` 表示「无行满足该条件」的空前缀。
        let row_age_cap = row_cap
            .min(u64::try_from(age_cap).unwrap_or(0))
            .min(head)
            .max(pruned);

        // 条件三：payload 字节预算。它与前两者取**并集**（更靠后的边界），
        // 因为字节预算是磁盘增长的硬上限，必须允许突破 `min_age` 删掉年轻行。
        let total_bytes = read_payload_bytes(&conn)?;
        let max_bytes = self.retention.max_bytes;
        let byte_cap = if max_bytes == 0 || total_bytes <= max_bytes {
            0
        } else {
            // 需要释放的字节数：从最旧行开始累计，累计量首次 ≥ 该值的那一行就是新边界，
            // 删到它之后剩余 payload 必然 ≤ 预算。
            let excess = i64::try_from(total_bytes - max_bytes).unwrap_or(i64::MAX);
            let cap = byte_cap_seq(&conn, excess)?.unwrap_or(0);
            // 最新一行永远不因字节预算被删：单行本身就超预算时保留它并允许暂时超限，
            // 否则会把日志删空，逼所有客户端无谓地全量重取。
            cap.min(head.saturating_sub(1))
        };

        let target = row_age_cap.max(byte_cap).min(head).max(pruned);
        if target <= pruned {
            return Ok(None);
        }
        if byte_cap > row_age_cap {
            // 字节预算是本轮真正的驱动条件：只记聚合数字，绝不打印事件内容。
            let rows: i64 = conn.query_row(
                "SELECT COUNT(*) FROM event_log WHERE seq <= ?1",
                params![i64::try_from(target).unwrap_or(i64::MAX)],
                |row| row.get(0),
            )?;
            tracing::info!(
                total_bytes,
                max_bytes,
                target,
                rows,
                "事件日志超出 payload 字节预算，按预算裁剪"
            );
        }
        write_meta_i64(
            &conn,
            EVENT_PRUNED_THROUGH_KEY,
            i64::try_from(target).unwrap_or(i64::MAX),
        )?;
        Ok(Some(target))
    }

    /// 删除一批 `seq <= through` 的行，返回本批删除行数。
    ///
    /// 每批单独成句、单独持锁；批间由调用方 `yield`，事件追加不会被一次大裁剪长时间
    /// 挡住。反复调用直到返回 `0` 即把 `<= P` 的**所有**残留行删净——崩溃恢复靠的正是
    /// 这个幂等性，而不是任何额外记账。
    pub fn delete_events_through(&self, through: u64, batch_rows: u32) -> Result<usize> {
        let conn = self.lock_conn()?;
        let through_i64 = i64::try_from(through).unwrap_or(i64::MAX);
        let limit = i64::from(batch_rows.max(1));
        let deleted = conn.execute(
            "DELETE FROM event_log WHERE seq IN (
                 SELECT seq FROM event_log WHERE seq <= ?1 ORDER BY seq ASC LIMIT ?2
             )",
            params![through_i64, limit],
        )?;
        Ok(deleted)
    }

    /// 维护窗口的 `wal_checkpoint(PASSIVE)`：只回填不阻塞读者，也不收缩 WAL 文件。
    ///
    /// 返回 `(busy, log_frames, checkpointed_frames)`，与 `PRAGMA wal_checkpoint` 一致。
    pub fn wal_checkpoint_passive(&self) -> Result<(i64, i64, i64)> {
        let conn = self.lock_conn()?;
        let (busy, log_frames, checkpointed) =
            conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        Ok((busy, log_frames, checkpointed))
    }

    /// 显式开关下的磁盘回收：`VACUUM` 重写数据库把空闲页归还文件系统，随后
    /// `wal_checkpoint(TRUNCATE)` 把 WAL 收缩回 0 字节。
    ///
    /// `VACUUM` 需要约两倍库空间的临时文件并整库重写，因此默认不在每轮维护窗口
    /// 无条件执行，而由 [`Self::auto_vacuum_if_needed`] 按阈值与冷却受控触发；
    /// 显式调用本方法（`SOXU_EVENT_VACUUM=on` 或测试/运维脚本）会记录冷却起点。
    /// 这里不改 `auto_vacuum` 模式——把老库切成 `INCREMENTAL` 同样需要整库重写并
    /// 永久改变库模式，超出本阶段的授权范围。
    pub fn vacuum_reclaim(&self) -> Result<(i64, i64, i64)> {
        let triple = self.perform_vacuum()?;
        if let Ok(mut last) = self.last_vacuum.lock() {
            *last = Some(Instant::now());
        }
        Ok(triple)
    }

    /// 维护窗口的受控自动磁盘回收：仅当留存与自动回收均开启、空闲页同时达到占比
    /// 与字节阈值，且距上次成功回收超过冷却窗口时，才执行
    /// `VACUUM` + `wal_checkpoint(TRUNCATE)`。
    ///
    /// 冷却只记录在进程内单调时钟上：守护进程重启后最多额外执行一次，不影响正确性。
    /// 冷却检查与占位在同一把叶子锁内完成，避免并发维护窗口重复触发全库重建。
    pub fn auto_vacuum_if_needed(&self) -> Result<Option<(i64, i64, i64)>> {
        if !self.retention.enabled || !self.retention.auto_vacuum {
            return Ok(None);
        }
        let stats = self.storage_stats()?;
        if !auto_vacuum_threshold_met(&stats, &self.retention) {
            return Ok(None);
        }
        let previous = {
            let mut last = self
                .last_vacuum
                .lock()
                .map_err(|_| anyhow::anyhow!("磁盘回收冷却锁已被污染"))?;
            let now = Instant::now();
            if last.is_some_and(|at| {
                now.saturating_duration_since(at) < self.retention.vacuum_cooldown
            }) {
                return Ok(None);
            }
            let previous = *last;
            *last = Some(now);
            previous
        };
        match self.perform_vacuum() {
            Ok(triple) => Ok(Some(triple)),
            Err(error) => {
                // 失败不消耗冷却窗口，下一轮维护可立即重试。
                if let Ok(mut last) = self.last_vacuum.lock() {
                    *last = previous;
                }
                Err(error)
            }
        }
    }

    fn perform_vacuum(&self) -> Result<(i64, i64, i64)> {
        let conn = self.lock_conn()?;
        conn.execute_batch("VACUUM;")?;
        let (busy, log_frames, checkpointed) =
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        Ok((busy, log_frames, checkpointed))
    }

    /// SQLite 页级统计：区分「行已删」与「磁盘已归还」。
    pub fn storage_stats(&self) -> Result<StorageStats> {
        let conn = self.lock_conn()?;
        let page_count: i64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;
        let freelist_count: i64 = conn.query_row("PRAGMA freelist_count", [], |row| row.get(0))?;
        let page_size: i64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0))?;
        Ok(StorageStats {
            page_count: u64::try_from(page_count).unwrap_or(0),
            freelist_count: u64::try_from(freelist_count).unwrap_or(0),
            page_size: u64::try_from(page_size).unwrap_or(0),
        })
    }

    pub fn query_events_after(
        &self,
        after_seq: u64,
        limit: u32,
    ) -> Result<Vec<EventEnvelope<DaemonEvent>>> {
        let conn = self.lock_conn()?;
        let pruned = read_pruned_through(&conn)?;
        let (events, _clamped_from) = Self::fetch_event_page(&conn, after_seq, limit, pruned)?;
        Ok(events)
    }

    /// 追平单页 + 裁剪边界事实（#277）。
    ///
    /// 与 [`Self::query_events_after`] 共用同一取页逻辑，额外给出 `earliest_seq`
    /// 与是否发生钳制，供 `CatchUpEvents` 响应显式下发，避免调用方二次猜测。
    pub fn query_events_page(&self, after_seq: u64, limit: u32) -> Result<EventsPage> {
        let conn = self.lock_conn()?;
        let pruned = read_pruned_through(&conn)?;
        let head = read_head_seq(&conn)?;
        let oldest: Option<i64> =
            conn.query_row("SELECT MIN(seq) FROM event_log", [], |row| row.get(0))?;
        let oldest_seq = oldest.and_then(|seq| u64::try_from(seq).ok());
        // `pruned + 1` 下界覆盖「`P` 已落盘但删行中途崩溃、仍残留 `seq <= P` 的行」：
        // 那些行不会再被返回，`earliest_seq` 不能因此回退到已裁剪区间。
        let earliest_seq = oldest_seq
            .unwrap_or_else(|| head.saturating_add(1))
            .max(pruned.saturating_add(1));
        let (events, clamped_from) = Self::fetch_event_page(&conn, after_seq, limit, pruned)?;
        Ok(EventsPage {
            events,
            earliest_seq,
            clamped_from,
        })
    }

    /// 取一页事件：`after_seq < pruned_through` 时钳制到 `pruned_through` 续读。
    ///
    /// 返回实际发生钳制时的原请求值，交由调用方显式下发给客户端。
    fn fetch_event_page(
        conn: &Connection,
        after_seq: u64,
        limit: u32,
        pruned: u64,
    ) -> Result<(Vec<EventEnvelope<DaemonEvent>>, Option<u64>)> {
        let mut effective_seq = after_seq;
        let clamped_from = (after_seq < pruned).then_some(after_seq);
        if let Some(requested) = clamped_from {
            // 「快照先行 ⇒ 钳制安全」：握手固定顺序是「先读全量快照，后取头部 `H`」
            // （`DaemonState::snapshot_with_head`），所以 `seq <= H` 的一切状态写入要么
            // 已落在快照里、要么会被 `[after, H]` 的追平重放覆盖；`after < P` 只说明
            // 客户端游标指向一段**已被快照覆盖**的陈旧区间，从 `P` 续读不会丢任何状态。
            //
            // 因此这里钳制到 `P` 而不是报错：报错会让客户端拿着同一个旧游标反复重连，
            // 形成不可收敛的补读循环；钳制则保证追平仍能逐页推进到 `H` 并正常完成。
            // 响应里通过 `clamped_from` 显式告知客户端「本次确实发生了断档」，
            // 由客户端自行决定是否重取全量快照。
            tracing::debug!(
                after_seq = requested,
                pruned_through = pruned,
                head_seq = read_head_seq(conn)?,
                "追平游标早于已裁剪边界，钳制到 pruned_through 续读"
            );
            effective_seq = pruned;
        }
        let after_i64 = i64::try_from(effective_seq).unwrap_or(i64::MAX);
        let limit_i64 = i64::from(limit.clamp(1, 2000));
        let mut stmt = conn.prepare(
            "SELECT seq, protocol_version, timestamp, payload_json
             FROM event_log
             WHERE seq > ?1
             ORDER BY seq ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after_i64, limit_i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for item in rows {
            let (seq_i64, proto_i64, ts_str, payload_json) = item?;
            let timestamp = DateTime::parse_from_rfc3339(&ts_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let payload: DaemonEvent = serde_json::from_str(&payload_json)?;
            out.push(EventEnvelope {
                protocol_version: u32::try_from(proto_i64).unwrap_or(PROTOCOL_VERSION),
                seq: u64::try_from(seq_i64).unwrap_or(0),
                timestamp,
                payload,
            });
        }
        Ok((out, clamped_from))
    }

    /// 表数据和事件水位从同一个 SQLite 读事务取得，避免客户端跳过快照未包含的事件。
    pub(crate) fn snapshot_with_head(&self, seed: StateSnapshot) -> Result<(StateSnapshot, u64)> {
        let mut conn = self.lock_conn()?;
        let transaction = conn.transaction()?;
        let snapshot = Self::read_snapshot(&transaction, seed)?;
        let head = read_head_seq(&transaction)?;
        transaction.commit()?;
        Ok((snapshot, head))
    }

    pub(crate) fn read_snapshot(conn: &Connection, seed: StateSnapshot) -> Result<StateSnapshot> {
        let preferences = Self::read_preferences(conn)?;
        let projects = load_table_json::<ProjectSummary>(
            conn,
            "SELECT json FROM projects ORDER BY updated_at DESC",
        )?;
        let mut workspaces = load_table_json::<WorkspaceSummary>(
            conn,
            "SELECT json FROM workspaces ORDER BY updated_at DESC",
        )?;
        sort_workspaces_by_attention(&mut workspaces);

        let mut quick_chats = load_table_json::<QuickChatSummary>(
            conn,
            "SELECT json FROM quick_chats ORDER BY updated_at DESC",
        )?;
        sort_quick_chats_by_attention(&mut quick_chats);

        let sessions = load_table_json::<SessionSummary>(
            conn,
            "SELECT json FROM sessions ORDER BY updated_at DESC",
        )?;
        let pending_approvals = load_table_json::<ApprovalItemSnapshot>(
            conn,
            "SELECT json FROM approvals WHERE resolved = 0 ORDER BY created_at ASC",
        )?;
        let paired_devices = load_table_json::<PairedDeviceSummary>(
            conn,
            "SELECT json FROM paired_devices ORDER BY last_seen_at DESC",
        )?;

        Ok(StateSnapshot {
            projects,
            workspaces,
            quick_chats,
            sessions,
            pending_approvals,
            preferences,
            paired_devices,
            ..seed
        })
    }
}

/// 首次启用留存时回填双序号状态：`head_seq = MAX(seq)`、`pruned_through = 0`。
///
/// 只在留存开启时执行（`SOXU_EVENT_RETENTION=off` 完全不写这两把键，`latest_seq`
/// 退化为旧行为 `MAX(seq)`，与升级前等价）。回填只升不降：若库里已有 `head_seq`，
/// 但期间在关闭状态下又插入了新行，取两者较大值，保证 `latest_seq` 绝不跳变。
fn ensure_event_sequence_state(conn: &Connection, retention: &RetentionConfig) -> Result<()> {
    if !retention.enabled {
        return Ok(());
    }
    let max_seq: i64 =
        conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM event_log", [], |row| {
            row.get(0)
        })?;
    match read_meta_i64(conn, EVENT_HEAD_SEQ_KEY)? {
        None => write_meta_i64(conn, EVENT_HEAD_SEQ_KEY, max_seq)?,
        Some(head) if head < max_seq => write_meta_i64(conn, EVENT_HEAD_SEQ_KEY, max_seq)?,
        Some(_) => {}
    }
    if read_meta_i64(conn, EVENT_PRUNED_THROUGH_KEY)?.is_none() {
        write_meta_i64(conn, EVENT_PRUNED_THROUGH_KEY, 0)?;
    }
    Ok(())
}

/// 读取日志头 `H`；键不存在时退化为 `MAX(seq)`（留存关闭或旧库未回填）。
fn read_head_seq(conn: &Connection) -> Result<u64> {
    if let Some(head) = read_meta_i64(conn, EVENT_HEAD_SEQ_KEY)? {
        return Ok(u64::try_from(head).unwrap_or(0));
    }
    let max_seq: Option<i64> =
        conn.query_row("SELECT MAX(seq) FROM event_log", [], |row| row.get(0))?;
    Ok(max_seq.map_or(0, |value| u64::try_from(value).unwrap_or(0)))
}

/// 读取已裁剪边界 `P`；键不存在时视为 0（从未裁剪）。
fn read_pruned_through(conn: &Connection) -> Result<u64> {
    Ok(read_meta_i64(conn, EVENT_PRUNED_THROUGH_KEY)?
        .map_or(0, |value| u64::try_from(value).unwrap_or(0)))
}

/// 当前 `event_log` 的 payload 总字节（真实 UTF-8 字节数，与字节预算同一口径）。
fn read_payload_bytes(conn: &Connection) -> Result<u64> {
    let total: i64 = conn.query_row(
        &format!("SELECT COALESCE(SUM({PAYLOAD_BYTES_SQL}), 0) FROM event_log"),
        [],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(total).unwrap_or(0))
}

/// 字节预算边界：从最旧行开始累计 payload，返回累计量首次 ≥ `excess_bytes` 的 `seq`。
///
/// 一条窗口函数查询就足够，不把 payload 拉进内存，也不做逐行往返；`rusqlite` 的
/// `bundled` SQLite 远高于窗口函数所需的 3.25，无需回退到手动累计。
fn byte_cap_seq(conn: &Connection, excess_bytes: i64) -> Result<Option<u64>> {
    let seq: Option<i64> = conn
        .query_row(
            &format!(
                "SELECT seq FROM (
                     SELECT seq, SUM({PAYLOAD_BYTES_SQL}) OVER (ORDER BY seq ASC) AS cum
                     FROM event_log
                 ) WHERE cum >= ?1 ORDER BY seq ASC LIMIT 1"
            ),
            params![excess_bytes],
            |row| row.get(0),
        )
        .optional()?;
    Ok(seq.and_then(|value| u64::try_from(value).ok()))
}

fn read_meta_i64(conn: &Connection, key: &str) -> Result<Option<i64>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    Ok(raw.and_then(|value| value.trim().parse::<i64>().ok()))
}

fn write_meta_i64(conn: &Connection, key: &str, value: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value.to_string()],
    )?;
    Ok(())
}

fn load_table_json<T: serde::de::DeserializeOwned>(conn: &Connection, sql: &str) -> Result<Vec<T>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}
