//! 按钮：四种语义变体、前导 / 尾随图标与快捷键徽标。

use super::common::*;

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
        let ui_family = crate::theme::typography::current(cx).ui_family;
        record_button_family(&ui_family);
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
            .font_family(ui_family)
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

fn record_button_family(family: &SharedString) {
    #[cfg(test)]
    test_hooks::record(family);
    #[cfg(not(test))]
    let _ = family;
}

#[cfg(test)]
pub(super) fn last_rendered_button_family() -> Option<String> {
    test_hooks::last_rendered_family()
}

#[cfg(test)]
mod test_hooks {
    use std::cell::RefCell;

    use gpui::SharedString;

    thread_local! {
        static RENDERED_BUTTON_FAMILY: RefCell<Option<SharedString>> = const { RefCell::new(None) };
    }

    pub(super) fn record(family: &SharedString) {
        RENDERED_BUTTON_FAMILY.with_borrow_mut(|slot| *slot = Some(family.clone()));
    }

    pub(super) fn last_rendered_family() -> Option<String> {
        RENDERED_BUTTON_FAMILY.with_borrow(|slot| slot.as_ref().map(ToString::to_string))
    }
}
