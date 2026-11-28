//! 事件日志双序号留存与磁盘回收的集成回归（Issue #167）。
//!
//! 覆盖任务书 §6 的验收项：老库升级回填、`P-1/P/H/H+1`、追平收敛（钳制而非报错）、
//! 删空后日志头继续递增、删行中途崩溃后幂等续删、磁盘回收需显式开关、关闭开关不删行。

use chrono::Utc;
use soxu_daemon::DaemonState;
use soxu_daemon::store::{
    DEFAULT_EVENT_MAX_ROWS, DEFAULT_EVENT_MIN_AGE_SECS, EVENT_MAX_ROWS_ENV, EVENT_MIN_AGE_ENV,
    EVENT_RETENTION_ENV, EVENT_VACUUM_ENV, RetentionConfig, SqliteStore,
};
use soxu_protocol::{ActionableError, DaemonEvent, ErrorCode};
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

/// 激进留存：按行数上限裁剪，最短保留时长为 0（所有行都已「够老」）。
fn aggressive() -> RetentionConfig {
    RetentionConfig {
        enabled: true,
        max_rows: 2,
        min_age: Duration::ZERO,
        batch_rows: 2,
        vacuum: false,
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
    assert_eq!(
        default.min_age,
        Duration::from_secs(DEFAULT_EVENT_MIN_AGE_SECS)
    );
    assert!(!default.vacuum, "磁盘回收缺省关闭");

    let off = lookup(&[(EVENT_RETENTION_ENV, "off")]);
    assert!(!off.enabled);

    let tuned = lookup(&[
        (EVENT_RETENTION_ENV, "on"),
        (EVENT_MAX_ROWS_ENV, " 128 "),
        (EVENT_MIN_AGE_ENV, "60"),
        (EVENT_VACUUM_ENV, "yes"),
    ]);
    assert!(tuned.enabled);
    assert_eq!(tuned.max_rows, 128);
    assert_eq!(tuned.min_age, Duration::from_secs(60));
    assert!(tuned.vacuum);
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
        min_age: Duration::ZERO,
        batch_rows: 2,
        vacuum: true,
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

#[tokio::test]
async fn daemon_pass_is_noop_when_disabled() {
    let dir = TempDir::new().expect("临时目录");
    let config = RetentionConfig {
        enabled: false,
        max_rows: 0,
        min_age: Duration::ZERO,
        batch_rows: 2,
        vacuum: true,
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
