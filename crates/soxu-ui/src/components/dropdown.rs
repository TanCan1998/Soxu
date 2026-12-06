//! 下拉浮层：共享工作区钳制与禁用 / 选中态。

use super::common::*;

/// 下拉浮层：与 popup 模块共享工作区钳制，条目带禁用与选中态。
/// 下拉面板最小宽度（保证长选项可读且不撑破容器）。
const DROPDOWN_MIN_WIDTH_PX: f32 = 136.0;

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
        let value = self
            .selected
            .and_then(|index| self.items.get(index).cloned())
            .unwrap_or_else(|| self.label.clone());
        let control = control_state(&self.id, window, cx);
        let focus = control.read(cx).focus.clone();
        let open = self.open;
        let toggle = self.toggle.clone();
        let count = self.items.len();
        let cursor_id = SharedString::from(format!("{}-menu-highlight", self.id));
        let cursor = window.use_keyed_state(cursor_id, cx, |_, _| self.selected.unwrap_or(0));
        let highlighted = *cursor.read(cx);
        let cursor = cursor.downgrade();
        let select = self.select.clone();
        let dismiss = self.toggle.clone();
        let group =
            div()
                .id(self.id)
                .relative()
                .tab_group()
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.modifiers.modified() || !open {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            if let Some(toggle) = &dismiss {
                                toggle(false, window, cx);
                            }
                        }
                        "up" | "down" | "home" | "end" if count > 0 => {
                            let _ = cursor.update(cx, |ix, cx| {
                                *ix = match event.keystroke.key.as_str() {
                                    "up" => {
                                        if *ix == 0 {
                                            count - 1
                                        } else {
                                            *ix - 1
                                        }
                                    }
                                    "down" => (*ix + 1) % count,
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
        let trigger = div()
            .id("trigger")
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(tokens::sizing::DOCK_PILL_HEIGHT_PX))
            .px(px(12.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.surface_control)
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .text_color(palette.text_primary)
            .track_focus(&focus.clone().tab_stop(toggle.is_some()))
            .debug_selector(|| focused_control_selector(&focus, window))
            .a11y(gpui::Role::ComboBox, self.label)
            .a11y_combo(value.clone(), open)
            .child(value)
            .child(Icon::ChevronDown.render(14.0, palette.text_tertiary));
        let can_toggle = toggle.is_some();
        let trigger = pressable(trigger, &control, palette.border_focus_ring, !can_toggle)
            .on_activate(move |window, cx| {
                if open && count > 0 {
                    if let Some(select) = &select {
                        select(highlighted.min(count - 1), window, cx);
                    }
                    if let Some(toggle) = &toggle {
                        toggle(false, window, cx);
                    }
                } else if let Some(toggle) = &toggle {
                    toggle(true, window, cx);
                }
            });
        let mut group = group.child(trigger);
        if open {
            let dismiss = self.toggle.clone();
            let panel = div()
                .id("options")
                .occlude()
                .key_context("Menu")
                .role(gpui::Role::ListBox)
                .min_w(px(DROPDOWN_MIN_WIDTH_PX))
                .rounded(px(tokens::radius::RADIUS_MD_PX))
                .border_1()
                .border_color(palette.border_strong)
                .bg(palette.surface_floating)
                .on_mouse_down_out(move |_, window, cx| {
                    if let Some(dismiss) = &dismiss {
                        dismiss(false, window, cx);
                    }
                })
                .children(self.items.into_iter().enumerate().map(|(index, item)| {
                    let select = self.select.clone();
                    let close = self.toggle.clone();
                    let option = div()
                        .id(("option", index))
                        .px(px(12.0))
                        .py(px(4.0))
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
                        .cursor_pointer()
                        .child(item);
                    option.on_click(move |_, window, cx| {
                        if let Some(select) = &select {
                            select(index, window, cx);
                        }
                        if let Some(close) = &close {
                            close(false, window, cx);
                        }
                        cx.stop_propagation();
                    })
                }));
            group = group.child(
                div()
                    .absolute()
                    .top(px(tokens::sizing::DOCK_PILL_HEIGHT_PX))
                    .left_0()
                    .child(gpui::deferred(
                        gpui::anchored()
                            .snap_to_window_with_margin(px(8.0))
                            .child(panel),
                    )),
            );
        }
        group
    }
}
