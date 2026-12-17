//! 新手引导的壳层动作（从 `actions.rs` 拆出，守住单文件体量红线）。

use crate::ui::state::{ToastLevel, WorkbenchAction};
use crate::ui::views::WorkbenchHost;

impl super::super::WorkbenchShell {
    /// 引导下一步。
    pub(crate) fn onboarding_next(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let error = self.overlay_host.update(cx, |host, cx| {
            let error = host.onboarding_mut().advance();
            cx.notify();
            error
        });
        self.release_onboarding_focus(window, cx);
        self.report_onboarding_persist(error, cx);
    }

    /// 引导上一步。
    pub(crate) fn onboarding_back(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            host.onboarding_mut().retreat();
            cx.notify();
        });
    }

    /// 跳过引导（同时落盘完成标记，写失败必须可见）。
    pub(crate) fn onboarding_skip(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let error = self.overlay_host.update(cx, |host, cx| {
            let error = host.onboarding_mut().skip();
            cx.notify();
            error
        });
        self.release_onboarding_focus(window, cx);
        self.report_onboarding_persist(error, cx);
    }

    /// 重开引导（设置第 7 分区）。先通过既有关闭入口清理覆盖层和焦点栈。
    pub(crate) fn reopen_onboarding(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.overlay_host.read(cx).onboarding_visible() {
            return;
        }
        let return_focus = self
            .state
            .settings()
            .is_open()
            .then(|| self.focus_handles.settings.clone());
        if self.state.overlay.modals().is_open() {
            self.dispatch_workbench(WorkbenchAction::CloseModal, window, cx);
        }
        if self.state.settings().is_open() {
            self.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
        }
        if self.state.overlay.palette().is_open() {
            // 替换覆盖层时直接关闭，即使面板中已有查询。
            self.state.overlay.palette_mut().clear_query(&self.catalog);
            self.dispatch_workbench(WorkbenchAction::CloseSearch, window, cx);
        }
        if self.state.inbox_open {
            self.dispatch_workbench(WorkbenchAction::ToggleInbox, window, cx);
        }
        if self.schedule_panel.is_some() {
            self.close_schedules(window, cx);
        }
        let error = self.overlay_host.update(cx, |host, _| {
            host.onboarding_return_focus = return_focus;
            host.onboarding_mut().reopen()
        });
        self.sync_chrome(cx);
        self.report_onboarding_persist(error, cx);
        cx.notify();
    }

    fn release_onboarding_focus(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.overlay_host.read(cx).onboarding_visible() {
            return;
        }
        let return_focus = self
            .overlay_host
            .update(cx, |host, _| host.onboarding_return_focus.take());
        return_focus
            .as_ref()
            .unwrap_or(&self.root_focus)
            .focus(window, cx);
        self.sync_chrome(cx);
        cx.notify();
    }

    /// 完成标记写入失败的可见反馈（弹窗内已同步展示，这里再做一次全局提示）。
    fn report_onboarding_persist(&mut self, error: Option<String>, cx: &mut gpui::Context<Self>) {
        if error.is_none() {
            return;
        }
        self.toasts_push_ui(
            ToastLevel::Danger,
            crate::i18n::LocalizedSource::from_localized(
                crate::i18n::wave_e2_text::ONBOARDING_PERSIST_FAILED,
            ),
            None,
            cx,
        );
    }
}
