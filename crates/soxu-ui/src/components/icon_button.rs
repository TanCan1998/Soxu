//! 纯图标按钮：32px 命中区，必须有可读名称。

use super::common::*;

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
