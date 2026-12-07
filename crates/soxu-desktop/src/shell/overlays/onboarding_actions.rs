//! 新手引导的壳层动作（从 `actions.rs` 拆出，守住单文件体量红线）。

use crate::ui::state::ToastLevel;

impl super::super::WorkbenchShell {
    /// 引导下一步。
    pub(crate) fn onboarding_next(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let error = self.overlay_host.update(cx, |host, cx| {
            let error = host.onboarding_mut().advance();
            cx.notify();
            error
        });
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
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let error = self.overlay_host.update(cx, |host, cx| {
            let error = host.onboarding_mut().skip();
            cx.notify();
            error
        });
        self.report_onboarding_persist(error, cx);
    }

    /// 重开引导（设置第 7 分区）。
    pub(crate) fn reopen_onboarding(&mut self, cx: &mut gpui::Context<Self>) {
        let error = self
            .overlay_host
            .update(cx, |host, cx| host.reopen_onboarding(cx));
        self.report_onboarding_persist(error, cx);
        cx.notify();
    }

    /// 完成标记写入失败的可见反馈（弹窗内已同步展示，这里再做一次全局提示）。
    fn report_onboarding_persist(&mut self, error: Option<String>, cx: &mut gpui::Context<Self>) {
        let Some(message) = error else {
            return;
        };
        self.toasts_push(ToastLevel::Danger, message, None, cx);
    }
}
