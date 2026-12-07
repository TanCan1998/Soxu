//! `WorkbenchHost` 接口实现。

use super::*;

impl WorkbenchHost for WorkbenchShell {
    fn workbench_state(&self) -> &WorkbenchState {
        &self.state
    }

    fn dispatch_workbench(
        &mut self,
        action: WorkbenchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay_host.read(cx).onboarding_visible()
            && matches!(
                action,
                WorkbenchAction::OpenSettings
                    | WorkbenchAction::OpenSearch
                    | WorkbenchAction::OpenModal(_)
                    | WorkbenchAction::RunSearchAction(_)
                    | WorkbenchAction::SearchConfirm
                    | WorkbenchAction::ToggleInbox
                    | WorkbenchAction::ToggleSidebar
                    | WorkbenchAction::ToggleInspector
                    | WorkbenchAction::ToggleDrawer(_)
                    | WorkbenchAction::CloseActiveTab
                    | WorkbenchAction::CycleTab(_)
            )
        {
            return;
        }
        let save_width = self.panel_drag.is_none()
            && matches!(
                action,
                WorkbenchAction::SetPanelWidth { .. } | WorkbenchAction::ResetPanelWidth(_)
            );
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
        self.apply_effects(effects, window, cx);
        if save_width {
            self.apply_preferences_with_window(window, cx);
        }
        self.rebuild_rows(None);
        self.sync_fields(cx);
        self.sync_chrome(cx);
        self.flush_runtime_bindings(window, cx);
        self.publish_right_panel(cx);
        cx.notify();
    }

    fn workbench_daemon_status(&self) -> &DaemonStatus {
        &self.daemon.status
    }

    fn search_field(&self) -> &Entity<TextField> {
        &self.search_field
    }

    fn settings_field(&self) -> &Entity<TextField> {
        &self.settings_field
    }

    fn pairing_field(&self) -> &Entity<TextField> {
        &self.pairing_field
    }

    fn refresh_sidebar_rows(&mut self, _cx: &mut Context<Self>) {
        self.rebuild_rows(None);
    }

    fn terminal_measured(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_terminal_measured(width, height, window, cx);
    }

    fn focus_right_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.diff_focus.is_focused(window) {
            self.diff_focus.focus(window, cx);
        }
    }
}
