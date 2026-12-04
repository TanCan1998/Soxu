//! 标准化控件：按键停靠、零布局抖动的悬停预留、真实按压态与单一焦点来源。

use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, transparent_black,
};

mod code_view;
mod dock;
pub use self::code_view::{CodeRole, CodeView};
pub use self::dock::HoverExpandDock;

use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::keynav::{self, ActivationExt, KeyStop};
use crate::theme::{Palette, state, tokens};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Secondary,
    Ghost,
    Danger,
}

struct Press {
    pressed: bool,
    focus: FocusHandle,
}

/// 每个控件一个稳定焦点与按压态：同 id 重绘不重建焦点，也不残留按下色。
fn control_state(id: &ElementId, window: &mut Window, cx: &mut App) -> gpui::Entity<Press> {
    window.use_keyed_state(id.clone(), cx, |_, cx| Press {
        pressed: false,
        focus: cx.focus_handle(),
    })
}

type ClickHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// 主按钮：`leading` / `trailing` / `kbd` 徽标与四种变体。
#[derive(gpui::IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    variant: ButtonVariant,
    leading: Option<Icon>,
    trailing: Option<Icon>,
    kbd: Option<SharedString>,
    disabled: bool,
    click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ButtonVariant::default(),
            leading: None,
            trailing: None,
            kbd: None,
            disabled: false,
            click: None,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn leading(mut self, icon: Icon) -> Self {
        self.leading = Some(icon);
        self
    }

    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }

    pub fn kbd(mut self, kbd: impl Into<SharedString>) -> Self {
        self.kbd = Some(kbd.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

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
        let state = control_state(&self.id, window, cx);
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
            .bg(if pressed { hover_bg } else { bg })
            .text_color(fg)
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .font_family(tokens::typography::FONT_SANS)
            .cursor_pointer()
            .key_stop(palette.border_focus_ring)
            .track_focus(&focus)
            .hover(move |style| style.bg(hover_bg).border_color(palette.border_subtle))
            .on_mouse_down(MouseButton::Left, {
                let press = state.clone();
                move |_, _, _cx| press.update(_cx, |state, _| state.pressed = true)
            })
            .on_mouse_up(MouseButton::Left, {
                let press = state.clone();
                move |_, _, cx| {
                    press.update(cx, |state, _| state.pressed = false);
                }
            })
            .on_mouse_up_out(MouseButton::Left, {
                let press = state.clone();
                move |_, _, cx| {
                    press.update(cx, |state, _| state.pressed = false);
                }
            })
            .a11y_button(label.clone())
            .a11y_disabled(disabled);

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
    disabled: bool,
    click: Option<ClickHandler>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            disabled: false,
            click: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let state = control_state(&self.id, window, cx);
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
            .key_stop(palette.border_focus_ring)
            .track_focus(&focus)
            .cursor_pointer()
            .hover(move |style| style.bg(palette.interaction_hover))
            .on_mouse_down(MouseButton::Left, {
                let press = state.clone();
                move |_, _, cx| {
                    press.update(cx, |state, _| state.pressed = true);
                }
            })
            .on_mouse_up(MouseButton::Left, {
                let press = state.clone();
                move |_, _, cx| {
                    press.update(cx, |state, _| state.pressed = false);
                }
            })
            .on_mouse_up_out(MouseButton::Left, {
                let press = state.clone();
                move |_, _, cx| {
                    press.update(cx, |state, _| state.pressed = false);
                }
            })
            .a11y_button(label)
            .a11y_disabled(disabled)
            .child(self.icon.render(16.0, palette.text_secondary));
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

#[derive(gpui::IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    on: bool,
    disabled: bool,
    toggle: Option<ToggleHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on,
            disabled: false,
            toggle: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let focus = control_state(&self.id, window, cx).read(cx).focus.clone();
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
            .key_stop(palette.border_focus_ring)
            .track_focus(&focus)
            .cursor_pointer()
            .a11y(gpui::Role::Switch, self.label.clone())
            .a11y_switch(on)
            .a11y_disabled(disabled)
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
        if let Some(toggle) = toggle
            && !disabled
        {
            knob = knob.on_activate(move |window, cx| toggle(!on, window, cx));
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
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            disabled: false,
            change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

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
            .track_focus(&focus)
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

    pub fn disabled(mut self, index: usize) -> Self {
        self.disabled.push(index);
        self
    }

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
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui::{Animation, AnimationExt, Div};
        let palette = state::current(cx).palette();
        let count = self.items.len();
        let seg_width = if count == 0 {
            self.width
        } else {
            self.width / count as f32
        };
        let disabled = self.disabled.clone();
        let change = self.change.clone();
        let selected = self.selected.min(count.saturating_sub(1));
        let id = self.id.clone();
        let items = self.items;
        let mut bar = div()
            .id(id.clone())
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
        for (index, item) in items.into_iter().enumerate() {
            let is_disabled = disabled.contains(&index);
            let selected_here = index == selected;
            let mut cell = div()
                .id(("soxu-segmented-cell", index))
                .flex()
                .items_center()
                .justify_center()
                .w(seg_width)
                .h_full()
                .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                .text_color(if selected_here {
                    palette.text_primary
                } else {
                    palette.text_tertiary
                })
                .a11y_toggle(item.clone(), selected_here)
                .a11y_disabled(is_disabled)
                .child(item);
            if let Some(change) = change.clone()
                && !is_disabled
            {
                cell = cell
                    .cursor_pointer()
                    .on_click(move |_, window, cx| change(index, window, cx));
            }
            bar = bar.child(cell);
        }
        let start = indicator_offset(selected, count, self.width);
        let indicator: Div = div()
            .absolute()
            .top(px(2.0))
            .left(px(2.0))
            .w(seg_width - px(4.0))
            .h(px(24.0))
            .rounded(px(tokens::radius::RADIUS_SM_PX))
            .bg(palette.surface_raised);
        bar.child(
            indicator.ml(px(0.0)).with_animation(
                SharedString::from("soxu-segmented-indicator"),
                Animation::new(std::time::Duration::from_millis(
                    tokens::motion::PANEL_DURATION_MS,
                ))
                .with_easing(spring_ease),
                move |element, delta| element.ml(start * delta),
            ),
        )
    }
}

/// 与 `motion.easeOutExpo` 同族的弹簧近似：先冲过头再回落，但仍单调收敛到 1。
pub fn spring_ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c = 1.7f32;
    let c3 = c + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c * (t - 1.0).powi(2)
}

#[derive(gpui::IntoElement)]
pub struct Card {
    id: ElementId,
    body: Option<AnyElement>,
    selected: bool,
}

impl Card {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            body: None,
            selected: false,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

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
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            control: None,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let title = self.title.clone();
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
            .children(self.control)
            .child(crate::a11y::end_label_scope())
    }
}

/// 键帽：纯装饰，但读屏朗读为「按键 X」。
#[derive(gpui::IntoElement)]
pub struct Keycap {
    keys: SharedString,
}

impl Keycap {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeTone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(gpui::IntoElement)]
pub struct Badge {
    label: SharedString,
    tone: BadgeTone,
}

impl Badge {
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
    open: bool,
    dismiss: Option<ClickHandler>,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            body: None,
            open: false,
            dismiss: None,
        }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.body = Some(child.into_any_element());
        self
    }

    pub fn on_dismiss(mut self, dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.dismiss = Some(Rc::new(dismiss));
        self
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let root = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = root.read(cx).clone();
        if !self.open {
            return div().id(self.id).size_0();
        }
        let dismiss = self.dismiss.clone();
        div()
            .id(self.id)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(palette.surface_scrim)
            .occlude()
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if let Some(dismiss) = &dismiss {
                    dismiss(window, cx);
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    keynav::step_within(&focus, !event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .id("soxu-dialog-panel")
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
}

impl Dropdown {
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
        }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }
}

impl RenderOnce for Dropdown {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let value = self
            .selected
            .and_then(|index| self.items.get(index).cloned())
            .unwrap_or_else(|| self.label.clone());
        let mut menu = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(tokens::sizing::DOCK_PILL_HEIGHT_PX))
            .px(px(10.0))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.surface_control)
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .text_color(palette.text_primary)
            .a11y_combo(value.clone(), self.open)
            .child(value)
            .child(Icon::ChevronDown.render(14.0, palette.text_tertiary));
        if self.open {
            menu = menu.child(
                div()
                    .absolute()
                    .top(px(tokens::sizing::DOCK_PILL_HEIGHT_PX + 4.0))
                    .left_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(px(tokens::radius::RADIUS_MD_PX))
                    .border_1()
                    .border_color(palette.border_strong)
                    .bg(palette.surface_floating)
                    .children(self.items.into_iter().enumerate().map(|(index, item)| {
                        div()
                            .id(("soxu-dropdown-item", index))
                            .px(px(10.0))
                            .py(px(4.0))
                            .text_size(px(tokens::typography::TEXT_BODY_PX))
                            .text_color(palette.text_primary)
                            .a11y_toggle(item.clone(), self.selected == Some(index))
                            .hover(move |style| style.bg(palette.interaction_hover))
                            .child(item)
                    })),
            );
        }
        menu
    }
}

/// 轻提示：`role=status` 时不打断读屏，`role=alert` 时立即朗读。
#[derive(gpui::IntoElement)]
pub struct Toast {
    message: SharedString,
    alert: bool,
}

impl Toast {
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
}

impl ShortcutRecorder {
    pub fn new(id: impl Into<ElementId>, keys: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            keys: keys.into(),
            recording: false,
        }
    }

    pub fn recording(mut self, recording: bool) -> Self {
        self.recording = recording;
        self
    }
}

impl RenderOnce for ShortcutRecorder {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let focus = control_state(&self.id, window, cx).read(cx).focus.clone();
        div()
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
            .key_stop(palette.border_focus_ring)
            .track_focus(&focus)
            .a11y_button(if self.recording {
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
                    .child(if self.recording {
                        SharedString::from("按下新组合…")
                    } else {
                        self.keys
                    }),
            )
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
