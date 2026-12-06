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

    pub(super) fn send_request(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        cx: &mut Context<Self>,
    ) {
        self.send_request_with_context(kind, command, None, cx);
    }
}
