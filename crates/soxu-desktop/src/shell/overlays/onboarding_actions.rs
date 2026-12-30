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
        let (error, source) = self.overlay_host.update(cx, |host, cx| {
            let error = host.onboarding_mut().advance();
            let source = host.onboarding_mut().persist_error_source();
            cx.notify();
            (error, source)
        });
        self.release_onboarding_focus(window, cx);
        self.sync_chrome(cx);
        self.report_onboarding_persist(error, source, cx);
    }

    /// 引导上一步。
    pub(crate) fn onboarding_back(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            host.onboarding_mut().retreat();
            cx.notify();
        });
        self.sync_chrome(cx);
    }

    /// 跳过引导（同时落盘完成标记，写失败必须可见）。
    pub(crate) fn onboarding_skip(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let (error, source) = self.overlay_host.update(cx, |host, cx| {
            let error = host.onboarding_mut().skip();
            let source = host.onboarding_mut().persist_error_source();
            cx.notify();
            (error, source)
        });
        self.release_onboarding_focus(window, cx);
        self.report_onboarding_persist(error, source, cx);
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
        let (error, source) = self.overlay_host.update(cx, |host, _| {
            host.onboarding_return_focus = return_focus;
            let error = host.onboarding_mut().reopen();
            let source = host.onboarding_mut().persist_error_source();
            (error, source)
        });
        self.sync_chrome(cx);
        self.report_onboarding_persist(error, source, cx);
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
    fn report_onboarding_persist(
        &mut self,
        error: Option<String>,
        source: Option<crate::i18n::LocalizedSource>,
        cx: &mut gpui::Context<Self>,
    ) {
        if error.is_none() {
            return;
        }
        let source = source.unwrap_or_else(|| {
            crate::i18n::LocalizedSource::from_localized(
                crate::i18n::wave_e2_text::ONBOARDING_PERSIST_FAILED,
            )
        });
        self.toasts_push_ui(ToastLevel::Danger, source, None, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::wave_e2_text as e2;
    use crate::i18n::{LocalizedSource, lookup_str};
    use crate::preview::PreviewTimeline;
    use crate::shell::WorkbenchShell;
    use crate::timeline::model::TimelineSnapshot;
    use gpui::px;

    #[gpui::test]
    fn onboarding_failure_toast_tracks_locale_and_resets_stale_source(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_reduce_motion(true);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
        let toast_id = window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(
                    WorkbenchAction::SetLocale("zh-CN".to_owned()),
                    window,
                    cx,
                );
                shell.report_onboarding_persist(
                    Some(e2::ONBOARDING_RESET_FAILED.text().to_owned()),
                    Some(LocalizedSource::from_localized(e2::ONBOARDING_RESET_FAILED)),
                    cx,
                );
                shell.state.toasts.latest().expect("引导失败 Toast").id
            })
            .expect("推入引导失败 Toast");
        for locale in ["en-US", "zh-TW"] {
            window
                .update(cx, |shell, window, cx| {
                    shell.dispatch_workbench(
                        WorkbenchAction::SetLocale(locale.to_owned()),
                        window,
                        cx,
                    );
                    let toast = shell
                        .state
                        .toasts
                        .iter()
                        .find(|toast| toast.id == toast_id)
                        .expect("引导 Toast 保留");
                    let expected =
                        lookup_str(locale, "legacy.e2.onboarding_reset_failed").expect("文案存在");
                    assert_eq!(toast.title, expected);
                    assert!(
                        !toast.title.contains("打开新手引导"),
                        "{locale}: 不得残留简体重置失败文案"
                    );
                })
                .expect("切换语言刷新引导 Toast");
        }
        // 成功路径空错误不得压入新 Toast，且旧错误来源已清除。
        window
            .update(cx, |shell, window, cx| {
                let before: Vec<u64> = shell.state.toasts.iter().map(|toast| toast.id).collect();
                shell.report_onboarding_persist(None, None, cx);
                let after: Vec<u64> = shell.state.toasts.iter().map(|toast| toast.id).collect();
                assert_eq!(after, before, "成功路径不得压入新的错误 Toast");
                shell.dispatch_workbench(
                    WorkbenchAction::SetLocale("zh-CN".to_owned()),
                    window,
                    cx,
                );
            })
            .expect("成功路径静默");
    }
}
