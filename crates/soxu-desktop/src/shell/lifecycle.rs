//! 壳层构造与守护进程连接启动。

use super::*;

impl WorkbenchShell {
    /// 创建壳层状态。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<theme_state::ThemeState>(|shell, cx| {
            shell.sync_chrome(cx);
            cx.notify();
        })
        .detach();
        let mut daemon = DaemonViewState::default();
        let connection = if cx.try_global::<PreviewTimeline>().is_some() {
            None
        } else {
            Self::start_daemon(&mut daemon, window, cx)
        };

        let focus_handles = ShellFocusHandles {
            search_trigger: cx.focus_handle(),
            settings: cx.focus_handle(),
            sidebar: cx.focus_handle(),
            inspector: cx.focus_handle(),
        };
        let search_field = cx.new(|cx| TextField::new("", cx));
        let settings_field = cx.new(|cx| TextField::new("", cx));
        let pairing_field = cx.new(|cx| TextField::new("", cx));
        // #359 E2：浮层真实输入控件（提交草稿、历史过滤、调度表单）。
        let commit_summary = cx.new(|cx| TextField::new("", cx));
        let commit_scope = cx.new(|cx| TextField::new("", cx));
        let commit_body = cx.new(|cx| {
            // 占位文案由提交模态按当前语言叠加渲染，避免重建编辑器状态。
            soxu_ui::text_editor::TextEditorState::new(window, cx).auto_grow(2, 5)
        });
        let rewind_safety = cx.new(|cx| TextField::new("", cx));
        let schedule_name = cx.new(|cx| TextField::new("", cx));
        let schedule_value = cx.new(|cx| TextField::new("", cx));
        let schedule_agent = cx.new(|cx| TextField::new("", cx));
        let schedule_prompt = cx.new(|cx| TextField::new("", cx));
        let isolated = cfg!(test) || cx.try_global::<PreviewTimeline>().is_some();
        let data_dir = if cfg!(test) {
            None
        } else {
            crate::preferences::startup_data_dir(isolated)
        };
        let read_preferences = data_dir.is_some();
        let onboarding_store = if isolated {
            crate::settings::OnboardingStore::in_memory()
        } else {
            crate::settings::OnboardingStore::new(data_dir.clone())
        };
        let shell_weak = cx.weak_entity();
        let owner = cx.entity_id();
        let composer = cx.new(|cx| ComposerView::new(window, cx).with_cache_slot(owner));
        let timeline = cx.new(TimelineView::new);
        let actions = ChromeActions::new(cx);
        let palette = theme_state::current(cx).palette();
        let titlebar =
            cx.new(|cx| TitlebarView::new(actions.clone(), focus_handles.clone(), window, cx));
        let sidebar = cx.new(|cx| SidebarView::new(actions.clone(), palette, cx));
        let statusbar = cx.new(|cx| StatusbarView::new(actions.clone(), cx));
        let overlay_host = cx.new(|cx| {
            OverlayHost::new(
                actions,
                shell_weak,
                overlays::OverlayFields {
                    search: search_field.clone(),
                    settings: settings_field.clone(),
                    pairing: pairing_field.clone(),
                    commit_summary,
                    commit_scope,
                    commit_body,
                    rewind_safety,
                    schedule_name,
                    schedule_value,
                    schedule_agent,
                    schedule_prompt,
                },
                onboarding_store,
                palette,
                cx,
            )
        });
        let geometry = WorkbenchGeometry::for_logical_size(
            window.viewport_size().width.as_f32(),
            window.viewport_size().height.as_f32(),
        );
        let sidebar_width = if rendered(geometry.plan.sidebar) {
            PanelId::Sidebar.default_width()
        } else {
            0.0
        };
        let sidebar_slide = SidebarSlide::new(sidebar_width, palette, window, cx);
        let diff_focus = cx.focus_handle().tab_stop(true);
        let diff_filter_field = cx.new(|cx| FilterField::new("", cx));
        let file_filter_field = cx.new(|cx| FilterField::new("", cx));
        let scripts_filter_field = cx.new(|cx| FilterField::new("", cx));
        let shell_handle = cx.weak_entity();
        let right_panel = cx.new(|cx| {
            RightPanelView::new(
                shell_handle,
                diff_focus.clone(),
                [
                    diff_filter_field.clone(),
                    file_filter_field.clone(),
                    scripts_filter_field.clone(),
                ],
                palette,
                cx,
            )
        });

        let mut shell = Self {
            state: WorkbenchState::new(),
            bus: ActionBus::new(),
            focus_handles,
            i18n: I18n::new(),
            timeline,
            composer,
            runtime: SessionRuntime::new(),
            diff_focus,
            diff_filter_field,
            file_filter_field,
            scripts_filter_field,
            right_panel,
            search_field,
            settings_field,
            pairing_field,
            _subscriptions: Vec::new(),
            input_subscriptions: Vec::new(),
            sidebar_rows: Vec::new(),
            catalog: SearchCatalog::seeded(),
            symbol_catalog: crate::search::SymbolCatalog::empty(),
            symbol_search: symbol_search::SymbolSearchRuntime::default(),
            symbol_search_task: None,
            daemon,
            connection,
            requests: RequestTracker::new(),
            first_message: None,
            pending_preferences: false,
            preference_rollback: None,
            preferences: crate::preferences::PreferencesStore::new(data_dir),
            interrupts: InterruptCoordinator::new(),
            pending_composer_snapshot: None,
            composer_session: None,
            chat_sessions: std::collections::BTreeMap::new(),
            timeline_dirty: false,
            last_timeline_flush_ms: 0,
            force_timeline_flush: true,
            theme_transition: None,
            schedule_panel: None,
            schedule_return_focus: None,
            pending_open_schedules: false,
            overlay_trigger: None,
            theme_frame_pending: false,
            now_ms: 0,
            periodic_probe_enabled: !isolated,
            last_viewport: (geometry.logical_width, geometry.logical_height),
            pending_terminal_size: None,
            pending_focus: None,
            pending_panel_focus: None,
            left_drawer_focus: cx.focus_handle().tab_stop(true),
            root_focus: cx.focus_handle(),
            root_focused: false,
            titlebar,
            sidebar,
            sidebar_slide,
            left_drawer_slide: PanelSlide::new(0.0),
            left_drawer_leaving: false,
            right_drawer_leaving: false,
            restore_left_drawer_focus: false,
            panel_drag: None,
            statusbar,
            overlay_host,
        };

        let composer_sub = cx.subscribe_in(
            &shell.composer,
            window,
            |this, _entity, event: &ComposerEvent, window, cx| {
                this.on_composer_event(event, window, cx);
            },
        );
        let timeline_sub = cx.subscribe_in(
            &shell.timeline,
            window,
            |this, _entity, event: &crate::timeline::view::TimelineEvent, window, cx| {
                this.on_timeline_event(event, window, cx);
            },
        );
        let cancel_drag = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.panel_drag.take().is_some() {
                cx.notify();
            }
        });
        shell._subscriptions = vec![cancel_drag, composer_sub, timeline_sub];
        let shortcut_sink = cx.weak_entity();
        cx.set_global(crate::settings::ShortcutSink(Some(shortcut_sink)));
        crate::settings::install_keybindings(shell.preferences.current().keybindings.as_ref(), cx);
        shell.rebind_input_subscriptions(window, cx);

        // 时钟：Toast 自动消退 + 命令面板 90ms 防抖推进。
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                if this
                    .update_in(cx, |shell, window, cx| {
                        shell.tick(cx);
                        shell.tick_periodic_probe(window.is_window_active(), cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        shell.rebuild_rows(None);
        if read_preferences {
            shell.preferences.load();
            // 主窗口创建前已按同一份偏好设置 ThemeState 与 DWM 背景外观：
            // 回填初始应用快照，首次同步不再重复 set_background_appearance + refresh。
            shell.preferences.mark_startup_theme_applied(window);
            let defaults = shell.preferences.current().clone();
            shell.sync_preferences(defaults, window, cx);
            let shell_handle = cx.weak_entity();
            window
                .observe_window_appearance(move |window, app| {
                    let _ = shell_handle.update(app, |shell, cx| {
                        if shell.preferences.apply_theme(window, cx) {
                            shell.sync_chrome(cx);
                            cx.notify();
                        }
                    });
                })
                .detach();
        } else {
            let material = crate::preferences::protocol_material(theme_state::current(cx).material);
            shell.preferences.align_surface_material(material);
            shell
                .state
                .overlay
                .settings_mut()
                .set_surface_material(material);
        }
        shell.sync_chrome(cx);
        cx.notify();
        shell
    }

    /// 启动后台连接线程并把更新泵入 UI。
    pub(super) fn start_daemon(
        daemon: &mut DaemonViewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<DaemonConnection> {
        let endpoint = match DaemonEndpoint::from_env() {
            Ok(endpoint) => endpoint,
            Err(error) => {
                daemon.status.set_error_source(error.localized_source());
                return None;
            }
        };
        let preview = cx.try_global::<PreviewTimeline>().is_some();
        let (connection, updates) =
            match DaemonConnection::start_desktop(endpoint, RetryPolicy::default(), preview) {
                Ok(pair) => pair,
                Err(error) => {
                    daemon.status.set_error_source(error.localized_source());
                    return None;
                }
            };

        Self::pump_daemon_updates(updates, window, cx);
        Some(connection)
    }

    pub(super) fn pump_daemon_updates(
        mut updates: tokio::sync::mpsc::Receiver<DaemonUpdate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, window| {
            while let Some(update) = updates.recv().await {
                let alive = this
                    .update_in(window, |shell: &mut Self, window, cx| {
                        shell.apply_daemon_update(update, window, cx);
                    })
                    .is_ok();
                if !alive {
                    return;
                }
            }
            let _ = this.update_in(window, |shell, _, cx| {
                // worker 结束时可能没有新的状态事件，但不能留下仍可点的重连按钮。
                shell.sync_chrome(cx);
            });
        })
        .detach();
    }
}
