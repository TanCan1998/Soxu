//! 下拉浮层：共享工作区钳制与禁用 / 选中态。

use std::cell::Cell;

use super::common::*;

/// 下拉面板最小宽度（保证长选项可读且不撑破容器）。
const DROPDOWN_MIN_WIDTH_PX: f32 = 136.0;

/// 下拉菜单的延迟绘制层级：设置弹窗整体以 MODAL 层级延迟绘制，菜单必须更高才能可见。
const DROPDOWN_OVERLAY_PRIORITY: usize = tokens::z_index::FLOATING as usize;

/// 展开与选择都由宿主控制的下拉框。
#[derive(gpui::IntoElement)]
pub struct Dropdown {
    id: ElementId,
    label: SharedString,
    items: Vec<SharedString>,
    open: bool,
    selected: Option<usize>,
    toggle: Option<ToggleHandler>,
    select: Option<SelectHandler>,
}

impl Dropdown {
    /// 创建由宿主控制展开与选中状态的下拉框。
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items: items.into_iter().map(Into::into).collect(),
            open: false,
            selected: None,
            toggle: None,
            select: None,
        }
    }

    /// 设置展开状态。
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// 设置当前选中项。
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }

    /// 设置打开、关闭请求的回调。
    pub fn on_toggle(mut self, toggle: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.toggle = Some(Rc::new(toggle));
        self
    }

    /// 设置确认选项的回调。
    pub fn on_select(mut self, select: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.select = Some(Rc::new(select));
        self
    }
}

impl RenderOnce for Dropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let count = self.items.len();
        let initial_index = self.selected.filter(|&index| index < count).unwrap_or(0);
        let value = self
            .selected
            .and_then(|index| self.items.get(index).cloned())
            .unwrap_or_else(|| self.label.clone());
        let control = control_state(&self.id, window, cx);
        let press = control.read(cx);
        let focus = press.focus.clone();
        let pressed = press.pressed;
        let open = self.open;
        let disabled = self.toggle.is_none() || count == 0;
        let selector = self.id.to_string();
        let cursor_id = SharedString::from(format!("{selector}-menu-highlight"));
        let cursor = window.use_keyed_state(cursor_id, cx, |_, _| initial_index);
        let highlighted = (*cursor.read(cx)).min(count.saturating_sub(1));
        let cursor = cursor.downgrade();
        let dismiss = self.toggle.clone();
        let return_focus = focus.clone();
        let nav_cursor = cursor.clone();
        let mut group = div()
            .id(self.id)
            .relative()
            .min_w_0()
            .tab_group()
            .on_key_down(move |event, window, cx| {
                if !open || disabled {
                    return;
                }
                let key = event.keystroke.key.as_str();
                if key == "tab"
                    && event.keystroke.modifiers.number_of_modifiers()
                        == u8::from(event.keystroke.modifiers.shift)
                {
                    if let Some(dismiss) = &dismiss {
                        dismiss(false, window, cx);
                    }
                    // 让宿主继续处理 Tab/Shift+Tab，不把焦点抢回触发键。
                    return;
                }
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match key {
                    "escape" => {
                        return_focus.focus(window, cx);
                        if let Some(dismiss) = &dismiss {
                            dismiss(false, window, cx);
                        }
                    }
                    "up" | "down" | "home" | "end" => {
                        let _ = nav_cursor.update(cx, |ix, cx| {
                            let current = (*ix).min(count - 1);
                            *ix = match key {
                                "up" => (current + count - 1) % count,
                                "down" => (current + 1) % count,
                                "end" => count - 1,
                                _ => 0,
                            };
                            cx.notify();
                        });
                    }
                    _ => return,
                }
                cx.stop_propagation();
            });
        let trigger_bounds = Rc::new(Cell::new(None));
        let measured = trigger_bounds.clone();
        let trigger_selector = selector.clone();
        let focused = focus.clone();
        let trigger =
            div()
                .id("trigger")
                .relative()
                .flex()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap(px(tokens::spacing::SPACE_2_PX))
                .h(px(tokens::sizing::DOCK_PILL_HEIGHT_PX))
                .px(px(tokens::spacing::SPACE_3_PX))
                .rounded(px(tokens::radius::RADIUS_MD_PX))
                .border_1()
                .border_color(palette.border_subtle)
                .bg(if pressed {
                    palette.interaction_pressed
                } else {
                    palette.surface_control
                })
                .when(!disabled && !pressed, |trigger| {
                    trigger.hover(move |style| style.bg(palette.interaction_hover))
                })
                .text_size(px(tokens::typography::TEXT_BODY_PX))
                .text_color(palette.text_primary)
                .track_focus(&focus.clone().tab_stop(!disabled))
                .debug_selector(move || format!("dropdown-trigger:{trigger_selector}"))
                .a11y(gpui::Role::ComboBox, self.label)
                .a11y_combo(value.clone(), open)
                .child(div().min_w_0().truncate().child(value))
                .child(div().flex_none().child(
                    Icon::ChevronDown.render(tokens::sizing::ICON_SM_PX, palette.text_tertiary),
                ))
                .child(crate::measure::PrepaintMeasure::new(move |bounds, _, _| {
                    measured.set(Some(bounds));
                }))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .debug_selector(|| focused_control_selector(&focused, window)),
                );
        let mut trigger = pressable(trigger, &control, palette.border_focus_ring, disabled);
        if let Some(toggle) = self.toggle.clone().filter(|_| !disabled) {
            let toggle_cursor = cursor.clone();
            let toggle_focus = focus.clone();
            let toggle_trigger = Rc::new(move |window: &mut Window, cx: &mut App| {
                toggle_focus.focus(window, cx);
                if !open {
                    let _ = toggle_cursor.update(cx, |ix, _| *ix = initial_index);
                }
                toggle(!open, window, cx);
            });
            let pointer = toggle_trigger.clone();
            let accessible = toggle_trigger.clone();
            let select = self.select.clone();
            let close = self.toggle.clone();
            trigger = trigger
                .on_click(move |_, window, cx| {
                    pointer(window, cx);
                    cx.stop_propagation();
                })
                .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                    accessible(window, cx);
                })
                // 在捕获阶段处理激活并阻止默认，避免 GPUI 在按键释放时再向触发键合成一次点击。
                .capture_key_down(move |event, window, cx| {
                    if !keynav::is_activation(&event.keystroke.key, event.keystroke.modifiers) {
                        return;
                    }
                    window.prevent_default();
                    if !event.is_held {
                        if open {
                            let current = cursor
                                .upgrade()
                                .map_or(highlighted, |cursor| *cursor.read(cx));
                            if let Some(select) = &select {
                                select(current.min(count - 1), window, cx);
                            }
                            if let Some(close) = &close {
                                close(false, window, cx);
                            }
                        } else {
                            toggle_trigger(window, cx);
                        }
                    }
                    cx.stop_propagation();
                });
        }
        group = group.child(trigger);
        if open && !disabled {
            let dismiss = self.toggle.clone();
            let panel_selector = selector.clone();
            let panel = div()
                .id("options")
                .debug_selector(move || format!("dropdown-options:{panel_selector}"))
                .occlude()
                .key_context("Menu")
                .role(gpui::Role::ListBox)
                .min_w(px(DROPDOWN_MIN_WIDTH_PX))
                .rounded(px(tokens::radius::RADIUS_MD_PX))
                .border_1()
                .border_color(palette.border_strong)
                .bg(palette.surface_floating)
                .on_mouse_down_out(move |event, window, cx| {
                    // 点击触发键由它自己的释放事件处理；按住后拖出不会误关闭。
                    if event.button == MouseButton::Left
                        && !trigger_bounds
                            .get()
                            .is_some_and(|bounds| bounds.contains(&event.position))
                        && let Some(dismiss) = &dismiss
                    {
                        dismiss(false, window, cx);
                    }
                })
                .children(self.items.into_iter().enumerate().map(|(index, item)| {
                    let select = self.select.clone();
                    let close = self.toggle.clone();
                    let focus = focus.clone();
                    let option_selector = format!("dropdown-option:{selector}:{index}");
                    div()
                        .id(("option", index))
                        .debug_selector(move || option_selector.clone())
                        .px(px(tokens::spacing::SPACE_3_PX))
                        .py(px(tokens::spacing::SPACE_1_PX))
                        .a11y(gpui::Role::ListBoxOption, item.clone())
                        .aria_selected(self.selected == Some(index))
                        .text_size(px(tokens::typography::TEXT_BODY_PX))
                        .text_color(palette.text_primary)
                        .bg(if index == highlighted {
                            palette.interaction_selected
                        } else {
                            transparent_black()
                        })
                        .hover(move |style| style.bg(palette.interaction_hover))
                        .active(move |style| style.bg(palette.interaction_pressed))
                        .cursor_pointer()
                        .child(item)
                        .on_activate(move |window, cx| {
                            focus.focus(window, cx);
                            if let Some(select) = &select {
                                select(index, window, cx);
                            }
                            if let Some(close) = &close {
                                close(false, window, cx);
                            }
                        })
                }));
            group = group.child(
                div()
                    .absolute()
                    .top(px(tokens::sizing::DOCK_PILL_HEIGHT_PX))
                    .left_0()
                    .child(
                        gpui::deferred(
                            gpui::anchored()
                                .snap_to_window_with_margin(px(tokens::spacing::SPACE_2_PX))
                                .child(panel),
                        )
                        // 设置弹窗整体以 MODAL 层级延迟绘制；菜单必须更高，才能出现在弹窗之上。
                        .with_priority(DROPDOWN_OVERLAY_PRIORITY),
                    ),
            );
        }
        group
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropdown_overlay_paints_above_modal_dialog() {
        assert!(DROPDOWN_OVERLAY_PRIORITY > tokens::z_index::MODAL as usize);
    }
}
