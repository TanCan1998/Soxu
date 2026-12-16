//! 壳层构造与守护进程连接启动。

use super::*;
use crate::i18n::{text::shell as copy, wave_e2_text as e2};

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
        let search_field = cx.new(|cx| TextField::new(copy::SEARCH_PLACEHOLDER, cx));
        let settings_field = cx.new(|cx| TextField::new(copy::SETTINGS_SEARCH_PLACEHOLDER, cx));
        let pairing_field = cx.new(|cx| TextField::new(copy::PAIRING_PLACEHOLDER, cx));
        // #359 E2：浮层真实输入控件（提交草稿、历史过滤、调度表单）。
        let commit_summary = cx.new(|cx| TextField::new(e2::COMMIT_SUMMARY_PLACEHOLDER, cx));
        let commit_scope = cx.new(|cx| TextField::new(e2::COMMIT_SCOPE_PLACEHOLDER, cx));
        let commit_body = cx.new(|cx| {
            soxu_ui::text_editor::TextEditorState::new(window, cx)
                .placeholder(e2::COMMIT_BODY_PLACEHOLDER)
                .auto_grow(2, 5)
        });
        let rewind_safety = cx.new(|cx| TextField::new(e2::REWIND_SAFETY_ID, cx));
        let schedule_name = cx.new(|cx| TextField::new(e2::SCHEDULE_NAME_PLACEHOLDER, cx));
        let schedule_value = cx.new(|cx| TextField::new(e2::SCHEDULE_VALUE_PLACEHOLDER, cx));
        let schedule_agent = cx.new(|cx| TextField::new(e2::SCHEDULE_AGENT_PLACEHOLDER, cx));
        let schedule_prompt = cx.new(|cx| TextField::new(e2::SCHEDULE_PROMPT_PLACEHOLDER, cx));
        let isolated = cfg!(test) || cx.try_global::<PreviewTimeline>().is_some();
        let explicit = std::env::var_os("SOXU_PREVIEW_APPDATA").map(std::path::PathBuf::from);
        let data_dir = if cfg!(test) {
            None
        } else if isolated || explicit.is_some() {
            helpers::preview_preferences_dir(
                explicit,
                std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from),
                &std::env::temp_dir(),
            )
        } else {
            offline_data_dir()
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
        let statusbar = cx.new(|_| StatusbarView::new(actions.clone()));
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
        let diff_filter_field = cx.new(|cx| FilterField::new(copy::DIFF_FILTER_PLACEHOLDER, cx));
        let file_filter_field = cx.new(|cx| FilterField::new(copy::FILE_FILTER_PLACEHOLDER, cx));
        let scripts_filter_field =
            cx.new(|cx| FilterField::new(copy::SCRIPT_FILTER_PLACEHOLDER, cx));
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
            sidebar_rows: Vec::new(),
            catalog: SearchCatalog::seeded(),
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
            restore_left_drawer_focus: false,
            panel_drag: None,
            statusbar,
            overlay_host,
        };

        // 输入框 → reducer：所有输入都走同一条动作通道。
        // 事件到动作的映射集中在 [`crate::ui::keyboard`]（唯一映射点，可无窗口单测）。
        let search_sub = cx.subscribe(
            &shell.search_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::search_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        // 设置搜索框：`Changed` 只更新过滤词；`Cancelled` 必须进入 Esc 动作链，
        // 否则输入框吞掉 Esc 之后覆盖层永远收不到关闭信号（返工缺陷 6）。
        let settings_sub = cx.subscribe(
            &shell.settings_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::settings_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        let pairing_sub = cx.subscribe(
            &shell.pairing_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::pairing_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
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
        use crate::right_panel::FilterFocus;
        let filters = [
            (FilterFocus::Diff, &shell.diff_filter_field),
            (FilterFocus::Files, &shell.file_filter_field),
            (FilterFocus::Scripts, &shell.scripts_filter_field),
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
        let cancel_drag = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.panel_drag.take().is_some() {
                cx.notify();
            }
        });
        shell._subscriptions = vec![
            cancel_drag,
            search_sub,
            settings_sub,
            pairing_sub,
            composer_sub,
            timeline_sub,
        ];
        shell._subscriptions.extend(filters);

        // 时钟：Toast 自动消退 + 命令面板 90ms 防抖推进。
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                if this.update(cx, |shell, cx| shell.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        shell.rebuild_rows(None);
        if read_preferences {
            shell.preferences.load();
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
                daemon.status.last_error = Some(error.to_string());
                return None;
            }
        };
        let (connection, updates) = match DaemonConnection::start(endpoint, RetryPolicy::default())
        {
            Ok(pair) => pair,
            Err(error) => {
                daemon.status.last_error = Some(error.to_string());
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
                    break;
                }
            }
        })
        .detach();
    }
}
