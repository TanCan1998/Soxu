//! 下拉浮层：共享工作区钳制与禁用 / 选中态。

use std::cell::Cell;

use super::common::*;

/// 下拉面板最小宽度（保证长选项可读且不撑破容器）。
const DROPDOWN_MIN_WIDTH_PX: f32 = 136.0;

/// 展开与选择都由宿主控制的下拉框。
#[derive(gpui::IntoElement)]
pub struct Dropdown {
    id: ElementId,
    label: SharedString,
    items: Vec<SharedString>,
    open: bool,
    selected: Option<usize>,
    in_modal: bool,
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
            in_modal: false,
            toggle: None,
            select: None,
        }
    }

    /// 在模态上层绘制，并把菜单附着到实测触发器，空间不足时翻转或滚动。
    pub fn in_modal(mut self) -> Self {
        self.in_modal = true;
        self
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

struct MenuNavigation {
    index: usize,
    scroll: Option<gpui::ScrollHandle>,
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
        let in_modal = self.in_modal;
        let disabled = self.toggle.is_none() || count == 0;
        let selector = self.id.to_string();
        let active = open && !disabled;
        let nav_id = SharedString::from(format!("{selector}-menu-navigation"));
        // 闭合帧使用另一个键，重新打开时从宿主选中项创建导航和滚动状态。
        let navigation = window.use_keyed_state((nav_id, usize::from(active)), cx, |_, _| {
            let scroll = (active && in_modal).then(|| {
                let scroll = gpui::ScrollHandle::new();
                scroll.scroll_to_item(initial_index);
                scroll
            });
            MenuNavigation {
                index: initial_index,
                scroll,
            }
        });
        let nav = navigation.read(cx);
        let highlighted = nav.index.min(count.saturating_sub(1));
        let menu_scroll = nav.scroll.clone();
        let navigation = navigation.downgrade();
        let dismiss = self.toggle.clone();
        let return_focus = focus.clone();
        let key_navigation = navigation.clone();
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
                        let _ = key_navigation.update(cx, |nav, cx| {
                            let current = nav.index.min(count - 1);
                            nav.index = match key {
                                "up" => (current + count - 1) % count,
                                "down" => (current + 1) % count,
                                "end" => count - 1,
                                _ => 0,
                            };
                            if let Some(scroll) = &nav.scroll {
                                scroll.scroll_to_item(nav.index);
                            }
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
                    palette.surface_control.blend(palette.interaction_pressed)
                } else {
                    palette.surface_control
                })
                .when(!disabled && !pressed, |trigger| {
                    trigger.hover(move |style| {
                        style.bg(palette.surface_control.blend(palette.interaction_hover))
                    })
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
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .debug_selector(|| focused_control_selector(&focused, window)),
                );
        let mut trigger = pressable(trigger, &control, palette.border_focus_ring, disabled);
        if let Some(toggle) = self.toggle.clone().filter(|_| !disabled) {
            let toggle_focus = focus.clone();
            let toggle_trigger = Rc::new(move |window: &mut Window, cx: &mut App| {
                toggle_focus.focus(window, cx);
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
                            let current = navigation
                                .upgrade()
                                .map_or(highlighted, |navigation| navigation.read(cx).index);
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
            // 选框外框与组同尺寸；从组测量，避免把选框的边框厚度漏掉。
            group = group.child(crate::measure::PrepaintMeasure::new(move |bounds, _, _| {
                measured.set(Some(bounds));
            }));
            let dismiss = self.toggle.clone();
            let anchor_bounds = trigger_bounds.clone();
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
                });
            let options = self.items.into_iter().enumerate().map(|(index, item)| {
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
            });
            group = if let Some(scroll) = menu_scroll {
                // 滚动边界与裁切区都取内层尺寸，避免边框盖住滚到视口边缘的高亮项。
                let viewport = div()
                    .id("scroll-viewport")
                    .min_h_0()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .track_scroll(&scroll)
                    .children(options);
                group.child(modal_panel(
                    anchor_bounds,
                    panel.flex().flex_col().child(viewport),
                ))
            } else {
                group.child(
                    div()
                        .absolute()
                        .top(px(tokens::sizing::DOCK_PILL_HEIGHT_PX))
                        .left_0()
                        .child(gpui::deferred(
                            gpui::anchored()
                                .snap_to_window_with_margin(px(tokens::spacing::SPACE_2_PX))
                                .child(panel.children(options)),
                        )),
                )
            };
        }
        group
    }
}

fn modal_panel(
    trigger: Rc<Cell<Option<gpui::Bounds<Pixels>>>>,
    panel: Stateful<Div>,
) -> impl IntoElement {
    crate::measure::PrepaintMeasure::new(move |_, window, cx| {
        let Some(trigger) = trigger.get() else { return };
        if !window.content_mask().bounds.intersects(&trigger) {
            return;
        }
        let gap = px(tokens::spacing::SPACE_1_PX);
        let margin = px(tokens::spacing::SPACE_2_PX);
        let inset = margin + window.client_inset().unwrap_or_default();
        let viewport = window.viewport_size();
        let width = viewport.width - inset * 2.;
        let above = trigger.top() - inset - gap;
        let below = viewport.height - inset - trigger.bottom() - gap;
        let height = above.max(below);
        if width <= px(0.) || height <= px(0.) {
            return;
        }
        // 只能占用触发器某一侧；超出该侧的内容在菜单内滚动。实际翻转由 GPUI 完成。
        let panel = panel
            .min_w(trigger.size.width.max(px(DROPDOWN_MIN_WIDTH_PX)).min(width))
            .max_w(width)
            .max_h(height);
        let mut menu = gpui::anchored()
            .attach(trigger, gpui::Anchor::BottomRight)
            .anchor(gpui::Anchor::TopRight)
            .offset(gpui::point(px(0.), gap))
            .snap_to_window_with_margin(margin)
            .child(panel)
            .into_any_element();
        menu.layout_as_root(viewport.map(gpui::AvailableSpace::Definite), window, cx);
        // 等同 deferred 的预绘制调度；必须先拿到本帧触发器的真实边界。
        window.defer_draw(
            menu,
            gpui::Point::default(),
            tokens::z_index::FLOATING as usize,
            None,
        );
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Modifiers, Render, TestAppContext, VisualTestContext, size};

    struct Host {
        in_modal: bool,
        open: bool,
        selected: Rc<Cell<Option<usize>>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let selected = self.selected.clone();
            let host = cx.weak_entity();
            let dropdown = Dropdown::new("test", "字体", ["One", "Two", "Three", "Four", "Five"])
                .open(self.open)
                .when_some(selected.get(), Dropdown::selected)
                .on_toggle(move |open, _, cx| {
                    let _ = host.update(cx, |host, cx| {
                        host.open = open;
                        cx.notify();
                    });
                })
                .on_select(move |ix, _, _| selected.set(Some(ix)));
            let root = div().size_full().pt(px(68.)).pl(px(24.));
            if self.in_modal {
                root.child(div().w(px(144.)).child(dropdown.in_modal()))
            } else {
                root.child(div().w(px(144.)).child(dropdown)).child(
                    gpui::deferred(div().absolute().inset_0().occlude())
                        .with_priority(tokens::z_index::MODAL as usize),
                )
            }
        }
    }

    fn settle(visual: &mut VisualTestContext) {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }

    fn required_bounds(
        visual: &mut VisualTestContext,
        selector: &'static str,
        step: &str,
    ) -> gpui::Bounds<gpui::Pixels> {
        match visual.debug_bounds(selector) {
            Some(bounds) => bounds,
            None => panic!("{step}: 缺少布局边界 {selector}"),
        }
    }

    fn assert_highlight_visible(visual: &mut VisualTestContext, index: usize, step: &str) {
        const OPTIONS: [&str; 5] = [
            "dropdown-option:test:0",
            "dropdown-option:test:1",
            "dropdown-option:test:2",
            "dropdown-option:test:3",
            "dropdown-option:test:4",
        ];
        let row = required_bounds(visual, OPTIONS[index], step);
        let menu = required_bounds(visual, "dropdown-options:test", step);
        let (highlight, scale) = visual.update(|window, cx| {
            let color = gpui::solid_background(state::current(cx).palette().interaction_selected);
            let highlight = window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.background == color);
            (highlight, window.scale_factor())
        });
        let highlight = highlight.unwrap_or_else(|| {
            panic!("{step}: 高亮项 {index} 被裁掉；选项 {row:?}，菜单 {menu:?}")
        });
        let rect = gpui::Bounds::from_corners(
            row.origin
                .scale(scale)
                .map(|v| gpui::ScaledPixels(v.0.round())),
            row.bottom_right()
                .scale(scale)
                .map(|v| gpui::ScaledPixels(v.0.round())),
        );
        assert_eq!(highlight.bounds, rect, "{step}: 高亮项下标");
        let viewport = highlight.content_mask.bounds;
        assert!(
            rect.top() >= viewport.top() && rect.bottom() <= viewport.bottom(),
            "{step}: 高亮项 {index} 的边界 {rect:?} 超出实际裁切区 {viewport:?}"
        );
    }

    #[gpui::test]
    fn modal_dropdown_scrolls_keyboard_highlight_into_view(cx: &mut TestAppContext) {
        let selected = Rc::new(Cell::new(None));
        let handle = cx.open_window(size(px(320.), px(160.)), |_, _| Host {
            in_modal: true,
            open: false,
            selected: selected.clone(),
        });
        let visual = VisualTestContext::from_window(*handle, cx).into_mut();
        settle(visual);
        let trigger = required_bounds(visual, "dropdown-trigger:test", "首次打开前");
        visual.simulate_click(trigger.center(), Modifiers::none());
        settle(visual);
        assert_highlight_visible(visual, 0, "首次打开");
        let menu = required_bounds(visual, "dropdown-options:test", "首次打开");
        let last = required_bounds(visual, "dropdown-option:test:4", "首次打开");
        assert!(menu.bottom() < trigger.top() && last.top() > menu.bottom());

        for (key, index) in [
            ("end", 4),
            ("home", 0),
            ("down", 1),
            ("down", 2),
            ("up", 1),
            ("up", 0),
            ("up", 4),
            ("down", 0),
            ("end", 4),
        ] {
            visual.simulate_keystrokes(key);
            settle(visual);
            assert_highlight_visible(visual, index, key);
            assert_eq!(selected.get(), None, "导航不得提交");
        }
        let enter = match gpui::Keystroke::parse("enter") {
            Ok(enter) => enter,
            Err(error) => panic!("确认高亮末项前无法解析 Enter：{error}"),
        };
        visual.simulate_event(KeyDownEvent {
            keystroke: enter.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        visual.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        settle(visual);
        assert_eq!(selected.get(), Some(4), "Enter 确认画面中已高亮的末项");
        assert!(visual.debug_bounds("dropdown-options:test").is_none());

        visual.simulate_click(trigger.center(), Modifiers::none());
        settle(visual);
        assert_highlight_visible(visual, 4, "重新打开时末项已选中");
        visual.simulate_keystrokes("home");
        settle(visual);
        assert_highlight_visible(visual, 0, "滚回首项，保留已提交的末项");
        visual.simulate_keystrokes("escape");
        settle(visual);
        assert!(visual.debug_bounds("dropdown-options:test").is_none());
        assert_eq!(selected.get(), Some(4));
        visual.simulate_keystrokes("enter");
        settle(visual);
        assert_highlight_visible(visual, 4, "Esc 后由原触发器打开，重新定位到末项");

        let position = menu.center();
        visual.simulate_mouse_move(position, None, Modifiers::none());
        visual.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(240.))),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        settle(visual);
        let first = required_bounds(visual, "dropdown-option:test:0", "滚轮滚回后");
        assert!(first.top() >= menu.top() && first.bottom() <= menu.bottom());
        visual.simulate_click(first.center(), Modifiers::none());
        settle(visual);
        assert_eq!(selected.get(), Some(0), "滚轮滚回后可点击首项");
        assert!(visual.debug_bounds("dropdown-options:test").is_none());
    }

    #[gpui::test]
    fn modal_dropdown_is_height_limited_and_dock_menu_cannot_cover_modal(cx: &mut TestAppContext) {
        for in_modal in [true, false] {
            let selected = Rc::new(Cell::new(None));
            let handle = cx.open_window(size(px(320.), px(160.)), |_, _| Host {
                in_modal,
                open: true,
                selected: selected.clone(),
            });
            let visual = VisualTestContext::from_window(*handle, cx).into_mut();
            visual.run_until_parked();
            let option = visual
                .debug_bounds("dropdown-option:test:0")
                .expect("首项已布局");
            if in_modal {
                let trigger = visual
                    .debug_bounds("dropdown-trigger:test")
                    .expect("选框已布局");
                let menu = visual
                    .debug_bounds("dropdown-options:test")
                    .expect("菜单已布局");
                assert!(
                    menu.top() >= px(8.) && menu.bottom() < trigger.top(),
                    "限高后向上展开：{menu:?}, {trigger:?}"
                );
                assert!(
                    menu.size.height < option.size.height * 5. && menu.contains(&option.center())
                );
            }
            visual.simulate_click(option.center(), Modifiers::none());
            assert_eq!(
                selected.get(),
                in_modal.then_some(0),
                "只有模态内的菜单可点"
            );
        }
    }
}
