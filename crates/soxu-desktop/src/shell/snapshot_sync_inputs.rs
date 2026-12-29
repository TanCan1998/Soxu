//! 偏好、搜索、配对与右栏过滤输入框事件订阅。

use super::*;

impl WorkbenchShell {
    /// 重建搜索、设置、配对与右栏过滤输入框事件订阅。
    pub(in crate::shell) fn rebind_input_subscriptions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search_sub = cx.subscribe(
            &self.search_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::search_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        let settings_sub = cx.subscribe(
            &self.settings_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::settings_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        let pairing_sub = cx.subscribe(
            &self.pairing_field,
            |this, entity, event: &TextInputEvent, cx| {
                let text = entity.read(cx).text().to_owned();
                let action = crate::ui::keyboard::pairing_field_action(*event, &text);
                this.dispatch_action(action, cx);
            },
        );
        use crate::right_panel::FilterFocus;
        let filters = [
            (FilterFocus::Diff, &self.diff_filter_field),
            (FilterFocus::Files, &self.file_filter_field),
            (FilterFocus::Scripts, &self.scripts_filter_field),
        ]
        .map(|(target, field)| {
            cx.subscribe_in(
                field,
                window,
                move |this, entity, event: &TextInputEvent, window, cx| {
                    if this.state.right_panel.filter_target() != Some(target) {
                        return;
                    }
                    let text = entity.read(cx).text().to_owned();
                    match event {
                        TextInputEvent::Changed => {
                            this.set_inspector_filter(target, text, window, cx)
                        }
                        TextInputEvent::Cancelled if !text.is_empty() => {
                            this.set_inspector_filter(target, String::new(), window, cx)
                        }
                        TextInputEvent::Cancelled | TextInputEvent::Submitted => {
                            this.state.right_panel.filter_focus = None;
                            this.diff_focus.focus(window, cx);
                        }
                    }
                },
            )
        });
        let mut subscriptions = vec![search_sub, settings_sub, pairing_sub];
        subscriptions.extend(filters);
        self.input_subscriptions = subscriptions;
    }
}
