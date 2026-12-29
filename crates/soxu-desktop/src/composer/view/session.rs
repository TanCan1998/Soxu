//! 输入舱会话同步、草稿落盘与浮层开关等状态操作。
//!
//! 从 `view/mod.rs` 拆出，保持「构造与只读访问」和「写状态」分离：本文件只处理
//! 协议快照同步、队列权威事件、发送回执、草稿防抖落盘与选择器能力切换。

use gpui::{Context, FocusHandle, Window};
use soxu_protocol::{
    ComposerChip, PermissionLevel, QueuedMessageItem, SessionSummary, StateSnapshot,
};

use super::support;
use super::{ComposerEvent, ComposerView, PermissionState};
use crate::composer::draft::DRAFT_DEBOUNCE;

impl ComposerView {
    /// 用真实快照同步会话、权限、模型、思考、生命周期、遥测与变更摘要。
    ///
    /// 队列没有快照字段，只由 `QueueUpdated` 事件维护；这里刻意不清空旧事件结果。
    pub fn sync_snapshot(
        &mut self,
        snapshot: &StateSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agents = snapshot.agents.clone();
        self.models = snapshot.models.clone();
        for summary in &snapshot.sessions {
            let agent = snapshot
                .agents
                .iter()
                .find(|agent| agent.agent_id == summary.agent_id);
            let available_permissions = agent
                .map(|agent| {
                    agent
                        .permissions
                        .iter()
                        .map(|permission| permission.id)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let diff_stat = support::workspace_for_session(snapshot, &summary.target)
                .map(|workspace| workspace.diff_stat.as_str())
                .unwrap_or("");
            let changes = support::parse_change_summary(diff_stat);
            let workspace_label = support::workspace_for_session(snapshot, &summary.target)
                .map(|workspace| workspace.branch.clone())
                .unwrap_or_else(support::quick_chat_label);
            let session = self.sessions.entry(summary.session_id.clone()).or_default();
            session.target = Some(summary.target.clone());
            session.agent_id = summary.agent_id.clone();
            session.model_id = summary.model_id.clone();
            session.thinking = summary.thinking;
            session.lifecycle = summary.lifecycle;
            session.workspace_label = workspace_label;
            session.state.phase = summary.lifecycle;
            session.state.changes = changes;
            session.state.handoff.set_diff_file_count(changes.files);
            if !available_permissions.is_empty() {
                let mut permission = PermissionState::for_agent(available_permissions);
                permission.try_set(summary.permission);
                session.state.permission = permission;
            } else {
                session.state.permission = PermissionState::new();
                session.state.permission.try_set(summary.permission);
            }
        }
        if self.active_session.is_none() && !snapshot.sessions.is_empty() {
            let first = snapshot.sessions[0].session_id.clone();
            self.set_active_session(Some(&first), window, cx);
        }
        cx.notify();
    }

    /// 服务端会话摘要更新。
    pub fn update_session(&mut self, summary: &SessionSummary, cx: &mut Context<Self>) {
        let session = self.sessions.entry(summary.session_id.clone()).or_default();
        session.target = Some(summary.target.clone());
        session.agent_id = summary.agent_id.clone();
        session.model_id = summary.model_id.clone();
        session.thinking = summary.thinking;
        session.lifecycle = summary.lifecycle;
        session.state.phase = summary.lifecycle;
        if summary.permission != session.state.permission.current() {
            session.state.permission.try_set(summary.permission);
        }
        cx.notify();
    }

    /// 服务端队列事件是队列权威来源。
    pub fn update_queue(
        &mut self,
        session_id: &str,
        queued: Vec<QueuedMessageItem>,
        cx: &mut Context<Self>,
    ) {
        let session = self.sessions.entry(session_id.to_owned()).or_default();
        session.queue = queued;
        session.queue_seen = true;
        cx.notify();
    }

    /// 更新当前会话遥测。
    pub fn update_telemetry(
        &mut self,
        session_id: &str,
        stats: soxu_protocol::SessionTelemetryStats,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.state.stats = stats;
            cx.notify();
        }
    }

    /// 发送成功：仅移除已发送前缀，保留后续输入及其补全。
    pub fn submit_succeeded(
        &mut self,
        session_id: &str,
        submitted: &str,
        submitted_chips: &[ComposerChip],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_session.as_deref() != Some(session_id) {
            return;
        }
        let current = self.editor().read(cx).value().to_string();
        let next = support::strip_submitted_prefix(&current, submitted);
        if next != current {
            self.sync_autocomplete_after_ack(&current, &next);
            self.editor().update(cx, |editor, cx| {
                editor.set_value(next.clone(), window, cx);
            });
        }
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.state.set_draft(next);
            for chip in submitted_chips {
                session.state.chips.remove(&chip.id);
            }
        }
        self.note_draft_changed(window, cx);
        self.set_inline_status_source(true, support::status_sent_source(), cx);
    }

    /// 首条消息确认后清理已发送的空态草稿内容及标签，保留后续编辑。
    pub fn quick_chat_submit_succeeded(
        &mut self,
        submitted: &str,
        chips: &[ComposerChip],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = if self.active_session.is_none() {
            self.draft_text(cx)
        } else {
            self.sessionless_draft.clone()
        };
        let remaining = support::strip_submitted_prefix(&current, submitted);
        if self.active_session.is_none() && remaining != current {
            self.sync_autocomplete_after_ack(&current, &remaining);
            self.editor().update(cx, |editor, cx| {
                editor.set_value(remaining.clone(), window, cx);
            });
        }
        self.sessionless_draft = remaining;
        for chip in chips {
            self.sessionless_chips.remove(&chip.id);
        }
        cx.notify();
    }

    fn sync_autocomplete_after_ack(&mut self, current: &str, remaining: &str) {
        let next = self.autocomplete_for(remaining);
        if remaining.is_empty() || next != self.autocomplete_for(current) {
            self.autocomplete = next;
        }
    }

    /// 发送失败（原始外部文本）：草稿原样保留，只更新内联状态。
    pub fn submit_failed(&mut self, message: impl AsRef<str>, cx: &mut Context<Self>) {
        self.set_inline_status_raw(false, message.as_ref());
        cx.notify();
    }

    /// 发送失败（结构化 UI 文案）。
    pub fn submit_failed_source(
        &mut self,
        source: crate::i18n::LocalizedSource,
        cx: &mut Context<Self>,
    ) {
        self.set_inline_status_source(false, source, cx);
    }

    /// 壳层级提示同步到输入舱可见区域（原始文本）。
    pub fn show_notice(&mut self, message: impl AsRef<str>, cx: &mut Context<Self>) {
        self.set_inline_status_raw(false, message.as_ref());
        cx.notify();
    }

    /// 壳层级提示（结构化 UI 文案）。
    pub fn show_notice_source(
        &mut self,
        source: crate::i18n::LocalizedSource,
        cx: &mut Context<Self>,
    ) {
        self.set_inline_status_source(false, source, cx);
    }

    /// 两阶段打断等待期间的进度提示（原始文本）。
    pub fn show_pending(&mut self, message: impl AsRef<str>, cx: &mut Context<Self>) {
        self.set_inline_status_raw(true, message.as_ref());
        cx.notify();
    }

    /// 两阶段打断等待期间的进度提示（结构化 UI 文案）。
    pub fn show_pending_source(
        &mut self,
        source: crate::i18n::LocalizedSource,
        cx: &mut Context<Self>,
    ) {
        self.set_inline_status_source(true, source, cx);
    }

    /// 权限切换成功/失败。失败时只有仍停在请求档位才回滚，避免覆盖后续操作。
    pub fn permission_settled(
        &mut self,
        session_id: &str,
        requested: PermissionLevel,
        previous: Option<PermissionLevel>,
        succeeded: bool,
        cx: &mut Context<Self>,
    ) {
        self.switch_pending.remove(session_id);
        if !succeeded
            && let (Some(previous), Some(session)) = (previous, self.sessions.get_mut(session_id))
        {
            support::rollback_permission_if_unchanged(
                &mut session.state.permission,
                requested,
                previous,
            );
        }
        let source = if succeeded {
            support::permission_changed_source(requested)
        } else {
            support::permission_rolled_back_source(previous)
        };
        self.set_inline_status_source(succeeded, source, cx);
    }

    /// 队列取消失败：按原始位置恢复服务端权威条目。
    pub fn restore_queue_item(
        &mut self,
        session_id: &str,
        index: usize,
        item: QueuedMessageItem,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            support::restore_queued_item_at(&mut session.queue, index, item);
        }
        cx.notify();
    }

    /// 队列提级失败：恢复整张事件权威快照。
    pub fn restore_queue(
        &mut self,
        session_id: &str,
        queue: Vec<QueuedMessageItem>,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            support::replace_queue_snapshot(&mut session.queue, queue);
        }
        cx.notify();
    }

    /// 把队列条目回填到输入舱。
    pub fn refill_queued(
        &mut self,
        session_id: &str,
        queued_text: String,
        chips: Vec<ComposerChip>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_session = self.active_session.as_deref() == Some(session_id);
        if same_session {
            self.editor().update(cx, |editor, cx| {
                editor.set_value(queued_text.clone(), window, cx);
            });
        }
        if let Some(session) = self.sessions.get_mut(session_id) {
            let mut chip_set = crate::composer::ChipSet::new();
            for chip in chips {
                chip_set.push(chip);
            }
            session.state.chips = chip_set;
            session.state.set_draft(queued_text);
        }
        if same_session {
            let source = crate::i18n::LocalizedSource::from_localized(
                crate::i18n::composer_text::STATUS_QUEUE_REFILLED,
            );
            self.inline_status = Some((true, source.render()));
            self.inline_status_source = Some(source);
        }
        cx.notify();
    }

    /// 队列条目加载完成但服务端尚未下发 `QueueUpdated` 时显示明确空态。
    pub fn queue_awaited(&self, session_id: &str) -> bool {
        self.sessions
            .get(session_id)
            .is_none_or(|session| !session.queue_seen)
    }

    #[cfg(test)]
    pub(crate) fn queued_messages(&self, session_id: &str) -> &[QueuedMessageItem] {
        self.sessions
            .get(session_id)
            .map_or(&[], |session| session.queue.as_slice())
    }

    pub(crate) fn current_session(&self) -> Option<&super::SessionComposer> {
        self.active_session
            .as_deref()
            .and_then(|id| self.sessions.get(id))
    }

    pub(crate) fn current_session_mut(&mut self) -> Option<&mut super::SessionComposer> {
        let id = self.active_session.clone()?;
        self.sessions.get_mut(&id)
    }

    pub(crate) fn focus_for(
        &mut self,
        key: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        let key = key.into();
        if let Some(handle) = self.control_focuses.get(&key) {
            return handle.clone();
        }
        let handle = cx.focus_handle();
        self.control_focuses.insert(key, handle.clone());
        handle
    }

    /// 记录一次编辑并重启 `250ms` 防抖计时；新计时覆盖旧计时即天然取消。
    pub(crate) fn note_draft_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_session.is_none() {
            return;
        }
        let generation = self.draft.mark();
        self.draft_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(DRAFT_DEBOUNCE).await;
            let _ = this.update(cx, |view, cx| view.flush_draft(generation, cx));
        }));
    }

    /// 防抖到期后落盘：代次过期（期间又有编辑）则丢弃本次回执。
    pub(crate) fn flush_draft(&mut self, generation: u64, cx: &mut Context<Self>) {
        if !self.draft.take(generation) {
            return;
        }
        let Some(session_id) = self.active_session.clone() else {
            return;
        };
        let Some(session) = self.sessions.get(&session_id) else {
            return;
        };
        let Some(target) = session.target.clone() else {
            return;
        };
        let text = session.state.draft().to_owned();
        let chips = session.state.chips.iter().cloned().collect::<Vec<_>>();
        let snapshot = self.draft.snapshot(
            target,
            &session_id,
            &text,
            &chips,
            generation,
            chrono::Utc::now(),
        );
        cx.emit(ComposerEvent::SaveDraft(snapshot));
    }

    /// 立即落盘待写草稿（切换会话 / 收起输入舱时调用，避免丢失最后一次编辑）。
    pub fn flush_pending_draft(&mut self, cx: &mut Context<Self>) {
        if !self.draft.pending() {
            return;
        }
        let generation = self.draft_generation();
        self.flush_draft(generation, cx);
    }

    /// 当前草稿防抖代次（落盘回执与测试共用）。
    pub(crate) fn draft_generation(&self) -> u64 {
        self.draft.generation()
    }
}
