//! 快照派生投影与偏好同步。

use super::*;
use crate::i18n::text::shell as copy;

impl WorkbenchShell {
    /// 快照/事件到达后同步页签、左栏与检索目录（真实驱动，不做静态占位）。
    ///
    /// 同时做一次工作区对账：`ForgetWorkspace` 之后选中可能指向已消失的行，
    /// 必须当场清选中并失效右栏，而不是等用户点到空行才发现。
    pub(super) fn sync_snapshot_state(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.daemon.projection.snapshot().map(Arc::clone) else {
            return;
        };
        self.record_chat_sessions(&snapshot);
        self.state.tabs.sync_from_sessions(&snapshot.sessions);
        self.rebuild_rows(Some(&snapshot));
        self.rebuild_catalog(Some(&snapshot));
        let known: Vec<String> = snapshot
            .workspaces
            .iter()
            .map(|workspace| workspace.workspace_id.clone())
            .collect();
        if self.state.reconcile_workspaces(&known) {
            self.toasts_push(
                ToastLevel::Info,
                copy::SELECTED_WORKSPACE_REMOVED.to_owned(),
                Some(copy::SELECTED_WORKSPACE_REMOVED_HINT.to_owned()),
                cx,
            );
        }
    }

    /// 记录快速对话「页签 ID → 真实会话 ID」映射。
    ///
    /// 页签用 `chat_id` 标识（新建时只拿得到它），而 `SubmitTurn` / `StopTurn`
    /// 必须使用会话 ID；未建立映射时输入舱会被当成「没有活动会话」。
    pub(super) fn record_chat_sessions(&mut self, snapshot: &StateSnapshot) {
        self.chat_sessions.clear();
        for session in &snapshot.sessions {
            if let soxu_protocol::SessionTarget::QuickChat { chat_id } = &session.target {
                self.chat_sessions
                    .insert(chat_id.clone(), session.session_id.clone());
            }
        }
    }

    /// 无窗口路径：偏好已变化时登记下一帧再写窗口级状态。
    pub(super) fn apply_preferences(&mut self, cx: &mut Context<Self>) {
        if self.preferences.current() != self.state.settings().preferences() {
            self.pending_preferences = true;
        }
        cx.notify();
    }

    /// 把设置页当前偏好同步进存储，并只应用真正变化的全局状态。
    pub(super) fn apply_preferences_with_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_preferences = false;
        let preferences = self.state.settings().preferences().clone();
        let changed = preferences != *self.preferences.current();
        let mut i18n = std::mem::take(&mut self.i18n);
        self.preferences.sync(preferences, window, cx, &mut i18n);
        self.i18n = i18n;
        if changed {
            let snapshot = self.preferences.current().clone();
            self.preferences.persist();
            if self.daemon.status.state == ConnectionState::Online {
                self.send_request(
                    PendingRequestKind::UpdatePreferences,
                    RpcCommand::UpdatePreferences(snapshot),
                    cx,
                );
            }
        }
        self.sync_chrome(cx);
        cx.notify();
    }

    /// 用权威偏好回填并只应用真正变化的全局状态。
    pub(super) fn sync_preferences(
        &mut self,
        preferences: soxu_protocol::SoxuPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut i18n = std::mem::take(&mut self.i18n);
        self.preferences.sync(preferences, window, cx, &mut i18n);
        self.i18n = i18n;
    }

    pub(super) fn sync_composer_connection(&mut self, cx: &mut Context<Self>) {
        let connected = matches!(self.daemon.status.state, ConnectionState::Online);
        self.composer
            .update(cx, |composer, cx| composer.set_connected(connected, cx));
        if !connected {
            for request in self.interrupts.drain() {
                let message = copy::INTERRUPT_DISCONNECTED.to_owned();
                self.composer
                    .update(cx, |composer, cx| composer.submit_failed(&message, cx));
                self.toasts_push(
                    ToastLevel::Warning,
                    copy::interrupt_cancelled(request.session_id),
                    Some(message.clone()),
                    cx,
                );
            }
        }
    }

    pub(super) fn rebuild_rows(&mut self, snapshot: Option<&StateSnapshot>) {
        let snapshot = snapshot.or_else(|| self.daemon.projection.snapshot().map(Arc::as_ref));
        self.sidebar_rows = views::build_sidebar_rows(&self.state, snapshot);
    }

    /// 发布各域的显示投影。必须在布局开始前通知，避免缓存仍回放上一帧。
    pub(super) fn sync_chrome(&mut self, cx: &mut Context<Self>) {
        if (self.state.reduce_motion || cx.reduce_motion())
            && self.theme_transition.take().is_some()
        {
            cx.update_global::<theme_state::ThemeState, _>(|state, _| {
                state.set_display_palette(None)
            });
        }
        let palette = theme_state::current(cx).palette();
        self.titlebar.update(cx, |titlebar, cx| {
            titlebar.sync(
                TitlebarState {
                    sidebar_visible: self.state.sidebar.visible,
                    left_drawer_open: self.state.overlay.left_drawer_open(),
                    inspector_visible: self.state.inspector.visible,
                    workspace: self.state.active_workspace().map(str::to_owned),
                    theme: self.state.theme,
                    brand: self.i18n.t("app.name").to_string(),
                    palette,
                },
                cx,
            );
        });
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.sync(
                &self.sidebar_rows,
                self.state.density,
                palette,
                self.state.import_history_open,
                cx,
            );
        });
        self.sync_statusbar(cx);
        self.overlay_host
            .update(cx, |host, cx| host.sync(&self.state, palette, cx));
    }

    pub(super) fn sync_statusbar(&self, cx: &mut Context<Self>) {
        let palette = theme_state::current(cx).palette();
        self.statusbar.update(cx, |statusbar, cx| {
            statusbar.sync(
                StatusbarState::new(
                    &self.daemon.status,
                    &self.i18n,
                    self.requests.len(),
                    palette,
                ),
                cx,
            );
        });
    }

    /// 命令面板目录：在 seeded 命令项之上追加真实会话与工作区。
    pub(super) fn rebuild_catalog(&mut self, snapshot: Option<&StateSnapshot>) {
        let mut catalog = SearchCatalog::seeded();
        if let Some(snapshot) = snapshot {
            for session in &snapshot.sessions {
                catalog.push(
                    SearchItem::new(
                        format!("session:{}", session.session_id),
                        SearchSection::Sessions,
                        session.title.clone(),
                        SearchAction::OpenSession {
                            session_id: session.session_id.clone(),
                        },
                    )
                    .with_subtitle(session.agent_id.clone()),
                );
            }
            for workspace in &snapshot.workspaces {
                catalog.push(
                    SearchItem::new(
                        format!("workspace:{}", workspace.workspace_id),
                        SearchSection::Sessions,
                        workspace.branch.clone(),
                        SearchAction::OpenFile {
                            path: workspace.display_path.clone(),
                        },
                    )
                    .with_subtitle(workspace.project_name.clone()),
                );
            }
        }
        self.catalog = catalog;
    }
}
