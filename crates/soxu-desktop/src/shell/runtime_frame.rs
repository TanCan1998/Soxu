//! 运行期帧刷新与主题过渡推进。

use super::*;
use crate::i18n::text::shell as copy;

impl WorkbenchShell {
    pub(super) fn terminal_accepts_keys(&self) -> bool {
        self.state.right_panel.active == crate::right_panel::RightPanelTab::Terminal
            && self.terminal_gate() == TerminalGate::Ready
            && self.state.right_panel.terminal.accepts_input()
    }

    pub(super) fn restore_inspector_focus(&self, window: &mut Window, cx: &mut App) {
        let terminal_focused = self
            .right_panel
            .read(cx)
            .terminal_focus()
            .is_focused(window);
        if !self.inspector_is_visible() {
            if terminal_focused || self.diff_focus.contains_focused(window, cx) {
                self.focus_handles.inspector.focus(window, cx);
            }
        } else if terminal_focused && !self.terminal_accepts_keys() {
            self.diff_focus.focus(window, cx);
        }
    }

    pub(super) fn flush_runtime_bindings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_runtime_bindings_inner(window, cx, true);
    }

    /// 渲染路径的绑定同步：绘制阶段只同步输入舱等绑定，不向时间线提交快照。
    ///
    /// GPUI 在 `Window::draw` 期间收到 `cx.notify()` 只会把实体登记进 `dirty_views`，
    /// 既不置脏窗口也不唤醒平台帧源；若在 `render` 中调用 `TimelineView::apply_snapshot`，
    /// 时间线会被缓存命中而停在旧帧，直到外部输入产生下一帧。快照统一由
    /// [`Self::flush_timeline_if_due`] 在绘制阶段之外提交。
    pub(super) fn flush_render_bindings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_runtime_bindings_inner(window, cx, false);
    }

    fn flush_runtime_bindings_inner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply_timeline: bool,
    ) {
        let viewport = window.viewport_size();
        self.last_viewport = (viewport.width.as_f32(), viewport.height.as_f32());
        let plan = self.current_plan();
        if rendered(plan.sidebar) && self.state.overlay.left_drawer_open() {
            self.state.overlay.close_drawer(OverlayKind::LeftDrawer);
            if self.left_drawer_focus.contains_focused(window, cx) {
                self.focus_handles.sidebar.focus(window, cx);
            }
            self.sync_chrome(cx);
        }
        if rendered(plan.inspector) && self.state.overlay.right_drawer_open() {
            self.state.overlay.close_drawer(OverlayKind::RightDrawer);
        }
        // 右栏首次进入即加载：会话/快照到位后自动发起一次只读请求（不阻塞渲染）。
        self.ensure_inspector_data(cx);
        // 在新一帧卸载或禁用终端输入节点前，将仍停在该句柄上的焦点送回可见控件。
        self.restore_inspector_focus(window, cx);
        if let Some(snapshot) = self.pending_composer_snapshot.take() {
            self.composer.update(cx, |composer, cx| {
                composer.sync_snapshot(&snapshot, window, cx);
            });
        }

        if let Some(previous) = self.preference_rollback.take() {
            self.sync_preferences(previous, window, cx);
            self.sync_chrome(cx);
        }
        if std::mem::take(&mut self.pending_preferences) {
            let shell = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.apply_preferences_with_window(window, cx)
                });
            });
        }
        let tab_active = self.state.tabs.active_id().map(str::to_owned);
        self.composer.update(cx, |composer, cx| {
            composer.set_allow_quick_chat_submit(tab_active.is_none(), cx);
        });
        // 快速对话页签以 `chat_id` 标识，写命令必须落到它的 `session_id`。
        let active = tab_active.map(|id| self.chat_sessions.get(&id).cloned().unwrap_or(id));
        if self.composer.read(cx).active_session() != active.as_deref() {
            self.composer.update(cx, |composer, cx| {
                composer.set_active_session(active.as_deref(), window, cx);
            });
        }
        if self.composer_session != active {
            if let Some(session_id) = active.as_deref() {
                let stats = self.runtime.telemetry(session_id);
                self.composer.update(cx, |composer, cx| {
                    composer.update_telemetry(session_id, stats, cx);
                });
            }
            self.composer_session = active.clone();
            self.timeline_dirty = true;
            self.force_timeline_flush = true;
            // 终端只在终端页签内位于可用作用域时打开，不随输入舱切换后台建窗。
        }

        if apply_timeline {
            self.flush_timeline_if_due(cx);
        }
        self.sync_timeline_focus_guard(window, cx);
    }

    /// 在绘制阶段之外把待提交的时间线快照写入视图（`120ms` 合批上限）。
    ///
    /// 仅在 `timeline_dirty` 且已到 120ms 节拍（或首屏/会话切换强制）时提交；提交触发的
    /// `cx.notify()` 发生在 `render` 之外，窗口会置脏并调度下一帧，远端消解无需任何
    /// 指针/键盘/尺寸输入即可收敛为审计行。
    pub(super) fn flush_timeline_if_due(&mut self, cx: &mut Context<Self>) -> bool {
        let due = self.force_timeline_flush
            || self.now_ms.saturating_sub(self.last_timeline_flush_ms) >= 120;
        if !self.timeline_dirty || !due {
            return false;
        }
        let preview_mode = cx.try_global::<PreviewTimeline>().is_some();
        let tab_active = self.state.tabs.active_id().map(str::to_owned);
        let active = tab_active.map(|id| self.chat_sessions.get(&id).cloned().unwrap_or(id));
        match active.as_deref() {
            Some(session_id) if self.runtime.has_session(session_id) => {
                let snapshot = self.runtime.timeline_snapshot(session_id);
                self.timeline.update(cx, |timeline, cx| {
                    timeline.apply_snapshot(snapshot, cx);
                });
            }
            _ if !preview_mode
                || active
                    .as_deref()
                    .is_some_and(|session_id| self.runtime.is_archived(session_id)) =>
            {
                self.timeline.update(cx, |timeline, cx| {
                    timeline.apply_snapshot(TimelineSnapshot::default(), cx);
                });
            }
            _ => {}
        }
        self.timeline_dirty = false;
        self.last_timeline_flush_ms = self.now_ms;
        self.force_timeline_flush = false;
        true
    }

    /// 将壳层权威焦点上下文同步给时间线，供高危审批卡默认取焦守卫使用。
    fn sync_timeline_focus_guard(&mut self, window: &Window, cx: &mut Context<Self>) {
        let guard = crate::timeline::TimelineFocusGuard {
            overlay_blocking: self.state.overlay.modal_open()
                || self.state.overlay.palette().is_open()
                || self.state.overlay.settings().is_open()
                || self.state.overlay.left_drawer_open()
                || self.state.overlay.right_drawer_open()
                || self.state.inbox_open
                || self.overlay_host.read(cx).onboarding_visible()
                || self.schedule_panel.is_some(),
            terminal_focused: self
                .right_panel
                .read(cx)
                .terminal_focus()
                .is_focused(window),
            ime_composing: self.composer.read(cx).is_composing(window, cx),
        };
        self.timeline
            .update(cx, |timeline, cx| timeline.sync_focus_guard(guard, cx));
    }

    /// 推进时钟：Toast 自动消退与命令面板防抖。
    pub(super) fn tick(&mut self, cx: &mut Context<Self>) {
        self.now_ms = self.now_ms.saturating_add(120);
        self.expire_first_message(cx);
        for request in self.interrupts.expire(self.now_ms) {
            let message = copy::interrupt_idle_timeout_source(request.session_id);
            self.composer.update(cx, |composer, cx| {
                composer.submit_failed_source(message.clone(), cx)
            });
            self.toasts_push_ui(
                ToastLevel::Danger,
                crate::i18n::LocalizedSource::from_localized(copy::INTERRUPT_FAILED),
                Some(message),
                cx,
            );
        }
        let expired = self.state.toasts.tick(self.now_ms);
        context_projection::reconcile_close_confirmation(self);
        let recomputed = self
            .state
            .overlay
            .palette_mut()
            .poll(self.now_ms, &self.catalog);
        if expired > 0 || recomputed {
            let palette = theme_state::current(cx).palette();
            self.overlay_host
                .update(cx, |host, cx| host.sync(&self.state, palette, cx));
            cx.notify();
        }
        // 节拍推进后提交待写快照：tick 运行在渲染阶段之外，通知才能调度新帧。
        self.flush_timeline_if_due(cx);
    }

    pub(super) fn restore_overlay_trigger(
        &mut self,
        target: crate::ui::overlay::FocusReturn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self
            .overlay_trigger
            .take()
            .filter(|focus| focus.is_rendered(window))
            .or_else(|| self.handle_for(target));
        soxu_ui::popup::restore_focus(handle.as_ref(), window, cx);
    }

    /// 焦点目标 → 真实句柄。
    pub(super) fn handle_for(
        &self,
        target: crate::ui::overlay::FocusReturn,
    ) -> Option<gpui::FocusHandle> {
        Some(match target {
            crate::ui::overlay::FocusReturn::SearchTrigger => {
                self.focus_handles.search_trigger.clone()
            }
            crate::ui::overlay::FocusReturn::SettingsButton => self.focus_handles.settings.clone(),
            crate::ui::overlay::FocusReturn::SidebarToggle => self.focus_handles.sidebar.clone(),
            crate::ui::overlay::FocusReturn::InspectorToggle => {
                self.focus_handles.inspector.clone()
            }
            crate::ui::overlay::FocusReturn::WorkspaceRow => self.focus_handles.sidebar.clone(),
        })
    }

    /// 在布局前推进全窗共享色板，缓存实体和组件读取同一个值。
    pub(super) fn advance_theme_frame(&mut self, now: Instant, cx: &mut Context<Self>) {
        let Some(transition) = &self.theme_transition else {
            return;
        };
        let elapsed_ms = now
            .saturating_duration_since(transition.started)
            .as_secs_f32()
            * 1000.0;
        let ratio = (elapsed_ms / crate::ui::easing::THEME_MS as f32).clamp(0.0, 1.0);
        // 目标色板必须带上当前强调色：`resolved_palette()` 只给默认强调色的明暗底板，
        // 直接与含自定义强调色的 `transition.to` 比对会在过渡首帧误判为过期并瞬断动画。
        let resolved = theme_state::current(cx).resolved_palette();
        let accent = self
            .preferences
            .applied()
            .theme
            .map_or(resolved.semantic_accent, |(_, _, accent, _)| accent);
        let target = if resolved.semantic_accent == accent {
            resolved
        } else {
            resolved.with_accent(accent)
        };
        let palette = if ratio >= 1.0
            || cx.reduce_motion()
            || self.state.reduce_motion
            || target != transition.to
        {
            self.theme_transition = None;
            Some(target)
        } else {
            Some(Palette::lerp(
                &transition.from,
                &transition.to,
                ease_out_expo(ratio),
            ))
        };
        cx.update_global::<theme_state::ThemeState, _>(|state, _| {
            state.set_display_palette(palette)
        });
        self.sync_chrome(cx);
        cx.notify();
    }

    pub(super) fn schedule_theme_frame(&mut self, window: &Window, cx: &Context<Self>) {
        if self.theme_transition.is_none() || self.theme_frame_pending {
            return;
        }
        self.theme_frame_pending = true;
        let shell = cx.weak_entity();
        window.on_next_frame(move |_, cx| {
            let _ = shell.update(cx, |shell, cx| {
                shell.theme_frame_pending = false;
                shell.advance_theme_frame(Instant::now(), cx);
            });
        });
    }
}
