//! 时间线视图状态机：快照写入、滚动与展开（纯状态，无渲染）。
//!
//! Wave C 拆解自 `view/mod.rs`，保持 `apply_snapshot` / 滚动 / 折叠逻辑与渲染分离，
//! 便于单测直接驱动状态而不启动 GPUI 帧。

use std::collections::BTreeSet;

use gpui::Context;

use crate::timeline::cadence::DeltaKind;
use crate::timeline::model::{RowId, TimelineRowTarget, TimelineSnapshot};
use crate::timeline::window;

use super::{TimelineView, VIEWPORT_HEIGHT_EPSILON_PX, layout_for};

impl TimelineView {
    /// 写入新快照。
    ///
    /// - 与当前快照指针相同（`Rc::ptr_eq`）时直接返回 `false`，**不触发重绘**；
    /// - 原本贴底时保持尾部跟随，否则保持当前滚动位置（流式追加不推动视口）；
    /// - 会话重置（`reset_generation` 变化）时清空行展开态缓存。
    pub fn apply_snapshot(&mut self, snapshot: TimelineSnapshot, cx: &mut Context<Self>) -> bool {
        if self.snapshot == snapshot {
            return false;
        }
        let live_rows = snapshot
            .rows()
            .iter()
            .map(|row| row.id)
            .collect::<BTreeSet<_>>();
        let live_approvals = snapshot
            .rows()
            .iter()
            .filter_map(|row| match snapshot.target(row.id) {
                Some(TimelineRowTarget::Approval(target)) => Some(target.approval_id.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let live_asks = snapshot
            .rows()
            .iter()
            .filter_map(|row| match snapshot.target(row.id) {
                Some(TimelineRowTarget::Ask(target)) => Some(target.request_id.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        // 远端消解（未经本地点击）的卡片也要从进入审计态时开始计时，而不是每次
        // 渲染都以「此刻」作为起点（否则进度永远停在 0 并持续请求动画帧）。
        let resolved_approvals: Vec<String> = snapshot
            .rows()
            .iter()
            .filter_map(|row| match snapshot.target(row.id) {
                Some(TimelineRowTarget::Approval(target)) if target.audit.is_some() => {
                    Some(target.approval_id.clone())
                }
                _ => None,
            })
            .collect();
        let resolved_asks: Vec<String> = snapshot
            .rows()
            .iter()
            .filter_map(|row| match snapshot.target(row.id) {
                Some(TimelineRowTarget::Ask(target)) if target.submitted_at.is_some() => {
                    Some(target.request_id.clone())
                }
                _ => None,
            })
            .collect();
        let viewport = self.viewport_height;
        let follow_tail =
            window::is_at_bottom(self.scroll_offset, self.metrics.total_height(), viewport);
        let reset = self.snapshot.reset_generation() != snapshot.reset_generation();
        let live_turn_count = snapshot.turns().len();
        self.snapshot = snapshot;
        if reset {
            self.expanded.clear();
            self.hovered_turn = None;
            self.approval_ui.clear();
            self.approval_focus_attempted.clear();
            self.approval_focus_pending.clear();
            self.ask_ui.clear();
            self.text_fields.clear();
            self.card_focuses.clear();
            self.collapsibles.clear();
            self.pending_card_heights.borrow_mut().clear();
            self.collapse_started.clear();
            self.quote.clear();
            self.live_steps_expanded = false;
            self.extras.context_menu = None;
            self.extras.message_bounds.clear();
        } else {
            self.expanded.retain(|row_id, _| live_rows.contains(row_id));
            self.collapsibles
                .retain(|row_id, _| live_rows.contains(row_id));
            self.pending_card_heights
                .borrow_mut()
                .retain(|row_id, _| live_rows.contains(row_id));
            self.approval_ui
                .retain(|approval_id, _| live_approvals.contains(approval_id));
            self.approval_focus_attempted
                .retain(|approval_id| live_approvals.contains(approval_id));
            self.approval_focus_pending
                .retain(|approval_id| live_approvals.contains(approval_id));
            self.ask_ui
                .retain(|request_id, _| live_asks.contains(request_id));
            self.collapse_started
                .retain(|id, _| live_approvals.contains(id) || live_asks.contains(id));
            self.text_fields.retain(|key, _| {
                if let Some(approval_id) = key.strip_prefix("approval-guidance:") {
                    live_approvals.contains(approval_id)
                } else if let Some(rest) = key.strip_prefix("ask-custom:") {
                    live_asks.iter().any(|request_id| {
                        rest.strip_prefix(request_id)
                            .is_some_and(|suffix| suffix.starts_with(':'))
                    })
                } else {
                    false
                }
            });
            self.card_focuses.retain(|key, _| {
                for prefix in [
                    "checkpoint:",
                    "tool-head:",
                    "tool-copy:",
                    "generic-card:",
                    "message-row:",
                    "msg-action:",
                ] {
                    if let Some(value) = key.strip_prefix(prefix) {
                        return value
                            .split(':')
                            .next()
                            .and_then(|value| value.parse::<RowId>().ok())
                            .is_some_and(|row_id| live_rows.contains(&row_id));
                    }
                }
                for prefix in [
                    "approval-head:",
                    "approval-reject:",
                    "approval-session:",
                    "approval-once:",
                    "approval-confirm-reject:",
                ] {
                    if let Some(approval_id) = key.strip_prefix(prefix) {
                        return live_approvals.contains(approval_id);
                    }
                }
                for prefix in [
                    "ask-head:",
                    "ask-option:",
                    "ask-previous:",
                    "ask-next:",
                    "ask-submit:",
                ] {
                    if let Some(rest) = key.strip_prefix(prefix) {
                        return live_asks.iter().any(|request_id| {
                            rest == request_id
                                || rest
                                    .strip_prefix(request_id)
                                    .is_some_and(|suffix| suffix.starts_with(':'))
                        });
                    }
                }
                if let Some(index) = key.strip_prefix("rail-tick:") {
                    return index
                        .parse::<usize>()
                        .is_ok_and(|index| index < live_turn_count);
                }
                false
            });
        }
        (self.metrics, self.turn_tops) = layout_for(&self.snapshot, &self.expanded);
        let now = cx.background_executor().now();
        for approval_id in resolved_approvals {
            self.collapse_started.entry(approval_id).or_insert(now);
        }
        for request_id in resolved_asks {
            self.collapse_started.entry(request_id).or_insert(now);
        }
        self.scroll_offset = window::offset_after_append(
            self.scroll_offset,
            follow_tail,
            self.metrics.total_height(),
            viewport,
        );
        self.list_sync_pending = true;
        self.rail_focus
            .set_target_count(self.snapshot.turns().len());
        cx.notify();
        true
    }

    /// 记录一条流式增量（不重绘）。
    pub fn observe_delta(&mut self, at_ms: u64, kind: DeltaKind, bytes: usize) {
        self.cadence.observe(at_ms, kind, bytes);
    }

    /// 到达量化窗口边界时提交一次：返回是否真的产生了一次提交（调用方据此 `notify`）。
    pub fn commit_due(&mut self, now_ms: u64) -> bool {
        self.cadence.try_commit(now_ms).is_some()
    }

    /// 更新渲染高度，并在原视口贴底时让新视口继续贴住尾部。
    pub(super) fn sync_viewport_height(&mut self, height: f32) -> bool {
        let height = height.max(0.0);
        if (self.viewport_height - height).abs() <= VIEWPORT_HEIGHT_EPSILON_PX {
            self.viewport_height = height;
            return false;
        }
        let total = self.metrics.total_height();
        let follow_tail = window::is_at_bottom(self.scroll_offset, total, self.viewport_height);
        self.viewport_height = height;
        self.scroll_offset =
            window::offset_after_append(self.scroll_offset, follow_tail, total, height);
        self.list_sync_pending = true;
        true
    }

    /// 按像素滚动；返回是否发生变化。
    pub fn scroll_by(&mut self, delta: f32) -> bool {
        let total = self.metrics.total_height();
        let next = window::clamped_offset(self.scroll_offset + delta, total, self.viewport_height);
        if (next - self.scroll_offset).abs() <= f32::EPSILON {
            return false;
        }
        self.scroll_offset = next;
        self.list_sync_pending = true;
        true
    }

    /// 跳转到底部。
    pub fn jump_to_bottom(&mut self) -> bool {
        let total = self.metrics.total_height();
        let next = window::offset_after_append(0.0, true, total, self.viewport_height);
        if (next - self.scroll_offset).abs() <= f32::EPSILON {
            return false;
        }
        self.scroll_offset = next;
        self.list_sync_pending = true;
        true
    }

    /// 跳转到第 `index` 轮顶部；越界返回 `false` 且保持原位置。
    pub fn jump_to_turn(&mut self, index: usize) -> bool {
        let total = self.metrics.total_height();
        let Some(next) =
            crate::timeline::rail::jump_offset(&self.turn_tops, index, self.viewport_height, total)
        else {
            return false;
        };
        let changed = (next - self.scroll_offset).abs() > f32::EPSILON;
        self.scroll_offset = next;
        self.active_turn = Some(index);
        self.list_sync_pending = true;
        changed
    }

    /// 切换某行的展开态；返回新的展开态。
    pub fn toggle_row(&mut self, id: RowId) -> bool {
        let (row_index, current) = self
            .snapshot
            .rows()
            .iter()
            .enumerate()
            .find(|(_, row)| row.id == id)
            .map(|(index, row)| (index, self.is_row_expanded(row)))
            .unwrap_or((usize::MAX, false));
        let next = !current;
        self.expanded.insert(id, next);
        if let Some(state) = self.collapsibles.get(&id) {
            let _ = state;
        }
        let old_top = self.metrics.top_of(row_index);
        let old_height = self.metrics.height(row_index);
        (self.metrics, self.turn_tops) = layout_for(&self.snapshot, &self.expanded);
        let height_delta = self.metrics.height(row_index) - old_height;
        if row_index != usize::MAX && old_top < self.scroll_offset - 0.5 {
            self.scroll_offset = window::anchor_offset(
                self.scroll_offset,
                height_delta,
                self.metrics.total_height(),
                self.viewport_height,
            );
        } else {
            self.scroll_offset = window::clamped_offset(
                self.scroll_offset,
                self.metrics.total_height(),
                self.viewport_height,
            );
        }
        self.list_sync_pending = true;
        next
    }
}
