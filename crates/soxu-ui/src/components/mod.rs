//! 标准化控件：按键停靠、零布局抖动的悬停预留、真实按压态与单一焦点来源。

use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, transparent_black,
};

mod code_view;
mod dock;
pub use self::code_view::{CodeRole, CodeSpan, CodeView};
pub use self::dock::HoverExpandDock;

use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::keynav::{self, ActivationExt, KeyStop};
use crate::theme::{Palette, state, tokens};

/// 按钮的语义样式，决定背景、前景和悬停色。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    /// 反色主操作。
    #[default]
    Primary,
    /// 有底色的次要操作。
    Secondary,
    /// 透明底色的轻量操作。
    Ghost,
    /// 需要危险语义的操作。
    Danger,
}

struct Press {
    pressed: bool,
    focus: FocusHandle,
    last_toggle: Option<bool>,
    _subscriptions: [gpui::Subscription; 2],
}

/// 每个控件持有稳定焦点，并在焦点或窗口激活丢失时清除按压。
fn control_state(id: &ElementId, window: &mut Window, cx: &mut App) -> gpui::Entity<Press> {
    control_state_with_focus(id, None, window, cx)
}

fn control_state_with_focus(
    id: &ElementId,
    focus: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Entity<Press> {
    window.use_keyed_state(id.clone(), cx, |window, cx| {
        let focus = focus.unwrap_or_else(|| cx.focus_handle());
        let blur = cx.on_blur(&focus, window, |state: &mut Press, _, cx| {
            state.set_pressed(false, cx)
        });
        let activation = cx.observe_window_activation(window, |state: &mut Press, window, cx| {
            if !window.is_window_active() {
                state.set_pressed(false, cx);
            }
        });
        Press {
            pressed: false,
            focus,
            last_toggle: None,
            _subscriptions: [blur, activation],
        }
    })
}

impl Press {
    fn set_pressed(&mut self, pressed: bool, cx: &mut gpui::Context<Self>) {
        if self.pressed != pressed {
            self.pressed = pressed;
            cx.notify();
        }
    }
}

fn pressable(
    control: Stateful<Div>,
    state: &gpui::Entity<Press>,
    ring: Hsla,
    disabled: bool,
) -> Stateful<Div> {
    if disabled {
        return control.tab_stop(false).a11y_disabled(true);
    }
    let down = state.downgrade();
    let up = down.clone();
    let outside = down.clone();
    control
        .key_stop(ring)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            let _ = down.update(cx, |state, cx| {
                state.focus.focus(window, cx);
                state.set_pressed(true, cx);
            });
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            let _ = up.update(cx, |state, cx| state.set_pressed(false, cx));
        })
        .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
            let _ = outside.update(cx, |state, cx| state.set_pressed(false, cx));
        })
}

fn focused_control_selector(focus: &FocusHandle, window: &Window) -> String {
    if focus.is_focused(window) {
        "focused-control".into()
    } else {
        String::new()
    }
}

type ClickHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type RecordHandler = Rc<dyn Fn(Option<gpui::Keystroke>, &mut Window, &mut App)>;

/// 主按钮：`leading` / `trailing` / `kbd` 徽标与四种变体。
#[derive(gpui::IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    variant: ButtonVariant,
    leading: Option<Icon>,
    trailing: Option<Icon>,
    kbd: Option<SharedString>,
    focus: Option<FocusHandle>,
    disabled: bool,
    click: Option<ClickHandler>,
}

impl Button {
    /// 以稳定 id 和可见文案创建主按钮。
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ButtonVariant::default(),
            leading: None,
            trailing: None,
            kbd: None,
            focus: None,
            disabled: false,
            click: None,
        }
    }

    /// 设置按钮的语义样式。
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 在文案前显示图标。
    pub fn leading(mut self, icon: Icon) -> Self {
        self.leading = Some(icon);
        self
    }

    /// 在文案后显示图标。
    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }

    /// 附加可见的快捷键提示。
    pub fn kbd(mut self, kbd: impl Into<SharedString>) -> Self {
        self.kbd = Some(kbd.into());
        self
    }

    /// 使用宿主提供的稳定焦点句柄，供浮层关闭时还焦。
    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// 设置禁用状态；禁用时忽略激活。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置按下按钮后调用的处理器。
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }
}

fn variant_colors(palette: &Palette, variant: ButtonVariant) -> (Hsla, Hsla, Hsla) {
    match variant {
        ButtonVariant::Primary => (
            palette.action_inverse,
            palette.action_on_inverse,
            palette.action_inverse_hover,
        ),
        ButtonVariant::Secondary => (
            palette.surface_control,
            palette.text_primary,
            palette.surface_raised,
        ),
        ButtonVariant::Ghost => (
            transparent_black(),
            palette.text_secondary,
            palette.interaction_hover,
        ),
        ButtonVariant::Danger => (
            palette.semantic_danger,
            palette.action_on_inverse,
            palette.semantic_danger,
        ),
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let state = control_state_with_focus(&self.id, self.focus, window, cx);
        let focus = state.read(cx).focus.clone();
        let (bg, fg, hover_bg) = variant_colors(&palette, self.variant);
        let disabled = self.disabled;
        let click = self.click.clone();
        let pressed = state.read(cx).pressed;
        let label = self.label.clone();
        let kbd = self.kbd.clone();
        let leading = self.leading;
        let trailing = self.trailing;

        let mut button = div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .h(px(tokens::sizing::DOCK_PILL_HEIGHT_PX))
            .px(px(12.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            // 1px 透明边：悬停只换颜色，绝不改变布局。
            .border_1()
            .border_color(transparent_black())
            .bg(if disabled {
                palette.action_disabled_bg
            } else if pressed {
                hover_bg
            } else {
                bg
            })
            .text_color(if disabled {
                palette.action_disabled_fg
            } else {
                fg
            })
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .font_family(tokens::typography::FONT_SANS)
            .track_focus(&focus.clone().tab_stop(!disabled))
            .debug_selector(|| focused_control_selector(&focus, window))
            .a11y_button(label.clone());

        button = pressable(button, &state, palette.border_focus_ring, disabled);
        if !disabled {
            button =
                button.hover(move |style| style.bg(hover_bg).border_color(palette.border_subtle));
        }
        if let Some(click) = click
            && !disabled
        {
            button = button.on_activate(move |window, cx| click(window, cx));
        }
        if let Some(icon) = leading {
            button = button.child(icon.render(16.0, fg));
        }
        button = button.child(label);
        if let Some(icon) = trailing {
            button = button.child(icon.render(16.0, fg));
        }
        if let Some(kbd) = kbd {
            button = button.child(
                div()
                    .px(px(4.0))
                    .rounded(px(tokens::radius::RADIUS_XS_PX))
                    .border_1()
                    .border_color(palette.border_subtle)
                    .text_size(px(tokens::typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(kbd),
            );
        }
        button
    }
}

/// 纯图标按钮：必须有可读名称，尺寸锁 32px 命中区。
#[derive(gpui::IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    focus: Option<FocusHandle>,
    selected: bool,
    disabled: bool,
    click: Option<ClickHandler>,
}

impl IconButton {
    /// 创建带无障碍名称的图标按钮。
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            focus: None,
            selected: false,
            disabled: false,
            click: None,
        }
    }

    /// 使用宿主提供的稳定焦点句柄，供浮层关闭时还焦。
    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// 切换按钮在对应面板显示时的选中外观。
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 设置图标按钮是否禁用。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置鼠标、键盘或读屏激活时的处理器。
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let state = control_state_with_focus(&self.id, self.focus, window, cx);
        let focus = state.read(cx).focus.clone();
        let disabled = self.disabled;
        let click = self.click.clone();
        let label = self.label.clone();
        let mut bar = div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .size(px(32.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(transparent_black())
            .track_focus(&focus.clone().tab_stop(!disabled))
            .debug_selector(|| focused_control_selector(&focus, window))
            .bg(if state.read(cx).pressed {
                palette.interaction_pressed
            } else if self.selected {
                palette.interaction_selected
            } else {
                transparent_black()
            })
            .a11y_button(label)
            .child(self.icon.render(16.0, palette.text_secondary));
        bar = pressable(bar, &state, palette.border_focus_ring, disabled);
        if !disabled {
            bar = bar.hover(move |style| style.bg(palette.interaction_hover));
        }
        if let Some(click) = click
            && !disabled
        {
            bar = bar.on_activate(move |window, cx| click(window, cx));
        }
        bar
    }
}

/// 开关防重播：只有目标状态与上次派发不同才回调。
pub fn should_toggle(last: Option<bool>, next: bool) -> bool {
    last != Some(next)
}

/// 由宿主控制开关值，并为辅助技术提供名称和状态。
#[derive(gpui::IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    on: bool,
    disabled: bool,
    toggle: Option<ToggleHandler>,
}

impl Switch {
    /// 以宿主提供的开关状态创建控件。
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on,
            disabled: false,
            toggle: None,
        }
    }

    /// 设置开关是否可操作。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 监听用户请求切换到的新状态。
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let control = control_state(&self.id, window, cx);
        let focus = control.read(cx).focus.clone();
        control.update(cx, |state, _| {
            if state.last_toggle == Some(self.on) {
                state.last_toggle = None;
            }
        });
        let on = self.on;
        let disabled = self.disabled;
        let toggle = self.toggle.clone();
        let track = if on {
            palette.semantic_accent
        } else {
            palette.surface_control
        };
        let mut knob = div()
            .id(self.id)
            .relative()
            .w(px(36.0))
            .h(px(20.0))
            .rounded_full()
            .border_1()
            .border_color(if on {
                palette.semantic_accent_border
            } else {
                palette.border_subtle
            })
            .bg(track)
            .track_focus(&focus.clone().tab_stop(!disabled))
            .debug_selector(|| focused_control_selector(&focus, window))
            .a11y(gpui::Role::Switch, self.label.clone())
            .a11y_switch(on)
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .left(px(if on { 18.0 } else { 2.0 }))
                    .size(px(14.0))
                    .rounded_full()
                    .bg(if on {
                        palette.action_on_inverse
                    } else {
                        palette.text_tertiary
                    }),
            );
        knob = pressable(knob, &control, palette.border_focus_ring, disabled);
        if let Some(toggle) = toggle
            && !disabled
        {
            let control = control.downgrade();
            knob = knob.on_activate(move |window, cx| {
                let accepted = control
                    .update(cx, |state, _| {
                        if !should_toggle(state.last_toggle, !on) {
                            return false;
                        }
                        state.last_toggle = Some(!on);
                        true
                    })
                    .unwrap_or(false);
                if accepted {
                    toggle(!on, window, cx);
                }
            });
        }
        knob
    }
}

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

/// 分段控制器：指示条按选中序号等分，弹簧推进由 `with_animation` 驱动。
#[derive(gpui::IntoElement)]
pub struct Segmented {
    id: ElementId,
    items: Vec<SharedString>,
    selected: usize,
    disabled: Vec<usize>,
    width: Pixels,
    change: Option<SelectHandler>,
}

impl Segmented {
    /// 创建等宽分段控件，选中序号由宿主提供。
    pub fn new(
        id: impl Into<ElementId>,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
        width: Pixels,
    ) -> Self {
        Self {
            id: id.into(),
            items: items.into_iter().map(Into::into).collect(),
            selected,
            disabled: Vec::new(),
            width,
            change: None,
        }
    }

    /// 禁用指定序号，键盘导航也会跳过该项。
    pub fn disabled(mut self, index: usize) -> Self {
        self.disabled.push(index);
        self
    }

    /// 监听用户选中的分段序号。
    pub fn on_change(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.change = Some(Rc::new(handler));
        self
    }
}

/// 指示条横向偏移：等分宽度乘以选中序号。
pub fn indicator_offset(index: usize, count: usize, width: Pixels) -> Pixels {
    if count == 0 {
        return px(0.0);
    }
    width * (index as f32 / count as f32)
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use crate::motion::{AnimationExt, SpringAnimation, SpringConfig};
        let palette = state::current(cx).palette();
        let count = self.items.len();
        let selected = self.selected.min(count.saturating_sub(1));
        let segment_width = self.width / count.max(1) as f32;
        let mut bar = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .items_center()
            .w(self.width)
            .h(px(28.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .bg(palette.surface_inset)
            .border_1()
            .border_color(palette.border_hairline)
            .a11y(gpui::Role::RadioGroup, "分段选择");
        if count == 0 {
            return bar;
        }
        bar = bar.child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(2.0))
                .w((segment_width - px(4.0)).max(px(0.0)))
                .h(px(24.0))
                .rounded(px(tokens::radius::RADIUS_SM_PX))
                .bg(palette.surface_raised)
                .with_spring(
                    "indicator",
                    SpringAnimation::new(SpringConfig::new(400.0, 34.0, 1.0))
                        .to(indicator_offset(selected, count, self.width)),
                    |indicator, x| indicator.ml(x),
                ),
        );
        let group = self.id.to_string();
        let enabled: Rc<Vec<_>> = Rc::new(
            (0..count)
                .filter(|ix| !self.disabled.contains(ix))
                .collect(),
        );
        for (index, title) in self.items.into_iter().enumerate() {
            let id = ElementId::from(SharedString::from(format!("{group}-item-{index}")));
            let control = control_state(&id, window, cx);
            let picked = index == selected;
            let disabled = self.disabled.contains(&index);
            let focus = control.read(cx).focus.clone();
            let mut cell = div()
                .id(id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .w(segment_width)
                .h_full()
                .border_1()
                .border_color(transparent_black())
                .track_focus(&focus.clone().tab_stop(!disabled && self.change.is_some()))
                .debug_selector(|| focused_control_selector(&focus, window))
                .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                .text_color(if picked {
                    palette.text_primary
                } else {
                    palette.text_secondary
                })
                .a11y(gpui::Role::RadioButton, title.clone())
                .aria_selected(picked)
                .child(title);
            if let Some(choose) = self.change.clone().filter(|_| !disabled) {
                let keyboard = choose.clone();
                let enabled = enabled.clone();
                cell = pressable(cell, &control, palette.border_focus_ring, false)
                    .hover(move |style| style.bg(palette.interaction_hover))
                    .on_activate(move |window, cx| choose(index, window, cx))
                    .on_key_down(move |event, window, cx| {
                        if event.keystroke.modifiers.modified() {
                            return;
                        }
                        let position = enabled.iter().position(|ix| *ix == index).unwrap_or(0);
                        let next = match event.keystroke.key.as_str() {
                            "left" => enabled.get(if position == 0 {
                                enabled.len().saturating_sub(1)
                            } else {
                                position - 1
                            }),
                            "right" => enabled.get((position + 1) % enabled.len().max(1)),
                            "home" => enabled.first(),
                            "end" => enabled.last(),
                            _ => None,
                        };
                        if let Some(next) = next {
                            keyboard(*next, window, cx);
                            cx.stop_propagation();
                        }
                    });
            } else {
                cell = cell.a11y_disabled(disabled).tab_stop(false);
            }
            bar = bar.child(cell);
        }
        bar
    }
}

/// 承载一个内容槽位的视觉卡片。
#[derive(gpui::IntoElement)]
pub struct Card {
    id: ElementId,
    body: Option<AnyElement>,
    selected: bool,
}

impl Card {
    /// 创建带稳定 id 的卡片容器。
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            body: None,
            selected: false,
        }
    }

    /// 设置卡片的选中外观。
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 设置卡片主体。
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.body = Some(child.into_any_element());
        self
    }
}

impl RenderOnce for Card {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .p(px(tokens::spacing::SPACE_4_PX))
            .rounded(px(tokens::radius::RADIUS_LG_PX))
            .border_1()
            .border_color(if self.selected {
                palette.border_strong
            } else {
                palette.border_subtle
            })
            .bg(if self.selected {
                palette.surface_raised
            } else {
                palette.surface_card
            })
            .children(self.body)
    }
}

/// 设置行：标题 + 说明，右侧控件靠 `label_scope` 获得「行标题, 控件」名称。
#[derive(gpui::IntoElement)]
pub struct SettingRow {
    id: ElementId,
    title: SharedString,
    description: Option<SharedString>,
    control: Option<AnyElement>,
}

impl SettingRow {
    /// 创建带标题和无障碍标签作用域的设置行。
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            control: None,
        }
    }

    /// 设置标题下的补充说明。
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 设置右侧控件槽位。
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let title = self.title.clone();
        #[cfg(any(test, feature = "test-support"))]
        let selector = self.id.to_string();
        div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(tokens::spacing::SPACE_4_PX))
            .py(px(tokens::spacing::SPACE_2_PX))
            .child(crate::a11y::described_scope(
                title.clone(),
                self.description.clone(),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .map(|label| {
                        #[cfg(any(test, feature = "test-support"))]
                        let label =
                            label.debug_selector(|| format!("setting-row-label:{selector}"));
                        label
                    })
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(tokens::typography::TEXT_BODY_PX))
                            .text_color(palette.text_primary)
                            .child(title),
                    )
                    .children(self.description.map(|description| {
                        div()
                            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                            .text_color(palette.text_secondary)
                            .child(description)
                    })),
            )
            .children(self.control.map(|control| {
                let slot = div().flex_none().child(control);
                #[cfg(any(test, feature = "test-support"))]
                let slot = slot.debug_selector(|| format!("setting-row-control:{selector}"));
                slot
            }))
            .child(crate::a11y::end_label_scope())
    }
}

/// 键帽：纯装饰，但读屏朗读为「按键 X」。
#[derive(gpui::IntoElement)]
pub struct Keycap {
    keys: SharedString,
}

impl Keycap {
    /// 以已格式化的按键文案创建键帽。
    pub fn new(keys: impl Into<SharedString>) -> Self {
        Self { keys: keys.into() }
    }
}

impl RenderOnce for Keycap {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        div()
            .id(SharedString::from(format!("keycap-{}", self.keys)))
            .px(px(6.0))
            .py(px(1.0))
            .rounded(px(tokens::radius::RADIUS_XS_PX))
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.surface_control)
            .text_size(px(tokens::typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .child(self.keys)
    }
}

/// 徽标和状态点使用的语义色调。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeTone {
    /// 常规中性状态。
    Neutral,
    /// 当前主题强调色。
    Accent,
    /// 成功或已完成。
    Success,
    /// 需要注意或确认。
    Warning,
    /// 失败或危险状态。
    Danger,
}

/// 带文字和语义色调的状态徽标。
#[derive(gpui::IntoElement)]
pub struct Badge {
    label: SharedString,
    tone: BadgeTone,
}

impl Badge {
    /// 以文本和语义色调创建徽标。
    pub fn new(label: impl Into<SharedString>, tone: BadgeTone) -> Self {
        Self {
            label: label.into(),
            tone,
        }
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let color = match self.tone {
            BadgeTone::Neutral => palette.text_secondary,
            BadgeTone::Accent => palette.semantic_accent,
            BadgeTone::Success => palette.semantic_success,
            BadgeTone::Warning => palette.semantic_warning,
            BadgeTone::Danger => palette.semantic_danger,
        };
        div()
            .id(SharedString::from(format!("badge-{}", self.label)))
            .px(px(6.0))
            .rounded_full()
            .border_1()
            .border_color(color)
            .text_size(px(tokens::typography::TEXT_MICRO_PX))
            .text_color(color)
            .whitespace_nowrap()
            .child(self.label)
    }
}

/// 状态圆点：色 + 图标/文字双通道，不单靠颜色区分。
#[derive(gpui::IntoElement)]
pub struct StatusDot {
    tone: BadgeTone,
    label: SharedString,
}

impl StatusDot {
    /// 创建带可见标签的状态点。
    pub fn new(tone: BadgeTone, label: impl Into<SharedString>) -> Self {
        Self {
            tone,
            label: label.into(),
        }
    }
}

impl RenderOnce for StatusDot {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let color = match self.tone {
            BadgeTone::Neutral => palette.text_tertiary,
            BadgeTone::Accent => palette.semantic_accent,
            BadgeTone::Success => palette.semantic_success,
            BadgeTone::Warning => palette.semantic_warning,
            BadgeTone::Danger => palette.semantic_danger,
        };
        div()
            .id(SharedString::from(format!("status-dot-{}", self.label)))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(div().size(px(6.0)).rounded_full().bg(color))
            .child(
                div()
                    .text_size(px(tokens::typography::TEXT_MICRO_PX))
                    .text_color(palette.text_secondary)
                    .child(self.label),
            )
    }
}

/// 提示气泡：内容为纯文本，读屏朗读名称与描述。
#[derive(gpui::IntoElement)]
pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    /// 创建文本提示气泡。
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for Tooltip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        div()
            .id(SharedString::from(format!("tooltip-{}", self.text)))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(tokens::radius::RADIUS_SM_PX))
            .bg(palette.surface_floating)
            .border_1()
            .border_color(palette.border_strong)
            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
            .text_color(palette.text_primary)
            .child(self.text)
    }
}

/// 模态：遮罩 + 焦点闭环（Tab/Shift+Tab 不出框），关闭走 `Leaving` 由宿主控制。
#[derive(gpui::IntoElement)]
pub struct Dialog {
    id: ElementId,
    body: Option<AnyElement>,
    initial_focus: Option<FocusHandle>,
    open: bool,
    dismiss: Option<ClickHandler>,
}

impl Dialog {
    /// 创建初始关闭的模态对话框。
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            body: None,
            initial_focus: None,
            open: false,
            dismiss: None,
        }
    }

    /// 根据宿主状态显示或隐藏对话框。
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// 设置对话框内容。
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.body = Some(child.into_any_element());
        self
    }

    /// 打开时聚焦内容区内指定的输入框或按钮。
    pub fn initial_focus(mut self, focus: FocusHandle) -> Self {
        self.initial_focus = Some(focus);
        self
    }

    /// 处理 Escape 或点击遮罩触发的关闭请求。
    pub fn on_dismiss(mut self, dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.dismiss = Some(Rc::new(dismiss));
        self
    }
}

struct DialogFocus {
    focus: FocusHandle,
    previously_focused: Option<FocusHandle>,
    open: bool,
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let root = window.use_keyed_state(self.id.clone(), cx, |_, cx| DialogFocus {
            focus: cx.focus_handle(),
            previously_focused: None,
            open: false,
        });
        let focus = root.read(cx).focus.clone();
        if root.read(cx).open != self.open {
            root.update(cx, |state, cx| {
                state.open = self.open;
                if self.open {
                    state.previously_focused = window.focused(cx);
                    let initial = self.initial_focus.unwrap_or_else(|| focus.clone());
                    crate::popup::focus_after_layout(initial, window);
                } else if let Some(previous) = state.previously_focused.take()
                    && (focus.contains_focused(window, cx) || window.focused(cx).is_none())
                {
                    previous.focus(window, cx);
                }
            });
        }
        if !self.open {
            return div().id(self.id).size_0();
        }
        let dismiss = self.dismiss.clone();
        let dismiss_with_key = self.dismiss;
        div()
            .id(self.id)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(palette.surface_scrim)
            .occlude()
            .debug_selector(|| {
                if focus.contains_focused(window, cx) {
                    "focused-dialog".into()
                } else {
                    String::new()
                }
            })
            .track_focus(&focus)
            .tab_group()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if let Some(dismiss) = &dismiss {
                    dismiss(window, cx);
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    keynav::step_within(&focus, !event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape"
                    && !event.keystroke.modifiers.modified()
                    && let Some(dismiss) = &dismiss_with_key
                {
                    dismiss(window, cx);
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .id("soxu-dialog-panel")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .p(px(tokens::spacing::SPACE_4_PX))
                    .rounded(px(tokens::radius::RADIUS_LG_PX))
                    .bg(palette.surface_floating)
                    .border_1()
                    .border_color(palette.border_strong)
                    .a11y(gpui::Role::Dialog, "对话框")
                    .children(self.body),
            )
    }
}

/// 下拉浮层：与 popup 模块共享工作区钳制，条目带禁用与选中态。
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
                .min_w(px(136.0))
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

/// 轻提示：`role=status` 时不打断读屏，`role=alert` 时立即朗读。
#[derive(gpui::IntoElement)]
pub struct Toast {
    message: SharedString,
    alert: bool,
}

impl Toast {
    /// 创建提示消息；警报模式会立即通过读屏播报。
    pub fn new(message: impl Into<SharedString>, alert: bool) -> Self {
        Self {
            message: message.into(),
            alert,
        }
    }
}

impl RenderOnce for Toast {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let role = if self.alert {
            gpui::Role::Alert
        } else {
            gpui::Role::Status
        };
        div()
            .id(SharedString::from(format!("toast-{}", self.message)))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(if self.alert {
                palette.semantic_danger
            } else {
                palette.border_strong
            })
            .bg(palette.surface_floating)
            .text_color(palette.text_primary)
            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
            .a11y_live(role, self.message.clone())
            .child(self.message)
    }
}

/// 快捷键录制器：展示态与录制态分离，录制中吞掉按键交给宿主。
#[derive(gpui::IntoElement)]
pub struct ShortcutRecorder {
    id: ElementId,
    keys: SharedString,
    recording: bool,
    start: Option<ClickHandler>,
    capture: Option<RecordHandler>,
}

impl ShortcutRecorder {
    /// 创建快捷键录制器并展示已有按键组合。
    pub fn new(id: impl Into<ElementId>, keys: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            keys: keys.into(),
            recording: false,
            start: None,
            capture: None,
        }
    }

    /// 点击或按 Enter / Space 时开始录制；录制态由宿主维护。
    pub fn on_start(mut self, start: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.start = Some(Rc::new(start));
        self
    }

    /// 把录制到的按键交给宿主。Escape 用 `None` 表示取消。
    pub fn on_record(
        mut self,
        record: impl Fn(Option<gpui::Keystroke>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.capture = Some(Rc::new(record));
        self
    }

    /// 按宿主状态启用录制。
    pub fn recording(mut self, recording: bool) -> Self {
        self.recording = recording;
        self
    }
}

impl RenderOnce for ShortcutRecorder {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let state = control_state(&self.id, window, cx);
        let focus = state.read(cx).focus.clone();
        let capture = self.capture;
        let selector = self.id.to_string();
        let recording = self.recording;
        let button = div()
            .debug_selector(move || selector)
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(96.0))
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(if self.recording {
                palette.border_focus_ring
            } else {
                palette.border_subtle
            })
            .bg(palette.surface_inset)
            .track_focus(&focus)
            .a11y_button(if recording {
                SharedString::from("正在录制快捷键")
            } else {
                self.keys.clone()
            })
            .child(
                div()
                    .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                    .text_color(if self.recording {
                        palette.semantic_accent
                    } else {
                        palette.text_secondary
                    })
                    .child(if recording {
                        SharedString::from("按下新组合…")
                    } else {
                        self.keys
                    }),
            );
        let button = pressable(button, &state, palette.border_focus_ring, false);
        if recording {
            button.on_key_down(move |event, window, cx| {
                if !event.is_held
                    && let Some(record) = &capture
                {
                    let key = (event.keystroke.key != "escape").then(|| event.keystroke.clone());
                    record(key, window, cx);
                }
                cx.stop_propagation();
            })
        } else if let Some(start) = self.start {
            button.on_activate(move |window, cx| start(window, cx))
        } else {
            button
        }
    }
}

/// 便于在 `Stateful<Div>` 上继续链式调用。
pub type Boxed = Div;

/// 统一的按压双路径清理（供需要自定义元素的宿主复用）。
pub fn release(pressed: &mut bool) -> bool {
    crate::press::release_pressed(pressed)
}

#[allow(dead_code)]
fn _assert_stateful(_: Stateful<Div>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn setting_row_keeps_label_and_fixed_control_disjoint(cx: &mut gpui::TestAppContext) {
        struct Fixture(f32);
        impl gpui::Render for Fixture {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                div().w(px(self.0)).child(
                    SettingRow::new("setting", "Theme and appearance with a long setting label")
                        .description("Description that wraps when the row is narrow")
                        .control(div().w(px(140.0)).h(px(32.0))),
                )
            }
        }
        let (fixture, cx) = cx.add_window_view(|_, _| Fixture(520.0));
        for width in [520.0, 216.0] {
            fixture.update(cx, |fixture, cx| {
                fixture.0 = width;
                cx.notify();
            });
            cx.run_until_parked();
            let label = cx.debug_bounds("setting-row-label:setting");
            let control = cx.debug_bounds("setting-row-control:setting");
            assert!(label.zip(control).is_some_and(|(label, control)| {
                label.right() <= control.left()
                    && control.size.width == px(140.0)
                    && control.right() <= px(width)
            }));
        }
    }

    #[gpui::test]
    fn dialog_focuses_on_open_and_dismisses_only_for_escape_or_scrim(
        cx: &mut gpui::TestAppContext,
    ) {
        struct Host {
            open: bool,
            dismissed: usize,
            trigger: FocusHandle,
        }
        impl gpui::Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let host = cx.weak_entity();
                div().size_full().track_focus(&self.trigger).child(
                    Dialog::new("modal")
                        .open(self.open)
                        .child(div().size(px(100.0)))
                        .on_dismiss(move |_, cx| {
                            let _ = host.update(cx, |host, cx| {
                                host.open = false;
                                host.dismissed += 1;
                                cx.notify();
                            });
                        }),
                )
            }
        }
        let (host, cx) = cx.add_window_view(|window, cx| {
            let trigger = cx.focus_handle();
            trigger.focus(window, cx);
            Host {
                open: false,
                dismissed: 0,
                trigger,
            }
        });
        let open = |host: &gpui::Entity<Host>, cx: &mut gpui::VisualTestContext| {
            host.update(cx, |host, cx| {
                host.open = true;
                cx.notify();
            });
            cx.run_until_parked();
            for _ in 0..2 {
                cx.update(|window, cx| {
                    window.simulate_next_frame(cx);
                });
                cx.run_until_parked();
            }
        };
        open(&host, cx);
        let trigger = host.read_with(cx, |host, _| host.trigger.clone());
        let center = cx.update(|window, cx| {
            let focus = window.focused(cx).expect("弹窗打开应取得焦点");
            assert_ne!(focus, trigger);
            let size = window.viewport_size();
            gpui::point(size.width / 2.0, size.height / 2.0)
        });
        cx.simulate_click(center, gpui::Modifiers::default());
        assert_eq!(host.read_with(cx, |host, _| host.dismissed), 0);
        cx.simulate_keystrokes("escape");
        assert_eq!(host.read_with(cx, |host, _| host.dismissed), 1);
        cx.run_until_parked();
        assert!(cx.update(|window, _| trigger.is_focused(window)));

        open(&host, cx);
        cx.simulate_click(gpui::point(px(8.0), px(8.0)), gpui::Modifiers::default());
        assert_eq!(host.read_with(cx, |host, _| host.dismissed), 2);
    }

    #[test]
    fn switch_only_emits_on_a_real_state_change() {
        assert!(should_toggle(None, true));
        assert!(!should_toggle(Some(true), true), "同值重播必须被拦下");
        assert!(should_toggle(Some(true), false));
    }

    #[test]
    fn segmented_indicator_offsets_are_evenly_divided() {
        assert_eq!(indicator_offset(0, 3, px(300.0)), px(0.0));
        assert_eq!(indicator_offset(1, 3, px(300.0)), px(100.0));
        assert_eq!(indicator_offset(2, 3, px(300.0)), px(200.0));
        assert_eq!(indicator_offset(0, 0, px(300.0)), px(0.0), "空集合不得除零");
    }
}
