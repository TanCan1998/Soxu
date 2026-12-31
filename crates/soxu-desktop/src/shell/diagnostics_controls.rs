//! 环境诊断重扫控件：禁用时由按钮外层承接悬停。

use std::time::Duration;

use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement,
    Window, div, prelude::*,
};
use soxu_ui::components::{Button, TOOLTIP_DELAY_MS, Tooltip};

pub(crate) fn rescan_button(
    id: &'static str,
    selector: &'static str,
    button: Button,
    reason: Option<(&'static str, &'static str)>,
) -> impl IntoElement {
    div()
        .id(id)
        .debug_selector(move || selector.into())
        .when_some(reason, |container, (_, text)| {
            container
                .tooltip_show_delay(Duration::from_millis(TOOLTIP_DELAY_MS))
                .tooltip(move |_, cx| cx.new(|_| RescanTooltip(text)).into())
        })
        .child(button.disabled(reason.is_some()))
}

struct RescanTooltip(&'static str);

impl Render for RescanTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = self.0;
        div()
            .debug_selector(move || format!("diagnostics-rescan-tooltip:{text}"))
            .child(Tooltip::new(text))
    }
}
