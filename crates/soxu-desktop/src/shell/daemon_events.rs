//! 守护进程更新批处理与权威快照应用。

use super::*;
use crate::i18n::text::shell as copy;

impl WorkbenchShell {
    /// 应用一批后台更新（纯内存，无阻塞调用）。
    pub(super) fn apply_daemon_update(
        &mut self,
        update: DaemonUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match update {
            DaemonUpdate::Snapshot { snapshot, status } => {
                self.state.cancel_close_confirmation();
                self.overlay_host
                    .update(cx, |host, cx| host.begin_connection(cx));
                self.state.right_panel.diff.reset_checkpoints();
                self.daemon.status = status;
                self.apply_authoritative_snapshot(snapshot, SnapshotSource::Handshake, window, cx);
                self.request_environment_diagnostics(false, cx);
            }
            DaemonUpdate::Events { events, status } => {
                let mut idle_sessions = Vec::new();
                let mut projected = self.daemon.projection.snapshot().cloned();
                let mut projection_changed = false;
                for event in &events {
                    let covered = self.runtime.is_covered_request(event.seq, &event.payload);
                    if !covered {
                        self.daemon.projection.apply_event(&event.payload);
                        if let Some(snapshot) = projected.as_mut() {
                            projection_changed |= snapshot_events::apply(snapshot, &event.payload);
                        } else if let soxu_protocol::DaemonEvent::SnapshotSynced(snapshot) =
                            &event.payload
                        {
                            projected = Some(Arc::new(snapshot.clone()));
                            projection_changed = true;
                        }
                    }
                    if self
                        .runtime
                        .apply_sequenced_event(event.seq, &event.payload)
                    {
                        self.timeline_dirty = true;
                    }
                    match &event.payload {
                        soxu_protocol::DaemonEvent::SnapshotSynced(snapshot) => {
                            idle_sessions
                                .extend(self.pending_idle_sessions(snapshot).map(str::to_owned));
                            if !covered {
                                self.sync_preferences(snapshot.preferences.clone(), window, cx);
                            }
                        }
                        soxu_protocol::DaemonEvent::SessionUpdated(summary) => {
                            self.composer.update(cx, |composer, cx| {
                                composer.update_session(summary, cx);
                            });
                            if summary.lifecycle == TurnLifecycleState::Idle {
                                idle_sessions.push(summary.session_id.clone());
                            }
                        }
                        soxu_protocol::DaemonEvent::QueueUpdated { session_id, queued } => {
                            self.composer.update(cx, |composer, cx| {
                                composer.update_queue(session_id, queued.clone(), cx);
                            });
                        }
                        soxu_protocol::DaemonEvent::SessionTelemetryUpdated {
                            session_id,
                            stats,
                        } => {
                            self.composer.update(cx, |composer, cx| {
                                composer.update_telemetry(session_id, stats.clone(), cx);
                            });
                        }
                        soxu_protocol::DaemonEvent::PreferencesChanged(preferences) if !covered => {
                            self.sync_preferences(preferences.clone(), window, cx);
                        }
                        soxu_protocol::DaemonEvent::ScriptLifecycleChanged(event) => {
                            // 生命周期事件是运行态的唯一事实来源：到达即覆盖乐观态。
                            self.state.right_panel.scripts.apply_event(event);
                        }
                        soxu_protocol::DaemonEvent::PtyActivity(event) => {
                            self.state.right_panel.terminal.apply_event(event);
                        }
                        soxu_protocol::DaemonEvent::ErrorRaised { session_id, error } => {
                            // 错误摘要/修复建议与 session_id 均为外部原始文本，逐字保留；
                            // 仅会话详情模板中的 UI 前缀/分隔符随语言切换。
                            let (detail, detail_source) = match session_id {
                                Some(session_id) => {
                                    let source = copy::session_error_detail_source(
                                        session_id.clone(),
                                        error.remediation_zh.clone(),
                                    );
                                    (Some(source.render()), Some(source))
                                }
                                None => (Some(error.remediation_zh.clone()), None),
                            };
                            self.toasts_push_marked(
                                ToastLevel::Danger,
                                error.summary_zh.clone(),
                                detail,
                                None,
                                detail_source,
                                cx,
                            );
                        }
                        _ => {}
                    }
                }
                if projection_changed && let Some(snapshot) = projected {
                    self.daemon.projection.apply_snapshot(snapshot);
                }
                self.daemon.status = status;
                self.sync_snapshot_state(cx);
                for session_id in idle_sessions {
                    self.on_session_idle(&session_id, cx);
                }
            }
            DaemonUpdate::Status(status) => {
                self.daemon.status = status;
            }
            DaemonUpdate::Response {
                request_id,
                outcome,
            } => {
                if let Some(resolution) = self.requests.resolve(&request_id, outcome) {
                    self.report_resolutions(std::iter::once(resolution), window, cx);
                }
            }
            DaemonUpdate::RequestsFailed {
                request_ids,
                outcome,
            } => {
                let resolutions = self.requests.resolve_many(&request_ids, outcome);
                self.report_resolutions(resolutions, window, cx);
            }
        }
        self.daemon.status.relocalize_error();
        if self.daemon.projection.has_snapshot() {
            self.daemon.status.counts = self.daemon.projection.counts();
        }
        self.sync_composer_connection(cx);
        self.advance_first_message(cx);
        self.sync_chrome(cx);
        self.publish_right_panel(cx);
        // 事件处理不在绘制阶段内：到期时立即提交时间线快照并调度重绘。
        self.flush_timeline_if_due(cx);
        cx.notify();
    }

    /// 建连首屏和已通过修订号校验的刷新共享同一快照应用路径。
    pub(super) fn apply_authoritative_snapshot(
        &mut self,
        snapshot: Arc<StateSnapshot>,
        source: SnapshotSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.daemon.projection.apply_snapshot(Arc::clone(&snapshot));
        self.daemon.status.counts = self.daemon.projection.counts();
        match source {
            SnapshotSource::Handshake => self.runtime.apply_snapshot(&snapshot),
            SnapshotSource::Refresh { snapshot_floor_seq } => self
                .runtime
                .reconcile_snapshot(&snapshot, snapshot_floor_seq),
        }
        self.sync_snapshot_state(cx);
        self.pending_composer_snapshot = Some(Arc::clone(&snapshot));
        let preferences = snapshot.preferences.clone();
        self.sync_preferences(preferences, window, cx);
        self.timeline_dirty = true;
        self.force_timeline_flush = true;
        self.flush_runtime_bindings(window, cx);
        if matches!(source, SnapshotSource::Refresh { .. }) {
            // 副快照覆盖旧 SessionUpdated，空闲信号仍需驱动两阶段打断。
            let idle_sessions = self
                .pending_idle_sessions(&snapshot)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            for session_id in idle_sessions {
                self.on_session_idle(&session_id, cx);
            }
        }
    }
}
