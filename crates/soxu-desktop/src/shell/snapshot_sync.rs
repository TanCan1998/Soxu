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

    /// 无窗口路径安排一次窗口更新，渲染阶段只读已应用状态。
    pub(super) fn apply_preferences(&mut self, cx: &mut Context<Self>) {
        self.pending_preferences = true;
        cx.notify();
    }

    /// 接收复位草稿，先把壳层管理的动效与面板宽度同步到默认值。
    pub(super) fn reset_settings_layout(&mut self) {
        let defaults = self.state.settings().preferences();
        let (motion, left, right) = (
            defaults.reduce_motion,
            defaults.left_sidebar_width,
            defaults.right_inspector_width,
        );
        self.state.reduce_motion = motion;
        self.state
            .sidebar
            .set_width(PanelId::Sidebar, f32::from(left));
        self.state
            .inspector
            .set_width(PanelId::Inspector, f32::from(right));
    }

    pub(super) fn apply_preferences_with_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_preferences = false;
        let previous = self.preferences.current().clone();
        let draft = self.state.settings().preferences();
        // #359 E2：7 分区草稿是全部偏好字段的真值源；只有壳层独占的窗口内派生值
        // （语言/动效/面板宽度）以壳层实时状态为准，避免两边抢写。
        let mut requested = draft.clone();
        requested.locale.clone_from(&self.state.locale);
        requested.reduce_motion = self.state.reduce_motion;
        requested.left_sidebar_width = self.state.sidebar.width.round() as u16;
        requested.right_inspector_width = self.state.inspector.width.round() as u16;
        if requested == previous {
            return;
        }
        let previous_palette = theme_state::current(cx).palette();
        let changed_theme = requested.theme_mode != previous.theme_mode;
        self.sync_preferences(requested.clone(), window, cx);
        let palette = theme_state::current(cx).palette();
        if changed_theme && previous_palette != palette && !cx.reduce_motion() {
            self.theme_transition = Some(ThemeTransition {
                from: previous_palette,
                to: palette,
                started: Instant::now(),
            });
            cx.update_global::<theme_state::ThemeState, _>(|state, _| {
                state.set_display_palette(Some(previous_palette))
            });
        }
        if self.daemon.status.state == ConnectionState::Online {
            self.send_request_with_context(
                PendingRequestKind::UpdatePreferences,
                RpcCommand::UpdatePreferences(requested.clone()),
                Some(RequestContext::Preferences {
                    previous: Box::new(previous),
                    requested: Box::new(requested),
                }),
                cx,
            );
        } else if let Err(kind) = self.preferences.try_persist() {
            // 离线落盘失败必须可见：否则用户以为已保存，重启后静默回退。
            self.push_error_toast(
                crate::i18n::text::PREF_SAVE_FAILED,
                copy::pref_persist_failed_detail(format!("{kind:?}")),
                copy::PREF_PERSIST_FAILED_HINT.to_owned(),
                cx,
            );
        }
        self.sync_chrome(cx);
        cx.notify();
    }

    /// 同步守护进程权威回填，同时更新壳层和设置页面的可写字段投影。
    pub(super) fn sync_preferences(
        &mut self,
        preferences: soxu_protocol::SoxuPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.preferences.current();
        if previous.theme_mode != preferences.theme_mode
            || previous.accent_preset != preferences.accent_preset
            || previous.custom_accent_hex != preferences.custom_accent_hex
        {
            self.theme_transition = None;
        }
        self.state.theme = crate::preferences::theme_mode(preferences.theme_mode);
        self.state.locale.clone_from(&preferences.locale);
        self.state.reduce_motion = preferences.reduce_motion;
        self.state.density = match preferences.density {
            soxu_protocol::DensityMode::Compact => crate::ui::state::Density::Compact,
            soxu_protocol::DensityMode::Comfortable => crate::ui::state::Density::Comfortable,
        };
        if previous.left_sidebar_width != preferences.left_sidebar_width {
            self.state
                .sidebar
                .set_width(PanelId::Sidebar, f32::from(preferences.left_sidebar_width));
        }
        if previous.right_inspector_width != preferences.right_inspector_width {
            self.state.inspector.set_width(
                PanelId::Inspector,
                f32::from(preferences.right_inspector_width),
            );
        }
        self.state
            .overlay
            .settings_mut()
            .adopt_persisted(&preferences);
        let previous_locale = self.i18n.active_locale().to_owned();
        self.preferences
            .sync(preferences, window, cx, &mut self.i18n);
        if self.i18n.active_locale() != previous_locale {
            self.on_locale_changed(window, cx);
        }
    }

    /// 语言切换后的全局就地刷新：重渲染已存储文案、重建派生目录并通知全部已挂载视图。
    ///
    /// 不重建 `WorkbenchState`、输入控件实体或焦点栈；打开的浮层/模态保持原层。
    pub(super) fn on_locale_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(connection) = &self.connection {
            connection.set_locale(self.i18n.active_locale());
        }
        self.refresh_input_placeholders(window, cx);
        self.state.toasts.relocalize_all();
        if let Some(error) = &mut self.daemon.status.last_error {
            crate::i18n::relocalize_owned(error);
        }
        self.state.pairing.relocalize();
        self.state.right_panel.relocalize();
        if let Some(panel) = &mut self.schedule_panel
            && let Some(error) = &mut panel.error
        {
            crate::i18n::relocalize_owned(error);
        }
        let snapshot = self.daemon.projection.snapshot().map(Arc::clone);
        self.rebuild_catalog(snapshot.as_deref());
        self.rebuild_rows(None);
        self.state
            .overlay
            .palette_mut()
            .refresh_catalog(&self.catalog);
        self.composer
            .update(cx, |composer, cx| composer.relocalize(cx));
        self.timeline
            .update(cx, |timeline, cx| timeline.relocalize(window, cx));
        self.overlay_host.update(cx, |host, cx| host.relocalize(cx));
        self.right_panel.update(cx, |_, cx| cx.notify());
        // 时间线行标题/副标题在投影时本地化：重新投影当前会话并立即提交。
        self.timeline_dirty = true;
        self.force_timeline_flush = true;
        self.flush_timeline_if_due(cx);
        self.sync_chrome(cx);
        self.publish_right_panel(cx);
        self.sync_fields(cx);
        cx.notify();
    }

    /// 重建可随语言切换更新的单行输入实体（保留值/焦点），并让浮层/右栏/时间线共享新句柄。
    fn refresh_input_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = crate::ui::input_refresh::refresh_text_field(
            &self.search_field,
            copy::SEARCH_PLACEHOLDER.text(),
            window,
            cx,
        );
        let settings = crate::ui::input_refresh::refresh_text_field(
            &self.settings_field,
            copy::SETTINGS_SEARCH_PLACEHOLDER.text(),
            window,
            cx,
        );
        let pairing = crate::ui::input_refresh::refresh_text_field(
            &self.pairing_field,
            copy::PAIRING_PLACEHOLDER.text(),
            window,
            cx,
        );
        self.search_field = search.clone();
        self.settings_field = settings.clone();
        self.pairing_field = pairing.clone();
        let filters = self
            .right_panel
            .update(cx, |panel, cx| panel.refresh_inputs(window, cx));
        self.diff_filter_field = filters[0].clone();
        self.file_filter_field = filters[1].clone();
        self.scripts_filter_field = filters[2].clone();
        self.overlay_host.update(cx, |host, cx| {
            host.refresh_inputs(search, settings, pairing, window, cx);
        });
        self.rebind_input_subscriptions(window, cx);
    }

    /// 重建搜索、设置、配对与右栏过滤输入框事件订阅。
    pub(super) fn rebind_input_subscriptions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search_sub = cx.subscribe(
            &self.search_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::search_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        let settings_sub = cx.subscribe(
            &self.settings_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::settings_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        let pairing_sub = cx.subscribe(
            &self.pairing_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::pairing_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        use crate::right_panel::FilterFocus;
        let filters = [
            (FilterFocus::Diff, &self.diff_filter_field),
            (FilterFocus::Files, &self.file_filter_field),
            (FilterFocus::Scripts, &self.scripts_filter_field),
        ]
        .map(|(target, field)| {
            cx.subscribe_in(
                field,
                window,
                move |this, entity, event: &TextInputEvent, window, cx| {
                    if this.state.right_panel.filter_target() != Some(target) {
                        return;
                    }
                    let text = entity.read(cx).text().to_owned();
                    match event {
                        TextInputEvent::Changed => {
                            this.set_inspector_filter(target, text, window, cx)
                        }
                        TextInputEvent::Cancelled if !text.is_empty() => {
                            this.set_inspector_filter(target, String::new(), window, cx)
                        }
                        TextInputEvent::Cancelled | TextInputEvent::Submitted => {
                            this.state.right_panel.filter_focus = None;
                            this.diff_focus.focus(window, cx);
                        }
                    }
                },
            )
        });
        let mut subscriptions = vec![search_sub, settings_sub, pairing_sub];
        subscriptions.extend(filters);
        self.input_subscriptions = subscriptions;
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
            && let Some(transition) = self.theme_transition.take()
        {
            cx.update_global::<theme_state::ThemeState, _>(|state, _| {
                state.set_display_palette(Some(transition.to));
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
                    brand: self.i18n.msg(crate::i18n::MsgKey::AppName).to_string(),
                    palette,
                    labels: chrome::TitlebarLabels::new(&self.i18n),
                },
                cx,
            );
        });
        let snapshot = self.daemon.projection.snapshot();
        // 会话 → 项目名：分诊面板必须能按项目分组，而不只是平铺会话。
        let project_by_session: std::collections::BTreeMap<String, String> = snapshot
            .map(|snapshot| {
                snapshot
                    .sessions
                    .iter()
                    .filter_map(|session| {
                        let workspace_id = match &session.target {
                            soxu_protocol::SessionTarget::Workspace { workspace_id } => {
                                workspace_id
                            }
                            soxu_protocol::SessionTarget::QuickChat { .. } => return None,
                        };
                        snapshot
                            .workspaces
                            .iter()
                            .find(|workspace| &workspace.workspace_id == workspace_id)
                            .map(|workspace| {
                                (session.session_id.clone(), workspace.project_name.clone())
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let pending_count = self.daemon.status.counts.pending_approvals
            + snapshot.map_or(0, |snapshot| snapshot.pending_inputs.len());
        let inbox = self.state.inbox_open.then(|| {
            snapshot
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .pending_approvals
                        .iter()
                        .map(|approval| (approval.session_id.clone(), approval.tool_kind.clone()))
                        .chain(
                            snapshot
                                .pending_inputs
                                .iter()
                                .map(|input| (input.session_id.clone(), input.title.clone())),
                        )
                })
                .collect()
        });
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.sync(
                &self.sidebar_rows,
                self.state.density,
                palette,
                self.state.import_history_open,
                chrome::SidebarInbox {
                    entries: inbox.clone(),
                    pending_count,
                },
                cx,
            );
        });
        let context = overlays::data::OverlayContext {
            connected: matches!(self.daemon.status.state, ConnectionState::Online),
            diagnostics: self
                .daemon
                .status
                .supports(DaemonFeature::EnvironmentDiagnostics),
            native_history: self
                .daemon
                .status
                .supports(DaemonFeature::NativeHistoryListing),
            workspaces: snapshot
                .iter()
                .flat_map(|snapshot| snapshot.workspaces.iter())
                .map(|workspace| overlays::data::WorkspaceChoice {
                    id: workspace.workspace_id.clone(),
                    project: workspace.project_name.clone(),
                    branch: workspace.branch.clone(),
                    path: workspace.display_path.clone(),
                })
                .collect(),
            sessions: snapshot
                .iter()
                .flat_map(|snapshot| snapshot.sessions.iter())
                .map(|session| overlays::data::SessionChoice {
                    id: session.session_id.clone(),
                    title: session.title.clone(),
                    workspace_id: match &session.target {
                        soxu_protocol::SessionTarget::Workspace { workspace_id } => {
                            workspace_id.clone()
                        }
                        soxu_protocol::SessionTarget::QuickChat { .. } => String::new(),
                    },
                })
                .collect(),
            inbox: snapshot
                .into_iter()
                .flat_map(|snapshot| {
                    snapshot
                        .pending_approvals
                        .iter()
                        .map(|approval| overlays::data::InboxItem {
                            key: format!("approval:{}", approval.approval_id),
                            session_id: approval.session_id.clone(),
                            kind: overlays::data::InboxKind::Approval,
                            title: approval.tool_kind.clone(),
                            project: project_by_session.get(&approval.session_id).cloned(),
                        })
                        .chain(snapshot.pending_inputs.iter().map(|input| {
                            overlays::data::InboxItem {
                                key: format!("input:{}", input.request_id),
                                session_id: input.session_id.clone(),
                                kind: overlays::data::InboxKind::Input,
                                title: input.title.clone(),
                                project: project_by_session.get(&input.session_id).cloned(),
                            }
                        }))
                })
                .collect(),
            devices: snapshot
                .map(|snapshot| snapshot.paired_devices.clone())
                .unwrap_or_default(),
            magpie_managed: self.overlay_host.read(cx).magpie_managed(),
            available_clis: self.overlay_host.read(cx).available_clis(),
            pairing_transport: self.state.pairing.mode,
        };
        self.overlay_host
            .update(cx, |host, cx| host.sync_context(context, cx));
        self.overlay_host
            .update(cx, |host, cx| host.sync(&self.state, palette, cx));
        self.sync_overlay_data(cx);
        self.sync_statusbar(cx);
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
