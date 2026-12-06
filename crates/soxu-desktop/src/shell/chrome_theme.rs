//! 面板焦点与主题过渡起点。

use super::*;

impl WorkbenchShell {
    /// 将面板焦点目标映射到稳定句柄。
    pub(super) fn panel_focus_handle(&self, target: FocusTarget, cx: &App) -> FocusHandle {
        match target {
            FocusTarget::LeftDrawer => self.left_drawer_focus.clone(),
            FocusTarget::RightPanelRoot => self.diff_focus.clone(),
            FocusTarget::DiffFilter => self.diff_filter_field.read(cx).focus_handle(cx),
            FocusTarget::FileFilter => self.file_filter_field.read(cx).focus_handle(cx),
            FocusTarget::ScriptFilter => self.scripts_filter_field.read(cx).focus_handle(cx),
        }
    }

    /// 开始主题短过渡：记录旧/新色板与起始时刻（减弱动效时直接跳过）。
    pub(super) fn begin_theme_transition(
        &mut self,
        mode: crate::theme::theme_state::ThemeMode,
        cx: &mut App,
    ) {
        let from = theme_state::current(cx).palette();
        theme_state::set_preference(mode, cx);
        let to = theme_state::current(cx).resolved_palette();
        self.theme_transition = if cx.reduce_motion() || self.state.reduce_motion || from == to {
            None
        } else {
            Some(ThemeTransition {
                from,
                to,
                started: Instant::now(),
            })
        };
        let initial = self
            .theme_transition
            .as_ref()
            .map(|transition| transition.from);
        cx.update_global::<theme_state::ThemeState, _>(|state, _| {
            state.set_display_palette(initial)
        });
    }

    pub(super) fn send_request(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        cx: &mut Context<Self>,
    ) {
        self.send_request_with_context(kind, command, None, cx);
    }
}
