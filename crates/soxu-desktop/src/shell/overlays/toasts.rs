//! 独立 Toast 覆盖层的落图。

use super::{ChromeActions, ToastLevel, ToastMessage, WorkbenchAction, sizing, spacing};
use gpui::{Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};
use soxu_ui::Icon;
use soxu_ui::components::{IconButton, Toast};

use crate::theme::theme_state;

const TOAST_MAX_WIDTH_PX: f32 = 360.0;

pub(super) struct ToastHost<'a> {
    pub(super) messages: &'a [ToastMessage],
    pub(super) actions: &'a ChromeActions,
    pub(super) viewport_width: f32,
}

impl ToastHost<'_> {
    pub(super) fn render(&self) -> impl IntoElement + use<> {
        let max_width =
            (self.viewport_width - 2.0 * spacing::SPACE_4_PX).clamp(0.0, TOAST_MAX_WIDTH_PX);
        div()
            .debug_selector(|| "workbench-toasts".into())
            .absolute()
            .right(px(spacing::SPACE_4_PX))
            .bottom(px(sizing::STATUSBAR_HEIGHT_PX + spacing::SPACE_3_PX))
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_2_PX))
            .max_w(px(max_width))
            .min_w_0()
            .children(self.messages.iter().map(|toast| {
                let mut message = format!("{} · {}", toast.level.label(), toast.title);
                if let Some(detail) = &toast.detail {
                    message.push('\n');
                    message.push_str(detail);
                }
                div()
                    .id(SharedString::from(format!("toast:{}", toast.id)))
                    .debug_selector(|| format!("toast-row:{}", toast.id))
                    .w_full()
                    .min_w_0()
                    .max_w_full()
                    .flex()
                    .items_start()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(div().flex_auto().min_w_0().max_w_full().child(Toast::new(
                        message,
                        matches!(toast.level, ToastLevel::Danger | ToastLevel::Warning),
                    )))
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(|| format!("toast-dismiss:{}", toast.id))
                            .child(
                                IconButton::new(
                                    "dismiss",
                                    Icon::X,
                                    crate::i18n::text::shell::DISMISS_TOAST,
                                )
                                .on_click(
                                    self.actions
                                        .control(WorkbenchAction::DismissToast(toast.id)),
                                ),
                            ),
                    )
            }))
    }
}
impl super::super::WorkbenchShell {
    pub(in crate::shell) fn push_error_toast(
        &mut self,
        title: impl AsRef<str>,
        summary: String,
        remediation: String,
        cx: &mut Context<Self>,
    ) {
        // 错误可能由 worker 在语言切换前生成：展示时再统一按当前 UI 语言归一化。
        let summary = crate::i18n::relocalize_text(&summary);
        let remediation = crate::i18n::relocalize_text(&remediation);
        self.toasts_push(
            ToastLevel::Danger,
            crate::i18n::text::shell::error_toast_title(title.as_ref(), &summary),
            Some(remediation),
            cx,
        );
    }

    pub(in crate::shell) fn toasts_push(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.state.toasts.push(level, title, detail, self.now_ms);
        let palette = theme_state::current(cx).palette();
        self.overlay_host
            .update(cx, |host, cx| host.sync(&self.state, palette, cx));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PreviewTimeline;
    use crate::shell::WorkbenchShell;
    use crate::timeline::model::TimelineSnapshot;
    use gpui::{
        Bounds, Modifiers, Pixels, Size, TestAppContext, VisualTestContext, WindowHandle, size,
    };
    use soxu_ui::theme::state::ThemeMode;

    const LONG_TOAST: &str = concat!(
        "toast-错误 · 保存偏好失败：无法写入当前工作区的界面偏好，请检查配置目录权限后重试",
        "\nsettings/workbench/",
        "very_long_preference_identifier_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz",
        "_0123456789abcdefghijklmnopqrstuvwxyz/config.toml",
    );

    fn open_workbench(
        cx: &mut TestAppContext,
        viewport: Size<Pixels>,
    ) -> WindowHandle<WorkbenchShell> {
        cx.update(|app| {
            soxu_ui::init(app);
            app.set_reduce_motion(true);
            app.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        cx.open_window(viewport, WorkbenchShell::new)
    }

    fn draw(visual: &mut VisualTestContext) {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }

    fn assert_toast_layout(
        visual: &mut VisualTestContext,
        viewport: Size<Pixels>,
        body_selector: &'static str,
    ) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let host = visual.debug_bounds("workbench-toasts").expect("Toast 容器");
        let row = visual.debug_bounds("toast-row:1").expect("Toast 行");
        let body = visual.debug_bounds(body_selector).expect("Toast 主体");
        let dismiss = visual.debug_bounds("toast-dismiss:1").expect("关闭按钮");
        let margin = px(spacing::SPACE_4_PX);
        let tolerance = px(1.0);
        for bounds in [host, row, body, dismiss] {
            assert!(bounds.left() >= px(0.0) && bounds.right() <= viewport.width);
            assert!(bounds.top() >= px(0.0) && bounds.bottom() <= viewport.height);
            assert!(bounds.size.width > px(0.0) && bounds.size.height > px(0.0));
            assert!(bounds.right() <= viewport.width - margin + tolerance);
        }
        assert!(host.left() >= margin - tolerance);
        assert!(host.size.width <= px(TOAST_MAX_WIDTH_PX) + tolerance);
        assert!(host.size.width <= viewport.width - margin * 2.0 + tolerance);
        assert!(row.left() >= host.left() && row.right() <= host.right());
        assert!(body.left() >= row.left() && body.right() <= dismiss.left());
        assert!(!body.intersects(&dismiss));
        assert_eq!(dismiss.size, size(px(32.0), px(32.0)));
        assert_eq!(dismiss.top(), row.top());
        assert!(dismiss.right() <= row.right() && dismiss.bottom() <= row.bottom());
        (host, dismiss)
    }

    fn assert_long_error_toast_fits(cx: &mut TestAppContext, viewport: Size<Pixels>) {
        let handle = open_workbench(cx, viewport);
        let (summary, detail) = LONG_TOAST
            .strip_prefix("toast-错误 · 保存偏好失败：")
            .and_then(|message| message.split_once('\n'))
            .expect("测试消息包含错误摘要与详情");
        handle
            .update(cx, |shell, _, cx| {
                theme_state::set_preference(ThemeMode::Light, cx);
                shell.push_error_toast("保存偏好失败", summary.into(), detail.into(), cx);
            })
            .expect("推送错误 Toast");
        let mut visual = VisualTestContext::from_window(*handle, cx);
        draw(&mut visual);
        assert_toast_layout(&mut visual, viewport, LONG_TOAST);
    }

    #[gpui::test]
    fn long_error_toast_fits_standard_viewport(cx: &mut TestAppContext) {
        assert_long_error_toast_fits(cx, size(px(1280.0), px(720.0)));
    }

    #[gpui::test]
    fn long_error_toast_fits_narrow_viewport(cx: &mut TestAppContext) {
        assert_long_error_toast_fits(cx, size(px(360.0), px(480.0)));
    }

    #[gpui::test]
    fn short_toast_keeps_intrinsic_width_and_can_be_dismissed(cx: &mut TestAppContext) {
        let viewport = size(px(1280.0), px(720.0));
        let handle = open_workbench(cx, viewport);
        handle
            .update(cx, |shell, _, cx| {
                shell.toasts_push(ToastLevel::Success, "已保存".into(), None, cx);
            })
            .expect("推送成功 Toast");
        let mut visual = VisualTestContext::from_window(*handle, cx);
        draw(&mut visual);
        let (host, dismiss) = assert_toast_layout(&mut visual, viewport, "toast-成功 · 已保存");
        assert!(host.size.width < px(TOAST_MAX_WIDTH_PX / 2.0));

        visual.simulate_click(dismiss.center(), Modifiers::none());
        draw(&mut visual);
        handle
            .update(cx, |shell, _, _| assert!(shell.state.toasts.is_empty()))
            .expect("点击关闭按钮后清空 Toast 队列");
        assert!(visual.debug_bounds("workbench-toasts").is_none());
    }
}
