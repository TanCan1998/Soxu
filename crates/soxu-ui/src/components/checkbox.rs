//! 复选框：选中态与禁用态分离。

use super::common::*;

/// 复选框：选中态与禁用态分离，禁用后仍可通过 `on_change` 的启用路径验证可达性。
#[derive(gpui::IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: SharedString,
    checked: bool,
    disabled: bool,
    change: Option<ToggleHandler>,
}

impl Checkbox {
    /// 以稳定 id、文案和选中状态创建复选框。
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            disabled: false,
            change: None,
        }
    }

    /// 设置复选框是否可操作。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 监听用户请求的新选中状态。
    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let focus = control_state(&self.id, window, cx).read(cx).focus.clone();
        let checked = self.checked;
        let disabled = self.disabled;
        let change = self.change.clone();
        let label = self.label.clone();
        let color = if checked {
            palette.semantic_accent
        } else {
            palette.border_strong
        };
        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(8.0))
            .key_stop(palette.border_focus_ring)
            .track_focus(&focus.clone().tab_stop(!disabled))
            .debug_selector(|| focused_control_selector(&focus, window))
            .cursor_pointer()
            .a11y_toggle(label.clone(), checked)
            .a11y_disabled(disabled)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(16.0))
                    .rounded(px(tokens::radius::RADIUS_XS_PX))
                    .border_1()
                    .border_color(color)
                    .when(checked, |box_| {
                        box_.child(Icon::Check.render(12.0, palette.action_on_inverse))
                    })
                    .when(checked, |box_| box_.bg(color)),
            )
            .child(
                div()
                    .text_size(px(tokens::typography::TEXT_BODY_PX))
                    .text_color(palette.text_primary)
                    .child(label),
            );
        if let Some(change) = change
            && !disabled
        {
            row = row.on_activate(move |window, cx| change(!checked, window, cx));
        }
        row
    }
}
