//! 页签模型回归：状态映射、弹性几何与关闭语义。

use super::*;
use chrono::Utc;
use soxu_protocol::{PermissionLevel, SessionTarget};

fn summary(id: &str, title: &str, bucket: WorkspaceBucket) -> SessionSummary {
    SessionSummary {
        session_id: id.to_owned(),
        target: SessionTarget::QuickChat {
            chat_id: "q1".to_owned(),
        },
        title: title.to_owned(),
        agent_id: "codex".to_owned(),
        model_id: "gpt".to_owned(),
        thinking: None,
        permission: PermissionLevel::Ask,
        lifecycle: TurnLifecycleState::Idle,
        bucket,
        archived: false,
        native_session_id: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

#[test]
fn status_resolves_from_bucket_and_lifecycle() {
    assert_eq!(
        TabStatus::resolve(WorkspaceBucket::Done, TurnLifecycleState::Running),
        TabStatus::Running,
        "运行中的回合优先于状态桶"
    );
    assert_eq!(
        TabStatus::resolve(WorkspaceBucket::Done, TurnLifecycleState::Preparing),
        TabStatus::Running
    );
    assert_eq!(
        TabStatus::resolve(WorkspaceBucket::NeedsInput, TurnLifecycleState::Idle),
        TabStatus::NeedsInput
    );
    assert_eq!(
        TabStatus::resolve(WorkspaceBucket::Failed, TurnLifecycleState::Idle),
        TabStatus::Failed
    );
    for status in [
        TabStatus::Running,
        TabStatus::NeedsInput,
        TabStatus::Failed,
        TabStatus::Attention,
        TabStatus::Idle,
    ] {
        assert!(!status.label().is_empty());
    }
}

#[test]
fn empty_summary_title_falls_back_to_agent() {
    let tab = SessionTab::from_summary(&summary("s1", "   ", WorkspaceBucket::Done));
    assert_eq!(tab.title, "codex 会话");
}

#[test]
fn sync_adds_updates_and_removes_by_id() {
    let mut tabs = SessionTabs::new();
    assert!(tabs.is_empty());

    let first = vec![
        summary("s1", "协议", WorkspaceBucket::Running),
        summary("s2", "桌面", WorkspaceBucket::Done),
    ];
    assert!(tabs.sync_from_sessions(&first));
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs.active_id(), Some("s1"), "首次同步选中首行");
    assert_eq!(tabs.tab("s1").map(|t| t.status), Some(TabStatus::Running));

    // 选中态跨刷新保持（不回到首行）。
    assert!(tabs.activate("s2"));
    let updated = vec![
        summary("s1", "协议", WorkspaceBucket::Failed),
        summary("s2", "桌面", WorkspaceBucket::Done),
        summary("s3", "移动", WorkspaceBucket::Attention),
    ];
    assert!(tabs.sync_from_sessions(&updated));
    assert_eq!(tabs.active_id(), Some("s2"), "选中态必须按 ID 保持");
    assert_eq!(
        tabs.tab("s1").map(|t| t.status),
        Some(TabStatus::Failed),
        "状态必须随快照更新"
    );

    // 选中会话消失 → 回落到首行。
    let shrunk = vec![summary("s1", "协议", WorkspaceBucket::Failed)];
    assert!(tabs.sync_from_sessions(&shrunk));
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs.active_id(), Some("s1"));

    // 全部归档 → 空页签条，选中态清空。
    let mut archived = summary("s1", "协议", WorkspaceBucket::Failed);
    archived.archived = true;
    assert!(tabs.sync_from_sessions(&[archived]));
    assert!(tabs.is_empty());
    assert_eq!(tabs.active_id(), None);
}

#[test]
fn closing_selects_neighbour_then_clears_on_last() {
    let mut tabs = SessionTabs::new();
    for (id, title) in [("s1", "一"), ("s2", "二"), ("s3", "三")] {
        tabs.open(SessionTab::new(id, title, "codex", TabStatus::Idle));
    }
    assert!(tabs.activate("s2"));

    // 关中间选中项 → 落到右邻。
    assert_eq!(
        tabs.close("s2"),
        TabCloseOutcome::Closed {
            active: Some("s3".to_owned())
        }
    );
    assert_eq!(tabs.active_id(), Some("s3"));

    // 关右端选中项 → 落到左邻。
    assert_eq!(
        tabs.close("s3"),
        TabCloseOutcome::Closed {
            active: Some("s1".to_owned())
        }
    );

    // 关最后一个 → ClosedLast，选中态清空且不 panic。
    assert_eq!(tabs.close("s1"), TabCloseOutcome::ClosedLast);
    assert!(tabs.is_empty());
    assert_eq!(tabs.active_id(), None);
    assert_eq!(tabs.close("s1"), TabCloseOutcome::NotFound);
    assert_eq!(tabs.close_active(), TabCloseOutcome::NotFound);
    assert_eq!(tabs.cycle_active(1), None, "空页签条不得循环出悬空 ID");
}

#[test]
fn open_is_idempotent_and_updates_in_place() {
    let mut tabs = SessionTabs::new();
    assert!(tabs.open(SessionTab::new("s1", "旧标题", "codex", TabStatus::Idle)));
    assert!(!tabs.open(SessionTab::new("s1", "新标题", "codex", TabStatus::Running)));
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs.tab("s1").map(|t| t.title.as_str()), Some("新标题"));
    assert_eq!(tabs.active_id(), Some("s1"));
    assert!(!tabs.activate("missing"));
}

#[test]
fn cycle_wraps_both_directions() {
    let mut tabs = SessionTabs::new();
    for id in ["s1", "s2", "s3"] {
        tabs.open(SessionTab::new(id, id, "codex", TabStatus::Idle));
    }
    assert_eq!(tabs.active_id(), Some("s3"));
    assert_eq!(tabs.cycle_active(1), Some("s1"));
    assert_eq!(tabs.cycle_active(-1), Some("s3"));
}

#[test]
fn geometry_shrinks_then_scrolls() {
    let mut tabs = SessionTabs::new();
    let empty = tabs.geometry(800.0);
    assert_eq!(empty.tab_width, 0.0);
    assert!(!empty.scrollable);

    tabs.open(SessionTab::new("s1", "一", "codex", TabStatus::Idle));
    let single = tabs.geometry(800.0);
    assert_eq!(single.tab_width, TAB_MAX_WIDTH_PX, "宽屏必须钳制到最大宽");
    assert!(!single.scrollable);

    for id in ["s2", "s3"] {
        tabs.open(SessionTab::new(id, id, "codex", TabStatus::Idle));
    }
    // 3 个页签、700 可用（扣右侧固定操作组 100 后为 600）：按 flex-1 均分到 200，
    // 仍在 [basis, max] 区间内，因此不产生横向滚动。
    let three = tabs.geometry(700.0);
    assert!(
        (three.tab_width - (700.0 - crate::ui::tabs::TAB_FIXED_ACTIONS_WIDTH_PX) / 3.0).abs()
            < 0.01,
        "{three:?}"
    );
    assert!(three.tab_width >= TAB_BASIS_PX && three.tab_width <= TAB_MAX_WIDTH_PX);
    assert!(!three.scrollable);
    // 固定操作组加宽后，640 可用宽度下 3 个页签收窄到 180 但仍高于最小宽，保持不滚动。
    let three_narrow = tabs.geometry(640.0);
    assert!(
        (three_narrow.tab_width - (640.0 - crate::ui::tabs::TAB_FIXED_ACTIONS_WIDTH_PX) / 3.0)
            .abs()
            < 0.01,
        "{three_narrow:?}"
    );
    assert!(three_narrow.tab_width >= TAB_MIN_WIDTH_PX && !three_narrow.scrollable);

    // 8 个页签、300 可用：均分 33.5 → 钳到 116 并转为横向滚动。
    for index in 4..=8 {
        tabs.open(SessionTab::new(
            format!("s{index}"),
            index.to_string(),
            "codex",
            TabStatus::Idle,
        ));
    }
    let crowded = tabs.geometry(300.0);
    assert_eq!(crowded.tab_width, TAB_MIN_WIDTH_PX);
    assert!(crowded.scrollable);
    assert!((crowded.content_width - TAB_MIN_WIDTH_PX * 8.0).abs() < 0.5);
}
