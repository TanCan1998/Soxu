//! 副作用执行与动作派发。

use super::*;
use crate::daemon::RequestError;
use crate::i18n::text::shell as copy;
use crate::i18n::{LocalizedSource, MsgKey};

impl WorkbenchShell {
    /// 纯逻辑切片：当前连接状态（供测试与视图消费）。
    pub fn daemon_status(&self) -> &DaemonStatus {
        &self.daemon.status
    }

    /// 只在命令实际入队后显示「已请求重连」，否则展示本地化的失败原因。
    fn retry_daemon_connection(&mut self, cx: &mut Context<Self>) {
        let result = self
            .connection
            .as_ref()
            .ok_or_else(RequestError::thread_closed)
            .and_then(DaemonConnection::request_reconnect);
        let (level, title, detail) = match result {
            Ok(()) => (
                ToastLevel::Info,
                LocalizedSource::from_localized(copy::RECONNECT_REQUESTED),
                Some(LocalizedSource::from_localized(
                    copy::RECONNECT_PENDING_HINT,
                )),
            ),
            Err(error) => (
                ToastLevel::Danger,
                error.summary_source(),
                (error == RequestError::thread_closed()).then(|| {
                    LocalizedSource::new(MsgKey::DiagnosticsReconnectUnavailable.as_str())
                }),
            ),
        };
        self.toasts_push_ui(level, title, detail, cx);
    }

    /// 纯逻辑切片：按当前覆盖层取有效 key context。
    pub fn effective_focus_context(&self) -> &'static str {
        self.state.overlay.effective_context()
    }

    /// 无窗口入口：只推进状态（输入框事件、定时器走这里）。
    pub(super) fn dispatch_action(&mut self, action: WorkbenchAction, cx: &mut Context<Self>) {
        let effects = {
            let ctx = views::action_context(
                self.now_ms,
                &self.catalog,
                self.daemon.status.state == ConnectionState::Online,
                self.daemon.projection.snapshot().map(Arc::as_ref),
                self.current_plan(),
                self.daemon.status.capabilities.as_ref(),
            );
            self.bus.dispatch(&mut self.state, action, &ctx)
        };
        self.apply_effects_without_window(effects, cx);
        self.rebuild_rows(None);
        self.sync_fields(cx);
        self.sync_chrome(cx);
        self.publish_right_panel(cx);
        cx.notify();
    }

    /// 把状态回填到输入框（例如 Esc 清空、面板打开时聚焦）。
    pub(super) fn sync_fields(&mut self, cx: &mut Context<Self>) {
        let palette_query = self.state.overlay.palette().query().to_owned();
        if palette_query.is_empty() {
            let field = self.search_field.clone();
            field.update(cx, |field, cx| field.clear(cx));
        }
        if !self.state.overlay.settings().is_open() {
            let field = self.settings_field.clone();
            field.update(cx, |field, cx| field.clear(cx));
        }
        if self.state.overlay.modals().kind() != Some(crate::modals::ModalKind::Pairing) {
            let field = self.pairing_field.clone();
            field.update(cx, |field, cx| field.clear(cx));
        }
        // reducer 的过滤词是权威值；程序化回填不派发第二次 Changed 事件。
        let panel = &self.state.right_panel;
        self.diff_filter_field
            .update(cx, |field, cx| field.set_value(&panel.diff.filter, cx));
        self.file_filter_field
            .update(cx, |field, cx| field.set_value(&panel.file_filter, cx));
        self.scripts_filter_field
            .update(cx, |field, cx| field.set_value(&panel.scripts.filter, cx));
    }

    pub(super) fn set_inspector_filter(
        &mut self,
        target: crate::right_panel::FilterFocus,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::right_panel::FilterFocus;
        let action = match target {
            FilterFocus::Diff => WorkbenchAction::SetDiffFilter(text),
            FilterFocus::Files => WorkbenchAction::SetFileFilter(text),
            FilterFocus::Scripts => WorkbenchAction::SetScriptFilter(text),
        };
        self.dispatch_workbench(action, window, cx);
    }

    pub(super) fn apply_effects_without_window(
        &mut self,
        effects: Vec<Effect>,
        cx: &mut Context<Self>,
    ) {
        for effect in effects {
            match effect {
                Effect::ResyncSnapshot => self.resync_snapshot(cx),
                Effect::Daemon { kind, command } => self.send_request(kind, command, cx),
                Effect::DaemonWithContext {
                    kind,
                    command,
                    context,
                } => self.send_request_with_context(kind, command, Some(context), cx),
                Effect::RestoreFocus(target) => {
                    self.pending_focus = Some(target);
                }
                Effect::RestoreLeftDrawerFocus => {
                    self.restore_left_drawer_focus = true;
                    if self.pending_panel_focus == Some(FocusTarget::LeftDrawer) {
                        self.pending_panel_focus = None;
                    }
                }
                Effect::Focus(target) => {
                    if target == FocusTarget::LeftDrawer {
                        self.restore_left_drawer_focus = false;
                    }
                    self.pending_panel_focus = Some(target);
                }
                // 目录选择器需要 `Window`：本路径只承载输入框/定时器事件，
                // 「打开工作区」是点击控件，不会走到这里；显式忽略而不伪造请求。
                Effect::PickWorkspaceDirectory => {}
                Effect::LoadDiff => self.request_diff_list(cx),
                Effect::LoadDiffReview => self.request_diff_review(cx),
                Effect::LoadDirectory(prefix) => self.request_directory(prefix, cx),
                Effect::LoadScripts => self.request_scripts_list(cx),
                Effect::RunScript { script_id } => self.request_script_run(script_id, cx),
                Effect::StopScript { run_id, force } => {
                    self.request_script_stop(run_id, force, cx);
                }
                Effect::OpenPty => self.request_open_pty(cx),
                Effect::ClosePty => self.request_close_pty(cx),
                Effect::WritePty { data } => self.request_write_pty(data, cx),
                Effect::CopyTerminalBuffer => self.copy_terminal_buffer(cx),
                Effect::PasteIntoTerminal => self.paste_into_terminal(cx),
                Effect::ResizePty { columns, rows } => {
                    self.request_resize_pty(columns, rows, cx);
                }
                Effect::InspectScript { run_id } => self.request_inspect_script(run_id, cx),
                Effect::ReconnectDaemon => self.retry_daemon_connection(cx),
                Effect::SyncTheme(_)
                | Effect::SyncLocale(_)
                | Effect::ApplyPreferences
                | Effect::ApplyPreferencesWithFontSize(_) => {
                    self.apply_preferences(cx);
                }
                Effect::OpenSchedules => self.pending_open_schedules = true,
                Effect::SearchAction(action) => {
                    self.dispatch_action(WorkbenchAction::RunSearchAction(action), cx);
                }
            }
        }
    }

    pub(super) fn apply_effects(
        &mut self,
        effects: Vec<Effect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for effect in effects {
            match effect {
                Effect::ResyncSnapshot => self.resync_snapshot(cx),
                Effect::Daemon { kind, command } => self.send_request(kind, command, cx),
                Effect::DaemonWithContext {
                    kind,
                    command,
                    context,
                } => self.send_request_with_context(kind, command, Some(context), cx),
                Effect::RestoreFocus(target) => {
                    self.restore_overlay_trigger(target, window, cx);
                }
                Effect::RestoreLeftDrawerFocus => self.restore_left_drawer_focus = true,
                Effect::Focus(target) => {
                    if target == FocusTarget::LeftDrawer {
                        self.restore_left_drawer_focus = false;
                    }
                    let handle = self.panel_focus_handle(target, cx);
                    handle.focus(window, cx);
                }
                Effect::OpenSchedules => self.open_schedules(window, cx),
                Effect::PickWorkspaceDirectory => self.prompt_workspace_directory(window, cx),
                Effect::LoadDiff => self.request_diff_list(cx),
                Effect::LoadDiffReview => self.request_diff_review(cx),
                Effect::LoadDirectory(prefix) => self.request_directory(prefix, cx),
                Effect::LoadScripts => self.request_scripts_list(cx),
                Effect::RunScript { script_id } => self.request_script_run(script_id, cx),
                Effect::StopScript { run_id, force } => {
                    self.request_script_stop(run_id, force, cx);
                }
                Effect::OpenPty => self.request_open_pty(cx),
                Effect::ClosePty => self.request_close_pty(cx),
                Effect::WritePty { data } => self.request_write_pty(data, cx),
                Effect::CopyTerminalBuffer => self.copy_terminal_buffer(cx),
                Effect::PasteIntoTerminal => self.paste_into_terminal(cx),
                Effect::ResizePty { columns, rows } => {
                    self.request_resize_pty(columns, rows, cx);
                }
                Effect::InspectScript { run_id } => self.request_inspect_script(run_id, cx),
                Effect::ReconnectDaemon => self.retry_daemon_connection(cx),
                Effect::SyncTheme(_)
                | Effect::SyncLocale(_)
                | Effect::ApplyPreferences
                | Effect::ApplyPreferencesWithFontSize(_) => {
                    self.apply_preferences_with_window(window, cx);
                }
                Effect::SearchAction(action) => {
                    let action = WorkbenchAction::RunSearchAction(action);
                    let nested = {
                        let ctx = views::action_context(
                            self.now_ms,
                            &self.catalog,
                            self.daemon.status.state == ConnectionState::Online,
                            self.daemon.projection.snapshot().map(Arc::as_ref),
                            self.current_plan(),
                            self.daemon.status.capabilities.as_ref(),
                        );
                        self.bus.dispatch(&mut self.state, action, &ctx)
                    };
                    self.apply_effects(nested, window, cx);
                }
            }
        }
    }
}
