//! 时间线视图的增量交互状态：时间戳、消息操作浮层与消息行锚点。

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use gpui::{AppContext as _, Bounds, Context, Entity, Pixels, Point};
use soxu_protocol::TimestampFormatMode;
use soxu_ui::popup::{MenuState, PopupState};

use crate::timeline::model::RowId;
use crate::timeline::timestamp::RowTimestamps;

/// 当前打开的右键上下文菜单目标。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ContextMenuTarget {
    pub(super) row_id: RowId,
    pub(super) position: Point<Pixels>,
}

/// 按需创建的浮层状态实体（无 GPUI 上下文的纯逻辑测试可保持 `None`）。
pub(super) struct ContextEntities {
    pub(super) popup: Entity<PopupState>,
    pub(super) menu: Entity<MenuState>,
}

/// 增量交互状态。
pub(super) struct TimelineExtras {
    pub(super) timestamps: RowTimestamps,
    pub(super) timestamp_now: DateTime<Utc>,
    pub(super) timestamp_format: TimestampFormatMode,
    pub(super) context_menu: Option<ContextMenuTarget>,
    pub(super) context_entities: Option<ContextEntities>,
    pub(super) message_bounds: BTreeMap<RowId, Bounds<Pixels>>,
}

impl TimelineExtras {
    pub(super) fn empty() -> Self {
        Self {
            timestamps: RowTimestamps::new(),
            timestamp_now: Utc::now(),
            timestamp_format: TimestampFormatMode::Relative,
            context_menu: None,
            context_entities: None,
            message_bounds: BTreeMap::new(),
        }
    }

    pub(super) fn entities(&mut self, cx: &mut Context<super::TimelineView>) -> &ContextEntities {
        self.context_entities
            .get_or_insert_with(|| ContextEntities {
                popup: cx.new(PopupState::new),
                menu: cx.new(|_| MenuState::new()),
            })
    }
}
