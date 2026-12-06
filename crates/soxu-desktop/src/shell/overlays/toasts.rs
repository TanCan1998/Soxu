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
}

impl ToastHost<'_> {
    pub(super) fn render(&self) -> impl IntoElement + use<> {
        div()
            .debug_selector(|| "workbench-toasts".into())
            .absolute()
            .right(px(spacing::SPACE_4_PX))
            .bottom(px(sizing::STATUSBAR_HEIGHT_PX + spacing::SPACE_3_PX))
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_2_PX))
            .max_w(px(TOAST_MAX_WIDTH_PX))
            .children(self.messages.iter().map(|toast| {
                let mut message = format!("{} · {}", toast.level.label(), toast.title);
                if let Some(detail) = &toast.detail {
                    message.push('\n');
                    message.push_str(detail);
                }
                div()
                    .id(SharedString::from(format!("toast:{}", toast.id)))
                    .flex()
                    .items_center()
                    .child(Toast::new(
                        message,
                        matches!(toast.level, ToastLevel::Danger | ToastLevel::Warning),
                    ))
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
                    )
            }))
    }
}
impl super::super::WorkbenchShell {
    pub(in crate::shell) fn push_error_toast(
        &mut self,
        title: &str,
        summary: String,
        remediation: String,
        cx: &mut Context<Self>,
    ) {
        self.toasts_push(
            ToastLevel::Danger,
            format!("{title}：{summary}"),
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
