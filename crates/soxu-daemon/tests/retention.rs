//! 事件日志双序号留存与磁盘回收的集成回归（Issue #167 / #211）。
//!
//! 覆盖任务书 §6 的验收项：老库升级回填、`P-1/P/H/H+1`、追平收敛（钳制而非报错）、
//! 删空后日志头继续递增、删行中途崩溃后幂等续删、磁盘回收需显式开关、关闭开关不删行，
//! 以及 #211 的 payload 字节预算硬上限（允许突破最短保留时长、永不动最新一行）。
//! 另覆盖阈值 + 冷却受控的自动 `VACUUM` 与显式开关覆盖语义。

use chrono::Utc;
use soxu_daemon::DaemonState;
use soxu_daemon::store::{
    DEFAULT_EVENT_MAX_BYTES, DEFAULT_EVENT_MAX_ROWS, DEFAULT_EVENT_MIN_AGE_SECS,
    DEFAULT_EVENT_VACUUM_COOLDOWN_SECS, DEFAULT_EVENT_VACUUM_MIN_FREELIST_PERCENT,
    DEFAULT_EVENT_VACUUM_MIN_RECLAIMABLE_BYTES, EVENT_MAX_BYTES_ENV, EVENT_MAX_ROWS_ENV,
    EVENT_MIN_AGE_ENV, EVENT_RETENTION_ENV, EVENT_VACUUM_ENV, RetentionConfig, SqliteStore,
};
use soxu_protocol::{ActionableError, DaemonEvent, ErrorCode, RpcResultData};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

/// 追踪用的最小事件：`from_seq` 携带标记，便于断言读到的确切行。
fn event(marker: u64) -> DaemonEvent {
    DaemonEvent::CatchUpCompleted {
        from_seq: marker,
        to_seq: marker,
        count: 0,
    }
}

/// 带大载荷的事件：用于制造可观测的页增长与 freelist。
fn bulky_event(payload_bytes: usize) -> DaemonEvent {
    DaemonEvent::ErrorRaised {
        session_id: None,
        error: ActionableError::new(
            ErrorCode::InternalError,
            "x".repeat(payload_bytes),
            "-",
            "-",
        ),
    }
}

/// 激进留存：按行数上限裁剪，最短保留时长为 0（所有行都已「够老」），字节预算不参与。
fn aggressive() -> RetentionConfig {
    RetentionConfig {
        enabled: true,
        max_rows: 2,
        max_bytes: DEFAULT_EVENT_MAX_BYTES,
        min_age: Duration::ZERO,
        batch_rows: 2,
        vacuum: false,
        ..RetentionConfig::default()
    }
}

/// 只按字节预算裁剪：行数远低于上限、`min_age` 为 7 天（所有行都「太年轻」），
/// 因此只有字节预算这条独立上界会推进边界。
fn byte_budget(max_bytes: u64, batch_rows: u32) -> RetentionConfig {
    RetentionConfig {
        enabled: true,
        max_rows: DEFAULT_EVENT_MAX_ROWS,
        max_bytes,
        min_age: Duration::from_secs(DEFAULT_EVENT_MIN_AGE_SECS),
        batch_rows,
        vacuum: false,
        ..RetentionConfig::default()
    }
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

fn wal_path(path: &Path) -> PathBuf {
    let mut raw = path.as_os_str().to_os_string();
    raw.push("-wal");
    PathBuf::from(raw)
}

fn seed(path: &Path, config: RetentionConfig, count: u64) {
    let store = SqliteStore::open_with_retention(path, config).expect("打开种子库");
    for marker in 0..count {
        store.append_event(&event(marker)).expect("追加事件");
    }
}

#[test]
fn retention_config_reads_switch_tokens() {
    let lookup = |pairs: &'static [(&'static str, &'static str)]| {
        RetentionConfig::from_lookup(move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
        })
    };

    let default = lookup(&[]);
    assert!(default.enabled, "缺省开启留存");
    assert_eq!(default.max_rows, DEFAULT_EVENT_MAX_ROWS);
    assert_eq!(default.max_bytes, DEFAULT_EVENT_MAX_BYTES);
    assert_eq!(
        default.max_bytes,
        1024 * 1024 * 1024,
        "缺省字节预算为 1 GiB"
    );
    assert_eq!(
        default.min_age,
        Duration::from_secs(DEFAULT_EVENT_MIN_AGE_SECS)
    );
    assert!(!default.vacuum, "显式强制回收缺省关闭");
    assert!(default.auto_vacuum, "自动阈值回收缺省开启");
    assert_eq!(
        default.vacuum_min_freelist_percent,
        DEFAULT_EVENT_VACUUM_MIN_FREELIST_PERCENT
    );
    assert_eq!(
        default.vacuum_min_reclaimable_bytes,
        DEFAULT_EVENT_VACUUM_MIN_RECLAIMABLE_BYTES
    );
    assert_eq!(
        default.vacuum_cooldown,
        Duration::from_secs(DEFAULT_EVENT_VACUUM_COOLDOWN_SECS)
    );

    let off = lookup(&[(EVENT_RETENTION_ENV, "off")]);
    assert!(!off.enabled);

    let vacuum_off = lookup(&[(EVENT_VACUUM_ENV, "off")]);
    assert!(!vacuum_off.vacuum, "显式关闭不进入强制模式");
    assert!(!vacuum_off.auto_vacuum, "显式关闭必须禁用自动回收");

    let tuned = lookup(&[
        (EVENT_RETENTION_ENV, "on"),
        (EVENT_MAX_ROWS_ENV, " 128 "),
        (EVENT_MIN_AGE_ENV, "60"),
        (EVENT_MAX_BYTES_ENV, " 2048 "),
        (EVENT_VACUUM_ENV, "yes"),
    ]);
    assert!(tuned.enabled);
    assert_eq!(tuned.max_rows, 128);
    assert_eq!(tuned.min_age, Duration::from_secs(60));
    assert_eq!(tuned.max_bytes, 2048);
    assert!(tuned.vacuum);
    assert!(tuned.auto_vacuum);

    // `0` 是「关闭字节上限」而不是「保留 0 字节」。
    let byte_off = lookup(&[(EVENT_MAX_BYTES_ENV, "0")]);
    assert_eq!(byte_off.max_bytes, 0);
}

#[test]
fn legacy_database_backfills_without_jump() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let legacy = RetentionConfig {
        enabled: false,
        ..RetentionConfig::default()
    };

    {
        let store = SqliteStore::open_with_retention(&path, legacy).expect("打开旧库");
        for marker in 0..5 {
            store.append_event(&event(marker)).expect("追加事件");
        }
        assert_eq!(store.latest_seq().expect("读取日志头"), 5);
        let state = store.retention_state().expect("留存诊断");
        assert!(!state.enabled);
        assert_eq!(state.head_seq, 5, "关闭时退化为 MAX(seq)");
        assert_eq!(state.pruned_through, 0);
        assert!(state.oldest_seq.is_some());
    }

    let upgraded =
        SqliteStore::open_with_retention(&path, RetentionConfig::default()).expect("升级打卡");
    assert_eq!(
        upgraded.latest_seq().expect("读取日志头"),
        5,
        "老库首次启动回填 head_seq 后 latest_seq 不得跳变"
    );
    let state = upgraded.retention_state().expect("留存诊断");
    assert!(state.enabled);
    assert_eq!(state.head_seq, 5);
    assert_eq!(state.pruned_through, 0);
    assert_eq!(state.oldest_seq, Some(1));
}

#[test]
fn head_seq_keeps_climbing_after_prune_to_empty() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let store = SqliteStore::open_with_retention(&path, aggressive()).expect("打开数据库");
    for marker in 0..5 {
        store.append_event(&event(marker)).expect("追加事件");
    }
    assert_eq!(store.latest_seq().expect("读取日志头"), 5);

    let through = store
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("5 行超过上限 2，应推进边界");
    assert_eq!(through, 3, "删到第 3 行后恰好剩 2 行");
    while store.delete_events_through(through, 2).expect("分批删行") > 0 {}

    let state = store.retention_state().expect("留存诊断");
    assert_eq!(state.pruned_through, 3);
    assert_eq!(state.row_count, 2);
    assert_eq!(state.oldest_seq, Some(4));
    assert_eq!(
        store.latest_seq().expect("读取日志头"),
        5,
        "删行不得让日志头回退"
    );
    assert_eq!(store.append_event(&event(99)).expect("继续追加").seq, 6);

    // 上限设为 0（不保留任何行）+ 全部已在保留时长之外 ⇒ 可以把日志删空。
    drop(store);
    let config = RetentionConfig {
        max_rows: 0,
        // 同时关闭字节上限：`max_rows = 0` 与 `max_bytes = 0` 的组合不得产生负数或 panic，
        // 也不得把「字节上限关闭」误当作「保留 0 字节」。
        max_bytes: 0,
        ..aggressive()
    };
    let store = SqliteStore::open_with_retention(&path, config).expect("重新打开数据库");
    assert_eq!(store.latest_seq().expect("读取日志头"), 6);
    let through = store
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("应裁到空");
    while store.delete_events_through(through, 2).expect("分批删行") > 0 {}
    let drained = store.retention_state().expect("留存诊断");
    assert_eq!(drained.row_count, 0, "日志应被删空");
    assert_eq!(
        store.latest_seq().expect("读取日志头"),
        6,
        "删空后日志头不得回退到 0"
    );
    assert_eq!(
        store.append_event(&event(7)).expect("删空后继续追加").seq,
        7,
        "AUTOINCREMENT 与日志头都应继续递增"
    );
    assert_eq!(store.latest_seq().expect("读取日志头"), 7);
}

#[test]
fn stale_cursor_is_clamped_and_catch_up_converges() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let store = SqliteStore::open_with_retention(&path, aggressive()).expect("打开数据库");
    for marker in 0..8 {
        store.append_event(&event(marker)).expect("追加事件");
    }

    let through = store
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("应推进边界");
    assert_eq!(through, 6);
    while store.delete_events_through(through, 3).expect("分批删行") > 0 {}

    let state = store.retention_state().expect("留存诊断");
    assert_eq!(state.pruned_through, 6);
    assert_eq!(state.head_seq, 8);
    assert_eq!(state.oldest_seq, Some(7));

    // after = P-1：钳制到 P 而不是报错，且必须返回真实的下一行（假空洞会让客户端反复重连）。
    let clamped = store.query_events_after(5, 2).expect("after < P 不得报错");
    assert_eq!(clamped.first().map(|env| env.seq), Some(7));
    // after = P：正常续读。
    let at_boundary = store.query_events_after(6, 2).expect("after == P 应可续读");
    assert_eq!(at_boundary.first().map(|env| env.seq), Some(7));
    // after == H：零补读。
    assert!(
        store
            .query_events_after(8, 2)
            .expect("after == H")
            .is_empty()
    );
    // after > H：本层返回空；「从头重放」由 `server.rs` 的 `replay_from = 0` 负责。
    assert!(
        store
            .query_events_after(9, 2)
            .expect("after > H")
            .is_empty()
    );

    // 模拟客户端拿着陈旧游标 0 反复分页：必须收敛到 H，不空转、不重读、不产生假空洞。
    let mut cursor = 0_u64;
    let mut applied = Vec::new();
    for _round in 0..64 {
        if cursor >= 8 {
            break;
        }
        let page = store.query_events_after(cursor, 2).expect("追平页");
        assert!(!page.is_empty(), "钳制后不得产生假空洞");
        for envelope in page {
            cursor = envelope.seq;
            applied.push(envelope.seq);
        }
    }
    assert_eq!(cursor, 8, "追平必须覆盖到固定头部 H");
    assert_eq!(applied, vec![7, 8], "只补现存行，且每行恰好一次");
}

/// #277：追平页必须显式给出 `earliest_seq` 与钳制来源，且边界不得误报。
#[test]
fn catch_up_page_reports_earliest_seq_and_clamped_from() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let store = SqliteStore::open_with_retention(&path, aggressive()).expect("打开数据库");

    // 空库：earliest = latest + 1 = 1，任何游标都不钳制。
    let empty = store.query_events_page(0, 10).expect("空库追平页");
    assert!(empty.events.is_empty());
    assert_eq!(empty.earliest_seq, 1, "空库 earliest = latest + 1");
    assert_eq!(empty.clamped_from, None);
    assert!(!empty.truncated());

    for marker in 0..8 {
        store.append_event(&event(marker)).expect("追加事件");
    }
    let through = store
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("应推进边界");
    assert_eq!(through, 6);
    while store.delete_events_through(through, 3).expect("分批删行") > 0 {}

    // 有裁剪：earliest = P + 1 = 7，after=0 精确回报原请求值。
    let at_zero = store.query_events_page(0, 2).expect("after=0 追平页");
    assert_eq!(at_zero.earliest_seq, 7);
    assert_eq!(at_zero.clamped_from, Some(0));
    assert!(at_zero.truncated());
    assert_eq!(at_zero.events.first().map(|env| env.seq), Some(7));

    // 钳制区间 [1, earliest-2]：`clamped_from` 必须精确等于请求值。
    for cursor in 1..=5 {
        let page = store.query_events_page(cursor, 2).expect("钳制区间追平页");
        assert_eq!(page.clamped_from, Some(cursor), "cursor={cursor}");
        assert!(page.truncated(), "cursor={cursor}");
        assert_eq!(page.earliest_seq, 7, "cursor={cursor}");
        assert_eq!(page.events.first().map(|env| env.seq), Some(7));
    }

    // earliest-1 == P：请求的下一行正好是最早保留行，不得误报钳制。
    let before_earliest = store.query_events_page(6, 2).expect("earliest-1");
    assert_eq!(before_earliest.clamped_from, None);
    assert!(!before_earliest.truncated());
    assert_eq!(
        before_earliest
            .events
            .iter()
            .map(|env| env.seq)
            .collect::<Vec<_>>(),
        vec![7, 8]
    );

    // earliest == P + 1：正常续读。
    let at_earliest = store.query_events_page(7, 2).expect("earliest");
    assert_eq!(at_earliest.clamped_from, None);
    assert_eq!(at_earliest.events.first().map(|env| env.seq), Some(8));

    // 正常连续到头部：零补读，边界事实照常下发。
    let at_head = store.query_events_page(8, 2).expect("after=H");
    assert!(at_head.events.is_empty());
    assert_eq!(at_head.clamped_from, None);
    assert_eq!(at_head.earliest_seq, 7);
}

/// #277：全部留存行被裁掉时 earliest = H + 1，且 after == P 不钳制。
#[test]
fn catch_up_page_handles_fully_pruned_log() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = RetentionConfig {
        enabled: true,
        max_rows: 0,
        max_bytes: DEFAULT_EVENT_MAX_BYTES,
        min_age: Duration::ZERO,
        batch_rows: 2,
        vacuum: false,
        ..RetentionConfig::default()
    };
    let store = SqliteStore::open_with_retention(&path, config).expect("打开数据库");
    for marker in 0..4 {
        store.append_event(&event(marker)).expect("追加事件");
    }
    let through = store
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("应推进边界");
    assert_eq!(through, 4);
    while store.delete_events_through(through, 2).expect("分批删行") > 0 {}
    assert_eq!(store.retention_state().expect("留存诊断").oldest_seq, None);

    let head = store.latest_seq().expect("日志头");
    let at_head = store.query_events_page(head, 1).expect("after=H");
    assert!(at_head.events.is_empty());
    assert_eq!(at_head.earliest_seq, head + 1, "全裁剪后 earliest = H + 1");
    assert_eq!(at_head.clamped_from, None, "after=H 不得误报钳制");

    let stale = store.query_events_page(head - 1, 1).expect("after=H-1");
    assert_eq!(stale.clamped_from, Some(head - 1));
    assert!(stale.truncated());
    assert_eq!(stale.earliest_seq, head + 1);
}

#[test]
fn interrupted_prune_resumes_on_restart() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = aggressive();

    {
        let store = SqliteStore::open_with_retention(&path, config).expect("打开数据库");
        for marker in 0..8 {
            store.append_event(&event(marker)).expect("追加事件");
        }
        let through = store
            .plan_retention(Utc::now())
            .expect("计算裁剪边界")
            .expect("应推进边界");
        assert_eq!(through, 6);
        // 模拟删行中途被终止：只删掉一批，剩余残留仍在库里。
        assert_eq!(store.delete_events_through(through, 2).expect("删一批"), 2);
        assert_eq!(
            store.retention_state().expect("留存诊断").oldest_seq,
            Some(3)
        );
    }

    let restarted = SqliteStore::open_with_retention(&path, config).expect("重启后打开数据库");
    let state = restarted.retention_state().expect("留存诊断");
    assert_eq!(state.pruned_through, 6, "P 必须先于删行落盘");
    assert_eq!(state.head_seq, 8, "重启不得回退日志头");
    assert_eq!(state.oldest_seq, Some(3), "重启后仍有残留行待续删");

    let resumed = restarted
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("应继续续删");
    assert_eq!(resumed, 6, "续删阶段不再推进 P");
    while restarted
        .delete_events_through(resumed, 2)
        .expect("分批删行")
        > 0
    {}

    let settled = restarted.retention_state().expect("留存诊断");
    assert_eq!(settled.pruned_through, 6);
    assert_eq!(settled.oldest_seq, Some(7), "P 与实际最小现存行一致");
    assert_eq!(settled.row_count, 2);
}

#[test]
fn reclaim_needs_explicit_switch() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let store = SqliteStore::open_with_retention(&path, aggressive()).expect("打开数据库");
    for _ in 0..200 {
        store
            .append_event(&bulky_event(16 * 1024))
            .expect("追加事件");
    }
    store.wal_checkpoint_passive().expect("回填 WAL");

    let before = store.storage_stats().expect("读取页统计");
    let before_db = file_len(&path);
    assert!(before.allocated_bytes() > 0);

    let through = store
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("应推进边界");
    while store.delete_events_through(through, 50).expect("分批删行") > 0 {}
    store.wal_checkpoint_passive().expect("回填 WAL");

    let pruned = store.storage_stats().expect("读取页统计");
    println!(
        "[retention] rows={} db_bytes={} -> {} freelist={} -> {} reclaimable_bytes={} -> {} wal_bytes={}",
        store.retention_state().expect("留存诊断").row_count,
        before_db,
        file_len(&path),
        before.freelist_count,
        pruned.freelist_count,
        before.reclaimable_bytes(),
        pruned.reclaimable_bytes(),
        file_len(&wal_path(&path)),
    );
    assert!(
        pruned.freelist_count > before.freelist_count,
        "删行先进入 freelist：{} -> {}",
        before.freelist_count,
        pruned.freelist_count
    );
    assert_eq!(
        file_len(&path),
        before_db,
        "默认不 VACUUM：主库文件长度不得变化"
    );

    // 显式开关才归还磁盘。
    store.vacuum_reclaim().expect("执行磁盘回收");
    let reclaimed = store.storage_stats().expect("读取页统计");
    println!(
        "[retention] vacuum db_bytes={} freelist={} reclaimable_bytes={} wal_bytes={}",
        file_len(&path),
        reclaimed.freelist_count,
        reclaimed.reclaimable_bytes(),
        file_len(&wal_path(&path)),
    );
    assert_eq!(reclaimed.freelist_count, 0, "VACUUM 后 freelist 应清零");
    assert!(
        reclaimed.allocated_bytes() < pruned.allocated_bytes(),
        "VACUUM 后主库分配页数应变小"
    );
    assert!(
        file_len(&path) < before_db,
        "VACUUM + TRUNCATE checkpoint 后主库文件应变小"
    );
    assert_eq!(file_len(&wal_path(&path)), 0, "TRUNCATE 后 WAL 应收缩到 0");
}

#[test]
fn disabled_retention_keeps_rows_and_bookkeeping() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = RetentionConfig {
        enabled: false,
        max_rows: 0,
        max_bytes: 0,
        min_age: Duration::ZERO,
        batch_rows: 2,
        vacuum: true,
        ..RetentionConfig::default()
    };
    let store = SqliteStore::open_with_retention(&path, config).expect("打开数据库");
    for marker in 0..5 {
        store.append_event(&event(marker)).expect("追加事件");
    }

    assert!(
        store
            .plan_retention(Utc::now())
            .expect("计算裁剪边界")
            .is_none(),
        "关闭时不得推进裁剪边界"
    );
    let state = store.retention_state().expect("留存诊断");
    assert_eq!(state.row_count, 5, "关闭时不得删行");
    assert_eq!(state.pruned_through, 0);
    assert_eq!(state.head_seq, 5);
}

/// #211 验收 1：字节预算允许突破 `min_age`（7 天保护期内也照删），且 `P` 前进、`H` 不变。
#[test]
fn byte_budget_prunes_young_rows() {
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = byte_budget(MAX_BYTES, 2_000);
    let store = SqliteStore::open_with_retention(&path, config).expect("打开数据库");
    for _ in 0..10_000 {
        store
            .append_event(&bulky_event(16 * 1024))
            .expect("追加事件");
    }

    let before = store.retention_state().expect("留存诊断");
    assert_eq!(before.row_count, 10_000);
    assert!(
        before.payload_bytes > MAX_BYTES,
        "初始 payload 必须超出预算才具备验收意义：{} <= {}",
        before.payload_bytes,
        MAX_BYTES
    );

    let through = store
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("行数与时长都不超限时，字节预算也必须能推进边界");
    assert_eq!(
        store.retention_state().expect("留存诊断").pruned_through,
        through,
        "P 必须先于删行落盘"
    );
    while store
        .delete_events_through(through, config.batch_rows)
        .expect("分批删行")
        > 0
    {}

    // 断言口径与预算同源：直接查库统计 payload 字节，不做任何估算。
    let after = store.retention_state().expect("留存诊断");
    println!(
        "[retention] byte budget: payload {} -> {} bytes (max {}), rows {} -> {}, P={through}, H={}",
        before.payload_bytes,
        after.payload_bytes,
        MAX_BYTES,
        before.row_count,
        after.row_count,
        after.head_seq
    );
    assert!(
        after.payload_bytes <= MAX_BYTES,
        "payload 必须回落到预算内：{} > {}",
        after.payload_bytes,
        MAX_BYTES
    );
    assert!(after.pruned_through > 0, "P 必须前进");
    assert!(after.pruned_through < after.head_seq, "P 不得越过日志头");
    assert_eq!(after.head_seq, before.head_seq, "H 不因字节裁剪变化");
    assert!(
        after.oldest_seq.expect("应仍有留存行") > through,
        "现存行必须全部在边界之后"
    );
    assert!(after.row_count < before.row_count, "字节预算必须真的删行");
}

/// #211 验收 2：`max_bytes = 0` 关闭字节上限 ⇒ 不因字节删行。
#[test]
fn byte_budget_disabled() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = byte_budget(0, 128);
    let store = SqliteStore::open_with_retention(&path, config).expect("打开数据库");
    for _ in 0..200 {
        store
            .append_event(&bulky_event(16 * 1024))
            .expect("追加事件");
    }

    let before = store.retention_state().expect("留存诊断");
    assert_eq!(before.max_bytes, 0, "诊断应如实反映字节上限已关闭");
    assert!(
        before.payload_bytes > 3 * 1024 * 1024,
        "已写入约 3 MiB payload"
    );
    assert!(
        store
            .plan_retention(Utc::now())
            .expect("计算裁剪边界")
            .is_none(),
        "关闭字节上限后不得因字节推进边界"
    );

    let after = store.retention_state().expect("留存诊断");
    assert_eq!(after.row_count, before.row_count, "不得删行");
    assert_eq!(
        after.payload_bytes, before.payload_bytes,
        "payload 不得变化"
    );
    assert_eq!(after.pruned_through, 0);
    assert_eq!(after.head_seq, before.head_seq);
}

/// #211 验收 3：单行本身超预算 ⇒ 只保留最新一行并允许暂时超限，且再跑一轮不得回退。
#[test]
fn byte_budget_keeps_newest_row() {
    const MAX_BYTES: u64 = 1024;
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = byte_budget(MAX_BYTES, 64);
    let store = SqliteStore::open_with_retention(&path, config).expect("打开数据库");
    for _ in 0..3 {
        store
            .append_event(&bulky_event(16 * 1024))
            .expect("追加事件");
    }

    let through = store
        .plan_retention(Utc::now())
        .expect("计算裁剪边界")
        .expect("应推进边界");
    assert_eq!(through, 2, "最新一行（seq=3）受保护，边界最多到 H-1");
    while store
        .delete_events_through(through, config.batch_rows)
        .expect("分批删行")
        > 0
    {}

    let after = store.retention_state().expect("留存诊断");
    assert_eq!(after.row_count, 1, "只保留最新一行");
    assert_eq!(after.oldest_seq, Some(3));
    assert_eq!(after.pruned_through, 2);
    assert_eq!(after.head_seq, 3, "H 不因裁剪回退");
    assert!(
        after.payload_bytes > MAX_BYTES,
        "单行超预算时允许暂时超限：{} > {}",
        after.payload_bytes,
        MAX_BYTES
    );

    // 预算永远无法满足，但最新一行受保护：第二轮必须无事可做，且 P 不回退。
    assert!(
        store
            .plan_retention(Utc::now())
            .expect("第二轮计算裁剪边界")
            .is_none(),
        "只剩受保护的最新一行时不得再推进边界"
    );
    let settled = store.retention_state().expect("留存诊断");
    assert_eq!(settled.pruned_through, 2, "P 不得回退");
    assert_eq!(settled.row_count, 1, "不得把日志删空");
}

/// #211 验收 4：连续两轮维护，`H` / `P` 单调不回退且首轮即收敛进预算。
#[test]
fn byte_budget_never_regresses_head_or_pruned() {
    const MAX_BYTES: u64 = 8 * 1024 * 1024;
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = byte_budget(MAX_BYTES, 512);
    let store = SqliteStore::open_with_retention(&path, config).expect("打开数据库");
    for _ in 0..1_000 {
        store
            .append_event(&bulky_event(16 * 1024))
            .expect("追加事件");
    }

    let mut last_head = 0_u64;
    let mut last_pruned = 0_u64;
    for round in 0..2 {
        let before = store.retention_state().expect("留存诊断");
        assert!(before.head_seq >= last_head, "第 {round} 轮 H 不得回退");
        assert!(
            before.pruned_through >= last_pruned,
            "第 {round} 轮 P 不得回退"
        );
        if let Some(through) = store.plan_retention(Utc::now()).expect("计算裁剪边界") {
            assert!(
                through >= before.pruned_through,
                "第 {round} 轮边界不得回退"
            );
            assert!(through <= before.head_seq, "边界不得越过日志头");
            while store
                .delete_events_through(through, config.batch_rows)
                .expect("分批删行")
                > 0
            {}
        }
        let after = store.retention_state().expect("留存诊断");
        assert!(after.head_seq >= last_head, "第 {round} 轮 H 不得回退");
        assert!(
            after.pruned_through >= last_pruned,
            "第 {round} 轮 P 不得回退"
        );
        last_head = after.head_seq;
        last_pruned = after.pruned_through;
    }

    let final_state = store.retention_state().expect("留存诊断");
    assert_eq!(final_state.head_seq, 1_000, "H 恒等于最后一条事件序号");
    assert!(
        final_state.payload_bytes <= MAX_BYTES,
        "收敛后 payload 必须在预算内：{} > {}",
        final_state.payload_bytes,
        MAX_BYTES
    );
    assert!(final_state.row_count > 0, "不得把日志删空");
}

#[tokio::test]
async fn daemon_pass_prunes_and_reports() {
    let dir = TempDir::new().expect("临时目录");
    let config = aggressive();
    seed(&dir.path().join("soxu-daemon.db"), config, 5);

    let state =
        DaemonState::open_with_retention(Some(dir.path()), "http://127.0.0.1:0", false, config)
            .expect("打开守护进程状态");
    let report = state.run_event_retention_pass().await.expect("维护窗口");
    assert!(report.enabled);
    assert_eq!(report.published, Some(3));
    assert_eq!(report.deleted, 3);
    assert_eq!(report.batches, 2, "3 行按每批 2 行 ⇒ 2 批");
    assert!(report.checkpoint.is_some());
    assert!(!report.vacuumed, "默认不回收磁盘");
    assert!(report.stats.is_some());

    let after = state.retention_state().expect("留存诊断");
    assert_eq!(after.row_count, 2);
    assert_eq!(after.pruned_through, 3);
    assert_eq!(state.latest_seq().expect("读取日志头"), 5);

    // 第二轮已无新超量行：不再推进边界、不删行。
    let idle = state.run_event_retention_pass().await.expect("第二轮维护");
    assert_eq!(idle.published, None);
    assert_eq!(idle.deleted, 0);
    assert_eq!(idle.batches, 0);
}

/// #277：`CatchUpEvents` 响应显式携带裁剪边界，且三个字段与存储事实严格一致。
#[tokio::test]
async fn catch_up_events_response_reports_boundary_facts() {
    let dir = TempDir::new().expect("临时目录");
    let config = aggressive();
    seed(&dir.path().join("soxu-daemon.db"), config, 5);
    let state =
        DaemonState::open_with_retention(Some(dir.path()), "http://127.0.0.1:0", false, config)
            .expect("打开守护进程状态");
    state.run_event_retention_pass().await.expect("维护窗口");
    assert_eq!(state.retention_state().expect("留存诊断").pruned_through, 3);

    // after=0：真实断档，钳制到 P=3 并从最早保留行 4 续读。
    match state.catch_up_events(0, 100).expect("追平响应") {
        RpcResultData::Events {
            events,
            latest_seq,
            earliest_seq,
            clamped_from,
            truncated,
        } => {
            assert_eq!(latest_seq, 5);
            assert_eq!(earliest_seq, 4);
            assert_eq!(clamped_from, Some(0), "必须回报原请求值");
            assert!(truncated, "truncated 必须等价 clamped_from.is_some()");
            assert_eq!(
                events.iter().map(|env| env.seq).collect::<Vec<_>>(),
                vec![4, 5]
            );
        }
        other => panic!("必须返回 Events：{other:?}"),
    }

    // 钳制区间上界 earliest-2 = 2：仍回报原请求值。
    match state.catch_up_events(2, 100).expect("钳制区间响应") {
        RpcResultData::Events {
            earliest_seq,
            clamped_from,
            truncated,
            ..
        } => {
            assert_eq!(earliest_seq, 4);
            assert_eq!(clamped_from, Some(2));
            assert!(truncated);
        }
        other => panic!("必须返回 Events：{other:?}"),
    }

    // earliest-1 = 3 == P：请求的下一行正好是最早保留行，不得误报钳制。
    match state.catch_up_events(3, 100).expect("earliest-1 响应") {
        RpcResultData::Events {
            earliest_seq,
            clamped_from,
            truncated,
            ..
        } => {
            assert_eq!(earliest_seq, 4);
            assert_eq!(clamped_from, None);
            assert!(!truncated);
        }
        other => panic!("必须返回 Events：{other:?}"),
    }

    // earliest = 4：正常续读。
    match state.catch_up_events(4, 100).expect("earliest 响应") {
        RpcResultData::Events {
            clamped_from,
            events,
            ..
        } => {
            assert_eq!(clamped_from, None);
            assert_eq!(
                events.iter().map(|env| env.seq).collect::<Vec<_>>(),
                vec![5]
            );
        }
        other => panic!("必须返回 Events：{other:?}"),
    }

    // 追平到头部：空页且不钳制。
    match state.catch_up_events(5, 100).expect("after=H 响应") {
        RpcResultData::Events {
            events,
            earliest_seq,
            clamped_from,
            truncated,
            ..
        } => {
            assert!(events.is_empty());
            assert_eq!(earliest_seq, 4);
            assert_eq!(clamped_from, None);
            assert!(!truncated);
        }
        other => panic!("必须返回 Events：{other:?}"),
    }
}

#[tokio::test]
async fn daemon_pass_is_noop_when_disabled() {
    let dir = TempDir::new().expect("临时目录");
    let config = RetentionConfig {
        enabled: false,
        max_rows: 0,
        max_bytes: 0,
        min_age: Duration::ZERO,
        batch_rows: 2,
        vacuum: true,
        ..RetentionConfig::default()
    };
    seed(&dir.path().join("soxu-daemon.db"), config, 5);

    let state =
        DaemonState::open_with_retention(Some(dir.path()), "http://127.0.0.1:0", false, config)
            .expect("打开守护进程状态");
    let report = state.run_event_retention_pass().await.expect("维护窗口");
    assert!(!report.enabled);
    assert_eq!(report.deleted, 0);
    assert!(!report.vacuumed);
    assert_eq!(report.checkpoint, None, "关闭时连 checkpoint 都不做");
    assert_eq!(state.retention_state().expect("留存诊断").row_count, 5);
}

/// 自动阈值回收测试配置：小数据量即可跨过占比与字节阈值，冷却窗口较长便于验证节流。
fn auto_vacuum_config() -> RetentionConfig {
    RetentionConfig {
        enabled: true,
        max_rows: 2,
        max_bytes: DEFAULT_EVENT_MAX_BYTES,
        min_age: Duration::ZERO,
        batch_rows: 500,
        vacuum: false,
        auto_vacuum: true,
        vacuum_min_freelist_percent: 20,
        vacuum_min_reclaimable_bytes: 256 * 1024,
        vacuum_cooldown: Duration::from_secs(3_600),
    }
}

/// 长会话高频写入 + 批量裁剪后，维护窗口达到阈值应自动 `VACUUM` + `TRUNCATE`，
/// 并使主库文件与 WAL 明显收缩；冷却期内不得重复执行全库重建。
#[tokio::test]
async fn auto_vacuum_triggers_on_freelist_threshold_and_respects_cooldown() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = auto_vacuum_config();
    {
        let store = SqliteStore::open_with_retention(&path, config).expect("打开种子库");
        for _ in 0..200 {
            store
                .append_event(&bulky_event(16 * 1024))
                .expect("追加事件");
        }
        store.wal_checkpoint_passive().expect("回填 WAL");
    }
    let before_db = file_len(&path);
    let state =
        DaemonState::open_with_retention(Some(dir.path()), "http://127.0.0.1:0", false, config)
            .expect("打开守护进程状态");

    let first = state.run_event_retention_pass().await.expect("首轮维护");
    assert_eq!(first.deleted, 198, "批量裁剪应删除 198 行");
    assert!(first.vacuumed, "空闲页达到阈值时应自动执行 VACUUM");
    let stats = first.stats.expect("首轮维护后统计");
    assert_eq!(stats.freelist_count, 0, "自动 VACUUM 后 freelist 应清零");
    assert!(
        stats.allocated_bytes() < before_db,
        "自动 VACUUM 后主库分配空间应明显收缩：{} >= {}",
        stats.allocated_bytes(),
        before_db
    );
    assert!(
        file_len(&path) < before_db,
        "自动 VACUUM 后主库文件长度应小于裁剪前：{} >= {}",
        file_len(&path),
        before_db
    );
    assert_eq!(
        file_len(&wal_path(&path)),
        0,
        "TRUNCATE checkpoint 后 WAL 应收缩到 0"
    );

    // 冷却期内再次写入并裁剪：阈值仍会达到，但不得重复执行 VACUUM。
    {
        let writer = SqliteStore::open_with_retention(&path, config).expect("打开写入连接");
        for _ in 0..200 {
            writer
                .append_event(&bulky_event(16 * 1024))
                .expect("追加事件");
        }
        writer.wal_checkpoint_passive().expect("回填 WAL");
    }
    let second = state.run_event_retention_pass().await.expect("第二轮维护");
    assert!(second.deleted > 0, "第二轮应再次删除超量行");
    assert!(!second.vacuumed, "冷却期内不得重复执行 VACUUM");
    let stats = second.stats.expect("第二轮维护后统计");
    assert!(
        stats.freelist_count > 0,
        "未执行 VACUUM 时删行仍进入 freelist"
    );
    assert!(
        stats.reclaimable_bytes() >= config.vacuum_min_reclaimable_bytes,
        "阈值本身仍满足，冷却才是阻止重复 VACUUM 的唯一原因"
    );
}

/// 显式关闭自动回收后，即使 freelist 超过阈值也零执行。
#[tokio::test]
async fn auto_vacuum_disabled_never_executes() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = RetentionConfig {
        auto_vacuum: false,
        ..auto_vacuum_config()
    };
    {
        let store = SqliteStore::open_with_retention(&path, config).expect("打开种子库");
        for _ in 0..200 {
            store
                .append_event(&bulky_event(16 * 1024))
                .expect("追加事件");
        }
        store.wal_checkpoint_passive().expect("回填 WAL");
    }
    let state =
        DaemonState::open_with_retention(Some(dir.path()), "http://127.0.0.1:0", false, config)
            .expect("打开守护进程状态");
    let before_db = file_len(&path);
    let report = state.run_event_retention_pass().await.expect("维护窗口");
    assert!(report.deleted > 0, "留存裁剪仍应正常工作");
    assert!(!report.vacuumed, "关闭自动回收时不得执行 VACUUM");
    let stats = report.stats.expect("维护后统计");
    assert!(
        stats.freelist_count > 0,
        "关闭自动回收后空闲页应留在 freelist"
    );
    assert!(
        stats.reclaimable_bytes() >= config.vacuum_min_reclaimable_bytes,
        "阈值已满足，未执行只因自动回收被禁用"
    );
    assert_eq!(
        file_len(&path),
        before_db,
        "未执行 VACUUM 时主库文件长度不得变化"
    );
    assert!(
        !state.retention_state().expect("留存诊断").vacuum,
        "诊断应如实反映回收已禁用"
    );
}

/// 显式开启语义保持：即使自动阈值配置为不可达，删行后仍执行强制回收。
#[tokio::test]
async fn explicit_vacuum_switch_forces_reclaim_below_auto_threshold() {
    let dir = TempDir::new().expect("临时目录");
    let path = dir.path().join("soxu-daemon.db");
    let config = RetentionConfig {
        vacuum: true,
        vacuum_min_freelist_percent: 100,
        vacuum_min_reclaimable_bytes: u64::MAX,
        ..auto_vacuum_config()
    };
    seed(&path, config, 100);
    let state =
        DaemonState::open_with_retention(Some(dir.path()), "http://127.0.0.1:0", false, config)
            .expect("打开守护进程状态");
    let report = state.run_event_retention_pass().await.expect("维护窗口");
    assert_eq!(report.deleted, 98);
    assert!(report.vacuumed, "显式开启应忽略自动阈值直接回收");
    let stats = report.stats.expect("维护后统计");
    assert_eq!(stats.freelist_count, 0, "强制 VACUUM 后 freelist 应清零");
}
