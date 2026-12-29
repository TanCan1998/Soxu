//! 时间线时间戳投影：把会话消息的 `created_at` 映射到稳定行 ID，并按偏好格式化。

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use soxu_protocol::{TimestampFormatMode, TurnMessageRole, TurnMessageSnapshot};

use crate::timeline::model::RowId;

/// 行时间戳表：`RowId` → 消息创建时刻。
pub type RowTimestamps = BTreeMap<RowId, DateTime<Utc>>;

/// 与快照投影同源的稳定行 ID：FNV-1a 64 位并保留低 63 位。
pub fn stable_row_id(prefix: &str, key: &str) -> RowId {
    if key.is_empty() {
        return stable_id(prefix).max(1);
    }
    stable_id(&format!("{prefix}:{key}")).max(1)
}

fn stable_id(value: &str) -> RowId {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash & 0x7fff_ffff_ffff_ffff
}

/// 从会话消息集合投影消息行时间戳（用户 / 助手 / 系统消息）。
pub fn message_timestamps(messages: &BTreeMap<String, TurnMessageSnapshot>) -> RowTimestamps {
    let mut out = RowTimestamps::new();
    for message in messages.values() {
        let prefix = match message.role {
            TurnMessageRole::User => "user",
            TurnMessageRole::Assistant | TurnMessageRole::System => "assistant",
        };
        let id = stable_row_id(prefix, &message.message_id);
        out.insert(id, message.created_at);
    }
    out
}

/// 按偏好格式渲染行时间戳：相对时间（分/小时/天）或绝对时间（`HH:MM:SS`）。
pub fn format_timestamp(
    time: DateTime<Utc>,
    now: DateTime<Utc>,
    mode: TimestampFormatMode,
) -> String {
    match mode {
        TimestampFormatMode::Absolute => time.format("%H:%M:%S").to_string(),
        TimestampFormatMode::Relative => {
            let seconds = (now - time).num_seconds().max(0);
            if seconds < 60 {
                crate::i18n::tr("timeline.time.just_now").to_owned()
            } else if seconds < 3_600 {
                crate::i18n::tf(
                    "timeline.time.minutes_ago",
                    &[("minutes", (seconds / 60).to_string())],
                )
            } else if seconds < 86_400 {
                crate::i18n::tf(
                    "timeline.time.hours_ago",
                    &[("hours", (seconds / 3_600).to_string())],
                )
            } else {
                crate::i18n::tf(
                    "timeline.time.days_ago",
                    &[("days", (seconds / 86_400).to_string())],
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(secs: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(secs, 0)
            .single()
            .expect("valid timestamp")
    }

    #[test]
    fn relative_and_absolute_formats_switch_cleanly() {
        let now = at(1_700_000_000);
        let earlier = at(1_700_000_000 - 125);
        assert_eq!(
            format_timestamp(earlier, now, TimestampFormatMode::Relative),
            crate::i18n::tf("timeline.time.minutes_ago", &[("minutes", "2".to_owned())])
        );
        assert_eq!(
            format_timestamp(earlier, now, TimestampFormatMode::Absolute),
            earlier.format("%H:%M:%S").to_string()
        );
        assert_eq!(
            format_timestamp(now, now, TimestampFormatMode::Relative),
            crate::i18n::tr("timeline.time.just_now")
        );
    }

    #[test]
    fn stable_row_id_matches_runtime_snapshot() -> Result<(), Box<dyn std::error::Error>> {
        use soxu_protocol::{
            DaemonEvent, SessionSummary, SessionTarget, StateSnapshot, TurnLifecycleState,
            WorkspaceBucket,
        };
        let mut runtime = crate::ui::session_runtime::SessionRuntime::new();
        runtime.apply_snapshot(&StateSnapshot {
            sessions: vec![SessionSummary {
                session_id: "s1".into(),
                target: SessionTarget::QuickChat {
                    chat_id: "q1".into(),
                },
                title: "t".into(),
                agent_id: "codex".into(),
                model_id: "m".into(),
                thinking: None,
                permission: Default::default(),
                lifecycle: TurnLifecycleState::Idle,
                bucket: WorkspaceBucket::Done,
                archived: false,
                native_session_id: None,
                created_at: at(1),
                updated_at: at(1),
            }],
            ..StateSnapshot::default()
        });
        let message = TurnMessageSnapshot {
            message_id: "a1".into(),
            session_id: "s1".into(),
            turn_index: 0,
            role: TurnMessageRole::Assistant,
            author: "codex".into(),
            model_id: None,
            thinking: None,
            text: "done".into(),
            chips: Vec::new(),
            steer_badge: None,
            reasoning_duration_sec: None,
            reasoning_steps: Vec::new(),
            tools: Vec::new(),
            handoff_anchor: None,
            checkpoint: None,
            created_at: at(1_700_000_000),
        };
        runtime.apply_event(&DaemonEvent::TurnMessageUpserted(message));
        let snapshot = runtime.timeline_snapshot("s1");
        assert_eq!(
            snapshot.rows().first().map(|row| row.id),
            Some(stable_row_id("assistant", "a1"))
        );
        Ok(())
    }
}
